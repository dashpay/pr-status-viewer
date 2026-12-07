//! Finding a GitHub token, in this order: `GH_TOKEN` / `GITHUB_TOKEN`, the
//! app's own "Sign in with GitHub" (kept in the system keychain), then the
//! GitHub CLI (`gh auth token`) on a desktop. A phone has no environment to
//! speak of and no `gh`: there only the app's sign-in counts, and no process
//! is ever started.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{AppError, AppResult};
use crate::github_auth::{AppToken, device};
use crate::model::GithubAuth;
use crate::secrets::{Secret, SecretStore, SystemKeychain};

/// Directories where `gh` usually lives. A GUI app launched from Finder
/// gets a minimal PATH, so these are searched after PATH.
const GH_FALLBACK_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/home/linuxbrew/.linuxbrew/bin",
];

const GH_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) const NO_GH_MESSAGE: &str = "No GitHub token found. Install the GitHub CLI and run \
     `gh auth login` in a terminal, or set the GITHUB_TOKEN environment variable.";
pub(crate) const GH_FAILED_MESSAGE: &str = "The GitHub CLI is not signed in. Run `gh auth login` \
     in a terminal, or set the GITHUB_TOKEN environment variable.";
/// No token where there is no CLI to fall back on (a phone).
pub(crate) const SIGN_IN_MESSAGE: &str = "Sign in with GitHub to see your pull requests.";
/// The same, in a build that has no "Sign in with GitHub" set up.
pub(crate) const NO_SIGN_IN_MESSAGE: &str =
    "This build of PR Status has no way to sign in to GitHub.";

/// A token and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundToken {
    pub token: Secret,
    pub auth: GithubAuth,
    /// For the app's own sign-in: which save the token came from, so a
    /// refusal can be pinned on it (`AppToken::reject`).
    pub app_generation: Option<u64>,
}

/// The environment, then (on a desktop) the GitHub CLI. Never reads the
/// keychain: for tools such as the examples.
pub(crate) async fn resolve() -> AppResult<String> {
    let found = resolve_with(
        |key| std::env::var(key).ok(),
        None::<&AppToken<SystemKeychain>>,
        !crate::platform::IS_PHONE,
    )
    .await?;
    Ok(found.token.expose().to_owned())
}

/// The token to use, in order: `env` (`GH_TOKEN`, then `GITHUB_TOKEN`), the
/// app's sign-in `app` (unless GitHub refused it this run), then `gh auth
/// token` when `use_cli`. Without `use_cli` no process is started, and the
/// error asks for "Sign in with GitHub", never for a terminal.
pub async fn resolve_with<K: SecretStore>(
    env: impl Fn(&str) -> Option<String> + Send + Sync,
    app: Option<&AppToken<K>>,
    use_cli: bool,
) -> AppResult<FoundToken> {
    if let Some(token) = token_from_env(env) {
        return Ok(FoundToken {
            token: Secret::new(token),
            auth: GithubAuth::Environment,
            app_generation: None,
        });
    }
    if let Some(app) = app
        && let Some(current) = app.get().await
    {
        return Ok(FoundToken {
            token: current.token,
            auth: GithubAuth::App,
            app_generation: Some(current.generation),
        });
    }
    if !use_cli {
        let message = if device::client_id().is_some() {
            SIGN_IN_MESSAGE
        } else {
            NO_SIGN_IN_MESSAGE
        };
        return Err(AppError::NotSignedIn(message.to_owned()));
    }
    let candidates = gh_candidates(
        std::env::var_os("PATH"),
        std::env::var_os("HOME").map(PathBuf::from),
    );
    let gh = candidates
        .into_iter()
        .find(|p| is_executable(p))
        .ok_or_else(|| AppError::NotSignedIn(NO_GH_MESSAGE.to_owned()))?;
    Ok(FoundToken {
        token: Secret::new(token_from_gh(&gh).await?),
        auth: GithubAuth::Cli,
        app_generation: None,
    })
}

/// `GH_TOKEN`, then `GITHUB_TOKEN`; blank values do not count.
pub(crate) fn token_from_env(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["GH_TOKEN", "GITHUB_TOKEN"]
        .iter()
        .filter_map(|key| get(key))
        .map(|v| v.trim().to_owned())
        .find(|v| !v.is_empty())
}

/// Every place `gh` might be, in search order, without duplicates.
pub(crate) fn gh_candidates(path_var: Option<OsString>, home: Option<PathBuf>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_var
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(GH_FALLBACK_DIRS.iter().map(PathBuf::from));
    if let Some(home) = home {
        dirs.push(home.join(".local/bin"));
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join("gh");
        if !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

async fn token_from_gh(gh: &Path) -> AppResult<String> {
    let mut cmd = tokio::process::Command::new(gh);
    cmd.args(["auth", "token"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = match tokio::time::timeout(GH_TIMEOUT, cmd.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => {
            log::warn!("could not run {}: {e}", gh.display());
            return Err(AppError::NotSignedIn(NO_GH_MESSAGE.to_owned()));
        }
        Err(_) => {
            log::warn!("{} auth token timed out", gh.display());
            return Err(AppError::NotSignedIn(GH_FAILED_MESSAGE.to_owned()));
        }
    };
    // stdout holds the token: never log it.
    let token = String::from_utf8(output.stdout)
        .ok()
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    if output.status.success() && !token.is_empty() {
        Ok(token)
    } else {
        log::info!("gh auth token exited with {}", output.status);
        Err(AppError::NotSignedIn(GH_FAILED_MESSAGE.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::FakeKeychain;
    use std::collections::HashMap;
    use std::sync::Arc;

    #[test]
    fn env_prefers_gh_token_and_skips_blank() {
        let env: HashMap<&str, &str> = [("GH_TOKEN", "  "), ("GITHUB_TOKEN", "abc\n")].into();
        assert_eq!(
            token_from_env(|k| env.get(k).map(|v| v.to_string())),
            Some("abc".into())
        );
        let env: HashMap<&str, &str> = [("GH_TOKEN", "one"), ("GITHUB_TOKEN", "two")].into();
        assert_eq!(
            token_from_env(|k| env.get(k).map(|v| v.to_string())),
            Some("one".into())
        );
        assert_eq!(token_from_env(|_| None), None);
    }

    #[test]
    fn candidates_search_path_then_fallbacks() {
        let path = std::env::join_paths(["/custom/bin", "/usr/local/bin"]).unwrap();
        let got = gh_candidates(Some(path), Some(PathBuf::from("/home/me")));
        let want: Vec<PathBuf> = [
            "/custom/bin/gh",
            "/usr/local/bin/gh",
            "/opt/homebrew/bin/gh",
            "/usr/bin/gh",
            "/home/linuxbrew/.linuxbrew/bin/gh",
            "/home/me/.local/bin/gh",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn candidates_without_path_or_home() {
        let got = gh_candidates(None, None);
        assert_eq!(got.first(), Some(&PathBuf::from("/opt/homebrew/bin/gh")));
        assert_eq!(got.len(), GH_FALLBACK_DIRS.len());
    }

    fn app_with(token: Option<&str>) -> AppToken<FakeKeychain> {
        let keychain = Arc::new(FakeKeychain::default());
        if let Some(token) = token {
            keychain
                .set(crate::github_auth::store::ACCOUNT, token)
                .unwrap();
        }
        AppToken::new(keychain)
    }

    #[tokio::test]
    async fn the_environment_wins_over_the_app_sign_in() {
        let app = app_with(Some("from-app"));
        let found = resolve_with(
            |k| (k == "GITHUB_TOKEN").then(|| "from-env".to_owned()),
            Some(&app),
            false,
        )
        .await
        .unwrap();
        assert_eq!(found.token.expose(), "from-env");
        assert_eq!(found.auth, GithubAuth::Environment);
        assert_eq!(found.app_generation, None);
    }

    #[tokio::test]
    async fn the_app_sign_in_comes_next() {
        let app = app_with(Some("from-app"));
        let found = resolve_with(|_| None, Some(&app), false).await.unwrap();
        assert_eq!(found.token.expose(), "from-app");
        assert_eq!(found.auth, GithubAuth::App);
        assert_eq!(found.app_generation, Some(0));

        // Refused by GitHub this run: skipped.
        app.reject(0);
        assert!(resolve_with(|_| None, Some(&app), false).await.is_err());
    }

    #[tokio::test]
    async fn without_the_cli_the_error_never_mentions_a_terminal() {
        let app = app_with(None);
        let err = resolve_with(|_| None, Some(&app), false).await.unwrap_err();
        let AppError::NotSignedIn(message) = &err else {
            panic!("expected NotSignedIn, got {err:?}");
        };
        assert!(!message.contains("terminal"), "{message}");
        assert!(!message.contains("gh "), "{message}");
        assert!(message == SIGN_IN_MESSAGE || message == NO_SIGN_IN_MESSAGE);
        let none: Option<&AppToken<FakeKeychain>> = None;
        assert!(resolve_with(|_| None, none, false).await.is_err());
    }

    #[test]
    fn messages_tell_the_user_what_to_do() {
        assert!(NO_GH_MESSAGE.contains("gh auth login"));
        assert!(NO_GH_MESSAGE.contains("GITHUB_TOKEN"));
        assert!(GH_FAILED_MESSAGE.contains("gh auth login"));
    }
}
