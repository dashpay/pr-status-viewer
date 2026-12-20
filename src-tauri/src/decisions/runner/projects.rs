//! Which T3 Code project a thread is started in.
//!
//! T3 Code's projects are folders on this computer. The app already knows
//! them, with the GitHub repository each is a clone of (`t3/projects.rs`,
//! `t3/cli.rs`). A grading runs in the project of the decision's
//! repository. Prepared work runs in the project its brief names when that
//! is one of T3 Code's project folders (or a path inside one), and
//! otherwise in the project of the decision's repository.

use std::future::Future;
use std::path::{Path, PathBuf};

use crate::error::AppResult;
use crate::t3::T3Project;

/// T3 Code's projects on this computer, what git says of a clone, and how
/// much room the disk has.
pub trait ProjectSource: Send + Sync + 'static {
    /// T3 Code's live projects, each with the GitHub repository its clone
    /// points at. `Ok(None)` when T3 Code is not installed here.
    fn projects(&self) -> impl Future<Output = AppResult<Option<Vec<T3Project>>>> + Send;
    /// The default branch of the clone at `root`, as `origin/<branch>`.
    /// `None` when the clone does not say.
    fn default_ref(&self, root: &Path) -> impl Future<Output = Option<String>> + Send;
    /// `origin/<branch>` when the clone at `root` has that remote branch.
    /// `None` when it has not, as far as its last fetch knows.
    fn branch_ref(&self, root: &Path, branch: &str) -> impl Future<Output = Option<String>> + Send;
    /// How many bytes are free, for a program that is not root, on the
    /// volume that holds `path`. `None` when it could not be read.
    fn free_bytes(&self, path: &Path) -> impl Future<Output = Option<u64>> + Send;
}

/// The project that is a clone of `repo` (`owner/name`, any case): the
/// first in T3 Code's order, which is its oldest.
pub fn for_repo<'a>(projects: &'a [T3Project], repo: &str) -> Option<&'a T3Project> {
    projects.iter().find(|project| {
        project
            .repo
            .as_deref()
            .is_some_and(|held| held.eq_ignore_ascii_case(repo.trim()))
    })
}

/// The project whose folder is `path` or holds it: the deepest one.
/// `None` for a path that is not absolute, or is in no project.
pub fn containing<'a>(projects: &'a [T3Project], path: &Path) -> Option<&'a T3Project> {
    if !path.is_absolute() {
        return None;
    }
    projects
        .iter()
        .filter(|project| path.starts_with(&project.root))
        .max_by_key(|project| project.root.components().count())
}

/// Where a thread is to be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// What T3 Code is told: a project folder, or a path inside one.
    pub project: String,
    /// The project's own folder.
    pub root: PathBuf,
    /// The GitHub repository the project is a clone of, when known.
    pub repo: Option<String>,
}

/// T3 Code's projects through the app's reader, and git through the
/// commands the app already runs. Desktop only.
pub struct T3Projects {
    cli: crate::t3::T3Cli,
}

impl T3Projects {
    pub fn new() -> Self {
        Self {
            cli: crate::t3::T3Cli::new(),
        }
    }
}

impl Default for T3Projects {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectSource for T3Projects {
    async fn projects(&self) -> AppResult<Option<Vec<T3Project>>> {
        self.cli.projects().await
    }

    async fn default_ref(&self, root: &Path) -> Option<String> {
        crate::run::git::default_remote_branch(&crate::run::host::RealHost, root).await
    }

    async fn branch_ref(&self, root: &Path, branch: &str) -> Option<String> {
        crate::run::git::remote_branch(&crate::run::host::RealHost, root, branch).await
    }

    async fn free_bytes(&self, path: &Path) -> Option<u64> {
        let path = path.to_path_buf();
        tokio::task::spawn_blocking(move || free_bytes_at(&path))
            .await
            .ok()
            .flatten()
    }
}

/// The bytes free for a program that is not root on the volume that holds
/// `path`, from `statvfs`. `None` when it fails.
#[cfg(unix)]
fn free_bytes_at(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `path` is a valid C string that lives across the call, and
    // `stats` is a writable `statvfs` the call fills in; it is read only
    // after the call said it succeeded.
    let done = unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) };
    if done != 0 {
        return None;
    }
    // SAFETY: `statvfs` returned 0, so it filled `stats` in.
    let stats = unsafe { stats.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    let free = (stats.f_bavail as u64).checked_mul(stats.f_frsize as u64)?;
    Some(free)
}

#[cfg(not(unix))]
fn free_bytes_at(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(root: &str, repo: Option<&str>) -> T3Project {
        T3Project {
            root: PathBuf::from(root),
            repo: repo.map(str::to_owned),
        }
    }

    #[test]
    fn should_find_the_first_project_cloned_from_a_repository() {
        let projects = [
            project("/src/scratch", None),
            project("/src/platform", Some("dashpay/platform")),
            project("/src/platform-2", Some("Dashpay/Platform")),
        ];
        assert_eq!(
            for_repo(&projects, " DASHPAY/platform ").map(|p| p.root.as_path()),
            Some(Path::new("/src/platform"))
        );
        assert_eq!(for_repo(&projects, "dashpay/grovedb"), None);
    }

    #[cfg(unix)]
    #[test]
    fn should_read_the_free_space_of_the_volume_a_folder_is_on() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_bytes_at(dir.path()).is_some_and(|free| free > 0));
        assert_eq!(free_bytes_at(Path::new("/no/such/folder/here")), None);
    }

    #[test]
    fn should_find_the_project_a_path_is_in() {
        let projects = [
            project("/src/platform", Some("dashpay/platform")),
            project("/src/platform/packages/app", None),
            project("/src/other", None),
        ];
        let root = |path: &str| containing(&projects, Path::new(path)).map(|p| p.root.clone());
        assert_eq!(root("/src/platform"), Some(PathBuf::from("/src/platform")));
        assert_eq!(
            root("/src/platform/docs/x.md"),
            Some(PathBuf::from("/src/platform"))
        );
        // The deepest project that holds it.
        assert_eq!(
            root("/src/platform/packages/app/src"),
            Some(PathBuf::from("/src/platform/packages/app"))
        );
        // A neighbour whose name only starts the same is not inside.
        assert_eq!(root("/src/platform-2"), None);
        // A project id, or a relative path, names no folder.
        assert_eq!(root("proj_123"), None);
        assert_eq!(root("src/platform"), None);
    }
}
