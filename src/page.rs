//! The page's read actions, which print the JSON `page_types.rs` describes and read files only:
//! `tasks` (every task, newest first), `task --item <id>` (one task with its entries in the action
//! log), and `log` (the action log's newest `LOG_LIMIT` entries, newest first).

use std::path::Path;

use serde::Serialize;

use crate::page_types::{LogResponse, TaskResponse, TaskView, TasksResponse};
use crate::tasks::{self, Task};
use crate::{Result, log, state};

/// The most entries `log` prints, newest first; the page says when the log holds more.
pub const LOG_LIMIT: usize = 500;

pub fn tasks() -> Result<()> {
    let state = state::dir()?;
    print(&TasksResponse {
        format: 1,
        tasks: newest_first(tasks::all(&state)?)
            .iter()
            .map(TaskView::from)
            .collect(),
    })
}

pub fn task(id: &str) -> Result<()> {
    let state = state::dir()?;
    let task = tasks::read(&state, id)?;
    let history = log::entries(&state)
        .into_iter()
        .filter(|entry| entry.task.as_deref() == Some(id))
        .collect();
    print(&TaskResponse {
        format: 1,
        task: TaskView::from(&task),
        history,
    })
}

pub fn log() -> Result<()> {
    let state = state::dir()?;
    print(&log_response(&state))
}

fn log_response(state: &Path) -> LogResponse {
    let entries = log::entries(state);
    let total = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    LogResponse {
        format: 1,
        entries: entries.into_iter().rev().take(LOG_LIMIT).collect(),
        total,
    }
}

/// The tasks, the one updated last first, then by the message's time, then by ID, so the order
/// doesn't change between reads.
fn newest_first(mut tasks: Vec<Task>) -> Vec<Task> {
    tasks.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| b.ts.cmp(&a.ts))
            .then_with(|| a.id.cmp(&b.id))
    });
    tasks
}

fn print(value: &impl Serialize) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string(value).expect("a page response is JSON")
    );
    Ok(())
}
