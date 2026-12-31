//! The hub: the one object the app and the tool for agents use to reach
//! decisions, wherever they are kept.
//!
//! A decision lives in exactly one store, and its id says which: `D-` in
//! the team's service, `L-` in the local register on this computer.
//! The hub sends every call to the store the id names, files a decision
//! where its visibility says it belongs, and merges the two stores into
//! one list wherever a screen shows both. The text of a local
//! decision never reaches the service through it: the only way out is
//! moving it, which a person does ([`Hub::move_to_team`]) or tells an agent
//! to do ([`Hub::move_to_team_by_agent`]).
//!
//! When the service is not set up, not signed in to, or cannot be reached,
//! everything about this computer's decisions still works, and a call
//! that needs the service fails with [`HubError::Unavailable`], which says
//! which of the three it is.

mod changes;
mod merge;
mod team;
#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use decisions_core::api::{
    ActionResponse, ActionsResponse, AddCommentRequest, AddLinkRequest, AddLinkResponse,
    AddOptionRequest, AddPersonRequest, ApiError, AskRoadmapRunRequest, AskRoadmapRunResponse,
    CancelGradingRequest, CategoryResponse, ClaimGroupingRequest, ClaimGroupingResponse,
    ClaimJobResponse, ClaimQuestionNoticeResponse, ClaimRequest, ClaimRoadmapRunRequest,
    ClaimRoadmapRunResponse, CommentResponse, CompleteActionRequest, CompleteGroupingRequest,
    CompleteJobRequest, CompleteJobResponse, CompleteRoadmapRunRequest, ConfirmDraftRequest,
    ConfirmDraftResponse, ConfirmMeetingDraftRequest, ConfirmMeetingDraftResponse,
    ConfirmPlanRequest, CreateDeviceRequest, CreateDeviceResponse, CreateEpicRequest,
    CreateEpicResponse, DecideTogetherRequest, DecideTogetherResponse, DecisionResponse,
    DecisionView, DeferRequest, DeviceKind, DeviceToken, DevicesResponse,
    DiscardMeetingDraftRequest, DismissDraftRequest, DraftResponse, EditMeetingDraftRequest,
    EditOptionRequest, Empty, EpicResponse, ErrorCode, ExpectationResponse, ExpectationView,
    FailGroupingRequest, FailRequest, FailRoadmapRunRequest, FileDecisionRequest,
    FileDecisionResponse, FileDraftRequest, FileDraftResponse, FileExpectationRequest,
    FileExpectationResponse, FileMeetingRequest, FileMeetingResponse, FileQuestionRequest,
    FileQuestionResponse, FindDecisionsQuery, FindDecisionsResponse, GoogleClient,
    GroupingResponse, JobResponse, JobsResponse, JoinEpicRequest, JoinEpicResponse,
    LeaveEpicRequest, ListActionsQuery, ListDecisionsQuery, ListDevicesQuery, ListDraftsQuery,
    ListEventsQuery, ListExpectationsQuery, ListJobsQuery, ListMeetingsQuery, ListOrder,
    ListQuestionsQuery, ListRoadmapRunsQuery, LogEntry, MeResponse, MeetingResponse, MeetingView,
    MoveExpectationRequest, MoveQuestionRequest, NotADecisionRequest, NudgeSettingsView, Page,
    PeopleResponse, PersonResponse, PlanResponse, PreviewPlanRequest, PutCategoryRequest,
    PutNudgeSettingsRequest, PutTeamRequest, QaCoverageQuery, QaCoverageResponse, QuestionResponse,
    QuestionView, ReadFeedQuery, ReadRoadmapQuery, RecordOutcomeRequest, RecordOutcomeResponse,
    RegradeRequest, RegradeResponse, ReplaceRequest, ReportEpicIssuesRequest,
    ReportEpicIssuesResponse, ReportEpicItemsRequest, ReportEpicItemsResponse,
    ReportPullRequestsRequest, ReportPullRequestsResponse, ResumeRequest, RoadmapRunResponse,
    RoadmapRunsResponse, RoadmapView, StatusFilter, TeamResponse, TeamsResponse,
    UpdateDecisionRequest, UpdateEpicRequest, UpdateEpicResponse, VersionQuery, WithdrawRequest,
};
use decisions_core::decision::Visibility;
use decisions_core::edit::RuleError;
use decisions_core::expectation::Trace;
use decisions_core::feed::FeedPage;
use decisions_core::ids::{
    ActionId, CategoryName, DecisionId, DeviceId, DraftId, EpicId, ExpectationId, GroupingRunId,
    IdempotencyKey, JobId, LinkId, Login, MeetingDraftId, MeetingId, OptionId, QuestionId,
    RoadmapRunId, StoreKind, TeamName,
};
use decisions_core::inbox::InboxDraft;
use decisions_core::limits::{DEFAULT_FIND_LIMIT, MAX_PAGE_SIZE};
use decisions_core::port::{self, Endpoint};
use decisions_core::status::StatusKind;
use decisions_core::together::TogetherError;
use decisions_register::{StoreError, TickReport};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

pub use changes::{ChangeFeed, HubChange, LOCAL_POLL};
pub use team::{AgentMove, MoveReach, MoveStopped, MovedToTeam};

use crate::address::ServiceAddress;
use crate::client::{ClientError, ServiceClient};
use crate::local::{LocalCall, LocalRegister};
use crate::outbox::{FlushReport, Outbox, OutboxError, QueuedRequest};
use crate::paths::{DataDir, PathsError};

/// How reaching the team's service goes. Written in JSON as the UI's
/// `ConnectionState`: `connected`, `signedOut`, `unreachable`, `notSetUp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionState {
    /// Signed in and answering. Assumed, when there is an address and a
    /// token, until a call says otherwise.
    Connected,
    /// There is no token, or the service did not accept it.
    SignedOut,
    /// The address did not answer.
    Unreachable,
    /// There is no address yet.
    NotSetUp,
}

/// The team's service cannot be used right now, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Unavailable {
    /// Which of the three it is: never [`ConnectionState::Connected`].
    pub state: ConnectionState,
    /// One plain sentence saying what is wrong and what to do.
    pub message: String,
}

impl Unavailable {
    fn not_set_up() -> Self {
        Self {
            state: ConnectionState::NotSetUp,
            message: "The team's decisions service is not set up on this computer. Decisions kept only on this computer still work.".to_owned(),
        }
    }

    fn no_token() -> Self {
        Self {
            state: ConnectionState::SignedOut,
            message: "This computer is not signed in to the decisions service.".to_owned(),
        }
    }

    fn token_refused() -> Self {
        Self {
            state: ConnectionState::SignedOut,
            message: "The decisions service did not accept this device's token. Sign in again."
                .to_owned(),
        }
    }

    fn unreachable() -> Self {
        Self {
            state: ConnectionState::Unreachable,
            message:
                "The decisions service could not be reached. Check your connection and try again."
                    .to_owned(),
        }
    }
}

/// Why a call on the hub failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HubError {
    /// A register refused the call: the team's service or this computer's.
    #[error("{0}")]
    Api(ApiError),
    /// The call needs the team's service, which cannot be used right now.
    #[error("{0}")]
    Unavailable(Unavailable),
    /// Something else went wrong. The text is for a log.
    #[error("{0}")]
    Failed(String),
}

impl HubError {
    /// The error as the contract's one error body, for a caller that
    /// speaks only that: the UI. A service that cannot be used is
    /// `unavailable`, or `unauthorized` when it is the sign-in that is
    /// missing.
    pub fn into_api_error(self) -> ApiError {
        match self {
            HubError::Api(error) => error,
            HubError::Unavailable(unavailable) => {
                let code = match unavailable.state {
                    ConnectionState::SignedOut => ErrorCode::Unauthorized,
                    _ => ErrorCode::Unavailable,
                };
                ApiError::new(code, unavailable.message)
            }
            HubError::Failed(_) => ApiError::new(
                ErrorCode::Unavailable,
                "Something went wrong reaching the decisions register. Try again.",
            ),
        }
    }
}

impl From<ApiError> for HubError {
    fn from(error: ApiError) -> Self {
        HubError::Api(error)
    }
}

/// What the hub is given to reach the team's service with.
#[derive(Debug, Clone)]
pub enum Service {
    /// There is no address.
    NotSetUp,
    /// There is an address and no token.
    SignedOut,
    /// A client, ready to call.
    Ready(ServiceClient),
}

/// A value read from both stores. When the service could not be used and
/// this computer's register could, the value holds this computer's part
/// alone, and `team_missing` says why the rest is not there.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged<T> {
    /// What was read.
    pub value: T,
    /// Set when the team's part is missing from `value`.
    pub team_missing: Option<Unavailable>,
}

/// What came of a filing.
#[derive(Debug, Clone, PartialEq)]
pub enum Filed<T> {
    /// A store took it. This is its answer.
    Done(T),
    /// The service could not be reached, so the filing waits in the
    /// outbox and is sent when it can be. Sending it again with the same
    /// key files nothing new.
    Queued {
        /// The key it was filed with and waits under.
        key: IdempotencyKey,
    },
}

/// How reaching the service goes, checked just now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    /// The service's address, or `None` when it is not set up.
    pub address: Option<String>,
    /// How it went.
    pub state: ConnectionState,
    /// Who the service knows this device as, when connected.
    pub me: Option<MeResponse>,
    /// For every state but connected: what is wrong and what to do.
    pub message: Option<String>,
}

/// Why the hub could not be opened from its files.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The folder could not be made.
    #[error(transparent)]
    Paths(#[from] PathsError),
    /// The local register's file could not be opened.
    #[error("the local register could not be opened: {0}")]
    Local(#[from] StoreError),
    /// The outbox's file could not be opened.
    #[error(transparent)]
    Outbox(#[from] OutboxError),
    /// The client for the service could not be made.
    #[error(transparent)]
    Client(#[from] ClientError),
}

/// What [`Hub::open`] is told.
#[derive(Debug, Clone)]
pub struct HubSetup {
    /// The service's address, already checked. `None` when it is not set
    /// up.
    pub address: Option<ServiceAddress>,
    /// This device's token. The app reads its own from the system
    /// keychain and hands it in; the tool reads the agent token from the
    /// environment or its file. `None` when signed out.
    pub token: Option<DeviceToken>,
    /// The person: who this computer's register acts as.
    pub login: Login,
    /// What this program is to the registers: the person's own device, or
    /// a tool for agents, which can never answer a decision.
    pub kind: DeviceKind,
    /// False on a phone: there is no local register there.
    pub with_local: bool,
}

type Clock = Box<dyn Fn() -> DateTime<Utc> + Send + Sync>;

struct Inner {
    service: Service,
    local: Option<LocalRegister>,
    outbox: Outbox,
    login: Login,
    state: watch::Sender<ConnectionState>,
    clock: Clock,
    #[cfg(any(test, feature = "testing"))]
    calls: std::sync::Mutex<std::collections::BTreeSet<&'static str>>,
}

/// The hub. Cheap to clone; every clone is the same hub.
#[derive(Clone)]
pub struct Hub {
    inner: Arc<Inner>,
}

impl fmt::Debug for Hub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The client's own form hides its token.
        f.debug_struct("Hub")
            .field("service", &self.inner.service)
            .field("local", &self.inner.local.is_some())
            .field("login", &self.inner.login.as_str())
            .field("state", &*self.inner.state.borrow())
            .finish()
    }
}

/// True for a failure that passes by itself: the service gave no answer,
/// said it cannot answer right now (`unavailable`, which it answers for
/// any failure of its database, a busy one included), or asked for a pause
/// (`rate_limited`). Nothing was decided about what was asked, so the same
/// call may be made again later.
///
/// This is the one place that knows. A runner tries its call again on a
/// later pass after such a failure instead of reading it as the register's
/// "no". What a filing is queued for is narrower: see [`can_queue`].
pub fn can_wait(error: &HubError) -> bool {
    match error {
        HubError::Unavailable(unavailable) => unavailable.state == ConnectionState::Unreachable,
        HubError::Api(error) => {
            matches!(error.code, ErrorCode::Unavailable | ErrorCode::RateLimited)
        }
        HubError::Failed(_) => false,
    }
}

/// True for a failure a filing is kept in the outbox for: the service gave
/// no answer, or said it cannot answer right now. Narrower than
/// [`can_wait`] on purpose: a filing the service asks to wait with
/// (`rate_limited`) is not queued. Whoever filed is told, and files again.
fn can_queue(error: &HubError) -> bool {
    match error {
        HubError::Api(error) => error.code == ErrorCode::Unavailable,
        other => can_wait(other),
    }
}

/// The store a piece of work or a draft is in, read from its id: this
/// computer's register starts the ids it gives with `l`.
fn store_of(id: &str, local_prefix: &str) -> StoreKind {
    if id.starts_with(local_prefix) {
        StoreKind::Local
    } else {
        StoreKind::Service
    }
}

impl Hub {
    /// A hub over what it is given: the way to the service (or why there
    /// is none), this computer's register (none on a phone), the outbox,
    /// and the person's login.
    pub fn new(
        service: Service,
        local: Option<LocalRegister>,
        outbox: Outbox,
        login: Login,
    ) -> Self {
        Self::with_clock(service, local, outbox, login, Utc::now)
    }

    /// The same, reading the time from `clock`: for tests of what depends
    /// on the time in this computer's register. The service reads its own
    /// clock.
    pub fn with_clock(
        service: Service,
        local: Option<LocalRegister>,
        outbox: Outbox,
        login: Login,
        clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
    ) -> Self {
        let state = match &service {
            Service::NotSetUp => ConnectionState::NotSetUp,
            Service::SignedOut => ConnectionState::SignedOut,
            Service::Ready(_) => ConnectionState::Connected,
        };
        Self {
            inner: Arc::new(Inner {
                service,
                local,
                outbox,
                login,
                state: watch::Sender::new(state),
                clock: Box::new(clock),
                #[cfg(any(test, feature = "testing"))]
                calls: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            }),
        }
    }

    /// Opens the hub from the files in `dir`: the local register and
    /// the outbox are opened (and created, owner-only, when they are not
    /// there), and a client is made for the service when there is an
    /// address and a token.
    pub fn open(dir: &DataDir, setup: HubSetup) -> Result<Self, OpenError> {
        dir.ensure()?;
        let local = if setup.with_local {
            Some(LocalRegister::open(
                &dir.local_register(),
                setup.login.clone(),
                setup.kind,
            )?)
        } else {
            None
        };
        let outbox = Outbox::open(&dir.outbox())?;
        let service = match (setup.address, setup.token) {
            (None, _) => Service::NotSetUp,
            (Some(_), None) => Service::SignedOut,
            (Some(address), Some(token)) => Service::Ready(ServiceClient::new(address, token)?),
        };
        Ok(Self::new(service, local, outbox, setup.login))
    }

    /// The person the hub acts for.
    pub fn login(&self) -> &Login {
        &self.inner.login
    }

    /// True when there is a local register on this device.
    pub fn has_local(&self) -> bool {
        self.inner.local.is_some()
    }

    /// The service's address, when it is set up.
    pub fn address(&self) -> Option<&ServiceAddress> {
        match &self.inner.service {
            Service::Ready(client) => Some(client.address()),
            _ => None,
        }
    }

    /// The outbox, to list what waits in it and what was refused.
    pub fn outbox(&self) -> &Outbox {
        &self.inner.outbox
    }

    /// How reaching the service went the last time it was tried. It costs
    /// nothing; [`Hub::check_connection`] asks the service.
    pub fn connection_state(&self) -> ConnectionState {
        *self.inner.state.borrow()
    }

    fn now(&self) -> DateTime<Utc> {
        (self.inner.clock)()
    }

    fn set_state(&self, state: ConnectionState) {
        self.inner.state.send_if_modified(|held| {
            let changed = *held != state;
            *held = state;
            changed
        });
    }

    /// Notes what a failed call says about the connection, and words the
    /// failure for whoever asked.
    fn note(&self, error: ClientError) -> HubError {
        match error {
            ClientError::Api(error) => {
                // The service answered: it is there, whatever it said.
                self.set_state(ConnectionState::Connected);
                HubError::Api(error)
            }
            ClientError::Unauthorized => {
                self.set_state(ConnectionState::SignedOut);
                HubError::Unavailable(Unavailable::token_refused())
            }
            ClientError::Unreachable(_) => {
                self.set_state(ConnectionState::Unreachable);
                HubError::Unavailable(Unavailable::unreachable())
            }
            ClientError::Failed(text) => HubError::Failed(text),
        }
    }

    fn client(&self) -> Result<&ServiceClient, HubError> {
        match &self.inner.service {
            Service::Ready(client) => Ok(client),
            Service::NotSetUp => Err(HubError::Unavailable(Unavailable::not_set_up())),
            Service::SignedOut => Err(HubError::Unavailable(Unavailable::no_token())),
        }
    }

    fn local(&self) -> Result<&LocalRegister, HubError> {
        self.inner.local.as_ref().ok_or_else(|| {
            HubError::Api(ApiError::new(
                ErrorCode::NotFound,
                "Local decisions are kept on the computer they were filed on. This device has none.",
            ))
        })
    }

    #[cfg(any(test, feature = "testing"))]
    fn trace(&self, call: &'static str) {
        self.inner
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(call);
    }

    #[cfg(not(any(test, feature = "testing")))]
    fn trace(&self, _call: &'static str) {}

    /// The name of every call this hub has made on either store, for a
    /// test that checks what a program can reach.
    #[cfg(any(test, feature = "testing"))]
    pub fn calls_made(&self) -> Vec<&'static str> {
        self.inner
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .copied()
            .collect()
    }

    /// Sends one call to the service, noting what the answer says about
    /// the connection. Every call to the service goes through here.
    async fn send<E: Endpoint>(
        &self,
        client: &ServiceClient,
        path: &E::Path,
        request: &E::Request,
    ) -> Result<E::Response, HubError> {
        self.trace(E::NAME);
        match client.call::<E>(path, request).await {
            Ok(response) => {
                self.set_state(ConnectionState::Connected);
                Ok(response)
            }
            Err(error) => Err(self.note(error)),
        }
    }

    /// Makes the call `E` on the team's service. What waits in the outbox
    /// is sent first, at most once every thirty seconds.
    async fn team<E: Endpoint>(
        &self,
        path: &E::Path,
        request: &E::Request,
    ) -> Result<E::Response, HubError> {
        let client = self.client()?;
        if self.inner.outbox.flush_is_due()
            && let Ok(report) = self.flush_with(client).await
            && matches!(report.stopped, Some(ClientError::Unreachable(_)))
        {
            // The service gave no answer a moment ago: asking again would
            // only wait for the same silence a second time.
            return Err(HubError::Unavailable(Unavailable::unreachable()));
        }
        // Anything else about the flush is best effort: what could not be
        // sent keeps waiting, and the call that was asked for is made.
        self.send::<E>(client, path, request).await
    }

    /// Makes the call `E` on this computer's register.
    async fn here<E: LocalCall>(
        &self,
        path: E::Path,
        request: E::Request,
    ) -> Result<E::Response, HubError> {
        let local = self.local()?;
        self.trace(E::NAME);
        Ok(local.call::<E>(path, request, self.now()).await?)
    }

    /// Makes the call `E` on the store named.
    async fn on<E: LocalCall>(
        &self,
        store: StoreKind,
        path: E::Path,
        request: E::Request,
    ) -> Result<E::Response, HubError> {
        match store {
            StoreKind::Service => self.team::<E>(&path, &request).await,
            StoreKind::Local => self.here::<E>(path, request).await,
        }
    }

    /// The service's part of a read of both stores. When the service
    /// cannot be used and this computer's register can answer, the part
    /// is missing and the reason is handed back; otherwise the failure
    /// stands.
    async fn team_part<E: Endpoint>(
        &self,
        path: &E::Path,
        request: &E::Request,
    ) -> Result<(Option<E::Response>, Option<Unavailable>), HubError> {
        match self.team::<E>(path, request).await {
            Ok(response) => Ok((Some(response), None)),
            Err(HubError::Unavailable(unavailable)) if self.has_local() => {
                Ok((None, Some(unavailable)))
            }
            Err(error) => Err(error),
        }
    }

    /// This computer's part of a read of both stores, when it has a
    /// register.
    async fn local_part<E: LocalCall>(
        &self,
        path: E::Path,
        request: E::Request,
    ) -> Result<Option<E::Response>, HubError> {
        if self.has_local() {
            Ok(Some(self.here::<E>(path, request).await?))
        } else {
            Ok(None)
        }
    }

    async fn flush_with(&self, client: &ServiceClient) -> Result<FlushReport, HubError> {
        self.trace(port::FileDecision::NAME);
        self.trace(port::FileDraft::NAME);
        let report = self
            .inner
            .outbox
            .flush(client, self.now())
            .await
            .map_err(|error| HubError::Failed(error.to_string()))?;
        match &report.stopped {
            Some(error) => {
                self.note(error.clone());
            }
            None if !report.sent.is_empty() || !report.refused.is_empty() => {
                self.set_state(ConnectionState::Connected);
            }
            None => {}
        }
        Ok(report)
    }

    // ------------------------------------------------------------------
    // The connection, and the outbox.

    /// Asks the service who this device is, and says how that went.
    pub async fn check_connection(&self) -> Connection {
        let address = self.address().map(|address| address.as_str().to_owned());
        let asked = match self.client() {
            Ok(client) => self.send::<port::WhoAmI>(client, &(), &Empty {}).await,
            Err(error) => Err(error),
        };
        match asked {
            Ok(me) => Connection {
                address,
                state: ConnectionState::Connected,
                me: Some(me),
                message: None,
            },
            Err(HubError::Unavailable(unavailable)) => Connection {
                address,
                state: unavailable.state,
                me: None,
                message: Some(unavailable.message),
            },
            Err(error) => Connection {
                address,
                state: ConnectionState::Unreachable,
                me: None,
                message: Some(error.to_string()),
            },
        }
    }

    /// Sends what waits in the outbox, now, whenever the last flush was.
    pub async fn flush(&self) -> Result<FlushReport, HubError> {
        let client = self.client()?;
        self.flush_with(client).await
    }

    /// The periodic step of this computer's register: deferred decisions
    /// whose date has come are brought back. A program that stays open
    /// runs it about once a minute. `None` when this device has no
    /// register.
    pub async fn tick_local(&self) -> Result<Option<TickReport>, HubError> {
        match &self.inner.local {
            Some(local) => Ok(Some(local.tick(self.now()).await?)),
            None => Ok(None),
        }
    }

    // ------------------------------------------------------------------
    // Reads.

    /// Who the caller is, as the service knows this device. With no
    /// service to ask it is the person the hub was opened for, not an
    /// admin and with no device, so this computer's register still works.
    pub async fn who_am_i(&self) -> Result<MeResponse, HubError> {
        match self.team::<port::WhoAmI>(&(), &Empty {}).await {
            Ok(me) => Ok(me),
            Err(HubError::Unavailable(_)) => Ok(MeResponse {
                login: self.inner.login.clone(),
                admin: false,
                dcg: false,
                device: None,
            }),
            Err(error) => Err(error),
        }
    }

    /// "Needs me": the decisions that wait on the person, as decider, as a
    /// colleague who was involved or to agree to an override, from both
    /// stores, in core's order (the team's before the local ones, then the
    /// higher level, then the lower number). Who a decision waits on is
    /// asked of core again here: a service from before colleagues could be
    /// involved does not know the filter and answers with everyone's.
    pub async fn needs_me(&self) -> Result<Merged<Vec<DecisionView>>, HubError> {
        let query = |cursor: Option<String>| ListDecisionsQuery {
            waits_on: Some(self.inner.login.clone()),
            status: Some(StatusFilter(vec![StatusKind::NeedsYou])),
            order: Some(ListOrder::Importance),
            cursor,
            limit: Some(MAX_PAGE_SIZE),
            ..ListDecisionsQuery::default()
        };
        let mut views: Vec<DecisionView> = Vec::new();
        let mut cursor = None;
        let team_missing = loop {
            match self
                .team_part::<port::ListDecisions>(&(), &query(cursor))
                .await?
            {
                (Some(page), _) => {
                    views.extend(page.items);
                    cursor = page.next_cursor;
                    if cursor.is_none() {
                        break None;
                    }
                }
                (None, missing) => break missing,
            }
        };
        let mut cursor = None;
        while let Some(page) = self
            .local_part::<port::ListDecisions>((), query(cursor))
            .await?
        {
            views.extend(page.items);
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        views.retain(|view| view.decision.waits_on().contains(&&self.inner.login));
        views.sort_by(|a, b| ListOrder::Importance.compare(a, b));
        Ok(Merged {
            value: views,
            team_missing,
        })
    }

    /// Lists decisions from both stores, a page at a time, in the order
    /// the query asks for. The cursor of a page is the hub's own (see the
    /// `merge` module): pass it back unchanged for the next page.
    pub async fn list(
        &self,
        query: ListDecisionsQuery,
    ) -> Result<Merged<Page<DecisionView>>, HubError> {
        let order = query.order.unwrap_or_default();
        let page_of = |cursor: Option<String>, limit: u32| ListDecisionsQuery {
            cursor,
            limit: Some(limit),
            ..query.clone()
        };
        merge::merge_pages(
            query.limit,
            query.cursor.as_deref(),
            self.has_local(),
            |cursor, limit| {
                let query = page_of(cursor, limit);
                async move { self.team::<port::ListDecisions>(&(), &query).await }
            },
            |cursor, limit| self.here::<port::ListDecisions>((), page_of(cursor, limit)),
            |a, b| order.compare(a, b),
        )
        .await
    }

    /// Reads one decision, from the store its id names.
    pub async fn read(&self, id: &DecisionId) -> Result<DecisionResponse, HubError> {
        self.on::<port::ReadDecision>(id.store(), id.clone(), Empty {})
            .await
    }

    /// Looks in both stores for decisions like one about to be filed. The
    /// two stores' matches are taken in turn, each store's best first.
    pub async fn find(
        &self,
        query: FindDecisionsQuery,
    ) -> Result<Merged<FindDecisionsResponse>, HubError> {
        let limit = query
            .limit
            .unwrap_or(DEFAULT_FIND_LIMIT)
            .clamp(1, MAX_PAGE_SIZE) as usize;
        let (team, team_missing) = self.team_part::<port::FindDecisions>(&(), &query).await?;
        let local = self.local_part::<port::FindDecisions>((), query).await?;
        let mut team = team
            .map(|found| found.decisions)
            .unwrap_or_default()
            .into_iter();
        let mut local = local
            .map(|found| found.decisions)
            .unwrap_or_default()
            .into_iter();
        let mut decisions = Vec::new();
        loop {
            let (a, b) = (team.next(), local.next());
            if a.is_none() && b.is_none() {
                break;
            }
            decisions.extend(a);
            decisions.extend(b);
        }
        decisions.truncate(limit);
        Ok(Merged {
            value: FindDecisionsResponse { decisions },
            team_missing,
        })
    }

    /// Lists events, newest first, a page at a time: one decision's
    /// history, read from its store, or the log of both stores merged.
    pub async fn events(&self, query: ListEventsQuery) -> Result<Merged<Page<LogEntry>>, HubError> {
        if let Some(decision) = &query.decision {
            // One decision's history lives in one store, and pages with
            // that store's own cursor.
            let page = self
                .on::<port::ListEvents>(decision.store(), (), query.clone())
                .await?;
            return Ok(Merged {
                value: page,
                team_missing: None,
            });
        }
        let page_of = |cursor: Option<String>, limit: u32| ListEventsQuery {
            cursor,
            limit: Some(limit),
            ..query.clone()
        };
        merge::merge_pages(
            query.limit,
            query.cursor.as_deref(),
            self.has_local(),
            |cursor, limit| {
                let query = page_of(cursor, limit);
                async move { self.team::<port::ListEvents>(&(), &query).await }
            },
            |cursor, limit| self.here::<port::ListEvents>((), page_of(cursor, limit)),
            |a: &LogEntry, b: &LogEntry| b.event.at.cmp(&a.event.at),
        )
        .await
    }

    /// Lists the person's inbox drafts from both stores, newest first, a
    /// page at a time.
    pub async fn inbox(
        &self,
        query: ListDraftsQuery,
    ) -> Result<Merged<Page<InboxDraft>>, HubError> {
        let page_of = |cursor: Option<String>, limit: u32| ListDraftsQuery {
            cursor,
            limit: Some(limit),
            ..query.clone()
        };
        merge::merge_pages(
            query.limit,
            query.cursor.as_deref(),
            self.has_local(),
            |cursor, limit| {
                let query = page_of(cursor, limit);
                async move { self.team::<port::ListDrafts>(&(), &query).await }
            },
            |cursor, limit| self.here::<port::ListDrafts>((), page_of(cursor, limit)),
            |a: &InboxDraft, b: &InboxDraft| b.found_at.cmp(&a.found_at),
        )
        .await
    }

    /// What an answer would run, without recording it.
    pub async fn preview_plan(
        &self,
        id: &DecisionId,
        request: PreviewPlanRequest,
    ) -> Result<PlanResponse, HubError> {
        self.on::<port::PreviewPlan>(id.store(), id.clone(), request)
            .await
    }

    /// The actions a decision's answer planned.
    pub async fn actions(&self, id: &DecisionId) -> Result<ActionsResponse, HubError> {
        self.on::<port::ListDecisionActions>(id.store(), id.clone(), Empty {})
            .await
    }

    // ------------------------------------------------------------------
    // Filing.

    /// Files a decision where its visibility says it belongs: a
    /// local one in this computer's register, where it stays, and a
    /// team one in the service. A team filing the service cannot be
    /// reached for is kept in the outbox and answered with
    /// [`Filed::Queued`].
    pub async fn file(
        &self,
        request: FileDecisionRequest,
    ) -> Result<Filed<FileDecisionResponse>, HubError> {
        match request.filing.visibility {
            Visibility::Local => Ok(Filed::Done(
                self.here::<port::FileDecision>((), request).await?,
            )),
            Visibility::Team | Visibility::Restricted => {
                match self.team::<port::FileDecision>(&(), &request).await {
                    Ok(filed) => Ok(Filed::Done(filed)),
                    Err(error) if can_queue(&error) => {
                        self.queue(QueuedRequest::Decision(request)).await
                    }
                    Err(error) => Err(error),
                }
            }
        }
    }

    /// Puts a draft in the person's inbox, in the store its proposed
    /// decision would live in. A team draft the service cannot be reached
    /// for is kept in the outbox.
    pub async fn file_draft(
        &self,
        request: FileDraftRequest,
    ) -> Result<Filed<FileDraftResponse>, HubError> {
        match request.filing.visibility {
            Visibility::Local => Ok(Filed::Done(
                self.here::<port::FileDraft>((), request).await?,
            )),
            Visibility::Team | Visibility::Restricted => match self
                .team::<port::FileDraft>(&(), &request)
                .await
            {
                Ok(filed) => Ok(Filed::Done(filed)),
                Err(error) if can_queue(&error) => self.queue(QueuedRequest::Draft(request)).await,
                Err(error) => Err(error),
            },
        }
    }

    /// Keeps a filing for later. When even that fails, the caller is told
    /// that nothing was kept.
    async fn queue<T>(&self, request: QueuedRequest) -> Result<Filed<T>, HubError> {
        let client = self.client()?;
        let key = request.key().clone();
        match self
            .inner
            .outbox
            .enqueue(client.address(), request, self.now())
            .await
        {
            Ok(_) => Ok(Filed::Queued { key }),
            Err(error) => Err(HubError::Unavailable(Unavailable {
                state: ConnectionState::Unreachable,
                message: format!(
                    "The decisions service could not be reached, and the filing could not be kept to send later ({error}). Nothing was filed."
                ),
            })),
        }
    }

    // ------------------------------------------------------------------
    // Describing a decision.

    /// Changes fields of a decision.
    pub async fn update(
        &self,
        id: &DecisionId,
        request: UpdateDecisionRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::UpdateDecision>(id.store(), id.clone(), request)
            .await
    }

    /// Adds an option.
    pub async fn add_option(
        &self,
        id: &DecisionId,
        request: AddOptionRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::AddOption>(id.store(), id.clone(), request)
            .await
    }

    /// Replaces an option.
    pub async fn edit_option(
        &self,
        id: &DecisionId,
        option: &OptionId,
        request: EditOptionRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::EditOption>(id.store(), (id.clone(), option.clone()), request)
            .await
    }

    /// Removes an option.
    pub async fn remove_option(
        &self,
        id: &DecisionId,
        option: &OptionId,
        query: VersionQuery,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::RemoveOption>(id.store(), (id.clone(), option.clone()), query)
            .await
    }

    /// Adds a link.
    pub async fn add_link(
        &self,
        id: &DecisionId,
        request: AddLinkRequest,
    ) -> Result<AddLinkResponse, HubError> {
        self.on::<port::AddLink>(id.store(), id.clone(), request)
            .await
    }

    /// Removes a link.
    pub async fn remove_link(
        &self,
        id: &DecisionId,
        link: &LinkId,
        query: VersionQuery,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::RemoveLink>(id.store(), (id.clone(), link.clone()), query)
            .await
    }

    /// Comments on a decision. A local decision keeps its comments
    /// on this computer.
    pub async fn comment(
        &self,
        id: &DecisionId,
        request: AddCommentRequest,
    ) -> Result<CommentResponse, HubError> {
        self.on::<port::AddComment>(id.store(), id.clone(), request)
            .await
    }

    /// Asks for a decision to be graded: the first time, or again.
    pub async fn request_regrade(
        &self,
        id: &DecisionId,
        request: RegradeRequest,
    ) -> Result<RegradeResponse, HubError> {
        self.on::<port::RequestRegrade>(id.store(), id.clone(), request)
            .await
    }

    /// Cancels the grading of a decision that waits for a computer.
    pub async fn cancel_grading(
        &self,
        id: &DecisionId,
        request: CancelGradingRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::CancelGrading>(id.store(), id.clone(), request)
            .await
    }

    // ------------------------------------------------------------------
    // Answering and closing. Answering, putting aside and settling drafts
    // are a person's: a hub opened for a tool for agents is refused each of
    // these by the register it asks. Withdrawing, replacing and "not a
    // decision" are open to it within core's limits
    // (`Decision::close_by_agent`), which the register holds it to.

    /// Records the decider's answer.
    pub async fn record_outcome(
        &self,
        id: &DecisionId,
        request: RecordOutcomeRequest,
    ) -> Result<RecordOutcomeResponse, HubError> {
        self.on::<port::RecordOutcome>(id.store(), id.clone(), request)
            .await
    }

    /// Makes one step of deciding with colleagues, in the team's service. A
    /// local decision is on one computer, so core refuses it.
    pub async fn decide_together(
        &self,
        id: &DecisionId,
        request: DecideTogetherRequest,
    ) -> Result<DecideTogetherResponse, HubError> {
        if id.store() == StoreKind::Local {
            return Err(HubError::Api(RuleError::from(TogetherError::Local).into()));
        }
        self.team::<port::DecideTogether>(id, &request).await
    }

    /// The decider's "confirm once": lets the planned actions run.
    pub async fn confirm_plan(
        &self,
        id: &DecisionId,
        request: ConfirmPlanRequest,
    ) -> Result<ActionsResponse, HubError> {
        self.on::<port::ConfirmPlan>(id.store(), id.clone(), request)
            .await
    }

    /// Puts a decision aside until a date or an event.
    pub async fn defer(
        &self,
        id: &DecisionId,
        request: DeferRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::Defer>(id.store(), id.clone(), request)
            .await
    }

    /// Brings a deferred decision back.
    pub async fn resume(
        &self,
        id: &DecisionId,
        request: ResumeRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::Resume>(id.store(), id.clone(), request)
            .await
    }

    /// Withdraws a decision.
    pub async fn withdraw(
        &self,
        id: &DecisionId,
        request: WithdrawRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::Withdraw>(id.store(), id.clone(), request)
            .await
    }

    /// Says another decision took this one's place.
    pub async fn replace(
        &self,
        id: &DecisionId,
        request: ReplaceRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::Replace>(id.store(), id.clone(), request)
            .await
    }

    /// Marks a decision "not a decision".
    pub async fn not_a_decision(
        &self,
        id: &DecisionId,
        request: NotADecisionRequest,
    ) -> Result<DecisionResponse, HubError> {
        self.on::<port::MarkNotADecision>(id.store(), id.clone(), request)
            .await
    }

    /// Confirms an inbox draft into a decision, in the store the draft is
    /// in.
    pub async fn confirm_draft(
        &self,
        draft: &DraftId,
        request: ConfirmDraftRequest,
    ) -> Result<ConfirmDraftResponse, HubError> {
        self.on::<port::ConfirmDraft>(store_of(draft.as_str(), "li_"), draft.clone(), request)
            .await
    }

    /// Dismisses an inbox draft.
    pub async fn dismiss_draft(
        &self,
        draft: &DraftId,
        request: DismissDraftRequest,
    ) -> Result<DraftResponse, HubError> {
        self.on::<port::DismissDraft>(store_of(draft.as_str(), "li_"), draft.clone(), request)
            .await
    }

    // ------------------------------------------------------------------
    // People and devices: the team's service only.

    /// The people who may sign in to the service.
    pub async fn people(&self) -> Result<PeopleResponse, HubError> {
        self.team::<port::ListPeople>(&(), &Empty {}).await
    }

    /// Lets a person sign in.
    pub async fn add_person(&self, request: AddPersonRequest) -> Result<PersonResponse, HubError> {
        self.team::<port::AddPerson>(&(), &request).await
    }

    /// Takes a person off the list.
    pub async fn remove_person(&self, login: &Login) -> Result<Empty, HubError> {
        self.team::<port::RemovePerson>(login, &Empty {}).await
    }

    /// The person's devices, or everyone's for an admin who asks.
    pub async fn devices(&self, query: ListDevicesQuery) -> Result<DevicesResponse, HubError> {
        self.team::<port::ListDevices>(&(), &query).await
    }

    /// Makes a token for a device. A device's token cannot: the service
    /// answers this only to a person signed in through a browser.
    pub async fn create_device(
        &self,
        request: CreateDeviceRequest,
    ) -> Result<CreateDeviceResponse, HubError> {
        self.team::<port::CreateDevice>(&(), &request).await
    }

    /// Revokes a device's token.
    pub async fn revoke_device(&self, device: &DeviceId) -> Result<Empty, HubError> {
        self.team::<port::RevokeDevice>(device, &Empty {}).await
    }

    // ------------------------------------------------------------------
    // Expectations and teams: the team's service only. An expectation is
    // between two people, so there is none on this computer alone, and
    // nothing here waits in the outbox: one that could not be sent is the
    // person's to send again.

    /// Expects something of another person or of a team. The caller is
    /// who expects it.
    pub async fn file_expectation(
        &self,
        request: FileExpectationRequest,
    ) -> Result<FileExpectationResponse, HubError> {
        self.team::<port::FileExpectation>(&(), &request).await
    }

    /// Lists expectations, newest first, a page at a time.
    pub async fn expectations(
        &self,
        query: ListExpectationsQuery,
    ) -> Result<Page<ExpectationView>, HubError> {
        self.team::<port::ListExpectations>(&(), &query).await
    }

    /// Reads one expectation.
    pub async fn expectation(&self, id: &ExpectationId) -> Result<ExpectationResponse, HubError> {
        self.team::<port::ReadExpectation>(id, &Empty {}).await
    }

    /// Makes one move on an expectation: agree, decline, ask a follow-up,
    /// offer another date and the rest.
    pub async fn move_expectation(
        &self,
        id: &ExpectationId,
        request: MoveExpectationRequest,
    ) -> Result<ExpectationResponse, HubError> {
        self.team::<port::MoveExpectation>(id, &request).await
    }

    /// Follows an expectation down its sub-expectations to why it is late
    /// or was not met.
    pub async fn trace_expectation(&self, id: &ExpectationId) -> Result<Trace, HubError> {
        self.team::<port::TraceExpectation>(id, &Empty {}).await
    }

    /// The teams an expectation can be of.
    pub async fn teams(&self) -> Result<TeamsResponse, HubError> {
        self.team::<port::ListTeams>(&(), &Empty {}).await
    }

    /// Creates a team or replaces what it holds. Admins only.
    pub async fn put_team(
        &self,
        name: &TeamName,
        request: PutTeamRequest,
    ) -> Result<TeamResponse, HubError> {
        self.team::<port::PutTeam>(name, &request).await
    }

    /// Removes a team. Admins only.
    pub async fn remove_team(&self, name: &TeamName) -> Result<Empty, HubError> {
        self.team::<port::RemoveTeam>(name, &Empty {}).await
    }

    // ------------------------------------------------------------------
    // Questions: the team's service only, for the same reason. A question
    // is between two people, and one that could not be sent is the
    // person's to send again.

    /// Asks a question of another person or of a team. The caller is who
    /// asks.
    pub async fn file_question(
        &self,
        request: FileQuestionRequest,
    ) -> Result<FileQuestionResponse, HubError> {
        self.team::<port::FileQuestion>(&(), &request).await
    }

    /// Lists questions, newest first, a page at a time.
    pub async fn questions(
        &self,
        query: ListQuestionsQuery,
    ) -> Result<Page<QuestionView>, HubError> {
        self.team::<port::ListQuestions>(&(), &query).await
    }

    /// Reads one question.
    pub async fn question(&self, id: &QuestionId) -> Result<QuestionResponse, HubError> {
        self.team::<port::ReadQuestion>(id, &Empty {}).await
    }

    /// Makes one move on a question: answer, ask back, clarify, add
    /// context or withdraw.
    pub async fn move_question(
        &self,
        id: &QuestionId,
        request: MoveQuestionRequest,
    ) -> Result<QuestionResponse, HubError> {
        self.team::<port::MoveQuestion>(id, &request).await
    }

    /// For a runner: takes a question's answer for this computer, which
    /// then tells the question's threads. Answers with the message.
    pub async fn claim_question_notice(
        &self,
        id: &QuestionId,
    ) -> Result<ClaimQuestionNoticeResponse, HubError> {
        self.team::<port::ClaimQuestionNotice>(id, &Empty {}).await
    }

    /// For a runner: gives that answer back after sending failed.
    pub async fn release_question_notice(
        &self,
        id: &QuestionId,
    ) -> Result<QuestionResponse, HubError> {
        self.team::<port::ReleaseQuestionNotice>(id, &Empty {})
            .await
    }

    // ------------------------------------------------------------------
    // The roadmap: the team's service only. It is the team's shared plan,
    // so there is none on this computer alone, and nothing here waits in
    // the outbox: a change that could not be sent is the person's to make
    // again.

    /// The roadmap: every category with its epics, and what is in each
    /// epic's way.
    pub async fn roadmap(&self, query: ReadRoadmapQuery) -> Result<RoadmapView, HubError> {
        self.team::<port::ReadRoadmap>(&(), &query).await
    }

    /// Reads one epic.
    pub async fn epic(&self, id: &EpicId) -> Result<EpicResponse, HubError> {
        self.team::<port::ReadEpic>(id, &Empty {}).await
    }

    /// Makes an epic by hand. The caller is who made it.
    pub async fn create_epic(
        &self,
        request: CreateEpicRequest,
    ) -> Result<CreateEpicResponse, HubError> {
        self.team::<port::CreateEpic>(&(), &request).await
    }

    /// Changes fields of an epic.
    pub async fn update_epic(
        &self,
        id: &EpicId,
        request: UpdateEpicRequest,
    ) -> Result<UpdateEpicResponse, HubError> {
        self.team::<port::UpdateEpic>(id, &request).await
    }

    /// Joins an item to an epic.
    pub async fn join_epic(
        &self,
        id: &EpicId,
        request: JoinEpicRequest,
    ) -> Result<JoinEpicResponse, HubError> {
        self.team::<port::JoinEpic>(id, &request).await
    }

    /// Takes an item out of an epic.
    pub async fn leave_epic(
        &self,
        id: &EpicId,
        request: LeaveEpicRequest,
    ) -> Result<EpicResponse, HubError> {
        self.team::<port::LeaveEpic>(id, &request).await
    }

    /// Creates a category of the roadmap, or replaces its title and
    /// summary.
    pub async fn put_category(
        &self,
        name: &CategoryName,
        request: PutCategoryRequest,
    ) -> Result<CategoryResponse, HubError> {
        self.team::<port::PutCategory>(name, &request).await
    }

    /// Removes a category. Its epics are then in none.
    pub async fn remove_category(&self, name: &CategoryName) -> Result<Empty, HubError> {
        self.team::<port::RemoveCategory>(name, &Empty {}).await
    }

    /// Reports what the app saw of the epic issues on GitHub, to the
    /// team's service only: the roadmap is not on this computer. A report
    /// holds what GitHub shows of each issue (its title, state, milestone
    /// and sub-issue counts), and nothing of a decision.
    pub async fn report_epic_issues(
        &self,
        request: ReportEpicIssuesRequest,
    ) -> Result<ReportEpicIssuesResponse, HubError> {
        self.team::<port::ReportEpicIssues>(&(), &request).await
    }

    /// Reports what the app saw on GitHub of the issues and pull requests
    /// in epics, to the team's service only: their titles and where each
    /// stands. Nothing of a decision is in it, and nothing waits in the
    /// outbox.
    pub async fn report_epic_items(
        &self,
        request: ReportEpicItemsRequest,
    ) -> Result<ReportEpicItemsResponse, HubError> {
        self.team::<port::ReportEpicItems>(&(), &request).await
    }

    /// Asks the team's service for a run of the roadmap's automatic
    /// grouping, for this computer. The request holds the open issues and
    /// pull requests the app read from GitHub, by authors the project
    /// trusts: their titles, labels, milestones and numbers, and nothing
    /// else of them. Refused while a run is in flight or the last one
    /// started too short a time ago.
    pub async fn claim_grouping(
        &self,
        request: ClaimGroupingRequest,
    ) -> Result<ClaimGroupingResponse, HubError> {
        self.team::<port::ClaimGrouping>(&(), &request).await
    }

    /// Hands in the report the thread of a grouping run returned. Only
    /// the computer that holds the run may.
    pub async fn complete_grouping(
        &self,
        run: &GroupingRunId,
        request: CompleteGroupingRequest,
    ) -> Result<GroupingResponse, HubError> {
        self.team::<port::CompleteGrouping>(run, &request).await
    }

    /// Reports that a grouping run failed.
    pub async fn fail_grouping(
        &self,
        run: &GroupingRunId,
        request: FailGroupingRequest,
    ) -> Result<GroupingResponse, HubError> {
        self.team::<port::FailGrouping>(run, &request).await
    }

    // ------------------------------------------------------------------
    // Runs of roadmap jobs ("What's left?", QA): the team's service only, as
    // the roadmap is. A person asks and stops; a computer of theirs takes
    // the run, hands its thread's report in, or fails it.

    /// Asks for a run about one epic or one category, for a computer of
    /// the caller's to run. A run of the same kind about the same scope
    /// that waits or runs is answered instead.
    pub async fn ask_roadmap_run(
        &self,
        request: AskRoadmapRunRequest,
    ) -> Result<AskRoadmapRunResponse, HubError> {
        self.team::<port::AskRoadmapRun>(&(), &request).await
    }

    /// Lists runs: the latest of each kind and scope, with the last answer
    /// beside it.
    pub async fn roadmap_runs(
        &self,
        query: ListRoadmapRunsQuery,
    ) -> Result<RoadmapRunsResponse, HubError> {
        self.team::<port::ListRoadmapRuns>(&(), &query).await
    }

    /// Reads one run.
    pub async fn roadmap_run(&self, run: &RoadmapRunId) -> Result<RoadmapRunResponse, HubError> {
        self.team::<port::ReadRoadmapRun>(run, &Empty {}).await
    }

    /// Takes a run that waits, for this computer. Answers with what its
    /// thread is given.
    pub async fn claim_roadmap_run(
        &self,
        run: &RoadmapRunId,
        request: ClaimRoadmapRunRequest,
    ) -> Result<ClaimRoadmapRunResponse, HubError> {
        self.team::<port::ClaimRoadmapRun>(run, &request).await
    }

    /// Hands in the report the thread of a run returned. Only the computer
    /// that holds the run may.
    pub async fn complete_roadmap_run(
        &self,
        run: &RoadmapRunId,
        request: CompleteRoadmapRunRequest,
    ) -> Result<RoadmapRunResponse, HubError> {
        self.team::<port::CompleteRoadmapRun>(run, &request).await
    }

    /// Reports that a run failed.
    pub async fn fail_roadmap_run(
        &self,
        run: &RoadmapRunId,
        request: FailRoadmapRunRequest,
    ) -> Result<RoadmapRunResponse, HubError> {
        self.team::<port::FailRoadmapRun>(run, &request).await
    }

    /// Stops a run that waits or runs. Only the person who asked for it.
    pub async fn stop_roadmap_run(
        &self,
        run: &RoadmapRunId,
    ) -> Result<RoadmapRunResponse, HubError> {
        self.team::<port::StopRoadmapRun>(run, &Empty {}).await
    }

    /// What QA has shown of the epics of one epic, one category or every
    /// open epic, with the branch a QA run of it would test.
    pub async fn qa_coverage(
        &self,
        query: QaCoverageQuery,
    ) -> Result<QaCoverageResponse, HubError> {
        self.team::<port::ReadQaCoverage>(&(), &query).await
    }

    // ------------------------------------------------------------------
    // The feed: the team's service only. It is what other tools of the
    // team's read of the team's register, so nothing of this computer's is
    // ever in it.

    /// One page of the feed: the team's open and recently closed
    /// decisions, questions and expectations, with whose move each is and
    /// what waits on it.
    pub async fn feed(&self, query: ReadFeedQuery) -> Result<FeedPage, HubError> {
        self.team::<port::ReadFeed>(&(), &query).await
    }

    // ------------------------------------------------------------------
    // Slack nudges: the team's service only. It is the one that sends
    // them, about expectations and questions, which live only there.

    /// The person's own nudge settings, whether the service sends nudges,
    /// and what it last set out to send them.
    pub async fn nudge_settings(&self) -> Result<NudgeSettingsView, HubError> {
        self.team::<port::ReadNudgeSettings>(&(), &Empty {}).await
    }

    /// Changes the person's own nudge settings.
    pub async fn put_nudge_settings(
        &self,
        request: PutNudgeSettingsRequest,
    ) -> Result<NudgeSettingsView, HubError> {
        self.team::<port::PutNudgeSettings>(&(), &request).await
    }

    // ------------------------------------------------------------------
    // The team's Google OAuth client: the team's service only. The
    // operator sets it there once, and each person's own app asks for it,
    // so nobody copies it into a file on their own computer.

    /// The team's Google OAuth client, for this app to sign the person in
    /// to Google with; none when the service was given none. Keep the
    /// answer in memory only: never write it to a file or a log.
    pub async fn google_client(&self) -> Result<Option<GoogleClient>, HubError> {
        self.team::<port::ReadGoogleClient>(&(), &Empty {})
            .await
            .map(|view: decisions_core::api::GoogleClientView| view.client)
    }

    // ------------------------------------------------------------------
    // Meetings: the team's service only, and only ever the caller's own.
    // A meeting is handed in after its drafting thread finished, without
    // the meeting text, and nothing of it waits in the outbox: a hand-in
    // that could not be sent is tried again by the runner with the same
    // key.

    /// Hands in a meeting with the drafts a thread made of it. The caller
    /// is its owner. The same key hands it in once.
    pub async fn file_meeting(
        &self,
        request: FileMeetingRequest,
    ) -> Result<FileMeetingResponse, HubError> {
        self.team::<port::FileMeeting>(&(), &request).await
    }

    /// Lists the caller's own meetings, newest first, a page at a time.
    pub async fn meetings(&self, query: ListMeetingsQuery) -> Result<Page<MeetingView>, HubError> {
        self.team::<port::ListMeetings>(&(), &query).await
    }

    /// Reads one of the caller's meetings.
    pub async fn meeting(&self, id: &MeetingId) -> Result<MeetingResponse, HubError> {
        self.team::<port::ReadMeeting>(id, &Empty {}).await
    }

    /// Replaces what a new draft of a meeting proposes.
    pub async fn edit_meeting_draft(
        &self,
        meeting: &MeetingId,
        draft: &MeetingDraftId,
        request: EditMeetingDraftRequest,
    ) -> Result<MeetingResponse, HubError> {
        self.team::<port::EditMeetingDraft>(&(meeting.clone(), draft.clone()), &request)
            .await
    }

    /// Confirms a new draft: the caller files the record it proposes.
    pub async fn confirm_meeting_draft(
        &self,
        meeting: &MeetingId,
        draft: &MeetingDraftId,
        request: ConfirmMeetingDraftRequest,
    ) -> Result<ConfirmMeetingDraftResponse, HubError> {
        self.team::<port::ConfirmMeetingDraft>(&(meeting.clone(), draft.clone()), &request)
            .await
    }

    /// Throws a new draft away.
    pub async fn discard_meeting_draft(
        &self,
        meeting: &MeetingId,
        draft: &MeetingDraftId,
        request: DiscardMeetingDraftRequest,
    ) -> Result<MeetingResponse, HubError> {
        self.team::<port::DiscardMeetingDraft>(&(meeting.clone(), draft.clone()), &request)
            .await
    }

    // ------------------------------------------------------------------
    // For a runner: the work this computer may take.

    /// The actions that are for this person's computers, from both
    /// stores: the ones this device could take now, or all of them.
    pub async fn list_actions(&self, claimable: bool) -> Result<Merged<ActionsResponse>, HubError> {
        let query = ListActionsQuery {
            claimable: Some(claimable),
        };
        let (team, team_missing) = self.team_part::<port::ListActions>(&(), &query).await?;
        let local = self.local_part::<port::ListActions>((), query).await?;
        let mut actions = team.map(|found| found.actions).unwrap_or_default();
        actions.extend(local.map(|found| found.actions).unwrap_or_default());
        Ok(Merged {
            value: ActionsResponse { actions },
            team_missing,
        })
    }

    /// Takes an action, or renews the hold on it.
    pub async fn claim_action(
        &self,
        action: &ActionId,
        request: ClaimRequest,
    ) -> Result<ActionResponse, HubError> {
        self.on::<port::ClaimAction>(store_of(action.as_str(), "la_"), action.clone(), request)
            .await
    }

    /// Reports that an action ran.
    pub async fn complete_action(
        &self,
        action: &ActionId,
        request: CompleteActionRequest,
    ) -> Result<ActionResponse, HubError> {
        self.on::<port::CompleteAction>(store_of(action.as_str(), "la_"), action.clone(), request)
            .await
    }

    /// Reports that an action failed.
    pub async fn fail_action(
        &self,
        action: &ActionId,
        request: FailRequest,
    ) -> Result<ActionResponse, HubError> {
        self.on::<port::FailAction>(store_of(action.as_str(), "la_"), action.clone(), request)
            .await
    }

    /// The grading jobs that are for this person's computers, from both
    /// stores: the ones this device should take now, or all of them.
    pub async fn list_jobs(&self, claimable: bool) -> Result<Merged<JobsResponse>, HubError> {
        let query = ListJobsQuery {
            claimable: Some(claimable),
        };
        let (team, team_missing) = self.team_part::<port::ListJobs>(&(), &query).await?;
        let local = self.local_part::<port::ListJobs>((), query).await?;
        let mut jobs = team.map(|found| found.jobs).unwrap_or_default();
        jobs.extend(local.map(|found| found.jobs).unwrap_or_default());
        Ok(Merged {
            value: JobsResponse { jobs },
            team_missing,
        })
    }

    /// Takes a grading job, or renews the hold on it.
    pub async fn claim_job(
        &self,
        job: &JobId,
        request: ClaimRequest,
    ) -> Result<ClaimJobResponse, HubError> {
        self.on::<port::ClaimJob>(store_of(job.as_str(), "lj_"), job.clone(), request)
            .await
    }

    /// Hands in the grading a job produced.
    pub async fn complete_job(
        &self,
        job: &JobId,
        request: CompleteJobRequest,
    ) -> Result<CompleteJobResponse, HubError> {
        self.on::<port::CompleteJob>(store_of(job.as_str(), "lj_"), job.clone(), request)
            .await
    }

    /// Reports that a grading job failed.
    pub async fn fail_job(
        &self,
        job: &JobId,
        request: FailRequest,
    ) -> Result<JobResponse, HubError> {
        self.on::<port::FailJob>(store_of(job.as_str(), "lj_"), job.clone(), request)
            .await
    }

    /// Reports what the app saw of pull requests to both stores, since a
    /// decision in either may link them. A report holds only repository
    /// names, numbers, states and commit ids, nothing of a decision.
    pub async fn report_pull_requests(
        &self,
        request: ReportPullRequestsRequest,
    ) -> Result<Merged<ReportPullRequestsResponse>, HubError> {
        let (team, team_missing) = self
            .team_part::<port::ReportPullRequests>(&(), &request)
            .await?;
        let local = self
            .local_part::<port::ReportPullRequests>((), request)
            .await?;
        let mut changed = team.map(|report| report.changed).unwrap_or_default();
        changed.extend(local.map(|report| report.changed).unwrap_or_default());
        Ok(Merged {
            value: ReportPullRequestsResponse { changed },
            team_missing,
        })
    }
}
