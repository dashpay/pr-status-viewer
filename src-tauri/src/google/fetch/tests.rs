//! `fetch` against a scripted Google: the Meet and Drive answers come from
//! the made-up fixtures in `tests/fixtures/google/`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use chrono::{DateTime, Utc};
use decisions_core::meeting::MeetingSource;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::google::oauth::{OAuthApp, StoredGoogle};
use crate::google::{GoogleMeet, GoogleState, oauth};
use crate::secrets::FakeKeychain;
use crate::t3::remote::fake::{FakeHttp, json_response};
use crate::t3::remote::http::{HttpRequest, HttpResponse, Method};

const CONFERENCES: &str = include_str!("../../../tests/fixtures/google/conference_records.json");
const TRANSCRIPTS: &str = include_str!("../../../tests/fixtures/google/transcripts.json");
const ENTRIES: &str = include_str!("../../../tests/fixtures/google/transcript_entries.json");
const ENTRIES_2: &str = include_str!("../../../tests/fixtures/google/transcript_entries_2.json");
const PARTICIPANTS: &str = include_str!("../../../tests/fixtures/google/participants.json");
const SMART_NOTES: &str = include_str!("../../../tests/fixtures/google/smart_notes.json");
const SPACE: &str = include_str!("../../../tests/fixtures/google/space.json");
const DRIVE_FILE: &str = include_str!("../../../tests/fixtures/google/drive_file.json");
const NOTES_EXPORT: &str = include_str!("../../../tests/fixtures/google/notes_export.txt");

const NOW: &str = "2026-12-18T12:00:00Z";
const SINCE: &str = "2026-12-01T00:00:00Z";
const BOTH: &str = "openid https://www.googleapis.com/auth/meetings.space.readonly https://www.googleapis.com/auth/drive.meet.readonly";
const MEET_ONLY: &str = "openid https://www.googleapis.com/auth/meetings.space.readonly";

const WEEKLY: &str = "conferenceRecords/rec-weekly";
const PLANNING: &str = "conferenceRecords/rec-planning";
const EMPTY: &str = "conferenceRecords/rec-empty";
const RECENT: &str = "conferenceRecords/rec-recent";
const SEEN: &str = "conferenceRecords/rec-seen";
const OLD: &str = "conferenceRecords/rec-old";

fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn query(req: &HttpRequest) -> HashMap<String, String> {
    url::Url::parse(&req.url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

fn record(id: &str, start: &str, end: Option<&str>) -> Value {
    let mut value = json!({"name": format!("conferenceRecords/{id}"), "startTime": start});
    if let Some(end) = end {
        value["endTime"] = json!(end);
    }
    value
}

fn transcript(record: &str, id: &str, state: &str) -> Value {
    json!({"name": format!("{record}/transcripts/{id}"), "state": state, "startTime": "2026-12-01T00:00:00Z"})
}

fn status(code: u16) -> HttpResponse {
    json_response(code, json!({"error": {"code": code}}))
}

/// A scripted Google: tokens, and whatever each test adds.
struct Google {
    http: FakeHttp,
}

impl Google {
    fn new() -> Self {
        let http = FakeHttp::new();
        http.on(Method::Post, "/token", |_| {
            Ok(json_response(
                200,
                json!({"access_token": "ya29.access", "expires_in": 3599, "token_type": "Bearer"}),
            ))
        });
        Self { http }
    }

    /// The conference list: `pages[0]` first, then the page each
    /// `page-<n>` token names.
    fn list(&self, pages: Vec<Value>) {
        self.http
            .on(Method::Get, "/v2/conferenceRecords", move |req| {
                let index = query(req)
                    .get("pageToken")
                    .and_then(|t| t.strip_prefix("page-"))
                    .and_then(|n| n.parse::<usize>().ok())
                    .map_or(0, |n| n - 1);
                Ok(json_response(
                    200,
                    pages.get(index).cloned().unwrap_or(json!({})),
                ))
            });
    }

    fn json(&self, path: &str, body: Value) {
        self.http.on(Method::Get, path, move |_| {
            Ok(json_response(200, body.clone()))
        });
    }

    fn fail(&self, path: &str, code: u16) {
        self.http.on(Method::Get, path, move |_| Ok(status(code)));
    }

    /// rec-weekly: a ready transcript (two pages of entries) and a second
    /// one that never got its file, ready Gemini notes, its space, and its
    /// speakers (one of whom cannot be read).
    fn weekly(&self) {
        self.json(&format!("/v2/{WEEKLY}/transcripts"), fixture(TRANSCRIPTS));
        self.json(&format!("/v2/{WEEKLY}/smartNotes"), fixture(SMART_NOTES));
        self.http.on(
            Method::Get,
            &format!("/v2/{WEEKLY}/transcripts/t-1/entries"),
            |req| {
                let page = match query(req).get("pageToken").map(String::as_str) {
                    None => ENTRIES,
                    Some("entries-2") => ENTRIES_2,
                    Some(other) => panic!("unexpected page {other}"),
                };
                Ok(json_response(200, fixture(page)))
            },
        );
        let participants = fixture(PARTICIPANTS);
        for (index, id) in [(0, "p-ana"), (1, "p-petra"), (2, "p-bruno")] {
            self.json(
                &format!("/v2/{WEEKLY}/participants/{id}"),
                participants[index].clone(),
            );
        }
        self.http
            .on(Method::Get, "/drive/v3/files/doc-notes-1/export", |req| {
                assert_eq!(query(req)["mimeType"], "text/plain");
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![("content-type".into(), "text/plain".into())],
                    body: NOTES_EXPORT.into(),
                })
            });
        self.http
            .on(Method::Get, "/drive/v3/files/doc-notes-1", |req| {
                assert_eq!(query(req)["fields"], "name");
                Ok(json_response(200, fixture(DRIVE_FILE)))
            });
        self.json("/v2/spaces/space-weekly", fixture(SPACE));
    }

    /// rec-planning: one ready transcript, no notes, no space.
    fn planning(&self) {
        self.json(
            &format!("/v2/{PLANNING}/transcripts"),
            json!({"transcripts": [transcript(PLANNING, "t-1", "FILE_GENERATED")]}),
        );
        self.json(&format!("/v2/{PLANNING}/smartNotes"), json!({}));
        self.json(
            &format!("/v2/{PLANNING}/transcripts/t-1/entries"),
            json!({"transcriptEntries": [{"participant": format!("{PLANNING}/participants/p-sam"), "text": "Let us plan the next release."}]}),
        );
        self.json(
            &format!("/v2/{PLANNING}/participants/p-sam"),
            json!({"signedinUser": {"user": "users/1", "displayName": "Sam"}}),
        );
    }

    /// The fixture's first page, then a second page with a conference that
    /// has nothing to read, one already seen, one that ended before `since`,
    /// and one whose transcript is still being made.
    fn standard_list(&self) {
        self.list(vec![
            fixture(CONFERENCES),
            json!({"conferenceRecords": [
                record("rec-empty", "2026-12-10T10:00:00Z", Some("2026-12-10T10:30:00Z")),
                record("rec-seen", "2026-12-12T10:00:00Z", Some("2026-12-12T10:30:00Z")),
                record("rec-old", "2026-11-20T10:00:00Z", Some("2026-11-20T10:30:00Z")),
                record("rec-recent", "2026-12-18T10:00:00Z", Some("2026-12-18T11:00:00Z")),
            ]}),
        ]);
        self.json(&format!("/v2/{EMPTY}/transcripts"), json!({}));
        self.json(&format!("/v2/{EMPTY}/smartNotes"), json!({}));
        self.json(
            &format!("/v2/{RECENT}/transcripts"),
            json!({"transcripts": [transcript(RECENT, "t-1", "STARTED")]}),
        );
        self.json(&format!("/v2/{RECENT}/smartNotes"), json!({}));
        self.weekly();
        self.planning();
    }

    fn client(self, scope: &str) -> GoogleClient<FakeHttp, FakeKeychain> {
        let keychain = Arc::new(FakeKeychain::default());
        oauth::save(
            &*keychain,
            &StoredGoogle {
                refresh_token: "1//kept".into(),
                scope: scope.into(),
                email: None,
            },
        )
        .unwrap();
        GoogleClient::with_app(
            self.http,
            keychain,
            Some(OAuthApp {
                client_id: "123-abc.apps.googleusercontent.com".into(),
                client_secret: None,
            }),
        )
        .with_clock(|| at(NOW))
    }
}

fn organized() -> ReadingSettings {
    ReadingSettings {
        organized: true,
        series: vec![],
    }
}

fn series(codes: &[&str]) -> ReadingSettings {
    ReadingSettings {
        organized: false,
        series: codes
            .iter()
            .map(|c| MeetingCode::parse(c).unwrap())
            .collect(),
    }
}

fn request<'a>(
    settings: &'a ReadingSettings,
    seen: &'a HashSet<String>,
    max_meetings: usize,
) -> FetchRequest<'a> {
    FetchRequest {
        settings,
        since: at(SINCE),
        seen,
        now: at(NOW),
        max_meetings,
    }
}

fn paths(client: &GoogleClient<FakeHttp, FakeKeychain>) -> Vec<String> {
    client
        .http
        .sent
        .lock()
        .unwrap()
        .iter()
        .map(|r| url::Url::parse(&r.url).unwrap().path().to_owned())
        .collect()
}

fn count(client: &GoogleClient<FakeHttp, FakeKeychain>, path: &str) -> usize {
    paths(client).iter().filter(|p| *p == path).count()
}

fn seen_set(records: &[&str]) -> HashSet<String> {
    records.iter().map(|r| (*r).to_owned()).collect()
}

#[tokio::test]
async fn nothing_allowed_means_no_request_at_all() {
    let google = Google::new();
    google.standard_list();
    let client = google.client(BOTH);
    let seen = HashSet::new();
    let none = ReadingSettings::default();
    assert_eq!(
        client.fetch(request(&none, &seen, 5)).await.unwrap(),
        FetchOutcome::default()
    );
    assert_eq!(
        client.fetch(request(&organized(), &seen, 0)).await.unwrap(),
        FetchOutcome::default()
    );
    assert!(client.http.sent.lock().unwrap().is_empty());
    assert_eq!(client.keychain.gets.load(Ordering::SeqCst), 0);
}

#[test]
fn organized_is_one_list_and_codes_are_listed_only_without_it() {
    let since = at(SINCE);
    let mut settings = series(&["abc-mnop-xyz", "ABC-MNOP-XYZ", "def-ghij-klm"]);
    assert_eq!(
        filters_for(&settings, since),
        [
            "space.meeting_code = \"abc-mnop-xyz\" AND end_time>=\"2026-12-01T00:00:00Z\"",
            "space.meeting_code = \"def-ghij-klm\" AND end_time>=\"2026-12-01T00:00:00Z\"",
        ]
    );
    settings.organized = true;
    assert_eq!(
        filters_for(&settings, since),
        ["end_time>=\"2026-12-01T00:00:00Z\""]
    );
    assert!(filters_for(&ReadingSettings::default(), since).is_empty());
    let many: Vec<String> = (0..30)
        .map(|i| {
            format!(
                "abc-mnop-x{}{}",
                (b'a' + i / 26) as char,
                (b'a' + i % 26) as char
            )
        })
        .collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(filters_for(&series(&many), since).len(), MAX_SERIES);
}

#[tokio::test]
async fn the_lists_carry_the_filters_and_the_access_token() {
    let google = Google::new();
    let filters = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_filters = Arc::clone(&filters);
    google
        .http
        .on(Method::Get, "/v2/conferenceRecords", move |req| {
            assert_eq!(req.header("authorization"), Some("Bearer ya29.access"));
            let q = query(req);
            assert_eq!(q["pageSize"], "100");
            seen_filters.lock().unwrap().push(q["filter"].clone());
            Ok(json_response(200, json!({})))
        });
    let client = google.client(BOTH);
    let seen = HashSet::new();
    let mut settings = series(&["abc-mnop-xyz", "def-ghij-klm"]);
    client.fetch(request(&settings, &seen, 5)).await.unwrap();
    settings.organized = true;
    client.fetch(request(&settings, &seen, 5)).await.unwrap();
    assert_eq!(
        *filters.lock().unwrap(),
        [
            "space.meeting_code = \"abc-mnop-xyz\" AND end_time>=\"2026-12-01T00:00:00Z\"",
            "space.meeting_code = \"def-ghij-klm\" AND end_time>=\"2026-12-01T00:00:00Z\"",
            "end_time>=\"2026-12-01T00:00:00Z\"",
        ]
    );
    // One token for both calls.
    assert_eq!(count(&client, "/token"), 1);
}

#[tokio::test]
async fn reads_oldest_end_first_and_skips_seen_running_and_older_conferences() {
    let google = Google::new();
    google.standard_list();
    let client = google.client(BOTH);
    let seen = seen_set(&[SEEN]);
    let outcome = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap();

    assert_eq!(
        outcome
            .meetings
            .iter()
            .map(|m| m.record.as_str())
            .collect::<Vec<_>>(),
        [PLANNING, WEEKLY]
    );
    // rec-empty has nothing to read: done. rec-recent is still being made:
    // not done.
    assert_eq!(outcome.done, [EMPTY, PLANNING, WEEKLY]);

    let weekly = &outcome.meetings[1];
    assert_eq!(weekly.title, "Weekly sync - 2026/12/17 10:00 CET");
    assert_eq!(weekly.held_at, at("2026-12-17T09:00:03.120Z"));
    assert_eq!(weekly.source, MeetingSource::TranscriptAndNotes);
    assert_eq!(
        weekly.text,
        "Notes:\n\
         Summary\n\
         The team agreed to ship the importer once the migration is ready.\n\
         \n\
         Next steps\n\
         - Petra decides on the release date by Thursday.\n\
         \n\
         Transcript:\n\
         Ana: Shall we ship the importer on Friday?\n\
         Bruno: Only if the migration is ready.\n\
         Ana: Then Petra decides by Thursday.\n\
         Someone: Agreed.\n\
         Petra: I will.\n\
         Someone: Bye.\n\
         Bruno: See you."
    );

    let planning = &outcome.meetings[0];
    assert_eq!(planning.source, MeetingSource::Transcript);
    assert_eq!(planning.text, "Sam: Let us plan the next release.");
    // No space and no notes: the title is the date.
    assert_eq!(planning.title, "Meeting on 2026-12-16");

    // Each speaker read once; the one who cannot be read is "Someone".
    for id in ["p-ana", "p-bruno", "p-petra", "p-left"] {
        assert_eq!(
            count(&client, &format!("/v2/{WEEKLY}/participants/{id}")),
            1,
            "{id}"
        );
    }
    // The finished transcript's entries, both pages; never the one without
    // a file.
    assert_eq!(
        count(&client, &format!("/v2/{WEEKLY}/transcripts/t-1/entries")),
        2
    );
    assert_eq!(
        count(&client, &format!("/v2/{WEEKLY}/transcripts/t-2/entries")),
        0
    );
    // Nothing of a conference seen, running or older than `since`, and no
    // space read when the notes gave the title.
    for record in [SEEN, OLD, "conferenceRecords/rec-running"] {
        assert!(
            paths(&client).iter().all(|p| !p.contains(record)),
            "{record}"
        );
    }
    assert_eq!(count(&client, "/v2/spaces/space-weekly"), 0);
    // Both list pages, and every request to Google over https.
    assert_eq!(count(&client, "/v2/conferenceRecords"), 2);
    assert!(
        client
            .http
            .sent
            .lock()
            .unwrap()
            .iter()
            .all(|r| net::check_url(&r.url).is_ok())
    );

    // Next time, with what was done: only the one still being made is
    // asked again.
    let seen: HashSet<String> = outcome
        .done
        .iter()
        .cloned()
        .chain([SEEN.to_owned()])
        .collect();
    let again = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap();
    assert_eq!(again, FetchOutcome::default());
    assert_eq!(count(&client, &format!("/v2/{RECENT}/transcripts")), 2);
    assert_eq!(count(&client, &format!("/v2/{WEEKLY}/transcripts")), 1);
}

#[tokio::test]
async fn without_drive_only_transcripts_are_read_and_the_title_is_the_code() {
    let google = Google::new();
    google.list(vec![
        json!({"conferenceRecords": [fixture(CONFERENCES)["conferenceRecords"][1].clone()]}),
    ]);
    google.weekly();
    let client = google.client(MEET_ONLY);
    assert_eq!(
        client.state(),
        GoogleState::SignedIn {
            email: None,
            notes: false
        }
    );
    let seen = HashSet::new();
    let outcome = client
        .fetch(request(&series(&["abc-mnop-xyz"]), &seen, 10))
        .await
        .unwrap();
    assert_eq!(outcome.meetings.len(), 1);
    let weekly = &outcome.meetings[0];
    assert_eq!(weekly.source, MeetingSource::Transcript);
    assert_eq!(weekly.title, "Meeting abc-mnop-xyz");
    assert!(weekly.text.starts_with("Ana: Shall we ship"));
    assert!(!weekly.text.contains("Notes:"));
    assert!(
        paths(&client)
            .iter()
            .all(|p| !p.contains("smartNotes") && !p.starts_with("/drive/"))
    );
}

#[tokio::test]
async fn a_notes_document_that_is_gone_leaves_the_transcript() {
    let google = Google::new();
    google.list(vec![
        json!({"conferenceRecords": [fixture(CONFERENCES)["conferenceRecords"][1].clone()]}),
    ]);
    google.weekly();
    google.fail("/drive/v3/files/doc-notes-1/export", 404);
    let client = google.client(BOTH);
    let seen = HashSet::new();
    let outcome = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap();
    assert_eq!(outcome.meetings[0].source, MeetingSource::Transcript);
    assert_eq!(outcome.meetings[0].title, "Meeting abc-mnop-xyz");
    assert_eq!(outcome.done, [WEEKLY]);
}

#[tokio::test]
async fn files_still_being_made_are_waited_for_three_hours() {
    let google = Google::new();
    google.list(vec![json!({"conferenceRecords": [
        record("ended-1h", "2026-12-18T10:00:00Z", Some("2026-12-18T11:00:00Z")),
        record("ended-4h", "2026-12-18T07:00:00Z", Some("2026-12-18T08:00:00Z")),
        record("bare-1h", "2026-12-18T10:30:00Z", Some("2026-12-18T11:00:00Z")),
        record("notes-1h", "2026-12-18T10:30:00Z", Some("2026-12-18T11:00:00Z")),
    ]})]);
    for id in ["ended-1h", "ended-4h"] {
        let record = format!("conferenceRecords/{id}");
        google.json(
            &format!("/v2/{record}/transcripts"),
            json!({"transcripts": [transcript(&record, "t-1", "ENDED")]}),
        );
        google.json(&format!("/v2/{record}/smartNotes"), json!({}));
    }
    google.json("/v2/conferenceRecords/bare-1h/transcripts", json!({}));
    google.json("/v2/conferenceRecords/bare-1h/smartNotes", json!({}));
    // A ready transcript, notes still being written: wait for both.
    google.json(
        "/v2/conferenceRecords/notes-1h/transcripts",
        json!({"transcripts": [transcript("conferenceRecords/notes-1h", "t-1", "FILE_GENERATED")]}),
    );
    google.json(
        "/v2/conferenceRecords/notes-1h/smartNotes",
        json!({"smartNotes": [{"name": "conferenceRecords/notes-1h/smartNotes/n-1", "state": "STARTED"}]}),
    );
    let client = google.client(BOTH);
    let seen = HashSet::new();
    let outcome = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap();
    assert!(outcome.meetings.is_empty());
    let mut done = outcome.done.clone();
    done.sort();
    assert_eq!(
        done,
        ["conferenceRecords/bare-1h", "conferenceRecords/ended-4h"]
    );
    assert_eq!(
        count(
            &client,
            "/v2/conferenceRecords/notes-1h/transcripts/t-1/entries"
        ),
        0
    );
}

#[tokio::test]
async fn max_meetings_and_the_record_cap_bound_a_call() {
    let google = Google::new();
    google.standard_list();
    let client = google.client(BOTH);
    let seen = seen_set(&[SEEN]);
    let outcome = client.fetch(request(&organized(), &seen, 1)).await.unwrap();
    assert_eq!(outcome.meetings.len(), 1);
    assert_eq!(outcome.meetings[0].record, PLANNING);
    assert_eq!(outcome.done, [EMPTY, PLANNING]);
    assert_eq!(count(&client, &format!("/v2/{WEEKLY}/transcripts")), 0);

    // 60 conferences with nothing to read: 50 looked at.
    let google = Google::new();
    let records: Vec<Value> = (0..60)
        .map(|i| {
            record(
                &format!("rec-{i:02}"),
                "2026-12-02T10:00:00Z",
                Some(&format!("2026-12-02T{:02}:{:02}:00Z", 10 + i / 60, i % 60)),
            )
        })
        .collect();
    google.list(vec![json!({"conferenceRecords": records})]);
    let client = google.client(MEET_ONLY);
    let seen = HashSet::new();
    let outcome = client
        .fetch(request(&organized(), &seen, 100))
        .await
        .unwrap();
    assert_eq!(outcome.done.len(), MAX_RECORDS_PER_CALL);
    assert_eq!(outcome.done[0], "conferenceRecords/rec-00");
    assert_eq!(outcome.done[49], "conferenceRecords/rec-49");
}

#[tokio::test]
async fn pages_are_bounded_and_a_record_is_read_once() {
    let google = Google::new();
    // A list that never ends: three pages are read.
    let listed = Arc::new(std::sync::Mutex::new(0));
    let pages = Arc::clone(&listed);
    google.http.on(Method::Get, "/v2/conferenceRecords", move |req| {
        let mut n = pages.lock().unwrap();
        *n += 1;
        let _ = query(req);
        Ok(json_response(
            200,
            json!({"conferenceRecords": [record("rec-same", "2026-12-17T09:00:00Z", Some("2026-12-17T09:30:00Z"))], "nextPageToken": format!("next-{n}")}),
        ))
    });
    // A transcript whose entries never end: twenty pages are read.
    let record_name = "conferenceRecords/rec-same";
    google.json(
        &format!("/v2/{record_name}/transcripts"),
        json!({"transcripts": [transcript(record_name, "t-1", "FILE_GENERATED")]}),
    );
    let entry_pages = Arc::new(std::sync::Mutex::new(0));
    let entries = Arc::clone(&entry_pages);
    google.http.on(
        Method::Get,
        &format!("/v2/{record_name}/transcripts/t-1/entries"),
        move |_| {
            let mut n = entries.lock().unwrap();
            *n += 1;
            Ok(json_response(
                200,
                json!({"transcriptEntries": [{"text": format!("Line {n}.")}], "nextPageToken": format!("e-{n}")}),
            ))
        },
    );
    let client = google.client(MEET_ONLY);
    let seen = HashSet::new();
    // Two codes that both list the same conference.
    let outcome = client
        .fetch(request(
            &series(&["abc-mnop-xyz", "def-ghij-klm"]),
            &seen,
            10,
        ))
        .await
        .unwrap();
    assert_eq!(*listed.lock().unwrap(), 2 * MAX_LIST_PAGES);
    assert_eq!(*entry_pages.lock().unwrap(), MAX_ENTRY_PAGES);
    assert_eq!(outcome.done, [record_name]);
    assert_eq!(count(&client, &format!("/v2/{record_name}/transcripts")), 1);
    let text = &outcome.meetings[0].text;
    assert!(text.starts_with("Someone: Line 1.\n"));
    assert!(text.ends_with("Someone: Line 20."));
}

#[tokio::test]
async fn a_conference_answered_oddly_is_skipped_and_not_done() {
    let google = Google::new();
    google.standard_list();
    google.fail(&format!("/v2/{PLANNING}/transcripts"), 400);
    let client = google.client(BOTH);
    let seen = seen_set(&[SEEN]);
    let outcome = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap();
    assert_eq!(outcome.done, [EMPTY, WEEKLY]);
    assert_eq!(outcome.meetings.len(), 1);
}

#[tokio::test]
async fn google_too_busy_stops_the_call_with_what_was_read() {
    let google = Google::new();
    google.standard_list();
    google.fail(&format!("/v2/{WEEKLY}/transcripts"), 429);
    let client = google.client(BOTH);
    let seen = seen_set(&[SEEN]);
    let outcome = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap();
    assert_eq!(outcome.done, [EMPTY, PLANNING]);
    // Nothing after the stop.
    assert_eq!(count(&client, &format!("/v2/{RECENT}/transcripts")), 0);

    // Stopped before anything was read: the error, in one sentence.
    for code in [429, 500, 503] {
        let google = Google::new();
        google.standard_list();
        google.fail(&format!("/v2/{EMPTY}/transcripts"), code);
        let client = google.client(BOTH);
        let err = client
            .fetch(request(&organized(), &seen, 10))
            .await
            .unwrap_err();
        assert!(
            [net::MSG_RATE_LIMITED, net::MSG_GOOGLE_DOWN].contains(&err.to_string().as_str()),
            "{err}"
        );
    }

    // A list Google refuses outright.
    let google = Google::new();
    google.fail("/v2/conferenceRecords", 403);
    let client = google.client(BOTH);
    let err = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), MSG_LIST_REFUSED);
}

#[tokio::test]
async fn a_refused_access_token_is_dropped_and_renewed_next_time() {
    let google = Google::new();
    google.fail("/v2/conferenceRecords", 401);
    let client = google.client(BOTH);
    let seen = HashSet::new();
    let err = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), net::MSG_TOKEN_REFUSED);
    assert_eq!(count(&client, "/token"), 1);
    let _ = client.fetch(request(&organized(), &seen, 10)).await;
    assert_eq!(count(&client, "/token"), 2);
    // Still signed in: a refused access token is not a refused sign-in.
    assert!(matches!(client.state(), GoogleState::SignedIn { .. }));
}

#[tokio::test]
async fn a_sign_in_google_no_longer_accepts_signs_out_quietly() {
    let google = Google::new();
    google.http.on(Method::Post, "/token", |_| {
        Ok(json_response(400, json!({"error": "invalid_grant"})))
    });
    google.standard_list();
    let client = google.client(BOTH);
    let seen = HashSet::new();
    let err = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        crate::google::session::MSG_SIGNED_OUT_BY_GOOGLE
    );
    assert_eq!(client.state(), GoogleState::SignedOut);
    assert!(client.keychain.items.lock().unwrap().is_empty());
    assert_eq!(count(&client, "/v2/conferenceRecords"), 0);
}

#[tokio::test]
async fn signed_out_nothing_is_read() {
    let google = Google::new();
    google.standard_list();
    let client = google.client(BOTH);
    client.sign_out().await.unwrap();
    let seen = HashSet::new();
    let err = client
        .fetch(request(&organized(), &seen, 10))
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), crate::google::session::MSG_SIGNED_OUT);
    assert!(paths(&client).iter().all(|p| p == "/revoke"));
}
