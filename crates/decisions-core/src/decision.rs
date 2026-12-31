//! The record: one decision and its options.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::grading::{Grading, GradingDepth};
use crate::ids::{CommitSha, DecisionId, Login, OptionId, Repo, StoreKind, ThreadId};
use crate::link::Link;
use crate::outcome::Outcome;
use crate::status::Status;
use crate::together::{Together, TogetherState};

/// One decision that a person has to take, with everything known about it.
///
/// This is the stored record. Values worked out from it and from the other
/// decisions (what it frees, its place in "Needs me") are not kept here: see
/// [`crate::importance`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    /// `D-<number>` for a team decision and `S-<number>` for a restricted
    /// one, both in the team's service; `L-<number>` in a local store on
    /// one computer.
    pub id: DecisionId,
    /// One plain sentence ending in a question mark.
    pub question: String,
    /// One or two sentences for someone who has not read the code.
    pub why_it_matters: String,
    /// The one person whose call it is.
    pub decider: Login,
    /// Who filed it.
    pub filed_by: Actor,
    /// The repository it is about, such as `dashpay/platform`, when there is
    /// one.
    pub project: Option<Repo>,
    /// The part of the project, such as `sdk`, when there is one.
    pub area: Option<String>,
    /// How important it is: the level the rules give, and a person's
    /// override when there is one.
    pub importance: Importance,
    /// Set for consensus rules, anything a shipped protocol version selects,
    /// public interfaces, cryptography and fees. Separate from importance.
    pub cannot_be_undone: bool,
    /// How much thought grading it needs, as whoever filed it said or a
    /// person set later. `full` when nothing was said.
    #[serde(default)]
    pub grading_depth: GradingDepth,
    /// The options, at least two.
    pub options: Vec<DecisionOption>,
    /// What whoever filed it would choose, and why.
    pub author_pick: Option<Pick>,
    /// What this decision blocks and what blocks it.
    pub links: Vec<Link>,
    /// Decisions whose answers must agree with this one's.
    pub linked_decisions: Vec<DecisionId>,
    /// The commits and pull request heads the facts were read at.
    pub read_at: Vec<ReadAt>,
    /// When an answer is needed by, if there is a date.
    pub due_at: Option<DateTime<Utc>>,
    /// Who may see it.
    pub visibility: Visibility,
    /// Where it stands.
    pub status: Status,
    /// The agent that closed it in its decider's name, when one did. Absent
    /// while it is open, when a person closed it, and on every decision kept
    /// before agents could close one. The register fills it in from the
    /// call: nothing a caller sends can leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_by_agent: Option<ClosedByAgent>,
    /// The agent that moved it here from its decider's computer, when one
    /// did. Absent on a decision that was filed here, on one a person moved,
    /// and on every decision kept before agents could move one. The register
    /// fills it in from the call, as it does for the mark above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_by_agent: Option<MovedByAgent>,
    /// The colleagues its decider involved, and what each of them and the
    /// decider chose ([`crate::together`]). Absent while nobody was
    /// involved: its decider then answers it alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub together: Option<Together>,
    /// The answer, once there is one: the decider's, or the final decision
    /// of everyone who decides together.
    pub outcome: Option<Outcome>,
    /// The latest grading, once there is one. Earlier gradings are kept by
    /// the store, not here.
    pub grading: Option<Grading>,
    /// Goes up by one with every change. An edit names the version it was
    /// made against, so two edits cannot overwrite each other.
    pub version: u64,
    /// When it was filed.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl Decision {
    /// The option with this id, if the decision has one.
    pub fn option(&self, id: &OptionId) -> Option<&DecisionOption> {
        self.options.iter().find(|option| &option.id == id)
    }

    /// Which store the decision lives in, read from its id.
    pub fn store(&self) -> StoreKind {
        self.id.store()
    }

    /// True when `who` is the decider.
    pub fn is_decider(&self, who: &Login) -> bool {
        &self.decider == who
    }

    /// True when `who` is the decider or the person it was filed for. These
    /// two may edit the record; anyone else may only propose options.
    pub fn is_owner(&self, who: &Login) -> bool {
        self.is_decider(who) || &self.filed_by.login == who
    }

    /// True when `who` may read it, and so learn that it exists. `dcg` says
    /// whether they are a DCG team member. This is the one rule: a store
    /// asks it before it answers anyone about a decision.
    ///
    /// Everyone signed in reads a team decision. A restricted one is read
    /// by DCG team members, by the two people it is between and by the
    /// colleagues who were involved in it. A local one is on its reader's
    /// own computer already.
    pub fn may_read(&self, who: &Login, dcg: bool) -> bool {
        match self.visibility {
            Visibility::Team | Visibility::Local => true,
            Visibility::Restricted => dcg || self.named_readers().contains(&who),
        }
    }

    /// Everyone who reads it whatever else is said of them: its decider,
    /// whoever filed it, and the colleagues who were involved.
    pub fn named_readers(&self) -> Vec<&Login> {
        let mut readers = self.parties();
        if !readers.contains(&&self.filed_by.login) {
            readers.push(&self.filed_by.login);
        }
        readers
    }

    /// True for a decision the whole team may read. Only such a one is ever
    /// shown where everybody looks: the roadmap, the feed, a comment on
    /// GitHub, an expectation or a question.
    pub fn is_the_teams(&self) -> bool {
        self.visibility == Visibility::Team && self.store() == StoreKind::Service
    }

    /// True while the decision still waits for its answer: draft, grading,
    /// needs you or deferred.
    pub fn is_open(&self) -> bool {
        self.status.is_open()
    }

    /// Whose move it is, when it waits on someone: its decider, once it is
    /// in "needs you". When colleagues are involved it is whoever has not
    /// chosen yet; then, on a deadlock with an override asked for, whoever
    /// was asked and has not answered; and otherwise every party, since any
    /// of them can make the final decision or end the deadlock. A deferred
    /// decision waits on its date or event, and a closed one on nobody.
    /// "Needs me" lists a person's decisions by this.
    pub fn waits_on(&self) -> Vec<&Login> {
        if self.status != Status::NeedsYou {
            return Vec::new();
        }
        match (self.together_state(true), &self.together) {
            (Some(TogetherState::Waiting), _) => self.still_to_choose(),
            (Some(TogetherState::OverrideAsked), Some(together)) => together
                .override_asked
                .iter()
                .flat_map(|asked| asked.unanswered())
                .collect(),
            _ => self.parties(),
        }
    }
}

/// A person, and the T3 Code thread that acted for them when one did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    /// The person's GitHub login.
    pub login: Login,
    /// The T3 Code thread that acted for them, when an agent did it.
    pub thread: Option<ThreadId>,
}

impl Actor {
    /// A person acting by themselves.
    pub fn person(login: Login) -> Self {
        Self {
            login,
            thread: None,
        }
    }

    /// A T3 Code thread acting for a person.
    pub fn thread(login: Login, thread: ThreadId) -> Self {
        Self {
            login,
            thread: Some(thread),
        }
    }
}

/// The agent that withdrew a decision, marked it "not a decision" or said
/// another one replaced it, in its decider's name
/// ([`Decision::close_by_agent`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClosedByAgent {
    /// The name of the device whose token made the call, for people to
    /// read, such as "decide on Sam's Mac". `None` when the call came
    /// without one.
    pub computer: Option<String>,
    /// The T3 Code thread the agent ran in, when it said. The register
    /// takes the agent's word for it.
    pub thread: Option<ThreadId>,
    /// Why it was closed, as the agent wrote it. Never empty.
    pub reason: String,
}

impl ClosedByAgent {
    /// The mark in words: "Closed by an agent for sam".
    pub fn label(decider: &Login) -> String {
        format!("Closed by an agent for {decider}")
    }

    /// Where it came from, after the mark: " on decide on Sam's Mac", or
    /// nothing without a computer.
    pub fn suffix(&self) -> String {
        match &self.computer {
            Some(computer) => format!(" on {computer}"),
            None => String::new(),
        }
    }
}

/// The agent that moved a decision from its decider's computer to the
/// team's register, in the decider's name ([`crate::moving`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MovedByAgent {
    /// The id it had on that computer, such as `L-3`.
    pub from: DecisionId,
    /// The name of the device whose token made the call, for people to
    /// read, such as "decide on Sam's Mac". `None` when the call came
    /// without one.
    pub computer: Option<String>,
    /// The T3 Code thread the agent ran in, when it said. The register
    /// takes the agent's word for it.
    pub thread: Option<ThreadId>,
}

impl MovedByAgent {
    /// The mark in words: "Moved here by an agent for sam". `person` is
    /// whose name it was moved in: whoever filed it here.
    pub fn label(person: &Login) -> String {
        format!("Moved here by an agent for {person}")
    }

    /// Where it came from, after the mark: " on decide on Sam's Mac", or
    /// nothing without a computer.
    pub fn suffix(&self) -> String {
        match &self.computer {
            Some(computer) => format!(" on {computer}"),
            None => String::new(),
        }
    }
}

/// How important a decision is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Importance {
    /// The level the rules gave when the store last worked it out.
    pub level: Level,
    /// A person's own level, which wins over the rules while it is set.
    pub overridden: Option<LevelOverride>,
}

impl Importance {
    /// Importance by the rules alone, with no override.
    pub fn computed(level: Level) -> Self {
        Self {
            level,
            overridden: None,
        }
    }

    /// The level to show and order by: the override when there is one,
    /// otherwise the level the rules gave.
    pub fn effective(&self) -> Level {
        self.overridden
            .as_ref()
            .map_or(self.level, |overridden| overridden.level)
    }
}

/// A level a person set by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LevelOverride {
    /// The level they chose.
    pub level: Level,
    /// Who chose it.
    pub by: Login,
    /// When.
    pub at: DateTime<Utc>,
}

/// How important a decision is, from `critical` (most) to `low` (least).
/// `critical`: it holds up a release epic, or five or more pull requests or
/// threads, or has a date within seven days. `high`: it holds up two or more
/// pull requests or threads, or the next step of an epic. `medium`: it holds
/// up one thing. `low`: it holds up nothing right now.
// The variants carry no doc comments on purpose: with them the JSON Schema
// becomes a `oneOf` of constants, and the grading schema must stay a plain
// `enum` for the tools that enforce it. A test in `schema` checks that.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Critical,
    High,
    Medium,
    Low,
}

impl Level {
    /// A number to order by: 3 for critical down to 0 for low.
    pub fn rank(self) -> u8 {
        match self {
            Level::Critical => 3,
            Level::High => 2,
            Level::Medium => 1,
            Level::Low => 0,
        }
    }

    /// The word shown to people: "Critical", "High", "Medium" or "Low".
    pub fn label(self) -> &'static str {
        match self {
            Level::Critical => "Critical",
            Level::High => "High",
            Level::Medium => "Medium",
            Level::Low => "Low",
        }
    }
}

/// One way to answer a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DecisionOption {
    /// Short and unique within the decision, such as `A`.
    pub id: OptionId,
    /// A few words naming the option.
    pub title: String,
    /// What choosing it means, in plain words.
    pub what_it_means: String,
    /// Reasons for it. May be empty when filed; at least one is needed
    /// before the decision reaches its decider.
    #[serde(default)]
    pub pros: Vec<String>,
    /// Reasons against it. May be empty when filed; at least one is needed
    /// before the decision reaches its decider.
    #[serde(default)]
    pub cons: Vec<String>,
    /// What happens next if it is chosen.
    pub what_happens_next: String,
    /// How much work it is.
    pub effort: OptionEffort,
    /// Whether choosing it can be undone later.
    pub can_be_undone: bool,
    /// Who put the option on the decision.
    #[serde(default)]
    pub source: OptionSource,
}

/// How much work an option is: `none` (nothing to do, as in "do nothing"),
/// `small` (hours), `medium` (days) or `large` (weeks or more).
// No doc comments on the variants: see `Level`.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OptionEffort {
    None,
    Small,
    Medium,
    Large,
}

/// Who put an option on a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OptionSource {
    /// Whoever filed the decision.
    #[default]
    Filer,
    /// The grader found it missing and added it.
    Grader,
    /// A person proposed it later.
    Person,
}

/// A choice of one option, with the reason for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pick {
    /// The id of the option chosen.
    pub option: OptionId,
    /// Why this option, in a few plain sentences.
    pub reason: String,
}

/// Where a fact was read: a commit, or the head of a pull request. When the
/// code there moves, the decision may be out of date.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ReadAt {
    /// A commit of a repository.
    Commit {
        /// The repository.
        repo: Repo,
        /// The commit that was read.
        commit: CommitSha,
    },
    /// A pull request, at the head commit it had when it was read.
    PullRequest {
        /// The repository.
        repo: Repo,
        /// The pull request's number.
        number: u64,
        /// Its head commit when it was read.
        head: CommitSha,
    },
}

/// Who may see a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Visibility {
    /// Everyone on the team. Kept in the team's service.
    Team,
    /// DCG team members, its decider and whoever filed it. Kept in the
    /// team's service, which shows it to nobody else. This is the default,
    /// so a filing that does not say is not shown to the whole team.
    #[default]
    Restricted,
    /// Only its decider, on their own computer. Never sent to the service.
    /// For something trivial: nobody else, and no other device, sees it.
    Local,
}

impl Visibility {
    /// The store a decision with this visibility must live in.
    pub fn store(self) -> StoreKind {
        match self {
            Visibility::Team | Visibility::Restricted => StoreKind::Service,
            Visibility::Local => StoreKind::Local,
        }
    }

    /// True for a decision that only its decider ever reads. An agent may
    /// record its decider's answer only on such a one
    /// ([`Decision::record_outcome_by_agent`]): nobody else waits on the
    /// answer or reads it, so a wrong record misleads nobody but the person
    /// who can see and correct it. Today that is a local decision. A
    /// personal one (P) belongs here on the day that type is added; a team
    /// or a restricted decision never does.
    pub fn is_the_deciders_alone(self) -> bool {
        match self {
            Visibility::Local => true,
            Visibility::Team | Visibility::Restricted => false,
        }
    }

    /// The type in words, as a sentence names it: "a team decision".
    pub fn words(self) -> &'static str {
        match self {
            Visibility::Team => "a team decision",
            Visibility::Restricted => "a restricted decision",
            Visibility::Local => "a local decision",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{decision, login};

    #[test]
    fn should_let_the_override_win_over_the_computed_level() {
        let mut importance = Importance::computed(Level::Low);
        assert_eq!(importance.effective(), Level::Low);
        importance.overridden = Some(LevelOverride {
            level: Level::Critical,
            by: login("sam"),
            at: crate::testing::at(0),
        });
        assert_eq!(importance.effective(), Level::Critical);
        assert_eq!(importance.level, Level::Low);
    }

    #[test]
    fn should_rank_levels_from_critical_down_to_low() {
        let mut levels = [Level::Low, Level::Critical, Level::Medium, Level::High];
        levels.sort_by_key(|level| std::cmp::Reverse(level.rank()));
        assert_eq!(
            levels,
            [Level::Critical, Level::High, Level::Medium, Level::Low]
        );
    }

    #[test]
    fn should_let_dcg_members_and_its_own_people_read_a_restricted_decision() {
        let mut record = decision(1);
        record.decider = login("ana");
        record.filed_by = Actor::person(login("sam"));
        // Everyone reads a team decision.
        assert!(record.may_read(&login("eve"), false));
        assert!(record.is_the_teams());

        record.visibility = Visibility::Restricted;
        assert!(record.may_read(&login("max"), true));
        assert!(record.may_read(&login("ana"), false));
        assert!(record.may_read(&login("Sam"), false));
        assert!(!record.may_read(&login("eve"), false));
        assert!(!record.is_the_teams());
        assert_eq!(Visibility::Restricted.store(), StoreKind::Service);
        assert_eq!(
            serde_json::to_string(&Visibility::Restricted).unwrap(),
            "\"restricted\""
        );
    }

    #[test]
    fn should_default_a_filing_to_restricted() {
        assert_eq!(Visibility::default(), Visibility::Restricted);
        assert_eq!(Visibility::Local.store(), StoreKind::Local);
        assert_eq!(
            serde_json::to_string(&Visibility::Local).unwrap(),
            "\"local\""
        );
        assert_eq!(Visibility::Team.store(), StoreKind::Service);
    }

    #[test]
    fn should_know_the_decider_and_the_filer_whatever_the_letter_case() {
        let record = decision(1);
        assert!(record.is_decider(&login("SAM")));
        assert!(!record.is_decider(&login("ana")));
        assert!(record.is_owner(&login("Ana")));
        assert!(!record.is_owner(&login("bob")));
    }

    #[test]
    fn should_find_an_option_by_its_id() {
        let record = decision(1);
        assert_eq!(
            record
                .option(&crate::testing::option_id("B"))
                .map(|o| o.title.as_str()),
            Some("Option B")
        );
        assert!(record.option(&crate::testing::option_id("Z")).is_none());
    }

    #[test]
    fn should_write_read_at_references_tagged_by_kind() {
        let commit = ReadAt::Commit {
            repo: crate::testing::repo("dashpay/platform"),
            commit: crate::testing::sha('a'),
        };
        let json = serde_json::to_value(&commit).unwrap();
        assert_eq!(json["kind"], "commit");
        let pull = ReadAt::PullRequest {
            repo: crate::testing::repo("dashpay/platform"),
            number: 7,
            head: crate::testing::sha('b'),
        };
        let json = serde_json::to_value(&pull).unwrap();
        assert_eq!(json["kind"], "pullRequest");
        assert_eq!(json["number"], 7);
        assert_eq!(serde_json::from_value::<ReadAt>(json).unwrap(), pull);
    }

    #[test]
    fn should_read_an_option_without_pros_cons_or_source() {
        let option: DecisionOption = serde_json::from_str(
            r#"{"id":"A","title":"Wait","whatItMeans":"Do nothing.",
                "whatHappensNext":"Nothing.","effort":"none","canBeUndone":true}"#,
        )
        .unwrap();
        assert!(option.pros.is_empty());
        assert!(option.cons.is_empty());
        assert_eq!(option.source, OptionSource::Filer);
    }
}
