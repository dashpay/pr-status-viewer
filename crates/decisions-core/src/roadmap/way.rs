//! What is in an epic's way: the open decisions, questions and
//! expectations that hold it up. Worked out from the records each time,
//! never stored.
//!
//! Each of the three can be in an epic's way in two ways:
//!
//! - it was joined to the epic (it is one of the epic's items), or
//! - it names the epic's own GitHub issue (the anchor): a decision with a
//!   link of direction `blocks` to that epic, a question that lists the
//!   epic in `blocks`, an expectation that lists it in `about`.
//!
//! Such a record is tied to the epic, open or not (`decision_is_tied`,
//! `question_is_tied`, `expectation_is_tied`; why an epic slipped looks at
//! closed ones too, see [`super::slip`]). Only open ones are in its way: a
//! decision that still waits for its answer, a question that still waits
//! on one of the two, an expectation that is still between the two. A
//! local decision (an `L-` id) is never tied: the team's register
//! does not hold it.

use serde::{Deserialize, Serialize};

use super::{Epic, IssueRef, Item};
use crate::decision::Decision;
use crate::expectation::{About, Expectation};
use crate::ids::{DecisionId, ExpectationId, QuestionId};
use crate::link::{Direction, LinkTarget};
use crate::question::Question;

/// What is in an epic's way, each list in the order the records were
/// filed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InTheWay {
    /// The open decisions that hold it up.
    pub decisions: Vec<DecisionId>,
    /// The open questions whose answer it waits on.
    pub questions: Vec<QuestionId>,
    /// The open expectations about it.
    pub expectations: Vec<ExpectationId>,
}

impl InTheWay {
    /// True when nothing is in the way.
    pub fn is_empty(&self) -> bool {
        self.decisions.is_empty() && self.questions.is_empty() && self.expectations.is_empty()
    }
}

/// True when `about` is the epic issue `anchor`.
fn names(about: &About, anchor: Option<&IssueRef>) -> bool {
    match (about, anchor) {
        (About::Epic { repo, number }, Some(anchor)) => {
            repo == &anchor.repo && *number == anchor.number
        }
        _ => false,
    }
}

/// True when `decision` has a link saying it blocks the epic issue
/// `anchor`.
fn blocks(decision: &Decision, anchor: Option<&IssueRef>) -> bool {
    let Some(anchor) = anchor else {
        return false;
    };
    decision.links.iter().any(|link| {
        link.direction == Direction::Blocks
            && matches!(
                &link.target,
                LinkTarget::Epic { repo, number, .. }
                    if repo == &anchor.repo && *number == anchor.number
            )
    })
}

/// True when `decision` is tied to `epic`, open or not: a team decision
/// that was joined to the epic or blocks its GitHub issue. Everyone reads
/// the roadmap, so a restricted decision is never tied to one.
pub fn decision_is_tied(epic: &Epic, decision: &Decision) -> bool {
    decision.is_the_teams()
        && (epic.has(&Item::Decision {
            decision: decision.id.clone(),
        }) || blocks(decision, epic.anchor.as_ref()))
}

/// True when `question` is tied to `epic`, open or not: joined to the
/// epic, or listing its GitHub issue in `blocks`.
pub fn question_is_tied(epic: &Epic, question: &Question) -> bool {
    epic.has(&Item::Question {
        question: question.id.clone(),
    }) || question
        .blocks
        .iter()
        .any(|about| names(about, epic.anchor.as_ref()))
}

/// True when `expectation` is tied to `epic`, open or not: joined to the
/// epic, or listing its GitHub issue in `about`.
pub fn expectation_is_tied(epic: &Epic, expectation: &Expectation) -> bool {
    epic.has(&Item::Expectation {
        expectation: expectation.id.clone(),
    }) || expectation
        .about
        .iter()
        .any(|about| names(about, epic.anchor.as_ref()))
}

/// What is in `epic`'s way among these decisions, questions and
/// expectations. Pass every one the register holds, or only the open
/// ones: closed ones are left out either way.
pub fn in_the_way(
    epic: &Epic,
    decisions: &[Decision],
    questions: &[Question],
    expectations: &[Expectation],
) -> InTheWay {
    InTheWay {
        decisions: decisions
            .iter()
            .filter(|decision| decision.is_open() && decision_is_tied(epic, decision))
            .map(|decision| decision.id.clone())
            .collect(),
        questions: questions
            .iter()
            .filter(|question| question.is_open() && question_is_tied(epic, question))
            .map(|question| question.id.clone())
            .collect(),
        expectations: expectations
            .iter()
            .filter(|expectation| expectation.is_open() && expectation_is_tied(epic, expectation))
            .map(|expectation| expectation.id.clone())
            .collect(),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::NaiveDate;

    use super::*;
    use crate::expectation::testing as expectations;
    use crate::link::NewLink;
    use crate::question::testing as questions;
    use crate::status::Status;
    use crate::testing::{at, decision, login, repo};

    /// The epic issue `number` of dashpay/platform, as a decision links
    /// to it.
    pub(crate) fn epic_target(number: u64) -> LinkTarget {
        LinkTarget::Epic {
            repo: repo("dashpay/platform"),
            number,
            release: false,
            next_step: false,
        }
    }

    /// `D-<number>`, waiting for its decider, with a link saying it
    /// blocks the epic issue `epic` when one is given.
    pub(crate) fn waiting(number: u64, epic: Option<u64>) -> Decision {
        let mut made = decision(number);
        made.status = Status::NeedsYou;
        if let Some(epic) = epic {
            made.add_link(NewLink::blocks(epic_target(epic)), &login("sam"), at(0))
                .unwrap();
        }
        made
    }

    /// `Q-<number>`, asked, that lists the epic issue `epic` in `blocks`
    /// when one is given.
    pub(crate) fn asked(number: u64, epic: Option<u64>) -> Question {
        let mut made = questions::question(number, "sam", "petra");
        made.blocks = epic
            .map(|number| About::Epic {
                repo: repo("dashpay/platform"),
                number,
            })
            .into_iter()
            .collect();
        made
    }

    /// `E-<number>`, proposed for `due`, that lists the epic issue `epic`
    /// in `about` when one is given.
    pub(crate) fn expected(number: u64, epic: Option<u64>, due: NaiveDate) -> Expectation {
        let mut made = expectations::expectation(number, "sam", "bruno", due);
        made.about = epic
            .map(|number| About::Epic {
                repo: repo("dashpay/platform"),
                number,
            })
            .into_iter()
            .collect();
        made
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::testing::{epic, imported, noon, person};
    use super::testing::*;
    use super::*;
    use crate::expectation::testing::day;
    use crate::expectation::{Move as ExpectationMove, MoveContext};
    use crate::link::NewLink;
    use crate::question::Move as QuestionMove;
    use crate::status::Status;
    use crate::testing::{at, decision, login, repo};

    fn joined(mut epic: Epic, items: Vec<Item>) -> Epic {
        for item in items {
            let version = epic.version;
            epic.join(item, &person("sam"), version, noon(2026, 12, 18))
                .unwrap();
        }
        epic
    }

    #[test]
    fn should_find_what_names_the_epics_issue() {
        let epic = imported(1, 7005);
        let decisions = [
            waiting(1, Some(7005)),
            waiting(2, Some(7006)),
            waiting(3, None),
        ];
        let questions = [asked(1, Some(7005)), asked(2, None)];
        let expectations = [
            expected(1, Some(7006), day(2027, 1, 15)),
            expected(2, Some(7005), day(2027, 1, 15)),
        ];
        let way = in_the_way(&epic, &decisions, &questions, &expectations);
        assert_eq!(
            way,
            InTheWay {
                decisions: vec![DecisionId::service(1)],
                questions: vec![QuestionId::numbered(1)],
                expectations: vec![ExpectationId::numbered(2)],
            }
        );
        assert!(!way.is_empty());
    }

    #[test]
    fn should_find_what_was_joined_to_the_epic() {
        // An epic with no GitHub issue: only what is joined can be in its
        // way.
        let epic = joined(
            epic(1, "sam"),
            vec![
                Item::Decision {
                    decision: DecisionId::service(3),
                },
                Item::Question {
                    question: QuestionId::numbered(2),
                },
                Item::Expectation {
                    expectation: ExpectationId::numbered(1),
                },
            ],
        );
        let decisions = [waiting(1, Some(7005)), waiting(3, None)];
        let questions = [asked(1, Some(7005)), asked(2, None)];
        let expectations = [expected(1, None, day(2027, 1, 15))];
        assert_eq!(
            in_the_way(&epic, &decisions, &questions, &expectations),
            InTheWay {
                decisions: vec![DecisionId::service(3)],
                questions: vec![QuestionId::numbered(2)],
                expectations: vec![ExpectationId::numbered(1)],
            }
        );
    }

    #[test]
    fn should_count_one_that_is_in_the_way_both_ways_once() {
        let epic = joined(
            imported(1, 7005),
            vec![Item::Decision {
                decision: DecisionId::service(1),
            }],
        );
        let way = in_the_way(&epic, &[waiting(1, Some(7005))], &[], &[]);
        assert_eq!(way.decisions, vec![DecisionId::service(1)]);
    }

    #[test]
    fn should_leave_out_what_is_no_longer_open() {
        let epic = imported(1, 7005);
        let mut decided = waiting(1, Some(7005));
        decided.status = Status::Done;
        let mut answered = asked(1, Some(7005));
        answered
            .apply(
                QuestionMove::Answer {
                    choice: Some(0),
                    text: None,
                },
                &login("petra"),
                1,
                noon(2026, 12, 18),
            )
            .unwrap();
        let mut declined = expected(1, Some(7005), day(2027, 1, 15));
        declined
            .apply(
                ExpectationMove::Decline {
                    reason: "Not this quarter.".to_owned(),
                },
                &login("bruno"),
                1,
                &MoveContext::default(),
                noon(2026, 12, 18),
            )
            .unwrap();
        let way = in_the_way(&epic, &[decided], &[answered], &[declined]);
        assert!(way.is_empty());
        assert_eq!(way, InTheWay::default());
    }

    #[test]
    fn should_count_a_decision_only_when_it_blocks_the_epic() {
        let epic = imported(1, 7005);
        // Blocked by the epic, not blocking it.
        let mut waits_on_it = decision(1);
        waits_on_it.status = Status::NeedsYou;
        waits_on_it
            .add_link(NewLink::blocked_by(epic_target(7005)), &login("sam"), at(0))
            .unwrap();
        // Blocks an issue with the same number that is not an epic link.
        let mut blocks_an_issue = decision(2);
        blocks_an_issue.status = Status::NeedsYou;
        blocks_an_issue
            .add_link(
                NewLink::blocks(LinkTarget::Issue {
                    repo: repo("dashpay/platform"),
                    number: 7005,
                }),
                &login("sam"),
                at(0),
            )
            .unwrap();
        // Blocks the same number in another repository.
        let mut elsewhere = decision(3);
        elsewhere.status = Status::NeedsYou;
        elsewhere
            .add_link(
                NewLink::blocks(LinkTarget::Epic {
                    repo: repo("dashpay/grovedb"),
                    number: 7005,
                    release: false,
                    next_step: false,
                }),
                &login("sam"),
                at(0),
            )
            .unwrap();
        // The name of the repository in another case is the same epic.
        let mut shouted = decision(4);
        shouted.status = Status::Grading;
        shouted
            .add_link(
                NewLink::blocks(LinkTarget::Epic {
                    repo: repo("DashPay/Platform"),
                    number: 7005,
                    release: true,
                    next_step: false,
                }),
                &login("sam"),
                at(0),
            )
            .unwrap();
        let way = in_the_way(
            &epic,
            &[waits_on_it, blocks_an_issue, elsewhere, shouted],
            &[],
            &[],
        );
        assert_eq!(way.decisions, vec![DecisionId::service(4)]);
    }

    #[test]
    fn should_never_show_a_local_decision() {
        let mut kept_local = waiting(1, Some(7005));
        kept_local.id = DecisionId::local(1);
        let mut epic = imported(1, 7005);
        // Even one that somehow got among the items.
        epic.items.push(super::super::Join {
            item: Item::Decision {
                decision: DecisionId::local(1),
            },
            by: person("sam"),
            at: noon(2026, 12, 18),
            seen: None,
        });
        assert!(in_the_way(&epic, &[kept_local], &[], &[]).is_empty());
        // Nor one the service keeps for some people only.
        let mut restricted = waiting(1, Some(7005));
        restricted.id = DecisionId::restricted(1);
        restricted.visibility = crate::decision::Visibility::Restricted;
        assert!(in_the_way(&epic, &[restricted], &[], &[]).is_empty());
    }
}
