//! Rotom's state folder, `$XDG_STATE_HOME/rotom` (default `~/.local/state/rotom`), and the files
//! in it that `rotom run` and the actions share. Prompting Time watches the folder and runs
//! `status` when a file changes. What Rotom can make again lives in its cache folder instead,
//! `$XDG_CACHE_HOME/rotom` (default `~/.cache/rotom`): on Prompting Time's cloud instance the
//! state folder is under `/data`, which is snapshotted and kept when the instance is replaced, and
//! the cache folder isn't.

use std::path::PathBuf;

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
/// In the cache folder: each Devin session's last read of its page in Chrome, as JSON
/// (`devin.rs`), so a page is read at most hourly.
pub const DEVIN_PAGES: &str = "devin-pages.json";
/// Off macOS, the folder of secret files, one per Keychain account (`secrets.rs`).
pub const SECRETS: &str = "secrets";
/// The requests confirm actions saved for Prompting Time to show, `requests/<action>-<id>.json`.
pub const REQUESTS: &str = "requests";
/// The chats of Matt's requests to an agent, one eevee-chat chat ID per line, oldest first
/// (`request.rs`); the chats themselves live in eevee-chat's store, `chats/`.
pub const REQUEST_CHATS: &str = "request-chats";
/// The lock `request` holds while it checks that no request runs and starts one.
pub const REQUEST_LOCK: &str = "request.lock";
/// The AI, model, effort, and context size a new request starts with, as the page's picker last
/// chose them, and each AI's last model, effort, and size, as JSON (`request.rs`).
pub const REQUEST_CHOICE: &str = "request-choice.json";
/// In the cache folder: the AIs' model lists eevee-chat keeps for the page's picker
/// (`eevee_chat::choices`).
pub const CHOICES: &str = "choices";

/// The state folder, from eevee-os, as Prompting Time finds it.
pub fn dir() -> crate::Result<PathBuf> {
    eevee_os::dirs::state_dir(NAME, None).map_err(|error| error.to_string())
}

/// The cache folder: `$XDG_CACHE_HOME/rotom` when that is an absolute path, else
/// `~/.cache/rotom`, on macOS too, as the state folder is. Fails rather than guess when `HOME` is
/// unset.
pub fn cache() -> crate::Result<PathBuf> {
    let set = |var: &str| {
        std::env::var_os(var)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(cache) = set("XDG_CACHE_HOME").filter(|path| path.is_absolute()) {
        return Ok(cache.join(NAME));
    }
    let home = set("HOME").ok_or("HOME is not set, so Rotom's cache folder can't be found")?;
    Ok(home.join(".cache").join(NAME))
}

/// Removes what a Rotom from before the cache folder kept in the state folder and now keeps there.
pub fn forget_moved(state: &std::path::Path) {
    let _ = std::fs::remove_file(state.join(DEVIN_PAGES));
    let _ = std::fs::remove_dir_all(state.join(CHOICES));
}
