//! Calls about decisions themselves: filing, finding, reading, editing,
//! commenting and closing.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use decisions_core::action::{Action, ActionKind, ActionState};
use decisions_core::agent::check_changes;
use decisions_core::api::{
    AddCommentRequest, AddLinkRequest, AddLinkResponse, AddOptionRequest, ApiError, ChangeKind,
    ChangeTypeRequest, CommentResponse, DecisionResponse, DecisionView, DeferRequest,
    EditOptionRequest, ErrorCode, FileDecisionRequest, FileDecisionResponse, FindDecisionsQuery,
    FindDecisionsResponse, ListDecisionsQuery, ListOrder, NotADecisionRequest, Page,
    ReplaceRequest, ResumeRequest, UpdateDecisionRequest, VersionQuery, WithdrawRequest,
};
use decisions_core::decision::{Actor, ClosedByAgent, Decision, MovedByAgent};
use decisions_core::edit::{FieldChange, RuleError};
use decisions_core::event::{CommentKind, Event, EventKind};
use decisions_core::ids::{DecisionId, LinkId, OptionId, StoreKind, ThreadId};
use decisions_core::job::GradingJob;
use decisions_core::limits::{
    DEFAULT_FIND_LIMIT, MAX_COMMENT_CHARS, MAX_PAGE_SIZE, MAX_SEARCH_CHARS, MAX_SHORT_REASON_CHARS,
    chars, page_size,
};
use decisions_core::link::LinkTarget;
use decisions_core::port::{self, Endpoint};
use decisions_core::status::{DeferUntil, ResumeStatus, Status, check_transition};
use decisions_core::validate::Problem;

use super::{Caller, Ctx, Register, TickReport};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed};
use crate::text::{self, Cursor};

/// Refuses a reason that is longer than a short reason may be.
fn check_reason(reason: Option<&str>) -> Run<()> {
    match reason {
        Some(reason) if chars(reason) > MAX_SHORT_REASON_CHARS => Err(Fail::invalid(
            "reason",
            format!(
                "The reason is {} characters long; the most is {MAX_SHORT_REASON_CHARS}.",
                chars(reason)
            ),
        )),
        _ => Ok(()),
    }
}

/// The numbers of the decisions whose text has every word of `text`, or
/// `None` when no text was given.
fn matching(ctx: &Ctx<'_>, text: Option<&str>) -> Run<Option<HashSet<u64>>> {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    check_search(text)?;
    Ok(Some(match text::fts_query(text, true) {
        Some(query) => rows::search(ctx.conn, &query)?.into_iter().collect(),
        None => HashSet::new(),
    }))
}

fn check_search(text: &str) -> Run<()> {
    if chars(text) > MAX_SEARCH_CHARS {
        return Err(Fail::invalid(
            "text",
            format!(
                "The search text is {} characters long; the most is {MAX_SEARCH_CHARS}.",
                chars(text)
            ),
        ));
    }
    Ok(())
}

impl Register {
    /// Files a decision. It gets the next id of this store, a "filed" line
    /// of history, and goes straight to its decider. Nothing grades it until
    /// someone asks. A retry with the same key answers with the first
    /// decision and `already_existed` set.
    ///
    /// A copy that an agent moves here from its person's computer
    /// (`request.moved`) is marked so. The fact and the device come from the
    /// caller, whatever the request says; from any other device there is no
    /// mark.
    pub fn file_decision(
        &self,
        caller: &Caller,
        request: FileDecisionRequest,
        now: DateTime<Utc>,
    ) -> Result<FileDecisionResponse, ApiError> {
        caller.gate(port::FileDecision::NAME)?;
        self.write(caller, now, |ctx| {
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::Decision(id)) => {
                    return Ok(FileDecisionResponse {
                        decision: ctx.fresh_view(&id)?,
                        already_existed: true,
                    });
                }
                Some(Filed::Draft(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed a draft. Use a new key for a decision.",
                    ));
                }
                Some(Filed::Expectation(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed an expectation. Use a new key for a decision.",
                    ));
                }
                Some(Filed::Question(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already asked a question. Use a new key for a decision.",
                    ));
                }
                Some(Filed::Epic(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already made an epic. Use a new key for a decision.",
                    ));
                }
                Some(Filed::Grouping(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already claimed a grouping run. Use a new key for a decision.",
                    ));
                }
                Some(Filed::Meeting(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already handed in a meeting. Use a new key for a decision.",
                    ));
                }
                Some(Filed::RoadmapRun(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already claimed a roadmap run. Use a new key for a decision.",
                    ));
                }
                None => {}
            }
            let filed_by = Actor {
                login: caller.login.clone(),
                thread: request.thread,
            };
            let moved = match request.moved {
                Some(moved) => {
                    moved.check(ctx.kind)?;
                    caller.is_agent().then(|| MovedByAgent {
                        from: moved.from,
                        computer: caller.computer.clone(),
                        thread: moved.thread,
                    })
                }
                None => None,
            };
            let id = ctx.file_moved(filed_by, request.filing, moved)?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::Decision(id.clone()),
                now,
            )?;
            Ok(FileDecisionResponse {
                decision: ctx.fresh_view(&id)?,
                already_existed: false,
            })
        })
    }

    /// Looks for decisions like one about to be filed: any of the words,
    /// best match first.
    pub fn find_decisions(
        &self,
        caller: &Caller,
        query: FindDecisionsQuery,
        now: DateTime<Utc>,
    ) -> Result<FindDecisionsResponse, ApiError> {
        caller.gate(port::FindDecisions::NAME)?;
        self.read(caller, now, |ctx| {
            let text = query.text.trim();
            check_search(text)?;
            let Some(search) = text::fts_query(text, false) else {
                return Err(Fail::invalid("text", "Give at least one word to look for."));
            };
            let limit = query
                .limit
                .unwrap_or(DEFAULT_FIND_LIMIT)
                .clamp(1, MAX_PAGE_SIZE) as usize;
            let include_closed = query.include_closed.unwrap_or(true);
            let index = ctx.index();
            let decisions = rows::search(ctx.conn, &search)?
                .into_iter()
                .filter_map(|number| ctx.world.iter().find(|d| d.id.number() == number))
                .filter(|d| query.project.is_none() || d.project == query.project)
                .filter(|d| query.decider.as_ref().is_none_or(|who| d.is_decider(who)))
                .filter(|d| include_closed || d.is_open())
                .take(limit)
                .map(|d| DecisionView::of(d, &index, now))
                .collect();
            Ok(FindDecisionsResponse { decisions })
        })
    }

    /// Lists decisions, a page at a time, in importance order (the order
    /// of "Needs me"), most recently changed first, or what frees the most
    /// first (core's [`ListOrder::compare`]).
    pub fn list_decisions(
        &self,
        caller: &Caller,
        query: ListDecisionsQuery,
        now: DateTime<Utc>,
    ) -> Result<Page<DecisionView>, ApiError> {
        caller.gate(port::ListDecisions::NAME)?;
        self.read(caller, now, |ctx| {
            let limit = page_size(query.limit) as usize;
            let order = query.order.unwrap_or_default();
            let cursor = query.cursor.as_deref().map(Cursor::decode).transpose()?;
            let with_text = matching(ctx, query.text.as_deref())?;
            let index = ctx.index();
            let picked: Vec<&Decision> = ctx
                .world
                .iter()
                .filter(|d| query.decider.as_ref().is_none_or(|who| d.is_decider(who)))
                .filter(|d| {
                    query
                        .waits_on
                        .as_ref()
                        .is_none_or(|who| d.waits_on().contains(&who))
                })
                .filter(|d| {
                    query
                        .status
                        .as_ref()
                        .is_none_or(|status| status.allows(d.status.kind()))
                })
                .filter(|d| query.project.is_none() || d.project == query.project)
                .filter(|d| {
                    with_text
                        .as_ref()
                        .is_none_or(|numbers| numbers.contains(&d.id.number()))
                })
                .collect();
            let ordered: Vec<&Decision> = match order {
                ListOrder::Importance => index
                    .in_order(picked.iter().map(|d| &d.id), now)
                    .into_iter()
                    .map(|ranked| ranked.decision)
                    .collect(),
                ListOrder::Recent => {
                    let mut recent = picked;
                    recent.sort_by(|a, b| {
                        (b.updated_at, b.id.number()).cmp(&(a.updated_at, a.id.number()))
                    });
                    recent
                }
                ListOrder::Frees => {
                    let mut viewed: Vec<(DecisionView, &Decision)> = picked
                        .into_iter()
                        .map(|d| (DecisionView::of(d, &index, now), d))
                        .collect();
                    viewed.sort_by(|a, b| ListOrder::Frees.compare(&a.0, &b.0));
                    viewed.into_iter().map(|(_, d)| d).collect()
                }
            };
            let start = match (cursor, order) {
                (None, _) => 0,
                (Some(Cursor::Importance { after, offset }), ListOrder::Importance)
                | (Some(Cursor::Frees { after, offset }), ListOrder::Frees) => ordered
                    .iter()
                    .position(|d| d.id.as_str() == after)
                    .map_or_else(
                        || usize::try_from(offset).unwrap_or(usize::MAX),
                        |position| position + 1,
                    ),
                (Some(Cursor::Recent { at, number }), ListOrder::Recent) => {
                    let below = (rows::parse_ts(&at).map_err(|_| Cursor::refused())?, number);
                    ordered
                        .iter()
                        .position(|d| (d.updated_at, d.id.number()) < below)
                        .unwrap_or(ordered.len())
                }
                (Some(_), _) => return Err(Cursor::refused()),
            };
            let start = start.min(ordered.len());
            let page = &ordered[start..(start + limit).min(ordered.len())];
            let next_cursor = match page.last() {
                Some(last) if start + page.len() < ordered.len() => Some(
                    match order {
                        ListOrder::Importance => Cursor::Importance {
                            after: last.id.to_string(),
                            offset: (start + page.len()) as u64,
                        },
                        ListOrder::Frees => Cursor::Frees {
                            after: last.id.to_string(),
                            offset: (start + page.len()) as u64,
                        },
                        ListOrder::Recent => Cursor::Recent {
                            at: rows::ts(last.updated_at),
                            number: last.id.number(),
                        },
                    }
                    .encode(),
                ),
                _ => None,
            };
            Ok(Page {
                items: page
                    .iter()
                    .map(|d| DecisionView::of(d, &index, now))
                    .collect(),
                next_cursor,
            })
        })
    }

    /// Reads one decision.
    pub fn read_decision(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::ReadDecision::NAME)?;
        self.read(caller, now, |ctx| {
            Ok(DecisionResponse {
                decision: ctx.view(decision)?,
            })
        })
    }

    /// Changes fields of a decision.
    pub fn update_decision(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: UpdateDecisionRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::UpdateDecision::NAME)?;
        // An agent's device may make this call in part: the decider and the
        // importance set by hand stay a person's to change.
        check_changes(caller.kind, &request.changes)?;
        self.write(caller, now, |ctx| {
            let mut changed = ctx.find(decision)?.clone();
            changed.check_version(request.expected_version)?;
            for change in &request.changes {
                if let FieldChange::Decider(next) = change
                    && let Some(problem) = ctx.decider_problem(next, "changes")?
                {
                    return Err(ApiError::invalid(vec![problem]).into());
                }
            }
            changed.apply_changes(&request.changes, &caller.login, now)?;
            if request
                .changes
                .iter()
                .any(|change| matches!(change, FieldChange::LinkedDecisions(_)))
            {
                ctx.check_names(&changed)?;
            }
            ctx.put(changed)?;
            let mut fields: Vec<&str> = Vec::new();
            for change in &request.changes {
                if !fields.contains(&change.label()) {
                    fields.push(change.label());
                }
            }
            let actor = caller.actor();
            ctx.history(decision, ChangeKind::Edited, |event| {
                Event::updated(event, decision, actor.clone(), now, &fields)
            })?;
            ctx.settle_open(decision, &actor)?;
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }

    /// Adds an option. Anyone signed in may propose one while the decision
    /// is open. A graded decision is then graded again.
    pub fn add_option(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: AddOptionRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::AddOption::NAME)?;
        let option = request.option.id.clone();
        self.edit_options(
            caller,
            decision,
            request.expected_version,
            now,
            "Added",
            &option,
            |d| d.add_option(request.option, &caller.login, now),
        )
    }

    /// Replaces an option. Its id must be the one in the path.
    pub fn edit_option(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        option: &OptionId,
        request: EditOptionRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::EditOption::NAME)?;
        if &request.option.id != option {
            return Err(ApiError::invalid(vec![Problem::new(
                "option.id",
                format!(
                    "The option sent is {}, but the path names option {option}.",
                    request.option.id
                ),
            )]));
        }
        self.edit_options(
            caller,
            decision,
            request.expected_version,
            now,
            "Edited",
            option,
            |d| d.edit_option(request.option, &caller.login, now),
        )
    }

    /// Removes an option.
    pub fn remove_option(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        option: &OptionId,
        query: VersionQuery,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::RemoveOption::NAME)?;
        self.edit_options(
            caller,
            decision,
            query.expected_version,
            now,
            "Removed",
            option,
            |d| d.remove_option(option, &caller.login, now),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn edit_options(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        expected_version: u64,
        now: DateTime<Utc>,
        what: &str,
        option: &OptionId,
        edit: impl FnOnce(&mut Decision) -> Result<(), RuleError>,
    ) -> Result<DecisionResponse, ApiError> {
        self.write(caller, now, |ctx| {
            let mut changed = ctx.find(decision)?.clone();
            changed.check_version(expected_version)?;
            edit(&mut changed)?;
            ctx.put(changed)?;
            let actor = caller.actor();
            ctx.history(decision, ChangeKind::Edited, |event| {
                Event::options_changed(event, decision, actor.clone(), now, what, option)
            })?;
            ctx.settle_open(decision, &actor)?;
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }

    /// Adds a link. Answers with the id it got.
    pub fn add_link(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: AddLinkRequest,
        now: DateTime<Utc>,
    ) -> Result<AddLinkResponse, ApiError> {
        caller.gate(port::AddLink::NAME)?;
        self.write(caller, now, |ctx| {
            let mut changed = ctx.find(decision)?.clone();
            changed.check_version(request.expected_version)?;
            let label = request.link.target.kind_label();
            let to_a_decision = matches!(request.link.target, LinkTarget::Decision { .. });
            let link = changed.add_link(request.link, &caller.login, now)?;
            if to_a_decision {
                ctx.check_names(&changed)?;
            }
            ctx.put(changed)?;
            let actor = caller.actor();
            ctx.history(decision, ChangeKind::Edited, |event| {
                Event::new(
                    event,
                    decision.clone(),
                    actor.clone(),
                    now,
                    EventKind::LinksChanged,
                    format!("Added link {link}, to a {label}."),
                )
            })?;
            ctx.finish_if_landed(decision, &actor)?;
            Ok(AddLinkResponse {
                decision: ctx.fresh_view(decision)?,
                link,
            })
        })
    }

    /// Removes a link.
    pub fn remove_link(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        link: &LinkId,
        query: VersionQuery,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::RemoveLink::NAME)?;
        self.write(caller, now, |ctx| {
            let mut changed = ctx.find(decision)?.clone();
            changed.check_version(query.expected_version)?;
            changed.remove_link(link, &caller.login, now)?;
            ctx.put(changed)?;
            let actor = caller.actor();
            ctx.history(decision, ChangeKind::Edited, |event| {
                Event::new(
                    event,
                    decision.clone(),
                    actor.clone(),
                    now,
                    EventKind::LinksChanged,
                    format!("Removed link {link}."),
                )
            })?;
            ctx.finish_if_landed(decision, &actor)?;
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }

    /// Comments on a decision. Anyone signed in may, in any status. The
    /// comment joins the decision's history; its version does not move.
    pub fn add_comment(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: AddCommentRequest,
        now: DateTime<Utc>,
    ) -> Result<CommentResponse, ApiError> {
        caller.gate(port::AddComment::NAME)?;
        self.write(caller, now, |ctx| {
            ctx.find(decision)?;
            let text = request.text.trim();
            if text.is_empty() {
                return Err(Fail::invalid("text", "The comment is empty."));
            }
            if chars(text) > MAX_COMMENT_CHARS {
                return Err(Fail::invalid(
                    "text",
                    format!(
                        "The comment is {} characters long; the most is {MAX_COMMENT_CHARS}.",
                        chars(text)
                    ),
                ));
            }
            // The question is the person's own: a thread does not put
            // questions to the grader in their name.
            if request.kind == CommentKind::Question && caller.is_agent() {
                return Err(Fail::refused(
                    ErrorCode::NotAllowed,
                    "Only a person asks the grader a question. An agent's tool can comment or reply.",
                ));
            }
            let actor = caller.actor();
            let event = ctx.history(decision, ChangeKind::Commented, |event| {
                Event::commented(event, decision, actor, now, text, request.kind)
            })?;
            Ok(CommentResponse { event })
        })
    }

    /// Puts a decision aside until a date or an event. Only its decider
    /// may.
    pub fn defer(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: DeferRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::Defer::NAME)?;
        self.write(caller, now, |ctx| {
            let held = ctx.find(decision)?;
            held.check_version(request.expected_version)?;
            let to = match held.status.deferred(request.until.clone()) {
                Some(to) => to,
                None => {
                    // Not a status that can be put aside: core words why.
                    check_transition(
                        &held.status,
                        &Status::Deferred {
                            until: request.until,
                            return_to: ResumeStatus::NeedsYou,
                        },
                    )?;
                    return Err(Fail::refused(
                        ErrorCode::InvalidTransition,
                        "The decision cannot be put aside now.",
                    ));
                }
            };
            ctx.move_status(decision, to, &caller.actor(), None)?;
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }

    /// Brings a deferred decision back. Only its decider may, and any
    /// colleague who was involved. It returns
    /// to the status it had, or to grading when its grading no longer
    /// holds.
    pub fn resume(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: ResumeRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::Resume::NAME)?;
        self.write(caller, now, |ctx| {
            ctx.find(decision)?
                .check_version(request.expected_version)?;
            ctx.bring_back(decision, &caller.actor(), None)?;
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }

    /// Withdraws a decision. Its decider or whoever filed it may. A caller
    /// on an agent's device is held to core's limits
    /// ([`Decision::close_by_agent`]), as for the two calls below.
    pub fn withdraw(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: WithdrawRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::Withdraw::NAME)?;
        self.close(
            caller,
            decision,
            request.expected_version,
            Status::Withdrawn,
            request.reason.as_deref(),
            request.thread,
            now,
        )
    }

    /// Says another decision took this one's place. Only its decider may.
    pub fn replace(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: ReplaceRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::Replace::NAME)?;
        self.close(
            caller,
            decision,
            request.expected_version,
            Status::Replaced { by: request.by },
            request.reason.as_deref(),
            request.thread,
            now,
        )
    }

    /// Marks a decision as one an agent should have taken itself. Only its
    /// decider may. The reason is kept in the history as guidance.
    pub fn mark_not_a_decision(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: NotADecisionRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::MarkNotADecision::NAME)?;
        self.close(
            caller,
            decision,
            request.expected_version,
            Status::NotADecision,
            request.reason.as_deref(),
            request.thread,
            now,
        )
    }

    /// Changes who can read a decision: the whole team, or its readers
    /// only. Only its decider may, on a device of their own.
    ///
    /// Made restricted, it is gone for everyone else at once: they are told
    /// that it changed, and a comment on GitHub that was planned and not
    /// posted yet is dropped. Shown to the whole team, what was written in
    /// its history while it was restricted stays with those who could read
    /// it then.
    pub fn change_decision_type(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        request: ChangeTypeRequest,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        caller.gate(port::ChangeDecisionType::NAME)?;
        self.write(caller, now, |ctx| {
            let mut changed = ctx.find(decision)?.clone();
            changed.check_version(request.expected_version)?;
            if !caller.knows_restricted {
                return Err(Fail::refused(
                    ErrorCode::NotAllowed,
                    "This program is too old to read a restricted decision, so it cannot make one. Update it first.",
                ));
            }
            changed.change_type(request.visibility, &caller.login, now)?;
            ctx.check_names(&changed)?;
            let id = changed.id.clone();
            let private = !changed.is_the_teams();
            for mut action in rows::work_of::<Action>(ctx.conn, &id)? {
                if private && matches!(action.kind, ActionKind::Comment { .. }) && !action.is_done()
                {
                    if matches!(&action.state, ActionState::Claimed { claim } if !claim.is_expired(now))
                    {
                        return Err(Fail::refused(
                            ErrorCode::InvalidTransition,
                            "Its answer is being posted on GitHub right now. Try again in a minute.",
                        ));
                    }
                    rows::delete_action(ctx.conn, &action.id)?;
                    continue;
                }
                action.decision = id.clone();
                rows::update_work(ctx.conn, &action)?;
            }
            for mut job in rows::work_of::<GradingJob>(ctx.conn, &id)? {
                job.decision = id.clone();
                rows::update_work(ctx.conn, &job)?;
            }
            ctx.put(changed)?;
            let actor = caller.actor();
            ctx.history(&id, ChangeKind::Edited, |event| {
                Event::type_changed(event, id.clone(), actor.clone(), now, request.visibility)
            })?;
            if private {
                ctx.announce_gone(&id)?;
                // The comment may have been all that was left of a confirmed
                // plan. With no action left, the decider confirms as usual.
                if !rows::work_of::<Action>(ctx.conn, &id)?.is_empty() {
                    ctx.carry_out_if_finished(&id, &actor)?;
                }
            }
            Ok(DecisionResponse {
                decision: ctx.fresh_view(&id)?,
            })
        })
    }

    /// Closes a decision. Whether an agent does it is read from the
    /// caller's device alone, whatever thread the request names: core then
    /// holds it to an agent's limits and marks the record.
    #[allow(clippy::too_many_arguments)]
    fn close(
        &self,
        caller: &Caller,
        decision: &DecisionId,
        expected_version: u64,
        mut to: Status,
        reason: Option<&str>,
        thread: Option<ThreadId>,
        now: DateTime<Utc>,
    ) -> Result<DecisionResponse, ApiError> {
        self.write(caller, now, |ctx| {
            check_reason(reason)?;
            let held = ctx.find(decision)?;
            held.check_version(expected_version)?;
            if !caller.is_agent() {
                // An agent always gives one, and closes none of these.
                held.check_close_reason(reason)?;
            }
            // A decision can only be replaced by one this store can see,
            // when it is one this store would hold.
            if let Status::Replaced { by } = &mut to
                && by.store() == ctx.kind
                && by != decision
            {
                // Written as it is now, so that core sees its type.
                *by = ctx.find(by)?.id.clone();
            }
            if caller.is_agent() {
                let agent = ClosedByAgent {
                    computer: caller.computer.clone(),
                    thread,
                    reason: reason.unwrap_or_default().to_owned(),
                };
                ctx.close_by_agent(decision, to, &caller.login, agent)?;
            } else {
                ctx.move_status(decision, to, &caller.actor(), reason)?;
            }
            Ok(DecisionResponse {
                decision: ctx.fresh_view(decision)?,
            })
        })
    }

    /// The periodic step a host runs, about once a minute: deferred
    /// decisions whose date has come are brought back, a decision still in
    /// draft or grading from before decisions went straight to their
    /// deciders is handed to its decider (a grading job it has still runs),
    /// and the level the
    /// rules give each decision is worked out again (a due date draws
    /// nearer as time passes). The drafts of a meeting left for too long
    /// expire, and what they held is erased. Nothing else expires here: a
    /// claim whose lease has run out is simply free for the next computer
    /// that asks.
    pub fn tick(&self, now: DateTime<Utc>) -> Result<TickReport, ApiError> {
        self.write_as_register(now, |ctx| {
            let due: Vec<(DecisionId, Actor)> = ctx
                .world
                .iter()
                .filter(|d| {
                    matches!(
                        &d.status,
                        Status::Deferred { until: DeferUntil::Date { at }, .. } if *at <= now
                    )
                })
                .map(|d| (d.id.clone(), Actor::person(d.decider.clone())))
                .collect();
            let mut report = TickReport::default();
            for (id, decider) in due {
                // The store brings it back as the decider, as core allows.
                ctx.bring_back(
                    &id,
                    &decider,
                    Some("The date it was put aside until has come."),
                )?;
                report.resumed.push(id);
            }
            let waiting: Vec<(DecisionId, Actor)> = ctx
                .world
                .iter()
                .filter(|d| matches!(d.status, Status::Draft | Status::Grading))
                .map(|d| (d.id.clone(), d.filed_by.clone()))
                .collect();
            for (id, filer) in waiting {
                ctx.hand_to_decider(&id, &filer)?;
                report.handed_over.push(id);
            }
            report.levels_changed = ctx.refresh_levels(true)?;
            if ctx.kind == StoreKind::Service {
                report.meetings_expired = ctx.expire_meetings()?;
            }
            Ok(report)
        })
    }
}

impl Ctx<'_> {
    /// Brings a deferred decision back to its decider. It is not graded
    /// again: a grading that went out of date while it was away shows as
    /// out of date until someone asks for another.
    fn bring_back(&mut self, id: &DecisionId, actor: &Actor, why: Option<&str>) -> Run<()> {
        if self.held(id)?.status.resumed().is_none() {
            return Err(Fail::refused(
                ErrorCode::InvalidTransition,
                "The decision is not put aside, so there is nothing to bring back.",
            ));
        }
        self.move_status(id, Status::NeedsYou, actor, why)
    }
}
