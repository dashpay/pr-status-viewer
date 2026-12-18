//! The Meet REST API v2 and the two Drive API v3 calls: the addresses of
//! every read, and the parsing of every answer. Pure.
//!
//! Neither format is ours, so parsing is tolerant: an item that does not
//! read as expected is left out, and only an answer that is not a JSON
//! object at all is an error. Every resource name that goes back into an
//! address is checked first ([`is_record`], [`is_child`], [`is_space`],
//! [`is_document`]), so an answer can never point a read anywhere else.

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;
use url::Url;

use super::code::MeetingCode;

pub const MEET_BASE: &str = "https://meet.googleapis.com/v2/";
pub const DRIVE_FILES: &str = "https://www.googleapis.com/drive/v3/files/";
/// The largest page the Meet API gives.
pub const PAGE_SIZE: u32 = 100;
/// Longest id accepted in a resource name, and longest page token.
const MAX_ID: usize = 256;
const MAX_PAGE_TOKEN: usize = 2048;

/// The answer is not a JSON object, or not the expected one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// The filter for every meeting the person organized that ended at or after
/// `since`.
pub fn organized_filter(since: DateTime<Utc>) -> String {
    format!("end_time>=\"{}\"", timestamp(since))
}

/// The filter for the meetings of one code that ended at or after `since`.
pub fn series_filter(code: &MeetingCode, since: DateTime<Utc>) -> String {
    format!(
        "space.meeting_code = \"{}\" AND end_time>=\"{}\"",
        code.as_str(),
        timestamp(since)
    )
}

fn timestamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// One page of conference records matching `filter`.
pub fn conferences_url(filter: &str, page_token: Option<&str>) -> String {
    with_query(
        &format!("{MEET_BASE}conferenceRecords"),
        &[("filter", Some(filter)), ("pageToken", page_token)],
    )
}

/// The transcripts of `record` (`conferenceRecords/<id>`).
pub fn transcripts_url(record: &str) -> String {
    with_query(&format!("{MEET_BASE}{record}/transcripts"), &[])
}

/// The smart notes ("Take notes with Gemini") of `record`.
pub fn smart_notes_url(record: &str) -> String {
    with_query(&format!("{MEET_BASE}{record}/smartNotes"), &[])
}

/// One page of the entries of `transcript`.
pub fn entries_url(transcript: &str, page_token: Option<&str>) -> String {
    with_query(
        &format!("{MEET_BASE}{transcript}/entries"),
        &[("pageToken", page_token)],
    )
}

/// One participant (`conferenceRecords/<id>/participants/<id>`).
pub fn participant_url(participant: &str) -> String {
    format!("{MEET_BASE}{participant}")
}

/// One space (`spaces/<id>`).
pub fn space_url(space: &str) -> String {
    format!("{MEET_BASE}{space}")
}

/// A Google Doc exported as plain text.
pub fn export_url(document: &str) -> String {
    let base = format!("{DRIVE_FILES}{document}/export");
    match Url::parse(&base) {
        Ok(mut url) => {
            url.query_pairs_mut().append_pair("mimeType", "text/plain");
            url.into()
        }
        Err(_) => base,
    }
}

/// A Drive file's name, and nothing else.
pub fn document_name_url(document: &str) -> String {
    let base = format!("{DRIVE_FILES}{document}");
    match Url::parse(&base) {
        Ok(mut url) => {
            url.query_pairs_mut().append_pair("fields", "name");
            url.into()
        }
        Err(_) => base,
    }
}

/// `base` with `pageSize` and the given pairs that are set.
fn with_query(base: &str, pairs: &[(&str, Option<&str>)]) -> String {
    let Ok(mut url) = Url::parse(base) else {
        return base.to_owned();
    };
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("pageSize", &PAGE_SIZE.to_string());
        for (key, value) in pairs {
            if let Some(value) = value {
                query.append_pair(key, value);
            }
        }
    }
    url.into()
}

fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `conferenceRecords/<id>`.
pub fn is_record(name: &str) -> bool {
    matches!(name.split('/').collect::<Vec<_>>().as_slice(), ["conferenceRecords", id] if is_id(id))
}

/// `<record>/<kind>/<id>`, such as a transcript or a participant of
/// `record`.
pub fn is_child(name: &str, record: &str, kind: &str) -> bool {
    is_record(record)
        && name
            .strip_prefix(record)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.strip_prefix(kind))
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(is_id)
}

/// `spaces/<id>`.
pub fn is_space(name: &str) -> bool {
    matches!(name.split('/').collect::<Vec<_>>().as_slice(), ["spaces", id] if is_id(id))
}

/// A Drive file id.
pub fn is_document(id: &str) -> bool {
    is_id(id)
}

/// One conference record that has started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conference {
    /// `conferenceRecords/<id>`.
    pub name: String,
    pub start: DateTime<Utc>,
    /// `None` while it is running.
    pub end: Option<DateTime<Utc>>,
    /// `spaces/<id>`, when given and well formed.
    pub space: Option<String>,
}

/// A page of conference records, and the next page's token.
pub fn parse_conferences(body: &str) -> Result<(Vec<Conference>, Option<String>), Unreadable> {
    let value = object(body)?;
    let records = items(&value, "conferenceRecords")
        .filter_map(|item| {
            let name = text(item, "name").filter(|n| is_record(n))?;
            Some(Conference {
                name: name.to_owned(),
                start: time(item, "startTime")?,
                end: time(item, "endTime"),
                space: text(item, "space")
                    .filter(|s| is_space(s))
                    .map(str::to_owned),
            })
        })
        .collect();
    Ok((records, next_page(&value)))
}

/// Where a transcript or a notes document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    /// Being made: the meeting still runs, or it is still being written.
    Started,
    Ended,
    /// Ready to read.
    Generated,
    /// A state this version does not know.
    Unknown,
}

/// A transcript or a smart note of one conference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    /// `<record>/transcripts/<id>` or `<record>/smartNotes/<id>`.
    pub name: String,
    pub state: FileState,
    pub start: Option<DateTime<Utc>>,
    /// The Google Doc's id, when given and well formed.
    pub document: Option<String>,
}

/// The transcripts of `record`.
pub fn parse_transcripts(body: &str, record: &str) -> Result<Vec<Artifact>, Unreadable> {
    parse_artifacts(body, record, "transcripts")
}

/// The smart notes of `record`.
pub fn parse_smart_notes(body: &str, record: &str) -> Result<Vec<Artifact>, Unreadable> {
    parse_artifacts(body, record, "smartNotes")
}

fn parse_artifacts(body: &str, record: &str, kind: &str) -> Result<Vec<Artifact>, Unreadable> {
    let value = object(body)?;
    let mut found: Vec<Artifact> = items(&value, kind)
        .filter_map(|item| {
            let name = text(item, "name").filter(|n| is_child(n, record, kind))?;
            let state = match text(item, "state") {
                Some("STARTED") => FileState::Started,
                Some("ENDED") => FileState::Ended,
                Some("FILE_GENERATED") => FileState::Generated,
                _ => FileState::Unknown,
            };
            let document = item
                .get("docsDestination")
                .and_then(|d| text(d, "document"))
                .filter(|d| is_document(d))
                .map(str::to_owned);
            Some(Artifact {
                name: name.to_owned(),
                state,
                start: time(item, "startTime"),
                document,
            })
        })
        .collect();
    found.sort_by(|a, b| (a.start, &a.name).cmp(&(b.start, &b.name)));
    Ok(found)
}

/// One line said in a meeting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `<record>/participants/<id>`, as given.
    pub participant: Option<String>,
    pub text: String,
}

/// A page of transcript entries (oldest first), and the next page's token.
pub fn parse_entries(body: &str) -> Result<(Vec<Entry>, Option<String>), Unreadable> {
    let value = object(body)?;
    let entries = items(&value, "transcriptEntries")
        .filter_map(|item| {
            Some(Entry {
                participant: text(item, "participant").map(str::to_owned),
                text: item.get("text")?.as_str()?.to_owned(),
            })
        })
        .collect();
    Ok((entries, next_page(&value)))
}

/// The name a participant is shown by, whether signed in, anonymous or on
/// the phone.
pub fn parse_participant(body: &str) -> Option<String> {
    let value = object(body).ok()?;
    ["signedinUser", "anonymousUser", "phoneUser"]
        .iter()
        .find_map(|kind| {
            value
                .get(kind)
                .and_then(|user| text(user, "displayName"))
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
        })
}

/// A space's meeting code.
pub fn parse_space_code(body: &str) -> Option<MeetingCode> {
    let value = object(body).ok()?;
    MeetingCode::parse(text(&value, "meetingCode")?).ok()
}

/// A Drive file's name.
pub fn parse_document_name(body: &str) -> Option<String> {
    let value = object(body).ok()?;
    text(&value, "name").map(str::to_owned)
}

fn object(body: &str) -> Result<Value, Unreadable> {
    serde_json::from_str::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or(Unreadable)
}

fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn time(value: &Value, key: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text(value, key)?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn next_page(value: &Value) -> Option<String> {
    text(value, "nextPageToken")
        .filter(|t| t.len() <= MAX_PAGE_TOKEN)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use pretty_assertions::assert_eq;

    const CONFERENCES: &str = include_str!("../../tests/fixtures/google/conference_records.json");
    const TRANSCRIPTS: &str = include_str!("../../tests/fixtures/google/transcripts.json");
    const ENTRIES: &str = include_str!("../../tests/fixtures/google/transcript_entries.json");
    const SMART_NOTES: &str = include_str!("../../tests/fixtures/google/smart_notes.json");
    const SPACE: &str = include_str!("../../tests/fixtures/google/space.json");
    const PARTICIPANTS: &str = include_str!("../../tests/fixtures/google/participants.json");
    const DRIVE_FILE: &str = include_str!("../../tests/fixtures/google/drive_file.json");

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn query(url: &str) -> HashMap<String, String> {
        Url::parse(url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect()
    }

    #[test]
    fn the_list_filters_name_the_end_and_the_code() {
        let since = at("2026-12-01T00:00:00.250Z");
        assert_eq!(
            organized_filter(since),
            "end_time>=\"2026-12-01T00:00:00Z\""
        );
        let code = MeetingCode::parse("abc-mnop-xyz").unwrap();
        assert_eq!(
            series_filter(&code, since),
            "space.meeting_code = \"abc-mnop-xyz\" AND end_time>=\"2026-12-01T00:00:00Z\""
        );
        let url = conferences_url(&series_filter(&code, since), Some("tok en"));
        assert!(url.starts_with("https://meet.googleapis.com/v2/conferenceRecords?"));
        let q = query(&url);
        assert_eq!(q["filter"], series_filter(&code, since));
        assert_eq!(q["pageSize"], "100");
        assert_eq!(q["pageToken"], "tok en");
        assert!(!query(&conferences_url("x", None)).contains_key("pageToken"));
    }

    #[test]
    fn every_address_is_on_meet_or_drive() {
        assert_eq!(
            transcripts_url("conferenceRecords/c1"),
            "https://meet.googleapis.com/v2/conferenceRecords/c1/transcripts?pageSize=100"
        );
        assert_eq!(
            smart_notes_url("conferenceRecords/c1"),
            "https://meet.googleapis.com/v2/conferenceRecords/c1/smartNotes?pageSize=100"
        );
        assert_eq!(
            entries_url("conferenceRecords/c1/transcripts/t1", Some("p2")),
            "https://meet.googleapis.com/v2/conferenceRecords/c1/transcripts/t1/entries?pageSize=100&pageToken=p2"
        );
        assert_eq!(
            participant_url("conferenceRecords/c1/participants/p1"),
            "https://meet.googleapis.com/v2/conferenceRecords/c1/participants/p1"
        );
        assert_eq!(
            space_url("spaces/s1"),
            "https://meet.googleapis.com/v2/spaces/s1"
        );
        assert_eq!(
            export_url("doc_1"),
            "https://www.googleapis.com/drive/v3/files/doc_1/export?mimeType=text%2Fplain"
        );
        assert_eq!(
            document_name_url("doc_1"),
            "https://www.googleapis.com/drive/v3/files/doc_1?fields=name"
        );
    }

    #[test]
    fn names_from_an_answer_must_be_what_they_claim() {
        assert!(is_record("conferenceRecords/abc-1_2"));
        for bad in [
            "conferenceRecords/",
            "conferenceRecords/a/b",
            "conferenceRecords/../spaces",
            "conferenceRecords/a?x=1",
            "spaces/a",
            "conferenceRecords/a%2F",
        ] {
            assert!(!is_record(bad), "{bad}");
        }
        let r = "conferenceRecords/c1";
        assert!(is_child(
            "conferenceRecords/c1/participants/p1",
            r,
            "participants"
        ));
        assert!(!is_child(
            "conferenceRecords/c2/participants/p1",
            r,
            "participants"
        ));
        assert!(!is_child(
            "conferenceRecords/c1/participants/p1/x",
            r,
            "participants"
        ));
        assert!(!is_child(
            "conferenceRecords/c1/transcripts/t1",
            r,
            "participants"
        ));
        assert!(!is_child(
            "conferenceRecords/c1/participants/",
            r,
            "participants"
        ));
        assert!(is_space("spaces/s-1"));
        assert!(!is_space("spaces/s/1"));
        assert!(is_document("1AbC_d-e"));
        assert!(!is_document("../x"));
        assert!(!is_document(""));
    }

    #[test]
    fn conference_records_are_read_and_odd_ones_left_out() {
        let (records, next) = parse_conferences(CONFERENCES).unwrap();
        assert_eq!(next.as_deref(), Some("page-2"));
        let names: Vec<&str> = records.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "conferenceRecords/rec-running",
                "conferenceRecords/rec-weekly",
                "conferenceRecords/rec-planning"
            ]
        );
        assert_eq!(records[0].end, None);
        assert_eq!(records[1].start, at("2026-12-17T09:00:03.120Z"));
        assert_eq!(records[1].end, Some(at("2026-12-17T09:31:40Z")));
        assert_eq!(records[1].space.as_deref(), Some("spaces/space-weekly"));
        assert_eq!(records[2].space, None);
        assert_eq!(parse_conferences("{}").unwrap(), (vec![], None));
        assert_eq!(parse_conferences("[]"), Err(Unreadable));
        assert_eq!(parse_conferences("<html>"), Err(Unreadable));
    }

    #[test]
    fn transcripts_and_notes_are_read_in_start_order() {
        let r = "conferenceRecords/rec-weekly";
        let transcripts = parse_transcripts(TRANSCRIPTS, r).unwrap();
        assert_eq!(
            transcripts
                .iter()
                .map(|t| (t.name.as_str(), t.state, t.document.as_deref()))
                .collect::<Vec<_>>(),
            [
                (
                    "conferenceRecords/rec-weekly/transcripts/t-1",
                    FileState::Generated,
                    Some("doc-transcript-1")
                ),
                (
                    "conferenceRecords/rec-weekly/transcripts/t-2",
                    FileState::Ended,
                    None
                ),
            ]
        );
        let notes = parse_smart_notes(SMART_NOTES, r).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].state, FileState::Generated);
        assert_eq!(notes[0].document.as_deref(), Some("doc-notes-1"));
        // The fixture's transcript of another record (`.../other/...`) is
        // not this one's, and a record with none in the answer gets none.
        assert_eq!(transcripts.len(), 2);
        assert!(
            parse_transcripts(TRANSCRIPTS, "conferenceRecords/third")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn entries_participants_spaces_and_documents_are_read() {
        let (entries, next) = parse_entries(ENTRIES).unwrap();
        assert_eq!(next.as_deref(), Some("entries-2"));
        assert_eq!(entries.len(), 4);
        assert_eq!(
            entries[0],
            Entry {
                participant: Some("conferenceRecords/rec-weekly/participants/p-ana".into()),
                text: "Shall we ship the importer on Friday?".into(),
            }
        );
        assert_eq!(entries[3].participant, None);

        let participants: Value = serde_json::from_str(PARTICIPANTS).unwrap();
        let names: Vec<Option<String>> = participants
            .as_array()
            .unwrap()
            .iter()
            .map(|p| parse_participant(&p.to_string()))
            .collect();
        assert_eq!(
            names,
            [
                Some("Ana".to_owned()),
                Some("Petra".to_owned()),
                Some("Bruno".to_owned()),
                None
            ]
        );

        assert_eq!(
            parse_space_code(SPACE)
                .map(|c| c.as_str().to_owned())
                .as_deref(),
            Some("abc-mnop-xyz")
        );
        assert_eq!(parse_space_code(r#"{"meetingCode":"nope"}"#), None);
        assert_eq!(
            parse_document_name(DRIVE_FILE).as_deref(),
            Some("Weekly sync - 2026/12/17 10:00 CET - Notes by Gemini")
        );
        assert_eq!(parse_document_name("{}"), None);
    }
}
