//! The decisions register's engine: every call of the contract in
//! [`decisions_core::port`], over one SQLite file, with no HTTP in it.
//!
//! Two things use it, and so behave the same: the team's web service (ids
//! `D-<number>`), and each person's own computer for local decisions
//! that never leave it (ids `L-<number>`), where a command line tool and
//! the app call it directly.
//!
//! - [`SqliteStore`] opens the file and keeps its tables up to date.
//! - [`Register`] is the engine: one method per call. Each takes the
//!   [`Caller`], the ids from the path, the request, and the current time.
//!   Nothing in this crate reads a clock.
//! - Every rule about a decision is core's. The engine loads, asks core,
//!   and stores what core allowed.
//! - Changes are numbered. [`Register::subscribe`] hands them out as they
//!   happen, and [`Register::changes_after`] replays them from the file.

#![warn(missing_docs)]

mod engine;
mod fail;
mod rows;
mod secret;
mod store;
#[cfg(test)]
mod testing;
mod text;

pub use engine::{
    Caller, Change, Marks, PRELOGIN_LIFETIME, PreLogin, Register, SESSION_LIFETIME, TickReport,
};
pub use secret::{TOKEN_PREFIX, is_random_id, random_id};
pub use store::{SqliteStore, StoreError};
