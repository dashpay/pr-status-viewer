//! Where the client keeps its files, and the settings and the token read
//! from them.
//!
//! Everything is in one folder, `decisions/` inside the app's config
//! folder (`~/Library/Application Support/org.dash.prstatus/` on macOS,
//! `$XDG_CONFIG_HOME/org.dash.prstatus/` or `~/.config/org.dash.prstatus/`
//! on Linux), which only its owner can enter:
//!
//! - `local.sqlite3`: the restricted register.
//! - `outbox.sqlite3`: filings that wait for the service.
//! - `settings.json`: the service's address and the person's GitHub login.
//! - `agent-token`: the token of the tool agents use. An agent device's
//!   token, never a person's: the app keeps its own in the system
//!   keychain and hands it in, and nothing here reads the keychain.
//!
//! The environment wins over the files: `DECISIONS_URL` over the address
//! in `settings.json`, `DECISIONS_TOKEN` over `agent-token`.
//!
//! Every function takes the folder it works in, so tests use a temporary
//! one.

use std::io::Write;
use std::path::{Path, PathBuf};

use decisions_core::api::DeviceToken;
use decisions_core::ids::Login;
use serde_json::{Map, Value};

use crate::address::{AddressError, ServiceAddress};

/// The app's folder inside the system's config folder.
pub const APP_FOLDER: &str = "org.dash.prstatus";
/// The client's folder inside the app's.
pub const DATA_FOLDER: &str = "decisions";
/// The file of the restricted register.
pub const LOCAL_REGISTER_FILE: &str = "local.sqlite3";
/// The file of the outbox.
pub const OUTBOX_FILE: &str = "outbox.sqlite3";
/// The settings file.
pub const SETTINGS_FILE: &str = "settings.json";
/// The file that holds the tool's token.
pub const TOKEN_FILE: &str = "agent-token";
/// The environment variable that gives the service's address.
pub const URL_ENV: &str = "DECISIONS_URL";
/// The environment variable that gives the token.
pub const TOKEN_ENV: &str = "DECISIONS_TOKEN";

/// Why a file of the client could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum PathsError {
    /// The system gave no home folder to put the files under.
    #[error("there is no home folder to keep the decisions files in; set HOME")]
    NoHome,
    /// A file or folder could not be read or written.
    #[error("{what} {path}: {reason}")]
    Io {
        /// What was being done, such as "could not write".
        what: &'static str,
        /// The file or folder.
        path: String,
        /// What the system said.
        reason: String,
    },
    /// The settings file is not what this crate writes.
    #[error("{path} is not a settings file this build can read: {reason}")]
    Settings {
        /// The file.
        path: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The token file can be read by other people on this computer.
    #[error(
        "{path} can be read by other users of this computer, so its token is not used. Make it yours alone with: chmod 600 \"{path}\""
    )]
    TokenExposed {
        /// The file.
        path: String,
    },
    /// The token file holds nothing that could be a token.
    #[error("{path} does not hold a token. Run `decide setup` again to write one.")]
    TokenUnreadable {
        /// The file.
        path: String,
    },
}

fn io(what: &'static str, path: &Path, error: impl std::fmt::Display) -> PathsError {
    PathsError::Io {
        what,
        path: path.display().to_string(),
        reason: error.to_string(),
    }
}

/// The system's config folder for a person whose home is `home`: the one
/// the app's own config lives under. `xdg` is `$XDG_CONFIG_HOME`, used on
/// Linux when it is an absolute path.
pub fn config_base_from(home: Option<&Path>, xdg: Option<&Path>, macos: bool) -> Option<PathBuf> {
    if macos {
        return home.map(|home| home.join("Library").join("Application Support"));
    }
    match xdg.filter(|path| path.is_absolute()) {
        Some(xdg) => Some(xdg.to_path_buf()),
        None => home.map(|home| home.join(".config")),
    }
}

/// The system's config folder, read from the environment (`HOME`, and
/// `XDG_CONFIG_HOME` on Linux).
pub fn config_base() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    config_base_from(
        var("HOME").as_deref(),
        var("XDG_CONFIG_HOME").as_deref(),
        cfg!(target_os = "macos"),
    )
}

/// What `settings.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    /// The address of the team's service, as it was entered and checked.
    pub address: Option<String>,
    /// The person's GitHub login: who the restricted register acts as, and
    /// who files what the tool files.
    pub login: Option<Login>,
}

/// The client's folder and the files in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDir {
    dir: PathBuf,
}

impl DataDir {
    /// The client's folder under a config folder: `base/org.dash.prstatus/
    /// decisions`.
    pub fn in_config(base: &Path) -> Self {
        Self {
            dir: base.join(APP_FOLDER).join(DATA_FOLDER),
        }
    }

    /// This folder itself, wherever it is.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The client's folder for the person running this program.
    pub fn for_this_user() -> Result<Self, PathsError> {
        config_base()
            .map(|base| Self::in_config(&base))
            .ok_or(PathsError::NoHome)
    }

    /// The folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of the restricted register.
    pub fn local_register(&self) -> PathBuf {
        self.dir.join(LOCAL_REGISTER_FILE)
    }

    /// The file of the outbox.
    pub fn outbox(&self) -> PathBuf {
        self.dir.join(OUTBOX_FILE)
    }

    /// The settings file.
    pub fn settings_file(&self) -> PathBuf {
        self.dir.join(SETTINGS_FILE)
    }

    /// The file that holds the tool's token.
    pub fn token_file(&self) -> PathBuf {
        self.dir.join(TOKEN_FILE)
    }

    /// Creates the folder when it is not there, and makes it its owner's
    /// alone (mode 0700) either way.
    pub fn ensure(&self) -> Result<(), PathsError> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|error| io("could not create", &self.dir, error))?;
        restrict(&self.dir, 0o700).map_err(|error| io("could not protect", &self.dir, error))
    }

    /// Reads the settings. A file that is not there gives empty settings.
    pub fn read_settings(&self) -> Result<Settings, PathsError> {
        let object = self.read_settings_object()?;
        let path = self.settings_file();
        let text = |name: &str| -> Result<Option<String>, PathsError> {
            match object.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.trim().to_owned())),
                Some(_) => Err(PathsError::Settings {
                    path: path.display().to_string(),
                    reason: format!("\"{name}\" is not text"),
                }),
            }
        };
        let login = text("login")?
            .map(|login| {
                Login::parse(&login).map_err(|error| PathsError::Settings {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                })
            })
            .transpose()?;
        Ok(Settings {
            address: text("address")?,
            login,
        })
    }

    fn read_settings_object(&self) -> Result<Map<String, Value>, PathsError> {
        let path = self.settings_file();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Map::new());
            }
            Err(error) => return Err(io("could not read", &path, error)),
        };
        if text.trim().is_empty() {
            return Ok(Map::new());
        }
        match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(object)) => Ok(object),
            Ok(_) => Err(PathsError::Settings {
                path: path.display().to_string(),
                reason: "it is not a JSON object".to_owned(),
            }),
            Err(error) => Err(PathsError::Settings {
                path: path.display().to_string(),
                reason: error.to_string(),
            }),
        }
    }

    /// Writes the settings (mode 0600), creating the folder first.
    /// Anything else the file holds is kept: another program may keep its
    /// own settings beside these two. A file that cannot be read is never
    /// written over.
    pub fn write_settings(&self, settings: &Settings) -> Result<(), PathsError> {
        let mut object = self.read_settings_object()?;
        for (name, value) in [
            ("address", settings.address.clone()),
            (
                "login",
                settings.login.as_ref().map(|login| login.to_string()),
            ),
        ] {
            match value {
                Some(value) => object.insert(name.to_owned(), Value::String(value)),
                None => object.remove(name),
            };
        }
        let mut text = serde_json::to_string_pretty(&Value::Object(object))
            .map_err(|error| io("could not write", &self.settings_file(), error))?;
        text.push('\n');
        self.ensure()?;
        write_private(&self.settings_file(), text.as_bytes())
    }

    /// Reads the token file. `None` when there is none. Refused when the
    /// file can be read by its group or by others: a token in it may
    /// already have been read by someone else.
    pub fn read_token_file(&self) -> Result<Option<DeviceToken>, PathsError> {
        let path = self.token_file();
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io("could not read", &path, error)),
        };
        if is_exposed(&metadata) {
            return Err(PathsError::TokenExposed {
                path: path.display().to_string(),
            });
        }
        let text =
            std::fs::read_to_string(&path).map_err(|error| io("could not read", &path, error))?;
        let token = text.trim();
        if token.is_empty() || token.chars().any(char::is_whitespace) {
            return Err(PathsError::TokenUnreadable {
                path: path.display().to_string(),
            });
        }
        Ok(Some(DeviceToken::new(token.to_owned())))
    }

    /// Writes the token file (mode 0600), creating the folder first.
    pub fn write_token(&self, token: &DeviceToken) -> Result<(), PathsError> {
        self.ensure()?;
        write_private(
            &self.token_file(),
            format!("{}\n", token.expose()).as_bytes(),
        )
    }

    /// Removes the token file. Fine when there is none.
    pub fn remove_token(&self) -> Result<(), PathsError> {
        match std::fs::remove_file(self.token_file()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io("could not remove", &self.token_file(), error)),
        }
    }

    /// The address to use: `env` (the value of [`URL_ENV`]) when it is
    /// set, otherwise the one in the settings. Checked either way, so an
    /// address that would send the token in the clear is refused before
    /// any request. `None` when neither gives one.
    pub fn address(&self, env: Option<&str>) -> Result<Option<ServiceAddress>, ConfigError> {
        if let Some(address) = env.map(str::trim).filter(|value| !value.is_empty()) {
            return ServiceAddress::parse(address).map(Some).map_err(|error| {
                ConfigError::Address {
                    from: URL_ENV.to_owned(),
                    error,
                }
            });
        }
        match self.read_settings()?.address {
            None => Ok(None),
            Some(address) => {
                ServiceAddress::parse(&address)
                    .map(Some)
                    .map_err(|error| ConfigError::Address {
                        from: self.settings_file().display().to_string(),
                        error,
                    })
            }
        }
    }

    /// The token to use: `env` (the value of [`TOKEN_ENV`]) when it is
    /// set, otherwise the one in the token file. `None` when neither
    /// gives one.
    pub fn token(&self, env: Option<&str>) -> Result<Option<DeviceToken>, PathsError> {
        match env.map(str::trim).filter(|value| !value.is_empty()) {
            Some(token) => Ok(Some(DeviceToken::new(token.to_owned()))),
            None => self.read_token_file(),
        }
    }
}

/// Why the address or the settings could not be used.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A file could not be read.
    #[error(transparent)]
    Paths(#[from] PathsError),
    /// The address is not one the client will call.
    #[error("the address in {from} cannot be used. {error}")]
    Address {
        /// Where the address came from: the variable or the file.
        from: String,
        /// What is wrong with it.
        error: AddressError,
    },
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn is_exposed(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o077 != 0
}

#[cfg(not(unix))]
fn is_exposed(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// Writes a file that only its owner can read, replacing what was there
/// in one step: the content goes to a new file beside it, created with
/// mode 0600, which is then renamed over it.
fn write_private(path: &Path, content: &[u8]) -> Result<(), PathsError> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let written = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        // A file left over from a run that was killed may have another
        // mode: set it before the content goes in.
        restrict(&temporary, 0o600)?;
        file.write_all(content)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    written.map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        io("could not write", path, error)
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn folder() -> (tempfile::TempDir, DataDir) {
        let temp = tempfile::tempdir().unwrap();
        let dir = DataDir::in_config(temp.path());
        (temp, dir)
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn should_keep_everything_in_one_folder_under_the_apps_config() {
        let dir = DataDir::in_config(Path::new("/home/sam/.config"));
        assert_eq!(
            dir.dir(),
            Path::new("/home/sam/.config/org.dash.prstatus/decisions")
        );
        assert_eq!(
            dir.local_register(),
            Path::new("/home/sam/.config/org.dash.prstatus/decisions/local.sqlite3")
        );
        assert_eq!(
            dir.outbox(),
            Path::new("/home/sam/.config/org.dash.prstatus/decisions/outbox.sqlite3")
        );
        assert_eq!(
            dir.settings_file(),
            Path::new("/home/sam/.config/org.dash.prstatus/decisions/settings.json")
        );
        assert_eq!(
            dir.token_file(),
            Path::new("/home/sam/.config/org.dash.prstatus/decisions/agent-token")
        );
        assert_eq!(DataDir::at("/tmp/x").dir(), Path::new("/tmp/x"));
    }

    #[test]
    fn should_find_the_config_folder_of_each_system() {
        let home = Path::new("/Users/sam");
        assert_eq!(
            config_base_from(Some(home), None, true),
            Some(PathBuf::from("/Users/sam/Library/Application Support"))
        );
        // macOS does not read XDG_CONFIG_HOME: the app does not either.
        assert_eq!(
            config_base_from(Some(home), Some(Path::new("/xdg")), true),
            Some(PathBuf::from("/Users/sam/Library/Application Support"))
        );
        let home = Path::new("/home/sam");
        assert_eq!(
            config_base_from(Some(home), None, false),
            Some(PathBuf::from("/home/sam/.config"))
        );
        assert_eq!(
            config_base_from(Some(home), Some(Path::new("/xdg")), false),
            Some(PathBuf::from("/xdg"))
        );
        // A relative XDG_CONFIG_HOME is not a config folder.
        assert_eq!(
            config_base_from(Some(home), Some(Path::new("relative")), false),
            Some(PathBuf::from("/home/sam/.config"))
        );
        assert_eq!(config_base_from(None, None, false), None);
        assert_eq!(config_base_from(None, None, true), None);
    }

    #[test]
    fn should_write_and_read_the_settings() {
        let (_temp, dir) = folder();
        assert_eq!(dir.read_settings().unwrap(), Settings::default());
        let settings = Settings {
            address: Some("https://decisions.example.org".to_owned()),
            login: Some("QuantumExplorer".parse().unwrap()),
        };
        dir.write_settings(&settings).unwrap();
        assert_eq!(dir.read_settings().unwrap(), settings);
        let text = std::fs::read_to_string(dir.settings_file()).unwrap();
        assert_eq!(
            text,
            "{\n  \"address\": \"https://decisions.example.org\",\n  \"login\": \"QuantumExplorer\"\n}\n"
        );
        // Forgetting the address leaves the login.
        dir.write_settings(&Settings {
            address: None,
            ..settings.clone()
        })
        .unwrap();
        assert_eq!(dir.read_settings().unwrap().address, None);
        assert_eq!(dir.read_settings().unwrap().login, settings.login);
    }

    #[test]
    fn should_keep_what_another_program_put_in_the_settings_file() {
        let (_temp, dir) = folder();
        dir.ensure().unwrap();
        std::fs::write(
            dir.settings_file(),
            r#"{"runner": {"enabled": true}, "address": "https://old.example.org", "login": null}"#,
        )
        .unwrap();
        assert_eq!(
            dir.read_settings().unwrap(),
            Settings {
                address: Some("https://old.example.org".to_owned()),
                login: None,
            }
        );
        dir.write_settings(&Settings {
            address: Some("https://new.example.org".to_owned()),
            login: Some("sam".parse().unwrap()),
        })
        .unwrap();
        let kept: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.settings_file()).unwrap()).unwrap();
        assert_eq!(kept["runner"]["enabled"], true);
        assert_eq!(kept["address"], "https://new.example.org");
        assert_eq!(kept["login"], "sam");
    }

    #[test]
    fn should_never_write_over_settings_it_could_not_read() {
        let (_temp, dir) = folder();
        dir.ensure().unwrap();
        std::fs::write(dir.settings_file(), "{ not json").unwrap();
        let error = dir.read_settings().unwrap_err();
        assert!(matches!(error, PathsError::Settings { .. }), "{error}");
        assert!(dir.write_settings(&Settings::default()).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.settings_file()).unwrap(),
            "{ not json"
        );
        std::fs::write(dir.settings_file(), r#"{"login": "not a login"}"#).unwrap();
        assert!(matches!(
            dir.read_settings().unwrap_err(),
            PathsError::Settings { .. }
        ));
        std::fs::write(dir.settings_file(), r#"{"address": 7}"#).unwrap();
        assert!(matches!(
            dir.read_settings().unwrap_err(),
            PathsError::Settings { .. }
        ));
        std::fs::write(dir.settings_file(), "[]").unwrap();
        assert!(dir.read_settings().is_err());
        // An empty file is a file with nothing set.
        std::fs::write(dir.settings_file(), "\n").unwrap();
        assert_eq!(dir.read_settings().unwrap(), Settings::default());
    }

    #[cfg(unix)]
    #[test]
    fn should_keep_the_folder_and_its_files_to_their_owner() {
        use std::os::unix::fs::PermissionsExt;
        let (_temp, dir) = folder();
        dir.write_settings(&Settings::default()).unwrap();
        dir.write_token(&DeviceToken::new("dcs_secret".to_owned()))
            .unwrap();
        assert_eq!(mode(dir.dir()), 0o700);
        assert_eq!(mode(&dir.settings_file()), 0o600);
        assert_eq!(mode(&dir.token_file()), 0o600);
        // A folder someone opened up is closed again, and a file that was
        // readable by others is replaced by one that is not.
        std::fs::set_permissions(dir.dir(), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(dir.token_file(), std::fs::Permissions::from_mode(0o644)).unwrap();
        dir.write_token(&DeviceToken::new("dcs_other".to_owned()))
            .unwrap();
        assert_eq!(mode(dir.dir()), 0o700);
        assert_eq!(mode(&dir.token_file()), 0o600);
        // No temporary file is left behind.
        let names: Vec<String> = std::fs::read_dir(dir.dir())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|name| !name.ends_with(".tmp")),
            "{names:?}"
        );
    }

    #[test]
    fn should_read_the_token_it_wrote_and_none_when_there_is_no_file() {
        let (_temp, dir) = folder();
        assert!(dir.read_token_file().unwrap().is_none());
        dir.write_token(&DeviceToken::new("dcs_secret".to_owned()))
            .unwrap();
        assert_eq!(
            dir.read_token_file().unwrap().unwrap().expose(),
            "dcs_secret"
        );
        dir.remove_token().unwrap();
        dir.remove_token().unwrap();
        assert!(dir.read_token_file().unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn should_refuse_a_token_file_that_others_can_read_and_say_how_to_fix_it() {
        use std::os::unix::fs::PermissionsExt;
        let (_temp, dir) = folder();
        dir.write_token(&DeviceToken::new("dcs_secret".to_owned()))
            .unwrap();
        for exposed in [0o640, 0o604, 0o644, 0o660] {
            std::fs::set_permissions(dir.token_file(), std::fs::Permissions::from_mode(exposed))
                .unwrap();
            let error = dir.read_token_file().unwrap_err();
            assert!(matches!(error, PathsError::TokenExposed { .. }), "{error}");
            let message = error.to_string();
            assert!(message.contains("chmod 600"), "{message}");
            assert!(message.contains("agent-token"), "{message}");
            assert!(!message.contains("dcs_secret"), "{message}");
            // The environment still works: it does not read the file.
            assert_eq!(
                dir.token(Some("dcs_from_env")).unwrap().unwrap().expose(),
                "dcs_from_env"
            );
            assert!(dir.token(None).is_err());
        }
        std::fs::set_permissions(dir.token_file(), std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(dir.read_token_file().unwrap().is_some());
    }

    #[test]
    fn should_refuse_a_token_file_that_holds_no_token() {
        let (_temp, dir) = folder();
        dir.ensure().unwrap();
        write_private(&dir.token_file(), b"\n").unwrap();
        assert!(matches!(
            dir.read_token_file().unwrap_err(),
            PathsError::TokenUnreadable { .. }
        ));
        write_private(&dir.token_file(), b"two words\n").unwrap();
        assert!(matches!(
            dir.read_token_file().unwrap_err(),
            PathsError::TokenUnreadable { .. }
        ));
    }

    #[test]
    fn should_take_the_token_from_the_environment_before_the_file() {
        let (_temp, dir) = folder();
        dir.write_token(&DeviceToken::new("dcs_from_file".to_owned()))
            .unwrap();
        assert_eq!(
            dir.token(Some(" dcs_from_env \n"))
                .unwrap()
                .unwrap()
                .expose(),
            "dcs_from_env"
        );
        assert_eq!(dir.token(None).unwrap().unwrap().expose(), "dcs_from_file");
        // An empty variable is as good as none.
        assert_eq!(
            dir.token(Some("  ")).unwrap().unwrap().expose(),
            "dcs_from_file"
        );
    }

    #[test]
    fn should_take_the_address_from_the_environment_before_the_settings() {
        let (_temp, dir) = folder();
        assert_eq!(dir.address(None).unwrap(), None);
        dir.write_settings(&Settings {
            address: Some("https://from-settings.example.org".to_owned()),
            login: None,
        })
        .unwrap();
        assert_eq!(
            dir.address(None).unwrap().unwrap().as_str(),
            "https://from-settings.example.org"
        );
        assert_eq!(
            dir.address(Some("http://127.0.0.1:8787/"))
                .unwrap()
                .unwrap()
                .as_str(),
            "http://127.0.0.1:8787"
        );
        assert_eq!(
            dir.address(Some("")).unwrap().unwrap().as_str(),
            "https://from-settings.example.org"
        );
    }

    #[test]
    fn should_refuse_an_address_that_would_send_the_token_in_the_clear() {
        let (_temp, dir) = folder();
        let error = dir
            .address(Some("http://decisions.example.org"))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "the address in DECISIONS_URL cannot be used. Use https:// for this address. http:// is allowed only for this computer, .local names and Tailscale."
        );
        dir.write_settings(&Settings {
            address: Some("http://192.168.1.20:8787".to_owned()),
            login: None,
        })
        .unwrap();
        let error = dir.address(None).unwrap_err();
        assert!(
            matches!(
                error,
                ConfigError::Address {
                    error: AddressError::HttpNotAllowed,
                    ..
                }
            ),
            "{error}"
        );
        assert!(error.to_string().contains("settings.json"));
    }
}
