//! Learns from T3 Code which of its threads are tied to which pull request,
//! and whether each is working, waiting or idle.
//!
//! Where it comes from:
//! - Threads: T3 Code's own command, `t3 thread list --json --project
//!   <dir>` ([`cli`]), one call per T3 project whose clone's `origin` is a
//!   repo the app tracks or follows. The command asks the running T3 Code
//!   server; when T3 Code is not running, or the command fails for every
//!   project, the read is an error and the app shows no threads.
//! - Projects: the command cannot list them, so the project directories
//!   still come from T3 Code's database, opened read-only ([`projects`]).
//!   `run/` uses the same list to find a project's local clone.
//!
//! The output has no stability promise and is parsed tolerantly
//! ([`parse`]). Each thread gives its `status` (`running` is working,
//! `waiting` is waiting on a background task such as a pull request watch,
//! anything else is idle), `settled`, `updatedAt`, and its GitHub pull
//! requests from `pullRequests` (each with `watching`) and
//! `linkedPullRequest`.
//!
//! What is missed:
//! - Delegated and subagent threads: the command lists a project's
//!   top-level threads only. A parent's own status covers the work it
//!   delegated (a waiting parent with an unfinished `subagent` task counts
//!   as working, see [`parse`]), but a pull request linked only on a child
//!   thread is not seen.
//! - Threads in a T3 project whose directory is not a clone of a tracked or
//!   followed GitHub repo (a scratch folder, an unrelated repo), even when
//!   they link a tracked pull request.
//!
//! Reading never changes anything in T3 Code: it runs `thread list` (and
//! `thread show` for a thread the decisions runner follows), and the
//! database is opened read-only.
//!
//! Acting is separate and narrow ([`actions`]): the decisions runner may
//! start a thread, send a message to one and ask one to hand in data,
//! through `thread start` and `thread send`, only while the person has
//! turned on "This computer carries out decisions". [`cli::run`] is the one function that starts the
//! `t3` command, [`cli::ALLOWED_SUBCOMMANDS`] is everything it can be asked
//! for, and an acting subcommand needs a permit only the runner can make.
//! Nothing ever writes to T3 Code's files, and a phone never acts.

pub mod actions;
pub mod cli;
pub mod parse;
pub mod projects;
pub mod remote;

#[cfg(test)]
mod tests;

use chrono::{DateTime, Utc};

use crate::model::T3ThreadState;

pub use cli::{T3Cli, T3Project, default_cli_path};
pub use projects::{T3Reader, default_db_path};

/// One T3 Code thread tied to one pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct T3Link {
    /// `owner/name` as T3 Code recorded it.
    pub repo: String,
    pub number: u64,
    pub thread_id: String,
    pub title: String,
    pub state: T3ThreadState,
    /// T3 Code watches this pull request for the thread.
    pub watching: bool,
    /// When the thread last changed.
    pub last_active_at: Option<DateTime<Utc>>,
    /// The computer the thread runs on, as its T3 Code calls itself, for a
    /// thread read from T3 Code on another computer ([`remote`]). `None`
    /// for this computer's T3 Code.
    pub environment: Option<String>,
}

/// This computer's links and those from T3 Code on another computer, as
/// one list. A thread in both (same id) counts once, as its most recently
/// updated copy (this computer's on a tie). `None` when neither was read.
/// Sorted like [`parse::links_of`].
pub fn combine_links(local: Option<&[T3Link]>, remote: Option<&[T3Link]>) -> Option<Vec<T3Link>> {
    if local.is_none() && remote.is_none() {
        return None;
    }
    let local = local.unwrap_or_default();
    let remote = remote.unwrap_or_default();
    // Every link of a thread carries the thread's own `updatedAt`.
    let updated = |links: &[T3Link], id: &str| {
        links
            .iter()
            .find(|l| l.thread_id == id)
            .map(|l| l.last_active_at)
    };
    let remote_wins = |id: &str| match (updated(local, id), updated(remote, id)) {
        (Some(ours), Some(theirs)) => theirs > ours,
        (None, _) => true,
        (Some(_), None) => false,
    };
    let mut out: Vec<T3Link> = local
        .iter()
        .filter(|l| !remote_wins(&l.thread_id))
        .chain(remote.iter().filter(|l| remote_wins(&l.thread_id)))
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        (a.repo.to_ascii_lowercase(), a.number, &a.thread_id).cmp(&(
            b.repo.to_ascii_lowercase(),
            b.number,
            &b.thread_id,
        ))
    });
    Some(out)
}
