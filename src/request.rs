//! Requests: what Matt asks an agent to do in his words, from the box on Rotom's page. The agent
//! (Claude Code or Devin, from the `ai` setting) drives Chrome and Slack desktop through Rotom's
//! Cua daemon for requests (`cua::REQUEST`). Each request is one chat in eevee-chat's store
//! (`<state>/chats/`), which eevee-chat's host runs inside `rotom run` (`chat.rs`), so the session
//! outlives the action that started it and still ends with Rotom. The actions are thin calls into
//! eevee-chat:
//!
//! - `request <text>` makes a chat and sends it the text, and returns once `rotom run` took it. It
//!   isn't confirmed: Matt accepted that an agent he starts with his own words can act in Chrome
//!   and Slack, posting included, without Prompting Time's confirmation. What the agent's CLI asks
//!   about, such as a shell command, waits for his confirmed answer (`request-answer`). One request
//!   runs at a time, and a follow-up is a new request, with a session of its own.
//! - `request-stop [--item <id>]` stops the running request and waits until it and its Cua daemon
//!   have stopped.
//! - `request-answer <id> <approval> <option> [--guide <text>]` answers an approval, and
//!   `request-answer <id> <question> --answer <text>…` the agent's questions, after Prompting
//!   Time's confirmation of eevee-chat's text for the answer.
//! - `request-view [--id <id>]` prints a request (by default the newest) as its chat, in
//!   eevee-chat's format, and the requests before it, for the page.
//!
//! A request's ID is its chat's. `request-chats` lists them, oldest first, since eevee-chat's store
//! lists only the chats that run.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use eevee::events::EndReason;
use eevee_chat::format::{Item, Status};
use eevee_chat::store::{FileStore, Reply, Store, Stored};
use eevee_chat::{ChatId, actions};
use jiff::Timestamp;
use prompting_time_plugin::confirm::{self, Mode, Outcome, Refusal};
use prompting_time_plugin::{progress, run_lock};

use crate::chat::NO_CODEX;
use crate::page_types::{RequestResponse, RequestState, RequestView};
use crate::settings::{self, Ai};
use crate::{Result, cua, state};

/// How long `request` waits for `rotom run` to take it, and `request-stop` for it to stop.
const TAKE_WAIT: Duration = Duration::from_secs(10);
const STOP_WAIT: Duration = Duration::from_secs(20);
/// The most earlier requests `request-view` lists.
const EARLIER: usize = 20;

pub fn store(state: &Path) -> Result<FileStore> {
    FileStore::new(state).map_err(|error| error.to_string())
}

/// Every request's chat, oldest first.
pub fn ids(state: &Path) -> Vec<ChatId> {
    fs::read_to_string(state.join(state::REQUEST_CHATS))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.parse().ok())
        .collect()
}

/// Adds `chat` to the requests' list.
pub fn list(state: &Path, chat: &ChatId) -> Result<()> {
    let path = state.join(state::REQUEST_CHATS);
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(format!("{chat}\n").as_bytes()))
        .map_err(|error| format!("can't write {}: {error}", path.display()))
}

/// The request that runs now, if one does: only the newest can, as one runs at a time.
pub fn running(state: &Path, store: &FileStore) -> Option<(ChatId, Stored)> {
    let newest = ids(state).pop()?;
    let stored = store.read(&newest).ok()?;
    (stored.head.status != Status::Idle).then_some((newest, stored))
}

fn parse(id: &str) -> Result<ChatId> {
    id.parse().map_err(|_| format!("{id} isn't a request's ID"))
}

/// Matt's words: the chat's first message.
pub fn text(stored: &Stored) -> &str {
    stored
        .items
        .iter()
        .find_map(|item| match item {
            Item::User { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The request as the page lists it.
pub fn summary(chat: &ChatId, stored: &Stored) -> RequestView {
    let at = stored.items.iter().find_map(|item| match item {
        Item::User { at, .. } => Some(*at),
        _ => None,
    });
    let state = match stored.head.status {
        Status::Waiting => RequestState::Queued,
        Status::Idle => {
            // The last turn's end; a message that never ran ends nothing, as when Matt stopped it
            // before the agent read it.
            let last = stored.items.iter().rev().find_map(|item| match item {
                Item::Ended { reason, .. } => Some(Some(*reason)),
                Item::User { .. } => Some(None),
                _ => None,
            });
            match last.flatten() {
                Some(EndReason::Completed) => RequestState::Done,
                Some(EndReason::Failed) => RequestState::Failed,
                _ => RequestState::Stopped,
            }
        }
        _ => RequestState::Running,
    };
    RequestView {
        id: chat.to_string(),
        text: text(stored).to_owned(),
        ai: stored.head.settings["ai"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        state,
        created_at: at
            .and_then(|ms| Timestamp::from_millisecond(ms as i64).ok())
            .unwrap_or(Timestamp::UNIX_EPOCH)
            .to_string(),
    }
}

/// The line naming the request in each confirmation of an answer to its agent.
pub fn context(text: &str) -> String {
    let line: String = short(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("Rotom request: {line}")
}

/// `request <text>`: hands Matt's request to the running Rotom, which starts the agent, and returns
/// once it took it.
pub fn start(text: &str) -> Result<()> {
    let state = state::dir()?;
    let text = text.trim();
    if text.is_empty() {
        return Err("the request is empty; say what the agent should do".into());
    }
    let settings = settings::load(&state)?;
    if settings.ai == Ai::Codex {
        return Err(NO_CODEX.into());
    }
    let Some(pid) = run_lock::holder(&state, state::NAME) else {
        return Err(
            "Rotom isn't running, so nothing can run the request; start it in Prompting Time"
                .into(),
        );
    };
    let store = store(&state)?;
    let chat = {
        // So of two requests at once only one starts.
        let lock_path = state.join(state::REQUEST_LOCK);
        let lock = File::create(&lock_path)
            .and_then(|lock| lock.lock().map(|()| lock))
            .map_err(|error| format!("can't lock {}: {error}", lock_path.display()))?;
        if let Some((_, running)) = running(&state, &store) {
            return Err(format!(
                "Rotom runs one request at a time, and is still on \"{}\"; stop it or wait for it to end",
                short(self::text(&running))
            ));
        }
        let _ = progress::report("Handing your request to Rotom");
        let settings = serde_json::json!({"ai": settings.ai.name()});
        let chat = actions::new_chat(&store, settings, Some(&context(text)))
            .map_err(|error| error.to_string())?;
        actions::send(&store, &chat, text).map_err(|error| error.to_string())?;
        list(&state, &chat)?;
        drop(lock);
        chat
    };
    let started = Instant::now();
    while status(&store, &chat)? == Status::Waiting {
        if started.elapsed() > TAKE_WAIT {
            // Stopped here, it never starts by surprise later. Should Rotom take it between the
            // look above and this stop, the stop ends it at once.
            let _ = actions::stop(&store, &chat);
            return Err(format!(
                "Rotom (process {pid}) didn't take the request within {} s",
                TAKE_WAIT.as_secs()
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
    println!(
        "Rotom started your request with {}; follow it on Rotom's page.",
        settings.ai.name()
    );
    Ok(())
}

fn status(store: &FileStore, chat: &ChatId) -> Result<Status> {
    Ok(store
        .read(chat)
        .map_err(|error| error.to_string())?
        .head
        .status)
}

/// `request-stop [--item <id>]`: stops the running request (or request `id`), and waits until it
/// has, its agent and its Cua daemon stopped.
pub fn stop(id: Option<&str>) -> Result<()> {
    let state = state::dir()?;
    let store = store(&state)?;
    let chat = match id {
        Some(id) => parse(id)?,
        None => match running(&state, &store) {
            Some((chat, _)) => chat,
            None => {
                println!("No request is running.");
                return Ok(());
            }
        },
    };
    if status(&store, &chat)? == Status::Idle {
        println!("The request already ended.");
        return Ok(());
    }
    let _ = progress::report("Stopping your request");
    actions::stop(&store, &chat).map_err(|error| error.to_string())?;
    let started = Instant::now();
    while status(&store, &chat)? != Status::Idle || cua::held(&state, &cua::REQUEST) {
        if run_lock::holder(&state, state::NAME).is_none() {
            return Err(
                "Rotom isn't running; the request stopped with it, and shows so once Rotom starts"
                    .into(),
            );
        }
        if started.elapsed() > STOP_WAIT {
            return Err(format!(
                "the request didn't stop within {} s; Rotom stops it as soon as it can",
                STOP_WAIT.as_secs()
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
    println!("Stopped your request.");
    Ok(())
}

/// `request-view [--id <id>]`: prints request `id`, or the newest, as its chat, with the requests
/// before it. It reads each listed request's chat whole: keep a summary beside `request-chats` if
/// the list ever reads slowly.
pub fn view(id: Option<&str>) -> Result<()> {
    let state = state::dir()?;
    let store = store(&state)?;
    let mut ids = ids(&state);
    let chosen = match id {
        Some(id) => Some(parse(id)?),
        None => ids.last().cloned(),
    };
    let (request, chat) = match &chosen {
        Some(chat) => {
            let stored = store
                .read(chat)
                .map_err(|error| format!("Rotom has no request {chat}: {error}"))?;
            let read = actions::read(&store, chat).map_err(|error| error.to_string())?;
            (Some(summary(chat, &stored)), Some(read))
        }
        None => (None, None),
    };
    ids.reverse();
    let requests: Vec<RequestView> = ids
        .iter()
        .filter_map(|chat| Some(summary(chat, &store.read(chat).ok()?)))
        .take(EARLIER)
        .collect();
    let running = requests
        .first()
        .filter(|newest| matches!(newest.state, RequestState::Queued | RequestState::Running))
        .map(|newest| newest.id.clone());
    let response = RequestResponse {
        format: 1,
        request,
        chat,
        running,
        requests,
    };
    println!(
        "{}",
        serde_json::to_string(&response).expect("a page response is JSON")
    );
    Ok(())
}

/// Why `request-answer` answered nothing.
pub enum AnswerError {
    Refused(String),
    /// The answer's text changed after Matt confirmed it; exit with `confirm::CHANGED_EXIT`.
    Changed,
}

impl From<String> for AnswerError {
    fn from(reason: String) -> Self {
        AnswerError::Refused(reason)
    }
}

/// `request-answer <id> <request> [<option>] [--guide <text>] [--answer <text>…] (--print |
/// --expect <fingerprint>)`: answers the approval `request` that request `id`'s agent waits on
/// with one of its options, and with `--guide`, rejects the call once and gives the agent
/// `guidance` as its next message; or answers its question `request` with `answers`, one per
/// question. Prompting Time confirms it as it confirms a Send, since an approval is what lets the
/// agent run the call: `--print` saves eevee-chat's text for the answer (the request, what the
/// agent asks, the answer, and the guidance) and prints its fingerprint; `--expect` records the
/// answer with that fingerprint, which the host checks against its own text before it answers the
/// agent. A text that changed since answers nothing and exits 13.
pub fn answer(
    id: &str,
    request: &str,
    option: Option<&str>,
    answers: Vec<String>,
    guidance: Option<&str>,
    mode: &Mode,
) -> std::result::Result<(), AnswerError> {
    let state = state::dir()?;
    let store = store(&state)?;
    let chat = parse(id)?;
    let reply = match (option, answers.is_empty()) {
        (Some(option), true) => Reply::Option {
            option: option.to_owned(),
            guidance: guidance.map(str::to_owned),
        },
        (None, false) if guidance.is_none() => Reply::Answers(answers),
        _ => {
            return Err(AnswerError::Refused(
                "nothing answered: answer an approval with one option, with --guide or without, \
                 or a question with --answer"
                    .into(),
            ));
        }
    };
    let text =
        actions::answer_text(&store, &chat, request, &reply).map_err(|error| error.to_string())?;
    // answer_text took only the ID of an item the chat waits on: 32 hex digits.
    let folder = state.join(state::REQUESTS);
    fs::create_dir_all(&folder)
        .map_err(|error| format!("can't make {}: {error}", folder.display()))?;
    let file = folder.join(format!("answer-{request}.json"));
    match confirm::confirm(&file, &text, mode, &mut std::io::stdout()) {
        Ok(Outcome::Printed) => Ok(()),
        Ok(Outcome::Confirmed) => {
            let read = actions::read(&store, &chat).map_err(|error| error.to_string())?;
            let fingerprint = confirm::fingerprint(&text);
            actions::answer_apply(&store, &chat, request, reply.clone(), &fingerprint)
                .map_err(|error| error.to_string())?;
            let asked = read.items.iter().find(|item| item.id() == request);
            match (asked, &reply) {
                (
                    Some(Item::Approval { title, options, .. }),
                    Reply::Option { option, guidance },
                ) => {
                    let label = (options.iter())
                        .find(|offered| offered.option_id == *option)
                        .map_or(option.as_str(), |offered| offered.label.as_str());
                    let guided = if guidance.is_some() {
                        ", with your guidance"
                    } else {
                        ""
                    };
                    println!("Answered {title}: {label}{guided}");
                }
                _ => println!("Answered the agent's question."),
            }
            Ok(())
        }
        Err(Refusal::Changed) => Err(AnswerError::Changed),
        Err(Refusal::TooLarge { bytes }) => Err(AnswerError::Refused(format!(
            "the answer is {bytes} bytes, more than the 1 MiB Prompting Time shows; nothing was answered"
        ))),
        Err(Refusal::Io(error)) => Err(AnswerError::Refused(format!(
            "can't save {}: {error}",
            file.display()
        ))),
    }
}

/// The first 60 characters of `text`, on one line.
pub fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(60) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requests_context_is_one_short_line() {
        let text = format!("Open\tthe\u{7} PR\n{}", "x".repeat(300));
        let context = context(&text);
        assert!(
            context.starts_with("Rotom request: Open the  PR x"),
            "{context}"
        );
        assert!(context.chars().count() <= eevee_chat::store::CONTEXT_MAX);
        assert!(!context.chars().any(char::is_control));
    }
}
