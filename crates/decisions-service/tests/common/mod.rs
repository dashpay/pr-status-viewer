//! What the service's tests share: a service over a register in memory, a
//! stand-in for GitHub, a fake Slack, and short ways to call the service in
//! process.
//! Nothing here opens a socket or leaves the machine.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use chrono::Utc;
use decisions_core::api::{ApiError, DeviceKind, FileDecisionRequest, TYPES, TYPES_HEADER};
use decisions_core::decision::{DecisionOption, OptionEffort, OptionSource, Pick, Visibility};
use decisions_core::filing::NewDecision;
use decisions_core::ids::{IdempotencyKey, Login, OptionId, Repo, SlackUserId, StoreKind};
use decisions_register::{Register, SqliteStore};
use decisions_service::app::{self, AppState, Options};
use decisions_service::auth::{PRELOGIN_COOKIE, SESSION_COOKIE};
use decisions_service::config::{Secret, SignInConfig};
use decisions_service::github::{BoxFuture, GithubError, GithubUser, SignInApi};
use decisions_service::slack::{BoxFuture as SlackFuture, SlackApi, SlackError};
use http_body_util::BodyExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tower::ServiceExt;

pub const ORIGIN: &str = "https://decisions.example.org";
pub const CLIENT_ID: &str = "Iv23liTEST";
pub const CLIENT_SECRET: &str = "the-client-secret-0123456789";
pub const CODE: &str = "the-code-GitHub-sent-back";
pub const GITHUB_TOKEN: &str = "ghu_the-token-GitHub-gave";

pub fn login(text: &str) -> Login {
    Login::parse(text).unwrap()
}

/// A service over a register in memory, with `sam` (an admin), `ana` and
/// `bob` on the list.
pub struct Fixture {
    pub app: Router,
    pub state: Arc<AppState>,
}

fn register() -> Register {
    let register = Register::new(SqliteStore::in_memory().unwrap(), StoreKind::Service).unwrap();
    for name in ["sam", "ana", "bob"] {
        register
            .operator_add_person(
                &login(name),
                false,
                decisions_register::Marks::default(),
                Utc::now(),
            )
            .unwrap();
    }
    register
}

/// A service with sign-in off.
pub fn service(options: Options) -> Fixture {
    let state = Arc::new(AppState::new(register(), options));
    Fixture {
        app: app::router(state.clone()),
        state,
    }
}

/// A service with sign-in on, against the stand-in for GitHub.
pub fn service_with_signin(github: &FakeGithub, options: Options) -> Fixture {
    let config = SignInConfig {
        client_id: CLIENT_ID.to_owned(),
        client_secret: Secret::new(CLIENT_SECRET),
        origin: ORIGIN.to_owned(),
    };
    let state =
        Arc::new(AppState::new(register(), options).with_signin(config, Arc::new(github.clone())));
    Fixture {
        app: app::router(state.clone()),
        state,
    }
}

impl Fixture {
    /// A token for a new device of `who`, their own.
    pub fn token(&self, who: &str, name: &str) -> String {
        self.token_of_kind(who, name, DeviceKind::Person)
    }

    /// A token for the tool `who`'s agents use: it files and never
    /// answers.
    pub fn agent_token(&self, who: &str, name: &str) -> String {
        self.token_of_kind(who, name, DeviceKind::Agent)
    }

    fn token_of_kind(&self, who: &str, name: &str, kind: DeviceKind) -> String {
        self.state
            .register()
            .operator_create_device(&login(who), name, kind, Utc::now())
            .unwrap()
            .token
            .expose()
            .to_owned()
    }
}

/// An answer, read to its end.
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The answer as the type the contract says it is.
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {} {}", self.status, self.text()))
    }

    /// The answer as the contract's error.
    pub fn error(&self) -> ApiError {
        self.json()
    }

    pub fn header(&self, name: header::HeaderName) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }

    /// The `Set-Cookie` header that sets `name`, if there is one.
    pub fn set_cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .find(|value| value.starts_with(&format!("{name}=")))
            .map(String::from)
    }
}

/// The value of a `Set-Cookie` header.
pub fn cookie_value(set_cookie: &str) -> String {
    set_cookie
        .split(';')
        .next()
        .and_then(|pair| pair.split_once('='))
        .map(|(_, value)| value.to_owned())
        .unwrap()
}

/// A request in the making.
pub struct Call {
    request: axum::http::request::Builder,
    body: Vec<u8>,
}

pub fn call(method: Method, path: &str) -> Call {
    Call {
        request: Request::builder().method(method).uri(path),
        body: Vec::new(),
    }
}

pub fn get(path: &str) -> Call {
    call(Method::GET, path)
}

pub fn post(path: &str) -> Call {
    call(Method::POST, path)
}

impl Call {
    pub fn bearer(mut self, token: &str) -> Self {
        self.request = self
            .request
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        self
    }

    pub fn header(mut self, name: header::HeaderName, value: &str) -> Self {
        self.request = self.request.header(name, value);
        self
    }

    /// As a program that can read restricted decisions, which says so.
    pub fn types(mut self) -> Self {
        self.request = self.request.header(TYPES_HEADER, TYPES);
        self
    }

    pub fn session(self, id: &str) -> Self {
        self.header(header::COOKIE, &format!("{SESSION_COOKIE}={id}"))
    }

    pub fn prelogin(self, id: &str) -> Self {
        self.header(header::COOKIE, &format!("{PRELOGIN_COOKIE}={id}"))
    }

    pub fn origin(self, origin: &str) -> Self {
        self.header(header::ORIGIN, origin)
    }

    pub fn json<T: Serialize>(mut self, body: &T) -> Self {
        self.body = serde_json::to_vec(body).unwrap();
        self.request = self
            .request
            .header(header::CONTENT_TYPE, "application/json");
        self
    }

    pub fn raw(mut self, body: &[u8]) -> Self {
        self.body = body.to_vec();
        self
    }

    /// Sends the request to the service in process, without reading the
    /// answer's body.
    pub async fn open(self, app: &Router) -> axum::response::Response {
        let request = self.request.body(Body::from(self.body)).unwrap();
        app.clone().oneshot(request).await.unwrap()
    }

    /// Sends the request and reads the whole answer.
    pub async fn send(self, app: &Router) -> Reply {
        let response = self.open(app).await;
        let (parts, body) = response.into_parts();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: body.collect().await.unwrap().to_bytes().to_vec(),
        }
    }
}

pub fn option(id: &str) -> DecisionOption {
    DecisionOption {
        id: OptionId::parse(id).unwrap(),
        title: format!("Option {id}"),
        what_it_means: format!("What {id} means."),
        pros: vec![format!("Pro of {id}.")],
        cons: vec![format!("Con of {id}.")],
        what_happens_next: format!("Next for {id}."),
        effort: OptionEffort::Small,
        can_be_undone: true,
        source: OptionSource::Filer,
    }
}

/// A complete team filing for `sam` to answer.
pub fn filing() -> NewDecision {
    NewDecision {
        question: "Which host should the service run on?".to_owned(),
        why_it_matters: "It sets who can reach the register and who keeps it running.".to_owned(),
        decider: Some(login("sam")),
        project: Some(Repo::parse("dashpay/platform").unwrap()),
        area: None,
        cannot_be_undone: false,
        grading_depth: Default::default(),
        options: vec![option("A"), option("B")],
        author_pick: Some(Pick {
            option: OptionId::parse("A").unwrap(),
            reason: "A is the least to operate.".to_owned(),
        }),
        links: Vec::new(),
        linked_decisions: Vec::new(),
        read_at: Vec::new(),
        due_at: None,
        visibility: Visibility::Team,
    }
}

pub fn file_request(name: &str, filing: NewDecision) -> FileDecisionRequest {
    FileDecisionRequest {
        key: IdempotencyKey::parse(&format!("key-{name}-0000")).unwrap(),
        filing,
        thread: None,
        moved: None,
    }
}

/// What the stand-in for GitHub was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Exchange { code: String, verifier: String },
    User { token: String },
    Revoke { token: String },
}

/// A stand-in for GitHub's three sign-in calls. It answers what it is
/// told to, and keeps what it was asked.
#[derive(Clone)]
pub struct FakeGithub {
    pub exchange: Arc<Mutex<Result<String, GithubError>>>,
    pub user: Arc<Mutex<Result<GithubUser, GithubError>>>,
    pub revoke: Arc<Mutex<Result<(), GithubError>>>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl FakeGithub {
    /// GitHub as it answers when `login` signs in.
    pub fn signing_in(login: &str) -> Self {
        Self {
            exchange: Arc::new(Mutex::new(Ok(GITHUB_TOKEN.to_owned()))),
            user: Arc::new(Mutex::new(Ok(GithubUser {
                id: 42,
                login: login.to_owned(),
            }))),
            revoke: Arc::new(Mutex::new(Ok(()))),
            asked: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    pub fn forget(&self) {
        self.asked.lock().unwrap().clear();
    }
}

impl SignInApi for FakeGithub {
    fn exchange<'a>(
        &'a self,
        code: &'a str,
        verifier: &'a str,
    ) -> BoxFuture<'a, Result<Secret, GithubError>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(Asked::Exchange {
                code: code.to_owned(),
                verifier: verifier.to_owned(),
            });
            self.exchange.lock().unwrap().clone().map(Secret::new)
        })
    }

    fn user<'a>(&'a self, token: &'a Secret) -> BoxFuture<'a, Result<GithubUser, GithubError>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(Asked::User {
                token: token.expose().to_owned(),
            });
            self.user.lock().unwrap().clone()
        })
    }

    fn revoke<'a>(&'a self, token: &'a Secret) -> BoxFuture<'a, Result<(), GithubError>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(Asked::Revoke {
                token: token.expose().to_owned(),
            });
            self.revoke.lock().unwrap().clone()
        })
    }
}

/// A sign-in that has been started: what the browser now holds.
pub struct Started {
    /// The id in the pre-login cookie.
    pub prelogin: String,
    /// The `state` GitHub was sent.
    pub state: String,
    /// The PKCE challenge GitHub was sent.
    pub challenge: String,
    /// The whole address the browser was sent to.
    pub location: String,
    /// The pre-login `Set-Cookie` header.
    pub set_cookie: String,
}

/// The value of one parameter of an address's query string.
pub fn query_value(address: &str, name: &str) -> Option<String> {
    let query = address.split_once('?')?.1;
    serde_urlencoded::from_str::<Vec<(String, String)>>(query)
        .ok()?
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

/// Starts a sign-in: `GET /auth/login`.
pub async fn start(app: &Router) -> Started {
    let reply = get("/auth/login").send(app).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text());
    let location = reply.header(header::LOCATION).unwrap().to_owned();
    let set_cookie = reply.set_cookie(PRELOGIN_COOKIE).unwrap();
    Started {
        prelogin: cookie_value(&set_cookie),
        state: query_value(&location, "state").unwrap(),
        challenge: query_value(&location, "code_challenge").unwrap(),
        location,
        set_cookie,
    }
}

/// Comes back from GitHub: `GET /auth/callback` with this query, and the
/// pre-login cookie when one is given.
pub async fn callback(app: &Router, prelogin: Option<&str>, query: &str) -> Reply {
    let mut call = get(&format!("/auth/callback?{query}"));
    if let Some(prelogin) = prelogin {
        call = call.prelogin(prelogin);
    }
    call.send(app).await
}

/// Signs in all the way, and returns the session's id.
pub async fn sign_in(app: &Router) -> String {
    let started = start(app).await;
    let reply = callback(
        app,
        Some(&started.prelogin),
        &format!("code={CODE}&state={}", started.state),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text());
    cookie_value(&reply.set_cookie(SESSION_COOKIE).unwrap())
}

/// A Slack that keeps every message and answers as it is told: with the
/// next scripted answer, or with success once there is none. Nothing is
/// ever sent to Slack from a test: every message goes here.
#[derive(Clone, Default)]
pub struct FakeSlack {
    answers: Arc<Mutex<std::collections::VecDeque<Result<(), SlackError>>>>,
    sent: Arc<Mutex<Vec<(String, String)>>>,
}

impl FakeSlack {
    /// The answer to the next message.
    pub fn answer(&self, answer: Result<(), SlackError>) {
        self.answers.lock().unwrap().push_back(answer);
    }

    /// Each message Slack took, as the member ID and the text.
    pub fn sent(&self) -> Vec<(String, String)> {
        self.sent.lock().unwrap().clone()
    }
}

impl SlackApi for FakeSlack {
    fn send<'a>(
        &'a self,
        to: &'a SlackUserId,
        text: &'a str,
    ) -> SlackFuture<'a, Result<(), SlackError>> {
        Box::pin(async move {
            let answer = self.answers.lock().unwrap().pop_front().unwrap_or(Ok(()));
            if answer.is_ok() {
                self.sent
                    .lock()
                    .unwrap()
                    .push((to.as_str().to_owned(), text.to_owned()));
            }
            answer
        })
    }
}
