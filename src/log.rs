//! The action log, `<state>/log.jsonl`: one JSON line per action Rotom took, such as
//! `{"at": "2026-12-18T21:40:00Z", "action": "send", "task": "swap-…", "ok": true}`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::page_types::LogEntry;
use crate::state;

/// Appends `entry` with the time as `at`. A line this short goes out in one write, so lines from
/// two processes don't interleave. A failure to log is printed and doesn't fail the action, which
/// already happened.
pub fn append(state: &Path, mut entry: Value) {
    entry["at"] = Value::from(jiff::Timestamp::now().to_string());
    let path = state.join(state::LOG);
    let written = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(format!("{entry}\n").as_bytes()));
    if let Err(error) = written {
        eprintln!("can't append to {}: {error}", path.display());
    }
}

/// Every entry in the log, oldest first; a line that isn't an entry, such as one cut short, is left
/// out. It reads the whole file, which is fine for tens of thousands of lines.
pub fn entries(state: &Path) -> Vec<LogEntry> {
    let Ok(text) = fs::read_to_string(state.join(state::LOG)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}
