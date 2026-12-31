use std::fmt;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use curve25519_dalek::montgomery::MontgomeryPoint;
use curve25519_dalek::traits::IsIdentity;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::SealError;

const KEY_BYTES: usize = 32;
const ID_BYTES: usize = 16;
/// The two kinds are written differently, so that a secret key pasted where
/// a public one belongs is refused, never published.
const PUBLIC_PREFIX: &str = "dpk1_";
const SECRET_PREFIX: &str = "dsk1_";
const ID_DOMAIN: &[u8] = b"pr-status/decisions-seal/key-id/v1";

/// The key a text is sealed to. Not a secret.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PublicKey(crypto_box::PublicKey);

impl PublicKey {
    /// Takes the 32 bytes of an X25519 public key. The few points that give
    /// the same shared secret whatever the other key is are refused: anyone
    /// could open what is sealed to one.
    pub fn from_bytes(bytes: [u8; KEY_BYTES]) -> Result<Self, SealError> {
        // A clamped scalar is a multiple of 8, so it takes every point of
        // low order, and no other, to the identity.
        if MontgomeryPoint(bytes)
            .mul_clamped([1; KEY_BYTES])
            .is_identity()
        {
            return Err(SealError::BadKey);
        }
        Ok(Self(crypto_box::PublicKey::from(bytes)))
    }

    pub fn as_bytes(&self) -> &[u8; KEY_BYTES] {
        self.0.as_bytes()
    }

    /// The short name of this key in a sealed text.
    pub fn id(&self) -> KeyId {
        let digest = Sha256::new()
            .chain_update(ID_DOMAIN)
            .chain_update(self.as_bytes())
            .finalize();
        let mut id = [0; ID_BYTES];
        id.copy_from_slice(&digest[..ID_BYTES]);
        KeyId(id)
    }

    pub(crate) fn seal(&self, content: &[u8]) -> Result<Vec<u8>, SealError> {
        self.0
            .seal(&mut OsRng, content)
            .map_err(|_| SealError::Damaged)
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{PUBLIC_PREFIX}{}",
            URL_SAFE_NO_PAD.encode(self.as_bytes())
        )
    }
}

impl FromStr for PublicKey {
    type Err = SealError;

    fn from_str(text: &str) -> Result<Self, SealError> {
        Self::from_bytes(*parse(text, PUBLIC_PREFIX)?)
    }
}

impl Serialize for PublicKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PublicKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // The error never repeats what was read: it may be a secret key.
        String::deserialize(deserializer)?
            .parse()
            .map_err(de::Error::custom)
    }
}

/// The key that opens what was sealed to its [`PublicKey`]. It is wiped from
/// memory when dropped, is not `Clone` or `Serialize`, and its `Debug` text
/// holds only the id of its public key.
pub struct SecretKey(Zeroizing<[u8; KEY_BYTES]>);

impl SecretKey {
    /// A new key, from the system's random numbers.
    pub fn generate() -> Result<Self, SealError> {
        let mut bytes = Zeroizing::new([0; KEY_BYTES]);
        fill(bytes.as_mut())?;
        Ok(Self(bytes))
    }

    /// Reads what [`SecretKey::expose`] wrote.
    pub fn parse(text: &str) -> Result<Self, SealError> {
        parse(text, SECRET_PREFIX).map(Self)
    }

    /// The key as text, for the one place that keeps it. Never log it, never
    /// send it to the service.
    pub fn expose(&self) -> Zeroizing<String> {
        let mut text = Zeroizing::new(String::with_capacity(SECRET_PREFIX.len() + 43));
        text.push_str(SECRET_PREFIX);
        URL_SAFE_NO_PAD.encode_string(self.0.as_ref(), &mut text);
        text
    }

    pub fn public(&self) -> PublicKey {
        PublicKey(self.inner().public_key())
    }

    pub(crate) fn open(&self, boxed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealError> {
        self.inner()
            .unseal(boxed)
            .map(Zeroizing::new)
            .map_err(|_| SealError::Damaged)
    }

    fn inner(&self) -> crypto_box::SecretKey {
        crypto_box::SecretKey::from(*self.0)
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretKey(of {})", self.public().id())
    }
}

/// Which key a box in a sealed text is for: the first 16 bytes of a hash of
/// the public key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyId([u8; ID_BYTES]);

impl KeyId {
    pub(crate) fn as_bytes(&self) -> &[u8; ID_BYTES] {
        &self.0
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl fmt::Debug for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyId({self})")
    }
}

impl Serialize for KeyId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for KeyId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = URL_SAFE_NO_PAD
            .decode(text)
            .ok()
            .and_then(|bytes| bytes.try_into().ok());
        bytes
            .map(Self)
            .ok_or_else(|| de::Error::custom("this is not the id of a key"))
    }
}

/// Fills `bytes` from the system's random numbers, or fails: it never goes on
/// with bytes that are not random.
pub(crate) fn fill(bytes: &mut [u8]) -> Result<(), SealError> {
    OsRng
        .try_fill_bytes(bytes)
        .map_err(|_| SealError::NoRandomness)
}

fn parse(text: &str, prefix: &str) -> Result<Zeroizing<[u8; KEY_BYTES]>, SealError> {
    let encoded = text.trim().strip_prefix(prefix).ok_or(SealError::BadKey)?;
    let mut decoded = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| SealError::BadKey)?;
    let bytes = <[u8; KEY_BYTES]>::try_from(decoded.as_slice())
        .map(Zeroizing::new)
        .map_err(|_| SealError::BadKey);
    decoded.zeroize();
    bytes
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn should_read_back_the_keys_it_writes() {
        let secret = SecretKey::generate().unwrap();
        let again = SecretKey::parse(&secret.expose()).unwrap();
        assert_eq!(again.public(), secret.public());
        assert_eq!(
            secret.public().to_string().parse::<PublicKey>().unwrap(),
            secret.public()
        );
    }

    #[test]
    fn should_make_a_different_key_each_time() {
        let one = SecretKey::generate().unwrap();
        let other = SecretKey::generate().unwrap();
        assert_ne!(one.public(), other.public());
        assert_ne!(one.public().id(), other.public().id());
    }

    #[test]
    fn should_never_take_a_secret_key_for_a_public_one() {
        let secret = SecretKey::generate().unwrap();
        let text = secret.expose();
        assert_eq!(text.parse::<PublicKey>(), Err(SealError::BadKey));
        assert!(SecretKey::parse(&secret.public().to_string()).is_err());

        let json = serde_json::to_string(text.as_str()).unwrap();
        let refused = serde_json::from_str::<PublicKey>(&json).unwrap_err();
        assert!(!refused.to_string().contains(&text[SECRET_PREFIX.len()..]));
    }

    #[test]
    fn should_not_show_a_secret_key_in_debug_text() {
        let secret = SecretKey::generate().unwrap();
        let shown = format!("{secret:?}");
        assert!(!shown.contains(&secret.expose()[SECRET_PREFIX.len()..]));
        assert_eq!(shown, format!("SecretKey(of {})", secret.public().id()));
    }

    #[test]
    fn should_refuse_text_that_is_no_key() {
        for text in ["", "dpk1_", "dpk1_AAAA", "dpk1_!!!", "dpk2_AAAA", "hello"] {
            assert_eq!(text.parse::<PublicKey>(), Err(SealError::BadKey), "{text}");
            assert!(SecretKey::parse(text).is_err(), "{text}");
        }
    }

    /// The points of low order on Curve25519 and its twist, as listed at
    /// <https://cr.yp.to/ecdh.html#validate>, with the encodings of the same
    /// points that are not reduced.
    #[test]
    fn should_refuse_a_public_key_that_makes_no_secret() {
        let p_plus = |low: u8| {
            let mut bytes = [0xff; 32];
            bytes[0] = low;
            bytes[31] = 0x7f;
            bytes
        };
        let mut one = [0; 32];
        one[0] = 1;
        let order_8 = [
            0xe0, 0xeb, 0x7a, 0x7c, 0x3b, 0x41, 0xb8, 0xae, 0x16, 0x56, 0xe3, 0xfa, 0xf1, 0x9f,
            0xc4, 0x6a, 0xda, 0x09, 0x8d, 0xeb, 0x9c, 0x32, 0xb1, 0xfd, 0x86, 0x62, 0x05, 0x16,
            0x5f, 0x49, 0xb8, 0x00,
        ];
        let other_order_8 = [
            0x5f, 0x9c, 0x95, 0xbc, 0xa3, 0x50, 0x8c, 0x24, 0xb1, 0xd0, 0xb1, 0x55, 0x9c, 0x83,
            0xef, 0x5b, 0x04, 0x44, 0x5c, 0xc4, 0x58, 0x1c, 0x8e, 0x86, 0xd8, 0x22, 0x4e, 0xdd,
            0xd0, 0x9f, 0x11, 0x57,
        ];
        for bytes in [
            [0; 32],
            one,
            order_8,
            other_order_8,
            p_plus(0xec),
            p_plus(0xed),
            p_plus(0xee),
        ] {
            assert_eq!(
                PublicKey::from_bytes(bytes),
                Err(SealError::BadKey),
                "{bytes:x?}"
            );
            let mut high_bit = bytes;
            high_bit[31] |= 0x80;
            assert_eq!(PublicKey::from_bytes(high_bit), Err(SealError::BadKey));
        }
    }
}
