//! The API: the body of every request and every answer the register
//! offers, the paths, and the one error body. The team's service serves
//! exactly this; the command line tool and the app call it.
//!
//! How a request travels is fixed by its method (see [`crate::port`]): a
//! GET or DELETE sends its request type as the query string, so those types
//! (named `...Query`) hold only plain values; every other method sends JSON.
//! Answers are always JSON. Ids that name the thing acted on are in the
//! path, never in the body.

mod access;
mod decisions;
pub mod error;
mod expectations;
mod feed;
mod google;
mod grouping;
mod inbox;
mod log;
mod meetings;
mod nudges;
mod questions;
mod roadmap;
pub mod routes;
mod runs;
mod work;

use serde::{Deserialize, Serialize};

pub use access::{
    AddPersonRequest, CreateDeviceRequest, CreateDeviceResponse, Device, DeviceKind, DeviceToken,
    DevicesResponse, EpicImport, ExportResponse, GradingRecord, HealthResponse, ListDevicesQuery,
    MeResponse, PeopleResponse, Person, PersonResponse, TYPES, TYPES_HEADER, knows_restricted,
};
pub use decisions::{
    AddLinkRequest, AddLinkResponse, AddOptionRequest, CancelGradingRequest, ChangeTypeRequest,
    DecideTogetherRequest, DecideTogetherResponse, DecisionResponse, DecisionView, DeferRequest,
    EditOptionRequest, FileDecisionRequest, FileDecisionResponse, FindDecisionsQuery,
    FindDecisionsResponse, ListDecisionsQuery, ListOrder, NotADecisionRequest, OptionLetter,
    PlanResponse, PreviewPlanRequest, RecordOutcomeRequest, RecordOutcomeResponse, RegradeRequest,
    RegradeResponse, ReplaceRequest, ResumeRequest, StatusFilter, SubmitGradingRequest,
    TogetherView, UpdateDecisionRequest, VersionQuery, WithdrawRequest,
};
pub use error::{ApiError, ErrorCode};
pub use expectations::{
    ExpectationFilter, ExpectationResponse, ExpectationView, FileExpectationRequest,
    FileExpectationResponse, ListExpectationsQuery, MoveExpectationRequest, PutTeamRequest,
    TeamResponse, TeamsResponse,
};
pub use feed::ReadFeedQuery;
pub use google::{GoogleClient, GoogleClientView, MAX_GOOGLE_CLIENT_CHARS};
pub use grouping::{
    ClaimGroupingRequest, ClaimGroupingResponse, CompleteGroupingRequest, FailGroupingRequest,
    GroupingResponse, LastGrouping,
};
pub use inbox::{
    ConfirmDraftRequest, ConfirmDraftResponse, DismissDraftRequest, DraftFilter, DraftResponse,
    FileDraftRequest, FileDraftResponse, ListDraftsQuery,
};
pub use log::{
    AddCommentRequest, ChangeEvent, ChangeKind, CommentResponse, ListEventsQuery, LogEntry,
    PullRequestReport, ReportPullRequestsRequest, ReportPullRequestsResponse, StreamQuery,
};
pub use meetings::{
    ConfirmMeetingDraftRequest, ConfirmMeetingDraftResponse, DiscardMeetingDraftRequest,
    EditMeetingDraftRequest, FileMeetingRequest, FileMeetingResponse, ListMeetingsQuery,
    MeetingFilter, MeetingResponse, MeetingView,
};
pub use nudges::{NudgeSettingsView, PutNudgeSettingsRequest};
pub use questions::{
    ClaimQuestionNoticeResponse, FileQuestionRequest, FileQuestionResponse, ListQuestionsQuery,
    MoveQuestionRequest, QuestionFilter, QuestionResponse, QuestionView,
};
pub use roadmap::{
    CategoryResponse, CategoryView, CreateEpicRequest, CreateEpicResponse, EpicFilter,
    EpicIssueReport, EpicItemReport, EpicResponse, EpicView, ItemCounts, JoinEpicRequest,
    JoinEpicResponse, LeaveEpicRequest, PutCategoryRequest, ReadRoadmapQuery, ReleaseView,
    ReportEpicIssuesRequest, ReportEpicIssuesResponse, ReportEpicItemsRequest,
    ReportEpicItemsResponse, RoadmapView, RoadmapWorld, UpdateEpicRequest, UpdateEpicResponse,
    percent_done,
};
pub use runs::{
    AskRoadmapRunRequest, AskRoadmapRunResponse, CategoryQa, ClaimRoadmapRunRequest,
    ClaimRoadmapRunResponse, CompleteRoadmapRunRequest, EpicQa, FailRoadmapRunRequest,
    ListRoadmapRunsQuery, QaCoverageQuery, QaCoverageResponse, RoadmapRunResponse, RoadmapRunView,
    RoadmapRunsResponse, ScopeKind, ScopeRuns,
};
pub use work::{
    ActionResponse, ActionsResponse, ClaimJobResponse, ClaimRequest, CompleteActionRequest,
    CompleteJobRequest, CompleteJobResponse, ConfirmPlanRequest, FailRequest, JobResponse,
    JobsResponse, ListActionsQuery, ListJobsQuery,
};

/// A request or an answer with nothing in it. Written as `{}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Empty {}

/// One page of a list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    /// The rows of this page, in the order asked for.
    pub items: Vec<T>,
    /// Pass this back as `cursor` to get the next page. `None` on the last
    /// page. It means nothing to the caller and may not be kept for long.
    pub next_cursor: Option<String>,
}

impl<T> Page<T> {
    /// A list that fits in one page.
    pub fn last(items: Vec<T>) -> Self {
        Self {
            items,
            next_cursor: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_write_an_empty_body_as_an_empty_object() {
        assert_eq!(serde_json::to_string(&Empty {}).unwrap(), "{}");
        assert_eq!(serde_json::from_str::<Empty>("{}").unwrap(), Empty {});
        // Fields it does not know are ignored, so a later version can add
        // some.
        assert_eq!(
            serde_json::from_str::<Empty>(r#"{"later":1}"#).unwrap(),
            Empty {}
        );
    }

    #[test]
    fn should_write_a_page_with_its_cursor() {
        let page = Page {
            items: vec![1, 2],
            next_cursor: Some("abc".to_owned()),
        };
        assert_eq!(
            serde_json::to_string(&page).unwrap(),
            r#"{"items":[1,2],"nextCursor":"abc"}"#
        );
        assert_eq!(
            serde_json::to_string(&Page::last(vec![1])).unwrap(),
            r#"{"items":[1],"nextCursor":null}"#
        );
    }
}
