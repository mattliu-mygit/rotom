//! Row actions that never change Slack: Skip and Done change only Rotom's task file, so nothing is
//! marked read in Slack, and Open shows the message in Slack.

use std::process::{Command, Stdio};

use eevee_os::spawn::Spawn;
use jiff::Timestamp;
use serde_json::json;

use crate::tasks::{self, Kind, State};
use crate::{Result, log, platform, settings, state};

/// `skip --item <id>`: moves a ready or failed task, or an open ping, to Done as skipped, so its
/// row leaves Needs you or Pings, also when a newer message arrives in a skipped thread or DM.
/// Slack is left as it is.
pub fn skip(id: &str) -> Result<()> {
    let state = state::dir()?;
    let mut task = tasks::read(&state, id)?;
    if task.state == State::Drafting && !crate::draft::stale(&task) {
        return Err(format!(
            "Rotom is drafting a reply to task {id}; skip it once the draft is ready"
        ));
    }
    if !matches!(
        task.state,
        State::Ready | State::Failed | State::Open | State::Drafting
    ) {
        return Err(format!("task {id} is already done"));
    }
    task.state = State::Skipped;
    task.updated_at = Timestamp::now().to_string();
    tasks::write(&state, &task)?;
    log::append(&state, json!({"action": "skip", "task": id, "ok": true}));
    println!("Skipped; Slack is unchanged.");
    Ok(())
}

/// `done --item <id>`: moves an open ping, or one whose draft stopped, to Done, as handled, as its
/// row offers. Slack is left as it is, so the
/// message may still show as unread there; the ping's file keeps it done at the next poll, until a
/// newer message in its thread or DM moves it back to Pings.
pub fn done(id: &str) -> Result<()> {
    let state = state::dir()?;
    let mut task = tasks::read(&state, id)?;
    if task.kind != Kind::Ping {
        return Err(format!("task {id} is a link swap; Send or Skip it instead"));
    }
    if crate::draft::acting_state(&task) != State::Open {
        return Err(format!("task {id} is already {}", task.state.name()));
    }
    task.state = State::Done;
    task.updated_at = Timestamp::now().to_string();
    tasks::write(&state, &task)?;
    log::append(&state, json!({"action": "done", "task": id, "ok": true}));
    println!("Done; Slack is unchanged.");
    Ok(())
}

/// `open --item <id>`: opens the task's message with macOS's `open`, which hands a Slack link to
/// the Slack app or the browser. It opens only a link on the workspace's own address,
/// `<workspace_url>/archives/…`, since a task's link comes from Slack's answers. Off macOS, as on
/// Prompting Time's cloud instance, there is no app to hand it to, so it refuses, naming the link.
pub fn open(id: &str) -> Result<()> {
    let state = state::dir()?;
    let task = tasks::read(&state, id)?;
    let settings = settings::load(&state)?;
    if !is_slack_link(&task.permalink, &settings.workspace_url) {
        return Err(format!(
            "Rotom opens only links to messages on {}, and task {id}'s link is {:?}",
            settings.workspace_url, task.permalink
        ));
    }
    if !platform::mac() {
        return Err(format!(
            "Open hands the message to macOS's open command, and Rotom runs on Linux here; the \
             message is at {}",
            task.permalink
        ));
    }
    let status = Command::new("open")
        .arg(&task.permalink)
        .stdin(Stdio::null())
        .status_locked()
        .map_err(|error| format!("can't run open: {error}"))?;
    if !status.success() {
        return Err(format!("open {} failed ({status})", task.permalink));
    }
    println!("Opened {}", task.permalink);
    Ok(())
}

/// Whether `link` is a message's address on the workspace `workspace_url`, such as
/// `https://example.slack.com/archives/C1/p1700000000000100?thread_ts=1700000000.000050&cid=C1`.
fn is_slack_link(link: &str, workspace_url: &str) -> bool {
    let prefix = format!("{}/archives/", workspace_url.trim_end_matches('/'));
    link.strip_prefix(&prefix).is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/?=&._-".contains(c))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKSPACE: &str = "https://example.slack.com";

    #[test]
    fn only_message_links_on_the_workspace_open() {
        for link in [
            "https://example.slack.com/archives/C1/p1700000000000100",
            "https://example.slack.com/archives/C1/p1700000000000200?thread_ts=1700000000.000100&cid=C1",
        ] {
            assert!(is_slack_link(link, WORKSPACE), "{link}");
            assert!(is_slack_link(link, "https://example.slack.com/"), "{link}");
        }
        for link in [
            "https://example.slack.com.evil.example/archives/C1/p1",
            "https://evil.example/archives/C1/p1",
            "http://example.slack.com/archives/C1/p1",
            "https://example.slack.com/archives/",
            "https://example.slack.com/messages/C1",
            "https://example.slack.com/archives/C1/p1 --args",
            "https://example.slack.com@evil.example/archives/C1/p1",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!is_slack_link(link, WORKSPACE), "{link}");
        }
    }
}
