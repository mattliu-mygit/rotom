//! Rotom's state folder, `$XDG_STATE_HOME/rotom` (default `~/.local/state/rotom`), and the files
//! in it that `rotom run` and the actions share. Prompting Time watches the folder and runs
//! `status` when a file changes.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// The plugin's name, which names its state folder, and the file name of its start program
/// (`bin/rotom`), which the command line of a running `rotom run` holds.
pub const NAME: &str = "rotom";
/// Present while Rotom is paused: `pause` writes it, `resume` removes it.
pub const PAUSED: &str = "paused";
/// Written by `round`; `rotom run` removes it and polls.
pub const POLL_NOW: &str = "poll-now";
/// When the next scheduled poll is due, RFC 3339 in UTC.
pub const NEXT_POLL: &str = "next-poll";
/// The last poll as JSON: `{"at": <RFC 3339>, "trigger": "schedule" | "round"}`.
pub const LAST_POLL: &str = "last-poll";
pub const SETTINGS: &str = "settings.toml";
/// One JSON file per task, `tasks/<id>.json` (`tasks.rs`).
pub const TASKS: &str = "tasks";
/// The action log, one JSON line per action Rotom took (`log.rs`).
pub const LOG: &str = "log.jsonl";
/// Where the last successful Slack search began, RFC 3339 in UTC (`poll.rs`).
pub const SLACK_CURSOR: &str = "slack-cursor";
/// Present while Slack needs Matt to sign in again: JSON naming why (`signin.rs`).
pub const SLACK_SIGN_IN: &str = "slack-sign-in";
/// Present while the last poll couldn't read Slack's Activity or Threads view: why, as text
/// (`poll.rs`).
pub const SLACK_PINGS_PROBLEM: &str = "slack-pings-problem";
/// Rotom's Cua Driver daemon (`cua.rs`): its socket, the pid file it writes, the capability
/// manifest Rotom writes at each start, and the lock its user holds.
pub const CUA_SOCKET: &str = "cua.sock";
pub const CUA_PID: &str = "cua.pid";
pub const CUA_MANIFEST: &str = "cua-manifest.yaml";
pub const CUA_LOCK: &str = "cua.lock";
/// The same four for the daemon a request's agent uses (`cua::REQUEST`).
pub const CUA_REQUEST_SOCKET: &str = "cua-request.sock";
pub const CUA_REQUEST_PID: &str = "cua-request.pid";
pub const CUA_REQUEST_MANIFEST: &str = "cua-request-manifest.yaml";
pub const CUA_REQUEST_LOCK: &str = "cua-request.lock";
/// Each Devin session's last read of its page in Chrome, as JSON (`devin.rs`).
pub const DEVIN_PAGES: &str = "devin-pages.json";
/// The requests confirm actions saved for Prompting Time to show, `requests/<action>-<id>.json`,
/// and the folder of each request Matt gave an agent, `requests/request-<…>/` (`request.rs`).
pub const REQUESTS: &str = "requests";
/// Written by `request` with the new request's ID; `rotom run` removes it and starts the request.
pub const REQUEST_START: &str = "request-start";
/// The ID of the request `rotom run` hosts now, present while one runs.
pub const REQUEST_CURRENT: &str = "request-current";
/// The approvals a request's agent waits on, `approvals/<request id>/` (`approvals.rs`).
pub const APPROVALS: &str = "approvals";

pub fn dir() -> crate::Result<PathBuf> {
    prompting_time_plugin::state_dir(NAME)
        .ok_or_else(|| "can't find the state folder: set an absolute XDG_STATE_HOME or HOME".into())
}

/// Writes `text` to a temporary file beside `path`, then renames it over `path`, so a reader such
/// as Prompting Time never sees half of it.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let written = fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}
