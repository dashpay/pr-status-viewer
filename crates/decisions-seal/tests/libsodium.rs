//! Holds the format to a text that libsodium itself sealed, and to JSON that
//! must stay readable for as long as anything sealed this way is stored.

use decisions_seal::{Context, PublicKey, Sealed, SecretKey};
use pretty_assertions::assert_eq;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/libsodium.json")).unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[test]
fn should_open_what_libsodium_sealed() {
    let fixture = fixture();
    let context = Context {
        owner: text(&fixture["context"]["owner"]),
        item: text(&fixture["context"]["item"]),
        part: text(&fixture["context"]["part"]),
    };
    let sealed: Sealed = serde_json::from_value(fixture["sealed"].clone()).unwrap();
    let readers = fixture["readers"].as_array().unwrap();
    assert_eq!(readers.len(), 2);
    for (reader, id) in readers.iter().zip(sealed.readers()) {
        let secret = SecretKey::parse(text(&reader["secret"])).unwrap();
        let public: PublicKey = text(&reader["public"]).parse().unwrap();
        assert_eq!(secret.public(), public);
        assert_eq!(public.id(), id);
        let opened = sealed.open(context, &secret).unwrap();
        assert_eq!(
            std::str::from_utf8(&opened).unwrap(),
            text(&fixture["text"])
        );
    }
}

#[test]
fn should_write_the_same_json_it_read() {
    let sealed = fixture()["sealed"].clone();
    let read: Sealed = serde_json::from_value(sealed.clone()).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), sealed);
}
