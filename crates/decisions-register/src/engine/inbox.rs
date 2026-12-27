//! Calls about the inbox: drafts a sweeper found, for a person to confirm
//! into a decision or dismiss.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, ConfirmDraftRequest, ConfirmDraftResponse, DismissDraftRequest, DraftFilter,
    DraftResponse, FileDraftRequest, FileDraftResponse, ListDraftsQuery, Page,
};
use decisions_core::decision::Actor;
use decisions_core::ids::{DecisionId, DraftId, StoreKind};
use decisions_core::inbox::{DraftSettled, DraftState, InboxDraft, draft_problems};
use decisions_core::limits::{MAX_SHORT_REASON_CHARS, chars, page_size};
use decisions_core::port::{self, Endpoint};
use decisions_core::validate::store_problem;
use rusqlite::Connection;

use super::{Caller, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed, Numbered};
use crate::text::Cursor;

/// The caller's own draft, or "not found": nobody learns that another
/// person's draft exists.
fn own_draft(conn: &Connection, id: &DraftId, caller: &Caller) -> Run<InboxDraft> {
    rows::draft(conn, id)?
        .filter(|draft| draft.owner == caller.login)
        .ok_or_else(|| Fail::not_found(format!("draft {id}")))
}

impl Register {
    /// Puts a draft in the caller's inbox. A retry with the same key
    /// answers with the first draft. A draft is refused by the store its
    /// decision could not live in, so the text of a local decision
    /// never reaches the team's service, not even as a draft.
    pub fn file_draft(
        &self,
        caller: &Caller,
        request: FileDraftRequest,
        now: DateTime<Utc>,
    ) -> Result<FileDraftResponse, ApiError> {
        caller.gate(port::FileDraft::NAME)?;
        self.write(caller, now, |ctx| {
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::Draft(id)) => {
                    return Ok(FileDraftResponse {
                        draft: own_draft(ctx.conn, &id, caller)?,
                        already_existed: true,
                    });
                }
                Some(Filed::Decision(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed a decision. Use a new key for a draft.",
                    ));
                }
                Some(Filed::Expectation(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed an expectation. Use a new key for a draft.",
                    ));
                }
                Some(Filed::Question(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already asked a question. Use a new key for a draft.",
                    ));
                }
                Some(Filed::Epic(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already made an epic. Use a new key for a draft.",
                    ));
                }
                Some(Filed::Grouping(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already claimed a grouping run. Use a new key for a draft.",
                    ));
                }
                Some(Filed::Meeting(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already handed in a meeting. Use a new key for a draft.",
                    ));
                }
                Some(Filed::RoadmapRun(_)) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already claimed a roadmap run. Use a new key for a draft.",
                    ));
                }
                None => {}
            }
            let mut problems = draft_problems(&request.filing, &request.quote);
            let any_id = match ctx.kind {
                StoreKind::Service => DecisionId::service(1),
                StoreKind::Local => DecisionId::local(1),
            };
            if let Some(mut problem) = store_problem(&any_id, request.filing.visibility) {
                problem.field = "filing.visibility".to_owned();
                problems.push(problem);
            }
            if !problems.is_empty() {
                return Err(ApiError::invalid(problems).into());
            }
            let number = rows::next_number(ctx.conn, Numbered::Drafts)?;
            let draft = InboxDraft {
                id: ctx.new_id("i", number, DraftId::parse)?,
                filing: request.filing,
                source_thread: request.source_thread,
                quote: request.quote,
                owner: caller.login.clone(),
                found_at: now,
                state: DraftState::New,
            };
            rows::insert_draft(ctx.conn, number, &draft)?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::Draft(draft.id.clone()),
                now,
            )?;
            ctx.notify_inbox(&draft.id, &caller.login)?;
            Ok(FileDraftResponse {
                draft,
                already_existed: false,
            })
        })
    }

    /// Lists the caller's own drafts in one state (new ones when not
    /// said), newest first, a page at a time.
    pub fn list_drafts(
        &self,
        caller: &Caller,
        query: ListDraftsQuery,
    ) -> Result<Page<InboxDraft>, ApiError> {
        caller.gate(port::ListDrafts::NAME)?;
        self.plain_read(|conn| {
            let limit = page_size(query.limit) as usize;
            let before = match query.cursor.as_deref().map(Cursor::decode).transpose()? {
                None => None,
                Some(Cursor::Below(number)) => Some(number),
                Some(_) => return Err(Cursor::refused()),
            };
            let state = match query.state.unwrap_or_default() {
                DraftFilter::New => "new",
                DraftFilter::Confirmed => "confirmed",
                DraftFilter::Dismissed => "dismissed",
            };
            let mut rows = rows::drafts_of(conn, &caller.login, state, before, limit + 1)?;
            let more = rows.len() > limit;
            rows.truncate(limit);
            let next_cursor = match rows.last() {
                Some((number, _)) if more => Some(Cursor::Below(*number).encode()),
                _ => None,
            };
            Ok(Page {
                items: rows.into_iter().map(|(_, draft)| draft).collect(),
                next_cursor,
            })
        })
    }

    /// Confirms a draft: it is filed as a decision, exactly as a filing
    /// is, from the filing sent or else the draft's own proposal. The
    /// decision is filed by the caller, for the thread it was found in.
    pub fn confirm_draft(
        &self,
        caller: &Caller,
        draft: &DraftId,
        request: ConfirmDraftRequest,
        now: DateTime<Utc>,
    ) -> Result<ConfirmDraftResponse, ApiError> {
        caller.gate(port::ConfirmDraft::NAME)?;
        self.write(caller, now, |ctx| {
            let mut draft = own_draft(ctx.conn, draft, caller)?;
            if !draft.is_new() {
                return Err(DraftSettled.into());
            }
            let filing = request.filing.unwrap_or_else(|| draft.filing.clone());
            let filed_by = Actor::thread(caller.login.clone(), draft.source_thread.clone());
            let id = ctx.file(filed_by, filing)?;
            draft.confirm(id.clone(), now)?;
            rows::update_draft(ctx.conn, &draft)?;
            ctx.notify_inbox(&draft.id, &caller.login)?;
            Ok(ConfirmDraftResponse {
                decision: ctx.fresh_view(&id)?,
                draft,
            })
        })
    }

    /// Dismisses a draft, with the reason: it is kept as guidance for the
    /// next sweep.
    pub fn dismiss_draft(
        &self,
        caller: &Caller,
        draft: &DraftId,
        request: DismissDraftRequest,
        now: DateTime<Utc>,
    ) -> Result<DraftResponse, ApiError> {
        caller.gate(port::DismissDraft::NAME)?;
        self.write(caller, now, |ctx| {
            let mut draft = own_draft(ctx.conn, draft, caller)?;
            let reason = request.reason.trim();
            if reason.is_empty() {
                return Err(Fail::invalid(
                    "reason",
                    "Say why this is not a decision to file.",
                ));
            }
            if chars(reason) > MAX_SHORT_REASON_CHARS {
                return Err(Fail::invalid(
                    "reason",
                    format!(
                        "The reason is {} characters long; the most is {MAX_SHORT_REASON_CHARS}.",
                        chars(reason)
                    ),
                ));
            }
            draft.dismiss(reason, now)?;
            rows::update_draft(ctx.conn, &draft)?;
            ctx.notify_inbox(&draft.id, &caller.login)?;
            Ok(DraftResponse { draft })
        })
    }
}
