//! Filing: what a thread or a person sends to put a decision in the
//! register, and how a decision is made from it.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::decision::{
    Actor, Decision, DecisionOption, Importance, Level, OptionSource, Pick, ReadAt, Visibility,
};
use crate::grading::GradingDepth;
use crate::ids::{DecisionId, LinkId, Login, Repo};
use crate::importance::Register;
use crate::link::{Link, NewLink};
use crate::status::Status;
use crate::validate::{Problem, store_problem, validate_filing};

/// A decision as it is filed: everything the filer knows, and nothing a
/// store gives (the id, who filed it, the status, the times).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewDecision {
    /// One plain sentence ending in a question mark.
    pub question: String,
    /// One or two sentences for someone who has not read the code.
    pub why_it_matters: String,
    /// The one person whose call it is. A filing without one is refused.
    pub decider: Option<Login>,
    /// The repository it is about, when there is one.
    pub project: Option<Repo>,
    /// The part of the project, when there is one.
    pub area: Option<String>,
    /// Set for consensus rules, anything a shipped protocol version
    /// selects, public interfaces, cryptography and fees.
    #[serde(default)]
    pub cannot_be_undone: bool,
    /// How much thought grading needs. Leave it out for `full`. `simple`
    /// when the facts are few and the options are clear-cut. `trivial`
    /// when no thought is needed.
    #[serde(default)]
    pub grading_depth: GradingDepth,
    /// The options, at least two. "Do nothing" and "decide later" are
    /// always worth considering.
    pub options: Vec<DecisionOption>,
    /// What the filer would choose, and why.
    pub author_pick: Option<Pick>,
    /// What the decision blocks and what blocks it.
    #[serde(default)]
    pub links: Vec<NewLink>,
    /// Decisions whose answers must agree with this one's.
    #[serde(default)]
    pub linked_decisions: Vec<DecisionId>,
    /// The commits and pull request heads the facts were read at.
    #[serde(default)]
    pub read_at: Vec<ReadAt>,
    /// When an answer is needed by, if there is a date.
    pub due_at: Option<DateTime<Utc>>,
    /// Who may see it. Restricted when the filing does not say, so that a
    /// filer who is unsure does not show it to the whole team.
    #[serde(default)]
    pub visibility: Visibility,
}

impl Decision {
    /// Makes the stored decision from a filing.
    ///
    /// `id` comes from the store and must belong to the store the filing's
    /// visibility calls for. The decision starts as a draft at version 1,
    /// with its links numbered from 1 and the level the rules give it by
    /// itself; a store that holds other decisions works the level out again
    /// with all of them ([`Register::computed_level`]). Every problem with
    /// the filing is returned, not only the first.
    pub fn from_filing(
        filing: NewDecision,
        id: DecisionId,
        filed_by: Actor,
        now: DateTime<Utc>,
    ) -> Result<Decision, Vec<Problem>> {
        let mut problems = validate_filing(&filing);
        if let Some(problem) = store_problem(&id, filing.visibility) {
            problems.push(problem);
        }
        let Some(decider) = filing.decider.clone() else {
            // `validate_filing` has already reported the missing decider.
            return Err(problems);
        };
        if !problems.is_empty() {
            return Err(problems);
        }
        // Whatever the filing says, every option it brings is the filer's.
        let mut options = filing.options;
        for option in &mut options {
            option.source = OptionSource::Filer;
        }
        let links: Vec<Link> = filing
            .links
            .into_iter()
            .zip(1u64..)
            .map(|(link, number)| link.into_link(LinkId::numbered(number), filed_by.login.clone()))
            .collect();
        let mut decision = Decision {
            // The store gives the number; the type gives the letter.
            id: id.typed(filing.visibility),
            question: filing.question.trim().to_owned(),
            why_it_matters: filing.why_it_matters.trim().to_owned(),
            decider,
            filed_by,
            project: filing.project,
            area: filing.area.map(|area| area.trim().to_owned()),
            importance: Importance::computed(Level::Low),
            cannot_be_undone: filing.cannot_be_undone,
            grading_depth: filing.grading_depth,
            options,
            author_pick: filing.author_pick,
            links,
            linked_decisions: filing.linked_decisions,
            read_at: filing.read_at,
            due_at: filing.due_at,
            visibility: filing.visibility,
            // It goes to its decider as filed; a grading is asked for later.
            status: Status::NeedsYou,
            closed_by_agent: None,
            moved_by_agent: None,
            together: None,
            outcome: None,
            grading: None,
            version: 1,
            created_at: now,
            updated_at: now,
        };
        let level =
            Register::new(std::slice::from_ref(&decision)).computed_level(&decision.id, now);
        decision.importance.level = level;
        Ok(decision)
    }

    /// The id the next link added to this decision gets: one more than the
    /// highest number in use.
    pub fn next_link_id(&self) -> LinkId {
        let highest = self
            .links
            .iter()
            .filter_map(|link| link.id.as_str().parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        LinkId::numbered(highest.saturating_add(1))
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::link::LinkTarget;
    use crate::testing::{at, filing, login, repo, thread};

    fn filer() -> Actor {
        Actor::thread(login("ana"), thread("t-filer"))
    }

    #[test]
    fn should_make_a_decision_for_its_decider_at_version_one() {
        let record =
            Decision::from_filing(filing(), DecisionId::service(12), filer(), at(5)).unwrap();
        assert_eq!(record.id, DecisionId::service(12));
        assert_eq!(record.status, Status::NeedsYou);
        assert_eq!(record.version, 1);
        assert_eq!(record.created_at, at(5));
        assert_eq!(record.updated_at, at(5));
        assert_eq!(record.decider, login("sam"));
        assert_eq!(record.filed_by, filer());
        assert_eq!(record.outcome, None);
        assert_eq!(record.grading, None);
        assert_eq!(record.importance, Importance::computed(Level::Low));
    }

    #[test]
    fn should_number_the_links_and_work_out_the_level() {
        let mut new = filing();
        new.links = vec![
            NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 1)),
            NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 2)),
        ];
        let record = Decision::from_filing(new, DecisionId::service(1), filer(), at(0)).unwrap();
        let ids: Vec<&str> = record.links.iter().map(|link| link.id.as_str()).collect();
        assert_eq!(ids, vec!["1", "2"]);
        assert!(
            record
                .links
                .iter()
                .all(|link| link.added_by == login("ana"))
        );
        assert_eq!(record.importance.level, Level::High);
        assert_eq!(record.next_link_id().as_str(), "3");
    }

    #[test]
    fn should_return_every_problem_with_the_filing() {
        let mut new = filing();
        new.question = "Not a question".to_owned();
        new.decider = None;
        let problems =
            Decision::from_filing(new, DecisionId::service(1), filer(), at(0)).unwrap_err();
        let fields: Vec<&str> = problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, vec!["question", "decider"]);
    }

    #[test]
    fn should_refuse_a_local_filing_in_the_service_and_a_team_one_locally() {
        let mut new = filing();
        new.visibility = Visibility::Local;
        let problems =
            Decision::from_filing(new.clone(), DecisionId::service(1), filer(), at(0)).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].field, "visibility");
        assert!(Decision::from_filing(new, DecisionId::local(1), filer(), at(0)).is_ok());

        let team = filing();
        assert!(Decision::from_filing(team, DecisionId::local(2), filer(), at(0)).is_err());
    }

    #[test]
    fn should_write_a_restricted_filing_with_its_own_letter_and_keep_the_number() {
        let mut new = filing();
        new.visibility = Visibility::Restricted;
        let record =
            Decision::from_filing(new.clone(), DecisionId::service(7), filer(), at(0)).unwrap();
        assert_eq!(record.id.as_str(), "S-7");
        let problems =
            Decision::from_filing(new, DecisionId::local(7), filer(), at(0)).unwrap_err();
        assert_eq!(problems[0].field, "visibility");
    }

    #[test]
    fn should_not_show_a_filing_to_the_whole_team_when_it_does_not_say() {
        let new: NewDecision = serde_json::from_str(
            r#"{
                "question": "Which host?",
                "whyItMatters": "It decides who can reach the register.",
                "decider": "sam",
                "options": [
                    {"id":"A","title":"Mac","whatItMeans":"Run it at home.",
                     "whatHappensNext":"Nothing new.","effort":"none","canBeUndone":true},
                    {"id":"B","title":"Cloud","whatItMeans":"Rent a server.",
                     "whatHappensNext":"Set it up.","effort":"medium","canBeUndone":true}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(new.visibility, Visibility::Restricted);
        assert!(!new.cannot_be_undone);
        assert_eq!(new.grading_depth, GradingDepth::Full);
        assert!(new.links.is_empty());
        assert_eq!(validate_filing(&new), Vec::new());
    }

    #[test]
    fn should_carry_how_much_thought_grading_needs_into_the_decision() {
        let record =
            Decision::from_filing(filing(), DecisionId::service(1), filer(), at(0)).unwrap();
        assert_eq!(record.grading_depth, GradingDepth::Full);

        let mut new = filing();
        new.grading_depth = GradingDepth::Trivial;
        let record = Decision::from_filing(new, DecisionId::service(2), filer(), at(0)).unwrap();
        assert_eq!(record.grading_depth, GradingDepth::Trivial);

        // As an agent writes it.
        let mut json = serde_json::to_value(filing()).unwrap();
        json["gradingDepth"] = serde_json::json!("simple");
        let new: NewDecision = serde_json::from_value(json).unwrap();
        assert_eq!(new.grading_depth, GradingDepth::Simple);
    }

    #[test]
    fn should_mark_every_filed_option_as_the_filers() {
        let mut new = filing();
        new.options[1].source = OptionSource::Grader;
        let record = Decision::from_filing(new, DecisionId::service(1), filer(), at(0)).unwrap();
        assert!(
            record
                .options
                .iter()
                .all(|option| option.source == OptionSource::Filer)
        );
    }

    #[test]
    fn should_trim_the_question() {
        let mut new = filing();
        new.question = "  Which host?  ".to_owned();
        let record = Decision::from_filing(new, DecisionId::service(1), filer(), at(0)).unwrap();
        assert_eq!(record.question, "Which host?");
    }

    #[test]
    fn should_number_the_next_link_past_ids_that_are_not_numbers() {
        let mut record =
            Decision::from_filing(filing(), DecisionId::service(1), filer(), at(0)).unwrap();
        assert_eq!(record.next_link_id().as_str(), "1");
        record.links.push(
            NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 1))
                .into_link(LinkId::parse("custom").unwrap(), login("ana")),
        );
        record.links.push(
            NewLink::blocks(LinkTarget::pull_request(repo("dashpay/platform"), 2))
                .into_link(LinkId::parse("7").unwrap(), login("ana")),
        );
        assert_eq!(record.next_link_id().as_str(), "8");
    }
}
