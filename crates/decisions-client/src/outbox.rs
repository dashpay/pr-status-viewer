//! The outbox: filings that could not reach the service, kept in a small
//! SQLite file until they can be sent.
//!
//! A filing is never dropped silently. It leaves the outbox only when the
//! service accepted it, or refused it for good, and then the refusal is
//! kept in a list the person can read. Every filing carries the key it
//! was made with, so sending one twice (two programs flushing at once, or
//! a send whose answer was lost) files one decision.
//!
//! Several programs use the same file at the same time: agents run in
//! parallel, each with its own copy of the tool. The file is in
//! write-ahead mode with a busy timeout, and every change is one
//! transaction.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use decisions_core::api::{ApiError, ErrorCode, FileDecisionRequest, FileDraftRequest};
use decisions_core::ids::IdempotencyKey;
use decisions_core::port;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::address::ServiceAddress;
use crate::client::{ClientError, ServiceClient};

/// A flush is attempted at most this often by one program, however many
/// calls it makes.
pub const FLUSH_EVERY: Duration = Duration::from_secs(30);

/// How long a statement waits for another program's write to finish.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The version of the outbox's tables, kept in the file.
const SCHEMA_VERSION: i64 = 1;

/// Why the outbox could not be opened, read or written.
#[derive(Debug, thiserror::Error)]
pub enum OutboxError {
    /// The file could not be opened or created.
    #[error("could not open the outbox at {path}: {reason}")]
    Open {
        /// The file.
        path: String,
        /// What the file system or SQLite said.
        reason: String,
    },
    /// The file was written by a newer version of this crate.
    #[error("the outbox is at version {found}, and this build knows only up to {known}")]
    Newer {
        /// The version the file is at.
        found: i64,
        /// The newest version this build can read.
        known: i64,
    },
    /// SQLite failed.
    #[error("the outbox's database failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A row could not be read back as what it was written as.
    #[error("the outbox holds a filing it cannot read: {0}")]
    Corrupt(String),
    /// The blocking thread a call ran on did not finish.
    #[error("the outbox did not answer: {0}")]
    Stopped(String),
}

/// A filing as it waits: the whole request, key included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "request", rename_all = "camelCase")]
pub enum QueuedRequest {
    /// A team decision.
    Decision(FileDecisionRequest),
    /// An inbox draft.
    Draft(FileDraftRequest),
}

impl QueuedRequest {
    /// The key the filing was made with.
    pub fn key(&self) -> &IdempotencyKey {
        match self {
            QueuedRequest::Decision(request) => &request.key,
            QueuedRequest::Draft(request) => &request.key,
        }
    }

    /// The question it asks, to show in a list.
    pub fn question(&self) -> &str {
        match self {
            QueuedRequest::Decision(request) => &request.filing.question,
            QueuedRequest::Draft(request) => &request.filing.question,
        }
    }

    /// "decision" or "draft".
    pub fn what(&self) -> &'static str {
        match self {
            QueuedRequest::Decision(_) => "decision",
            QueuedRequest::Draft(_) => "draft",
        }
    }
}

/// A filing that waits to be sent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    /// Its place in the queue: lower numbers were queued first.
    pub number: i64,
    /// The address of the service it was filed for. It is only ever sent
    /// there.
    pub address: String,
    /// The filing.
    pub request: QueuedRequest,
    /// When it was queued.
    pub queued_at: DateTime<Utc>,
    /// How many times sending it was tried and failed.
    pub attempts: u32,
    /// What went wrong the last time, for a person to read.
    pub last_error: Option<String>,
}

/// A filing the service refused for good. Sending it again would be
/// refused again, so it is kept here, with the reason, until a person has
/// seen it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Refused {
    /// The address of the service that refused it.
    pub address: String,
    /// The filing.
    pub request: QueuedRequest,
    /// When it was queued.
    pub queued_at: DateTime<Utc>,
    /// When it was refused.
    pub refused_at: DateTime<Utc>,
    /// The service's refusal, whole.
    pub error: ApiError,
}

/// A queued filing the service accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// The key it was filed with.
    pub key: IdempotencyKey,
    /// "decision" or "draft".
    pub what: &'static str,
    /// The id the service gave it: `D-12` for a decision, the draft's id
    /// for a draft.
    pub id: String,
}

/// What one flush did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlushReport {
    /// The filings the service accepted, oldest first.
    pub sent: Vec<Sent>,
    /// The filings the service refused for good. They are now in the
    /// refused list.
    pub refused: Vec<Refused>,
    /// How many filings for this service still wait.
    pub waiting: usize,
    /// Why the flush stopped before the queue was empty, when it did: the
    /// service could not be reached, did not accept the token, or asked
    /// for a pause.
    pub stopped: Option<ClientError>,
}

/// The outbox. Cheap to clone; every clone is the same file and shares
/// the count of when this program last flushed.
#[derive(Debug, Clone)]
pub struct Outbox {
    conn: Arc<Mutex<Connection>>,
    last_flush: Arc<Mutex<Option<tokio::time::Instant>>>,
}

fn ts(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn parse_ts(text: &str) -> Result<DateTime<Utc>, OutboxError> {
    DateTime::parse_from_rfc3339(text)
        .map(|time| time.with_timezone(&Utc))
        .map_err(|_| OutboxError::Corrupt(format!("the time \"{text}\"")))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Creates the file, when it is not there, readable by its owner only.
#[cfg(unix)]
fn create_private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn create_private(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

fn prepare(conn: &mut Connection) -> Result<(), OutboxError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if found > SCHEMA_VERSION {
        return Err(OutboxError::Newer {
            found,
            known: SCHEMA_VERSION,
        });
    }
    if found < 1 {
        tx.execute_batch(
            "
            -- Filings that wait. A key is queued once per service.
            CREATE TABLE queued (
                number INTEGER PRIMARY KEY AUTOINCREMENT,
                key TEXT NOT NULL,
                address TEXT NOT NULL,
                request TEXT NOT NULL,
                queued_at TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                UNIQUE (address, key)
            );
            -- Filings a service refused for good, with its refusal.
            CREATE TABLE refused (
                number INTEGER PRIMARY KEY AUTOINCREMENT,
                key TEXT NOT NULL,
                address TEXT NOT NULL,
                request TEXT NOT NULL,
                queued_at TEXT NOT NULL,
                refused_at TEXT NOT NULL,
                error TEXT NOT NULL
            );
            ",
        )?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    tx.commit()?;
    Ok(())
}

type QueuedRow = (i64, String, String, String, u32, Option<String>);

fn queued_from(row: QueuedRow) -> Result<Queued, OutboxError> {
    let (number, address, request, queued_at, attempts, last_error) = row;
    Ok(Queued {
        number,
        address,
        request: serde_json::from_str(&request)
            .map_err(|error| OutboxError::Corrupt(error.to_string()))?,
        queued_at: parse_ts(&queued_at)?,
        attempts,
        last_error,
    })
}

const QUEUED_COLUMNS: &str = "number, address, request, queued_at, attempts, last_error";

impl Outbox {
    /// Opens the outbox in the SQLite file at `path`, creating the file
    /// (readable by its owner only) when it is not there.
    pub fn open(path: &Path) -> Result<Self, OutboxError> {
        let shown = path.display().to_string();
        let failed = |reason: String| OutboxError::Open {
            path: shown.clone(),
            reason,
        };
        create_private(path).map_err(|error| failed(error.to_string()))?;
        let mut conn = Connection::open(path).map_err(|error| failed(error.to_string()))?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(failed(format!(
                "write-ahead logging is not available (journal mode is \"{mode}\"); is the file on a network file system?"
            )));
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // A filing that was sent is overwritten on disk, not left in free
        // pages.
        conn.pragma_update(None, "secure_delete", true)?;
        prepare(&mut conn)?;
        Ok(Self::over(conn))
    }

    /// An outbox in memory, gone when it is dropped. For tests, and for a
    /// program that has nowhere to keep a file.
    pub fn in_memory() -> Result<Self, OutboxError> {
        let mut conn = Connection::open_in_memory()?;
        prepare(&mut conn)?;
        Ok(Self::over(conn))
    }

    fn over(conn: Connection) -> Self {
        Self {
            conn: Arc::new(Mutex::new(conn)),
            last_flush: Arc::new(Mutex::new(None)),
        }
    }

    /// Runs something on the file, off the async runtime.
    async fn run<T: Send + 'static>(
        &self,
        step: impl FnOnce(&mut Connection) -> Result<T, OutboxError> + Send + 'static,
    ) -> Result<T, OutboxError> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || step(&mut lock(&conn)))
            .await
            .map_err(|error| OutboxError::Stopped(error.to_string()))?
    }

    /// Keeps a filing for the service at `address`. Answers true when it
    /// was added, false when a filing with the same key already waits for
    /// that service (the first one stays: a retry files nothing new).
    pub async fn enqueue(
        &self,
        address: &ServiceAddress,
        request: QueuedRequest,
        now: DateTime<Utc>,
    ) -> Result<bool, OutboxError> {
        let address = address.as_str().to_owned();
        self.run(move |conn| {
            let json = serde_json::to_string(&request)
                .map_err(|error| OutboxError::Corrupt(error.to_string()))?;
            let added = conn.execute(
                "INSERT OR IGNORE INTO queued (key, address, request, queued_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![request.key().as_str(), address, json, ts(now)],
            )?;
            Ok(added == 1)
        })
        .await
    }

    /// Every filing that waits, for any service, oldest first.
    pub async fn waiting(&self) -> Result<Vec<Queued>, OutboxError> {
        self.run(|conn| {
            let rows: Vec<QueuedRow> = conn
                .prepare(&format!(
                    "SELECT {QUEUED_COLUMNS} FROM queued ORDER BY number"
                ))?
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                })?
                .collect::<Result<_, _>>()?;
            rows.into_iter().map(queued_from).collect()
        })
        .await
    }

    /// How many filings wait, for any service.
    pub async fn count(&self) -> Result<usize, OutboxError> {
        self.run(|conn| {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM queued", [], |row| row.get(0))?;
            Ok(usize::try_from(count).unwrap_or(0))
        })
        .await
    }

    /// The filings a service refused for good, oldest first.
    pub async fn refused(&self) -> Result<Vec<Refused>, OutboxError> {
        self.run(|conn| {
            let rows: Vec<(String, String, String, String, String)> = conn
                .prepare(
                    "SELECT address, request, queued_at, refused_at, error
                     FROM refused ORDER BY number",
                )?
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })?
                .collect::<Result<_, _>>()?;
            rows.into_iter()
                .map(|(address, request, queued_at, refused_at, error)| {
                    Ok(Refused {
                        address,
                        request: serde_json::from_str(&request)
                            .map_err(|error| OutboxError::Corrupt(error.to_string()))?,
                        queued_at: parse_ts(&queued_at)?,
                        refused_at: parse_ts(&refused_at)?,
                        error: serde_json::from_str(&error)
                            .map_err(|error| OutboxError::Corrupt(error.to_string()))?,
                    })
                })
                .collect()
        })
        .await
    }

    /// Takes a refused filing off the list, once a person has seen it.
    /// Answers how many entries went.
    pub async fn forget_refused(&self, key: &IdempotencyKey) -> Result<usize, OutboxError> {
        let key = key.as_str().to_owned();
        self.run(move |conn| Ok(conn.execute("DELETE FROM refused WHERE key = ?1", [key])?))
            .await
    }

    /// The oldest filing for `address` numbered after `after`.
    async fn next_for(&self, address: &str, after: i64) -> Result<Option<Queued>, OutboxError> {
        let address = address.to_owned();
        self.run(move |conn| {
            let row: Option<QueuedRow> = conn
                .query_row(
                    &format!(
                        "SELECT {QUEUED_COLUMNS} FROM queued
                         WHERE address = ?1 AND number > ?2 ORDER BY number LIMIT 1"
                    ),
                    params![address, after],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    },
                )
                .optional()?;
            row.map(queued_from).transpose()
        })
        .await
    }

    async fn remove(&self, number: i64) -> Result<(), OutboxError> {
        self.run(move |conn| {
            conn.execute("DELETE FROM queued WHERE number = ?1", [number])?;
            Ok(())
        })
        .await
    }

    /// Moves a filing to the refused list with the service's refusal, in
    /// one transaction. Answers false when another program had already
    /// dealt with it.
    async fn refuse(
        &self,
        item: &Queued,
        error: &ApiError,
        now: DateTime<Utc>,
    ) -> Result<bool, OutboxError> {
        let (number, address, queued_at) = (item.number, item.address.clone(), item.queued_at);
        let key = item.request.key().as_str().to_owned();
        let request = serde_json::to_string(&item.request)
            .map_err(|error| OutboxError::Corrupt(error.to_string()))?;
        let error = serde_json::to_string(error)
            .map_err(|error| OutboxError::Corrupt(error.to_string()))?;
        self.run(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let removed = tx.execute("DELETE FROM queued WHERE number = ?1", [number])?;
            if removed == 1 {
                tx.execute(
                    "INSERT INTO refused (key, address, request, queued_at, refused_at, error)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![key, address, request, ts(queued_at), ts(now), error],
                )?;
            }
            tx.commit()?;
            Ok(removed == 1)
        })
        .await
    }

    async fn note_failure(&self, number: i64, text: String) -> Result<(), OutboxError> {
        self.run(move |conn| {
            conn.execute(
                "UPDATE queued SET attempts = attempts + 1, last_error = ?2 WHERE number = ?1",
                params![number, text],
            )?;
            Ok(())
        })
        .await
    }

    async fn count_for(&self, address: &str) -> Result<usize, OutboxError> {
        let address = address.to_owned();
        self.run(move |conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM queued WHERE address = ?1",
                [address],
                |row| row.get(0),
            )?;
            Ok(usize::try_from(count).unwrap_or(0))
        })
        .await
    }

    /// True when this program has not flushed for [`FLUSH_EVERY`], and
    /// notes that it is about to. Every clone of this outbox shares the
    /// count.
    pub fn flush_is_due(&self) -> bool {
        let now = tokio::time::Instant::now();
        let mut last = lock(&self.last_flush);
        let due = last.is_none_or(|at| now.duration_since(at) >= FLUSH_EVERY);
        if due {
            *last = Some(now);
        }
        due
    }

    /// Sends the filings that wait for `client`'s service, oldest first.
    ///
    /// One the service accepts leaves the outbox. One it refuses for good
    /// moves to the refused list with the refusal. The flush stops, and
    /// what is left keeps waiting, when the service cannot be reached,
    /// does not accept the token, or asks for a pause. A filing whose send
    /// failed in some other way stays, with the failure noted, and the
    /// flush goes on to the next. Filings for another address are left
    /// alone.
    pub async fn flush(
        &self,
        client: &ServiceClient,
        now: DateTime<Utc>,
    ) -> Result<FlushReport, OutboxError> {
        let address = client.address().as_str().to_owned();
        let mut report = FlushReport::default();
        let mut after = 0;
        while let Some(item) = self.next_for(&address, after).await? {
            after = item.number;
            match send(client, &item.request).await {
                Ok(id) => {
                    self.remove(item.number).await?;
                    report.sent.push(Sent {
                        key: item.request.key().clone(),
                        what: item.request.what(),
                        id,
                    });
                }
                Err(ClientError::Api(error)) if is_for_good(error.code) => {
                    if self.refuse(&item, &error, now).await? {
                        report.refused.push(Refused {
                            address: item.address,
                            request: item.request,
                            queued_at: item.queued_at,
                            refused_at: now,
                            error,
                        });
                    }
                }
                Err(ClientError::Failed(text)) => {
                    self.note_failure(item.number, text).await?;
                }
                Err(error) => {
                    self.note_failure(item.number, error.to_string()).await?;
                    report.stopped = Some(error);
                    break;
                }
            }
        }
        report.waiting = self.count_for(&address).await?;
        Ok(report)
    }
}

/// True for a refusal that sending again would meet again. "Too many
/// requests" and "cannot answer right now" pass by themselves.
fn is_for_good(code: ErrorCode) -> bool {
    match code {
        ErrorCode::NotFound
        | ErrorCode::VersionConflict
        | ErrorCode::NotAllowed
        | ErrorCode::NotTheDecider
        | ErrorCode::InvalidTransition
        | ErrorCode::InvalidInput => true,
        ErrorCode::RateLimited | ErrorCode::Unauthorized | ErrorCode::Unavailable => false,
    }
}

/// Sends one filing. Answers with the id the service gave it.
async fn send(client: &ServiceClient, request: &QueuedRequest) -> Result<String, ClientError> {
    match request {
        QueuedRequest::Decision(request) => client
            .call::<port::FileDecision>(&(), request)
            .await
            .map(|filed| filed.decision.decision.id.to_string()),
        QueuedRequest::Draft(request) => client
            .call::<port::FileDraft>(&(), request)
            .await
            .map(|filed| filed.draft.id.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use decisions_core::api::{DeviceKind, DraftFilter, ListDraftsQuery};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::fixtures::{at, filing_for, key, restricted, thread};
    use crate::testing::TestService;

    fn decision(name: &str) -> QueuedRequest {
        let mut filing = filing_for("sam");
        filing.question = format!("Which host should run {name}?");
        QueuedRequest::Decision(FileDecisionRequest {
            key: key(name),
            filing,
            thread: Some(thread("t-agent")),
            moved: None,
        })
    }

    fn draft(name: &str) -> QueuedRequest {
        QueuedRequest::Draft(FileDraftRequest {
            key: key(name),
            filing: filing_for("sam"),
            source_thread: thread("t-swept"),
            quote: "Should this run on a plain server?".to_owned(),
        })
    }

    #[tokio::test]
    async fn should_keep_a_filing_once_per_key_and_list_it_oldest_first() {
        let service = TestService::new(&["sam"]);
        let address = service.address();
        let outbox = Outbox::in_memory().unwrap();
        assert!(
            outbox
                .enqueue(&address, decision("one"), at(0))
                .await
                .unwrap()
        );
        assert!(outbox.enqueue(&address, draft("two"), at(1)).await.unwrap());
        // The same key again, as an agent that retries: nothing new.
        assert!(
            !outbox
                .enqueue(&address, decision("one"), at(2))
                .await
                .unwrap()
        );
        assert_eq!(outbox.count().await.unwrap(), 2);
        let waiting = outbox.waiting().await.unwrap();
        assert_eq!(waiting.len(), 2);
        assert_eq!(waiting[0].request.key(), &key("one"));
        assert_eq!(waiting[0].request.what(), "decision");
        assert_eq!(waiting[0].queued_at, at(0));
        assert_eq!(waiting[0].attempts, 0);
        assert_eq!(waiting[0].address, address.as_str());
        assert_eq!(waiting[1].request.what(), "draft");
        assert_eq!(waiting[0].request.question(), "Which host should run one?");
    }

    #[tokio::test]
    async fn should_send_what_waits_oldest_first_and_empty_the_queue() {
        let service = TestService::new(&["sam"]);
        let client = service.client(&service.token("sam", "tool", DeviceKind::Agent));
        let outbox = Outbox::in_memory().unwrap();
        for (minute, name) in ["one", "two", "three"].into_iter().enumerate() {
            outbox
                .enqueue(&service.address(), decision(name), at(minute as i64))
                .await
                .unwrap();
        }
        outbox
            .enqueue(&service.address(), draft("four"), at(3))
            .await
            .unwrap();

        let report = outbox.flush(&client, at(10)).await.unwrap();
        assert_eq!(report.stopped, None);
        assert_eq!(report.refused, Vec::new());
        assert_eq!(report.waiting, 0);
        let sent: Vec<(&str, &str, &str)> = report
            .sent
            .iter()
            .map(|sent| (sent.key.as_str(), sent.what, sent.id.as_str()))
            .collect();
        // The service numbered them in the order they were queued.
        assert_eq!(
            sent,
            vec![
                (key("one").as_str(), "decision", "D-1"),
                (key("two").as_str(), "decision", "D-2"),
                (key("three").as_str(), "decision", "D-3"),
                (key("four").as_str(), "draft", "i_1"),
            ]
        );
        assert_eq!(outbox.count().await.unwrap(), 0);
        // Nothing waits: a second flush sends nothing.
        let again = outbox.flush(&client, at(11)).await.unwrap();
        assert_eq!(again, FlushReport::default());
    }

    #[tokio::test]
    async fn should_keep_everything_while_the_service_cannot_be_reached() {
        let service = TestService::new(&["sam"]);
        let client = service.client(&service.token("sam", "tool", DeviceKind::Agent));
        let outbox = Outbox::in_memory().unwrap();
        outbox
            .enqueue(&service.address(), decision("one"), at(0))
            .await
            .unwrap();
        outbox
            .enqueue(&service.address(), decision("two"), at(1))
            .await
            .unwrap();
        service.set_reachable(false);
        let report = outbox.flush(&client, at(5)).await.unwrap();
        assert!(matches!(report.stopped, Some(ClientError::Unreachable(_))));
        assert!(report.sent.is_empty());
        assert_eq!(report.waiting, 2);
        let waiting = outbox.waiting().await.unwrap();
        // It stopped at the first: the second was not even tried.
        assert_eq!(waiting[0].attempts, 1);
        assert!(waiting[0].last_error.is_some());
        assert_eq!(waiting[1].attempts, 0);

        service.set_reachable(true);
        let report = outbox.flush(&client, at(6)).await.unwrap();
        assert_eq!(report.sent.len(), 2);
        assert_eq!(report.waiting, 0);
    }

    #[tokio::test]
    async fn should_keep_a_filing_the_service_refuses_for_good_with_the_reason() {
        let service = TestService::new(&["sam"]);
        let client = service.client(&service.token("sam", "tool", DeviceKind::Agent));
        let outbox = Outbox::in_memory().unwrap();
        outbox
            .enqueue(&service.address(), decision("good"), at(0))
            .await
            .unwrap();
        // A restricted filing must never have been queued for the service;
        // if one is, the service refuses it, for good.
        let bad = QueuedRequest::Decision(FileDecisionRequest {
            key: key("bad"),
            filing: restricted(filing_for("sam")),
            thread: None,
            moved: None,
        });
        outbox
            .enqueue(&service.address(), bad.clone(), at(1))
            .await
            .unwrap();
        // One with a decider nobody knows is refused too.
        let mut stranger = filing_for("nobody-here");
        stranger.question = "Who decides this?".to_owned();
        outbox
            .enqueue(
                &service.address(),
                QueuedRequest::Decision(FileDecisionRequest {
                    key: key("stranger"),
                    filing: stranger,
                    thread: None,
                    moved: None,
                }),
                at(2),
            )
            .await
            .unwrap();
        outbox
            .enqueue(&service.address(), decision("later"), at(3))
            .await
            .unwrap();

        let report = outbox.flush(&client, at(10)).await.unwrap();
        assert_eq!(report.stopped, None);
        // The refusals did not hold up what came after them.
        assert_eq!(report.sent.len(), 2);
        assert_eq!(report.refused.len(), 2);
        assert_eq!(report.waiting, 0);
        assert_eq!(report.refused[0].request, bad);
        assert_eq!(report.refused[0].error.code, ErrorCode::InvalidInput);
        assert_eq!(report.refused[0].refused_at, at(10));

        // Nothing was dropped: the refused ones are kept, with the reason.
        let kept = outbox.refused().await.unwrap();
        assert_eq!(kept, report.refused);
        assert_eq!(kept[1].request.key(), &key("stranger"));
        assert!(
            kept[1].error.message.contains("nobody-here"),
            "{}",
            kept[1].error.message
        );
        assert_eq!(outbox.forget_refused(&key("bad")).await.unwrap(), 1);
        assert_eq!(outbox.forget_refused(&key("bad")).await.unwrap(), 0);
        assert_eq!(outbox.refused().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn should_wait_when_the_token_is_refused_or_the_service_asks_for_a_pause() {
        let service = TestService::new(&["sam"]);
        let outbox = Outbox::in_memory().unwrap();
        outbox
            .enqueue(&service.address(), decision("one"), at(0))
            .await
            .unwrap();
        let revoked = service.client(&decisions_core::api::DeviceToken::new(
            "dcs_not-a-token-the-service-made".to_owned(),
        ));
        let report = outbox.flush(&revoked, at(1)).await.unwrap();
        assert_eq!(report.stopped, Some(ClientError::Unauthorized));
        assert_eq!(report.waiting, 1);
        assert!(outbox.refused().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn should_leave_filings_for_another_service_alone() {
        let service = TestService::new(&["sam"]);
        let client = service.client(&service.token("sam", "tool", DeviceKind::Agent));
        let elsewhere = ServiceAddress::parse("https://other.example.org").unwrap();
        let outbox = Outbox::in_memory().unwrap();
        outbox
            .enqueue(&elsewhere, decision("one"), at(0))
            .await
            .unwrap();
        outbox
            .enqueue(&service.address(), decision("one"), at(1))
            .await
            .unwrap();
        let report = outbox.flush(&client, at(2)).await.unwrap();
        assert_eq!(report.sent.len(), 1);
        assert_eq!(report.waiting, 0);
        let waiting = outbox.waiting().await.unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].address, "https://other.example.org");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn should_take_filings_from_two_programs_at_once_and_file_each_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("outbox.sqlite3");
        let service = TestService::new(&["sam"]);
        let address = service.address();
        // Two programs, each with its own connection to the same file.
        let first = Outbox::open(&path).unwrap();
        let second = Outbox::open(&path).unwrap();
        let mut tasks = Vec::new();
        for (who, outbox) in [("a", first.clone()), ("b", second.clone())] {
            let address = address.clone();
            tasks.push(tokio::spawn(async move {
                for index in 0..25 {
                    outbox
                        .enqueue(&address, decision(&format!("{who}-{index}")), at(index))
                        .await
                        .unwrap();
                    // Both also queue the same filing, as two retries of
                    // one agent would.
                    outbox
                        .enqueue(&address, decision(&format!("shared-{index}")), at(index))
                        .await
                        .unwrap();
                }
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        assert_eq!(first.count().await.unwrap(), 75);
        assert_eq!(second.count().await.unwrap(), 75);

        // Both flush at the same time. Whatever each sends, the service
        // ends up with one decision per filing.
        let client = service.client(&service.token("sam", "tool", DeviceKind::Agent));
        let (one, two) = tokio::join!(first.flush(&client, at(60)), second.flush(&client, at(60)));
        let (one, two) = (one.unwrap(), two.unwrap());
        assert_eq!(one.stopped, None);
        assert_eq!(two.stopped, None);
        assert!(one.refused.is_empty() && two.refused.is_empty());
        assert_eq!(first.count().await.unwrap(), 0);
        let mut ids: Vec<String> = one
            .sent
            .iter()
            .chain(&two.sent)
            .map(|sent| sent.id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 75);
        assert_eq!(service.decisions().len(), 75);
    }

    #[cfg(unix)]
    #[test]
    fn should_create_its_file_for_its_owner_only_and_reopen_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("outbox.sqlite3");
        drop(Outbox::open(&path).unwrap());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        Outbox::open(&path).unwrap();
        let missing = folder.path().join("nowhere").join("outbox.sqlite3");
        let error = Outbox::open(&missing).unwrap_err();
        assert!(matches!(error, OutboxError::Open { .. }), "{error}");
    }

    #[tokio::test]
    async fn should_keep_what_waits_across_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("outbox.sqlite3");
        let service = TestService::new(&["sam"]);
        {
            let outbox = Outbox::open(&path).unwrap();
            outbox
                .enqueue(&service.address(), draft("kept"), at(0))
                .await
                .unwrap();
        }
        let outbox = Outbox::open(&path).unwrap();
        assert_eq!(outbox.count().await.unwrap(), 1);
        let client = service.client(&service.token("sam", "tool", DeviceKind::Agent));
        let report = outbox.flush(&client, at(1)).await.unwrap();
        assert_eq!(report.sent.len(), 1);
        let drafts = client
            .call::<port::ListDrafts>(
                &(),
                &ListDraftsQuery {
                    state: Some(DraftFilter::New),
                    ..ListDraftsQuery::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(drafts.items.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn should_say_a_flush_is_due_at_most_once_every_thirty_seconds() {
        let outbox = Outbox::in_memory().unwrap();
        let clone = outbox.clone();
        assert!(outbox.flush_is_due());
        assert!(!outbox.flush_is_due());
        assert!(!clone.flush_is_due());
        tokio::time::advance(Duration::from_secs(29)).await;
        assert!(!clone.flush_is_due());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(clone.flush_is_due());
        assert!(!outbox.flush_is_due());
    }
}
