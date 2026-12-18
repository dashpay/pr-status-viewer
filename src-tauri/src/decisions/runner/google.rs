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

pub(crate) const MSG_NO_GOOGLE: &str = "Google Meet is not set up on this computer: set googleClientId under decisions.runner in PR Status's config.json. Until then, paste a meeting's text instead.";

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
    /// or without a Google client in the config, Google Meet is not set up.
    pub fn set_google(&self, google: Arc<dyn GoogleMeet>) {
        *self.google_slot() = Some(google);
    }

    /// The Google client, signing in as the OAuth client the config names
    /// now ([`OAuthApp::from_config`]), so a changed config takes effect.
    fn google_client(&self) -> Option<Arc<dyn GoogleMeet>> {
        let google = self.google_slot().clone()?;
        let settings = self.settings();
        google.use_app(OAuthApp::from_config(
            settings.google_client_id.as_deref(),
            settings.google_client_secret.as_deref(),
        ));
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
        let state = self
            .google_client()
            .map_or(GoogleState::NotAvailable, |google| google.state());
        let (state, email, notes, message) = match state {
            GoogleState::NotAvailable => (
                GoogleMeetState::NotAvailable,
                None,
                false,
                Some(MSG_NO_GOOGLE.to_owned()),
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
        }
    }

    /// Signs in to Google, opening its consent page in the browser.
    pub(super) async fn google_sign_in(
        &self,
        open: OpenBrowser,
    ) -> Result<GoogleMeetStatus, ApiError> {
        let Some(google) = self.google_client() else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_NO_GOOGLE));
        };
        if matches!(google.state(), GoogleState::NotAvailable) {
            return Err(refusal(ErrorCode::NotAllowed, MSG_NO_GOOGLE));
        }
        google
            .sign_in(open)
            .await
            .map_err(|error| refusal(ErrorCode::Unavailable, sentence(&error.to_string())))?;
        log::info!("decisions runner: signed in to Google");
        self.wake.notify_one();
        Ok(self.google_status())
    }

    /// Signs out of Google: the sign-in is revoked and deleted.
    pub(super) async fn google_sign_out(&self) -> Result<GoogleMeetStatus, ApiError> {
        let Some(google) = self.google_client() else {
            return Err(refusal(ErrorCode::NotAllowed, MSG_NO_GOOGLE));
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
