//! Meetings read from Google Meet, on fakes: Google is `FakeGoogle`, the
//! register is the real service run in process, T3 Code is a stand-in. No
//! test here signs in to Google or calls it.

use decisions_core::meeting::{DraftingInput, MeetingSource};
use pretty_assertions::assert_eq;

use super::*;
use crate::decisions::runner::google::{
    MSG_GOOGLE_NOT_ASKED, MSG_GOOGLE_NOT_HANDED_OUT, MSG_NO_GOOGLE, READ_EVERY, TEAM_CLIENT_EVERY,
    TEAM_CLIENT_KEPT_FOR,
};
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
    assert_eq!(bench.world.area.google().await.unwrap().last_read_at, None);
    bench.pass_time(READ_EVERY);
    bench.runner.pass().await;
    assert_eq!(
        bench.world.area.google().await.unwrap().last_read_at,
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
    let status = bench.world.area.google().await.unwrap();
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
    let status = bench.world.area.google().await.unwrap();
    assert_eq!(status.state, GoogleMeetState::Unavailable);
    assert_eq!(
        status.message.as_deref(),
        Some("The keychain could not be read.")
    );
}

#[tokio::test]
async fn should_say_google_is_not_available_without_a_client() {
    let bench = Bench::new();
    let status = bench.world.area.google().await.unwrap();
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
        bench.world.area.google().await.unwrap().state,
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

const TEAM_CLIENT_ID: &str = "123-team.apps.googleusercontent.com";
const TEAM_CLIENT_SECRET: &str = "GOCSPX-the-teams-not-real-secret";

/// The operator sets the team's Google client on the team's service.
fn give_the_service_a_client(bench: &Bench) {
    bench.world.service.register().set_google_client(
        decisions_core::api::GoogleClient::from_setting(TEAM_CLIENT_ID, Some(TEAM_CLIENT_SECRET)),
    );
}

fn client_id_in_use(google: &FakeGoogle) -> Option<String> {
    google.app().map(|app| app.client_id)
}

#[tokio::test]
async fn should_sign_in_as_the_google_client_the_teams_service_hands_out() {
    let (bench, google) = bench();
    // The service has none yet, and the config names none: none is used.
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);

    // The operator sets it on the service. It is asked again only after
    // the pause, and then the app signs in as that client, secret and all.
    give_the_service_a_client(&bench);
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None, "asked again within the pause");
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.world.area.google().await.unwrap();
    assert_eq!(
        google.app(),
        Some(crate::google::OAuthApp {
            client_id: TEAM_CLIENT_ID.to_owned(),
            client_secret: Some(TEAM_CLIENT_SECRET.to_owned()),
        })
    );

    // A client the config names is used in its place, and the service is
    // not asked while it does.
    bench.world.service.forget_seen();
    bench.set_runner(|runner| {
        runner.google_client_id = Some("456-mine.apps.googleusercontent.com".to_owned());
    });
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.world.area.google().await.unwrap();
    assert_eq!(
        client_id_in_use(&google).as_deref(),
        Some("456-mine.apps.googleusercontent.com")
    );
    assert!(
        !bench.world.service.calls().contains(&"readGoogleClient"),
        "{:?}",
        bench.world.service.calls()
    );
    bench.set_runner(|runner| runner.google_client_id = None);

    // The service away: what it handed out is kept (for a day at most).
    bench.world.service.set_reachable(false);
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));
    bench.world.service.set_reachable(true);

    // Taken away on the service: the app signs nobody in as it any more.
    bench.world.service.register().set_google_client(None);
    bench.pass_time(TEAM_CLIENT_EVERY);
    let status = bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);
    // (The fake says "signed in" whatever client it holds; the real client
    // answers "not available" without one, which its own tests hold.)
    assert_eq!(status.state, GoogleMeetState::SignedIn);
}

#[tokio::test]
async fn should_ask_the_service_for_the_google_client_at_once_on_a_sign_in_and_on_a_pass() {
    let (bench, google) = bench();
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);

    // Pressing "Sign in with Google" does not wait for the pause.
    give_the_service_a_client(&bench);
    google.push_sign_in(Ok(GoogleState::SignedIn {
        email: None,
        notes: false,
    }));
    bench
        .world
        .area
        .google_sign_in(Box::new(|_link: &str| Ok(())))
        .await
        .unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));

    // A pass that reads meetings asks too, once the pause is over.
    bench.world.service.register().set_google_client(None);
    read_organized(&bench);
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.runner.pass().await;
    assert_eq!(google.app(), None);
}

#[tokio::test]
async fn should_keep_the_teams_google_client_in_memory_only() {
    let (bench, google) = bench();
    give_the_service_a_client(&bench);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));
    read_organized(&bench);
    bench.runner.pass().await;

    // Not in the config: nobody's file names the team's client.
    let settings = bench.world.app.settings.lock().unwrap().runner.clone();
    assert_eq!(settings.google_client_id, None);
    assert_eq!(settings.google_client_secret, None);
    // Not in any file the runner writes.
    fn files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, found);
            } else {
                found.push(path);
            }
        }
    }
    let mut written = Vec::new();
    files(bench.dir.path(), &mut written);
    assert!(!written.is_empty(), "the runner wrote no file at all");
    for path in written {
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        assert!(
            !text.contains("GOCSPX") && !text.contains(TEAM_CLIENT_ID),
            "{} holds the team's Google client",
            path.display()
        );
    }
}

#[tokio::test]
async fn should_say_why_there_is_no_google_client_to_sign_in_with() {
    let not_available = |bench: &Bench| {
        bench
            .runner
            .set_google(Arc::new(FakeGoogle::new(GoogleState::NotAvailable)))
    };

    // The service answered, and has none.
    let bench = Bench::new();
    not_available(&bench);
    let status = bench.world.area.google().await.unwrap();
    assert_eq!(status.message.as_deref(), Some(MSG_NO_GOOGLE));

    // The service never answered: it says to connect, not that the team
    // has none.
    let bench = Bench::new();
    not_available(&bench);
    bench.world.service.set_reachable(false);
    let status = bench.world.area.google().await.unwrap();
    assert_eq!(status.state, GoogleMeetState::NotAvailable);
    assert_eq!(status.message.as_deref(), Some(MSG_GOOGLE_NOT_ASKED));
    let refused = bench
        .world
        .area
        .google_sign_in(Box::new(|_link: &str| Ok(())))
        .await
        .unwrap_err();
    assert_eq!(refused.message, MSG_GOOGLE_NOT_ASKED);
}

#[tokio::test]
async fn should_not_use_a_google_client_from_the_service_that_could_not_be_one() {
    // The service checks its own setting, and the app checks what it is
    // sent all the same: a service that is not this build can send
    // anything. A client that could not be Google's is not signed in as,
    // and it takes the place of the one handed out before.
    let (bench, google) = bench();
    give_the_service_a_client(&bench);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));

    bench.world.service.register().set_google_client(
        decisions_core::api::GoogleClient::from_setting("two words", Some(TEAM_CLIENT_SECRET)),
    );
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None, "an ill-formed client is in use");

    // Settings says it was not handed out, not that the team has none.
    let without = Arc::new(FakeGoogle::new(GoogleState::NotAvailable));
    bench.runner.set_google(without.clone());
    let status = bench.world.area.google().await.unwrap();
    assert_eq!(status.message.as_deref(), Some(MSG_GOOGLE_NOT_HANDED_OUT));
    assert_eq!(without.app(), None);

    // A good one again is used again.
    give_the_service_a_client(&bench);
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&without).as_deref(), Some(TEAM_CLIENT_ID));
}

#[tokio::test]
async fn should_drop_the_teams_google_client_when_this_computer_is_signed_out_of_the_service() {
    let (bench, google) = bench();
    give_the_service_a_client(&bench);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));

    // This computer's token is revoked, as when its owner is taken off the
    // list: the next time it asks, it keeps no client.
    let register = bench.world.service.register();
    for device in register.operator_devices().unwrap() {
        register
            .operator_revoke_device(&device.id, bench.runner.clock.now())
            .unwrap();
    }
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);

    // Connected again with a new token: the service is asked at once, with
    // no pause to wait out, so Settings shows the sign-in straight away.
    let token = bench
        .world
        .service
        .token(
            VIEWER,
            "this computer again",
            decisions_core::api::DeviceKind::Person,
        )
        .expose()
        .to_owned();
    bench.world.area.sign_in(token).await.unwrap();
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));
}

#[tokio::test]
async fn should_drop_the_teams_google_client_at_once_when_the_person_signs_out_of_the_service() {
    let (bench, google) = bench();
    give_the_service_a_client(&bench);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));

    // Signed out of the service in the app: the client goes with the very
    // next look, with no pause to wait out and without asking the service.
    bench.world.area.sign_out().await.unwrap();
    bench.world.service.forget_seen();
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);
    assert!(
        !bench.world.service.calls().contains(&"readGoogleClient"),
        "{:?}",
        bench.world.service.calls()
    );

    // Signed in again: it is handed out again at once.
    let token = bench
        .world
        .service
        .token(
            VIEWER,
            "this computer again",
            decisions_core::api::DeviceKind::Person,
        )
        .expose()
        .to_owned();
    bench.world.area.sign_in(token).await.unwrap();
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));
}

#[tokio::test]
async fn should_drop_the_teams_google_client_while_an_earlier_asking_is_still_out() {
    let (bench, google) = bench();
    give_the_service_a_client(&bench);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));

    // An asking is out and has the turn, as with a service that is slow
    // to answer, and the person signs out of the service meanwhile.
    let out = bench.runner.team_google_gate.lock().await;
    bench.world.area.sign_out().await.unwrap();

    // The next look cannot have its turn, and drops the client all the
    // same: what is known without asking does not wait for the answer.
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None, "the signed-out client is still in use");
    drop(out);
}

#[tokio::test]
async fn should_stop_using_the_teams_google_client_a_day_after_the_service_last_confirmed_it() {
    let (bench, google) = bench();
    give_the_service_a_client(&bench);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));

    // The service out of reach: what it handed out is used for a day.
    bench.world.service.set_reachable(false);
    bench.pass_time(TEAM_CLIENT_KEPT_FOR - TimeDelta::minutes(1));
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));
    // And no longer: a computer that cannot ask does not go on using it.
    bench.pass_time(TimeDelta::minutes(2));
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);

    // In reach again: it is handed out again.
    bench.world.service.set_reachable(true);
    bench.pass_time(TEAM_CLIENT_EVERY);
    bench.world.area.google().await.unwrap();
    assert_eq!(client_id_in_use(&google).as_deref(), Some(TEAM_CLIENT_ID));
}

#[tokio::test]
async fn should_let_the_person_sign_out_of_google_when_there_is_no_client_any_more() {
    let bench = Bench::new();
    let google = Arc::new(FakeGoogle::new(GoogleState::NotAvailable));
    google.keep_sign_in();
    bench.runner.set_google(google.clone());

    // Settings waits for the keychain to be read before it shows the
    // state, so the kept sign-in shows the first time it is opened, also
    // when the read at start has not finished.
    let status = bench.world.area.google().await.unwrap();
    assert_eq!(status.state, GoogleMeetState::NotAvailable);
    assert!(status.sign_in_kept, "the kept sign-in is not shown");

    // Signing out needs no client, so it does not wait for the service:
    // out of reach, and never asked.
    bench.world.service.set_reachable(false);
    bench.world.service.forget_seen();
    let after = bench.world.area.google_sign_out().await.unwrap();
    assert!(bench.world.service.calls().is_empty());
    assert_eq!(google.sign_outs(), 1);
    assert_eq!(after.state, GoogleMeetState::NotAvailable);
    assert!(!after.sign_in_kept);
}

#[tokio::test]
async fn should_sign_in_as_the_google_client_the_config_names_as_it_is_now() {
    let (bench, google) = bench();
    // Nothing in the config: no client is handed over.
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);
    bench.set_runner(|runner| {
        runner.google_client_id = Some(" 123.apps.googleusercontent.com ".to_owned());
        runner.google_client_secret = Some("GOCSPX-fake".to_owned());
    });
    bench.world.area.google().await.unwrap();
    assert_eq!(
        google.app(),
        Some(crate::google::OAuthApp {
            client_id: "123.apps.googleusercontent.com".to_owned(),
            client_secret: Some("GOCSPX-fake".to_owned()),
        })
    );
    // Taken out of the config again: none.
    bench.set_runner(|runner| runner.google_client_id = None);
    bench.world.area.google().await.unwrap();
    assert_eq!(google.app(), None);
}
