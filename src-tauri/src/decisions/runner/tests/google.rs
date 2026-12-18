//! Meetings read from Google Meet, on fakes: Google is `FakeGoogle`, the
//! register is the real service run in process, T3 Code is a stand-in. No
//! test here signs in to Google or calls it.

use decisions_core::meeting::{DraftingInput, MeetingSource};
use pretty_assertions::assert_eq;

use super::*;
use crate::decisions::runner::google::{MSG_NO_GOOGLE, READ_EVERY};
use crate::decisions::runner::meetings::MSG_PRESS_DRAFT_IT;
use crate::decisions::types::{GoogleMeetState, GoogleReadingSettings, MeetingQueueState};
use crate::google::fake::{FAKE_LINK, FakeGoogle};
use crate::google::{FetchOutcome, FetchedMeeting, GoogleState, MeetingCode};

const TRANSCRIPT: &str = "Ana: I can have the sync fix merged by Tuesday.\nSam: Thanks.";

/// The viewer's desktop with both switches on, dashpay/platform tracked,
/// and signed in to Google.
fn bench() -> (Bench, Arc<FakeGoogle>) {
    let bench = Bench::new();
    bench.set_runner(|runner| runner.draft_meetings = true);
    bench
        .world
        .app
        .set_snapshot(snapshot(Some(VIEWER), vec![pr(PLATFORM, 1, "ana")]));
    let google = Arc::new(FakeGoogle::signed_in());
    bench.runner.set_google(google.clone());
    (bench, google)
}

fn read_organized(bench: &Bench) {
    bench
        .world
        .area
        .set_google_reading(GoogleReadingSettings {
            organized: true,
            series: Vec::new(),
        })
        .unwrap();
}

fn fetched(record: &str) -> FetchedMeeting {
    FetchedMeeting {
        record: record.to_owned(),
        title: "Platform standup".to_owned(),
        held_at: "2026-12-18T09:00:00Z".parse().unwrap(),
        source: MeetingSource::Transcript,
        text: TRANSCRIPT.to_owned(),
    }
}

#[tokio::test]
async fn should_read_chosen_meetings_once_and_draft_them_like_pasted_ones() {
    let (bench, google) = bench();
    // Nothing is chosen: Google is not asked.
    bench.runner.pass().await;
    assert!(google.fetches().is_empty());

    read_organized(&bench);
    let since = bench
        .world
        .app
        .settings
        .lock()
        .unwrap()
        .runner
        .google_reading
        .since;
    assert_eq!(since, Some(bench.runner.clock.now()));
    google.push_fetch(Ok(FetchOutcome {
        meetings: vec![fetched("conferenceRecords/abc")],
        done: vec![
            "conferenceRecords/abc".to_owned(),
            "conferenceRecords/empty".to_owned(),
        ],
    }));
    bench.runner.pass().await;
    let asked = google.fetches();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].settings.organized);
    assert_eq!(Some(asked[0].since), since);
    assert_eq!(asked[0].seen, 0);
    assert_eq!(asked[0].max_meetings, 10);
    // The meeting waits for the person to press "Draft it": no thread
    // sees text they did not choose before they say so.
    let held = bench.world.area.meeting_queue().unwrap().entries;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].source, MeetingSource::Transcript);
    assert_eq!(held[0].state, MeetingQueueState::Waiting);
    assert!(held[0].needs_approval);
    assert_eq!(held[0].reason.as_deref(), Some(MSG_PRESS_DRAFT_IT));
    assert!(bench.t3.starts().is_empty());
    bench.runner.pass().await;
    assert!(bench.t3.starts().is_empty());
    // Once they do, it is drafted like a pasted one, with the transcript
    // as data.
    let approved = bench.world.area.draft_meeting(&held[0].id).unwrap();
    assert!(!approved.needs_approval);
    bench.runner.pass().await;
    let held = bench.world.area.meeting_queue().unwrap().entries;
    assert_eq!(held[0].state, MeetingQueueState::Drafting);
    let start = &bench.t3.starts()[0];
    let (_, data) = start.message.split_once("```json\n").unwrap();
    let (data, _) = data.rsplit_once("\n```").unwrap();
    let input: DraftingInput = serde_json::from_str(data).unwrap();
    assert_eq!(input.text, TRANSCRIPT);
    assert_eq!(input.source, MeetingSource::Transcript);
    // The state file keeps the records read, and no title or text.
    let state = bench.state_file();
    assert_eq!(state.google.seen.len(), 2);
    let file = std::fs::read_to_string(bench.dir.path().join("data").join(STATE_FILE)).unwrap();
    assert!(!file.contains("Platform standup") && !file.contains("sync fix"));

    // Not asked again within the pause; then with the records it has.
    bench.runner.pass().await;
    assert_eq!(google.fetches().len(), 1);
    bench.pass_time(READ_EVERY);
    bench.runner.pass().await;
    let asked = google.fetches();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].seen, 2);
    assert_eq!(asked[1].max_meetings, 9);
}

#[tokio::test]
async fn should_never_read_a_meeting_twice_even_after_a_stop_between_two_notes() {
    let (bench, google) = bench();
    read_organized(&bench);
    // A meeting from Google is on this computer, and the app stopped
    // before it noted the record as read.
    let meeting = bench
        .runner
        .new_meeting(
            "Platform standup",
            "2026-12-18T09:00:00Z".parse().unwrap(),
            MeetingSource::Transcript,
            TRANSCRIPT.to_owned(),
            Some("conferenceRecords/abc".to_owned()),
        )
        .unwrap();
    bench
        .runner
        .change_meetings(|queue| queue.meetings.push(meeting));
    // Google answers with it again: it is not kept twice, and is noted.
    google.push_fetch(Ok(FetchOutcome {
        meetings: vec![fetched("conferenceRecords/abc")],
        done: vec!["conferenceRecords/abc".to_owned()],
    }));
    bench.set_runner(|runner| runner.max_starts_per_day = 1);
    bench.runner.pass().await;
    assert_eq!(
        google.fetches()[0].seen,
        1,
        "the queued record counts as read"
    );
    assert_eq!(bench.world.area.meeting_queue().unwrap().entries.len(), 1);
    assert!(
        bench
            .state_file()
            .google
            .seen
            .contains_key("conferenceRecords/abc")
    );
}

#[tokio::test]
async fn should_show_when_meetings_were_last_read_not_last_asked() {
    let (bench, google) = bench();
    read_organized(&bench);
    google.push_fetch(Err(crate::error::AppError::Other(
        "Google could not be reached.".to_owned(),
    )));
    bench.runner.pass().await;
    assert_eq!(google.fetches().len(), 1);
    assert_eq!(bench.world.area.google().unwrap().last_read_at, None);
    bench.pass_time(READ_EVERY);
    bench.runner.pass().await;
    assert_eq!(
        bench.world.area.google().unwrap().last_read_at,
        Some(bench.runner.clock.now())
    );
}

#[tokio::test]
async fn should_read_nothing_while_drafting_is_off_or_signed_out() {
    let (bench, google) = bench();
    read_organized(&bench);
    bench.set_runner(|runner| runner.draft_meetings = false);
    bench.runner.pass().await;
    assert!(google.fetches().is_empty());
    bench.set_runner(|runner| {
        runner.draft_meetings = true;
        runner.enabled = false;
    });
    bench.runner.pass().await;
    assert!(google.fetches().is_empty());
    bench.set_runner(|runner| runner.enabled = true);
    google.set_state(GoogleState::SignedOut);
    bench.runner.pass().await;
    assert!(google.fetches().is_empty());
    // A failed read is tried again only after the pause, and keeps
    // nothing.
    google.set_state(GoogleState::SignedIn {
        email: None,
        notes: false,
    });
    google.push_fetch(Err(crate::error::AppError::Other(
        "Google could not be reached.".to_owned(),
    )));
    bench.runner.pass().await;
    assert_eq!(google.fetches().len(), 1);
    assert!(bench.world.area.meeting_queue().unwrap().entries.is_empty());
    bench.runner.pass().await;
    assert_eq!(google.fetches().len(), 1);
}

#[tokio::test]
async fn should_save_the_choice_with_codes_and_start_the_time_again_when_it_grows() {
    let (bench, _google) = bench();
    let set = |organized: bool, series: &[&str]| {
        bench.world.area.set_google_reading(GoogleReadingSettings {
            organized,
            series: series.iter().map(|code| (*code).to_owned()).collect(),
        })
    };
    let refused = set(false, &["abc-mnop-xyz", "not a code"]).unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput);
    assert_eq!(refused.problems[0].field, "series[1]");
    let many: Vec<String> = (0..21_u8)
        .map(|n| format!("abc-mno{}-xyz", char::from(b'a' + n)))
        .collect();
    let refused = bench
        .world
        .area
        .set_google_reading(GoogleReadingSettings {
            organized: false,
            series: many,
        })
        .unwrap_err();
    assert_eq!(refused.problems[0].field, "series");
    assert_eq!(
        bench
            .world
            .app
            .settings
            .lock()
            .unwrap()
            .runner
            .google_reading,
        crate::model::GoogleReadingConfig::default(),
        "nothing is saved from a refused choice"
    );

    let saved = set(
        false,
        &[
            "https://meet.google.com/abc-mnop-xyz?authuser=0",
            "ABC-MNOP-XYZ",
        ],
    )
    .unwrap();
    assert_eq!(saved.reading.series, vec!["abc-mnop-xyz".to_owned()]);
    let held = bench
        .world
        .app
        .settings
        .lock()
        .unwrap()
        .runner
        .google_reading
        .clone();
    let first = held.since.unwrap();
    // The same choice again keeps the time. More, within three hours,
    // keeps it too: a meeting of the first choice may still wait for its
    // files.
    bench.pass_time(TimeDelta::hours(1));
    set(false, &["abc-mnop-xyz"]).unwrap();
    assert_eq!(
        bench
            .world
            .app
            .settings
            .lock()
            .unwrap()
            .runner
            .google_reading
            .since,
        Some(first)
    );
    set(true, &["abc-mnop-xyz"]).unwrap();
    let since = || {
        bench
            .world
            .app
            .settings
            .lock()
            .unwrap()
            .runner
            .google_reading
            .since
    };
    assert_eq!(since(), Some(first));
    // Later, more starts the time again, three hours back.
    bench.pass_time(TimeDelta::hours(9));
    set(true, &["abc-mnop-xyz", "xyz-abcd-efg"]).unwrap();
    let later = since();
    assert_eq!(later, Some(first + TimeDelta::hours(7)));
    // Less keeps it; nothing clears it.
    set(true, &[]).unwrap();
    assert_eq!(
        bench
            .world
            .app
            .settings
            .lock()
            .unwrap()
            .runner
            .google_reading
            .since,
        later
    );
    set(false, &[]).unwrap();
    assert_eq!(
        bench
            .world
            .app
            .settings
            .lock()
            .unwrap()
            .runner
            .google_reading,
        crate::model::GoogleReadingConfig::default()
    );
    assert!(MeetingCode::parse("abc-mnop-xyz").is_ok());
}

#[tokio::test]
async fn should_show_the_google_state_in_words_and_sign_in_and_out_on_the_fake() {
    let (bench, google) = bench();
    let status = bench.world.area.google().unwrap();
    assert_eq!(status.state, GoogleMeetState::SignedIn);
    assert_eq!(status.email.as_deref(), Some("sam@example.com"));
    assert!(status.notes);
    assert_eq!(status.message, None);

    let signed_out = bench.world.area.google_sign_out().await.unwrap();
    assert_eq!(signed_out.state, GoogleMeetState::SignedOut);
    assert_eq!(google.sign_outs(), 1);

    google.push_sign_in(Ok(GoogleState::SignedIn {
        email: None,
        notes: false,
    }));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&opened);
    let signed_in = bench
        .world
        .area
        .google_sign_in(Box::new(move |link: &str| {
            seen.lock().unwrap().push(link.to_owned());
            Ok(())
        }))
        .await
        .unwrap();
    assert_eq!(signed_in.state, GoogleMeetState::SignedIn);
    assert!(!signed_in.notes);
    assert_eq!(*opened.lock().unwrap(), vec![FAKE_LINK.to_owned()]);

    google.set_state(GoogleState::Unavailable {
        message: "The keychain could not be read.".to_owned(),
    });
    let status = bench.world.area.google().unwrap();
    assert_eq!(status.state, GoogleMeetState::Unavailable);
    assert_eq!(
        status.message.as_deref(),
        Some("The keychain could not be read.")
    );
}

#[tokio::test]
async fn should_say_google_is_not_available_without_a_client() {
    let bench = Bench::new();
    let status = bench.world.area.google().unwrap();
    assert_eq!(status.state, GoogleMeetState::NotAvailable);
    assert_eq!(status.message.as_deref(), Some(MSG_NO_GOOGLE));
    let refused = bench
        .world
        .area
        .google_sign_in(Box::new(|_link: &str| Ok(())))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    // Without a Google client in the config it answers the same.
    bench
        .runner
        .set_google(Arc::new(FakeGoogle::new(GoogleState::NotAvailable)));
    assert_eq!(
        bench.world.area.google().unwrap().state,
        GoogleMeetState::NotAvailable
    );
    assert_eq!(
        bench
            .world
            .area
            .google_sign_in(Box::new(|_link: &str| Ok(())))
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotAllowed
    );
}

#[tokio::test]
async fn should_sign_in_as_the_google_client_the_config_names_as_it_is_now() {
    let (bench, google) = bench();
    // Nothing in the config: no client is handed over.
    bench.world.area.google().unwrap();
    assert_eq!(google.app(), None);
    bench.set_runner(|runner| {
        runner.google_client_id = Some(" 123.apps.googleusercontent.com ".to_owned());
        runner.google_client_secret = Some("GOCSPX-fake".to_owned());
    });
    bench.world.area.google().unwrap();
    assert_eq!(
        google.app(),
        Some(crate::google::OAuthApp {
            client_id: "123.apps.googleusercontent.com".to_owned(),
            client_secret: Some("GOCSPX-fake".to_owned()),
        })
    );
    // Taken out of the config again: none.
    bench.set_runner(|runner| runner.google_client_id = None);
    bench.world.area.google().unwrap();
    assert_eq!(google.app(), None);
}
