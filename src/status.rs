//! `status`: Prompting Time's status format 2. Rotom's row says whether it runs, whether it is
//! paused, how often it polls, and when it polls next, such as `Polling every 10 min · next
//! 1:40 PM`. Each task is an item: ready and failed ones first, newest first, then done ones. It
//! reads files only, never Slack or the Keychain, since Prompting Time runs it often.

use std::fs;
use std::path::Path;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use prompting_time_plugin::run_lock;
use prompting_time_plugin::status::{Agent, Blocker, Dot, Item, Status};

use crate::tasks::{self, State, Task};
use crate::{Result, settings, signin, state};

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
            settings::Settings::default().poll_minutes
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
    blockers.extend(signin::blocker(state));
    let mut status = Status::new(Some(agent), blockers, items(state));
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

/// The tasks as rows: those that need Matt first, then the rest, each newest first. It reads every
/// task file on each status, which is fine for hundreds; prune old done tasks once there are
/// thousands.
fn items(state: &Path) -> Vec<Item> {
    let mut tasks = tasks::all(state);
    tasks.sort_by(|a, b| {
        let waiting = |task: &Task| matches!(task.state, State::Ready | State::Failed);
        waiting(b)
            .cmp(&waiting(a))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| b.ts.cmp(&a.ts))
    });
    tasks.iter().map(item).collect()
}

fn item(task: &Task) -> Item {
    let links = match task.links.len() {
        1 => "1 Devin link".to_string(),
        count => format!("{count} Devin links"),
    };
    let when = local_time(&task.ts);
    let place = &task.channel_label;
    let (group, dot, title, actions) = match task.state {
        State::Ready => (
            "ready",
            Dot::Attention,
            format!("Swap {links} in your message in {place} ({when})"),
            vec!["send", "skip"],
        ),
        State::Failed => (
            "failed",
            Dot::Error,
            format!("Can't swap {links} in your message in {place} ({when})"),
            vec!["skip"],
        ),
        State::Done => (
            "done",
            Dot::Success,
            format!("Swapped {links} in {place} ({when})"),
            vec![],
        ),
        State::Skipped => (
            "done",
            Dot::Idle,
            format!("Skipped swapping {links} in {place} ({when})"),
            vec![],
        ),
    };
    let detail = match &task.problem {
        Some(problem) if task.state == State::Failed => problem.clone(),
        _ => task
            .links
            .iter()
            .map(|link| match &link.pr {
                Some(pr) => format!("{} → {pr}", link.url),
                None => link.url.clone(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
    };
    Item {
        id: task.id.clone(),
        group: group.into(),
        title,
        detail: Some(detail),
        dot,
        project: None,
        updated_at: task.updated_at.clone(),
        route: format!("/tasks/{}", task.id),
        actions: actions.into_iter().map(String::from).collect(),
    }
}

/// A Slack `ts` in local time, such as `1:40 PM`, or `Dec 17, 1:40 PM` when it isn't today.
fn local_time(ts: &str) -> String {
    let Some(at) =
        crate::slack::search::ts_seconds(ts).and_then(|s| Timestamp::from_second(s).ok())
    else {
        return ts.to_owned();
    };
    let zone = TimeZone::system();
    let local = at.to_zoned_datetime(zone.clone());
    let today = Timestamp::now().to_zoned_datetime(zone).date();
    if local.date() == today {
        local.strftime("%-I:%M %p").to_string()
    } else {
        local.strftime("%b %-d, %-I:%M %p").to_string()
    }
}
