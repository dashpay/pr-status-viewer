//! One read of T3 Code on another computer, each sync: its threads tied to
//! pull requests, and what to show about the connection.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::model::{T3Remote, T3RemoteState};
use crate::t3::T3Link;
use crate::t3::parse::{ListedThread, links_of, threads_in};

use super::address::RemoteUrl;
use super::http::{HttpRequest, RemoteHttp};
use super::keychain::{self, SecretStore, StoredSignIn};
use super::mcp::{McpError, McpSession, TOOL_ENVIRONMENT_READ, TOOL_THREAD_LIST};
use super::oauth::{Access, access_of, refusal_of};
use super::{RemoteClient, RemoteRead, clean_label};

/// The whole read, label included, ends within this.
pub const READ_LIMIT: Duration = Duration::from_secs(15);
/// Threads per page, T3 Code's maximum.
pub const PAGE_SIZE: u64 = 100;
/// At most this many pages are read; past that the rest is left out.
pub const MAX_PAGES: usize = 20;

pub const MSG_NOT_SIGNED_IN: &str = "PR Status is not signed in to it. Sign in again.";
pub const MSG_SIGN_IN_ENDED: &str = "The sign-in has ended. Sign in again.";
pub const MSG_NOT_READ_ONLY: &str = "The sign-in gives more access than PR Status keeps. Sign in again and choose Read-only, or Supervised, Auto-accept edits or Auto.";
pub const MSG_UNREACHABLE: &str =
    "It did not answer. Check that the computer is awake and T3 Code is running.";
pub const MSG_TIMEOUT: &str = "It did not answer in time.";
pub const MSG_FAILED: &str = "It answered in a way PR Status does not understand.";
pub const MSG_KEYCHAIN: &str = "PR Status could not read its sign-in from the system keychain.";
/// Shown from the moment an address is set until its first read lands.
pub const MSG_NOT_READ_YET: &str = "Not read yet. It is read with each sync.";

impl<H: RemoteHttp, K: SecretStore> RemoteClient<H, K> {
    /// Reads the threads of T3 Code at `address` (as kept in the config).
    /// Never fails: every problem becomes a state with one plain sentence,
    /// and the details go to the debug log (never a token).
    pub async fn read(&self, address: &str) -> RemoteRead {
        self.read_at(address, Utc::now()).await
    }

    pub(crate) async fn read_at(&self, address: &str, now: DateTime<Utc>) -> RemoteRead {
        let Ok(url) = RemoteUrl::parse(address) else {
            log::debug!("t3 remote: the configured address does not parse");
            return outcome(address, None, None, T3RemoteState::Failed, MSG_FAILED);
        };
        let stored = match self.stored(&url).await {
            Ok(stored) => stored,
            Err(why) => {
                log::debug!("t3 remote: keychain read failed: {why}");
                return self.status(&url, None, T3RemoteState::Failed, MSG_KEYCHAIN);
            }
        };
        let Some(stored) = stored else {
            return self.status(&url, None, T3RemoteState::SignInNeeded, MSG_NOT_SIGNED_IN);
        };
        let expires_at = Some(stored.expires_at);
        if refusal_of(&stored.scope).is_some() {
            return self.status(
                &url,
                expires_at,
                T3RemoteState::SignInNeeded,
                MSG_NOT_READ_ONLY,
            );
        }
        let can_start = access_of(&stored.scope) == Some(Access::StartThreads);
        if stored.expires_at <= now {
            return self.status(
                &url,
                expires_at,
                T3RemoteState::SignInNeeded,
                MSG_SIGN_IN_ENDED,
            );
        }

        let fetched =
            tokio::time::timeout(READ_LIMIT, self.fetch(&url, &stored.access_token)).await;
        let (state, message) = match fetched {
            Ok(Ok(threads)) => {
                let label = self.cached_label(&url);
                let environment = label.clone().unwrap_or_else(|| url.host().to_owned());
                let links = links_of(threads)
                    .into_iter()
                    .map(|link| T3Link {
                        environment: Some(environment.clone()),
                        ..link
                    })
                    .collect();
                return RemoteRead {
                    remote: T3Remote {
                        url: url.as_str().to_owned(),
                        label,
                        state: T3RemoteState::Connected,
                        expires_at,
                        can_start,
                        message: None,
                    },
                    links: Some(links),
                };
            }
            Ok(Err(McpError::SignIn(why))) => {
                log::debug!("t3 remote: the token was refused ({why})");
                (T3RemoteState::SignInNeeded, MSG_SIGN_IN_ENDED)
            }
            Ok(Err(McpError::Unreachable(why))) => {
                log::debug!("t3 remote: no answer ({why})");
                (T3RemoteState::Unreachable, MSG_UNREACHABLE)
            }
            Ok(Err(McpError::Failed(why))) => {
                log::debug!("t3 remote: the read failed ({why})");
                (T3RemoteState::Failed, MSG_FAILED)
            }
            Err(_) => {
                log::debug!("t3 remote: no answer within {} s", READ_LIMIT.as_secs());
                (T3RemoteState::Unreachable, MSG_TIMEOUT)
            }
        };
        self.status(&url, expires_at, state, message)
    }

    /// The sign-in for `url`: the copy in memory, else the keychain's (then
    /// kept in memory). A missing item is not remembered, so a sign-in made
    /// elsewhere in the run is still found.
    pub(super) async fn stored(&self, url: &RemoteUrl) -> Result<Option<StoredSignIn>, String> {
        if let Some(stored) = self.cached_sign_in(url) {
            return Ok(Some(stored));
        }
        let store = std::sync::Arc::clone(&self.keychain);
        let key = url.clone();
        let loaded = tokio::task::spawn_blocking(move || keychain::load(&*store, &key))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        if let Some(stored) = &loaded {
            self.remember_sign_in(url, stored);
        }
        Ok(loaded)
    }

    /// The label (once per connection), then every page of threads, in one
    /// MCP session.
    async fn fetch(&self, url: &RemoteUrl, token: &str) -> Result<Vec<ListedThread>, McpError> {
        if self.cached_label(url).is_none()
            && let Some(label) = self.environment_label(url).await
        {
            self.remember_label(url, &label);
        }
        let mut session = McpSession::open(&self.http, url.mcp_endpoint(), token).await?;
        if self.cached_label(url).is_none() {
            match session.call_tool(TOOL_ENVIRONMENT_READ, json!({})).await {
                Ok(env) => {
                    if let Some(label) = env
                        .get("label")
                        .and_then(Value::as_str)
                        .and_then(clean_label)
                    {
                        self.remember_label(url, &label);
                    }
                }
                Err(McpError::Failed(why)) => log::debug!("t3 remote: no label ({why})"),
                Err(e) => {
                    session.close().await;
                    return Err(e);
                }
            }
        }
        let threads = list_all(&mut session).await;
        session.close().await;
        threads
    }

    /// The label from `/.well-known/t3/environment`, which needs no token.
    pub(crate) async fn environment_label(&self, url: &RemoteUrl) -> Option<String> {
        let response = self
            .http
            .send(HttpRequest::get(url.join("/.well-known/t3/environment")))
            .await
            .ok()
            .filter(|r| r.is_success())?;
        let value: Value = serde_json::from_str(&response.body).ok()?;
        value
            .get("label")
            .and_then(Value::as_str)
            .and_then(clean_label)
    }

    fn status(
        &self,
        url: &RemoteUrl,
        expires_at: Option<DateTime<Utc>>,
        state: T3RemoteState,
        message: &str,
    ) -> RemoteRead {
        outcome(
            url.as_str(),
            self.cached_label(url),
            expires_at,
            state,
            message,
        )
    }
}

/// Every page of unsettled threads in every project, subagents included.
async fn list_all<H: RemoteHttp>(
    session: &mut McpSession<'_, H>,
) -> Result<Vec<ListedThread>, McpError> {
    let mut threads = Vec::new();
    let mut cursor: u64 = 0;
    for _ in 0..MAX_PAGES {
        let page = session
            .call_tool(TOOL_THREAD_LIST, page_args(cursor))
            .await?;
        threads.extend(
            threads_in(&page)
                .ok_or_else(|| McpError::Failed("the answer is not a list of threads".into()))?,
        );
        match page.get("nextCursor").and_then(Value::as_u64) {
            Some(next) if next > cursor => cursor = next,
            Some(_) => {
                log::debug!("t3 remote: the thread list's cursor did not move; stopping");
                return Ok(threads);
            }
            None => return Ok(threads),
        }
    }
    log::debug!("t3 remote: stopped after {MAX_PAGES} pages of threads");
    Ok(threads)
}

/// The arguments of one `t3_thread_list` page.
pub fn page_args(cursor: u64) -> Value {
    json!({
        "allProjects": true,
        "includeSubagents": true,
        "settled": false,
        "limit": PAGE_SIZE,
        "cursor": cursor,
    })
}

fn outcome(
    url: &str,
    label: Option<String>,
    expires_at: Option<DateTime<Utc>>,
    state: T3RemoteState,
    message: &str,
) -> RemoteRead {
    RemoteRead {
        remote: T3Remote {
            url: url.to_owned(),
            label,
            state,
            expires_at,
            // Only a connection that was read is offered for starting.
            can_start: false,
            message: Some(message.to_owned()),
        },
        links: None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::model::T3ThreadState;
    use crate::t3::remote::fake::{FakeHttp, json_response, tool_ok};
    use crate::t3::remote::http::{HttpError, HttpResponse, Method};
    use crate::t3::remote::keychain::FakeKeychain;

    const ADDRESS: &str = "https://studio.example.ts.net";

    fn now() -> DateTime<Utc> {
        "2026-12-07T12:00:00Z".parse().unwrap()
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

    fn reader(http: FakeHttp, store: Arc<FakeKeychain>) -> RemoteClient<FakeHttp, FakeKeychain> {
        RemoteClient::new(http, store)
    }

    fn thread(
        id: &str,
        status: &str,
        updated: &str,
        pr: Option<(&str, u64)>,
        rel: Option<&str>,
    ) -> Value {
        json!({
            "threadId": id,
            "title": format!("thread {id}"),
            "status": status,
            "settled": false,
            "updatedAt": updated,
            "relationshipToParent": rel,
            "pullRequests": pr.map(|(repo, n)| vec![json!({"host": "github.com", "repository": repo, "number": n, "url": format!("https://github.com/{repo}/pull/{n}"), "watching": true})]).unwrap_or_default(),
            "linkedPullRequest": null,
        })
    }

    fn environment(http: &FakeHttp, label: &str) {
        let label = label.to_owned();
        http.on(Method::Get, "/.well-known/t3/environment", move |_| {
            Ok(json_response(
                200,
                json!({"environmentId": "e", "label": label}),
            ))
        });
    }

    #[tokio::test]
    async fn says_whether_the_sign_in_can_start_threads_once_it_was_read() {
        for (scope, can_start) in [
            ("orchestration:read", false),
            ("orchestration:read orchestration:operate", true),
        ] {
            let http = FakeHttp::new();
            environment(&http, "Studio");
            http.mcp_server(|_, _| {
                tool_ok(json!({"projectId": null, "threads": [], "nextCursor": null, "total": 0}))
            });
            let client = reader(http, signed_in(scope, "2027-01-01T00:00:00Z"));
            let read = client.read_at(ADDRESS, now()).await;
            assert_eq!(read.remote.state, T3RemoteState::Connected, "{scope}");
            assert_eq!(read.remote.can_start, can_start, "{scope}");
            // Reading sends the same three kinds of message either way.
            assert!(
                client
                    .http
                    .rpc_sent()
                    .iter()
                    .all(|sent| !sent.contains("t3_thread_launch"))
            );
        }
        // A sign-in that could start, on a computer that does not answer.
        let http = FakeHttp::new();
        http.on(Method::Post, "/mcp", |_| {
            Err(HttpError::Unreachable("connection refused".into()))
        });
        let client = reader(
            http,
            signed_in(
                "orchestration:read orchestration:operate",
                "2027-01-01T00:00:00Z",
            ),
        );
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.remote.state, T3RemoteState::Unreachable);
        assert!(!read.remote.can_start);
    }

    #[tokio::test]
    async fn the_keychain_is_read_once_per_run_until_forgotten() {
        use std::sync::atomic::Ordering;
        let http = FakeHttp::new();
        environment(&http, "Studio");
        http.mcp_server(|_, _| {
            tool_ok(json!({"projectId": null, "threads": [], "nextCursor": null, "total": 0}))
        });
        let store = signed_in("orchestration:read", "2027-01-01T00:00:00Z");
        let client = reader(http, Arc::clone(&store));
        for _ in 0..3 {
            let read = client.read_at(ADDRESS, now()).await;
            assert_eq!(read.remote.state, T3RemoteState::Connected);
        }
        assert_eq!(store.gets.load(Ordering::SeqCst), 1);

        // Signing out forgets the copy in memory too.
        let url = RemoteUrl::parse(ADDRESS).unwrap();
        client.sign_out(&url).await.unwrap();
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.remote.state, T3RemoteState::SignInNeeded);
        assert_eq!(store.gets.load(Ordering::SeqCst), 2);
        // A missing item is not remembered: it is looked for again.
        client.read_at(ADDRESS, now()).await;
        assert_eq!(store.gets.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn reads_every_page_keeps_subagents_and_tags_the_environment() {
        let http = FakeHttp::new();
        environment(&http, "Studio");
        http.mcp_server(|tool, args| {
            assert_eq!(tool, "t3_thread_list");
            match args["cursor"].as_u64().unwrap() {
                0 => tool_ok(json!({"projectId": null, "threads": [
                    thread("parent", "waiting", "2026-12-07T10:00:00Z", None, None),
                    thread("child", "running", "2026-12-07T11:00:00Z", Some(("acme/app", 7)), Some("subagent")),
                ], "nextCursor": 2, "total": 3})),
                2 => tool_ok(json!({"projectId": null, "threads": [
                    thread("other", "idle", "2026-12-06T10:00:00Z", Some(("acme/app", 8)), None),
                ], "nextCursor": null, "total": 3})),
                c => panic!("cursor {c}"),
            }
        });
        let client = reader(
            http,
            signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
        );
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.remote.state, T3RemoteState::Connected);
        assert_eq!(read.remote.label.as_deref(), Some("Studio"));
        assert_eq!(read.remote.message, None);
        assert_eq!(read.remote.url, ADDRESS);
        let links = read.links.unwrap();
        let got: Vec<(&str, u64, &str, T3ThreadState, Option<&str>)> = links
            .iter()
            .map(|l| {
                (
                    l.repo.as_str(),
                    l.number,
                    l.thread_id.as_str(),
                    l.state,
                    l.environment.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "acme/app",
                    7,
                    "child",
                    T3ThreadState::Working,
                    Some("Studio")
                ),
                ("acme/app", 8, "other", T3ThreadState::Idle, Some("Studio")),
            ]
        );
        assert_eq!(
            client.http.rpc_sent(),
            vec![
                "initialize",
                "notifications/initialized",
                "tools/call:t3_thread_list",
                "tools/call:t3_thread_list",
            ]
        );
        let args = client.http.tool_args("t3_thread_list");
        assert_eq!(args[0], page_args(0));
        assert_eq!(args[0]["includeSubagents"], true);
        assert_eq!(args[0]["allProjects"], true);
        assert_eq!(args[1]["cursor"], 2);
        // Every MCP request carries the token; the session is closed.
        let sent = client.http.sent.lock().unwrap();
        assert!(
            sent.iter()
                .filter(|r| r.url.ends_with("/mcp"))
                .all(|r| r.header("authorization") == Some("Bearer token-1"))
        );
        assert_eq!(sent.last().unwrap().method, Method::Delete);
        // The well-known label needs no token.
        assert!(
            sent.iter()
                .filter(|r| r.url.ends_with("/environment"))
                .all(|r| r.header("authorization").is_none())
        );
    }

    #[tokio::test]
    async fn the_label_is_read_once_per_connection_and_falls_back_to_the_tool() {
        let http = FakeHttp::new();
        http.mcp_server(|tool, _| match tool {
            "t3_environment_read" => tool_ok(json!({"environmentId": "e", "label": " Studio "})),
            _ => tool_ok(json!({"threads": [], "nextCursor": null, "total": 0})),
        });
        let client = reader(
            http,
            signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
        );
        let first = client.read_at(ADDRESS, now()).await;
        assert_eq!(first.remote.label.as_deref(), Some("Studio"));
        client.read_at(ADDRESS, now()).await;
        let calls = client.http.rpc_sent();
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.ends_with("t3_environment_read"))
                .count(),
            1
        );
        assert_eq!(
            client
                .http
                .sent
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.url.ends_with("/.well-known/t3/environment"))
                .count(),
            1
        );
        client.forget(&RemoteUrl::parse(ADDRESS).unwrap());
        client.read_at(ADDRESS, now()).await;
        let calls = client.http.rpc_sent();
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.ends_with("t3_environment_read"))
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn without_a_label_the_host_names_the_environment() {
        let http = FakeHttp::new();
        http.mcp_server(|tool, _| match tool {
            "t3_environment_read" => json!({"isError": true, "content": [], "structuredContent": {"code": "capability_denied", "message": "no"}}),
            _ => tool_ok(json!({"threads": [thread("t", "running", "2026-12-07T10:00:00Z", Some(("acme/app", 1)), None)], "nextCursor": null})),
        });
        let client = reader(
            http,
            signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
        );
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.remote.state, T3RemoteState::Connected);
        assert_eq!(read.remote.label, None);
        assert_eq!(
            read.links.unwrap()[0].environment.as_deref(),
            Some("studio.example.ts.net")
        );
    }

    #[tokio::test]
    async fn paging_stops_at_the_cap_and_on_a_stuck_cursor() {
        let http = FakeHttp::new();
        environment(&http, "Studio");
        http.mcp_server(|_, args| {
            let c = args["cursor"].as_u64().unwrap();
            tool_ok(json!({"threads": [thread(&format!("t{c}"), "running", "2026-12-07T10:00:00Z", Some(("acme/app", 1)), None)], "nextCursor": c + 100}))
        });
        let client = reader(
            http,
            signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
        );
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.links.unwrap().len(), MAX_PAGES);

        let http = FakeHttp::new();
        environment(&http, "Studio");
        http.mcp_server(|_, _| tool_ok(json!({"threads": [], "nextCursor": 0})));
        let client = reader(
            http,
            signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
        );
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.remote.state, T3RemoteState::Connected);
        assert_eq!(client.http.tool_args("t3_thread_list").len(), 1);
    }

    #[tokio::test]
    async fn no_or_ended_or_wide_sign_in_needs_a_new_sign_in_without_asking() {
        let cases = [
            (Arc::new(FakeKeychain::default()), MSG_NOT_SIGNED_IN, None),
            (
                signed_in("orchestration:read", "2026-12-07T11:59:59Z"),
                MSG_SIGN_IN_ENDED,
                Some("2026-12-07T11:59:59Z"),
            ),
            (
                signed_in(
                    "orchestration:read orchestration:operate settings:write source-control:write",
                    "2027-01-01T00:00:00Z",
                ),
                MSG_NOT_READ_ONLY,
                Some("2027-01-01T00:00:00Z"),
            ),
        ];
        for (store, message, expires) in cases {
            let client = reader(FakeHttp::new(), store);
            let read = client.read_at(ADDRESS, now()).await;
            assert_eq!(read.remote.state, T3RemoteState::SignInNeeded);
            assert_eq!(read.remote.message.as_deref(), Some(message));
            assert_eq!(read.remote.expires_at, expires.map(|e| e.parse().unwrap()));
            assert_eq!(read.links, None);
            assert!(client.http.sent.lock().unwrap().is_empty(), "{message}");
        }
    }

    #[tokio::test]
    async fn states_follow_what_went_wrong() {
        type Respond = fn(&HttpRequest) -> Result<HttpResponse, HttpError>;
        let cases: [(Respond, T3RemoteState, &str); 5] = [
            (
                |_| {
                    Ok(json_response(
                        401,
                        json!({"error": "invalid_mcp_credential"}),
                    ))
                },
                T3RemoteState::SignInNeeded,
                MSG_SIGN_IN_ENDED,
            ),
            (
                |_| Ok(json_response(403, json!({}))),
                T3RemoteState::SignInNeeded,
                MSG_SIGN_IN_ENDED,
            ),
            (
                |_| Err(HttpError::Unreachable("refused".into())),
                T3RemoteState::Unreachable,
                MSG_UNREACHABLE,
            ),
            (
                |_| Ok(json_response(500, json!({}))),
                T3RemoteState::Failed,
                MSG_FAILED,
            ),
            (
                |_| {
                    Ok(HttpResponse {
                        status: 200,
                        headers: vec![],
                        body: "<html>".into(),
                    })
                },
                T3RemoteState::Failed,
                MSG_FAILED,
            ),
        ];
        for (respond, state, message) in cases {
            let http = FakeHttp::new();
            environment(&http, "Studio");
            http.on(Method::Post, "/mcp", respond);
            let client = reader(
                http,
                signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
            );
            let read = client.read_at(ADDRESS, now()).await;
            assert_eq!(read.remote.state, state, "{message}");
            assert_eq!(read.remote.message.as_deref(), Some(message));
            assert_eq!(read.remote.label.as_deref(), Some("Studio"));
            assert_eq!(read.links, None);
        }
    }

    #[tokio::test]
    async fn a_tool_error_or_a_keychain_failure_is_failed() {
        let http = FakeHttp::new();
        environment(&http, "Studio");
        http.mcp_server(
            |_, _| json!({"isError": true, "content": [{"type": "text", "text": "boom"}]}),
        );
        let client = reader(
            http,
            signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
        );
        assert_eq!(
            client.read_at(ADDRESS, now()).await.remote.state,
            T3RemoteState::Failed
        );

        let store = signed_in("orchestration:read", "2027-01-01T00:00:00Z");
        store.fail.store(true, std::sync::atomic::Ordering::SeqCst);
        let client = reader(FakeHttp::new(), store);
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.remote.state, T3RemoteState::Failed);
        assert_eq!(read.remote.message.as_deref(), Some(MSG_KEYCHAIN));
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_that_hangs_is_unreachable_after_the_limit() {
        struct Hanging;
        impl RemoteHttp for Hanging {
            async fn send(&self, _: HttpRequest) -> Result<HttpResponse, HttpError> {
                std::future::pending().await
            }
        }
        let client = RemoteClient::new(
            Hanging,
            signed_in("orchestration:read", "2027-01-01T00:00:00Z"),
        );
        let read = client.read_at(ADDRESS, now()).await;
        assert_eq!(read.remote.state, T3RemoteState::Unreachable);
        assert_eq!(read.remote.message.as_deref(), Some(MSG_TIMEOUT));
    }
}
