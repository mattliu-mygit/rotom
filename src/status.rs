//! `status`: Prompting Time's status format 2. Rotom's row says whether it runs, whether it is
//! paused, how often it polls, and when it polls next, such as `Polling every 10 min · next
//! 1:40 PM`. Each task is an item: ready, failed, and drafting ones, and pings the judge suggests
//! replying to, first; then the other open pings, then done ones, each newest first; past the first 50, Prompting Time's limit, the oldest done ones are left out
//! and `truncated` says so (the page lists them all). It reads files only, never Slack or the
//! Keychain, since Prompting Time runs it often.

use std::fs;
use std::path::Path;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use prompting_time_plugin::status::{Agent, Blocker, Dot, Item, Status};
use prompting_time_plugin::{RUN_LOCK, run_lock};

use eevee_chat::format::Item as ChatItem;

use crate::tasks::{self, Kind, Reason, State, Suggested, Task};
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
    } else if run_lock::holder(state, RUN_LOCK, state::NAME).is_none() {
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
    blockers.extend(pings_blocker(state));
    let mut items = items(state).unwrap_or_else(|error| {
        blockers.push(Blocker {
            id: "tasks".into(),
            title: format!("Rotom can't read its tasks: {error}"),
            dot: Dot::Error,
            route: "/".into(),
            action: None,
        });
        Vec::new()
    });
    // The running request first, so the 50-item limit never leaves it out.
    if let Some(item) = request_item(state) {
        items.insert(0, item);
    }
    Status::new(Some(agent), blockers, items, paused)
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

/// The "Rotom can't read your Slack pings" blocker, while the last poll couldn't read Slack's
/// Activity or Threads view.
fn pings_blocker(state: &Path) -> Option<Blocker> {
    let problem = fs::read_to_string(state.join(state::SLACK_PINGS_PROBLEM)).ok()?;
    Some(Blocker {
        id: "slack-pings".into(),
        title: format!("Rotom can't read your Slack pings: {}", problem.trim()),
        dot: Dot::Error,
        route: "/".into(),
        action: None,
    })
}

/// The row of the request that runs now (`request.rs`): in Waiting on your answer while its agent
/// waits on an approval or a question, else in Working, with Stop.
fn request_item(state: &Path) -> Option<Item> {
    let store = crate::request::store(state).ok()?;
    let (chat, stored) = crate::request::running(state, &store)?;
    let request = crate::request::summary(&chat, &stored);
    let asked = crate::request::short(&request.text);
    let waiting = stored.head.waiting.first().and_then(|waiting| {
        stored.items.iter().find_map(|item| match item {
            ChatItem::Approval { id, title, .. } if *id == waiting.id => Some(title.clone()),
            ChatItem::Question { id, .. } if *id == waiting.id => Some("a question".into()),
            _ => None,
        })
    });
    let (group, dot, title, detail) = match waiting {
        Some(asks) => (
            "approval",
            Dot::Attention,
            format!("Your request waits on your answer: \"{asked}\""),
            Some(format!("{} asks: {asks}", request.ai)),
        ),
        None => (
            "working",
            Dot::Running,
            format!("Working on your request: \"{asked}\""),
            Some(format!("{} with Cua in Chrome and Slack", request.ai)),
        ),
    };
    Some(Item {
        id: request.id.clone(),
        group: group.into(),
        title,
        detail,
        dot,
        project: None,
        // When the chat last got an item, such as the approval it waits on: Prompting Time
        // shows a row Matt hid again once this changes.
        updated_at: crate::request::rfc3339(Some(stored.head.summary.last_at)),
        route: format!("/request/{}", request.id),
        actions: vec!["request-stop".into()],
    })
}

/// The tasks as rows: those that need Matt first, then open pings, then done ones, each newest
/// first. It reads every task file on each status, which each poll's prune keeps to those still to
/// act on, the last week's done ones (`tasks::DONE_KEPT`), and the pings Matt dismissed that
/// Slack's unread lists showed within the week.
fn items(state: &Path) -> Result<Vec<Item>> {
    let mut tasks = tasks::all(state)?;
    tasks.sort_by(|a, b| {
        // As each row shows it: a stopped draft is ready or open again.
        let tier = |task: &Task| match crate::draft::acting_state(task) {
            State::Ready | State::Failed | State::Drafting => 0,
            State::Open if suggests_reply(task) => 0,
            State::Open => 1,
            State::Done | State::Skipped => 2,
        };
        tier(a)
            .cmp(&tier(b))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| b.ts.cmp(&a.ts))
    });
    Ok(tasks.iter().map(item).collect())
}

/// The row of `task`: its group, title, detail, dot, and actions, which the page's digest shows too
/// (`page.rs`).
pub fn item(task: &Task) -> Item {
    match task.kind {
        Kind::LinkSwap => link_swap_item(task),
        Kind::Ping => ping_item(task),
    }
}

fn link_swap_item(task: &Task) -> Item {
    let links = match task.links.len() {
        1 => "1 Devin link".to_string(),
        count => format!("{count} Devin links"),
    };
    let when = local_time(&task.ts);
    let place = &task.channel_label;
    let (group, dot, title, actions) = match task.state {
        // No link swap is open or drafting; only pings are.
        State::Ready | State::Open | State::Drafting => (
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
            .map(|link| match &link.prs[..] {
                [] => link.url.clone(),
                prs => format!("{} → {}", link.url, prs.join(", ")),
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

/// Whether the judge suggests Matt reply to `task`.
fn suggests_reply(task: &Task) -> bool {
    task.suggestion
        .as_ref()
        .is_some_and(|suggestion| suggestion.action == Suggested::Reply)
}

/// The most of a ping's text a row shows.
const DETAIL_CHARS: usize = 300;

fn ping_item(task: &Task) -> Item {
    let from = task.from.as_deref().unwrap_or("Someone");
    let place = &task.channel_label;
    let when = local_time(&task.ts);
    let title = match task.reason {
        Some(Reason::Mention) => format!("{from} mentioned you in {place} ({when})"),
        Some(Reason::GroupMention) => {
            format!("{from} mentioned a group you're in, in {place} ({when})")
        }
        Some(Reason::Keyword) => format!("{from} used one of your keywords in {place} ({when})"),
        Some(Reason::Thread) => {
            format!("{from} replied in a thread you follow in {place} ({when})")
        }
        Some(Reason::Dm) => format!("{from} messaged you in {place} ({when})"),
        Some(Reason::Reaction) => format!(
            "{from} reacted :{}: to your message in {place} ({when})",
            task.reaction.as_deref().unwrap_or("?")
        ),
        None => format!("{from} pinged you in {place} ({when})"),
    };
    let repliable = task.reason != Some(Reason::Reaction);
    // A draft whose process was killed shows as it was before, with Reply or Redraft again.
    let state = crate::draft::acting_state(task);
    let (group, dot, title, actions) = match state {
        State::Open | State::Failed if repliable && suggests_reply(task) => (
            "suggested",
            Dot::Attention,
            title,
            vec!["reply", "open", "done", "skip"],
        ),
        State::Open | State::Failed if repliable => (
            "pings",
            Dot::Idle,
            title,
            vec!["open", "reply", "done", "skip"],
        ),
        State::Open | State::Failed => ("pings", Dot::Idle, title, vec!["open", "done", "skip"]),
        State::Drafting => (
            "working",
            Dot::Running,
            format!("Drafting a reply to {from} in {place} ({when})"),
            vec!["open"],
        ),
        State::Ready => (
            "ready",
            Dot::Attention,
            format!("Reply to {from} in {place} ({when})"),
            vec!["send", "redraft", "open", "skip"],
        ),
        State::Done if task.reply_ts.is_some() => (
            "done",
            Dot::Success,
            format!("Replied to {from} in {place} ({when})"),
            vec!["open"],
        ),
        State::Done => ("done", Dot::Success, title, vec!["open"]),
        State::Skipped => ("done", Dot::Idle, title, vec!["open"]),
    };
    // A draft's row shows the draft; any other the message, after why the judge suggests a reply
    // and why the last draft failed.
    let mut lines = Vec::new();
    if matches!(state, State::Ready | State::Done) && task.draft.is_some() {
        lines.extend(task.draft.clone());
    } else {
        if task.state == State::Drafting && state == State::Open {
            lines.push("Rotom stopped drafting a reply before it finished.".to_owned());
        }
        if matches!(state, State::Open | State::Failed) {
            lines.extend(task.problem.clone());
            if group == "suggested"
                && let Some(suggestion) = &task.suggestion
            {
                lines.push(format!("Suggested: {}", suggestion.why));
            }
        }
        lines.extend(task.text.as_ref().map(|text| text.trim().to_owned()));
    }
    let detail = (!lines.is_empty()).then(|| {
        let text = lines.join("\n");
        match text.char_indices().nth(DETAIL_CHARS) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text,
        }
    });
    Item {
        id: task.id.clone(),
        group: group.into(),
        title,
        detail,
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
