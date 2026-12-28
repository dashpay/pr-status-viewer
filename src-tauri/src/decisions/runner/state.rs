//! What the runner must not forget when the app restarts, in one small
//! JSON file in the app's data folder: the grading threads in flight (and
//! which of them was already asked to hand its report in again), how many
//! threads were started today, the actions it must not run again by itself,
//! the threads it started for decisions, which threads it has told the
//! answer to a question, the grouping run of the roadmap it holds, and
//! which Google Meet conference records it has read, and the runs of
//! roadmap jobs ("What's left?") it holds.
//!
//! The file holds ids, times and counts, the key of a grouping claim that
//! has no answer yet (random text of this computer's own making), and the
//! plain sentence a grouping run failed with when the register has not
//! been told yet. It never holds a token, a message, a title, a report or
//! anything a decision says.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use decisions_core::action::ActionResult;
use decisions_core::decision::ReadAt;
use decisions_core::ids::{
    DecisionId, DeviceId, ExpectationId, GroupingRunId, IdempotencyKey, JobId, RoadmapRunId,
    ThreadId,
};
use decisions_core::roadmap::runs::RunKind;
use serde::{Deserialize, Serialize};

/// The file's name in the app's data folder.
pub const STATE_FILE: &str = "decisions-runner.json";

/// How long a note about an action, and a thread started for a decision,
/// is kept.
const KEEP_FOR: TimeDelta = TimeDelta::days(60);
/// The most grading jobs remembered as not to be tried again.
const MOST_STOPPED_JOBS: usize = 200;
/// How long a Google Meet conference record read is remembered. Google
/// keeps a transcript's entries for 30 days.
pub const KEEP_SEEN_FOR: TimeDelta = TimeDelta::days(40);

/// A grading thread that runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradingRun {
    pub job: JobId,
    pub decision: DecisionId,
    pub thread: ThreadId,
    /// The model the thread was started with.
    pub model: String,
    /// The "read at" list the job's input named, handed back with the
    /// report.
    #[serde(default)]
    pub read_at: Vec<ReadAt>,
    pub started_at: DateTime<Utc>,
    /// When this computer's hold on the job runs out unless renewed.
    pub lease_until: DateTime<Utc>,
    /// When the thread was asked to hand its report in again, because it
    /// finished and its last message held no usable report. Written before
    /// the request is made, and never cleared: a thread is asked once, and
    /// neither a restart of the app nor a later pass asks again.
    #[serde(default)]
    pub resubmission_asked_at: Option<DateTime<Utc>>,
}

/// The threads started for answers on one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DailyStarts {
    /// The day, in this computer's time zone.
    pub date: Option<NaiveDate>,
    pub count: u32,
}

/// What the runner remembers about an action beyond what the register
/// holds.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActionNote {
    /// The attempts the person has forgiven by asking for a retry: the
    /// three tries are counted from here.
    pub forgiven: u32,
    /// The action may have been carried out although it was reported as
    /// failed (T3 Code or GitHub gave no clear answer). It is not tried
    /// again until the person asks.
    pub stopped: bool,
    /// The action ran, and the register has not been told yet. It is
    /// reported, never run again.
    pub ran: Option<ActionResult>,
    /// When this computer last saw it fail, by this computer's clock.
    pub failed_at: Option<DateTime<Utc>>,
    pub at: Option<DateTime<Utc>>,
}

/// A thread the runner started because of an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedWork {
    pub decision: DecisionId,
    pub thread: ThreadId,
    pub started_at: DateTime<Utc>,
    /// The pull requests (`owner/name#N`) already attached to the decision
    /// for this thread, or found not to be attachable.
    #[serde(default)]
    pub linked: Vec<String>,
}

/// A thread the runner started because the person tasked an agent with an
/// expectation of theirs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskedExpectation {
    pub expectation: ExpectationId,
    /// The thread. `None` when T3 Code gave no clear answer to the start:
    /// a thread may run all the same.
    pub thread: Option<ThreadId>,
    /// The folder of the T3 Code project it was started in.
    pub project: String,
    /// The other computer it was started on, as that T3 Code calls itself.
    /// `None` for a thread on this computer.
    #[serde(default)]
    pub environment: Option<String>,
    pub started_at: DateTime<Utc>,
}

/// What the runner remembers about telling the threads of one question its
/// answer. A note is about one answer: when the answer changes, a new note
/// replaces it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticeNote {
    /// Which answer this is about: the question's count of answers.
    pub answer: u32,
    /// Written before the register is asked for the answer, and cleared
    /// once it has said yes or no. Still set on a later pass, the register
    /// may hold the answer for this computer without it knowing.
    pub claiming: bool,
    /// This computer holds the answer in the register: the device the
    /// register knows it as. `None` when it does not.
    pub held_as: Option<DeviceId>,
    /// The threads that were told.
    pub sent: Vec<ThreadId>,
    /// The thread a message is being sent to, written before it is sent. A
    /// thread found here when the app starts may have got the message.
    pub trying: Vec<ThreadId>,
    /// The threads that may have got the message although T3 Code gave no
    /// clear answer. They are not told again.
    pub stopped: Vec<ThreadId>,
    /// How many times sending failed.
    pub attempts: u32,
    /// When sending last failed, by this computer's clock.
    pub failed_at: Option<DateTime<Utc>>,
    /// Nothing is left to send for this answer.
    pub done: bool,
    pub at: Option<DateTime<Utc>>,
}

/// The grouping run of the roadmap this computer holds, and its thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupingThread {
    pub run: GroupingRunId,
    /// The thread that groups, once T3 Code has said which it is. While
    /// this is `None` no thread is known for the run.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Written before the thread is started, and cleared once T3 Code has
    /// answered. Still set with no thread known, a thread may run: the
    /// app stopped in between. A second one is never started for the run.
    #[serde(default)]
    pub starting: bool,
    /// The model the thread was started with.
    pub model: String,
    /// When this computer took the run. The run is given up two hours
    /// later.
    pub claimed_at: DateTime<Utc>,
    /// When the thread was asked to hand its report in again. Written
    /// before the request is made, and never cleared: a thread is asked
    /// once.
    #[serde(default)]
    pub resubmission_asked_at: Option<DateTime<Utc>>,
    /// The run failed here with this sentence, and the register has not
    /// been told yet. It is told on a later pass; nothing else is done
    /// for the run.
    #[serde(default)]
    pub failing: Option<String>,
}

/// What the runner remembers about grouping the roadmap.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupingNote {
    /// When this computer last set out, by itself, to ask the register
    /// for a run, by this computer's clock. It does not ask again within
    /// the hour, whatever came of asking.
    pub asked_at: Option<DateTime<Utc>>,
    /// The key of a claim this computer sent and has no answer to yet.
    /// Written before the register is asked, and cleared once it has said
    /// yes (the run is then in `run`) or no. Still set on a later pass,
    /// the register may hold a run for this computer without it knowing:
    /// the claim is then made again with this key, which answers with
    /// that same run.
    pub claim_key: Option<IdempotencyKey>,
    /// The run this computer holds, until it has ended.
    pub run: Option<GroupingThread>,
}

/// A run of a roadmap job ("What's left?") this computer holds, and its
/// thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadmapRunThread {
    pub run: RoadmapRunId,
    /// What the run does.
    pub kind: RunKind,
    /// The thread, once T3 Code has said which it is. While this is `None`
    /// no thread is known for the run.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Written before the thread is started, and cleared once T3 Code has
    /// answered. Still set with no thread known, a thread may run: the
    /// app stopped in between. A second one is never started for the run.
    #[serde(default)]
    pub starting: bool,
    /// The model the thread was started with.
    pub model: String,
    /// When this computer took the run. Its thread is given up a fixed
    /// time later (two hours for "What's left?").
    pub claimed_at: DateTime<Utc>,
    /// When the thread was asked to hand its report in again. Written
    /// before the request is made, and never cleared: a thread is asked
    /// once.
    #[serde(default)]
    pub resubmission_asked_at: Option<DateTime<Utc>>,
    /// The run failed here with this sentence, and the register has not
    /// been told yet. It is told on a later pass; nothing else is done
    /// for the run.
    #[serde(default)]
    pub failing: Option<String>,
    /// The person who asked stopped the run, or this computer gave it up
    /// when its time ran out while its thread still worked (a kind that is
    /// told, such as QA, reads its run while its thread works). Nothing it
    /// hands in is taken; the run is held here until its thread is no
    /// longer at work, so that no second one of its kind starts beside it,
    /// and never longer than an hour past its lease. With `failing` set as
    /// well, it was given up and the register is still to be told.
    #[serde(default)]
    pub stopped: bool,
    /// The thread was sent the one stop message. Written before it is
    /// sent, and never cleared: it is sent once.
    #[serde(default)]
    pub stop_sent: bool,
}

/// A claim of a roadmap run this computer sent and has no answer to yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRunClaim {
    pub run: RoadmapRunId,
    pub kind: RunKind,
    /// The key the claim was sent with. A later pass claims again with it:
    /// the register then answers with the run it already handed this
    /// computer.
    pub key: IdempotencyKey,
}

/// What the runner remembers about runs of roadmap jobs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoadmapRunsNote {
    /// When this computer last asked the register, by itself, for the runs
    /// that wait for it, by this computer's clock.
    pub asked_at: Option<DateTime<Utc>>,
    /// A claim sent with no answer yet. Written before the register is
    /// asked, and cleared once it has said yes (the run is then in `held`)
    /// or no.
    pub claim: Option<PendingRunClaim>,
    /// The runs this computer holds, at most one of each kind, until each
    /// has ended.
    pub held: Vec<RoadmapRunThread>,
}

/// What the runner remembers about reading meetings from Google Meet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GoogleNote {
    /// When Google was last asked, by this computer's clock. It is not
    /// asked again sooner than the pause after that, whatever came of it.
    pub last_asked_at: Option<DateTime<Utc>>,
    /// When meetings were last read from Google without a failure.
    pub last_read_at: Option<DateTime<Utc>>,
    /// The conference records read, or found to hold nothing to read, and
    /// when. Opaque ids such as `conferenceRecords/abc`: never a title.
    pub seen: BTreeMap<String, DateTime<Utc>>,
}

/// Everything in the file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunnerState {
    pub gradings: Vec<GradingRun>,
    pub starts: DailyStarts,
    /// By action id.
    pub actions: BTreeMap<String, ActionNote>,
    /// Grading jobs whose start gave no clear answer: a thread may run for
    /// them, so they are not started again.
    pub stopped_jobs: Vec<String>,
    /// When this computer last reported each grading job as failed, by job
    /// id and by this computer's clock.
    pub failed_jobs: BTreeMap<String, DateTime<Utc>>,
    pub started: Vec<StartedWork>,
    /// By question id.
    pub notices: BTreeMap<String, NoticeNote>,
    /// The automatic grouping of the roadmap.
    pub grouping: GroupingNote,
    /// Reading meetings from Google Meet.
    pub google: GoogleNote,
    /// Runs of roadmap jobs ("What's left?").
    pub roadmap_runs: RoadmapRunsNote,
    /// The threads started for expectations the person tasked an agent
    /// with, oldest first.
    pub tasked: Vec<TaskedExpectation>,
}

impl RunnerState {
    /// How many threads were started for answers on `today`.
    pub fn starts_on(&self, today: NaiveDate) -> u32 {
        if self.starts.date == Some(today) {
            self.starts.count
        } else {
            0
        }
    }

    /// Counts one more thread started on `today`.
    pub fn count_start(&mut self, today: NaiveDate) {
        self.starts = DailyStarts {
            date: Some(today),
            count: self.starts_on(today).saturating_add(1),
        };
    }

    /// Takes one of `today`'s `cap` starts for a thread that is about to
    /// be started: counts it when the day's count is under the cap, and
    /// says whether it did. Counting before the start, in this one step,
    /// is what keeps two starts that run side by side from both reading
    /// the same count and going over the cap.
    pub fn take_start(&mut self, today: NaiveDate, cap: u32) -> bool {
        if self.starts_on(today) >= cap {
            return false;
        }
        self.count_start(today);
        true
    }

    /// Gives back a start taken with [`Self::take_start`] on `today`, for
    /// a thread that certainly was not started. A start whose outcome is
    /// not clear keeps its place: a thread may run.
    pub fn give_back_start(&mut self, today: NaiveDate) {
        if self.starts.date == Some(today) {
            self.starts.count = self.starts.count.saturating_sub(1);
        }
    }

    /// Drops what is too old to matter.
    pub fn prune(&mut self, now: DateTime<Utc>) {
        let fresh = |at: Option<DateTime<Utc>>| at.is_none_or(|at| now - at < KEEP_FOR);
        self.actions
            .retain(|_, note| note.ran.is_some() || fresh(note.at));
        self.started.retain(|work| fresh(Some(work.started_at)));
        self.tasked.retain(|task| fresh(Some(task.started_at)));
        self.failed_jobs.retain(|_, at| fresh(Some(*at)));
        // A note of tries that failed is what keeps an answer from being
        // tried for ever: it stays until the answer changes.
        self.notices
            .retain(|_, note| fresh(note.at) || (!note.done && note.attempts > 0));
        self.google.seen.retain(|_, at| now - *at < KEEP_SEEN_FOR);
        let extra = self.stopped_jobs.len().saturating_sub(MOST_STOPPED_JOBS);
        self.stopped_jobs.drain(..extra);
    }
}

/// The file. Read once when the runner starts, written whole whenever what
/// it holds changes.
#[derive(Debug, Clone)]
pub struct StateFile {
    path: PathBuf,
}

impl StateFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What the file holds. A file that is not there is an empty state. One
    /// that cannot be read is an empty state too, and is said in the log:
    /// the runner then starts afresh, and a grading that was in flight is
    /// taken again once this computer's hold on its job has run out.
    pub fn load(&self) -> RunnerState {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return RunnerState::default(),
            Err(e) => {
                log::warn!(
                    "decisions runner: {} could not be read ({e}); starting afresh",
                    self.path.display()
                );
                return RunnerState::default();
            }
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!(
                "decisions runner: {} is not a state file this build can read ({e}); starting afresh",
                self.path.display()
            );
            RunnerState::default()
        })
    }

    /// Writes the state in one step (a temporary file, then a rename), so a
    /// crash never leaves half a file.
    pub fn save(&self, state: &RunnerState) -> std::io::Result<()> {
        let dir = match self.path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
            _ => PathBuf::from("."),
        };
        std::fs::create_dir_all(&dir)?;
        let mut json = serde_json::to_string_pretty(state).map_err(std::io::Error::other)?;
        json.push('\n');
        let tmp = dir.join(format!(".{STATE_FILE}.{}.tmp", std::process::id()));
        let write = || -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&tmp, &self.path)
        };
        write().inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use pretty_assertions::assert_eq;

    use super::*;

    fn at(day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap()
    }

    fn run() -> GradingRun {
        GradingRun {
            job: JobId::parse("j_1").unwrap(),
            decision: DecisionId::service(12),
            thread: ThreadId::parse("thr_1").unwrap(),
            model: "claude-fable-5-2".into(),
            read_at: Vec::new(),
            started_at: at(16, 12),
            lease_until: at(16, 13),
            resubmission_asked_at: Some(at(16, 14)),
        }
    }

    #[test]
    fn should_keep_everything_across_a_save_and_a_load() {
        let dir = tempfile::tempdir().unwrap();
        let file = StateFile::new(dir.path().join("deeper").join(STATE_FILE));
        assert_eq!(file.load(), RunnerState::default());

        let mut state = RunnerState {
            gradings: vec![run()],
            ..RunnerState::default()
        };
        state.count_start(at(16, 12).date_naive());
        state.actions.insert(
            "a_5".into(),
            ActionNote {
                forgiven: 3,
                stopped: true,
                ran: Some(ActionResult::ThreadStarted {
                    thread: ThreadId::parse("thr_9").unwrap(),
                }),
                failed_at: Some(at(16, 11)),
                at: Some(at(16, 12)),
            },
        );
        state.stopped_jobs.push("j_7".into());
        state.failed_jobs.insert("j_8".into(), at(16, 12));
        state.started.push(StartedWork {
            decision: DecisionId::local(3),
            thread: ThreadId::parse("thr_9").unwrap(),
            started_at: at(16, 12),
            linked: vec!["dashpay/platform#7".into()],
        });
        state.notices.insert(
            "Q-3".into(),
            NoticeNote {
                answer: 2,
                claiming: false,
                held_as: Some(DeviceId::parse("dev_1").unwrap()),
                sent: vec![ThreadId::parse("thr_wallet").unwrap()],
                trying: Vec::new(),
                stopped: vec![ThreadId::parse("thr_sdk").unwrap()],
                attempts: 1,
                failed_at: Some(at(16, 11)),
                done: false,
                at: Some(at(16, 12)),
            },
        );
        state.grouping = GroupingNote {
            asked_at: Some(at(16, 10)),
            claim_key: Some(IdempotencyKey::parse("grouping-claim-1").unwrap()),
            run: Some(GroupingThread {
                run: GroupingRunId::parse("g_4").unwrap(),
                thread: Some(ThreadId::parse("thr_grouping").unwrap()),
                starting: false,
                model: "claude-fable-5-2".into(),
                claimed_at: at(16, 10),
                resubmission_asked_at: Some(at(16, 11)),
                failing: Some("The grouping thread failed.".into()),
            }),
        };
        state.roadmap_runs = RoadmapRunsNote {
            asked_at: Some(at(16, 10)),
            claim: Some(PendingRunClaim {
                run: RoadmapRunId::parse("run_3").unwrap(),
                kind: RunKind::WhatsLeft,
                key: IdempotencyKey::parse("whats-left-claim-1").unwrap(),
            }),
            held: vec![RoadmapRunThread {
                run: RoadmapRunId::parse("run_2").unwrap(),
                kind: RunKind::WhatsLeft,
                thread: Some(ThreadId::parse("thr_left").unwrap()),
                starting: false,
                model: "claude-opus-5-5".into(),
                claimed_at: at(16, 10),
                resubmission_asked_at: None,
                failing: None,
                stopped: false,
                stop_sent: false,
            }],
        };
        file.save(&state).unwrap();
        assert_eq!(file.load(), state);
        // A state file written before runs of roadmap jobs existed has none.
        let mut older = serde_json::to_value(&state).unwrap();
        older.as_object_mut().unwrap().remove("roadmapRuns");
        let read: RunnerState = serde_json::from_value(older).unwrap();
        assert_eq!(read.roadmap_runs, RoadmapRunsNote::default());
        // A state file written before the grouping existed has none.
        let mut before = serde_json::to_value(&state).unwrap();
        before.as_object_mut().unwrap().remove("grouping");
        let read: RunnerState = serde_json::from_value(before).unwrap();
        assert_eq!(read.grouping, GroupingNote::default());
        assert_eq!(read.gradings, state.gradings);
        // A run noted with only what it must hold reads as one whose
        // thread is not known and was not being started.
        let bare: GroupingThread =
            serde_json::from_str(r#"{"run":"g_4","model":"m","claimedAt":"2026-12-16T10:00:00Z"}"#)
                .unwrap();
        assert_eq!(bare.thread, None);
        assert!(!bare.starting && bare.failing.is_none());

        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(text.contains("\"leaseUntil\""), "{text}");
        assert!(text.contains("\"resubmissionAskedAt\""), "{text}");
        assert!(text.ends_with('\n'));
        // No temporary file is left behind.
        let names: Vec<String> = std::fs::read_dir(file.path().parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![STATE_FILE.to_owned()]);
    }

    #[test]
    fn should_start_afresh_from_a_file_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = StateFile::new(dir.path().join(STATE_FILE));
        std::fs::write(file.path(), "{ not json").unwrap();
        assert_eq!(file.load(), RunnerState::default());
        // A file from a later version with more in it still loads.
        std::fs::write(file.path(), r#"{"gradings":[],"somethingNew":1}"#).unwrap();
        assert_eq!(file.load(), RunnerState::default());
        // An older file with less in it too.
        std::fs::write(file.path(), "{}").unwrap();
        assert_eq!(file.load(), RunnerState::default());
        // A grading written before a thread could be asked to hand its
        // report in again was never asked.
        let mut before = serde_json::to_value(RunnerState {
            gradings: vec![run()],
            ..RunnerState::default()
        })
        .unwrap();
        before["gradings"][0]
            .as_object_mut()
            .unwrap()
            .remove("resubmissionAskedAt");
        std::fs::write(file.path(), before.to_string()).unwrap();
        let held = file.load();
        assert_eq!(held.gradings.len(), 1);
        assert_eq!(held.gradings[0].resubmission_asked_at, None);
    }

    #[test]
    fn should_count_starts_by_day() {
        let mut state = RunnerState::default();
        let today = at(16, 12).date_naive();
        let tomorrow = at(17, 1).date_naive();
        assert_eq!(state.starts_on(today), 0);
        state.count_start(today);
        state.count_start(today);
        assert_eq!(state.starts_on(today), 2);
        assert_eq!(state.starts_on(tomorrow), 0);
        state.count_start(tomorrow);
        assert_eq!(state.starts_on(tomorrow), 1);
        assert_eq!(state.starts_on(today), 0);
    }

    #[test]
    fn should_take_a_start_only_while_the_day_has_room_and_give_one_back() {
        let mut state = RunnerState::default();
        let today = at(16, 12).date_naive();
        let tomorrow = at(17, 1).date_naive();
        // Two starts a day: the third is not taken, and nothing is counted
        // for it.
        assert!(state.take_start(today, 2));
        assert!(state.take_start(today, 2));
        assert!(!state.take_start(today, 2));
        assert_eq!(state.starts_on(today), 2);
        // A start that certainly did not happen gives its place back.
        state.give_back_start(today);
        assert_eq!(state.starts_on(today), 1);
        assert!(state.take_start(today, 2));
        assert!(!state.take_start(today, 2));
        // No cap at all takes nothing.
        assert!(!RunnerState::default().take_start(today, 0));
        // A new day has room again, and a place of yesterday's is not
        // given back to it.
        assert!(state.take_start(tomorrow, 2));
        state.give_back_start(today);
        assert_eq!(state.starts_on(tomorrow), 1);
        // Never below nothing.
        let mut empty = RunnerState::default();
        empty.give_back_start(today);
        assert_eq!(empty.starts_on(today), 0);
        empty.count_start(today);
        empty.give_back_start(today);
        empty.give_back_start(today);
        assert_eq!(empty.starts_on(today), 0);
    }

    #[test]
    fn should_drop_old_notes_but_never_a_result_not_yet_reported() {
        let mut state = RunnerState::default();
        let old = Some(at(1, 0) - TimeDelta::days(90));
        state.actions.insert(
            "old".into(),
            ActionNote {
                stopped: true,
                at: old,
                ..ActionNote::default()
            },
        );
        state.actions.insert(
            "old-but-owed".into(),
            ActionNote {
                ran: Some(ActionResult::Sent),
                at: old,
                ..ActionNote::default()
            },
        );
        state.actions.insert(
            "new".into(),
            ActionNote {
                forgiven: 3,
                at: Some(at(16, 0)),
                ..ActionNote::default()
            },
        );
        state.started.push(StartedWork {
            decision: DecisionId::service(1),
            thread: ThreadId::parse("thr_old").unwrap(),
            started_at: at(1, 0) - TimeDelta::days(90),
            linked: Vec::new(),
        });
        for started_at in [at(1, 0) - TimeDelta::days(90), at(16, 0)] {
            state.tasked.push(TaskedExpectation {
                expectation: ExpectationId::parse("E-2").unwrap(),
                thread: None,
                project: "/src/platform".into(),
                environment: None,
                started_at,
            });
        }
        state.stopped_jobs = (0..250).map(|n| format!("j_{n}")).collect();
        state
            .failed_jobs
            .insert("j_old".into(), at(1, 0) - TimeDelta::days(90));
        state.failed_jobs.insert("j_new".into(), at(16, 0));
        state.notices.insert(
            "Q-old".into(),
            NoticeNote {
                done: true,
                at: old,
                ..NoticeNote::default()
            },
        );
        state.notices.insert(
            "Q-new".into(),
            NoticeNote {
                at: Some(at(16, 0)),
                ..NoticeNote::default()
            },
        );
        state.notices.insert(
            "Q-gave-up".into(),
            NoticeNote {
                attempts: 3,
                at: old,
                ..NoticeNote::default()
            },
        );
        state.prune(at(16, 12));
        // The old note of failed tries stays: without it they would start
        // again.
        assert_eq!(
            state.notices.keys().cloned().collect::<Vec<_>>(),
            vec!["Q-gave-up".to_owned(), "Q-new".to_owned()]
        );
        assert_eq!(
            state.failed_jobs.keys().cloned().collect::<Vec<_>>(),
            vec!["j_new".to_owned()]
        );
        assert_eq!(
            state.actions.keys().cloned().collect::<Vec<_>>(),
            vec!["new".to_owned(), "old-but-owed".to_owned()]
        );
        assert!(state.started.is_empty());
        assert_eq!(
            state
                .tasked
                .iter()
                .map(|task| task.started_at)
                .collect::<Vec<_>>(),
            vec![at(16, 0)]
        );
        assert_eq!(state.stopped_jobs.len(), 200);
        assert_eq!(state.stopped_jobs[0], "j_50");
    }
}
