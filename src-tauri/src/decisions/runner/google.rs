//! Meetings read from Google Meet: the runner's side of the Google client
//! in `crate::google`.
//!
//! The person signs in to Google in the Decisions settings and chooses
//! which meetings are read: every meeting they organize, or chosen
//! recurring meetings by code. Google lists only meetings the signed-in
//! person organized, so nothing else can be read. On a pass, while both
//! "This computer carries out decisions" and "Draft from meetings on this
//! computer" are on, the runner asks Google at most every [`READ_EVERY`]
//! for the meetings that ended since the choice was made and that it has
//! not read yet. Each one it gets waits in the meeting queue like a pasted
//! one, and is drafted the same way (`meetings.rs`).
//!
//! The state file keeps which conference records were read (opaque ids
//! and times, never a title) for `state::KEEP_SEEN_FOR`, so a meeting is
//! read once. The meeting text goes only into the queue file.

use std::collections::HashSet;
use std::sync::{Arc, MutexGuard};

use chrono::TimeDelta;
use decisions_core::api::{ApiError, ErrorCode};
use decisions_core::validate::Problem;

use super::Runner;
use super::meeting_queue::MAX_QUEUED;
use super::projects::ProjectSource;
use crate::decisions::service::{app_error, refusal, sentence};
use crate::decisions::source::{AppSide, HubBuilder};
use crate::decisions::types::{GoogleMeetState, GoogleMeetStatus, GoogleReadingSettings};
use crate::google::{
    FetchRequest, GoogleMeet, GoogleState, MeetingCode, OAuthApp, OpenBrowser, ReadingSettings,
};
use crate::model::{GoogleReadingConfig, RunnerConfig};
use crate::t3::actions::T3Actions;

/// Google is asked for new meetings at most this often.
pub const READ_EVERY: TimeDelta = TimeDelta::minutes(10);
/// The most recurring meetings that can be chosen.
pub const MAX_SERIES: usize = 20;
/// How far back a choice that grows reaches: Google may take this long to
/// make a meeting's files, so a meeting of the earlier choice that ended
/// within it may still wait to be read, and is not lost.
pub const GROWN_CHOICE_REACHES_BACK: TimeDelta = TimeDelta::hours(3);

/// The team's service is asked for the Google client at most this often,
/// except when the person presses "Sign in with Google".
pub const TEAM_CLIENT_EVERY: TimeDelta = TimeDelta::minutes(10);
/// How long a client the service handed out is used while the service
/// cannot be asked again. After that it is dropped until the service
/// answers: a computer that has lost its way to the service does not go on
/// using the team's client on trust.
pub const TEAM_CLIENT_KEPT_FOR: TimeDelta = TimeDelta::hours(24);

pub(crate) const MSG_NO_GOOGLE: &str = "Google Meet is not set up for the team yet: the team's decisions service hands out the Google client, and it has none. Whoever runs the service sets it there once. Until then, paste a meeting's text instead.";
pub(crate) const MSG_GOOGLE_NOT_ASKED: &str = "PR Status could not ask the team's decisions service for the Google client. Connect to the team's service in the Decisions settings, then open this again. Until then, paste a meeting's text instead.";
pub(crate) const MSG_GOOGLE_NOT_HANDED_OUT: &str = "The team's decisions service did not hand out the Google client. The service may be older than this app. Until then, paste a meeting's text instead.";

/// Why the team's service handed out no Google client.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum NoTeamClient {
    /// It was never asked, or never gave an answer.
    #[default]
    NotAsked,
    /// It said it has none.
    HasNone,
    /// It refused, or does not know the call (an older service).
    NotHandedOut,
}

impl NoTeamClient {
    fn sentence(self) -> &'static str {
        match self {
            Self::NotAsked => MSG_GOOGLE_NOT_ASKED,
            Self::HasNone => MSG_NO_GOOGLE,
            Self::NotHandedOut => MSG_GOOGLE_NOT_HANDED_OUT,
        }
    }
}

/// What the team's service last said of the team's Google client. In
/// memory only: it is never written to the config, the state file or the
/// log, and the next run asks again.
#[derive(Default)]
pub(super) struct TeamGoogle {
    /// The client it handed out. `None` when it has none, when it was not
    /// asked yet, or when it refused this computer.
    app: Option<OAuthApp>,
    /// Why there is none, for the sentence Settings shows.
    why_none: NoTeamClient,
    /// When it last answered with `app`.
    confirmed_at: Option<chrono::DateTime<chrono::Utc>>,
    /// When it was last asked and reached, or was out of reach. `None`
    /// when this computer was not connected to it at all, so that it is
    /// asked again as soon as it is.
    asked_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Whose connection all of the above belongs to: the service's address
    /// and the viewer's login. Another person or another service is
    /// another connection, and is handed nothing of this one's.
    connection: Option<(String, String)>,
    /// Goes up each time everything is forgotten. An asking notes it
    /// before it asks, so that an answer to an asking from before is told
    /// apart and not taken.
    turn: u64,
}

impl TeamGoogle {
    /// Forgets everything: there is no client, and the service is asked
    /// again as soon as it can be. An asking that is still out was for
    /// what is forgotten here, so its answer will not be taken.
    fn forget(&mut self) {
        *self = Self {
            turn: self.turn.wrapping_add(1),
            ..Self::default()
        };
    }

    /// Takes the service's answer to an asking made at `at`, in `turn`.
    ///
    /// An answer to an asking from before something was forgotten (the
    /// person signed out of the service meanwhile, or another viewer or
    /// address took over) is not this connection's, and changes nothing.
    fn take(
        &mut self,
        turn: u64,
        answer: Result<Option<decisions_core::api::GoogleClient>, decisions_client::HubError>,
        at: chrono::DateTime<chrono::Utc>,
    ) {
        if self.turn != turn {
            log::info!(
                "decisions runner: the connection to the team's service changed while it was asked for the Google client, so the answer is not used"
            );
            return;
        }
        match answer {
            Ok(client) => {
                // What a service hands out is checked like anything else
                // that comes in: a client that could not be Google's (a
                // space in it, say) is not used, whoever sent it.
                let ill_formed = client
                    .as_ref()
                    .is_some_and(|client| !client.is_well_formed());
                let app = client
                    .filter(|client| client.is_well_formed())
                    .and_then(|client| {
                        OAuthApp::from_config(
                            Some(&client.client_id),
                            client.client_secret.as_deref(),
                        )
                    });
                if ill_formed {
                    log::warn!(
                        "decisions runner: the team's service handed out a Google client that could not be one, so it is not used"
                    );
                } else if self.app.is_some() != app.is_some() {
                    log::info!(
                        "decisions runner: the team's service {} Google client",
                        if app.is_some() {
                            "handed out a"
                        } else {
                            "has no"
                        }
                    );
                }
                self.why_none = if ill_formed {
                    NoTeamClient::NotHandedOut
                } else {
                    NoTeamClient::HasNone
                };
                self.confirmed_at = app.is_some().then_some(at);
                self.app = app;
            }
            // `can_wait` is the one place that says which failures pass by
            // themselves: the service out of reach or busy. Nothing was
            // decided, so what it handed out before is kept.
            Err(error) if decisions_client::can_wait(&error) => {
                log::info!(
                    "decisions runner: the team's service could not be asked for the Google client just now"
                );
            }
            Err(decisions_client::HubError::Unavailable(_)) => {
                // This computer is not signed in to the service, or has
                // no address for it: whoever was taken off the list keeps
                // no client either. Asked again as soon as it is asked
                // for, so that connecting shows at once.
                log::info!(
                    "decisions runner: not connected to the team's service, so there is no Google client"
                );
                self.why_none = NoTeamClient::NotAsked;
                self.app = None;
                self.asked_at = None;
            }
            Err(_) => {
                // Not the error's text. The service said no to this
                // computer, is older than this app and does not know the
                // call, or answered with something that is not the
                // contract's at all: it signs nobody in as the team's
                // client.
                log::info!(
                    "decisions runner: the team's service did not hand out the Google client"
                );
                self.why_none = NoTeamClient::NotHandedOut;
                self.app = None;
            }
        }
    }
}

/// The chosen meetings as the Google client reads them. A code the config
/// holds that is not one any more is left out.
fn reading_of(config: &GoogleReadingConfig) -> ReadingSettings {
    ReadingSettings {
        organized: config.organized,
        series: config
            .series
            .iter()
            .filter_map(|code| MeetingCode::parse(code).ok())
            .collect(),
    }
}

impl<A: AppSide, B: HubBuilder, T: T3Actions, P: ProjectSource> Runner<A, B, T, P> {
    fn google_slot(&self) -> MutexGuard<'_, Option<Arc<dyn GoogleMeet>>> {
        self.google
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Gives the runner the Google client. Once, at start-up. Without one,
    /// or while neither the team's service nor the config names an OAuth
    /// client, Google Meet is not set up.
    pub fn set_google(&self, google: Arc<dyn GoogleMeet>) {
        *self.google_slot() = Some(google);
    }

    fn team_google(&self) -> MutexGuard<'_, TeamGoogle> {
        self.team_google
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The OAuth client the config names, when it names one: a way to try
    /// a client on one computer. Normally it names none, and the team's
    /// service hands the client out.
    fn configured_app(&self) -> Option<OAuthApp> {
        let settings = self.settings();
        OAuthApp::from_config(
            settings.google_client_id.as_deref(),
            settings.google_client_secret.as_deref(),
        )
    }

    /// Asks the team's service for the team's Google client and keeps the
    /// answer in memory. At most every [`TEAM_CLIENT_EVERY`] unless `now`
    /// is set, and not at all while the config names a client itself.
    ///
    /// A service that could not answer just now changes nothing: what it
    /// handed out before is kept, for [`TEAM_CLIENT_KEPT_FOR`] at most.
    /// One that refuses this computer, that this computer is not signed
    /// in to, or that says it has no client, leaves none. So does a change
    /// of who is connected to which service: what was handed to one
    /// connection is never used by another.
    ///
    /// One at a time: a second caller waits for the first, so an answer
    /// that comes late never replaces a newer one. What is known without
    /// asking (who is connected to which service) is looked at before
    /// that wait, and an answer to an asking from before the connection
    /// changed is not taken ([`TeamGoogle::take`]).
    pub(super) async fn ask_team_google(&self, now: bool) {
        if self.configured_app().is_some() {
            return;
        }
        // Before waiting for a turn: what is known without asking does not
        // wait for an asking that is still out, so the client of a
        // connection that is gone is dropped at once.
        if self.team_connection().await.is_none() {
            return;
        }
        let _one_at_a_time = self.team_google_gate.lock().await;
        // And again with the turn taken: the wait may have been long.
        let Some(hub) = self.team_connection().await else {
            return;
        };
        let at = self.clock.now();
        let turn = {
            let mut held = self.team_google();
            if !now
                && held
                    .asked_at
                    .is_some_and(|asked| at - asked < TEAM_CLIENT_EVERY)
            {
                return;
            }
            held.asked_at = Some(at);
            held.turn
        };
        let answer = hub.google_client().await;
        self.team_google().take(turn, answer, at);
    }

    /// What Settings waits for before it shows Google Meet: the team's
    /// service asked for the team's client, when it was not asked lately,
    /// and the kept sign-in read from the keychain, when it was not read
    /// this run. Side by side, so that a keychain that is slow to answer
    /// does not hold the asking up.
    pub(super) async fn refresh_google(&self) {
        let google = self.google_slot().clone();
        let read_kept = async {
            if let Some(google) = &google {
                google.read_kept().await;
            }
        };
        tokio::join!(self.ask_team_google(false), read_kept);
    }

    /// Looks at the connection to the team's service as it is now, which
    /// needs no asking, and drops what was handed to another one: another
    /// viewer, another address, or this computer signed out of the service
    /// (no address, no token, or a token the service turned down). The hub
    /// to ask, or `None` when there is nobody to hold the team's client
    /// for.
    async fn team_connection(&self) -> Option<decisions_client::Hub> {
        // No hub before GitHub has said who the viewer is.
        let Ok(hub) = self.area.hub().await else {
            self.team_google().forget();
            return None;
        };
        let connection = (
            hub.address()
                .map(|address| address.as_str().to_owned())
                .unwrap_or_default(),
            hub.login().as_str().to_ascii_lowercase(),
        );
        let signed_out = matches!(
            hub.connection_state(),
            decisions_client::ConnectionState::SignedOut
                | decisions_client::ConnectionState::NotSetUp
        );
        let mut held = self.team_google();
        if signed_out || held.connection.as_ref() != Some(&connection) {
            if held.app.is_some() {
                log::info!(
                    "decisions runner: the connection to the team's service changed, so its Google client is dropped"
                );
            }
            held.forget();
            held.connection = Some(connection);
        }
        (!signed_out).then_some(hub)
    }

    /// The client the team's service handed out, while it is still to be
    /// used: one the service has not confirmed for
    /// [`TEAM_CLIENT_KEPT_FOR`] is dropped.
    fn team_app(&self) -> Option<OAuthApp> {
        let now = self.clock.now();
        let mut held = self.team_google();
        if held.app.is_some()
            && held
                .confirmed_at
                .is_none_or(|at| now - at > TEAM_CLIENT_KEPT_FOR)
        {
            log::info!(
                "decisions runner: the team's service has not confirmed the Google client for a day, so it is not used"
            );
            held.app = None;
            held.why_none = NoTeamClient::NotAsked;
        }
        held.app.clone()
    }

    /// One plain sentence on why Google Meet is not offered.
    fn no_google_message(&self) -> &'static str {
        self.team_google().why_none.sentence()
    }

    /// The Google client, signing in as the OAuth client in use now: the
    /// one the config names when it names one ([`OAuthApp::from_config`]),
    /// else the one the team's service handed out. It is handed over each
    /// time, so a change in either takes effect.
    fn google_client(&self) -> Option<Arc<dyn GoogleMeet>> {
        let google = self.google_slot().clone()?;
        let app = self.configured_app().or_else(|| self.team_app());
        google.use_app(app);
        Some(google)
    }

    /// What Settings shows of Google Meet.
    pub(super) fn google_status(&self) -> GoogleMeetStatus {
        let settings = self.settings();
        let reading = GoogleReadingSettings {
            organized: settings.google_reading.organized,
            series: settings.google_reading.series.clone(),
        };
        let last_read_at = self.state().google.last_read_at;
        let google = self.google_client();
        let state = google
            .as_ref()
            .map_or(GoogleState::NotAvailable, |google| google.state());
        // Also without a client to use it with: the person can then still
        // sign out, which needs none.
        let sign_in_kept = google.is_some_and(|google| google.keeps_sign_in());
        let (state, email, notes, message) = match state {
            GoogleState::NotAvailable => (
                GoogleMeetState::NotAvailable,
                None,
                false,
                Some(self.no_google_message().to_owned()),
            ),
            GoogleState::SignedOut => (GoogleMeetState::SignedOut, None, false, None),
            GoogleState::SignedIn { email, notes } => {
                (GoogleMeetState::SignedIn, email, notes, None)
            }
            GoogleState::Unavailable { message } => {
                (GoogleMeetState::Unavailable, None, false, Some(message))
            }
        };
        GoogleMeetStatus {
            state,
            email,
            notes,
            reading,
            last_read_at,
            message,
            sign_in_kept,
        }
    }

    /// Signs in to Google, opening its consent page in the browser.
    pub(super) async fn google_sign_in(
        &self,
        open: OpenBrowser,
    ) -> Result<GoogleMeetStatus, ApiError> {
        // Asked for now: a client the service was just given is found.
        self.ask_team_google(true).await;
        let Some(google) = self.google_client() else {
            return Err(refusal(ErrorCode::NotAllowed, self.no_google_message()));
        };
        if matches!(google.state(), GoogleState::NotAvailable) {
            return Err(refusal(ErrorCode::NotAllowed, self.no_google_message()));
        }
        google
            .sign_in(open)
            .await
            .map_err(|error| refusal(ErrorCode::Unavailable, sentence(&error.to_string())))?;
        log::info!("decisions runner: signed in to Google");
        self.wake.notify_one();
        Ok(self.google_status())
    }

    /// Signs out of Google: the sign-in is revoked and deleted. The team's
    /// service is not asked first: signing out needs no OAuth client, and
    /// must not wait for a service that does not answer.
    pub(super) async fn google_sign_out(&self) -> Result<GoogleMeetStatus, ApiError> {
        let Some(google) = self.google_client() else {
            return Err(refusal(ErrorCode::NotAllowed, self.no_google_message()));
        };
        google
            .sign_out()
            .await
            .map_err(|error| refusal(ErrorCode::Unavailable, sentence(&error.to_string())))?;
        log::info!("decisions runner: signed out of Google");
        Ok(self.google_status())
    }

    /// Saves which meetings are read. A meeting code is kept as its code,
    /// also when a Meet link was given. Nothing that ended before a new
    /// choice was made is read: choosing more starts the time again.
    pub(super) fn set_reading(
        &self,
        settings: &GoogleReadingSettings,
    ) -> Result<GoogleMeetStatus, ApiError> {
        let mut problems = Vec::new();
        let mut codes: Vec<String> = Vec::new();
        for (index, given) in settings.series.iter().enumerate() {
            match MeetingCode::parse(given) {
                Ok(code) => {
                    if !codes.iter().any(|held| held == code.as_str()) {
                        codes.push(code.as_str().to_owned());
                    }
                }
                Err(_) => problems.push(Problem::new(
                    format!("series[{index}]"),
                    "That is not a meeting code such as abc-mnop-xyz, or a Meet link.",
                )),
            }
        }
        if codes.len() > MAX_SERIES {
            problems.push(Problem::new(
                "series",
                format!("Choose at most {MAX_SERIES} recurring meetings."),
            ));
        }
        if !problems.is_empty() {
            return Err(ApiError::invalid(problems));
        }
        let now = self.clock.now();
        let organized = settings.organized;
        self.area
            .app
            .change_settings(&mut |held| {
                let old = &held.runner.google_reading;
                let more = (organized && !old.organized)
                    || codes.iter().any(|code| !old.series.contains(code));
                // A first choice reads nothing that ended before it. A
                // choice that grows starts the time again, but no later
                // than meetings of the earlier choice that may still wait
                // for their files.
                let since = match old.since {
                    _ if !organized && codes.is_empty() => None,
                    None => Some(now),
                    Some(old) if more => Some(old.max(now - GROWN_CHOICE_REACHES_BACK)),
                    Some(old) => Some(old),
                };
                held.runner.google_reading = GoogleReadingConfig {
                    organized,
                    series: codes.clone(),
                    since,
                };
            })
            .map_err(app_error)?;
        log::info!(
            "decisions runner: meetings read from Google: {} and {} recurring meeting(s)",
            if organized {
                "every meeting the person organizes"
            } else {
                "none by organizer"
            },
            codes.len()
        );
        self.wake.notify_one();
        Ok(self.google_status())
    }

    /// Asks Google for the meetings that ended and were not read yet, and
    /// queues them to be drafted. Both switches are on (the pass checked
    /// them). At most every [`READ_EVERY`], and only while signed in and
    /// something is chosen.
    pub(super) async fn read_google(&self, settings: &RunnerConfig) {
        self.ask_team_google(false).await;
        let Some(google) = self.google_client() else {
            return;
        };
        if !matches!(google.state(), GoogleState::SignedIn { .. }) {
            return;
        }
        let reading = reading_of(&settings.google_reading);
        if reading.is_empty() {
            return;
        }
        let now = self.clock.now();
        if self
            .state()
            .google
            .last_asked_at
            .is_some_and(|at| now - at < READ_EVERY)
        {
            return;
        }
        let room = MAX_QUEUED.saturating_sub(self.meetings_held());
        if room == 0 {
            return;
        }
        // Noted before Google is asked: whatever comes of it, it is not
        // asked again within the pause. A meeting kept from Google counts
        // as read, also when the app stopped before it was noted as read.
        let queued = self.queued_records();
        let seen: HashSet<String> = self.change(|state| {
            state.google.last_asked_at = Some(now);
            for record in &queued {
                state.google.seen.entry(record.clone()).or_insert(now);
            }
            state.google.seen.keys().cloned().collect()
        });
        let since = settings.google_reading.since.unwrap_or(now);
        let request = FetchRequest {
            settings: &reading,
            since,
            seen: &seen,
            now,
            max_meetings: room,
        };
        let outcome = match google.fetch(request).await {
            Ok(outcome) => outcome,
            Err(_) => {
                // Not the error's text: it may name a meeting.
                log::info!("decisions runner: meetings could not be read from Google just now");
                return;
            }
        };
        let mut queued = 0_usize;
        for found in outcome.meetings {
            if self.queued_records().contains(&found.record) {
                continue;
            }
            match self.new_meeting(
                &found.title,
                found.held_at,
                found.source,
                found.text,
                Some(found.record),
            ) {
                Ok(mut meeting) => {
                    // Its text is whatever was said in the meeting, by
                    // whoever was there: it waits for the person to press
                    // "Draft it" before any thread sees it.
                    meeting.needs_approval = true;
                    self.change_meetings(|queue| queue.meetings.push(meeting));
                    queued += 1;
                }
                Err(_) => {
                    log::warn!("decisions runner: a meeting read from Google could not be kept");
                }
            }
        }
        let done = outcome.done.len();
        self.change(|state| {
            state.google.last_read_at = Some(now);
            for record in outcome.done {
                state.google.seen.insert(record, now);
            }
        });
        log::info!(
            "decisions runner: read {queued} meeting(s) from Google ({done} record(s) done)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_not_take_an_answer_to_an_asking_from_before_the_connection_changed() {
        let at = chrono::DateTime::UNIX_EPOCH;
        let client = || {
            decisions_core::api::GoogleClient::from_setting(
                "123-team.apps.googleusercontent.com",
                None,
            )
        };
        // An asking goes out in a turn, and its answer is taken.
        let mut held = TeamGoogle::default();
        let asked_in = held.turn;
        held.take(asked_in, Ok(client()), at);
        assert!(held.app.is_some());
        assert_eq!(held.confirmed_at, Some(at));

        // The person signs out of the service while a second asking is
        // out: everything is forgotten, and that asking's answer, which is
        // the old connection's, changes nothing. Not a client, and not a
        // refusal either.
        let asked_in = held.turn;
        held.forget();
        assert!(held.app.is_none());
        held.take(asked_in, Ok(client()), at);
        assert!(held.app.is_none(), "a late answer brought the client back");
        assert_eq!(held.confirmed_at, None);
        held.take(
            asked_in,
            Err(decisions_client::HubError::Failed("no".into())),
            at,
        );
        assert_eq!(held.why_none, NoTeamClient::NotAsked);

        // An asking made after that is taken again.
        let asked_in = held.turn;
        held.take(asked_in, Ok(client()), at);
        assert!(held.app.is_some());
    }

    #[test]
    fn should_give_each_reason_for_no_google_client_its_own_sentence() {
        assert_eq!(NoTeamClient::default(), NoTeamClient::NotAsked);
        assert_eq!(NoTeamClient::NotAsked.sentence(), MSG_GOOGLE_NOT_ASKED);
        assert_eq!(NoTeamClient::HasNone.sentence(), MSG_NO_GOOGLE);
        assert_eq!(
            NoTeamClient::NotHandedOut.sentence(),
            MSG_GOOGLE_NOT_HANDED_OUT
        );
        // Whatever the reason, pasting a meeting still works, and each says so.
        for sentence in [
            MSG_GOOGLE_NOT_ASKED,
            MSG_NO_GOOGLE,
            MSG_GOOGLE_NOT_HANDED_OUT,
        ] {
            assert!(
                sentence.ends_with("paste a meeting's text instead."),
                "{sentence}"
            );
        }
    }
}
