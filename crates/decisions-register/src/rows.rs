//! Rows: reading and writing each table. Nothing here knows a rule; the
//! engine decides what to write and these functions write it.

use std::collections::BTreeMap;

use chrono::{DateTime, SecondsFormat, Utc};
use decisions_core::action::{Action, ActionState};
use decisions_core::api::{
    ChangeEvent, ChangeKind, Device, DeviceKind, EpicImport, GradingRecord, ListEventsQuery,
    ListRoadmapRunsQuery, LogEntry, Person, ScopeKind,
};
use decisions_core::decision::{Actor, Decision, Visibility};
use decisions_core::event::Event;
use decisions_core::expectation::{Expectation, Team};
use decisions_core::grading::Grading;
use decisions_core::ids::{
    ActionId, CategoryName, DecisionId, DeviceId, DraftId, EpicId, EventId, ExpectationId,
    GroupingRunId, IdempotencyKey, JobId, Login, MeetingId, QuestionId, Repo, RoadmapRunId,
    TeamName, ThreadId,
};
use decisions_core::inbox::{DraftState, InboxDraft};
use decisions_core::job::{GradingJob, JobState};
use decisions_core::meeting::Meeting;
use decisions_core::nudge::{NudgeRecord, NudgeSettings};
use decisions_core::question::Question;
use decisions_core::roadmap::runs::{EpicQaRecord, RoadmapRun, RunKind, RunScope};
use decisions_core::roadmap::{Category, Epic, GroupingRun, IssueRef};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::fail::{Fail, Run};
use crate::{Caller, Change, text};

/// A time as it is stored: fixed-width UTC to the nanosecond, so the text
/// sorts as the time does and reads back as exactly the time written.
pub(crate) fn ts(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

pub(crate) fn parse_ts(text: &str) -> Run<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .map(|time| time.with_timezone(&Utc))
        .map_err(|_| Fail::Corrupt(format!("the stored time \"{text}\"")))
}

fn parse_opt_ts(text: Option<String>) -> Run<Option<DateTime<Utc>>> {
    text.as_deref().map(parse_ts).transpose()
}

/// A count or number as SQLite holds it.
pub(crate) fn int(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

pub(crate) fn uint(number: i64) -> u64 {
    u64::try_from(number).unwrap_or(0)
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> Run<String> {
    serde_json::to_string(value).map_err(|error| Fail::Corrupt(error.to_string()))
}

pub(crate) fn from_json<T: DeserializeOwned>(json: &str, what: &str) -> Run<T> {
    serde_json::from_str(json).map_err(|error| Fail::Corrupt(format!("{what} ({error})")))
}

/// The JSON name of a plain enum value, such as `needsYou`.
pub(crate) fn key_of<T: Serialize>(value: &T) -> Run<String> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(key)) => Ok(key),
        _ => Err(Fail::Corrupt("a value with no plain name".to_owned())),
    }
}

/// The plain enum value with this JSON name.
pub(crate) fn from_key<T: DeserializeOwned>(key: &str, what: &str) -> Run<T> {
    serde_json::from_value(serde_json::Value::String(key.to_owned()))
        .map_err(|_| Fail::Corrupt(format!("the {what} \"{key}\"")))
}

fn parsed<T>(result: Result<T, decisions_core::ids::IdError>) -> Run<T> {
    result.map_err(|error| Fail::Corrupt(error.to_string()))
}

/// The tables that number their own rows.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Numbered {
    Decisions,
    Gradings,
    Actions,
    Jobs,
    Drafts,
    Devices,
    Expectations,
    Questions,
    Epics,
    GroupingRuns,
    Meetings,
    RoadmapRuns,
}

/// The number the next row of a table gets. Rows are never removed from
/// these tables, so it is one more than the highest in use.
pub(crate) fn next_number(conn: &Connection, table: Numbered) -> Run<u64> {
    let sql = match table {
        Numbered::Decisions => "SELECT COALESCE(MAX(number), 0) + 1 FROM decisions",
        Numbered::Gradings => "SELECT COALESCE(MAX(number), 0) + 1 FROM gradings",
        Numbered::Actions => "SELECT COALESCE(MAX(number), 0) + 1 FROM actions",
        Numbered::Jobs => "SELECT COALESCE(MAX(number), 0) + 1 FROM jobs",
        Numbered::Drafts => "SELECT COALESCE(MAX(number), 0) + 1 FROM drafts",
        Numbered::Devices => "SELECT COALESCE(MAX(number), 0) + 1 FROM devices",
        Numbered::Expectations => "SELECT COALESCE(MAX(number), 0) + 1 FROM expectations",
        Numbered::Questions => "SELECT COALESCE(MAX(number), 0) + 1 FROM questions",
        Numbered::Epics => "SELECT COALESCE(MAX(number), 0) + 1 FROM epics",
        Numbered::GroupingRuns => "SELECT COALESCE(MAX(number), 0) + 1 FROM grouping_runs",
        Numbered::Meetings => "SELECT COALESCE(MAX(number), 0) + 1 FROM meetings",
        Numbered::RoadmapRuns => "SELECT COALESCE(MAX(number), 0) + 1 FROM roadmap_runs",
    };
    let next: i64 = conn.query_row(sql, [], |row| row.get(0))?;
    Ok(uint(next))
}

// ---------------------------------------------------------------- decisions

/// Every decision, in the order they were filed.
pub(crate) fn load_decisions(conn: &Connection) -> Run<Vec<Decision>> {
    let mut statement = conn.prepare_cached("SELECT record FROM decisions ORDER BY number")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "a decision"))
        .collect()
}

/// Writes a decision: its record, the columns lists use, and its text for
/// search.
pub(crate) fn save_decision(conn: &Connection, decision: &Decision) -> Run<()> {
    let number = int(decision.id.number());
    conn.prepare_cached(
        "INSERT INTO decisions
             (number, id, decider, filer, status, project, area, question, visibility,
              version, due_at, created_at, updated_at, record, readers)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT (number) DO UPDATE SET
             decider = excluded.decider, filer = excluded.filer, status = excluded.status,
             project = excluded.project, area = excluded.area, question = excluded.question,
             visibility = excluded.visibility, version = excluded.version,
             due_at = excluded.due_at, updated_at = excluded.updated_at,
             record = excluded.record, readers = excluded.readers",
    )?
    .execute(params![
        number,
        decision.id.key(),
        decision.decider.as_str(),
        decision.filed_by.login.as_str(),
        decision.status.kind().key(),
        decision.project.as_ref().map(Repo::as_str),
        decision.area,
        decision.question,
        key_of(&decision.visibility)?,
        int(decision.version),
        decision.due_at.map(ts),
        ts(decision.created_at),
        ts(decision.updated_at),
        to_json(decision)?,
        match &decision.together {
            Some(_) => Some(to_json(&decision.named_readers())?),
            None => None,
        },
    ])?;
    let [question, why, options, outcome] = text::searchable(decision);
    conn.prepare_cached("DELETE FROM decisions_fts WHERE rowid = ?1")?
        .execute([number])?;
    conn.prepare_cached(
        "INSERT INTO decisions_fts (rowid, question, why, options, outcome)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![number, question, why, options, outcome])?;
    Ok(())
}

/// The numbers of the decisions whose text matches an FTS5 query, best
/// match first. The question weighs most.
pub(crate) fn search(conn: &Connection, query: &str) -> Run<Vec<u64>> {
    let mut statement = conn.prepare_cached(
        "SELECT rowid FROM decisions_fts WHERE decisions_fts MATCH ?1
         ORDER BY bm25(decisions_fts, 8.0, 4.0, 2.0, 2.0), rowid",
    )?;
    let numbers: Vec<i64> = statement
        .query_map([query], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(numbers.into_iter().map(uint).collect())
}

// ----------------------------------------------------------------- gradings

/// Keeps a grading and makes it its decision's latest. Earlier ones stay.
pub(crate) fn insert_grading(
    conn: &Connection,
    decision: &DecisionId,
    grading: &Grading,
) -> Run<()> {
    let number = int(next_number(conn, Numbered::Gradings)?);
    conn.execute(
        "INSERT INTO gradings (number, decision, graded_at, record) VALUES (?1, ?2, ?3, ?4)",
        params![
            number,
            decision.key(),
            ts(grading.graded_at),
            to_json(grading)?
        ],
    )?;
    conn.execute(
        "UPDATE decisions SET latest_grading = ?1 WHERE id = ?2",
        params![number, decision.key()],
    )?;
    Ok(())
}

/// Every grading ever received, oldest first.
pub(crate) fn all_gradings(conn: &Connection) -> Run<Vec<GradingRecord>> {
    let mut statement = conn.prepare("SELECT decision, record FROM gradings ORDER BY number")?;
    let rows: Vec<(String, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.iter()
        .map(|(decision, record)| {
            Ok(GradingRecord {
                decision: parsed(DecisionId::parse(decision))?,
                grading: from_json(record, "a grading")?,
            })
        })
        .collect()
}

/// How many gradings a decision has received, and the number of the one
/// its row points at as the latest.
#[cfg(test)]
pub(crate) fn grading_numbers(conn: &Connection, decision: &DecisionId) -> Run<(u64, Option<u64>)> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM gradings WHERE decision = ?1",
        [decision.key()],
        |row| row.get(0),
    )?;
    let latest: Option<i64> = conn.query_row(
        "SELECT latest_grading FROM decisions WHERE id = ?1",
        [decision.key()],
        |row| row.get(0),
    )?;
    Ok((uint(count), latest.map(uint)))
}

// --------------------------------------------------------- actions and jobs

/// A piece of work a computer takes: an action or a grading job. The two
/// tables have the same columns.
pub(crate) trait Work: Serialize + DeserializeOwned {
    const INSERT: &'static str;
    const UPDATE: &'static str;
    const BY_ID: &'static str;
    const OF_DECISION: &'static str;
    const FOR_PERSON: &'static str;
    const ALL: &'static str;
    const NAME: &'static str;

    fn id(&self) -> &str;
    fn decision(&self) -> &DecisionId;
    fn run_by(&self) -> &Login;
    fn state(&self) -> &'static str;
}

impl Work for Action {
    const INSERT: &'static str = "INSERT INTO actions (number, id, decision, run_by, state, record) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    const UPDATE: &'static str = "UPDATE actions SET state = ?2, record = ?3 WHERE id = ?1";
    const BY_ID: &'static str = "SELECT record FROM actions WHERE id = ?1";
    const OF_DECISION: &'static str =
        "SELECT record FROM actions WHERE decision = ?1 ORDER BY number";
    const FOR_PERSON: &'static str = "SELECT record FROM actions WHERE run_by = ?1 ORDER BY number";
    const ALL: &'static str = "SELECT record FROM actions ORDER BY number";
    const NAME: &'static str = "an action";

    fn id(&self) -> &str {
        self.id.as_str()
    }

    fn decision(&self) -> &DecisionId {
        &self.decision
    }

    fn run_by(&self) -> &Login {
        &self.run_by
    }

    fn state(&self) -> &'static str {
        match self.state {
            ActionState::AwaitingConfirmation => "awaitingConfirmation",
            ActionState::Planned => "planned",
            ActionState::Claimed { .. } => "claimed",
            ActionState::Done { .. } => "done",
            ActionState::Failed { .. } => "failed",
        }
    }
}

impl Work for GradingJob {
    const INSERT: &'static str = "INSERT INTO jobs (number, id, decision, run_by, state, record) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    const UPDATE: &'static str = "UPDATE jobs SET state = ?2, record = ?3 WHERE id = ?1";
    const BY_ID: &'static str = "SELECT record FROM jobs WHERE id = ?1";
    const OF_DECISION: &'static str = "SELECT record FROM jobs WHERE decision = ?1 ORDER BY number";
    const FOR_PERSON: &'static str = "SELECT record FROM jobs WHERE run_by = ?1 ORDER BY number";
    const ALL: &'static str = "SELECT record FROM jobs ORDER BY number";
    const NAME: &'static str = "a grading job";

    fn id(&self) -> &str {
        self.id.as_str()
    }

    fn decision(&self) -> &DecisionId {
        &self.decision
    }

    fn run_by(&self) -> &Login {
        &self.run_by
    }

    fn state(&self) -> &'static str {
        match self.state {
            JobState::Queued => "queued",
            JobState::Claimed { .. } => "claimed",
            JobState::Done { .. } => "done",
            JobState::Failed { .. } => "failed",
            JobState::Cancelled { .. } => "cancelled",
        }
    }
}

pub(crate) fn insert_work<W: Work>(conn: &Connection, number: u64, work: &W) -> Run<()> {
    conn.prepare_cached(W::INSERT)?.execute(params![
        int(number),
        work.id(),
        work.decision().key(),
        work.run_by().as_str(),
        work.state(),
        to_json(work)?,
    ])?;
    Ok(())
}

pub(crate) fn update_work<W: Work>(conn: &Connection, work: &W) -> Run<()> {
    conn.prepare_cached(W::UPDATE)?
        .execute(params![work.id(), work.state(), to_json(work)?])?;
    Ok(())
}

/// Forgets an action that will never run.
pub(crate) fn delete_action(conn: &Connection, id: &ActionId) -> Run<()> {
    conn.execute("DELETE FROM actions WHERE id = ?1", [id.as_str()])?;
    Ok(())
}

fn work_rows<W: Work>(conn: &Connection, sql: &str, arg: Option<&str>) -> Run<Vec<W>> {
    let mut statement = conn.prepare_cached(sql)?;
    let records: Vec<String> = match arg {
        Some(arg) => statement
            .query_map([arg], |row| row.get(0))?
            .collect::<Result<_, _>>()?,
        None => statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?,
    };
    records
        .iter()
        .map(|record| from_json(record, W::NAME))
        .collect()
}

pub(crate) fn work_by_id<W: Work>(conn: &Connection, id: &str) -> Run<Option<W>> {
    Ok(work_rows(conn, W::BY_ID, Some(id))?.into_iter().next())
}

/// The work of one decision, oldest first.
pub(crate) fn work_of<W: Work>(conn: &Connection, decision: &DecisionId) -> Run<Vec<W>> {
    work_rows(conn, W::OF_DECISION, Some(&decision.key()))
}

/// The work that is for one person's computers, oldest first.
pub(crate) fn work_for<W: Work>(conn: &Connection, login: &Login) -> Run<Vec<W>> {
    work_rows(conn, W::FOR_PERSON, Some(login.as_str()))
}

pub(crate) fn all_work<W: Work>(conn: &Connection) -> Run<Vec<W>> {
    work_rows(conn, W::ALL, None)
}

pub(crate) fn action(conn: &Connection, id: &ActionId) -> Run<Action> {
    work_by_id(conn, id.as_str())?.ok_or_else(|| Fail::not_found(format!("action {id}")))
}

pub(crate) fn job(conn: &Connection, id: &JobId) -> Run<GradingJob> {
    work_by_id(conn, id.as_str())?.ok_or_else(|| Fail::not_found(format!("grading job {id}")))
}

// ------------------------------------------------------------------- events

/// One row of the events table, about to be written.
pub(crate) struct NewEvent<'a> {
    pub(crate) seq: u64,
    pub(crate) at: DateTime<Utc>,
    pub(crate) decision: Option<&'a DecisionId>,
    pub(crate) draft: Option<&'a DraftId>,
    pub(crate) expectation: Option<&'a ExpectationId>,
    pub(crate) question: Option<&'a QuestionId>,
    /// True for a change to the roadmap.
    pub(crate) roadmap: bool,
    /// The epic a change to the roadmap is about, when it is about one
    /// epic only.
    pub(crate) epic: Option<&'a EpicId>,
    /// The meeting a change is about.
    pub(crate) meeting: Option<&'a MeetingId>,
    /// The run of a roadmap job a change is about.
    pub(crate) roadmap_run: Option<&'a RoadmapRunId>,
    /// True for one made while its decision was restricted: the line stays
    /// with its readers when the decision is shown to the whole team.
    pub(crate) restricted: bool,
    /// True for one that everybody is told, whoever may read the decision
    /// now: it is no longer there for some of them.
    pub(crate) everyone: bool,
    pub(crate) only_for: Option<&'a Login>,
    pub(crate) version: Option<u64>,
    pub(crate) change: Option<ChangeKind>,
    /// The line of history, when the change is one.
    pub(crate) event: Option<&'a Event>,
}

/// The highest change number in use; zero when nothing has happened yet.
pub(crate) fn max_seq(conn: &Connection) -> Run<u64> {
    let seq: i64 = conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| {
        row.get(0)
    })?;
    Ok(uint(seq))
}

pub(crate) fn insert_event(conn: &Connection, new: &NewEvent<'_>) -> Run<()> {
    let change = new.change.as_ref().map(key_of).transpose()?;
    let kind = new.event.map(|event| key_of(&event.kind)).transpose()?;
    let detail = new
        .event
        .and_then(|event| event.detail.as_ref())
        .map(to_json)
        .transpose()?;
    conn.prepare_cached(
        "INSERT INTO events
             (seq, at, decision, draft, only_for, version, change, id, kind, who, thread,
              summary, detail, expectation, question, roadmap, epic, meeting, roadmap_run,
              restricted, everyone)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20, ?21)",
    )?
    .execute(params![
        int(new.seq),
        ts(new.at),
        new.decision.map(DecisionId::key),
        new.draft.map(DraftId::as_str),
        new.only_for.map(Login::as_str),
        new.version.map(int),
        change,
        new.event.map(|event| event.id.as_str()),
        kind,
        new.event.map(|event| event.who.login.as_str()),
        new.event
            .and_then(|event| event.who.thread.as_ref())
            .map(ThreadId::as_str),
        new.event.map(|event| event.summary.as_str()),
        detail,
        new.expectation.map(ExpectationId::as_str),
        new.question.map(QuestionId::as_str),
        new.roadmap.then_some(1_i64),
        new.epic.map(EpicId::as_str),
        new.meeting.map(MeetingId::as_str),
        new.roadmap_run.map(RoadmapRunId::as_str),
        new.restricted.then_some(1_i64),
        new.everyone.then_some(1_i64),
    ])?;
    Ok(())
}

/// Takes the epic off a change to the roadmap: the change turned out to
/// be about more than that one epic.
pub(crate) fn clear_event_epic(conn: &Connection, seq: u64) -> Run<()> {
    conn.execute("UPDATE events SET epic = NULL WHERE seq = ?1", [int(seq)])?;
    Ok(())
}

/// The changes numbered after `seq`, oldest first, at most `limit`.
pub(crate) fn changes_after(conn: &Connection, seq: u64, limit: u32) -> Run<Vec<Change>> {
    type Raw = (
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
        // The decision's type now, its decider, its filer, and everyone who
        // reads it by name when there are more.
        Option<(String, String, String, Option<String>)>,
    );
    let mut statement = conn.prepare_cached(
        "SELECT e.seq, e.at, e.decision, e.draft, e.only_for, e.version, e.change,
                e.expectation, e.question, e.roadmap, e.epic, e.meeting, e.roadmap_run,
                CASE WHEN e.everyone IS NULL THEN d.visibility ELSE 'team' END,
                d.decider, d.filer, d.readers
         FROM events e LEFT JOIN decisions d ON d.id = e.decision
         WHERE e.seq > ?1 ORDER BY e.seq LIMIT ?2",
    )?;
    let rows: Vec<Raw> = statement
        .query_map(params![int(seq), i64::from(limit)], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
                row.get(12)?,
                match row.get::<_, Option<String>>(13)? {
                    Some(visibility) => {
                        Some((visibility, row.get(14)?, row.get(15)?, row.get(16)?))
                    }
                    None => None,
                },
            ))
        })?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(
            |(
                seq,
                at,
                decision,
                draft,
                only_for,
                version,
                change,
                expectation,
                question,
                roadmap,
                epic,
                meeting,
                roadmap_run,
                kept,
            )| {
                let seq = uint(seq);
                let at = parse_ts(&at)?;
                let mut restricted_to = None;
                let only_for = only_for
                    .map(|login| parsed(Login::parse(&login)))
                    .transpose()?;
                if let Some(run) = roadmap_run {
                    return Ok(Change {
                        event: ChangeEvent::RoadmapRun {
                            seq,
                            at,
                            run: parsed(RoadmapRunId::parse(&run))?,
                        },
                        only_for,
                        restricted_to: None,
                    });
                }
                if let Some(meeting) = meeting {
                    return Ok(Change {
                        event: ChangeEvent::Meeting {
                            seq,
                            at,
                            meeting: parsed(MeetingId::parse(&meeting))?,
                        },
                        only_for,
                        restricted_to: None,
                    });
                }
                if let Some(expectation) = expectation {
                    return Ok(Change {
                        event: ChangeEvent::Expectation {
                            seq,
                            at,
                            expectation: parsed(ExpectationId::parse(&expectation))?,
                            version: uint(version.unwrap_or(0)),
                        },
                        only_for,
                        restricted_to: None,
                    });
                }
                if let Some(question) = question {
                    return Ok(Change {
                        event: ChangeEvent::Question {
                            seq,
                            at,
                            question: parsed(QuestionId::parse(&question))?,
                            version: uint(version.unwrap_or(0)),
                        },
                        only_for,
                        restricted_to: None,
                    });
                }
                if roadmap.is_some() {
                    return Ok(Change {
                        event: ChangeEvent::Roadmap {
                            seq,
                            at,
                            epic: epic.map(|id| parsed(EpicId::parse(&id))).transpose()?,
                        },
                        only_for,
                        restricted_to: None,
                    });
                }
                let event = match (decision, draft) {
                    (_, Some(draft)) => ChangeEvent::Inbox {
                        seq,
                        at,
                        draft: parsed(DraftId::parse(&draft))?,
                    },
                    (Some(decision), None) => {
                        let Some((visibility, decider, filer, readers)) = kept else {
                            return Err(Fail::Corrupt(format!(
                                "change {seq}, whose decision is not there"
                            )));
                        };
                        let visibility: Visibility = from_key(&visibility, "a visibility")?;
                        if visibility == Visibility::Restricted {
                            restricted_to = Some(match readers {
                                Some(readers) => from_json(&readers, "a decision's readers")?,
                                None => vec![
                                    parsed(Login::parse(&decider))?,
                                    parsed(Login::parse(&filer))?,
                                ],
                            });
                        }
                        ChangeEvent::Decision {
                            seq,
                            at,
                            decision: parsed(DecisionId::parse(&decision))?.typed(visibility),
                            version: uint(version.unwrap_or(0)),
                            change: from_key(change.as_deref().unwrap_or(""), "kind of change")?,
                        }
                    }
                    (None, None) => {
                        return Err(Fail::Corrupt(format!("change {seq}, which names nothing")));
                    }
                };
                Ok(Change {
                    event,
                    only_for,
                    restricted_to,
                })
            },
        )
        .collect()
}

/// The columns [`event_from`] reads, of `events e JOIN decisions d`.
const EVENT_COLUMNS: &str =
    "e.seq, e.id, e.decision, e.who, e.thread, e.at, e.kind, e.summary, e.detail, d.visibility";

fn event_from(row: &Row<'_>) -> rusqlite::Result<RawEvent> {
    Ok(RawEvent {
        seq: row.get(0)?,
        id: row.get(1)?,
        decision: row.get(2)?,
        who: row.get(3)?,
        thread: row.get(4)?,
        at: row.get(5)?,
        kind: row.get(6)?,
        summary: row.get(7)?,
        detail: row.get(8)?,
        visibility: row.get(9)?,
    })
}

struct RawEvent {
    seq: i64,
    id: String,
    decision: String,
    who: String,
    thread: Option<String>,
    at: String,
    kind: String,
    summary: String,
    detail: Option<String>,
    /// The type its decision has now, which says how its id is written.
    visibility: String,
}

impl RawEvent {
    fn into_event(self) -> Run<(u64, Event)> {
        let event = Event {
            id: parsed(EventId::parse(&self.id))?,
            decision: parsed(DecisionId::parse(&self.decision))?
                .typed(from_key(&self.visibility, "a visibility")?),
            who: Actor {
                login: parsed(Login::parse(&self.who))?,
                thread: self
                    .thread
                    .map(|thread| parsed(ThreadId::parse(&thread)))
                    .transpose()?,
            },
            at: parse_ts(&self.at)?,
            kind: from_key(&self.kind, "kind of event")?,
            summary: self.summary,
            detail: self
                .detail
                .map(|detail| from_json(&detail, "an event's detail"))
                .transpose()?,
        };
        Ok((uint(self.seq), event))
    }
}

/// A page of the history `caller` may read, newest first: at most `limit`
/// lines numbered below `before`, each with its number and enough of its
/// decision to show it.
pub(crate) fn events(
    conn: &Connection,
    caller: &Caller,
    query: &ListEventsQuery,
    before: Option<u64>,
    limit: usize,
) -> Run<Vec<(u64, LogEntry)>> {
    let mut sql = format!(
        "SELECT {EVENT_COLUMNS}, d.question, d.project, d.area
         FROM events e JOIN decisions d ON d.id = e.decision
         WHERE e.kind IS NOT NULL"
    );
    let mut args: Vec<Value> = Vec::new();
    let mut clause = |sql: &mut String, condition: &str, value: Value| {
        args.push(value);
        sql.push_str(" AND ");
        sql.push_str(&condition.replace('?', &format!("?{}", args.len())));
    };
    // Core's `Decision::may_read`, as a condition: it has to come before the
    // limit, or a page would be short by the lines left out.
    // A line from when the decision was restricted stays with its readers.
    const FOR_ALL: &str = "(d.visibility <> 'restricted' AND e.restricted IS NULL)";
    if !caller.knows_restricted {
        sql.push_str(&format!(" AND {FOR_ALL}"));
    } else if !caller.dcg {
        clause(
            &mut sql,
            &format!(
                "({FOR_ALL} OR d.decider = ? OR d.filer = ?
                  OR EXISTS (SELECT 1 FROM json_each(d.readers) r
                             WHERE r.value = ? COLLATE NOCASE))"
            ),
            Value::Text(caller.login.to_string()),
        );
    }
    if let Some(before) = before {
        clause(&mut sql, "e.seq < ?", Value::Integer(int(before)));
    }
    if let Some(decision) = &query.decision {
        clause(&mut sql, "e.decision = ?", Value::Text(decision.key()));
    }
    if let Some(person) = &query.person {
        clause(&mut sql, "e.who = ?", Value::Text(person.to_string()));
    }
    if let Some(project) = &query.project {
        clause(&mut sql, "d.project = ?", Value::Text(project.to_string()));
    }
    if let Some(kind) = &query.kind {
        clause(&mut sql, "e.kind = ?", Value::Text(key_of(kind)?));
    }
    if let Some(from) = query.from {
        clause(&mut sql, "e.at >= ?", Value::Text(ts(from)));
    }
    if let Some(to) = query.to {
        clause(&mut sql, "e.at < ?", Value::Text(ts(to)));
    }
    for word in text::like_patterns(query.text.as_deref().unwrap_or("")) {
        clause(
            &mut sql,
            "(e.summary LIKE ? ESCAPE '\\' OR d.question LIKE ? ESCAPE '\\')",
            Value::Text(word),
        );
    }
    args.push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));
    sql.push_str(&format!(" ORDER BY e.seq DESC LIMIT ?{}", args.len()));

    let mut statement = conn.prepare(&sql)?;
    let rows: Vec<(RawEvent, String, Option<String>, Option<String>)> = statement
        .query_map(params_from_iter(args.iter()), |row| {
            Ok((event_from(row)?, row.get(10)?, row.get(11)?, row.get(12)?))
        })?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|(raw, question, project, area)| {
            let (seq, event) = raw.into_event()?;
            let entry = LogEntry {
                event,
                question,
                project: project
                    .map(|project| parsed(Repo::parse(&project)))
                    .transpose()?,
                area,
            };
            Ok((seq, entry))
        })
        .collect()
}

/// The whole history, oldest first. Without `restricted`, the lines made
/// while their decision was a restricted one are left out.
pub(crate) fn all_events(conn: &Connection, restricted: bool) -> Run<Vec<Event>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {EVENT_COLUMNS} FROM events e JOIN decisions d ON d.id = e.decision
         WHERE e.kind IS NOT NULL AND (?1 OR e.restricted IS NULL) ORDER BY e.seq"
    ))?;
    let rows: Vec<RawEvent> = statement
        .query_map([restricted], event_from)?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|raw| raw.into_event().map(|(_, event)| event))
        .collect()
}

// ------------------------------------------------------------------- drafts

fn draft_state(draft: &InboxDraft) -> &'static str {
    match draft.state {
        DraftState::New => "new",
        DraftState::Confirmed { .. } => "confirmed",
        DraftState::Dismissed { .. } => "dismissed",
    }
}

pub(crate) fn insert_draft(conn: &Connection, number: u64, draft: &InboxDraft) -> Run<()> {
    conn.execute(
        "INSERT INTO drafts (number, id, owner, state, found_at, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            int(number),
            draft.id.as_str(),
            draft.owner.as_str(),
            draft_state(draft),
            ts(draft.found_at),
            to_json(draft)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn update_draft(conn: &Connection, draft: &InboxDraft) -> Run<()> {
    conn.execute(
        "UPDATE drafts SET state = ?2, record = ?3 WHERE id = ?1",
        params![draft.id.as_str(), draft_state(draft), to_json(draft)?],
    )?;
    Ok(())
}

pub(crate) fn draft(conn: &Connection, id: &DraftId) -> Run<Option<InboxDraft>> {
    let record: Option<String> = conn
        .query_row(
            "SELECT record FROM drafts WHERE id = ?1",
            [id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    record
        .map(|record| from_json(&record, "an inbox draft"))
        .transpose()
}

/// One person's drafts in a state, newest first: at most `limit` numbered
/// below `before`, each with its number.
pub(crate) fn drafts_of(
    conn: &Connection,
    owner: &Login,
    state: &str,
    before: Option<u64>,
    limit: usize,
) -> Run<Vec<(u64, InboxDraft)>> {
    let mut statement = conn.prepare_cached(
        "SELECT number, record FROM drafts
         WHERE owner = ?1 AND state = ?2 AND number < ?3
         ORDER BY number DESC LIMIT ?4",
    )?;
    let rows: Vec<(i64, String)> = statement
        .query_map(
            params![
                owner.as_str(),
                state,
                before.map_or(i64::MAX, int),
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<Result<_, _>>()?;
    rows.iter()
        .map(|(number, record)| Ok((uint(*number), from_json(record, "an inbox draft")?)))
        .collect()
}

pub(crate) fn all_drafts(conn: &Connection) -> Run<Vec<InboxDraft>> {
    let mut statement = conn.prepare("SELECT record FROM drafts ORDER BY number")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "an inbox draft"))
        .collect()
}

// ------------------------------------------------------------- expectations

/// Every expectation, in the order they were filed.
pub(crate) fn load_expectations(conn: &Connection) -> Run<Vec<Expectation>> {
    let mut statement = conn.prepare_cached("SELECT record FROM expectations ORDER BY number")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "an expectation"))
        .collect()
}

pub(crate) fn insert_expectation(
    conn: &Connection,
    number: u64,
    expectation: &Expectation,
) -> Run<()> {
    conn.execute(
        "INSERT INTO expectations (number, id, expected_by, answers, parent, updated_at, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            int(number),
            expectation.id.as_str(),
            expectation.expected_by.as_str(),
            expectation.expected_of.answers().as_str(),
            expectation.parent.as_ref().map(ExpectationId::as_str),
            ts(expectation.updated_at),
            to_json(expectation)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn update_expectation(conn: &Connection, expectation: &Expectation) -> Run<()> {
    conn.execute(
        "UPDATE expectations SET updated_at = ?2, record = ?3 WHERE id = ?1",
        params![
            expectation.id.as_str(),
            ts(expectation.updated_at),
            to_json(expectation)?
        ],
    )?;
    Ok(())
}

/// Every team, by name.
pub(crate) fn teams(conn: &Connection) -> Run<Vec<Team>> {
    let mut statement = conn.prepare_cached("SELECT record FROM teams ORDER BY name")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "a team"))
        .collect()
}

pub(crate) fn team(conn: &Connection, name: &TeamName) -> Run<Option<Team>> {
    let record: Option<String> = conn
        .query_row(
            "SELECT record FROM teams WHERE name = ?1",
            [name.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    record
        .map(|record| from_json(&record, "a team"))
        .transpose()
}

/// Stores a team, in place of the one of the same name when there is one.
pub(crate) fn put_team(conn: &Connection, team: &Team) -> Run<()> {
    conn.execute(
        "INSERT INTO teams (name, record) VALUES (?1, ?2)
         ON CONFLICT (name) DO UPDATE SET record = excluded.record",
        params![team.name.as_str(), to_json(team)?],
    )?;
    Ok(())
}

/// Removes a team. Answers whether there was one.
pub(crate) fn remove_team(conn: &Connection, name: &TeamName) -> Run<bool> {
    Ok(conn.execute("DELETE FROM teams WHERE name = ?1", [name.as_str()])? > 0)
}

// ---------------------------------------------------------------- questions

/// Every question, in the order they were asked.
pub(crate) fn load_questions(conn: &Connection) -> Run<Vec<Question>> {
    let mut statement = conn.prepare_cached("SELECT record FROM questions ORDER BY number")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "a question"))
        .collect()
}

pub(crate) fn insert_question(conn: &Connection, number: u64, question: &Question) -> Run<()> {
    conn.execute(
        "INSERT INTO questions (number, id, asked_by, answers, updated_at, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            int(number),
            question.id.as_str(),
            question.asked_by.as_str(),
            question.asked_of.answers().as_str(),
            ts(question.updated_at),
            to_json(question)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn update_question(conn: &Connection, question: &Question) -> Run<()> {
    conn.execute(
        "UPDATE questions SET updated_at = ?2, record = ?3 WHERE id = ?1",
        params![
            question.id.as_str(),
            ts(question.updated_at),
            to_json(question)?
        ],
    )?;
    Ok(())
}

// ------------------------------------------------------------------- nudges

/// A person's nudge settings, when they have set any.
pub(crate) fn nudge_settings(conn: &Connection, login: &Login) -> Run<Option<NudgeSettings>> {
    let record: Option<String> = conn
        .query_row(
            "SELECT record FROM nudge_settings WHERE login = ?1",
            [login.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    record
        .map(|record| from_json(&record, "nudge settings"))
        .transpose()
}

/// Everyone's nudge settings.
pub(crate) fn all_nudge_settings(conn: &Connection) -> Run<Vec<NudgeSettings>> {
    let mut statement = conn.prepare_cached("SELECT record FROM nudge_settings ORDER BY login")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "nudge settings"))
        .collect()
}

/// Stores a person's nudge settings, in place of the ones they had.
pub(crate) fn put_nudge_settings(conn: &Connection, settings: &NudgeSettings) -> Run<()> {
    conn.execute(
        "INSERT INTO nudge_settings (login, record) VALUES (?1, ?2)
         ON CONFLICT (login) DO UPDATE SET record = excluded.record",
        params![settings.login.as_str(), to_json(settings)?],
    )?;
    Ok(())
}

fn nudge_records(
    conn: &Connection,
    sql: &str,
    args: &[&dyn rusqlite::ToSql],
) -> Run<Vec<NudgeRecord>> {
    let mut statement = conn.prepare_cached(sql)?;
    let records: Vec<String> = statement
        .query_map(args, |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "a nudge"))
        .collect()
}

/// The nudges set out at or after `since`, oldest first.
pub(crate) fn nudges_since(conn: &Connection, since: DateTime<Utc>) -> Run<Vec<NudgeRecord>> {
    nudge_records(
        conn,
        "SELECT record FROM nudges WHERE claimed_at >= ?1 ORDER BY claimed_at, key",
        &[&ts(since)],
    )
}

/// The last `limit` nudges set out for `login`, newest first.
pub(crate) fn nudges_of(conn: &Connection, login: &Login, limit: usize) -> Run<Vec<NudgeRecord>> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    nudge_records(
        conn,
        "SELECT record FROM nudges WHERE login = ?1 ORDER BY claimed_at DESC, key DESC LIMIT ?2",
        &[&login.as_str(), &limit],
    )
}

/// The nudges still noted as being sent.
pub(crate) fn nudges_sending(conn: &Connection) -> Run<Vec<NudgeRecord>> {
    nudge_records(
        conn,
        "SELECT record FROM nudges WHERE json_extract(record, '$.state') = 'sending'
         ORDER BY claimed_at, key",
        &[],
    )
}

/// Every nudge, oldest first.
pub(crate) fn all_nudges(conn: &Connection) -> Run<Vec<NudgeRecord>> {
    nudge_records(
        conn,
        "SELECT record FROM nudges ORDER BY claimed_at, key",
        &[],
    )
}

/// One nudge, by its key.
pub(crate) fn nudge(conn: &Connection, key: &str) -> Run<Option<NudgeRecord>> {
    let record: Option<String> = conn
        .query_row("SELECT record FROM nudges WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    record
        .map(|record| from_json(&record, "a nudge"))
        .transpose()
}

/// Stores a nudge, in place of the one with its key.
pub(crate) fn put_nudge(conn: &Connection, record: &NudgeRecord) -> Run<()> {
    conn.execute(
        "INSERT INTO nudges (key, login, claimed_at, record) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (key) DO UPDATE SET
             login = excluded.login,
             claimed_at = excluded.claimed_at,
             record = excluded.record",
        params![
            record.key,
            record.to.as_str(),
            ts(record.claimed_at),
            to_json(record)?
        ],
    )?;
    Ok(())
}

/// Removes a nudge, as if it had never been set out.
pub(crate) fn delete_nudge(conn: &Connection, key: &str) -> Run<()> {
    conn.execute("DELETE FROM nudges WHERE key = ?1", [key])?;
    Ok(())
}

// ------------------------------------------------------------------ roadmap

/// An epic's GitHub issue as the `anchor` column holds it.
fn anchor_key(epic: &Epic) -> Option<String> {
    epic.anchor.as_ref().map(ToString::to_string)
}

/// Every epic, in the order they were made.
pub(crate) fn load_epics(conn: &Connection) -> Run<Vec<Epic>> {
    let mut statement = conn.prepare_cached("SELECT record FROM epics ORDER BY number")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "an epic"))
        .collect()
}

pub(crate) fn insert_epic(conn: &Connection, number: u64, epic: &Epic) -> Run<()> {
    conn.execute(
        "INSERT INTO epics (number, id, anchor, updated_at, record)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            int(number),
            epic.id.as_str(),
            anchor_key(epic),
            ts(epic.updated_at),
            to_json(epic)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn update_epic(conn: &Connection, epic: &Epic) -> Run<()> {
    conn.execute(
        "UPDATE epics SET anchor = ?2, updated_at = ?3, record = ?4 WHERE id = ?1",
        params![
            epic.id.as_str(),
            anchor_key(epic),
            ts(epic.updated_at),
            to_json(epic)?
        ],
    )?;
    Ok(())
}

/// Every category of the roadmap, by name.
pub(crate) fn categories(conn: &Connection) -> Run<Vec<Category>> {
    let mut statement = conn.prepare_cached("SELECT record FROM categories ORDER BY name")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "a category"))
        .collect()
}

/// Stores a category, in place of the one of the same name when there is
/// one.
pub(crate) fn put_category(conn: &Connection, category: &Category) -> Run<()> {
    conn.execute(
        "INSERT INTO categories (name, record) VALUES (?1, ?2)
         ON CONFLICT (name) DO UPDATE SET record = excluded.record",
        params![category.name.as_str(), to_json(category)?],
    )?;
    Ok(())
}

/// Removes a category. Answers whether there was one.
pub(crate) fn remove_category(conn: &Connection, name: &CategoryName) -> Run<bool> {
    Ok(conn.execute("DELETE FROM categories WHERE name = ?1", [name.as_str()])? > 0)
}

/// True when an app has reported this GitHub issue before.
pub(crate) fn imported_before(conn: &Connection, issue: &IssueRef) -> Run<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM epic_imports WHERE anchor = ?1",
            [issue.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Notes that an app reported this GitHub issue. The first time stays.
pub(crate) fn remember_import(conn: &Connection, issue: &IssueRef, now: DateTime<Utc>) -> Run<()> {
    conn.execute(
        "INSERT INTO epic_imports (anchor, at) VALUES (?1, ?2)
         ON CONFLICT (anchor) DO NOTHING",
        params![issue.to_string(), ts(now)],
    )?;
    Ok(())
}

/// Every GitHub epic issue an app has reported, in the order of their
/// names, with when each was first reported.
pub(crate) fn all_epic_imports(conn: &Connection) -> Run<Vec<EpicImport>> {
    let mut statement = conn.prepare("SELECT anchor, at FROM epic_imports ORDER BY anchor")?;
    let rows: Vec<(String, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|(anchor, at)| {
            Ok(EpicImport {
                anchor: IssueRef::parse(&anchor)
                    .ok_or_else(|| Fail::Corrupt(format!("the imported issue \"{anchor}\"")))?,
                at: parse_ts(&at)?,
            })
        })
        .collect()
}

/// The grouping run that started last, when there has been one.
pub(crate) fn latest_grouping_run(conn: &Connection) -> Run<Option<GroupingRun>> {
    let record: Option<String> = conn
        .prepare_cached("SELECT record FROM grouping_runs ORDER BY number DESC LIMIT 1")?
        .query_row([], |row| row.get(0))
        .optional()?;
    record
        .map(|record| from_json(&record, "a grouping run"))
        .transpose()
}

/// The grouping run with this id, when there is one.
pub(crate) fn grouping_run(conn: &Connection, id: &GroupingRunId) -> Run<Option<GroupingRun>> {
    let record: Option<String> = conn
        .query_row(
            "SELECT record FROM grouping_runs WHERE id = ?1",
            [id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    record
        .map(|record| from_json(&record, "a grouping run"))
        .transpose()
}

/// Every grouping run, in the order they started.
pub(crate) fn all_grouping_runs(conn: &Connection) -> Run<Vec<GroupingRun>> {
    let mut statement = conn.prepare("SELECT record FROM grouping_runs ORDER BY number")?;
    let records: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "a grouping run"))
        .collect()
}

pub(crate) fn insert_grouping_run(conn: &Connection, number: u64, run: &GroupingRun) -> Run<()> {
    conn.execute(
        "INSERT INTO grouping_runs (number, id, started_at, record) VALUES (?1, ?2, ?3, ?4)",
        params![
            int(number),
            run.id.as_str(),
            ts(run.started_at),
            to_json(run)?
        ],
    )?;
    Ok(())
}

pub(crate) fn update_grouping_run(conn: &Connection, run: &GroupingRun) -> Run<()> {
    conn.execute(
        "UPDATE grouping_runs SET record = ?2 WHERE id = ?1",
        params![run.id.as_str(), to_json(run)?],
    )?;
    Ok(())
}

/// How a run's scope is kept in its row: `epic:R-3`, `category:pqai` or
/// `everything`.
fn scope_key(scope: &RunScope) -> String {
    match scope {
        RunScope::Epic { epic } => format!("epic:{epic}"),
        RunScope::Category { category } => format!("category:{category}"),
        RunScope::Everything { area: None } => "everything".to_owned(),
        RunScope::Everything { area: Some(area) } => format!("everything:{}", area.as_str()),
    }
}

/// A run read from its row: `record` with `input`, when that was read.
fn run_of(record: &str, input: Option<&str>) -> Run<RoadmapRun> {
    let mut run: RoadmapRun = from_json(record, "a roadmap run")?;
    if let Some(input) = input {
        run.input = Some(from_json(input, "what a roadmap run's thread was given")?);
    }
    Ok(run)
}

/// The record of a run as its row keeps it: without what its thread was
/// given, which has a column of its own.
fn run_record(run: &RoadmapRun) -> Run<String> {
    let mut value = serde_json::to_value(run).map_err(|error| Fail::Corrupt(error.to_string()))?;
    if let Some(fields) = value.as_object_mut() {
        fields.remove("input");
    }
    to_json(&value)
}

fn runs_of(records: Vec<String>) -> Run<Vec<RoadmapRun>> {
    records.iter().map(|record| run_of(record, None)).collect()
}

/// Every run of a roadmap job with what its thread was given, in the
/// order they were asked for: for the export.
pub(crate) fn load_roadmap_runs(conn: &Connection) -> Run<Vec<RoadmapRun>> {
    let mut statement =
        conn.prepare_cached("SELECT record, input FROM roadmap_runs ORDER BY number")?;
    let rows: Vec<(String, Option<String>)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.iter()
        .map(|(record, input)| run_of(record, input.as_deref()))
        .collect()
}

/// The runs of `kind` about `scope` that wait or run as stored, whoever
/// asked them, in the order they were asked for, without what their
/// threads were given: what asking looks at.
pub(crate) fn open_roadmap_runs(
    conn: &Connection,
    kind: RunKind,
    scope: &RunScope,
) -> Run<Vec<RoadmapRun>> {
    let mut statement = conn.prepare_cached(
        "SELECT record FROM roadmap_runs
         WHERE kind = ?1 AND scope = ?2 AND state IN ('asked', 'running')
         ORDER BY number",
    )?;
    let records: Vec<String> = statement
        .query_map(params![key_of(&kind)?, scope_key(scope)], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    runs_of(records)
}

/// The run of `kind` about `scope` that answered last, whoever asked it,
/// without what its thread was given.
pub(crate) fn last_roadmap_answer(
    conn: &Connection,
    kind: RunKind,
    scope: &RunScope,
) -> Run<Option<RoadmapRun>> {
    let record: Option<String> = conn
        .prepare_cached(
            "SELECT record FROM roadmap_runs
             WHERE kind = ?1 AND scope = ?2 AND state = 'done'
             ORDER BY ended_at DESC, number DESC LIMIT 1",
        )?
        .query_row(params![key_of(&kind)?, scope_key(scope)], |row| row.get(0))
        .optional()?;
    record.map(|record| run_of(&record, None)).transpose()
}

/// What a list of runs needs, for `caller`, without what any thread was
/// given, in the order they were asked for. For each kind and scope
/// `query` asks about: the run asked for last, `caller`'s last run that
/// waits or runs as stored, and the run that answered last. With
/// `waiting`, only the scopes where `caller`'s computers have a run that
/// waits as stored. Core's `ScopeRuns::list` picks from these.
pub(crate) fn listed_roadmap_runs(
    conn: &Connection,
    query: &ListRoadmapRunsQuery,
    caller: &Login,
) -> Run<Vec<RoadmapRun>> {
    let scope = match (&query.epic, &query.category) {
        (Some(epic), _) => Some(scope_key(&RunScope::Epic { epic: epic.clone() })),
        (None, Some(category)) => Some(scope_key(&RunScope::Category {
            category: category.clone(),
        })),
        (None, None) => None,
    };
    let about = query.about.map(|about| match about {
        ScopeKind::Epic => "epic:%",
        ScopeKind::Category => "category:%",
        // `everything` and `everything:mobile` alike.
        ScopeKind::Everything => "everything%",
    });
    let kind = query.kind.as_ref().map(key_of).transpose()?;
    let mut statement = conn.prepare_cached(
        "WITH chosen AS (
             SELECT number, kind, scope, run_by, state, ended_at FROM roadmap_runs
             WHERE (?2 IS NULL OR kind = ?2)
               AND (?3 IS NULL OR scope = ?3)
               AND (?4 IS NULL OR scope LIKE ?4)
               AND (?5 = 0 OR (kind, scope) IN (
                   SELECT kind, scope FROM roadmap_runs WHERE run_by = ?1 AND state = 'asked'))
         )
         SELECT record FROM roadmap_runs WHERE number IN (
             SELECT MAX(number) FROM chosen GROUP BY kind, scope
             UNION
             SELECT MAX(number) FROM chosen
             WHERE run_by = ?1 AND state IN ('asked', 'running') GROUP BY kind, scope
             UNION
             SELECT number FROM (
                 SELECT number, ROW_NUMBER() OVER (
                     PARTITION BY kind, scope ORDER BY ended_at DESC, number DESC
                 ) AS place
                 FROM chosen WHERE state = 'done'
             ) WHERE place = 1
         )
         ORDER BY number",
    )?;
    let records: Vec<String> = statement
        .query_map(
            params![caller.as_str(), kind, scope, about, query.waiting],
            |row| row.get(0),
        )?
        .collect::<Result<_, _>>()?;
    runs_of(records)
}

/// What the register keeps of each of `epics` that a QA run that answered
/// had in scope (core's `EpicQaRecord`); an epic with none is not in the
/// map. One small row per epic: no run, and nothing a thread was given,
/// is read.
pub(crate) fn qa_records<'a>(
    conn: &Connection,
    epics: impl IntoIterator<Item = &'a EpicId>,
) -> Run<BTreeMap<EpicId, EpicQaRecord>> {
    let mut statement = conn.prepare_cached("SELECT record FROM qa_coverage WHERE epic = ?1")?;
    let mut records = BTreeMap::new();
    for epic in epics {
        let record: Option<String> = statement
            .query_row([epic.as_str()], |row| row.get(0))
            .optional()?;
        if let Some(record) = record {
            records.insert(epic.clone(), from_json(&record, "a QA record")?);
        }
    }
    Ok(records)
}

/// Keeps `record` as what QA has shown of `epic`, in place of what was
/// kept.
pub(crate) fn put_qa_record(conn: &Connection, epic: &EpicId, record: &EpicQaRecord) -> Run<()> {
    let run = record
        .coverage
        .run()
        .map(RoadmapRunId::as_str)
        .unwrap_or("");
    conn.execute(
        "INSERT INTO qa_coverage (epic, run, record) VALUES (?1, ?2, ?3)
         ON CONFLICT (epic) DO UPDATE SET run = excluded.run, record = excluded.record",
        params![epic.as_str(), run, to_json(record)?],
    )?;
    Ok(())
}

/// The run of a roadmap job with this id, with what its thread was given,
/// when there is one.
pub(crate) fn roadmap_run(conn: &Connection, id: &RoadmapRunId) -> Run<Option<RoadmapRun>> {
    let row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT record, input FROM roadmap_runs WHERE id = ?1",
            [id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    row.map(|(record, input)| run_of(&record, input.as_deref()))
        .transpose()
}

fn run_input(run: &RoadmapRun) -> Run<Option<String>> {
    run.input.as_ref().map(to_json).transpose()
}

pub(crate) fn insert_roadmap_run(conn: &Connection, number: u64, run: &RoadmapRun) -> Run<()> {
    conn.execute(
        "INSERT INTO roadmap_runs
             (number, id, kind, scope, run_by, state, asked_at, ended_at, record, input)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            int(number),
            run.id.as_str(),
            key_of(&run.kind)?,
            scope_key(&run.scope),
            run.run_by.as_str(),
            key_of(&run.state.kind())?,
            ts(run.asked_at),
            run.ended_at.map(ts),
            run_record(run)?,
            run_input(run)?
        ],
    )?;
    Ok(())
}

/// Writes a run back. What its thread was given is written once: a run
/// read without it keeps the one stored.
pub(crate) fn update_roadmap_run(conn: &Connection, run: &RoadmapRun) -> Run<()> {
    conn.execute(
        "UPDATE roadmap_runs
         SET state = ?2, ended_at = ?3, record = ?4, input = COALESCE(?5, input)
         WHERE id = ?1",
        params![
            run.id.as_str(),
            key_of(&run.state.kind())?,
            run.ended_at.map(ts),
            run_record(run)?,
            run_input(run)?
        ],
    )?;
    Ok(())
}

// -------------------------------------------------------------- idempotency

/// What a filing key made the first time it was used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Filed {
    Decision(DecisionId),
    Draft(DraftId),
    Expectation(ExpectationId),
    Question(QuestionId),
    Epic(EpicId),
    /// A run of the roadmap's automatic grouping a computer claimed.
    Grouping(GroupingRunId),
    /// A meeting an app handed in.
    Meeting(MeetingId),
    /// A run of a roadmap job a computer claimed.
    RoadmapRun(RoadmapRunId),
}

pub(crate) fn filed_before(
    conn: &Connection,
    login: &Login,
    key: &IdempotencyKey,
) -> Run<Option<Filed>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT kind, target FROM idempotency WHERE login = ?1 AND key = ?2",
            params![login.as_str(), key.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    row.map(|(kind, target)| match kind.as_str() {
        "decision" => Ok(Filed::Decision(parsed(DecisionId::parse(&target))?)),
        "expectation" => Ok(Filed::Expectation(parsed(ExpectationId::parse(&target))?)),
        "question" => Ok(Filed::Question(parsed(QuestionId::parse(&target))?)),
        "epic" => Ok(Filed::Epic(parsed(EpicId::parse(&target))?)),
        "grouping" => Ok(Filed::Grouping(parsed(GroupingRunId::parse(&target))?)),
        "meeting" => Ok(Filed::Meeting(parsed(MeetingId::parse(&target))?)),
        "roadmapRun" => Ok(Filed::RoadmapRun(parsed(RoadmapRunId::parse(&target))?)),
        _ => Ok(Filed::Draft(parsed(DraftId::parse(&target))?)),
    })
    .transpose()
}

pub(crate) fn remember_filing(
    conn: &Connection,
    login: &Login,
    key: &IdempotencyKey,
    filed: &Filed,
    now: DateTime<Utc>,
) -> Run<()> {
    let (kind, target) = match filed {
        Filed::Decision(id) => ("decision", id.as_str()),
        Filed::Draft(id) => ("draft", id.as_str()),
        Filed::Expectation(id) => ("expectation", id.as_str()),
        Filed::Question(id) => ("question", id.as_str()),
        Filed::Epic(id) => ("epic", id.as_str()),
        Filed::Grouping(id) => ("grouping", id.as_str()),
        Filed::Meeting(id) => ("meeting", id.as_str()),
        Filed::RoadmapRun(id) => ("roadmapRun", id.as_str()),
    };
    conn.execute(
        "INSERT INTO idempotency (login, key, kind, target, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![login.as_str(), key.as_str(), kind, target, ts(now)],
    )?;
    Ok(())
}

// ------------------------------------------------------------------- people

type RawPerson = (String, bool, bool, bool, bool, Option<String>, String);

fn person_from(row: RawPerson) -> Run<Person> {
    let (login, admin, dcg, overrides, cto, added_by, added_at) = row;
    Ok(Person {
        login: parsed(Login::parse(&login))?,
        admin,
        dcg,
        overrides,
        cto,
        added_by: added_by
            .map(|login| parsed(Login::parse(&login)))
            .transpose()?,
        added_at: parse_ts(&added_at)?,
    })
}

/// Everyone on the list, in the order they were added.
pub(crate) fn people(conn: &Connection) -> Run<Vec<Person>> {
    let mut statement = conn.prepare(
        "SELECT login, admin, dcg, overrides, cto, added_by, added_at FROM people ORDER BY rowid",
    )?;
    let rows: Vec<RawPerson> = statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    rows.into_iter().map(person_from).collect()
}

pub(crate) fn person(conn: &Connection, login: &Login) -> Run<Option<Person>> {
    let row: Option<RawPerson> = conn
        .prepare_cached(
            "SELECT login, admin, dcg, overrides, cto, added_by, added_at FROM people WHERE login = ?1",
        )?
        .query_row([login.as_str()], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })
        .optional()?;
    row.map(person_from).transpose()
}

pub(crate) fn insert_person(conn: &Connection, person: &Person) -> Run<()> {
    conn.execute(
        "INSERT INTO people (login, admin, dcg, overrides, cto, added_by, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            person.login.as_str(),
            person.admin,
            person.dcg,
            person.overrides,
            person.cto,
            person.added_by.as_ref().map(Login::as_str),
            ts(person.added_at),
        ],
    )?;
    Ok(())
}

pub(crate) fn set_admin(conn: &Connection, login: &Login, admin: bool) -> Run<()> {
    conn.execute(
        "UPDATE people SET admin = ?2 WHERE login = ?1",
        params![login.as_str(), admin],
    )?;
    Ok(())
}

/// Keeps what an admin says of someone on the list.
pub(crate) fn set_marks(conn: &Connection, person: &Person) -> Run<()> {
    conn.execute(
        "UPDATE people SET dcg = ?2, overrides = ?3, cto = ?4 WHERE login = ?1",
        params![
            person.login.as_str(),
            person.dcg,
            person.overrides,
            person.cto
        ],
    )?;
    Ok(())
}

/// Takes a person off the list, and with them every way they could still
/// get in: their sessions are ended and their devices revoked.
pub(crate) fn remove_person(conn: &Connection, login: &Login, now: DateTime<Utc>) -> Run<()> {
    conn.execute("DELETE FROM people WHERE login = ?1", [login.as_str()])?;
    conn.execute("DELETE FROM sessions WHERE login = ?1", [login.as_str()])?;
    // Nobody off the list is nudged, and their Slack account is forgotten.
    conn.execute(
        "DELETE FROM nudge_settings WHERE login = ?1",
        [login.as_str()],
    )?;
    conn.execute(
        "UPDATE devices SET revoked_at = ?2 WHERE owner = ?1 AND revoked_at IS NULL",
        params![login.as_str(), ts(now)],
    )?;
    Ok(())
}

// ------------------------------------------------------------------ devices

type RawDevice = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
);

const DEVICE_COLUMNS: &str = "id, name, owner, created_at, last_seen_at, revoked_at, kind";

fn raw_device(row: &Row<'_>) -> rusqlite::Result<RawDevice> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

fn device_from(raw: RawDevice) -> Run<Device> {
    let (id, name, owner, created_at, last_seen_at, revoked_at, kind) = raw;
    Ok(Device {
        id: parsed(DeviceId::parse(&id))?,
        name,
        // A kind this build does not know is never read as a person's: a
        // token must not gain rights by being misread.
        kind: DeviceKind::from_key(&kind)
            .ok_or_else(|| Fail::Corrupt(format!("a device of kind \"{kind}\"")))?,
        owner: parsed(Login::parse(&owner))?,
        created_at: parse_ts(&created_at)?,
        last_seen_at: parse_opt_ts(last_seen_at)?,
        revoked_at: parse_opt_ts(revoked_at)?,
    })
}

pub(crate) fn insert_device(
    conn: &Connection,
    number: u64,
    device: &Device,
    token_hash: &[u8],
) -> Run<()> {
    conn.execute(
        "INSERT INTO devices (number, id, owner, name, token_hash, created_at, kind)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            int(number),
            device.id.as_str(),
            device.owner.as_str(),
            device.name,
            token_hash,
            ts(device.created_at),
            device.kind.as_str(),
        ],
    )?;
    Ok(())
}

/// One person's devices, or everyone's, oldest first. Revoked ones are
/// included.
pub(crate) fn devices(conn: &Connection, owner: Option<&Login>) -> Run<Vec<Device>> {
    let raws: Vec<RawDevice> = match owner {
        Some(owner) => conn
            .prepare(&format!(
                "SELECT {DEVICE_COLUMNS} FROM devices WHERE owner = ?1 ORDER BY number"
            ))?
            .query_map([owner.as_str()], raw_device)?
            .collect::<Result<_, _>>()?,
        None => conn
            .prepare(&format!(
                "SELECT {DEVICE_COLUMNS} FROM devices ORDER BY number"
            ))?
            .query_map([], raw_device)?
            .collect::<Result<_, _>>()?,
    };
    raws.into_iter().map(device_from).collect()
}

pub(crate) fn device(conn: &Connection, id: &DeviceId) -> Run<Option<Device>> {
    let raw: Option<RawDevice> = conn
        .query_row(
            &format!("SELECT {DEVICE_COLUMNS} FROM devices WHERE id = ?1"),
            [id.as_str()],
            raw_device,
        )
        .optional()?;
    raw.map(device_from).transpose()
}

/// The device whose token has this hash, with the hash as it is stored.
pub(crate) fn device_by_hash(conn: &Connection, hash: &[u8]) -> Run<Option<(Device, Vec<u8>)>> {
    let raw: Option<(RawDevice, Vec<u8>)> = conn
        .prepare_cached(&format!(
            "SELECT {DEVICE_COLUMNS}, token_hash FROM devices WHERE token_hash = ?1"
        ))?
        .query_row([hash], |row| Ok((raw_device(row)?, row.get(7)?)))
        .optional()?;
    raw.map(|(raw, stored)| Ok((device_from(raw)?, stored)))
        .transpose()
}

pub(crate) fn revoke_device(conn: &Connection, id: &DeviceId, now: DateTime<Utc>) -> Run<()> {
    conn.execute(
        "UPDATE devices SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
        params![id.as_str(), ts(now)],
    )?;
    Ok(())
}

pub(crate) fn touch_device(conn: &Connection, id: &DeviceId, now: DateTime<Utc>) -> Run<()> {
    conn.prepare_cached("UPDATE devices SET last_seen_at = ?2 WHERE id = ?1")?
        .execute(params![id.as_str(), ts(now)])?;
    Ok(())
}

// ------------------------------------------------- sessions and sign-ins

pub(crate) fn insert_prelogin(
    conn: &Connection,
    id_hash: &[u8],
    state: &str,
    verifier: &str,
    now: DateTime<Utc>,
) -> Run<()> {
    conn.execute(
        "INSERT INTO prelogins (id_hash, state, verifier, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id_hash, state, verifier, ts(now)],
    )?;
    Ok(())
}

/// Removes the sign-ins under way that began at or before `cutoff`, and
/// then the oldest ones beyond `keep`.
pub(crate) fn trim_prelogins(conn: &Connection, cutoff: DateTime<Utc>, keep: u32) -> Run<usize> {
    let expired = conn.execute("DELETE FROM prelogins WHERE created_at <= ?1", [ts(cutoff)])?;
    let extra = conn.execute(
        "DELETE FROM prelogins WHERE id_hash IN (
             SELECT id_hash FROM prelogins
             ORDER BY created_at DESC, rowid DESC LIMIT -1 OFFSET ?1)",
        [i64::from(keep)],
    )?;
    Ok(expired + extra)
}

/// Removes a sign-in under way and returns what it held: its state, its
/// verifier and when it began.
pub(crate) fn take_prelogin(
    conn: &Connection,
    id_hash: &[u8],
) -> Run<Option<(String, String, DateTime<Utc>)>> {
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT state, verifier, created_at FROM prelogins WHERE id_hash = ?1",
            [id_hash],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    conn.execute("DELETE FROM prelogins WHERE id_hash = ?1", [id_hash])?;
    row.map(|(state, verifier, created_at)| Ok((state, verifier, parse_ts(&created_at)?)))
        .transpose()
}

pub(crate) fn has_prelogin(conn: &Connection, id_hash: &[u8]) -> Run<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM prelogins WHERE id_hash = ?1",
            [id_hash],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

pub(crate) fn insert_session(
    conn: &Connection,
    id_hash: &[u8],
    login: &Login,
    now: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Run<()> {
    conn.execute(
        "INSERT INTO sessions (id_hash, login, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![id_hash, login.as_str(), ts(now), ts(expires_at)],
    )?;
    Ok(())
}

/// Ends all but a person's newest `keep` sessions.
pub(crate) fn trim_sessions(conn: &Connection, login: &Login, keep: u32) -> Run<()> {
    conn.execute(
        "DELETE FROM sessions WHERE login = ?1 AND id_hash NOT IN (
             SELECT id_hash FROM sessions WHERE login = ?1
             ORDER BY created_at DESC, rowid DESC LIMIT ?2)",
        params![login.as_str(), i64::from(keep)],
    )?;
    Ok(())
}

pub(crate) fn delete_session(conn: &Connection, id_hash: &[u8]) -> Run<()> {
    conn.execute("DELETE FROM sessions WHERE id_hash = ?1", [id_hash])?;
    Ok(())
}

/// A session as it is stored.
pub(crate) struct StoredSession {
    pub(crate) login: String,
    pub(crate) expires_at: DateTime<Utc>,
    /// The hash of its id, as the row holds it.
    pub(crate) id_hash: Vec<u8>,
}

/// The session with this hash, if there is one.
pub(crate) fn session(conn: &Connection, id_hash: &[u8]) -> Run<Option<StoredSession>> {
    let row: Option<(String, String, Vec<u8>)> = conn
        .prepare_cached("SELECT login, expires_at, id_hash FROM sessions WHERE id_hash = ?1")?
        .query_row([id_hash], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()?;
    row.map(|(login, expires_at, id_hash)| {
        Ok(StoredSession {
            login,
            expires_at: parse_ts(&expires_at)?,
            id_hash,
        })
    })
    .transpose()
}

pub(crate) fn delete_expired_sessions(conn: &Connection, now: DateTime<Utc>) -> Run<usize> {
    Ok(conn.execute("DELETE FROM sessions WHERE expires_at <= ?1", [ts(now)])?)
}

// ----------------------------------------------------------------- meetings

pub(crate) fn insert_meeting(conn: &Connection, number: u64, meeting: &Meeting) -> Run<()> {
    conn.execute(
        "INSERT INTO meetings (number, id, owner, open, erase, expires_at, updated_at, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            int(number),
            meeting.id.as_str(),
            meeting.owner.as_str(),
            meeting.is_open(),
            meeting.holds_content(),
            ts(meeting.expires_at()),
            ts(meeting.updated_at),
            to_json(meeting)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn update_meeting(conn: &Connection, meeting: &Meeting) -> Run<()> {
    conn.execute(
        "UPDATE meetings SET open = ?2, erase = ?3, updated_at = ?4, record = ?5 WHERE id = ?1",
        params![
            meeting.id.as_str(),
            meeting.is_open(),
            meeting.holds_content(),
            ts(meeting.updated_at),
            to_json(meeting)?
        ],
    )?;
    Ok(())
}

/// The meeting `id`, whoever owns it.
pub(crate) fn meeting(conn: &Connection, id: &MeetingId) -> Run<Option<Meeting>> {
    let record: Option<String> = conn
        .query_row(
            "SELECT record FROM meetings WHERE id = ?1",
            params![id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    record
        .map(|record| from_json(&record, "a meeting"))
        .transpose()
}

/// One person's meetings, newest first: at most `limit` numbered below
/// `before`, each with its number. With `open_only`, only those with a
/// draft that still waited when they were last written.
/// The meetings of `owner`, newest first. With `open_only`, those with a
/// draft that still waits at `now`: a meeting whose time is up counts as
/// expired here even before the tick has written it so.
pub(crate) fn meetings_of(
    conn: &Connection,
    owner: &Login,
    open_only: bool,
    now: DateTime<Utc>,
    before: Option<u64>,
    limit: usize,
) -> Run<Vec<(u64, Meeting)>> {
    let mut statement = conn.prepare_cached(
        "SELECT number, record FROM meetings
         WHERE owner = ?1 AND (?2 = 0 OR (open = 1 AND expires_at > ?5)) AND number < ?3
         ORDER BY number DESC LIMIT ?4",
    )?;
    let rows: Vec<(i64, String)> = statement
        .query_map(
            params![
                owner.as_str(),
                open_only,
                before.map_or(i64::MAX, int),
                i64::try_from(limit).unwrap_or(i64::MAX),
                ts(now)
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<Result<_, _>>()?;
    rows.iter()
        .map(|(number, record)| Ok((uint(*number), from_json(record, "a meeting")?)))
        .collect()
}

/// The meetings whose waiting drafts have expired by `now`, as stored.
pub(crate) fn meetings_due_to_expire(conn: &Connection, now: DateTime<Utc>) -> Run<Vec<Meeting>> {
    let mut statement = conn.prepare_cached(
        "SELECT record FROM meetings WHERE erase = 1 AND expires_at <= ?1 ORDER BY number",
    )?;
    let records: Vec<String> = statement
        .query_map(params![ts(now)], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    records
        .iter()
        .map(|record| from_json(record, "a meeting"))
        .collect()
}
