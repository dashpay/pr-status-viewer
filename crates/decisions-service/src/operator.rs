//! The operator's commands: people, devices, export and backup, worked
//! directly on the database file. Whoever can run them can already read
//! and write that file, so they ask for no sign-in.

use std::error::Error;
use std::io::Write;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use clap::Subcommand;
use decisions_core::api::{Device, DeviceKind};
use decisions_core::ids::{DeviceId, Login, SlackUserId};
use decisions_core::nudge::NudgeSettings;
use decisions_register::{Marks, Register};

/// Anything that stops a command. Its message is printed as it is.
pub type CommandError = Box<dyn Error + Send + Sync>;

/// `person ...`
#[derive(Debug, Clone, Subcommand)]
pub enum PersonCommand {
    /// Put a GitHub login on the list of people who may sign in. The
    /// first person added to an empty list is made an admin.
    Add {
        /// The GitHub login.
        login: Login,
        /// Make them an admin: they may add and remove people.
        #[arg(long)]
        admin: bool,
        /// Whether they are a DCG team member, who reads every restricted
        /// decision. Not given: as they are, and no for someone new.
        #[arg(long, value_name = "true|false")]
        dcg: Option<bool>,
        /// Whether they may agree to override a deadlock between people
        /// who decide together. Not given: as they are, and no for someone
        /// new.
        #[arg(long, value_name = "true|false")]
        overrides: Option<bool>,
        /// Whether they are the CTO, whose choice takes more people to
        /// override. Not given: as they are, and no for someone new.
        #[arg(long, value_name = "true|false")]
        cto: Option<bool>,
    },
    /// Take a login off the list. Their sessions end and their devices
    /// are revoked. The last admin cannot be removed.
    Remove {
        /// The GitHub login.
        login: Login,
    },
    /// List everyone who may sign in.
    List,
}

/// `device ...`
#[derive(Debug, Clone, Subcommand)]
pub enum DeviceCommand {
    /// Make a token for a person's computer or phone, for the tool their
    /// agents use, or for another tool of the team's that reads the feed.
    /// The token is printed once, alone, on standard output. It is not
    /// stored.
    Create {
        /// Whose device it is. They must be on the list.
        #[arg(long)]
        login: Login,
        /// A name to know the device by, such as "Sam's Mac Studio".
        #[arg(long)]
        name: String,
        /// Make the token for a tool that agents use and that keeps it in
        /// a file, such as `decide`. Such a token can file decisions and
        /// describe them, and can never answer one. In that person's name
        /// it can also close a decision they decide, and set and move
        /// expectations.
        #[arg(long, conflicts_with = "feed")]
        agent: bool,
        /// Make the token for another tool of the team's that reads the
        /// feed (`GET /api/v1/feed`), such as a roadmap tool. Such a token
        /// reads the feed and does nothing else. `--login` must be an
        /// admin: the token is theirs, and taking them off the list
        /// revokes it.
        #[arg(long)]
        feed: bool,
    },
    /// List every device, revoked ones included.
    List,
    /// Revoke a device's token.
    Revoke {
        /// The device's id, as `device list` shows it.
        id: DeviceId,
    },
}

/// `nudge ...`
#[derive(Debug, Clone, Subcommand)]
pub enum NudgeCommand {
    /// Link a person's Slack account and turn their nudges on. They get a
    /// welcome message there, and can turn nudges off themselves.
    Link {
        /// The GitHub login. They must be on the list.
        login: Login,
        /// Their Slack member ID, such as U012AB3CD: in Slack, their
        /// profile, then "Copy member ID".
        member: SlackUserId,
    },
    /// Unlink a person's Slack account and turn their nudges off.
    Unlink {
        /// The GitHub login.
        login: Login,
    },
    /// List everyone's nudge settings.
    List,
}

/// A command of the operator.
#[derive(Debug, Clone)]
pub enum Operator {
    /// `person ...`
    Person(PersonCommand),
    /// `device ...`
    Device(DeviceCommand),
    /// `nudge ...`
    Nudge(NudgeCommand),
    /// `export`: everything as one JSON document on standard output.
    Export,
    /// `backup <path>`: a consistent copy of the database file.
    Backup(PathBuf),
}

fn date(time: DateTime<Utc>) -> String {
    time.format("%Y-%m-%d %H:%M").to_string()
}

fn device_line(device: &Device) -> String {
    let state = match (device.revoked_at, device.last_seen_at) {
        (Some(revoked), _) => format!("revoked {}", date(revoked)),
        (None, Some(seen)) => format!("last seen {}", date(seen)),
        (None, None) => "never seen".to_owned(),
    };
    format!(
        "{}\t{}\t{}\t{}\tmade {}\t{state}",
        device.id,
        device.owner,
        device.kind,
        device.name,
        date(device.created_at)
    )
}

fn nudge_line(settings: &NudgeSettings) -> String {
    let member = settings
        .slack_user
        .as_ref()
        .map_or_else(|| "not linked".to_owned(), ToString::to_string);
    let state = if settings.on { "on" } else { "off" };
    let problem = settings
        .problem
        .as_deref()
        .map_or_else(String::new, |problem| format!("\t{problem}"));
    format!(
        "{}\t{member}\t{state}\t{}\tquiet {}{problem}",
        settings.login,
        settings.time_zone,
        settings.quiet.describe()
    )
}

/// Runs one command on the register. What the command is asked for goes
/// to `out` (a token, a list, the export); anything said about it goes to
/// `notes`, so that `out` can be piped as it is.
pub fn run(
    register: &Register,
    command: Operator,
    now: DateTime<Utc>,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> Result<(), CommandError> {
    match command {
        Operator::Person(PersonCommand::Add {
            login,
            admin,
            dcg,
            overrides,
            cto,
        }) => {
            let person = register.operator_add_person(
                &login,
                admin,
                Marks {
                    dcg,
                    overrides,
                    cto,
                },
                now,
            )?;
            let role = if person.admin {
                "an admin"
            } else {
                "on the list"
            };
            let dcg = if person.dcg {
                " and a DCG team member, who reads every restricted decision"
            } else {
                ""
            };
            writeln!(notes, "{} is {role}{dcg}.", person.login)?;
            if person.overrides {
                writeln!(notes, "They may agree to override a deadlock.")?;
            }
            if person.cto {
                writeln!(notes, "They are the CTO.")?;
            }
        }
        Operator::Person(PersonCommand::Remove { login }) => {
            register.operator_remove_person(&login, now)?;
            writeln!(
                notes,
                "{login} is off the list. Their sessions are ended and their devices revoked."
            )?;
        }
        Operator::Person(PersonCommand::List) => {
            for person in register.operator_people()? {
                writeln!(
                    out,
                    "{}\t{}\t{}\tadded {}{}{}",
                    person.login,
                    if person.admin { "admin" } else { "member" },
                    if person.dcg { "dcg" } else { "-" },
                    date(person.added_at),
                    // Last, and only when said, so that a script that reads
                    // the columns from before finds them where they were.
                    if person.overrides { "\toverrides" } else { "" },
                    if person.cto { "\tcto" } else { "" }
                )?;
            }
        }
        Operator::Device(DeviceCommand::Create {
            login,
            name,
            agent,
            feed,
        }) => {
            let kind = match (agent, feed) {
                (true, _) => DeviceKind::Agent,
                (false, true) => DeviceKind::Feed,
                (false, false) => DeviceKind::Person,
            };
            let made = register.operator_create_device(&login, &name, kind, now)?;
            match made.device.kind {
                DeviceKind::Person => writeln!(
                    notes,
                    "Made device {} for {} ({}). This is its token, shown once: keep it in the system keychain.",
                    made.device.id, made.device.owner, made.device.name
                )?,
                DeviceKind::Agent => writeln!(
                    notes,
                    "Made agent device {} for {} ({}). This is its token, shown once: give it to `decide setup`. It can file decisions and never answer one. In that person's name it can also close a decision they decide, and set and move expectations.",
                    made.device.id, made.device.owner, made.device.name
                )?,
                DeviceKind::Feed => writeln!(
                    notes,
                    "Made feed token {} for {} ({}). This is its token, shown once: give it to the tool that reads the feed, which sends it as `Authorization: Bearer <token>`. It reads the feed and nothing else.",
                    made.device.id, made.device.owner, made.device.name
                )?,
            }
            // The token, and nothing else, on standard output.
            writeln!(out, "{}", made.token.expose())?;
        }
        Operator::Device(DeviceCommand::List) => {
            for device in register.operator_devices()? {
                writeln!(out, "{}", device_line(&device))?;
            }
        }
        Operator::Device(DeviceCommand::Revoke { id }) => {
            register.operator_revoke_device(&id, now)?;
            writeln!(notes, "Device {id} is revoked. Its token no longer works.")?;
        }
        Operator::Nudge(NudgeCommand::Link { login, member }) => {
            let settings = register.operator_link_slack(&login, member, now)?;
            writeln!(
                notes,
                "{}'s nudges go to Slack member {} now. They get a welcome message there, outside their quiet hours.",
                settings.login,
                settings
                    .slack_user
                    .as_ref()
                    .map_or_else(String::new, ToString::to_string)
            )?;
        }
        Operator::Nudge(NudgeCommand::Unlink { login }) => {
            let settings = register.operator_unlink_slack(&login, now)?;
            writeln!(
                notes,
                "{} gets no nudges now, and their Slack account is unlinked.",
                settings.login
            )?;
        }
        Operator::Nudge(NudgeCommand::List) => {
            for settings in register.operator_nudge_settings()? {
                writeln!(out, "{}", nudge_line(&settings))?;
            }
        }
        Operator::Export => {
            let export = register.operator_export(now)?;
            serde_json::to_writer_pretty(&mut *out, &export)?;
            writeln!(out)?;
        }
        Operator::Backup(path) => {
            register.backup_to(&path)?;
            writeln!(
                notes,
                "Wrote a copy of the database to {}. It holds everything the database holds: keep it as carefully.",
                path.display()
            )?;
        }
    }
    Ok(())
}
