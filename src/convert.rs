//! Converts the requests Rotom kept before it ran them on eevee-chat, once, when `rotom run`
//! starts (`chat.rs`): each `requests/request-<…>/` folder becomes a chat in eevee-chat's store,
//! listed in `request-chats`, after every such folder is copied whole to
//! `requests.bak-<date>-<time>/`. The folder is then removed, so the next start finds nothing to
//! convert, as are what the old format left beside it: `approvals/`, `request-current`, and
//! `request-start`.
//!
//! A converted chat holds Matt's words, the agent's messages, its tool steps, notes, the approvals
//! with how he answered them (their options weren't kept), and how the request ended, then a note
//! saying it was converted. A step whose status changed was written again under its id; it becomes
//! one step item, at its first place, as last written, its status included, as eevee-chat keeps a
//! step its turn ended before as its CLI last reported it. The agent's session isn't kept: a request was one
//! session, and a follow-up is a new request.

use std::fs;
use std::path::Path;

use std::collections::HashMap;

use eevee::events::{EndReason, StepStatus, ToolKind};
use eevee_chat::HostId;
use eevee_chat::format::{Asked, Item};
use eevee_chat::store::{Change, FileStore, Step, Store};
use jiff::Timestamp;
use serde::Deserialize;

use crate::{Result, request, state};

/// The old format's leftovers beside the request folders: the approvals that waited, and the
/// files that named the running and the starting request.
const LEFTOVERS: [&str; 3] = ["approvals", "request-current", "request-start"];

/// `requests/<id>/request.json`, as far as the conversion reads it.
#[derive(Deserialize)]
struct OldRequest {
    text: String,
    ai: String,
    created_at: String,
}

/// One line of `requests/<id>/events.jsonl`.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OldEvent {
    Asked {
        at: String,
        text: String,
    },
    Message {
        text: String,
    },
    /// A tool call; its `id` repeats as its status changes.
    Step {
        at: String,
        id: String,
        title: String,
        status: String,
        detail: Option<String>,
    },
    Approval {
        id: String,
        title: String,
        detail: Option<String>,
    },
    Answered {
        id: String,
        answer: String,
    },
    Note {
        text: String,
    },
    Ended {
        state: String,
        error: Option<String>,
    },
}

/// Converts every old request folder, oldest first; nothing when there is none.
pub fn convert(state: &Path) -> Result<()> {
    let folder = state.join(state::REQUESTS);
    let mut old: Vec<String> = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("request-"))
        .collect();
    old.sort_unstable();
    if !old.is_empty() {
        let name = format!(
            "{}.bak-{}",
            state::REQUESTS,
            Timestamp::now().strftime("%Y%m%d-%H%M%S")
        );
        let backup = state.join(&name);
        for id in &old {
            copy(&folder.join(id), &backup.join(id))?;
        }
        let store = request::store(state)?;
        let host = HostId::new().map_err(|error| error.to_string())?;
        for id in &old {
            let from = folder.join(id);
            match read(&from) {
                Ok((request, events)) => {
                    let note = format!(
                        "Converted from Rotom's earlier format for requests; the original is in \
                         {name}/{id}/."
                    );
                    write(
                        state,
                        &store,
                        &host,
                        &request,
                        items(&request, events, note),
                    )?;
                }
                Err(error) => eprintln!("{} skipped request {id}: {error}", Timestamp::now()),
            }
            // A start that stops between the list and this converts the request again.
            fs::remove_dir_all(&from)
                .map_err(|error| format!("can't remove {}: {error}", from.display()))?;
        }
        println!(
            "{} converted {} requests; the old ones are in {}",
            Timestamp::now(),
            old.len(),
            backup.display()
        );
    }
    for leftover in LEFTOVERS {
        let path = state.join(leftover);
        let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
    }
    Ok(())
}

/// Copies folder `from` to `to`, with everything in it.
fn copy(from: &Path, to: &Path) -> Result<()> {
    let failed = |what: &str, path: &Path, error: std::io::Error| {
        format!("can't {what} {}: {error}", path.display())
    };
    fs::create_dir_all(to).map_err(|error| failed("make", to, error))?;
    for entry in fs::read_dir(from).map_err(|error| failed("read", from, error))? {
        let entry = entry.map_err(|error| failed("read", from, error))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            copy(&source, &target)?;
        } else {
            fs::copy(&source, &target).map_err(|error| failed("copy", &source, error))?;
        }
    }
    Ok(())
}

/// The request and its events, those this format knows.
fn read(folder: &Path) -> Result<(OldRequest, Vec<OldEvent>)> {
    let path = folder.join("request.json");
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("can't read {}: {error}", path.display()))?;
    let request = serde_json::from_str(&text)
        .map_err(|error| format!("{} is unreadable: {error}", path.display()))?;
    let events = fs::read_to_string(folder.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    Ok((request, events))
}

fn millis(at: &str) -> u64 {
    at.parse::<Timestamp>()
        .map_or(0, |at| at.as_millisecond().max(0) as u64)
}

/// The chat's items for `request` and its `events`, ending with `note`.
fn items(request: &OldRequest, events: Vec<OldEvent>, note: String) -> Vec<Item> {
    // Each step as last written.
    let last: HashMap<String, (String, String, Option<String>)> = (events.iter())
        .filter_map(|event| match event {
            OldEvent::Step {
                id,
                title,
                status,
                detail,
                ..
            } => Some((id.clone(), (title.clone(), status.clone(), detail.clone()))),
            _ => None,
        })
        .collect();
    let mut items = Vec::new();
    let mut next = 0;
    let mut id = || {
        next += 1;
        format!("converted-{next}")
    };
    let mut ended = false;
    for event in events {
        match event {
            OldEvent::Asked { at, text } => items.push(Item::User {
                id: id(),
                text,
                at: millis(&at),
            }),
            OldEvent::Message { text } => items.push(Item::Assistant {
                id: id(),
                text,
                streaming: false,
            }),
            OldEvent::Step { at, id: step, .. } => {
                let id = format!("step-{step}");
                if items.iter().any(|item| item.id() == id) {
                    continue;
                }
                let (title, status, detail) = last[&step].clone();
                let status = match status.as_str() {
                    "completed" => StepStatus::Completed,
                    "failed" => StepStatus::Failed,
                    "running" => StepStatus::Running,
                    // "pending", the only other status Rotom wrote.
                    _ => StepStatus::Pending,
                };
                items.push(Item::Step {
                    id,
                    tool: ToolKind::Other,
                    title,
                    detail,
                    status,
                    started_at: millis(&at),
                });
            }
            OldEvent::Approval { id, title, detail } => items.push(Item::Approval {
                id,
                title,
                detail,
                options: Vec::new(),
                status: Asked::Cancelled,
                answer: None,
            }),
            OldEvent::Answered {
                id: answered,
                answer: label,
            } => {
                for item in &mut items {
                    if let Item::Approval {
                        id, status, answer, ..
                    } = item
                        && *id == answered
                    {
                        (*status, *answer) = (Asked::Answered, Some(label.clone()));
                    }
                }
            }
            OldEvent::Note { text } => items.push(Item::Note { id: id(), text }),
            OldEvent::Ended { state, error } => {
                ended = true;
                let reason = match state.as_str() {
                    "done" => EndReason::Completed,
                    "failed" => EndReason::Failed,
                    _ => EndReason::Interrupted,
                };
                if let (EndReason::Interrupted, Some(text)) = (reason, &error) {
                    items.push(Item::Note {
                        id: id(),
                        text: text.clone(),
                    });
                }
                items.push(Item::Ended {
                    id: id(),
                    reason,
                    error: error.filter(|_| reason == EndReason::Failed),
                });
            }
        }
    }
    if !items.iter().any(|item| matches!(item, Item::User { .. })) {
        items.insert(
            0,
            Item::User {
                id: id(),
                text: request.text.clone(),
                at: millis(&request.created_at),
            },
        );
    }
    // As Rotom's start marked a request a killed Rotom left running.
    if !ended {
        items.push(Item::Note {
            id: id(),
            text: "Rotom stopped before the request ended".into(),
        });
        items.push(Item::Ended {
            id: id(),
            reason: EndReason::Interrupted,
            error: None,
        });
    }
    items.push(Item::Note {
        id: id(),
        text: note,
    });
    items
}

/// Makes the request's chat, idle, holding `items`, and lists it.
fn write(
    state: &Path,
    store: &FileStore,
    host: &HostId,
    request: &OldRequest,
    items: Vec<Item>,
) -> Result<()> {
    let settings = serde_json::json!({"ai": request.ai});
    let context = request::context(&request.text);
    let chat = store
        .create(settings, Some(context))
        .map_err(|error| error.to_string())?;
    // Written as a host writes a turn's items, under a claim it gives up after.
    store
        .claim(&chat, host)
        .map_err(|error| error.to_string())?;
    for step in items.into_iter().map(Step::Item).chain([Step::Release]) {
        let host = host.clone();
        store
            .update(&chat, Change::Host { host, step })
            .map_err(|error| error.to_string())?;
    }
    request::list(state, &chat)
}
