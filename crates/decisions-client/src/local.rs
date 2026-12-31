//! The local register on this computer: the same engine the service
//! runs, over a SQLite file that never leaves the computer.
//!
//! The engine is synchronous and does file I/O, so every call runs on a
//! blocking thread. The register acts as one person, set when it is
//! opened, on a device of one kind: the app opens it as the person's own
//! device, the tool for agents as an agent's, and the engine refuses that
//! one what it refuses an agent's token everywhere.

use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use decisions_core::api::{ApiError, ChangeEvent, DeviceKind, ErrorCode};
use decisions_core::ids::{DeviceId, Login, StoreKind};
use decisions_core::port::{self, Endpoint};
use decisions_register::{Caller, Register, SqliteStore, StoreError, TickReport};
use tokio::sync::Notify;

/// The id every program on this computer acts under in the local
/// register, so that the limits that count per computer (two gradings at a
/// time) count the app and the tool together.
const THIS_COMPUTER: &str = "this-computer";

/// A call of the contract that the local register answers, by running
/// the engine.
pub trait LocalCall:
    Endpoint<Path: Send + 'static, Request: Send + 'static, Response: Send + 'static> + 'static
{
    /// Runs the call on the register.
    fn run(
        register: &Register,
        caller: &Caller,
        path: Self::Path,
        request: Self::Request,
        now: DateTime<Utc>,
    ) -> Result<Self::Response, ApiError>;
}

/// Declares which engine method answers each call, and the list of the
/// calls that have one.
macro_rules! local {
    (
        $(
            $endpoint:ident =>
                |$register:ident, $caller:ident, $path:pat, $request:pat, $now:ident| $body:expr;
        )*
    ) => {
        $(
            impl LocalCall for port::$endpoint {
                fn run(
                    $register: &Register,
                    $caller: &Caller,
                    $path: <Self as Endpoint>::Path,
                    $request: <Self as Endpoint>::Request,
                    $now: DateTime<Utc>,
                ) -> Result<<Self as Endpoint>::Response, ApiError> {
                    $body
                }
            }
        )*

        /// The name of every call the local register answers.
        pub const LOCAL_CALLS: &[&str] = &[$(port::$endpoint::NAME),*];
    };
}

local! {
    FileDecision => |r, c, (), q, now| r.file_decision(c, q, now);
    FindDecisions => |r, c, (), q, now| r.find_decisions(c, q, now);
    ListDecisions => |r, c, (), q, now| r.list_decisions(c, q, now);
    ReadDecision => |r, c, id, _, now| r.read_decision(c, &id, now);
    UpdateDecision => |r, c, id, q, now| r.update_decision(c, &id, q, now);
    AddOption => |r, c, id, q, now| r.add_option(c, &id, q, now);
    EditOption => |r, c, (id, option), q, now| r.edit_option(c, &id, &option, q, now);
    RemoveOption => |r, c, (id, option), q, now| r.remove_option(c, &id, &option, q, now);
    AddLink => |r, c, id, q, now| r.add_link(c, &id, q, now);
    RemoveLink => |r, c, (id, link), q, now| r.remove_link(c, &id, &link, q, now);
    SubmitGrading => |r, c, id, q, now| r.submit_grading(c, &id, q, now);
    RequestRegrade => |r, c, id, q, now| r.request_regrade(c, &id, q, now);
    CancelGrading => |r, c, id, q, now| r.cancel_grading(c, &id, q, now);
    PreviewPlan => |r, c, id, q, now| r.preview_plan(c, &id, q, now);
    RecordOutcome => |r, c, id, q, now| r.record_outcome(c, &id, q, now);
    ListDecisionActions => |r, c, id, q, now| r.list_decision_actions(c, &id, q, now);
    ConfirmPlan => |r, c, id, q, now| r.confirm_plan(c, &id, q, now);
    Defer => |r, c, id, q, now| r.defer(c, &id, q, now);
    Resume => |r, c, id, q, now| r.resume(c, &id, q, now);
    Withdraw => |r, c, id, q, now| r.withdraw(c, &id, q, now);
    Replace => |r, c, id, q, now| r.replace(c, &id, q, now);
    MarkNotADecision => |r, c, id, q, now| r.mark_not_a_decision(c, &id, q, now);
    AddComment => |r, c, id, q, now| r.add_comment(c, &id, q, now);

    ListActions => |r, c, (), q, now| r.list_actions(c, q, now);
    ClaimAction => |r, c, id, q, now| r.claim_action(c, &id, q, now);
    CompleteAction => |r, c, id, q, now| r.complete_action(c, &id, q, now);
    FailAction => |r, c, id, q, now| r.fail_action(c, &id, q, now);

    ListJobs => |r, c, (), q, now| r.list_jobs(c, q, now);
    ClaimJob => |r, c, id, q, now| r.claim_job(c, &id, q, now);
    CompleteJob => |r, c, id, q, now| r.complete_job(c, &id, q, now);
    FailJob => |r, c, id, q, now| r.fail_job(c, &id, q, now);

    FileDraft => |r, c, (), q, now| r.file_draft(c, q, now);
    ListDrafts => |r, c, (), q, _now| r.list_drafts(c, q);
    ConfirmDraft => |r, c, id, q, now| r.confirm_draft(c, &id, q, now);
    DismissDraft => |r, c, id, q, now| r.dismiss_draft(c, &id, q, now);

    ReportPullRequests => |r, c, (), q, now| r.report_pull_requests(c, q, now);
    ListEvents => |r, c, (), q, _now| r.list_events(c, q);

    WhoAmI => |r, c, (), _, _now| r.who_am_i(c);
}

/// The calls of the contract that the local register does not answer,
/// and why: it has no transport, and it belongs to one person.
pub const NOT_LOCAL: &[&str] = &[
    // The transport's own: there is no service to ask after, and changes
    // are read with `changes_after`.
    port::Health::NAME,
    port::ChangeStream::NAME,
    // One person on one computer: there is nobody to let in, no token to
    // make, and nothing to export to.
    port::ListPeople::NAME,
    port::AddPerson::NAME,
    port::RemovePerson::NAME,
    port::ListDevices::NAME,
    port::CreateDevice::NAME,
    port::RevokeDevice::NAME,
    port::Export::NAME,
    // A local decision is moved to the team's register, not changed.
    port::ChangeDecisionType::NAME,
    // Nobody else reads a local decision, so nobody else decides it.
    port::DecideTogether::NAME,
    // An expectation is between two people, so it is never restricted to
    // one computer: these go to the team's service only.
    port::FileExpectation::NAME,
    port::ListExpectations::NAME,
    port::ReadExpectation::NAME,
    port::MoveExpectation::NAME,
    port::TraceExpectation::NAME,
    port::ListTeams::NAME,
    port::PutTeam::NAME,
    port::RemoveTeam::NAME,
    // A question is between two people too, and telling its threads the
    // answer is noted where the question lives: the team's service only.
    port::FileQuestion::NAME,
    port::ListQuestions::NAME,
    port::ReadQuestion::NAME,
    port::MoveQuestion::NAME,
    port::ClaimQuestionNotice::NAME,
    port::ReleaseQuestionNotice::NAME,
    // The roadmap is the team's shared plan: its epics and categories are
    // never restricted to one computer, so these go to the team's service
    // only.
    port::ReadRoadmap::NAME,
    port::ReadEpic::NAME,
    port::CreateEpic::NAME,
    port::UpdateEpic::NAME,
    port::JoinEpic::NAME,
    port::LeaveEpic::NAME,
    port::PutCategory::NAME,
    port::RemoveCategory::NAME,
    port::ReportEpicIssues::NAME,
    port::ReportEpicItems::NAME,
    // The automatic grouping changes the team's roadmap, and its runs are
    // handed out by the team's service: one for the whole team.
    port::ClaimGrouping::NAME,
    port::CompleteGrouping::NAME,
    port::FailGrouping::NAME,
    // Runs of roadmap jobs ("What's left?") are about the team's roadmap,
    // and the team's service hands them to a computer of whoever asked.
    port::AskRoadmapRun::NAME,
    port::ListRoadmapRuns::NAME,
    port::ReadRoadmapRun::NAME,
    port::ClaimRoadmapRun::NAME,
    port::CompleteRoadmapRun::NAME,
    port::FailRoadmapRun::NAME,
    port::StopRoadmapRun::NAME,
    port::ReadQaCoverage::NAME,
    // The feed is what other tools of the team's read of the team's
    // register. A local register has none: nothing of it may reach
    // another tool.
    port::ReadFeed::NAME,
    // Slack nudges are sent by the team's service, about expectations and
    // questions, which live only there.
    port::ReadNudgeSettings::NAME,
    port::PutNudgeSettings::NAME,
    // The team's Google client is set once on the team's service, which
    // hands it out. This computer's register holds none.
    port::ReadGoogleClient::NAME,
    // A meeting's drafts are its owner's alone, and they live in the
    // team's service so that the owner can confirm them from any device:
    // there are none on this computer's register.
    port::FileMeeting::NAME,
    port::ListMeetings::NAME,
    port::ReadMeeting::NAME,
    port::EditMeetingDraft::NAME,
    port::ConfirmMeetingDraft::NAME,
    port::DiscardMeetingDraft::NAME,
];

/// The local register on this computer.
#[derive(Debug, Clone)]
pub struct LocalRegister {
    register: Arc<Register>,
    caller: Caller,
    /// Woken after every call made through this handle, so that whoever
    /// follows the register's changes looks at once.
    changed: Arc<Notify>,
}

fn unavailable(what: impl std::fmt::Display) -> ApiError {
    ApiError::new(
        ErrorCode::Unavailable,
        format!("The local register on this computer could not answer: {what}."),
    )
}

impl LocalRegister {
    /// Opens the local register in the SQLite file at `path`,
    /// creating the file (readable by its owner only) when it is not
    /// there. Every call is made as `login`, on a device of `kind`.
    pub fn open(path: &Path, login: Login, kind: DeviceKind) -> Result<Self, StoreError> {
        Self::over(SqliteStore::open(path)?, login, kind)
    }

    /// A local register in memory, gone when it is dropped. For
    /// tests.
    pub fn in_memory(login: Login, kind: DeviceKind) -> Result<Self, StoreError> {
        Self::over(SqliteStore::in_memory()?, login, kind)
    }

    fn over(store: SqliteStore, login: Login, kind: DeviceKind) -> Result<Self, StoreError> {
        let register = Register::new(store, StoreKind::Local)?;
        let device = DeviceId::parse(THIS_COMPUTER).map_err(|error| StoreError::Open {
            path: THIS_COMPUTER.to_owned(),
            source: Box::new(error),
        })?;
        Ok(Self {
            register: Arc::new(register),
            caller: Caller::on_device(login, device, "This computer").with_kind(kind),
            changed: Arc::new(Notify::new()),
        })
    }

    /// The person the register acts as.
    pub fn login(&self) -> &Login {
        &self.caller.login
    }

    /// The kind of device it acts as.
    pub fn kind(&self) -> DeviceKind {
        self.caller.kind
    }

    /// Runs something on the engine, off the async runtime.
    async fn run<T: Send + 'static>(
        &self,
        step: impl FnOnce(&Register, &Caller) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let register = self.register.clone();
        let caller = self.caller.clone();
        let result = tokio::task::spawn_blocking(move || step(&register, &caller))
            .await
            .map_err(|error| unavailable(format!("the call did not finish ({error})")))?;
        self.changed.notify_waiters();
        result
    }

    /// Makes the call `E` for the ids in `path`, as of `now`.
    pub async fn call<E: LocalCall>(
        &self,
        path: E::Path,
        request: E::Request,
        now: DateTime<Utc>,
    ) -> Result<E::Response, ApiError> {
        self.run(move |register, caller| E::run(register, caller, path, request, now))
            .await
    }

    /// The changes numbered after `seq` that this person may be told of,
    /// oldest first, at most `limit`, and the number of the last change
    /// read (which may be one they are not told of). Changes made by
    /// another program on the same file are among them.
    pub async fn changes_after(
        &self,
        seq: u64,
        limit: u32,
    ) -> Result<(Vec<ChangeEvent>, u64), ApiError> {
        self.run(move |register, caller| {
            let changes = register.changes_after(seq, limit)?;
            let last = changes.last().map_or(seq, |change| change.seq());
            let visible = changes
                .into_iter()
                .filter(|change| change.visible_to(&caller.login))
                .map(|change| change.event)
                .collect();
            Ok((visible, last))
        })
        .await
    }

    /// The number of the newest change; zero when nothing has happened.
    pub async fn latest_seq(&self) -> Result<u64, ApiError> {
        self.run(|register, _| register.latest_seq()).await
    }

    /// The periodic step: deferred decisions whose date has come are
    /// brought back, and levels are worked out again. Whoever keeps the
    /// register open for long runs it about once a minute.
    pub async fn tick(&self, now: DateTime<Utc>) -> Result<TickReport, ApiError> {
        self.run(move |register, _| register.tick(now)).await
    }

    /// The engine itself, for a test that has to act on the register in a
    /// way no call of the contract offers: grading as another computer.
    #[cfg(any(test, feature = "testing"))]
    pub fn register(&self) -> &Arc<Register> {
        &self.register
    }

    /// Resolves after the next call made through this handle or a clone
    /// of it.
    pub(crate) async fn changed(&self) {
        self.changed.notified().await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use decisions_core::api::{
        DeferRequest, Empty, FileDecisionRequest, FindDecisionsQuery, RecordOutcomeRequest,
    };
    use decisions_core::ids::DecisionId;
    use decisions_core::outcome::Answer;
    use decisions_core::port::ENDPOINTS;
    use decisions_core::status::DeferUntil;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::fixtures::{at, filing_for, kept_local, key, login};

    #[test]
    fn should_answer_every_call_of_the_contract_or_say_why_not() {
        let mut seen = HashSet::new();
        for name in LOCAL_CALLS.iter().chain(NOT_LOCAL) {
            assert!(seen.insert(*name), "{name} is listed twice");
        }
        for endpoint in ENDPOINTS {
            assert!(
                seen.contains(endpoint.name),
                "{} is neither answered by the local register nor listed as not local",
                endpoint.name
            );
        }
        assert_eq!(seen.len(), ENDPOINTS.len());
    }

    #[tokio::test]
    async fn should_keep_a_local_decision_in_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("local.sqlite3");
        let filed = {
            let local = LocalRegister::open(&path, login("sam"), DeviceKind::Person).unwrap();
            assert_eq!(local.login(), &login("sam"));
            local
                .call::<port::FileDecision>(
                    (),
                    FileDecisionRequest {
                        key: key("first"),
                        filing: kept_local(filing_for("sam")),
                        thread: None,
                        moved: None,
                    },
                    at(0),
                )
                .await
                .unwrap()
        };
        assert_eq!(filed.decision.decision.id, DecisionId::local(1));
        assert!(!filed.already_existed);

        // Opened again, as another program would: it is still there.
        let local = LocalRegister::open(&path, login("sam"), DeviceKind::Person).unwrap();
        let found = local
            .call::<port::FindDecisions>(
                (),
                FindDecisionsQuery {
                    text: "host".to_owned(),
                    ..FindDecisionsQuery::default()
                },
                at(1),
            )
            .await
            .unwrap();
        assert_eq!(found.decisions.len(), 1);
        let me = local
            .call::<port::WhoAmI>((), Empty {}, at(1))
            .await
            .unwrap();
        assert_eq!(me.login, login("sam"));
        assert_eq!(me.device, None);

        // A team filing is refused: it belongs in the service.
        let error = local
            .call::<port::FileDecision>(
                (),
                FileDecisionRequest {
                    key: key("second"),
                    filing: filing_for("sam"),
                    thread: None,
                    moved: None,
                },
                at(2),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidInput);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn should_create_its_file_for_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("local.sqlite3");
        let _local = LocalRegister::open(&path, login("sam"), DeviceKind::Person).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[tokio::test]
    async fn should_refuse_an_agent_what_the_table_denies_on_this_computer_too() {
        let local = LocalRegister::in_memory(login("sam"), DeviceKind::Agent).unwrap();
        assert_eq!(local.kind(), DeviceKind::Agent);
        let filed = local
            .call::<port::FileDecision>(
                (),
                FileDecisionRequest {
                    key: key("first"),
                    filing: kept_local(filing_for("sam")),
                    thread: None,
                    moved: None,
                },
                at(0),
            )
            .await
            .unwrap()
            .decision
            .decision;
        // An answer needs its person's own words (core's
        // `Decision::record_outcome_by_agent`).
        let error = local
            .call::<port::RecordOutcome>(
                filed.id.clone(),
                RecordOutcomeRequest {
                    expected_version: filed.version,
                    answer: Answer::option("A".parse().unwrap()),
                    note: None,
                    person_said: None,
                    thread: None,
                    trusted_grading: false,
                },
                at(1),
            )
            .await
            .map(drop)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert_eq!(error.problems[0].field, "personSaid");
        let error = local
            .call::<port::Defer>(
                filed.id.clone(),
                DeferRequest {
                    expected_version: filed.version,
                    until: DeferUntil::Event {
                        name: "the release".to_owned(),
                    },
                },
                at(1),
            )
            .await
            .map(drop)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::NotAllowed);
        assert!(error.message.starts_with("An agent's token cannot"));
    }

    #[tokio::test]
    async fn should_see_the_changes_another_program_makes_to_the_same_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("local.sqlite3");
        let app = LocalRegister::open(&path, login("sam"), DeviceKind::Person).unwrap();
        assert_eq!(app.latest_seq().await.unwrap(), 0);
        // The tool, in another process, files into the same file.
        let tool = LocalRegister::open(&path, login("sam"), DeviceKind::Agent).unwrap();
        tool.call::<port::FileDecision>(
            (),
            FileDecisionRequest {
                key: key("from-the-tool"),
                filing: kept_local(filing_for("sam")),
                thread: None,
                moved: None,
            },
            at(0),
        )
        .await
        .unwrap();
        let (changes, last) = app.changes_after(0, 100).await.unwrap();
        assert!(!changes.is_empty());
        assert_eq!(last, app.latest_seq().await.unwrap());
        assert!(matches!(
            &changes[0],
            ChangeEvent::Decision { decision, .. } if decision == &DecisionId::local(1)
        ));
        let (none, same) = app.changes_after(last, 100).await.unwrap();
        assert!(none.is_empty());
        assert_eq!(same, last);
    }
}
