//! Edits: every way a stored decision changes, with the rules for who may
//! make each change and when. The team's service and the local
//! store both change decisions only through these, so they cannot differ.
//!
//! An edit either applies completely or leaves the decision untouched. An
//! edit by a person or an agent raises the version by one. What a machine
//! observes or works out (a pull request's state, the level the rules give)
//! does not: it is not an edit, and must not make a person's edit conflict.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::decision::{
    ClosedByAgent, Decision, DecisionOption, Level, LevelOverride, OptionSource, Pick, ReadAt,
    Visibility,
};
use crate::grading::{Grading, GradingDepth};
use crate::ids::{DecisionId, LinkId, Login, OptionId, Repo, ThreadId};
use crate::limits::{MAX_NAME_CHARS, MAX_PERSON_SAID_CHARS, MAX_SHORT_REASON_CHARS};
use crate::link::{LinkTarget, NewLink, PullRequestObserved};
use crate::outcome::{Answer, Outcome, RecordedByAgent};
use crate::status::{DeferUntil, Status, StatusKind, TransitionError};
use crate::together::{TogetherError, names};
use crate::validate::{
    Problem, Problems, answer_problems, trusted_grading_problems, validate_decision,
};

/// Why an edit was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    /// Someone else changed the decision first.
    #[error(
        "the decision has changed since it was read: it is at version {actual}, not {expected}"
    )]
    VersionConflict {
        /// The version the edit was made against.
        expected: u64,
        /// The version the decision has now.
        actual: u64,
    },
    /// The status rules refused it.
    #[error(transparent)]
    Transition(#[from] TransitionError),
    /// The result would not be a valid decision.
    #[error("{}", Problem::join(.0))]
    Invalid(Vec<Problem>),
    /// Only the decider may make this edit.
    #[error("only the decider, {decider}, may do this")]
    NotTheDecider {
        /// The decision's decider.
        decider: Login,
    },
    /// Only the decider or whoever filed the decision may make this edit.
    #[error("only the decider, {decider}, or whoever filed the decision may change it")]
    NotAnOwner {
        /// The decision's decider.
        decider: Login,
    },
    /// The decision is past the point where this can change.
    #[error("a decision in status \"{status}\" can no longer be changed this way")]
    Closed {
        /// The status it has.
        status: StatusKind,
    },
    /// An agent closes only what its own person decides.
    #[error(
        "an agent can close only a decision that is its own person's to answer, and this one is {decider}'s"
    )]
    NotTheAgentsPersons {
        /// The decision's decider.
        decider: Login,
    },
    /// An agent never closes a decision that has its answer.
    #[error("an agent cannot close a decision that has been answered: this one is \"{status}\"")]
    AnsweredAlready {
        /// The status it has.
        status: StatusKind,
    },
    /// The rules for deciding with colleagues refused it.
    #[error(transparent)]
    Together(#[from] TogetherError),
    /// An agent records an answer only for the person it works for.
    #[error(
        "an agent can record an answer only on a decision that is its own person's to answer, and this one is {decider}'s"
    )]
    NotTheAgentsPersonsToAnswer {
        /// The decision's decider.
        decider: Login,
    },
    /// An agent records an answer only on a decision that its decider
    /// alone reads.
    #[error(
        "an agent can record an answer only on a local decision (L), which only its decider reads. {id} is {kind}: only {decider} can answer it, in PR Status"
    )]
    NotAnAgentsToAnswer {
        /// The decision.
        id: DecisionId,
        /// Its type in words, such as "a team decision".
        kind: &'static str,
        /// The decision's decider.
        decider: Login,
    },
    /// The decision has no such option.
    #[error("the decision has no option {0}")]
    NoSuchOption(OptionId),
    /// The decision has no such link.
    #[error("the decision has no link {0}")]
    NoSuchLink(LinkId),
}

/// One field of a decision set to a new value. In JSON:
/// `{"field":"dueAt","value":null}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "field", content = "value", rename_all = "camelCase")]
pub enum FieldChange {
    /// A new question.
    Question(String),
    /// A new "why it matters".
    WhyItMatters(String),
    /// Hand the decision to another person. Only the decider may.
    Decider(Login),
    /// The repository it is about, or none.
    Project(Option<Repo>),
    /// The part of the project, or none.
    Area(Option<String>),
    /// The "cannot be undone" mark.
    CannotBeUndone(bool),
    /// How much thought grading needs: `full`, `simple` or `trivial`.
    GradingDepth(GradingDepth),
    /// The author's pick, or none.
    AuthorPick(Option<Pick>),
    /// The decisions it must agree with. Replaces the whole list.
    LinkedDecisions(Vec<DecisionId>),
    /// Where its facts were read. Replaces the whole list.
    ReadAt(Vec<ReadAt>),
    /// The date an answer is needed by, or none.
    DueAt(Option<DateTime<Utc>>),
    /// A level set by hand, which wins over the rules; `null` goes back to
    /// the rules. Only the decider may.
    Level(Option<Level>),
}

impl FieldChange {
    /// The field in words, for a history line: "the question".
    pub fn label(&self) -> &'static str {
        match self {
            FieldChange::Question(_) => "the question",
            FieldChange::WhyItMatters(_) => "why it matters",
            FieldChange::Decider(_) => "the decider",
            FieldChange::Project(_) => "the project",
            FieldChange::Area(_) => "the area",
            FieldChange::CannotBeUndone(_) => "the \"cannot be undone\" mark",
            FieldChange::GradingDepth(_) => "how much thought grading needs",
            FieldChange::AuthorPick(_) => "the author's pick",
            FieldChange::LinkedDecisions(_) => "the linked decisions",
            FieldChange::ReadAt(_) => "where it was read",
            FieldChange::DueAt(_) => "the due date",
            FieldChange::Level(_) => "the importance",
        }
    }

    fn needs_the_decider(&self) -> bool {
        matches!(self, FieldChange::Decider(_) | FieldChange::Level(_))
    }
}

impl Decision {
    /// Refuses an edit made against another version than the current one.
    pub fn check_version(&self, expected: u64) -> Result<(), RuleError> {
        if self.version == expected {
            Ok(())
        } else {
            Err(RuleError::VersionConflict {
                expected,
                actual: self.version,
            })
        }
    }

    fn require_open(&self) -> Result<(), RuleError> {
        if self.is_open() {
            Ok(())
        } else {
            Err(RuleError::Closed {
                status: self.status.kind(),
            })
        }
    }

    fn require_owner(&self, who: &Login) -> Result<(), RuleError> {
        if self.is_owner(who) {
            Ok(())
        } else {
            Err(RuleError::NotAnOwner {
                decider: self.decider.clone(),
            })
        }
    }

    /// Keeps `changed` as the new state of this decision if it is a valid
    /// one, one version on.
    pub(crate) fn commit(
        &mut self,
        mut changed: Decision,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        let problems = validate_decision(&changed);
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        changed.settle_together(self, now);
        changed.version = self.version.saturating_add(1);
        changed.updated_at = now;
        *self = changed;
        Ok(())
    }

    /// Sets fields to new values. Allowed while the decision is open, for
    /// its decider and whoever filed it; handing it to another decider and
    /// overriding its level are the decider's alone.
    pub fn apply_changes(
        &mut self,
        changes: &[FieldChange],
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_open()?;
        self.require_owner(who)?;
        if changes.is_empty() {
            return Err(RuleError::Invalid(vec![Problem::new(
                "changes",
                "There is nothing to change.",
            )]));
        }
        if changes.iter().any(FieldChange::needs_the_decider) && !self.is_decider(who) {
            return Err(RuleError::NotTheDecider {
                decider: self.decider.clone(),
            });
        }
        if self.together.is_some() {
            for change in changes {
                match change {
                    // Whoever decides now is one of those who have to agree.
                    FieldChange::Decider(_) => return Err(TogetherError::CannotHandOver.into()),
                    FieldChange::Question(text) if text.trim() != self.question => {
                        self.check_question_is_free(who)?;
                    }
                    _ => {}
                }
            }
        }
        let mut changed = self.clone();
        for change in changes {
            match change.clone() {
                FieldChange::Question(text) => changed.question = text.trim().to_owned(),
                FieldChange::WhyItMatters(text) => changed.why_it_matters = text.trim().to_owned(),
                FieldChange::Decider(login) => changed.decider = login,
                FieldChange::Project(project) => changed.project = project,
                FieldChange::Area(area) => {
                    changed.area = area.map(|area| area.trim().to_owned());
                }
                FieldChange::CannotBeUndone(mark) => changed.cannot_be_undone = mark,
                FieldChange::GradingDepth(depth) => changed.grading_depth = depth,
                FieldChange::AuthorPick(pick) => changed.author_pick = pick,
                FieldChange::LinkedDecisions(linked) => changed.linked_decisions = linked,
                FieldChange::ReadAt(read_at) => changed.read_at = read_at,
                FieldChange::DueAt(due_at) => changed.due_at = due_at,
                FieldChange::Level(level) => {
                    changed.importance.overridden = level.map(|level| LevelOverride {
                        level,
                        by: who.clone(),
                        at: now,
                    });
                }
            }
        }
        self.commit(changed, now)
    }

    /// Changes who can read the decision, between the whole team and its
    /// readers. Only its decider may, whatever its status: one that was
    /// answered long ago can still hold something not everyone should read.
    ///
    /// It keeps its number, and its id gets the letter of its new type
    /// ([`DecisionId::typed`]). One shown to the whole team may not name a
    /// restricted decision, so a link to one has to go first. A local
    /// decision is in another register: it is moved, not changed.
    pub fn change_type(
        &mut self,
        to: Visibility,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        if !self.is_decider(who) {
            return Err(RuleError::NotTheDecider {
                decider: self.decider.clone(),
            });
        }
        let refused = |message: &str| {
            Err(RuleError::Invalid(vec![Problem::new(
                "visibility",
                message,
            )]))
        };
        if to == Visibility::Local || self.visibility == Visibility::Local {
            return refused(
                "A local decision is kept on one computer, so it is moved to or from the team's register, not changed.",
            );
        }
        if to == self.visibility {
            return refused(match to {
                Visibility::Team => "The whole team can read it already.",
                _ => "It is restricted already.",
            });
        }
        let mut changed = self.clone();
        changed.visibility = to;
        changed.id = changed.id.typed(to);
        self.commit(changed, now)
    }

    /// Adds an option. Anyone may propose one while the decision is open.
    /// It is marked as the filer's when the filer adds it, and as a
    /// person's otherwise. A graded decision then needs grading again:
    /// [`Decision::grading_is_stale`] says so.
    pub fn add_option(
        &mut self,
        mut option: DecisionOption,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_open()?;
        option.source = if &self.filed_by.login == who {
            OptionSource::Filer
        } else {
            OptionSource::Person
        };
        let mut changed = self.clone();
        changed.options.push(option);
        self.commit(changed, now)
    }

    /// Replaces the option that has `option`'s id, keeping who added it.
    /// For the decider and whoever filed the decision, while it is open.
    pub fn edit_option(
        &mut self,
        mut option: DecisionOption,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_open()?;
        self.require_owner(who)?;
        self.check_option_is_free(&option.id, who)?;
        let mut changed = self.clone();
        let Some(existing) = changed
            .options
            .iter_mut()
            .find(|existing| existing.id == option.id)
        else {
            return Err(RuleError::NoSuchOption(option.id));
        };
        option.source = existing.source;
        *existing = option;
        self.commit(changed, now)
    }

    /// Removes an option, and what the links say for it. For the decider
    /// and whoever filed the decision, while it is open. Refused when it
    /// would leave fewer than two options or an author's pick that names
    /// nothing.
    pub fn remove_option(
        &mut self,
        option: &OptionId,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_open()?;
        self.require_owner(who)?;
        if self.option(option).is_none() {
            return Err(RuleError::NoSuchOption(option.clone()));
        }
        self.check_option_is_free(option, who)?;
        if self.choice_names(option) {
            return Err(RuleError::Invalid(vec![Problem::new(
                "option",
                format!("You chose option {option}. Change your choice before you remove it."),
            )]));
        }
        let mut changed = self.clone();
        changed.options.retain(|existing| &existing.id != option);
        for link in &mut changed.links {
            link.on_choice.retain(|entry| &entry.option != option);
        }
        self.commit(changed, now)
    }

    /// Adds a link and returns the id it got. For the decider and whoever
    /// filed the decision, in any status that is not final: the pull
    /// request of work an answer started is attached after the answer.
    pub fn add_link(
        &mut self,
        link: NewLink,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<LinkId, RuleError> {
        self.require_not_final()?;
        self.require_owner(who)?;
        let id = self.next_link_id();
        let mut changed = self.clone();
        changed.links.push(link.into_link(id.clone(), who.clone()));
        self.commit(changed, now)?;
        Ok(id)
    }

    /// Removes a link. Same rules as adding one.
    pub fn remove_link(
        &mut self,
        link: &LinkId,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_not_final()?;
        self.require_owner(who)?;
        if !self.links.iter().any(|existing| &existing.id == link) {
            return Err(RuleError::NoSuchLink(link.clone()));
        }
        let mut changed = self.clone();
        changed.links.retain(|existing| &existing.id != link);
        self.commit(changed, now)
    }

    fn require_not_final(&self) -> Result<(), RuleError> {
        if self.status.is_final() {
            Err(RuleError::Closed {
                status: self.status.kind(),
            })
        } else {
            Ok(())
        }
    }

    /// Notes on a "work not started" link the thread it was started as, so
    /// it is never started twice. A store calls this when the action that
    /// started it reports back.
    pub fn mark_work_started(
        &mut self,
        link: &LinkId,
        thread: ThreadId,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        let mut changed = self.clone();
        let Some(found) = changed.links.iter_mut().find(|found| &found.id == link) else {
            return Err(RuleError::NoSuchLink(link.clone()));
        };
        let LinkTarget::Work { started, .. } = &mut found.target else {
            return Err(RuleError::Invalid(vec![Problem::new(
                "link",
                format!("Link {link} is not work to start."),
            )]));
        };
        *started = Some(thread);
        self.commit(changed, now)
    }

    /// Keeps a grading as the decision's latest, and puts the options the
    /// grader added onto the decision. Allowed while the decision is open.
    /// The grading is checked against the decision first
    /// ([`crate::grading::GradingReport::problems`]). The status does not
    /// move: the store moves it to "needs you" next, if the decision is
    /// ready.
    pub fn accept_grading(
        &mut self,
        grading: Grading,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.require_open()?;
        let problems = grading.report.problems(self);
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        let mut changed = self.clone();
        changed.options.extend(
            grading
                .report
                .added_options
                .iter()
                .cloned()
                .map(|added| added.into_option()),
        );
        changed.grading = Some(grading);
        self.commit(changed, now)
    }

    /// Records the decider's answer and moves the decision to "decided".
    /// Only the decider may, and only while the decision waits for them.
    /// Refused once a colleague is involved: the answer is then everyone's
    /// ([`Decision::decide_together`]), whatever program asks. A note that
    /// is empty is not kept.
    pub fn record_outcome(
        &mut self,
        answer: Answer,
        note: Option<&str>,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.answer_with(answer, false, note, who, now)
    }

    /// Records the grader's pick as the decider's answer, marked "not
    /// sure, trusting AI grading" ([`Outcome::trusted_grading`]): the
    /// decider checked a little and goes with the grading. As
    /// [`Decision::record_outcome`], and refused as well when the decision
    /// has no grading or `answer` is not the option its grader picked.
    pub fn record_trusted_outcome(
        &mut self,
        answer: Answer,
        note: Option<&str>,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.answer_with(answer, true, note, who, now)
    }

    fn answer_with(
        &mut self,
        answer: Answer,
        trusted_grading: bool,
        note: Option<&str>,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        self.check_can_decide(who)?;
        if let Some(together) = &self.together {
            return Err(TogetherError::NotAlone {
                colleagues: names(together.colleagues.iter().map(|one| &one.login)),
            }
            .into());
        }
        let mut problems = answer_problems(self, &answer, note);
        if trusted_grading {
            problems.extend(trusted_grading_problems(self, &answer));
        }
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        let mut changed = self.clone();
        changed.outcome = Some(Outcome {
            answer: answer.trimmed(),
            note: note
                .map(str::trim)
                .filter(|note| !note.is_empty())
                .map(str::to_owned),
            // The decider's login as the decision spells it.
            decided_by: self.decider.clone(),
            decided_at: now,
            recorded_by_agent: None,
            trusted_grading,
        });
        changed.status = Status::Decided;
        self.commit(changed, now)
    }

    /// Records an answer the decider gave somewhere else, such as in a chat
    /// with an agent of theirs, through that agent. This is the only way an
    /// agent answers a decision, and the limit on `recordOutcome` in
    /// [`crate::agent::AGENT_ACCESS`].
    ///
    /// It is narrower than what `who` may do themselves
    /// ([`Decision::record_outcome`]). The decision has to be one that only
    /// its decider reads ([`Visibility::is_the_deciders_alone`]): never a
    /// team or a restricted one, whose answer other people wait on and
    /// read. `who` has to be the decider. And `agent` has to carry the
    /// decider's own words, which are kept on the answer with the mark, so
    /// the decider sees what the record rests on. Everything else is as for
    /// the decider: the decision has to wait for them, and the answer has
    /// to be a valid one. Answers with the mark as it was kept.
    ///
    /// The register cannot tell whether the words are the decider's. What
    /// the answer plans still waits for the decider's own confirmation,
    /// which no agent can give.
    pub fn record_outcome_by_agent(
        &mut self,
        answer: Answer,
        note: Option<&str>,
        who: &Login,
        mut agent: RecordedByAgent,
        now: DateTime<Utc>,
    ) -> Result<RecordedByAgent, RuleError> {
        if !self.visibility.is_the_deciders_alone() || self.store() != self.visibility.store() {
            return Err(RuleError::NotAnAgentsToAnswer {
                id: self.id.clone(),
                kind: self.visibility.words(),
                decider: self.decider.clone(),
            });
        }
        if !self.is_decider(who) {
            return Err(RuleError::NotTheAgentsPersonsToAnswer {
                decider: self.decider.clone(),
            });
        }
        agent.person_said = agent.person_said.trim().to_owned();
        let mut problems = Problems::default();
        if agent.person_said.is_empty() {
            problems.add(
                "personSaid",
                "An agent records an answer only with what its person wrote. Copy their words that give the answer; never write them yourself.",
            );
        }
        problems.at_most(
            "personSaid",
            "What the person said",
            &agent.person_said,
            MAX_PERSON_SAID_CHARS,
        );
        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        let mut changed = self.clone();
        changed.record_outcome(answer, note, who, now)?;
        match changed.outcome.as_mut() {
            Some(outcome) => outcome.recorded_by_agent = Some(agent.clone()),
            // `record_outcome` always keeps one.
            None => return Err(TransitionError::OutcomeNeeded.into()),
        }
        *self = changed;
        Ok(agent)
    }

    /// Moves the decision to another status, if `who` may
    /// ([`Decision::check_move`]). "Decided" is refused here: it is reached
    /// only through [`Decision::record_outcome`]. A deferral needs a date
    /// that is still ahead, or an event with a name.
    pub fn move_to(
        &mut self,
        to: Status,
        who: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), RuleError> {
        if to.kind() == StatusKind::Decided {
            return Err(TransitionError::OutcomeNeeded.into());
        }
        self.check_move(&to, who)?;
        if let Status::Deferred { until, .. } = &to {
            let mut problems = Problems::default();
            match until {
                DeferUntil::Date { at } if *at <= now => {
                    problems.add("until.at", "The date to defer until has already passed.");
                }
                DeferUntil::Date { .. } => {}
                DeferUntil::Event { name } => {
                    problems.text("until.name", "The event's name", name, MAX_NAME_CHARS);
                }
            }
            let problems = problems.into_vec();
            if !problems.is_empty() {
                return Err(RuleError::Invalid(problems));
            }
        }
        let mut changed = self.clone();
        changed.status = to;
        self.commit(changed, now)
    }

    /// Closes the decision in its decider's name, through an agent of
    /// theirs: `to` is withdrawn, replaced or "not a decision". This is the
    /// only way an agent closes one, and the limit on `withdraw`, `replace`
    /// and `markNotADecision` in [`crate::agent::AGENT_ACCESS`].
    ///
    /// It is narrower than what `who` may do themselves
    /// ([`Decision::move_to`]). `who` has to be the decider: whoever only
    /// filed it may withdraw it, their agent may not. The decision has to be
    /// open: a person may say an answered one was replaced, an agent may
    /// not. Nobody else may be deciding it: an agent speaks for one person.
    /// And `agent` has to give a reason, which is kept on the record
    /// with the mark. Answers with the mark as it was kept.
    pub fn close_by_agent(
        &mut self,
        to: Status,
        who: &Login,
        mut agent: ClosedByAgent,
        now: DateTime<Utc>,
    ) -> Result<ClosedByAgent, RuleError> {
        let (from, to_kind) = (self.status.kind(), to.kind());
        if from.is_final() {
            return Err(TransitionError::Closed { from }.into());
        }
        if !to_kind.is_final() {
            return Err(TransitionError::NotAllowed { from, to: to_kind }.into());
        }
        if !self.is_decider(who) {
            return Err(RuleError::NotTheAgentsPersons {
                decider: self.decider.clone(),
            });
        }
        if !self.is_open() || self.outcome.is_some() {
            return Err(RuleError::AnsweredAlready { status: from });
        }
        if self.together.is_some() {
            return Err(TogetherError::NotForAnAgent.into());
        }
        agent.reason = agent.reason.trim().to_owned();
        let mut problems = Problems::default();
        if agent.reason.is_empty() {
            problems.add(
                "reason",
                "An agent has to say why it closes a decision. Give the reason.",
            );
        }
        problems.at_most(
            "reason",
            "The reason",
            &agent.reason,
            MAX_SHORT_REASON_CHARS,
        );
        let problems = problems.into_vec();
        if !problems.is_empty() {
            return Err(RuleError::Invalid(problems));
        }
        self.check_move(&to, who)?;
        let mut changed = self.clone();
        changed.status = to;
        changed.closed_by_agent = Some(agent.clone());
        self.commit(changed, now)?;
        Ok(agent)
    }

    /// Notes what an app saw of a pull request, on every link to it.
    /// Returns true when the state or head commit is new. This is not an
    /// edit: the version does not change. A report with the state and head
    /// already known changes nothing, so `observed_at` stays the time that
    /// state was first seen; a report without a head keeps the head known.
    pub fn observe_pull_request(
        &mut self,
        repo: &Repo,
        number: u64,
        seen: &PullRequestObserved,
    ) -> bool {
        let mut is_new = false;
        for link in &mut self.links {
            let LinkTarget::PullRequest {
                repo: linked,
                number: linked_number,
                observed,
            } = &mut link.target
            else {
                continue;
            };
            if linked != repo || *linked_number != number {
                continue;
            }
            let known_head = observed.as_ref().and_then(|known| known.head.clone());
            let head = seen.head.clone().or(known_head.clone());
            let same = observed.as_ref().is_some_and(|known| {
                known.state == seen.state
                    && match (&head, &known_head) {
                        (Some(new), Some(old)) => new.same_commit(old),
                        (None, None) => true,
                        _ => false,
                    }
            });
            if !same {
                *observed = Some(PullRequestObserved {
                    state: seen.state,
                    head,
                    observed_at: seen.observed_at,
                });
                is_new = true;
            }
        }
        is_new
    }

    /// Stores the level the rules give now. Returns true when it differs
    /// from the one stored. This is not an edit: the version does not
    /// change, and an override stays in place.
    pub fn set_computed_level(&mut self, level: Level) -> bool {
        let differs = self.importance.level != level;
        self.importance.level = level;
        differs
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::link::{Effect, OnChoice, PullRequestState};
    use crate::status::ResumeStatus;
    use crate::testing::{
        at, brief, decision, graded, grading_for, login, option, option_id, repo, sha, thread,
    };

    fn waiting() -> Decision {
        let mut record = graded(decision(1));
        record.status = Status::NeedsYou;
        record
    }

    fn sam() -> Login {
        login("sam")
    }

    fn ana() -> Login {
        login("ana")
    }

    fn bob() -> Login {
        login("bob")
    }

    #[test]
    fn should_refuse_an_edit_against_an_old_version() {
        let record = decision(1);
        assert_eq!(record.check_version(1), Ok(()));
        assert_eq!(
            record.check_version(3),
            Err(RuleError::VersionConflict {
                expected: 3,
                actual: 1
            })
        );
    }

    #[test]
    fn should_raise_the_version_by_one_with_every_edit() {
        let mut record = decision(1);
        record
            .apply_changes(
                &[
                    FieldChange::Question("  Which host should it be?  ".to_owned()),
                    FieldChange::Area(Some("service".to_owned())),
                ],
                &ana(),
                at(5),
            )
            .unwrap();
        assert_eq!(record.version, 2);
        assert_eq!(record.updated_at, at(5));
        assert_eq!(record.question, "Which host should it be?");
        assert_eq!(record.area.as_deref(), Some("service"));
        record
            .apply_changes(&[FieldChange::DueAt(Some(at(900)))], &sam(), at(6))
            .unwrap();
        assert_eq!(record.version, 3);
        assert_eq!(record.due_at, Some(at(900)));
    }

    #[test]
    fn should_leave_the_decision_untouched_when_an_edit_is_refused() {
        let mut record = decision(1);
        let before = record.clone();
        let error = record
            .apply_changes(
                &[
                    FieldChange::Area(Some("service".to_owned())),
                    FieldChange::Question("No question mark".to_owned()),
                ],
                &sam(),
                at(5),
            )
            .unwrap_err();
        let RuleError::Invalid(problems) = error else {
            panic!("expected Invalid, got {error:?}");
        };
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].field, "question");
        assert_eq!(record, before);
    }

    #[test]
    fn should_let_only_owners_edit_fields() {
        let mut record = decision(1);
        assert_eq!(
            record.apply_changes(&[FieldChange::CannotBeUndone(true)], &bob(), at(1)),
            Err(RuleError::NotAnOwner { decider: sam() })
        );
        assert_eq!(
            record.apply_changes(&[], &sam(), at(1)),
            Err(RuleError::Invalid(vec![Problem::new(
                "changes",
                "There is nothing to change."
            )]))
        );
    }

    #[test]
    fn should_let_either_owner_say_how_much_thought_grading_needs() {
        let mut record = decision(1);
        assert_eq!(record.grading_depth, GradingDepth::Full);
        assert_eq!(
            record.apply_changes(
                &[FieldChange::GradingDepth(GradingDepth::Simple)],
                &bob(),
                at(1)
            ),
            Err(RuleError::NotAnOwner { decider: sam() })
        );
        // Whoever filed it may, and so may the decider.
        record
            .apply_changes(
                &[FieldChange::GradingDepth(GradingDepth::Simple)],
                &ana(),
                at(2),
            )
            .unwrap();
        assert_eq!(record.grading_depth, GradingDepth::Simple);
        assert_eq!(record.version, 2);
        record
            .apply_changes(
                &[FieldChange::GradingDepth(GradingDepth::Trivial)],
                &sam(),
                at(3),
            )
            .unwrap();
        assert_eq!(record.grading_depth, GradingDepth::Trivial);
        assert_eq!(record.version, 3);
        assert_eq!(
            record.grading_plan().effort,
            crate::grading::GradingEffort::Medium
        );
    }

    #[test]
    fn should_let_only_the_decider_hand_over_or_override_the_level() {
        let mut record = decision(1);
        assert_eq!(
            record.apply_changes(&[FieldChange::Decider(bob())], &ana(), at(1)),
            Err(RuleError::NotTheDecider { decider: sam() })
        );
        assert_eq!(
            record.apply_changes(&[FieldChange::Level(Some(Level::Critical))], &ana(), at(1)),
            Err(RuleError::NotTheDecider { decider: sam() })
        );
        record
            .apply_changes(&[FieldChange::Level(Some(Level::Critical))], &sam(), at(2))
            .unwrap();
        assert_eq!(
            record.importance.overridden,
            Some(LevelOverride {
                level: Level::Critical,
                by: sam(),
                at: at(2)
            })
        );
        assert_eq!(record.importance.effective(), Level::Critical);
        record
            .apply_changes(&[FieldChange::Level(None)], &sam(), at(3))
            .unwrap();
        assert_eq!(record.importance.overridden, None);

        record
            .apply_changes(&[FieldChange::Decider(bob())], &sam(), at(4))
            .unwrap();
        assert!(record.is_decider(&bob()));
        // Sam handed it over, so it is no longer Sam's to change.
        assert_eq!(
            record.apply_changes(&[FieldChange::Level(None)], &sam(), at(5)),
            Err(RuleError::NotAnOwner { decider: bob() })
        );
    }

    #[test]
    fn should_refuse_field_edits_once_answered() {
        let mut record = waiting();
        record
            .record_outcome(Answer::option(option_id("A")), None, &sam(), at(1))
            .unwrap();
        assert_eq!(
            record.apply_changes(&[FieldChange::CannotBeUndone(true)], &sam(), at(2)),
            Err(RuleError::Closed {
                status: StatusKind::Decided
            })
        );
        assert_eq!(
            record.add_option(option("C"), &sam(), at(2)),
            Err(RuleError::Closed {
                status: StatusKind::Decided
            })
        );
    }

    #[test]
    fn should_write_field_changes_as_field_and_value() {
        assert_eq!(
            serde_json::to_string(&FieldChange::DueAt(None)).unwrap(),
            r#"{"field":"dueAt","value":null}"#
        );
        assert_eq!(
            serde_json::to_string(&FieldChange::Level(Some(Level::High))).unwrap(),
            r#"{"field":"level","value":"high"}"#
        );
        assert_eq!(
            serde_json::from_str::<FieldChange>(r#"{"field":"cannotBeUndone","value":true}"#)
                .unwrap(),
            FieldChange::CannotBeUndone(true)
        );
        assert_eq!(
            serde_json::from_str::<FieldChange>(r#"{"field":"project","value":null}"#).unwrap(),
            FieldChange::Project(None)
        );
        assert_eq!(
            serde_json::to_string(&FieldChange::GradingDepth(GradingDepth::Simple)).unwrap(),
            r#"{"field":"gradingDepth","value":"simple"}"#
        );
        assert_eq!(
            serde_json::from_str::<FieldChange>(r#"{"field":"gradingDepth","value":"trivial"}"#)
                .unwrap(),
            FieldChange::GradingDepth(GradingDepth::Trivial)
        );
        assert!(
            serde_json::from_str::<FieldChange>(r#"{"field":"gradingDepth","value":"none"}"#)
                .is_err()
        );
        assert_eq!(FieldChange::DueAt(None).label(), "the due date");
        assert_eq!(
            FieldChange::GradingDepth(GradingDepth::Full).label(),
            "how much thought grading needs"
        );
    }

    #[test]
    fn should_let_anyone_propose_an_option_and_mark_whose_it_is() {
        let mut record = decision(1);
        record.add_option(option("C"), &bob(), at(1)).unwrap();
        record.add_option(option("D"), &ana(), at(2)).unwrap();
        assert_eq!(record.options[2].source, OptionSource::Person);
        assert_eq!(record.options[3].source, OptionSource::Filer);
        assert_eq!(record.version, 3);
        let error = record.add_option(option("c"), &bob(), at(3)).unwrap_err();
        assert!(matches!(error, RuleError::Invalid(_)));
        assert_eq!(record.options.len(), 4);
    }

    #[test]
    fn should_make_a_graded_decision_stale_when_an_option_is_added() {
        let mut record = waiting();
        assert!(!record.grading_is_stale());
        record.add_option(option("C"), &bob(), at(1)).unwrap();
        assert!(record.grading_is_stale());
        // It stays with its decider; a new grading is only asked for.
        assert_eq!(record.status, Status::NeedsYou);
    }

    #[test]
    fn should_edit_an_option_in_place_and_keep_whose_it_is() {
        let mut record = decision(1);
        record.add_option(option("C"), &bob(), at(1)).unwrap();
        let mut edited = option("C");
        edited.title = "A better title".to_owned();
        assert_eq!(
            record.edit_option(edited.clone(), &bob(), at(2)),
            Err(RuleError::NotAnOwner { decider: sam() })
        );
        record.edit_option(edited, &ana(), at(2)).unwrap();
        assert_eq!(record.options[2].title, "A better title");
        assert_eq!(record.options[2].source, OptionSource::Person);
        assert_eq!(
            record.edit_option(option("Z"), &sam(), at(3)),
            Err(RuleError::NoSuchOption(option_id("Z")))
        );
    }

    #[test]
    fn should_remove_an_option_with_what_the_links_say_for_it() {
        let mut record = decision(1);
        record.add_option(option("C"), &sam(), at(1)).unwrap();
        let mut link = NewLink::blocks(LinkTarget::Thread {
            thread: thread("t1"),
        });
        link.on_choice = vec![
            OnChoice {
                option: option_id("C"),
                effect: Effect::Skip,
            },
            OnChoice {
                option: option_id("B"),
                effect: Effect::Skip,
            },
        ];
        record.add_link(link, &sam(), at(2)).unwrap();
        record
            .remove_option(&option_id("C"), &sam(), at(3))
            .unwrap();
        assert_eq!(record.options.len(), 2);
        assert_eq!(record.links[0].on_choice.len(), 1);
        assert_eq!(record.links[0].on_choice[0].option, option_id("B"));
        assert_eq!(
            record.remove_option(&option_id("C"), &sam(), at(4)),
            Err(RuleError::NoSuchOption(option_id("C")))
        );
    }

    #[test]
    fn should_refuse_removing_an_option_the_decision_cannot_lose() {
        // The fixture's author picks A, and there are only two options.
        let mut record = decision(1);
        let error = record
            .remove_option(&option_id("A"), &sam(), at(1))
            .unwrap_err();
        let RuleError::Invalid(problems) = error else {
            panic!("expected Invalid, got {error:?}");
        };
        let fields: Vec<&str> = problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, vec!["options", "authorPick.option"]);
        assert_eq!(record.options.len(), 2);
    }

    #[test]
    fn should_number_added_links_and_remove_them_by_id() {
        let mut record = decision(1);
        let first = record
            .add_link(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
                &ana(),
                at(1),
            )
            .unwrap();
        let second = record
            .add_link(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 6)),
                &sam(),
                at(2),
            )
            .unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("1", "2"));
        assert_eq!(record.links[0].added_by, ana());
        assert_eq!(record.links[1].added_by, sam());
        assert_eq!(
            record.add_link(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 7)),
                &bob(),
                at(3)
            ),
            Err(RuleError::NotAnOwner { decider: sam() })
        );
        record.remove_link(&first, &sam(), at(4)).unwrap();
        assert_eq!(record.links.len(), 1);
        assert_eq!(
            record.remove_link(&first, &sam(), at(5)),
            Err(RuleError::NoSuchLink(first.clone()))
        );
        // Ids are not reused while a higher one is in use.
        let third = record
            .add_link(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 8)),
                &sam(),
                at(6),
            )
            .unwrap();
        assert_eq!(third.as_str(), "3");
    }

    #[test]
    fn should_attach_links_after_the_answer_but_not_after_closing() {
        let mut record = waiting();
        record
            .record_outcome(Answer::option(option_id("A")), None, &sam(), at(1))
            .unwrap();
        assert!(
            record
                .add_link(
                    NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
                    &sam(),
                    at(2)
                )
                .is_ok()
        );
        record
            .move_to(
                Status::Replaced {
                    by: DecisionId::service(2),
                },
                &sam(),
                at(3),
            )
            .unwrap();
        assert_eq!(
            record.add_link(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 6)),
                &sam(),
                at(4)
            ),
            Err(RuleError::Closed {
                status: StatusKind::Replaced
            })
        );
    }

    fn agent(reason: &str) -> ClosedByAgent {
        ClosedByAgent {
            computer: Some("decide on Sam's Mac".to_owned()),
            thread: Some(thread("thr_1")),
            reason: reason.to_owned(),
        }
    }

    fn every_close() -> [Status; 3] {
        [
            Status::Withdrawn,
            Status::NotADecision,
            Status::Replaced {
                by: DecisionId::service(2),
            },
        ]
    }

    #[test]
    fn should_let_an_agent_close_an_open_decision_its_person_decides_and_mark_it() {
        for to in every_close() {
            let mut record = waiting();
            let version = record.version;
            record
                .close_by_agent(
                    to.clone(),
                    &login("SAM"),
                    agent("  The release shipped without it. "),
                    at(5),
                )
                .unwrap();
            assert_eq!(record.status, to);
            assert_eq!(record.version, version + 1);
            assert_eq!(record.updated_at, at(5));
            assert_eq!(
                record.closed_by_agent,
                Some(agent("The release shipped without it."))
            );
            assert_eq!(record.outcome, None);
        }
        // Whatever open status it has, put aside included.
        for from in [
            Status::Draft,
            Status::Grading,
            Status::Deferred {
                until: DeferUntil::Date { at: at(900) },
                return_to: ResumeStatus::NeedsYou,
            },
        ] {
            let mut record = decision(1);
            record.status = from;
            record
                .close_by_agent(Status::Withdrawn, &sam(), agent("Old."), at(5))
                .unwrap();
            assert_eq!(record.status, Status::Withdrawn);
        }
        // A person's own close never carries the mark.
        let mut record = waiting();
        record.move_to(Status::Withdrawn, &sam(), at(5)).unwrap();
        assert_eq!(record.closed_by_agent, None);
    }

    fn recorder(said: &str) -> RecordedByAgent {
        RecordedByAgent {
            computer: Some("decide on Sam's Mac".to_owned()),
            thread: Some(thread("thr_1")),
            person_said: said.to_owned(),
        }
    }

    /// A local decision that waits for sam: the one kind an agent answers.
    fn waiting_local() -> Decision {
        let mut record = waiting();
        record.id = DecisionId::local(1);
        record.visibility = Visibility::Local;
        record
    }

    #[test]
    fn should_let_an_agent_record_its_persons_answer_on_a_local_decision_and_mark_it() {
        let mut record = waiting_local();
        let version = record.version;
        let kept = record
            .record_outcome_by_agent(
                Answer::option(option_id("B")),
                Some(" Start small. "),
                &login("SAM"),
                recorder("  L-1 B  "),
                at(5),
            )
            .unwrap();
        assert_eq!(kept, recorder("L-1 B"));
        assert_eq!(record.status, Status::Decided);
        assert_eq!(record.version, version + 1);
        assert_eq!(record.updated_at, at(5));
        let outcome = record.outcome.unwrap();
        assert_eq!(outcome.answer, Answer::option(option_id("B")));
        assert_eq!(outcome.note.as_deref(), Some("Start small."));
        assert_eq!(outcome.decided_by, sam());
        assert_eq!(outcome.recorded_by_agent, Some(recorder("L-1 B")));

        // The person's own answer never carries the mark.
        let mut own = waiting_local();
        own.record_outcome(Answer::option(option_id("B")), None, &sam(), at(5))
            .unwrap();
        assert_eq!(own.outcome.unwrap().recorded_by_agent, None);
    }

    #[test]
    fn should_refuse_an_agent_an_answer_on_a_decision_other_people_read() {
        for (id, visibility, kind) in [
            (DecisionId::service(1), Visibility::Team, "a team decision"),
            (
                DecisionId::restricted(1),
                Visibility::Restricted,
                "a restricted decision",
            ),
        ] {
            let mut record = waiting();
            record.id = id.clone();
            record.visibility = visibility;
            let before = record.clone();
            assert_eq!(
                record.record_outcome_by_agent(
                    Answer::option(option_id("A")),
                    None,
                    &sam(),
                    recorder("Go with A."),
                    at(5)
                ),
                Err(RuleError::NotAnAgentsToAnswer {
                    id,
                    kind,
                    decider: sam(),
                })
            );
            assert_eq!(record, before);
        }
        // Only a decision that only its decider reads counts, and a local
        // one is the only such type.
        assert!(Visibility::Local.is_the_deciders_alone());
        assert!(!Visibility::Team.is_the_deciders_alone());
        assert!(!Visibility::Restricted.is_the_deciders_alone());
    }

    #[test]
    fn should_hold_an_agents_answer_to_the_decider_their_words_and_a_waiting_decision() {
        let answer = || Answer::option(option_id("A"));
        // Somebody else's decision.
        let mut record = waiting_local();
        assert_eq!(
            record.record_outcome_by_agent(answer(), None, &ana(), recorder("A"), at(5)),
            Err(RuleError::NotTheAgentsPersonsToAnswer { decider: sam() })
        );
        // No words, or more than fit.
        for said in ["", "   ", &"x".repeat(MAX_PERSON_SAID_CHARS + 1)] {
            let Err(RuleError::Invalid(problems)) =
                record.record_outcome_by_agent(answer(), None, &sam(), recorder(said), at(5))
            else {
                panic!("{said:?} should have been refused");
            };
            assert_eq!(problems[0].field, "personSaid");
        }
        // An option the decision does not have.
        assert!(matches!(
            record.record_outcome_by_agent(
                Answer::option(option_id("Z")),
                None,
                &sam(),
                recorder("Z"),
                at(5)
            ),
            Err(RuleError::Invalid(_))
        ));
        assert_eq!(record, waiting_local());
        // One that does not wait for its answer: put aside, answered, closed.
        for status in [
            Status::Deferred {
                until: DeferUntil::Date { at: at(900) },
                return_to: ResumeStatus::NeedsYou,
            },
            Status::Decided,
            Status::Withdrawn,
        ] {
            let mut record = waiting_local();
            record.status = status;
            assert!(matches!(
                record.record_outcome_by_agent(answer(), None, &sam(), recorder("A"), at(5)),
                Err(RuleError::Transition(_))
            ));
            assert_eq!(record.outcome, None);
        }
    }

    #[test]
    fn should_refuse_an_agent_a_decision_somebody_else_decides() {
        // Ana filed it and Sam decides it. Ana may withdraw it herself;
        // her agent may not, and neither may a stranger's.
        for who in [ana(), bob()] {
            for to in every_close() {
                let mut record = waiting();
                let before = record.clone();
                let error = record
                    .close_by_agent(to, &who, agent("Old."), at(5))
                    .unwrap_err();
                assert_eq!(error, RuleError::NotTheAgentsPersons { decider: sam() });
                assert_eq!(
                    error.to_string(),
                    "an agent can close only a decision that is its own person's to answer, and this one is sam's"
                );
                assert_eq!(record, before);
            }
        }
        assert_eq!(waiting().move_to(Status::Withdrawn, &ana(), at(5)), Ok(()));
    }

    #[test]
    fn should_refuse_an_agent_a_decision_that_was_answered() {
        let mut answered = waiting();
        answered
            .record_outcome(Answer::option(option_id("A")), None, &sam(), at(1))
            .unwrap();
        for status in [Status::Decided, Status::CarriedOut, Status::Done] {
            for to in every_close() {
                let mut record = answered.clone();
                record.status = status.clone();
                let before = record.clone();
                assert_eq!(
                    record.close_by_agent(to, &sam(), agent("Old."), at(5)),
                    Err(RuleError::AnsweredAlready {
                        status: status.kind()
                    })
                );
                assert_eq!(record, before);
            }
        }
        // The person themselves may say another one took its place.
        assert_eq!(
            answered.move_to(every_close()[2].clone(), &sam(), at(5)),
            Ok(())
        );
        // One that is closed stays as it was closed.
        let mut closed = waiting();
        closed.move_to(Status::Withdrawn, &sam(), at(5)).unwrap();
        for to in every_close() {
            assert_eq!(
                closed.close_by_agent(to, &sam(), agent("Old."), at(6)),
                Err(RuleError::Transition(TransitionError::Closed {
                    from: StatusKind::Withdrawn
                }))
            );
        }
    }

    #[test]
    fn should_ask_an_agent_for_a_reason_of_a_sensible_length() {
        let mut record = waiting();
        let before = record.clone();
        for (reason, says) in [
            ("", "Give the reason"),
            (" \n ", "Give the reason"),
            (
                "x".repeat(MAX_SHORT_REASON_CHARS + 1).as_str(),
                "the most is",
            ),
        ] {
            let RuleError::Invalid(problems) = record
                .close_by_agent(Status::Withdrawn, &sam(), agent(reason), at(5))
                .unwrap_err()
            else {
                panic!("expected Invalid for {reason:?}");
            };
            assert_eq!(problems.len(), 1);
            assert_eq!(problems[0].field, "reason");
            assert!(problems[0].message.contains(says), "{}", problems[0]);
            assert_eq!(record, before);
        }
        record
            .close_by_agent(
                Status::Withdrawn,
                &sam(),
                agent(&"x".repeat(MAX_SHORT_REASON_CHARS)),
                at(5),
            )
            .unwrap();
    }

    #[test]
    fn should_let_an_agent_do_nothing_but_close_this_way() {
        for to in [
            Status::Decided,
            Status::NeedsYou,
            Status::CarriedOut,
            Status::Done,
            Status::Deferred {
                until: DeferUntil::Date { at: at(900) },
                return_to: ResumeStatus::NeedsYou,
            },
        ] {
            let mut record = waiting();
            assert_eq!(
                record.close_by_agent(to.clone(), &sam(), agent("Old."), at(5)),
                Err(RuleError::Transition(TransitionError::NotAllowed {
                    from: StatusKind::NeedsYou,
                    to: to.kind()
                }))
            );
        }
        // The rules of a replacement hold for it as for a person.
        let mut record = waiting();
        let by = |by: DecisionId| Status::Replaced { by };
        assert_eq!(
            record.close_by_agent(by(record.id.clone()), &sam(), agent("Old."), at(5)),
            Err(RuleError::Transition(TransitionError::ReplacedByItself))
        );
        assert_eq!(
            record.close_by_agent(by(DecisionId::local(3)), &sam(), agent("Old."), at(5)),
            Err(RuleError::Transition(TransitionError::ReplacedAcrossStores))
        );
        assert_eq!(record.closed_by_agent, None);
    }

    #[test]
    fn should_note_the_thread_work_was_started_as() {
        let mut record = decision(1);
        let work = record
            .add_link(
                NewLink::blocks(LinkTarget::Work {
                    brief: brief("Do it"),
                    started: None,
                }),
                &sam(),
                at(1),
            )
            .unwrap();
        let other = record
            .add_link(
                NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5)),
                &sam(),
                at(2),
            )
            .unwrap();
        record
            .mark_work_started(&work, thread("t9"), at(3))
            .unwrap();
        assert!(matches!(
            &record.links[0].target,
            LinkTarget::Work { started: Some(started), .. } if started == &thread("t9")
        ));
        assert!(matches!(
            record.mark_work_started(&other, thread("t9"), at(4)),
            Err(RuleError::Invalid(_))
        ));
        assert_eq!(
            record.mark_work_started(&LinkId::numbered(99), thread("t9"), at(4)),
            Err(RuleError::NoSuchLink(LinkId::numbered(99)))
        );
    }

    #[test]
    fn should_keep_a_grading_and_the_options_it_added() {
        let mut record = decision(1);
        record.status = Status::Grading;
        let mut grading = grading_for(&record);
        grading.report.added_options = vec![crate::grading::ProposedOption {
            id: option_id("C"),
            title: "Decide later".to_owned(),
            what_it_means: "Leave it open.".to_owned(),
            what_happens_next: "Nothing until then.".to_owned(),
            effort: crate::decision::OptionEffort::None,
            can_be_undone: true,
        }];
        let mut grade = grading.report.grades[0].clone();
        grade.option = option_id("C");
        grading.report.grades.push(grade);
        record.accept_grading(grading.clone(), at(20)).unwrap();
        assert_eq!(record.options.len(), 3);
        assert_eq!(record.options[2].source, OptionSource::Grader);
        assert_eq!(record.grading, Some(grading));
        assert_eq!(record.version, 2);
        assert_eq!(record.status, Status::Grading);
        assert!(!record.grading_is_stale());
        assert_eq!(record.move_to(Status::NeedsYou, &ana(), at(21)), Ok(()));
    }

    #[test]
    fn should_refuse_a_grading_that_does_not_cover_the_decision() {
        let mut record = decision(1);
        record.status = Status::Grading;
        let mut grading = grading_for(&record);
        grading.report.grades.pop();
        let before = record.clone();
        assert!(matches!(
            record.accept_grading(grading, at(20)),
            Err(RuleError::Invalid(_))
        ));
        assert_eq!(record, before);

        let mut answered = waiting();
        answered
            .record_outcome(Answer::option(option_id("A")), None, &sam(), at(1))
            .unwrap();
        let grading = grading_for(&answered);
        assert_eq!(
            answered.accept_grading(grading, at(20)),
            Err(RuleError::Closed {
                status: StatusKind::Decided
            })
        );
    }

    #[test]
    fn should_record_the_deciders_answer() {
        let mut record = waiting();
        let version = record.version;
        record
            .record_outcome(
                Answer::option(option_id("B")),
                Some("  Start small. "),
                &login("SAM"),
                at(30),
            )
            .unwrap();
        assert_eq!(record.status, Status::Decided);
        assert_eq!(record.version, version + 1);
        assert_eq!(
            record.outcome,
            Some(Outcome {
                answer: Answer::option(option_id("B")),
                note: Some("Start small.".to_owned()),
                decided_by: sam(),
                decided_at: at(30),
                recorded_by_agent: None,
                trusted_grading: false,
            })
        );
        // The login is kept as the decision spells it.
        assert_eq!(record.outcome.unwrap().decided_by.as_str(), "sam");
    }

    #[test]
    fn should_record_the_graders_pick_as_an_answer_that_trusted_the_grading() {
        let mut record = waiting();
        let pick = record.grading.as_ref().unwrap().report.pick.option.clone();
        record
            .record_trusted_outcome(Answer::option(pick.clone()), None, &sam(), at(30))
            .unwrap();
        assert_eq!(record.status, Status::Decided);
        assert_eq!(
            record.outcome,
            Some(Outcome {
                answer: Answer::option(pick),
                note: None,
                decided_by: sam(),
                decided_at: at(30),
                recorded_by_agent: None,
                trusted_grading: true,
            })
        );
    }

    #[test]
    fn should_refuse_to_trust_a_grading_for_any_answer_but_its_pick() {
        let fields = |result: Result<(), RuleError>| match result {
            Err(RuleError::Invalid(problems)) => problems
                .into_iter()
                .map(|problem| problem.field)
                .collect::<Vec<_>>(),
            other => panic!("expected problems, got {other:?}"),
        };

        let mut record = waiting();
        let before = record.clone();
        let pick = record.grading.as_ref().unwrap().report.pick.option.clone();
        let another = record
            .options
            .iter()
            .map(|option| option.id.clone())
            .find(|id| id != &pick)
            .unwrap();
        assert_eq!(
            fields(record.record_trusted_outcome(Answer::option(another), None, &sam(), at(30))),
            vec!["trustedGrading"]
        );
        assert_eq!(
            fields(record.record_trusted_outcome(
                Answer::Other {
                    text: "Whatever the grader says.".to_owned()
                },
                None,
                &sam(),
                at(30),
            )),
            vec!["trustedGrading"]
        );
        assert_eq!(record, before);

        // Without a grading there is nothing to go with.
        let mut ungraded = waiting();
        ungraded.grading = None;
        assert_eq!(
            fields(ungraded.record_trusted_outcome(Answer::option(pick), None, &sam(), at(30))),
            vec!["trustedGrading"]
        );
        assert_eq!(ungraded.outcome, None);
    }

    #[test]
    fn should_refuse_an_answer_from_anyone_but_the_decider() {
        let mut record = waiting();
        let before = record.clone();
        assert_eq!(
            record.record_outcome(Answer::option(option_id("B")), None, &ana(), at(30)),
            Err(RuleError::Transition(TransitionError::NotTheDecider {
                decider: sam()
            }))
        );
        assert_eq!(record, before);
    }

    #[test]
    fn should_refuse_an_answer_that_names_no_option_or_says_nothing() {
        let mut record = waiting();
        assert!(matches!(
            record.record_outcome(Answer::option(option_id("Z")), None, &sam(), at(30)),
            Err(RuleError::Invalid(_))
        ));
        assert!(matches!(
            record.record_outcome(
                Answer::Other {
                    text: "  ".to_owned()
                },
                None,
                &sam(),
                at(30)
            ),
            Err(RuleError::Invalid(_))
        ));
        record
            .record_outcome(
                Answer::Other {
                    text: " Neither: ask again in March. ".to_owned(),
                },
                Some("   "),
                &sam(),
                at(30),
            )
            .unwrap();
        let outcome = record.outcome.unwrap();
        assert_eq!(
            outcome.answer,
            Answer::Other {
                text: "Neither: ask again in March.".to_owned()
            }
        );
        assert_eq!(outcome.note, None);
    }

    #[test]
    fn should_refuse_a_second_answer() {
        let mut record = waiting();
        record
            .record_outcome(Answer::option(option_id("A")), None, &sam(), at(30))
            .unwrap();
        assert!(matches!(
            record.record_outcome(Answer::option(option_id("B")), None, &sam(), at(31)),
            Err(RuleError::Transition(TransitionError::NotAllowed { .. }))
        ));
    }

    #[test]
    fn should_reach_decided_only_through_an_outcome() {
        let mut record = waiting();
        assert_eq!(
            record.move_to(Status::Decided, &sam(), at(1)),
            Err(RuleError::Transition(TransitionError::OutcomeNeeded))
        );
        assert_eq!(record.outcome, None);
    }

    #[test]
    fn should_defer_and_bring_back() {
        let mut record = waiting();
        let until = DeferUntil::Date { at: at(600) };
        let deferred = record.status.deferred(until.clone()).unwrap();
        record.move_to(deferred, &sam(), at(1)).unwrap();
        assert_eq!(
            record.status,
            Status::Deferred {
                until,
                return_to: ResumeStatus::NeedsYou
            }
        );
        let back = record.status.resumed().unwrap();
        record.move_to(back, &sam(), at(700)).unwrap();
        assert_eq!(record.status, Status::NeedsYou);
        assert_eq!(record.version, 3);
    }

    #[test]
    fn should_refuse_a_deferral_to_the_past_or_to_a_nameless_event() {
        let mut record = waiting();
        let past = record
            .status
            .deferred(DeferUntil::Date { at: at(-1) })
            .unwrap();
        assert!(matches!(
            record.move_to(past, &sam(), at(0)),
            Err(RuleError::Invalid(_))
        ));
        let nameless = record
            .status
            .deferred(DeferUntil::Event {
                name: "  ".to_owned(),
            })
            .unwrap();
        assert!(matches!(
            record.move_to(nameless, &sam(), at(0)),
            Err(RuleError::Invalid(_))
        ));
        assert_eq!(record.status, Status::NeedsYou);
    }

    #[test]
    fn should_note_a_pull_request_only_when_it_is_seen_in_a_new_state() {
        let mut record = decision(1);
        let platform = repo("dashpay/platform");
        record
            .add_link(
                NewLink::blocks(LinkTarget::pull_request(platform.clone(), 5)),
                &sam(),
                at(0),
            )
            .unwrap();
        let version = record.version;
        let seen = |state, head: Option<char>, minutes| PullRequestObserved {
            state,
            head: head.map(sha),
            observed_at: at(minutes),
        };
        let observed = |record: &Decision| match &record.links[0].target {
            LinkTarget::PullRequest { observed, .. } => observed.clone(),
            other => panic!("expected a pull request, got {other:?}"),
        };

        assert!(record.observe_pull_request(
            &platform,
            5,
            &seen(PullRequestState::Open, Some('a'), 1)
        ));
        assert_eq!(observed(&record).unwrap().observed_at, at(1));
        // The same again: nothing new, and the time stays.
        assert!(!record.observe_pull_request(
            &platform,
            5,
            &seen(PullRequestState::Open, Some('a'), 2)
        ));
        assert!(!record.observe_pull_request(&platform, 5, &seen(PullRequestState::Open, None, 3)));
        assert_eq!(observed(&record).unwrap().observed_at, at(1));
        // A new head.
        assert!(record.observe_pull_request(
            &platform,
            5,
            &seen(PullRequestState::Open, Some('b'), 4)
        ));
        assert_eq!(observed(&record).unwrap().head, Some(sha('b')));
        // Merged, reported without a head: the head known is kept.
        assert!(record.observe_pull_request(
            &platform,
            5,
            &seen(PullRequestState::Merged, None, 5)
        ));
        let last = observed(&record).unwrap();
        assert_eq!(last.state, PullRequestState::Merged);
        assert_eq!(last.head, Some(sha('b')));
        assert_eq!(last.observed_at, at(5));
        // Another pull request is not on this decision.
        assert!(!record.observe_pull_request(&platform, 6, &seen(PullRequestState::Open, None, 6)));
        // None of this is an edit.
        assert_eq!(record.version, version);
    }

    #[test]
    fn should_store_the_computed_level_without_counting_it_as_an_edit() {
        let mut record = decision(1);
        let version = record.version;
        assert!(record.set_computed_level(Level::High));
        assert!(!record.set_computed_level(Level::High));
        assert_eq!(record.importance.level, Level::High);
        assert_eq!(record.version, version);
    }
}
