//! Rotom, a Prompting Time plugin: `rotom run` is the start command, and every other subcommand is
//! one of the manifest's actions (`prompting-time-plugin.json`).

mod actions;
mod devin;
mod http;
mod log;
mod mark;
mod page;
mod page_types;
mod poll;
mod rules;
mod run;
mod secrets;
mod send;
mod settings;
mod signals;
mod signin;
mod slack;
mod state;
mod status;
mod tasks;

use std::fs;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// A command's failure: the reason, which `main` prints on stderr, where Prompting Time shows it.
pub type Result<T> = std::result::Result<T, String>;

#[derive(Parser)]
#[command(name = "rotom", about = "Rotom, a Prompting Time plugin")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Prompting Time's start command: holds the run lock and polls on Rotom's schedule until
    /// SIGTERM, SIGINT, or SIGHUP.
    Run,
    /// Prints Prompting Time's status format 2.
    Status,
    /// Asks the running Rotom to poll now, also while it is paused.
    Round,
    /// Skips the scheduled polls until `resume`.
    Pause,
    /// Ends a pause.
    Resume,
    /// Prints the settings as one JSON object.
    GetSettings,
    /// Checks and saves the settings to change, given as one JSON object, then prints them all.
    SaveSettings { settings: String },
    /// Checks the Slack session in the Keychain with Slack's auth.test and says who it belongs to.
    SignIn,
    /// Edits a task's Slack message after Prompting Time's confirmation: `--print` saves the
    /// request and prints its fingerprint, `--expect <fingerprint>` sends it.
    Send {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
        #[command(flatten)]
        confirm: send::ConfirmFlags,
    },
    /// Moves a task to Done as skipped; Slack is unchanged.
    Skip {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
    },
    /// Moves a ping to Done; Slack is unchanged.
    Done {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
    },
    /// Opens a task's Slack message with macOS's `open`.
    Open {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
    },
    /// For the page: prints every task as JSON, newest first.
    Tasks,
    /// For the page: prints one task as JSON, with its entries in the action log.
    Task {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
    },
    /// For the page: prints the action log's newest 500 entries as JSON, newest first.
    Log,
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Run => run::run(),
        Command::Status => status::print(),
        Command::Round => run::round(),
        Command::Pause => pause(),
        Command::Resume => resume(),
        Command::GetSettings => state::dir().and_then(|state| print_json(&settings::read(&state)?)),
        Command::SaveSettings { settings } => {
            state::dir().and_then(|state| print_json(&settings::save(&state, &settings)?))
        }
        Command::SignIn => signin::sign_in(),
        Command::Send { item, confirm } => match send::send(&item, &confirm.mode()) {
            Ok(()) => Ok(()),
            Err(send::Error::Refused(reason)) => Err(reason),
            Err(send::Error::Changed) => {
                eprintln!(
                    "rotom: the message changed after you confirmed; nothing was sent. Prompting \
                     Time shows the new request."
                );
                return ExitCode::from(prompting_time_plugin::confirm::CHANGED_EXIT as u8);
            }
        },
        Command::Skip { item } => actions::skip(&item),
        Command::Done { item } => actions::done(&item),
        Command::Open { item } => actions::open(&item),
        Command::Tasks => page::tasks(),
        Command::Task { item } => page::task(&item),
        Command::Log => page::log(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("rotom: {reason}");
            ExitCode::FAILURE
        }
    }
}

fn print_json(value: &serde_json::Value) -> Result<()> {
    println!("{value}");
    Ok(())
}

fn pause() -> Result<()> {
    let path = state::dir()?.join(state::PAUSED);
    state::write_atomic(&path, &format!("{}\n", jiff::Timestamp::now()))
        .map_err(|error| format!("can't write {}: {error}", path.display()))
}

fn resume() -> Result<()> {
    let path = state::dir()?.join(state::PAUSED);
    match fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("can't remove {}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}
