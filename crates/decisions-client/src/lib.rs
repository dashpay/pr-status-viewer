//! The client side of the decisions register.
//!
//! The app and the command line tool for agents both reach decisions
//! through this crate, so the two cannot drift apart:
//!
//! - [`ServiceClient`] calls the team's service: one generic call for
//!   every endpoint of [`decisions_core::port`], and the change stream.
//! - [`LocalRegister`] is the restricted register on this computer: the
//!   same engine the service runs, over a SQLite file.
//! - [`Outbox`] keeps the filings the service could not be reached for,
//!   and sends them later.
//! - [`Hub`] is the one object both programs use. It sends each call to
//!   the store a decision lives in, and merges the two where a screen
//!   shows both.
//! - [`paths`] says where the files are, and reads the settings and the
//!   tool's token.
//!
//! Rules that must not be broken:
//!
//! - **The text of a restricted decision never reaches the service.** A
//!   filing goes where its visibility says, an `L-` id is only ever asked
//!   of this computer's register, and the one way out is moving it: a
//!   person does ([`Hub::move_to_team`]), or tells an agent to, which core
//!   holds to its limits ([`Hub::move_to_team_by_agent`]).
//! - **Nothing is sent before the address is checked.** `https://` to any
//!   host; `http://` only to this computer, a `.local` name or a Tailscale
//!   address ([`ServiceAddress`]). No redirect is followed.
//! - **This crate never reads the system keychain.** The app keeps its own
//!   token there and hands it in. The tool's token comes from the
//!   environment or from a file only its owner can read.
//! - **A token is never logged or printed.** Every type that holds one
//!   hides it in its `Debug` form.
//! - **Network code never runs in tests.** The network is behind
//!   [`transport::Transport`]; tests use a stand-in.

#![warn(missing_docs)]

pub mod address;
pub mod client;
pub mod hub;
pub mod local;
pub mod outbox;
pub mod paths;
pub mod sse;
pub mod stream;
pub mod transport;

#[cfg(any(test, feature = "testing"))]
pub mod fake;
#[cfg(any(test, feature = "testing"))]
pub mod fixtures;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use address::{AddressError, ServiceAddress};
pub use client::{ClientError, ServiceClient};
pub use hub::{
    AgentMove, ChangeFeed, Connection, ConnectionState, Filed, Hub, HubChange, HubError, HubSetup,
    Merged, MoveReach, MoveStopped, MovedToTeam, OpenError, Service, Unavailable, can_wait,
};
pub use local::LocalRegister;
pub use outbox::{FlushReport, Outbox, OutboxError, Queued, QueuedRequest, Refused, Sent};
pub use paths::{ConfigError, DataDir, PathsError, Settings};
pub use stream::{ServiceChanges, StreamEvent};
