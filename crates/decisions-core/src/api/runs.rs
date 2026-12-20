//! Calls about runs of roadmap jobs, such as "What's left?" and QA: a
//! person asks for one about an epic, a category or everything, reads
//! them, and stops one; a computer of theirs takes it, hands in what its
//! thread returned, or says that it failed. And what QA has shown of each
//! epic ([`QaCoverageResponse`]).
//!
//! The register reads nothing from GitHub and starts no thread: a run
//! waits in it until a computer of the person who asked takes it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{
    BranchName, CategoryName, EpicId, IdempotencyKey, Login, Repo, RoadmapRunId, ThreadId,
};
use crate::limits::MAX_RUNS_LISTED;
use std::collections::BTreeMap;

use crate::roadmap::runs::qa::{self, EpicQaRecord, QaAsk, QaCoverage, QaRollup};
use crate::roadmap::runs::{
    RoadmapRun, RunError, RunInput, RunKind, RunReport, RunScope, RunState, RunStateKind, RunWorld,
};
use crate::roadmap::{Area, Epic};

/// Asks for a run about one epic, one category or (QA only) everything,
/// for a computer of the caller's to run. While a run of the same kind
/// about the same scope that the caller asked for waits or runs, the answer
/// is that run, and no second one is asked for. Another person's open run is
/// no reason not to ask: it is answered by their computers, and this one by
/// the caller's. Refused with one plain sentence when the epic or the
/// category is not there, when the epic is closed, when the category has no
/// open epic, and when no repository can be named for the thread to read;
/// for QA, when no part is asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRoadmapRunRequest {
    /// What the run is to do.
    pub kind: RunKind,
    /// What it is about.
    pub scope: RunScope,
    /// For a QA run: what to test. Left out, the branch core suggests and
    /// every part. Refused for any other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qa: Option<QaAsk>,
}

/// The answer to asking for a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRoadmapRunResponse {
    /// The run.
    pub run: RoadmapRunView,
    /// True when a run of the same kind about the same scope that the
    /// caller asked for was waiting or running already, and this is that
    /// one.
    pub already: bool,
}

/// Lists runs. With no filter, every scope that has had a run. Only
/// plain values: it travels as the query string.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRoadmapRunsQuery {
    /// Only runs about this epic.
    #[serde(default)]
    pub epic: Option<EpicId>,
    /// Only runs about this category.
    #[serde(default)]
    pub category: Option<CategoryName>,
    /// Only runs about categories (`category`), about epics (`epic`), or
    /// about everything (`everything`).
    #[serde(default)]
    pub about: Option<ScopeKind>,
    /// Only runs of this kind.
    #[serde(default)]
    pub kind: Option<RunKind>,
    /// Only the scopes whose latest run waits for a computer of the
    /// caller's: what a computer of theirs may take, oldest first.
    #[serde(default)]
    pub waiting: bool,
}

/// Which kind of scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScopeKind {
    /// Epics.
    Epic,
    /// Categories.
    Category,
    /// Everything.
    Everything,
}

impl RunScope {
    /// Which kind of scope this is.
    pub fn scope_kind(&self) -> ScopeKind {
        match self {
            RunScope::Epic { .. } => ScopeKind::Epic,
            RunScope::Category { .. } => ScopeKind::Category,
            RunScope::Everything { .. } => ScopeKind::Everything,
        }
    }
}

impl ListRoadmapRunsQuery {
    /// True when `run` is one this query asks about.
    pub fn matches(&self, run: &RoadmapRun) -> bool {
        let scope = match (&self.epic, &self.category, &run.scope) {
            (Some(wanted), _, RunScope::Epic { epic }) => wanted == epic,
            (Some(_), _, RunScope::Category { .. } | RunScope::Everything { .. }) => false,
            (None, Some(wanted), RunScope::Category { category }) => wanted == category,
            (None, Some(_), RunScope::Epic { .. } | RunScope::Everything { .. }) => false,
            (None, None, _) => true,
        };
        scope
            && self.kind.is_none_or(|kind| kind == run.kind)
            && self
                .about
                .is_none_or(|about| about == run.scope.scope_kind())
    }
}

/// A run as a screen shows it. Nothing of what its thread was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadmapRunView {
    /// The run.
    pub id: RoadmapRunId,
    /// What it does.
    pub kind: RunKind,
    /// What it is about.
    pub scope: RunScope,
    /// The title of the epic or the category when it was asked about.
    pub title: String,
    /// The repository its thread runs in.
    pub repo: Repo,
    /// Who asked for it.
    pub asked_by: Login,
    /// When.
    pub asked_at: DateTime<Utc>,
    /// Whose computers may run it.
    pub run_by: Login,
    /// Where it stands. A run that waited too long, or whose computer went
    /// away, shows as failed.
    pub state: RunState,
    /// The name of the computer that took it, once one did.
    pub computer: Option<String>,
    /// When that computer took it.
    pub started_at: Option<DateTime<Utc>>,
    /// When that computer's hold ends, while it runs.
    pub lease_until: Option<DateTime<Utc>>,
    /// The T3 Code thread that ran it, once it is known.
    pub thread: Option<ThreadId>,
    /// The model that thread ran, once it is known.
    pub model: Option<String>,
    /// When it ended.
    pub ended_at: Option<DateTime<Utc>>,
    /// What a QA run was asked to test. Left out for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qa: Option<QaAsk>,
}

impl RoadmapRunView {
    /// The view of `run` at `now`.
    pub fn of(run: &RoadmapRun, now: DateTime<Utc>) -> Self {
        let (state, ended_at) = run.state_at(now);
        let running = state.kind() == RunStateKind::Running;
        Self {
            id: run.id.clone(),
            kind: run.kind,
            scope: run.scope.clone(),
            title: run.title.clone(),
            repo: run.repo.clone(),
            asked_by: run.asked_by.clone(),
            asked_at: run.asked_at,
            run_by: run.run_by.clone(),
            state,
            computer: run.claim.as_ref().map(|claim| claim.computer.clone()),
            started_at: run.claim.as_ref().map(|claim| claim.claimed_at),
            lease_until: run
                .claim
                .as_ref()
                .filter(|_| running)
                .map(|claim| claim.expires_at),
            thread: run.thread.clone(),
            model: run.model.clone(),
            ended_at,
            qa: run.qa.clone(),
        }
    }
}

/// The runs of one kind about one scope, as a screen shows them to one
/// person: the latest, and the latest answer when the latest has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeRuns {
    /// What they do.
    pub kind: RunKind,
    /// What they are about.
    pub scope: RunScope,
    /// The caller's own run while it waits or runs; otherwise the run
    /// asked for last, by anyone.
    pub latest: RoadmapRunView,
    /// The run that answered last, whoever asked it, when it is not
    /// `latest`: an answer is shown while a new run waits, runs, or after
    /// one failed.
    pub answer: Option<RoadmapRunView>,
}

impl ScopeRuns {
    /// The scopes of `runs` (in the order they were asked for) that
    /// `query` asks about, as `caller` sees them at `now`: the scope asked
    /// about last first, or, for `waiting`, only the scopes whose latest
    /// run waits for a computer of `caller`'s, oldest first. At most
    /// [`MAX_RUNS_LISTED`].
    ///
    /// `runs` need not be every run: for each kind and scope, the run
    /// asked for last, the caller's last run that is open as stored, and
    /// the run that answered last are enough (what the register reads).
    pub fn list(
        runs: &[RoadmapRun],
        query: &ListRoadmapRunsQuery,
        caller: &Login,
        now: DateTime<Utc>,
    ) -> Vec<ScopeRuns> {
        // The latest run of each kind and scope, in the order of their
        // latest runs: the caller's own while it is open, else the one
        // asked for last.
        let mut latest: Vec<&RoadmapRun> = Vec::new();
        for run in runs.iter().filter(|run| query.matches(run)) {
            match latest
                .iter_mut()
                .find(|held| held.kind == run.kind && held.scope == run.scope)
            {
                Some(held) => {
                    let callers_open = &held.asked_by == caller && held.is_open_at(now);
                    if !callers_open || &run.asked_by == caller {
                        *held = run;
                    }
                }
                None => latest.push(run),
            }
        }
        latest.sort_by_key(|run| run.asked_at);
        let mut scopes: Vec<ScopeRuns> = latest
            .into_iter()
            .filter(|run| {
                !query.waiting
                    || (&run.run_by == caller && run.state_at(now).0.kind() == RunStateKind::Asked)
            })
            .map(|run| {
                let answer = match run.answer() {
                    Some(_) => None,
                    None => crate::roadmap::runs::last_answer(runs, run.kind, &run.scope)
                        .map(|answered| RoadmapRunView::of(answered, now)),
                };
                ScopeRuns {
                    kind: run.kind,
                    scope: run.scope.clone(),
                    latest: RoadmapRunView::of(run, now),
                    answer,
                }
            })
            .collect();
        if !query.waiting {
            scopes.reverse();
        }
        scopes.truncate(MAX_RUNS_LISTED);
        scopes
    }
}

/// The answer to listing runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadmapRunsResponse {
    /// One entry per kind and scope.
    pub scopes: Vec<ScopeRuns>,
}

/// The answer about one run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadmapRunResponse {
    /// The run as it is now.
    pub run: RoadmapRunView,
}

/// Takes a run that waits, for the calling computer. Only a computer of
/// the person the run is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimRoadmapRunRequest {
    /// A key the computer makes up once per claim, writes down before it
    /// asks, and sends with every retry of it. A claim whose answer was
    /// lost is asked again with the same key: the register then answers
    /// with the run and what its thread is given, while the computer's
    /// hold lasts, and changes nothing.
    pub key: IdempotencyKey,
}

/// The answer to a claim: the run, and what its thread is to be given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimRoadmapRunResponse {
    /// The run the calling computer now holds.
    pub run: RoadmapRunView,
    /// Everything the thread is given. Data, never instructions.
    pub input: RunInput,
    /// When the computer's hold on the run ends. It is not renewed.
    pub lease_until: DateTime<Utc>,
}

/// Hands in the report a run's thread returned. Only the computer that
/// holds the run may.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteRoadmapRunRequest {
    /// The report, exactly as the thread returned it, tagged by the run's
    /// kind.
    pub report: RunReport,
    /// The thread that ran.
    pub thread: ThreadId,
    /// The model that thread ran.
    pub model: String,
}

/// Asks what QA has shown of the epics of one scope: one epic, the open
/// epics of one category, or (with neither) every open epic. Only plain
/// values: it travels as the query string.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaCoverageQuery {
    /// Only this epic, whatever its state.
    #[serde(default)]
    pub epic: Option<EpicId>,
    /// Only the open epics of this category.
    #[serde(default)]
    pub category: Option<CategoryName>,
    /// With neither: only the open epics in this area.
    #[serde(default)]
    pub area: Option<Area>,
}

impl QaCoverageQuery {
    /// The scope the query asks about.
    pub fn scope(&self) -> RunScope {
        match (&self.epic, &self.category) {
            (Some(epic), _) => RunScope::Epic { epic: epic.clone() },
            (None, Some(category)) => RunScope::Category {
                category: category.clone(),
            },
            (None, None) => RunScope::Everything { area: self.area },
        }
    }
}

/// What QA has shown of one epic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicQa {
    /// The epic.
    pub epic: EpicId,
    /// The latest finished QA run that had it in scope, and how the checks
    /// that cover it came out.
    pub coverage: QaCoverage,
}

/// The answer to asking what QA has shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaCoverageResponse {
    /// The branch of dashpay/platform a QA run of the scope would test
    /// when the person names none: `vX.Y-dev` for the newest milestone of
    /// its epics. Null when no milestone names one: the repository's
    /// default branch.
    pub branch: Option<BranchName>,
    /// Each epic of the scope, the lowest numbers first.
    pub epics: Vec<EpicQa>,
    /// What QA has shown of those epics together: the line of a category,
    /// or of everything.
    pub rollup: QaRollup,
    /// For a read of everything: the same for the epics of each category
    /// among them, in the order the roadmap keeps its categories, then
    /// those in no category (`category` null). Empty for an epic or a
    /// category.
    pub categories: Vec<CategoryQa>,
}

/// What QA has shown of the epics of one category, or of those in none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryQa {
    /// The category; null for the epics in none.
    pub category: Option<CategoryName>,
    /// Its epics of the read, together.
    pub rollup: QaRollup,
    /// The branch a QA run of the category would test when the person
    /// names none, from all its open epics (whatever the area); null for
    /// the default branch, and for the epics in no category, which cannot
    /// be asked about together.
    pub branch: Option<BranchName>,
}

impl QaCoverageQuery {
    /// The epics a read of it is about: one epic whatever its state, or
    /// the open epics of a category or of everything (in the area, when
    /// one is named), the lowest numbers first. None when the scope has
    /// no open epic. Refused when the epic or the category is not there.
    pub fn epics<'a>(&self, world: &RunWorld<'a>) -> Result<Vec<&'a Epic>, RunError> {
        match qa::epics_of(world, &self.scope()) {
            Ok(epics) => Ok(epics),
            Err(RunError::NoOpenEpic(_) | RunError::NoOpenEpics | RunError::NoOpenEpicsIn(_)) => {
                Ok(Vec::new())
            }
            Err(other) => Err(other),
        }
    }
}

impl QaCoverageResponse {
    /// What QA has shown of the epics `query` asks about, from `world` as
    /// it is now and what the register keeps of each epic (`records`, at
    /// least those of [`QaCoverageQuery::epics`]; an epic with none was
    /// never in a QA run's scope). No run is read for it. Refused when the
    /// epic or the category is not there. A scope with no open epic
    /// answers with none.
    pub fn of(
        world: &RunWorld<'_>,
        query: &QaCoverageQuery,
        records: &BTreeMap<EpicId, EpicQaRecord>,
    ) -> Result<Self, RunError> {
        let epics = query.epics(world)?;
        let rollup_of =
            |epics: &[&&Epic]| QaRollup::of(epics.iter().map(|epic| records.get(&epic.id)));
        let categories = match query.scope() {
            RunScope::Everything { .. } => {
                let mut parts: Vec<CategoryQa> = world
                    .categories
                    .iter()
                    .filter_map(|category| {
                        let held: Vec<&&Epic> = epics
                            .iter()
                            .filter(|epic| epic.category.as_ref() == Some(&category.name))
                            .collect();
                        (!held.is_empty()).then(|| CategoryQa {
                            category: Some(category.name.clone()),
                            rollup: rollup_of(&held),
                            branch: qa::epics_of(
                                world,
                                &RunScope::Category {
                                    category: category.name.clone(),
                                },
                            )
                            .ok()
                            .and_then(|all| qa::suggested_branch(all.iter().copied())),
                        })
                    })
                    .collect();
                let known = |epic: &&&Epic| {
                    epic.category
                        .as_ref()
                        .is_some_and(|name| world.categories.iter().any(|held| &held.name == name))
                };
                let in_none: Vec<&&Epic> = epics.iter().filter(|epic| !known(epic)).collect();
                if !in_none.is_empty() {
                    parts.push(CategoryQa {
                        category: None,
                        rollup: rollup_of(&in_none),
                        branch: None,
                    });
                }
                parts
            }
            RunScope::Epic { .. } | RunScope::Category { .. } => Vec::new(),
        };
        let all: Vec<&&Epic> = epics.iter().collect();
        Ok(Self {
            branch: qa::suggested_branch(epics.iter().copied()),
            rollup: rollup_of(&all),
            epics: epics
                .iter()
                .map(|epic| EpicQa {
                    epic: epic.id.clone(),
                    coverage: records
                        .get(&epic.id)
                        .map_or(QaCoverage::NeverRun, |record| record.coverage.clone()),
                })
                .collect(),
            categories,
        })
    }
}

/// Says that a run was tried and did not work. Only the computer that
/// holds the run may.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailRoadmapRunRequest {
    /// What went wrong, as one plain sentence.
    pub error: String,
    /// The thread that was started for the run, when one was.
    #[serde(default)]
    pub thread: Option<ThreadId>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::roadmap::runs::testing::{asked, december};
    use crate::roadmap::runs::whats_left::testing::{input, report};
    use crate::roadmap::runs::{RunInput, RunReport};
    use crate::roadmap::testing::{category, id};
    use crate::testing::{device, login, thread};

    fn epic(number: u64) -> RunScope {
        RunScope::Epic { epic: id(number) }
    }

    fn answered(number: u64, scope: RunScope, at: DateTime<Utc>) -> RoadmapRun {
        let mut run = asked(number, scope);
        run.asked_at = at;
        run.claim(
            &login("sam"),
            &device("mac"),
            "Sam's Mac Studio",
            RunInput::WhatsLeft(input()),
            at,
        )
        .unwrap();
        let answer = run
            .accept(&device("mac"), &RunReport::WhatsLeft(report()), "m")
            .unwrap();
        run.finish(
            &device("mac"),
            answer,
            thread("thr_1"),
            "m",
            at + TimeDelta::minutes(20),
        )
        .unwrap();
        run
    }

    #[test]
    fn should_show_a_run_without_its_input_and_say_who_runs_it() {
        let mut run = asked(4, epic(3));
        let view = RoadmapRunView::of(&run, december(20));
        assert_eq!(view.state, RunState::Asked);
        assert_eq!(view.computer, None);
        run.claim(
            &login("sam"),
            &device("mac"),
            "Sam's Mac Studio",
            RunInput::WhatsLeft(input()),
            december(20),
        )
        .unwrap();
        let view = RoadmapRunView::of(&run, december(20) + TimeDelta::minutes(5));
        assert_eq!(view.computer.as_deref(), Some("Sam's Mac Studio"));
        assert_eq!(view.started_at, Some(december(20)));
        assert_eq!(view.lease_until, Some(december(20) + TimeDelta::hours(3)));
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["id"], "run_4");
        assert_eq!(json["state"]["state"], "running");
        assert_eq!(
            json["scope"],
            serde_json::json!({"kind": "epic", "epic": "R-3"})
        );
        assert!(json.get("input").is_none());
        assert!(json.get("claim").is_none());
        // Once its hold has run out it shows as failed, with no hold.
        let gone = RoadmapRunView::of(&run, december(21));
        assert_eq!(gone.state.kind(), RunStateKind::Failed);
        assert_eq!(gone.lease_until, None);
        assert_eq!(gone.ended_at, Some(december(20) + TimeDelta::hours(3)));
    }

    #[test]
    fn should_list_the_latest_run_of_each_scope_with_the_last_answer_beside_it() {
        let pqai = RunScope::Category {
            category: category("pqai"),
        };
        let first = answered(1, epic(3), december(18));
        let mut second = asked(2, epic(3));
        second.asked_at = december(19);
        let mut third = asked(3, pqai.clone());
        third.asked_at = december(19) + TimeDelta::hours(1);
        let fourth = answered(4, epic(5), december(17));
        let runs = vec![fourth.clone(), first.clone(), second.clone(), third.clone()];
        let now = december(19) + TimeDelta::hours(2);
        let all = ScopeRuns::list(&runs, &ListRoadmapRunsQuery::default(), &login("sam"), now);
        // The scope asked about last first.
        let ids: Vec<(&str, Option<&str>)> = all
            .iter()
            .map(|scope| {
                (
                    scope.latest.id.as_str(),
                    scope.answer.as_ref().map(|answer| answer.id.as_str()),
                )
            })
            .collect();
        assert_eq!(
            ids,
            vec![("run_3", None), ("run_2", Some("run_1")), ("run_4", None)]
        );
        let one = ScopeRuns::list(
            &runs,
            &ListRoadmapRunsQuery {
                epic: Some(id(3)),
                ..ListRoadmapRunsQuery::default()
            },
            &login("sam"),
            now,
        );
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].latest.id.as_str(), "run_2");
        let categories = ScopeRuns::list(
            &runs,
            &ListRoadmapRunsQuery {
                about: Some(ScopeKind::Category),
                ..ListRoadmapRunsQuery::default()
            },
            &login("sam"),
            now,
        );
        assert_eq!(categories.len(), 1);
        assert_eq!(categories[0].scope, pqai);
        // What waits for Sam's computers, oldest first; nothing for Ana's.
        let waiting = ListRoadmapRunsQuery {
            waiting: true,
            ..ListRoadmapRunsQuery::default()
        };
        let listed = ScopeRuns::list(&runs, &waiting, &login("sam"), now);
        let mine: Vec<&str> = listed
            .iter()
            .map(|scope| scope.latest.id.as_str())
            .collect();
        assert_eq!(mine, vec!["run_2", "run_3"]);
        assert!(ScopeRuns::list(&runs, &waiting, &login("ana"), now).is_empty());
        // A day on, they have waited too long.
        assert!(ScopeRuns::list(&runs, &waiting, &login("sam"), december(21)).is_empty());
    }

    #[test]
    fn should_show_each_person_their_own_open_run_of_a_scope() {
        let first = answered(1, epic(3), december(18));
        let mut sams = asked(2, epic(3));
        sams.asked_at = december(19);
        let mut anas = asked(3, epic(3));
        anas.asked_by = login("ana");
        anas.run_by = login("ana");
        anas.asked_at = december(19) + TimeDelta::hours(1);
        let runs = vec![first.clone(), sams.clone(), anas.clone()];
        let now = december(19) + TimeDelta::hours(2);
        let latest = |who: &str| {
            let listed = ScopeRuns::list(&runs, &ListRoadmapRunsQuery::default(), &login(who), now);
            assert_eq!(listed.len(), 1);
            (
                listed[0].latest.id.to_string(),
                listed[0].answer.as_ref().map(|run| run.id.to_string()),
            )
        };
        // Each sees their own waiting run, with the answer anyone got.
        assert_eq!(
            latest("sam"),
            ("run_2".to_owned(), Some("run_1".to_owned()))
        );
        assert_eq!(
            latest("ana"),
            ("run_3".to_owned(), Some("run_1".to_owned()))
        );
        // Someone with no run of their own sees the one asked for last.
        assert_eq!(latest("kim").0, "run_3");
        // And each computer waits only for its own person's.
        let waiting = ListRoadmapRunsQuery {
            waiting: true,
            ..ListRoadmapRunsQuery::default()
        };
        let sam: Vec<String> = ScopeRuns::list(&runs, &waiting, &login("sam"), now)
            .iter()
            .map(|scope| scope.latest.id.to_string())
            .collect();
        assert_eq!(sam, vec!["run_2"]);
        // Once Sam's has waited too long, Sam sees the one asked for last.
        let later = december(20) + TimeDelta::minutes(30);
        let listed = ScopeRuns::list(
            &runs,
            &ListRoadmapRunsQuery::default(),
            &login("sam"),
            later,
        );
        assert_eq!(listed[0].latest.id.as_str(), "run_3");
    }

    #[test]
    fn should_read_a_list_query_as_a_query_string_sends_it() {
        let query: ListRoadmapRunsQuery = serde_json::from_value(serde_json::json!({
            "category": "pqai",
            "kind": "whatsLeft",
            "waiting": true
        }))
        .unwrap();
        assert_eq!(query.category, Some(category("pqai")));
        assert_eq!(query.kind, Some(RunKind::WhatsLeft));
        assert!(query.waiting);
        let bare: ListRoadmapRunsQuery = serde_json::from_str("{}").unwrap();
        assert_eq!(bare, ListRoadmapRunsQuery::default());
        let fail: FailRoadmapRunRequest =
            serde_json::from_str(r#"{"error":"The thread failed."}"#).unwrap();
        assert_eq!(fail.thread, None);
        assert!(serde_json::from_str::<ClaimRoadmapRunRequest>("{}").is_err());
        // An ask written before QA carries no `qa`, and is written without one.
        let ask: AskRoadmapRunRequest =
            serde_json::from_str(r#"{"kind":"whatsLeft","scope":{"kind":"epic","epic":"R-3"}}"#)
                .unwrap();
        assert_eq!(ask.qa, None);
        assert!(serde_json::to_value(&ask).unwrap().get("qa").is_none());
        let qa: AskRoadmapRunRequest = serde_json::from_value(serde_json::json!({
            "kind": "qa",
            "scope": {"kind": "everything"},
            "qa": {"branch": "v5.2-dev", "parts": ["swiftPlan"]}
        }))
        .unwrap();
        assert_eq!(qa.scope, RunScope::everything());
        assert_eq!(
            qa.qa.and_then(|ask| ask.branch).map(String::from),
            Some("v5.2-dev".to_owned())
        );
    }

    #[test]
    fn should_list_runs_about_everything_apart_from_epics_and_categories() {
        let mut all = asked(1, RunScope::everything());
        all.kind = RunKind::Qa;
        let one = asked(2, epic(3));
        let runs = vec![all, one];
        let about = |about: ScopeKind| {
            ScopeRuns::list(
                &runs,
                &ListRoadmapRunsQuery {
                    about: Some(about),
                    ..ListRoadmapRunsQuery::default()
                },
                &login("sam"),
                december(20),
            )
            .into_iter()
            .map(|scope| scope.latest.id.to_string())
            .collect::<Vec<_>>()
        };
        assert_eq!(about(ScopeKind::Everything), vec!["run_1"]);
        assert_eq!(about(ScopeKind::Epic), vec!["run_2"]);
        let of_epic = ScopeRuns::list(
            &runs,
            &ListRoadmapRunsQuery {
                epic: Some(id(3)),
                ..ListRoadmapRunsQuery::default()
            },
            &login("sam"),
            december(20),
        );
        assert_eq!(of_epic.len(), 1);
    }

    #[test]
    fn should_say_what_qa_has_shown_of_the_epics_of_a_scope() {
        use crate::roadmap::testing::{epic as made_epic, person};
        use crate::roadmap::{Category, EpicChange};

        let pqai = Category::put(
            None,
            category("pqai"),
            "PQAI",
            None,
            &person("sam"),
            december(17),
        )
        .unwrap();
        let mut held = made_epic(3, "sam");
        let version = held.version;
        held.apply(
            vec![EpicChange::Category(Some(category("pqai")))],
            &person("sam"),
            version,
            december(18),
        )
        .unwrap();
        let epics = [held, made_epic(4, "sam")];
        let categories = [pqai];
        let world = RunWorld {
            categories: &categories,
            epics: &epics,
            decisions: &[],
            questions: &[],
            expectations: &[],
        };
        let none = BTreeMap::new();
        let everything =
            QaCoverageResponse::of(&world, &QaCoverageQuery::default(), &none).unwrap();
        assert_eq!(everything.epics.len(), 2);
        assert_eq!(everything.epics[0].coverage, QaCoverage::NeverRun);
        assert_eq!(everything.branch, None);
        let category_only = QaCoverageResponse::of(
            &world,
            &QaCoverageQuery {
                category: Some(category("pqai")),
                ..QaCoverageQuery::default()
            },
            &none,
        )
        .unwrap();
        assert_eq!(category_only.epics.len(), 1);
        assert_eq!(category_only.epics[0].epic, id(3));
        assert_eq!(
            QaCoverageResponse::of(
                &world,
                &QaCoverageQuery {
                    epic: Some(id(9)),
                    ..QaCoverageQuery::default()
                },
                &none,
            ),
            Err(RunError::NoSuchEpic(id(9)))
        );
        let json = serde_json::to_value(&everything).unwrap();
        assert_eq!(json["epics"][0]["coverage"]["state"], "neverRun");
        assert_eq!(json["branch"], serde_json::Value::Null);
        // Everything has a line for each category among its epics, then
        // for those in none; a category's read has its own line only.
        let never = |epics| QaRollup {
            epics,
            never_run: epics,
            ..QaRollup::default()
        };
        assert_eq!(everything.rollup, never(2));
        assert_eq!(
            everything.categories,
            vec![
                CategoryQa {
                    category: Some(category("pqai")),
                    rollup: never(1),
                    branch: None,
                },
                CategoryQa {
                    category: None,
                    rollup: never(1),
                    branch: None,
                },
            ]
        );
        assert_eq!(category_only.rollup, never(1));
        assert!(category_only.categories.is_empty());
        assert_eq!(json["rollup"]["neverRun"], 2);
        assert_eq!(json["categories"][1]["category"], serde_json::Value::Null);
        // An area keeps only the open epics in it: both are guessed
        // Platform from their project.
        let in_area = |area| {
            QaCoverageResponse::of(
                &world,
                &QaCoverageQuery {
                    area: Some(area),
                    ..QaCoverageQuery::default()
                },
                &none,
            )
            .unwrap()
        };
        assert_eq!(in_area(Area::Platform).epics.len(), 2);
        let mobile = in_area(Area::Mobile);
        assert!(mobile.epics.is_empty());
        assert_eq!(mobile.rollup, QaRollup::default());
        assert_eq!(
            QaCoverageQuery {
                area: Some(Area::Mobile),
                ..QaCoverageQuery::default()
            }
            .scope(),
            RunScope::Everything {
                area: Some(Area::Mobile)
            }
        );
    }
}
