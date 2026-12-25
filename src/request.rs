//! Requests: what Matt asks an agent to do in his words, from the box on Rotom's page. The agent
//! (Claude Code, Devin, or Codex, from the `ai` setting) drives Chrome and Slack desktop through
//! Rotom's Cua daemon for requests (`cua::REQUEST`). Each request is one chat in eevee-chat's store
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
//!   eevee-chat's format, for the page.
//! - `request-list [--limit <n>] [--before <cursor>] [--query <text>]` prints a page of the
//!   requests, newest activity first, as eevee-chat lists chats, for the page's history.
//! - `request-choices [--refresh] <ai>` lists an AI's models and efforts, and `request-choose
//!   <choice>` chooses the AI, model, effort, and context size the next request starts with.
//!
//! A request's ID is its chat's. `request-chats` lists them, oldest first, which tells the newest,
//! the only one that can run.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use eevee::events::EndReason;
use eevee_chat::choice::{self, Choice};
use eevee_chat::choices::{Ai, Choices};
use eevee_chat::format::{ChatList, ChatWindow, Item, Status};
use eevee_chat::store::{FileStore, Head, Reply, Store, Stored, WINDOW_DEFAULT, Window};
use eevee_chat::{ChatId, actions};
use jiff::Timestamp;
use prompting_time_plugin::confirm::{self, Mode, Outcome};
use prompting_time_plugin::{RUN_LOCK, progress, run_lock};

use crate::page_types::{RequestResponse, RequestState, RequestView};
use crate::settings;
use crate::{Result, cua, send, state};

/// How long `request` waits for `rotom run` to take it, and `request-stop` for it to stop.
const TAKE_WAIT: Duration = Duration::from_secs(10);
const STOP_WAIT: Duration = Duration::from_secs(20);
/// How many requests a page of `request-list` holds unless `--limit` says.
pub const LIST_DEFAULT: u16 = 50;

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
    let newest = running_id(state, store)?;
    let stored = store.read(&newest).ok()?;
    Some((newest, stored))
}

/// The ID of the request that runs now, from its chat's head alone.
fn running_id(state: &Path, store: &FileStore) -> Option<ChatId> {
    let newest = ids(state).pop()?;
    let head = store.head(&newest).ok()?;
    (head.status != Status::Idle).then_some(newest)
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

/// The AI, model, effort, and context size a request's chat `settings` choose
/// ([`eevee_chat::choice`]).
pub fn choice_of(settings: &serde_json::Value) -> Result<Choice> {
    Choice::of(settings)?
        .ok_or_else(|| format!("the request's settings {settings} choose no AI Rotom knows"))
}

/// The AI's name as the settings and the page give it, such as `Claude Code`.
pub fn ai_name(ai: Ai) -> &'static str {
    match ai {
        Ai::Claude => "Claude Code",
        Ai::Devin => "Devin",
        Ai::Codex => "Codex CLI",
    }
}

/// What `<state>/request-choice.json` holds: the AI a new request runs, the last one chosen on the
/// page, and the model, effort, and context size last chosen for each AI.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Chosen {
    ai: Option<Ai>,
    #[serde(default)]
    models: BTreeMap<String, Picked>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Picked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context_budget: Option<u32>,
}

fn chosen_file(state: &Path) -> Result<Chosen> {
    let path = state.join(state::REQUEST_CHOICE);
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|error| format!("{} isn't Rotom's request choice: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Chosen::default()),
        Err(error) => Err(format!("can't read {}: {error}", path.display())),
    }
}

/// The choice a new request starts with: the last one chosen on the page, else the settings' AI
/// at its CLI's default model.
pub fn next_choice(state: &Path) -> Result<Choice> {
    let chosen = chosen_file(state)?;
    let ai = match chosen.ai {
        Some(ai) => ai,
        None => match settings::load(state)?.ai {
            settings::Ai::Claude => Ai::Claude,
            settings::Ai::Devin => Ai::Devin,
            settings::Ai::Codex => Ai::Codex,
        },
    };
    let picked = chosen.models.get(ai.name()).cloned().unwrap_or_default();
    Ok(Choice {
        ai,
        model: picked.model,
        effort: picked.effort,
        context_budget: picked.context_budget,
    })
}

/// Records `choice` as the one a new request starts with. A choice naming only an AI, as switching
/// the AI does, keeps the model, effort, and context size last chosen for that AI.
fn remember(state: &Path, choice: &Choice) -> Result<()> {
    let mut chosen = chosen_file(state)?;
    chosen.ai = Some(choice.ai);
    if choice.model.is_some() || choice.effort.is_some() || choice.context_budget.is_some() {
        chosen.models.insert(
            choice.ai.name().into(),
            Picked {
                model: choice.model.clone(),
                effort: choice.effort.clone(),
                context_budget: choice.context_budget,
            },
        );
    }
    let path = state.join(state::REQUEST_CHOICE);
    let text = serde_json::to_string_pretty(&chosen).expect("a choice is JSON");
    eevee_os::fs::write_atomic(&path, format!("{text}\n").as_bytes(), 0o600)
        .map_err(|error| format!("can't write {}: {error}", path.display()))
}

/// The folder of the AIs' model lists, which eevee-chat makes again: `<cache>/choices`.
pub fn lists() -> Result<PathBuf> {
    Ok(state::cache()?.join(state::CHOICES))
}

/// Why a request can't start with `choice`, before eevee-chat's own refusal as its session opens:
/// an effort on Devin, whose model names it, or a context size the AI doesn't take.
fn unrunnable(choice: &Choice) -> Option<String> {
    if choice.ai == Ai::Devin && choice.effort.is_some() {
        return Some("Devin takes no effort of its own; its model names it".into());
    }
    (choice.context_budget).and_then(|tokens| choice::check_budget(choice.ai, tokens))
}

/// `request-list [--limit <n>] [--before <cursor>] [--query <text>]`: a page of the requests,
/// newest activity first, each with its title (Matt's first line), times, AI, model, status, and
/// message count, and the cursor of the next page; with `--query`, only those whose title holds
/// it, ignoring case. Reads each request's head only.
pub fn list_page(limit: usize, before: Option<&str>, query: Option<&str>) -> Result<ChatList> {
    let state = state::dir()?;
    actions::list(&store(&state)?, limit, before, query).map_err(|error| error.to_string())
}

/// `request-choices [--refresh] <ai>`: the models and efforts `ai` (`claude`, `codex`, or
/// `devin`) offers, as eevee-chat lists them from its CLI and keeps them in [`lists`]; with
/// `--refresh`, read from the CLI now, as the page asks once a list it got is stale.
pub fn choices(ai: &str, refresh: bool) -> Result<Choices> {
    let ai: Ai = ai
        .parse()
        .map_err(|error: eevee_chat::Error| error.to_string())?;
    actions::choices(&lists()?, ai, refresh).map_err(|error| error.to_string())
}

/// `request-choose <choice>`, the choice as JSON such as `{"ai": "devin", "model":
/// "claude-opus-5-5-medium-fast", "context_budget": 500000}`: the AI, model, effort, and context
/// size (the tokens at which the agent compacts the conversation) the next request starts with.
/// A running request keeps its own: each message is a new request. Refused for an effort on
/// Devin, a size the AI doesn't take (`eevee_chat::choice::check_budget`), and a model or effort
/// the AI's kept list doesn't offer. Returns the next request's choice.
pub fn choose(choice: &str) -> Result<Choice> {
    let choice: Choice = serde_json::from_str(choice).map_err(|error| {
        format!("{choice} isn't a choice of AI, model, effort, and context size: {error}")
    })?;
    let state = state::dir()?;
    if let Some(why) = unrunnable(&choice) {
        return Err(format!("nothing chosen: {why}"));
    }
    let list = eevee_chat::choices::cached(choice.ai, &lists()?);
    if let Some(why) = list.and_then(|list| choice.unoffered(&list)) {
        return Err(format!("nothing chosen: {why}"));
    }
    remember(&state, &choice)?;
    next_choice(&state)
}

/// The request as the page lists it.
pub fn summary(chat: &ChatId, stored: &Stored) -> RequestView {
    summary_of(chat, &stored.head, &stored.items, &stored.items)
}

/// The request as the page lists it, from its chat's `head`, its `first` items, which hold Matt's
/// words, and its `newest`, which hold how its last turn ended.
fn summary_of(chat: &ChatId, head: &Head, first: &[Item], newest: &[Item]) -> RequestView {
    let asked = first.iter().find_map(|item| match item {
        Item::User { text, at, .. } => Some((text.as_str(), *at)),
        _ => None,
    });
    let state = match head.status {
        Status::Waiting => RequestState::Queued,
        Status::Idle => {
            // The last turn's end; a message that never ran ends nothing, as when Matt stopped it
            // before the agent read it.
            let last = newest.iter().rev().find_map(|item| match item {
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
        text: asked.map(|(text, _)| text).unwrap_or_default().to_owned(),
        ai: choice_of(&head.settings)
            .map(|choice| ai_name(choice.ai).to_owned())
            .unwrap_or_default(),
        model: choice_of(&head.settings)
            .ok()
            .and_then(|choice| choice.model),
        state,
        created_at: rfc3339(asked.map(|(_, at)| at)),
    }
}

/// `ms`, milliseconds since the Unix epoch, in RFC 3339, as the page and Prompting Time read
/// times; the epoch when there is none.
pub fn rfc3339(ms: Option<u64>) -> String {
    ms.and_then(|ms| Timestamp::from_millisecond(ms as i64).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_string()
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
    if let Some(why) = cua::unavailable() {
        return Err(format!("Rotom can't run requests here: {why}"));
    }
    let state = state::dir()?;
    let text = text.trim();
    if text.is_empty() {
        return Err("the request is empty; say what the agent should do".into());
    }
    let choice = next_choice(&state)?;
    if let Some(why) = unrunnable(&choice) {
        return Err(why);
    }
    let Some(pid) = run_lock::holder(&state, RUN_LOCK, state::NAME) else {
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
        let settings = serde_json::to_value(&choice).expect("a choice is JSON");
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
        ai_name(choice.ai)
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
        if run_lock::holder(&state, RUN_LOCK, state::NAME).is_none() {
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

/// The window `request-view --limit/--before/--after` names, or None for the whole chat when none
/// is given. `--before` or `--after` alone takes eevee-chat's default limit.
pub fn window(limit: Option<usize>, before: Option<u64>, after: Option<u64>) -> Option<Window> {
    (limit.is_some() || before.is_some() || after.is_some()).then(|| Window {
        before,
        after,
        limit: limit.unwrap_or(WINDOW_DEFAULT),
    })
}

/// How many of a chat's first items `request-view` reads for Matt's words when its window doesn't
/// start at the first: his message is the first item, after any the chat starts with.
const FIRST_ITEMS: u64 = 8;

/// `request-view [--id <id>] [--limit <n>] [--before <seq>] [--after <seq>]`: prints request `id`,
/// or the newest, as its chat, and which request runs now. With a window, only its items
/// (eevee-chat's `read_window`); without one, all of them. The page lists the others with
/// `request-list`.
pub fn view(id: Option<&str>, window: Option<Window>) -> Result<()> {
    let state = state::dir()?;
    let store = store(&state)?;
    let chosen = match id {
        Some(id) => Some(parse(id)?),
        None => ids(&state).pop(),
    };
    let (request, chat) = match &chosen {
        Some(chat) => {
            let head = store
                .head(chat)
                .map_err(|error| format!("Rotom has no request {chat}: {error}"))?;
            let read = match window {
                Some(window) => actions::read_window(&store, chat, window),
                None => actions::read(&store, chat).map(|whole| {
                    let total = whole.items.len() as u64;
                    ChatWindow {
                        chat: whole,
                        first_seq: 0,
                        has_older: false,
                        has_newer: false,
                        total,
                    }
                }),
            }
            .map_err(|error| error.to_string())?;
            let oldest;
            let first = if read.first_seq == 0 {
                &read.chat.items
            } else {
                let window = Window {
                    before: Some(FIRST_ITEMS),
                    after: None,
                    limit: FIRST_ITEMS as usize,
                };
                oldest = actions::read_window(&store, chat, window)
                    .map_err(|error| error.to_string())?
                    .chat
                    .items;
                &oldest
            };
            // How the last turn ended is in the chat's newest items, which an older window
            // leaves out.
            let latest;
            let newest = if read.has_newer {
                latest = actions::read_window(&store, chat, Window::newest(WINDOW_DEFAULT))
                    .map_err(|error| error.to_string())?
                    .chat
                    .items;
                &latest
            } else {
                &read.chat.items
            };
            (Some(summary_of(chat, &head, first, newest)), Some(read))
        }
        None => (None, None),
    };
    let running = running_id(&state, &store).map(|chat| chat.to_string());
    let response = RequestResponse {
        format: 1,
        request,
        chat,
        running,
        next: next_choice(&state)?,
    };
    println!(
        "{}",
        serde_json::to_string(&response).expect("a page response is JSON")
    );
    Ok(())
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
) -> std::result::Result<(), send::Error> {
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
            return Err(send::Error::Refused(
                "nothing answered: answer an approval with one option, with --guide or without, \
                 or a question with --answer"
                    .into(),
            ));
        }
    };
    let text =
        actions::answer_text(&store, &chat, request, &reply).map_err(|error| error.to_string())?;
    // answer_text took only the ID of an item the chat waits on: 32 hex digits.
    let file = Path::new(state::REQUESTS).join(format!("answer-{request}.json"));
    match confirm::confirm(mode, &text, &state, &file, &mut std::io::stdout())? {
        Outcome::Printed => Ok(()),
        Outcome::Confirmed => {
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

    /// examples/request-choice.json is what the Request tab's picker writes: a new request starts
    /// on its AI and model, and every AI's choice in it is one a request can run.
    #[test]
    fn the_example_request_choice_starts_a_request_on_its_ai_and_model() {
        let state = tempfile::tempdir().unwrap();
        let example = include_str!("../examples/request-choice.json");
        fs::write(state.path().join(state::REQUEST_CHOICE), example).unwrap();
        let next = next_choice(state.path()).unwrap();
        assert_eq!(next.ai, Ai::Codex);
        assert_eq!(next.model.as_deref(), Some("gpt-5.5"));
        assert_eq!(next.effort.as_deref(), Some("high"));

        let chosen = chosen_file(state.path()).unwrap();
        assert_eq!(chosen.models.len(), 3);
        for (ai, picked) in chosen.models {
            let choice = Choice {
                ai: serde_json::from_value(serde_json::json!(ai)).unwrap(),
                model: picked.model,
                effort: picked.effort,
                context_budget: picked.context_budget,
            };
            assert_eq!(unrunnable(&choice), None, "{ai}");
        }
    }

    #[test]
    fn a_requests_settings_choose_its_ai_and_model() {
        let settings = serde_json::json!({"ai": "devin", "model": "m", "context_budget": 600000});
        let choice = choice_of(&settings).unwrap();
        assert_eq!(choice.ai, Ai::Devin);
        assert_eq!(choice.model.as_deref(), Some("m"));
        assert_eq!(choice.context_budget, Some(600_000));
        assert!(choice_of(&serde_json::json!({"ai": "Gemini"})).is_err());
    }
}
