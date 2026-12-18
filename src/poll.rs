//! One poll of Slack for chores, in two parts.
//!
//! The link swap: Matt's messages with Devin session links become tasks that wait in Ready to send
//! with each link's pull request, or in Failed with why Rotom couldn't find one. Search window:
//! `slack-cursor` holds when the last successful search began; a poll keeps the messages sent from
//! an hour before it (`LOOK_BACK`), since Slack may index a message a while after it is sent, and
//! skips each message that already has a task. The first poll, with no cursor, looks back an hour
//! from its own start, so Rotom never acts on older messages.
//!
//! The pings, after the link swap: each unread item of Slack's Activity view and each followed
//! thread with unread replies becomes a ping task in Pings, keyed by its message (a thread by its
//! parent), so a ping Slack lists again is skipped, also after Matt marks it Done. Rotom marks
//! nothing read in Slack. A failure here is recorded in `slack-pings-problem`, which `status`
//! shows as a blocker, and never undoes the link swap's tasks or its cursor.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::{SignedDuration, Timestamp};

use crate::devin::Devin;
use crate::settings::Settings;
use crate::signin::{self, Why};
use crate::slack::read::{self, Names};
use crate::slack::{self, Slack, activity, search, threads};
use crate::tasks::{self, Kind, Link, Reason, Task};
use crate::{Result, rules, state};

/// How far before the cursor a poll keeps messages, for Slack's indexing delay.
const LOOK_BACK: SignedDuration = SignedDuration::from_hours(1);
/// How long a failed task is retried at each poll, such as a session whose pull request isn't open
/// yet, before Rotom leaves it failed.
const RETRY_FOR: SignedDuration = SignedDuration::from_hours(7 * 24);
/// At most this many new pings per poll, newest first. Each costs a `conversations.history` or
/// `conversations.replies` call, which Slack limits to about 50 a minute, plus a name lookup or
/// two; the rest wait for the next poll, since Slack lists them until Matt reads them. Raise it,
/// or read texts in batches, if a busy Slack day leaves pings waiting several polls.
const MAX_NEW_PINGS: usize = 50;

/// One of Slack's views that list pings: the unread pings in it, newest first.
type View = fn(&Slack) -> std::result::Result<Vec<slack::Ping>, slack::Error>;

/// What a poll did.
pub struct Report {
    /// How many tasks it added.
    pub added: usize,
    /// What failed without stopping the rest, such as one Slack view.
    pub problems: Vec<String>,
}

/// Polls Slack. It fails when Slack can't be read at all: no session, or Slack refused it.
pub fn poll(state: &Path, settings: &Settings) -> Result<Report> {
    let started = Timestamp::now();
    let Some(slack) = Slack::from_keychain(settings)? else {
        signin::needed(state, &Why::Missing);
        return Err("Rotom finds no Slack session in the Keychain".into());
    };
    let mut report = Report {
        added: 0,
        problems: Vec::new(),
    };
    match link_swap(state, settings, &slack, started) {
        Ok(added) => report.added += added,
        Err(slack::Error::SignedOut(error)) => {
            let reason = format!("Slack refused the session in the Keychain ({error})");
            signin::needed(state, &Why::Refused(error));
            return Err(reason);
        }
        Err(error) => report.problems.push(error.to_string()),
    }
    pings(state, settings, &slack, started, &mut report);
    Ok(report)
}

/// Adds a task for each new message with Devin session links, and retries failed ones.
fn link_swap(
    state: &Path,
    settings: &Settings,
    slack: &Slack,
    started: Timestamp,
) -> std::result::Result<usize, slack::Error> {
    let since = cursor(state).unwrap_or(started) - LOOK_BACK;
    let messages = search::devin_link_messages(slack, since)?;
    signin::clear(state);
    let devin = Devin::from_keychain(settings);
    // Before the new tasks, so a task this poll adds isn't looked up twice.
    retry_failed(state, &devin, started).map_err(slack::Error::Failed)?;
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
            reason: None,
            from: None,
            text: None,
            reaction: None,
            created_at: now.clone(),
            updated_at: now,
        };
        look_up(&mut task, &devin);
        tasks::write(state, &task).map_err(slack::Error::Failed)?;
        added += 1;
    }
    let path = state.join(state::SLACK_CURSOR);
    state::write_atomic(&path, &format!("{started}\n")).map_err(|error| {
        slack::Error::Failed(format!("can't write {}: {error}", path.display()))
    })?;
    Ok(added)
}

/// Adds a ping task for each new ping in the Activity view, then the Threads view, up to
/// `MAX_NEW_PINGS`. A view that fails is a problem in `report` and in `slack-pings-problem`; the
/// other view still runs.
fn pings(
    state: &Path,
    settings: &Settings,
    slack: &Slack,
    started: Timestamp,
    report: &mut Report,
) {
    let views: [(&str, View); 2] = [("Activity", activity::unread), ("Threads", threads::unread)];
    let mut names = Names::default();
    let mut room = MAX_NEW_PINGS;
    let mut problems = Vec::new();
    for (view, unread) in views {
        let added = unread(slack).map_err(|error| (0, error)).and_then(|found| {
            add_pings(
                state, settings, slack, &mut names, found, &mut room, started,
            )
        });
        let added = match added {
            Ok(added) => added,
            Err((added, slack::Error::SignedOut(error))) => {
                report.added += added;
                report.problems.push(format!(
                    "Slack refused the session in the Keychain ({error})"
                ));
                signin::needed(state, &Why::Refused(error));
                // The sign-in blocker says it; the other view would be refused too.
                break;
            }
            Err((added, slack::Error::Failed(reason))) => {
                problems.push(format!("the {view} view: {reason}"));
                added
            }
        };
        report.added += added;
    }
    let path = state.join(state::SLACK_PINGS_PROBLEM);
    if problems.is_empty() {
        let _ = std::fs::remove_file(&path);
    } else {
        let text = problems.join("; ");
        if let Err(error) = state::write_atomic(&path, &format!("{text}\n")) {
            eprintln!("can't write {}: {error}", path.display());
        }
        report.problems.extend(problems);
    }
}

/// Writes a ping task for each of `found` that has none yet, while `room` lasts, and returns how
/// many it wrote; on a failure, how many it wrote before it, and the failure.
fn add_pings(
    state: &Path,
    settings: &Settings,
    slack: &Slack,
    names: &mut Names,
    found: Vec<slack::Ping>,
    room: &mut usize,
    started: Timestamp,
) -> std::result::Result<usize, (usize, slack::Error)> {
    let mut added = 0;
    for ping in found {
        let id = match (&ping.reason, &ping.thread_ts) {
            (Reason::Thread, Some(thread_ts)) => tasks::thread_id(&ping.channel, thread_ts),
            _ => tasks::ping_id(&ping.channel, &ping.ts),
        };
        if tasks::exists(state, &id) {
            continue;
        }
        if *room == 0 {
            break;
        }
        let task = ping_task(settings, slack, names, id, ping, started)
            .and_then(|task| tasks::write(state, &task).map_err(slack::Error::Failed));
        if let Err(error) = task {
            return Err((added, error));
        }
        *room -= 1;
        added += 1;
    }
    Ok(added)
}

/// The task for `ping`, with its message's text and who sent it as Slack has them now.
fn ping_task(
    settings: &Settings,
    slack: &Slack,
    names: &mut Names,
    id: String,
    ping: slack::Ping,
    started: Timestamp,
) -> std::result::Result<Task, slack::Error> {
    let message = read::message(slack, &ping.channel, &ping.ts, ping.thread_ts.as_deref())?;
    // A reaction's author is who reacted; the message is Matt's own.
    let author = ping
        .author
        .or_else(|| message.as_ref().and_then(|message| message.user.clone()));
    let from = match author {
        Some(user) => Some(names.person(slack, &user)?),
        None => None,
    };
    let now = started.to_string();
    Ok(Task {
        id,
        kind: Kind::Ping,
        state: tasks::State::Open,
        channel_label: names.place(slack, &ping.channel)?,
        permalink: slack::permalink(
            &settings.workspace_url,
            &ping.channel,
            &ping.ts,
            ping.thread_ts.as_deref(),
        ),
        channel: ping.channel,
        ts: ping.ts,
        thread_ts: ping.thread_ts,
        links: Vec::new(),
        problem: None,
        reason: Some(ping.reason),
        from,
        text: message.map(|message| message.text),
        reaction: ping.reaction,
        created_at: now.clone(),
        updated_at: now,
    })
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
