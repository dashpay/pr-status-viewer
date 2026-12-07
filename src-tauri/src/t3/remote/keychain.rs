//! Where the sign-in to T3 Code on another computer is kept: the system
//! keychain (Keychain on macOS, the Secret Service on Linux), never the
//! config file. One item per address: service [`SERVICE`], account
//! `t3-remote:<address>`, holding [`StoredSignIn`] as JSON.
//!
//! The store itself, [`SecretStore`] and its fake, live in
//! [`crate::secrets`], shared with the app's GitHub sign-in.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

use super::address::RemoteUrl;

#[cfg(test)]
pub use crate::secrets::FakeKeychain;
pub use crate::secrets::{SERVICE, SecretStore, SystemKeychain};

/// The keychain account for an address.
pub fn account_for(url: &RemoteUrl) -> String {
    format!("t3-remote:{}", url.as_str())
}

/// One sign-in. `Debug` hides the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSignIn {
    pub client_id: String,
    pub access_token: String,
    pub expires_at: DateTime<Utc>,
    pub scope: String,
}

impl std::fmt::Debug for StoredSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredSignIn")
            .field("access_token", &"<hidden>")
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

/// The sign-in kept for `url`, if any. An item that cannot be read as one
/// counts as none.
pub fn load(store: &dyn SecretStore, url: &RemoteUrl) -> AppResult<Option<StoredSignIn>> {
    let Some(text) = store.get(&account_for(url))? else {
        return Ok(None);
    };
    Ok(serde_json::from_str(&text).ok())
}

pub fn save(store: &dyn SecretStore, url: &RemoteUrl, sign_in: &StoredSignIn) -> AppResult<()> {
    let text = serde_json::to_string(sign_in)
        .map_err(|e| AppError::Other(format!("Could not encode the sign-in: {e}")))?;
    store.set(&account_for(url), &text)
}

pub fn remove(store: &dyn SecretStore, url: &RemoteUrl) -> AppResult<()> {
    store.delete(&account_for(url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn round_trips_under_the_address_account() {
        let store = FakeKeychain::default();
        let url = RemoteUrl::parse("https://studio.example.ts.net/").unwrap();
        assert_eq!(account_for(&url), "t3-remote:https://studio.example.ts.net");
        assert_eq!(load(&store, &url).unwrap(), None);
        let signed = StoredSignIn {
            client_id: "c".into(),
            access_token: "s3cr3t-value".into(),
            expires_at: "2027-01-01T00:00:00Z".parse().unwrap(),
            scope: "orchestration:read".into(),
        };
        save(&store, &url, &signed).unwrap();
        assert_eq!(load(&store, &url).unwrap(), Some(signed.clone()));
        assert!(!format!("{signed:?}").contains("s3cr3t"));
        remove(&store, &url).unwrap();
        remove(&store, &url).unwrap();
        assert_eq!(load(&store, &url).unwrap(), None);
    }

    #[test]
    fn an_unreadable_item_counts_as_none() {
        let store = FakeKeychain::default();
        let url = RemoteUrl::parse("https://h.example.com").unwrap();
        store.set(&account_for(&url), "not json").unwrap();
        assert_eq!(load(&store, &url).unwrap(), None);
    }
}
