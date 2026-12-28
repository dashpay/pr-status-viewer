//! The team's decisions register as a small web service.
//!
//! It serves every call of [`decisions_core::port`] over HTTP by running
//! the engine in `decisions-register`, and adds only what a transport
//! needs: who is calling, rate limits, the change stream as server-sent
//! events, the feed's entity tags, "Sign in with GitHub" for browsers, and
//! an optional static site. It holds no rule about decisions.
//!
//! What it never does:
//!
//! - Answer anyone who is not signed in, apart from the health call and
//!   the sign-in routes. Not a decision, not a count, not whether a thing
//!   exists.
//! - Hold a credential that reaches a repository, or write to GitHub. The
//!   sign-in App has no permissions, and its token is revoked at once.
//! - Talk to T3 Code. Only a person's own computer does.
//! - Send anything to Slack but a nudge about an expectation or a question
//!   to the person it waits on, and only when the operator gave it a bot
//!   token ([`nudge`], [`slack`]).
//! - See a local decision: the engine refuses one in a team register.

pub mod app;
pub mod auth;
pub mod backup;
pub mod config;
pub mod feed;
pub mod github;
pub mod limit;
pub mod nudge;
pub mod operator;
pub mod routes;
pub mod site;
pub mod slack;
pub mod stream;

use std::path::Path;

use decisions_core::StoreKind;
use decisions_register::{Register, SqliteStore, StoreError};

/// Opens the team's register in the database file at `path`, creating the
/// file when it is not there.
pub fn open_register(path: &Path) -> Result<Register, StoreError> {
    Register::new(SqliteStore::open(path)?, StoreKind::Service)
}
