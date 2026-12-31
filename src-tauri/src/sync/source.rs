//! The seams the sync engine talks through. The app plugs in the real GitHub
//! client, feed client, T3 Code's `t3` command, the client for T3 Code on
//! another computer, Tauri event emitter and config file; the tests plug in
//! fakes.

use std::future::Future;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

use crate::config::{self, ConfigStore};
use crate::error::AppResult;
use crate::feed::{FeedClient, FeedSnapshot};
use crate::github::decisions::{GhPrObserved, GhRef};
use crate::github::roadmap::{GhCandidates, GhEpicIssues, GhItemState};
use crate::github::runners::RunnersRead;
use crate::github::types::{GhAccount, GhMergeCheck, GhPrAuthor, GhProject, GhSelfReviewCheck};
use crate::github::{self, GitHubClient};
use crate::github_auth::AppToken;
use crate::model::{Config, GithubAuth, PrSummary, Snapshot, SyncState, Viewer};
use crate::platform::IS_PHONE;
use crate::secrets::{SecretStore, SystemKeychain};
use crate::t3::actions::ActFailure;
use crate::t3::cli::ActPermit;
use crate::t3::remote::act::{MSG_NO_ADDRESS, RemoteProjects, RemoteStart};
use crate::t3::remote::{OpenBrowser, RemoteClient, RemoteHttp, RemoteRead, RemoteUrl, SignedIn};
use crate::t3::{T3Cli, T3Link};

/// Event carrying a full `Snapshot`. Must match `EVENTS.snapshot` in `src/api.ts`.
pub const EVENT_SNAPSHOT: &str = "snapshot";
/// Event carrying a `SyncState`. Must match `EVENTS.syncState` in `src/api.ts`.
pub const EVENT_SYNC_STATE: &str = "sync-state";

/// A signed-in GitHub client.
pub trait GitHubApi: Send + Sync + 'static {
    fn viewer(&self) -> impl Future<Output = AppResult<Viewer>> + Send;
    fn canonical_repo(&self, repo: &str) -> impl Future<Output = AppResult<String>> + Send;
    /// The account named `login`; `None` when there is no such user or
    /// organization.
    fn account(&self, login: &str) -> impl Future<Output = AppResult<Option<GhAccount>>> + Send;
    /// The open PRs in `repo` by the viewer and by `contributors`, plus the
    /// `followed` ones (by number) that are still open.
    fn fetch_project(
        &self,
        repo: &str,
        followed: &[u64],
        contributors: &[String],
    ) -> impl Future<Output = AppResult<GhProject>> + Send;
    fn list_open_prs(&self, repo: &str) -> impl Future<Output = AppResult<Vec<PrSummary>>> + Send;
    /// The author of each open PR in `repo`, from the same listing.
    fn open_pr_authors(
        &self,
        repo: &str,
    ) -> impl Future<Output = AppResult<Vec<GhPrAuthor>>> + Send;
    /// A fresh look at whether one PR can be squash-merged.
    fn merge_check(
        &self,
        repo: &str,
        number: u64,
    ) -> impl Future<Output = AppResult<GhMergeCheck>> + Send;
    /// Squash-merges the PR, refused by GitHub if its head is not
    /// `expected_head_oid`. Changes a real pull request: only ever called
    /// after a fresh `merge_check` says it is ready.
    fn squash_merge(
        &self,
        pr_node_id: &str,
        expected_head_oid: &str,
    ) -> impl Future<Output = AppResult<()>> + Send;
    /// A fresh look at whether the viewer can post the self-review on one
    /// PR. Read-only.
    fn self_review_check(
        &self,
        repo: &str,
        number: u64,
    ) -> impl Future<Output = AppResult<GhSelfReviewCheck>> + Send;
    /// Posts `body` as a comment on the PR with node id `subject_id`, as the
    /// user. Their own statement on GitHub: only ever called with the
    /// self-review comment, after a fresh `self_review_check` allows it and
    /// the user has confirmed.
    fn add_comment(
        &self,
        subject_id: &str,
        body: &str,
    ) -> impl Future<Output = AppResult<()>> + Send;
    /// The state and head commit of each pull request in `prs`, in one
    /// small query (at most `github::decisions::BATCH` of them). One GitHub
    /// does not find is left out. Read-only.
    fn pull_request_states(
        &self,
        prs: &[GhRef],
    ) -> impl Future<Output = AppResult<Vec<GhPrObserved>>> + Send;
    /// The open and closed issues of `repo` that carry the roadmap epic
    /// label, in one small query (at most
    /// `github::roadmap::MAX_EPIC_ISSUES`). Read-only.
    fn epic_issues(&self, repo: &str) -> impl Future<Output = AppResult<GhEpicIssues>> + Send;
    /// Where each issue or pull request in `items` stands, in ONE small
    /// query (at most `github::decisions::BATCH` of them). One GitHub does
    /// not find is left out. Read-only.
    fn epic_item_states(
        &self,
        items: &[GhRef],
    ) -> impl Future<Output = AppResult<Vec<GhItemState>>> + Send;
    /// The open issues and open pull requests of `repo`, the ones that
    /// changed last first, in two small queries (at most
    /// `github::roadmap::MAX_CANDIDATES` of each). Read-only. Only for a
    /// grouping run of the roadmap that is about to be claimed.
    fn roadmap_candidates(
        &self,
        repo: &str,
    ) -> impl Future<Output = AppResult<GhCandidates>> + Send;
    /// The node id of the issue or pull request `number` in `repo`, to
    /// comment on; `None` when there is none the viewer can see. Read-only.
    fn comment_subject(
        &self,
        repo: &str,
        number: u64,
    ) -> impl Future<Output = AppResult<Option<String>>> + Send;
    /// Posts `body` as a comment on the issue or pull request with node id
    /// `subject_id`, as the user, and answers with the comment's address
    /// when GitHub gave one. Their own statement on GitHub: only ever called
    /// by the decisions runner, for a comment in a plan the person
    /// confirmed, while "This computer carries out decisions" is on.
    fn post_comment(
        &self,
        subject_id: &str,
        body: &str,
    ) -> impl Future<Output = AppResult<Option<String>>> + Send;
    /// Whether `other` signs in with the same token.
    fn same_token(&self, other: &Self) -> bool;
    /// One read of the self-hosted runners the `projects` (`owner/name`)
    /// use: their queued and running jobs, and the runner lists of the
    /// organizations that own them when the token can read those. Read-only
    /// (GET requests). Never fails: every problem is in the answer.
    fn read_runners(&self, projects: &[String]) -> impl Future<Output = RunnersRead> + Send;
}

/// Finds credentials and builds a `GitHubApi` client.
pub trait GitHubConnector: Send + Sync + 'static {
    type Client: GitHubApi;
    /// A client, and where its token came from.
    fn connect(&self) -> impl Future<Output = AppResult<(Self::Client, GithubAuth)>> + Send;
    /// GitHub refused the token of the last client built from `auth`
    /// (revoked or expired). The connector may skip it from now on, so the
    /// next `connect` falls through to the next source.
    fn rejected(&self, auth: GithubAuth) {
        let _ = auth;
    }
}

pub trait FeedSource: Send + Sync + 'static {
    fn fetch(&self) -> impl Future<Output = AppResult<FeedSnapshot>> + Send;
}

/// T3 Code's record of which threads belong to which PR.
pub trait T3Source: Send + Sync + 'static {
    /// The threads tied to pull requests, read from at least the T3 projects
    /// whose clone is one of `repos` (`owner/name`, any case). `Ok(None)`
    /// means T3 Code is not there. The engine runs it in its own task and
    /// never waits on it.
    fn read(&self, repos: &[String])
    -> impl Future<Output = AppResult<Option<Vec<T3Link>>>> + Send;
}

/// T3 Code on another computer, signed in to as a client that reads, and
/// that can start a thread there when the user approved that.
pub trait T3RemoteSource: Send + Sync + 'static {
    /// Reads the threads of T3 Code at `url` (normalised). Never fails:
    /// every problem is a state in the answer. The engine runs it in its own
    /// task and never waits on it.
    fn read(&self, url: &str) -> impl Future<Output = RemoteRead> + Send;
    /// Has the user approve PR Status there, in their browser (`open`),
    /// and keeps the sign-in only when it is read-only or a level that can
    /// start threads, never Full access. Stops when `cancel` fires or its
    /// sender is dropped.
    fn sign_in(
        &self,
        url: &RemoteUrl,
        open: OpenBrowser,
        cancel: oneshot::Receiver<()>,
    ) -> impl Future<Output = AppResult<SignedIn>> + Send;
    /// Deletes the sign-in kept for `url`.
    fn sign_out(&self, url: &RemoteUrl) -> impl Future<Output = AppResult<()>> + Send;
    /// The projects of T3 Code at `url` that a thread can be started in.
    /// `None` when there is nothing to offer: no sign-in, or one that only
    /// reads. Read-only.
    fn projects(&self, _url: &str) -> impl Future<Output = Option<RemoteProjects>> + Send {
        async { None }
    }
    /// Starts one thread in T3 Code at `url` and answers with its id. It
    /// costs money: only the decisions runner calls it, with its permit.
    fn start_thread(
        &self,
        _permit: &ActPermit,
        _url: &str,
        _start: RemoteStart,
    ) -> impl Future<Output = Result<String, ActFailure>> + Send {
        async { Err(ActFailure::not_done(MSG_NO_ADDRESS)) }
    }
}

/// Where the engine sends what the UI should see.
pub trait EventSink: Send + Sync + 'static {
    fn snapshot(&self, snapshot: &Snapshot);
    fn sync_state(&self, state: SyncState);
}

/// Where the config lives between runs.
pub trait ConfigBackend: Send + Sync + 'static {
    fn load(&self) -> AppResult<Config>;
    fn save(&self, config: &Config) -> AppResult<()>;
}

/// The pure config rules from `crate::config`, injectable so the engine's
/// tests do not depend on another module's progress.
#[derive(Clone, Copy)]
pub struct ConfigRules {
    pub parse_repo: fn(&str) -> AppResult<String>,
    pub parse_pr_ref: fn(&str) -> AppResult<(String, u64)>,
    pub add_project: fn(&mut Config, &str) -> bool,
    pub remove_project: fn(&mut Config, &str) -> bool,
    pub follow: fn(&mut Config, &str, u64) -> bool,
    pub unfollow: fn(&mut Config, &str, u64) -> bool,
    pub parse_login: fn(&str) -> AppResult<String>,
    /// Ok(false) when already tracked; an error past the maximum.
    pub track_contributor: fn(&mut Config, &str) -> AppResult<bool>,
    pub untrack_contributor: fn(&mut Config, &str) -> bool,
}

impl ConfigRules {
    pub const REAL: Self = Self {
        parse_repo: config::parse_repo,
        parse_pr_ref: config::parse_pr_ref,
        add_project: config::add_project,
        remove_project: config::remove_project,
        follow: config::follow,
        unfollow: config::unfollow,
        parse_login: config::parse_login,
        track_contributor: config::track_contributor,
        untrack_contributor: config::untrack_contributor,
    };
}

// ---- Real implementations ----

impl GitHubApi for GitHubClient {
    async fn viewer(&self) -> AppResult<Viewer> {
        GitHubClient::viewer(self).await
    }

    async fn canonical_repo(&self, repo: &str) -> AppResult<String> {
        GitHubClient::canonical_repo(self, repo).await
    }

    async fn account(&self, login: &str) -> AppResult<Option<GhAccount>> {
        GitHubClient::account(self, login).await
    }

    async fn fetch_project(
        &self,
        repo: &str,
        followed: &[u64],
        contributors: &[String],
    ) -> AppResult<GhProject> {
        GitHubClient::fetch_project(self, repo, followed, contributors).await
    }

    async fn list_open_prs(&self, repo: &str) -> AppResult<Vec<PrSummary>> {
        GitHubClient::list_open_prs(self, repo).await
    }

    async fn open_pr_authors(&self, repo: &str) -> AppResult<Vec<GhPrAuthor>> {
        GitHubClient::open_pr_authors(self, repo).await
    }

    async fn merge_check(&self, repo: &str, number: u64) -> AppResult<GhMergeCheck> {
        GitHubClient::merge_check(self, repo, number).await
    }

    async fn squash_merge(&self, pr_node_id: &str, expected_head_oid: &str) -> AppResult<()> {
        GitHubClient::squash_merge(self, pr_node_id, expected_head_oid).await
    }

    async fn self_review_check(&self, repo: &str, number: u64) -> AppResult<GhSelfReviewCheck> {
        GitHubClient::self_review_check(self, repo, number).await
    }

    async fn add_comment(&self, subject_id: &str, body: &str) -> AppResult<()> {
        GitHubClient::add_comment(self, subject_id, body).await
    }

    async fn pull_request_states(&self, prs: &[GhRef]) -> AppResult<Vec<GhPrObserved>> {
        GitHubClient::pull_request_states(self, prs).await
    }

    async fn epic_issues(&self, repo: &str) -> AppResult<GhEpicIssues> {
        GitHubClient::epic_issues(self, repo).await
    }

    async fn epic_item_states(&self, items: &[GhRef]) -> AppResult<Vec<GhItemState>> {
        GitHubClient::epic_item_states(self, items).await
    }

    async fn roadmap_candidates(&self, repo: &str) -> AppResult<GhCandidates> {
        GitHubClient::roadmap_candidates(self, repo).await
    }

    async fn comment_subject(&self, repo: &str, number: u64) -> AppResult<Option<String>> {
        GitHubClient::comment_subject(self, repo, number).await
    }

    async fn post_comment(&self, subject_id: &str, body: &str) -> AppResult<Option<String>> {
        GitHubClient::post_comment(self, subject_id, body).await
    }

    fn same_token(&self, other: &Self) -> bool {
        GitHubClient::same_token(self, other)
    }

    async fn read_runners(&self, projects: &[String]) -> RunnersRead {
        GitHubClient::read_runners(self, projects).await
    }
}

impl T3Source for T3Cli {
    async fn read(&self, repos: &[String]) -> AppResult<Option<Vec<T3Link>>> {
        T3Cli::read(self, repos).await
    }
}

impl<H: RemoteHttp, K: SecretStore> T3RemoteSource for RemoteClient<H, K> {
    async fn read(&self, url: &str) -> RemoteRead {
        RemoteClient::read(self, url).await
    }

    async fn sign_in(
        &self,
        url: &RemoteUrl,
        open: OpenBrowser,
        cancel: oneshot::Receiver<()>,
    ) -> AppResult<SignedIn> {
        RemoteClient::sign_in(self, url, open, cancel).await
    }

    async fn sign_out(&self, url: &RemoteUrl) -> AppResult<()> {
        RemoteClient::sign_out(self, url).await
    }

    async fn projects(&self, url: &str) -> Option<RemoteProjects> {
        RemoteClient::projects(self, url).await
    }

    async fn start_thread(
        &self,
        permit: &ActPermit,
        url: &str,
        start: RemoteStart,
    ) -> Result<String, ActFailure> {
        RemoteClient::start_thread(self, permit, url, start).await
    }
}

/// No T3 Code on another computer: for tools (the examples) that never set
/// one up. A read says so; a sign-in is refused.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoT3Remote;

impl T3RemoteSource for NoT3Remote {
    async fn read(&self, url: &str) -> RemoteRead {
        RemoteRead {
            remote: crate::model::T3Remote {
                url: url.to_owned(),
                label: None,
                state: crate::model::T3RemoteState::Failed,
                expires_at: None,
                can_start: false,
                message: Some("Not available here.".to_owned()),
            },
            links: None,
        }
    }

    async fn sign_in(
        &self,
        _url: &RemoteUrl,
        _open: OpenBrowser,
        _cancel: oneshot::Receiver<()>,
    ) -> AppResult<SignedIn> {
        Err(crate::error::AppError::InvalidInput(
            "Not available here.".to_owned(),
        ))
    }

    async fn sign_out(&self, _url: &RemoteUrl) -> AppResult<()> {
        Ok(())
    }
}

/// Looks for a token every time it is asked, so signing in (with `gh`, or
/// with "Sign in with GitHub") while the app runs is picked up. The order
/// is `github::find_token`'s: the environment, the app's own sign-in, then
/// `gh auth token` on a desktop.
pub struct TokenConnector<K = SystemKeychain> {
    /// The app's own sign-in; `None` for tools that never use the keychain.
    app: Option<Arc<AppToken<K>>>,
    /// Which save of the app's token the last client was built from.
    app_generation: Mutex<Option<u64>>,
}

impl TokenConnector<SystemKeychain> {
    /// The environment and `gh` only: never touches the keychain. For the
    /// examples.
    pub fn without_app_sign_in() -> Self {
        Self {
            app: None,
            app_generation: Mutex::new(None),
        }
    }
}

impl<K: SecretStore> TokenConnector<K> {
    pub fn new(app: Arc<AppToken<K>>) -> Self {
        Self {
            app: Some(app),
            app_generation: Mutex::new(None),
        }
    }

    fn generation(&self) -> std::sync::MutexGuard<'_, Option<u64>> {
        self.app_generation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<K: SecretStore> GitHubConnector for TokenConnector<K> {
    type Client = GitHubClient;

    async fn connect(&self) -> AppResult<(GitHubClient, GithubAuth)> {
        let found = github::find_token(
            |key| std::env::var(key).ok(),
            self.app.as_deref(),
            !IS_PHONE,
        )
        .await?;
        if found.app_generation.is_some() {
            *self.generation() = found.app_generation;
        }
        let client = GitHubClient::new(found.token.expose().to_owned())?;
        Ok((client, found.auth))
    }

    fn rejected(&self, auth: GithubAuth) {
        if auth == GithubAuth::App
            && let (Some(app), Some(generation)) = (&self.app, *self.generation())
        {
            app.reject(generation);
        }
    }
}

/// No T3 Code on this computer: a phone, where there is no `t3` command and
/// no T3 Code database. Touches no file and starts no process.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoLocalT3;

impl T3Source for NoLocalT3 {
    async fn read(&self, _repos: &[String]) -> AppResult<Option<Vec<T3Link>>> {
        Ok(None)
    }
}

impl FeedSource for FeedClient {
    async fn fetch(&self) -> AppResult<FeedSnapshot> {
        FeedClient::fetch(self).await
    }
}

impl ConfigBackend for ConfigStore {
    fn load(&self) -> AppResult<Config> {
        ConfigStore::load(self)
    }

    fn save(&self, config: &Config) -> AppResult<()> {
        ConfigStore::save(self, config)
    }
}

/// A sink that also says, to whoever waits on `snapshots`, that a new
/// snapshot was published. The Decisions area reports pull request states
/// after each one.
pub struct NotifyingSink<E> {
    pub inner: E,
    pub snapshots: Arc<tokio::sync::Notify>,
}

impl<E: EventSink> EventSink for NotifyingSink<E> {
    fn snapshot(&self, snapshot: &Snapshot) {
        self.inner.snapshot(snapshot);
        // One stored permit: a waiter that is busy when this fires still
        // sees it, and many snapshots while it is busy count as one.
        self.snapshots.notify_one();
    }

    fn sync_state(&self, state: SyncState) {
        self.inner.sync_state(state);
    }
}

/// Emits to every webview of the app.
pub struct TauriSink(pub AppHandle);

impl EventSink for TauriSink {
    fn snapshot(&self, snapshot: &Snapshot) {
        if let Err(e) = self.0.emit(EVENT_SNAPSHOT, snapshot) {
            log::warn!("could not emit {EVENT_SNAPSHOT}: {e}");
        }
    }

    fn sync_state(&self, state: SyncState) {
        if let Err(e) = self.0.emit(EVENT_SYNC_STATE, state) {
            log::warn!("could not emit {EVENT_SYNC_STATE}: {e}");
        }
    }
}
