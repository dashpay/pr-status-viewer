//! A Google Meet code, such as `abc-mnop-xyz`.

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

pub const MSG_NOT_A_CODE: &str =
    "That is not a Google Meet code or link. A code looks like abc-mnop-xyz.";

/// A meeting code: three, four and three lower-case letters joined by
/// dashes. [`MeetingCode::parse`] also takes a Meet link
/// (`https://meet.google.com/abc-mnop-xyz`, with or without a query), upper
/// case, and the ten letters without dashes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MeetingCode(String);

impl MeetingCode {
    pub fn parse(input: &str) -> AppResult<Self> {
        let trimmed = input.trim();
        let code = match link_path(trimmed) {
            Some(path) => path,
            None => trimmed,
        };
        let letters: String = code.chars().filter(|c| *c != '-').collect();
        let dashes_fit = code == letters || dashed(code);
        if !dashes_fit || letters.len() != 10 || !letters.chars().all(|c| c.is_ascii_alphabetic()) {
            return Err(AppError::InvalidInput(MSG_NOT_A_CODE.into()));
        }
        let lower = letters.to_ascii_lowercase();
        Ok(Self(format!(
            "{}-{}-{}",
            &lower[..3],
            &lower[3..7],
            &lower[7..]
        )))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The code part of a Meet link, when `input` is one.
fn link_path(input: &str) -> Option<&str> {
    let lower = input.to_ascii_lowercase();
    let rest_at = [
        "https://meet.google.com/",
        "http://meet.google.com/",
        "meet.google.com/",
    ]
    .iter()
    .find(|prefix| lower.starts_with(*prefix))
    .map(|prefix| prefix.len())?;
    let rest = &input[rest_at..];
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    Some(rest[..end].trim_end_matches('/'))
}

/// `xxx-xxxx-xxx`: dashes only after the third and the seventh letter.
fn dashed(code: &str) -> bool {
    let parts: Vec<&str> = code.split('-').collect();
    matches!(parts.as_slice(), [a, b, c] if a.len() == 3 && b.len() == 4 && c.len() == 3)
}

impl std::fmt::Display for MeetingCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for MeetingCode {
    type Error = AppError;

    fn try_from(value: String) -> AppResult<Self> {
        Self::parse(&value)
    }
}

impl From<MeetingCode> for String {
    fn from(code: MeetingCode) -> Self {
        code.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn codes_and_links_are_read_in_lower_case() {
        for input in [
            "abc-mnop-xyz",
            " ABC-MNOP-XYZ ",
            "abcmnopxyz",
            "https://meet.google.com/abc-mnop-xyz",
            "https://meet.google.com/abc-mnop-xyz?authuser=1&hs=122",
            "https://meet.google.com/abc-mnop-xyz/",
            "HTTPS://MEET.GOOGLE.COM/ABC-MNOP-XYZ#x",
            "meet.google.com/abc-mnop-xyz",
        ] {
            assert_eq!(
                MeetingCode::parse(input).unwrap().as_str(),
                "abc-mnop-xyz",
                "{input}"
            );
        }
    }

    #[test]
    fn anything_else_is_refused_with_one_sentence() {
        for input in [
            "",
            "abc-mnop-xy",
            "abc-mnop-xyzz",
            "ab-cmnop-xyz",
            "abc--mnopxyz",
            "abc-mn0p-xyz",
            "abc mnop xyz",
            "https://meet.example.com/abc-mnop-xyz",
            "https://meet.google.com/abc-mnop-xyz/extra",
            "https://meet.google.com/lookup/abcdefghij",
            "abç-mnop-xyz",
        ] {
            let err = MeetingCode::parse(input).unwrap_err();
            assert_eq!(err.to_string(), MSG_NOT_A_CODE, "{input}");
        }
    }

    #[test]
    fn serde_checks_the_code_both_ways() {
        let code: MeetingCode = serde_json::from_str("\"ABC-MNOP-XYZ\"").unwrap();
        assert_eq!(serde_json::to_string(&code).unwrap(), "\"abc-mnop-xyz\"");
        assert!(serde_json::from_str::<MeetingCode>("\"nope\"").is_err());
        assert_eq!(code.to_string(), "abc-mnop-xyz");
    }
}
