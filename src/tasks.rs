//! Rotom's tasks, one JSON file each in `<state>/tasks/<id>.json`, which `status` reads into rows.
//! A task's ID names its message, such as `swap-C0123-1700000000-000100`, so a poll that finds the
//! same message again sees its task and skips it.
//!
//! `rotom run` and the actions each rewrite a task file whole, without a lock; the poll only
//! changes `failed` tasks and the actions only `ready` and `failed` ones, so the one overlap is a
//! Skip on a failed task while a poll retries it, where the poll's write can win. Add a lock if
//! that shows up.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::{Result, state};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Swap the Devin session links in Matt's message for their pull requests.
    LinkSwap,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Waits for Matt to Send.
    Ready,
    /// Rotom couldn't prepare it; `problem` says why. Each poll tries again.
    Failed,
    /// Sent.
    Done,
    /// Matt chose Skip; Rotom leaves it alone.
    Skipped,
}

impl State {
    /// The state as the task file spells it, such as `failed`.
    pub fn name(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Failed => "failed",
            State::Done => "done",
            State::Skipped => "skipped",
        }
    }
}

/// A Devin session link and the pull request its session opened.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub url: String,
    pub session: String,
    pub pr: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub kind: Kind,
    pub state: State,
    pub channel: String,
    /// `#name`, `a DM`, or `a group DM`.
    pub channel_label: String,
    pub ts: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
    pub permalink: String,
    pub links: Vec<Link>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// RFC 3339.
    pub created_at: String,
    pub updated_at: String,
}

/// The ID of the link swap for the message `ts` in `channel`.
pub fn link_swap_id(channel: &str, ts: &str) -> String {
    format!("swap-{channel}-{}", ts.replace('.', "-"))
}

/// The file of task `id`; refuses an ID that could name a file outside `tasks/`, since IDs arrive
/// as `--item` arguments.
fn path(state: &Path, id: &str) -> Result<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("Rotom has no task {id:?}"));
    }
    Ok(state.join(state::TASKS).join(format!("{id}.json")))
}

pub fn exists(state: &Path, id: &str) -> bool {
    path(state, id).is_ok_and(|path| path.exists())
}

pub fn read(state: &Path, id: &str) -> Result<Task> {
    let path = path(state, id)?;
    let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("Rotom has no task {id}"),
        _ => format!("can't read {}: {error}", path.display()),
    })?;
    serde_json::from_str(&text)
        .map_err(|error| format!("{} is not a task: {error}", path.display()))
}

pub fn write(state: &Path, task: &Task) -> Result<()> {
    let path = path(state, &task.id)?;
    let text = serde_json::to_string_pretty(task).expect("a task is JSON") + "\n";
    state::write_atomic(&path, &text)
        .map_err(|error| format!("can't write {}: {error}", path.display()))
}

/// Every task Rotom can read, in no order; a file it can't read is left out.
pub fn all(state: &Path) -> Vec<Task> {
    let Ok(entries) = fs::read_dir(state.join(state::TASKS)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .filter_map(|path| serde_json::from_str(&fs::read_to_string(path).ok()?).ok())
        .collect()
}
