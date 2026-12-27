//! Calls about the roadmap: its epics and the categories they are in.
//!
//! Every rule is core's: what an epic must hold and how one is made
//! ([`Epic::from_new`], [`Epic::from_issue`]), every way one changes and
//! what the import and the machine may not change ([`Epic::apply`],
//! [`Epic::join`], [`Epic::leave`], [`Epic::see`]), and what is in an
//! epic's way and why it slipped ([`EpicView::one`]). The engine looks up what those rules ask
//! about across records (whether the category exists, whether another
//! epic has the GitHub issue or the item, whether a decision, question or
//! expectation that is joined exists), stores what core allowed and
//! announces the change.
//!
//! The roadmap lives only in the team's register: it is the team's shared
//! plan, so a local store on one computer refuses these calls.
//! Nothing here reads GitHub or writes to it. What is known of an epic's
//! issue is what an app reported ([`Register::report_epic_issues`]), and so
//! is what is known of the issues and pull requests in it
//! ([`Register::report_epic_items`]). Neither ever changes an epic's state:
//! only a person does.
//!
//! The steps take who is making the change as a [`Source`]. Every call
//! here makes it as the person calling. The automatic grouping makes its
//! own changes as [`Source::Machine`], through core's `grouping::apply`
//! (see `grouping.rs`).

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ApiError, CategoryResponse, CreateEpicRequest, CreateEpicResponse, Empty, EpicResponse,
    EpicView, ErrorCode, JoinEpicRequest, JoinEpicResponse, LeaveEpicRequest, PutCategoryRequest,
    ReadRoadmapQuery, ReportEpicIssuesRequest, ReportEpicIssuesResponse, ReportEpicItemsRequest,
    ReportEpicItemsResponse, RoadmapView, RoadmapWorld, UpdateEpicRequest, UpdateEpicResponse,
};
use decisions_core::expectation::Expectation;
use decisions_core::ids::{CategoryName, EpicId, StoreKind};
use decisions_core::port::{self, Endpoint};
use decisions_core::question::Question;
use decisions_core::roadmap::{
    Category, Epic, EpicChange, EpicError, Item, Joined, NewEpic, Skipped, Source, anchored_to,
    category_problem, join_among,
};
use decisions_core::validate::Problem;

use super::{Caller, Ctx, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Filed, Numbered};

fn missing(id: &EpicId) -> Fail {
    EpicError::NoSuchEpic(id.clone()).into()
}

/// The problems an [`EpicError`] carries, as core words them.
fn problems_of(error: EpicError) -> Vec<Problem> {
    ApiError::from(error).problems
}

/// The roadmap as one call sees it: every epic and category, and the
/// questions and expectations that can be in an epic's way. The decisions
/// are the call's own (`Ctx::world`).
pub(super) struct Book {
    pub(super) epics: Vec<Epic>,
    pub(super) categories: Vec<Category>,
    pub(super) questions: Vec<Question>,
    pub(super) expectations: Vec<Expectation>,
}

impl Book {
    pub(super) fn load(ctx: &Ctx<'_>) -> Run<Self> {
        Ok(Self {
            epics: rows::load_epics(ctx.conn)?,
            categories: rows::categories(ctx.conn)?,
            questions: rows::load_questions(ctx.conn)?,
            expectations: rows::load_expectations(ctx.conn)?,
        })
    }

    fn at(&self, id: &EpicId) -> Run<usize> {
        self.epics
            .iter()
            .position(|epic| &epic.id == id)
            .ok_or_else(|| missing(id))
    }

    fn world<'a>(&'a self, ctx: &'a Ctx<'_>) -> RoadmapWorld<'a> {
        RoadmapWorld::new(&ctx.world, &self.questions, &self.expectations)
    }

    /// The view of one epic, as an answer about that epic gives it: with
    /// why it slipped.
    fn view(&self, ctx: &Ctx<'_>, id: &EpicId) -> Run<EpicView> {
        Ok(EpicView::one(
            &self.epics[self.at(id)?],
            &self.world(ctx),
            ctx.now,
        ))
    }

    /// Stores the epic at `at` as it now is.
    fn keep(&self, ctx: &Ctx<'_>, at: usize) -> Run<()> {
        rows::update_epic(ctx.conn, &self.epics[at])
    }

    /// What is wrong with joining `item`, if anything: a decision, a
    /// question or an expectation has to be one this register holds.
    /// Issues and pull requests are not checked: the register cannot see
    /// GitHub.
    fn item_problem(&self, ctx: &Ctx<'_>, item: &Item) -> Option<String> {
        match item {
            Item::Issue { .. } | Item::PullRequest { .. } => None,
            Item::Decision { decision } => ctx.decision_problem(decision),
            Item::Question { question } => (!self.questions.iter().any(|q| &q.id == question))
                .then(|| format!("There is no question {question}.")),
            Item::Expectation { expectation } => {
                (!self.expectations.iter().any(|e| &e.id == expectation))
                    .then(|| format!("There is no expectation {expectation}."))
            }
        }
    }

    /// What the lookups across records find wrong with giving an epic
    /// this category and this GitHub issue: the category has to exist,
    /// and no other epic may have the issue.
    fn placing_problems(
        &self,
        category: Option<&CategoryName>,
        anchor: Option<&decisions_core::roadmap::IssueRef>,
        except: Option<&EpicId>,
    ) -> Vec<Problem> {
        let mut problems: Vec<Problem> = category_problem(category, &self.categories)
            .into_iter()
            .collect();
        if let Some(anchor) = anchor
            && let Some(other) = anchored_to(&self.epics, anchor, except)
        {
            problems.extend(problems_of(EpicError::AnchorTaken {
                anchor: anchor.clone(),
                other: other.id.clone(),
            }));
        }
        problems
    }

    /// Makes an epic by hand, as `by`. Answers with its id.
    fn make(&mut self, ctx: &mut Ctx<'_>, new: NewEpic, by: Source) -> Run<EpicId> {
        let mut problems = self.placing_problems(new.category.as_ref(), new.anchor.as_ref(), None);
        let number = rows::next_number(ctx.conn, Numbered::Epics)?;
        let epic = match Epic::from_new(new, EpicId::numbered(number), by, ctx.now) {
            Ok(epic) if problems.is_empty() => epic,
            Ok(_) => return Err(ApiError::invalid(problems).into()),
            Err(mut found) => {
                found.append(&mut problems);
                return Err(ApiError::invalid(found).into());
            }
        };
        rows::insert_epic(ctx.conn, number, &epic)?;
        ctx.notify_roadmap(Some(&epic.id))?;
        let id = epic.id.clone();
        self.epics.push(epic);
        Ok(id)
    }

    /// Sets fields of an epic, as `by`. Answers with what was skipped.
    fn change(
        &mut self,
        ctx: &mut Ctx<'_>,
        id: &EpicId,
        changes: Vec<EpicChange>,
        by: &Source,
        version: u64,
    ) -> Run<Vec<Skipped>> {
        let at = self.at(id)?;
        self.epics[at].check_version(version)?;
        let mut problems = Vec::new();
        for change in &changes {
            match change {
                EpicChange::Category(category) => {
                    problems.extend(self.placing_problems(category.as_ref(), None, Some(id)));
                }
                EpicChange::Anchor(anchor) => {
                    problems.extend(self.placing_problems(None, anchor.as_ref(), Some(id)));
                }
                EpicChange::Title(_)
                | EpicChange::Summary(_)
                | EpicChange::Project(_)
                | EpicChange::State(_)
                | EpicChange::Areas(_)
                | EpicChange::Release(_) => {}
            }
        }
        let mut changed = self.epics[at].clone();
        let skipped = match changed.apply(changes, by, version, ctx.now) {
            Ok(skipped) if problems.is_empty() => skipped,
            Ok(_) => return Err(ApiError::invalid(problems).into()),
            Err(EpicError::Invalid(mut found)) => {
                found.append(&mut problems);
                return Err(ApiError::invalid(found).into());
            }
            Err(other) => return Err(other.into()),
        };
        if changed != self.epics[at] {
            self.epics[at] = changed;
            self.keep(ctx, at)?;
            ctx.notify_roadmap(Some(id))?;
        }
        Ok(skipped)
    }

    /// Joins `item` to an epic, as `by`, through core's rule across epics
    /// ([`join_among`]): an issue or a pull request that is in another
    /// epic is refused unless a person asks to move it. Every epic the
    /// join changed is stored.
    fn join(
        &mut self,
        ctx: &mut Ctx<'_>,
        id: &EpicId,
        item: Item,
        by: &Source,
        version: u64,
        move_here: bool,
    ) -> Run<Joined> {
        let at = self.at(id)?;
        self.epics[at].check_version(version)?;
        if let Some(problem) = self.item_problem(ctx, &item) {
            return Err(Fail::invalid("item", problem));
        }
        let joined = join_among(&mut self.epics, id, item, by, version, move_here, ctx.now)?;
        if joined.skipped.is_none() {
            self.keep(ctx, at)?;
            if let Some(other) = &joined.moved_from {
                self.keep(ctx, self.at(other)?)?;
            }
            // A move changes two epics, so the change names neither.
            ctx.notify_roadmap(joined.moved_from.is_none().then_some(id))?;
        }
        Ok(joined)
    }

    /// Takes `item` out of an epic, as `by`. Answers with why it was not
    /// taken out, when core skipped it: only a person takes something
    /// out. Nothing is stored or announced then.
    fn leave(
        &mut self,
        ctx: &mut Ctx<'_>,
        id: &EpicId,
        item: &Item,
        by: &Source,
        version: u64,
    ) -> Run<Option<Skipped>> {
        let at = self.at(id)?;
        let skipped = self.epics[at].leave(item, by, version, ctx.now)?;
        if skipped.is_none() {
            self.keep(ctx, at)?;
            ctx.notify_roadmap(Some(id))?;
        }
        Ok(skipped)
    }
}

impl Register {
    /// Refuses a call about the roadmap on a local register.
    pub(super) fn roadmap_is_the_teams(&self) -> Result<(), ApiError> {
        match self.kind {
            StoreKind::Service => Ok(()),
            StoreKind::Local => Err(ApiError::new(
                ErrorCode::NotAllowed,
                "The roadmap lives in the team's register, not on one computer.",
            )),
        }
    }

    /// Reads the roadmap: every category with its epics, then the epics
    /// in none, each with what is in its way, and what each part adds up
    /// to. Only the epics in the query's area, when it names one. Everyone
    /// signed in can read it.
    pub fn read_roadmap(
        &self,
        caller: &Caller,
        query: ReadRoadmapQuery,
        now: DateTime<Utc>,
    ) -> Result<RoadmapView, ApiError> {
        caller.gate(port::ReadRoadmap::NAME)?;
        self.roadmap_is_the_teams()?;
        self.read_team(now, |ctx| {
            let book = Book::load(ctx)?;
            let latest = rows::latest_grouping_run(ctx.conn)?;
            Ok(RoadmapView::read(
                &book.categories,
                &book.epics,
                &query,
                &caller.login,
                &book.world(ctx),
                now,
            )
            .with_grouping(latest.as_ref(), now))
        })
    }

    /// Reads one epic.
    pub fn read_epic(
        &self,
        caller: &Caller,
        id: &EpicId,
        now: DateTime<Utc>,
    ) -> Result<EpicResponse, ApiError> {
        caller.gate(port::ReadEpic::NAME)?;
        self.roadmap_is_the_teams()?;
        self.read_team(now, |ctx| {
            Ok(EpicResponse {
                epic: Book::load(ctx)?.view(ctx, id)?,
            })
        })
    }

    /// Makes an epic by hand. The caller is who made it. A retry with the
    /// same key answers with the first one.
    pub fn create_epic(
        &self,
        caller: &Caller,
        request: CreateEpicRequest,
        now: DateTime<Utc>,
    ) -> Result<CreateEpicResponse, ApiError> {
        caller.gate(port::CreateEpic::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let mut book = Book::load(ctx)?;
            match rows::filed_before(ctx.conn, &caller.login, &request.key)? {
                Some(Filed::Epic(id)) => {
                    return Ok(CreateEpicResponse {
                        epic: book.view(ctx, &id)?,
                        already_existed: true,
                    });
                }
                Some(_) => {
                    return Err(Fail::invalid(
                        "key",
                        "This key has already filed something else. Use a new key for an epic.",
                    ));
                }
                None => {}
            }
            let id = book.make(ctx, request.epic, Source::person(caller.login.clone()))?;
            rows::remember_filing(
                ctx.conn,
                &caller.login,
                &request.key,
                &Filed::Epic(id.clone()),
                now,
            )?;
            Ok(CreateEpicResponse {
                epic: book.view(ctx, &id)?,
                already_existed: false,
            })
        })
    }

    /// Changes fields of an epic. Any person on the list may. What the
    /// caller sets is held from then on: neither the import nor the
    /// automatic grouping changes it.
    pub fn update_epic(
        &self,
        caller: &Caller,
        id: &EpicId,
        request: UpdateEpicRequest,
        now: DateTime<Utc>,
    ) -> Result<UpdateEpicResponse, ApiError> {
        caller.gate(port::UpdateEpic::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let mut book = Book::load(ctx)?;
            let by = Source::person(caller.login.clone());
            let skipped = book.change(ctx, id, request.changes, &by, request.version)?;
            Ok(UpdateEpicResponse {
                epic: book.view(ctx, id)?,
                skipped,
            })
        })
    }

    /// Joins an item to an epic. A decision, a question or an expectation
    /// has to be one this register holds. An issue or a pull request that
    /// is in another epic is refused unless the request says `move`.
    pub fn join_epic(
        &self,
        caller: &Caller,
        id: &EpicId,
        request: JoinEpicRequest,
        now: DateTime<Utc>,
    ) -> Result<JoinEpicResponse, ApiError> {
        caller.gate(port::JoinEpic::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let mut book = Book::load(ctx)?;
            let by = Source::person(caller.login.clone());
            let joined = book.join(
                ctx,
                id,
                request.item,
                &by,
                request.version,
                request.move_here,
            )?;
            Ok(JoinEpicResponse {
                epic: book.view(ctx, id)?,
                skipped: joined.skipped,
                moved_from: joined.moved_from,
            })
        })
    }

    /// Takes an item out of an epic. The epic remembers it, so that it is
    /// not joined again automatically.
    pub fn leave_epic(
        &self,
        caller: &Caller,
        id: &EpicId,
        request: LeaveEpicRequest,
        now: DateTime<Utc>,
    ) -> Result<EpicResponse, ApiError> {
        caller.gate(port::LeaveEpic::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let mut book = Book::load(ctx)?;
            let by = Source::person(caller.login.clone());
            book.leave(ctx, id, &request.item, &by, request.version)?;
            Ok(EpicResponse {
                epic: book.view(ctx, id)?,
            })
        })
    }

    /// Creates a category of the roadmap, or replaces the title and the
    /// summary of the one with this name. Any person on the list may.
    pub fn put_category(
        &self,
        caller: &Caller,
        name: &CategoryName,
        request: PutCategoryRequest,
        now: DateTime<Utc>,
    ) -> Result<CategoryResponse, ApiError> {
        caller.gate(port::PutCategory::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let known = rows::categories(ctx.conn)?;
            let category = Category::put(
                known.iter().find(|category| &category.name == name),
                name.clone(),
                &request.title,
                request.summary.as_deref(),
                &Source::person(caller.login.clone()),
                now,
            )
            .map_err(ApiError::invalid)?;
            rows::put_category(ctx.conn, &category)?;
            ctx.notify_roadmap(None)?;
            Ok(CategoryResponse { category })
        })
    }

    /// Removes a category. Its epics are then in none: nothing is refused
    /// because a category still has epics.
    pub fn remove_category(
        &self,
        caller: &Caller,
        name: &CategoryName,
        now: DateTime<Utc>,
    ) -> Result<Empty, ApiError> {
        caller.gate(port::RemoveCategory::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            if !rows::remove_category(ctx.conn, name)? {
                return Err(Fail::not_found(format!("category named {name}")));
            }
            for mut epic in rows::load_epics(ctx.conn)? {
                if epic.category_removed(name, now) {
                    rows::update_epic(ctx.conn, &epic)?;
                }
            }
            ctx.notify_roadmap(None)?;
            Ok(Empty {})
        })
    }

    /// Notes what an app saw of the epic issues on GitHub. An epic
    /// anchored to a reported issue gets what was seen; an issue no epic
    /// is anchored to gets an epic, once: the import. An issue whose epic
    /// was imported before and has since been given another issue, or
    /// none, is not imported again. The change is announced only when
    /// something a screen shows is different. What was seen is kept as
    /// seen no later than `now`
    /// ([`Observed::no_later_than`](decisions_core::roadmap::Observed::no_later_than)),
    /// so an app whose clock runs ahead cannot make every later report
    /// look older.
    pub fn report_epic_issues(
        &self,
        caller: &Caller,
        request: ReportEpicIssuesRequest,
        now: DateTime<Utc>,
    ) -> Result<ReportEpicIssuesResponse, ApiError> {
        caller.gate(port::ReportEpicIssues::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let problems = request.problems();
            if !problems.is_empty() {
                return Err(ApiError::invalid(problems).into());
            }
            let mut epics = rows::load_epics(ctx.conn)?;
            let mut response = ReportEpicIssuesResponse::default();
            for report in &request.issues {
                let anchor = report.anchor();
                if let Some(epic) = epics.iter_mut().find(|epic| epic.is_anchored_to(&anchor)) {
                    if epic.see(report.observed().no_later_than(now)) {
                        rows::update_epic(ctx.conn, epic)?;
                        response.changed.push(epic.id.clone());
                    }
                    continue;
                }
                if rows::imported_before(ctx.conn, &anchor)? {
                    continue;
                }
                let number = rows::next_number(ctx.conn, Numbered::Epics)?;
                let epic = Epic::from_issue(
                    anchor,
                    report.observed().no_later_than(now),
                    EpicId::numbered(number),
                    now,
                )
                .map_err(ApiError::invalid)?;
                rows::insert_epic(ctx.conn, number, &epic)?;
                response.created.push(epic.id.clone());
                epics.push(epic);
            }
            // An epic made by hand for a reported issue counts as that
            // issue's import too: the issue never makes a second one.
            for report in &request.issues {
                rows::remember_import(ctx.conn, &report.anchor(), now)?;
            }
            let touched: Vec<&EpicId> = response.created.iter().chain(&response.changed).collect();
            match touched.as_slice() {
                [] => {}
                [only] => ctx.notify_roadmap(Some(only))?,
                _ => ctx.notify_roadmap(None)?,
            }
            Ok(response)
        })
    }

    /// Notes what an app saw on GitHub of the issues and pull requests in
    /// epics: each on the epic it belongs to, through core's
    /// [`Epic::see_item`]. One that is in no epic (taken out since the app
    /// read the roadmap) is passed over. Nothing changes an epic's state or
    /// raises a version. The change is announced only when something a
    /// screen shows is different. Each sight is kept as seen no later than
    /// `now`
    /// ([`Sighting::no_later_than`](decisions_core::roadmap::Sighting::no_later_than)):
    /// the time is the app's clock, and one running ahead would otherwise
    /// pin the item.
    pub fn report_epic_items(
        &self,
        caller: &Caller,
        request: ReportEpicItemsRequest,
        now: DateTime<Utc>,
    ) -> Result<ReportEpicItemsResponse, ApiError> {
        caller.gate(port::ReportEpicItems::NAME)?;
        self.roadmap_is_the_teams()?;
        self.write_team(now, |ctx| {
            let problems = request.problems();
            if !problems.is_empty() {
                return Err(ApiError::invalid(problems).into());
            }
            let mut epics = rows::load_epics(ctx.conn)?;
            let mut changed: Vec<usize> = Vec::new();
            for report in &request.items {
                let Some(at) = epics.iter().position(|epic| epic.has(&report.item)) else {
                    continue;
                };
                let seen = report.sighting().no_later_than(now);
                if epics[at].see_item(&report.item, seen) && !changed.contains(&at) {
                    changed.push(at);
                }
            }
            for at in &changed {
                rows::update_epic(ctx.conn, &epics[*at])?;
            }
            let response = ReportEpicItemsResponse {
                changed: changed.iter().map(|at| epics[*at].id.clone()).collect(),
            };
            match response.changed.as_slice() {
                [] => {}
                [only] => ctx.notify_roadmap(Some(only))?,
                _ => ctx.notify_roadmap(None)?,
            }
            Ok(response)
        })
    }
}
