//! A scripted [`GoogleMeet`] for the tests of code that uses Google: its
//! state, sign-in results and fetch outcomes are set by the test, and it
//! records every fetch it was asked for. It never touches the network or a
//! keychain.

use std::collections::VecDeque;
use std::sync::Mutex;

use chrono::{DateTime, Utc};

use crate::error::AppResult;

use super::{
    Boxed, FetchOutcome, FetchRequest, GoogleMeet, GoogleState, OpenBrowser, ReadingSettings,
};

/// The consent link the fake "opens".
pub const FAKE_LINK: &str = "https://accounts.google.com/o/oauth2/v2/auth?fake=1";

/// What one fetch was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchSeen {
    pub settings: ReadingSettings,
    pub since: DateTime<Utc>,
    /// How many records were in `seen`.
    pub seen: usize,
    pub now: DateTime<Utc>,
    pub max_meetings: usize,
}

#[derive(Default)]
struct Script {
    state: Option<GoogleState>,
    sign_ins: VecDeque<AppResult<GoogleState>>,
    fetches: VecDeque<AppResult<FetchOutcome>>,
    seen: Vec<FetchSeen>,
    sign_outs: usize,
    app: Option<crate::google::OAuthApp>,
    /// Set by a test: a sign-in is kept whatever the state says.
    kept: bool,
    /// The keychain was "read" ([`GoogleMeet::read_kept`]). Until then a
    /// kept sign-in is not known of, as with the real client.
    kept_read: bool,
}

pub struct FakeGoogle {
    script: Mutex<Script>,
}

impl FakeGoogle {
    pub fn new(state: GoogleState) -> Self {
        Self {
            script: Mutex::new(Script {
                state: Some(state),
                ..Script::default()
            }),
        }
    }

    /// Signed in, with notes.
    pub fn signed_in() -> Self {
        Self::new(GoogleState::SignedIn {
            email: Some("sam@example.com".into()),
            notes: true,
        })
    }

    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_state(&self, state: GoogleState) {
        self.script().state = Some(state);
    }

    /// The result of the next sign-in. A successful one becomes the state.
    /// With nothing queued, a sign-in gives the current state.
    pub fn push_sign_in(&self, result: AppResult<GoogleState>) {
        self.script().sign_ins.push_back(result);
    }

    /// The result of the next fetch. With nothing queued, a fetch finds
    /// nothing.
    pub fn push_fetch(&self, result: AppResult<FetchOutcome>) {
        self.script().fetches.push_back(result);
    }

    /// Every fetch asked for, oldest first.
    pub fn fetches(&self) -> Vec<FetchSeen> {
        self.script().seen.clone()
    }

    /// How many times `sign_out` was called.
    pub fn sign_outs(&self) -> usize {
        self.script().sign_outs
    }

    /// The OAuth client last handed over.
    pub fn app(&self) -> Option<crate::google::OAuthApp> {
        self.script().app.clone()
    }

    /// A sign-in is kept in the keychain although the state does not say
    /// "signed in": as when there is no OAuth client to use it with. As
    /// with the real client, it is known of only once the keychain was
    /// read ([`GoogleMeet::read_kept`]).
    pub fn keep_sign_in(&self) {
        self.script().kept = true;
    }
}

impl GoogleMeet for FakeGoogle {
    fn state(&self) -> GoogleState {
        self.script()
            .state
            .clone()
            .unwrap_or(GoogleState::SignedOut)
    }

    fn sign_in<'a>(&'a self, open: OpenBrowser) -> Boxed<'a, AppResult<GoogleState>> {
        Box::pin(async move {
            open(FAKE_LINK)?;
            let mut script = self.script();
            let result = script
                .sign_ins
                .pop_front()
                .unwrap_or_else(|| Ok(script.state.clone().unwrap_or(GoogleState::SignedOut)));
            if let Ok(state) = &result {
                script.state = Some(state.clone());
            }
            result
        })
    }

    fn sign_out<'a>(&'a self) -> Boxed<'a, AppResult<GoogleState>> {
        Box::pin(async move {
            let mut script = self.script();
            script.sign_outs += 1;
            script.kept = false;
            // Without an OAuth client the real one stays "not available".
            let after = match script.state {
                Some(GoogleState::NotAvailable) => GoogleState::NotAvailable,
                _ => GoogleState::SignedOut,
            };
            script.state = Some(after.clone());
            Ok(after)
        })
    }

    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, AppResult<FetchOutcome>> {
        Box::pin(async move {
            let mut script = self.script();
            script.seen.push(FetchSeen {
                settings: request.settings.clone(),
                since: request.since,
                seen: request.seen.len(),
                now: request.now,
                max_meetings: request.max_meetings,
            });
            script
                .fetches
                .pop_front()
                .unwrap_or_else(|| Ok(FetchOutcome::default()))
        })
    }

    fn use_app(&self, app: Option<crate::google::OAuthApp>) {
        self.script().app = app;
    }

    fn keeps_sign_in(&self) -> bool {
        let script = self.script();
        (script.kept && script.kept_read)
            || matches!(script.state, Some(GoogleState::SignedIn { .. }))
    }

    fn read_kept<'a>(&'a self) -> Boxed<'a, ()> {
        Box::pin(async move {
            self.script().kept_read = true;
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use super::*;
    use crate::error::AppError;
    use crate::google::{FetchedMeeting, MeetingCode};
    use decisions_core::meeting::MeetingSource;
    use pretty_assertions::assert_eq;

    #[tokio::test]
    async fn the_fake_plays_its_script_and_records_each_fetch() {
        let google: Arc<dyn GoogleMeet> = Arc::new(FakeGoogle::new(GoogleState::SignedOut));
        assert_eq!(google.state(), GoogleState::SignedOut);

        let fake = FakeGoogle::new(GoogleState::SignedOut);
        fake.push_sign_in(Err(AppError::InvalidInput("No.".into())));
        fake.push_sign_in(Ok(GoogleState::SignedIn {
            email: None,
            notes: false,
        }));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let seen_links = Arc::clone(&opened);
        let open: OpenBrowser = Box::new(move |link| {
            seen_links.lock().unwrap().push(link.to_owned());
            Ok(())
        });
        assert!(fake.sign_in(open).await.is_err());
        assert_eq!(fake.state(), GoogleState::SignedOut);
        let state = fake.sign_in(Box::new(|_| Ok(()))).await.unwrap();
        assert_eq!(fake.state(), state);
        assert_eq!(*opened.lock().unwrap(), [FAKE_LINK]);

        let meeting = FetchedMeeting {
            record: "conferenceRecords/rec-1".into(),
            title: "Meeting abc-mnop-xyz".into(),
            held_at: "2026-12-17T09:00:00Z".parse().unwrap(),
            source: MeetingSource::Transcript,
            text: "Ana: Hi.".into(),
        };
        fake.push_fetch(Ok(FetchOutcome {
            meetings: vec![meeting.clone()],
            done: vec![meeting.record.clone()],
        }));
        let settings = ReadingSettings {
            organized: false,
            series: vec![MeetingCode::parse("abc-mnop-xyz").unwrap()],
        };
        let seen: HashSet<String> = ["conferenceRecords/old".to_owned()].into();
        let request = FetchRequest {
            settings: &settings,
            since: "2026-12-01T00:00:00Z".parse().unwrap(),
            seen: &seen,
            now: "2026-12-18T12:00:00Z".parse().unwrap(),
            max_meetings: 3,
        };
        assert_eq!(fake.fetch(request).await.unwrap().meetings, [meeting]);
        assert_eq!(fake.fetch(request).await.unwrap(), FetchOutcome::default());
        let asked = fake.fetches();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[0].settings, settings);
        assert_eq!(asked[0].seen, 1);
        assert_eq!(asked[0].max_meetings, 3);

        assert_eq!(fake.sign_out().await.unwrap(), GoogleState::SignedOut);
        assert_eq!(fake.sign_outs(), 1);
        assert_eq!(
            FakeGoogle::signed_in().state(),
            GoogleState::SignedIn {
                email: Some("sam@example.com".into()),
                notes: true
            }
        );
    }
}
