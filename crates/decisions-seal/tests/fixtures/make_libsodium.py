"""Makes libsodium.json: a text sealed by libsodium itself, following the
format as written in src/lib.rs and src/sealed.rs, without any of the Rust
code. Needs PyNaCl. Its keys are for this test only.

The committed file is what a stored text looks like: never make it again to
get a failing test to pass. A change to the format is a new `v`.
"""

import base64
import hashlib
import json
import pathlib

import nacl.bindings as sodium
import nacl.utils

OWNER, ITEM, PART = "sam", "item-1", "decision"
TEXT = "Which one? Sealed by libsodium ✓"
BLOCK = 1024


def b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def field(data):
    return len(data).to_bytes(8, "big") + data


def key_id(public):
    return hashlib.sha256(b"pr-status/decisions-seal/key-id/v1" + public).digest()[:16]


pairs = sorted((sodium.crypto_box_keypair() for _ in range(2)), key=lambda p: key_id(p[0]))
content_key = nacl.utils.random(32)
nonce = nacl.utils.random(24)
text = TEXT.encode() + b"\x80"
text += bytes(-len(text) % BLOCK)
bound = b"".join(
    field(part)
    for part in (b"pr-status/decisions-seal/text/v1", OWNER.encode(), ITEM.encode(), PART.encode())
)
bound += len(pairs).to_bytes(8, "big") + b"".join(key_id(public) for public, _ in pairs)
sealed = {
    "v": 1,
    "keys": [
        {"key": b64(key_id(public)), "sealed": b64(sodium.crypto_box_seal(content_key, public))}
        for public, _ in pairs
    ],
    "nonce": b64(nonce),
    "text": b64(sodium.crypto_aead_xchacha20poly1305_ietf_encrypt(text, bound, nonce, content_key)),
}
fixture = {
    "context": {"owner": OWNER, "item": ITEM, "part": PART},
    "text": TEXT,
    "readers": [
        {"public": "dpk1_" + b64(public), "secret": "dsk1_" + b64(secret)} for public, secret in pairs
    ],
    "sealed": sealed,
}
path = pathlib.Path(__file__).with_name("libsodium.json")
path.write_text(json.dumps(fixture, indent=2, ensure_ascii=False) + "\n")
