//! The Decisions area's backend: the register of decisions that only a
//! person can take, as the UI in `src/decisions/` reaches it.
//!
//! The app holds no rule about a decision. Every rule is core's
//! (`crates/decisions-core`), applied by the register a decision lives in:
//! the team's service, or the register kept on this computer for
//! restricted decisions. `decisions_client::Hub` routes each call to the
//! right one and merges the two where a screen shows both. This module
//! connects the UI to the hub and adds what only the app knows.
//!
//! - `service.rs`: the connection. The service's address (the config), the
//!   device token (the system keychain, never the config, an event or the
//!   log), the hub built from them and the viewer's GitHub login, and the
//!   change feed that becomes the `decisions-changed` event.
//! - `api.rs` and `commands.rs`: every command of `TAURI_CONTRACT` in
//!   `src/decisions/api.ts`, as a method and as its thin Tauri wrapper.
//!   Errors are core's `ApiError` body.
//! - `types.rs`: the few types the UI defines itself.
//! - `goals.rs`: the Goals view, built by a pure function.
//! - `observe.rs`: tells the registers the state of the pull requests
//!   decisions link to, after each sync.
//! - `roadmap.rs`: the import of the roadmap. Tells the team's register
//!   what the app sees of the GitHub issues labelled as roadmap epics, at
//!   most every thirty minutes per project. Read-only on GitHub.
//! - `source.rs`: the seams: the rest of the app (`AppSide`), the hub
//!   builder, the events, and what the commands ask of the runner.
//! - `runner/` (desktop only): carries decisions out through T3 Code. Off
//!   by default, and the only code in the app that acts in T3 Code.
//!
//! Rules that must not be broken:
//!
//! - **Never log a token.** The token goes from the paste to the keychain
//!   and to the client, and nowhere else.
//! - **The text of a restricted decision never leaves this computer.** The
//!   hub sees to it; do not add a path around the hub.
//! - **A phone never acts and keeps no register.** `runner/` is not part of
//!   a phone build, and the hub is built without a local register and
//!   without a file there.
//! - **Nothing here calls a real decisions service, GitHub or T3 Code in
//!   tests.** The hub is built over the service run in process
//!   (`decisions-client`'s `testing` feature), and everything else is a
//!   fake.

pub mod api;
pub mod commands;
pub mod goals;
pub mod items;
pub mod observe;
pub mod roadmap;
#[cfg(not(mobile))]
pub mod runner;
pub mod service;
pub mod source;
pub mod types;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

pub use service::{Decisions, token_account};
pub use source::{
    AppSide, DecisionsEvents, HubBuilder, RealHubs, RunnerSide, TauriDecisionsEvents,
};
