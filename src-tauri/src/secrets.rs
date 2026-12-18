//! Secrets the app keeps between runs: the system keychain (Keychain on
//! macOS and iOS, the Secret Service on Linux), never the config file.
//!
//! Every item lives under service [`SERVICE`]; each user of this module
//! picks its own account name (`github` for the app's GitHub sign-in,
//! `t3-remote:<address>` for T3 Code on another computer).
//!
//! Behind [`SecretStore`] so tests use an in-memory fake ([`FakeKeychain`])
//! and never touch the real keychain.

use crate::error::{AppError, AppResult};

/// The keychain service name: the app's identifier.
pub const SERVICE: &str = "org.dash.prstatus";

/// A small, blocking key-value store of secrets. Callers run it off the
/// async threads.
pub trait SecretStore: Send + Sync + 'static {
    fn get(&self, account: &str) -> AppResult<Option<String>>;
    fn set(&self, account: &str, secret: &str) -> AppResult<()>;
    /// Removing an item that is not there is not an error.
    fn delete(&self, account: &str) -> AppResult<()>;
}

/// The system keychain.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemKeychain;

impl SystemKeychain {
    fn entry(account: &str) -> AppResult<keyring::Entry> {
        keyring::Entry::new(SERVICE, account).map_err(keychain_error)
    }
}

impl SecretStore for SystemKeychain {
    fn get(&self, account: &str) -> AppResult<Option<String>> {
        match Self::entry(account)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn set(&self, account: &str, secret: &str) -> AppResult<()> {
        Self::entry(account)?
            .set_password(secret)
            .map_err(keychain_error)
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error(e)),
        }
    }
}

fn keychain_error(e: keyring::Error) -> AppError {
    // keyring's messages never include the secret.
    AppError::Other(format!("The system keychain could not be used: {e}"))
}

/// A secret string (a token, a device code). `Debug` hides it; read it with
/// [`Secret::expose`] only where it is sent or stored.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<hidden>)")
    }
}

/// An in-memory store for tests.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct FakeKeychain {
    pub items: std::sync::Mutex<std::collections::HashMap<String, String>>,
    pub fail: std::sync::atomic::AtomicBool,
    /// When set, `delete` fails and removes nothing.
    pub fail_delete: std::sync::atomic::AtomicBool,
    /// How many times `get` was called.
    pub gets: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl SecretStore for FakeKeychain {
    fn get(&self, account: &str) -> AppResult<Option<String>> {
        self.gets.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::Other("fake keychain is locked".into()));
        }
        Ok(self.items.lock().unwrap().get(account).cloned())
    }

    fn set(&self, account: &str, secret: &str) -> AppResult<()> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::Other("fake keychain is locked".into()));
        }
        self.items
            .lock()
            .unwrap()
            .insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        if self.fail_delete.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::Other("fake keychain refuses to delete".into()));
        }
        self.items.lock().unwrap().remove(account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_never_shows_in_debug() {
        let s = Secret::new("s3cr3t-value");
        assert_eq!(format!("{s:?}"), "Secret(<hidden>)");
        assert_eq!(s.expose(), "s3cr3t-value");
    }
}
