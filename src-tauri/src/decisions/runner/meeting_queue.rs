//! The meetings on this computer that wait to be drafted, are being
//! drafted, or whose drafting failed: one small JSON file in the app's
//! data folder that only its owner can read.
//!
//! This is the one place a meeting's text is kept, and it is kept here
//! only: it never goes to a register, a log or the runner's state file.
//! It is deleted as soon as the drafting thread's report has been checked
//! (only the drafts, each with a short quote, are kept until the team's
//! service has taken them), as soon as drafting fails, when the person
//! deletes it, and at the latest [`KEEP_FOR`] after it arrived, whatever
//! became of it. A failed meeting stays listed without its text until
//! then, so the person can see what happened.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeDelta, Utc};
use decisions_core::ids::{IdempotencyKey, Login, ThreadId};
use decisions_core::meeting::{DraftingInput, MeetingSource, NewMeeting};
use serde::{Deserialize, Serialize};

use crate::decisions::types::{MeetingQueueEntry, MeetingQueueState};

/// The file's name in the app's data folder.
pub const QUEUE_FILE: &str = "decisions-meetings.json";
/// How long a meeting is kept on this computer at the most, from when it
/// arrived.
pub const KEEP_FOR: TimeDelta = TimeDelta::hours(24);
/// The most meetings kept on this computer at one time.
pub const MAX_QUEUED: usize = 10;

/// A meeting on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMeeting {
    /// This computer's own id, such as `mq_3f2a9c01`.
    pub id: String,
    pub title: String,
    pub held_at: DateTime<Utc>,
    pub source: MeetingSource,
    pub arrived_at: DateTime<Utc>,
    /// The meeting text while it waits. Moved into the drafting input when
    /// its thread is started, and empty once deleted.
    #[serde(default)]
    pub text: String,
    /// Made up when it arrived: the team's service keeps the meeting once
    /// however often it is handed in with this key.
    pub key: IdempotencyKey,
    /// The Google Meet conference it was read from, when it was.
    #[serde(default)]
    pub record: Option<String>,
    /// Whom it is drafted for: the GitHub login the app read as when its
    /// thread started. Its drafts are handed in as that person only.
    #[serde(default)]
    pub owner: Option<Login>,
    /// Read from Google Meet and not yet approved: no thread drafts it
    /// until the person presses "Draft it". Its text holds words of
    /// whoever was in the meeting, which the person did not choose.
    #[serde(default)]
    pub needs_approval: bool,
    /// The thread that drafts it, once one is being started.
    #[serde(default)]
    pub drafting: Option<DraftingThread>,
    /// The checked drafts, while the team's service has not taken them.
    /// The text is deleted by then.
    #[serde(default)]
    pub drafted: Option<NewMeeting>,
    /// How many times starting its thread certainly failed.
    #[serde(default)]
    pub attempts: u32,
    /// Not started again before this, after a start that failed.
    #[serde(default)]
    pub not_before: Option<DateTime<Utc>>,
    /// Drafting failed, with this plain sentence. The text is deleted.
    #[serde(default)]
    pub failed: Option<String>,
}

/// The thread that drafts a meeting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftingThread {
    /// What the thread was given, with the meeting text: its report is
    /// checked against this.
    pub input: DraftingInput,
    /// The thread, once T3 Code has said which it is.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Written before the thread is started, and cleared once T3 Code has
    /// answered. Still set with no thread known, a thread may run: the app
    /// stopped in between, and a second one is never started.
    #[serde(default)]
    pub starting: bool,
    /// The model the thread was started with.
    pub model: String,
    pub started_at: DateTime<Utc>,
    /// When the thread was asked to hand its report in again. Never
    /// cleared: a thread is asked once.
    #[serde(default)]
    pub resubmission_asked_at: Option<DateTime<Utc>>,
}

impl QueuedMeeting {
    /// When it is deleted from this computer at the latest.
    pub fn forget_at(&self) -> DateTime<Utc> {
        self.arrived_at + KEEP_FOR
    }

    /// True while it waits for a thread.
    pub fn is_waiting(&self) -> bool {
        self.failed.is_none() && self.drafting.is_none() && self.drafted.is_none()
    }

    /// How long the text kept here is.
    pub fn chars(&self) -> usize {
        let text = match &self.drafting {
            Some(drafting) => &drafting.input.text,
            None => &self.text,
        };
        text.chars().count()
    }

    /// Deletes the text and anything made from it, and notes why.
    pub fn fail(&mut self, why: String) {
        self.text = String::new();
        self.drafting = None;
        self.drafted = None;
        self.failed = Some(why);
    }

    /// The entry as the UI shows it. `waiting` is why it waits, when it
    /// does and there is a reason.
    pub fn view(&self, waiting: Option<String>) -> MeetingQueueEntry {
        let (state, reason) = if let Some(why) = &self.failed {
            (MeetingQueueState::Failed, Some(why.clone()))
        } else if self.is_waiting() {
            (MeetingQueueState::Waiting, waiting)
        } else {
            (MeetingQueueState::Drafting, None)
        };
        MeetingQueueEntry {
            id: self.id.clone(),
            title: self.title.clone(),
            held_at: self.held_at,
            source: self.source,
            chars: self.chars(),
            arrived_at: self.arrived_at,
            state,
            needs_approval: self.needs_approval && self.is_waiting(),
            reason,
            forget_at: self.forget_at(),
        }
    }
}

/// Everything in the file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingQueueFile {
    /// Oldest first.
    pub meetings: Vec<QueuedMeeting>,
}

impl MeetingQueueFile {
    /// Drops every meeting kept for [`KEEP_FOR`]. Answers how many.
    pub fn prune(&mut self, now: DateTime<Utc>) -> usize {
        let before = self.meetings.len();
        self.meetings.retain(|meeting| now < meeting.forget_at());
        before - self.meetings.len()
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut QueuedMeeting> {
        self.meetings.iter_mut().find(|meeting| meeting.id == id)
    }
}

/// The file. Read once when the runner starts, written whole whenever what
/// it holds changes.
#[derive(Debug, Clone)]
pub struct QueueFile {
    path: PathBuf,
}

impl QueueFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What the file holds. A file that is not there is an empty queue.
    /// One that cannot be read is an empty queue too, and is deleted: the
    /// meeting text it may hold is of no use any more, and is not left on
    /// the disk until some later change writes over it.
    pub fn load(&self) -> MeetingQueueFile {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return MeetingQueueFile::default();
            }
            Err(e) => {
                log::warn!(
                    "decisions runner: {} could not be read ({e}); it is deleted, and the meetings on this computer start empty",
                    self.path.display()
                );
                self.remove();
                return MeetingQueueFile::default();
            }
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!(
                "decisions runner: {} is not a meetings file this build can read ({e}); it is deleted, and the meetings on this computer start empty",
                self.path.display()
            );
            self.remove();
            MeetingQueueFile::default()
        })
    }

    /// Deletes the file, saying in the log when that fails.
    pub fn remove(&self) {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => log::warn!(
                "decisions runner: {} could not be deleted: {e}",
                self.path.display()
            ),
            _ => {}
        }
    }

    /// Writes the queue in one step (a temporary file only its owner can
    /// read, then a rename), so a crash never leaves half a file and the
    /// text is never readable by anyone else, not even for a moment. An
    /// empty queue removes the file. The caller holds the queue's lock, so
    /// two saves never run at once.
    pub fn save(&self, queue: &MeetingQueueFile) -> std::io::Result<()> {
        if queue.meetings.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let dir = match self.path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
            _ => PathBuf::from("."),
        };
        std::fs::create_dir_all(&dir)?;
        let mut json = serde_json::to_string(queue).map_err(std::io::Error::other)?;
        json.push('\n');
        let tmp = dir.join(format!(".{QUEUE_FILE}.{}.tmp", std::process::id()));
        let write = || -> std::io::Result<()> {
            let mut file = owner_only(&tmp)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&tmp, &self.path)
        };
        write().inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }
}

/// A new file at `path` that only its owner can read and write.
fn owner_only(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        // The file may have been there already, with other rights.
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use pretty_assertions::assert_eq;

    use super::*;

    fn at(hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 18, hour, 0, 0).unwrap()
    }

    fn meeting(id: &str, arrived_at: DateTime<Utc>) -> QueuedMeeting {
        QueuedMeeting {
            id: id.to_owned(),
            title: "Platform standup".to_owned(),
            held_at: at(9),
            source: MeetingSource::Pasted,
            arrived_at,
            text: "Ana: Morning.\nBruno: I can have the sync fix merged by Tuesday.".to_owned(),
            key: IdempotencyKey::parse("meeting-0001").unwrap(),
            record: None,
            owner: None,
            needs_approval: false,
            drafting: None,
            drafted: None,
            attempts: 0,
            not_before: None,
            failed: None,
        }
    }

    #[test]
    fn should_keep_the_queue_in_a_file_only_its_owner_can_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = QueueFile::new(dir.path().join("data").join(QUEUE_FILE));
        assert_eq!(file.load(), MeetingQueueFile::default());
        let queue = MeetingQueueFile {
            meetings: vec![meeting("mq_1", at(10))],
        };
        file.save(&queue).unwrap();
        assert_eq!(file.load(), queue);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(file.path()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // No temporary file is left behind.
        let names: Vec<String> = std::fs::read_dir(file.path().parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![QUEUE_FILE.to_owned()]);
        // An empty queue leaves no file at all.
        file.save(&MeetingQueueFile::default()).unwrap();
        assert!(!file.path().exists());
        file.save(&MeetingQueueFile::default()).unwrap();
    }

    #[test]
    fn should_start_empty_from_a_file_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = QueueFile::new(dir.path().join(QUEUE_FILE));
        std::fs::write(file.path(), "{ not json").unwrap();
        assert_eq!(file.load(), MeetingQueueFile::default());
    }

    #[test]
    fn should_forget_a_meeting_a_day_after_it_arrived_whatever_became_of_it() {
        let mut failed = meeting("mq_2", at(1));
        failed.fail("The drafting thread failed.".to_owned());
        let mut queue = MeetingQueueFile {
            meetings: vec![meeting("mq_1", at(0)), failed, meeting("mq_3", at(12))],
        };
        assert_eq!(queue.prune(at(0) + KEEP_FOR - TimeDelta::seconds(1)), 0);
        assert_eq!(queue.prune(at(1) + KEEP_FOR), 2);
        assert_eq!(queue.meetings.len(), 1);
        assert_eq!(queue.meetings[0].id, "mq_3");
    }

    #[test]
    fn should_show_a_meeting_without_its_text() {
        let waiting = meeting("mq_1", at(10));
        let view = waiting.view(Some("Today's limit is reached.".to_owned()));
        assert_eq!(view.state, MeetingQueueState::Waiting);
        assert_eq!(view.chars, waiting.text.chars().count());
        assert_eq!(view.forget_at, at(10) + KEEP_FOR);
        assert_eq!(view.reason.as_deref(), Some("Today's limit is reached."));
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("sync fix"), "{json}");

        let mut failed = waiting.clone();
        failed.fail("The drafting thread failed.".to_owned());
        assert!(failed.text.is_empty());
        let view = failed.view(Some("ignored".to_owned()));
        assert_eq!(view.state, MeetingQueueState::Failed);
        assert_eq!(view.chars, 0);
        assert_eq!(view.reason.as_deref(), Some("The drafting thread failed."));
    }
}
