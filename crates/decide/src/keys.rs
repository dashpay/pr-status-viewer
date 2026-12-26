//! The key a filing is made with. It is worked out from the filing, not
//! made up, so an agent that files the same question again (after a
//! timeout, or because it lost track) gets the decision it filed before
//! and not a second one.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use decisions_core::ids::{IdempotencyKey, Login, ThreadId};
use sha2::{Digest, Sha256};

/// The text of a question as it counts for a key: trimmed, with every run
/// of white space as one space, so that re-wrapping it changes nothing.
fn settled(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn key(prefix: &str, parts: &[&str]) -> Result<IdempotencyKey, String> {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    let digest = URL_SAFE_NO_PAD.encode(&hash.finalize()[..24]);
    IdempotencyKey::parse(&format!("{prefix}:{digest}")).map_err(|error| error.to_string())
}

/// The key of a decision filed by `thread` (the T3 Code thread, when the
/// tool runs in one) for `login`, asking `question`. Without a thread the
/// login stands in for it.
pub fn filing_key(
    thread: Option<&ThreadId>,
    login: &Login,
    question: &str,
) -> Result<IdempotencyKey, String> {
    let who = match thread {
        Some(thread) => format!("thread:{thread}"),
        None => format!("login:{}", login.as_str().to_ascii_lowercase()),
    };
    key("decide", &[&who, &settled(question)])
}

/// The key of an expectation set by `thread` for `login`: the same for
/// the same thing expected of the same party by the same day, so a retry
/// sets nothing new. `of` is the party as it is written, such as `ana` or
/// `team:mobile`; `due` the day as `2027-01-15`.
pub fn expectation_key(
    thread: Option<&ThreadId>,
    login: &Login,
    of: &str,
    due: &str,
    what: &str,
) -> Result<IdempotencyKey, String> {
    let who = match thread {
        Some(thread) => format!("thread:{thread}"),
        None => format!("login:{}", login.as_str().to_ascii_lowercase()),
    };
    key(
        "decide-expect",
        &[&who, &of.to_ascii_lowercase(), due, &settled(what)],
    )
}

/// The key of an inbox draft found in a message of `thread`: the same for
/// the same quote and proposed question, so a sweep that runs twice over
/// one message leaves one draft.
pub fn draft_key(thread: &ThreadId, quote: &str, question: &str) -> Result<IdempotencyKey, String> {
    key(
        "decide-draft",
        &[thread.as_str(), &settled(quote), &settled(question)],
    )
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn thread(text: &str) -> ThreadId {
        ThreadId::parse(text).unwrap()
    }

    #[test]
    fn should_give_one_expectation_one_key_and_another_another() {
        let sam: Login = "sam".parse().unwrap();
        let t = thread("thr_1");
        let base = expectation_key(Some(&t), &sam, "ana", "2027-01-15", "The review is done.");
        let base = base.unwrap();
        assert!(base.as_str().starts_with("decide-expect:"));
        // Re-wrapped, and the login in another case: the same.
        assert_eq!(
            expectation_key(
                Some(&t),
                &sam,
                "Ana",
                "2027-01-15",
                " The review\n is done. "
            )
            .unwrap(),
            base
        );
        // Another person, day, thing or thread: another expectation.
        for other in [
            expectation_key(Some(&t), &sam, "bob", "2027-01-15", "The review is done."),
            expectation_key(Some(&t), &sam, "ana", "2027-01-16", "The review is done."),
            expectation_key(Some(&t), &sam, "ana", "2027-01-15", "The fix is merged."),
            expectation_key(
                Some(&thread("thr_2")),
                &sam,
                "ana",
                "2027-01-15",
                "The review is done.",
            ),
            expectation_key(None, &sam, "ana", "2027-01-15", "The review is done."),
            // A team is not the person of the same name.
            expectation_key(
                Some(&t),
                &sam,
                "team:ana",
                "2027-01-15",
                "The review is done.",
            ),
        ] {
            assert_ne!(other.unwrap(), base);
        }
        // Never the key of a decision that asks the same words.
        assert_ne!(
            filing_key(Some(&t), &sam, "The review is done.").unwrap(),
            base
        );
    }

    fn login(text: &str) -> Login {
        Login::parse(text).unwrap()
    }

    #[test]
    fn should_give_the_same_filing_the_same_key() {
        let first = filing_key(Some(&thread("thr_1")), &login("sam"), "Which host?").unwrap();
        let again = filing_key(Some(&thread("thr_1")), &login("sam"), "Which host?").unwrap();
        assert_eq!(first, again);
        assert!(first.as_str().starts_with("decide:"), "{first}");
        assert_eq!(first.as_str().len(), "decide:".len() + 32);
        // Re-wrapped or padded, it is the same question.
        assert_eq!(
            filing_key(Some(&thread("thr_1")), &login("sam"), "  Which\n   host?  ").unwrap(),
            first
        );
        // The thread decides, not who it works for.
        assert_eq!(
            filing_key(Some(&thread("thr_1")), &login("ana"), "Which host?").unwrap(),
            first
        );
    }

    #[test]
    fn should_give_another_question_or_another_thread_another_key() {
        let first = filing_key(Some(&thread("thr_1")), &login("sam"), "Which host?").unwrap();
        assert_ne!(
            filing_key(Some(&thread("thr_1")), &login("sam"), "Which region?").unwrap(),
            first
        );
        assert_ne!(
            filing_key(Some(&thread("thr_2")), &login("sam"), "Which host?").unwrap(),
            first
        );
        assert_ne!(
            filing_key(None, &login("sam"), "Which host?").unwrap(),
            first
        );
        // The parts cannot run into each other.
        assert_ne!(
            filing_key(Some(&thread("ab")), &login("sam"), "c").unwrap(),
            filing_key(Some(&thread("a")), &login("sam"), "bc").unwrap()
        );
    }

    #[test]
    fn should_use_the_login_when_there_is_no_thread() {
        let first = filing_key(None, &login("Sam"), "Which host?").unwrap();
        assert_eq!(
            filing_key(None, &login("sam"), "Which host?").unwrap(),
            first
        );
        assert_ne!(
            filing_key(None, &login("ana"), "Which host?").unwrap(),
            first
        );
    }

    #[test]
    fn should_key_a_draft_by_its_thread_quote_and_question() {
        let first = draft_key(&thread("thr_1"), "Should we?", "Should we do it?").unwrap();
        assert_eq!(
            draft_key(&thread("thr_1"), " Should  we? ", "Should we do it?").unwrap(),
            first
        );
        assert!(first.as_str().starts_with("decide-draft:"));
        assert_ne!(
            draft_key(&thread("thr_2"), "Should we?", "Should we do it?").unwrap(),
            first
        );
        assert_ne!(
            draft_key(&thread("thr_1"), "Shall we?", "Should we do it?").unwrap(),
            first
        );
        // A draft and a decision never share a key: the register refuses
        // one key for both.
        assert_ne!(
            filing_key(Some(&thread("thr_1")), &login("sam"), "Should we do it?")
                .unwrap()
                .as_str()
                .split(':')
                .next(),
            first.as_str().split(':').next()
        );
    }
}
