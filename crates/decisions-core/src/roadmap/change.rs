//! Changes: every way an epic changes after it is made, and what each
//! kind of author may change. Nothing changes an epic except the functions
//! here.
//!
//! | Change | By a person | By the import or the machine |
//! | --- | --- | --- |
//! | [`Epic::apply`]: title, summary, category, state, project, GitHub issue, areas, version | made, and the field is then held | made, unless the field is held: then skipped |
//! | [`Epic::join`] | made; the item is forgotten as taken out | made, unless a person took the item out: then skipped |
//! | [`Epic::leave`] | made; the item is remembered as taken out (refused when no more can be remembered) | never made: skipped. Only a person takes something out |
//! | [`Epic::see`] (what an app saw of its GitHub issue) | not a person's | the import's: noted, and nothing else of the epic follows it |
//! | [`Epic::see_item`] (what an app saw of an issue or a pull request in it) | not a person's | an app's: noted on the item, and nothing else of the epic follows it |
//!
//! Only a person changes an epic's state. Its GitHub issue closing, or
//! every issue and pull request in it being done, is shown, never acted
//! on: the roadmap is the register's, and GitHub is what was seen.
//!
//! A skipped change is not an error. The function answers which changes
//! it skipped and why, so that whoever asked can report them.
//!
//! An issue or a pull request belongs to one epic only, so joining one
//! is a question across epics: [`join_among`] answers it. A decision, a
//! question or an expectation may be in several.
//!
//! Any person on the team's list may make any change: the roadmap is the
//! team's shared plan. Whether a caller is a person at all is the store's
//! to say (see [`crate::agent`]).

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Area, Epic, EpicState, IssueRef, Item, Join, Observed, Sighting, Source, area_set, holder_of,
    release,
};
use crate::ids::{CategoryName, EpicId, Repo};
use crate::limits::{MAX_EPIC_ITEMS, MAX_EPIC_LEFT_OUT};
use crate::validate::Problem;

/// One field of an epic set to a new value. In JSON:
/// `{"field":"category","value":"pqai"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "field", content = "value", rename_all = "camelCase")]
pub enum EpicChange {
    /// A new title: one line of at most 120 characters.
    Title(String),
    /// A new summary, or none.
    Summary(Option<String>),
    /// The category to put it in, or none to take it out of its category.
    Category(Option<CategoryName>),
    /// The repository it is mostly about, or none.
    Project(Option<Repo>),
    /// The GitHub issue that IS this epic, or none.
    Anchor(Option<IssueRef>),
    /// Open it again, mark it done, or drop it.
    State(StateKind),
    /// The areas it is in, each at most once, or none (its area is then
    /// guessed from its project).
    Areas(Vec<Area>),
    /// The version it is planned for, as people say it ("Platform
    /// v5.2.0"): one line of at most 60 characters. Or none: its version
    /// is then guessed from the milestone of its GitHub issue.
    Release(Option<String>),
}

impl EpicChange {
    /// The field this change sets.
    pub fn field(&self) -> EpicField {
        match self {
            EpicChange::Title(_) => EpicField::Title,
            EpicChange::Summary(_) => EpicField::Summary,
            EpicChange::Category(_) => EpicField::Category,
            EpicChange::Project(_) => EpicField::Project,
            EpicChange::Anchor(_) => EpicField::Anchor,
            EpicChange::State(_) => EpicField::State,
            EpicChange::Areas(_) => EpicField::Areas,
            EpicChange::Release(_) => EpicField::Release,
        }
    }
}

/// The three states an epic can be put in, without the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StateKind {
    /// Still being worked on, or still planned.
    Open,
    /// Finished.
    Done,
    /// Given up: it will not be done.
    Dropped,
}

/// A part of an epic that a change is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum EpicField {
    /// Its title.
    Title,
    /// Its summary.
    Summary,
    /// The category it is in.
    Category,
    /// The repository it is about.
    Project,
    /// The GitHub issue that is the epic.
    Anchor,
    /// Whether it is open, done or dropped.
    State,
    /// What belongs to it.
    Items,
    /// The areas it is in.
    Areas,
    /// The version it is planned for.
    Release,
}

impl EpicField {
    /// The field in words, for a sentence: "the title".
    pub fn label(self) -> &'static str {
        match self {
            EpicField::Title => "the title",
            EpicField::Summary => "the summary",
            EpicField::Category => "the category",
            EpicField::Project => "the project",
            EpicField::Anchor => "the GitHub issue",
            EpicField::State => "the state",
            EpicField::Items => "what belongs to it",
            EpicField::Areas => "the areas",
            EpicField::Release => "the version",
        }
    }
}

/// A change the import or the automatic grouping asked for that was not
/// made, because a person had set that part of the epic by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    /// The part of the epic the change was about.
    pub field: EpicField,
    /// Why it was not made, as one plain sentence.
    pub reason: String,
}

/// Why a change to an epic was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EpicError {
    /// Someone else changed the epic first.
    #[error("the epic has changed since it was read: it is at version {actual}, not {expected}")]
    VersionConflict {
        /// The version the change was made against.
        expected: u64,
        /// The version the epic has now.
        actual: u64,
    },
    /// The result would not be a valid epic.
    #[error("{}", Problem::join(.0))]
    Invalid(Vec<Problem>),
    /// The item already belongs to the epic.
    #[error("{} is already in this epic", .item.describe())]
    AlreadyJoined {
        /// The item.
        item: Item,
    },
    /// The item does not belong to the epic, so it cannot be taken out.
    #[error("{} is not in this epic", .item.describe())]
    NotJoined {
        /// The item.
        item: Item,
    },
    /// An issue or a pull request belongs to one epic only, and this one
    /// is in another (see [`join_among`]).
    #[error(
        "{} is already in epic {other}. An issue or a pull request belongs to one epic. Move it here to take it out of {other}",
        .item.describe()
    )]
    InAnotherEpic {
        /// The item.
        item: Item,
        /// The epic it is in.
        other: EpicId,
    },
    /// There is no epic with this id.
    #[error("there is no epic {0}")]
    NoSuchEpic(EpicId),
    /// Another epic already has this GitHub issue as its anchor. A store
    /// finds that out across epics (see [`super::anchored_to`]).
    #[error("epic {other} is already the GitHub issue {anchor}")]
    AnchorTaken {
        /// The issue.
        anchor: IssueRef,
        /// The epic anchored to it.
        other: EpicId,
    },
}

impl Epic {
    /// Refuses a change made against another version than the current one.
    pub fn check_version(&self, expected: u64) -> Result<(), EpicError> {
        if self.version == expected {
            Ok(())
        } else {
            Err(EpicError::VersionConflict {
                expected,
                actual: self.version,
            })
        }
    }

    /// True when a person has set `field` by hand. What belongs to the
    /// epic is not held as a whole: each item a person took out is
    /// remembered by itself.
    pub fn holds(&self, field: EpicField) -> bool {
        match field {
            EpicField::Title => self.held.title,
            EpicField::Summary => self.held.summary,
            EpicField::Category => self.held.category,
            EpicField::State => self.held.state,
            EpicField::Project => self.held.project,
            EpicField::Anchor => self.held.anchor,
            EpicField::Areas => self.held.areas,
            EpicField::Release => self.held.release,
            EpicField::Items => false,
        }
    }

    fn hold(&mut self, field: EpicField) {
        match field {
            EpicField::Title => self.held.title = true,
            EpicField::Summary => self.held.summary = true,
            EpicField::Category => self.held.category = true,
            EpicField::State => self.held.state = true,
            EpicField::Project => self.held.project = true,
            EpicField::Anchor => self.held.anchor = true,
            EpicField::Areas => self.held.areas = true,
            EpicField::Release => self.held.release = true,
            EpicField::Items => {}
        }
    }

    fn set(&mut self, change: EpicChange, now: DateTime<Utc>) {
        match change {
            EpicChange::Title(title) => self.title = title.trim().to_owned(),
            EpicChange::Summary(summary) => {
                self.summary = summary
                    .as_deref()
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned);
            }
            EpicChange::Category(category) => self.category = category,
            EpicChange::Project(project) => self.project = project,
            EpicChange::Anchor(anchor) => {
                // What was seen was seen of the old issue.
                if self.anchor != anchor {
                    self.observed = None;
                }
                self.anchor = anchor;
            }
            // Putting it in the state it is in keeps the time it got there.
            EpicChange::State(kind) if kind == self.state.kind() => {}
            EpicChange::State(StateKind::Open) => self.state = EpicState::Open,
            EpicChange::State(StateKind::Done) => self.state = EpicState::Done { at: now },
            EpicChange::State(StateKind::Dropped) => self.state = EpicState::Dropped { at: now },
            EpicChange::Areas(areas) => self.areas = area_set(&areas),
            EpicChange::Release(text) => {
                self.release = text.as_deref().and_then(release::clean);
            }
        }
    }

    /// Sets fields to new values, made against `expected_version`.
    ///
    /// A change by a person is made and the field is then held. A change
    /// by the import or the machine to a held field is skipped, not
    /// refused: the answer lists every change skipped and why. When at
    /// least one change was made the version is one higher; when all were
    /// skipped nothing has changed. On a refusal nothing has changed, and
    /// every problem with the result is named, not only the first.
    pub fn apply(
        &mut self,
        changes: Vec<EpicChange>,
        by: &Source,
        expected_version: u64,
        now: DateTime<Utc>,
    ) -> Result<Vec<Skipped>, EpicError> {
        self.check_version(expected_version)?;
        if changes.is_empty() {
            return Err(EpicError::Invalid(vec![Problem::new(
                "changes",
                "There is nothing to change.",
            )]));
        }
        let mut changed = self.clone();
        let mut skipped = Vec::new();
        let mut made = 0_usize;
        for change in changes {
            let field = change.field();
            if !by.is_person() && self.holds(field) {
                skipped.push(Skipped {
                    field,
                    reason: format!(
                        "A person set {} by hand, so it is not changed automatically.",
                        field.label()
                    ),
                });
                continue;
            }
            changed.set(change, now);
            if by.is_person() {
                changed.hold(field);
            }
            made += 1;
        }
        if made == 0 {
            return Ok(skipped);
        }
        let problems = changed.problems();
        if !problems.is_empty() {
            return Err(EpicError::Invalid(problems));
        }
        changed.version = self.version.saturating_add(1);
        changed.updated_at = now;
        *self = changed;
        Ok(skipped)
    }

    /// Joins `item` to the epic, made against `expected_version`.
    ///
    /// Refused when it is there already. When the import or the machine
    /// joins an item a person took out, it is skipped: the answer says so
    /// and nothing has changed. A person joining an item forgets that it
    /// was taken out. Whether an issue or a pull request is in another
    /// epic is the store's to check across epics.
    pub fn join(
        &mut self,
        item: Item,
        by: &Source,
        expected_version: u64,
        now: DateTime<Utc>,
    ) -> Result<Option<Skipped>, EpicError> {
        self.check_version(expected_version)?;
        if self.has(&item) {
            return Err(EpicError::AlreadyJoined { item });
        }
        if !by.is_person() && self.left_out.contains(&item) {
            return Ok(Some(Skipped {
                field: EpicField::Items,
                reason: format!(
                    "A person took the {} out of this epic, so it is not joined again \
                     automatically.",
                    item.describe()
                ),
            }));
        }
        if self.items.len() >= MAX_EPIC_ITEMS {
            return Err(EpicError::Invalid(vec![Problem::new(
                "item",
                format!(
                    "This epic already has {MAX_EPIC_ITEMS} items. Take one out, or make another \
                     epic."
                ),
            )]));
        }
        let mut changed = self.clone();
        changed.left_out.retain(|left| left != &item);
        changed.items.push(Join {
            item,
            by: by.clone(),
            at: now,
            seen: None,
        });
        let last = changed.items.len() - 1;
        let problems: Vec<Problem> = changed
            .problems()
            .into_iter()
            .filter(|problem| problem.field.starts_with(&format!("items[{last}]")))
            .map(|problem| {
                let rest = &problem.field[format!("items[{last}]").len()..];
                Problem::new(format!("item{rest}"), problem.message)
            })
            .collect();
        if !problems.is_empty() {
            return Err(EpicError::Invalid(problems));
        }
        changed.version = self.version.saturating_add(1);
        changed.updated_at = now;
        *self = changed;
        Ok(None)
    }

    /// Takes `item` out of the epic, made against `expected_version`.
    ///
    /// Refused when it is not there. Only a person takes something out:
    /// asked by the import or the machine, it is skipped, the answer says
    /// so and nothing has changed. What a person takes out is remembered
    /// in `left_out`, so that neither the import nor the machine joins it
    /// again. That list holds at most [`MAX_EPIC_LEFT_OUT`] items and
    /// never forgets one by itself: when it is full, a person's taking
    /// out of one more is refused, so that nothing a person took out can
    /// ever come back automatically.
    pub fn leave(
        &mut self,
        item: &Item,
        by: &Source,
        expected_version: u64,
        now: DateTime<Utc>,
    ) -> Result<Option<Skipped>, EpicError> {
        self.check_version(expected_version)?;
        if !self.has(item) {
            return Err(EpicError::NotJoined { item: item.clone() });
        }
        if !by.is_person() {
            return Ok(Some(Skipped {
                field: EpicField::Items,
                reason: format!(
                    "Only a person takes something out of an epic, so the {} stays.",
                    item.describe()
                ),
            }));
        }
        let remember = !self.left_out.contains(item);
        if remember && self.left_out.len() >= MAX_EPIC_LEFT_OUT {
            return Err(EpicError::Invalid(vec![Problem::new(
                "item",
                format!(
                    "This epic already remembers {MAX_EPIC_LEFT_OUT} items that people took out \
                     of it, which is the most. It cannot remember one more, so the {} stays.",
                    item.describe()
                ),
            )]));
        }
        self.items.retain(|join| &join.item != item);
        if remember {
            self.left_out.push(item.clone());
        }
        self.version = self.version.saturating_add(1);
        self.updated_at = now;
        Ok(None)
    }

    /// Notes what an app saw of the anchor issue on GitHub: the import's
    /// own change. Answers true when the epic is now different.
    ///
    /// A sight older than the one held is ignored, and the same sight
    /// again keeps the time it was first seen. Noting a sight does not
    /// raise the version. Nothing else of the epic follows the issue, not
    /// even its state when the issue closes: once made, the epic is its
    /// own record, and only a person marks it done.
    pub fn see(&mut self, seen: Observed) -> bool {
        match &self.observed {
            Some(known) if known.observed_at > seen.observed_at => false,
            Some(known) if known.same_sight(&seen) => false,
            _ => {
                self.observed = Some(seen);
                true
            }
        }
    }

    /// Notes what an app saw of `item`, an issue or a pull request that
    /// belongs to this epic, on GitHub. Answers true when the epic is now
    /// different.
    ///
    /// Nothing is noted for an item that is not in the epic, or that is
    /// no issue or pull request. As for the anchor ([`Epic::see`]), a
    /// sight older than the one held is ignored, the same sight again
    /// keeps the time it was first seen, and noting one does not raise
    /// the version. Whether the sight itself is sound is the caller's to
    /// check first ([`Sighting::problems`]).
    pub fn see_item(&mut self, item: &Item, seen: Sighting) -> bool {
        if !item.in_one_epic_only() {
            return false;
        }
        let Some(join) = self.items.iter_mut().find(|join| &join.item == item) else {
            return false;
        };
        match &join.seen {
            Some(known) if known.observed_at > seen.observed_at => false,
            Some(known) if known.same_sight(&seen) => false,
            _ => {
                join.seen = Some(seen);
                true
            }
        }
    }

    /// The category `name` was removed from the register: an epic in it is
    /// in none now. Answers true when this epic was in it.
    ///
    /// The category is no longer held either: what the person chose is
    /// gone, so the epic can be put in a category again by anyone.
    pub fn category_removed(&mut self, name: &CategoryName, now: DateTime<Utc>) -> bool {
        if self.category.as_ref() != Some(name) {
            return false;
        }
        self.category = None;
        self.held.category = false;
        self.version = self.version.saturating_add(1);
        self.updated_at = now;
        true
    }
}

/// What [`join_among`] did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Joined {
    /// Set when the item was not joined, with why. Nothing has changed
    /// then.
    pub skipped: Option<Skipped>,
    /// The epic the item was taken out of in the same step, when it was
    /// moved.
    pub moved_from: Option<EpicId>,
}

/// Joins `item` to the epic `id` among `epics`, made against
/// `expected_version` of that epic.
///
/// An issue or a pull request that is in another epic is refused, and the
/// refusal names that epic. A person who asks with `move_here` moves it:
/// it leaves the other epic in the same step, and that epic remembers it
/// as taken out. Only a person moves an item. On a refusal, and when the
/// join is skipped, no epic has changed.
pub fn join_among(
    epics: &mut [Epic],
    id: &EpicId,
    item: Item,
    by: &Source,
    expected_version: u64,
    move_here: bool,
    now: DateTime<Utc>,
) -> Result<Joined, EpicError> {
    let at = epics
        .iter()
        .position(|epic| &epic.id == id)
        .ok_or_else(|| EpicError::NoSuchEpic(id.clone()))?;
    let mut target = epics[at].clone();
    if let Some(skipped) = target.join(item.clone(), by, expected_version, now)? {
        return Ok(Joined {
            skipped: Some(skipped),
            moved_from: None,
        });
    }
    let other = holder_of(epics, &item, id).map(|epic| epic.id.clone());
    let mut moved_from = None;
    if let Some(other) = other {
        if !(move_here && by.is_person()) {
            return Err(EpicError::InAnotherEpic { item, other });
        }
        if let Some(from) = epics.iter_mut().find(|epic| epic.id == other) {
            // What was seen of it on GitHub goes with it.
            let seen = from
                .items
                .iter()
                .find(|join| join.item == item)
                .and_then(|join| join.seen.clone());
            let version = from.version;
            from.leave(&item, by, version, now)?;
            if let Some(join) = target.items.iter_mut().find(|join| join.item == item) {
                join.seen = seen;
            }
        }
        moved_from = Some(other);
    }
    epics[at] = target;
    Ok(Joined {
        skipped: None,
        moved_from,
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::super::testing::*;
    use super::super::{GithubState, Held, SubIssues};
    use super::*;
    use crate::ids::{DecisionId, ExpectationId, QuestionId};
    use crate::limits::MAX_EPIC_TITLE_CHARS;
    use crate::testing::repo;

    /// Makes the changes at the epic's current version.
    fn change(
        epic: &mut Epic,
        by: &Source,
        december: u32,
        changes: Vec<EpicChange>,
    ) -> Result<Vec<Skipped>, EpicError> {
        let version = epic.version;
        epic.apply(changes, by, version, noon(2026, 12, december))
    }

    fn join(epic: &mut Epic, by: &Source, item: Item) -> Result<Option<Skipped>, EpicError> {
        let version = epic.version;
        epic.join(item, by, version, noon(2026, 12, 18))
    }

    fn leave(epic: &mut Epic, by: &Source, item: &Item) -> Result<Option<Skipped>, EpicError> {
        let version = epic.version;
        epic.leave(item, by, version, noon(2026, 12, 19))
    }

    #[test]
    fn should_make_each_change_a_person_asks_for_and_hold_what_can_be_held() {
        let mut epic = imported(1, 7005);
        let sam = person("sam");
        change(
            &mut epic,
            &sam,
            18,
            vec![EpicChange::Title("  Post-quantum keys ".to_owned())],
        )
        .unwrap();
        assert_eq!(epic.title, "Post-quantum keys");
        assert_eq!(epic.version, 2);
        assert_eq!(epic.updated_at, noon(2026, 12, 18));
        assert_eq!(
            epic.held,
            Held {
                title: true,
                ..Held::default()
            }
        );

        change(
            &mut epic,
            &sam,
            18,
            vec![
                EpicChange::Summary(Some(" Identity keys that survive. ".to_owned())),
                EpicChange::Category(Some(category("pqai"))),
                EpicChange::Project(Some(repo("dashpay/grovedb"))),
                EpicChange::Anchor(Some(issue_ref(7010))),
                EpicChange::State(StateKind::Dropped),
            ],
        )
        .unwrap();
        // Five changes in one call are one version.
        assert_eq!(epic.version, 3);
        assert_eq!(epic.summary.as_deref(), Some("Identity keys that survive."));
        assert_eq!(epic.category, Some(category("pqai")));
        assert_eq!(epic.project, Some(repo("dashpay/grovedb")));
        assert_eq!(epic.anchor, Some(issue_ref(7010)));
        // What was seen was seen of the old issue.
        assert_eq!(epic.observed, None);
        assert_eq!(
            epic.state,
            EpicState::Dropped {
                at: noon(2026, 12, 18)
            }
        );
        assert_eq!(
            epic.held,
            Held {
                title: true,
                summary: true,
                category: true,
                state: true,
                project: true,
                anchor: true,
                areas: false,
                release: false,
            }
        );

        // Back to open, no summary, no category, no issue.
        change(
            &mut epic,
            &sam,
            19,
            vec![
                EpicChange::State(StateKind::Open),
                EpicChange::Summary(Some("  ".to_owned())),
                EpicChange::Category(None),
                EpicChange::Anchor(None),
                EpicChange::Project(None),
            ],
        )
        .unwrap();
        assert_eq!(epic.state, EpicState::Open);
        assert_eq!(epic.summary, None);
        assert_eq!(epic.category, None);
        assert_eq!(epic.anchor, None);
        assert_eq!(epic.project, None);
        assert_eq!(epic.version, 4);
    }

    #[test]
    fn should_keep_the_time_an_epic_was_done_when_it_is_marked_done_again() {
        let mut epic = epic(1, "sam");
        change(
            &mut epic,
            &person("sam"),
            18,
            vec![EpicChange::State(StateKind::Done)],
        )
        .unwrap();
        change(
            &mut epic,
            &person("ana"),
            20,
            vec![EpicChange::State(StateKind::Done)],
        )
        .unwrap();
        assert_eq!(
            epic.state,
            EpicState::Done {
                at: noon(2026, 12, 18)
            }
        );
    }

    #[test]
    fn should_skip_a_held_field_for_the_import_and_the_machine_and_say_why() {
        let mut epic = imported(1, 7005);
        change(
            &mut epic,
            &person("sam"),
            18,
            vec![
                EpicChange::Title("Post-quantum keys".to_owned()),
                EpicChange::State(StateKind::Open),
            ],
        )
        .unwrap();
        let before = epic.clone();

        for by in [Source::Import, Source::Machine] {
            // Every change is to a held field: all skipped, nothing changes.
            let skipped = change(
                &mut epic,
                &by,
                19,
                vec![
                    EpicChange::Title("Something else".to_owned()),
                    EpicChange::State(StateKind::Done),
                ],
            )
            .unwrap();
            assert_eq!(
                skipped,
                vec![
                    Skipped {
                        field: EpicField::Title,
                        reason: "A person set the title by hand, so it is not changed \
                                 automatically."
                            .to_owned(),
                    },
                    Skipped {
                        field: EpicField::State,
                        reason: "A person set the state by hand, so it is not changed \
                                 automatically."
                            .to_owned(),
                    },
                ]
            );
            assert_eq!(epic, before);
        }

        // A field nobody holds is changed, and is still not held after.
        let skipped = change(
            &mut epic,
            &Source::Machine,
            19,
            vec![
                EpicChange::Title("Something else".to_owned()),
                EpicChange::Category(Some(category("pqai"))),
                EpicChange::Summary(Some("Grouped from its issues.".to_owned())),
            ],
        )
        .unwrap();
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].field, EpicField::Title);
        assert_eq!(epic.title, "Post-quantum keys");
        assert_eq!(epic.category, Some(category("pqai")));
        assert_eq!(epic.summary.as_deref(), Some("Grouped from its issues."));
        assert!(!epic.held.category && !epic.held.summary);
        assert_eq!(epic.version, before.version + 1);

        // A person then sets the category: now it is held.
        change(
            &mut epic,
            &person("ana"),
            20,
            vec![EpicChange::Category(None)],
        )
        .unwrap();
        assert!(epic.held.category);
        let skipped = change(
            &mut epic,
            &Source::Machine,
            21,
            vec![EpicChange::Category(Some(category("pqai")))],
        )
        .unwrap();
        assert_eq!(skipped[0].field, EpicField::Category);
        assert_eq!(epic.category, None);
    }

    #[test]
    fn should_hold_the_project_and_the_github_issue_a_person_set() {
        let mut epic = imported(1, 7005);
        // Nobody holds them yet: the machine may set the project, and it
        // is still not held after.
        change(
            &mut epic,
            &Source::Machine,
            18,
            vec![EpicChange::Project(Some(repo("dashpay/grovedb")))],
        )
        .unwrap();
        assert_eq!(epic.project, Some(repo("dashpay/grovedb")));
        assert!(!epic.held.project && !epic.holds(EpicField::Project));

        // Sam says it is about no one repository, and is another issue.
        change(
            &mut epic,
            &person("sam"),
            18,
            vec![
                EpicChange::Project(None),
                EpicChange::Anchor(Some(issue_ref(7010))),
            ],
        )
        .unwrap();
        assert!(epic.held.project && epic.held.anchor);
        assert!(epic.holds(EpicField::Project) && epic.holds(EpicField::Anchor));
        // What belongs to it is never held as a whole.
        assert!(!epic.holds(EpicField::Items));

        let before = epic.clone();
        for by in [Source::Import, Source::Machine] {
            let skipped = change(
                &mut epic,
                &by,
                19,
                vec![
                    EpicChange::Project(Some(repo("dashpay/platform"))),
                    EpicChange::Anchor(None),
                ],
            )
            .unwrap();
            assert_eq!(
                skipped,
                vec![
                    Skipped {
                        field: EpicField::Project,
                        reason: "A person set the project by hand, so it is not changed \
                                 automatically."
                            .to_owned(),
                    },
                    Skipped {
                        field: EpicField::Anchor,
                        reason: "A person set the GitHub issue by hand, so it is not changed \
                                 automatically."
                            .to_owned(),
                    },
                ]
            );
            assert_eq!(epic, before);
        }
        // Another person may still change them.
        change(
            &mut epic,
            &person("ana"),
            20,
            vec![EpicChange::Anchor(None)],
        )
        .unwrap();
        assert_eq!(epic.anchor, None);
    }

    #[test]
    fn should_refuse_a_change_made_against_another_version() {
        let mut epic = epic(1, "sam");
        let error = epic
            .apply(
                vec![EpicChange::Title("Later".to_owned())],
                &person("ana"),
                7,
                noon(2026, 12, 18),
            )
            .unwrap_err();
        assert_eq!(
            error,
            EpicError::VersionConflict {
                expected: 7,
                actual: 1
            }
        );
        assert_eq!(
            error.to_string(),
            "the epic has changed since it was read: it is at version 1, not 7"
        );
        assert_eq!(
            epic.join(issue(1), &person("ana"), 7, noon(2026, 12, 18)),
            Err(EpicError::VersionConflict {
                expected: 7,
                actual: 1
            })
        );
        assert_eq!(
            epic.leave(&issue(1), &person("ana"), 7, noon(2026, 12, 18)),
            Err(EpicError::VersionConflict {
                expected: 7,
                actual: 1
            })
        );
        assert_eq!(epic.title, "Segwit");
    }

    #[test]
    fn should_refuse_changes_that_leave_a_bad_epic_and_name_every_problem() {
        let mut epic = epic(1, "sam");
        let before = epic.clone();
        let error = change(
            &mut epic,
            &person("sam"),
            18,
            vec![
                EpicChange::Title("x".repeat(MAX_EPIC_TITLE_CHARS + 1)),
                EpicChange::Summary(Some("x".repeat(2_001))),
                EpicChange::Anchor(Some(issue_ref(0))),
            ],
        )
        .unwrap_err();
        let EpicError::Invalid(problems) = error else {
            panic!("expected problems, got {error:?}");
        };
        let fields: Vec<&str> = problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, ["title", "summary", "anchor.number"]);
        assert_eq!(epic, before);

        let nothing = change(&mut epic, &person("sam"), 18, Vec::new()).unwrap_err();
        assert_eq!(
            nothing,
            EpicError::Invalid(vec![Problem::new("changes", "There is nothing to change.")])
        );
    }

    #[test]
    fn should_join_items_of_every_kind_and_say_who_joined_each() {
        let mut epic = imported(1, 7005);
        let sam = person("sam");
        let items = [
            issue(7100),
            pull_request(6101),
            Item::Decision {
                decision: DecisionId::service(5),
            },
            Item::Question {
                question: QuestionId::numbered(3),
            },
            Item::Expectation {
                expectation: ExpectationId::numbered(7),
            },
        ];
        for item in &items {
            assert_eq!(join(&mut epic, &sam, item.clone()), Ok(None));
        }
        assert_eq!(join(&mut epic, &Source::Machine, issue(7101)), Ok(None));
        assert_eq!(join(&mut epic, &Source::Import, issue(7102)), Ok(None));
        assert_eq!(epic.items.len(), 7);
        assert_eq!(epic.version, 8);
        assert_eq!(epic.items[0].by, sam);
        assert_eq!(epic.items[0].at, noon(2026, 12, 18));
        assert_eq!(epic.items[5].by, Source::Machine);
        assert_eq!(epic.items[6].by, Source::Import);
        for item in &items {
            assert!(epic.has(item));
        }

        // No item twice, whoever asks, and whatever the case of the name.
        let shouted = Item::Issue {
            repo: repo("DashPay/Platform"),
            number: 7100,
        };
        let error = join(&mut epic, &Source::Machine, shouted).unwrap_err();
        assert_eq!(
            error.to_string(),
            "issue DashPay/Platform#7100 is already in this epic"
        );
        assert!(matches!(error, EpicError::AlreadyJoined { .. }));
        assert_eq!(epic.version, 8);
    }

    #[test]
    fn should_refuse_a_number_of_zero_and_the_epics_own_issue() {
        let mut epic = imported(1, 7005);
        let error = join(&mut epic, &person("sam"), pull_request(0)).unwrap_err();
        assert_eq!(
            error,
            EpicError::Invalid(vec![Problem::new(
                "item.number",
                "The number must be above zero."
            )])
        );
        let error = join(&mut epic, &person("sam"), issue(7005)).unwrap_err();
        assert_eq!(
            error,
            EpicError::Invalid(vec![Problem::new(
                "item",
                "Issue dashpay/platform#7005 is the epic itself, so it cannot also belong to it."
            )])
        );
        assert!(epic.items.is_empty());
        assert_eq!(epic.version, 1);
    }

    #[test]
    fn should_remember_what_a_person_took_out_and_keep_the_machine_from_joining_it_again() {
        let mut epic = imported(1, 7005);
        let sam = person("sam");
        join(&mut epic, &Source::Machine, issue(7100)).unwrap();
        join(&mut epic, &Source::Machine, issue(7101)).unwrap();

        // Only a person takes something out: asked by the machine or the
        // import it is skipped, and nothing has changed.
        let before = epic.clone();
        for by in [Source::Machine, Source::Import] {
            let skipped = leave(&mut epic, &by, &issue(7101)).unwrap().unwrap();
            assert_eq!(skipped.field, EpicField::Items);
            assert_eq!(
                skipped.reason,
                "Only a person takes something out of an epic, so the issue \
                 dashpay/platform#7101 stays."
            );
        }
        assert_eq!(epic, before);
        assert!(epic.has(&issue(7101)) && epic.left_out.is_empty());

        // Taken out by a person: remembered, and skipped for the machine
        // and the import from then on.
        leave(&mut epic, &sam, &issue(7100)).unwrap();
        assert_eq!(epic.left_out, vec![issue(7100)]);
        assert!(!epic.has(&issue(7100)));
        assert_eq!(epic.updated_at, noon(2026, 12, 19));
        let version = epic.version;
        for by in [Source::Machine, Source::Import] {
            let skipped = join(&mut epic, &by, issue(7100)).unwrap().unwrap();
            assert_eq!(skipped.field, EpicField::Items);
            assert_eq!(
                skipped.reason,
                "A person took the issue dashpay/platform#7100 out of this epic, so it is not \
                 joined again automatically."
            );
        }
        assert!(!epic.has(&issue(7100)));
        assert_eq!(epic.version, version);

        // A person may join it again, and that forgets it was taken out.
        assert_eq!(join(&mut epic, &person("ana"), issue(7100)), Ok(None));
        assert!(epic.left_out.is_empty());
        assert_eq!(epic.items.last().unwrap().by, person("ana"));

        // Something that is not there cannot be taken out.
        let error = leave(&mut epic, &sam, &pull_request(9)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "pull request dashpay/platform#9 is not in this epic"
        );
    }

    #[test]
    fn should_keep_an_issue_in_one_epic_and_let_a_person_move_it() {
        let sam = person("sam");
        let mut epics = vec![imported(1, 7005), imported(2, 7006)];
        let first = id(1);
        let second = id(2);
        let joined = join_among(
            &mut epics,
            &first,
            issue(7100),
            &sam,
            1,
            false,
            noon(2026, 12, 18),
        )
        .unwrap();
        assert_eq!(joined, Joined::default());
        assert!(epics[0].has(&issue(7100)));

        // In R-1 already: refused for R-2, by anyone, and the refusal
        // names R-1. Nothing has changed.
        let before = epics.clone();
        for (by, move_here) in [
            (&sam, false),
            (&Source::Machine, false),
            (&Source::Machine, true),
        ] {
            let error = join_among(
                &mut epics,
                &second,
                issue(7100),
                by,
                1,
                move_here,
                noon(2026, 12, 19),
            )
            .unwrap_err();
            assert_eq!(
                error,
                EpicError::InAnotherEpic {
                    item: issue(7100),
                    other: first.clone()
                }
            );
        }
        assert_eq!(epics, before);

        // A person moves it: it leaves R-1, which remembers it, and is in
        // R-2.
        let moved = join_among(
            &mut epics,
            &second,
            issue(7100),
            &sam,
            1,
            true,
            noon(2026, 12, 19),
        )
        .unwrap();
        assert_eq!(moved.moved_from, Some(first.clone()));
        assert_eq!(moved.skipped, None);
        assert!(!epics[0].has(&issue(7100)));
        assert_eq!(epics[0].left_out, vec![issue(7100)]);
        assert_eq!(epics[0].version, 3);
        assert!(epics[1].has(&issue(7100)));
        assert_eq!(epics[1].version, 2);

        // `move` with nothing to move is a plain join.
        let plain = join_among(
            &mut epics,
            &second,
            pull_request(6101),
            &sam,
            2,
            true,
            noon(2026, 12, 19),
        )
        .unwrap();
        assert_eq!(plain, Joined::default());
    }

    #[test]
    fn should_let_a_decision_be_in_several_epics() {
        let sam = person("sam");
        let decision = Item::Decision {
            decision: DecisionId::service(5),
        };
        let mut epics = vec![epic(1, "sam"), epic(2, "sam")];
        for number in [1, 2] {
            let joined = join_among(
                &mut epics,
                &id(number),
                decision.clone(),
                &sam,
                1,
                false,
                noon(2026, 12, 18),
            )
            .unwrap();
            assert_eq!(joined.moved_from, None);
        }
        assert!(epics[0].has(&decision) && epics[1].has(&decision));
    }

    #[test]
    fn should_change_no_epic_when_a_join_among_them_is_refused_or_skipped() {
        let sam = person("sam");
        let mut epics = vec![imported(1, 7005), imported(2, 7006)];
        join_among(
            &mut epics,
            &id(1),
            issue(7100),
            &sam,
            1,
            false,
            noon(2026, 12, 18),
        )
        .unwrap();
        let before = epics.clone();
        // The wrong version of the epic it is moved to: the other one
        // keeps it.
        let error = join_among(
            &mut epics,
            &id(2),
            issue(7100),
            &sam,
            9,
            true,
            noon(2026, 12, 19),
        )
        .unwrap_err();
        assert!(matches!(error, EpicError::VersionConflict { .. }));
        // An epic that does not exist.
        let error = join_among(
            &mut epics,
            &id(9),
            issue(7100),
            &sam,
            1,
            true,
            noon(2026, 12, 19),
        )
        .unwrap_err();
        assert_eq!(error, EpicError::NoSuchEpic(id(9)));
        assert_eq!(error.to_string(), "there is no epic R-9");
        assert_eq!(epics, before);

        // Sam takes it out of R-1. The machine's join to R-1 is then
        // skipped, and no epic changes.
        let version = epics[0].version;
        epics[0]
            .leave(&issue(7100), &sam, version, noon(2026, 12, 19))
            .unwrap();
        let before = epics.clone();
        let version = epics[0].version;
        let joined = join_among(
            &mut epics,
            &id(1),
            issue(7100),
            &Source::Machine,
            version,
            false,
            noon(2026, 12, 20),
        )
        .unwrap();
        assert!(joined.skipped.is_some());
        assert_eq!(epics, before);
    }

    #[test]
    fn should_keep_at_most_five_hundred_items_and_never_forget_one_a_person_took_out() {
        let mut epic = imported(1, 7005);
        let machine = Source::Machine;
        for number in 1..=MAX_EPIC_ITEMS as u64 {
            join(&mut epic, &machine, issue(10_000 + number)).unwrap();
        }
        let error = join(&mut epic, &person("sam"), issue(1)).unwrap_err();
        assert_eq!(
            error,
            EpicError::Invalid(vec![Problem::new(
                "item",
                "This epic already has 500 items. Take one out, or make another epic."
            )])
        );
        // A person takes every one out: all five hundred are remembered.
        for number in 1..=MAX_EPIC_ITEMS as u64 {
            leave(&mut epic, &person("sam"), &issue(10_000 + number)).unwrap();
        }
        assert_eq!(epic.left_out.len(), MAX_EPIC_LEFT_OUT);
        // One more cannot be remembered, so a person's taking it out is
        // refused: none of the five hundred is forgotten to make room.
        join(&mut epic, &machine, issue(1)).unwrap();
        let before = epic.clone();
        let error = leave(&mut epic, &person("sam"), &issue(1)).unwrap_err();
        assert_eq!(
            error,
            EpicError::Invalid(vec![Problem::new(
                "item",
                "This epic already remembers 500 items that people took out of it, which is the \
                 most. It cannot remember one more, so the issue dashpay/platform#1 stays."
            )])
        );
        assert_eq!(epic, before);
        assert!(epic.left_out.contains(&issue(10_001)));
        // The machine takes nothing out, so it is no way around that.
        assert!(leave(&mut epic, &machine, &issue(1)).unwrap().is_some());
        assert_eq!(epic, before);
        // A person joining one they took out forgets it, which makes room.
        join(&mut epic, &person("sam"), issue(10_001)).unwrap();
        leave(&mut epic, &person("sam"), &issue(10_001)).unwrap();
        assert_eq!(epic.left_out.len(), MAX_EPIC_LEFT_OUT);
        assert!(epic.problems().is_empty());
    }

    #[test]
    fn should_note_what_an_app_saw_without_raising_the_version() {
        let mut epic = imported(1, 7005);
        let first = epic.observed.clone().unwrap();

        // The same sight again, later: nothing changes, not even the time.
        let mut again = first.clone();
        again.observed_at = noon(2026, 12, 20);
        assert!(!epic.see(again));
        assert_eq!(epic.observed.as_ref(), Some(&first));

        // More sub-issues done: news, and still version 1.
        let mut progress = first.clone();
        progress.sub_issues = Some(SubIssues { total: 8, done: 5 });
        progress.observed_at = noon(2026, 12, 21);
        assert!(epic.see(progress.clone()));
        assert_eq!(epic.observed.as_ref(), Some(&progress));
        assert_eq!(epic.version, 1);
        assert_eq!(epic.updated_at, noon(2026, 12, 17));

        // An older sight is ignored.
        assert!(!epic.see(first));
        assert_eq!(epic.observed.as_ref(), Some(&progress));

        // The issue's title changed on GitHub: seen, and the epic's own
        // title stays. Once made, the epic is its own record.
        let mut renamed = progress.clone();
        renamed.title = "Epic: PQ identity keys".to_owned();
        renamed.observed_at = noon(2026, 12, 23);
        assert!(epic.see(renamed));
        assert_eq!(epic.title, "Epic: post-quantum identity keys");
        assert_eq!(epic.version, 1);
    }

    #[test]
    fn should_keep_an_epic_open_when_its_issue_closes_on_github() {
        let closed = |day| {
            let mut sight = seen(7005, "Epic: post-quantum identity keys", false);
            sight.observed_at = noon(2026, 12, day);
            sight
        };
        // Seen closed: noted, so a screen can say so, and the epic stays
        // open at the same version. Only a person marks it done.
        let mut epic = imported(1, 7005);
        assert!(epic.see(closed(20)));
        assert_eq!(epic.state, EpicState::Open);
        assert!(!epic.observed.as_ref().unwrap().open);
        assert_eq!(epic.version, 1);
        assert!(!epic.see(closed(21)));

        // A person marks it done: that is the only way.
        epic.apply(
            vec![EpicChange::State(StateKind::Done)],
            &person("sam"),
            1,
            noon(2026, 12, 22),
        )
        .unwrap();
        assert_eq!(epic.state.kind(), StateKind::Done);
    }

    #[test]
    fn should_note_what_an_app_saw_of_an_item_and_never_change_the_epic_for_it() {
        let mut epic = imported(1, 7005);
        for item in [issue(7100), pull_request(6101)] {
            let version = epic.version;
            epic.join(item, &Source::Machine, version, noon(2026, 12, 17))
                .unwrap();
        }
        let version = epic.version;
        let open = sighting("Hybrid signer", GithubState::Open, 18);
        assert!(epic.see_item(&pull_request(6101), open.clone()));
        assert_eq!(epic.items[1].seen.as_ref(), Some(&open));
        assert_eq!(epic.version, version);
        assert_eq!(epic.items[0].seen, None);

        // The same again later keeps the time first seen; an older one is
        // ignored.
        let mut later = open.clone();
        later.observed_at = noon(2026, 12, 20);
        assert!(!epic.see_item(&pull_request(6101), later));
        assert_eq!(epic.items[1].seen.as_ref(), Some(&open));
        let merged = sighting("Hybrid signer", GithubState::Merged, 21);
        assert!(epic.see_item(&pull_request(6101), merged.clone()));
        assert!(!epic.see_item(&pull_request(6101), open));
        assert_eq!(epic.items[1].seen.as_ref(), Some(&merged));

        // Every item merged or closed: the epic is still open.
        assert!(epic.see_item(&issue(7100), sighting("Signer", GithubState::Completed, 21)));
        assert_eq!(epic.state, EpicState::Open);
        assert_eq!(epic.version, version);

        // Nothing is noted for what is not in it, or is not on GitHub.
        assert!(!epic.see_item(&issue(9999), sighting("Elsewhere", GithubState::Open, 21)));
        let decision = Item::Decision {
            decision: DecisionId::service(5),
        };
        assert!(!epic.see_item(&decision, sighting("D", GithubState::Open, 21)));
        assert!(epic.problems().is_empty());
    }

    #[test]
    fn should_move_what_was_seen_of_an_item_with_it() {
        let sam = person("sam");
        let mut epics = vec![imported(1, 7005), imported(2, 7006)];
        join_among(
            &mut epics,
            &id(1),
            pull_request(6101),
            &sam,
            1,
            false,
            noon(2026, 12, 18),
        )
        .unwrap();
        let merged = sighting("Hybrid signer", GithubState::Merged, 19);
        epics[0].see_item(&pull_request(6101), merged.clone());
        join_among(
            &mut epics,
            &id(2),
            pull_request(6101),
            &sam,
            1,
            true,
            noon(2026, 12, 20),
        )
        .unwrap();
        assert_eq!(epics[1].items[0].seen.as_ref(), Some(&merged));
        assert!(!epics[0].has(&pull_request(6101)));
    }

    #[test]
    fn should_set_the_areas_a_person_chose_and_hold_them_from_the_machine() {
        let mut epic = imported(1, 7005);
        // Nobody holds them: the machine may set them, and holds nothing.
        change(
            &mut epic,
            &Source::Machine,
            18,
            vec![EpicChange::Areas(vec![Area::Platform])],
        )
        .unwrap();
        assert_eq!(epic.areas, vec![Area::Platform]);
        assert!(!epic.held.areas);
        assert_eq!(epic.version, 2);

        // A person sets them, as a set in the listed order: held.
        change(
            &mut epic,
            &person("sam"),
            19,
            vec![EpicChange::Areas(vec![
                Area::Core,
                Area::Mobile,
                Area::Core,
            ])],
        )
        .unwrap();
        assert_eq!(epic.areas, vec![Area::Mobile, Area::Core]);
        assert!(epic.held.areas && epic.holds(EpicField::Areas));
        assert_eq!(
            epic.effective_areas(),
            (vec![Area::Mobile, Area::Core], false)
        );
        let skipped = change(
            &mut epic,
            &Source::Machine,
            20,
            vec![EpicChange::Areas(vec![Area::Platform])],
        )
        .unwrap();
        assert_eq!(
            skipped,
            vec![Skipped {
                field: EpicField::Areas,
                reason: "A person set the areas by hand, so it is not changed automatically."
                    .to_owned(),
            }]
        );

        // A person says none: guessed from its project again, and still
        // held.
        change(
            &mut epic,
            &person("ana"),
            21,
            vec![EpicChange::Areas(Vec::new())],
        )
        .unwrap();
        assert!(epic.areas.is_empty() && epic.held.areas);
        assert_eq!(epic.effective_areas(), (vec![Area::Platform], true));
        assert_eq!(
            serde_json::to_value(EpicChange::Areas(vec![Area::Mobile])).unwrap(),
            serde_json::json!({"field": "areas", "value": ["mobile"]})
        );
    }

    #[test]
    fn should_set_the_version_a_person_chose_and_guess_it_from_the_milestone_otherwise() {
        // Imported from an issue in the milestone v5.2 of dashpay/platform.
        let mut epic = imported(1, 7005);
        assert_eq!(epic.release, None);
        assert_eq!(
            epic.effective_release(),
            (Some("Platform v5.2".to_owned()), true)
        );

        // A person sets it, kept with one space between its words: held.
        change(
            &mut epic,
            &person("sam"),
            18,
            vec![EpicChange::Release(Some("  Platform   v5.3.0 ".to_owned()))],
        )
        .unwrap();
        assert_eq!(epic.release.as_deref(), Some("Platform v5.3.0"));
        assert!(epic.held.release && epic.holds(EpicField::Release));
        assert_eq!(
            epic.effective_release(),
            (Some("Platform v5.3.0".to_owned()), false)
        );
        let skipped = change(
            &mut epic,
            &Source::Machine,
            19,
            vec![EpicChange::Release(Some("Platform v6".to_owned()))],
        )
        .unwrap();
        assert_eq!(
            skipped,
            vec![Skipped {
                field: EpicField::Release,
                reason: "A person set the version by hand, so it is not changed automatically."
                    .to_owned(),
            }]
        );

        // One that is too long is refused, and nothing changes.
        let refused = change(
            &mut epic,
            &person("sam"),
            20,
            vec![EpicChange::Release(Some("v".repeat(61)))],
        );
        let Err(EpicError::Invalid(problems)) = refused else {
            panic!("expected a refusal, got {refused:?}");
        };
        assert_eq!(problems[0].field, "release");
        assert_eq!(epic.release.as_deref(), Some("Platform v5.3.0"));

        // A person says none (nothing but spaces is none too): guessed
        // from the milestone again, and still held.
        change(
            &mut epic,
            &person("ana"),
            21,
            vec![EpicChange::Release(Some("  ".to_owned()))],
        )
        .unwrap();
        assert!(epic.release.is_none() && epic.held.release);
        assert_eq!(
            epic.effective_release(),
            (Some("Platform v5.2".to_owned()), true)
        );

        // No GitHub issue, or one in no milestone: no version at all.
        assert_eq!(
            super::super::testing::epic(2, "sam").effective_release(),
            (None, false)
        );
        let mut unplanned = imported(3, 7006);
        let mut later = super::super::testing::seen(7006, "Epic: backups", true);
        later.milestone = None;
        assert!(unplanned.see(later));
        assert_eq!(unplanned.effective_release(), (None, false));

        assert_eq!(
            serde_json::to_value(EpicChange::Release(Some("Core v24".to_owned()))).unwrap(),
            serde_json::json!({"field": "release", "value": "Core v24"})
        );
        assert_eq!(
            serde_json::from_str::<EpicChange>(r#"{"field":"release","value":null}"#).unwrap(),
            EpicChange::Release(None)
        );
        assert_eq!(EpicField::Release.label(), "the version");
    }

    #[test]
    fn should_leave_its_category_when_the_category_is_removed() {
        let mut epic = epic(1, "sam");
        change(
            &mut epic,
            &person("sam"),
            18,
            vec![EpicChange::Category(Some(category("pqai")))],
        )
        .unwrap();
        assert!(epic.held.category);
        assert!(!epic.category_removed(&category("core"), noon(2026, 12, 19)));
        assert_eq!(epic.version, 2);
        assert!(epic.category_removed(&category("pqai"), noon(2026, 12, 19)));
        assert_eq!(epic.category, None);
        assert!(!epic.held.category);
        assert_eq!(epic.version, 3);
        assert_eq!(epic.updated_at, noon(2026, 12, 19));
    }

    #[test]
    fn should_write_a_change_as_its_field_and_value() {
        let changes = vec![
            EpicChange::Title("Segwit".to_owned()),
            EpicChange::Category(None),
            EpicChange::Anchor(Some(issue_ref(7005))),
            EpicChange::State(StateKind::Done),
        ];
        assert_eq!(
            serde_json::to_value(&changes).unwrap(),
            serde_json::json!([
                {"field": "title", "value": "Segwit"},
                {"field": "category", "value": null},
                {"field": "anchor", "value": {"repo": "dashpay/platform", "number": 7005}},
                {"field": "state", "value": "done"}
            ])
        );
        let read: Vec<EpicChange> = serde_json::from_str(
            r#"[{"field":"summary","value":null},{"field":"project","value":"dashpay/platform"}]"#,
        )
        .unwrap();
        assert_eq!(
            read,
            vec![
                EpicChange::Summary(None),
                EpicChange::Project(Some(repo("dashpay/platform")))
            ]
        );
        assert_eq!(EpicField::Anchor.label(), "the GitHub issue");
        assert_eq!(EpicChange::State(StateKind::Open).field(), EpicField::State);
    }
}
