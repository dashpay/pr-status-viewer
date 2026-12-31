//! The SQLite file behind a register: how it is opened, its tables, and how
//! they change from one version of this crate to the next.

use std::path::Path;
use std::time::Duration;

use decisions_core::StoreKind;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};

/// How long a statement waits for another connection's write to finish.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The tables, one entry per version. A released entry is never edited: a
/// change to the tables is a new entry at the end, and a file is brought
/// forward by running the entries it has not seen, in order.
const MIGRATIONS: &[&str] = &[
    // 1: everything the first version keeps.
    "
    CREATE TABLE meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) WITHOUT ROWID;

    -- Who may sign in.
    CREATE TABLE people (
        login TEXT PRIMARY KEY COLLATE NOCASE,
        admin INTEGER NOT NULL DEFAULT 0,
        added_by TEXT,
        added_at TEXT NOT NULL
    );

    -- One computer or phone each. Only the SHA-256 of its token is kept.
    CREATE TABLE devices (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        owner TEXT NOT NULL COLLATE NOCASE,
        name TEXT NOT NULL,
        token_hash BLOB NOT NULL UNIQUE,
        created_at TEXT NOT NULL,
        last_seen_at TEXT,
        revoked_at TEXT
    );
    CREATE INDEX devices_by_owner ON devices (owner);

    -- Browser sign-ins. Only the SHA-256 of the cookie's id is kept.
    CREATE TABLE sessions (
        id_hash BLOB PRIMARY KEY,
        login TEXT NOT NULL COLLATE NOCASE,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL
    );
    CREATE INDEX sessions_by_login ON sessions (login, created_at);

    -- Sign-ins under way: the state and PKCE verifier each was sent to
    -- GitHub with, under the SHA-256 of the id its cookie carries.
    CREATE TABLE prelogins (
        id_hash BLOB PRIMARY KEY,
        state TEXT NOT NULL,
        verifier TEXT NOT NULL,
        created_at TEXT NOT NULL
    );
    CREATE INDEX prelogins_by_age ON prelogins (created_at);

    -- One row per decision: the record as JSON, and the columns lists
    -- filter and order by.
    CREATE TABLE decisions (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        decider TEXT NOT NULL COLLATE NOCASE,
        filer TEXT NOT NULL COLLATE NOCASE,
        status TEXT NOT NULL,
        project TEXT COLLATE NOCASE,
        area TEXT,
        question TEXT NOT NULL,
        visibility TEXT NOT NULL,
        version INTEGER NOT NULL,
        due_at TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        latest_grading INTEGER REFERENCES gradings (number),
        record TEXT NOT NULL
    );
    CREATE INDEX decisions_by_decider ON decisions (decider, status);
    CREATE INDEX decisions_by_updated ON decisions (updated_at);

    -- Text search. A row's rowid is its decision's number.
    CREATE VIRTUAL TABLE decisions_fts USING fts5 (question, why, options, outcome);

    -- Every grading ever received. A decision points at its latest.
    CREATE TABLE gradings (
        number INTEGER PRIMARY KEY,
        decision TEXT NOT NULL REFERENCES decisions (id),
        graded_at TEXT NOT NULL,
        record TEXT NOT NULL
    );
    CREATE INDEX gradings_by_decision ON gradings (decision, number);

    CREATE TABLE actions (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        decision TEXT NOT NULL REFERENCES decisions (id),
        run_by TEXT NOT NULL COLLATE NOCASE,
        state TEXT NOT NULL,
        record TEXT NOT NULL
    );
    CREATE INDEX actions_by_decision ON actions (decision, number);
    CREATE INDEX actions_by_runner ON actions (run_by, state);

    CREATE TABLE jobs (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        decision TEXT NOT NULL REFERENCES decisions (id),
        run_by TEXT NOT NULL COLLATE NOCASE,
        state TEXT NOT NULL,
        record TEXT NOT NULL
    );
    CREATE INDEX jobs_by_decision ON jobs (decision, number);
    CREATE INDEX jobs_by_runner ON jobs (run_by, state);

    -- Every change, only ever added. `seq` numbers the change stream. A
    -- row with a `kind` is also a line of history; one without is only a
    -- signal that something changed.
    CREATE TABLE events (
        seq INTEGER PRIMARY KEY,
        at TEXT NOT NULL,
        decision TEXT REFERENCES decisions (id),
        draft TEXT,
        only_for TEXT COLLATE NOCASE,
        version INTEGER,
        change TEXT,
        id TEXT,
        kind TEXT,
        who TEXT COLLATE NOCASE,
        thread TEXT,
        summary TEXT,
        detail TEXT
    );
    CREATE INDEX events_by_decision ON events (decision, seq);

    CREATE TABLE drafts (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        owner TEXT NOT NULL COLLATE NOCASE,
        state TEXT NOT NULL,
        found_at TEXT NOT NULL,
        record TEXT NOT NULL
    );
    CREATE INDEX drafts_by_owner ON drafts (owner, state, number);

    -- What each filing key made, so a retry returns the first result.
    CREATE TABLE idempotency (
        login TEXT NOT NULL COLLATE NOCASE,
        key TEXT NOT NULL,
        kind TEXT NOT NULL,
        target TEXT NOT NULL,
        created_at TEXT NOT NULL,
        PRIMARY KEY (login, key)
    ) WITHOUT ROWID;
    ",
    // 2: what holds a device's token. A device made before this is a
    // person's own; one a tool for agents holds can never answer a
    // decision.
    "
    ALTER TABLE devices ADD COLUMN kind TEXT NOT NULL DEFAULT 'person';
    ",
    // 3: expectations, the teams they can be of, and a change that names
    // an expectation.
    "
    -- One row per expectation: its record as JSON, and the columns lists
    -- look it up by.
    CREATE TABLE expectations (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        expected_by TEXT NOT NULL COLLATE NOCASE,
        answers TEXT NOT NULL COLLATE NOCASE,
        parent TEXT,
        updated_at TEXT NOT NULL,
        record TEXT NOT NULL
    );
    CREATE INDEX expectations_by_parent ON expectations (parent);

    CREATE TABLE teams (
        name TEXT PRIMARY KEY,
        record TEXT NOT NULL
    ) WITHOUT ROWID;

    ALTER TABLE events ADD COLUMN expectation TEXT;
    ",
    // 4: questions one person asks another, and a change that names a
    // question.
    "
    -- One row per question: its record as JSON, and who it is between.
    CREATE TABLE questions (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        asked_by TEXT NOT NULL COLLATE NOCASE,
        answers TEXT NOT NULL COLLATE NOCASE,
        updated_at TEXT NOT NULL,
        record TEXT NOT NULL
    );

    ALTER TABLE events ADD COLUMN question TEXT;
    ",
    // 5: the roadmap (epics and the categories they are in), and a change
    // that says the roadmap changed.
    "
    -- One row per epic: its record as JSON, and its GitHub issue as
    -- `owner/name#number`, which no two epics share.
    CREATE TABLE epics (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        anchor TEXT COLLATE NOCASE,
        updated_at TEXT NOT NULL,
        record TEXT NOT NULL
    );
    CREATE UNIQUE INDEX epics_by_anchor ON epics (anchor) WHERE anchor IS NOT NULL;

    CREATE TABLE categories (
        name TEXT PRIMARY KEY,
        record TEXT NOT NULL
    ) WITHOUT ROWID;

    -- The GitHub epic issues an app has reported, each once. An issue in
    -- here never makes a second epic, whatever became of the first.
    CREATE TABLE epic_imports (
        anchor TEXT PRIMARY KEY COLLATE NOCASE,
        at TEXT NOT NULL
    ) WITHOUT ROWID;

    ALTER TABLE events ADD COLUMN roadmap INTEGER;
    ",
    // 6: the runs of the roadmap's automatic grouping, and the epic a
    // change to the roadmap is about, when it is about one.
    "
    -- One row per run: its record as JSON, which holds what its thread
    -- was given and, once it is over, what it did.
    CREATE TABLE grouping_runs (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        started_at TEXT NOT NULL,
        record TEXT NOT NULL
    );

    ALTER TABLE events ADD COLUMN epic TEXT;
    ",
    // 7: Slack nudges: each person's settings, and every nudge the service
    // sent or set out to send, so that none is ever sent twice.
    "
    -- One row per person who has set anything: the record as JSON.
    CREATE TABLE nudge_settings (
        login TEXT PRIMARY KEY COLLATE NOCASE,
        record TEXT NOT NULL
    ) WITHOUT ROWID;

    -- One row per nudge, by its key. The text of a message is not kept.
    CREATE TABLE nudges (
        key TEXT PRIMARY KEY,
        login TEXT NOT NULL COLLATE NOCASE,
        claimed_at TEXT NOT NULL,
        record TEXT NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX nudges_by_time ON nudges (claimed_at);
    CREATE INDEX nudges_by_login ON nudges (login, claimed_at);
    ",
    // 8: meetings and the drafts a thread made of them, which only their
    // owner sees, and a change that names a meeting. No meeting text is
    // ever kept: only the drafts, whose content is erased once settled.
    "
    -- One row per meeting: its record as JSON, its owner, whether a draft
    -- still waits, and when the waiting drafts expire.
    CREATE TABLE meetings (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        owner TEXT NOT NULL COLLATE NOCASE,
        open INTEGER NOT NULL,
        erase INTEGER NOT NULL,
        expires_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        record TEXT NOT NULL
    );
    CREATE INDEX meetings_by_owner ON meetings (owner, number);
    CREATE INDEX meetings_open ON meetings (owner, open, expires_at);
    CREATE INDEX meetings_to_erase ON meetings (erase, expires_at);

    ALTER TABLE events ADD COLUMN meeting TEXT;
    ",
    // 9: runs of roadmap jobs ("What's left?" asked of an epic or a
    // category), and a change that names one.
    "
    -- One row per run: its record as JSON (with the answer, once it
    -- answered), what its thread was given apart from it, and the columns
    -- lists and asking filter by. `scope` is `epic:R-3` or
    -- `category:pqai`; `state` is the stored state (`asked`, `running`,
    -- `done`, `failed` or `stopped`): one that waited or ran too long is
    -- given up when something next writes it.
    CREATE TABLE roadmap_runs (
        number INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        kind TEXT NOT NULL,
        scope TEXT NOT NULL,
        run_by TEXT NOT NULL COLLATE NOCASE,
        state TEXT NOT NULL,
        asked_at TEXT NOT NULL,
        ended_at TEXT,
        record TEXT NOT NULL,
        input TEXT
    );
    CREATE INDEX roadmap_runs_by_runner ON roadmap_runs (run_by, state, number);
    CREATE INDEX roadmap_runs_by_scope ON roadmap_runs (kind, scope, state, number);

    ALTER TABLE events ADD COLUMN roadmap_run TEXT;
    ",
    // 10: what QA last showed of each epic, written when a QA run
    // answers, so that reading it never loads a run.
    "
    -- One row per epic a QA run that answered had in scope: core's
    -- `EpicQaRecord` as JSON (what QA has shown of it, and the checks of
    -- that run that cover it), and the run it comes from. Core's
    -- `record_updates` says which rows a run that answers writes; nothing
    -- else writes here. It is worked out from the runs, so it is not in
    -- the export.
    CREATE TABLE qa_coverage (
        epic TEXT PRIMARY KEY,
        run TEXT NOT NULL,
        record TEXT NOT NULL
    );
    ",
    // 11: a decision kept on one computer is `local`. It was called
    // `restricted`, a word the team's register needs for something else.
    // Only a local register ever held one, so the team's is left as it is.
    "
    UPDATE decisions
        SET visibility = 'local', record = json_set(record, '$.visibility', 'local')
        WHERE visibility = 'restricted'
          AND EXISTS (SELECT 1 FROM meta WHERE key = 'store_kind' AND value = 'local');
    UPDATE drafts
        SET record = json_set(record, '$.filing.visibility', 'local')
        WHERE json_extract(record, '$.filing.visibility') = 'restricted'
          AND EXISTS (SELECT 1 FROM meta WHERE key = 'store_kind' AND value = 'local');
    ",
    // 12: who is a DCG team member, and so reads every restricted decision.
    // Nobody is until an admin says so. A decision's rows stay under the id
    // `D-<number>` whatever its type is; `visibility` says which it is.
    "
    ALTER TABLE people ADD COLUMN dcg INTEGER NOT NULL DEFAULT 0;
    ",
    // 13: what the history needs when a decision changes who can read it.
    // `restricted` marks a line made while it was restricted, which stays
    // with its readers. `everyone` marks the change that takes it away from
    // the others: they are told, so that their screens let it go.
    "
    ALTER TABLE events ADD COLUMN restricted INTEGER;
    ALTER TABLE events ADD COLUMN everyone INTEGER;
    ",
    // 14: deciding with colleagues. Who may agree to override a deadlock,
    // and who the CTO is: nobody until an admin says so. `readers` is who
    // reads a decision by name (its decider, its filer and the colleagues
    // who were involved) as a JSON list, for the log and the change stream;
    // NULL while those are only the first two, as on every older row.
    "
    ALTER TABLE people ADD COLUMN overrides INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE people ADD COLUMN cto INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE decisions ADD COLUMN readers TEXT;
    ",
];

/// Why a store could not be opened, pinned to a kind, or copied.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The file could not be opened or created.
    #[error("could not open {path}: {source}")]
    Open {
        /// The file.
        path: String,
        /// What SQLite or the file system said.
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// Write-ahead logging could not be turned on. It needs real file
    /// locks, which a network file system does not give.
    #[error(
        "{path}: write-ahead logging is not available (journal mode is \"{mode}\"); is the file on a network file system?"
    )]
    NoWal {
        /// The file.
        path: String,
        /// The journal mode SQLite answered with.
        mode: String,
    },
    /// A copy of the database did not pass SQLite's own check.
    #[error("the copy {path} is damaged: {found}")]
    BadCopy {
        /// The copy.
        path: String,
        /// What the check found first.
        found: String,
    },
    /// The file was written by a newer version of this crate.
    #[error(
        "the database is at schema version {found}, and this build knows only up to {known}; use a newer build"
    )]
    NewerSchema {
        /// The version the file is at.
        found: i64,
        /// The newest version this build can read.
        known: i64,
    },
    /// The file belongs to the other kind of store.
    #[error("this database holds {found}, so it cannot be opened as {asked}")]
    WrongKind {
        /// What the file holds.
        found: &'static str,
        /// What it was opened as.
        asked: &'static str,
    },
    /// The place a copy was to be written already holds a file.
    #[error("{path} already exists; a copy is never written over a file")]
    BackupExists {
        /// The path.
        path: String,
    },
    /// SQLite failed.
    #[error("the database failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

/// One SQLite file, opened and brought to this build's tables.
#[derive(Debug)]
pub struct SqliteStore {
    pub(crate) conn: Connection,
}

impl SqliteStore {
    /// Opens the file at `path`, creating it when it is not there, and
    /// brings its tables up to date. A new file is readable by its owner
    /// only. The file must sit on a local disk: opening is refused when
    /// write-ahead logging cannot be turned on.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::open_with(path, MIGRATIONS)
    }

    /// A store in memory, for tests. It is gone when it is dropped.
    pub fn in_memory() -> Result<Self, StoreError> {
        let mut conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut conn, MIGRATIONS)?;
        Ok(Self { conn })
    }

    fn open_with(path: &Path, migrations: &[&str]) -> Result<Self, StoreError> {
        let shown = path.display().to_string();
        create_private(path).map_err(|source| StoreError::Open {
            path: shown.clone(),
            source: Box::new(source),
        })?;
        let mut conn = Connection::open(path).map_err(|source| StoreError::Open {
            path: shown.clone(),
            source: Box::new(source),
        })?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::NoWal { path: shown, mode });
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // What is deleted (a session, a sign-in under way) is overwritten
        // on disk, not left in free pages for a copy of the file to carry.
        conn.pragma_update(None, "secure_delete", true)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut conn, migrations)?;
        Ok(Self { conn })
    }

    /// The schema version the file is at.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(schema_version(&self.conn)?)
    }

    /// Writes a consistent copy of the whole database to `path`, with
    /// `VACUUM INTO`. Safe while the store is in use. Refused when `path`
    /// already exists. The copy holds everything the file holds, hashes of
    /// tokens and sessions included, so keep it as carefully as the file.
    pub fn backup_to(&self, path: &Path) -> Result<(), StoreError> {
        let shown = path.display().to_string();
        if path.exists() {
            return Err(StoreError::BackupExists { path: shown });
        }
        self.conn.execute("VACUUM INTO ?1", [shown.as_str()])?;
        restrict(path).map_err(|source| StoreError::Open {
            path: shown,
            source: Box::new(source),
        })?;
        Ok(())
    }

    /// Checks that the file at `path`, a copy made with
    /// [`backup_to`](Self::backup_to), is a sound database. It is only read.
    pub fn check_copy(path: &Path) -> Result<(), StoreError> {
        let shown = path.display().to_string();
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let found: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if found != "ok" {
            return Err(StoreError::BadCopy { path: shown, found });
        }
        Ok(())
    }

    /// Notes which kind of store the file is, the first time, and refuses
    /// it ever after as the other kind: a team register opened as a local
    /// one would hand out ids of the wrong kind.
    pub(crate) fn pin_kind(&mut self, kind: StoreKind) -> Result<(), StoreError> {
        let asked = kind_name(kind);
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'store_kind'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        match found.as_deref() {
            None => {
                tx.execute(
                    "INSERT INTO meta (key, value) VALUES ('store_kind', ?1)",
                    [asked.0],
                )?;
            }
            Some(found) if found == asked.0 => {}
            Some(_) => {
                let other = match kind {
                    StoreKind::Service => StoreKind::Local,
                    StoreKind::Local => StoreKind::Service,
                };
                return Err(StoreError::WrongKind {
                    found: kind_name(other).1,
                    asked: asked.1,
                });
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// The key a kind is stored under, and its name in words.
fn kind_name(kind: StoreKind) -> (&'static str, &'static str) {
    match kind {
        StoreKind::Service => ("service", "the team's register"),
        StoreKind::Local => ("local", "a local register"),
    }
}

fn schema_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_version",
        [],
        |row| row.get(0),
    )
}

/// Runs the migrations the file has not seen, each in its own transaction
/// together with the row that records it, so a failure leaves the file at
/// a whole version.
fn migrate(conn: &mut Connection, migrations: &[&str]) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (version INTEGER PRIMARY KEY) WITHOUT ROWID",
    )?;
    let found = schema_version(conn)?;
    let known = i64::try_from(migrations.len()).unwrap_or(i64::MAX);
    if found > known {
        return Err(StoreError::NewerSchema { found, known });
    }
    let done = usize::try_from(found).unwrap_or(0);
    for (index, sql) in migrations.iter().enumerate().skip(done) {
        let version = i64::try_from(index).unwrap_or(i64::MAX).saturating_add(1);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO schema_version (version) VALUES (?1)",
            [version],
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// Creates the file, when it is not there, readable by its owner only.
/// SQLite gives its `-wal` and `-shm` files the same permissions.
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

/// Makes a file readable by its owner only.
#[cfg(unix)]
fn restrict(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restrict(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table_names(store: &SqliteStore) -> Vec<String> {
        let mut statement = store
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn should_open_a_new_file_in_wal_mode_with_foreign_keys_on() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        let store = SqliteStore::open(&path).unwrap();
        let mode: String = store
            .conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let foreign_keys: i64 = store
            .conn
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .unwrap();
        assert_eq!(foreign_keys, 1);
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
        for table in [
            "decisions",
            "gradings",
            "actions",
            "jobs",
            "events",
            "drafts",
            "idempotency",
            "people",
            "devices",
            "sessions",
            "prelogins",
            "expectations",
            "teams",
            "questions",
            "epics",
            "categories",
            "epic_imports",
            "grouping_runs",
            "nudge_settings",
            "nudges",
            "meetings",
            "roadmap_runs",
        ] {
            assert!(table_names(&store).contains(&table.to_owned()), "{table}");
        }
    }

    #[cfg(unix)]
    /// `.cargo/config.toml` builds the bundled SQLite without its memory
    /// statistics, because they put one process-wide mutex around every
    /// allocation in every connection. Losing that setting changes no result,
    /// so only this test notices.
    #[test]
    fn should_build_sqlite_without_its_process_wide_statistics_locks() {
        let store = SqliteStore::in_memory().unwrap();
        for option in ["DEFAULT_MEMSTATUS=0", "DISABLE_PAGECACHE_OVERFLOW_STATS"] {
            let used: bool = store
                .conn
                .query_row("SELECT sqlite_compileoption_used(?1)", [option], |row| {
                    row.get(0)
                })
                .unwrap();
            assert!(
                used,
                "SQLite was built without {option}: `LIBSQLITE3_FLAGS` in \
                 `.cargo/config.toml` at the top of the repository sets it, so run \
                 cargo from inside the repository and unset any `LIBSQLITE3_FLAGS` \
                 in the environment"
            );
        }
    }

    #[test]
    fn should_create_the_file_for_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        let store = SqliteStore::open(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let copy = folder.path().join("copy.sqlite3");
        store.backup_to(&copy).unwrap();
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn should_run_only_the_migrations_a_reopened_file_has_not_seen() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        let first = "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);";
        let second = "ALTER TABLE notes ADD COLUMN author TEXT;";
        {
            let store = SqliteStore::open_with(&path, &[first]).unwrap();
            assert_eq!(store.schema_version().unwrap(), 1);
            store
                .conn
                .execute("INSERT INTO notes (body) VALUES ('kept')", [])
                .unwrap();
        }
        // Reopened by the same build: nothing runs again (the first
        // migration would fail if it did), and the data is still there.
        {
            let store = SqliteStore::open_with(&path, &[first]).unwrap();
            assert_eq!(store.schema_version().unwrap(), 1);
        }
        // Reopened by a newer build: only the second migration runs.
        let store = SqliteStore::open_with(&path, &[first, second]).unwrap();
        assert_eq!(store.schema_version().unwrap(), 2);
        let (body, author): (String, Option<String>) = store
            .conn
            .query_row("SELECT body, author FROM notes", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(body, "kept");
        assert_eq!(author, None);
    }

    #[test]
    fn should_bring_a_file_of_the_first_version_forward_with_its_devices_as_a_persons() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        {
            let store = SqliteStore::open_with(&path, &MIGRATIONS[..1]).unwrap();
            assert_eq!(store.schema_version().unwrap(), 1);
            store
                .conn
                .execute(
                    "INSERT INTO devices (number, id, owner, name, token_hash, created_at)
                     VALUES (1, 'dev_1', 'sam', 'Mac', x'00', '2026-12-16T12:00:00Z')",
                    [],
                )
                .unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
        let kind: String = store
            .conn
            .query_row("SELECT kind FROM devices WHERE id = 'dev_1'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(kind, "person");
    }

    #[test]
    fn should_leave_the_file_at_a_whole_version_when_a_migration_fails() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        let first = "CREATE TABLE notes (id INTEGER PRIMARY KEY);";
        let broken = "CREATE TABLE more (id INTEGER PRIMARY KEY); CREATE TABLE notes (id INTEGER);";
        SqliteStore::open_with(&path, &[first]).unwrap();
        let error = SqliteStore::open_with(&path, &[first, broken]).unwrap_err();
        assert!(matches!(error, StoreError::Sqlite(_)), "{error}");
        let store = SqliteStore::open_with(&path, &[first]).unwrap();
        assert_eq!(store.schema_version().unwrap(), 1);
        assert!(!table_names(&store).contains(&"more".to_owned()));
    }

    /// A file as version 10 left it: `kind`'s register with one decision
    /// and one draft, each with the visibility `word`.
    fn version_10(path: &Path, kind: &str, id: &str, word: &str) {
        let store = SqliteStore::open_with(path, &MIGRATIONS[..10]).unwrap();
        store
            .conn
            .execute_batch(&format!(
                r#"INSERT INTO meta (key, value) VALUES ('store_kind', '{kind}');
                INSERT INTO decisions (number, id, decider, filer, status, question, visibility,
                    version, created_at, updated_at, record)
                VALUES (3, '{id}', 'sam', 'sam', 'needsYou', 'Which?', '{word}', 7, 'then',
                    'then', '{{"id":"{id}","visibility":"{word}","version":7,"dueAt":null}}');
                INSERT INTO drafts (number, id, owner, state, found_at, record)
                VALUES (1, 'i_1', 'sam', 'waiting', 'then',
                    '{{"id":"i_1","filing":{{"question":"Which?","visibility":"{word}"}}}}');
                INSERT INTO drafts (number, id, owner, state, found_at, record)
                VALUES (2, 'i_2', 'sam', 'waiting', 'then',
                    '{{"id":"i_2","filing":{{"question":"Which?"}}}}');"#
            ))
            .unwrap();
    }

    fn texts(store: &SqliteStore, sql: &str) -> Vec<String> {
        let mut statement = store.conn.prepare(sql).unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn should_say_local_for_what_a_local_register_called_restricted() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        version_10(&path, "local", "L-3", "restricted");
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(texts(&store, "SELECT visibility FROM decisions"), ["local"]);
        // Nothing else of the record moves, not even its version.
        assert_eq!(
            texts(&store, "SELECT record FROM decisions"),
            [r#"{"id":"L-3","visibility":"local","version":7,"dueAt":null}"#]
        );
        assert_eq!(
            texts(&store, "SELECT record FROM drafts ORDER BY number"),
            [
                r#"{"id":"i_1","filing":{"question":"Which?","visibility":"local"}}"#,
                r#"{"id":"i_2","filing":{"question":"Which?"}}"#,
            ]
        );
    }

    #[test]
    fn should_leave_the_teams_register_as_it_is_when_the_word_changes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        version_10(&path, "service", "D-3", "team");
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(
            texts(&store, "SELECT record FROM decisions"),
            [r#"{"id":"D-3","visibility":"team","version":7,"dueAt":null}"#]
        );
    }

    #[test]
    fn should_refuse_a_file_written_by_a_newer_build() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        let first = "CREATE TABLE notes (id INTEGER PRIMARY KEY);";
        let second = "CREATE TABLE more (id INTEGER PRIMARY KEY);";
        SqliteStore::open_with(&path, &[first, second]).unwrap();
        let error = SqliteStore::open_with(&path, &[first]).unwrap_err();
        assert!(
            matches!(error, StoreError::NewerSchema { found: 2, known: 1 }),
            "{error}"
        );
    }

    #[test]
    fn should_refuse_a_file_of_the_other_kind() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        {
            let mut store = SqliteStore::open(&path).unwrap();
            store.pin_kind(StoreKind::Service).unwrap();
        }
        let mut store = SqliteStore::open(&path).unwrap();
        store.pin_kind(StoreKind::Service).unwrap();
        let error = store.pin_kind(StoreKind::Local).unwrap_err();
        assert!(matches!(error, StoreError::WrongKind { .. }), "{error}");
        assert_eq!(
            error.to_string(),
            "this database holds the team's register, so it cannot be opened as a local register"
        );
    }

    #[test]
    fn should_say_which_file_could_not_be_opened() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("missing").join("register.sqlite3");
        let error = SqliteStore::open(&path).unwrap_err();
        assert!(matches!(error, StoreError::Open { .. }), "{error}");
        assert!(error.to_string().contains("register.sqlite3"));
    }

    #[test]
    fn should_never_write_a_copy_over_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("register.sqlite3");
        let store = SqliteStore::open(&path).unwrap();
        let copy = folder.path().join("copy.sqlite3");
        store.backup_to(&copy).unwrap();
        let error = store.backup_to(&copy).unwrap_err();
        assert!(matches!(error, StoreError::BackupExists { .. }), "{error}");
        SqliteStore::check_copy(&copy).unwrap();
        let not_one = folder.path().join("not-a-copy.sqlite3");
        std::fs::write(&not_one, "not a database, whatever its name says").unwrap();
        assert!(SqliteStore::check_copy(&not_one).is_err());
        // The copy opens as a store of its own, at the same version.
        let reopened = SqliteStore::open(&copy).unwrap();
        assert_eq!(reopened.schema_version().unwrap(), MIGRATIONS.len() as i64);
    }
}
