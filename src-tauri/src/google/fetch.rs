//! Reading meetings: which conferences, what of each is ready, and its text.
//!
//! 1. List the conferences the settings allow ([`filters_for`]): every one
//!    the person organized when `organized` is on, else one list per chosen
//!    code. At most [`MAX_LIST_PAGES`] pages a list. Each record once.
//! 2. Keep those that ended at or after `since` and are not in `seen`,
//!    oldest end first, at most [`MAX_RECORDS_PER_CALL`].
//! 3. For each, until `max_meetings` were fetched: its transcripts, and its
//!    smart notes when Drive was granted. While a file is still being made
//!    and the conference ended less than [`FILES_GRACE_HOURS`] ago, it is
//!    asked again next time. Otherwise what is ready is read: the notes
//!    document as plain text and its name, the transcript entries (at most
//!    [`MAX_ENTRY_PAGES`] pages a transcript) with each speaker's name read
//!    once. A conference with nothing to read is done.
//!
//! What stops a call: no answer, a refused access token (dropped, so the
//! next call renews it), Google too busy or failing. The call then returns
//! what it already read, or the error when it read nothing. A conference
//! whose answers PR Status does not understand is skipped and not done.
//! Something that is gone (403, 404) counts as not there: a notes document
//! that cannot be opened, a transcript whose entries were deleted, a
//! speaker who cannot be read ("Someone").

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use decisions_core::limits::MAX_MEETING_TEXT_CHARS;

use crate::error::{AppError, AppResult};
use crate::secrets::SecretStore;
use crate::t3::remote::http::RemoteHttp;

use super::code::MeetingCode;
use super::meet::{self, Artifact, Conference, FileState};
use super::net::{self, ReadError};
use super::text;
use super::{FetchOutcome, FetchRequest, FetchedMeeting, GoogleClient, ReadingSettings};

/// Pages read of one list of conferences.
pub const MAX_LIST_PAGES: usize = 3;
/// Chosen codes listed in one call.
pub const MAX_SERIES: usize = 20;
/// Conferences looked at in one call.
pub const MAX_RECORDS_PER_CALL: usize = 50;
/// Pages of entries read of one transcript.
pub const MAX_ENTRY_PAGES: usize = 20;
/// Speakers read for one conference; any more are "Someone".
pub const MAX_SPEAKER_READS: usize = 200;
/// How long after a conference ends its files may still be on the way.
pub const FILES_GRACE_HOURS: i64 = 3;

pub const MSG_LIST_REFUSED: &str = "Google did not let PR Status list your meetings.";

const JSON: &str = "application/json";
const PLAIN_TEXT: &str = "text/plain";

/// The list filters `settings` allow, in order.
pub fn filters_for(settings: &ReadingSettings, since: DateTime<Utc>) -> Vec<String> {
    if settings.organized {
        return vec![meet::organized_filter(since)];
    }
    let mut codes = HashSet::new();
    settings
        .series
        .iter()
        .filter(|code| codes.insert(code.as_str()))
        .take(MAX_SERIES)
        .map(|code| meet::series_filter(code, since))
        .collect()
}

/// The listed conferences to look at: ended at or after `since`, not seen,
/// oldest end first, at most [`MAX_RECORDS_PER_CALL`].
fn choose(listed: Vec<Conference>, request: &FetchRequest<'_>) -> Vec<Conference> {
    let mut chosen: Vec<Conference> = listed
        .into_iter()
        .filter(|c| c.end.is_some_and(|end| end >= request.since))
        .filter(|c| !request.seen.contains(&c.name))
        .collect();
    chosen.sort_by(|a, b| (a.end, &a.name).cmp(&(b.end, &b.name)));
    chosen.truncate(MAX_RECORDS_PER_CALL);
    chosen
}

/// What one conference gave.
enum Read {
    Meeting(Box<FetchedMeeting>),
    /// Nothing to read, now or later: done.
    Nothing,
    /// Its files are not ready yet: asked again next time.
    NotYet,
}

/// Why one conference gave nothing.
enum Halt {
    /// Ends the call.
    Stop(AppError),
    /// Skipped, not done.
    Skip,
}

/// A failure that leaves out what is gone, and halts on anything else.
fn unless_gone(e: ReadError) -> Result<(), Halt> {
    match e {
        ReadError::Gone => Ok(()),
        ReadError::Stop(e) => Err(Halt::Stop(e)),
        ReadError::SignInRefused => Err(Halt::Stop(AppError::Other(net::MSG_TOKEN_REFUSED.into()))),
        ReadError::Odd => Err(Halt::Skip),
    }
}

impl<H: RemoteHttp, K: SecretStore> GoogleClient<H, K> {
    pub(super) async fn fetch_meetings(
        &self,
        request: FetchRequest<'_>,
    ) -> AppResult<FetchOutcome> {
        let filters = filters_for(request.settings, request.since);
        if filters.is_empty() || request.max_meetings == 0 {
            return Ok(FetchOutcome::default());
        }
        let mut listed = Vec::new();
        let mut names = HashSet::new();
        for filter in &filters {
            for conference in self.list(filter).await? {
                if names.insert(conference.name.clone()) {
                    listed.push(conference);
                }
            }
        }
        let listed_count = listed.len();
        let candidates = choose(listed, &request);
        let notes = self.notes_granted();

        let mut outcome = FetchOutcome::default();
        let (mut waiting, mut skipped) = (0, 0);
        for conference in candidates {
            if outcome.meetings.len() >= request.max_meetings {
                break;
            }
            match self.read_conference(&conference, notes, request.now).await {
                Ok(Read::Meeting(meeting)) => {
                    outcome.done.push(meeting.record.clone());
                    outcome.meetings.push(*meeting);
                }
                Ok(Read::Nothing) => outcome.done.push(conference.name),
                Ok(Read::NotYet) => waiting += 1,
                Err(Halt::Skip) => skipped += 1,
                Err(Halt::Stop(e)) => {
                    log::info!(
                        "google: reading stopped after {} meetings and {} done",
                        outcome.meetings.len(),
                        outcome.done.len()
                    );
                    if outcome.meetings.is_empty() && outcome.done.is_empty() {
                        return Err(e);
                    }
                    return Ok(outcome);
                }
            }
        }
        log::info!(
            "google: {} meetings read, {} done, {} not ready, {} skipped, of {listed_count} listed",
            outcome.meetings.len(),
            outcome.done.len(),
            waiting,
            skipped
        );
        Ok(outcome)
    }

    /// Reads `url` with a fresh access token. A refused token is dropped and
    /// ends the call.
    async fn get(&self, url: String, accept: &str) -> Result<String, ReadError> {
        let token = self.access_token().await.map_err(ReadError::Stop)?;
        match net::read(&self.http, url, &token, accept).await {
            Err(ReadError::SignInRefused) => {
                self.forget_access();
                Err(ReadError::Stop(AppError::Other(
                    net::MSG_TOKEN_REFUSED.into(),
                )))
            }
            other => other,
        }
    }

    /// Up to [`MAX_LIST_PAGES`] pages of conferences matching `filter`.
    async fn list(&self, filter: &str) -> AppResult<Vec<Conference>> {
        let mut found = Vec::new();
        let mut page: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let body = match self
                .get(meet::conferences_url(filter, page.as_deref()), JSON)
                .await
            {
                Ok(body) => body,
                Err(ReadError::Stop(e)) => return Err(e),
                Err(ReadError::Gone) => return Err(AppError::Other(MSG_LIST_REFUSED.into())),
                Err(ReadError::Odd | ReadError::SignInRefused) => {
                    log::debug!("google: a list of meetings was answered oddly");
                    break;
                }
            };
            let Ok((records, next)) = meet::parse_conferences(&body) else {
                log::debug!("google: a list of meetings could not be read");
                break;
            };
            found.extend(records);
            match next {
                Some(next) if page.as_ref() != Some(&next) => page = Some(next),
                _ => break,
            }
        }
        Ok(found)
    }

    async fn read_conference(
        &self,
        conference: &Conference,
        notes_allowed: bool,
        now: DateTime<Utc>,
    ) -> Result<Read, Halt> {
        let record = conference.name.as_str();
        let Some(end) = conference.end else {
            return Ok(Read::NotYet);
        };
        let transcripts = self
            .artifacts(meet::transcripts_url(record), |body| {
                meet::parse_transcripts(body, record)
            })
            .await?;
        let notes = if notes_allowed {
            self.artifacts(meet::smart_notes_url(record), |body| {
                meet::parse_smart_notes(body, record)
            })
            .await?
        } else {
            Vec::new()
        };

        let being_made = transcripts
            .iter()
            .chain(&notes)
            .any(|a| matches!(a.state, FileState::Started | FileState::Ended));
        if being_made && now < end + Duration::hours(FILES_GRACE_HOURS) {
            return Ok(Read::NotYet);
        }
        let ready_transcripts: Vec<&Artifact> = transcripts
            .iter()
            .filter(|a| a.state == FileState::Generated)
            .collect();
        let ready_notes: Vec<&str> = notes
            .iter()
            .filter(|a| a.state == FileState::Generated)
            .filter_map(|a| a.document.as_deref())
            .collect();
        if ready_transcripts.is_empty() && ready_notes.is_empty() {
            return Ok(Read::Nothing);
        }

        let mut notes_text = String::new();
        let mut title = None;
        for document in ready_notes {
            let Some(exported) = self.document_text(document).await? else {
                continue;
            };
            if !notes_text.is_empty() {
                notes_text.push_str("\n\n");
            }
            notes_text.push_str(&exported);
            if title.is_none() {
                title = self.document_title(document).await?;
            }
            if notes_text.len() > MAX_MEETING_TEXT_CHARS * 4 {
                break;
            }
        }
        let transcript_text = self.transcript_lines(record, &ready_transcripts).await?;
        let Some((source, text)) = text::compose(&notes_text, &transcript_text) else {
            return Ok(Read::Nothing);
        };
        let title = match title {
            Some(title) => title,
            None => text::fallback_title(
                self.space_code(conference).await?.as_ref(),
                conference.start,
            ),
        };
        Ok(Read::Meeting(Box::new(FetchedMeeting {
            record: record.to_owned(),
            title,
            held_at: conference.start,
            source,
            text,
        })))
    }

    /// The transcripts or smart notes at `url`; none when gone.
    async fn artifacts(
        &self,
        url: String,
        parse: impl Fn(&str) -> Result<Vec<Artifact>, meet::Unreadable>,
    ) -> Result<Vec<Artifact>, Halt> {
        match self.get(url, JSON).await {
            Ok(body) => parse(&body).map_err(|_| Halt::Skip),
            Err(e) => unless_gone(e).map(|()| Vec::new()),
        }
    }

    /// A notes document as plain text; `None` when it is gone.
    async fn document_text(&self, document: &str) -> Result<Option<String>, Halt> {
        match self.get(meet::export_url(document), PLAIN_TEXT).await {
            Ok(body) => Ok(Some(body)),
            Err(e) => unless_gone(e).map(|()| None),
        }
    }

    /// A title from a notes document's name, when it can be read.
    async fn document_title(&self, document: &str) -> Result<Option<String>, Halt> {
        match self.get(meet::document_name_url(document), JSON).await {
            Ok(body) => {
                Ok(meet::parse_document_name(&body).and_then(|n| text::title_from_document(&n)))
            }
            Err(ReadError::Stop(e)) => Err(Halt::Stop(e)),
            Err(_) => Ok(None),
        }
    }

    /// The lines of the ready transcripts, `Name: text`, one per entry,
    /// until there is more than a meeting's text can hold.
    async fn transcript_lines(
        &self,
        record: &str,
        transcripts: &[&Artifact],
    ) -> Result<String, Halt> {
        let mut lines = String::new();
        let mut chars = 0usize;
        let mut speakers: HashMap<String, String> = HashMap::new();
        'transcripts: for transcript in transcripts {
            let mut page: Option<String> = None;
            for _ in 0..MAX_ENTRY_PAGES {
                let body = match self
                    .get(meet::entries_url(&transcript.name, page.as_deref()), JSON)
                    .await
                {
                    Ok(body) => body,
                    Err(e) => {
                        unless_gone(e)?;
                        break;
                    }
                };
                let (entries, next) = meet::parse_entries(&body).map_err(|_| Halt::Skip)?;
                for entry in entries {
                    let speaker = self
                        .speaker(record, entry.participant.as_deref(), &mut speakers)
                        .await?;
                    if let Some(line) = text::entry_line(&speaker, &entry.text) {
                        chars += line.chars().count() + 1;
                        lines.push_str(&line);
                        lines.push('\n');
                    }
                }
                if chars > MAX_MEETING_TEXT_CHARS {
                    break 'transcripts;
                }
                match next {
                    Some(next) if page.as_ref() != Some(&next) => page = Some(next),
                    _ => break,
                }
            }
        }
        Ok(lines)
    }

    /// The name of who said an entry, read once per conference.
    async fn speaker(
        &self,
        record: &str,
        participant: Option<&str>,
        speakers: &mut HashMap<String, String>,
    ) -> Result<String, Halt> {
        let Some(participant) = participant.filter(|p| meet::is_child(p, record, "participants"))
        else {
            return Ok(text::SOMEONE.into());
        };
        if let Some(name) = speakers.get(participant) {
            return Ok(name.clone());
        }
        if speakers.len() >= MAX_SPEAKER_READS {
            return Ok(text::SOMEONE.into());
        }
        let name = match self.get(meet::participant_url(participant), JSON).await {
            Ok(body) => meet::parse_participant(&body).unwrap_or_else(|| text::SOMEONE.into()),
            Err(ReadError::Stop(e)) => return Err(Halt::Stop(e)),
            Err(_) => text::SOMEONE.into(),
        };
        speakers.insert(participant.to_owned(), name.clone());
        Ok(name)
    }

    /// The conference's meeting code, when its space can be read.
    async fn space_code(&self, conference: &Conference) -> Result<Option<MeetingCode>, Halt> {
        let Some(space) = &conference.space else {
            return Ok(None);
        };
        match self.get(meet::space_url(space), JSON).await {
            Ok(body) => Ok(meet::parse_space_code(&body)),
            Err(ReadError::Stop(e)) => Err(Halt::Stop(e)),
            Err(_) => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests;
