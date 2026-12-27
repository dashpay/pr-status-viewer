//! Calls about the automatic grouping of the roadmap: a computer that
//! carries out decisions takes a run, hands in the report its thread
//! returned, or says that the run failed.
//!
//! Every rule is core's (`decisions_core::roadmap::grouping`): when a run
//! may start, what its thread is given, what makes a report unusable, the
//! four things a report may do, and what is skipped because a person
//! holds it or took it out. The engine loads, asks core, stores what core
//! allowed, and announces the change.
//!
//! Like the rest of the roadmap this lives only in the team's register.
//! The register reads nothing from GitHub: the issues and pull requests
//! to group come in with the claim, from the app that read them. All
//! three calls need a caller with a device, and an agent's device is
//! refused every one of them.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, ClaimGroupingRequest, ClaimGroupingResponse, CompleteGroupingRequest,
    FailGroupingRequest, GroupingResponse, LastGrouping,
};
use decisions_core::ids::GroupingRunId;
use decisions_core::port::{self, Endpoint};
use decisions_core::roadmap::grouping::{
    GroupingWorld, apply, build_input, check_start, sent_problems,
};
use decisions_core::roadmap::{GroupingError, GroupingRun};

use super::roadmap::Book;
use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed, Numbered};

fn held_run(ctx: &Ctx<'_>, id: &GroupingRunId) -> Run<GroupingRun> {
    rows::grouping_run(ctx.conn, id)?.ok_or_else(|| GroupingError::NoSuchRun(id.clone()).into())
}

impl Register {
    /// Takes a run of the automatic grouping for the calling computer.
    ///
    /// Core decides whether one may start now: never while another is in
    /// flight, at most once every 20 hours by itself, and once an hour
    /// when a person asks. A run whose computer went away is given up
    /// first. The answer holds everything the thread is given: the
    /// roadmap as it stands, and what is in no epic, built from what the
    /// app sent and from this register's own open decisions, questions
    /// and expectations.
    ///
    /// A claim made again with the key of an earlier one is answered with
    /// the run that claim got and what its thread is given, while core
    /// says the caller's computer still holds that run
    /// (`check_claimed_again`). Nothing new is recorded for it. So a
    /// computer that lost the answer to its claim asks again instead of
    /// leaving the run with no thread.
    pub fn claim_grouping(
        &self,
        caller: &Caller,
        request: ClaimGroupingRequest,
        now: DateTime<Utc>,
    ) -> Result<ClaimGroupingResponse, ApiError> {
        caller.gate(port::ClaimGrouping::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let (device, computer) = caller.computer()?;
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::Grouping(id)) => {
                    let run = held_run(ctx, &id)?;
                    run.check_claimed_again(device, now)?;
                    return Ok(ClaimGroupingResponse {
                        run: run.id,
                        lease_until: run.claim.expires_at,
                        input: run.input,
                    });
                }
                Some(_) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed something else. Use a new key for a \
                         grouping run.",
                    ));
                }
                None => {}
            }
            let problems = sent_problems(&request.candidates);
            if !problems.is_empty() {
                return Err(ApiError::invalid(problems).into());
            }
            let mut latest = rows::latest_grouping_run(ctx.conn)?;
            check_start(latest.as_ref(), request.requested_by_person, now)?;
            let book = Book::load(ctx)?;
            let input = build_input(
                &GroupingWorld {
                    categories: &book.categories,
                    epics: &book.epics,
                    decisions: &ctx.world,
                    questions: &book.questions,
                    expectations: &book.expectations,
                },
                &request.candidates,
                request.untrusted_count,
                request.left_out_count,
            );
            let number = rows::next_number(ctx.conn, Numbered::GroupingRuns)?;
            let run = GroupingRun::start(
                ctx.new_id("g", number, GroupingRunId::parse)?,
                caller.login.clone(),
                device,
                computer,
                request.requested_by_person,
                input,
                now,
            )?;
            // Only once the new run is certain: a run whose computer went
            // away is over, so that its late report is refused.
            if let Some(gone) = latest.as_mut()
                && gone.give_up_if_expired(now)
            {
                rows::update_grouping_run(ctx.conn, gone)?;
            }
            rows::insert_grouping_run(ctx.conn, number, &run)?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::Grouping(run.id.clone()),
                now,
            )?;
            ctx.notify_roadmap(None)?;
            Ok(ClaimGroupingResponse {
                run: run.id,
                lease_until: run.claim.expires_at,
                input: run.input,
            })
        })
    }

    /// Hands in the report a run's thread returned. Only the computer
    /// that holds the run may.
    ///
    /// Core checks the report against the input the run was given: one it
    /// refuses changes nothing and leaves the run held, for its computer
    /// to fail. Otherwise core applies it as the machine, and everything
    /// it made or changed is stored in this one transaction. What a
    /// person holds or took out is skipped and counted, never changed.
    pub fn complete_grouping(
        &self,
        caller: &Caller,
        run: &GroupingRunId,
        request: CompleteGroupingRequest,
        now: DateTime<Utc>,
    ) -> Result<GroupingResponse, ApiError> {
        caller.gate(port::CompleteGrouping::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut held = held_run(ctx, run)?;
            let steps = held.accept(device, &request.report, &request.model)?;
            let mut categories = rows::categories(ctx.conn)?;
            let mut epics = rows::load_epics(ctx.conn)?;
            let first = rows::next_number(ctx.conn, Numbered::Epics)?;
            let applied = apply(
                &steps,
                &mut categories,
                &mut epics,
                first,
                request.report.left_alone,
                now,
            );
            for category in &categories {
                if applied.outcome.categories_made.contains(&category.name) {
                    rows::put_category(ctx.conn, category)?;
                }
            }
            for epic in &epics {
                if applied.outcome.epics_made.contains(&epic.id) {
                    rows::insert_epic(ctx.conn, epic.id.number(), epic)?;
                } else if applied.changed.contains(&epic.id) {
                    rows::update_epic(ctx.conn, epic)?;
                }
            }
            held.finish(
                device,
                applied.outcome,
                request.report.kept_notes(),
                request.thread,
                &request.model,
                now,
            )?;
            rows::update_grouping_run(ctx.conn, &held)?;
            ctx.notify_roadmap(None)?;
            Ok(GroupingResponse {
                grouping: LastGrouping::of(&held, now),
            })
        })
    }

    /// Records that a run was tried and did not work. Only the computer
    /// that holds the run may. Nothing of the roadmap changes. Whether
    /// the run counts as one that never had a thread is core's to say,
    /// from what the computer reports.
    pub fn fail_grouping(
        &self,
        caller: &Caller,
        run: &GroupingRunId,
        request: FailGroupingRequest,
        now: DateTime<Utc>,
    ) -> Result<GroupingResponse, ApiError> {
        caller.gate(port::FailGrouping::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut held = held_run(ctx, run)?;
            if request.no_thread {
                held.fail_unstarted(device, &request.error, now)?;
            } else {
                held.fail(device, &request.error, request.thread, now)?;
            }
            rows::update_grouping_run(ctx.conn, &held)?;
            ctx.notify_roadmap(None)?;
            Ok(GroupingResponse {
                grouping: LastGrouping::of(&held, now),
            })
        })
    }
}
