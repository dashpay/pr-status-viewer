//! The token from "Sign in with GitHub", kept in the system keychain only
//! (service `org.dash.prstatus`, account [`ACCOUNT`]), never in the config.
//!
//! The keychain is read at most once per run: on macOS each read of an item
//! can ask the user's permission. After that the copy in memory is used,
//! and every save or delete updates both.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::error::{AppError, AppResult};
use crate::secrets::{Secret, SecretStore};

/// The keychain account of the app's GitHub sign-in.
pub const ACCOUNT: &str = "github";

/// The app's GitHub token, shared by the connector (which uses it) and the
/// sign-in (which replaces it).
pub struct AppToken<K> {
    keychain: Arc<K>,
    /// Serialises keychain reads and writes, so a slow first read cannot
    /// land over a sign-in saved meanwhile.
    io: tokio::sync::Mutex<()>,
    slot: Mutex<Slot>,
}

#[derive(Default)]
struct Slot {
    /// The keychain has been read (or written) this run.
    read: bool,
    token: Option<Secret>,
    /// Bumped by every save and delete.
    generation: u64,
    /// GitHub refused this generation's token: not offered again until a
    /// new sign-in replaces it.
    rejected: bool,
}

/// The token in memory, and which save it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Current {
    pub token: Secret,
    pub generation: u64,
}

impl<K: SecretStore> AppToken<K> {
    pub fn new(keychain: Arc<K>) -> Self {
        Self {
            keychain,
            io: tokio::sync::Mutex::new(()),
            slot: Mutex::default(),
        }
    }

    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The token, unless there is none or GitHub refused it this run. The
    /// first call reads the keychain; a keychain that cannot be read counts
    /// as no token for the rest of the run (logged), so the user is not
    /// asked again on every sync.
    pub async fn get(&self) -> Option<Current> {
        let _io = self.io.lock().await;
        if !self.slot().read {
            let store = Arc::clone(&self.keychain);
            let loaded = tokio::task::spawn_blocking(move || store.get(ACCOUNT)).await;
            let token = match loaded {
                Ok(Ok(found)) => found
                    .map(|t| t.trim().to_owned())
                    .filter(|t| !t.is_empty())
                    .map(Secret::new),
                Ok(Err(e)) => {
                    log::warn!("could not read the GitHub sign-in from the system keychain: {e}");
                    None
                }
                Err(e) => {
                    log::warn!("reading the GitHub sign-in failed: {e}");
                    None
                }
            };
            let mut slot = self.slot();
            slot.token = token;
            slot.read = true;
        }
        let slot = self.slot();
        if slot.rejected {
            return None;
        }
        slot.token.clone().map(|token| Current {
            token,
            generation: slot.generation,
        })
    }

    /// Keeps `token`, replacing any earlier one, in the keychain and in
    /// memory. Nothing changes when the keychain refuses.
    pub async fn save(&self, token: Secret) -> AppResult<()> {
        let _io = self.io.lock().await;
        let store = Arc::clone(&self.keychain);
        let value = token.clone();
        tokio::task::spawn_blocking(move || store.set(ACCOUNT, value.expose()))
            .await
            .map_err(|e| AppError::Other(format!("Saving the sign-in failed: {e}")))??;
        let mut slot = self.slot();
        slot.token = Some(token);
        slot.read = true;
        slot.generation += 1;
        slot.rejected = false;
        Ok(())
    }

    /// Forgets the token, in memory at once and in the keychain. The copy
    /// in memory is dropped even when the keychain refuses (the error says
    /// so), so this run stops using it either way.
    pub async fn delete(&self) -> AppResult<()> {
        let _io = self.io.lock().await;
        {
            let mut slot = self.slot();
            slot.token = None;
            slot.read = true;
            slot.generation += 1;
            slot.rejected = false;
        }
        let store = Arc::clone(&self.keychain);
        tokio::task::spawn_blocking(move || store.delete(ACCOUNT))
            .await
            .map_err(|e| AppError::Other(format!("Removing the sign-in failed: {e}")))?
    }

    /// GitHub refused the token of `generation` (revoked, or expired): it is
    /// not offered again this run unless a new sign-in replaces it. The
    /// keychain keeps it; the next sign-in overwrites it.
    pub fn reject(&self, generation: u64) {
        let mut slot = self.slot();
        if slot.generation == generation && slot.token.is_some() {
            slot.rejected = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::FakeKeychain;
    use std::sync::atomic::Ordering;

    async fn token(store: &AppToken<FakeKeychain>) -> Option<String> {
        store.get().await.map(|c| c.token.expose().to_owned())
    }

    #[tokio::test]
    async fn reads_the_keychain_once_per_run() {
        let keychain = Arc::new(FakeKeychain::default());
        let store = AppToken::new(Arc::clone(&keychain));
        assert_eq!(token(&store).await, None);
        assert_eq!(token(&store).await, None);
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 1);

        // Found on the first read; never read again.
        let keychain = Arc::new(FakeKeychain::default());
        keychain.set(ACCOUNT, " kept-token\n").unwrap();
        let store = AppToken::new(Arc::clone(&keychain));
        assert_eq!(token(&store).await.as_deref(), Some("kept-token"));
        assert_eq!(token(&store).await.as_deref(), Some("kept-token"));
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_locked_keychain_counts_as_no_token_and_is_not_asked_again() {
        let keychain = Arc::new(FakeKeychain::default());
        keychain.fail.store(true, Ordering::SeqCst);
        let store = AppToken::new(Arc::clone(&keychain));
        assert_eq!(token(&store).await, None);
        assert_eq!(token(&store).await, None);
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn save_and_delete_update_the_keychain_and_memory() {
        let keychain = Arc::new(FakeKeychain::default());
        let store = AppToken::new(Arc::clone(&keychain));
        store.save(Secret::new("new-token")).await.unwrap();
        assert_eq!(
            keychain
                .items
                .lock()
                .unwrap()
                .get(ACCOUNT)
                .map(String::as_str),
            Some("new-token")
        );
        assert_eq!(token(&store).await.as_deref(), Some("new-token"));
        // Saving counts as reading: the keychain is not read afterwards.
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 0);

        store.delete().await.unwrap();
        assert!(keychain.items.lock().unwrap().is_empty());
        assert_eq!(token(&store).await, None);
        assert_eq!(keychain.gets.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_refused_save_changes_nothing() {
        let keychain = Arc::new(FakeKeychain::default());
        keychain.set(ACCOUNT, "old").unwrap();
        let store = AppToken::new(Arc::clone(&keychain));
        keychain.fail.store(true, Ordering::SeqCst);
        assert!(store.save(Secret::new("new")).await.is_err());
        keychain.fail.store(false, Ordering::SeqCst);
        assert_eq!(token(&store).await.as_deref(), Some("old"));
    }

    #[tokio::test]
    async fn a_rejected_token_is_skipped_until_a_new_sign_in() {
        let keychain = Arc::new(FakeKeychain::default());
        keychain.set(ACCOUNT, "revoked").unwrap();
        let store = AppToken::new(Arc::clone(&keychain));
        let current = store.get().await.unwrap();
        store.reject(current.generation);
        assert_eq!(token(&store).await, None);
        // Still in the keychain until a sign-in replaces it.
        assert!(keychain.items.lock().unwrap().contains_key(ACCOUNT));

        store.save(Secret::new("fresh")).await.unwrap();
        assert_eq!(token(&store).await.as_deref(), Some("fresh"));
        // A late refusal of the old token does not touch the new one.
        store.reject(current.generation);
        assert_eq!(token(&store).await.as_deref(), Some("fresh"));
    }
}
