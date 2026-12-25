//! Rotom, a Prompting Time plugin: `rotom run` is the start command, and every other subcommand is
//! one of the manifest's actions (`prompting-time-plugin.json`).

mod actions;
mod agent;
mod chat;
mod child;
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
mod platform;
mod poll;
mod request;
mod rules;
mod run;
mod secrets;
mod send;
mod settings;
mod signin;
mod slack;
mod state;
mod status;
mod tasks;

use std::fs;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use prompting_time_plugin::confirm::{self, Mode};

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
    /// confirmation: a last `--print` saves the request and prints its fingerprint, `--expect
    /// <fingerprint>` sends it.
    Send {
        #[arg(long = "item", value_name = "TASK_ID")]
        item: String,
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
    /// Hands your request, in your words, to an agent (the AI, model, effort, and context size
    /// `request-choose` last chose, else the settings' AI) that can act in Chrome and Slack
    /// through Rotom's Cua daemon; returns once the running Rotom took it.
    Request {
        /// What the agent should do.
        #[arg(allow_hyphen_values = true)]
        text: String,
    },
    /// Answers an approval or a question the request's agent waits on, after Prompting Time's
    /// confirmation: a last `--print` saves the answer and prints its fingerprint, `--expect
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
    },
    /// Stops the running request (or the one `--item` names), its agent and its Cua daemon.
    RequestStop {
        #[arg(long = "item", value_name = "REQUEST_ID")]
        item: Option<String>,
    },
    /// For the page: prints a request (by default the newest) as its chat, and which request runs
    /// now. With --limit, --before, or --after, only a window of the chat's items: the newest, the
    /// newest before a seq, or the oldest after one.
    RequestView {
        #[arg(long, value_name = "REQUEST_ID")]
        id: Option<String>,
        /// The most items the window holds, 1 to 500; 80 when only --before or --after is given.
        #[arg(long)]
        limit: Option<usize>,
        /// Only items before this seq, as the page reads an older window from its oldest item's.
        #[arg(long, conflicts_with = "after")]
        before: Option<u64>,
        /// Only items after this seq.
        #[arg(long)]
        after: Option<u64>,
    },
    /// For the page: prints a page of the requests as JSON, newest activity first, and the cursor
    /// of the next page.
    RequestList {
        /// How many, from 1 to 200.
        #[arg(long, default_value_t = request::LIST_DEFAULT, value_parser = clap::value_parser!(u16).range(1..=200))]
        limit: u16,
        /// The cursor a page gave as its `next`, for the page after it.
        #[arg(long)]
        before: Option<String>,
        /// Only requests whose title holds this text, ignoring case.
        #[arg(long, allow_hyphen_values = true)]
        query: Option<String>,
    },
    /// Prints the models and efforts an AI (claude, codex, or devin) offers for the page's picker.
    RequestChoices {
        /// Ask the AI's CLI again now, rather than reading the list kept for an hour.
        #[arg(long)]
        refresh: bool,
        ai: String,
    },
    /// Chooses the AI, model, effort, and context size the next request starts with, given as JSON
    /// such as {"ai": "devin", "model": "...", "context_budget": 500000}, and prints it.
    RequestChoose { choice: String },
}

/// The actions Prompting Time confirms, whose arguments end with `--print` or `--expect
/// <fingerprint>`.
const CONFIRMED: [&str; 2] = ["send", "request-answer"];

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().collect();
    // Prompting Time adds a confirm action's flag last; it comes off before clap reads the rest.
    let mode = match args.get(1) {
        Some(action) if CONFIRMED.contains(&action.as_str()) => match confirm::parse(&mut args) {
            Ok(mode) => Some(mode),
            Err(refusal) => return failed(&refusal.to_string()),
        },
        _ => None,
    };
    let result = match Cli::parse_from(args).command {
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
        Command::Send { item } => {
            return confirmed(
                mode,
                |mode| send::send(&item, mode),
                "the message or draft changed after you confirmed; nothing was sent",
            );
        }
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
        } => {
            return confirmed(
                mode,
                |mode| {
                    request::answer(
                        &request,
                        &approval,
                        option.as_deref(),
                        answers,
                        guide.as_deref(),
                        mode,
                    )
                },
                "the approval or your answer changed after you confirmed; nothing was answered",
            );
        }
        Command::RequestStop { item } => request::stop(item.as_deref()),
        Command::RequestView {
            id,
            limit,
            before,
            after,
        } => request::view(id.as_deref(), request::window(limit, before, after)),
        Command::RequestList {
            limit,
            before,
            query,
        } => request::list_page(limit.into(), before.as_deref(), query.as_deref()).map(|page| {
            println!("{}", serde_json::to_string(&page).expect("a list is JSON"));
        }),
        Command::RequestChoices { refresh, ai } => request::choices(&ai, refresh).map(|choices| {
            println!(
                "{}",
                serde_json::to_string(&choices).expect("choices are JSON")
            );
        }),
        Command::RequestChoose { choice } => request::choose(&choice).map(|next| {
            println!(
                "{}",
                serde_json::to_string(&next).expect("a choice is JSON")
            );
        }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => failed(&reason),
    }
}

fn failed(reason: &str) -> ExitCode {
    eprintln!("rotom: {reason}");
    ExitCode::FAILURE
}

/// Runs a confirm action in `mode`, the flag `main` took off its arguments, and exits 13 when
/// its request changed after Matt confirmed it, which has Prompting Time show the new request.
fn confirmed(
    mode: Option<Mode>,
    action: impl FnOnce(&Mode) -> std::result::Result<(), send::Error>,
    changed: &str,
) -> ExitCode {
    match action(&mode.expect("main takes a confirm action's flag off first")) {
        Ok(()) => ExitCode::SUCCESS,
        Err(send::Error::Refused(reason)) => failed(&reason),
        Err(send::Error::Changed) => {
            eprintln!("rotom: {changed}. Prompting Time shows the new request.");
            ExitCode::from(confirm::CHANGED_EXIT as u8)
        }
    }
}

fn print_json(value: &serde_json::Value) -> Result<()> {
    println!("{value}");
    Ok(())
}

fn pause() -> Result<()> {
    let path = state::dir()?.join(state::PAUSED);
    eevee_os::fs::write_atomic(
        &path,
        format!("{}\n", jiff::Timestamp::now()).as_bytes(),
        0o600,
    )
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
