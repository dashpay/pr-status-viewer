//! The words of a fetched meeting: its text from transcript entries and
//! notes, and its title. Pure.

use chrono::{DateTime, Utc};
use decisions_core::limits::{MAX_MEETING_TEXT_CHARS, MAX_MEETING_TITLE_CHARS};
use decisions_core::meeting::MeetingSource;

use super::code::MeetingCode;

/// Who said a line whose participant could not be read.
pub const SOMEONE: &str = "Someone";

/// `text` without control characters other than line breaks: `\r\n` and
/// `\r` become `\n`, a tab becomes a space, and a byte order mark is
/// dropped.
pub fn clean(text: &str) -> String {
    let unified = text.replace("\r\n", "\n").replace('\r', "\n");
    unified
        .chars()
        .filter_map(|c| match c {
            '\n' => Some('\n'),
            '\t' => Some(' '),
            '\u{feff}' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// `text` on one line: cleaned, every run of white space one space,
/// trimmed.
pub fn one_line(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One transcript line, `Name: text`; `None` when nothing was said.
pub fn entry_line(name: &str, text: &str) -> Option<String> {
    let said = one_line(text);
    if said.is_empty() {
        return None;
    }
    let who = one_line(name);
    let who = if who.is_empty() {
        SOMEONE
    } else {
        who.as_str()
    };
    Some(format!("{who}: {said}"))
}

/// The meeting's text from its notes and its transcript lines, and what it
/// holds; `None` when both are empty. With both, the notes come first under
/// a line `Notes:`, then the transcript under `Transcript:`. Cut at
/// [`MAX_MEETING_TEXT_CHARS`].
pub fn compose(notes: &str, transcript: &str) -> Option<(MeetingSource, String)> {
    let notes = trim_lines(&clean(notes));
    let transcript = trim_lines(&clean(transcript));
    let (source, text) = match (notes.is_empty(), transcript.is_empty()) {
        (true, true) => return None,
        (false, true) => (MeetingSource::Notes, notes),
        (true, false) => (MeetingSource::Transcript, transcript),
        (false, false) => (
            MeetingSource::TranscriptAndNotes,
            format!("Notes:\n{notes}\n\nTranscript:\n{transcript}"),
        ),
    };
    Some((source, cut_at_line(&text, MAX_MEETING_TEXT_CHARS)))
}

/// Trailing spaces off every line, and blank lines off both ends.
fn trim_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let first = lines.iter().position(|l| !l.is_empty());
    let last = lines.iter().rposition(|l| !l.is_empty());
    match (first, last) {
        (Some(first), Some(last)) => lines[first..=last].join("\n"),
        _ => String::new(),
    }
}

/// At most `limit` characters of `text`, ending at a line break: whole
/// lines only, unless the first line alone is longer, which is then cut.
pub fn cut_at_line(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut kept = String::new();
    let mut count = 0;
    for line in text.split('\n') {
        let needed = line.chars().count() + usize::from(count > 0);
        if count + needed > limit {
            break;
        }
        if count > 0 {
            kept.push('\n');
        }
        kept.push_str(line);
        count += needed;
    }
    if kept.is_empty() {
        return text.chars().take(limit).collect();
    }
    kept.trim_end().to_owned()
}

/// A title from a Gemini notes document's name, such as `Weekly sync -
/// 2026/12/17 10:00 CET - Notes by Gemini`: the last part is left out when
/// it names Gemini.
pub fn title_from_document(name: &str) -> Option<String> {
    let line = one_line(name);
    let base = match line.rsplit_once(" - ") {
        Some((head, tail)) if tail.to_lowercase().contains("gemini") => head.trim(),
        _ => line.as_str(),
    };
    let title = clip_title(base);
    (!title.is_empty()).then_some(title)
}

/// The title of a meeting without a notes document: `Meeting <code>`, or
/// `Meeting on <date>` when the code is not known.
pub fn fallback_title(code: Option<&MeetingCode>, held_at: DateTime<Utc>) -> String {
    match code {
        Some(code) => format!("Meeting {code}"),
        None => format!("Meeting on {}", held_at.format("%Y-%m-%d")),
    }
}

/// One line of at most [`MAX_MEETING_TITLE_CHARS`] characters.
pub fn clip_title(title: &str) -> String {
    let line = one_line(title);
    if line.chars().count() <= MAX_MEETING_TITLE_CHARS {
        return line;
    }
    let cut: String = line.chars().take(MAX_MEETING_TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn control_characters_go_and_line_breaks_stay() {
        assert_eq!(
            clean("\u{feff}a\tb\r\nc\rd\u{0}\u{7}\u{1b}[31me\n"),
            "a b\nc\nd[31me\n"
        );
        assert_eq!(one_line("  Ana \n  Lima\t"), "Ana Lima");
    }

    #[test]
    fn each_entry_is_one_line_with_its_speaker() {
        assert_eq!(
            entry_line("Ana", "Shall we ship\non Friday?").as_deref(),
            Some("Ana: Shall we ship on Friday?")
        );
        assert_eq!(entry_line("", "Yes.").as_deref(), Some("Someone: Yes."));
        assert_eq!(entry_line("Ana", " \n "), None);
    }

    #[test]
    fn notes_come_first_and_the_source_says_what_is_there() {
        assert_eq!(compose("", " \n"), None);
        assert_eq!(
            compose("", "Ana: Hi.\nBruno: Hello.\n"),
            Some((MeetingSource::Transcript, "Ana: Hi.\nBruno: Hello.".into()))
        );
        assert_eq!(
            compose("\n\nSummary\r\n- Ship it  \n\n", ""),
            Some((MeetingSource::Notes, "Summary\n- Ship it".into()))
        );
        assert_eq!(
            compose("Summary", "Ana: Hi."),
            Some((
                MeetingSource::TranscriptAndNotes,
                "Notes:\nSummary\n\nTranscript:\nAna: Hi.".into()
            ))
        );
    }

    #[test]
    fn long_text_is_cut_at_a_line_boundary() {
        assert_eq!(cut_at_line("ab\ncd\nef", 100), "ab\ncd\nef");
        assert_eq!(cut_at_line("ab\ncd\nef", 5), "ab\ncd");
        assert_eq!(cut_at_line("ab\ncd\nef", 6), "ab\ncd");
        assert_eq!(cut_at_line("ab\ncd\nef", 4), "ab");
        assert_eq!(cut_at_line("abcdef\ngh", 4), "abcd");
        assert_eq!(cut_at_line("éé\nüü", 3), "éé");

        let line = "Petra: ".to_owned() + &"word ".repeat(19) + "end";
        let long = vec![line.as_str(); 3_000].join("\n");
        assert!(long.chars().count() > MAX_MEETING_TEXT_CHARS);
        let (_, text) = compose("", &long).unwrap();
        assert!(text.chars().count() <= MAX_MEETING_TEXT_CHARS);
        assert!(text.ends_with("end"));
        assert!(text.lines().all(|l| l == line));
    }

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(
            title_from_document("Weekly sync - 2026/12/17 10:00 CET - Notes by Gemini").as_deref(),
            Some("Weekly sync - 2026/12/17 10:00 CET")
        );
        assert_eq!(
            title_from_document("Planning – Notes by Gemini").as_deref(),
            Some("Planning – Notes by Gemini")
        );
        assert_eq!(
            title_from_document("Design review").as_deref(),
            Some("Design review")
        );
        assert_eq!(title_from_document(" \n "), None);
        let long = clip_title(&"x".repeat(500));
        assert_eq!(long.chars().count(), MAX_MEETING_TITLE_CHARS);
        assert!(long.ends_with('…'));

        let held = "2026-12-17T09:00:00Z".parse().unwrap();
        let code = MeetingCode::parse("abc-mnop-xyz").unwrap();
        assert_eq!(fallback_title(Some(&code), held), "Meeting abc-mnop-xyz");
        assert_eq!(fallback_title(None, held), "Meeting on 2026-12-17");
    }
}
