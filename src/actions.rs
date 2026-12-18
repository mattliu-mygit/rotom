//! Row actions that change only Rotom's own files, never Slack.

use jiff::Timestamp;
use serde_json::json;

use crate::tasks::{self, State};
use crate::{Result, log, state};

/// `skip --item <id>`: moves a ready or failed task to Done as skipped, so its row leaves Needs
/// you. Slack is left as it is.
pub fn skip(id: &str) -> Result<()> {
    let state = state::dir()?;
    let mut task = tasks::read(&state, id)?;
    if !matches!(task.state, State::Ready | State::Failed) {
        return Err(format!("task {id} is already done"));
    }
    task.state = State::Skipped;
    task.updated_at = Timestamp::now().to_string();
    tasks::write(&state, &task)?;
    log::append(&state, json!({"action": "skip", "task": id, "ok": true}));
    println!("Skipped; Slack is unchanged.");
    Ok(())
}
