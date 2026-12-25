//! The page's read actions, which print the JSON `page_types.rs` describes and read files only:
//! `tasks` (every task, newest first, and how Rotom polls), `task --item <id>` (one task with its
//! entries in the action log), and `log` (the action log's newest `LOG_LIMIT` entries, newest first).

use std::fs;
use std::path::Path;

use jiff::Timestamp;
use prompting_time_plugin::{RUN_LOCK, run_lock};
use serde::Serialize;

use crate::page_types::{LogResponse, PollView, TaskResponse, TaskView, TasksResponse};
use crate::tasks::{self, Task};
use crate::{Result, log, settings, state};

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
        poll: poll_view(&state),
    })
}

/// How Rotom polls, from the files `rotom run`, `pause`, and the settings keep, as `status` reads
/// them; an unreadable `next-poll` or `last-poll` is None, as before the first poll.
fn poll_view(state: &Path) -> PollView {
    let every_minutes = settings::load(state)
        .map(|settings| settings.poll_minutes)
        .unwrap_or_else(|_| settings::Settings::default().poll_minutes);
    let read = |name: &str| fs::read_to_string(state.join(name)).ok();
    PollView {
        running: run_lock::holder(state, RUN_LOCK, state::NAME).is_some(),
        paused: state.join(state::PAUSED).exists(),
        every_minutes,
        next_at: read(state::NEXT_POLL)
            .and_then(|text| text.trim().parse::<Timestamp>().ok())
            .map(|at| at.to_string()),
        last: read(state::LAST_POLL).and_then(|text| serde_json::from_str(text.trim()).ok()),
    }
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
