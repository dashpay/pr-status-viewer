//! "Sign in with GitHub": the app's own GitHub sign-in, for where there is
//! no `gh` CLI and no environment (a phone), and as an option on a desktop.
//!
//! - [`device`]: GitHub's OAuth device flow as plain values (requests and
//!   parsed answers), and the build's OAuth App client id
//!   ([`device::CLIENT_ID`], or `PR_STATUS_GITHUB_CLIENT_ID` at build time).
//! - [`flow`]: one sign-in at a time; polls in the background, keeps the
//!   token only when it has the `repo` scope and works.
//! - [`store`]: the token, in the system keychain only (service
//!   `org.dash.prstatus`, account `github`), read once per run.
//!
//! The HTTP goes through the same small trait as T3 Code on another
//! computer ([`crate::t3::remote::http::RemoteHttp`]: no redirects, bounded
//! answers), so tests use its fake and never reach GitHub.
//!
//! Where the GitHub client's token comes from, in order: `GH_TOKEN` /
//! `GITHUB_TOKEN`, this sign-in, then `gh auth token` on a desktop
//! (`github::token`).

pub mod device;
pub mod flow;
pub mod store;

pub use flow::GithubSignIns;
pub use store::AppToken;
