//! Starting a thread in T3 Code on another computer, for the decisions
//! runner: its projects (read), and the one acting call, `t3_thread_launch`.
//!
//! Both need a sign-in that can start threads (`oauth::Access::StartThreads`:
//! the user approved Supervised, Auto-accept edits or Auto there). That
//! level is the most a thread started from here may do, and T3 Code holds
//! it to that: PR Status asks for no runtime mode of its own.
//!
//! The acting call is written only with the runner's [`ActPermit`]
//! (`mcp::acting_message`), in a session of its own that is opened for it
//! and closed after it. It carries a `clientRequestId` made up for this one
//! start, so T3 Code makes one thread of it however the answer travels.
//! When the answer is lost, the outcome is unclear and nothing is sent
//! again: a thread may run.
//!
//! Never start a thread in a real T3 Code from tests, examples or scripts:
//! this is exercised on fakes only (`fake.rs`).

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::t3::actions::ActFailure;
use crate::t3::cli::ActPermit;

use super::address::RemoteUrl;
use super::http::RemoteHttp;
use super::keychain::{SecretStore, StoredSignIn};
use super::mcp::{McpError, McpSession, TOOL_PROJECT_LIST, TOOL_THREAD_LAUNCH};
use super::oauth::{Access, access_of};
use super::read::MSG_UNREACHABLE;
use super::{RemoteClient, clean_label};

/// Reading the projects ends within this.
pub const PROJECTS_LIMIT: Duration = Duration::from_secs(15);
/// Projects per page.
pub const PROJECTS_PAGE: u64 = 100;
/// At most this many pages of projects are read.
pub const MAX_PROJECT_PAGES: usize = 10;
/// How long T3 Code has to answer a start. Making the worktree can take a
/// while; past this the outcome is unclear.
pub const START_LIMIT: Duration = Duration::from_secs(180);

pub const MSG_NO_ADDRESS: &str = "No T3 Code on another computer is set up.";
pub const MSG_CANNOT_START: &str = "The sign-in to it only reads. To start threads there, disconnect, connect again and choose Supervised, Auto-accept edits or Auto.";
pub const MSG_SIGN_IN_AGAIN: &str = "PR Status is not signed in to it. Sign in again.";
pub const MSG_PROJECTS_FAILED: &str =
    "Its projects came back in a way PR Status does not understand.";
pub const MSG_START_REFUSED: &str = "It refused to start the thread.";
pub const MSG_START_UNCLEAR: &str =
    "It gave no clear answer to the start. Look in T3 Code there before trying again.";

/// One of the other computer's T3 Code projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteProject {
    /// T3 Code's own id of the project there.
    pub id: String,
    /// What T3 Code calls it.
    pub title: String,
    /// Its folder on that computer.
    pub root: String,
    /// The GitHub repository it is a clone of (`owner/name`), when T3 Code
    /// says so.
    pub repo: Option<String>,
}

/// The other computer, as far as starting a thread there goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteProjects {
    /// What that T3 Code calls itself, else its host name.
    pub label: String,
    /// Its projects, in T3 Code's order. Empty with `message` set.
    pub projects: Vec<RemoteProject>,
    /// Why the projects could not be read, in one plain sentence, when
    /// they could not.
    pub message: Option<String>,
}

/// What a thread on the other computer is started with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteStart {
    /// T3 Code's id of the project, from [`RemoteProject::id`].
    pub project_id: String,
    pub title: String,
    /// The thread's first message.
    pub message: String,
    /// Made up for this one start and sent as `clientRequestId`.
    pub request_id: String,
}

/// The arguments of one `t3_project_list` page.
pub fn project_page_args(cursor: u64) -> Value {
    json!({ "limit": PROJECTS_PAGE, "cursor": cursor })
}

/// The projects in one `t3_project_list` answer that a thread can be
/// started in: not archived, not deleted, with an id and a folder. `None`
/// when the answer is no list of projects at all.
pub fn projects_in(page: &Value) -> Option<Vec<RemoteProject>> {
    let listed = page.get("projects")?.as_array()?;
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let gone = |project: &Value, key: &str| project.get(key).is_some_and(|at| !at.is_null());
    Some(
        listed
            .iter()
            .filter(|project| !gone(project, "archivedAt") && !gone(project, "deletedAt"))
            .filter_map(|project| {
                let id = text(project, "id")?;
                let root = text(project, "workspaceRoot")?;
                let repo = project
                    .get("repositoryIdentity")
                    .filter(|identity| {
                        identity.get("provider").and_then(Value::as_str) == Some("github")
                    })
                    .and_then(|identity| {
                        Some(format!(
                            "{}/{}",
                            text(identity, "owner")?,
                            text(identity, "name")?
                        ))
                    });
                Some(RemoteProject {
                    title: text(project, "title").unwrap_or_else(|| root.clone()),
                    id,
                    root,
                    repo,
                })
            })
            .collect(),
    )
}

/// The arguments of the `t3_thread_launch` that starts `start`: a new
/// worktree of the project, from the base T3 Code picks for it. No model
/// and no runtime mode: the thread gets the project's own, capped by the
/// level the sign-in was approved at.
pub fn launch_args(start: &RemoteStart) -> Value {
    json!({
        "projectId": start.project_id,
        "title": start.title,
        "message": start.message,
        "workspaceStrategy": { "type": "worktree" },
        "clientRequestId": start.request_id,
    })
}

/// The thread's id in a `t3_thread_launch` answer.
pub fn launched_thread(answer: &Value) -> Option<String> {
    answer
        .get("threadId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

impl<H: RemoteHttp, K: SecretStore> RemoteClient<H, K> {
    /// The projects of T3 Code at `address` that a thread can be started
    /// in. `None` when there is nothing to offer: the address does not
    /// parse, there is no sign-in or it has ended, or it only reads. A
    /// computer that should answer and does not is still `Some`, with the
    /// reason in `message`.
    pub async fn projects(&self, address: &str) -> Option<RemoteProjects> {
        self.projects_at(address, Utc::now()).await
    }

    pub(crate) async fn projects_at(
        &self,
        address: &str,
        now: DateTime<Utc>,
    ) -> Option<RemoteProjects> {
        let url = RemoteUrl::parse(address).ok()?;
        let stored = self.starting_sign_in(&url, now).await.ok()?;
        let label = self.label_of(&url);
        let read = tokio::time::timeout(
            PROJECTS_LIMIT,
            self.fetch_projects(&url, &stored.access_token),
        )
        .await;
        let (projects, message) = match read {
            Ok(Ok(projects)) => (projects, None),
            Ok(Err(McpError::SignIn(why))) => {
                log::debug!("t3 remote: the token was refused for the projects ({why})");
                (Vec::new(), Some(MSG_SIGN_IN_AGAIN))
            }
            Ok(Err(McpError::Unreachable(why))) => {
                log::debug!("t3 remote: no answer for the projects ({why})");
                (Vec::new(), Some(MSG_UNREACHABLE))
            }
            Ok(Err(McpError::Failed(why))) => {
                log::debug!("t3 remote: the projects were not read ({why})");
                (Vec::new(), Some(MSG_PROJECTS_FAILED))
            }
            Err(_) => {
                log::debug!(
                    "t3 remote: no projects within {} s",
                    PROJECTS_LIMIT.as_secs()
                );
                (Vec::new(), Some(MSG_UNREACHABLE))
            }
        };
        Some(RemoteProjects {
            label,
            projects,
            message: message.map(str::to_owned),
        })
    }

    /// Starts one thread in T3 Code at `address` and answers with its id.
    /// Costs money: only the decisions runner calls it, with its permit.
    pub async fn start_thread(
        &self,
        permit: &ActPermit,
        address: &str,
        start: RemoteStart,
    ) -> Result<String, ActFailure> {
        self.start_thread_at(permit, address, start, Utc::now(), START_LIMIT)
            .await
    }

    pub(crate) async fn start_thread_at(
        &self,
        permit: &ActPermit,
        address: &str,
        start: RemoteStart,
        now: DateTime<Utc>,
        limit: Duration,
    ) -> Result<String, ActFailure> {
        let url = RemoteUrl::parse(address).map_err(|_| ActFailure::not_done(MSG_NO_ADDRESS))?;
        let stored = self
            .starting_sign_in(&url, now)
            .await
            .map_err(ActFailure::not_done)?;
        // Nothing has been sent that could start a thread until the
        // session is open, so a failure up to there is certain.
        let mut session = McpSession::open(&self.http, url.mcp_endpoint(), &stored.access_token)
            .await
            .map_err(|error| match error {
                McpError::SignIn(why) => {
                    log::debug!("t3 remote: the token was refused for a start ({why})");
                    ActFailure::not_done(MSG_SIGN_IN_AGAIN)
                }
                McpError::Unreachable(why) => {
                    log::debug!("t3 remote: no answer for a start ({why})");
                    ActFailure::not_done(MSG_UNREACHABLE)
                }
                McpError::Failed(why) => {
                    log::debug!("t3 remote: the session for a start was not opened ({why})");
                    ActFailure::not_done(MSG_START_REFUSED)
                }
            })?;
        let launched = tokio::time::timeout(
            limit,
            session.call_acting_tool(permit, TOOL_THREAD_LAUNCH, launch_args(&start)),
        )
        .await;
        let outcome = match launched {
            Ok(Ok(answer)) => launched_thread(&answer).ok_or_else(|| {
                log::debug!("t3 remote: the start's answer names no thread");
                ActFailure::unclear(MSG_START_UNCLEAR)
            }),
            // T3 Code said no before it started anything.
            Ok(Err(McpError::SignIn(why))) => {
                log::debug!("t3 remote: the start was refused ({why})");
                Err(ActFailure::not_done(MSG_SIGN_IN_AGAIN))
            }
            // A tool error is T3 Code's own refusal; any other answer that
            // cannot be read leaves it open whether a thread was made.
            Ok(Err(McpError::Failed(why))) if why.starts_with("tool error") => {
                log::debug!("t3 remote: the start was refused ({why})");
                Err(ActFailure::not_done(MSG_START_REFUSED))
            }
            Ok(Err(McpError::Failed(why) | McpError::Unreachable(why))) => {
                log::debug!("t3 remote: no clear answer to the start ({why})");
                Err(ActFailure::unclear(MSG_START_UNCLEAR))
            }
            Err(_) => {
                log::debug!(
                    "t3 remote: no answer to the start within {} s",
                    limit.as_secs()
                );
                return Err(ActFailure::unclear(MSG_START_UNCLEAR));
            }
        };
        session.close().await;
        outcome
    }

    /// What that T3 Code calls itself, as last read, else its host name.
    fn label_of(&self, url: &RemoteUrl) -> String {
        self.cached_label(url)
            .as_deref()
            .and_then(clean_label)
            .unwrap_or_else(|| url.host().to_owned())
    }

    /// The sign-in for `url` when it can start threads now. Else why not,
    /// in one sentence.
    async fn starting_sign_in(
        &self,
        url: &RemoteUrl,
        now: DateTime<Utc>,
    ) -> Result<StoredSignIn, &'static str> {
        let stored = match self.stored(url).await {
            Ok(Some(stored)) => stored,
            Ok(None) => return Err(MSG_SIGN_IN_AGAIN),
            Err(why) => {
                log::debug!("t3 remote: keychain read failed: {why}");
                return Err(MSG_SIGN_IN_AGAIN);
            }
        };
        if stored.expires_at <= now {
            return Err(MSG_SIGN_IN_AGAIN);
        }
        match access_of(&stored.scope) {
            Some(Access::StartThreads) => Ok(stored),
            Some(Access::ReadOnly) => Err(MSG_CANNOT_START),
            None => Err(MSG_SIGN_IN_AGAIN),
        }
    }

    /// Every page of projects, in one MCP session.
    async fn fetch_projects(
        &self,
        url: &RemoteUrl,
        token: &str,
    ) -> Result<Vec<RemoteProject>, McpError> {
        let mut session = McpSession::open(&self.http, url.mcp_endpoint(), token).await?;
        let listed = list_projects(&mut session).await;
        session.close().await;
        listed
    }
}

async fn list_projects<H: RemoteHttp>(
    session: &mut McpSession<'_, H>,
) -> Result<Vec<RemoteProject>, McpError> {
    let mut projects = Vec::new();
    let mut cursor: u64 = 0;
    for _ in 0..MAX_PROJECT_PAGES {
        let page = session
            .call_tool(TOOL_PROJECT_LIST, project_page_args(cursor))
            .await?;
        projects.extend(
            projects_in(&page)
                .ok_or_else(|| McpError::Failed("the answer is not a list of projects".into()))?,
        );
        match page.get("nextCursor").and_then(Value::as_u64) {
            Some(next) if next > cursor => cursor = next,
            _ => return Ok(projects),
        }
    }
    log::debug!("t3 remote: stopped after {MAX_PROJECT_PAGES} pages of projects");
    Ok(projects)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::t3::remote::fake::{FakeHttp, json_response, tool_ok};
    use crate::t3::remote::http::{HttpError, HttpResponse, Method};
    use crate::t3::remote::keychain::{self, FakeKeychain};

    const ADDRESS: &str = "https://studio.example.ts.net";
    const CAN_START: &str = "orchestration:read orchestration:operate";
    const PLATFORM: &str = "7c1d2e3f-0000-4000-8000-000000000001";

    /// Sets a stand-in for the other computer up for one case.
    type Setup = Box<dyn Fn(&FakeHttp)>;

    fn now() -> DateTime<Utc> {
        "2026-12-28T12:00:00Z".parse().unwrap()
    }

    fn signed_in(scope: &str, expires_at: &str) -> Arc<FakeKeychain> {
        let store = Arc::new(FakeKeychain::default());
        let url = RemoteUrl::parse(ADDRESS).unwrap();
        keychain::save(
            &*store,
            &url,
            &StoredSignIn {
                client_id: "client".into(),
                access_token: "token-1".into(),
                expires_at: expires_at.parse().unwrap(),
                scope: scope.into(),
            },
        )
        .unwrap();
        store
    }

    fn client(http: FakeHttp, store: Arc<FakeKeychain>) -> RemoteClient<FakeHttp, FakeKeychain> {
        RemoteClient::new(http, store)
    }

    fn listed() -> Value {
        serde_json::from_str(include_str!("../../../tests/fixtures/t3/project_list.json")).unwrap()
    }

    fn start() -> RemoteStart {
        RemoteStart {
            project_id: PLATFORM.into(),
            title: "E-2: Enroll the key.".into(),
            message: "You are doing work for sam.".into(),
            request_id: "pr-status-task-E-2-1".into(),
        }
    }

    fn launched() -> Value {
        tool_ok(json!({
            "threadId": "thr_remote",
            "link": "t3://thread/thr_remote",
            "projectId": PLATFORM,
            "modelSelection": {"instanceId": "claudeAgent", "model": "m"},
            "runId": "run_1",
            "status": "running"
        }))
    }

    #[test]
    fn keeps_the_projects_a_thread_can_be_started_in() {
        assert_eq!(
            projects_in(&listed()).unwrap(),
            vec![
                RemoteProject {
                    id: PLATFORM.into(),
                    title: "platform".into(),
                    root: "/Users/sam/src/platform".into(),
                    repo: Some("dashpay/platform".into()),
                },
                // No repository, and one that is not on GitHub: no `repo`.
                RemoteProject {
                    id: "7c1d2e3f-0000-4000-8000-000000000002".into(),
                    title: "Scratch notes".into(),
                    root: "/Users/sam/scratch".into(),
                    repo: None,
                },
                RemoteProject {
                    id: "7c1d2e3f-0000-4000-8000-000000000003".into(),
                    title: "mirror".into(),
                    root: "/Users/sam/src/mirror".into(),
                    repo: None,
                },
            ]
        );
        // Archived, deleted, and without an id or a folder: left out.
        assert_eq!(projects_in(&json!({"projects": []})).unwrap(), vec![]);
        // Not a list of projects at all.
        assert_eq!(projects_in(&json!({"threads": []})), None);
        assert_eq!(projects_in(&json!({"projects": "none"})), None);
    }

    #[test]
    fn starts_in_a_new_worktree_with_no_model_and_no_mode_of_its_own() {
        assert_eq!(
            launch_args(&start()),
            json!({
                "projectId": PLATFORM,
                "title": "E-2: Enroll the key.",
                "message": "You are doing work for sam.",
                "workspaceStrategy": {"type": "worktree"},
                "clientRequestId": "pr-status-task-E-2-1",
            })
        );
        assert_eq!(
            launched_thread(&json!({"threadId": " thr_1 "})),
            Some("thr_1".into())
        );
        assert_eq!(launched_thread(&json!({"threadId": ""})), None);
        assert_eq!(launched_thread(&json!({"thread": "thr_1"})), None);
    }

    #[tokio::test]
    async fn lists_every_page_of_projects_for_a_sign_in_that_can_start() {
        let http = FakeHttp::new();
        http.mcp_server(|tool, args| {
            assert_eq!(tool, "t3_project_list");
            assert_eq!(args["limit"], 100);
            match args["cursor"].as_u64().unwrap() {
                0 => {
                    let mut page = listed();
                    page["nextCursor"] = json!(7);
                    tool_ok(page)
                }
                7 => tool_ok(json!({"projects": [
                    {"id": "p-9", "title": "grovedb", "workspaceRoot": "/Users/sam/src/grovedb",
                     "repositoryIdentity": {"provider": "github", "owner": "dashpay", "name": "grovedb"}}
                ], "nextCursor": null})),
                other => panic!("unexpected cursor {other}"),
            }
        });
        let client = client(http, signed_in(CAN_START, "2027-01-20T00:00:00Z"));
        let found = client.projects_at(ADDRESS, now()).await.unwrap();
        // No label was read yet: the host stands in for it.
        assert_eq!(found.label, "studio.example.ts.net");
        assert_eq!(found.message, None);
        assert_eq!(
            found
                .projects
                .iter()
                .map(|p| p.title.as_str())
                .collect::<Vec<_>>(),
            ["platform", "Scratch notes", "mirror", "grovedb"]
        );
        // Only reads were sent, each with the token, to the host entered.
        assert_eq!(
            client.http.rpc_sent(),
            [
                "initialize",
                "notifications/initialized",
                "tools/call:t3_project_list",
                "tools/call:t3_project_list"
            ]
        );
        for request in client.http.sent.lock().unwrap().iter() {
            assert!(request.url.starts_with("https://studio.example.ts.net/"));
            assert_eq!(request.header("authorization"), Some("Bearer token-1"));
        }
    }

    #[tokio::test]
    async fn offers_nothing_without_a_sign_in_that_can_start_threads() {
        for store in [
            // No sign-in, one that only reads, one that has ended, and
            // Full access, which PR Status never keeps.
            Arc::new(FakeKeychain::default()),
            signed_in("orchestration:read", "2027-01-20T00:00:00Z"),
            signed_in(CAN_START, "2026-12-28T11:59:59Z"),
            signed_in(
                "orchestration:read orchestration:operate settings:write source-control:write",
                "2027-01-20T00:00:00Z",
            ),
        ] {
            let client = client(FakeHttp::new(), store);
            assert_eq!(client.projects_at(ADDRESS, now()).await, None);
            // Nothing was asked of that computer.
            assert!(client.http.sent.lock().unwrap().is_empty());
        }
        let client = client(
            FakeHttp::new(),
            signed_in(CAN_START, "2027-01-20T00:00:00Z"),
        );
        assert_eq!(client.projects_at("not an address", now()).await, None);
    }

    #[tokio::test]
    async fn says_in_one_sentence_why_the_projects_could_not_be_read() {
        let cases: [(Setup, &str); 3] = [
            (
                Box::new(|http: &FakeHttp| {
                    http.on(Method::Post, "/mcp", |_| {
                        Err(HttpError::Unreachable("connection refused".into()))
                    });
                }),
                MSG_UNREACHABLE,
            ),
            (
                Box::new(|http: &FakeHttp| {
                    http.on(Method::Post, "/mcp", |_| {
                        Ok(HttpResponse {
                            status: 401,
                            headers: vec![],
                            body: String::new(),
                        })
                    });
                }),
                MSG_SIGN_IN_AGAIN,
            ),
            (
                Box::new(|http: &FakeHttp| {
                    http.mcp_server(|_, _| tool_ok(json!({"threads": []})));
                }),
                MSG_PROJECTS_FAILED,
            ),
        ];
        for (setup, message) in cases {
            let http = FakeHttp::new();
            setup(&http);
            let client = client(http, signed_in(CAN_START, "2027-01-20T00:00:00Z"));
            let found = client.projects_at(ADDRESS, now()).await.unwrap();
            assert_eq!(found.projects, vec![]);
            assert_eq!(found.message.as_deref(), Some(message));
        }
    }

    #[tokio::test]
    async fn starts_one_thread_with_the_permit_and_answers_with_its_id() {
        let http = FakeHttp::new();
        http.mcp_server(|tool, _| {
            assert_eq!(tool, "t3_thread_launch");
            launched()
        });
        let client = client(http, signed_in(CAN_START, "2027-01-20T00:00:00Z"));
        let permit = ActPermit::for_tests();
        let thread = client
            .start_thread_at(&permit, ADDRESS, start(), now(), START_LIMIT)
            .await
            .unwrap();
        assert_eq!(thread, "thr_remote");
        assert_eq!(
            client.http.rpc_sent(),
            [
                "initialize",
                "notifications/initialized",
                "tools/call:t3_thread_launch"
            ]
        );
        assert_eq!(
            client.http.tool_args("t3_thread_launch"),
            vec![launch_args(&start())]
        );
        // The session is ended afterwards, and nothing left that host.
        let sent = client.http.sent.lock().unwrap();
        assert_eq!(sent.last().unwrap().method, Method::Delete);
        assert!(
            sent.iter()
                .all(|r| r.url.starts_with("https://studio.example.ts.net/"))
        );
    }

    #[tokio::test]
    async fn starts_nothing_without_a_sign_in_that_can_start_threads() {
        let permit = ActPermit::for_tests();
        for (store, message) in [
            (Arc::new(FakeKeychain::default()), MSG_SIGN_IN_AGAIN),
            (
                signed_in("orchestration:read", "2027-01-20T00:00:00Z"),
                MSG_CANNOT_START,
            ),
            (
                signed_in(CAN_START, "2026-12-28T11:59:59Z"),
                MSG_SIGN_IN_AGAIN,
            ),
        ] {
            let client = client(FakeHttp::new(), store);
            let failed = client
                .start_thread_at(&permit, ADDRESS, start(), now(), START_LIMIT)
                .await
                .unwrap_err();
            assert_eq!(failed, ActFailure::not_done(message));
            assert!(client.http.sent.lock().unwrap().is_empty());
        }
        let client = client(
            FakeHttp::new(),
            signed_in(CAN_START, "2027-01-20T00:00:00Z"),
        );
        let failed = client
            .start_thread_at(&permit, "not an address", start(), now(), START_LIMIT)
            .await
            .unwrap_err();
        assert_eq!(failed, ActFailure::not_done(MSG_NO_ADDRESS));
    }

    #[tokio::test]
    async fn a_refusal_is_certain_and_a_lost_answer_is_not() {
        let try_start = |http: FakeHttp| async move {
            let client = client(http, signed_in(CAN_START, "2027-01-20T00:00:00Z"));
            client
                .start_thread_at(
                    &ActPermit::for_tests(),
                    ADDRESS,
                    start(),
                    now(),
                    Duration::from_millis(50),
                )
                .await
        };

        // The computer does not answer at all: nothing was started.
        let http = FakeHttp::new();
        http.on(Method::Post, "/mcp", |_| {
            Err(HttpError::Unreachable("connection refused".into()))
        });
        assert_eq!(
            try_start(http).await,
            Err(ActFailure::not_done(MSG_UNREACHABLE))
        );

        // T3 Code refuses the start itself.
        let http = FakeHttp::new();
        http.mcp_server(|_, _| {
            json!({"content": [{"type": "text", "text": "no"}], "structuredContent": {"code": "capability_denied", "message": "This client cannot start threads."}, "isError": true})
        });
        assert_eq!(
            try_start(http).await,
            Err(ActFailure::not_done(MSG_START_REFUSED))
        );

        // The session opens, and the answer to the start is lost.
        let http = FakeHttp::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        http.on(Method::Post, "/mcp", move |req| {
            let msg: Value = serde_json::from_str(req.body.as_deref().unwrap_or("")).unwrap();
            match msg["method"].as_str().unwrap_or("") {
                "initialize" => {
                    let mut res = json_response(
                        200,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": {}}),
                    );
                    res.headers
                        .push(("mcp-session-id".into(), "session-1".into()));
                    Ok(res)
                }
                "notifications/initialized" => Ok(HttpResponse {
                    status: 202,
                    headers: vec![],
                    body: String::new(),
                }),
                _ => {
                    seen.fetch_add(1, Ordering::SeqCst);
                    Err(HttpError::Unreachable("connection reset".into()))
                }
            }
        });
        assert_eq!(
            try_start(http).await,
            Err(ActFailure::unclear(MSG_START_UNCLEAR))
        );
        // It was sent once, and never again.
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // An answer that names no thread leaves it open too.
        let http = FakeHttp::new();
        http.mcp_server(|_, _| tool_ok(json!({"status": "running"})));
        assert_eq!(
            try_start(http).await,
            Err(ActFailure::unclear(MSG_START_UNCLEAR))
        );
    }
}
