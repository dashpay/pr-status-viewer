//! Reading the self-hosted runners, in a loop of its own: every
//! [`RUNNERS_INTERVAL`], right after each GitHub sign-in, and when
//! [`Engine::request_runners`] asks (at most once per [`RUNNERS_MIN_GAP`];
//! asks in between are merged). It uses the client the GitHub pass found. It
//! never holds up that pass and never touches GitHub's health or
//! `sign_in_required`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::Utc;
use tokio::time::Instant;

use super::source::{
    ConfigBackend, EventSink, FeedSource, GitHubApi, GitHubConnector, T3RemoteSource, T3Source,
};
use super::{Engine, RATE_LIMIT_MAX};
use crate::model::{GithubAuth, RunnerList};

/// How often the runners are read when nobody asks.
pub const RUNNERS_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// Asks to read them now are served at most this often.
pub const RUNNERS_MIN_GAP: Duration = Duration::from_secs(15);

/// Aborts a task when dropped.
pub(super) struct AbortOnDrop(pub(super) tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl<G, F, E, S, T, R> Engine<G, F, E, S, T, R>
where
    G: GitHubConnector,
    F: FeedSource,
    E: EventSink,
    S: ConfigBackend,
    T: T3Source,
    R: T3RemoteSource,
{
    /// Asks for a read of the runners as soon as allowed and returns at once.
    pub fn request_runners(&self) {
        self.runners_pending.store(true, Ordering::SeqCst);
        self.runners_wake.notify_one();
    }

    /// The person asked to see the runners now. When GitHub did not list an
    /// organization's runners for the GitHub CLI's token, `gh` is asked for
    /// its token once more: a person who gave it more access meanwhile sees
    /// the list without restarting the app. The client, and what it has
    /// cached, is let go only when the token is another one.
    pub async fn user_asked_for_runners(&self) {
        let client = {
            let st = self.lock();
            let unlisted = st.auth == Some(GithubAuth::Cli)
                && st
                    .runners
                    .view(&st.config.projects)
                    .is_some_and(|r| r.orgs.iter().any(|o| o.list == RunnerList::Unavailable));
            st.client.clone().filter(|_| unlisted)
        };
        if let Some(client) = client
            && let Ok((found, _)) = self.github.connect().await
            && !found.same_token(&client)
        {
            {
                let mut st = self.lock();
                if st.client.as_ref().is_some_and(|c| Arc::ptr_eq(c, &client)) {
                    st.client = None;
                }
            }
            // The sync signs in with the new token, which reads the runners.
            self.request_sync();
            return;
        }
        self.request_runners();
    }

    /// Reads the runners on their own schedule, forever. The first read
    /// waits for a GitHub client, which asks for it (see `Engine::client`).
    pub(super) async fn runners_loop(self: Arc<Self>) {
        let mut next: Option<Instant> = None;
        let mut last: Option<Instant> = None;
        loop {
            let due = next.is_some_and(|at| Instant::now() >= at);
            if !self.runners_pending.load(Ordering::SeqCst) && !due {
                match next {
                    Some(at) => {
                        tokio::select! {
                            biased;
                            () = self.runners_wake.notified() => {}
                            () = tokio::time::sleep_until(at) => {}
                        }
                    }
                    None => self.runners_wake.notified().await,
                }
                continue;
            }
            if let Some(last) = last {
                tokio::time::sleep_until(last + RUNNERS_MIN_GAP).await;
            }
            // Every ask made up to here is served by this one read.
            self.runners_pending.store(false, Ordering::SeqCst);
            let started = Instant::now();
            let this = Arc::clone(&self);
            let read = tokio::spawn(async move { this.runners_pass().await }).await;
            if read.unwrap_or_else(|e| {
                log::error!("reading the runners failed: {e}");
                true
            }) {
                last = Some(started);
            }
            next = Some(Instant::now() + RUNNERS_INTERVAL);
        }
    }

    /// One read with the current client, published when it lands. Skipped
    /// (false) without a client or a project, and while GitHub's rate limit
    /// is to be left alone. A read that lands after the client changed is
    /// dropped.
    async fn runners_pass(&self) -> bool {
        let (client, projects) = {
            let st = self.lock();
            let paused = st
                .runners_paused_until
                .is_some_and(|until| Instant::now() < until);
            match &st.client {
                Some(client) if !paused && !st.config.projects.is_empty() => {
                    (Arc::clone(client), st.config.projects.clone())
                }
                _ => return false,
            }
        };
        let read = client.read_runners(&projects).await;
        log::debug!(
            "runners read: {} requests, {} not modified",
            read.calls,
            read.not_modified
        );
        {
            let mut st = self.lock();
            if !st.client.as_ref().is_some_and(|c| Arc::ptr_eq(c, &client)) {
                return true;
            }
            let now = Utc::now();
            st.runners_paused_until = read.rate_limited_until.map(|until| {
                let wait = (until - now).to_std().unwrap_or(Duration::ZERO);
                Instant::now() + wait.min(RATE_LIMIT_MAX)
            });
            st.runners.note(read, now);
        }
        self.rebuild_and_emit();
        true
    }
}
