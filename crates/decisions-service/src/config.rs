//! Configuration, read from the environment (or the matching flags).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use clap::Args;
use decisions_core::api::GoogleClient;
use decisions_core::nudge::Detail;

/// The folder under the platform's data folder that holds the database
/// when nobody says where it goes.
pub const DATA_FOLDER: &str = "org.dash.decisions";

/// The database file's name there.
pub const DATABASE_FILE: &str = "decisions.sqlite3";

/// Something in the configuration is wrong. The message says what, and
/// never repeats a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ConfigError(pub String);

/// Where the database file is.
#[derive(Debug, Clone, Args)]
pub struct DbArgs {
    /// The SQLite database file. Keep it on a local disk: write-ahead
    /// logging needs real file locks. When not set, it is
    /// `decisions.sqlite3` in the platform's data folder for
    /// `org.dash.decisions`.
    #[arg(long, env = "DECISIONS_DB", global = true)]
    pub db: Option<PathBuf>,
}

impl DbArgs {
    /// The database file to use: the one named, or the default, whose
    /// folder is made first, for its owner only.
    pub fn resolve(&self) -> Result<PathBuf, ConfigError> {
        match &self.db {
            Some(path) => Ok(path.clone()),
            None => {
                let folder = dirs::data_dir()
                    .ok_or_else(|| {
                        ConfigError(
                            "this system has no data folder; set DECISIONS_DB to the database file"
                                .to_owned(),
                        )
                    })?
                    .join(DATA_FOLDER);
                create_private_folder(&folder).map_err(|error| {
                    ConfigError(format!("could not create {}: {error}", folder.display()))
                })?;
                Ok(folder.join(DATABASE_FILE))
            }
        }
    }
}

/// Makes a folder, and the ones above it, readable by its owner only.
#[cfg(unix)]
pub fn create_private_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
}

/// Makes a folder and the ones above it.
#[cfg(not(unix))]
pub fn create_private_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)
}

/// What `serve` needs.
#[derive(Debug, Clone, Args)]
pub struct ServeConfig {
    /// The address the HTTP server listens on. The loopback address by
    /// default: the service first runs on its owner's own computer, and on
    /// a server it sits behind a web server that holds the certificate.
    #[arg(long, env = "DECISIONS_BIND", default_value = "127.0.0.1:8787")]
    pub bind: SocketAddr,

    /// A folder of the web page's files. When set, they are served at `/`.
    #[arg(long, env = "DECISIONS_SITE_DIR")]
    pub site_dir: Option<PathBuf>,

    /// The largest request body accepted, in bytes.
    #[arg(long, env = "DECISIONS_BODY_LIMIT", default_value_t = 2 * 1024 * 1024)]
    pub body_limit: usize,

    /// Set to 1 when the service sits behind a web server of ours that
    /// sets `X-Forwarded-For`. Only then is that header believed, for
    /// rate limits; otherwise the address of the connection is used.
    #[arg(long, env = "DECISIONS_TRUSTED_PROXY")]
    pub trusted_proxy: bool,

    #[command(flatten)]
    pub signin: SignInArgs,

    #[command(flatten)]
    pub slack: SlackArgs,

    #[command(flatten)]
    pub google: GoogleArgs,

    #[command(flatten)]
    pub backup: BackupArgs,
}

/// The folder beside the database that backups go to when nobody says.
pub const BACKUP_FOLDER: &str = "backups";

/// The service's own backups. They are always on.
#[derive(Debug, Clone, Default, Args)]
pub struct BackupArgs {
    /// The folder for the copy of the database made every six hours and
    /// kept for a week. When not set, it is `backups` beside the database.
    /// Name a folder on another disk to survive the loss of the first.
    #[arg(long, env = "DECISIONS_BACKUP_DIR")]
    pub backup_dir: Option<PathBuf>,
}

impl BackupArgs {
    /// The folder to use for the database file at `db`.
    pub fn folder(&self, db: &Path) -> PathBuf {
        match &self.backup_dir {
            Some(folder) => folder.clone(),
            None => db.with_file_name(BACKUP_FOLDER),
        }
    }
}

/// A credential: never printed, whether by `Debug` or in a log line.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    /// Wraps a secret value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value, to send to whoever it is a secret with. Never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }

    fn parse(value: &str) -> Result<Self, String> {
        Ok(Self::new(value))
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

/// "Sign in with GitHub", through a GitHub App with no permissions. All of
/// it unset leaves sign-in off; part of it set is a mistake, and the
/// service refuses to start.
#[derive(Debug, Clone, Default, Args)]
pub struct SignInArgs {
    /// The sign-in App's client id (not its numeric App id).
    #[arg(long, env = "DECISIONS_SIGNIN_CLIENT_ID")]
    pub signin_client_id: Option<String>,

    /// A file that holds the sign-in App's client secret, such as a
    /// mounted secret. Preferred to passing the secret itself.
    #[arg(long, env = "DECISIONS_SIGNIN_CLIENT_SECRET_FILE")]
    pub signin_client_secret_file: Option<PathBuf>,

    /// The sign-in App's client secret itself.
    #[arg(
        long,
        env = "DECISIONS_SIGNIN_CLIENT_SECRET",
        hide_env_values = true,
        value_parser = Secret::parse
    )]
    pub signin_client_secret: Option<Secret>,

    /// The origin the page is served from, such as
    /// `https://decisions.example.org`. GitHub sends people back to
    /// `<origin>/auth/callback`, and a request that changes anything with
    /// a browser session must come from exactly this origin.
    #[arg(long, env = "DECISIONS_PUBLIC_ORIGIN")]
    pub public_origin: Option<String>,
}

/// Sign-in, configured and checked.
#[derive(Debug, Clone)]
pub struct SignInConfig {
    /// The App's client id.
    pub client_id: String,
    /// The App's client secret.
    pub client_secret: Secret,
    /// Scheme, host and port only, as a browser sends it in `Origin`.
    pub origin: String,
}

impl SignInConfig {
    /// The one callback address: registered with the App, sent with every
    /// sign-in, never taken from a request.
    pub fn redirect_uri(&self) -> String {
        format!("{}{}", self.origin, crate::auth::CALLBACK_PATH)
    }
}

impl SignInArgs {
    /// `None` when sign-in is off: nothing of it is configured.
    pub fn resolve(&self) -> Result<Option<SignInConfig>, ConfigError> {
        let secret = match (&self.signin_client_secret_file, &self.signin_client_secret) {
            (Some(_), Some(_)) => {
                return Err(ConfigError(
                    "set DECISIONS_SIGNIN_CLIENT_SECRET_FILE or DECISIONS_SIGNIN_CLIENT_SECRET, not both"
                        .to_owned(),
                ));
            }
            (Some(path), None) => {
                // The error names the file and the kind of failure, never
                // what the file holds.
                let raw = std::fs::read_to_string(path).map_err(|error| {
                    ConfigError(format!("reading {}: {}", path.display(), error.kind()))
                })?;
                Some(Secret::new(raw.trim()))
            }
            (None, Some(secret)) => Some(Secret::new(secret.expose().trim())),
            (None, None) => None,
        };
        let (client_id, secret, origin) = match (
            &self.signin_client_id,
            secret,
            &self.public_origin,
        ) {
            (None, None, None) => return Ok(None),
            (Some(id), Some(secret), Some(origin)) => (id, secret, origin),
            _ => {
                return Err(ConfigError(
                        "sign-in needs DECISIONS_SIGNIN_CLIENT_ID, a client secret and DECISIONS_PUBLIC_ORIGIN together, or none of them"
                            .to_owned(),
                    ));
            }
        };
        if !is_client_id(client_id) {
            return Err(ConfigError(
                "DECISIONS_SIGNIN_CLIENT_ID is not a GitHub client id".to_owned(),
            ));
        }
        if secret.expose().is_empty() {
            return Err(ConfigError("the sign-in client secret is empty".to_owned()));
        }
        if !is_origin(origin) {
            return Err(ConfigError(
                "DECISIONS_PUBLIC_ORIGIN must be an origin such as https://decisions.example.org: https (http only for this computer itself), a lower-case host, an optional port, no path and no slash at the end"
                    .to_owned(),
            ));
        }
        Ok(Some(SignInConfig {
            client_id: client_id.clone(),
            client_secret: secret,
            origin: origin.clone(),
        }))
    }
}

/// Slack nudges: a direct message when an expectation or a question lands
/// on someone. Off unless a bot token is set.
#[derive(Debug, Clone, Default, Args)]
pub struct SlackArgs {
    /// A file that holds the Slack app's bot token (`xoxb-...`), such as a
    /// mounted secret. Preferred to passing the token itself.
    #[arg(long, env = "DECISIONS_SLACK_TOKEN_FILE")]
    pub slack_token_file: Option<PathBuf>,

    /// The Slack app's bot token itself.
    #[arg(
        long,
        env = "DECISIONS_SLACK_TOKEN",
        hide_env_values = true,
        value_parser = Secret::parse
    )]
    pub slack_token: Option<Secret>,

    /// How much of an expectation or a question a nudge carries: `full`
    /// (who, the date and its words) or `brief` (who and the date only).
    #[arg(long, env = "DECISIONS_SLACK_DETAIL", default_value = "full", value_parser = parse_detail)]
    pub slack_detail: Detail,
}

fn parse_detail(text: &str) -> Result<Detail, String> {
    Detail::parse(text).ok_or_else(|| "use full or brief".to_owned())
}

/// Slack nudges, configured and checked.
#[derive(Debug, Clone)]
pub struct SlackConfig {
    /// The app's bot token.
    pub token: Secret,
    /// How much of a record a nudge carries.
    pub detail: Detail,
}

impl SlackArgs {
    /// `None` when nudges are off: no token is set, or its file is empty
    /// (as a deploy leaves it when it could not fetch one, so that a Slack
    /// problem never stops the register).
    pub fn resolve(&self) -> Result<Option<SlackConfig>, ConfigError> {
        let token = match (&self.slack_token_file, &self.slack_token) {
            (Some(_), Some(_)) => {
                return Err(ConfigError(
                    "set DECISIONS_SLACK_TOKEN_FILE or DECISIONS_SLACK_TOKEN, not both".to_owned(),
                ));
            }
            (Some(path), None) => {
                // The error names the file and the kind of failure, never
                // what the file holds.
                let raw = std::fs::read_to_string(path).map_err(|error| {
                    ConfigError(format!("reading {}: {}", path.display(), error.kind()))
                })?;
                if raw.trim().is_empty() {
                    return Ok(None);
                }
                Secret::new(raw.trim())
            }
            (None, Some(token)) => Secret::new(token.expose().trim()),
            (None, None) => return Ok(None),
        };
        if !is_bot_token(token.expose()) {
            return Err(ConfigError(
                "the Slack token must be the app's bot token, which starts with xoxb-".to_owned(),
            ));
        }
        Ok(Some(SlackConfig {
            token,
            detail: self.slack_detail,
        }))
    }
}

/// The team's Google OAuth client (a Desktop app client), which the
/// service hands to each person's own app so that it can sign them in to
/// Google and read their meetings. Set once here, by the operator: nobody
/// copies it into a file on their own computer. Unset, the service hands
/// out none and reading meetings from Google Meet is not set up.
#[derive(Debug, Clone, Default, Args)]
pub struct GoogleArgs {
    /// The Google OAuth client's id, such as
    /// `123456789-abc.apps.googleusercontent.com`.
    #[arg(long, env = "DECISIONS_GOOGLE_CLIENT_ID")]
    pub google_client_id: Option<String>,

    /// A file that holds that client's secret, such as a mounted secret.
    /// Preferred to passing the secret itself.
    #[arg(long, env = "DECISIONS_GOOGLE_CLIENT_SECRET_FILE")]
    pub google_client_secret_file: Option<PathBuf>,

    /// That client's secret itself.
    #[arg(
        long,
        env = "DECISIONS_GOOGLE_CLIENT_SECRET",
        hide_env_values = true,
        value_parser = Secret::parse
    )]
    pub google_client_secret: Option<Secret>,
}

impl GoogleArgs {
    /// `None` when no Google client is handed out: no client id is set, or
    /// it is blank. A secret without an id is a mistake, and so is an id
    /// or a secret that could not be Google's. A secret file that is empty
    /// counts as no secret (as a deploy leaves it when it could not fetch
    /// one): the client is then handed out without one, and Google refuses
    /// the sign-in if the client needs it, which never stops the register.
    pub fn resolve(&self) -> Result<Option<GoogleClient>, ConfigError> {
        let secret = match (&self.google_client_secret_file, &self.google_client_secret) {
            (Some(_), Some(_)) => {
                return Err(ConfigError(
                    "set DECISIONS_GOOGLE_CLIENT_SECRET_FILE or DECISIONS_GOOGLE_CLIENT_SECRET, not both"
                        .to_owned(),
                ));
            }
            (Some(path), None) => {
                // The error names the file and the kind of failure, never
                // what the file holds.
                let raw = std::fs::read_to_string(path).map_err(|error| {
                    ConfigError(format!("reading {}: {}", path.display(), error.kind()))
                })?;
                Some(raw)
            }
            (None, Some(secret)) => Some(secret.expose().to_owned()),
            (None, None) => None,
        };
        let id = self.google_client_id.as_deref().unwrap_or_default();
        let Some(client) = GoogleClient::from_setting(id, secret.as_deref()) else {
            return match secret.as_deref().map(str::trim) {
                Some(secret) if !secret.is_empty() => Err(ConfigError(
                    "a Google client secret is set without DECISIONS_GOOGLE_CLIENT_ID".to_owned(),
                )),
                _ => Ok(None),
            };
        };
        if !client.is_well_formed() {
            return Err(ConfigError(
                "DECISIONS_GOOGLE_CLIENT_ID and the Google client secret must be plain text without spaces, as Google issues them"
                    .to_owned(),
            ));
        }
        Ok(Some(client))
    }
}

/// A Slack bot token: `xoxb-` and then letters, digits and hyphens. A
/// user's token (`xoxp-`) would send as that person, and is refused.
fn is_bot_token(text: &str) -> bool {
    text.strip_prefix("xoxb-").is_some_and(|rest| {
        (10..=250).contains(&rest.len())
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// GitHub's client ids are short and alphanumeric, older ones with a dot.
/// Anything else would need escaping in the path of the call that revokes
/// a token. Starting with a letter or digit, it can never be a `.` or `..`
/// path segment either.
fn is_client_id(text: &str) -> bool {
    text.len() <= 100
        && text
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

/// An origin exactly as a browser writes it in `Origin`:
/// `https://host[:port]`, lower case, no default port, no path. Plain
/// `http` only for the loopback host, where browsers still keep `Secure`
/// cookies, so sign-in can be tried on one's own computer.
pub fn is_origin(text: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(text) else {
        return false;
    };
    let secure = match url.scheme() {
        "https" => true,
        "http" => matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
        _ => false,
    };
    secure && url.origin().ascii_serialization() == text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(id: Option<&str>, secret: Option<&str>, origin: Option<&str>) -> SignInArgs {
        SignInArgs {
            signin_client_id: id.map(String::from),
            signin_client_secret_file: None,
            signin_client_secret: secret.map(Secret::new),
            public_origin: origin.map(String::from),
        }
    }

    #[test]
    fn should_leave_sign_in_off_when_nothing_is_set() {
        assert!(args(None, None, None).resolve().unwrap().is_none());
    }

    #[test]
    fn should_turn_sign_in_on_only_when_all_of_it_is_set() {
        let on = args(
            Some("Iv23liTEST"),
            Some(" s3cret\n"),
            Some("https://d.example.org"),
        )
        .resolve()
        .unwrap()
        .unwrap();
        assert_eq!(on.client_id, "Iv23liTEST");
        assert_eq!(on.client_secret.expose(), "s3cret");
        assert_eq!(on.redirect_uri(), "https://d.example.org/auth/callback");
        for partial in [
            args(Some("Iv23liTEST"), None, None),
            args(None, Some("s3cret"), None),
            args(None, None, Some("https://d.example.org")),
            args(Some("Iv23liTEST"), Some("s3cret"), None),
        ] {
            let error = partial.resolve().unwrap_err();
            assert!(error.0.contains("together"), "{error}");
        }
    }

    #[test]
    fn should_refuse_a_bad_client_id_an_empty_secret_and_a_bad_origin() {
        let origin = Some("https://d.example.org");
        assert!(args(Some("a/b"), Some("s"), origin).resolve().is_err());
        assert!(args(Some(".."), Some("s"), origin).resolve().is_err());
        assert!(
            args(Some("Iv1.8a61"), Some("  "), origin)
                .resolve()
                .is_err()
        );
        assert!(
            args(Some("Iv1.8a61"), Some("s"), Some("https://d.example.org/"))
                .resolve()
                .is_err()
        );
    }

    #[test]
    fn should_read_the_secret_from_a_file_and_never_from_both() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("secret");
        std::fs::write(&path, "from-the-file\n").unwrap();
        let mut both = args(
            Some("Iv23liTEST"),
            Some("s3cret"),
            Some("https://d.example.org"),
        );
        both.signin_client_secret_file = Some(path.clone());
        assert!(both.resolve().unwrap_err().0.contains("not both"));
        let mut file = args(Some("Iv23liTEST"), None, Some("https://d.example.org"));
        file.signin_client_secret_file = Some(path);
        assert_eq!(
            file.resolve().unwrap().unwrap().client_secret.expose(),
            "from-the-file"
        );
        let mut missing = args(Some("Iv23liTEST"), None, Some("https://d.example.org"));
        missing.signin_client_secret_file = Some(folder.path().join("nothing"));
        assert!(missing.resolve().unwrap_err().0.contains("reading"));
    }

    /// The configured origin is compared byte for byte with the browser's
    /// `Origin` header, so it must be written exactly as browsers write it.
    #[test]
    fn should_take_an_origin_only_as_a_browser_writes_it() {
        for good in [
            "https://decisions.example.org",
            "https://decisions.example.org:8443",
            "http://localhost:8787",
            "http://127.0.0.1:8787",
        ] {
            assert!(is_origin(good), "{good}");
        }
        for bad in [
            "https://decisions.example.org/",
            "https://decisions.example.org/path",
            "https://Decisions.Example.org",
            "https://decisions.example.org:443",
            "http://decisions.example.org",
            "decisions.example.org",
            "ftp://decisions.example.org",
            "",
        ] {
            assert!(!is_origin(bad), "{bad}");
        }
    }

    #[test]
    fn should_never_print_a_secret() {
        let secret = Secret::new("the-client-secret");
        assert_eq!(format!("{secret:?}"), "Secret(hidden)");
        let on = args(
            Some("Iv23liTEST"),
            Some("the-client-secret"),
            Some("https://d.example.org"),
        )
        .resolve()
        .unwrap();
        assert!(!format!("{on:?}").contains("the-client-secret"));
    }

    fn slack(token: Option<&str>) -> SlackArgs {
        SlackArgs {
            slack_token_file: None,
            slack_token: token.map(Secret::new),
            slack_detail: Detail::Full,
        }
    }

    #[test]
    fn should_leave_nudges_off_without_a_token_and_take_only_a_bot_token() {
        assert!(slack(None).resolve().unwrap().is_none());
        let on = slack(Some(" xoxb-1234-5678-abcdefghij\n"))
            .resolve()
            .unwrap()
            .unwrap();
        assert_eq!(on.token.expose(), "xoxb-1234-5678-abcdefghij");
        assert_eq!(on.detail, Detail::Full);
        for bad in [
            "xoxp-1234-5678-abcdefghij",
            "xoxb-",
            "xoxb-short",
            "token",
            "xoxb-1234 5678 abcdefghij",
        ] {
            // One fixed sentence, so nothing of what was given is in it.
            let error = slack(Some(bad)).resolve().unwrap_err();
            assert_eq!(
                error.0, "the Slack token must be the app's bot token, which starts with xoxb-",
                "{bad}"
            );
        }
    }

    #[test]
    fn should_read_the_slack_token_from_a_file_and_never_from_both() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("slack-token");
        std::fs::write(&path, "xoxb-1234-5678-fromthefile\n").unwrap();
        let mut file = slack(None);
        file.slack_token_file = Some(path.clone());
        assert_eq!(
            file.resolve().unwrap().unwrap().token.expose(),
            "xoxb-1234-5678-fromthefile"
        );
        // An empty file leaves nudges off.
        std::fs::write(&path, "\n").unwrap();
        assert!(file.resolve().unwrap().is_none());
        std::fs::write(&path, "xoxb-1234-5678-fromthefile\n").unwrap();
        let mut both = slack(Some("xoxb-1234-5678-abcdefghij"));
        both.slack_token_file = Some(path);
        assert!(both.resolve().unwrap_err().0.contains("not both"));
        let on = slack(Some("xoxb-1234-5678-abcdefghij")).resolve().unwrap();
        assert!(!format!("{on:?}").contains("xoxb"));
    }

    fn google(id: Option<&str>, secret: Option<&str>) -> GoogleArgs {
        GoogleArgs {
            google_client_id: id.map(String::from),
            google_client_secret_file: None,
            google_client_secret: secret.map(Secret::new),
        }
    }

    #[test]
    fn should_hand_out_no_google_client_unless_an_id_is_set() {
        assert!(google(None, None).resolve().unwrap().is_none());
        assert!(google(Some("  "), None).resolve().unwrap().is_none());
        // A secret that belongs to no client is a mistake, not "off".
        let error = google(None, Some("GOCSPX-abc")).resolve().unwrap_err();
        assert!(error.0.contains("without DECISIONS_GOOGLE_CLIENT_ID"));
        assert!(!error.0.contains("GOCSPX"));
    }

    #[test]
    fn should_take_the_google_client_trimmed_with_or_without_a_secret() {
        let with = google(
            Some(" 123-abc.apps.googleusercontent.com\n"),
            Some(" GOCSPX-abc_def\n"),
        )
        .resolve()
        .unwrap()
        .unwrap();
        assert_eq!(with.client_id, "123-abc.apps.googleusercontent.com");
        assert_eq!(with.client_secret.as_deref(), Some("GOCSPX-abc_def"));
        assert!(!format!("{with:?}").contains("GOCSPX"));
        let without = google(Some("123-abc.apps.googleusercontent.com"), Some("  "))
            .resolve()
            .unwrap()
            .unwrap();
        assert_eq!(without.client_secret, None);
        // What could not be Google's is refused, and never repeated.
        for bad in [
            google(Some("two words"), None),
            google(Some("123-abc.apps.googleusercontent.com"), Some("a b")),
        ] {
            let error = bad.resolve().unwrap_err();
            assert!(error.0.contains("plain text"), "{error}");
        }
    }

    #[test]
    fn should_read_the_google_client_secret_from_a_file_and_never_from_both() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("google-client-secret");
        std::fs::write(&path, "GOCSPX-fromthefile\n").unwrap();
        let mut file = google(Some("123-abc.apps.googleusercontent.com"), None);
        file.google_client_secret_file = Some(path.clone());
        assert_eq!(
            file.resolve().unwrap().unwrap().client_secret.as_deref(),
            Some("GOCSPX-fromthefile")
        );
        // An empty file is no secret: the client is still handed out.
        std::fs::write(&path, "\n").unwrap();
        assert_eq!(file.resolve().unwrap().unwrap().client_secret, None);
        // A file that is not there stops the start, and says which file.
        let mut missing = google(Some("123-abc.apps.googleusercontent.com"), None);
        missing.google_client_secret_file = Some(folder.path().join("nothing-here"));
        assert!(missing.resolve().unwrap_err().0.contains("nothing-here"));
        let mut both = google(
            Some("123-abc.apps.googleusercontent.com"),
            Some("GOCSPX-abc"),
        );
        both.google_client_secret_file = Some(path);
        assert!(both.resolve().unwrap_err().0.contains("not both"));
    }

    #[test]
    fn should_use_the_named_database_file_as_it_is() {
        let named = DbArgs {
            db: Some(PathBuf::from("/tmp/somewhere/register.sqlite3")),
        };
        assert_eq!(
            named.resolve().unwrap(),
            PathBuf::from("/tmp/somewhere/register.sqlite3")
        );
    }

    #[cfg(unix)]
    #[test]
    fn should_make_the_data_folder_for_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let made = folder.path().join("a").join(DATA_FOLDER);
        create_private_folder(&made).unwrap();
        let mode = std::fs::metadata(&made).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        // Making it again is fine.
        create_private_folder(&made).unwrap();
    }
}
