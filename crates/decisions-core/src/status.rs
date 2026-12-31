//! Where a decision stands, and which moves between statuses are allowed.

use std::fmt;

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::decision::Decision;
use crate::ids::{DecisionId, Login, StoreKind};

/// Where a decision stands.
///
/// The usual path is needs you, decided, carried out, done: a decision goes
/// to its decider as it was filed, and is graded only when someone asks,
/// while it waits there. In JSON it is an object tagged by `state`, for example
/// `{"state":"needsYou"}` or `{"state":"replaced","by":"D-7"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Status {
    /// Filed, not yet with its decider. Only a decision filed before
    /// decisions went straight to their deciders is ever here, and it goes
    /// on to its decider at its next change.
    Draft,
    /// Being graded before it goes to its decider. Only a decision sent for
    /// grading before gradings were asked for is ever here, and it goes on
    /// to its decider at its next change.
    Grading,
    /// Waiting for its decider: as filed, or graded when someone asked.
    NeedsYou,
    /// The decider has answered. What follows from the answer has not all
    /// run yet.
    Decided,
    /// Everything the answer started has run.
    CarriedOut,
    /// The work it freed has landed. Nothing is left to follow.
    Done,
    /// Put aside until a date or an event.
    Deferred {
        /// What it waits for.
        until: DeferUntil,
        /// The status it had, and goes back to.
        return_to: ResumeStatus,
    },
    /// Taken back by its decider or whoever filed it. Final.
    Withdrawn,
    /// Another decision took its place. Final.
    Replaced {
        /// The decision that replaced it.
        by: DecisionId,
    },
    /// It was a choice an agent should have taken itself. Final.
    NotADecision,
}

/// What a deferred decision waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DeferUntil {
    /// A point in time.
    Date {
        /// When it comes back.
        at: DateTime<Utc>,
    },
    /// Something that has to happen first, named in a few words, such as
    /// "the 5.2 release".
    Event {
        /// The name of the event.
        name: String,
    },
}

/// The statuses a decision can be deferred from, and so return to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ResumeStatus {
    /// Back to draft.
    Draft,
    /// Back to grading.
    Grading,
    /// Back to its decider.
    NeedsYou,
}

impl ResumeStatus {
    /// The status this stands for.
    pub fn status(self) -> Status {
        match self {
            ResumeStatus::Draft => Status::Draft,
            ResumeStatus::Grading => Status::Grading,
            ResumeStatus::NeedsYou => Status::NeedsYou,
        }
    }

    /// The kind of the status this stands for.
    pub fn kind(self) -> StatusKind {
        self.status().kind()
    }
}

/// A status without its details, for filters and messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StatusKind {
    /// See [`Status::Draft`].
    Draft,
    /// See [`Status::Grading`].
    Grading,
    /// See [`Status::NeedsYou`].
    NeedsYou,
    /// See [`Status::Decided`].
    Decided,
    /// See [`Status::CarriedOut`].
    CarriedOut,
    /// See [`Status::Done`].
    Done,
    /// See [`Status::Deferred`].
    Deferred,
    /// See [`Status::Withdrawn`].
    Withdrawn,
    /// See [`Status::Replaced`].
    Replaced,
    /// See [`Status::NotADecision`].
    NotADecision,
}

impl StatusKind {
    /// Every kind, in the order a decision usually passes through them.
    pub const ALL: [StatusKind; 10] = [
        StatusKind::Draft,
        StatusKind::Grading,
        StatusKind::NeedsYou,
        StatusKind::Decided,
        StatusKind::CarriedOut,
        StatusKind::Done,
        StatusKind::Deferred,
        StatusKind::Withdrawn,
        StatusKind::Replaced,
        StatusKind::NotADecision,
    ];

    /// The words shown to people, such as "Needs you".
    pub fn label(self) -> &'static str {
        match self {
            StatusKind::Draft => "Draft",
            StatusKind::Grading => "Grading",
            StatusKind::NeedsYou => "Needs you",
            StatusKind::Decided => "Decided",
            StatusKind::CarriedOut => "Carried out",
            StatusKind::Done => "Done",
            StatusKind::Deferred => "Deferred",
            StatusKind::Withdrawn => "Withdrawn",
            StatusKind::Replaced => "Replaced",
            StatusKind::NotADecision => "Not a decision",
        }
    }

    /// The name used in JSON and in query strings, such as `needsYou`.
    pub fn key(self) -> &'static str {
        match self {
            StatusKind::Draft => "draft",
            StatusKind::Grading => "grading",
            StatusKind::NeedsYou => "needsYou",
            StatusKind::Decided => "decided",
            StatusKind::CarriedOut => "carriedOut",
            StatusKind::Done => "done",
            StatusKind::Deferred => "deferred",
            StatusKind::Withdrawn => "withdrawn",
            StatusKind::Replaced => "replaced",
            StatusKind::NotADecision => "notADecision",
        }
    }

    /// The kind with this JSON name, if there is one.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// True for draft, grading, needs you and deferred: the decision still
    /// waits for its answer.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            StatusKind::Draft | StatusKind::Grading | StatusKind::NeedsYou | StatusKind::Deferred
        )
    }

    /// True for withdrawn, replaced and not a decision: nothing can follow.
    pub fn is_final(self) -> bool {
        matches!(
            self,
            StatusKind::Withdrawn | StatusKind::Replaced | StatusKind::NotADecision
        )
    }
}

impl fmt::Display for StatusKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl Status {
    /// The status without its details.
    pub fn kind(&self) -> StatusKind {
        match self {
            Status::Draft => StatusKind::Draft,
            Status::Grading => StatusKind::Grading,
            Status::NeedsYou => StatusKind::NeedsYou,
            Status::Decided => StatusKind::Decided,
            Status::CarriedOut => StatusKind::CarriedOut,
            Status::Done => StatusKind::Done,
            Status::Deferred { .. } => StatusKind::Deferred,
            Status::Withdrawn => StatusKind::Withdrawn,
            Status::Replaced { .. } => StatusKind::Replaced,
            Status::NotADecision => StatusKind::NotADecision,
        }
    }

    /// True while the decision still waits for its answer.
    pub fn is_open(&self) -> bool {
        self.kind().is_open()
    }

    /// True when nothing can follow this status.
    pub fn is_final(&self) -> bool {
        self.kind().is_final()
    }

    /// The deferred status for a decision that is in this status now, or
    /// `None` when this status cannot be deferred. Deferring again keeps
    /// the status to return to.
    pub fn deferred(&self, until: DeferUntil) -> Option<Status> {
        let return_to = match self {
            Status::Draft => ResumeStatus::Draft,
            Status::Grading => ResumeStatus::Grading,
            Status::NeedsYou => ResumeStatus::NeedsYou,
            Status::Deferred { return_to, .. } => *return_to,
            _ => return None,
        };
        Some(Status::Deferred { until, return_to })
    }

    /// The status a deferred decision goes back to, or `None` when this
    /// status is not deferred.
    pub fn resumed(&self) -> Option<Status> {
        match self {
            Status::Deferred { return_to, .. } => Some(return_to.status()),
            _ => None,
        }
    }
}

/// Who may make a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Only the decider.
    Decider,
    /// The decider, or the person the decision was filed for.
    Owner,
    /// Anyone who is signed in. These are the moves the stores make
    /// themselves as work progresses.
    Anyone,
}

/// Why a move between statuses was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransitionError {
    /// The move is not one of the allowed ones.
    #[error("a decision in status \"{from}\" cannot move to \"{to}\"")]
    NotAllowed {
        /// The status it has.
        from: StatusKind,
        /// The status asked for.
        to: StatusKind,
    },
    /// The decision is withdrawn, replaced or not a decision.
    #[error("a decision in status \"{from}\" is closed and cannot change")]
    Closed {
        /// The status it has.
        from: StatusKind,
    },
    /// A deferral must remember the status the decision had.
    #[error("a deferred decision must go back to \"{expected}\", not \"{got}\"")]
    WrongReturn {
        /// The status it must return to.
        expected: StatusKind,
        /// The status that was named.
        got: StatusKind,
    },
    /// Only the decider may make this move.
    #[error("only the decider, {decider}, may do this")]
    NotTheDecider {
        /// The decision's decider.
        decider: Login,
    },
    /// Only the decider or whoever filed the decision may make this move.
    #[error("only the decider, {decider}, or whoever filed the decision may do this")]
    NotAnOwner {
        /// The decision's decider.
        decider: Login,
    },
    /// "Decided" is reached by recording an outcome, never by a bare move.
    #[error("a decision becomes decided by recording its outcome, not by a status change")]
    OutcomeNeeded,
    /// A decision cannot replace itself.
    #[error("a decision cannot replace itself")]
    ReplacedByItself,
    /// A team decision cannot point at a local one.
    #[error("a decision in the team register cannot be replaced by a local one")]
    ReplacedAcrossStores,
    /// A team decision cannot point at a restricted one.
    #[error("a team decision cannot be replaced by a restricted one, which not everyone can read")]
    ReplacedByRestricted,
}

/// True when the table of moves has a row from `from` to `to`.
fn in_table(from: &Status, to: StatusKind) -> bool {
    use StatusKind as K;
    match (from, to) {
        (Status::Draft | Status::Grading, K::NeedsYou)
        | (Status::NeedsYou, K::Decided)
        | (Status::Decided, K::CarriedOut)
        | (Status::CarriedOut, K::Done) => true,
        // Putting an open decision aside (again, with new terms, when it is
        // already deferred), or closing it.
        (
            Status::Draft | Status::Grading | Status::NeedsYou | Status::Deferred { .. },
            K::Deferred | K::Withdrawn | K::NotADecision,
        ) => true,
        // Coming back: to the status it had, or straight to its decider.
        (Status::Deferred { return_to, .. }, to) => to == return_to.kind() || to == K::NeedsYou,
        _ => false,
    }
}

/// Decides whether a decision may move from one status to another.
///
/// This is the one table of moves. It looks at the statuses only; who makes
/// the move and whether the record is complete are checked by
/// [`Decision::check_move`], which calls this first.
///
/// Allowed: needs you to decided; decided to carried out; carried out to
/// done; and draft or grading, which only older decisions have, on to needs
/// you. Nothing moves a decision into grading: a grading is asked for while
/// the decision waits for its decider. Draft, grading and needs you can be
/// deferred, and a deferred decision returns to the status it had or goes
/// straight to its decider. Any open decision can be withdrawn or marked "not a decision".
/// Any decision that is not already closed can be replaced, an answered one
/// included. Withdrawn, replaced and "not a decision" are final.
pub fn check_transition(from: &Status, to: &Status) -> Result<(), TransitionError> {
    let (from_kind, to_kind) = (from.kind(), to.kind());
    if from.is_final() {
        return Err(TransitionError::Closed { from: from_kind });
    }
    if to_kind != StatusKind::Replaced && !in_table(from, to_kind) {
        return Err(TransitionError::NotAllowed {
            from: from_kind,
            to: to_kind,
        });
    }
    if let Status::Deferred { return_to, .. } = to {
        let expected = match from {
            Status::Deferred { return_to, .. } => return_to.kind(),
            other => other.kind(),
        };
        if return_to.kind() != expected {
            return Err(TransitionError::WrongReturn {
                expected,
                got: return_to.kind(),
            });
        }
    }
    Ok(())
}

/// The kinds of status a decision in `from` can move to, in the usual
/// order. A UI uses it to choose which buttons to show.
pub fn next_statuses(from: &Status) -> Vec<StatusKind> {
    if from.is_final() {
        return Vec::new();
    }
    StatusKind::ALL
        .into_iter()
        .filter(|to| *to == StatusKind::Replaced || in_table(from, *to))
        .collect()
}

/// Who may move a decision from `from` to a status of kind `to`.
///
/// Answering, deferring, replacing and "not a decision" are the decider's.
/// Withdrawing is the decider's or the filer's. Everything else is a step
/// the stores take as work progresses, and is open to anyone signed in.
pub fn required_role(from: &Status, to: StatusKind) -> Role {
    match to {
        StatusKind::Decided
        | StatusKind::Deferred
        | StatusKind::Replaced
        | StatusKind::NotADecision => Role::Decider,
        StatusKind::Withdrawn => Role::Owner,
        // Bringing a deferred decision back early is the decider's call; a
        // store does it by itself when the date comes, as the decider.
        _ if from.kind() == StatusKind::Deferred => Role::Decider,
        _ => Role::Anyone,
    }
}

impl Decision {
    /// Decides whether `who` may move this decision to the status `to`.
    ///
    /// On top of [`check_transition`] it checks who is asking (see
    /// [`required_role`]; logins compare without regard to case), that a
    /// decision does not replace itself or point from the team register at
    /// a local decision. A decision goes to its decider as it is: no
    /// grading is needed first.
    pub fn check_move(&self, to: &Status, who: &Login) -> Result<(), TransitionError> {
        check_transition(&self.status, to)?;
        match required_role(&self.status, to.kind()) {
            // Putting a decision aside does not stop the others who decide
            // it: any party can bring it back.
            Role::Decider
                if self.status.kind() == StatusKind::Deferred
                    && to.kind() == StatusKind::NeedsYou
                    && self.is_party(who) => {}
            Role::Decider if !self.is_decider(who) => {
                return Err(TransitionError::NotTheDecider {
                    decider: self.decider.clone(),
                });
            }
            Role::Owner if !self.is_owner(who) => {
                return Err(TransitionError::NotAnOwner {
                    decider: self.decider.clone(),
                });
            }
            _ => {}
        }
        if let Status::Replaced { by } = to {
            if by == &self.id {
                return Err(TransitionError::ReplacedByItself);
            }
            if self.store() == StoreKind::Service && by.store() == StoreKind::Local {
                return Err(TransitionError::ReplacedAcrossStores);
            }
            if self.is_the_teams() && by.says_restricted() {
                return Err(TransitionError::ReplacedByRestricted);
            }
        }
        Ok(())
    }

    /// Decides whether `who` may record this decision's outcome: only the
    /// decider, and only while the decision is waiting for them.
    pub fn check_can_decide(&self, who: &Login) -> Result<(), TransitionError> {
        self.check_move(&Status::Decided, who)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::testing::{at, decision, graded, login};

    fn deferred(return_to: ResumeStatus) -> Status {
        Status::Deferred {
            until: DeferUntil::Date { at: at(60) },
            return_to,
        }
    }

    fn replaced() -> Status {
        Status::Replaced {
            by: DecisionId::service(99),
        }
    }

    #[test]
    fn should_allow_the_usual_path_one_step_at_a_time() {
        let path = [
            Status::NeedsYou,
            Status::Decided,
            Status::CarriedOut,
            Status::Done,
        ];
        for pair in path.windows(2) {
            assert_eq!(check_transition(&pair[0], &pair[1]), Ok(()));
        }
        // An older decision still in draft or grading goes on to its decider.
        for older in [Status::Draft, Status::Grading] {
            assert_eq!(check_transition(&older, &Status::NeedsYou), Ok(()));
        }
    }

    #[test]
    fn should_refuse_to_skip_a_step_or_go_backwards() {
        let refused = [
            (Status::Draft, Status::Grading),
            (Status::NeedsYou, Status::Grading),
            (Status::Draft, Status::Decided),
            (Status::Grading, Status::Decided),
            (Status::Grading, Status::Draft),
            (Status::NeedsYou, Status::Draft),
            (Status::NeedsYou, Status::CarriedOut),
            (Status::Decided, Status::NeedsYou),
            (Status::Decided, Status::Done),
            (Status::CarriedOut, Status::Decided),
            (Status::Done, Status::CarriedOut),
            (Status::Draft, Status::Draft),
            (Status::Decided, Status::Withdrawn),
            (Status::Done, Status::NotADecision),
            (Status::Decided, deferred(ResumeStatus::NeedsYou)),
        ];
        for (from, to) in refused {
            assert_eq!(
                check_transition(&from, &to),
                Err(TransitionError::NotAllowed {
                    from: from.kind(),
                    to: to.kind()
                }),
                "{from:?} -> {to:?}"
            );
        }
    }

    #[test]
    fn should_defer_only_open_decisions_and_remember_where_they_were() {
        assert_eq!(
            check_transition(&Status::NeedsYou, &deferred(ResumeStatus::NeedsYou)),
            Ok(())
        );
        assert_eq!(
            check_transition(&Status::Draft, &deferred(ResumeStatus::Draft)),
            Ok(())
        );
        assert_eq!(
            check_transition(&Status::Grading, &deferred(ResumeStatus::NeedsYou)),
            Err(TransitionError::WrongReturn {
                expected: StatusKind::Grading,
                got: StatusKind::NeedsYou
            })
        );
    }

    #[test]
    fn should_keep_the_return_status_when_deferring_again() {
        let from = deferred(ResumeStatus::NeedsYou);
        assert_eq!(
            check_transition(&from, &deferred(ResumeStatus::NeedsYou)),
            Ok(())
        );
        assert_eq!(
            check_transition(&from, &deferred(ResumeStatus::Draft)),
            Err(TransitionError::WrongReturn {
                expected: StatusKind::NeedsYou,
                got: StatusKind::Draft
            })
        );
    }

    #[test]
    fn should_bring_a_deferred_decision_back_to_where_it_was_or_to_its_decider() {
        let was_waiting = deferred(ResumeStatus::NeedsYou);
        assert_eq!(check_transition(&was_waiting, &Status::NeedsYou), Ok(()));
        assert!(check_transition(&was_waiting, &Status::Grading).is_err());
        assert!(check_transition(&was_waiting, &Status::Draft).is_err());
        assert!(check_transition(&was_waiting, &Status::Decided).is_err());

        for older in [ResumeStatus::Draft, ResumeStatus::Grading] {
            let was_older = deferred(older);
            assert_eq!(check_transition(&was_older, &older.status()), Ok(()));
            assert_eq!(check_transition(&was_older, &Status::NeedsYou), Ok(()));
        }
        assert!(check_transition(&deferred(ResumeStatus::Draft), &Status::Grading).is_err());
    }

    #[test]
    fn should_close_any_open_decision() {
        for from in [
            Status::Draft,
            Status::Grading,
            Status::NeedsYou,
            deferred(ResumeStatus::Grading),
        ] {
            assert_eq!(check_transition(&from, &Status::Withdrawn), Ok(()));
            assert_eq!(check_transition(&from, &Status::NotADecision), Ok(()));
        }
    }

    #[test]
    fn should_replace_any_decision_that_is_not_closed() {
        for from in [
            Status::Draft,
            Status::Grading,
            Status::NeedsYou,
            Status::Decided,
            Status::CarriedOut,
            Status::Done,
            deferred(ResumeStatus::Draft),
        ] {
            assert_eq!(check_transition(&from, &replaced()), Ok(()), "{from:?}");
        }
    }

    #[test]
    fn should_never_leave_a_final_status() {
        for from in [Status::Withdrawn, replaced(), Status::NotADecision] {
            for to in [
                Status::Draft,
                Status::Grading,
                Status::NeedsYou,
                Status::Decided,
                Status::Withdrawn,
                replaced(),
            ] {
                assert_eq!(
                    check_transition(&from, &to),
                    Err(TransitionError::Closed { from: from.kind() })
                );
            }
            assert!(next_statuses(&from).is_empty());
        }
    }

    #[test]
    fn should_list_the_next_statuses_in_agreement_with_the_check() {
        let samples = [
            Status::Draft,
            Status::Grading,
            Status::NeedsYou,
            Status::Decided,
            Status::CarriedOut,
            Status::Done,
            deferred(ResumeStatus::Draft),
            deferred(ResumeStatus::Grading),
            deferred(ResumeStatus::NeedsYou),
        ];
        for from in samples {
            let listed = next_statuses(&from);
            for kind in StatusKind::ALL {
                let to = match kind {
                    StatusKind::Draft => Status::Draft,
                    StatusKind::Grading => Status::Grading,
                    StatusKind::NeedsYou => Status::NeedsYou,
                    StatusKind::Decided => Status::Decided,
                    StatusKind::CarriedOut => Status::CarriedOut,
                    StatusKind::Done => Status::Done,
                    StatusKind::Deferred => match from.deferred(DeferUntil::Date { at: at(1) }) {
                        Some(status) => status,
                        None => deferred(ResumeStatus::Draft),
                    },
                    StatusKind::Withdrawn => Status::Withdrawn,
                    StatusKind::Replaced => replaced(),
                    StatusKind::NotADecision => Status::NotADecision,
                };
                assert_eq!(
                    check_transition(&from, &to).is_ok(),
                    listed.contains(&kind),
                    "{from:?} -> {kind:?}"
                );
            }
        }
        assert_eq!(
            next_statuses(&Status::NeedsYou),
            vec![
                StatusKind::Decided,
                StatusKind::Deferred,
                StatusKind::Withdrawn,
                StatusKind::Replaced,
                StatusKind::NotADecision
            ]
        );
    }

    #[test]
    fn should_build_the_deferred_and_resumed_statuses() {
        let until = DeferUntil::Event {
            name: "the 5.2 release".to_owned(),
        };
        let put_aside = Status::NeedsYou.deferred(until.clone()).unwrap();
        assert_eq!(
            put_aside,
            Status::Deferred {
                until: until.clone(),
                return_to: ResumeStatus::NeedsYou
            }
        );
        assert_eq!(put_aside.resumed(), Some(Status::NeedsYou));
        // Deferring again keeps where it returns to.
        assert_eq!(
            put_aside
                .deferred(DeferUntil::Date { at: at(5) })
                .unwrap()
                .resumed(),
            Some(Status::NeedsYou)
        );
        assert_eq!(Status::Decided.deferred(until), None);
        assert_eq!(Status::Draft.resumed(), None);
    }

    #[test]
    fn should_let_only_the_decider_record_an_outcome() {
        let mut record = graded(decision(1));
        record.status = Status::NeedsYou;
        assert_eq!(record.check_can_decide(&login("sam")), Ok(()));
        assert_eq!(record.check_can_decide(&login("SAM")), Ok(()));
        assert_eq!(
            record.check_can_decide(&login("ana")),
            Err(TransitionError::NotTheDecider {
                decider: login("sam")
            })
        );
    }

    #[test]
    fn should_refuse_an_outcome_before_the_decision_reaches_its_decider() {
        let mut record = decision(1);
        record.status = Status::Grading;
        assert_eq!(
            record.check_can_decide(&login("sam")),
            Err(TransitionError::NotAllowed {
                from: StatusKind::Grading,
                to: StatusKind::Decided
            })
        );
    }

    #[test]
    fn should_let_the_filer_withdraw_but_not_defer() {
        let mut record = decision(1);
        record.status = Status::NeedsYou;
        assert_eq!(record.check_move(&Status::Withdrawn, &login("ana")), Ok(()));
        assert_eq!(
            record.check_move(&Status::Withdrawn, &login("bob")),
            Err(TransitionError::NotAnOwner {
                decider: login("sam")
            })
        );
        assert_eq!(
            record.check_move(&deferred(ResumeStatus::NeedsYou), &login("ana")),
            Err(TransitionError::NotTheDecider {
                decider: login("sam")
            })
        );
        assert_eq!(
            record.check_move(&Status::NotADecision, &login("ana")),
            Err(TransitionError::NotTheDecider {
                decider: login("sam")
            })
        );
    }

    #[test]
    fn should_let_anyone_make_the_moves_the_stores_make() {
        let mut record = decision(1);
        record.status = Status::Grading;
        assert_eq!(record.check_move(&Status::NeedsYou, &login("bob")), Ok(()));
        record.status = Status::Decided;
        assert_eq!(
            record.check_move(&Status::CarriedOut, &login("bob")),
            Ok(())
        );
    }

    #[test]
    fn should_leave_bringing_back_a_deferred_decision_to_the_decider() {
        let mut record = graded(decision(1));
        record.status = deferred(ResumeStatus::NeedsYou);
        assert_eq!(record.check_move(&Status::NeedsYou, &login("sam")), Ok(()));
        assert_eq!(
            record.check_move(&Status::NeedsYou, &login("bob")),
            Err(TransitionError::NotTheDecider {
                decider: login("sam")
            })
        );
    }

    #[test]
    fn should_refuse_a_decision_replacing_itself_or_pointing_at_a_local_one() {
        let record = decision(1);
        assert_eq!(
            record.check_move(
                &Status::Replaced {
                    by: record.id.clone()
                },
                &login("sam")
            ),
            Err(TransitionError::ReplacedByItself)
        );
        assert_eq!(
            record.check_move(
                &Status::Replaced {
                    by: DecisionId::local(4)
                },
                &login("sam")
            ),
            Err(TransitionError::ReplacedAcrossStores)
        );
        assert_eq!(
            record.check_move(
                &Status::Replaced {
                    by: DecisionId::service(4)
                },
                &login("sam")
            ),
            Ok(())
        );
    }

    #[test]
    fn should_let_a_local_decision_be_replaced_by_a_team_one() {
        let mut record = decision(1);
        record.id = DecisionId::local(1);
        assert_eq!(
            record.check_move(
                &Status::Replaced {
                    by: DecisionId::service(4)
                },
                &login("sam")
            ),
            Ok(())
        );
    }

    #[test]
    fn should_send_an_ungraded_decision_to_its_decider() {
        let mut record = decision(1);
        for option in &mut record.options {
            option.pros.clear();
            option.cons.clear();
        }
        record.status = Status::Draft;
        assert!(record.grading.is_none());
        assert_eq!(record.check_move(&Status::NeedsYou, &login("sam")), Ok(()));
    }

    #[test]
    fn should_write_statuses_as_objects_tagged_by_state() {
        assert_eq!(
            serde_json::to_string(&Status::NeedsYou).unwrap(),
            r#"{"state":"needsYou"}"#
        );
        let json = serde_json::to_value(deferred(ResumeStatus::NeedsYou)).unwrap();
        assert_eq!(json["state"], "deferred");
        assert_eq!(json["returnTo"], "needsYou");
        assert_eq!(json["until"]["kind"], "date");
        assert_eq!(
            serde_json::to_string(&replaced()).unwrap(),
            r#"{"state":"replaced","by":"D-99"}"#
        );
        assert_eq!(
            serde_json::from_str::<Status>(r#"{"state":"notADecision"}"#).unwrap(),
            Status::NotADecision
        );
    }

    #[test]
    fn should_agree_with_serde_on_the_json_name_of_every_kind() {
        for kind in StatusKind::ALL {
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::Value::String(kind.key().to_owned())
            );
            assert_eq!(StatusKind::from_key(kind.key()), Some(kind));
        }
        assert_eq!(StatusKind::from_key("nope"), None);
    }
}
