//! Text for search, and the cursors that pages are continued with.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use decisions_core::decision::Decision;
use serde::{Deserialize, Serialize};

use crate::fail::{Fail, Run};

/// The most words of a search that are used. More add nothing but work.
const MAX_SEARCH_WORDS: usize = 16;

/// What search reads of a decision, as the four columns of the search
/// table: the question, why it matters, the options (with the author's
/// reason for a pick), and the outcome.
pub(crate) fn searchable(decision: &Decision) -> [String; 4] {
    let mut options: Vec<&str> = Vec::new();
    for option in &decision.options {
        options.push(&option.title);
        options.push(&option.what_it_means);
        options.push(&option.what_happens_next);
        options.extend(option.pros.iter().map(String::as_str));
        options.extend(option.cons.iter().map(String::as_str));
    }
    if let Some(pick) = &decision.author_pick {
        options.push(&pick.reason);
    }
    let outcome = decision
        .outcome
        .as_ref()
        .map_or_else(String::new, |outcome| {
            let mut parts = vec![outcome.answer.describe(decision)];
            parts.extend(outcome.note.clone());
            parts.join("\n")
        });
    [
        decision.question.clone(),
        decision.why_it_matters.clone(),
        options.join("\n"),
        outcome,
    ]
}

/// The words of a search text: runs of letters and digits, lower case.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .take(MAX_SEARCH_WORDS)
        .collect()
}

/// An FTS5 query for a search text, or `None` when it holds no word. Each
/// word matches as the start of a word. With `every` a decision must hold
/// all of them; without, any of them, and the ranking puts the best match
/// first. The words are quoted, so nothing a person types is read as
/// query syntax.
pub(crate) fn fts_query(text: &str, every: bool) -> Option<String> {
    let words = words(text);
    if words.is_empty() {
        return None;
    }
    let terms: Vec<String> = words.iter().map(|word| format!("\"{word}\"*")).collect();
    Some(terms.join(if every { " AND " } else { " OR " }))
}

/// One `LIKE` pattern per word of a search text, each matching the word
/// anywhere, with `\` as the escape character.
pub(crate) fn like_patterns(text: &str) -> Vec<String> {
    text.split_whitespace()
        .take(MAX_SEARCH_WORDS)
        .map(|word| {
            let mut pattern = String::with_capacity(word.len() + 2);
            pattern.push('%');
            for c in word.chars() {
                if matches!(c, '%' | '_' | '\\') {
                    pattern.push('\\');
                }
                pattern.push(c);
            }
            pattern.push('%');
            pattern
        })
        .collect()
}

/// Where the next page of a list starts. It is handed to callers as text
/// that means nothing to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Cursor {
    /// Importance order: after this decision, or at this offset when the
    /// decision has left the list since.
    #[serde(rename = "i")]
    Importance { after: String, offset: u64 },
    /// What frees the most first: after this decision, or at this offset
    /// when the decision has left the list since.
    #[serde(rename = "m")]
    Frees { after: String, offset: u64 },
    /// Most recent first: below this time and decision number.
    #[serde(rename = "r")]
    Recent { at: String, number: u64 },
    /// Rows numbered below this one, newest first: events and drafts.
    #[serde(rename = "b")]
    Below(u64),
    /// The feed's order: after this record, given as its kind (0 for
    /// decisions, 1 for questions, 2 for expectations) and its number.
    #[serde(rename = "f")]
    Feed { kind: u8, number: u64 },
}

impl Cursor {
    pub(crate) fn encode(&self) -> String {
        // A cursor is a small enum of strings and numbers: writing it as
        // JSON cannot fail.
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap_or_default())
    }

    /// Reads a cursor a caller sent back, refusing anything this store did
    /// not hand out.
    pub(crate) fn decode(text: &str) -> Run<Self> {
        URL_SAFE_NO_PAD
            .decode(text)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or_else(Self::refused)
    }

    pub(crate) fn refused() -> Fail {
        Fail::invalid(
            "cursor",
            "This is not a cursor the register handed out for this list. Start again from the first page.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_quote_every_word_of_a_search() {
        assert_eq!(
            fts_query("Which host?", true).unwrap(),
            "\"which\"* AND \"host\"*"
        );
        assert_eq!(
            fts_query("host OR \"x\" NEAR(y)", false).unwrap(),
            "\"host\"* OR \"or\"* OR \"x\"* OR \"near\"* OR \"y\"*"
        );
        assert_eq!(fts_query("  ?! ", true), None);
        assert_eq!(
            fts_query(&"word ".repeat(40), true)
                .unwrap()
                .matches("AND")
                .count(),
            15
        );
    }

    #[test]
    fn should_escape_what_like_would_read_as_a_pattern() {
        assert_eq!(like_patterns("50% a_b"), vec!["%50\\%%", "%a\\_b%"]);
        assert!(like_patterns("   ").is_empty());
    }

    #[test]
    fn should_read_back_only_its_own_cursors() {
        for cursor in [
            Cursor::Importance {
                after: "D-3".to_owned(),
                offset: 50,
            },
            Cursor::Recent {
                at: "2026-12-16T12:00:00.000000000Z".to_owned(),
                number: 9,
            },
            Cursor::Below(17),
        ] {
            let text = cursor.encode();
            assert!(
                text.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            );
            assert_eq!(Cursor::decode(&text).ok(), Some(cursor));
        }
        assert!(Cursor::decode("not a cursor").is_err());
        assert!(Cursor::decode(&URL_SAFE_NO_PAD.encode("{\"x\":1}")).is_err());
    }
}
