//! Reads threads from T3 Code on another computer, signed in to its server
//! as a read-only MCP client.
//!
//! - Address: [`address`] checks and normalises it; it is kept in the config
//!   (`Config::t3_remote_url`).
//! - Sign-in ([`signin`]): OAuth with PKCE against T3 Code's own server. The
//!   client registers itself (`client_name` "PR Status", a loopback
//!   redirect), the user approves in their browser and picks the access
//!   level there, and PR Status keeps the token only when the level is
//!   read-only (scope exactly `orchestration:read`). The token lasts 30 days
//!   and cannot be refreshed; it is kept in the system keychain
//!   ([`keychain`]), never in the config.
//! - Reading ([`read`]), every sync: one MCP session ([`mcp`]) that lists
//!   every unsettled thread in every project with `t3_thread_list`, paged,
//!   subagent and delegated threads included (a delegated child often holds
//!   the pull request link). Bounded in time; never blocks a GitHub pass.
//!
//! Only `initialize`, `notifications/initialized` and the read-only tools
//! `t3_thread_list` and `t3_environment_read` can ever be sent
//! ([`mcp::ALLOWED_CALLS`]).

pub mod address;
pub mod callback;
pub mod http;
pub mod keychain;
pub mod mcp;
pub mod oauth;
pub mod read;
pub mod signin;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};

use crate::error::AppResult;
use crate::model::T3Remote;

use super::T3Link;

use keychain::StoredSignIn;

pub use address::RemoteUrl;
pub use http::{RemoteHttp, ReqwestHttp};
pub use keychain::{SecretStore, SystemKeychain};

/// Opens a link in the user's browser.
pub type OpenBrowser = Box<dyn FnOnce(&str) -> AppResult<()> + Send>;

/// The outcome of one read: what to show about the remote, and its links
/// when the read worked.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteRead {
    pub remote: T3Remote,
    pub links: Option<Vec<T3Link>>,
}

/// A finished sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub expires_at: DateTime<Utc>,
    /// What that T3 Code calls itself, when it said.
    pub label: Option<String>,
}

/// Signs in to, and reads from, T3 Code on another computer.
pub struct RemoteClient<H, K> {
    http: H,
    keychain: Arc<K>,
    /// Each address's label, read once per connection.
    labels: Mutex<HashMap<String, String>>,
    /// Each address's sign-in as last read from or written to the keychain,
    /// so the keychain is read once per run rather than on every sync (on
    /// macOS each read of an item can ask the user's permission).
    sign_ins: Mutex<HashMap<String, StoredSignIn>>,
}

impl<H: RemoteHttp, K: SecretStore> RemoteClient<H, K> {
    pub fn new(http: H, keychain: Arc<K>) -> Self {
        Self {
            http,
            keychain,
            labels: Mutex::default(),
            sign_ins: Mutex::default(),
        }
    }

    /// Forgets what is known about `url` (its label and its sign-in as held
    /// in memory), so the next read starts afresh from the keychain.
    pub fn forget(&self, url: &RemoteUrl) {
        self.lock_labels().remove(url.as_str());
        self.lock_sign_ins().remove(url.as_str());
    }

    fn cached_sign_in(&self, url: &RemoteUrl) -> Option<StoredSignIn> {
        self.lock_sign_ins().get(url.as_str()).cloned()
    }

    fn remember_sign_in(&self, url: &RemoteUrl, stored: &StoredSignIn) {
        self.lock_sign_ins()
            .insert(url.as_str().to_owned(), stored.clone());
    }

    fn lock_sign_ins(&self) -> std::sync::MutexGuard<'_, HashMap<String, StoredSignIn>> {
        self.sign_ins
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn cached_label(&self, url: &RemoteUrl) -> Option<String> {
        self.lock_labels().get(url.as_str()).cloned()
    }

    fn remember_label(&self, url: &RemoteUrl, label: &str) {
        self.lock_labels()
            .insert(url.as_str().to_owned(), label.to_owned());
    }

    fn lock_labels(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.labels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A label as shown: trimmed, at most 80 characters, `None` when empty.
pub(crate) fn clean_label(label: &str) -> Option<String> {
    let trimmed = label.trim();
    (!trimmed.is_empty()).then(|| trimmed.chars().take(80).collect())
}

#[cfg(test)]
pub(crate) mod fake;
