//! Meetings: what was said in a meeting, drafted into decisions,
//! expectations and questions for one person to confirm.
//!
//! Someone pastes a transcript or notes, or the app reads them from Google
//! Meet after a meeting. A thread on that person's own computer drafts
//! what it heard (who, what, by when, each with the words it came from)
//! and the app hands the drafts in as one [`Meeting`]. The meeting text
//! itself never reaches a register: only the drafts do, each with a short
//! quote. Nothing becomes a record until its owner confirms the draft,
//! and then it is filed by that person through the usual rules.
//!
//! - This module: the record ([`Meeting`], [`MeetingDraft`]), what a draft
//!   proposes ([`DraftProposal`]), how one is handed in ([`NewMeeting`])
//!   and every way one changes: edit, confirm, discard, expire. Nothing
//!   changes a meeting except the methods here.
//! - [`drafting`]: what the drafting thread is given ([`DraftingInput`])
//!   and returns ([`DraftingReport`]), and the strict check of that
//!   report against the meeting text, which runs where the text is.
//!
//! A meeting is never shared: only its owner, the person who brought it
//! in, can see it, and it lives only in the team's service, which keeps no
//! meeting text. A draft's quote and proposal are erased as soon as the
//! draft is confirmed, discarded, or left for [`MEETING_DRAFT_DAYS`] days.

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::expectation::{NewExpectation, NewParty};
use crate::filing::NewDecision;
use crate::ids::{DecisionId, ExpectationId, Login, MeetingDraftId, MeetingId, QuestionId, Repo};
use crate::limits::{
    MAX_DRAFT_DETAIL_CHARS, MAX_DRAFT_OPTION_CHARS, MAX_DRAFT_OPTIONS, MAX_DRAFT_TEXT_CHARS,
    MAX_MEETING_DRAFTS, MAX_MEETING_NOTES_CHARS, MAX_MEETING_QUOTE_CHARS, MAX_MEETING_TITLE_CHARS,
    MAX_NAME_CHARS, MEETING_DRAFT_DAYS,
};
use crate::question::NewQuestion;
use crate::validate::{Problem, Problems};

pub mod drafting;
#[cfg(test)]
mod wire;

pub use drafting::{
    Drafted, DraftingInput, DraftingPerson, DraftingReport, DraftingSkips, DraftingTeam,
    MIN_QUOTE_CHARS, ReportedDraft, check_report,
};

/// One meeting a person brought in, with the drafts a thread made of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    /// `M-<number>`, given by the team's service.
    pub id: MeetingId,
    /// What the meeting was, as one line, such as "Platform standup".
    pub title: String,
    /// When the meeting took place.
    pub held_at: DateTime<Utc>,
    /// Where its text came from.
    pub source: MeetingSource,
    /// Who brought it in. Only this person sees the meeting and its
    /// drafts, and only this person confirms, edits or discards them.
    pub owner: Login,
    /// What the drafting thread said to the owner: what it left out and
    /// what it was unsure of. Erased once no draft is new.
    pub notes: String,
    /// How many things the drafting thread reported that were not kept,
    /// because their quote was not in the meeting text, or they were
    /// empty, too long or reported twice.
    pub skipped: u32,
    /// The drafts, in the order the thread reported them.
    pub drafts: Vec<MeetingDraft>,
    /// Goes up by one with every edit, confirmation or discard. A change
    /// names the version it was made against, so two cannot overwrite each
    /// other. Expiry does not raise it.
    pub version: u64,
    /// When it was handed in.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// Where a meeting's text came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum MeetingSource {
    /// A person pasted a transcript or notes.
    Pasted,
    /// The meeting's transcript, read from Google Meet.
    Transcript,
    /// The meeting's notes taken by Gemini, read from Google Meet.
    Notes,
    /// Both the transcript and the notes, read from Google Meet.
    TranscriptAndNotes,
}

impl MeetingSource {
    /// The words shown to people.
    pub fn label(self) -> &'static str {
        match self {
            MeetingSource::Pasted => "Pasted",
            MeetingSource::Transcript => "Transcript from Google Meet",
            MeetingSource::Notes => "Notes from Google Meet",
            MeetingSource::TranscriptAndNotes => "Transcript and notes from Google Meet",
        }
    }
}

/// What kind of record a draft would become.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum DraftKind {
    /// A decision only one person can take.
    Decision,
    /// Something one person expects of another person or a team by a
    /// date.
    Expectation,
    /// A plain question to a person or a team.
    Question,
}

impl DraftKind {
    /// The words shown to people.
    pub fn label(self) -> &'static str {
        match self {
            DraftKind::Decision => "Decision",
            DraftKind::Expectation => "Expectation",
            DraftKind::Question => "Question",
        }
    }
}

/// One draft of a meeting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MeetingDraft {
    /// `d<number>`, from 1 within its meeting.
    pub id: MeetingDraftId,
    /// The kind of record it proposes.
    pub kind: DraftKind,
    /// What it proposes and the words it came from, while it is new.
    /// `None` once it is confirmed, discarded or expired: then it is
    /// erased.
    pub content: Option<DraftContent>,
    /// True when the owner changed the proposal.
    pub edited: bool,
    /// Where it stands.
    pub state: MeetingDraftState,
}

/// What a new draft holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DraftContent {
    /// The record it proposes.
    pub proposal: DraftProposal,
    /// The words it came from, copied from the meeting text.
    pub quote: String,
    /// Who said them, as the meeting text names them. May be empty.
    pub said_by: String,
}

/// Where a draft stands. In JSON it is an object tagged by `state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MeetingDraftState {
    /// Waiting for its owner.
    New,
    /// The owner confirmed it, and it was filed as this record.
    Confirmed {
        /// The record it became.
        record: RecordRef,
        /// When it was confirmed.
        at: DateTime<Utc>,
    },
    /// The owner threw it away.
    Discarded {
        /// When it was thrown away.
        at: DateTime<Utc>,
    },
    /// Nobody confirmed or discarded it within [`MEETING_DRAFT_DAYS`] days.
    Expired {
        /// When it was found expired.
        at: DateTime<Utc>,
    },
}

impl MeetingDraftState {
    /// The words shown to people.
    pub fn label(&self) -> &'static str {
        match self {
            MeetingDraftState::New => "New",
            MeetingDraftState::Confirmed { .. } => "Confirmed",
            MeetingDraftState::Discarded { .. } => "Discarded",
            MeetingDraftState::Expired { .. } => "Expired",
        }
    }
}

/// The record a confirmed draft became. In JSON it is an object tagged by
/// `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RecordRef {
    /// A decision.
    Decision {
        /// The decision's id, such as `D-12`.
        id: DecisionId,
    },
    /// An expectation.
    Expectation {
        /// The expectation's id, such as `E-7`.
        id: ExpectationId,
    },
    /// A question.
    Question {
        /// The question's id, such as `Q-3`.
        id: QuestionId,
    },
}

impl RecordRef {
    /// The record's id as text, such as `E-7`.
    pub fn id(&self) -> &str {
        match self {
            RecordRef::Decision { id } => id.as_str(),
            RecordRef::Expectation { id } => id.as_str(),
            RecordRef::Question { id } => id.as_str(),
        }
    }
}

/// What a draft proposes: the parts of a decision, an expectation or a
/// question that a meeting can say. A person completes the rest before
/// confirming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DraftProposal {
    /// The kind of record.
    pub kind: DraftKind,
    /// One line: the decision's question or the question (both end in a
    /// question mark), or what is expected.
    pub text: String,
    /// Why it matters (a decision), why or what done means (an
    /// expectation), or what the person asked needs to know (a question).
    /// May be empty.
    #[serde(default)]
    pub detail: String,
    /// Who: the decider of a decision (a person only), whom an
    /// expectation is of, or whom a question is for. `None` when the
    /// meeting named nobody the register knows.
    pub who: Option<NewParty>,
    /// That person as the meeting named them, such as "Bruno". May be
    /// empty.
    #[serde(default)]
    pub who_named: String,
    /// By when: an expectation's date, or when a decision's answer is
    /// needed. `None` when the meeting gave no date.
    pub due: Option<NaiveDate>,
    /// A decision's options as the meeting named them, or a question's
    /// answers to pick, each a few words. May be empty.
    #[serde(default)]
    pub options: Vec<String>,
    /// The repository it is about, when there is one.
    pub project: Option<Repo>,
}

impl DraftProposal {
    /// Everything wrong with the proposal's shape, with fields under
    /// `prefix` (such as `drafts[2].proposal`). A proposal may lack what
    /// only a person can complete (a decider, options, a date): those are
    /// asked for when it is confirmed.
    pub fn problems(&self, prefix: &str) -> Vec<Problem> {
        let field = |name: &str| {
            if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}.{name}")
            }
        };
        let mut problems = Problems::default();
        let text = self.text.trim();
        if text.is_empty() {
            problems.add(field("text"), "The text is empty.");
        } else {
            if text.contains('\n') {
                problems.add(field("text"), "The text must be one line.");
            }
            problems.at_most(&field("text"), "The text", text, MAX_DRAFT_TEXT_CHARS);
        }
        problems.at_most(
            &field("detail"),
            "The detail",
            &self.detail,
            MAX_DRAFT_DETAIL_CHARS,
        );
        problems.at_most(
            &field("whoNamed"),
            "The name",
            &self.who_named,
            MAX_NAME_CHARS,
        );
        if self.kind == DraftKind::Decision && matches!(self.who, Some(NewParty::Team { .. })) {
            problems.add(
                field("who"),
                "A decision is taken by one person. Name a person, not a team.",
            );
        }
        problems.count(
            &field("options"),
            "options",
            self.options.len(),
            MAX_DRAFT_OPTIONS,
        );
        for (index, option) in self.options.iter().enumerate() {
            let at = field(&format!("options[{index}]"));
            let option = option.trim();
            if option.is_empty() {
                problems.add(&at, "The option is empty.");
            } else {
                if option.contains('\n') {
                    problems.add(&at, "An option must be one line.");
                }
                problems.at_most(&at, "The option", option, MAX_DRAFT_OPTION_CHARS);
            }
        }
        problems.into_vec()
    }

    /// The filing this proposal makes as it stands, for a confirmation
    /// that sends none of its own. An expectation needs whom it is of and
    /// a date; a question whom it is for. A decision always needs a
    /// person to write its options out, so it is refused here with the
    /// problem saying so. The filing is still checked by its own rules
    /// when it is filed.
    pub fn filing(&self) -> Result<DraftFiling, Vec<Problem>> {
        let mut problems = Problems::default();
        match self.kind {
            DraftKind::Decision => {
                problems.add(
                    "filing",
                    "A decision needs its options written out. Edit it before confirming.",
                );
                Err(problems.into_vec())
            }
            DraftKind::Expectation => {
                if self.who.is_none() {
                    problems.add("who", "Name whom it is expected of.");
                }
                if self.due.is_none() {
                    problems.add("due", "Give the date it is expected by.");
                }
                match (&self.who, self.due) {
                    (Some(who), Some(due)) => Ok(DraftFiling::Expectation {
                        filing: NewExpectation {
                            what: self.text.trim().to_owned(),
                            why: self.detail.trim().to_owned(),
                            expected_of: who.clone(),
                            due,
                            parent: None,
                            project: self.project.clone(),
                            about: Vec::new(),
                        },
                    }),
                    _ => Err(problems.into_vec()),
                }
            }
            DraftKind::Question => match &self.who {
                Some(who) => Ok(DraftFiling::Question {
                    filing: NewQuestion {
                        question: self.text.trim().to_owned(),
                        context: self.detail.trim().to_owned(),
                        asked_of: who.clone(),
                        choices: self
                            .options
                            .iter()
                            .map(|option| option.trim().to_owned())
                            .collect(),
                        project: self.project.clone(),
                        blocks: Vec::new(),
                        threads: Vec::new(),
                    },
                }),
                None => {
                    problems.add("who", "Name whom the question is for.");
                    Err(problems.into_vec())
                }
            },
        }
    }
}

/// The record a person files from a draft, as they completed it. In JSON
/// it is an object tagged by `kind`, with the filing under `filing`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DraftFiling {
    /// A decision, filed for the team.
    Decision {
        /// The filing.
        filing: NewDecision,
    },
    /// An expectation, of whom the filing names, by the person
    /// confirming.
    Expectation {
        /// The filing.
        filing: NewExpectation,
    },
    /// A question, asked by the person confirming.
    Question {
        /// The filing.
        filing: NewQuestion,
    },
}

impl DraftFiling {
    /// The kind of record it files.
    pub fn kind(&self) -> DraftKind {
        match self {
            DraftFiling::Decision { .. } => DraftKind::Decision,
            DraftFiling::Expectation { .. } => DraftKind::Expectation,
            DraftFiling::Question { .. } => DraftKind::Question,
        }
    }
}

/// A meeting as an app hands it in after its drafting thread finished:
/// no meeting text, only the drafts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewMeeting {
    /// What the meeting was, as one line.
    pub title: String,
    /// When it took place.
    pub held_at: DateTime<Utc>,
    /// Where its text came from.
    pub source: MeetingSource,
    /// What the drafting thread said to the person. May be empty.
    #[serde(default)]
    pub notes: String,
    /// How many things the thread reported that the check left out.
    #[serde(default)]
    pub skipped: u32,
    /// The drafts, at most [`MAX_MEETING_DRAFTS`]. May be empty when the
    /// thread found nothing.
    #[serde(default)]
    pub drafts: Vec<NewMeetingDraft>,
}

/// One draft as it is handed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewMeetingDraft {
    /// What it proposes.
    pub proposal: DraftProposal,
    /// The words it came from.
    pub quote: String,
    /// Who said them. May be empty.
    #[serde(default)]
    pub said_by: String,
}

impl NewMeeting {
    /// Everything wrong with the meeting as handed in: a title of one
    /// line, notes and quotes within their limits, at most
    /// [`MAX_MEETING_DRAFTS`] drafts, and each proposal well formed.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Problems::default();
        let title = self.title.trim();
        if title.is_empty() {
            problems.add("title", "The title is empty.");
        } else {
            if title.contains('\n') {
                problems.add("title", "The title must be one line.");
            }
            problems.at_most("title", "The title", title, MAX_MEETING_TITLE_CHARS);
        }
        problems.at_most("notes", "The notes", &self.notes, MAX_MEETING_NOTES_CHARS);
        problems.count("drafts", "drafts", self.drafts.len(), MAX_MEETING_DRAFTS);
        for (index, draft) in self.drafts.iter().enumerate() {
            let prefix = format!("drafts[{index}]");
            problems.extend(draft.proposal.problems(&format!("{prefix}.proposal")));
            problems.text(
                &format!("{prefix}.quote"),
                "The quote",
                &draft.quote,
                MAX_MEETING_QUOTE_CHARS,
            );
            problems.at_most(
                &format!("{prefix}.saidBy"),
                "The name",
                &draft.said_by,
                MAX_NAME_CHARS,
            );
        }
        problems.into_vec()
    }
}

/// Why a change to a meeting was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeetingError {
    /// Someone else changed it first.
    #[error("the meeting has changed since it was read: it is at version {actual}, not {expected}")]
    VersionConflict {
        /// The version the change was made against.
        expected: u64,
        /// The version it has now.
        actual: u64,
    },
    /// The meeting has no such draft.
    #[error("the meeting has no draft {0}")]
    NoSuchDraft(MeetingDraftId),
    /// The draft is no longer new.
    #[error("draft {draft} is {} and can no longer be changed", .state.to_lowercase())]
    Settled {
        /// The draft.
        draft: MeetingDraftId,
        /// Where it stands, in words.
        state: String,
    },
    /// The record filed is not of the draft's kind.
    #[error("draft {draft} is {}, not {}", article(*.kind), article(*.filed))]
    WrongKind {
        /// The draft.
        draft: MeetingDraftId,
        /// Its kind.
        kind: DraftKind,
        /// The kind the filing was.
        filed: DraftKind,
    },
    /// What was sent is not usable.
    #[error("{}", Problem::join(.0))]
    Invalid(Vec<Problem>),
}

fn article(kind: DraftKind) -> &'static str {
    match kind {
        DraftKind::Decision => "a decision",
        DraftKind::Expectation => "an expectation",
        DraftKind::Question => "a question",
    }
}

impl Meeting {
    /// Makes the stored meeting from what an app handed in for `owner`.
    /// Every draft starts new, numbered from `d1`. Every problem is
    /// returned, not only the first.
    pub fn from_filing(
        filing: NewMeeting,
        id: MeetingId,
        owner: Login,
        now: DateTime<Utc>,
    ) -> Result<Meeting, Vec<Problem>> {
        let problems = filing.problems();
        if !problems.is_empty() {
            return Err(problems);
        }
        let drafts = filing
            .drafts
            .into_iter()
            .zip(1u64..)
            .map(|(draft, number)| MeetingDraft {
                id: MeetingDraftId::numbered(number),
                kind: draft.proposal.kind,
                content: Some(DraftContent {
                    proposal: trimmed(draft.proposal),
                    quote: draft.quote.trim().to_owned(),
                    said_by: draft.said_by.trim().to_owned(),
                }),
                edited: false,
                state: MeetingDraftState::New,
            })
            .collect();
        Ok(Meeting {
            id,
            title: filing.title.trim().to_owned(),
            held_at: filing.held_at,
            source: filing.source,
            owner,
            notes: filing.notes.trim().to_owned(),
            skipped: filing.skipped,
            drafts,
            version: 1,
            created_at: now,
            updated_at: now,
        })
    }

    /// The draft with this id.
    pub fn draft(&self, id: &MeetingDraftId) -> Option<&MeetingDraft> {
        self.drafts.iter().find(|draft| &draft.id == id)
    }

    /// How many drafts still wait for the owner.
    pub fn new_drafts(&self) -> u32 {
        let count = self
            .drafts
            .iter()
            .filter(|draft| draft.state == MeetingDraftState::New)
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// True while a draft still waits for the owner.
    pub fn is_open(&self) -> bool {
        self.new_drafts() > 0
    }

    /// True while it holds something said in the meeting that is to be
    /// erased when its time is up: a draft that waits, or the drafting
    /// thread's notes (a meeting handed in with no draft has only those).
    pub fn holds_content(&self) -> bool {
        self.is_open() || !self.notes.is_empty()
    }

    /// When the drafts that are still new expire.
    pub fn expires_at(&self) -> DateTime<Utc> {
        self.created_at + TimeDelta::days(MEETING_DRAFT_DAYS)
    }

    /// Checks that `draft` is new and that the meeting is at
    /// `expected_version`: what every change to a draft needs. A store
    /// asks this before it files the record a confirmation makes.
    pub fn check_open(
        &self,
        draft: &MeetingDraftId,
        expected_version: u64,
    ) -> Result<&MeetingDraft, MeetingError> {
        if self.version != expected_version {
            return Err(MeetingError::VersionConflict {
                expected: expected_version,
                actual: self.version,
            });
        }
        let found = self
            .draft(draft)
            .ok_or_else(|| MeetingError::NoSuchDraft(draft.clone()))?;
        if found.state != MeetingDraftState::New {
            return Err(MeetingError::Settled {
                draft: draft.clone(),
                state: found.state.label().to_owned(),
            });
        }
        Ok(found)
    }

    /// The filing a confirmation of `draft` makes: the one the person
    /// sent, which must be of the draft's kind, or else the draft's own
    /// proposal as it stands.
    pub fn filing_for(
        &self,
        draft: &MeetingDraftId,
        expected_version: u64,
        sent: Option<DraftFiling>,
    ) -> Result<DraftFiling, MeetingError> {
        let found = self.check_open(draft, expected_version)?;
        match sent {
            Some(filing) if filing.kind() != found.kind => Err(MeetingError::WrongKind {
                draft: draft.clone(),
                kind: found.kind,
                filed: filing.kind(),
            }),
            Some(filing) => Ok(filing),
            None => match &found.content {
                Some(content) => content.proposal.filing().map_err(MeetingError::Invalid),
                // A new draft always has its content.
                None => Err(MeetingError::Settled {
                    draft: draft.clone(),
                    state: found.state.label().to_owned(),
                }),
            },
        }
    }

    /// Replaces what `draft` proposes. Its kind stays.
    pub fn edit(
        &mut self,
        draft: &MeetingDraftId,
        expected_version: u64,
        proposal: DraftProposal,
        now: DateTime<Utc>,
    ) -> Result<(), MeetingError> {
        let kind = self.check_open(draft, expected_version)?.kind;
        if proposal.kind != kind {
            return Err(MeetingError::WrongKind {
                draft: draft.clone(),
                kind,
                filed: proposal.kind,
            });
        }
        let problems = proposal.problems("proposal");
        if !problems.is_empty() {
            return Err(MeetingError::Invalid(problems));
        }
        let found = self.draft_mut(draft)?;
        if let Some(content) = &mut found.content {
            content.proposal = trimmed(proposal);
        }
        found.edited = true;
        self.changed(now);
        Ok(())
    }

    /// Marks `draft` confirmed as `record`, and erases what it held. The
    /// store files the record in the same step.
    pub fn confirm(
        &mut self,
        draft: &MeetingDraftId,
        expected_version: u64,
        record: RecordRef,
        now: DateTime<Utc>,
    ) -> Result<(), MeetingError> {
        self.check_open(draft, expected_version)?;
        self.settle(draft, MeetingDraftState::Confirmed { record, at: now })?;
        self.changed(now);
        Ok(())
    }

    /// Throws `draft` away, and erases what it held.
    pub fn discard(
        &mut self,
        draft: &MeetingDraftId,
        expected_version: u64,
        now: DateTime<Utc>,
    ) -> Result<(), MeetingError> {
        self.check_open(draft, expected_version)?;
        self.settle(draft, MeetingDraftState::Discarded { at: now })?;
        self.changed(now);
        Ok(())
    }

    /// Expires every draft still new [`MEETING_DRAFT_DAYS`] days after the
    /// meeting was handed in, and erases what it held, the thread's notes
    /// included (also when there was no draft at all). True when anything
    /// changed. The version stays: nobody moved.
    pub fn expire(&mut self, now: DateTime<Utc>) -> bool {
        if now < self.expires_at() || !self.holds_content() {
            return false;
        }
        for draft in &mut self.drafts {
            if draft.state == MeetingDraftState::New {
                draft.state = MeetingDraftState::Expired { at: now };
                draft.content = None;
            }
        }
        self.notes.clear();
        self.updated_at = now;
        true
    }

    fn draft_mut(&mut self, id: &MeetingDraftId) -> Result<&mut MeetingDraft, MeetingError> {
        self.drafts
            .iter_mut()
            .find(|draft| &draft.id == id)
            .ok_or_else(|| MeetingError::NoSuchDraft(id.clone()))
    }

    fn settle(
        &mut self,
        draft: &MeetingDraftId,
        state: MeetingDraftState,
    ) -> Result<(), MeetingError> {
        let found = self.draft_mut(draft)?;
        found.state = state;
        found.content = None;
        if !self.is_open() {
            self.notes.clear();
        }
        Ok(())
    }

    fn changed(&mut self, now: DateTime<Utc>) {
        self.version += 1;
        self.updated_at = now;
    }
}

/// A proposal as it is kept: its texts trimmed.
fn trimmed(proposal: DraftProposal) -> DraftProposal {
    DraftProposal {
        text: proposal.text.trim().to_owned(),
        detail: proposal.detail.trim().to_owned(),
        who_named: proposal.who_named.trim().to_owned(),
        options: proposal
            .options
            .iter()
            .map(|option| option.trim().to_owned())
            .collect(),
        ..proposal
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::{DateTime, NaiveDate, TimeZone, Utc};

    use super::*;
    use crate::testing::{login, repo};

    /// Ten in the morning UTC on the given day.
    pub(crate) fn morning(year: i32, month: u32, day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, 10, 0, 0).unwrap()
    }

    pub(crate) fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    pub(crate) fn expectation_draft() -> NewMeetingDraft {
        NewMeetingDraft {
            proposal: DraftProposal {
                kind: DraftKind::Expectation,
                text: "The wallet sync fix is merged".to_owned(),
                detail: "It blocks the next testnet build.".to_owned(),
                who: Some(NewParty::Person {
                    login: login("bruno"),
                }),
                who_named: "Bruno".to_owned(),
                due: Some(date(2026, 12, 22)),
                options: Vec::new(),
                project: Some(repo("dashpay/platform")),
            },
            quote: "Bruno: I can have the sync fix merged by Tuesday.".to_owned(),
            said_by: "Bruno".to_owned(),
        }
    }

    pub(crate) fn question_draft() -> NewMeetingDraft {
        NewMeetingDraft {
            proposal: DraftProposal {
                kind: DraftKind::Question,
                text: "Do we ship the light client in 5.2?".to_owned(),
                detail: String::new(),
                who: Some(NewParty::Person {
                    login: login("petra"),
                }),
                who_named: "Petra".to_owned(),
                due: None,
                options: vec!["Yes".to_owned(), "No".to_owned()],
                project: None,
            },
            quote: "Ana: we should ask Petra whether the light client ships in 5.2.".to_owned(),
            said_by: "Ana".to_owned(),
        }
    }

    pub(crate) fn decision_draft() -> NewMeetingDraft {
        NewMeetingDraft {
            proposal: DraftProposal {
                kind: DraftKind::Decision,
                text: "Which host runs the decisions service?".to_owned(),
                detail: "The team needs one place for it before January.".to_owned(),
                who: Some(NewParty::Person {
                    login: login("sam"),
                }),
                who_named: "Sam".to_owned(),
                due: None,
                options: vec!["A small server".to_owned(), "The build Mac".to_owned()],
                project: None,
            },
            quote: "Sam will decide where the decisions service runs.".to_owned(),
            said_by: "Ana".to_owned(),
        }
    }

    pub(crate) fn new_meeting() -> NewMeeting {
        NewMeeting {
            title: "Platform standup".to_owned(),
            held_at: morning(2026, 12, 18),
            source: MeetingSource::Pasted,
            notes: "Two people spoke over each other at the end; I left that part out.".to_owned(),
            skipped: 1,
            drafts: vec![expectation_draft(), question_draft(), decision_draft()],
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::testing::*;
    use super::*;
    use crate::testing::login;

    fn meeting() -> Meeting {
        Meeting::from_filing(
            new_meeting(),
            MeetingId::numbered(4),
            login("sam"),
            morning(2026, 12, 18),
        )
        .unwrap()
    }

    fn d(number: u64) -> MeetingDraftId {
        MeetingDraftId::numbered(number)
    }

    #[test]
    fn should_number_the_drafts_and_start_them_new() {
        let meeting = meeting();
        assert_eq!(meeting.version, 1);
        assert_eq!(meeting.new_drafts(), 3);
        assert!(meeting.is_open());
        let ids: Vec<&str> = meeting.drafts.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, vec!["d1", "d2", "d3"]);
        assert_eq!(meeting.drafts[1].kind, DraftKind::Question);
        assert!(
            meeting
                .drafts
                .iter()
                .all(|d| d.content.is_some() && !d.edited)
        );
    }

    #[test]
    fn should_refuse_a_meeting_with_a_bad_title_or_a_draft_without_a_quote() {
        let mut new = new_meeting();
        new.title = "Two\nlines".to_owned();
        new.drafts[0].quote = "  ".to_owned();
        new.drafts[1].proposal.text = String::new();
        new.drafts[2].proposal.who = Some(NewParty::Team {
            team: crate::ids::TeamName::parse("mobile").unwrap(),
        });
        let problems = Meeting::from_filing(
            new,
            MeetingId::numbered(1),
            login("sam"),
            morning(2026, 12, 18),
        )
        .unwrap_err();
        let fields: Vec<&str> = problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(
            fields,
            vec![
                "title",
                "drafts[0].quote",
                "drafts[1].proposal.text",
                "drafts[2].proposal.who"
            ]
        );
    }

    #[test]
    fn should_refuse_more_drafts_than_the_limit() {
        let mut new = new_meeting();
        new.drafts = vec![expectation_draft(); MAX_MEETING_DRAFTS + 1];
        let problems = new.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].field, "drafts");
    }

    #[test]
    fn should_edit_a_new_draft_and_keep_its_kind() {
        let mut meeting = meeting();
        let mut proposal = meeting.drafts[0].content.clone().unwrap().proposal;
        proposal.due = Some(date(2026, 12, 23));
        proposal.text = "  The wallet sync fix is merged and released ".to_owned();
        meeting
            .edit(&d(1), 1, proposal.clone(), morning(2026, 12, 19))
            .unwrap();
        assert_eq!(meeting.version, 2);
        let content = meeting.drafts[0].content.as_ref().unwrap();
        assert_eq!(
            content.proposal.text,
            "The wallet sync fix is merged and released"
        );
        assert_eq!(content.proposal.due, Some(date(2026, 12, 23)));
        assert!(meeting.drafts[0].edited);

        proposal.kind = DraftKind::Question;
        assert!(matches!(
            meeting.edit(&d(1), 2, proposal, morning(2026, 12, 19)),
            Err(MeetingError::WrongKind { .. })
        ));
    }

    #[test]
    fn should_refuse_a_change_made_against_an_old_version() {
        let mut meeting = meeting();
        meeting.discard(&d(2), 1, morning(2026, 12, 19)).unwrap();
        assert_eq!(
            meeting.discard(&d(3), 1, morning(2026, 12, 19)),
            Err(MeetingError::VersionConflict {
                expected: 1,
                actual: 2
            })
        );
    }

    #[test]
    fn should_erase_a_draft_once_it_is_confirmed_or_discarded() {
        let mut meeting = meeting();
        let record = RecordRef::Expectation {
            id: ExpectationId::numbered(7),
        };
        meeting
            .confirm(&d(1), 1, record.clone(), morning(2026, 12, 19))
            .unwrap();
        meeting.discard(&d(2), 2, morning(2026, 12, 19)).unwrap();
        assert_eq!(meeting.drafts[0].content, None);
        assert_eq!(
            meeting.drafts[0].state,
            MeetingDraftState::Confirmed {
                record,
                at: morning(2026, 12, 19)
            }
        );
        assert_eq!(meeting.drafts[1].content, None);
        assert_eq!(meeting.new_drafts(), 1);
        assert!(!meeting.notes.is_empty());
        assert!(matches!(
            meeting.discard(&d(1), 3, morning(2026, 12, 19)),
            Err(MeetingError::Settled { .. })
        ));
        meeting.discard(&d(3), 3, morning(2026, 12, 19)).unwrap();
        assert!(!meeting.is_open());
        assert_eq!(meeting.notes, "", "the notes go with the last new draft");
    }

    #[test]
    fn should_expire_new_drafts_after_their_days_and_erase_them() {
        let mut meeting = meeting();
        meeting.discard(&d(2), 1, morning(2026, 12, 19)).unwrap();
        assert!(!meeting.expire(morning(2026, 12, 31)));
        assert_eq!(meeting.new_drafts(), 2);
        let late = morning(2027, 1, 1);
        assert!(meeting.expire(late));
        assert_eq!(meeting.version, 2, "expiry does not raise the version");
        assert_eq!(
            meeting.drafts[0].state,
            MeetingDraftState::Expired { at: late }
        );
        assert!(meeting.drafts.iter().all(|d| d.content.is_none()));
        assert_eq!(meeting.notes, "");
        assert!(!meeting.expire(late), "once only");
    }

    #[test]
    fn should_build_the_filing_of_a_complete_expectation_or_question_only() {
        let meeting = meeting();
        match meeting.filing_for(&d(1), 1, None).unwrap() {
            DraftFiling::Expectation { filing } => {
                assert_eq!(filing.what, "The wallet sync fix is merged");
                assert_eq!(filing.due, date(2026, 12, 22));
            }
            other => panic!("{other:?}"),
        }
        match meeting.filing_for(&d(2), 1, None).unwrap() {
            DraftFiling::Question { filing } => {
                assert_eq!(filing.choices, vec!["Yes", "No"]);
            }
            other => panic!("{other:?}"),
        }
        let Err(MeetingError::Invalid(problems)) = meeting.filing_for(&d(3), 1, None) else {
            panic!("a decision needs its options written out");
        };
        assert_eq!(problems[0].field, "filing");

        let mut incomplete = meeting.drafts[0].content.clone().unwrap().proposal;
        incomplete.who = None;
        incomplete.due = None;
        let fields: Vec<String> = incomplete
            .filing()
            .unwrap_err()
            .into_iter()
            .map(|p| p.field)
            .collect();
        assert_eq!(fields, vec!["who", "due"]);
    }

    #[test]
    fn should_refuse_a_filing_of_another_kind_than_the_draft() {
        let meeting = meeting();
        let question = match meeting.filing_for(&d(2), 1, None).unwrap() {
            filing @ DraftFiling::Question { .. } => filing,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            meeting.filing_for(&d(1), 1, Some(question)).unwrap_err(),
            MeetingError::WrongKind {
                draft: d(1),
                kind: DraftKind::Expectation,
                filed: DraftKind::Question
            }
        );
        assert_eq!(
            meeting.filing_for(&d(9), 1, None).unwrap_err(),
            MeetingError::NoSuchDraft(d(9))
        );
    }

    #[test]
    fn should_say_what_went_wrong_in_plain_words() {
        assert_eq!(
            MeetingError::WrongKind {
                draft: d(1),
                kind: DraftKind::Expectation,
                filed: DraftKind::Question
            }
            .to_string(),
            "draft d1 is an expectation, not a question"
        );
        assert_eq!(
            MeetingError::Settled {
                draft: d(2),
                state: "Discarded".to_owned()
            }
            .to_string(),
            "draft d2 is discarded and can no longer be changed"
        );
    }

    #[test]
    fn should_erase_the_notes_of_a_meeting_with_no_drafts_when_its_time_is_up() {
        let mut empty = new_meeting();
        empty.drafts.clear();
        let mut meeting = Meeting::from_filing(
            empty,
            MeetingId::numbered(5),
            login("sam"),
            morning(2026, 12, 18),
        )
        .unwrap();
        assert!(!meeting.is_open());
        assert!(meeting.holds_content(), "its notes are still there");
        assert!(!meeting.expire(morning(2026, 12, 31)));
        assert!(meeting.expire(morning(2027, 1, 1)));
        assert!(meeting.notes.is_empty());
        assert!(!meeting.holds_content());
        assert!(!meeting.expire(morning(2027, 1, 2)));
    }
}
