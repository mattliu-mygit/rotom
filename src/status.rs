//! `status`: Prompting Time's status format 2. Rotom's row says whether it runs, whether it is
//! paused, how often it polls, and when it polls next, such as `Polling every 10 min · next
//! 1:40 PM`. Rotom has no items yet.

use std::fs;
use std::path::Path;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use prompting_time_plugin::run_lock;
use prompting_time_plugin::status::{Agent, Blocker, Dot, Status};

use crate::{Result, settings, state};

pub fn print() -> Result<()> {
    let state = state::dir()?;
    let status = status(&state);
    println!(
        "{}",
        serde_json::to_string(&status).expect("a status is JSON")
    );
    Ok(())
}

fn status(state: &Path) -> Status {
    let paused = state.join(state::PAUSED).exists();
    let mut blockers = Vec::new();
    let minutes = match settings::load(state) {
        Ok(settings) => settings.poll_minutes,
        Err(error) => {
            blockers.push(Blocker {
                id: "settings".into(),
                title: format!("Rotom can't read its settings: {error}"),
                dot: Dot::Error,
                route: "/settings".into(),
                action: None,
            });
            settings::DEFAULT_POLL_MINUTES
        }
    };
    let words = if paused {
        "Paused".to_string()
    } else if run_lock::holder(state, state::NAME).is_none() {
        "Not running".to_string()
    } else {
        match next_poll(state) {
            Some(next) => format!("Polling every {minutes} min · next {next}"),
            None => format!("Polling every {minutes} min"),
        }
    };
    let agent = Agent {
        words,
        dot: Dot::Idle,
    };
    let mut status = Status::new(Some(agent), blockers, Vec::new());
    status.paused = Some(paused);
    status
}

/// When the next poll is due, in local time, such as `1:40 PM`; None when `next-poll` is missing
/// or unreadable.
fn next_poll(state: &Path) -> Option<String> {
    let text = fs::read_to_string(state.join(state::NEXT_POLL)).ok()?;
    let at: Timestamp = text.trim().parse().ok()?;
    Some(
        at.to_zoned_datetime(TimeZone::system())
            .strftime("%-I:%M %p")
            .to_string(),
    )
}
