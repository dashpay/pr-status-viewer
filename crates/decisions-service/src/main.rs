//! `decisions-service`: serve the register, or work on its database file.

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use clap::{Parser, Subcommand};
use decisions_service::app::{self, AppState, Options};
use decisions_service::config::{DbArgs, ServeConfig};
use decisions_service::github::GithubSignIn;
use decisions_service::limit::Rates;
use decisions_service::nudge::{self, Nudger};
use decisions_service::operator::{
    self, CommandError, DeviceCommand, NudgeCommand, Operator, PersonCommand,
};
use decisions_service::slack::SlackClient;
use decisions_service::{backup, open_register, site};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "decisions-service", version, about)]
struct Cli {
    #[command(flatten)]
    db: DbArgs,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the register over HTTP.
    // Boxed: its settings are far larger than any other command's.
    Serve(Box<ServeConfig>),
    /// Manage the list of people who may sign in.
    Person {
        #[command(subcommand)]
        action: PersonCommand,
    },
    /// Manage devices and their tokens.
    Device {
        #[command(subcommand)]
        action: DeviceCommand,
    },
    /// Link people's Slack accounts for nudges, or list them.
    Nudge {
        #[command(subcommand)]
        action: NudgeCommand,
    },
    /// Print everything in the register as one JSON document.
    Export,
    /// Write a consistent copy of the database file.
    Backup {
        /// Where the copy goes. It must not exist yet.
        path: std::path::PathBuf,
    },
}

/// How often the register's periodic step runs.
const TICK: Duration = Duration::from_secs(60);

/// How often expired sessions and abandoned sign-ins are cleared.
const PURGE: Duration = Duration::from_secs(60 * 60);

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), CommandError> {
    let db = cli.db.resolve()?;
    let command = match cli.command {
        Command::Serve(config) => {
            return tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(serve(*config, db));
        }
        Command::Person { action } => Operator::Person(action),
        Command::Device { action } => Operator::Device(action),
        Command::Nudge { action } => Operator::Nudge(action),
        Command::Export => Operator::Export,
        Command::Backup { path } => Operator::Backup(path),
    };
    // Only adding a person starts a new database. Anything else on a file
    // that is not there is a wrong path, and must not leave an empty
    // database behind to be mistaken for the real one.
    let starts_one = matches!(command, Operator::Person(PersonCommand::Add { .. }));
    if !starts_one && !db.exists() {
        return Err(format!(
            "there is no database at {}. Set DECISIONS_DB to the database file, or add the first person with `person add <login>`",
            db.display()
        )
        .into());
    }
    let register = open_register(&db)?;
    operator::run(
        &register,
        command,
        Utc::now(),
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    )
}

async fn serve(config: ServeConfig, db: std::path::PathBuf) -> Result<(), CommandError> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false)
        // Standard output is kept for what a command is asked for.
        .with_writer(std::io::stderr)
        // Colour only on a terminal: a log collector would store the codes.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();

    let signin = config.signin.resolve()?;
    let slack = config.slack.resolve()?;
    let google = config.google.resolve()?;
    let register = open_register(&db)?;
    let mut state = AppState::new(
        register,
        Options {
            body_limit: config.body_limit,
            trusted_proxy: config.trusted_proxy,
            rates: Rates::default(),
        },
    );
    // The link in a nudge goes to the page people sign in to.
    let origin = signin.as_ref().map(|signin| signin.origin.clone());
    match signin {
        Some(signin) => {
            tracing::info!(origin = %signin.origin, "sign-in with GitHub on");
            let github = Arc::new(GithubSignIn::new(&signin)?);
            state = state.with_signin(signin, github);
        }
        None => tracing::info!("sign-in with GitHub off: DECISIONS_SIGNIN_* not set"),
    }
    let state = Arc::new(state);
    if state.register().operator_people()?.is_empty() {
        tracing::warn!(
            "nobody is on the list yet, so nobody can sign in: run `decisions-service person add <login>`"
        );
    }
    tokio::spawn(keep_time(state.clone()));
    let backups = config.backup.folder(&db);
    tracing::info!(folder = %backups.display(), "backups every 6 hours, kept for 7 days");
    tokio::spawn(backup::run(state.clone(), backups));
    // Each person's own app asks for the team's Google client; nothing of
    // it is logged but whether there is one.
    match google {
        Some(google) => {
            tracing::info!(
                secret = google.client_secret.is_some(),
                "Google client for reading meetings: handed to people's own apps"
            );
            state.register().set_google_client(Some(google));
        }
        None => tracing::info!(
            "Google client for reading meetings off: DECISIONS_GOOGLE_CLIENT_ID is not set"
        ),
    }
    // People's quiet hours are in time zones this service knows by name.
    state.register().set_time_zones(Arc::new(nudge::IanaZones));
    match slack {
        Some(slack) => {
            tracing::info!(detail = slack.detail.as_str(), "Slack nudges on");
            state.register().set_nudge_delivery(true);
            let nudger = Nudger::new(
                Arc::new(SlackClient::new(slack.token)?),
                slack.detail,
                origin,
            );
            tokio::spawn(nudge::run(state.clone(), nudger));
        }
        None => tracing::info!(
            "Slack nudges off: no Slack bot token (DECISIONS_SLACK_TOKEN_FILE is not set, or empty)"
        ),
    }

    let mut router = app::router(state.clone());
    if let Some(dir) = config.site_dir {
        tracing::info!(dir = %dir.display(), "serving the page");
        router = router.fallback_service(site::site(dir));
    }
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    tracing::info!(addr = %config.bind, db = %db.display(), "listening");
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown().await;
        // Open change streams would otherwise keep the server waiting.
        state.end_streams();
    })
    .await?;
    Ok(())
}

/// The register's periodic step every minute, and the clearing of expired
/// sessions and abandoned sign-ins every hour.
async fn keep_time(state: Arc<AppState>) {
    let mut since_purge = PURGE;
    loop {
        let ticked = state.run(|register| register.tick(Utc::now())).await;
        match ticked.and_then(|report| report) {
            Ok(report) if !report.resumed.is_empty() => {
                tracing::info!(
                    resumed = report.resumed.len(),
                    "deferred decisions brought back"
                );
            }
            Ok(_) => {}
            Err(error) => tracing::error!(reason = %error.message, "the periodic step failed"),
        }
        if since_purge >= PURGE {
            since_purge = Duration::ZERO;
            let purged = state
                .run(|register| register.purge_sign_ins(Utc::now()))
                .await;
            if let Ok(Ok(rows)) = purged
                && rows > 0
            {
                tracing::info!(rows, "expired sessions and abandoned sign-ins cleared");
            }
        }
        tokio::time::sleep(TICK).await;
        since_purge += TICK;
    }
}

async fn shutdown() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {},
        () = terminate => {},
    }
    tracing::info!("shutting down");
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("decisions-service").chain(args.iter().copied()))
    }

    #[test]
    fn should_listen_on_this_computer_only_unless_told_otherwise() {
        let cli = parse(&["serve"]).unwrap();
        let Command::Serve(config) = cli.command else {
            panic!("serve");
        };
        assert_eq!(config.bind.to_string(), "127.0.0.1:8787");
        assert_eq!(config.body_limit, 2 * 1024 * 1024);
        assert!(!config.trusted_proxy);
        assert!(config.site_dir.is_none());
        assert!(config.signin.resolve().unwrap().is_none());
        assert_eq!(
            config
                .backup
                .folder(std::path::Path::new("/data/decisions.sqlite3")),
            PathBuf::from("/data/backups")
        );

        let cli = parse(&[
            "serve",
            "--bind",
            "0.0.0.0:8080",
            "--db",
            "/data/decisions.sqlite3",
            "--trusted-proxy",
            "--body-limit",
            "1000",
            "--backup-dir",
            "/safe",
        ])
        .unwrap();
        assert_eq!(cli.db.db, Some(PathBuf::from("/data/decisions.sqlite3")));
        let Command::Serve(config) = cli.command else {
            panic!("serve");
        };
        assert_eq!(config.bind.to_string(), "0.0.0.0:8080");
        assert!(config.trusted_proxy);
        assert_eq!(config.body_limit, 1000);
        assert_eq!(
            config
                .backup
                .folder(std::path::Path::new("/data/decisions.sqlite3")),
            PathBuf::from("/safe")
        );
    }

    #[test]
    fn should_read_the_operators_commands() {
        let cli = parse(&[
            "--db",
            "x.sqlite3",
            "person",
            "add",
            "QuantumExplorer",
            "--admin",
        ])
        .unwrap();
        assert_eq!(cli.db.db, Some(PathBuf::from("x.sqlite3")));
        assert!(matches!(
            cli.command,
            Command::Person {
                action: PersonCommand::Add { ref login, admin: true, dcg: None, overrides: None, cto: None }
            } if login.as_str() == "QuantumExplorer"
        ));
        assert!(matches!(
            parse(&["person", "remove", "sam"]).unwrap().command,
            Command::Person {
                action: PersonCommand::Remove { .. }
            }
        ));
        assert!(matches!(
            parse(&["person", "list"]).unwrap().command,
            Command::Person {
                action: PersonCommand::List
            }
        ));
        assert!(matches!(
            parse(&["device", "create", "--login", "sam", "--name", "Sam's Mac Studio"])
                .unwrap()
                .command,
            Command::Device {
                action: DeviceCommand::Create { ref name, agent: false, .. }
            } if name == "Sam's Mac Studio"
        ));
        assert!(matches!(
            parse(&["device", "create", "--login", "sam", "--name", "decide", "--agent"])
                .unwrap()
                .command,
            Command::Device {
                action: DeviceCommand::Create { ref name, agent: true, .. }
            } if name == "decide"
        ));
        assert!(matches!(
            parse(&[
                "device",
                "create",
                "--login",
                "sam",
                "--name",
                "Roadmap tool",
                "--feed"
            ])
            .unwrap()
            .command,
            Command::Device {
                action: DeviceCommand::Create {
                    agent: false,
                    feed: true,
                    ..
                }
            }
        ));
        // A token is of one kind.
        assert!(
            parse(&[
                "device", "create", "--login", "sam", "--name", "x", "--agent", "--feed"
            ])
            .is_err()
        );
        assert!(matches!(
            parse(&["device", "list"]).unwrap().command,
            Command::Device {
                action: DeviceCommand::List
            }
        ));
        assert!(matches!(
            parse(&["device", "revoke", "dev_3"]).unwrap().command,
            Command::Device {
                action: DeviceCommand::Revoke { ref id }
            } if id.as_str() == "dev_3"
        ));
        assert!(matches!(
            parse(&["export"]).unwrap().command,
            Command::Export
        ));
        assert!(matches!(
            parse(&["backup", "/tmp/copy.sqlite3"]).unwrap().command,
            Command::Backup { ref path } if path == &PathBuf::from("/tmp/copy.sqlite3")
        ));
    }

    #[test]
    fn should_read_the_nudge_commands_and_settings() {
        assert!(matches!(
            parse(&["nudge", "link", "bruno", "U012AB3CD"]).unwrap().command,
            Command::Nudge {
                action: NudgeCommand::Link { ref login, ref member }
            } if login.as_str() == "bruno" && member.as_str() == "U012AB3CD"
        ));
        assert!(matches!(
            parse(&["nudge", "unlink", "bruno"]).unwrap().command,
            Command::Nudge {
                action: NudgeCommand::Unlink { .. }
            }
        ));
        assert!(matches!(
            parse(&["nudge", "list"]).unwrap().command,
            Command::Nudge {
                action: NudgeCommand::List
            }
        ));
        assert!(parse(&["nudge", "link", "bruno", "@bruno"]).is_err());
        let Command::Serve(config) = parse(&["serve"]).unwrap().command else {
            panic!("serve");
        };
        assert!(config.slack.resolve().unwrap().is_none());
        let Command::Serve(config) = parse(&["serve", "--slack-detail", "brief"])
            .unwrap()
            .command
        else {
            panic!("serve");
        };
        assert_eq!(
            config.slack.slack_detail,
            decisions_core::nudge::Detail::Brief
        );
        assert!(parse(&["serve", "--slack-detail", "everything"]).is_err());
    }

    #[test]
    fn should_refuse_what_is_not_a_login_or_a_command() {
        assert!(parse(&["person", "add", "not a login"]).is_err());
        assert!(parse(&["person", "add", "-bad-"]).is_err());
        assert!(parse(&["device", "create", "--login", "sam"]).is_err());
        assert!(parse(&["device", "revoke", "has space"]).is_err());
        assert!(parse(&["backup"]).is_err());
        assert!(parse(&[]).is_err());
        assert!(parse(&["serve", "--bind", "nowhere"]).is_err());
    }

    #[test]
    fn should_have_a_command_line_clap_accepts() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
