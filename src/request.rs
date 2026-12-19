//! Requests: what Matt asks an agent to do in his words, from the box on Rotom's page. The agent
//! (Claude Code or Devin, from the `ai` setting) drives Chrome and Slack desktop through Rotom's
//! Cua daemon for requests (`cua::REQUEST`), as an MCP server; `request_host.rs` runs it inside
//! `rotom run`, which Prompting Time keeps running and stops with SIGTERM when it quits, so the
//! session outlives the action that started it and still ends with Rotom.
//!
//! - `request <text>` writes `<state>/requests/<id>/request.json` and `request-start`, and returns
//!   once `rotom run` takes it, as `round` does. It isn't confirmed: Matt accepted that an agent he
//!   starts with his own words can act in Chrome and Slack, posting included, without Prompting
//!   Time's confirmation. What the agent's CLI asks about, such as a shell command, waits for his
//!   confirmed answer (`approvals.rs`). One request runs at a time.
//! - `request-stop [--item <id>]` asks the running request to stop and waits until it has.
//! - `request-view [--id <id>]` prints a request (by default the newest), its events, the
//!   approvals it waits on, and the requests before it, for the page.
//!
//! Each request's folder holds `request.json` (what `page_types::AgentRequest` describes),
//! `events.jsonl` (one `page_types::RequestEvent` per line: Matt's words, the agent's messages and
//! tool steps, approvals and their answers, and the end), `stop` while a stop is asked for, and the
//! agent's transcript (`transcript/`, eevee's). The agent itself works in a temporary folder of its
//! own, outside Rotom's state.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use prompting_time_plugin::{progress, run_lock};
use serde_json::json;

use crate::page_types::{AgentRequest, RequestEvent, RequestResponse, RequestState};
use crate::settings::{self, Ai};
use crate::{Result, approvals, log, state};

/// How long `request` waits for `rotom run` to take it, and `request-stop` for it to stop.
const TAKE_WAIT: Duration = Duration::from_secs(10);
const STOP_WAIT: Duration = Duration::from_secs(20);
/// The most earlier requests `request-view` lists.
const EARLIER: usize = 20;
/// The file in a request's folder that asks it to stop.
pub const STOP: &str = "stop";

/// Why Codex can't take a request.
pub const NO_CODEX: &str = "Codex CLI can't take requests: Rotom gives the agent Cua as an MCP \
                            server, which eevee passes only to Claude Code and Devin sessions. \
                            Choose Claude Code or Devin as the AI in Rotom's settings.";

/// Whether `id` is one `new_id` makes, so no ID names a file outside its folder.
pub fn is_id(id: &str) -> bool {
    id.len() <= 64
        && id.strip_prefix("request-").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase() || byte == b'-')
        })
}

/// A new request's ID, such as `request-20261219-101500-123456-1a2b3c`, which sorts by when it was
/// made, to the microsecond, so a request started in the same second as the last still sorts
/// after it.
fn new_id() -> Result<String> {
    let random = approvals::new_id().map_err(|error| format!("can't make an ID: {error}"))?;
    let now = Timestamp::now();
    Ok(format!(
        "request-{}-{:06}-{}",
        now.strftime("%Y%m%d-%H%M%S"),
        now.subsec_microsecond(),
        &random[..6]
    ))
}

pub fn folder(state: &Path, id: &str) -> PathBuf {
    state.join(state::REQUESTS).join(id)
}

fn file(state: &Path, id: &str) -> PathBuf {
    folder(state, id).join("request.json")
}

pub fn read(state: &Path, id: &str) -> Result<AgentRequest> {
    if !is_id(id) {
        return Err(format!("{id} isn't a request's ID"));
    }
    let path = file(state, id);
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("Rotom has no request {id} ({}: {error})", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|error| format!("{} is unreadable: {error}", path.display()))
}

pub fn write(state: &Path, request: &AgentRequest) -> Result<()> {
    let path = file(state, &request.id);
    let text = serde_json::to_string_pretty(request).expect("a request is JSON") + "\n";
    state::write_atomic(&path, &text)
        .map_err(|error| format!("can't write {}: {error}", path.display()))
}

/// Moves `request` to `to`, saying why when it failed or stopped, and writes it.
pub fn set_state(
    state: &Path,
    request: &mut AgentRequest,
    to: RequestState,
    error: Option<String>,
) -> Result<()> {
    request.state = to;
    request.updated_at = Timestamp::now().to_string();
    if to.ended() {
        request.ended_at = Some(request.updated_at.clone());
        request.error = error;
    }
    write(state, request)
}

/// Appends `event` to the request's `events.jsonl`; a failure is printed, as the action log's is.
pub fn event(state: &Path, id: &str, event: RequestEvent) {
    let path = folder(state, id).join("events.jsonl");
    let line = serde_json::to_string(&event).expect("an event is JSON");
    let written = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()));
    if let Err(error) = written {
        eprintln!("can't append to {}: {error}", path.display());
    }
}

pub fn now() -> String {
    Timestamp::now().to_string()
}

/// The request's events, oldest first; a line cut short is left out.
pub fn events(state: &Path, id: &str) -> Vec<RequestEvent> {
    fs::read_to_string(folder(state, id).join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Every request, newest first.
pub fn all(state: &Path) -> Vec<AgentRequest> {
    let mut ids: Vec<String> = fs::read_dir(state.join(state::REQUESTS))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| is_id(name))
        .collect();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids.iter().filter_map(|id| read(state, id).ok()).collect()
}

/// The request `rotom run` hosts now, if one runs.
pub fn current(state: &Path) -> Option<AgentRequest> {
    let id = fs::read_to_string(state.join(state::REQUEST_CURRENT)).ok()?;
    read(state, id.trim())
        .ok()
        .filter(|request| !request.state.ended())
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
    if let Some(running) = current(&state) {
        return Err(format!(
            "Rotom runs one request at a time, and is still on \"{}\"; stop it or wait for it to end",
            short(&running.text)
        ));
    }
    let marker = state.join(state::REQUEST_START);
    if marker.exists() {
        return Err("another request is starting; try again in a moment".into());
    }
    let _ = progress::report("Handing your request to Rotom");
    let id = new_id()?;
    let at = now();
    let request = AgentRequest {
        id: id.clone(),
        text: text.to_owned(),
        ai: settings.ai.name().to_owned(),
        state: RequestState::Queued,
        created_at: at.clone(),
        updated_at: at.clone(),
        ended_at: None,
        error: None,
        answer: None,
    };
    write(&state, &request)?;
    event(
        &state,
        &id,
        RequestEvent::Asked {
            at,
            text: text.to_owned(),
        },
    );
    // Made only if it isn't there, so of two requests at once only one starts.
    let made = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker)
        .and_then(|mut file| file.write_all(format!("{id}\n").as_bytes()));
    if let Err(error) = made {
        let mut request = request;
        let why = "another request was starting".to_owned();
        let _ = set_state(
            &state,
            &mut request,
            RequestState::Failed,
            Some(why.clone()),
        );
        return Err(match error.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{why}; try again in a moment"),
            _ => format!("can't write {}: {error}", marker.display()),
        });
    }
    let started = Instant::now();
    while marker.exists() {
        if started.elapsed() > TAKE_WAIT {
            // Removed here, it was never taken; gone already, Rotom took it just now.
            if fs::remove_file(&marker).is_ok() {
                let mut request = request;
                let why = format!(
                    "Rotom (process {pid}) didn't take the request within {} s",
                    TAKE_WAIT.as_secs()
                );
                let _ = set_state(
                    &state,
                    &mut request,
                    RequestState::Failed,
                    Some(why.clone()),
                );
                return Err(why);
            }
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    println!(
        "Rotom started your request with {}; follow it on Rotom's page.",
        settings.ai.name()
    );
    Ok(())
}

/// `request-stop [--item <id>]`: asks the running request (or request `id`) to stop, and waits until
/// it has, its agent and its Cua daemon stopped.
pub fn stop(id: Option<&str>) -> Result<()> {
    let state = state::dir()?;
    let request = match id {
        Some(id) => read(&state, id)?,
        None => match current(&state) {
            Some(request) => request,
            None => {
                println!("No request is running.");
                return Ok(());
            }
        },
    };
    if request.state.ended() {
        println!("The request already ended.");
        return Ok(());
    }
    let _ = progress::report("Stopping your request");
    let marker = folder(&state, &request.id).join(STOP);
    state::write_atomic(&marker, &format!("{}\n", now()))
        .map_err(|error| format!("can't write {}: {error}", marker.display()))?;
    let started = Instant::now();
    loop {
        let now = read(&state, &request.id)?;
        if now.state.ended() {
            println!("Stopped your request.");
            return Ok(());
        }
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
}

/// `request-view [--id <id>]`: prints request `id`, or the newest, with its events, the approvals
/// it waits on, and the requests before it.
pub fn view(id: Option<&str>) -> Result<()> {
    let state = state::dir()?;
    let all = all(&state);
    let request = match id {
        Some(id) => Some(read(&state, id)?),
        None => all.first().cloned(),
    };
    let (events, approvals) = match &request {
        Some(request) => (
            events(&state, &request.id),
            if request.state.ended() {
                Vec::new()
            } else {
                approvals::waiting(&state, &request.id)
            },
        ),
        None => (Vec::new(), Vec::new()),
    };
    let response = RequestResponse {
        format: 1,
        running: current(&state).map(|running| running.id),
        request,
        events,
        approvals,
        requests: all.into_iter().take(EARLIER).collect(),
    };
    println!(
        "{}",
        serde_json::to_string(&response).expect("a page response is JSON")
    );
    Ok(())
}

/// The first 60 characters of `text`, on one line.
pub fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(60) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// Logs how request `id` ended in the action log.
pub fn log_end(state: &Path, request: &AgentRequest) {
    let mut entry = json!({"action": "request", "request": request.id, "ok": request.state == RequestState::Done});
    if let Some(error) = &request.error {
        entry["error"] = error.as_str().into();
    }
    log::append(state, entry);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ids_new_id_makes_are_ids() {
        assert!(is_id(&new_id().unwrap()));
        assert!(!is_id("request-../x"));
        assert!(!is_id("send-abc.json"));
        assert!(!is_id("request-"));
    }

    #[test]
    fn ids_made_in_the_same_second_sort_in_the_order_they_were_made() {
        for _ in 0..20 {
            let first = new_id().unwrap();
            std::thread::sleep(std::time::Duration::from_micros(10));
            let second = new_id().unwrap();
            assert!(first < second, "{first} then {second}");
        }
    }
}
