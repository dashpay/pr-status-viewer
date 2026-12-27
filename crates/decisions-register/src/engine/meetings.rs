//! Calls about meetings and the drafts a thread made of them.
//!
//! Every rule is core's: what a meeting handed in must hold
//! ([`Meeting::from_filing`]), how a draft is edited, confirmed, discarded
//! or expires ([`Meeting::edit`], [`Meeting::confirm`],
//! [`Meeting::discard`], [`Meeting::expire`]), and the filing a
//! confirmation makes ([`Meeting::filing_for`]), which is then filed
//! through the same steps as any decision, expectation or question.
//!
//! A meeting is its owner's alone: every call answers "not found" for
//! another person's meeting, so nobody learns one exists, and its changes
//! are announced to the owner only. Meetings live only in the team's
//! register, which keeps no meeting text: only the drafts, each erased
//! once it is settled.

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, ConfirmMeetingDraftRequest, ConfirmMeetingDraftResponse, DiscardMeetingDraftRequest,
    EditMeetingDraftRequest, ErrorCode, FileMeetingRequest, FileMeetingResponse, ListMeetingsQuery,
    MeetingFilter, MeetingResponse, MeetingView, Page,
};
use decisions_core::decision::Actor;
use decisions_core::ids::{MeetingDraftId, MeetingId, StoreKind};
use decisions_core::limits::page_size;
use decisions_core::meeting::{DraftFiling, Meeting, RecordRef};
use decisions_core::port::{self, Endpoint};
use rusqlite::Connection;

use super::expectations::file_expectation_in;
use super::questions::file_question_in;
use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed, Numbered};
use crate::text::Cursor;

/// The caller's own meeting, or "not found": nobody learns that another
/// person's meeting exists.
fn own_meeting(conn: &Connection, id: &MeetingId, caller: &Caller) -> Run<Meeting> {
    rows::meeting(conn, id)?
        .filter(|meeting| meeting.owner == caller.login)
        .ok_or_else(|| Fail::not_found(format!("meeting {id}")))
}

/// Loads the caller's meeting `id` as it stands at `now` (drafts left too
/// long expired), lets `change` have it, and stores and announces it when
/// `change` allowed what it was asked.
fn change_meeting<T>(
    ctx: &mut Ctx<'_>,
    caller: &Caller,
    id: &MeetingId,
    change: impl FnOnce(&mut Ctx<'_>, &mut Meeting) -> Run<T>,
) -> Run<(Meeting, T)> {
    let mut meeting = own_meeting(ctx.conn, id, caller)?;
    meeting.expire(ctx.now);
    let out = change(ctx, &mut meeting)?;
    rows::update_meeting(ctx.conn, &meeting)?;
    ctx.notify_meeting(&meeting.id, &meeting.owner)?;
    Ok((meeting, out))
}

impl Register {
    /// Refuses a call about meetings on a local register.
    fn meetings_are_the_teams(&self) -> Result<(), ApiError> {
        match self.kind {
            StoreKind::Service => Ok(()),
            StoreKind::Local => Err(ApiError::new(
                ErrorCode::NotAllowed,
                "Meeting drafts live in the team's register, not on one computer.",
            )),
        }
    }

    /// Hands in a meeting with its drafts. The caller is its owner. A
    /// retry with the same key answers with the first one.
    pub fn file_meeting(
        &self,
        caller: &Caller,
        request: FileMeetingRequest,
        now: DateTime<Utc>,
    ) -> Result<FileMeetingResponse, ApiError> {
        caller.gate(port::FileMeeting::NAME)?;
        self.meetings_are_the_teams()?;
        self.write(caller, now, |ctx| {
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::Meeting(id)) => {
                    let found = own_meeting(ctx.conn, &id, caller)?;
                    return Ok(FileMeetingResponse {
                        meeting: MeetingView::of(&found, now),
                        already_existed: true,
                    });
                }
                Some(_) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed something else. Use a new key for a \
                         meeting.",
                    ));
                }
                None => {}
            }
            let number = rows::next_number(ctx.conn, Numbered::Meetings)?;
            let meeting = Meeting::from_filing(
                request.meeting,
                MeetingId::numbered(number),
                caller.login.clone(),
                now,
            )
            .map_err(ApiError::invalid)?;
            rows::insert_meeting(ctx.conn, number, &meeting)?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::Meeting(meeting.id.clone()),
                now,
            )?;
            ctx.notify_meeting(&meeting.id, &meeting.owner)?;
            Ok(FileMeetingResponse {
                meeting: MeetingView::of(&meeting, now),
                already_existed: false,
            })
        })
    }

    /// Lists the caller's own meetings, newest first, a page at a time.
    pub fn list_meetings(
        &self,
        caller: &Caller,
        query: ListMeetingsQuery,
        now: DateTime<Utc>,
    ) -> Result<Page<MeetingView>, ApiError> {
        caller.gate(port::ListMeetings::NAME)?;
        self.meetings_are_the_teams()?;
        self.plain_read(|conn| {
            let limit = page_size(query.limit) as usize;
            let before = match query.cursor.as_deref().map(Cursor::decode).transpose()? {
                None => None,
                Some(Cursor::Below(number)) => Some(number),
                Some(_) => return Err(Cursor::refused()),
            };
            let show = query.show.unwrap_or_default();
            let mut rows = rows::meetings_of(
                conn,
                &caller.login,
                show == MeetingFilter::Open,
                now,
                before,
                limit + 1,
            )?;
            let more = rows.len() > limit;
            rows.truncate(limit);
            let next_cursor = match rows.last() {
                Some((number, _)) if more => Some(Cursor::Below(*number).encode()),
                _ => None,
            };
            Ok(Page {
                items: rows
                    .iter()
                    .map(|(_, meeting)| MeetingView::of(meeting, now))
                    .filter(|view| show.allows(view))
                    .collect(),
                next_cursor,
            })
        })
    }

    /// Reads one of the caller's meetings.
    pub fn read_meeting(
        &self,
        caller: &Caller,
        id: &MeetingId,
        now: DateTime<Utc>,
    ) -> Result<MeetingResponse, ApiError> {
        caller.gate(port::ReadMeeting::NAME)?;
        self.meetings_are_the_teams()?;
        self.plain_read(|conn| {
            Ok(MeetingResponse {
                meeting: MeetingView::of(&own_meeting(conn, id, caller)?, now),
            })
        })
    }

    /// Replaces what a new draft proposes.
    pub fn edit_meeting_draft(
        &self,
        caller: &Caller,
        meeting: &MeetingId,
        draft: &MeetingDraftId,
        request: EditMeetingDraftRequest,
        now: DateTime<Utc>,
    ) -> Result<MeetingResponse, ApiError> {
        caller.gate(port::EditMeetingDraft::NAME)?;
        self.meetings_are_the_teams()?;
        self.write(caller, now, |ctx| {
            let (meeting, ()) = change_meeting(ctx, caller, meeting, |_, meeting| {
                Ok(meeting.edit(draft, request.expected_version, request.proposal, now)?)
            })?;
            Ok(MeetingResponse {
                meeting: MeetingView::of(&meeting, now),
            })
        })
    }

    /// Confirms a new draft: the caller files the record it proposes,
    /// through the same steps and rules as any filing, in the same
    /// transaction, and the draft is erased.
    pub fn confirm_meeting_draft(
        &self,
        caller: &Caller,
        meeting: &MeetingId,
        draft: &MeetingDraftId,
        request: ConfirmMeetingDraftRequest,
        now: DateTime<Utc>,
    ) -> Result<ConfirmMeetingDraftResponse, ApiError> {
        caller.gate(port::ConfirmMeetingDraft::NAME)?;
        self.meetings_are_the_teams()?;
        self.write(caller, now, |ctx| {
            let (meeting, (record, decision)) =
                change_meeting(ctx, caller, meeting, |ctx, meeting| {
                    let filing =
                        meeting.filing_for(draft, request.expected_version, request.filing)?;
                    let (record, decision) = match filing {
                        DraftFiling::Decision { filing } => {
                            let id = ctx.file(Actor::person(caller.login.clone()), filing)?;
                            let view = ctx.fresh_view(&id)?;
                            (RecordRef::Decision { id }, Some(view))
                        }
                        DraftFiling::Expectation { filing } => {
                            let all = rows::load_expectations(ctx.conn)?;
                            let filed =
                                file_expectation_in(ctx, &all, &caller.login, filing, None)?;
                            (RecordRef::Expectation { id: filed.id }, None)
                        }
                        DraftFiling::Question { filing } => {
                            let filed = file_question_in(ctx, &caller.login, filing)?;
                            (RecordRef::Question { id: filed.id }, None)
                        }
                    };
                    meeting.confirm(draft, request.expected_version, record.clone(), now)?;
                    Ok((record, decision))
                })?;
            Ok(ConfirmMeetingDraftResponse {
                meeting: MeetingView::of(&meeting, now),
                record,
                decision,
            })
        })
    }

    /// Throws a new draft away. What it held is erased.
    pub fn discard_meeting_draft(
        &self,
        caller: &Caller,
        meeting: &MeetingId,
        draft: &MeetingDraftId,
        request: DiscardMeetingDraftRequest,
        now: DateTime<Utc>,
    ) -> Result<MeetingResponse, ApiError> {
        caller.gate(port::DiscardMeetingDraft::NAME)?;
        self.meetings_are_the_teams()?;
        self.write(caller, now, |ctx| {
            let (meeting, ()) = change_meeting(ctx, caller, meeting, |_, meeting| {
                Ok(meeting.discard(draft, request.expected_version, now)?)
            })?;
            Ok(MeetingResponse {
                meeting: MeetingView::of(&meeting, now),
            })
        })
    }
}

impl Ctx<'_> {
    /// Expires the drafts of every meeting left for too long, erasing what
    /// they held, and tells each owner. Answers with the meetings that
    /// changed.
    pub(crate) fn expire_meetings(&mut self) -> Run<Vec<MeetingId>> {
        let mut expired = Vec::new();
        for mut meeting in rows::meetings_due_to_expire(self.conn, self.now)? {
            if meeting.expire(self.now) {
                rows::update_meeting(self.conn, &meeting)?;
                self.notify_meeting(&meeting.id, &meeting.owner)?;
                expired.push(meeting.id);
            }
        }
        Ok(expired)
    }
}
