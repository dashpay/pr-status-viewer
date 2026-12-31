use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::keys::fill;
use crate::{KeyId, PublicKey, SealError, SecretKey};

/// A text is padded to whole blocks of this many bytes, so that its exact
/// length does not show.
pub const BLOCK: usize = 1024;
/// The most readers one text can be sealed to: a person's own key and the
/// computers their agents run on.
pub const MAX_READERS: usize = 32;
/// The longest text, before padding.
pub const MAX_TEXT_BYTES: usize = 1024 * 1024;

const VERSION: u32 = 1;
const DOMAIN: &[u8] = b"pr-status/decisions-seal/text/v1";
const CONTENT_KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 24;
/// Marks where the text ends and the padding, all zeros, begins.
const END: u8 = 0x80;

/// What a sealed text is about. It is not in the sealed text: whoever opens
/// it says what they take it for, and it opens only when that is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context<'a> {
    /// The GitHub login of the person it belongs to. Its case does not count.
    pub owner: &'a str,
    /// The item it belongs to, named by whoever seals it. Not the number the
    /// service gives, which is not known yet when the text is sealed.
    pub item: &'a str,
    /// Which of the item's texts it is, such as `decision` or `grading`.
    pub part: &'a str,
}

/// A sealed text, as the service stores it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sealed {
    /// How it was sealed.
    v: u32,
    /// One box for each reader, each with the same key in it.
    keys: Vec<SealedKey>,
    /// base64url, without padding.
    nonce: String,
    /// base64url, without padding.
    text: String,
}

/// The key of a sealed text, in a box one reader can open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SealedKey {
    /// Whose box it is.
    key: KeyId,
    /// base64url, without padding.
    sealed: String,
}

impl Sealed {
    /// Seals `text` so that each of `readers` can open it, and nobody else.
    /// A reader named twice counts once.
    pub fn seal(
        text: &[u8],
        context: Context<'_>,
        readers: &[PublicKey],
    ) -> Result<Self, SealError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(SealError::TooLong);
        }
        let mut readers: Vec<(KeyId, &PublicKey)> =
            readers.iter().map(|key| (key.id(), key)).collect();
        // In the order of their ids, so that the order says nothing.
        readers.sort_by_key(|(id, _)| *id);
        readers.dedup_by_key(|(id, _)| *id);
        if readers.is_empty() {
            return Err(SealError::NoReaders);
        }
        if readers.len() > MAX_READERS {
            return Err(SealError::TooManyReaders);
        }

        let mut content_key = Zeroizing::new([0; CONTENT_KEY_BYTES]);
        fill(content_key.as_mut())?;
        let mut nonce = [0; NONCE_BYTES];
        fill(&mut nonce)?;

        let keys = readers
            .iter()
            .map(|(id, key)| {
                Ok(SealedKey {
                    key: *id,
                    sealed: URL_SAFE_NO_PAD.encode(key.seal(content_key.as_ref())?),
                })
            })
            .collect::<Result<Vec<_>, SealError>>()?;
        let bound = bound_to(context, &keys);
        let padded = pad(text);
        let sealed = cipher(&content_key)
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &padded,
                    aad: &bound,
                },
            )
            .map_err(|_| SealError::TooLong)?;
        Ok(Self {
            v: VERSION,
            keys,
            nonce: URL_SAFE_NO_PAD.encode(nonce),
            text: URL_SAFE_NO_PAD.encode(sealed),
        })
    }

    /// Opens it with `key`, as the text of `context`. The text is wiped from
    /// memory when it is dropped.
    pub fn open(
        &self,
        context: Context<'_>,
        key: &SecretKey,
    ) -> Result<Zeroizing<Vec<u8>>, SealError> {
        if self.v != VERSION {
            return Err(SealError::UnknownVersion);
        }
        if self.keys.len() > MAX_READERS {
            return Err(SealError::TooManyReaders);
        }
        // Longer than the longest text, padded, with its tag, could be.
        if self.text.len() > (MAX_TEXT_BYTES + 2 * BLOCK) * 4 / 3 {
            return Err(SealError::TooLong);
        }
        let id = key.public().id();
        let own = self
            .keys
            .iter()
            .find(|sealed| sealed.key == id)
            .ok_or(SealError::NotForThisKey)?;
        let content_key = key.open(&decode(&own.sealed)?)?;
        let content_key: Zeroizing<[u8; CONTENT_KEY_BYTES]> = Zeroizing::new(
            content_key
                .as_slice()
                .try_into()
                .map_err(|_| SealError::Damaged)?,
        );
        let nonce: [u8; NONCE_BYTES] = decode(&self.nonce)?
            .try_into()
            .map_err(|_| SealError::Damaged)?;
        let mut text = cipher(&content_key)
            .decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &decode(&self.text)?,
                    aad: &bound_to(context, &self.keys),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| SealError::Damaged)?;
        let end = text
            .iter()
            .rposition(|byte| *byte != 0)
            .filter(|end| text[*end] == END)
            .ok_or(SealError::Damaged)?;
        text.truncate(end);
        Ok(text)
    }

    /// The keys that can open it.
    pub fn readers(&self) -> impl Iterator<Item = KeyId> {
        self.keys.iter().map(|sealed| sealed.key)
    }
}

fn cipher(key: &[u8; CONTENT_KEY_BYTES]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.into())
}

fn decode(text: &str) -> Result<Vec<u8>, SealError> {
    URL_SAFE_NO_PAD.decode(text).map_err(|_| SealError::Damaged)
}

fn pad(text: &[u8]) -> Zeroizing<Vec<u8>> {
    let length = (text.len() + 1).next_multiple_of(BLOCK);
    // Its full size at once: growing would leave a copy behind.
    let mut padded = Zeroizing::new(Vec::with_capacity(length));
    padded.extend_from_slice(text);
    padded.push(END);
    padded.resize(length, 0);
    padded
}

/// What is authenticated with the text: the context, then who can open it.
/// Each field goes in after its length, so that no two contexts are written
/// the same.
fn bound_to(context: Context<'_>, keys: &[SealedKey]) -> Vec<u8> {
    let owner = context.owner.to_ascii_lowercase();
    let mut bound = Vec::new();
    for field in [
        DOMAIN,
        owner.as_bytes(),
        context.item.as_bytes(),
        context.part.as_bytes(),
    ] {
        bound.extend_from_slice(&(field.len() as u64).to_be_bytes());
        bound.extend_from_slice(field);
    }
    bound.extend_from_slice(&(keys.len() as u64).to_be_bytes());
    for sealed in keys {
        bound.extend_from_slice(sealed.key.as_bytes());
    }
    bound
}

#[cfg(test)]
mod tests;
