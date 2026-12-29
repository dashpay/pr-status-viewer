//! `decide`: the command line tool agents use to put a decision in the
//! register instead of leaving it as prose.
//!
//! It files decisions and describes them. It never answers one of its own
//! accord: there is no command, no MCP tool and no code path here for
//! confirming what an answer runs, putting a decision aside or settling an
//! inbox draft, and it runs as an agent's device, which both registers
//! refuse for each of those. The one answer it records is the one its
//! person gave it, with their own words, on a decision kept on this
//! computer only (`decide answer`, within core's limits: never a team or a
//! restricted decision). It can close a decision
//! for a person who asked for it: withdraw it, mark it "not a decision" or
//! say which one replaced it, within core's limits. It can move one from
//! this computer to the team's register for a person who asked for that one
//! to be moved, within core's limits too. It also reads the
//! team's questions and roadmap, and can read, set and move expectations
//! in its person's name.
//!
//! - [`cli`]: the command line.
//! - [`app`]: each command, on top of `decisions_client::Hub`.
//! - [`moving`]: moving decisions to the team's register, and the preview.
//! - [`mcp`]: the same commands as an MCP server.
//! - [`render`]: every record as plain text.
//! - [`search`]: how `find` looks among expectations, questions and epics.
//! - [`links`], [`keys`]: how a link is written, and the key a filing is
//!   made with.
//! - [`guide`]: what an agent is told, and a filing to copy.
//! - [`output`]: what is printed, and the exit codes.
//! - [`reach`]: every call of the contract the tool makes, held to by a
//!   test.

#![warn(missing_docs)]

pub mod app;
pub mod cli;
pub mod guide;
pub mod keys;
pub mod links;
pub mod mcp;
pub mod moving;
pub mod output;
pub mod reach;
pub mod render;
pub mod search;

#[cfg(test)]
mod tests;

use app::Outcome;
use output::{Exit, Failure};

/// What a run prints, and the code it exits with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Printed {
    /// The exit code.
    pub exit: Exit,
    /// What goes to standard output, with its final line break.
    pub stdout: String,
    /// What goes to standard error, with its final line break.
    pub stderr: String,
}

/// Turns what a command gave back into what is printed.
///
/// Without `--json`: the text on standard output, or the failure on
/// standard error. With it: exactly one JSON document on standard output
/// either way, `{"error": {...}}` for a failure, and nothing on standard
/// error. A command that did part of what it was asked prints both: its
/// report on standard output, and what stopped the rest as a failure.
pub fn present(outcome: &Outcome, json: bool) -> Printed {
    let line = |value: &serde_json::Value| {
        let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_owned());
        text.push('\n');
        text
    };
    match (outcome, json) {
        (Ok(output), false) => Printed {
            exit: Exit::Ok,
            stdout: format!("{}\n", output.text),
            stderr: String::new(),
        },
        (Ok(output), true) => Printed {
            exit: Exit::Ok,
            stdout: line(&output.json),
            stderr: String::new(),
        },
        (Err(failure), false) => Printed {
            exit: failure.exit,
            stdout: failure
                .report
                .as_ref()
                .map_or_else(String::new, |report| format!("{}\n", report.text)),
            stderr: format!("{}\n", failure.text()),
        },
        (Err(failure), true) => Printed {
            exit: failure.exit,
            stdout: line(&failure.json()),
            stderr: String::new(),
        },
    }
}

/// What a command line that could not be read comes to. `None` when it
/// asked for the help or the version, which is not a failure.
pub fn usage_failure(error: &clap::Error) -> Option<Failure> {
    use clap::error::ErrorKind;
    match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => None,
        // Clap answers a missing command with the whole help text.
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => Some(Failure::bad_input(
            "No command was given. Run `decide --help` to see the commands, or `decide guide` to start.",
        )),
        _ => Some(Failure::bad_input(
            error.render().to_string().trim_end().to_owned(),
        )),
    }
}
