//! Calls about expectations and the teams they can be of.
//!
//! Every rule is core's: who may file what ([`NewExpectation::problems`]),
//! who may make which move ([`Expectation::apply`]) and how a chain is
//! traced ([`Tree`]). The engine looks up what those rules ask about (the
//! parent, the team, the cause an explanation names), stores what core
//! allowed and announces the change.
//!
//! Expectations live only in the team's register: one is always between
//! two parties, so a restricted store on one computer refuses these calls.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, Empty, ErrorCode, ExpectationResponse, ExpectationView, FileExpectationRequest,
    FileExpectationResponse, ListExpectationsQuery, MoveExpectationRequest, Page, PutTeamRequest,
    TeamResponse, TeamsResponse,
};
use decisions_core::expectation::{
    About, Cause, Expectation, FilingContext, MoveContext, NewExpectation, NewParty, Team, Trace,
    Tree,
};
use decisions_core::ids::{DecisionId, ExpectationId, Login, StoreKind, TeamName};
use decisions_core::limits::{MAX_TRACE_DEPTH, page_size};
use decisions_core::port::{self, Endpoint};
use decisions_core::validate::Problem;
use rusqlite::Connection;

use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed, Numbered};
use crate::text::Cursor;

fn find<'a>(all: &'a [Expectation], id: &ExpectationId) -> Run<&'a Expectation> {
    all.iter()
        .find(|expectation| &expectation.id == id)
        .ok_or_else(|| Fail::not_found(format!("expectation {id}")))
}

/// Refuses someone who could never answer: whoever an expectation is of
/// has to be on the list of people who may sign in.
pub(super) fn not_on_the_list(conn: &Connection, who: &Login, field: &str) -> Run<Option<Problem>> {
    if rows::person(conn, who)?.is_some() {
        return Ok(None);
    }
    Ok(Some(Problem::new(
        field,
        format!("{who} is not on the list of people who may sign in, so could never answer."),
    )))
}

/// Files an expectation by `by` within a call that is already writing:
/// looks up what core's rules ask about, checks the filing through them,
/// stores it and announces it. Used by `fileExpectation` and by the
/// confirmation of a meeting's draft.
pub(super) fn file_expectation_in(
    ctx: &mut Ctx<'_>,
    all: &[Expectation],
    by: &Login,
    filing: NewExpectation,
) -> Run<Expectation> {
    let now = ctx.now;
    let team = match &filing.expected_of {
        NewParty::Team { team } => rows::team(ctx.conn, team)?,
        NewParty::Person { .. } => None,
    };
    let parent = filing
        .parent
        .as_ref()
        .and_then(|parent| all.iter().find(|found| &found.id == parent));
    let context = FilingContext {
        parent,
        team: team.as_ref(),
    };
    let mut problems = filing.problems(by, &context, now);
    if let NewParty::Person { login } = &filing.expected_of
        && let Some(problem) = not_on_the_list(ctx.conn, login, "expectedOf")?
    {
        problems.push(problem);
    }
    if let Some(parent) = parent
        && Tree::new(all).depth(&parent.id) + 1 >= MAX_TRACE_DEPTH
    {
        problems.push(Problem::new(
            "parent",
            format!(
                "{} is already {} levels down. A chain of sub-expectations goes no \
                 deeper.",
                parent.id,
                MAX_TRACE_DEPTH - 1
            ),
        ));
    }
    for (index, about) in filing.about.iter().enumerate() {
        if let About::Decision { decision } = about
            && let Some(problem) = ctx.decision_problem(decision)
        {
            problems.push(Problem::new(format!("about[{index}]"), problem));
        }
    }
    if !problems.is_empty() {
        return Err(ApiError::invalid(problems).into());
    }
    let number = rows::next_number(ctx.conn, Numbered::Expectations)?;
    let expectation = Expectation::from_filing(
        filing,
        ExpectationId::numbered(number),
        by.clone(),
        &context,
        now,
    )
    .map_err(ApiError::invalid)?;
    rows::insert_expectation(ctx.conn, number, &expectation)?;
    ctx.notify_expectation(&expectation)?;
    Ok(expectation)
}

impl Register {
    /// Refuses a call about expectations on a restricted local register.
    fn team_only(&self) -> Result<(), ApiError> {
        match self.kind {
            StoreKind::Service => Ok(()),
            StoreKind::Local => Err(ApiError::new(
                ErrorCode::NotAllowed,
                "Expectations live in the team's register, not on one computer.",
            )),
        }
    }

    /// Files an expectation of another person or of a team. The caller is
    /// who expects it. A retry with the same key answers with the first
    /// one.
    pub fn file_expectation(
        &self,
        caller: &Caller,
        request: FileExpectationRequest,
        now: DateTime<Utc>,
    ) -> Result<FileExpectationResponse, ApiError> {
        caller.gate(port::FileExpectation::NAME)?;
        self.team_only()?;
        self.write(now, |ctx| {
            let mut all = rows::load_expectations(ctx.conn)?;
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::Expectation(id)) => {
                    let found = find(&all, &id)?;
                    return Ok(FileExpectationResponse {
                        expectation: ExpectationView::of(
                            found,
                            &Tree::new(&all),
                            &caller.login,
                            now,
                        ),
                        already_existed: true,
                    });
                }
                Some(_) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed something else. Use a new key for an \
                         expectation.",
                    ));
                }
                None => {}
            }
            let expectation = file_expectation_in(ctx, &all, &caller.login, request.expectation)?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::Expectation(expectation.id.clone()),
                now,
            )?;
            all.push(expectation);
            let filed = &all[all.len() - 1];
            Ok(FileExpectationResponse {
                expectation: ExpectationView::of(filed, &Tree::new(&all), &caller.login, now),
                already_existed: false,
            })
        })
    }

    /// Lists expectations, newest first, a page at a time. Everyone signed
    /// in can read every expectation.
    pub fn list_expectations(
        &self,
        caller: &Caller,
        query: ListExpectationsQuery,
        now: DateTime<Utc>,
    ) -> Result<Page<ExpectationView>, ApiError> {
        caller.gate(port::ListExpectations::NAME)?;
        self.team_only()?;
        self.plain_read(|conn| {
            let limit = page_size(query.limit) as usize;
            let before = match query.cursor.as_deref().map(Cursor::decode).transpose()? {
                None => u64::MAX,
                Some(Cursor::Below(number)) => number,
                Some(_) => return Err(Cursor::refused()),
            };
            let all = rows::load_expectations(conn)?;
            let tree = Tree::new(&all);
            let mut found: Vec<&Expectation> = all
                .iter()
                .rev()
                .filter(|expectation| expectation.id.number() < before)
                .filter(|expectation| query.allows(expectation))
                .take(limit + 1)
                .collect();
            let more = found.len() > limit;
            found.truncate(limit);
            let next_cursor = match found.last() {
                Some(last) if more => Some(Cursor::Below(last.id.number()).encode()),
                _ => None,
            };
            Ok(Page {
                items: found
                    .into_iter()
                    .map(|expectation| ExpectationView::of(expectation, &tree, &caller.login, now))
                    .collect(),
                next_cursor,
            })
        })
    }

    /// Reads one expectation.
    pub fn read_expectation(
        &self,
        caller: &Caller,
        id: &ExpectationId,
        now: DateTime<Utc>,
    ) -> Result<ExpectationResponse, ApiError> {
        caller.gate(port::ReadExpectation::NAME)?;
        self.team_only()?;
        self.plain_read(|conn| {
            let all = rows::load_expectations(conn)?;
            let found = find(&all, id)?;
            Ok(ExpectationResponse {
                expectation: ExpectationView::of(found, &Tree::new(&all), &caller.login, now),
            })
        })
    }

    /// Makes one move on an expectation, if the caller may make it now.
    pub fn move_expectation(
        &self,
        caller: &Caller,
        id: &ExpectationId,
        request: MoveExpectationRequest,
        now: DateTime<Utc>,
    ) -> Result<ExpectationResponse, ApiError> {
        caller.gate(port::MoveExpectation::NAME)?;
        self.team_only()?;
        self.write(now, |ctx| {
            let mut all = rows::load_expectations(ctx.conn)?;
            let at = all
                .iter()
                .position(|expectation| &expectation.id == id)
                .ok_or_else(|| Fail::not_found(format!("expectation {id}")))?;
            let mut moved = all[at].clone();
            let context = MoveContext {
                cause: match request.movement.cause() {
                    Some(Cause::Expectation { expectation }) => {
                        all.iter().find(|found| &found.id == expectation)
                    }
                    _ => None,
                },
                decision_exists: match request.movement.cause() {
                    Some(Cause::Decision { decision }) => ctx.decision_problem(decision).is_none(),
                    _ => false,
                },
            };
            moved.apply(
                request.movement,
                &caller.login,
                request.version,
                &context,
                now,
            )?;
            rows::update_expectation(ctx.conn, &moved)?;
            ctx.notify_expectation(&moved)?;
            all[at] = moved;
            Ok(ExpectationResponse {
                expectation: ExpectationView::of(&all[at], &Tree::new(&all), &caller.login, now),
            })
        })
    }

    /// Follows an expectation down its sub-expectations to why it is late
    /// or was not met.
    pub fn trace_expectation(
        &self,
        caller: &Caller,
        id: &ExpectationId,
        now: DateTime<Utc>,
    ) -> Result<Trace, ApiError> {
        caller.gate(port::TraceExpectation::NAME)?;
        self.team_only()?;
        self.plain_read(|conn| {
            let all = rows::load_expectations(conn)?;
            Tree::new(&all)
                .trace(id, now.date_naive())
                .ok_or_else(|| Fail::not_found(format!("expectation {id}")))
        })
    }

    /// Lists the teams an expectation can be of.
    pub fn list_teams(&self, caller: &Caller) -> Result<TeamsResponse, ApiError> {
        caller.gate(port::ListTeams::NAME)?;
        self.team_only()?;
        self.plain_read(|conn| {
            Ok(TeamsResponse {
                teams: rows::teams(conn)?,
            })
        })
    }

    /// Creates a team or replaces what it holds. Admins only. Its lead and
    /// its members have to be on the list of people who may sign in. An
    /// expectation already of the team keeps the person who answered for
    /// it when it was filed.
    pub fn put_team(
        &self,
        caller: &Caller,
        name: &TeamName,
        request: PutTeamRequest,
    ) -> Result<TeamResponse, ApiError> {
        caller.gate(port::PutTeam::NAME)?;
        self.team_only()?;
        self.plain_write(|conn| {
            caller.require_admin()?;
            let team = Team {
                name: name.clone(),
                title: request.title.trim().to_owned(),
                lead: request.lead,
                members: request.members,
            };
            let mut problems = team.problems();
            if let Some(problem) = not_on_the_list(conn, &team.lead, "lead")? {
                problems.push(problem);
            }
            for (index, member) in team.members.iter().enumerate() {
                if let Some(problem) = not_on_the_list(conn, member, &format!("members[{index}]"))?
                {
                    problems.push(problem);
                }
            }
            if !problems.is_empty() {
                return Err(ApiError::invalid(problems).into());
            }
            rows::put_team(conn, &team)?;
            Ok(TeamResponse { team })
        })
    }

    /// Removes a team. Admins only.
    pub fn remove_team(&self, caller: &Caller, name: &TeamName) -> Result<Empty, ApiError> {
        caller.gate(port::RemoveTeam::NAME)?;
        self.team_only()?;
        self.plain_write(|conn| {
            caller.require_admin()?;
            if rows::remove_team(conn, name)? {
                Ok(Empty {})
            } else {
                Err(Fail::not_found(format!("team named {name}")))
            }
        })
    }
}

impl Ctx<'_> {
    /// What is wrong with naming `decision` from an expectation or a
    /// question, if anything: it has to be a decision this register holds.
    pub(super) fn decision_problem(&self, decision: &DecisionId) -> Option<String> {
        if decision.store() != self.kind {
            return Some(format!(
                "{decision} is a restricted decision on one computer. Only a decision in the \
                 team's register can be named here."
            ));
        }
        if self.world.iter().any(|found| &found.id == decision) {
            None
        } else {
            Some(format!("There is no decision {decision}."))
        }
    }
}
