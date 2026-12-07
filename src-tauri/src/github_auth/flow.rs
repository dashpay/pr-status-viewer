//! "Sign in with GitHub": one device-flow sign-in at a time.
//!
//! [`GithubSignIns::start`] asks GitHub for a code and polls for its
//! approval in a background task; [`GithubSignIns::wait`] waits for that
//! task's outcome. The task keeps the token only when GitHub granted the
//! `repo` scope and the token works, saves it (keychain and memory), then
//! runs the `on_signed_in` hook (the app starts a sync there).
//!
//! A phone suspends the app while the user is in their browser, so timers
//! may fire late: each poll just runs when its timer fires, network errors
//! in between are waited out, and the code's end is checked against both the
//! runtime's clock and the wall clock (which keeps counting while the phone
//! sleeps).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::Utc;
use tokio::sync::{oneshot, watch};
use tokio::time::Instant;

use crate::error::AppResult;
use crate::model::GithubSignIn;
use crate::secrets::{Secret, SecretStore};
use crate::t3::remote::http::{HttpError, HttpResponse, RemoteHttp};

use super::device::{
    self, DeviceCode, MSG_EXPIRED, MSG_NO_REPO_SCOPE, MSG_NOT_SET_UP, MSG_UNREACHABLE, Poll,
    failure,
};
use super::store::AppToken;

pub const MSG_CANCELLED: &str = "The sign-in with GitHub was cancelled.";
pub const MSG_REPLACED: &str = "A newer sign-in code replaced this one.";
pub const MSG_NONE: &str = "No sign-in with GitHub is in progress. Start one first.";
pub const MSG_STOPPED: &str = "The sign-in with GitHub stopped unexpectedly. Start again.";
pub const MSG_NOT_SAVED: &str = "The sign-in could not be saved in the system keychain, so it \
     was not kept. Try again.";

/// Attempts at checking a new token before giving up on a flaky network.
const CHECK_ATTEMPTS: u32 = 3;
const CHECK_RETRY_AFTER: Duration = Duration::from_secs(2);

/// Runs once, after a sign-in's token has been saved.
pub type OnSignedIn = Box<dyn FnOnce() + Send>;

type Outcome = Option<Result<(), String>>;

struct Attempt {
    stop: Option<oneshot::Sender<&'static str>>,
    outcome: watch::Receiver<Outcome>,
}

pub struct GithubSignIns<H, K> {
    http: Arc<H>,
    token: Arc<AppToken<K>>,
    client_id: Option<&'static str>,
    current: Mutex<Option<Attempt>>,
}

impl<H: RemoteHttp, K: SecretStore> GithubSignIns<H, K> {
    /// `client_id`: [`device::client_id`] in the app.
    pub fn new(http: H, token: Arc<AppToken<K>>, client_id: Option<&'static str>) -> Self {
        Self {
            http: Arc::new(http),
            token,
            client_id,
            current: Mutex::new(None),
        }
    }

    fn current(&self) -> MutexGuard<'_, Option<Attempt>> {
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Asks GitHub for a code and starts waiting for its approval. A sign-in
    /// already in progress is stopped (its waiters hear it was replaced).
    pub async fn start(&self, on_signed_in: OnSignedIn) -> AppResult<GithubSignIn> {
        let client_id = self.client_id.ok_or_else(|| failure(MSG_NOT_SET_UP))?;
        let res = self
            .http
            .send(device::device_code_request(client_id))
            .await
            .map_err(|e| {
                log::warn!("github sign-in: could not ask for a code ({e:?})");
                failure(MSG_UNREACHABLE)
            })?;
        let code = device::parse_device_code(&res, Utc::now())?;
        let shown = GithubSignIn {
            user_code: code.user_code.clone(),
            verification_url: code.verification_url.clone(),
            expires_at: code.expires_at,
        };
        let (stop, stopped) = oneshot::channel();
        let (report, outcome) = watch::channel(None);
        let earlier = self.current().replace(Attempt {
            stop: Some(stop),
            outcome,
        });
        if let Some(stop) = earlier.and_then(|mut a| a.stop.take()) {
            let _ = stop.send(MSG_REPLACED);
        }
        tokio::spawn(run(
            Arc::clone(&self.http),
            Arc::clone(&self.token),
            client_id,
            code,
            stopped,
            report,
            on_signed_in,
        ));
        Ok(shown)
    }

    /// Waits for the current sign-in to end: Ok once its token is saved and
    /// the hook has run; otherwise the sentence that says why not.
    pub async fn wait(&self) -> AppResult<()> {
        let mut outcome = self
            .current()
            .as_ref()
            .map(|a| a.outcome.clone())
            .ok_or_else(|| failure(MSG_NONE))?;
        let ended = outcome
            .wait_for(Option::is_some)
            .await
            .map(|o| o.clone())
            .ok()
            .flatten();
        match ended {
            Some(Ok(())) => Ok(()),
            Some(Err(why)) => Err(failure(&why)),
            None => Err(failure(MSG_STOPPED)),
        }
    }

    /// Stops the sign-in waiting for approval, if any.
    pub fn cancel(&self) {
        if let Some(stop) = self.current().as_mut().and_then(|a| a.stop.take()) {
            let _ = stop.send(MSG_CANCELLED);
        }
    }
}

async fn run<H: RemoteHttp, K: SecretStore>(
    http: Arc<H>,
    token: Arc<AppToken<K>>,
    client_id: &'static str,
    code: DeviceCode,
    mut stopped: oneshot::Receiver<&'static str>,
    report: watch::Sender<Outcome>,
    on_signed_in: OnSignedIn,
) {
    // Only the wait for approval can be stopped: once GitHub has granted a
    // token, it is checked and saved (or dropped) to the end.
    let granted = tokio::select! {
        biased;
        why = &mut stopped => Err(why.unwrap_or(MSG_CANCELLED).to_owned()),
        granted = poll(&*http, client_id, &code) => granted,
    };
    let result = match granted {
        Ok((new_token, scope)) => keep(&*http, &token, new_token, &scope).await,
        Err(why) => Err(why),
    };
    if result.is_ok() {
        on_signed_in();
    }
    let _ = report.send(Some(result));
}

/// Polls until GitHub grants a token, refuses, or the code runs out.
async fn poll<H: RemoteHttp>(
    http: &H,
    client_id: &str,
    code: &DeviceCode,
) -> Result<(Secret, String), String> {
    let deadline = Instant::now() + code.expires_in;
    let mut interval = code.interval;
    loop {
        tokio::time::sleep(interval).await;
        if Instant::now() >= deadline || Utc::now() >= code.expires_at {
            return Err(MSG_EXPIRED.to_owned());
        }
        let res = match http
            .send(device::token_request(client_id, &code.device_code))
            .await
        {
            Ok(res) if !is_transient(&res) => res,
            Ok(res) => {
                log::info!(
                    "github sign-in: GitHub is busy (HTTP {}); asking again",
                    res.status
                );
                continue;
            }
            Err(e) => {
                // Usually the phone was asleep or offline: ask again.
                log::info!("github sign-in: no answer ({e:?}); asking again");
                continue;
            }
        };
        match device::parse_token_answer(&res, interval) {
            Poll::Pending => {}
            Poll::SlowDown(next) => interval = next,
            Poll::Granted { token, scope } => return Ok((token, scope)),
            Poll::Failed(why) => return Err(why),
        }
    }
}

fn is_transient(res: &HttpResponse) -> bool {
    res.status == 429 || res.status >= 500
}

/// Keeps a granted token only when it carries the `repo` scope and GitHub
/// accepts it.
async fn keep<H: RemoteHttp, K: SecretStore>(
    http: &H,
    store: &AppToken<K>,
    token: Secret,
    scope: &str,
) -> Result<(), String> {
    if !device::has_repo_scope(scope) {
        log::warn!("github sign-in: granted scope lacks repo; not kept");
        return Err(MSG_NO_REPO_SCOPE.to_owned());
    }
    let mut attempt = 0;
    let answer = loop {
        attempt += 1;
        match http.send(device::user_request(&token)).await {
            Ok(res) if !is_transient(&res) || attempt >= CHECK_ATTEMPTS => break res,
            Err(HttpError::Unreachable(_) | HttpError::Other(_)) if attempt >= CHECK_ATTEMPTS => {
                return Err(MSG_UNREACHABLE.to_owned());
            }
            Ok(_) | Err(_) => tokio::time::sleep(CHECK_RETRY_AFTER).await,
        }
    };
    device::check_user_answer(&answer).map_err(|e| e.to_string())?;
    store.save(token).await.map_err(|e| {
        log::warn!("github sign-in: {e}");
        MSG_NOT_SAVED.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::FakeKeychain;
    use crate::t3::remote::fake::{FakeHttp, json_response};
    use crate::t3::remote::http::Method;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const CODE_PATH: &str = "/login/device/code";
    const TOKEN_PATH: &str = "/login/oauth/access_token";

    struct World {
        sign_ins: GithubSignIns<Arc<FakeHttp>, FakeKeychain>,
        http: Arc<FakeHttp>,
        keychain: Arc<FakeKeychain>,
        token: Arc<AppToken<FakeKeychain>>,
        hooks: Arc<AtomicUsize>,
    }

    impl RemoteHttp for Arc<FakeHttp> {
        async fn send(
            &self,
            request: crate::t3::remote::http::HttpRequest,
        ) -> Result<HttpResponse, HttpError> {
            FakeHttp::send(self.as_ref(), request).await
        }
    }

    fn world(client_id: Option<&'static str>) -> World {
        let http = Arc::new(FakeHttp::new());
        let keychain = Arc::new(FakeKeychain::default());
        let token = Arc::new(AppToken::new(Arc::clone(&keychain)));
        http.on(Method::Post, CODE_PATH, |_| {
            Ok(json_response(
                200,
                json!({"device_code": "dev-code-1", "user_code": "ABCD-1234",
                       "verification_uri": "https://github.com/login/device",
                       "expires_in": 900, "interval": 5}),
            ))
        });
        http.on(Method::Get, "/user", |_| {
            Ok(json_response(200, json!({"login": "someone"})))
        });
        World {
            sign_ins: GithubSignIns::new(Arc::clone(&http), Arc::clone(&token), client_id),
            http,
            keychain,
            token,
            hooks: Arc::default(),
        }
    }

    impl World {
        fn hook(&self) -> OnSignedIn {
            let hooks = Arc::clone(&self.hooks);
            Box::new(move || {
                hooks.fetch_add(1, Ordering::SeqCst);
            })
        }

        /// Answers polls in order; the last answer repeats.
        fn polls(&self, answers: Vec<serde_json::Value>) {
            let n = AtomicUsize::new(0);
            self.http.on(Method::Post, TOKEN_PATH, move |_| {
                let i = n.fetch_add(1, Ordering::SeqCst).min(answers.len() - 1);
                Ok(json_response(200, answers[i].clone()))
            });
        }

        fn poll_times(&self) -> usize {
            self.http
                .sent
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.url.ends_with(TOKEN_PATH))
                .count()
        }

        fn kept(&self) -> Option<String> {
            self.keychain.items.lock().unwrap().get("github").cloned()
        }
    }

    fn pending() -> serde_json::Value {
        json!({"error": "authorization_pending"})
    }

    fn granted(scope: &str) -> serde_json::Value {
        json!({"access_token": "gho_new", "token_type": "bearer", "scope": scope})
    }

    #[tokio::test(start_paused = true)]
    async fn approval_saves_the_token_then_runs_the_hook() {
        let w = world(Some("client-1"));
        w.polls(vec![pending(), pending(), granted("repo,read:org")]);
        let shown = w.sign_ins.start(w.hook()).await.unwrap();
        assert_eq!(shown.user_code, "ABCD-1234");
        assert_eq!(shown.verification_url, "https://github.com/login/device");
        w.sign_ins.wait().await.unwrap();
        assert_eq!(w.kept().as_deref(), Some("gho_new"));
        assert_eq!(w.hooks.load(Ordering::SeqCst), 1);
        assert_eq!(w.poll_times(), 3);
        assert_eq!(
            w.token
                .get()
                .await
                .map(|c| c.token.expose().to_owned())
                .as_deref(),
            Some("gho_new")
        );
        // The device code went to GitHub's token endpoint, and nowhere else.
        let carrying: Vec<String> = w
            .http
            .sent
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.body.as_deref().unwrap_or("").contains("dev-code-1"))
            .map(|r| r.url.clone())
            .collect();
        assert!(!carrying.is_empty());
        assert!(carrying.iter().all(|url| url == device::TOKEN_URL));
        // A later wait gives the same answer.
        w.sign_ins.wait().await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn polls_no_faster_than_the_interval_and_slows_down_when_asked() {
        let w = world(Some("client-1"));
        w.polls(vec![
            json!({"error": "slow_down", "interval": 10}),
            pending(),
            granted("repo"),
        ]);
        let started = Instant::now();
        w.sign_ins.start(w.hook()).await.unwrap();
        w.sign_ins.wait().await.unwrap();
        // 5 s, then 10 s twice.
        assert_eq!(started.elapsed(), Duration::from_secs(25));
    }

    #[tokio::test(start_paused = true)]
    async fn stops_when_the_code_runs_out() {
        let w = world(Some("client-1"));
        w.polls(vec![pending()]);
        let started = Instant::now();
        w.sign_ins.start(w.hook()).await.unwrap();
        let err = w.sign_ins.wait().await.unwrap_err();
        assert_eq!(err.to_string(), MSG_EXPIRED);
        assert!(started.elapsed() >= Duration::from_secs(900));
        assert!(started.elapsed() <= Duration::from_secs(905));
        assert_eq!(w.kept(), None);
        assert_eq!(w.hooks.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn rides_out_network_errors_and_busy_answers() {
        let w = world(Some("client-1"));
        let n = AtomicUsize::new(0);
        w.http.on(Method::Post, TOKEN_PATH, move |_| {
            match n.fetch_add(1, Ordering::SeqCst) {
                0 => Err(HttpError::Unreachable("asleep".into())),
                1 => Ok(json_response(502, json!({}))),
                2 => Err(HttpError::Other("tls".into())),
                _ => Ok(json_response(200, granted("repo"))),
            }
        });
        w.sign_ins.start(w.hook()).await.unwrap();
        w.sign_ins.wait().await.unwrap();
        assert_eq!(w.kept().as_deref(), Some("gho_new"));
    }

    #[tokio::test(start_paused = true)]
    async fn refusals_are_reported_and_nothing_is_kept() {
        for (answer, want) in [
            (json!({"error": "access_denied"}), device::MSG_DENIED),
            (json!({"error": "expired_token"}), MSG_EXPIRED),
            (
                json!({"error": "incorrect_device_code"}),
                device::MSG_UNEXPECTED,
            ),
            (granted("public_repo"), MSG_NO_REPO_SCOPE),
        ] {
            let w = world(Some("client-1"));
            w.polls(vec![answer]);
            w.sign_ins.start(w.hook()).await.unwrap();
            let err = w.sign_ins.wait().await.unwrap_err();
            assert_eq!(err.to_string(), want);
            assert_eq!(w.kept(), None);
            assert_eq!(w.hooks.load(Ordering::SeqCst), 0);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_token_github_refuses_is_not_kept() {
        let w = world(Some("client-1"));
        w.polls(vec![granted("repo")]);
        w.http
            .on(Method::Get, "/user", |_| Ok(json_response(401, json!({}))));
        w.sign_ins.start(w.hook()).await.unwrap();
        let err = w.sign_ins.wait().await.unwrap_err();
        assert_eq!(err.to_string(), device::MSG_TOKEN_REFUSED);
        assert_eq!(w.kept(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_keychain_that_refuses_keeps_nothing() {
        let w = world(Some("client-1"));
        w.polls(vec![granted("repo")]);
        w.keychain.fail.store(true, Ordering::SeqCst);
        w.sign_ins.start(w.hook()).await.unwrap();
        let err = w.sign_ins.wait().await.unwrap_err();
        assert_eq!(err.to_string(), MSG_NOT_SAVED);
        assert_eq!(w.hooks.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_stops_the_wait() {
        let w = world(Some("client-1"));
        w.polls(vec![pending()]);
        w.sign_ins.start(w.hook()).await.unwrap();
        tokio::time::sleep(Duration::from_secs(12)).await;
        w.sign_ins.cancel();
        let err = w.sign_ins.wait().await.unwrap_err();
        assert_eq!(err.to_string(), MSG_CANCELLED);
        let polls = w.poll_times();
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(w.poll_times(), polls, "no polling after cancel");
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_start_replaces_the_first() {
        let w = Arc::new(world(Some("client-1")));
        w.polls(vec![pending()]);
        w.sign_ins.start(w.hook()).await.unwrap();
        let first = {
            let w = Arc::clone(&w);
            tokio::spawn(async move { w.sign_ins.wait().await })
        };
        tokio::task::yield_now().await;
        w.sign_ins.start(w.hook()).await.unwrap();
        let err = first.await.unwrap().unwrap_err();
        assert_eq!(err.to_string(), MSG_REPLACED);
        w.polls(vec![granted("repo")]);
        w.sign_ins.wait().await.unwrap();
        assert_eq!(w.hooks.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn without_a_client_id_nothing_is_asked() {
        let w = world(None);
        let err = w.sign_ins.start(w.hook()).await.unwrap_err();
        assert_eq!(err.to_string(), MSG_NOT_SET_UP);
        assert!(w.http.sent.lock().unwrap().is_empty());
        assert_eq!(w.sign_ins.wait().await.unwrap_err().to_string(), MSG_NONE);
    }

    #[tokio::test]
    async fn github_unreachable_at_start_says_so() {
        let w = world(Some("client-1"));
        w.http.on(Method::Post, CODE_PATH, |_| {
            Err(HttpError::Unreachable("offline".into()))
        });
        let err = w.sign_ins.start(w.hook()).await.unwrap_err();
        assert_eq!(err.to_string(), MSG_UNREACHABLE);
    }
}
