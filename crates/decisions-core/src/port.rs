//! The port: every call the register offers, described as a type, so that a
//! client and a server can each be written once, for all calls, with no
//! per-call code that could disagree with the other side.
//!
//! This crate has no client and no server, and takes no side between
//! blocking and async code. A client is one generic function over
//! [`Endpoint`]: build the path with [`Endpoint::path`], send the request
//! type as the query string or as JSON according to [`Method::carries`],
//! and read the answer as the response type, or as an
//! [`crate::api::ApiError`] when the status is not a success. A server is
//! the mirror image: one route per endpoint, each handler taking the
//! endpoint's request type and returning its response type. The local
//! local store offers the same calls without HTTP.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::api::{self, Empty, Page, routes};
use crate::expectation::Trace;
use crate::feed::FeedPage;
use crate::ids::{
    ActionId, CategoryName, DecisionId, DeviceId, DraftId, EpicId, ExpectationId, GroupingRunId,
    JobId, LinkId, Login, MeetingDraftId, MeetingId, OptionId, QuestionId, RoadmapRunId, TeamName,
};
use crate::inbox::InboxDraft;

/// The HTTP method of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    /// Reads.
    Get,
    /// Creates, or acts.
    Post,
    /// Replaces.
    Put,
    /// Changes part.
    Patch,
    /// Removes.
    Delete,
}

/// Where a call's request type travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Carries {
    /// In the query string. The request type holds only plain values.
    Query,
    /// As a JSON body.
    Json,
}

impl Method {
    /// The method's name as HTTP writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }

    /// Where a call with this method puts its request: GET and DELETE in
    /// the query string, the others in a JSON body.
    pub fn carries(self) -> Carries {
        match self {
            Method::Get | Method::Delete => Carries::Query,
            Method::Post | Method::Put | Method::Patch => Carries::Json,
        }
    }
}

/// The ids that fill the placeholders of a route, in order.
pub trait PathArgs {
    /// How many placeholders these fill.
    const COUNT: usize;

    /// The ids as path segments, in the order of the placeholders. Ids
    /// hold only characters that are safe in a path, so none needs
    /// escaping.
    fn segments(&self) -> Vec<&str>;
}

impl PathArgs for () {
    const COUNT: usize = 0;

    fn segments(&self) -> Vec<&str> {
        Vec::new()
    }
}

/// An id that can stand as one path segment.
pub trait PathArg {
    /// The id as text.
    fn segment(&self) -> &str;
}

macro_rules! path_arg {
    ($($id:ty),* $(,)?) => {
        $(
            impl PathArg for $id {
                fn segment(&self) -> &str {
                    self.as_str()
                }
            }

            impl PathArgs for $id {
                const COUNT: usize = 1;

                fn segments(&self) -> Vec<&str> {
                    vec![self.as_str()]
                }
            }
        )*
    };
}

path_arg!(
    DecisionId,
    OptionId,
    LinkId,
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
    MeetingId,
    MeetingDraftId
);

impl<A: PathArg, B: PathArg> PathArgs for (A, B) {
    const COUNT: usize = 2;

    fn segments(&self) -> Vec<&str> {
        vec![self.0.segment(), self.1.segment()]
    }
}

/// Fills the placeholders of a route template, in order: `{decision}` and
/// the like are replaced by the segments. Placeholders left over when the
/// segments run out stay as they are, and segments left over are dropped;
/// [`Endpoint::path`] never does either, because the argument type fixes
/// the count.
pub fn fill(route: &str, segments: &[&str]) -> String {
    let mut path = String::with_capacity(route.len() + 16);
    let mut segments = segments.iter();
    let mut rest = route;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        path.push_str(&rest[..open]);
        match segments.next() {
            Some(segment) => path.push_str(segment),
            None => path.push_str(&rest[open..=open + close]),
        }
        rest = &rest[open + close + 1..];
    }
    path.push_str(rest);
    path
}

/// How many placeholders a route template has.
pub fn placeholders(route: &str) -> usize {
    route.matches('{').count()
}

/// One call of the API: its method, its path, and the one type it takes
/// and the one type it answers with.
pub trait Endpoint {
    /// A name for the call that never changes, for logs and for a command
    /// line: `fileDecision`.
    const NAME: &'static str;
    /// Its HTTP method.
    const METHOD: Method;
    /// Its path template, one of [`crate::api::routes`].
    const ROUTE: &'static str;
    /// True for the one call that answers with a stream of server-sent
    /// events, each carrying one `Response`, in place of a single JSON
    /// answer.
    const STREAMS: bool = false;
    /// True for the one call that needs no sign-in.
    const PUBLIC: bool = false;

    /// The ids in the path.
    type Path: PathArgs;
    /// What the caller sends: the query string of a GET or DELETE, the
    /// JSON body of anything else.
    type Request: Serialize + DeserializeOwned;
    /// What a successful call answers with, as JSON.
    type Response: Serialize + DeserializeOwned;

    /// The path of the call for these ids.
    fn path(args: &Self::Path) -> String {
        fill(Self::ROUTE, &args.segments())
    }
}

/// An endpoint described as plain data, for tables and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointInfo {
    /// See [`Endpoint::NAME`].
    pub name: &'static str,
    /// See [`Endpoint::METHOD`].
    pub method: Method,
    /// See [`Endpoint::ROUTE`].
    pub route: &'static str,
    /// How many ids the path takes.
    pub path_args: usize,
    /// See [`Endpoint::STREAMS`].
    pub streams: bool,
    /// See [`Endpoint::PUBLIC`].
    pub public: bool,
}

impl EndpointInfo {
    /// The description of the endpoint `E`.
    pub const fn of<E: Endpoint>() -> Self {
        Self {
            name: E::NAME,
            method: E::METHOD,
            route: E::ROUTE,
            path_args: <E::Path as PathArgs>::COUNT,
            streams: E::STREAMS,
            public: E::PUBLIC,
        }
    }
}

/// Declares the endpoints: one unit type each, its [`Endpoint`], and the
/// table of all of them.
macro_rules! endpoints {
    (@flag streams) => { const STREAMS: bool = true; };
    (@flag public) => { const PUBLIC: bool = true; };
    (
        $(
            $(#[$meta:meta])*
            $name:ident = $text:literal: $method:ident $route:path,
            ($path:ty) $request:ty => $response:ty $(, $flag:ident)?;
        )*
    ) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct $name;

            impl Endpoint for $name {
                const NAME: &'static str = $text;
                const METHOD: Method = Method::$method;
                const ROUTE: &'static str = $route;
                $(endpoints!(@flag $flag);)?
                type Path = $path;
                type Request = $request;
                type Response = $response;
            }
        )*

        /// Every call the register offers.
        pub const ENDPOINTS: &[EndpointInfo] = &[$(EndpointInfo::of::<$name>()),*];
    };
}

endpoints! {
    /// Files a decision. Answers with it, and whether the key had filed it
    /// before.
    FileDecision = "fileDecision": Post routes::DECISIONS,
        (()) api::FileDecisionRequest => api::FileDecisionResponse;
    /// Looks for decisions like one about to be filed.
    FindDecisions = "findDecisions": Get routes::DECISIONS_FIND,
        (()) api::FindDecisionsQuery => api::FindDecisionsResponse;
    /// Lists decisions, a page at a time.
    ListDecisions = "listDecisions": Get routes::DECISIONS,
        (()) api::ListDecisionsQuery => Page<api::DecisionView>;
    /// Reads one decision.
    ReadDecision = "readDecision": Get routes::DECISION,
        (DecisionId) Empty => api::DecisionResponse;
    /// Changes fields of a decision.
    UpdateDecision = "updateDecision": Patch routes::DECISION,
        (DecisionId) api::UpdateDecisionRequest => api::DecisionResponse;
    /// Adds an option.
    AddOption = "addOption": Post routes::DECISION_OPTIONS,
        (DecisionId) api::AddOptionRequest => api::DecisionResponse;
    /// Replaces an option.
    EditOption = "editOption": Put routes::DECISION_OPTION,
        ((DecisionId, OptionId)) api::EditOptionRequest => api::DecisionResponse;
    /// Removes an option.
    RemoveOption = "removeOption": Delete routes::DECISION_OPTION,
        ((DecisionId, OptionId)) api::VersionQuery => api::DecisionResponse;
    /// Adds a link.
    AddLink = "addLink": Post routes::DECISION_LINKS,
        (DecisionId) api::AddLinkRequest => api::AddLinkResponse;
    /// Removes a link.
    RemoveLink = "removeLink": Delete routes::DECISION_LINK,
        ((DecisionId, LinkId)) api::VersionQuery => api::DecisionResponse;
    /// Hands in a grading that did not come from a job.
    SubmitGrading = "submitGrading": Post routes::DECISION_GRADING,
        (DecisionId) api::SubmitGradingRequest => api::DecisionResponse;
    /// Asks for a decision to be graded again.
    RequestRegrade = "requestRegrade": Post routes::DECISION_REGRADE,
        (DecisionId) api::RegradeRequest => api::RegradeResponse;
    /// Cancels the grading that waits for a computer.
    CancelGrading = "cancelGrading": Post routes::DECISION_GRADING_CANCEL,
        (DecisionId) api::CancelGradingRequest => api::DecisionResponse;
    /// Says what an answer would run, without recording it.
    PreviewPlan = "previewPlan": Post routes::DECISION_PLAN,
        (DecisionId) api::PreviewPlanRequest => api::PlanResponse;
    /// Records the decider's answer. Answers with the actions it planned.
    RecordOutcome = "recordOutcome": Post routes::DECISION_OUTCOME,
        (DecisionId) api::RecordOutcomeRequest => api::RecordOutcomeResponse;
    /// Makes one step of deciding with colleagues: involve one, choose,
    /// ask for an override, answer one, or make the final decision.
    DecideTogether = "decideTogether": Post routes::DECISION_TOGETHER,
        (DecisionId) api::DecideTogetherRequest => api::DecideTogetherResponse;
    /// Lists the actions a decision's answer planned.
    ListDecisionActions = "listDecisionActions": Get routes::DECISION_ACTIONS,
        (DecisionId) Empty => api::ActionsResponse;
    /// The decider's "confirm once": lets the planned actions run.
    ConfirmPlan = "confirmPlan": Post routes::DECISION_ACTIONS_CONFIRM,
        (DecisionId) api::ConfirmPlanRequest => api::ActionsResponse;
    /// Puts a decision aside until a date or an event.
    Defer = "defer": Post routes::DECISION_DEFER,
        (DecisionId) api::DeferRequest => api::DecisionResponse;
    /// Brings a deferred decision back.
    Resume = "resume": Post routes::DECISION_RESUME,
        (DecisionId) api::ResumeRequest => api::DecisionResponse;
    /// Withdraws a decision.
    Withdraw = "withdraw": Post routes::DECISION_WITHDRAW,
        (DecisionId) api::WithdrawRequest => api::DecisionResponse;
    /// Says another decision took this one's place.
    Replace = "replace": Post routes::DECISION_REPLACE,
        (DecisionId) api::ReplaceRequest => api::DecisionResponse;
    /// Marks a decision "not a decision".
    MarkNotADecision = "markNotADecision": Post routes::DECISION_NOT_A_DECISION,
        (DecisionId) api::NotADecisionRequest => api::DecisionResponse;
    /// Changes who can read a decision: the whole team, or its readers
    /// only. Only its decider may.
    ChangeDecisionType = "changeDecisionType": Post routes::DECISION_TYPE,
        (DecisionId) api::ChangeTypeRequest => api::DecisionResponse;
    /// Comments on a decision. The comment joins its history.
    AddComment = "addComment": Post routes::DECISION_COMMENTS,
        (DecisionId) api::AddCommentRequest => api::CommentResponse;

    /// Lists the actions the caller's computers may run.
    ListActions = "listActions": Get routes::ACTIONS,
        (()) api::ListActionsQuery => api::ActionsResponse;
    /// Takes an action, or renews the hold on it.
    ClaimAction = "claimAction": Post routes::ACTION_CLAIM,
        (ActionId) api::ClaimRequest => api::ActionResponse;
    /// Reports that an action ran.
    CompleteAction = "completeAction": Post routes::ACTION_COMPLETE,
        (ActionId) api::CompleteActionRequest => api::ActionResponse;
    /// Reports that an action failed.
    FailAction = "failAction": Post routes::ACTION_FAIL,
        (ActionId) api::FailRequest => api::ActionResponse;

    /// Lists the grading jobs the caller's computers may run.
    ListJobs = "listJobs": Get routes::JOBS,
        (()) api::ListJobsQuery => api::JobsResponse;
    /// Takes a grading job, or renews the hold on it. Answers with what
    /// the grader may see.
    ClaimJob = "claimJob": Post routes::JOB_CLAIM,
        (JobId) api::ClaimRequest => api::ClaimJobResponse;
    /// Hands in the grading a job produced.
    CompleteJob = "completeJob": Post routes::JOB_COMPLETE,
        (JobId) api::CompleteJobRequest => api::CompleteJobResponse;
    /// Reports that a grading job failed.
    FailJob = "failJob": Post routes::JOB_FAIL,
        (JobId) api::FailRequest => api::JobResponse;

    /// Puts a draft in the caller's inbox.
    FileDraft = "fileDraft": Post routes::INBOX,
        (()) api::FileDraftRequest => api::FileDraftResponse;
    /// Lists the caller's drafts, a page at a time.
    ListDrafts = "listDrafts": Get routes::INBOX,
        (()) api::ListDraftsQuery => Page<InboxDraft>;
    /// Confirms a draft into a decision.
    ConfirmDraft = "confirmDraft": Post routes::INBOX_CONFIRM,
        (DraftId) api::ConfirmDraftRequest => api::ConfirmDraftResponse;
    /// Dismisses a draft.
    DismissDraft = "dismissDraft": Post routes::INBOX_DISMISS,
        (DraftId) api::DismissDraftRequest => api::DraftResponse;

    /// Files an expectation of another person or of a team. Answers with
    /// it, and whether the key had filed it before.
    FileExpectation = "fileExpectation": Post routes::EXPECTATIONS,
        (()) api::FileExpectationRequest => api::FileExpectationResponse;
    /// Lists expectations, a page at a time.
    ListExpectations = "listExpectations": Get routes::EXPECTATIONS,
        (()) api::ListExpectationsQuery => Page<api::ExpectationView>;
    /// Reads one expectation.
    ReadExpectation = "readExpectation": Get routes::EXPECTATION,
        (ExpectationId) Empty => api::ExpectationResponse;
    /// Makes one move on an expectation: agree, decline, ask, counter and
    /// the rest. Each move is one side's alone.
    MoveExpectation = "moveExpectation": Post routes::EXPECTATION_MOVES,
        (ExpectationId) api::MoveExpectationRequest => api::ExpectationResponse;
    /// Follows an expectation down its sub-expectations to why it is late
    /// or was not met.
    TraceExpectation = "traceExpectation": Get routes::EXPECTATION_TRACE,
        (ExpectationId) Empty => Trace;
    /// Lists the teams an expectation can be of.
    ListTeams = "listTeams": Get routes::TEAMS,
        (()) Empty => api::TeamsResponse;
    /// Creates a team or replaces what it holds. Admins only.
    PutTeam = "putTeam": Put routes::TEAM,
        (TeamName) api::PutTeamRequest => api::TeamResponse;
    /// Removes a team. Admins only. Expectations already of it keep the
    /// person who answers.
    RemoveTeam = "removeTeam": Delete routes::TEAM,
        (TeamName) Empty => Empty;

    /// Asks a question of another person or of a team. Answers with it,
    /// and whether the key had asked it before.
    FileQuestion = "fileQuestion": Post routes::QUESTIONS,
        (()) api::FileQuestionRequest => api::FileQuestionResponse;
    /// Lists questions, a page at a time.
    ListQuestions = "listQuestions": Get routes::QUESTIONS,
        (()) api::ListQuestionsQuery => Page<api::QuestionView>;
    /// Reads one question.
    ReadQuestion = "readQuestion": Get routes::QUESTION,
        (QuestionId) Empty => api::QuestionResponse;
    /// Makes one move on a question: answer, ask back, clarify, add
    /// context or withdraw. Each move is one side's alone.
    MoveQuestion = "moveQuestion": Post routes::QUESTION_MOVES,
        (QuestionId) api::MoveQuestionRequest => api::QuestionResponse;
    /// Takes a question's answer for the calling computer, which then
    /// tells the question's threads. Only a computer of the asker, once
    /// per answer. Answers with the message to send.
    ClaimQuestionNotice = "claimQuestionNotice": Post routes::QUESTION_NOTICE_CLAIM,
        (QuestionId) Empty => api::ClaimQuestionNoticeResponse;
    /// Gives that answer back after sending failed, so it can be tried
    /// again.
    ReleaseQuestionNotice = "releaseQuestionNotice": Post routes::QUESTION_NOTICE_RELEASE,
        (QuestionId) Empty => api::QuestionResponse;

    /// Reads the roadmap: every category with its epics, and what is in
    /// each epic's way.
    ReadRoadmap = "readRoadmap": Get routes::ROADMAP,
        (()) api::ReadRoadmapQuery => api::RoadmapView;
    /// Reads one epic.
    ReadEpic = "readEpic": Get routes::EPIC,
        (EpicId) Empty => api::EpicResponse;
    /// Makes an epic by hand. Answers with it, and whether the key had
    /// made it before.
    CreateEpic = "createEpic": Post routes::EPICS,
        (()) api::CreateEpicRequest => api::CreateEpicResponse;
    /// Changes fields of an epic: its title, summary, category, project,
    /// GitHub issue or state.
    UpdateEpic = "updateEpic": Patch routes::EPIC,
        (EpicId) api::UpdateEpicRequest => api::UpdateEpicResponse;
    /// Joins an item to an epic: an issue, a pull request, a decision, a
    /// question or an expectation.
    JoinEpic = "joinEpic": Post routes::EPIC_ITEMS,
        (EpicId) api::JoinEpicRequest => api::JoinEpicResponse;
    /// Takes an item out of an epic.
    LeaveEpic = "leaveEpic": Post routes::EPIC_ITEMS_REMOVE,
        (EpicId) api::LeaveEpicRequest => api::EpicResponse;
    /// Creates a category of the roadmap, or replaces its title and
    /// summary.
    PutCategory = "putCategory": Put routes::CATEGORY,
        (CategoryName) api::PutCategoryRequest => api::CategoryResponse;
    /// Removes a category. Its epics are then in none.
    RemoveCategory = "removeCategory": Delete routes::CATEGORY,
        (CategoryName) Empty => Empty;
    /// Reports what an app saw of the epic issues on GitHub. An issue no
    /// epic is anchored to gets one.
    ReportEpicIssues = "reportEpicIssues": Post routes::EPICS_OBSERVED,
        (()) api::ReportEpicIssuesRequest => api::ReportEpicIssuesResponse;
    /// Reports what an app saw on GitHub of the issues and pull requests
    /// that belong to epics: their titles, and whether each is open,
    /// done or dropped. Noted on each epic; no state or version changes.
    ReportEpicItems = "reportEpicItems": Post routes::EPIC_ITEMS_OBSERVED,
        (()) api::ReportEpicItemsRequest => api::ReportEpicItemsResponse;
    /// Asks to run the automatic grouping of the roadmap on the calling
    /// computer. Answers with the run and what its thread is given.
    ClaimGrouping = "claimGrouping": Post routes::ROADMAP_GROUPING_CLAIM,
        (()) api::ClaimGroupingRequest => api::ClaimGroupingResponse;
    /// Hands in the report a grouping run's thread returned. What it may
    /// do is applied, and the rest is skipped and counted.
    CompleteGrouping = "completeGrouping": Post routes::ROADMAP_GROUPING_COMPLETE,
        (GroupingRunId) api::CompleteGroupingRequest => api::GroupingResponse;
    /// Reports that a grouping run failed.
    FailGrouping = "failGrouping": Post routes::ROADMAP_GROUPING_FAIL,
        (GroupingRunId) api::FailGroupingRequest => api::GroupingResponse;
    /// Asks for a run of a roadmap job ("What's left?") about one epic or
    /// one category, for a computer of the caller's to run. A run of the
    /// same kind about the same scope that waits or runs is answered
    /// instead of asking a second one.
    AskRoadmapRun = "askRoadmapRun": Post routes::ROADMAP_RUNS,
        (()) api::AskRoadmapRunRequest => api::AskRoadmapRunResponse;
    /// Lists runs of roadmap jobs: the latest of each kind and scope, with
    /// the last answer beside it.
    ListRoadmapRuns = "listRoadmapRuns": Get routes::ROADMAP_RUNS,
        (()) api::ListRoadmapRunsQuery => api::RoadmapRunsResponse;
    /// Reads one run of a roadmap job.
    ReadRoadmapRun = "readRoadmapRun": Get routes::ROADMAP_RUN,
        (RoadmapRunId) Empty => api::RoadmapRunResponse;
    /// Takes a run that waits, for the calling computer: only a computer
    /// of the person it is for. Answers with what its thread is given.
    ClaimRoadmapRun = "claimRoadmapRun": Post routes::ROADMAP_RUN_CLAIM,
        (RoadmapRunId) api::ClaimRoadmapRunRequest => api::ClaimRoadmapRunResponse;
    /// Hands in the report a run's thread returned.
    CompleteRoadmapRun = "completeRoadmapRun": Post routes::ROADMAP_RUN_COMPLETE,
        (RoadmapRunId) api::CompleteRoadmapRunRequest => api::RoadmapRunResponse;
    /// Reports that a run failed.
    FailRoadmapRun = "failRoadmapRun": Post routes::ROADMAP_RUN_FAIL,
        (RoadmapRunId) api::FailRoadmapRunRequest => api::RoadmapRunResponse;
    /// Stops a run that waits or runs. Only the person who asked for it.
    StopRoadmapRun = "stopRoadmapRun": Post routes::ROADMAP_RUN_STOP,
        (RoadmapRunId) Empty => api::RoadmapRunResponse;
    /// Reads what QA has shown of the epics of one epic, one category or
    /// everything: the latest finished QA run that had each in scope.
    ReadQaCoverage = "readQaCoverage": Get routes::ROADMAP_QA,
        (()) api::QaCoverageQuery => api::QaCoverageResponse;

    /// Reads the caller's own Slack nudge settings, whether the service
    /// sends nudges, and what it last set out to send them.
    ReadNudgeSettings = "readNudgeSettings": Get routes::MY_NUDGES,
        (()) Empty => api::NudgeSettingsView;
    /// Changes the caller's own Slack nudge settings: the Slack account,
    /// on or off, the time zone and the quiet hours.
    PutNudgeSettings = "putNudgeSettings": Put routes::MY_NUDGES,
        (()) api::PutNudgeSettingsRequest => api::NudgeSettingsView;
    /// Reads the team's Google OAuth client, which a person's own app
    /// signs them in to Google with to read their meetings. The operator
    /// sets it once, on the service; the answer holds none when the
    /// service was given none. For a person's own device only.
    ReadGoogleClient = "readGoogleClient": Get routes::GOOGLE_CLIENT,
        (()) Empty => api::GoogleClientView;
    /// Hands in a meeting with the drafts a thread made of it. The caller
    /// is its owner, and only the owner ever sees it.
    FileMeeting = "fileMeeting": Post routes::MEETINGS,
        (()) api::FileMeetingRequest => api::FileMeetingResponse;
    /// Lists the caller's own meetings, a page at a time.
    ListMeetings = "listMeetings": Get routes::MEETINGS,
        (()) api::ListMeetingsQuery => Page<api::MeetingView>;
    /// Reads one of the caller's meetings.
    ReadMeeting = "readMeeting": Get routes::MEETING,
        (MeetingId) Empty => api::MeetingResponse;
    /// Replaces what a new draft of a meeting proposes.
    EditMeetingDraft = "editMeetingDraft": Put routes::MEETING_DRAFT,
        ((MeetingId, MeetingDraftId)) api::EditMeetingDraftRequest => api::MeetingResponse;
    /// Confirms a new draft: the caller files the record it proposes.
    ConfirmMeetingDraft = "confirmMeetingDraft": Post routes::MEETING_DRAFT_CONFIRM,
        ((MeetingId, MeetingDraftId)) api::ConfirmMeetingDraftRequest
            => api::ConfirmMeetingDraftResponse;
    /// Throws a new draft away.
    DiscardMeetingDraft = "discardMeetingDraft": Post routes::MEETING_DRAFT_DISCARD,
        ((MeetingId, MeetingDraftId)) api::DiscardMeetingDraftRequest => api::MeetingResponse;

    /// Reports what an app saw of linked pull requests.
    ReportPullRequests = "reportPullRequests": Post routes::PULL_REQUESTS_OBSERVED,
        (()) api::ReportPullRequestsRequest => api::ReportPullRequestsResponse;
    /// Lists events: the team log, or one decision's history.
    ListEvents = "listEvents": Get routes::EVENTS,
        (()) api::ListEventsQuery => Page<api::LogEntry>;
    /// Follows changes as they happen. Answers with a stream of
    /// server-sent events, each one a change.
    ChangeStream = "changeStream": Get routes::STREAM,
        (()) api::StreamQuery => api::ChangeEvent, streams;

    /// Reads the feed: the team's open and recently closed decisions,
    /// questions and expectations, with whose move each is and what waits
    /// on it, a page at a time. For other tools; a feed token can make
    /// this call and no other.
    ReadFeed = "readFeed": Get routes::FEED,
        (()) api::ReadFeedQuery => FeedPage;

    /// Says who the caller is.
    WhoAmI = "whoAmI": Get routes::ME,
        (()) Empty => api::MeResponse;
    /// Lists the people who may sign in.
    ListPeople = "listPeople": Get routes::PEOPLE,
        (()) Empty => api::PeopleResponse;
    /// Lets a person sign in.
    AddPerson = "addPerson": Post routes::PEOPLE,
        (()) api::AddPersonRequest => api::PersonResponse;
    /// Takes a person off the list.
    RemovePerson = "removePerson": Delete routes::PERSON,
        (Login) Empty => Empty;
    /// Lists the caller's devices, or everyone's for an admin who asks.
    ListDevices = "listDevices": Get routes::DEVICES,
        (()) api::ListDevicesQuery => api::DevicesResponse;
    /// Makes a token for a device. The token is in this answer and never
    /// sent again.
    CreateDevice = "createDevice": Post routes::DEVICES,
        (()) api::CreateDeviceRequest => api::CreateDeviceResponse;
    /// Revokes a device's token.
    RevokeDevice = "revokeDevice": Delete routes::DEVICE,
        (DeviceId) Empty => Empty;

    /// Says whether the service is up. Needs no sign-in.
    Health = "health": Get routes::HEALTH,
        (()) Empty => api::HealthResponse, public;
    /// Returns everything in the register as one document.
    Export = "export": Get routes::EXPORT,
        (()) Empty => api::ExportResponse;
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::api::{
        DraftFilter, EpicFilter, ExpectationFilter, FindDecisionsQuery, ListActionsQuery,
        ListDecisionsQuery, ListDevicesQuery, ListDraftsQuery, ListEventsQuery,
        ListExpectationsQuery, ListJobsQuery, ListMeetingsQuery, ListOrder, ListQuestionsQuery,
        ListRoadmapRunsQuery, MeetingFilter, QaCoverageQuery, QuestionFilter, ReadFeedQuery,
        ReadRoadmapQuery, ScopeKind, StatusFilter, StreamQuery, VersionQuery,
    };
    use crate::event::EventKind;
    use crate::feed::FeedKind;
    use crate::roadmap::runs::RunKind;
    use crate::status::StatusKind;
    use crate::testing::{at, login, option_id, repo};

    #[test]
    fn should_fill_a_route_with_ids() {
        assert_eq!(
            ReadDecision::path(&DecisionId::service(12)),
            "/api/v1/decisions/D-12"
        );
        assert_eq!(
            RemoveOption::path(&(DecisionId::local(3), option_id("B"))),
            "/api/v1/decisions/L-3/options/B"
        );
        assert_eq!(
            ClaimAction::path(&ActionId::parse("a_17").unwrap()),
            "/api/v1/actions/a_17/claim"
        );
        assert_eq!(
            RemovePerson::path(&login("QuantumExplorer")),
            "/api/v1/people/QuantumExplorer"
        );
        assert_eq!(FileDecision::path(&()), "/api/v1/decisions");
        assert_eq!(
            MoveQuestion::path(&QuestionId::numbered(3)),
            "/api/v1/questions/Q-3/moves"
        );
        assert_eq!(
            ClaimQuestionNotice::path(&QuestionId::numbered(3)),
            "/api/v1/questions/Q-3/notice/claim"
        );
        assert_eq!(
            JoinEpic::path(&EpicId::numbered(3)),
            "/api/v1/epics/R-3/items"
        );
        assert_eq!(
            LeaveEpic::path(&EpicId::numbered(3)),
            "/api/v1/epics/R-3/items/remove"
        );
        assert_eq!(
            PutCategory::path(&CategoryName::parse("pqai").unwrap()),
            "/api/v1/categories/pqai"
        );
        assert_eq!(ReportEpicIssues::path(&()), "/api/v1/epics/observed");
        assert_eq!(ReportEpicItems::path(&()), "/api/v1/epics/observed/items");
        let run = RoadmapRunId::parse("run_4").unwrap();
        assert_eq!(AskRoadmapRun::path(&()), "/api/v1/roadmap/runs");
        assert_eq!(ReadRoadmapRun::path(&run), "/api/v1/roadmap/runs/run_4");
        assert_eq!(
            ClaimRoadmapRun::path(&run),
            "/api/v1/roadmap/runs/run_4/claim"
        );
        assert_eq!(
            StopRoadmapRun::path(&run),
            "/api/v1/roadmap/runs/run_4/stop"
        );
        assert_eq!(ReadNudgeSettings::path(&()), "/api/v1/me/nudges");
        assert_eq!(ReadGoogleClient::path(&()), "/api/v1/google-client");
        assert_eq!(ClaimGrouping::path(&()), "/api/v1/roadmap/grouping/claim");
        assert_eq!(ReadFeed::path(&()), "/api/v1/feed");
        assert_eq!(
            CompleteGrouping::path(&GroupingRunId::parse("g_3").unwrap()),
            "/api/v1/roadmap/grouping/g_3/complete"
        );
        assert_eq!(
            FailGrouping::path(&GroupingRunId::parse("g_3").unwrap()),
            "/api/v1/roadmap/grouping/g_3/fail"
        );
        assert_eq!(ListMeetings::path(&()), "/api/v1/meetings");
        assert_eq!(
            ConfirmMeetingDraft::path(&(MeetingId::numbered(4), MeetingDraftId::numbered(2))),
            "/api/v1/meetings/M-4/drafts/d2/confirm"
        );
        assert_eq!(
            AddComment::path(&DecisionId::service(12)),
            "/api/v1/decisions/D-12/comments"
        );
    }

    #[test]
    fn should_fill_placeholders_in_order_and_survive_a_wrong_count() {
        assert_eq!(fill("/a/{x}/b/{y}", &["1", "2"]), "/a/1/b/2");
        assert_eq!(fill("/a/{x}/b/{y}", &["1"]), "/a/1/b/{y}");
        assert_eq!(fill("/a/{x}", &["1", "2"]), "/a/1");
        assert_eq!(fill("/a", &["1"]), "/a");
        assert_eq!(fill("/a/{x", &["1"]), "/a/{x");
        assert_eq!(placeholders("/a/{x}/b/{y}"), 2);
        assert_eq!(placeholders("/a"), 0);
    }

    #[test]
    fn should_give_every_call_its_own_name_and_its_own_method_and_route() {
        let mut names = HashSet::new();
        let mut calls = HashSet::new();
        for endpoint in ENDPOINTS {
            assert!(names.insert(endpoint.name), "{} twice", endpoint.name);
            assert!(
                calls.insert((endpoint.method, endpoint.route)),
                "{} {} twice",
                endpoint.method.as_str(),
                endpoint.route
            );
        }
        assert_eq!(ENDPOINTS.len(), 94);
    }

    #[test]
    fn should_keep_every_route_under_the_prefix_with_as_many_ids_as_placeholders() {
        for endpoint in ENDPOINTS {
            assert!(
                endpoint.route.starts_with(&format!("{}/", routes::PREFIX)),
                "{}",
                endpoint.route
            );
            assert_eq!(
                placeholders(endpoint.route),
                endpoint.path_args,
                "{}",
                endpoint.name
            );
            assert!(
                !endpoint
                    .route
                    .contains(|c: char| c.is_uppercase() || c == '_'),
                "{}",
                endpoint.route
            );
        }
    }

    #[test]
    fn should_have_one_public_call_and_one_stream() {
        let public: Vec<&str> = ENDPOINTS
            .iter()
            .filter(|endpoint| endpoint.public)
            .map(|endpoint| endpoint.name)
            .collect();
        assert_eq!(public, vec!["health"]);
        let streams: Vec<&str> = ENDPOINTS
            .iter()
            .filter(|endpoint| endpoint.streams)
            .map(|endpoint| endpoint.name)
            .collect();
        assert_eq!(streams, vec!["changeStream"]);
    }

    #[test]
    fn should_send_reads_and_removals_as_a_query_and_the_rest_as_json() {
        assert_eq!(Method::Get.carries(), Carries::Query);
        assert_eq!(Method::Delete.carries(), Carries::Query);
        assert_eq!(Method::Post.carries(), Carries::Json);
        assert_eq!(Method::Put.carries(), Carries::Json);
        assert_eq!(Method::Patch.carries(), Carries::Json);
        assert_eq!(Method::Patch.as_str(), "PATCH");
    }

    /// Asserts that a query type, with every field filled in, is written
    /// as a flat object of plain values, which is what a query string can
    /// carry.
    fn assert_flat<T: Serialize>(name: &str, query: &T) {
        let json = serde_json::to_value(query).unwrap();
        let object = json
            .as_object()
            .unwrap_or_else(|| panic!("{name} is not written as an object"));
        for (key, value) in object {
            assert!(
                !value.is_object() && !value.is_array() && !value.is_null(),
                "{name}.{key} is not a plain value: {value}"
            );
        }
    }

    #[test]
    fn should_keep_every_query_flat() {
        assert_flat(
            "FindDecisionsQuery",
            &FindDecisionsQuery {
                text: "host".to_owned(),
                project: Some(repo("dashpay/platform")),
                decider: Some(login("sam")),
                include_closed: Some(true),
                limit: Some(5),
            },
        );
        assert_flat(
            "ListDecisionsQuery",
            &ListDecisionsQuery {
                decider: Some(login("sam")),
                waits_on: None,
                status: Some(StatusFilter(vec![
                    StatusKind::NeedsYou,
                    StatusKind::Grading,
                ])),
                project: Some(repo("dashpay/platform")),
                text: Some("host".to_owned()),
                order: Some(ListOrder::Recent),
                cursor: Some("abc".to_owned()),
                limit: Some(20),
            },
        );
        assert_flat(
            "VersionQuery",
            &VersionQuery {
                expected_version: 3,
            },
        );
        assert_flat(
            "ListActionsQuery",
            &ListActionsQuery {
                claimable: Some(true),
            },
        );
        assert_flat(
            "ListJobsQuery",
            &ListJobsQuery {
                claimable: Some(false),
            },
        );
        assert_flat(
            "ListDraftsQuery",
            &ListDraftsQuery {
                state: Some(DraftFilter::Dismissed),
                cursor: Some("abc".to_owned()),
                limit: Some(20),
            },
        );
        assert_flat(
            "ListEventsQuery",
            &ListEventsQuery {
                decision: Some(DecisionId::service(1)),
                person: Some(login("sam")),
                project: Some(repo("dashpay/platform")),
                kind: Some(EventKind::Decided),
                text: Some("host".to_owned()),
                from: Some(at(0)),
                to: Some(at(60)),
                cursor: Some("abc".to_owned()),
                limit: Some(20),
            },
        );
        assert_flat(
            "ListExpectationsQuery",
            &ListExpectationsQuery {
                involves: Some(login("sam")),
                waits_on: Some(login("bruno")),
                team: Some(TeamName::parse("mobile").unwrap()),
                parent: Some(ExpectationId::numbered(1)),
                show: Some(ExpectationFilter::Closed),
                cursor: Some("abc".to_owned()),
                limit: Some(20),
            },
        );
        assert_flat(
            "ListQuestionsQuery",
            &ListQuestionsQuery {
                involves: Some(login("sam")),
                waits_on: Some(login("petra")),
                needs_telling: Some(true),
                show: Some(QuestionFilter::All),
                cursor: Some("abc".to_owned()),
                limit: Some(20),
            },
        );
        assert_flat(
            "ReadRoadmapQuery",
            &ReadRoadmapQuery {
                show: Some(EpicFilter::Closed),
                area: Some(crate::roadmap::Area::Core),
                detail: Some(true),
                releases: Some(true),
                category: Some(CategoryName::parse("pqai").unwrap()),
            },
        );
        assert_flat(
            "ReadFeedQuery",
            &ReadFeedQuery {
                kind: Some(FeedKind::Decision),
                blocks: Some("dashpay/platform#7020".to_owned()),
                closed_within_days: Some(14),
                cursor: Some("abc".to_owned()),
                limit: Some(20),
            },
        );
        assert_flat(
            "ListMeetingsQuery",
            &ListMeetingsQuery {
                show: Some(MeetingFilter::All),
                cursor: Some("abc".to_owned()),
                limit: Some(20),
            },
        );
        assert_flat(
            "ListRoadmapRunsQuery",
            &ListRoadmapRunsQuery {
                epic: Some(EpicId::numbered(3)),
                category: Some(CategoryName::parse("pqai").unwrap()),
                about: Some(ScopeKind::Category),
                kind: Some(RunKind::WhatsLeft),
                waiting: true,
            },
        );
        assert_flat(
            "QaCoverageQuery",
            &QaCoverageQuery {
                epic: Some(EpicId::numbered(3)),
                category: Some(CategoryName::parse("pqai").unwrap()),
                area: Some(crate::roadmap::Area::Mobile),
            },
        );
        assert_flat("StreamQuery", &StreamQuery { after: Some(41) });
        assert_flat("ListDevicesQuery", &ListDevicesQuery { all: Some(true) });
        assert_flat("Empty", &Empty {});
    }

    /// The request types of the calls that travel as a query string. The
    /// test above covers each of them; this one fails when a new GET or
    /// DELETE call brings a request type it does not know.
    #[test]
    fn should_know_the_request_type_of_every_query_call() {
        fn short_name<T>() -> &'static str {
            let full = std::any::type_name::<T>();
            full.rsplit("::").next().unwrap_or(full)
        }
        fn request_of<E: Endpoint>() -> &'static str {
            short_name::<E::Request>()
        }
        let covered = [
            "FindDecisionsQuery",
            "ListDecisionsQuery",
            "VersionQuery",
            "ListActionsQuery",
            "ListJobsQuery",
            "ListDraftsQuery",
            "ListEventsQuery",
            "StreamQuery",
            "ListDevicesQuery",
            "ListExpectationsQuery",
            "ListQuestionsQuery",
            "ReadRoadmapQuery",
            "ReadFeedQuery",
            "ListMeetingsQuery",
            "ListRoadmapRunsQuery",
            "QaCoverageQuery",
            "Empty",
        ];
        let query_calls = [
            request_of::<FindDecisions>(),
            request_of::<ListDecisions>(),
            request_of::<ReadDecision>(),
            request_of::<RemoveOption>(),
            request_of::<RemoveLink>(),
            request_of::<ListDecisionActions>(),
            request_of::<ListActions>(),
            request_of::<ListJobs>(),
            request_of::<ListDrafts>(),
            request_of::<ListEvents>(),
            request_of::<ChangeStream>(),
            request_of::<WhoAmI>(),
            request_of::<ListPeople>(),
            request_of::<RemovePerson>(),
            request_of::<ListDevices>(),
            request_of::<RevokeDevice>(),
            request_of::<Health>(),
            request_of::<Export>(),
            request_of::<ListExpectations>(),
            request_of::<ReadExpectation>(),
            request_of::<TraceExpectation>(),
            request_of::<ListTeams>(),
            request_of::<RemoveTeam>(),
            request_of::<ListQuestions>(),
            request_of::<ReadQuestion>(),
            request_of::<ReadRoadmap>(),
            request_of::<ReadEpic>(),
            request_of::<RemoveCategory>(),
            request_of::<ReadFeed>(),
            request_of::<ReadNudgeSettings>(),
            request_of::<ReadGoogleClient>(),
            request_of::<ListMeetings>(),
            request_of::<ReadMeeting>(),
            request_of::<ListRoadmapRuns>(),
            request_of::<ReadRoadmapRun>(),
            request_of::<ReadQaCoverage>(),
        ];
        for request in query_calls {
            assert!(covered.contains(&request), "{request} is not checked");
        }
        let count = ENDPOINTS
            .iter()
            .filter(|endpoint| endpoint.method.carries() == Carries::Query)
            .count();
        assert_eq!(count, query_calls.len());
    }
}
