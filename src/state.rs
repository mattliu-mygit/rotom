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
