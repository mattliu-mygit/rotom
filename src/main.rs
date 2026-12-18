//! Rotom, a Prompting Time plugin: `rotom run` is the start command, and every other subcommand is
//! one of the manifest's actions (`prompting-time-plugin.json`).

mod run;
mod settings;
mod signals;
mod state;
mod status;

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
