//! The calls of the contract, mounted from [`decisions_core::port`].
//!
//! Each call is one line of the table at the bottom: the endpoint type and
//! the engine method it runs. The route, the method and the request and
//! response types all come from the endpoint, so the service cannot serve
//! a call at another path or with another body than the contract says. A
//! test compares what is mounted with [`decisions_core::port::ENDPOINTS`].

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Request, State};
use axum::handler::Handler;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, on};
use chrono::{DateTime, Utc};
use decisions_core::api::{ApiError, HealthResponse};
use decisions_core::ids::{
    ActionId, CategoryName, DecisionId, DeviceId, DraftId, EpicId, ExpectationId, GroupingRunId,
    JobId, LinkId, Login, MeetingDraftId, MeetingId, OptionId, QuestionId, RoadmapRunId, TeamName,
};
use decisions_core::port::{self, Carries, Endpoint, Method};
use decisions_register::{Caller, Register};

use crate::app::{AppState, now, read_body, refuse};
use crate::{feed, stream};

/// One call as it is mounted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mounted {
    /// The call's name.
    pub name: &'static str,
    /// Its method.
    pub method: Method,
    /// Its path template.
    pub route: &'static str,
}

/// Which rate limit a call counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    /// Decisions, expectations and questions filed, and epics made.
    Filing,
    /// Inbox drafts filed.
    Draft,
}

/// The ids of a path, read back from its segments.
pub trait FromSegments: Sized {
    /// Parses the segments that fill a route's placeholders, in order.
    fn from_segments(segments: &[&str]) -> Result<Self, ApiError>;
}

impl FromSegments for () {
    fn from_segments(_: &[&str]) -> Result<Self, ApiError> {
        Ok(())
    }
}

fn segment<'a>(segments: &[&'a str], index: usize) -> Result<&'a str, ApiError> {
    segments
        .get(index)
        .copied()
        .ok_or_else(|| ApiError::not_found("such call"))
}

macro_rules! from_segment {
    ($($id:ty),* $(,)?) => {
        $(
            impl FromSegments for $id {
                fn from_segments(segments: &[&str]) -> Result<Self, ApiError> {
                    Ok(<$id>::parse(segment(segments, 0)?)?)
                }
            }
        )*
    };
}

from_segment!(
    DecisionId,
    ActionId,
    JobId,
    DraftId,
    DeviceId,
    Login,
    ExpectationId,
    TeamName,
    QuestionId,
    EpicId,
    CategoryName,
    GroupingRunId,
    RoadmapRunId,
    MeetingId
);

impl FromSegments for (DecisionId, OptionId) {
    fn from_segments(segments: &[&str]) -> Result<Self, ApiError> {
        Ok((
            DecisionId::parse(segment(segments, 0)?)?,
            OptionId::parse(segment(segments, 1)?)?,
        ))
    }
}

impl FromSegments for (DecisionId, LinkId) {
    fn from_segments(segments: &[&str]) -> Result<Self, ApiError> {
        Ok((
            DecisionId::parse(segment(segments, 0)?)?,
            LinkId::parse(segment(segments, 1)?)?,
        ))
    }
}

impl FromSegments for (MeetingId, MeetingDraftId) {
    fn from_segments(segments: &[&str]) -> Result<Self, ApiError> {
        Ok((
            MeetingId::parse(segment(segments, 0)?)?,
            MeetingDraftId::parse(segment(segments, 1)?)?,
        ))
    }
}

/// The parts of `path` that stand where `route` has a placeholder.
fn path_segments<'a>(route: &str, path: &'a str) -> Vec<&'a str> {
    route
        .split('/')
        .zip(path.split('/'))
        .filter(|(template, _)| template.starts_with('{'))
        .map(|(_, actual)| actual)
        .collect()
}

/// A call of the contract that the service answers by running the engine.
pub trait Serve:
    Endpoint<Path: FromSegments + Send + 'static, Request: Send + 'static, Response: Send + 'static>
    + 'static
{
    /// The rate limit the call counts against, if any.
    const LIMIT: Option<Bucket> = None;

    /// Runs the call on the register.
    fn run(
        register: &Register,
        caller: &Caller,
        path: Self::Path,
        request: Self::Request,
        now: DateTime<Utc>,
    ) -> Result<Self::Response, ApiError>;
}

fn filter(method: Method) -> MethodFilter {
    match method {
        Method::Get => MethodFilter::GET,
        Method::Post => MethodFilter::POST,
        Method::Put => MethodFilter::PUT,
        Method::Patch => MethodFilter::PATCH,
        Method::Delete => MethodFilter::DELETE,
    }
}

/// Answers one call: who is calling first, then its limit, then the ids
/// in the path, then the request (the query string of a GET or DELETE, a
/// JSON body otherwise), then the engine.
async fn handle<E: Serve>(State(state): State<Arc<AppState>>, request: Request) -> Response {
    match answer::<E>(&state, request).await {
        Ok(response) => Json(response).into_response(),
        Err(error) => refuse(error),
    }
}

pub(crate) async fn answer<E: Serve>(
    state: &Arc<AppState>,
    request: Request,
) -> Result<E::Response, ApiError> {
    let (parts, body) = request.into_parts();
    let caller = state.authenticate(&parts).await?;
    if let Some(bucket) = E::LIMIT {
        state.limit(bucket, &caller)?;
    }
    let path = E::Path::from_segments(&path_segments(E::ROUTE, parts.uri.path()))?;
    let request: E::Request = match E::METHOD.carries() {
        Carries::Query => serde_urlencoded::from_str(parts.uri.query().unwrap_or(""))
            .map_err(ApiError::unreadable)?,
        Carries::Json => {
            let bytes = read_body(&parts.headers, body, state.options.body_limit).await?;
            // A call whose request has nothing that must be said may be
            // sent with no body at all.
            let json: &[u8] = if bytes.is_empty() { b"{}" } else { &bytes };
            serde_json::from_slice(json).map_err(ApiError::unreadable)?
        }
    };
    let now = now();
    state
        .run(move |register| E::run(register, &caller, path, request, now))
        .await?
}

fn mount<E: Serve>(
    router: Router<Arc<AppState>>,
    table: &mut Vec<Mounted>,
) -> Router<Arc<AppState>> {
    special::<E, _, _>(router, table, handle::<E>)
}

/// Mounts a handler at an endpoint's own method and route, and notes it.
fn special<E: Endpoint, H, T>(
    router: Router<Arc<AppState>>,
    table: &mut Vec<Mounted>,
    handler: H,
) -> Router<Arc<AppState>>
where
    H: Handler<T, Arc<AppState>>,
    T: 'static,
{
    table.push(Mounted {
        name: E::NAME,
        method: E::METHOD,
        route: E::ROUTE,
    });
    router.route(E::ROUTE, on(filter(E::METHOD), handler))
}

/// Whether the service is up. The one call that needs no sign-in, so it
/// says nothing about what the register holds.
async fn health(State(state): State<Arc<AppState>>) -> Response {
    let answer: Result<HealthResponse, ApiError> = state
        .run(|register| register.health(env!("CARGO_PKG_VERSION")))
        .await;
    match answer {
        Ok(health) => Json(HealthResponse {
            last_backup_at: state.last_backup(),
            ..health
        })
        .into_response(),
        Err(error) => refuse(error),
    }
}

/// Declares which engine method answers each call, and the function that
/// mounts them all.
macro_rules! serve {
    (
        $(
            $endpoint:ident $([$bucket:ident])? =>
                |$register:ident, $caller:ident, $path:pat, $request:pat, $now:ident| $body:expr;
        )*
    ) => {
        $(
            impl Serve for port::$endpoint {
                $(const LIMIT: Option<Bucket> = Some(Bucket::$bucket);)?

                fn run(
                    $register: &Register,
                    $caller: &Caller,
                    $path: <Self as Endpoint>::Path,
                    $request: <Self as Endpoint>::Request,
                    $now: DateTime<Utc>,
                ) -> Result<<Self as Endpoint>::Response, ApiError> {
                    $body
                }
            }
        )*

        fn mount_all(
            mut router: Router<Arc<AppState>>,
            table: &mut Vec<Mounted>,
        ) -> Router<Arc<AppState>> {
            $(router = mount::<port::$endpoint>(router, table);)*
            router
        }
    };
}

serve! {
    FileDecision [Filing] => |r, c, (), q, now| r.file_decision(c, q, now);
    FindDecisions => |r, c, (), q, now| r.find_decisions(c, q, now);
    ListDecisions => |r, c, (), q, now| r.list_decisions(c, q, now);
    ReadDecision => |r, c, id, _, now| r.read_decision(c, &id, now);
    UpdateDecision => |r, c, id, q, now| r.update_decision(c, &id, q, now);
    AddOption => |r, c, id, q, now| r.add_option(c, &id, q, now);
    EditOption => |r, c, (id, option), q, now| r.edit_option(c, &id, &option, q, now);
    RemoveOption => |r, c, (id, option), q, now| r.remove_option(c, &id, &option, q, now);
    AddLink => |r, c, id, q, now| r.add_link(c, &id, q, now);
    RemoveLink => |r, c, (id, link), q, now| r.remove_link(c, &id, &link, q, now);
    SubmitGrading => |r, c, id, q, now| r.submit_grading(c, &id, q, now);
    RequestRegrade => |r, c, id, q, now| r.request_regrade(c, &id, q, now);
    CancelGrading => |r, c, id, q, now| r.cancel_grading(c, &id, q, now);
    ChangeDecisionType => |r, c, id, q, now| r.change_decision_type(c, &id, q, now);
    PreviewPlan => |r, c, id, q, now| r.preview_plan(c, &id, q, now);
    RecordOutcome => |r, c, id, q, now| r.record_outcome(c, &id, q, now);
    DecideTogether => |r, c, id, q, now| r.decide_together(c, &id, q, now);
    ListDecisionActions => |r, c, id, q, now| r.list_decision_actions(c, &id, q, now);
    ConfirmPlan => |r, c, id, q, now| r.confirm_plan(c, &id, q, now);
    Defer => |r, c, id, q, now| r.defer(c, &id, q, now);
    Resume => |r, c, id, q, now| r.resume(c, &id, q, now);
    Withdraw => |r, c, id, q, now| r.withdraw(c, &id, q, now);
    Replace => |r, c, id, q, now| r.replace(c, &id, q, now);
    MarkNotADecision => |r, c, id, q, now| r.mark_not_a_decision(c, &id, q, now);
    AddComment => |r, c, id, q, now| r.add_comment(c, &id, q, now);

    ListActions => |r, c, (), q, now| r.list_actions(c, q, now);
    ClaimAction => |r, c, id, q, now| r.claim_action(c, &id, q, now);
    CompleteAction => |r, c, id, q, now| r.complete_action(c, &id, q, now);
    FailAction => |r, c, id, q, now| r.fail_action(c, &id, q, now);

    ListJobs => |r, c, (), q, now| r.list_jobs(c, q, now);
    ClaimJob => |r, c, id, q, now| r.claim_job(c, &id, q, now);
    CompleteJob => |r, c, id, q, now| r.complete_job(c, &id, q, now);
    FailJob => |r, c, id, q, now| r.fail_job(c, &id, q, now);

    FileDraft [Draft] => |r, c, (), q, now| r.file_draft(c, q, now);
    ListDrafts => |r, c, (), q, _now| r.list_drafts(c, q);
    ConfirmDraft [Filing] => |r, c, id, q, now| r.confirm_draft(c, &id, q, now);
    DismissDraft => |r, c, id, q, now| r.dismiss_draft(c, &id, q, now);

    FileExpectation [Filing] => |r, c, (), q, now| r.file_expectation(c, q, now);
    ListExpectations => |r, c, (), q, now| r.list_expectations(c, q, now);
    ReadExpectation => |r, c, id, _, now| r.read_expectation(c, &id, now);
    MoveExpectation => |r, c, id, q, now| r.move_expectation(c, &id, q, now);
    TraceExpectation => |r, c, id, _, now| r.trace_expectation(c, &id, now);
    ListTeams => |r, c, (), _, _now| r.list_teams(c);
    PutTeam => |r, c, name, q, _now| r.put_team(c, &name, q);
    RemoveTeam => |r, c, name, _, _now| r.remove_team(c, &name);

    FileQuestion [Filing] => |r, c, (), q, now| r.file_question(c, q, now);
    ListQuestions => |r, c, (), q, now| r.list_questions(c, q, now);
    ReadQuestion => |r, c, id, _, now| r.read_question(c, &id, now);
    MoveQuestion => |r, c, id, q, now| r.move_question(c, &id, q, now);
    ClaimQuestionNotice => |r, c, id, _, now| r.claim_question_notice(c, &id, now);
    ReleaseQuestionNotice => |r, c, id, _, now| r.release_question_notice(c, &id, now);

    ReadRoadmap => |r, c, (), q, now| r.read_roadmap(c, q, now);
    ReadEpic => |r, c, id, _, now| r.read_epic(c, &id, now);
    CreateEpic [Filing] => |r, c, (), q, now| r.create_epic(c, q, now);
    UpdateEpic => |r, c, id, q, now| r.update_epic(c, &id, q, now);
    JoinEpic => |r, c, id, q, now| r.join_epic(c, &id, q, now);
    LeaveEpic => |r, c, id, q, now| r.leave_epic(c, &id, q, now);
    PutCategory => |r, c, name, q, now| r.put_category(c, &name, q, now);
    RemoveCategory => |r, c, name, _, now| r.remove_category(c, &name, now);
    ReportEpicIssues => |r, c, (), q, now| r.report_epic_issues(c, q, now);
    ReportEpicItems => |r, c, (), q, now| r.report_epic_items(c, q, now);
    ClaimGrouping => |r, c, (), q, now| r.claim_grouping(c, q, now);
    CompleteGrouping => |r, c, id, q, now| r.complete_grouping(c, &id, q, now);
    FailGrouping => |r, c, id, q, now| r.fail_grouping(c, &id, q, now);
    AskRoadmapRun [Filing] => |r, c, (), q, now| r.ask_roadmap_run(c, q, now);
    ListRoadmapRuns => |r, c, (), q, now| r.list_roadmap_runs(c, q, now);
    ReadRoadmapRun => |r, c, id, _, now| r.read_roadmap_run(c, &id, now);
    ClaimRoadmapRun => |r, c, id, q, now| r.claim_roadmap_run(c, &id, q, now);
    CompleteRoadmapRun => |r, c, id, q, now| r.complete_roadmap_run(c, &id, q, now);
    FailRoadmapRun => |r, c, id, q, now| r.fail_roadmap_run(c, &id, q, now);
    StopRoadmapRun => |r, c, id, _, now| r.stop_roadmap_run(c, &id, now);
    ReadQaCoverage => |r, c, (), q, now| r.read_qa_coverage(c, q, now);

    ReadNudgeSettings => |r, c, (), _, _now| r.read_nudge_settings(c);
    PutNudgeSettings => |r, c, (), q, now| r.put_nudge_settings(c, q, now);

    ReadGoogleClient => |r, c, (), _, _now| r.read_google_client(c);

    FileMeeting [Filing] => |r, c, (), q, now| r.file_meeting(c, q, now);
    ListMeetings => |r, c, (), q, now| r.list_meetings(c, q, now);
    ReadMeeting => |r, c, id, _, now| r.read_meeting(c, &id, now);
    EditMeetingDraft => |r, c, (id, draft), q, now| r.edit_meeting_draft(c, &id, &draft, q, now);
    ConfirmMeetingDraft [Filing] => |r, c, (id, draft), q, now| {
        r.confirm_meeting_draft(c, &id, &draft, q, now)
    };
    DiscardMeetingDraft => |r, c, (id, draft), q, now| {
        r.discard_meeting_draft(c, &id, &draft, q, now)
    };

    ReportPullRequests => |r, c, (), q, now| r.report_pull_requests(c, q, now);
    ListEvents => |r, c, (), q, _now| r.list_events(c, q);

    WhoAmI => |r, c, (), _, _now| r.who_am_i(c);
    ListPeople => |r, c, (), _, _now| r.list_people(c);
    AddPerson => |r, c, (), q, now| r.add_person(c, q, now);
    RemovePerson => |r, c, login, _, now| r.remove_person(c, &login, now);
    ListDevices => |r, c, (), q, _now| r.list_devices(c, q);
    CreateDevice => |r, c, (), q, now| r.create_device(c, q, now);
    RevokeDevice => |r, c, id, _, now| r.revoke_device(c, &id, now);

    Export => |r, c, (), _, now| r.export(c, now);
}

/// The feed runs on the engine like any call, and is mounted by hand
/// ([`api`]) because its answer carries an entity tag ([`feed::feed`]).
impl Serve for port::ReadFeed {
    fn run(
        register: &Register,
        caller: &Caller,
        (): (),
        request: <Self as Endpoint>::Request,
        now: DateTime<Utc>,
    ) -> Result<<Self as Endpoint>::Response, ApiError> {
        register.read_feed(caller, request, now)
    }
}

/// The router of every call in the contract, and the list of what it
/// mounted. The calls that are not a plain request and answer, the health
/// call, the change stream and the feed with its entity tag, are mounted
/// here too, at their own endpoint's method and route.
pub fn api() -> (Router<Arc<AppState>>, Vec<Mounted>) {
    let mut table = Vec::new();
    let mut router = mount_all(Router::new(), &mut table);
    router = special::<port::Health, _, _>(router, &mut table, health);
    router = special::<port::ChangeStream, _, _>(router, &mut table, stream::stream);
    router = special::<port::ReadFeed, _, _>(router, &mut table, feed::feed);
    (router, table)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use decisions_core::port::ENDPOINTS;

    use super::*;

    /// The contract and the service cannot drift: every call of the
    /// contract is mounted, at its method and path, and nothing else is.
    #[test]
    fn should_mount_every_call_of_the_contract_and_nothing_else() {
        let (_, mounted) = api();
        let mounted_set: HashSet<(&str, Method, &str)> = mounted
            .iter()
            .map(|call| (call.name, call.method, call.route))
            .collect();
        assert_eq!(mounted_set.len(), mounted.len(), "a call is mounted twice");
        let contract: HashSet<(&str, Method, &str)> = ENDPOINTS
            .iter()
            .map(|call| (call.name, call.method, call.route))
            .collect();
        for call in &contract {
            assert!(mounted_set.contains(call), "{call:?} is not mounted");
        }
        for call in &mounted_set {
            assert!(contract.contains(call), "{call:?} is not in the contract");
        }
        assert_eq!(mounted.len(), ENDPOINTS.len());
    }

    #[test]
    fn should_read_the_ids_of_a_path_in_order() {
        assert_eq!(
            path_segments(port::EditOption::ROUTE, "/api/v1/decisions/D-12/options/B"),
            vec!["D-12", "B"]
        );
        assert!(path_segments(port::FileDecision::ROUTE, "/api/v1/decisions").is_empty());
        let (decision, option) = <(DecisionId, OptionId)>::from_segments(&["D-12", "B"]).unwrap();
        assert_eq!((decision.as_str(), option.as_str()), ("D-12", "B"));
        // An id that is not well formed is refused before the engine runs.
        let error = DecisionId::from_segments(&["D-012"]).unwrap_err();
        assert_eq!(error.code, decisions_core::api::ErrorCode::InvalidInput);
        assert!(<(DecisionId, LinkId)>::from_segments(&["D-1"]).is_err());
    }
}
