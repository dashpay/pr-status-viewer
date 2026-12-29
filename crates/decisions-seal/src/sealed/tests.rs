use pretty_assertions::assert_eq;

use super::*;

const CONTEXT: Context<'static> = Context {
    owner: "sam",
    item: "item-1",
    part: "decision",
};

fn key() -> SecretKey {
    SecretKey::generate().unwrap()
}

fn sealed_to(readers: &[&SecretKey]) -> Sealed {
    let readers: Vec<_> = readers.iter().map(|key| key.public()).collect();
    Sealed::seal(b"Which one?", CONTEXT, &readers).unwrap()
}

/// Changes one bit in the middle of a base64url text.
fn flip(text: &mut String) {
    let mut bytes = URL_SAFE_NO_PAD.decode(text.as_str()).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    *text = URL_SAFE_NO_PAD.encode(bytes);
}

#[test]
fn should_open_with_each_key_it_was_sealed_to() {
    let (mine, computer) = (key(), key());
    let sealed = sealed_to(&[&mine, &computer]);
    for reader in [&mine, &computer] {
        assert_eq!(
            sealed.open(CONTEXT, reader).unwrap().as_slice(),
            b"Which one?"
        );
    }
}

#[test]
fn should_not_open_with_another_key() {
    let sealed = sealed_to(&[&key()]);
    assert_eq!(sealed.open(CONTEXT, &key()), Err(SealError::NotForThisKey));
}

#[test]
fn should_not_open_for_someone_who_puts_their_own_key_on_a_box() {
    let (mine, theirs) = (key(), key());
    let mut sealed = sealed_to(&[&mine]);
    sealed.keys[0].key = theirs.public().id();
    assert_eq!(sealed.open(CONTEXT, &theirs), Err(SealError::Damaged));
}

#[test]
fn should_open_only_as_what_it_was_sealed_as() {
    let mine = key();
    let sealed = sealed_to(&[&mine]);
    for wrong in [
        Context {
            owner: "ana",
            ..CONTEXT
        },
        Context {
            item: "item-2",
            ..CONTEXT
        },
        Context {
            part: "grading",
            ..CONTEXT
        },
        // The same letters, split elsewhere.
        Context {
            item: "item-1d",
            part: "ecision",
            ..CONTEXT
        },
    ] {
        assert_eq!(
            sealed.open(wrong, &mine),
            Err(SealError::Damaged),
            "{wrong:?}"
        );
    }
    // GitHub does not tell logins apart by case.
    assert!(
        sealed
            .open(
                Context {
                    owner: "Sam",
                    ..CONTEXT
                },
                &mine
            )
            .is_ok()
    );
}

#[test]
fn should_notice_every_change() {
    let (mine, computer) = (key(), key());
    let sealed = sealed_to(&[&mine, &computer]);
    let own = sealed
        .keys
        .iter()
        .position(|sealed| sealed.key == mine.public().id())
        .unwrap();

    let mut text = sealed.clone();
    flip(&mut text.text);
    let mut nonce = sealed.clone();
    flip(&mut nonce.nonce);
    let mut boxed = sealed.clone();
    flip(&mut boxed.keys[own].sealed);
    let mut reader_gone = sealed.clone();
    reader_gone.keys.remove(1 - own);
    let mut reader_added = sealed.clone();
    reader_added.keys.push(SealedKey {
        key: key().public().id(),
        sealed: sealed.keys[0].sealed.clone(),
    });
    let mut reordered = sealed.clone();
    reordered.keys.reverse();
    let mut cut = sealed.clone();
    cut.text.truncate(8);
    let mut not_base64 = sealed.clone();
    not_base64.text = "?".to_owned();
    for changed in [
        text,
        nonce,
        boxed,
        reader_gone,
        reader_added,
        reordered,
        cut,
        not_base64,
    ] {
        assert_eq!(changed.open(CONTEXT, &mine), Err(SealError::Damaged));
    }
}

#[test]
fn should_say_when_a_newer_version_is_needed() {
    let mine = key();
    let mut sealed = sealed_to(&[&mine]);
    sealed.v = 2;
    assert_eq!(sealed.open(CONTEXT, &mine), Err(SealError::UnknownVersion));
}

#[test]
fn should_seal_the_same_text_differently_each_time() {
    let mine = key();
    let (one, other) = (sealed_to(&[&mine]), sealed_to(&[&mine]));
    assert_ne!(one.text, other.text);
    assert_ne!(one.nonce, other.nonce);
    assert_ne!(one.keys[0].sealed, other.keys[0].sealed);
}

#[test]
fn should_show_the_length_in_whole_blocks_only() {
    let mine = key();
    let length = |bytes: usize| {
        let sealed = Sealed::seal(&vec![b'a'; bytes], CONTEXT, &[mine.public()]).unwrap();
        URL_SAFE_NO_PAD.decode(sealed.text).unwrap().len() - 16
    };
    assert_eq!(length(0), BLOCK);
    assert_eq!(length(BLOCK - 1), BLOCK);
    assert_eq!(length(BLOCK), 2 * BLOCK);
}

#[test]
fn should_give_back_any_text_exactly() {
    let mine = key();
    for text in [
        vec![],
        vec![0],
        vec![0x80],
        vec![0x80, 0, 0],
        vec![0; BLOCK - 1],
        vec![0x80; BLOCK],
        "Ünïcode ✓".as_bytes().to_vec(),
        vec![7; MAX_TEXT_BYTES],
    ] {
        let sealed = Sealed::seal(&text, CONTEXT, &[mine.public()]).unwrap();
        assert!(
            *sealed.open(CONTEXT, &mine).unwrap() == text,
            "{} bytes",
            text.len()
        );
    }
}

#[test]
fn should_count_a_reader_named_twice_once() {
    let mine = key();
    let sealed = sealed_to(&[&mine, &mine]);
    assert_eq!(sealed.readers().collect::<Vec<_>>(), [mine.public().id()]);
}

#[test]
fn should_refuse_what_it_cannot_seal() {
    let mine = key().public();
    assert_eq!(Sealed::seal(b"x", CONTEXT, &[]), Err(SealError::NoReaders));
    assert_eq!(
        Sealed::seal(&vec![0; MAX_TEXT_BYTES + 1], CONTEXT, &[mine]),
        Err(SealError::TooLong)
    );
    let many: Vec<_> = (0..=MAX_READERS).map(|_| key().public()).collect();
    assert_eq!(
        Sealed::seal(b"x", CONTEXT, &many),
        Err(SealError::TooManyReaders)
    );
    assert!(Sealed::seal(b"x", CONTEXT, &many[1..]).is_ok());
}

#[test]
fn should_hold_none_of_the_text_in_what_is_stored() {
    let mine = key();
    let json = serde_json::to_string(&sealed_to(&[&mine])).unwrap();
    assert!(!json.contains("Which"));
    assert!(!json.contains(&URL_SAFE_NO_PAD.encode("Which one")));
    let read: Sealed = serde_json::from_str(&json).unwrap();
    assert_eq!(read.open(CONTEXT, &mine).unwrap().as_slice(), b"Which one?");
}
