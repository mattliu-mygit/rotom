//! The action log, `<state>/log.jsonl`: one JSON line per action Rotom took, such as
//! `{"at": "2026-12-18T21:40:00Z", "action": "send", "task": "swap-…", "ok": true}`.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use serde_json::Value;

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
