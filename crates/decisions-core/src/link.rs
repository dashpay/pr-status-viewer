//! Links: what a decision blocks, what blocks it, and what should happen to
//! each blocked item when the decision is answered.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{CardId, CommitSha, DecisionId, LinkId, Login, OptionId, Repo, ThreadId};

/// One link between a decision and something else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    /// Unique within the decision. Given by [`crate::decision::Decision::add_link`].
    pub id: LinkId,
    /// What is linked.
    pub target: LinkTarget,
    /// Which of the two waits on the other.
    pub direction: Direction,
    /// What should happen to the target for particular options. An option
    /// with no entry gets what its kind of target gets by default: see
    /// [`Effect`].
    #[serde(default)]
    pub on_choice: Vec<OnChoice>,
    /// Who added the link. What it makes run on a computer (a message to a
    /// thread, an answer to a card, the start of prepared work) runs only
    /// on a computer of this person, so nobody's brief is ever started on
    /// someone else's machine.
    pub added_by: Login,
}

impl Link {
    /// What is set for `option`, or `None` when the link has no entry for
    /// it (or when the answer was not one of the options).
    pub fn effect_for(&self, option: Option<&OptionId>) -> Option<&Effect> {
        let option = option?;
        self.on_choice
            .iter()
            .find(|entry| &entry.option == option)
            .map(|entry| &entry.effect)
    }
}

/// A link as it is given when filing or adding: a [`Link`] without its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewLink {
    /// What is linked.
    pub target: LinkTarget,
    /// Which of the two waits on the other.
    pub direction: Direction,
    /// What should happen to the target for particular options.
    #[serde(default)]
    pub on_choice: Vec<OnChoice>,
}

impl NewLink {
    /// A link saying the decision blocks `target`, with nothing special per
    /// option.
    pub fn blocks(target: LinkTarget) -> Self {
        Self {
            target,
            direction: Direction::Blocks,
            on_choice: Vec::new(),
        }
    }

    /// A link saying the decision is blocked by `target`.
    pub fn blocked_by(target: LinkTarget) -> Self {
        Self {
            target,
            direction: Direction::BlockedBy,
            on_choice: Vec::new(),
        }
    }

    /// The stored link, with the id the decision gave it and who added it.
    pub fn into_link(self, id: LinkId, added_by: Login) -> Link {
        Link {
            id,
            target: self.target,
            direction: self.direction,
            on_choice: self.on_choice,
            added_by,
        }
    }
}

/// Which side of a link waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    /// The target waits on this decision.
    Blocks,
    /// This decision waits on the target.
    BlockedBy,
}

/// The thing a link points at. In JSON it is an object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LinkTarget {
    /// A pull request.
    PullRequest {
        /// The repository.
        repo: Repo,
        /// The pull request's number.
        number: u64,
        /// What an app last saw of it. `None` until one has reported.
        observed: Option<PullRequestObserved>,
    },
    /// An issue.
    Issue {
        /// The repository.
        repo: Repo,
        /// The issue's number.
        number: u64,
    },
    /// A roadmap epic (an issue that tracks a larger piece of work).
    Epic {
        /// The repository.
        repo: Repo,
        /// The epic's issue number.
        number: u64,
        /// True when it is a release epic. Holding one up is Critical.
        release: bool,
        /// True when the decision holds up the epic's next step, not a
        /// later one. That is High.
        next_step: bool,
    },
    /// A T3 Code thread that has ended its turn and waits for the answer.
    Thread {
        /// The thread.
        thread: ThreadId,
    },
    /// A T3 Code question card: a question a thread put to the user.
    QuestionCard {
        /// The thread that asked.
        thread: ThreadId,
        /// The card (T3 Code's pending request).
        card: CardId,
    },
    /// Work that has not started, with the brief to start it from.
    Work {
        /// What to start.
        brief: WorkBrief,
        /// The thread it was started as, once it has been.
        started: Option<ThreadId>,
    },
    /// Another decision.
    Decision {
        /// That decision.
        decision: DecisionId,
    },
}

impl LinkTarget {
    /// A pull request nobody has observed yet.
    pub fn pull_request(repo: Repo, number: u64) -> Self {
        LinkTarget::PullRequest {
            repo,
            number,
            observed: None,
        }
    }

    /// The words for this kind of target, such as "pull request".
    pub fn kind_label(&self) -> &'static str {
        match self {
            LinkTarget::PullRequest { .. } => "pull request",
            LinkTarget::Issue { .. } => "issue",
            LinkTarget::Epic { .. } => "epic",
            LinkTarget::Thread { .. } => "thread",
            LinkTarget::QuestionCard { .. } => "question card",
            LinkTarget::Work { .. } => "work not started",
            LinkTarget::Decision { .. } => "decision",
        }
    }

    /// True when the target is a pull request that an app has seen merged
    /// or closed. Such a pull request no longer waits on anything.
    pub fn is_settled_pull_request(&self) -> bool {
        matches!(
            self,
            LinkTarget::PullRequest {
                observed: Some(observed),
                ..
            } if observed.state != PullRequestState::Open
        )
    }
}

/// The last state of a pull request that an app reported. The stores do not
/// treat it as the truth, only as the last thing seen, so that what a
/// decision frees can be counted where GitHub is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestObserved {
    /// Open, merged or closed.
    pub state: PullRequestState,
    /// Its head commit, when the app knew it.
    pub head: Option<CommitSha>,
    /// When this state and head were first seen. A later report of the
    /// same state and head does not move it.
    pub observed_at: DateTime<Utc>,
}

/// The state of a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PullRequestState {
    /// Still open.
    Open,
    /// Merged.
    Merged,
    /// Closed without merging.
    Closed,
}

/// Everything needed to start a piece of work as a new T3 Code thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkBrief {
    /// The new thread's title.
    pub title: String,
    /// The T3 Code project to start it in: its id, or a path inside it.
    pub t3_project: String,
    /// The branch the thread's worktree starts from.
    pub base_branch: String,
    /// The T3 Code provider instance, such as `claudeAgent_cliproxy`.
    pub provider: String,
    /// The model, such as `claude-fable-5-2`.
    pub model: String,
    /// How hard the model should work.
    pub effort: ThreadEffort,
    /// The first message of the thread.
    pub prompt: String,
}

/// How hard the model of a started thread works. There is no level above
/// `xhigh` here on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ThreadEffort {
    /// The least.
    Low,
    /// The middle.
    Medium,
    /// The usual level for real work.
    High,
    /// The most that is ever used.
    Xhigh,
}

impl ThreadEffort {
    /// The value T3 Code's `effort` option takes, such as `xhigh`.
    pub fn as_str(self) -> &'static str {
        match self {
            ThreadEffort::Low => "low",
            ThreadEffort::Medium => "medium",
            ThreadEffort::High => "high",
            ThreadEffort::Xhigh => "xhigh",
        }
    }
}

/// What should happen to a link's target when one particular option is
/// chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnChoice {
    /// The option this entry is for.
    pub option: OptionId,
    /// What happens to the target then.
    pub effect: Effect,
}

/// What happens to a link's target for one option.
///
/// Without an entry, a target gets what its kind gets by default. A waiting
/// thread is messaged, a question card is answered, another decision is
/// released, and an issue, epic or pull request gets a comment (never for a
/// restricted decision). Work that has not started is the exception: it is
/// started only for the options that say `run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Effect {
    /// Leave the target alone for this option.
    Skip,
    /// Do what this kind of target gets.
    Run {
        /// Extra text for this option: a further line in the message to a
        /// thread, or the answer to give a question card. Not used for
        /// other targets.
        text: Option<String>,
    },
}

/// What a target is, without anything that changes over time. Two links
/// with the same key point at the same thing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TargetKey {
    /// A pull request.
    PullRequest(Repo, u64),
    /// An issue.
    Issue(Repo, u64),
    /// An epic.
    Epic(Repo, u64),
    /// A waiting thread.
    Thread(ThreadId),
    /// A question card.
    QuestionCard(ThreadId, CardId),
    /// Work not started. It has no name of its own, so it is known by the
    /// decision and link that hold its brief.
    Work(DecisionId, LinkId),
    /// Another decision.
    Decision(DecisionId),
}

impl Link {
    /// The identity of this link's target. `owner` is the decision the link
    /// is on.
    pub fn target_key(&self, owner: &DecisionId) -> TargetKey {
        match &self.target {
            LinkTarget::PullRequest { repo, number, .. } => {
                TargetKey::PullRequest(repo.clone(), *number)
            }
            LinkTarget::Issue { repo, number } => TargetKey::Issue(repo.clone(), *number),
            LinkTarget::Epic { repo, number, .. } => TargetKey::Epic(repo.clone(), *number),
            LinkTarget::Thread { thread } => TargetKey::Thread(thread.clone()),
            LinkTarget::QuestionCard { thread, card } => {
                TargetKey::QuestionCard(thread.clone(), card.clone())
            }
            LinkTarget::Work { .. } => TargetKey::Work(owner.clone(), self.id.clone()),
            LinkTarget::Decision { decision } => TargetKey::Decision(decision.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::testing::{at, brief, link_id, login, option_id, repo, sha, thread};

    #[test]
    fn should_write_targets_tagged_by_kind_in_camel_case() {
        let target = LinkTarget::Epic {
            repo: repo("dashpay/platform"),
            number: 7005,
            release: true,
            next_step: false,
        };
        let json = serde_json::to_value(&target).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "kind": "epic",
                "repo": "dashpay/platform",
                "number": 7005,
                "release": true,
                "nextStep": false
            })
        );
        assert_eq!(serde_json::from_value::<LinkTarget>(json).unwrap(), target);

        let card = LinkTarget::QuestionCard {
            thread: thread("t1"),
            card: CardId::parse("req-9").unwrap(),
        };
        assert_eq!(serde_json::to_value(&card).unwrap()["kind"], "questionCard");
    }

    #[test]
    fn should_write_a_brief_with_every_field_a_thread_start_needs() {
        let json = serde_json::to_value(brief("Port the parser")).unwrap();
        for key in [
            "title",
            "t3Project",
            "baseBranch",
            "provider",
            "model",
            "effort",
            "prompt",
        ] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
        assert_eq!(json["effort"], "high");
    }

    #[test]
    fn should_have_no_effort_above_xhigh() {
        assert_eq!(ThreadEffort::Xhigh.as_str(), "xhigh");
        assert!(serde_json::from_str::<ThreadEffort>("\"max\"").is_err());
        assert_eq!(
            serde_json::from_str::<ThreadEffort>("\"xhigh\"").unwrap(),
            ThreadEffort::Xhigh
        );
    }

    #[test]
    fn should_write_effects_tagged_by_do() {
        assert_eq!(
            serde_json::to_string(&Effect::Skip).unwrap(),
            r#"{"do":"skip"}"#
        );
        assert_eq!(
            serde_json::to_string(&Effect::Run { text: None }).unwrap(),
            r#"{"do":"run","text":null}"#
        );
        assert_eq!(
            serde_json::from_str::<Effect>(r#"{"do":"run"}"#).unwrap(),
            Effect::Run { text: None }
        );
    }

    #[test]
    fn should_find_the_effect_set_for_an_option() {
        let link = Link {
            id: link_id("1"),
            target: LinkTarget::Thread {
                thread: thread("t1"),
            },
            direction: Direction::Blocks,
            on_choice: vec![OnChoice {
                option: option_id("B"),
                effect: Effect::Skip,
            }],
            added_by: login("ana"),
        };
        assert_eq!(link.effect_for(Some(&option_id("B"))), Some(&Effect::Skip));
        assert_eq!(link.effect_for(Some(&option_id("A"))), None);
        assert_eq!(link.effect_for(None), None);
    }

    #[test]
    fn should_call_a_merged_or_closed_pull_request_settled() {
        let observed = |state| LinkTarget::PullRequest {
            repo: repo("dashpay/platform"),
            number: 1,
            observed: Some(PullRequestObserved {
                state,
                head: Some(sha('a')),
                observed_at: at(0),
            }),
        };
        assert!(!observed(PullRequestState::Open).is_settled_pull_request());
        assert!(observed(PullRequestState::Merged).is_settled_pull_request());
        assert!(observed(PullRequestState::Closed).is_settled_pull_request());
        assert!(!LinkTarget::pull_request(repo("dashpay/platform"), 1).is_settled_pull_request());
    }

    #[test]
    fn should_key_a_pull_request_by_repository_and_number_only() {
        let owner = DecisionId::service(1);
        let plain = NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 5))
            .into_link(link_id("1"), login("ana"));
        let seen = NewLink::blocks(LinkTarget::PullRequest {
            repo: repo("DashPay/Platform"),
            number: 5,
            observed: Some(PullRequestObserved {
                state: PullRequestState::Open,
                head: None,
                observed_at: at(3),
            }),
        })
        .into_link(link_id("2"), login("ana"));
        assert_eq!(plain.target_key(&owner), seen.target_key(&owner));
    }

    #[test]
    fn should_key_work_not_started_by_its_decision_and_link() {
        let work = |id: &str| {
            NewLink::blocks(LinkTarget::Work {
                brief: brief("Same brief"),
                started: None,
            })
            .into_link(link_id(id), login("ana"))
        };
        let owner = DecisionId::service(1);
        assert_ne!(work("1").target_key(&owner), work("2").target_key(&owner));
        assert_ne!(
            work("1").target_key(&owner),
            work("1").target_key(&DecisionId::service(2))
        );
    }

    #[test]
    fn should_read_a_new_link_without_per_option_entries() {
        let link: NewLink = serde_json::from_str(
            r#"{"target":{"kind":"issue","repo":"dashpay/platform","number":3},"direction":"blockedBy"}"#,
        )
        .unwrap();
        assert_eq!(link.direction, Direction::BlockedBy);
        assert!(link.on_choice.is_empty());
    }
}
