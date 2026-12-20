//! Calls about the roadmap: its epics and the categories they are in.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::LastGrouping;
use crate::decision::Decision;
use crate::expectation::{Expectation, Standing, Tree};
use crate::ids::{EpicId, IdempotencyKey, Login, Repo};
use crate::limits::{MAX_EPIC_ISSUE_REPORTS, MAX_EPIC_ITEM_REPORTS, MAX_OBSERVED_TEXT_CHARS};
use crate::question::Question;
use crate::roadmap::detail::{DetailPart, Records};
use crate::roadmap::grouping::clean_text;
use crate::roadmap::progress::{RollupPart, StateIndex};
use crate::roadmap::{
    Area, Category, Epic, EpicChange, EpicItemState, EpicProgress, EpicSlip, GithubState,
    GroupingRun, InTheWay, IssueRef, Item, NewEpic, Observed, PartDetail, Rollup, Sighting,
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
    states: StateIndex<'a>,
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
            states: StateIndex::new(decisions, questions, expectations),
        }
    }

    /// Every expectation, as a tree of sub-expectations.
    pub fn tree(&self) -> &Tree<'a> {
        &self.tree
    }
}

/// An epic with what is worked out about it: what is in its way, how
/// much belongs to it, the areas it is in, how far it has got, and, in an
/// answer about this one epic, where each of its items stands and why it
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
    /// The areas a screen shows for it ([`Epic::effective_areas`]): the
    /// ones set, or the one guessed from its project.
    #[serde(default)]
    pub areas: Vec<Area>,
    /// True when `areas` was guessed from its project, because none were
    /// set.
    #[serde(default)]
    pub areas_guessed: bool,
    /// Its items by state: done, open, dropped and not seen yet, all kinds
    /// together and by kind.
    #[serde(default)]
    pub progress: EpicProgress,
    /// Where each of its items stands, in the order they were joined. Only
    /// in an answer about this one epic, as `slip` is; a list of epics
    /// leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_states: Option<Vec<EpicItemState>>,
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
        let (areas, areas_guessed) = epic.effective_areas();
        Self {
            in_the_way: way,
            late_expectations: u32::try_from(late).unwrap_or(u32::MAX),
            counts: ItemCounts {
                issues: count(|item| matches!(item, Item::Issue { .. })),
                pull_requests: count(|item| matches!(item, Item::PullRequest { .. })),
            },
            areas,
            areas_guessed,
            progress: EpicProgress::of(&world.states.states_of(epic)),
            item_states: None,
            epic: epic.clone(),
            slip: None,
        }
    }

    /// The view of `epic` as an answer about that one epic gives it: with
    /// where each of its items stands and why it slipped.
    pub fn one(epic: &Epic, world: &RoadmapWorld<'_>, now: DateTime<Utc>) -> Self {
        let mut view = Self::of(epic, world, now);
        view.item_states = Some(world.states.states_of(epic));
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
    /// What every epic of the category adds up to, whatever `epics` holds
    /// (only those in the area the query asked for, when it named one).
    #[serde(default)]
    pub rollup: Rollup,
    /// What every epic of the category has done and has left, item by
    /// item, whatever `epics` holds, and whether the viewer decides
    /// something in its way. Only in a read that asks for it
    /// ([`ReadRoadmapQuery::detail`]); left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<PartDetail>,
}

/// The whole roadmap: every category with its epics, then the epics that
/// are in none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadmapView {
    /// Every category, in the order of their titles. One with no epic the
    /// query asked for is listed all the same, unless the query named an
    /// area: then only the categories with an epic in that area are.
    pub categories: Vec<CategoryView>,
    /// The epics in no category: open ones first, then by title.
    pub uncategorized: Vec<EpicView>,
    /// What every epic in no category adds up to, whatever `uncategorized`
    /// holds (only those in the area the query asked for, when it named
    /// one).
    #[serde(default)]
    pub uncategorized_rollup: Rollup,
    /// What every epic in no category has done and has left, as
    /// [`CategoryView::detail`]. Only in a read that asks for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncategorized_detail: Option<PartDetail>,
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
    /// `show` lets through, and only those in `area` when one is given.
    /// An epic that names a category the register no longer has is listed
    /// among those in none. Each part's rollup counts every epic of it in
    /// `area`, whatever `show` lets through.
    pub fn of(
        categories: &[Category],
        epics: &[Epic],
        show: EpicFilter,
        area: Option<Area>,
        world: &RoadmapWorld<'_>,
        now: DateTime<Utc>,
    ) -> Self {
        Self::laid_out(categories, epics, show, area, None, world, now)
    }

    /// The roadmap a read with `query` answers `viewer` with: [`Self::of`]
    /// with the query's filters, and each part's detail when the query
    /// asks for it ([`ReadRoadmapQuery::detail`]).
    pub fn read(
        categories: &[Category],
        epics: &[Epic],
        query: &ReadRoadmapQuery,
        viewer: &Login,
        world: &RoadmapWorld<'_>,
        now: DateTime<Utc>,
    ) -> Self {
        let detail_for = query.detail.unwrap_or(false).then_some(viewer);
        Self::laid_out(
            categories,
            epics,
            query.show.unwrap_or_default(),
            query.area,
            detail_for,
            world,
            now,
        )
    }

    fn laid_out(
        categories: &[Category],
        epics: &[Epic],
        show: EpicFilter,
        area: Option<Area>,
        detail_for: Option<&Login>,
        world: &RoadmapWorld<'_>,
        now: DateTime<Utc>,
    ) -> Self {
        let mut ordered: Vec<&Category> = categories.iter().collect();
        ordered.sort_by(|a, b| {
            folded(&a.title)
                .cmp(&folded(&b.title))
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut counted: Vec<EpicView> = epics
            .iter()
            .filter(|epic| area.is_none_or(|area| epic.is_in(area)))
            .map(|epic| EpicView::of(epic, world, now))
            .collect();
        counted.sort_by(|a, b| {
            let (a, b) = (&a.epic, &b.epic);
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
        // Only built when a part's detail is asked for.
        let records =
            detail_for.map(|_| Records::new(world.decisions, world.questions, world.expectations));
        let part = |wanted: &dyn Fn(&Epic) -> bool| {
            let views: Vec<&EpicView> = counted.iter().filter(|view| wanted(&view.epic)).collect();
            let parts: Vec<RollupPart<'_>> = views
                .iter()
                .map(|view| (&view.epic, &view.in_the_way, &view.progress))
                .collect();
            let rollup = Rollup::of(&parts, world.decisions, world.questions, world.expectations);
            let detail = detail_for.zip(records.as_ref()).map(|(viewer, records)| {
                let states: Vec<Vec<EpicItemState>> = views
                    .iter()
                    .map(|view| world.states.states_of(&view.epic))
                    .collect();
                let parts: Vec<DetailPart<'_>> = views
                    .iter()
                    .zip(states.iter())
                    .map(|(view, states)| (&view.epic, states.as_slice()))
                    .collect();
                PartDetail::of(&parts, &rollup.in_the_way, records, viewer)
            });
            let shown: Vec<EpicView> = views
                .into_iter()
                .filter(|view| show.allows(&view.epic))
                .cloned()
                .collect();
            (shown, rollup, detail)
        };
        let categories = ordered
            .into_iter()
            .filter_map(|category| {
                let (epics, rollup, detail) =
                    part(&|epic: &Epic| epic.category.as_ref() == Some(&category.name));
                // With an area, a category with no epic in it is left out.
                (area.is_none() || rollup.epics.total() > 0).then(|| CategoryView {
                    category: category.clone(),
                    epics,
                    rollup,
                    detail,
                })
            })
            .collect();
        let (uncategorized, uncategorized_rollup, uncategorized_detail) =
            part(&|epic: &Epic| !in_a_category(epic));
        Self {
            categories,
            uncategorized,
            uncategorized_rollup,
            uncategorized_detail,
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
    /// Only the epics in this area, set or guessed
    /// ([`Epic::effective_areas`]), when given. Every area when not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<Area>,
    /// With each part's detail ([`CategoryView::detail`],
    /// [`RoadmapView::uncategorized_detail`]) when true: what it has done
    /// and has left, item by item. The Goals screen asks for it; the
    /// roadmap's own list does not, which keeps that answer small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<bool>,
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

/// What an app saw on GitHub of the issues and pull requests that belong
/// to epics. The register reads nothing from GitHub itself: an app that
/// does reports here, and the register notes each on the epic it belongs
/// to. It never changes an epic's state, and it never raises a version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportEpicItemsRequest {
    /// One entry per issue or pull request seen, at most
    /// [`MAX_EPIC_ITEM_REPORTS`].
    pub items: Vec<EpicItemReport>,
}

impl ReportEpicItemsRequest {
    /// Everything wrong with the report, not only the first thing: at
    /// most [`MAX_EPIC_ITEM_REPORTS`] entries, each once, each an issue or
    /// a pull request with a number above zero, a title and a state that
    /// kind can be in.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.items.len() > MAX_EPIC_ITEM_REPORTS {
            problems.push(Problem::new(
                "items",
                format!(
                    "There are {} items in this report; the most is {MAX_EPIC_ITEM_REPORTS}.",
                    self.items.len()
                ),
            ));
        }
        for (index, report) in self.items.iter().enumerate() {
            let field = format!("items[{index}]");
            match &report.item {
                Item::Issue { number, .. } | Item::PullRequest { number, .. } => {
                    if *number == 0 {
                        problems.push(Problem::new(
                            format!("{field}.item.number"),
                            "The number must be above zero.",
                        ));
                    }
                    problems.extend(report.sighting().problems(&field, &report.item));
                }
                Item::Decision { .. } | Item::Question { .. } | Item::Expectation { .. } => {
                    problems.push(Problem::new(
                        format!("{field}.item"),
                        "Only an issue or a pull request is seen on GitHub.",
                    ));
                }
            }
            if self.items[..index]
                .iter()
                .any(|earlier| earlier.item == report.item)
            {
                problems.push(Problem::new(
                    &field,
                    format!("The {} is listed twice.", report.item.describe()),
                ));
            }
        }
        problems
    }
}

/// What an app saw of one issue or pull request on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicItemReport {
    /// The issue or the pull request.
    pub item: Item,
    /// Its title.
    pub title: String,
    /// Where it stands on GitHub.
    pub state: GithubState,
    /// When it was merged or closed, while it is and GitHub said.
    pub closed_at: Option<DateTime<Utc>>,
    /// When the app saw it.
    pub observed_at: DateTime<Utc>,
}

impl EpicItemReport {
    /// The sight to note on the epic the item belongs to (see
    /// [`Epic::see_item`]). The title is anyone's on GitHub and is shown
    /// on screens, by `decide` and to agents, so it is cleaned as the
    /// grouping's input is ([`clean_text`]): one line, with no control
    /// character, backtick or hidden character, cut to
    /// [`MAX_OBSERVED_TEXT_CHARS`].
    pub fn sighting(&self) -> Sighting {
        Sighting {
            title: clean_text(&self.title, MAX_OBSERVED_TEXT_CHARS),
            state: self.state,
            closed_at: self.closed_at,
            observed_at: self.observed_at,
        }
    }
}

/// The answer to a report of epics' issues and pull requests.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportEpicItemsResponse {
    /// The epics on which something new was noted, each once.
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
            None,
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
            None,
            &world,
            noon(2026, 12, 19),
        );
        assert_eq!(titles(&open.categories[1].epics), ["segwit", "Voting keys"]);
        let closed = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::Closed,
            None,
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
                show: Some(EpicFilter::Closed),
                area: None,
                detail: None,
            })
            .unwrap(),
            r#"{"show":"closed"}"#
        );
        assert_eq!(
            serde_json::to_string(&ReadRoadmapQuery {
                show: None,
                area: Some(Area::Mobile),
                detail: None,
            })
            .unwrap(),
            r#"{"show":null,"area":"mobile"}"#
        );
        let read: ReadRoadmapQuery = serde_json::from_str(r#"{"show":"all"}"#).unwrap();
        assert_eq!(read.area, None);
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

    fn in_area(mut epic: Epic, project: Option<&str>, areas: Vec<Area>) -> Epic {
        let version = epic.version;
        epic.apply(
            vec![
                EpicChange::Project(project.map(repo)),
                EpicChange::Areas(areas),
            ],
            &person("sam"),
            version,
            noon(2026, 12, 18),
        )
        .unwrap();
        epic
    }

    #[test]
    fn should_show_each_epics_areas_set_or_guessed_and_how_far_it_got() {
        let world = RoadmapWorld::new(&[], &[], &[]);
        let guessed = in_area(
            made(1, "Wallet sync", None),
            Some("dashpay/dashj"),
            Vec::new(),
        );
        let view = EpicView::of(&guessed, &world, noon(2026, 12, 19));
        assert_eq!(view.areas, vec![Area::Mobile]);
        assert!(view.areas_guessed);
        let set = in_area(
            made(2, "Light clients", None),
            Some("dashpay/dashj"),
            vec![Area::Core, Area::Platform],
        );
        let view = EpicView::of(&set, &world, noon(2026, 12, 19));
        assert_eq!(view.areas, vec![Area::Platform, Area::Core]);
        assert!(!view.areas_guessed);

        let mut epic = imported(3, 7005);
        for item in [issue(7100), pull_request(6101)] {
            let version = epic.version;
            epic.join(item, &Source::Machine, version, noon(2026, 12, 17))
                .unwrap();
        }
        epic.see_item(
            &pull_request(6101),
            crate::roadmap::testing::sighting("Signer", GithubState::Merged, 19),
        );
        let view = EpicView::of(&epic, &world, noon(2026, 12, 20));
        assert_eq!(view.progress.all.done, 1);
        assert_eq!(view.progress.all.unseen, 1);
        assert_eq!(view.progress.pull_requests.done, 1);
        // A list leaves out each item's state; the answer about one has it.
        assert_eq!(view.item_states, None);
        let json = serde_json::to_value(&view).unwrap();
        assert!(json.get("itemStates").is_none());
        assert_eq!(json["areas"], serde_json::json!(["platform"]));
        assert_eq!(json["areasGuessed"], true);
        assert_eq!(json["progress"]["all"]["done"], 1);
        let one = EpicView::one(&epic, &world, noon(2026, 12, 20));
        let states = one.item_states.unwrap();
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].state, crate::roadmap::ItemState::Unseen);
        assert_eq!(states[1].state, crate::roadmap::ItemState::Done);
        assert_eq!(states[1].at, Some(noon(2026, 12, 19)));
        // An answer from a register older than these fields still reads.
        let mut old =
            serde_json::to_value(EpicView::of(&epic, &world, noon(2026, 12, 20))).unwrap();
        for field in ["areas", "areasGuessed", "progress"] {
            old.as_object_mut().unwrap().remove(field);
        }
        let read: EpicView = serde_json::from_value(old).unwrap();
        assert_eq!(read.progress, EpicProgress::default());
    }

    #[test]
    fn should_add_up_each_category_whatever_is_shown_and_filter_by_area() {
        let categories = [
            put("pqai", "PQAI"),
            put("wallet", "Wallet"),
            put("core", "Core"),
        ];
        let decisions = [waiting(1, None), waiting(2, None)];
        let mut blocked = made(1, "Segwit", Some("pqai"));
        let version = blocked.version;
        blocked
            .join(
                Item::Decision {
                    decision: DecisionId::service(2),
                },
                &person("sam"),
                version,
                noon(2026, 12, 18),
            )
            .unwrap();
        let epics = [
            blocked,
            done(made(2, "Addresses", Some("pqai"))),
            in_area(
                made(3, "Backups", Some("wallet")),
                Some("dashpay/dash-wallet"),
                Vec::new(),
            ),
            in_area(
                made(4, "Mobile keys", Some("pqai")),
                None,
                vec![Area::Mobile, Area::Platform],
            ),
            made(5, "Loose", None),
        ];
        let world = RoadmapWorld::new(&decisions, &[], &[]);
        let open = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::Open,
            None,
            &world,
            noon(2026, 12, 19),
        );
        let names: Vec<&str> = open
            .categories
            .iter()
            .map(|view| view.category.name.as_str())
            .collect();
        // Every category is listed without an area, with or without epics.
        assert_eq!(names, ["core", "pqai", "wallet"]);
        let pqai = &open.categories[1];
        assert_eq!(titles(&pqai.epics), ["Mobile keys", "Segwit"]);
        // The rollup counts the done epic the list leaves out.
        assert_eq!(pqai.rollup.epics.total(), 3);
        assert_eq!(pqai.rollup.epics.done, 1);
        assert_eq!(pqai.rollup.areas, vec![Area::Mobile, Area::Platform]);
        assert_eq!(pqai.rollup.items.open, 1);
        assert_eq!(pqai.rollup.empty_open_epics, 1);
        assert_eq!(
            pqai.rollup.in_the_way.decisions,
            vec![DecisionId::service(2)]
        );
        assert_eq!(open.categories[0].rollup, Rollup::default());
        assert_eq!(open.uncategorized_rollup.epics.open, 1);
        let json = serde_json::to_value(&open).unwrap();
        assert_eq!(json["categories"][1]["rollup"]["epics"]["done"], 1);
        assert_eq!(json["uncategorizedRollup"]["emptyOpenEpics"], 1);

        // Mobile: only the epics in it, the rollups count only those, and
        // a category with none is left out.
        let mobile = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::All,
            Some(Area::Mobile),
            &world,
            noon(2026, 12, 19),
        );
        let names: Vec<&str> = mobile
            .categories
            .iter()
            .map(|view| view.category.name.as_str())
            .collect();
        assert_eq!(names, ["pqai", "wallet"]);
        assert_eq!(titles(&mobile.categories[0].epics), ["Mobile keys"]);
        assert_eq!(mobile.categories[0].rollup.epics.total(), 1);
        assert!(mobile.categories[0].rollup.in_the_way.is_empty());
        assert_eq!(titles(&mobile.categories[1].epics), ["Backups"]);
        assert!(mobile.uncategorized.is_empty());
        assert_eq!(mobile.uncategorized_rollup, Rollup::default());
        // Platform is guessed for an epic with no project.
        let platform = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::Open,
            Some(Area::Platform),
            &world,
            noon(2026, 12, 19),
        );
        assert_eq!(titles(&platform.uncategorized), ["Loose"]);
        assert_eq!(platform.categories.len(), 1);
    }

    #[test]
    fn a_decision_in_two_epics_of_one_category_counts_once() {
        let categories = [put("pqai", "PQAI")];
        let mut answered = waiting(1, None);
        answered.status = crate::status::Status::Done;
        let decisions = [answered];
        let tie = |mut epic: Epic| {
            let v = epic.version;
            epic.join(
                Item::Decision {
                    decision: DecisionId::service(1),
                },
                &person("sam"),
                v,
                noon(2026, 12, 18),
            )
            .unwrap();
            epic
        };
        let epics = [
            tie(made(1, "Segwit", Some("pqai"))),
            tie(made(2, "Addresses", Some("pqai"))),
        ];
        let world = RoadmapWorld::new(&decisions, &[], &[]);
        let view = RoadmapView::of(
            &categories,
            &epics,
            EpicFilter::All,
            None,
            &world,
            noon(2026, 12, 19),
        );
        assert_eq!(view.categories[0].rollup.items.total(), 1);
        assert_eq!(view.categories[0].rollup.items.done, 1);
        // Each epic still counts it as its own.
        assert_eq!(view.categories[0].epics[0].progress.all.done, 1);
        assert_eq!(view.categories[0].epics[1].progress.all.done, 1);
    }

    fn item_report(item: Item, state: GithubState) -> EpicItemReport {
        EpicItemReport {
            item,
            title: "  Hybrid signer ".to_owned(),
            state,
            closed_at: (state != GithubState::Open).then(|| noon(2026, 12, 19)),
            observed_at: noon(2026, 12, 20),
        }
    }

    #[test]
    fn should_name_every_problem_of_a_report_of_items() {
        let good = ReportEpicItemsRequest {
            items: vec![
                item_report(issue(7100), GithubState::NotPlanned),
                item_report(pull_request(6101), GithubState::Merged),
            ],
        };
        assert!(good.problems().is_empty());
        assert_eq!(good.items[0].sighting().title, "Hybrid signer");
        // Anyone's title on GitHub: one line, no control, hidden or
        // backtick character, cut to what is kept.
        let mut odd = item_report(issue(7102), GithubState::Open);
        odd.title = "\u{1b}[31mHybrid\u{200b} `signer`\n\tfor keys\u{7}".to_owned();
        assert_eq!(odd.sighting().title, "[31mHybrid signer for keys");
        odd.title = "é".repeat(MAX_OBSERVED_TEXT_CHARS + 10);
        assert_eq!(
            odd.sighting().title.chars().count(),
            MAX_OBSERVED_TEXT_CHARS
        );
        assert!(
            ReportEpicItemsRequest { items: vec![odd] }
                .problems()
                .is_empty()
        );
        let mut blank = item_report(issue(7103), GithubState::Open);
        blank.title = "\u{1b}\u{7}\n".to_owned();
        assert_eq!(
            ReportEpicItemsRequest { items: vec![blank] }.problems()[0].field,
            "items[0].title"
        );
        let json = serde_json::to_value(&good.items[1]).unwrap();
        assert_eq!(json["state"], "merged");
        assert_eq!(json["closedAt"], "2026-12-19T12:00:00Z");
        assert_eq!(json["item"]["kind"], "pullRequest");

        let mut untitled = item_report(issue(7101), GithubState::Open);
        untitled.title = " ".to_owned();
        let mut open_but_closed = item_report(pull_request(6102), GithubState::Open);
        open_but_closed.closed_at = Some(noon(2026, 12, 19));
        let bad = ReportEpicItemsRequest {
            items: vec![
                item_report(issue(0), GithubState::Open),
                item_report(issue(7100), GithubState::Merged),
                untitled,
                open_but_closed,
                item_report(
                    Item::Decision {
                        decision: DecisionId::service(5),
                    },
                    GithubState::Open,
                ),
                item_report(issue(7100), GithubState::Completed),
            ],
        };
        let fields: Vec<String> = bad
            .problems()
            .into_iter()
            .map(|problem| problem.field)
            .collect();
        assert_eq!(
            fields,
            [
                "items[0].item.number",
                "items[1].state",
                "items[2].title",
                "items[3].closedAt",
                "items[4].item",
                "items[5]"
            ]
        );
        let many = ReportEpicItemsRequest {
            items: (1..=MAX_EPIC_ITEM_REPORTS as u64 + 1)
                .map(|number| item_report(issue(number), GithubState::Open))
                .collect(),
        };
        assert_eq!(
            many.problems()[0].message,
            format!(
                "There are {} items in this report; the most is {MAX_EPIC_ITEM_REPORTS}.",
                MAX_EPIC_ITEM_REPORTS + 1
            )
        );
    }
}
