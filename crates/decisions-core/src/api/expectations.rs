//! Calls about expectations and the teams they can be of.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::expectation::{Expectation, Move, MoveKind, NewExpectation, Standing, Team, Tree};
use crate::ids::{ExpectationId, IdempotencyKey, Login, TeamName, ThreadId};

/// An expectation with what is worked out about it for the caller: how it
/// is doing, what it waits on and what the caller can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectationView {
    /// The record.
    pub expectation: Expectation,
    /// How it is doing today, its sub-expectations taken into account.
    pub standing: Standing,
    /// By how many days it is or was late, when it is.
    pub days_late: Option<i64>,
    /// Whose answer it waits on, when it waits on one.
    pub waits_on: Option<Login>,
    /// True when it has waited on that answer for too long.
    pub response_overdue: bool,
    /// True when it belongs at the very top of what needs the caller,
    /// above every decision.
    pub critical_for_me: bool,
    /// Its sub-expectations, soonest date first.
    pub sub_expectations: Vec<ExpectationId>,
    /// The moves the caller can make now, in the order to offer them.
    pub moves: Vec<MoveKind>,
}

impl ExpectationView {
    /// The view of `expectation` for `viewer` at `now`, within `tree`.
    pub fn of(
        expectation: &Expectation,
        tree: &Tree<'_>,
        viewer: &Login,
        now: DateTime<Utc>,
    ) -> Self {
        let today = now.date_naive();
        Self {
            standing: tree
                .standing(&expectation.id, today)
                .unwrap_or_else(|| expectation.standing(today)),
            days_late: expectation.days_late(today),
            waits_on: expectation.waits_on().cloned(),
            response_overdue: expectation.response_overdue(now),
            critical_for_me: expectation.is_critical_for(viewer, now),
            sub_expectations: tree
                .children(&expectation.id)
                .iter()
                .map(|child| child.id.clone())
                .collect(),
            moves: expectation.moves_for(viewer, now),
            expectation: expectation.clone(),
        }
    }
}

/// Files an expectation. The caller is who expects it. When the call
/// comes from an agent's device, the expectation is set in that person's
/// name and marked as set by an agent ([`crate::expectation::SetByAgent`]),
/// and it counts against the agents' day
/// ([`crate::agent::check_expectation_budget`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileExpectationRequest {
    /// Made up once per filing and sent again with every retry, so a
    /// filing sent twice makes one expectation.
    pub key: IdempotencyKey,
    /// What is expected, of whom and by when.
    pub expectation: NewExpectation,
    /// The T3 Code thread that sets it for the caller, when an agent does.
    /// It is kept only for a call from an agent's device: a person's own
    /// device sets nothing through a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

/// The answer to filing an expectation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileExpectationResponse {
    /// The expectation, or the one this key filed before.
    pub expectation: ExpectationView,
    /// True when this key had already filed it.
    pub already_existed: bool,
}

/// Which expectations to list. Sent as a query string. Answers with a
/// [`crate::api::Page`] of [`ExpectationView`], newest first. Everyone
/// signed in can read every expectation: a commitment between two people
/// is the team's to see.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListExpectationsQuery {
    /// Only those this person expects, or that are expected of them.
    pub involves: Option<Login>,
    /// Only those that wait on this person's answer.
    pub waits_on: Option<Login>,
    /// Only those expected of this team.
    pub team: Option<TeamName>,
    /// Only the sub-expectations of this one.
    pub parent: Option<ExpectationId>,
    /// Open ones when not given.
    pub show: Option<ExpectationFilter>,
    /// Where the page starts: the `nextCursor` of the page before.
    pub cursor: Option<String>,
    /// How many rows to return.
    pub limit: Option<u32>,
}

/// Which expectations a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExpectationFilter {
    /// Those still between the two: asked for, being answered, agreed or
    /// reported done.
    #[default]
    Open,
    /// Those that are over: met, not met, declined or withdrawn.
    Closed,
    /// All of them.
    All,
}

impl ExpectationFilter {
    /// True when `expectation` passes the filter.
    pub fn allows(self, expectation: &Expectation) -> bool {
        match self {
            ExpectationFilter::Open => expectation.is_open(),
            ExpectationFilter::Closed => !expectation.is_open(),
            ExpectationFilter::All => true,
        }
    }
}

impl ListExpectationsQuery {
    /// True when `expectation` is one the query asks for.
    pub fn allows(&self, expectation: &Expectation) -> bool {
        self.show.unwrap_or_default().allows(expectation)
            && self.involves.as_ref().is_none_or(|who| {
                &expectation.expected_by == who || expectation.expected_of.answers() == who
            })
            && self
                .waits_on
                .as_ref()
                .is_none_or(|who| expectation.waits_on() == Some(who))
            && self
                .team
                .as_ref()
                .is_none_or(|team| expectation.expected_of.team() == Some(team))
            && self
                .parent
                .as_ref()
                .is_none_or(|parent| expectation.parent.as_ref() == Some(parent))
    }
}

/// Makes one move on an expectation. In JSON the move's own fields sit
/// beside `version`: `{"version":3,"move":"counter","due":"2027-01-20"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveExpectationRequest {
    /// The version of the expectation the move was made against.
    pub version: u64,
    /// The T3 Code thread that makes the move for the caller, when an agent
    /// does. It is kept only for a call from an agent's device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The move.
    #[serde(flatten)]
    pub movement: Move,
}

/// One expectation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectationResponse {
    /// The expectation as it is now.
    pub expectation: ExpectationView,
}

/// The teams of the register.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamsResponse {
    /// Every team, by name.
    pub teams: Vec<Team>,
}

/// Creates a team, or replaces what it holds. The name is in the path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutTeamRequest {
    /// Its name as people write it, such as "Mobile".
    pub title: String,
    /// Who answers for the team when something is expected of it.
    pub lead: Login,
    /// The other people on it.
    #[serde(default)]
    pub members: Vec<Login>,
}

/// One team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamResponse {
    /// The team as it is now.
    pub team: Team,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::expectation::testing::{day, expectation, noon, sub};
    use crate::expectation::{MoveContext, State};
    use crate::testing::login;

    #[test]
    fn should_read_a_move_with_its_fields_beside_the_version() {
        let request: MoveExpectationRequest =
            serde_json::from_str(r#"{"version":3,"move":"counter","due":"2027-01-20"}"#).unwrap();
        let wire = r#"{"version":1,"thread":"thr_1","move":"agree"}"#;
        let marked: MoveExpectationRequest = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::to_string(&marked).unwrap(), wire);
        assert_eq!(request.thread, None);
        assert_eq!(request.version, 3);
        assert_eq!(
            request.movement,
            Move::Counter {
                due: day(2027, 1, 20),
                reason: None
            }
        );
        assert_eq!(
            serde_json::to_string(&MoveExpectationRequest {
                thread: None,
                version: 1,
                movement: Move::Agree
            })
            .unwrap(),
            r#"{"version":1,"move":"agree"}"#
        );
    }

    #[test]
    fn should_filter_a_list_by_who_is_involved_and_who_it_waits_on() {
        let mut top = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let child = sub(&top, 2, "berenice", day(2027, 1, 6));
        let who = |name: &str| ListExpectationsQuery {
            involves: Some(login(name)),
            ..Default::default()
        };
        assert!(who("sam").allows(&top));
        assert!(who("Bruno").allows(&top));
        assert!(!who("berenice").allows(&top));
        assert!(who("bruno").allows(&child));

        let waiting = |name: &str| ListExpectationsQuery {
            waits_on: Some(login(name)),
            ..Default::default()
        };
        assert!(waiting("bruno").allows(&top));
        assert!(!waiting("sam").allows(&top));

        let under = ListExpectationsQuery {
            parent: Some(top.id.clone()),
            ..Default::default()
        };
        assert!(under.allows(&child));
        assert!(!under.allows(&top));

        top.state = State::Withdrawn;
        assert!(!ListExpectationsQuery::default().allows(&top));
        let closed = ListExpectationsQuery {
            show: Some(ExpectationFilter::Closed),
            ..Default::default()
        };
        assert!(closed.allows(&top));
        assert!(!closed.allows(&child));
    }

    #[test]
    fn should_say_what_the_viewer_can_do_and_how_it_stands() {
        let mut top = expectation(1, "sam", "bruno", day(2027, 1, 15));
        let version = top.version;
        top.apply(
            Move::Agree,
            &login("bruno"),
            version,
            &MoveContext::default(),
            noon(2026, 12, 18),
        )
        .unwrap();
        let late = sub(&top, 2, "berenice", day(2026, 12, 20));
        let all = vec![top.clone(), late];
        let tree = Tree::new(&all);
        let now = noon(2026, 12, 22);

        let for_brian = ExpectationView::of(&top, &tree, &login("bruno"), now);
        assert_eq!(for_brian.standing, Standing::AtRisk);
        assert_eq!(for_brian.sub_expectations, [all[1].id.clone()]);
        assert_eq!(for_brian.waits_on, None);
        assert!(!for_brian.critical_for_me);
        assert_eq!(
            for_brian.moves,
            [MoveKind::Counter, MoveKind::Deliver, MoveKind::Explain]
        );

        let sub_for_bartek = ExpectationView::of(&all[1], &tree, &login("berenice"), now);
        assert_eq!(sub_for_bartek.standing, Standing::Unanswered);
        assert_eq!(sub_for_bartek.waits_on, Some(login("berenice")));
        assert!(sub_for_bartek.response_overdue);
        assert!(sub_for_bartek.critical_for_me);

        let json = serde_json::to_value(&for_brian).unwrap();
        assert_eq!(json["standing"], "atRisk");
        assert_eq!(json["criticalForMe"], false);
        assert_eq!(json["subExpectations"][0], "E-2");
    }
}
