//! `decide`: file a decision that is a person's to take.

use std::io::Write;
use std::process::ExitCode;

use clap::Parser;
use decide::app::App;
use decide::cli::{Cli, Command};
use decide::output::{Exit, Failure};
use decide::{Printed, mcp, present, usage_failure};
use decisions_client::DataDir;

fn print(printed: &Printed) -> ExitCode {
    // A closed pipe on the other side is not this program's failure.
    let _ = std::io::stdout().write_all(printed.stdout.as_bytes());
    let _ = std::io::stderr().write_all(printed.stderr.as_bytes());
    ExitCode::from(printed.exit.code())
}

fn main() -> ExitCode {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let wants_json = arguments.iter().any(|argument| argument == "--json");
    let cli = match Cli::try_parse_from(&arguments) {
        Ok(cli) => cli,
        Err(error) => {
            return match usage_failure(&error) {
                // The help or the version: clap prints it.
                None => {
                    let _ = error.print();
                    ExitCode::from(Exit::Ok.code())
                }
                Some(_) if !wants_json => {
                    let _ = error.print();
                    ExitCode::from(Exit::BadInput.code())
                }
                Some(failure) => print(&present(&Err(failure), true)),
            };
        }
    };
    let json = cli.json;
    let dir = match &cli.home {
        Some(home) => Ok(DataDir::at(home)),
        None => DataDir::for_this_user().map_err(Failure::from),
    };
    let dir = match dir {
        Ok(dir) => dir,
        Err(failure) => return print(&present(&Err(failure), json)),
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let failure = Failure::bad_input(format!("The program could not start: {error}."));
            return print(&present(&Err(failure), json));
        }
    };
    let app = App::for_process(dir);
    runtime.block_on(async {
        if matches!(cli.command, Command::Mcp) {
            // Standard output carries only protocol messages from here on.
            let input = tokio::io::BufReader::new(tokio::io::stdin());
            return match mcp::serve(&app, input, tokio::io::stdout()).await {
                Ok(()) => ExitCode::from(Exit::Ok.code()),
                Err(error) => {
                    eprintln!("error: the MCP server stopped: {error}");
                    ExitCode::from(Exit::Unreachable.code())
                }
            };
        }
        print(&present(&app.run(cli).await, json))
    })
}
