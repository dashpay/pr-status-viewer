//! Looking for an expectation, a question or an epic by a few words.
//!
//! The register searches decisions itself (`findDecisions`). It has no
//! search for the other records, so the tool reads them a page at a time
//! and looks here, with the same words as the register's: runs of letters
//! and digits, lower case, each matching the start of a word, and a record
//! that holds any of them is found. The order is the tool's own (the
//! register ranks decisions with SQLite's bm25): the record that holds the
//! most of the words comes first. Nothing here is a rule about a record:
//! it only says which ones to show.

use decisions_core::expectation::Expectation;
use decisions_core::question::Question;
use decisions_core::roadmap::Epic;

/// The most words of a search that are used, as in the register.
const MAX_WORDS: usize = 16;

/// The words of a search text: runs of letters and digits, lower case,
/// the first [`MAX_WORDS`] as the register takes them, each once, so a
/// word given twice does not count twice in [`score`].
pub fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .take(MAX_WORDS)
    {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// How many of `words` start a word of `text`. 0 when none does.
pub fn score(words: &[String], text: &str) -> usize {
    let held: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words
        .iter()
        .filter(|wanted| held.iter().any(|word| word.starts_with(wanted.as_str())))
        .count()
}

/// The records that hold any of `words`, the best match first and, among
/// equal ones, in the order they came. At most `limit`.
pub fn rank<T>(
    found: Vec<T>,
    words: &[String],
    text: impl Fn(&T) -> String,
    limit: usize,
) -> Vec<T> {
    let mut scored: Vec<(usize, usize, T)> = found
        .into_iter()
        .enumerate()
        .filter_map(|(at, record)| {
            let score = score(words, &text(&record));
            (score > 0).then_some((score, at, record))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, record)| record)
        .collect()
}

/// What search reads of an expectation: what is expected, why, and what
/// either party wrote in the exchange.
pub fn expectation_text(expectation: &Expectation) -> String {
    let mut parts = vec![expectation.what.as_str(), expectation.why.as_str()];
    parts.extend(
        expectation
            .exchange
            .iter()
            .filter_map(|step| step.note.as_deref()),
    );
    parts.join("\n")
}

/// What search reads of a question: the question, its context, its
/// choices, and what either of the two wrote in the exchange.
pub fn question_text(question: &Question) -> String {
    let mut parts = vec![question.question.as_str(), question.context.as_str()];
    parts.extend(question.choices.iter().map(String::as_str));
    parts.extend(
        question
            .exchange
            .iter()
            .filter_map(|step| step.text.as_deref()),
    );
    parts.join("\n")
}

/// What search reads of an epic: its title, its summary, its category's
/// name, and the title its GitHub issue had when an app last saw it.
pub fn epic_text(epic: &Epic) -> String {
    let mut parts = vec![epic.title.as_str()];
    parts.extend(epic.summary.as_deref());
    parts.extend(epic.category.as_ref().map(|name| name.as_str()));
    parts.extend(epic.observed.as_ref().map(|seen| seen.title.as_str()));
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn should_take_the_words_as_the_register_does() {
        assert_eq!(
            words("Retry a BROADCAST, timed-out? ML-DSA-44"),
            vec!["retry", "a", "broadcast", "timed", "out", "ml", "dsa", "44"]
        );
        assert_eq!(words(" -- ? "), Vec::<String>::new());
        let many: Vec<String> = (0..40).map(|at| format!("w{at}")).collect();
        assert_eq!(words(&many.join(" ")).len(), MAX_WORDS);
        // A word given twice counts once.
        assert_eq!(words("iOS ios IOS wallet"), vec!["ios", "wallet"]);
        assert_eq!(score(&words("ios ios"), "iOS wallet"), 1);
    }

    #[test]
    fn should_match_the_start_of_a_word_in_any_case() {
        let wanted = words("regist ios");
        assert_eq!(score(&wanted, "Identity registration on iOS"), 2);
        assert_eq!(score(&wanted, "Registration on Android"), 1);
        // The middle of a word is not its start.
        assert_eq!(score(&wanted, "Preregistered radios"), 0);
        assert_eq!(score(&[], "Anything"), 0);
    }

    #[test]
    fn should_rank_the_best_match_first_and_keep_the_order_of_equals() {
        let found = vec![
            "Android wallet",
            "iOS registration",
            "Nothing at all",
            "iOS wallet",
            "Registration on iOS and the wallet",
        ];
        let ranked = rank(
            found.clone(),
            &words("ios wallet"),
            |text| (*text).to_owned(),
            10,
        );
        assert_eq!(
            ranked,
            vec![
                "iOS wallet",
                "Registration on iOS and the wallet",
                "Android wallet",
                "iOS registration",
            ]
        );
        assert_eq!(
            rank(found, &words("ios wallet"), |text| (*text).to_owned(), 1),
            vec!["iOS wallet"]
        );
    }
}
