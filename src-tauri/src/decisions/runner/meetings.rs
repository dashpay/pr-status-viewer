//! Drafting from meetings: this computer starts ONE thread for a meeting
//! the person brought in, checks the report it returns against the meeting
//! text, and hands the drafts in to the team's service as one meeting that
//! only the person can see. Nothing becomes a record until they confirm a
//! draft there.
//!
//! It happens only while two switches are on: "This computer carries out
//! decisions" and "Draft from meetings on this computer". Both are off by
//! default.
//!
//! The meeting text is the most private thing the app handles, so:
//!
//! - It is kept on this computer only, in its own file that only the
//!   person can read (`meeting_queue.rs`), and deleted as soon as the
//!   report is checked, when drafting fails, when the person deletes it,
//!   and a day after it arrived at the latest. It never reaches a
//!   register, the runner's state file or the log. The team's service
//!   gets only the drafts, each with a short quote, and keeps those for
//!   the person alone.
//! - The thread is given data only: core's `DraftingInput`, the text
//!   included, as JSON in one fenced block of the brief in
//!   `meeting_brief.md`, which calls it data and forbids every tool. It
//!   returns data only: one report, held to the drafting schema, which
//!   core's `check_report` checks here, where the text is. A draft whose
//!   quote is not in the text is not kept, nor is a person, team, date or
//!   repository the input does not hold.
//!
//! One meeting is drafted at a time, oldest first. Every start counts
//! against the day's allowance of started threads, like every other. A
//! meeting gets one thread at most: that the thread is being started is
//! noted before T3 Code is asked, and a meeting found after a restart with
//! a thread being started and none known is failed, never started again.
//! A start that certainly did not happen is tried again later, three times
//! in all. The thread is followed through `follow.rs`, as a grading
//! thread is, and given up after two hours.

use std::collections::HashMap;
use std::sync::{Arc, MutexGuard};

use decisions_client::{Hub, HubError, can_wait};
use decisions_core::api::{ApiError, ErrorCode, FileMeetingRequest, ListMeetingsQuery};
use decisions_core::ids::{IdempotencyKey, Repo, ThreadId};
use decisions_core::limits::{MAX_MEETING_TEXT_CHARS, MAX_MEETING_TITLE_CHARS};
use decisions_core::meeting::{
    DraftingInput, DraftingPerson, DraftingReport, DraftingTeam, MeetingSource, NewMeeting,
    check_report,
};
use decisions_core::validate::Problem;

use super::follow::{
    Seen, Watch, asked_before_a_restart, could_not_ask, gave_none, not_a_report_plain,
};
use super::meeting_queue::{DraftingThread, MAX_QUEUED, MeetingQueueFile, QueuedMeeting};
use super::projects::{ProjectSource, for_repo};
use super::{ACTION_RETRY_AFTER, GRADING_GIVE_UP, MAX_ATTEMPTS, Runner, brief};
use crate::config;
use crate::decisions::service::{api, refusal, sentence};
use crate::decisions::source::{AppSide, HubBuilder};
use crate::decisions::types::{BringInMeetingRequest, MeetingQueue, MeetingQueueEntry};
use crate::t3::actions::{StartRequest, T3Actions};
use decisions_core::grading::GraderTier;

/// What the drafting thread does, for a sentence about it.
const NOUN: &str = "drafting";
/// The effort the drafting thread runs at.
const DRAFTING_EFFORT: &str = "high";

pub(crate) const MSG_MEETINGS_RUNNER_OFF: &str = "Turn on \"This computer carries out decisions\" in the Decisions settings to draft from meetings on this computer.";
pub(crate) const MSG_MEETINGS_SWITCH_OFF: &str = "Turn on \"Draft from meetings on this computer\" in the Decisions settings to draft from meetings here.";
pub(crate) const MSG_MEETING_BEFORE: &str = "Waiting for the meeting before it to be drafted.";
pub(crate) const MSG_HANDING_IN_LATER: &str =
    "The drafts are ready, and are handed in once the team's decisions service can be reached.";
pub(crate) const MSG_MEETINGS_OFF_BEFORE_ASKING_AGAIN: &str = "\"Draft from meetings on this computer\" was turned off before the drafting thread could be asked to hand its report in again.";
pub(crate) const MSG_RESTARTED_WHILE_STARTING: &str = "PR Status was restarted while the drafting thread was being started. A thread may run in T3 Code. Nothing it returns is used.";
pub(crate) const MSG_NO_SUCH_MEETING: &str = "That meeting is no longer on this computer.";
pub(crate) const MSG_PRESS_DRAFT_IT: &str =
    "Read from Google Meet. Press \"Draft it\" to have a thread draft it, or delete it.";
pub(crate) const MSG_DRAFTED_ALREADY: &str = "That meeting is being drafted already.";
pub(crate) const MSG_FAILED_ALREADY: &str =
    "Drafting that meeting failed, and its text is deleted. Bring it in again to draft it.";
pub(crate) const MSG_OTHER_PERSON: &str = "The drafts were made for the person PR Status read GitHub as then, and it reads GitHub as someone else now, so they were not handed in.";

/// Random hex of `bytes` bytes, of this computer's own making. `Err` is
/// one plain sentence.
fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buffer = vec![0_u8; bytes];
    getrandom::fill(&mut buffer)
        .map_err(|error| format!("An id for the meeting could not be made: {error}."))?;
    Ok(buffer.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Everything wrong with a meeting the person brought in, before anything
/// of it is kept.
fn problems_of(request: &BringInMeetingRequest) -> Vec<Problem> {
    let mut problems = Vec::new();
    let title = request.title.trim();
    let title_chars = title.chars().count();
    if title.is_empty() {
        problems.push(Problem::new("title", "Give the meeting a title."));
    } else if title.contains(['\n', '\r']) {
        problems.push(Problem::new("title", "The title must be one line."));
    } else if title_chars > MAX_MEETING_TITLE_CHARS {
        problems.push(Problem::new(
            "title",
            format!(
                "The title is {title_chars} characters long; the most is {MAX_MEETING_TITLE_CHARS}."
            ),
        ));
    }
    let text_chars = request.text.chars().count();
    if request.text.trim().is_empty() {
        problems.push(Problem::new("text", "The meeting text is empty."));
    } else if text_chars > MAX_MEETING_TEXT_CHARS {
        problems.push(Problem::new(
            "text",
            format!(
                "The meeting text is {text_chars} characters long; the most is {MAX_MEETING_TEXT_CHARS}."
            ),
        ));
    }
    problems
}

/// What the team's service said of drafts it did not take, as a sentence
/// that holds nothing the drafts said: how many problems, and where the
/// first one is.
fn refused_drafts(refused: &ApiError) -> String {
    match refused.problems.first() {
        Some(first) => format!(
            "The team's decisions service did not take the drafts: {} of their parts cannot be used, the first at {}.",
            refused.problems.len(),
            first.field
        ),
        None => format!(
            "The team's decisions service did not take the drafts ({}).",
            refused.code
        ),
    }
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    fn meetings(&self) -> MutexGuard<'_, MeetingQueueFile> {
        self.meetings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// How many meetings are on this computer.
    pub(super) fn meetings_held(&self) -> usize {
        self.meetings().meetings.len()
    }

    /// The Google Meet conferences the meetings on this computer were read
    /// from.
    pub(super) fn queued_records(&self) -> Vec<String> {
        self.meetings()
            .meetings
            .iter()
            .filter_map(|meeting| meeting.record.clone())
            .collect()
    }

    /// Why each waiting meeting waits, by id, as the last pass found.
    fn meeting_waits(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.meeting_waits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Changes the meetings and writes their file, under the queue's lock,
    /// so that two writes never cross and an older one never lands last.
    /// A file that cannot be written is deleted instead: what it held may
    /// be text that should be gone by now. The runner goes on with what it
    /// holds in memory, and the next change writes the file again.
    pub(super) fn change_meetings<R>(&self, change: impl FnOnce(&mut MeetingQueueFile) -> R) -> R {
        let mut queue = self.meetings();
        let result = change(&mut queue);
        if let Err(error) = self.meetings_file.save(&queue) {
            log::warn!(
                "decisions runner: {} could not be written ({error}); it is deleted",
                self.meetings_file.path().display()
            );
            self.meetings_file.remove();
        }
        result
    }

    /// Deletes every meeting kept for a day, whatever became of it. Runs
    /// on every pass, with the switches on or off, and before the
    /// meetings are shown.
    pub(super) fn forget_old_meetings(&self) {
        let now = self.clock.now();
        let old: Vec<String> = self
            .meetings()
            .meetings
            .iter()
            .filter(|meeting| now >= meeting.forget_at())
            .map(|meeting| meeting.id.clone())
            .collect();
        if old.is_empty() {
            return;
        }
        self.change_meetings(|queue| queue.prune(now));
        for id in &old {
            self.forget_resubmission(id);
            self.meeting_waits().remove(id);
        }
        log::info!(
            "decisions runner: deleted {} meeting(s) kept on this computer for a day",
            old.len()
        );
    }

    /// Ends drafting `id` with `why`: its text, and anything made from it,
    /// is deleted at once. Listed without them until its day is over.
    fn fail_meeting(&self, id: &str, why: String) {
        let found = self.change_meetings(|queue| match queue.get_mut(id) {
            Some(meeting) => {
                meeting.fail(why);
                true
            }
            None => false,
        });
        self.forget_resubmission(id);
        self.meeting_waits().remove(id);
        if found {
            log::info!(
                "decisions runner: drafting meeting {id} failed; its text is deleted from this computer"
            );
        }
    }

    // ------------------------------------------------------------------
    // What the person asks for.

    /// Keeps a pasted meeting on this computer until a thread drafts it.
    pub(super) fn bring_in(
        &self,
        request: &BringInMeetingRequest,
    ) -> Result<MeetingQueueEntry, ApiError> {
        let settings = self.settings();
        if !settings.enabled {
            return Err(refusal(ErrorCode::NotAllowed, MSG_MEETINGS_RUNNER_OFF));
        }
        if !settings.draft_meetings {
            return Err(refusal(ErrorCode::NotAllowed, MSG_MEETINGS_SWITCH_OFF));
        }
        let problems = problems_of(request);
        if !problems.is_empty() {
            return Err(ApiError::invalid(problems));
        }
        self.forget_old_meetings();
        if self.meetings().meetings.len() >= MAX_QUEUED {
            return Err(refusal(
                ErrorCode::RateLimited,
                format!(
                    "{MAX_QUEUED} meetings are on this computer already. Wait for them to be drafted, or delete one."
                ),
            ));
        }
        let meeting = self
            .new_meeting(
                request.title.trim(),
                request.held_at,
                MeetingSource::Pasted,
                request.text.clone(),
                None,
            )
            .map_err(|why| refusal(ErrorCode::Unavailable, why))?;
        let view = meeting.view(None);
        let chars = view.chars;
        self.change_meetings(|queue| queue.meetings.push(meeting));
        log::info!(
            "decisions runner: a pasted meeting was brought in as {} ({chars} characters)",
            view.id
        );
        self.wake.notify_one();
        Ok(view)
    }

    /// A meeting to keep, with its own id and the key it is handed in
    /// with.
    pub(super) fn new_meeting(
        &self,
        title: &str,
        held_at: chrono::DateTime<chrono::Utc>,
        source: MeetingSource,
        text: String,
        record: Option<String>,
    ) -> Result<QueuedMeeting, String> {
        let id = format!("mq_{}", random_hex(4)?);
        let key = IdempotencyKey::parse(&format!("meeting-{}", random_hex(16)?))
            .map_err(|error| format!("A key for the meeting could not be made: {error}."))?;
        Ok(QueuedMeeting {
            id,
            title: title.to_owned(),
            held_at,
            source,
            arrived_at: self.clock.now(),
            text,
            key,
            record,
            owner: None,
            needs_approval: false,
            drafting: None,
            drafted: None,
            attempts: 0,
            not_before: None,
            failed: None,
        })
    }

    /// The meetings on this computer, oldest first, without their text.
    pub(super) fn queue(&self) -> MeetingQueue {
        self.forget_old_meetings();
        let settings = self.settings();
        let waits = self.meeting_waits().clone();
        let entries = self
            .meetings()
            .meetings
            .iter()
            .map(|meeting| {
                let reason = if !meeting.is_waiting() {
                    None
                } else if !settings.enabled {
                    Some(MSG_MEETINGS_RUNNER_OFF.to_owned())
                } else if !settings.draft_meetings {
                    Some(MSG_MEETINGS_SWITCH_OFF.to_owned())
                } else if meeting.needs_approval {
                    Some(MSG_PRESS_DRAFT_IT.to_owned())
                } else {
                    waits.get(&meeting.id).cloned()
                };
                meeting.view(reason)
            })
            .collect();
        MeetingQueue { entries }
    }

    /// The person pressed "Draft it" on a meeting read from Google Meet: it
    /// may now be drafted, in its turn. Only while both switches are on.
    pub(super) fn approve(&self, id: &str) -> Result<MeetingQueueEntry, ApiError> {
        let settings = self.settings();
        if !settings.enabled {
            return Err(refusal(ErrorCode::NotAllowed, MSG_MEETINGS_RUNNER_OFF));
        }
        if !settings.draft_meetings {
            return Err(refusal(ErrorCode::NotAllowed, MSG_MEETINGS_SWITCH_OFF));
        }
        self.forget_old_meetings();
        let approved = self.change_meetings(|queue| {
            let Some(meeting) = queue.get_mut(id) else {
                return Err(refusal(ErrorCode::NotFound, MSG_NO_SUCH_MEETING));
            };
            if meeting.failed.is_some() {
                return Err(refusal(ErrorCode::InvalidTransition, MSG_FAILED_ALREADY));
            }
            if !meeting.is_waiting() {
                return Err(refusal(ErrorCode::InvalidTransition, MSG_DRAFTED_ALREADY));
            }
            meeting.needs_approval = false;
            Ok(meeting.view(None))
        })?;
        log::info!("decisions runner: the person asked for meeting {id} to be drafted");
        self.wake.notify_one();
        Ok(approved)
    }

    /// Deletes a meeting from this computer now. A thread drafting it may
    /// go on in T3 Code; nothing it returns is used.
    pub(super) fn forget(&self, id: &str) -> Result<(), ApiError> {
        let found = self.change_meetings(|queue| {
            let before = queue.meetings.len();
            queue.meetings.retain(|meeting| meeting.id != id);
            queue.meetings.len() != before
        });
        if !found {
            return Err(refusal(ErrorCode::NotFound, MSG_NO_SUCH_MEETING));
        }
        self.forget_resubmission(id);
        self.meeting_waits().remove(id);
        log::info!("decisions runner: the person deleted meeting {id} from this computer");
        Ok(())
    }

    // ------------------------------------------------------------------
    // On a pass.

    /// Follows the drafting thread in flight, and hands in drafts the
    /// team's service has not taken yet. Whatever the second switch says
    /// now: what was started is followed to its end.
    pub(super) async fn follow_meetings(self: &Arc<Self>, hub: &Hub) {
        let Ok(_gate) = self.meetings_gate.try_lock() else {
            return;
        };
        let held: Vec<QueuedMeeting> = self
            .meetings()
            .meetings
            .iter()
            .filter(|meeting| meeting.failed.is_none() && !meeting.is_waiting())
            .cloned()
            .collect();
        for meeting in held {
            match &meeting.drafting {
                Some(drafting) => self.follow_drafting(hub, &meeting, drafting).await,
                None => self.hand_in_meeting(hub, &meeting.id).await,
            }
        }
    }

    async fn follow_drafting(
        self: &Arc<Self>,
        hub: &Hub,
        meeting: &QueuedMeeting,
        drafting: &DraftingThread,
    ) {
        let id = meeting.id.as_str();
        let now = self.clock.now();
        let Some(thread) = &drafting.thread else {
            // Nothing starts a thread while this runs, so the app stopped
            // between noting the start and hearing from T3 Code.
            if drafting.starting {
                log::info!(
                    "decisions runner: meeting {id} was found without a thread after a restart; it is failed, and no thread is started for it"
                );
                self.fail_meeting(id, MSG_RESTARTED_WHILE_STARTING.to_owned());
            } else {
                // T3 Code was never asked: it waits again.
                self.change_meetings(|queue| {
                    if let Some(held) = queue.get_mut(id)
                        && let Some(drafting) = held.drafting.take()
                    {
                        held.text = drafting.input.text;
                    }
                });
            }
            return;
        };
        let watch = Watch {
            key: id,
            thread,
            noun: NOUN,
            what: format!("meeting {id}"),
            started_at: drafting.started_at,
            resubmission_asked_at: drafting.resubmission_asked_at,
            give_up: GRADING_GIVE_UP,
        };
        match self.look(&watch, now).await {
            Seen::Running | Seen::Waiting => {}
            Seen::Failed(why) | Seen::GaveUp(why) => self.fail_meeting(id, why),
            Seen::HandedIn(Err(failure)) => self.fail_meeting(id, gave_none(NOUN, &failure)),
            Seen::HandedIn(Ok(output)) => match serde_json::from_value::<DraftingReport>(output) {
                Ok(report) => {
                    if self.keep_drafts(id, &drafting.input, &report, thread) {
                        self.hand_in_meeting(hub, id).await;
                    }
                }
                // Nothing of what it handed in goes into the failure.
                Err(_) => self.fail_meeting(id, not_a_report_plain(NOUN)),
            },
            Seen::Finished(reply) => {
                // The report is the one in the last message when that
                // reads as a drafting report and passes the check.
                let report = reply
                    .and_then(|found| serde_json::from_value::<DraftingReport>(found).ok())
                    .filter(|report| check_report(report, &drafting.input).is_ok());
                if let Some(report) = report {
                    if self.keep_drafts(id, &drafting.input, &report, thread) {
                        self.hand_in_meeting(hub, id).await;
                    }
                    return;
                }
                if drafting.resubmission_asked_at.is_some() {
                    // A thread is never asked twice.
                    self.fail_meeting(id, asked_before_a_restart(NOUN));
                    return;
                }
                self.ask_the_drafting_thread_again(&watch, id, now);
            }
        }
    }

    /// Asks the finished thread, once, to hand its report in again,
    /// held to the drafting schema. Only while "Draft from meetings on
    /// this computer" is on: with it off the meeting is failed instead.
    fn ask_the_drafting_thread_again(
        self: &Arc<Self>,
        watch: &Watch<'_>,
        id: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) {
        let schema = match brief::drafting_schema_file(&self.cache_dir) {
            Ok(schema) => schema,
            Err(why) => return self.fail_meeting(id, could_not_ask(NOUN, &why)),
        };
        if !self.settings().draft_meetings {
            log::info!(
                "decisions runner: meeting {id} is failed: drafting was switched off before its thread could be asked for the report again"
            );
            return self.fail_meeting(id, MSG_MEETINGS_OFF_BEFORE_ASKING_AGAIN.to_owned());
        }
        // That it was asked is written to the meetings file before the
        // request is made: a thread is never asked twice.
        self.ask_again(watch, schema, brief::MEETING_HAND_IN_AGAIN, |_| {
            self.change_meetings(|queue| {
                if let Some(drafting) = queue.get_mut(id).and_then(|held| held.drafting.as_mut()) {
                    drafting.resubmission_asked_at = Some(now);
                }
            });
        });
    }

    /// Checks `report` against what the thread was given and keeps the
    /// drafts that pass, to hand in. The meeting text is deleted here: only
    /// the drafts, each with its quote, are kept until the team's service
    /// has them. False when the meeting failed instead, or is gone.
    fn keep_drafts(
        &self,
        id: &str,
        input: &DraftingInput,
        report: &DraftingReport,
        thread: &ThreadId,
    ) -> bool {
        let drafted = match check_report(report, input) {
            Ok(drafted) => drafted,
            Err(problems) => {
                let why = match problems.first() {
                    Some(first) => format!(
                        "The drafting thread's report cannot be used: {} of its parts break the rules, the first at {}.",
                        problems.len(),
                        first.field
                    ),
                    None => "The drafting thread's report cannot be used.".to_owned(),
                };
                self.fail_meeting(id, why);
                return false;
            }
        };
        let kept = drafted.drafts.len();
        let skipped = drafted.skips.total();
        let meeting = NewMeeting {
            title: input.title.clone(),
            held_at: input.held_at,
            source: input.source,
            notes: drafted.notes,
            skipped,
            drafts: drafted.drafts,
        };
        let found = self.change_meetings(|queue| match queue.get_mut(id) {
            Some(held) if held.failed.is_none() => {
                held.text = String::new();
                held.drafting = None;
                held.drafted = Some(meeting);
                true
            }
            _ => false,
        });
        self.forget_resubmission(id);
        if found {
            log::info!(
                "decisions runner: thread {thread} drafted meeting {id} ({kept} drafts kept, {skipped} left out); its text is deleted from this computer"
            );
        }
        found
    }

    /// Hands the drafts of `id` in to the team's service. Once it has them
    /// nothing of the meeting is left on this computer. When the service
    /// cannot take them just now, they wait for a later pass.
    async fn hand_in_meeting(&self, hub: &Hub, id: &str) {
        let held = self
            .meetings()
            .meetings
            .iter()
            .find(|meeting| meeting.id == id)
            .and_then(|meeting| {
                Some((
                    meeting.key.clone(),
                    meeting.owner.clone(),
                    meeting.drafted.clone()?,
                ))
            });
        let Some((key, owner, meeting)) = held else {
            return;
        };
        // Drafted for one person, handed in as that person only: the app
        // may read GitHub as someone else by now.
        if owner.as_ref().is_some_and(|owner| owner != hub.login()) {
            log::info!(
                "decisions runner: the drafts of meeting {id} are not handed in: PR Status reads GitHub as another person now"
            );
            self.fail_meeting(id, MSG_OTHER_PERSON.to_owned());
            return;
        }
        let drafts = meeting.drafts.len();
        match hub.file_meeting(FileMeetingRequest { key, meeting }).await {
            Ok(filed) => {
                self.change_meetings(|queue| queue.meetings.retain(|held| held.id != id));
                self.meeting_waits().remove(id);
                log::info!(
                    "decisions runner: handed in meeting {id} as {} with {drafts} drafts; nothing of it is left on this computer",
                    filed.meeting.meeting.id
                );
            }
            // The service's own refusal of the drafts: they are not sent
            // again.
            Err(HubError::Api(refused)) if !can_wait(&HubError::Api(refused.clone())) => {
                log::info!(
                    "decisions runner: the team's decisions service did not take the drafts of meeting {id} ({})",
                    refused.code
                );
                self.fail_meeting(id, refused_drafts(&refused));
            }
            // No answer, not set up or signed out: the drafts wait, for a
            // day at most.
            Err(error) => {
                log::debug!(
                    "decisions runner: the drafts of meeting {id} could not be handed in yet: {error}"
                );
                self.meeting_waits()
                    .insert(id.to_owned(), MSG_HANDING_IN_LATER.to_owned());
            }
        }
    }

    /// Starts the thread for the oldest meeting that waits, when no other
    /// is being drafted. Both switches are on (the pass checked them).
    pub(super) async fn start_drafting_when_due(&self, hub: &Hub) {
        let Ok(_gate) = self.meetings_gate.try_lock() else {
            return;
        };
        let now = self.clock.now();
        let (busy, waiting) = {
            let queue = self.meetings();
            let busy = queue
                .meetings
                .iter()
                .any(|meeting| meeting.failed.is_none() && meeting.drafting.is_some());
            // A meeting that waits for the person to press "Draft it" is
            // not in line at all, and holds up none behind it.
            let waiting: Vec<QueuedMeeting> = queue
                .meetings
                .iter()
                .filter(|meeting| meeting.is_waiting() && !meeting.needs_approval)
                .cloned()
                .collect();
            (busy, waiting)
        };
        let next = if busy {
            None
        } else {
            waiting
                .iter()
                .find(|meeting| meeting.not_before.is_none_or(|at| now >= at))
        };
        {
            let mut waits = self.meeting_waits();
            for meeting in &waiting {
                let held_back = meeting.not_before.is_some_and(|at| now < at);
                if next.is_none_or(|next| next.id != meeting.id) && !held_back {
                    waits.insert(meeting.id.clone(), MSG_MEETING_BEFORE.to_owned());
                }
            }
        }
        let Some(next) = next else {
            return;
        };
        if let Err(why) = self.start_drafting(hub, next).await {
            self.meeting_waits().insert(next.id.clone(), why);
        } else {
            self.meeting_waits().remove(&next.id);
        }
    }

    /// Starts the one thread that drafts `meeting`. `Err` is why it still
    /// waits, as one plain sentence; a meeting that can never be drafted
    /// is failed here, and answers `Ok`.
    async fn start_drafting(&self, hub: &Hub, meeting: &QueuedMeeting) -> Result<(), String> {
        let id = meeting.id.as_str();
        let settings = self.settings();
        let cap = config::starts_per_day(&settings);
        let today = self.clock.today();
        if self.state().starts_on(today) >= cap {
            return Err(format!(
                "Today's limit of {cap} started threads is reached."
            ));
        }

        // Where the thread runs: the T3 project of the first tracked
        // project that has one. The tracked projects are also the ones a
        // draft may be about.
        let tracked: Vec<String> = self
            .area
            .app
            .snapshot()
            .filter(|snapshot| snapshot.github.ok)
            .map(|snapshot| {
                snapshot
                    .projects
                    .iter()
                    .filter(|project| project.error.is_none())
                    .map(|project| project.repo.clone())
                    .collect()
            })
            .unwrap_or_default();
        if tracked.is_empty() {
            return Err("The tracked projects could not be read from GitHub just now.".to_owned());
        }
        let projects = match self.projects.projects().await {
            Ok(Some(projects)) => projects,
            Ok(None) => {
                return Err(
                    "T3 Code is not installed on this computer, so no thread can be started here."
                        .to_owned(),
                );
            }
            Err(error) => {
                return Err(format!(
                    "T3 Code's projects could not be read: {}",
                    sentence(&error.to_string())
                ));
            }
        };
        let Some(project) = tracked.iter().find_map(|repo| for_repo(&projects, repo)) else {
            return Err("No T3 Code project on this computer is a clone of a tracked project, so there is nowhere to start the drafting thread.".to_owned());
        };
        let Some(base) = self.projects.default_ref(&project.root).await else {
            return Err(format!(
                "The default branch could not be read from the clone at {}, so the drafting thread has nothing to start from.",
                project.root.display()
            ));
        };
        let schema = brief::drafting_schema_file(&self.cache_dir)?;

        // One cheap read first: the drafts can be handed in only to the
        // team's service, signed in, so no thread is started without it.
        if let Err(error) = hub
            .meetings(ListMeetingsQuery {
                limit: Some(1),
                ..ListMeetingsQuery::default()
            })
            .await
        {
            let error = api(error);
            return Err(format!(
                "The team's decisions service cannot take drafts just now: {}",
                sentence(&error.message)
            ));
        }
        // Whom a draft may name: the people and teams the register knows.
        // Without them a draft names nobody, and the person picks.
        let people = match hub.people().await {
            Ok(found) => found
                .people
                .into_iter()
                .map(|person| DraftingPerson {
                    login: person.login,
                    name: String::new(),
                })
                .collect(),
            Err(error) => {
                log::debug!("decisions runner: the people could not be read for drafting: {error}");
                Vec::new()
            }
        };
        let teams = match hub.teams().await {
            Ok(found) => found
                .teams
                .into_iter()
                .map(|team| DraftingTeam {
                    name: team.name,
                    title: team.title,
                })
                .collect(),
            Err(error) => {
                log::debug!("decisions runner: the teams could not be read for drafting: {error}");
                Vec::new()
            }
        };
        let owner = hub.login().clone();
        let repos: Vec<Repo> = tracked
            .iter()
            .filter_map(|repo| Repo::parse(repo).ok())
            .collect();
        let input = match DraftingInput::build(
            &meeting.title,
            meeting.held_at,
            today,
            meeting.source,
            owner.clone(),
            people,
            teams,
            repos,
            &meeting.text,
        ) {
            Ok(input) => input,
            Err(problem) => {
                self.fail_meeting(id, problem.message);
                return Ok(());
            }
        };
        let message = match brief::render_meeting(&input) {
            Ok(message) => message,
            Err(why) => {
                self.fail_meeting(id, why);
                return Ok(());
            }
        };
        // Drafting runs on the top model, as preparing a question does.
        let (provider, model) = config::grader(&settings, GraderTier::Top);
        let request = StartRequest {
            project: project.root.to_string_lossy().into_owned(),
            title: brief::MEETING_TITLE.to_owned(),
            provider,
            model: model.clone(),
            effort: DRAFTING_EFFORT.to_owned(),
            worktree: base,
            output_schema: Some(schema),
            message,
        };

        // Both switches as they are now: one may have been turned off
        // meanwhile. The proof that the first is on is made right before
        // the call, and used at once.
        if !self.settings().draft_meetings {
            return Err(MSG_MEETINGS_SWITCH_OFF.to_owned());
        }
        let Some(permit) = self.permit() else {
            return Err(MSG_MEETINGS_RUNNER_OFF.to_owned());
        };
        // A place in the day's allowance is taken first, in one step.
        if !self.change(|state| state.take_start(today, cap)) {
            return Err(format!(
                "Today's limit of {cap} started threads is reached."
            ));
        }
        // Then it is noted that the thread is being started, before T3
        // Code is asked: should the app stop now, a thread may run, and a
        // second one is never started. The text moves into what the
        // thread is given.
        let now = self.clock.now();
        let noted = self.change_meetings(|queue| match queue.get_mut(id) {
            Some(held) if held.is_waiting() => {
                held.text = String::new();
                held.owner = Some(owner.clone());
                held.drafting = Some(DraftingThread {
                    input,
                    thread: None,
                    starting: true,
                    model,
                    started_at: now,
                    resubmission_asked_at: None,
                });
                true
            }
            _ => false,
        });
        if !noted {
            // The person deleted it meanwhile.
            self.change(|state| state.give_back_start(today));
            return Ok(());
        }
        match self.t3.start_thread(&permit, request).await {
            Ok(started) => match ThreadId::parse(&started) {
                Ok(thread) => {
                    self.change_meetings(|queue| {
                        if let Some(drafting) =
                            queue.get_mut(id).and_then(|held| held.drafting.as_mut())
                        {
                            drafting.thread = Some(thread.clone());
                            drafting.starting = false;
                        }
                    });
                    log::info!("decisions runner: started thread {thread} to draft meeting {id}");
                    Ok(())
                }
                Err(_) => {
                    self.fail_meeting(id, "T3 Code started a thread for the drafting but gave it an id that cannot be kept. Look in T3 Code. Nothing that thread returns is used.".to_owned());
                    Ok(())
                }
            },
            Err(failure) if failure.may_have_happened => {
                // A thread may run: a second one is never started.
                log::info!(
                    "decisions runner: the thread to draft meeting {id} was not started clearly; it may run all the same"
                );
                self.fail_meeting(id, failure.message);
                Ok(())
            }
            Err(failure) => {
                // Certainly no thread: its place in today's allowance is
                // given back, and the meeting waits again, for a while.
                self.change(|state| state.give_back_start(today));
                let gave_up = self.change_meetings(|queue| {
                    let Some(held) = queue.get_mut(id) else {
                        return false;
                    };
                    if let Some(drafting) = held.drafting.take() {
                        held.text = drafting.input.text;
                    }
                    held.attempts = held.attempts.saturating_add(1);
                    held.not_before = Some(now + ACTION_RETRY_AFTER);
                    if held.attempts >= MAX_ATTEMPTS {
                        held.fail(failure.message.clone());
                        return true;
                    }
                    false
                });
                log::info!(
                    "decisions runner: the thread to draft meeting {id} was not started{}",
                    if gave_up {
                        "; it is not tried again"
                    } else {
                        ""
                    }
                );
                if gave_up {
                    self.forget_resubmission(id);
                    return Ok(());
                }
                Err(failure.message)
            }
        }
    }
}
