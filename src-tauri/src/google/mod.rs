//! Google Meet: signs a person in to Google and reads the transcript and
//! the Gemini notes of the meetings they organize. Desktop only: on a
//! phone none of this exists.
//!
//! - Sign-in ([`session`]): OAuth for installed apps with PKCE (S256), a
//!   one-shot listener on `127.0.0.1` (the one T3 Code's sign-in uses,
//!   `t3::remote::callback`, with Google's own words: [`CALLBACK`]),
//!   `access_type=offline`. The sign-in is kept only when Google granted
//!   `meetings.space.readonly` ([`oauth::MEET_SCOPE`]); Drive's
//!   `drive.meet.readonly` ([`oauth::DRIVE_SCOPE`]) is optional, and without
//!   it notes are not read, only transcripts. The refresh token, the granted
//!   scopes and the email are kept as one JSON value in the system keychain
//!   (service `org.dash.prstatus`, account [`oauth::ACCOUNT`]), read once
//!   per run; the access token is kept only in memory.
//! - Reading ([`fetch`]): the Meet REST API v2 for conference records,
//!   transcripts and their entries, participants, smart notes and spaces;
//!   the Drive API v3 only to export a Gemini notes document as plain text
//!   and read its name. Transcripts are never read from Drive.
//! - Network ([`net`]): every request goes to one of [`net::ALLOWED_HOSTS`]
//!   over https, through the same door as T3 Code on another computer
//!   ([`RemoteHttp`]): no redirect is followed, every request has a timeout
//!   and every answer a size cap. A token is never logged, nor a URL with a
//!   query, a code, a verifier, a state or an id token. Log lines carry
//!   counts only, never a title or meeting text.
//!
//! Never run the sign-in, call Google or touch the real keychain from
//! tests, examples or scripts: the tests here use `t3::remote::fake` and
//! `secrets::FakeKeychain`, and the tests of code that uses this module use
//! [`fake::FakeGoogle`].

pub mod code;
pub mod fetch;
pub mod meet;
pub mod net;
pub mod oauth;
pub mod session;
pub mod text;

#[cfg(test)]
pub mod fake;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, Utc};
use decisions_core::meeting::MeetingSource;
use serde::{Deserialize, Serialize};

use crate::error::AppResult;
use crate::secrets::SecretStore;
use crate::t3::remote::callback::Provider;

pub use code::MeetingCode;
pub use oauth::OAuthApp;
pub use session::SIGN_IN_LIMIT;

/// The one door to the network, shared with T3 Code on another computer.
pub use crate::t3::remote::http::{RemoteHttp, ReqwestHttp};

/// A future that can be sent between threads.
pub type Boxed<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// Opens a link in the person's browser.
pub type OpenBrowser = Box<dyn FnOnce(&str) -> AppResult<()> + Send>;

/// Which meetings may be read. Never more than this.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingSettings {
    /// Every meeting the person organizes.
    pub organized: bool,
    /// Chosen recurring meetings, by code. Listed only while `organized`
    /// is off: Google lists only meetings the person organized, so with it
    /// on these are already among them.
    pub series: Vec<MeetingCode>,
}

impl ReadingSettings {
    /// True when nothing may be read.
    pub fn is_empty(&self) -> bool {
        !self.organized && self.series.is_empty()
    }
}

/// One meeting read from Google.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedMeeting {
    /// `conferenceRecords/<id>`: an opaque id, safe to keep in a state file.
    pub record: String,
    /// The notes document's name without its "Notes by Gemini" suffix when
    /// Drive was granted and there is one, else `Meeting <code>`. One line,
    /// at most `MAX_MEETING_TITLE_CHARS` characters.
    pub title: String,
    /// When the conference started.
    pub held_at: DateTime<Utc>,
    /// What the text holds. Never `Pasted`.
    pub source: MeetingSource,
    /// At most `MAX_MEETING_TEXT_CHARS` characters, cut at a line boundary.
    pub text: String,
}

/// What one call of [`GoogleMeet::fetch`] may read.
#[derive(Debug, Clone, Copy)]
pub struct FetchRequest<'a> {
    pub settings: &'a ReadingSettings,
    /// No conference that ended before this is read.
    pub since: DateTime<Utc>,
    /// Records already done: skipped.
    pub seen: &'a HashSet<String>,
    pub now: DateTime<Utc>,
    /// At most this many meetings are fetched in one call.
    pub max_meetings: usize,
}

/// What one call of [`GoogleMeet::fetch`] found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FetchOutcome {
    /// Oldest end first.
    pub meetings: Vec<FetchedMeeting>,
    /// Records now done, to add to `seen`: the fetched ones, and ended ones
    /// that have nothing to read (no transcript or notes, or still none
    /// ready three hours after the end). A record whose files are not ready
    /// yet is not done: it is asked again next time.
    pub done: Vec<String>,
}

/// Where the Google sign-in stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum GoogleState {
    /// There is no OAuth client to sign in as: the sign-in is not offered.
    NotAvailable,
    SignedOut,
    SignedIn {
        email: Option<String>,
        /// `drive.meet.readonly` was granted, so notes are read.
        notes: bool,
    },
    /// One plain sentence: the keychain could not be read, and the like.
    Unavailable {
        message: String,
    },
}

/// Everything the app does with Google. Behind a trait so that the tests of
/// the code using it run on [`fake::FakeGoogle`].
pub trait GoogleMeet: Send + Sync + 'static {
    /// Cheap: from memory. The keychain is read once per run, lazily (see
    /// [`GoogleClient::preload`]).
    fn state(&self) -> GoogleState;
    /// Signs in, opening Google's consent page with `open`. Dropping the
    /// future stops the sign-in.
    fn sign_in<'a>(&'a self, open: OpenBrowser) -> Boxed<'a, AppResult<GoogleState>>;
    /// Deletes the sign-in from the keychain and then revokes it at Google
    /// (best effort). One the keychain will not delete is not revoked, and
    /// is still kept.
    fn sign_out<'a>(&'a self) -> Boxed<'a, AppResult<GoogleState>>;
    /// Reads the meetings `request` allows.
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, AppResult<FetchOutcome>>;
    /// The OAuth client to sign in as: the one the team's service handed
    /// out, or the one the config names. `None` when there is none, and
    /// then the sign-in is not offered. Cheap: the runner hands it over
    /// each time it uses the client, so a change takes effect.
    fn use_app(&self, app: Option<OAuthApp>);
    /// True when a sign-in is kept in the keychain, whether or not there
    /// is an OAuth client to use it with. With none, [`GoogleMeet::state`]
    /// says "not available", and the person can still sign out. From
    /// memory only: it never reads the keychain, so it says no until the
    /// keychain was read this run ([`GoogleMeet::read_kept`]).
    fn keeps_sign_in(&self) -> bool;
    /// Reads the keychain unless it was read this run, off the async
    /// threads, so that `state` and `keeps_sign_in` answer from what is
    /// kept. Run at start, and awaited by what shows the state.
    fn read_kept<'a>(&'a self) -> Boxed<'a, ()>;
}

/// What the loopback page says during the Google sign-in. Google sends the
/// browser back to the bare origin, `http://127.0.0.1:<port>`.
pub const CALLBACK: Provider = Provider {
    path: "",
    denied: "PR Status was not allowed to read your Google meetings.",
    stopped: "Google stopped the sign-in. Sign in again to retry.",
    other_server: "The answer did not come from Google, so PR Status stopped.",
    done: "PR Status has Google's answer. You can close this tab and go back to PR Status.",
};

type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// The real [`GoogleMeet`].
pub struct GoogleClient<H, K> {
    http: H,
    keychain: Arc<K>,
    app: Mutex<Option<OAuthApp>>,
    session: Mutex<session::Session>,
    /// Serialises keychain reads and writes and token refreshes, so a slow
    /// first read cannot land over a sign-in saved meanwhile and two reads
    /// never refresh at once.
    io: tokio::sync::Mutex<()>,
    clock: Clock,
    sign_in_limit: Duration,
}

impl<H: RemoteHttp, K: SecretStore> GoogleClient<H, K> {
    /// With no OAuth client yet: the runner hands over the one the team's
    /// service handed out, or the one the config names
    /// ([`GoogleMeet::use_app`]).
    pub fn new(http: H, keychain: Arc<K>) -> Self {
        Self::with_app(http, keychain, None)
    }

    /// With `app` as the OAuth client; `None` means the sign-in is not
    /// offered ([`GoogleState::NotAvailable`]).
    pub fn with_app(http: H, keychain: Arc<K>, app: Option<OAuthApp>) -> Self {
        Self {
            http,
            keychain,
            app: Mutex::new(app),
            session: Mutex::default(),
            io: tokio::sync::Mutex::new(()),
            clock: Arc::new(Utc::now),
            sign_in_limit: SIGN_IN_LIMIT,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_clock(
        mut self,
        clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
    ) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_sign_in_limit(mut self, limit: Duration) -> Self {
        self.sign_in_limit = limit;
        self
    }

    fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    /// The OAuth client signed in as now.
    pub(crate) fn app(&self) -> Option<OAuthApp> {
        self.app
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn lock(&self) -> MutexGuard<'_, session::Session> {
        self.session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<H: RemoteHttp, K: SecretStore> GoogleMeet for GoogleClient<H, K> {
    fn state(&self) -> GoogleState {
        self.current_state()
    }

    fn sign_in<'a>(&'a self, open: OpenBrowser) -> Boxed<'a, AppResult<GoogleState>> {
        Box::pin(self.sign_in_now(open))
    }

    fn sign_out<'a>(&'a self) -> Boxed<'a, AppResult<GoogleState>> {
        Box::pin(self.sign_out_now())
    }

    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, AppResult<FetchOutcome>> {
        Box::pin(self.fetch_meetings(request))
    }

    fn use_app(&self, app: Option<OAuthApp>) {
        *self
            .app
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = app;
    }

    fn keeps_sign_in(&self) -> bool {
        self.sign_in_kept()
    }

    fn read_kept<'a>(&'a self) -> Boxed<'a, ()> {
        Box::pin(self.preload())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn the_client_comes_from_the_config_and_a_blank_value_counts_as_none() {
        assert_eq!(OAuthApp::from_config(None, Some("secret")), None);
        assert_eq!(OAuthApp::from_config(Some("  "), Some("secret")), None);
        assert_eq!(
            OAuthApp::from_config(Some(" id.apps "), Some(" ")),
            Some(OAuthApp {
                client_id: "id.apps".into(),
                client_secret: None
            })
        );
        assert_eq!(
            OAuthApp::from_config(Some("id.apps"), Some("GOCSPX-x")),
            Some(OAuthApp {
                client_id: "id.apps".into(),
                client_secret: Some("GOCSPX-x".into())
            })
        );
    }

    #[test]
    fn the_state_is_sent_to_the_ui_tagged_and_in_camel_case() {
        let json = |s: &GoogleState| serde_json::to_value(s).unwrap();
        assert_eq!(
            json(&GoogleState::NotAvailable),
            serde_json::json!({"state": "notAvailable"})
        );
        assert_eq!(
            json(&GoogleState::SignedIn {
                email: Some("sam@example.com".into()),
                notes: true
            }),
            serde_json::json!({"state": "signedIn", "email": "sam@example.com", "notes": true})
        );
        assert_eq!(
            json(&GoogleState::Unavailable {
                message: "No.".into()
            }),
            serde_json::json!({"state": "unavailable", "message": "No."})
        );
    }

    #[test]
    fn reading_settings_are_camel_case_and_codes_are_checked() {
        let settings: ReadingSettings =
            serde_json::from_str(r#"{"organized":false,"series":["abc-mnop-xyz"]}"#).unwrap();
        assert_eq!(settings.series[0].as_str(), "abc-mnop-xyz");
        assert!(!settings.is_empty());
        assert!(ReadingSettings::default().is_empty());
        assert!(
            serde_json::from_str::<ReadingSettings>(r#"{"organized":false,"series":["nope"]}"#)
                .is_err()
        );
    }

    #[test]
    fn the_google_page_answers_at_the_bare_origin() {
        use crate::t3::remote::callback::{Verdict, judge_for};
        let head =
            "GET /?state=S&code=C&scope=x&iss=https%3A%2F%2Faccounts.google.com HTTP/1.1\r\n\r\n";
        assert_eq!(
            judge_for(&CALLBACK, head, "S", oauth::ISSUER),
            Verdict::Code("C".into())
        );
        let denied = "GET /?state=S&error=access_denied HTTP/1.1\r\n\r\n";
        assert_eq!(
            judge_for(&CALLBACK, denied, "S", oauth::ISSUER),
            Verdict::Refused(CALLBACK.denied.into())
        );
    }
}
