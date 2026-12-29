//! Seals the text of a personal decision, so that only the keys it is
//! sealed to can open it. The team's service keeps what comes out and can
//! read none of it.
//!
//! It is standard parts put together in the usual way, and nothing of its
//! own:
//!
//! 1. The text is padded to whole blocks of [`BLOCK`] bytes.
//! 2. A new random key encrypts it with XChaCha20-Poly1305, under a new
//!    random nonce.
//! 3. That key is put in one X25519 sealed box (libsodium's
//!    `crypto_box_seal`) for each reader.
//!
//! What it is about ([`Context`]) and who can open it are authenticated with
//! the text: a sealed text moved to another item, shown as another person's
//! or with a reader taken away does not open.
//!
//! What it does not do:
//!
//! - **It does not say who sealed it.** Whoever knows a public key can seal
//!   something to it, the service included.
//! - **It does not say whether it is the latest.** Whoever stores it can hand
//!   out an earlier sealed text of the same item and part.
//! - **It does not hide everything.** Whoever stores it sees how many readers
//!   there are, the ids of their keys (so which texts share a reader) and the
//!   length in whole blocks.
//! - **A lost key is lost.** There is no other way in.
//!
//! No I/O, no clock and no key storage. Nothing here logs, and no error or
//! `Debug` text holds a secret key or a sealed text's content.

mod error;
mod keys;
mod sealed;

pub use error::SealError;
pub use keys::{KeyId, PublicKey, SecretKey};
pub use sealed::{BLOCK, Context, MAX_READERS, MAX_TEXT_BYTES, Sealed, SealedKey};
