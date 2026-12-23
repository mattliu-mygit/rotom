//! Rotom, a Prompting Time plugin: `rotom run` is the start command, and every other subcommand is
//! one of the manifest's actions (`prompting-time-plugin.json`).

mod actions;
mod agent;
mod chat;
mod child;
mod convert;
mod cua;
mod cua_steps;
mod devin;
mod devin_host;
mod draft;
mod http;
mod judge;
mod log;
mod mark;
mod page;
mod page_types;
mod poll;
mod request;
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
    /// Opens Devin (the Devin address in your settings) in Rotom's own Chrome profile and waits
    /// until you sign in there, so Rotom can read Devin session pages for their pull requests.
    DevinSignIn,
    /// Edits a task's Slack message, or posts a ping's drafted reply, after Prompting Time's
    /// confirmation: `--print` saves the request and prints its fingerprint, `--expect
    /// <fingerprint>` sends it.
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
    /// Drafts a reply to a ping with the AI the settings name, which waits in Ready to send.
    Reply {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
    },
    /// Drafts a ping's reply again, following `--note` when given.
    Redraft {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
        /// What to change, in your words, such as "shorter, and mention the deploy".
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        note: Option<String>,
    },
    /// For the page: saves your edit of a ping's draft in its task file; Slack is unchanged.
    EditDraft {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
        /// The whole draft as it should be sent, without the Rotom AI mark, which Send adds.
        #[arg(allow_hyphen_values = true)]
        text: String,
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
    /// Hands your request, in your words, to an agent (the AI the settings name) that can act in
    /// Chrome and Slack through Rotom's Cua daemon; returns once the running Rotom took it.
    Request {
        /// What the agent should do.
        #[arg(allow_hyphen_values = true)]
        text: String,
    },
    /// Answers an approval or a question the request's agent waits on, after Prompting Time's
    /// confirmation: `--print` saves the answer and prints its fingerprint, `--expect
    /// <fingerprint>` answers.
    RequestAnswer {
        /// The request's ID.
        request: String,
        /// The approval's or the question's ID.
        approval: String,
        /// The approval's option to answer with, such as `allow` or `reject`.
        option: Option<String>,
        /// With the option that rejects the call once: the text the agent gets as its next message.
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        guide: Option<String>,
        /// A question's answer, once per question, in order.
        #[arg(long = "answer", value_name = "TEXT", allow_hyphen_values = true)]
        answers: Vec<String>,
        #[command(flatten)]
        confirm: send::ConfirmFlags,
    },
    /// Stops the running request (or the one `--item` names), its agent and its Cua daemon.
    RequestStop {
        #[arg(long = "item", value_name = "REQUEST_ID")]
        item: Option<String>,
    },
    /// For the page: prints a request (by default the newest) as its chat, and the requests before it.
    RequestView {
        #[arg(long, value_name = "REQUEST_ID")]
        id: Option<String>,
    },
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
        Command::DevinSignIn => cua_steps::sign_in(),
        Command::Send { item, confirm } => match (confirm.mode())
            .map_err(send::Error::Refused)
            .and_then(|mode| send::send(&item, &mode))
        {
            Ok(()) => Ok(()),
            Err(send::Error::Refused(reason)) => Err(reason),
            Err(send::Error::Changed) => {
                eprintln!(
                    "rotom: the message or draft changed after you confirmed; nothing was sent. \
                     Prompting Time shows the new request."
                );
                return ExitCode::from(prompting_time_plugin::confirm::CHANGED_EXIT as u8);
            }
        },
        Command::Skip { item } => actions::skip(&item),
        Command::Done { item } => actions::done(&item),
        Command::Open { item } => actions::open(&item),
        Command::Reply { item } => draft::draft(&item, false, None),
        Command::Redraft { item, note } => draft::draft(&item, true, note.as_deref()),
        Command::EditDraft { item, text } => draft::edit(&item, &text),
        Command::Tasks => page::tasks(),
        Command::Task { item } => page::task(&item),
        Command::Log => page::log(),
        Command::Request { text } => request::start(&text),
        Command::RequestAnswer {
            request,
            approval,
            option,
            guide,
            answers,
            confirm,
        } => match (confirm.mode())
            .map_err(request::AnswerError::Refused)
            .and_then(|mode| {
                request::answer(
                    &request,
                    &approval,
                    option.as_deref(),
                    answers,
                    guide.as_deref(),
                    &mode,
                )
            }) {
            Ok(()) => Ok(()),
            Err(request::AnswerError::Refused(reason)) => Err(reason),
            Err(request::AnswerError::Changed) => {
                eprintln!(
                    "rotom: the approval or your answer changed after you confirmed; nothing was \
                     answered. Prompting Time shows the new request."
                );
                return ExitCode::from(prompting_time_plugin::confirm::CHANGED_EXIT as u8);
            }
        },
        Command::RequestStop { item } => request::stop(item.as_deref()),
        Command::RequestView { id } => request::view(id.as_deref()),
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
