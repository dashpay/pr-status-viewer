//! Calls about the roadmap: its epics and the categories they are in.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::LastGrouping;
use crate::decision::Decision;
use crate::expectation::{Expectation, Standing, Tree};
use crate::ids::{EpicId, IdempotencyKey, Repo};
use crate::limits::MAX_EPIC_ISSUE_REPORTS;
use crate::question::Question;
use crate::roadmap::{
    Category, Epic, EpicChange, EpicSlip, GroupingRun, InTheWay, IssueRef, Item, NewEpic, Observed,
    Skipped, SubIssues, in_the_way,
};
use crate::validate::Problem;

/// How many issues and pull requests belong to an epic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCounts {
    /// Issues on GitHub.
    pub issues: u32,
    /// Pull requests on GitHub.
    pub pull_requests: u32,
}

/// The records an epic's view is worked out from: every decision,
/// question and expectation the register holds.
pub struct RoadmapWorld<'a> {
    /// Every decision.
    pub decisions: &'a [Decision],
    /// Every question.
    pub questions: &'a [Question],
    /// Every expectation.
    pub expectations: &'a [Expectation],
    tree: Tree<'a>,
}

impl<'a> RoadmapWorld<'a> {
    /// The world of these records.
    pub fn new(
        decisions: &'a [Decision],
        questions: &'a [Question],
        expectations: &'a [Expectation],
    ) -> Self {
        Self {
            decisions,
            questions,
            expectations,
            tree: Tree::new(expectations),
        }
    }

    /// Every expectation, as a tree of sub-expectations.
    pub fn tree(&self) -> &Tree<'a> {
        &self.tree
    }
}

/// An epic with what is worked out about it: what is in its way, how
/// much belongs to it, and, in an answer about this one epic, why it
/// slipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicView {
    /// The record.
    pub epic: Epic,
    /// The open decisions, questions and expectations in its way.
    pub in_the_way: InTheWay,
    /// How many of the expectations in its way are late or at risk today.
    pub late_expectations: u32,
    /// How many issues and pull requests belong to it.
    pub counts: ItemCounts,
    /// Why it slipped ([`EpicSlip`]). Only in an answer about this one
    /// epic (reading, making or changing it); a list of epics leaves it
    /// out, and so does a register older than it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slip: Option<EpicSlip>,
}

impl EpicView {
    /// The view of `epic` within `world` at `now`.
    pub fn of(epic: &Epic, world: &RoadmapWorld<'_>, now: DateTime<Utc>) -> Self {
        let today = now.date_naive();
        let way = in_the_way(epic, world.decisions, world.questions, world.expectations);
        let late = way
            .expectations
            .iter()
            .filter(|id| {
                matches!(
                    world.tree.standing(id, today),
                    Some(Standing::Late | Standing::AtRisk)
                )
            })
            .count();
        let count = |wanted: fn(&Item) -> bool| {
            let found = epic.items.iter().filter(|join| wanted(&join.item)).count();
            u32::try_from(found).unwrap_or(u32::MAX)
        };
        Self {
            in_the_way: way,
            late_expectations: u32::try_from(late).unwrap_or(u32::MAX),
            counts: ItemCounts {
                issues: count(|item| matches!(item, Item::Issue { .. })),
                pull_requests: count(|item| matches!(item, Item::PullRequest { .. })),
            },
            epic: epic.clone(),
            slip: None,
        }
    }

    /// The view of `epic` as an answer about that one epic gives it: with
    /// why it slipped.
    pub fn one(epic: &Epic, world: &RoadmapWorld<'_>, now: DateTime<Utc>) -> Self {
        let mut view = Self::of(epic, world, now);
        view.slip = Some(EpicSlip::of(
            epic,
            world.decisions,
            world.questions,
            world.expectations,
            &world.tree,
            now,
        ));
        view
    }
}

/// One category of the roadmap with its epics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryView {
    /// The category.
    pub category: Category,
    /// Its epics that the query asked for: open ones first, then by title.
    pub epics: Vec<EpicView>,
}

/// The whole roadmap: every category with its epics, then the epics that
/// are in none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadmapView {
    /// Every category, in the order of their titles. One with no epic the
    /// query asked for is listed all the same.
    pub categories: Vec<CategoryView>,
    /// The epics in no category: open ones first, then by title.
    pub uncategorized: Vec<EpicView>,
    /// The latest run of the automatic grouping: where it stands, who ran
    /// it, what it did, and when the next one may start. `None` when the
    /// roadmap was never grouped automatically.
    #[serde(default)]
    pub last_grouping: Option<LastGrouping>,
}

/// Lower case, for an order that does not depend on how a title is
/// capitalised.
fn folded(text: &str) -> String {
    text.to_lowercase()
}

impl RoadmapView {
    /// The roadmap of these categories and epics, holding the epics
    /// `show` lets through. An epic that names a category the register no
    /// longer has is listed among those in none.
    pub fn of(
        categories: &[Category],
        epics: &[Epic],
        show: EpicFilter,
        world: &RoadmapWorld<'_>,
        now: DateTime<Utc>,
    ) -> Self {
        let mut ordered: Vec<&Category> = categories.iter().collect();
        ordered.sort_by(|a, b| {
            folded(&a.title)
                .cmp(&folded(&b.title))
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut shown: Vec<&Epic> = epics.iter().filter(|epic| show.allows(epic)).collect();
        shown.sort_by(|a, b| {
            b.is_open()
                .cmp(&a.is_open())
                .then_with(|| folded(&a.title).cmp(&folded(&b.title)))
                .then_with(|| a.id.number().cmp(&b.id.number()))
        });
        let in_a_category = |epic: &Epic| {
            epic.category
                .as_ref()
                .is_some_and(|name| categories.iter().any(|category| &category.name == name))
        };
        Self {
            categories: ordered
                .into_iter()
                .map(|category| CategoryView {
                    category: category.clone(),
                    epics: shown
                        .iter()
                        .filter(|epic| epic.category.as_ref() == Some(&category.name))
                        .map(|epic| EpicView::of(epic, world, now))
                        .collect(),
                })
                .collect(),
            uncategorized: shown
                .iter()
                .filter(|epic| !in_a_category(epic))
                .map(|epic| EpicView::of(epic, world, now))
                .collect(),
            last_grouping: None,
        }
    }

    /// The same roadmap with the latest run of the automatic grouping, as
    /// it stands at `now`.
    pub fn with_grouping(mut self, latest: Option<&GroupingRun>, now: DateTime<Utc>) -> Self {
        self.last_grouping = latest.map(|run| LastGrouping::of(run, now));
        self
    }
}

/// Which epics to show. Sent as a query string. Answers with a
/// [`RoadmapView`]. Everyone signed in can read the roadmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadRoadmapQuery {
    /// Open ones when not given.
    pub show: Option<EpicFilter>,
}

/// Which epics a roadmap holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EpicFilter {
    /// Those still open.
    #[default]
    Open,
    /// Those that are over: done or dropped.
    Closed,
    /// All of them.
    All,
}

impl EpicFilter {
    /// True when `epic` passes the filter.
    pub fn allows(self, epic: &Epic) -> bool {
        match self {
            EpicFilter::Open => epic.is_open(),
            EpicFilter::Closed => !epic.is_open(),
            EpicFilter::All => true,
        }
    }
}

/// Makes an epic by hand. The caller is who made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateEpicRequest {
    /// Made up once per epic and sent again with every retry, so an epic
    /// sent twice is made once.
    pub key: IdempotencyKey,
    /// The epic.
    pub epic: NewEpic,
}

/// The answer to making an epic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateEpicResponse {
    /// The epic, or the one this key made before.
    pub epic: EpicView,
    /// True when this key had already made it.
    pub already_existed: bool,
}

/// One epic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicResponse {
    /// The epic as it is now.
    pub epic: EpicView,
}

/// Sets fields of an epic to new values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEpicRequest {
    /// The version of the epic the changes were made against.
    pub version: u64,
    /// The fields to set, each once.
    pub changes: Vec<EpicChange>,
}

/// The answer to changing an epic's fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEpicResponse {
    /// The epic as it is now.
    pub epic: EpicView,
    /// The changes that were not made, because a person had set that
    /// field by hand and the change was not a person's. Empty for a
    /// person's own changes.
    #[serde(default)]
    pub skipped: Vec<Skipped>,
}

/// Joins an item to an epic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinEpicRequest {
    /// The version of the epic the join was made against.
    pub version: u64,
    /// What to join.
    pub item: Item,
    /// For an issue or a pull request that is in another epic: true takes
    /// it out of that one in the same step. Without it such a join is
    /// refused, and the refusal names the other epic.
    #[serde(default, rename = "move")]
    pub move_here: bool,
}

/// The answer to joining an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinEpicResponse {
    /// The epic as it is now.
    pub epic: EpicView,
    /// Set when the item was not joined, because a person had taken it
    /// out and the join was not a person's. `None` for a person's own
    /// join.
    pub skipped: Option<Skipped>,
    /// The epic the item was taken out of in the same step, when it was
    /// moved.
    pub moved_from: Option<EpicId>,
}

/// Takes an item out of an epic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaveEpicRequest {
    /// The version of the epic this was made against.
    pub version: u64,
    /// What to take out.
    pub item: Item,
}

/// Creates a category, or replaces the title and summary of the one with
/// this name. The name is in the path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutCategoryRequest {
    /// Its name as people write it, such as "PQAI".
    pub title: String,
    /// What it is for. May be left out.
    #[serde(default)]
    pub summary: Option<String>,
}

/// One category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryResponse {
    /// The category as it is now.
    pub category: Category,
}

/// What an app saw of the epic issues on GitHub. The register reads
/// nothing from GitHub itself: an app that does reports here, and the
/// register makes one epic for each issue it has none for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportEpicIssuesRequest {
    /// One entry per epic issue seen.
    pub issues: Vec<EpicIssueReport>,
}

impl ReportEpicIssuesRequest {
    /// Everything wrong with the report, not only the first thing: at
    /// most [`MAX_EPIC_ISSUE_REPORTS`] issues, each once, each with a
    /// number above zero, a title and an address on github.com.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.issues.len() > MAX_EPIC_ISSUE_REPORTS {
            problems.push(Problem::new(
                "issues",
                format!(
                    "There are {} issues in this report; the most is {MAX_EPIC_ISSUE_REPORTS}.",
                    self.issues.len()
                ),
            ));
        }
        for (index, issue) in self.issues.iter().enumerate() {
            let field = format!("issues[{index}]");
            if issue.number == 0 {
                problems.push(Problem::new(
                    format!("{field}.number"),
                    "The number must be above zero.",
                ));
            }
            problems.extend(issue.observed().problems(&field));
            let anchor = issue.anchor();
            if self.issues[..index]
                .iter()
                .any(|earlier| earlier.anchor() == anchor)
            {
                problems.push(Problem::new(
                    &field,
                    format!("Issue {anchor} is listed twice."),
                ));
            }
        }
        problems
    }
}

/// What an app saw of one epic issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicIssueReport {
    /// The repository.
    pub repo: Repo,
    /// The issue's number.
    pub number: u64,
    /// Its title.
    pub title: String,
    /// True while it is open.
    pub open: bool,
    /// The title of its milestone, when it is in one.
    pub milestone: Option<String>,
    /// Its sub-issues, when GitHub gave a count.
    pub sub_issues: Option<SubIssues>,
    /// Its address on GitHub.
    pub url: String,
    /// When the app saw it.
    pub observed_at: DateTime<Utc>,
}

impl EpicIssueReport {
    /// The issue the report is of.
    pub fn anchor(&self) -> IssueRef {
        IssueRef {
            repo: self.repo.clone(),
            number: self.number,
        }
    }

    /// The sight to note on the epic anchored to this issue (see
    /// [`Epic::see`]).
    pub fn observed(&self) -> Observed {
        Observed {
            title: self.title.trim().to_owned(),
            open: self.open,
            milestone: self
                .milestone
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned),
            sub_issues: self.sub_issues,
            url: self.url.trim().to_owned(),
            observed_at: self.observed_at,
        }
    }
}

/// The answer to a report of epic issues.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportEpicIssuesResponse {
    /// The epics made for issues the register had none for.
    pub created: Vec<EpicId>,
    /// The epics on which something new was noted.
    pub changed: Vec<EpicId>,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::expectation::testing::day;
    use crate::expectation::{Move as ExpectationMove, MoveContext};
    use crate::ids::{DecisionId, ExpectationId, QuestionId};
    use crate::roadmap::testing::{
        category, epic, imported, issue, new_epic, noon, person, pull_request, seen,
    };
    use crate::roadmap::way::testing::{asked, expected, waiting};
    use crate::roadmap::{EpicChange, Source, StateKind};
    use crate::testing::{login, repo};

    fn made(number: u64, title: &str, category_name: Option<&str>) -> Epic {
        let mut new = new_epic(title);
        new.category = category_name.map(category);
        Epic::from_new(
            new,
            EpicId::numbered(number),
            person("sam"),
            noon(2026, 12, 17),
        )
        .unwrap()
    }

    fn done(mut epic: Epic) -> Epic {
        let version = epic.version;
        epic.apply(
            vec![EpicChange::State(StateKind::Done)],
            &person("sam"),
            version,
            noon(2026, 12, 18),
        )
        .unwrap();
        epic
    }

    fn put(name: &str, title: &str) -> Category {
        Category::put(
            None,
            category(name),
            title,
            None,
            &person("sam"),
            noon(2026, 12, 17),
        )
        .unwrap()
    }

    fn titles(views: &[EpicView]) -> Vec<&str> {
        views.iter().map(|view| view.epic.title.as_str()).collect()
    }

    #[test]
    fn should_say_what_is_in_an_epics_way_and_how_much_belongs_to_it() {
        let mut epic = imported(1, 7005);
        for item in [issue(7100), issue(7101), pull_request(6101)] {
            let version = epic.version;
            epic.join(item, &Source::Machine, version, noon(2026, 12, 17))
                .unwrap();
        }
        let decisions = [waiting(1, Some(7005)), waiting(2, None)];
        let questions = [asked(1, Some(7005))];
        // One agreed and past its date, one agreed for later, one not
        // about this epic.
        let mut late = expected(1, Some(7005), day(2026, 12, 20));
        let mut on_track = expected(2, Some(7005), day(2027, 3, 1));
        for expectation in [&mut late, &mut on_track] {
            expectation
                .apply(
                    ExpectationMove::Agree,
                    &login("bruno"),
                    1,
                    &MoveContext::default(),
                    noon(2026, 12, 18),
                )
                .unwrap();
        }
        let expectations = [late, on_track, expected(3, None, day(2026, 12, 20))];
        let world = RoadmapWorld::new(&decisions, &questions, &expectations);
        let view = EpicView::of(&epic, &world, noon(2026, 12, 22));
        assert_eq!(view.in_the_way.decisions, vec![DecisionId::service(1)]);
        assert_eq!(view.in_the_way.questions, vec![QuestionId::numbered(1)]);
        assert_eq!(
            view.in_the_way.expectations,
            vec![ExpectationId::numbered(1), ExpectationId::numbered(2)]
        );
        assert_eq!(view.late_expectations, 1);
        assert_eq!(
            view.counts,
            ItemCounts {
                issues: 2,
                pull_requests: 1
            }
        );
        // Before the date nothing is late.
        assert_eq!(
            EpicView::of(&epic, &world, noon(2026, 12, 19)).late_expectations,
            0
        );

        // A list leaves out why it slipped; the answer about one epic has it.
        assert_eq!(view.slip, None);
        let one = EpicView::one(&epic, &world, noon(2026, 12, 22));
        assert_eq!(
            one.slip.as_ref().map(|slip| slip.level),
            Some(crate::roadmap::SlipLevel::Late)
        );
        assert_eq!(one.in_the_way, view.in_the_way);

        let json = serde_json::to_value(&view).unwrap();
        assert!(json.get("slip").is_none());
        assert_eq!(serde_json::to_value(&one).unwrap()["slip"]["level"], "late");
        assert_eq!(json["epic"]["id"], "R-1");
        assert_eq!(json["inTheWay"]["decisions"], serde_json::json!(["D-1"]));
        assert_eq!(json["lateExpectations"], 1);
        assert_eq!(json["counts"]["pullRequests"], 1);
    }

    #[test]
    fn should_list_categories_by_title_and_open_epics_first_then_by_title() {
        let categories = [
            put("wallet", "wallet"),
            put("pqai", "PQAI"),
            put("core", "Core"),
        ];
        let epics = [
            made(1, "segwit", Some("pqai")),
            done(made(2, "Addresses", Some("pqai"))),
            made(3, "Voting keys", Some("pqai")),
            made(4, "Backups", Some("wallet")),
            made(5, "Zebra", None),
            made(6, "apple", None),
            // Same title twice: the older one first.
            made(8, "apple", None),
            // A category the register no longer has.
            made(7, "Orphan", Some("gone")),
        ];
        let world = RoadmapWorld::new(&[], &[], &[]);
        let all = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::All,
            &world,
            noon(2026, 12, 19),
        );
        let names: Vec<&str> = all
            .categories
            .iter()
            .map(|view| view.category.name.as_str())
            .collect();
        assert_eq!(names, ["core", "pqai", "wallet"]);
        assert!(all.categories[0].epics.is_empty());
        assert_eq!(
            titles(&all.categories[1].epics),
            ["segwit", "Voting keys", "Addresses"]
        );
        assert_eq!(titles(&all.categories[2].epics), ["Backups"]);
        assert_eq!(
            titles(&all.uncategorized),
            ["apple", "apple", "Orphan", "Zebra"]
        );
        assert_eq!(all.uncategorized[0].epic.id.as_str(), "R-6");

        let open = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::Open,
            &world,
            noon(2026, 12, 19),
        );
        assert_eq!(titles(&open.categories[1].epics), ["segwit", "Voting keys"]);
        let closed = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::Closed,
            &world,
            noon(2026, 12, 19),
        );
        assert_eq!(titles(&closed.categories[1].epics), ["Addresses"]);
        assert!(closed.uncategorized.is_empty());
        // Every category is listed, with or without epics.
        assert_eq!(closed.categories.len(), 3);
    }

    #[test]
    fn should_filter_epics_by_whether_they_are_open() {
        let open = epic(1, "sam");
        let closed = done(epic(2, "sam"));
        assert!(EpicFilter::default().allows(&open));
        assert!(!EpicFilter::Open.allows(&closed));
        assert!(EpicFilter::Closed.allows(&closed) && !EpicFilter::Closed.allows(&open));
        assert!(EpicFilter::All.allows(&open) && EpicFilter::All.allows(&closed));
        assert_eq!(
            serde_json::to_string(&ReadRoadmapQuery {
                show: Some(EpicFilter::Closed)
            })
            .unwrap(),
            r#"{"show":"closed"}"#
        );
    }

    #[test]
    fn should_read_a_join_with_its_move_flag() {
        let request: JoinEpicRequest = serde_json::from_str(
            r#"{"version":3,"item":{"kind":"pullRequest","repo":"dashpay/platform","number":6101},"move":true}"#,
        )
        .unwrap();
        assert_eq!(request.version, 3);
        assert_eq!(request.item, pull_request(6101));
        assert!(request.move_here);
        // Left out, it is false.
        let plain: JoinEpicRequest =
            serde_json::from_str(r#"{"version":1,"item":{"kind":"decision","decision":"D-5"}}"#)
                .unwrap();
        assert!(!plain.move_here);
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            serde_json::json!({
                "version": 1,
                "item": {"kind": "decision", "decision": "D-5"},
                "move": false
            })
        );
    }

    fn report(number: u64) -> EpicIssueReport {
        let sight = seen(number, "Epic: post-quantum identity keys", true);
        EpicIssueReport {
            repo: repo("dashpay/platform"),
            number,
            title: sight.title,
            open: sight.open,
            milestone: sight.milestone,
            sub_issues: sight.sub_issues,
            url: sight.url,
            observed_at: sight.observed_at,
        }
    }

    #[test]
    fn should_turn_a_report_into_a_sight_of_its_issue() {
        let mut one = report(7005);
        one.title = "  Epic: post-quantum identity keys ".to_owned();
        one.milestone = Some(" ".to_owned());
        assert_eq!(one.anchor().to_string(), "dashpay/platform#7005");
        let sight = one.observed();
        assert_eq!(sight.title, "Epic: post-quantum identity keys");
        assert_eq!(sight.milestone, None);
        assert_eq!(sight.observed_at, noon(2026, 12, 17));
        let json = serde_json::to_value(&one).unwrap();
        assert_eq!(
            json["subIssues"],
            serde_json::json!({"total": 8, "done": 3})
        );
        assert_eq!(json["observedAt"], "2026-12-17T12:00:00Z");
    }

    #[test]
    fn should_name_every_problem_of_a_report() {
        let mut bad = report(0);
        bad.title = " ".to_owned();
        bad.url = "http://github.com/dashpay/platform/issues/1".to_owned();
        let mut twice = report(7005);
        twice.repo = repo("DashPay/Platform");
        let request = ReportEpicIssuesRequest {
            issues: vec![report(7005), bad, twice],
        };
        let fields: Vec<String> = request
            .problems()
            .into_iter()
            .map(|problem| problem.field)
            .collect();
        assert_eq!(
            fields,
            [
                "issues[1].number",
                "issues[1].title",
                "issues[1].url",
                "issues[2]"
            ]
        );
        assert_eq!(
            request.problems()[3].message,
            "Issue DashPay/Platform#7005 is listed twice."
        );
        let many = ReportEpicIssuesRequest {
            issues: (1..=501).map(report).collect(),
        };
        assert_eq!(
            many.problems()[0].message,
            "There are 501 issues in this report; the most is 500."
        );
        assert!(
            ReportEpicIssuesRequest {
                issues: vec![report(7005), report(7006)]
            }
            .problems()
            .is_empty()
        );
    }
}
