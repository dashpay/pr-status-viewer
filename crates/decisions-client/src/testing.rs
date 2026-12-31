//! The real decisions service, run in process, for tests: the service's
//! own router over a register in memory, behind this crate's transport.
//! Nothing opens a socket, and a test can cut the "network" at will.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use chrono::{DateTime, Utc};
use decisions_core::Decision;
use decisions_core::api::{
    ApiError, ClaimRequest, CompleteJobRequest, DecisionView, DeviceKind, DeviceToken, ErrorCode,
    ListJobsQuery, RegradeRequest,
};
use decisions_core::ids::{DecisionId, DeviceId, Login, StoreKind};
use decisions_core::port::{ENDPOINTS, Method};
use decisions_register::{Caller, Register, SqliteStore};
use decisions_service::app::{self, AppState, Options};
use decisions_service::limit::{Rate, Rates};
use http_body_util::BodyExt;
use tower::ServiceExt;

use crate::address::ServiceAddress;
use crate::client::ServiceClient;
use crate::fixtures::{login, report_for, thread};
use crate::transport::{
    BoxFuture, Chunks, HttpRequest, HttpResponse, Streaming, Transport, TransportError,
};

/// The address the stand-in service is "at".
pub const TEST_ADDRESS: &str = "https://decisions.test";

/// Limits no test reaches by accident.
pub fn roomy() -> Options {
    let rate = Rate {
        max: 100_000,
        per: Duration::from_secs(60 * 60),
    };
    Options {
        rates: Rates {
            sign_in: rate,
            filings: rate,
            drafts: rate,
        },
        ..Options::default()
    }
}

/// The transport that carries requests to the service's router.
pub struct RouterTransport {
    router: Router,
    reachable: Arc<AtomicBool>,
    seen: Mutex<Vec<(Method, String)>>,
    /// The calls the service answers "cannot answer right now" to.
    busy: Mutex<Vec<&'static str>>,
    /// The calls whose answer is lost on the way back.
    losing: Mutex<Vec<&'static str>>,
}

impl RouterTransport {
    /// True when `request` is one of the calls `named` holds.
    fn is_among(named: &Mutex<Vec<&'static str>>, request: &HttpRequest) -> bool {
        call_name(request.method, &request.path()).is_some_and(|call| {
            named
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&call)
        })
    }

    /// Notes the request and turns it into one the router takes, or
    /// refuses it when the test has cut the network.
    fn accept(&self, request: &HttpRequest) -> Result<Request<Body>, TransportError> {
        if !self.reachable.load(Ordering::SeqCst) {
            return Err(TransportError::Unreachable("connection refused".to_owned()));
        }
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((request.method, request.path()));
        let uri = match request.query() {
            query if query.is_empty() => request.path(),
            query => format!("{}?{query}", request.path()),
        };
        let mut builder = Request::builder().method(request.method.as_str()).uri(uri);
        for (name, value) in &request.headers {
            builder = builder.header(*name, value);
        }
        if request.body.is_some() && request.header("content-type").is_none() {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
        }
        builder
            .body(Body::from(request.body.clone().unwrap_or_default()))
            .map_err(|error| TransportError::Other(error.to_string()))
    }

    async fn ask(&self, request: &HttpRequest) -> Result<axum::response::Response, TransportError> {
        let request = self.accept(request)?;
        // The router cannot fail: its error type has no values.
        match self.router.clone().oneshot(request).await {
            Ok(response) => Ok(response),
            Err(never) => match never {},
        }
    }
}

/// The body of a stream from the router. It breaks when the test cuts the
/// network, as a real connection would.
struct BodyChunks {
    body: Body,
    reachable: Arc<AtomicBool>,
    waiting: VecDeque<Vec<u8>>,
}

impl Chunks for BodyChunks {
    fn next(&mut self) -> BoxFuture<'_, Option<Result<Vec<u8>, TransportError>>> {
        Box::pin(async move {
            loop {
                if !self.reachable.load(Ordering::SeqCst) {
                    return Some(Err(TransportError::Unreachable(
                        "connection lost".to_owned(),
                    )));
                }
                if let Some(chunk) = self.waiting.pop_front() {
                    return Some(Ok(chunk));
                }
                // Looked at again every so often, so that cutting the
                // network also cuts a stream that is waiting.
                match tokio::time::timeout(Duration::from_millis(50), self.body.frame()).await {
                    Err(_) => {}
                    Ok(None) => return None,
                    Ok(Some(Err(error))) => {
                        return Some(Err(TransportError::Other(error.to_string())));
                    }
                    Ok(Some(Ok(frame))) => {
                        if let Ok(data) = frame.into_data() {
                            self.waiting.push_back(data.to_vec());
                        }
                    }
                }
            }
        })
    }
}

impl Transport for RouterTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            if Self::is_among(&self.busy, &request) {
                // It reached the service, which carried nothing out: what
                // the real one answers when its database fails or is busy.
                self.accept(&request)?;
                let busy = ApiError::new(
                    ErrorCode::Unavailable,
                    "The register cannot answer right now.",
                );
                return Ok(HttpResponse::new(
                    503,
                    serde_json::to_string(&busy).unwrap_or_else(|error| panic!("{error}")),
                ));
            }
            let response = self.ask(&request).await?;
            if Self::is_among(&self.losing, &request) {
                // The service carried the call out. Its answer never came.
                return Err(TransportError::Unreachable("connection lost".to_owned()));
            }
            let status = response.status().as_u16();
            let bytes = response
                .into_body()
                .collect()
                .await
                .map_err(|error| TransportError::Other(error.to_string()))?
                .to_bytes();
            Ok(HttpResponse {
                status,
                body: String::from_utf8_lossy(&bytes).into_owned(),
            })
        })
    }

    fn open(&self, request: HttpRequest) -> BoxFuture<'_, Result<Streaming, TransportError>> {
        Box::pin(async move {
            let response = self.ask(&request).await?;
            Ok(Streaming {
                status: response.status().as_u16(),
                body: Box::new(BodyChunks {
                    body: response.into_body(),
                    reachable: self.reachable.clone(),
                    waiting: VecDeque::new(),
                }),
            })
        })
    }
}

/// The team's service in memory, with a way in for tests.
pub struct TestService {
    state: Arc<AppState>,
    transport: Arc<RouterTransport>,
}

impl TestService {
    /// A service whose list holds `people`. The first is an admin.
    pub fn new(people: &[&str]) -> Self {
        Self::with_options(people, roomy())
    }

    /// The same, with the service's own options: its real rate limits,
    /// for one.
    pub fn with_options(people: &[&str], options: Options) -> Self {
        let store = SqliteStore::in_memory().unwrap_or_else(|error| panic!("{error}"));
        let register =
            Register::new(store, StoreKind::Service).unwrap_or_else(|error| panic!("{error}"));
        for name in people {
            register
                .operator_add_person(
                    &login(name),
                    false,
                    decisions_register::Marks::default(),
                    Utc::now(),
                )
                .unwrap_or_else(|error| panic!("{error}"));
        }
        let state = Arc::new(AppState::new(register, options));
        let transport = Arc::new(RouterTransport {
            router: app::router(state.clone()),
            reachable: Arc::new(AtomicBool::new(true)),
            seen: Mutex::new(Vec::new()),
            busy: Mutex::new(Vec::new()),
            losing: Mutex::new(Vec::new()),
        });
        Self { state, transport }
    }

    /// The address clients of this service are given.
    pub fn address(&self) -> ServiceAddress {
        ServiceAddress::parse(TEST_ADDRESS).unwrap_or_else(|error| panic!("{error}"))
    }

    /// The transport, to build a client by hand.
    pub fn transport(&self) -> Arc<RouterTransport> {
        self.transport.clone()
    }

    /// A token for a new device of `who`, of this kind.
    pub fn token(&self, who: &str, name: &str, kind: DeviceKind) -> DeviceToken {
        self.state
            .register()
            .operator_create_device(&login(who), name, kind, Utc::now())
            .unwrap_or_else(|error| panic!("{error:?}"))
            .token
    }

    /// A client that calls this service with `token`.
    pub fn client(&self, token: &DeviceToken) -> ServiceClient {
        ServiceClient::with_transport(self.address(), token.clone(), self.transport.clone())
            .unwrap_or_else(|error| panic!("{error}"))
    }

    /// Cuts the network, or mends it. While it is cut every request is
    /// refused as a connection would be, and open streams break.
    pub fn set_reachable(&self, reachable: bool) {
        self.transport.reachable.store(reachable, Ordering::SeqCst);
    }

    /// From now on the service answers each of `calls` (the names of
    /// `decisions_core::port`) as it does when its database fails or is
    /// busy: 503 with the `unavailable` error body, and nothing carried
    /// out. Every other call goes on as before. An empty list ends it.
    pub fn set_busy(&self, calls: &[&'static str]) {
        *self
            .transport
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = calls.to_vec();
    }

    /// From now on each of `calls` is carried out by the service and its
    /// answer is lost on the way back, as when the connection drops after
    /// the request arrived. An empty list ends it.
    pub fn lose_answers_of(&self, calls: &[&'static str]) {
        *self
            .transport
            .losing
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = calls.to_vec();
    }

    /// The register behind the service, to look at or to act on directly.
    pub fn register(&self) -> &Arc<Register> {
        self.state.register()
    }

    /// Every decision the service holds.
    pub fn decisions(&self) -> Vec<Decision> {
        self.register()
            .operator_export(Utc::now())
            .unwrap_or_else(|error| panic!("{error:?}"))
            .decisions
    }

    /// Every request that reached the service, as method and path.
    pub fn seen(&self) -> Vec<(Method, String)> {
        self.transport
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The names of the calls that reached the service, in order, each
    /// once per request. A request that matches no call is left out.
    pub fn calls(&self) -> Vec<&'static str> {
        self.seen()
            .iter()
            .filter_map(|(method, path)| call_name(*method, path))
            .collect()
    }

    /// Forgets the requests seen so far.
    pub fn forget_seen(&self) {
        self.transport
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Runs a grading of `decision` on a computer of `who` (the person it
    /// was filed for): asks for one when no job waits (nothing else ever
    /// does), and hands in a valid report.
    pub fn grade(&self, decision: &DecisionId, who: &str, now: DateTime<Utc>) -> DecisionView {
        grade(self.register(), decision, who, now)
    }
}

/// Runs a grading of `decision` on `register`, as a computer of `who`:
/// asks for one when no job waits, then takes it and hands in a report.
pub fn grade(
    register: &Register,
    decision: &DecisionId,
    who: &str,
    now: DateTime<Utc>,
) -> DecisionView {
    let device = DeviceId::parse("grader").unwrap_or_else(|error| panic!("{error}"));
    let grader = Caller::on_device(login(who), device, "The grading computer");
    register
        .request_regrade(&grader, decision, RegradeRequest::default(), now)
        .unwrap_or_else(|error| panic!("{error:?}"));
    let jobs = register
        .list_jobs(
            &grader,
            ListJobsQuery {
                claimable: Some(false),
            },
            now,
        )
        .unwrap_or_else(|error| panic!("{error:?}"))
        .jobs;
    let job = jobs
        .iter()
        .find(|job| &job.decision == decision && !job.is_finished())
        .unwrap_or_else(|| panic!("{decision} has no grading job waiting for {who}"));
    let claimed = register
        .claim_job(&grader, &job.id, ClaimRequest::default(), now)
        .unwrap_or_else(|error| panic!("{error:?}"));
    let held = register
        .read_decision(&grader, decision, now)
        .unwrap_or_else(|error| panic!("{error:?}"))
        .decision
        .decision;
    register
        .complete_job(
            &grader,
            &job.id,
            CompleteJobRequest {
                report: report_for(&held),
                model: "claude-fable-5-2".to_owned(),
                read_at: claimed.input.read_at,
                thread: thread("t-grader"),
            },
            now,
        )
        .unwrap_or_else(|error| panic!("{error:?}"))
        .decision
}

/// The name of the call that `method` on `path` is, if it is one.
pub fn call_name(method: Method, path: &str) -> Option<&'static str> {
    let parts: Vec<&str> = path.split('/').collect();
    // A literal route wins over one with a placeholder in the same place
    // (`/decisions/find` over `/decisions/{decision}`).
    let mut best: Option<(&'static str, usize)> = None;
    for endpoint in ENDPOINTS {
        if endpoint.method != method {
            continue;
        }
        let template: Vec<&str> = endpoint.route.split('/').collect();
        if template.len() != parts.len() {
            continue;
        }
        let matches = template
            .iter()
            .zip(&parts)
            .all(|(wanted, actual)| wanted.starts_with('{') || wanted == actual);
        if matches && best.is_none_or(|(_, held)| endpoint.path_args < held) {
            best = Some((endpoint.name, endpoint.path_args));
        }
    }
    best.map(|(name, _)| name)
}

/// The person a caller of the test service acts as, for building one by
/// hand.
pub fn person(name: &str) -> Login {
    login(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_name_the_call_a_request_is() {
        assert_eq!(
            call_name(Method::Get, "/api/v1/decisions/find"),
            Some("findDecisions")
        );
        assert_eq!(
            call_name(Method::Get, "/api/v1/decisions/D-12"),
            Some("readDecision")
        );
        assert_eq!(
            call_name(Method::Post, "/api/v1/decisions/D-12/outcome"),
            Some("recordOutcome")
        );
        assert_eq!(
            call_name(Method::Delete, "/api/v1/decisions/D-12/links/3"),
            Some("removeLink")
        );
        assert_eq!(
            call_name(Method::Get, "/api/v1/stream"),
            Some("changeStream")
        );
        assert_eq!(call_name(Method::Get, "/api/v1/nothing"), None);
        assert_eq!(call_name(Method::Put, "/api/v1/decisions"), None);
    }
}
