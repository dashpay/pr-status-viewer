//! The service's own backups of its database: a copy every six hours, each
//! kept for a week.
//!
//! The copies sit in a folder beside the database unless the operator names
//! another ([`crate::config::BackupArgs`]). They undo a mistake made through
//! the service. They do not survive the loss of the disk they are on: for
//! that, the operator copies them elsewhere.
//!
//! An old copy is deleted only right after a new one was made and checked.
//! When backups stop working, the ones there are stay, however old.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, TimeDelta, Utc};
use decisions_register::{Register, SqliteStore, StoreError};

use crate::app::AppState;
use crate::config::create_private_folder;

/// How long after one backup the next is made.
pub const EVERY: TimeDelta = TimeDelta::hours(6);

/// How long a backup is kept once newer ones are there.
pub const KEEP: TimeDelta = TimeDelta::days(7);

/// How often the service looks whether a backup is due.
const LOOK: Duration = Duration::from_secs(60);

/// How long it waits after a backup failed before it tries again.
const RETRY: Duration = Duration::from_secs(10 * 60);

/// A copy's name around its time, which is in UTC. Only files named this
/// way are ever counted or deleted.
const PREFIX: &str = "decisions-";
const SUFFIX: &str = ".sqlite3";
const STAMP: &str = "%Y%m%dT%H%M%SZ";

/// The name a copy is written under until it is whole. There is one, so a
/// copy cut short is replaced by the next and never mistaken for a backup.
const PARTIAL: &str = ".partial-backup.sqlite3";

/// Why a backup could not be made.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    /// The folder or a file in it could not be worked with.
    #[error("{path}: {source}")]
    File {
        /// The folder or the file.
        path: String,
        /// What the file system said.
        source: std::io::Error,
    },
    /// The copy could not be written, or is not sound.
    #[error(transparent)]
    Store(#[from] StoreError),
}

fn at(path: &Path) -> impl FnOnce(std::io::Error) -> BackupError {
    let path = path.display().to_string();
    move |source| BackupError::File { path, source }
}

/// What one backup did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// The new copy.
    pub path: PathBuf,
    /// How many copies older than [`KEEP`] were deleted after it.
    pub deleted: usize,
}

fn name_at(time: DateTime<Utc>) -> String {
    format!("{PREFIX}{}{SUFFIX}", time.format(STAMP))
}

/// When the copy of this name was made; `None` for any other file.
fn made_at(name: &str) -> Option<DateTime<Utc>> {
    let stamp = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    let time = NaiveDateTime::parse_from_str(stamp, STAMP).ok()?.and_utc();
    // Exactly the name this service would give, and no near miss.
    (name_at(time) == name).then_some(time)
}

/// Every backup in `folder` with its time. None when the folder is not
/// there yet.
fn copies(folder: &Path) -> Result<Vec<(DateTime<Utc>, PathBuf)>, BackupError> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(at(folder)(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(at(folder))?;
        if !entry.file_type().map_err(at(&entry.path()))?.is_file() {
            continue;
        }
        if let Some(time) = entry.file_name().to_str().and_then(made_at) {
            found.push((time, entry.path()));
        }
    }
    Ok(found)
}

/// When the newest backup in `folder` was made. One dated after `now`, as
/// a clock that was wrong leaves behind, does not count: it would hold up
/// the next backup.
pub fn latest(folder: &Path, now: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, BackupError> {
    Ok(copies(folder)?
        .into_iter()
        .map(|(time, _)| time)
        .filter(|time| *time <= now)
        .max())
}

/// Whether the next backup is due.
pub fn is_due(latest: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    latest.is_none_or(|time| now - time >= EVERY)
}

/// Makes a backup in `folder` and checks it, then deletes the copies older
/// than [`KEEP`]. When anything fails before the new copy is in place,
/// nothing is deleted.
pub fn make(register: &Register, folder: &Path, now: DateTime<Utc>) -> Result<Made, BackupError> {
    create_private_folder(folder).map_err(at(folder))?;
    let partial = folder.join(PARTIAL);
    match std::fs::remove_file(&partial) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(at(&partial)(error)),
    }
    register.backup_to(&partial)?;
    SqliteStore::check_copy(&partial)?;
    // On the disk before it counts as a backup and older ones go.
    std::fs::File::open(&partial)
        .and_then(|file| file.sync_all())
        .map_err(at(&partial))?;
    let path = folder.join(name_at(now));
    std::fs::rename(&partial, &path).map_err(at(&path))?;

    let mut deleted = 0;
    for (time, old) in copies(folder)? {
        if now - time > KEEP {
            match std::fs::remove_file(&old) {
                Ok(()) => deleted += 1,
                // The new backup is made all the same.
                Err(error) => {
                    tracing::warn!(path = %old.display(), %error, "an old backup could not be deleted");
                }
            }
        }
    }
    Ok(Made { path, deleted })
}

/// Makes a backup whenever one is due, for as long as the service runs. The
/// first look is at once, so a service that was off catches up when it
/// starts. A backup that fails is logged and tried again: it never stops
/// the register.
pub async fn run(state: Arc<AppState>, folder: PathBuf) {
    loop {
        let wait = match step(&state, &folder).await {
            Ok(()) => LOOK,
            Err(reason) => {
                tracing::error!(%reason, folder = %folder.display(), "the backup failed; older backups are kept");
                RETRY
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn step(state: &AppState, folder: &Path) -> Result<(), String> {
    let folder = folder.to_owned();
    let (made, newest) = state
        .run(move |register| {
            let now = Utc::now();
            let newest = latest(&folder, now)?;
            if !is_due(newest, now) {
                return Ok::<_, BackupError>((None, newest));
            }
            let made = make(register, &folder, now)?;
            Ok((Some(made), latest(&folder, now)?))
        })
        .await
        .map_err(|error| error.message)?
        .map_err(|error| error.to_string())?;
    state.set_last_backup(newest);
    if let Some(made) = made {
        tracing::info!(path = %made.path.display(), deleted = made.deleted, "backup made");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use decisions_core::StoreKind;
    use decisions_core::ids::Login;
    use pretty_assertions::assert_eq;

    use super::*;

    fn noon() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap()
    }

    fn register() -> Register {
        Register::new(SqliteStore::in_memory().unwrap(), StoreKind::Service).unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn should_make_one_every_six_hours_and_the_first_at_once() {
        assert!(is_due(None, noon()));
        assert!(!is_due(Some(noon()), noon()));
        let almost = noon() + EVERY - TimeDelta::seconds(1);
        assert!(!is_due(Some(noon()), almost));
        assert!(is_due(Some(noon()), noon() + EVERY));
    }

    #[test]
    fn should_write_a_whole_copy_that_opens_as_a_register() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("backups");
        let register = register();
        let sam = Login::parse("sam").unwrap();
        register
            .operator_add_person(&sam, true, decisions_register::Marks::default(), noon())
            .unwrap();
        assert_eq!(latest(&folder, noon()).unwrap(), None);

        let made = make(&register, &folder, noon()).unwrap();

        assert_eq!(names(&folder), ["decisions-20261228T120000Z.sqlite3"]);
        assert_eq!(made.deleted, 0);
        assert_eq!(latest(&folder, noon()).unwrap(), Some(noon()));
        let copy = crate::open_register(&made.path).unwrap();
        assert_eq!(copy.operator_people().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn should_keep_the_copies_from_other_users() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("backups");
        let made = make(&register(), &folder, noon()).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(&made.path), 0o600);
    }

    #[test]
    fn should_keep_a_week_of_copies() {
        let home = tempfile::tempdir().unwrap();
        let register = register();
        let mut now = noon();
        for _ in 0..40 {
            make(&register, home.path(), now).unwrap();
            now += EVERY;
        }
        // Four a day for seven days, and the one exactly a week old.
        let kept = names(home.path());
        assert_eq!(kept.len(), 29);
        let newest = now - EVERY;
        assert_eq!(kept[0], name_at(newest - KEEP));
        assert_eq!(kept[28], name_at(newest));
    }

    #[test]
    fn should_delete_nothing_when_no_new_copy_is_made() {
        let home = tempfile::tempdir().unwrap();
        let register = register();
        make(&register, home.path(), noon()).unwrap();
        // Something sits where the next copy is written, so it fails.
        std::fs::create_dir(home.path().join(PARTIAL)).unwrap();
        let later = noon() + TimeDelta::days(30);

        assert!(make(&register, home.path(), later).is_err());

        assert_eq!(latest(home.path(), later).unwrap(), Some(noon()));
        // Once it works again, the old one goes.
        std::fs::remove_dir(home.path().join(PARTIAL)).unwrap();
        assert_eq!(make(&register, home.path(), later).unwrap().deleted, 1);
        assert_eq!(names(home.path()), [name_at(later)]);
    }

    #[test]
    fn should_replace_a_copy_that_was_cut_short() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(PARTIAL), "half").unwrap();
        assert_eq!(latest(home.path(), noon()).unwrap(), None);
        make(&register(), home.path(), noon()).unwrap();
        assert_eq!(names(home.path()), [name_at(noon())]);
    }

    #[test]
    fn should_leave_files_that_are_not_its_own_alone() {
        let home = tempfile::tempdir().unwrap();
        let others = [
            "decisions-2020-01-01.sqlite3",
            "decisions-20200101T000000Z.sqlite3.age",
            "decisions.sqlite3",
            "notes.txt",
        ];
        for name in others {
            std::fs::write(home.path().join(name), "mine").unwrap();
        }
        assert_eq!(make(&register(), home.path(), noon()).unwrap().deleted, 0);
        assert_eq!(names(home.path()).len(), others.len() + 1);
    }

    #[test]
    fn should_not_wait_for_a_copy_dated_in_the_future() {
        let home = tempfile::tempdir().unwrap();
        let register = register();
        make(&register, home.path(), noon() + TimeDelta::days(400)).unwrap();
        assert_eq!(latest(home.path(), noon()).unwrap(), None);
    }

    #[tokio::test]
    async fn should_back_up_when_due_and_say_when_it_did() {
        let home = tempfile::tempdir().unwrap();
        let state = AppState::new(register(), crate::app::Options::default());
        assert_eq!(state.last_backup(), None);

        step(&state, home.path()).await.unwrap();
        let first = state.last_backup().unwrap();
        // Not due again: the same copy, still the only one.
        step(&state, home.path()).await.unwrap();

        assert_eq!(state.last_backup(), Some(first));
        assert_eq!(names(home.path()), [name_at(first)]);
    }
}
