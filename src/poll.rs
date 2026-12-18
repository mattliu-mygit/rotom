//! One poll of Slack for chores. Today's only chore is the link swap: Matt's messages with Devin
//! session links become tasks that wait in Ready to send with each link's pull request, or in
//! Failed with why Rotom couldn't find one.
//!
//! Search window: `slack-cursor` holds when the last successful poll began; a poll keeps the
//! messages sent from an hour before it (`LOOK_BACK`), since Slack may index a message a while
//! after it is sent, and skips each message that already has a task. The first poll, with no
//! cursor, looks back an hour from its own start, so Rotom never acts on older messages.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::{SignedDuration, Timestamp};

use crate::devin::Devin;
use crate::settings::Settings;
use crate::signin::{self, Why};
use crate::slack::{self, Slack, search};
use crate::tasks::{self, Kind, Link, Task};
use crate::{Result, rules, state};

/// How far before the cursor a poll keeps messages, for Slack's indexing delay.
const LOOK_BACK: SignedDuration = SignedDuration::from_hours(1);
/// How long a failed task is retried at each poll, such as a session whose pull request isn't open
/// yet, before Rotom leaves it failed.
const RETRY_FOR: SignedDuration = SignedDuration::from_hours(7 * 24);

/// Polls Slack and returns how many tasks it added.
pub fn poll(state: &Path, settings: &Settings) -> Result<usize> {
    let started = Timestamp::now();
    let Some(slack) = Slack::from_keychain(settings)? else {
        signin::needed(state, &Why::Missing);
        return Err("Rotom finds no Slack session in the Keychain".into());
    };
    let since = cursor(state).unwrap_or(started) - LOOK_BACK;
    let messages = match search::devin_link_messages(&slack, since) {
        Ok(messages) => messages,
        Err(slack::Error::SignedOut(error)) => {
            let reason = format!("Slack refused the session in the Keychain ({error})");
            signin::needed(state, &Why::Refused(error));
            return Err(reason);
        }
        Err(error) => return Err(error.into()),
    };
    signin::clear(state);
    let devin = Devin::from_keychain(settings);
    // Before the new tasks, so a task this poll adds isn't looked up twice.
    retry_failed(state, &devin, started)?;
    let mut added = 0;
    for message in messages {
        let id = tasks::link_swap_id(&message.channel, &message.ts);
        if tasks::exists(state, &id) {
            continue;
        }
        let links = rules::links(&message.text);
        if links.is_empty() {
            continue;
        }
        let now = started.to_string();
        let mut task = Task {
            id,
            kind: Kind::LinkSwap,
            state: tasks::State::Failed,
            channel: message.channel,
            channel_label: message.channel_label,
            ts: message.ts,
            thread_ts: message.thread_ts,
            permalink: message.permalink,
            links: links
                .into_iter()
                .map(|link| Link {
                    url: link.url,
                    session: link.session,
                    pr: None,
                })
                .collect(),
            problem: None,
            created_at: now.clone(),
            updated_at: now,
        };
        look_up(&mut task, &devin);
        tasks::write(state, &task)?;
        added += 1;
    }
    let path = state.join(state::SLACK_CURSOR);
    state::write_atomic(&path, &format!("{started}\n"))
        .map_err(|error| format!("can't write {}: {error}", path.display()))?;
    Ok(added)
}

/// When the last successful poll began, or None before the first.
fn cursor(state: &Path) -> Option<Timestamp> {
    std::fs::read_to_string(state.join(state::SLACK_CURSOR))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Finds each link's pull request: the task is `ready` when every link has one, else `failed`
/// with why.
fn look_up(task: &mut Task, devin: &Result<Devin>) {
    let mut problems = Vec::new();
    match devin {
        Err(why) => problems.push(why.clone()),
        Ok(devin) => {
            let mut found: BTreeMap<String, Result<Option<String>>> = BTreeMap::new();
            for link in &mut task.links {
                if link.pr.is_some() {
                    continue;
                }
                let answer = found
                    .entry(link.session.clone())
                    .or_insert_with(|| devin.pr_for(&link.session));
                match answer {
                    Ok(Some(pr)) => link.pr = Some(pr.clone()),
                    Ok(None) => {
                        problems.push(format!("session {} has no pull request yet", link.session))
                    }
                    Err(why) => problems.push(why.clone()),
                }
            }
        }
    }
    problems.dedup();
    task.state = if problems.is_empty() {
        tasks::State::Ready
    } else {
        tasks::State::Failed
    };
    task.problem = (!problems.is_empty()).then(|| problems.join("; "));
}

/// Looks the failed tasks of the last `RETRY_FOR` up again, so adding the Devin token, or a
/// session opening its pull request, fixes them at the next poll.
fn retry_failed(state: &Path, devin: &Result<Devin>, now: Timestamp) -> Result<()> {
    for mut task in tasks::all(state) {
        let recent = task
            .created_at
            .parse::<Timestamp>()
            .is_ok_and(|created| now.duration_since(created) < RETRY_FOR);
        if task.state != tasks::State::Failed || !recent {
            continue;
        }
        let before = (task.state, task.problem.clone());
        look_up(&mut task, devin);
        if (task.state, task.problem.clone()) != before {
            task.updated_at = now.to_string();
            tasks::write(state, &task)?;
        }
    }
    Ok(())
}
