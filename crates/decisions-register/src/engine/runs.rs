//! Calls about runs of roadmap jobs, such as "What's left?": a person asks
//! for one about an epic or a category, reads them and stops one; a
//! computer of theirs takes it, hands in its thread's report, or says that
//! it failed.
//!
//! Every rule is core's (`decisions_core::roadmap::runs`): what may be
//! asked about and which repository its thread runs in (`scope_target`),
//! when a second run is not asked for (`open_run`), who may take, hand in,
//! fail and stop one, when one that waits or runs is given up, what its
//! thread is given (`build_input`) and what makes a report unusable. The
//! engine loads, asks core, stores what core allowed, and announces the
//! change (`ChangeEvent::RoadmapRun`).
//!
//! Like the rest of the roadmap this lives only in the team's register.
//! The register reads nothing from GitHub and starts no thread. Taking,
//! handing in and failing need a caller with a device; an agent's device
//! is refused every call but the two reads (core's table).

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, AskRoadmapRunRequest, AskRoadmapRunResponse, ClaimRoadmapRunRequest,
    ClaimRoadmapRunResponse, CompleteRoadmapRunRequest, FailRoadmapRunRequest,
    ListRoadmapRunsQuery, RoadmapRunResponse, RoadmapRunView, RoadmapRunsResponse, ScopeRuns,
};
use decisions_core::ids::RoadmapRunId;
use decisions_core::port::{self, Endpoint};
use decisions_core::roadmap::runs::whats_left::{RunWorld, build_input, scope_target};
use decisions_core::roadmap::runs::{
    RoadmapRun, RunError, RunInput, RunKind, last_answer, open_run,
};

use super::roadmap::Book;
use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed, Numbered};

fn held_run(conn: &rusqlite::Connection, id: &RoadmapRunId) -> Run<RoadmapRun> {
    rows::roadmap_run(conn, id)?.ok_or_else(|| RunError::NoSuchRun(id.clone()).into())
}

/// The input of a run of `kind` about `run`'s scope, built from the
/// register's records as they are now, with the last answer about the
/// same scope. `Err` is why it cannot be built: the scope is gone.
fn input_for(
    ctx: &Ctx<'_>,
    book: &Book,
    run: &RoadmapRun,
    runs: &[RoadmapRun],
) -> Result<RunInput, RunError> {
    let world = RunWorld {
        categories: &book.categories,
        epics: &book.epics,
        decisions: &ctx.world,
        questions: &book.questions,
        expectations: &book.expectations,
    };
    match run.kind {
        RunKind::WhatsLeft => {
            let previous = last_answer(runs, run.kind, &run.scope);
            build_input(&world, &run.scope, &run.repo, previous).map(RunInput::WhatsLeft)
        }
    }
}

impl Register {
    /// Asks for a run about one epic or one category, for a computer of
    /// the caller's to run. Core says what may be asked about and which
    /// repository its thread runs in. While a run of the same kind about
    /// the same scope waits or runs, that run is the answer and nothing
    /// is stored. A run that waited too long, or whose computer went
    /// away, is given up first.
    pub fn ask_roadmap_run(
        &self,
        caller: &Caller,
        request: AskRoadmapRunRequest,
        now: DateTime<Utc>,
    ) -> Result<AskRoadmapRunResponse, ApiError> {
        caller.gate(port::AskRoadmapRun::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write(now, |ctx| {
            let mut runs = rows::load_roadmap_runs(ctx.conn)?;
            if let Some(open) = open_run(&runs, request.kind, &request.scope, now) {
                return Ok(AskRoadmapRunResponse {
                    run: RoadmapRunView::of(open, now),
                    already: true,
                });
            }
            for run in runs
                .iter_mut()
                .filter(|run| run.kind == request.kind && run.scope == request.scope)
            {
                if run.give_up_if_expired(now) {
                    rows::update_roadmap_run(ctx.conn, run)?;
                    ctx.notify_roadmap_run(&run.id)?;
                }
            }
            let book = Book::load(ctx)?;
            let world = RunWorld {
                categories: &book.categories,
                epics: &book.epics,
                decisions: &ctx.world,
                questions: &book.questions,
                expectations: &book.expectations,
            };
            let (title, repo) = scope_target(&world, &request.scope)?;
            let number = rows::next_number(ctx.conn, Numbered::RoadmapRuns)?;
            let run = RoadmapRun::ask(
                ctx.new_id("run", number, RoadmapRunId::parse)?,
                request.kind,
                request.scope,
                title,
                repo,
                &caller.login,
                now,
            );
            rows::insert_roadmap_run(ctx.conn, number, &run)?;
            ctx.notify_roadmap_run(&run.id)?;
            Ok(AskRoadmapRunResponse {
                run: RoadmapRunView::of(&run, now),
                already: false,
            })
        })
    }

    /// Lists runs: the latest of each kind and scope the query asks about,
    /// with the last answer beside it (core's `ScopeRuns::list`). Anyone
    /// signed in may read them, an agent's device too.
    pub fn list_roadmap_runs(
        &self,
        caller: &Caller,
        query: ListRoadmapRunsQuery,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRunsResponse, ApiError> {
        caller.gate(port::ListRoadmapRuns::NAME)?;
        self.roadmap_is_the_teams()?;
        self.plain_read(|conn| {
            let runs = rows::load_roadmap_runs(conn)?;
            Ok(RoadmapRunsResponse {
                scopes: ScopeRuns::list(&runs, &query, &caller.login, now),
            })
        })
    }

    /// Reads one run. Anyone signed in may.
    pub fn read_roadmap_run(
        &self,
        caller: &Caller,
        id: &RoadmapRunId,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRunResponse, ApiError> {
        caller.gate(port::ReadRoadmapRun::NAME)?;
        self.roadmap_is_the_teams()?;
        self.plain_read(|conn| {
            let run = held_run(conn, id)?;
            Ok(RoadmapRunResponse {
                run: RoadmapRunView::of(&run, now),
            })
        })
    }

    /// Takes a run that waits, for the calling computer: only a computer
    /// of the person it is for. The answer holds everything its thread is
    /// given, built here from the register's records.
    ///
    /// A claim made again with the key of an earlier one is answered with
    /// the run that claim got and what its thread is given, while core
    /// says the caller's computer still holds it. Nothing new is recorded.
    ///
    /// When what the thread is given cannot be built any more (the
    /// category was removed, or holds no open epic now), the run fails
    /// with that sentence, which is kept, and the claim is refused with
    /// it: no computer tries it again.
    pub fn claim_roadmap_run(
        &self,
        caller: &Caller,
        id: &RoadmapRunId,
        request: ClaimRoadmapRunRequest,
        now: DateTime<Utc>,
    ) -> Result<ClaimRoadmapRunResponse, ApiError> {
        caller.gate(port::ClaimRoadmapRun::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write(now, |ctx| {
            let (device, computer) = caller.computer()?;
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::RoadmapRun(earlier)) if &earlier == id => {
                    let run = held_run(ctx.conn, id)?;
                    run.check_claimed_again(device, now)?;
                    let (Some(input), Some(claim)) = (run.input.clone(), run.claim.clone()) else {
                        return Err(RunError::Finished.into());
                    };
                    return Ok(Ok(ClaimRoadmapRunResponse {
                        run: RoadmapRunView::of(&run, now),
                        input,
                        lease_until: claim.expires_at,
                    }));
                }
                Some(_) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already been used for something else. Use a new key for \
                         this claim.",
                    ));
                }
                None => {}
            }
            let mut run = held_run(ctx.conn, id)?;
            if run.give_up_if_expired(now) {
                rows::update_roadmap_run(ctx.conn, &run)?;
                ctx.notify_roadmap_run(&run.id)?;
                return Ok(Err(ApiError::from(RunError::Finished)));
            }
            run.check_claim(&caller.login, now)?;
            let runs = rows::load_roadmap_runs(ctx.conn)?;
            let book = Book::load(ctx)?;
            let input = match input_for(ctx, &book, &run, &runs) {
                Ok(input) => input,
                Err(gone) => {
                    let refusal = ApiError::from(gone);
                    run.fail_unclaimable(&refusal.message, now);
                    rows::update_roadmap_run(ctx.conn, &run)?;
                    ctx.notify_roadmap_run(&run.id)?;
                    return Ok(Err(refusal));
                }
            };
            run.claim(&caller.login, device, computer, input.clone(), now)?;
            rows::update_roadmap_run(ctx.conn, &run)?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::RoadmapRun(run.id.clone()),
                now,
            )?;
            ctx.notify_roadmap_run(&run.id)?;
            let lease_until = run.claim.as_ref().map_or(now, |claim| claim.expires_at);
            Ok(Ok(ClaimRoadmapRunResponse {
                run: RoadmapRunView::of(&run, now),
                input,
                lease_until,
            }))
        })?
    }

    /// Hands in the report a run's thread returned. Only the computer
    /// that holds the run may. Core checks it against the input the run
    /// was given: one it refuses changes nothing and leaves the run held,
    /// for its computer to fail. A run that was stopped, or given up,
    /// takes nothing.
    pub fn complete_roadmap_run(
        &self,
        caller: &Caller,
        id: &RoadmapRunId,
        request: CompleteRoadmapRunRequest,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRunResponse, ApiError> {
        caller.gate(port::CompleteRoadmapRun::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write(now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut run = held_run(ctx.conn, id)?;
            let answer = run.accept(device, &request.report, &request.model)?;
            run.finish(device, answer, request.thread, &request.model, now)?;
            rows::update_roadmap_run(ctx.conn, &run)?;
            ctx.notify_roadmap_run(&run.id)?;
            Ok(RoadmapRunResponse {
                run: RoadmapRunView::of(&run, now),
            })
        })
    }

    /// Records that a run was tried and did not work. Only the computer
    /// that holds the run may.
    pub fn fail_roadmap_run(
        &self,
        caller: &Caller,
        id: &RoadmapRunId,
        request: FailRoadmapRunRequest,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRunResponse, ApiError> {
        caller.gate(port::FailRoadmapRun::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write(now, |ctx| {
            let (device, _) = caller.computer()?;
            let mut run = held_run(ctx.conn, id)?;
            run.fail(device, &request.error, request.thread, now)?;
            rows::update_roadmap_run(ctx.conn, &run)?;
            ctx.notify_roadmap_run(&run.id)?;
            Ok(RoadmapRunResponse {
                run: RoadmapRunView::of(&run, now),
            })
        })
    }

    /// Stops a run that waits or runs. Only the person who asked for it
    /// may, from any device. Its computer then starts and sends nothing
    /// more for it, and whatever it hands in is refused.
    pub fn stop_roadmap_run(
        &self,
        caller: &Caller,
        id: &RoadmapRunId,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRunResponse, ApiError> {
        caller.gate(port::StopRoadmapRun::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write(now, |ctx| {
            let mut run = held_run(ctx.conn, id)?;
            if run.give_up_if_expired(now) {
                rows::update_roadmap_run(ctx.conn, &run)?;
                ctx.notify_roadmap_run(&run.id)?;
                return Ok(Err(ApiError::from(RunError::Finished)));
            }
            run.stop(&caller.login, now)?;
            rows::update_roadmap_run(ctx.conn, &run)?;
            ctx.notify_roadmap_run(&run.id)?;
            Ok(Ok(RoadmapRunResponse {
                run: RoadmapRunView::of(&run, now),
            }))
        })?
    }
}
