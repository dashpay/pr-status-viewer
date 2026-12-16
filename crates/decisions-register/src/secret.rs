//! Secrets: device tokens and the random ids of sessions and sign-ins. They
//! are made from the operating system's random source, kept only as their
//! SHA-256, and compared in constant time.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use decisions_core::api::{ApiError, DeviceToken, ErrorCode};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// What every device token starts with, so one found in a log or a file can
/// be recognised for what it is.
pub const TOKEN_PREFIX: &str = "dcs_";

/// The random bytes in a token or an id: 256 bits.
const RANDOM_BYTES: usize = 32;

/// 32 random bytes in base64url are 43 characters.
const RANDOM_CHARS: usize = 43;

fn random_text() -> Result<String, ApiError> {
    let mut bytes = [0u8; RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| {
        ApiError::new(
            ErrorCode::Unavailable,
            "The operating system gave no random bytes.",
        )
    })?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// A new random id: 256 bits from the operating system as 43 URL-safe
/// characters. The service uses it for session cookies, sign-in ids, the
/// sign-in `state` and the PKCE verifier.
pub fn random_id() -> Result<String, ApiError> {
    random_text()
}

/// True for text shaped like [`random_id`] makes it.
pub fn is_random_id(text: &str) -> bool {
    text.len() == RANDOM_CHARS
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A new device token: the prefix and 256 random bits.
pub(crate) fn new_token() -> Result<DeviceToken, ApiError> {
    Ok(DeviceToken::new(format!(
        "{TOKEN_PREFIX}{}",
        random_text()?
    )))
}

/// True for text shaped like a device token. Anything else is refused
/// before the database is asked.
pub(crate) fn is_token(text: &str) -> bool {
    text.strip_prefix(TOKEN_PREFIX).is_some_and(is_random_id)
}

/// The SHA-256 of a secret: the only form a store ever keeps.
pub(crate) fn hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

/// Compares two hashes without stopping at the first byte that differs.
pub(crate) fn same_hash(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_make_tokens_with_the_prefix_and_256_random_bits() {
        let first = new_token().unwrap();
        let second = new_token().unwrap();
        assert!(first.expose().starts_with(TOKEN_PREFIX));
        assert_eq!(first.expose().len(), TOKEN_PREFIX.len() + RANDOM_CHARS);
        assert_ne!(first.expose(), second.expose());
        assert!(is_token(first.expose()));
        assert!(!is_token("dcs_short"));
        assert!(!is_token(&first.expose()[TOKEN_PREFIX.len()..]));
        assert!(!is_token(&format!("{}=", first.expose())));
    }

    #[test]
    fn should_make_ids_that_are_recognised_and_differ() {
        let id = random_id().unwrap();
        assert!(is_random_id(&id));
        assert_ne!(id, random_id().unwrap());
        assert!(!is_random_id("abc"));
        assert!(!is_random_id(&format!("{}/", &id[..42])));
    }

    #[test]
    fn should_compare_hashes_by_every_byte() {
        let a = hash("one");
        assert_eq!(a.len(), 32);
        assert!(same_hash(&a, &hash("one")));
        assert!(!same_hash(&a, &hash("two")));
        assert!(!same_hash(&a, &a[..31]));
    }
}
