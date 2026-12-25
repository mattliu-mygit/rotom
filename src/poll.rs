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
//! thread with unread replies becomes a ping task in Pings, keyed by its message, a thread's by its
//! parent, and a DM's by its conversation. A ping Slack lists again is skipped, also after Matt
//! marks it Done, unless a thread or DM has a newer unread message: then its task moves to that
//! message, and back to Pings from Done, though not from Skip. An open ping Slack no longer lists
//! moves to Done as read in Slack, once Rotom read every view that could list it to the end. Rotom
//! marks nothing read in Slack. A failure here is recorded in `slack-pings-problem`, which `status`
//! shows as a blocker, and never undoes the link swap's tasks or its cursor. Only an open ping
//! closes as read in Slack, with or without a suggestion: one being drafted, or with a draft ready,
//! stays for Matt to send or skip. Each ping Matt dismissed (marked Done, skipped, or answered
//! through Rotom) that the views list, under its task's ID or as the reply Rotom sent, gets the
//! poll's time as its `seen_at`, which the prune reads.
//!
//! The judge, last: one model call on the pings this poll wrote, when it wrote any, suggesting
//! which need a reply (`judge.rs`). Its failure is a problem in the report; the pings stay without
//! a suggestion, and later polls don't ask about them again.
//!
//! Then the prune (`tasks::prune`): the tasks done more than a week ago that no poll will find
//! again go, among them the pings Matt dismissed that the views haven't listed for a week, which
//! only a poll that read both views to the end deletes. A failure is a problem in the report.

use std::collections::HashSet;
use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use crate::devin::Lookup;
use crate::settings::Settings;
use crate::signin::{self, Why};
use crate::slack::read::{self, Names};
use crate::slack::{self, Slack, activity, search, threads};
use crate::tasks::{self, Closed, Kind, Link, Reason, State, Task};
use crate::{Result, judge, log, rules, state};

/// How far before the cursor a poll keeps messages, for Slack's indexing delay.
const LOOK_BACK: SignedDuration = SignedDuration::from_hours(1);
/// How long a failed task is retried at each poll, such as a session whose pull request isn't open
/// yet, before Rotom leaves it failed.
const RETRY_FOR: SignedDuration = SignedDuration::from_hours(7 * 24);
/// At most this many new pings per poll, newest first, counting a thread or DM moved to a newer
/// message. Each costs a `conversations.history` or `conversations.replies` call, which Slack
/// limits to about 50 a minute, plus a name lookup or two; the rest wait for the next poll, since
/// Slack lists them until Matt reads them. Raise it, or read texts in batches, if a busy Slack day
/// leaves pings waiting several polls.
const MAX_NEW_PINGS: usize = 50;

/// One of Slack's views that list pings: the unread pings in it, newest first.
type View = fn(&Slack) -> std::result::Result<slack::Unread, slack::Error>;

/// What a poll did.
pub struct Report {
    /// How many tasks it added.
    pub added: usize,
    /// What failed without stopping the rest, such as one Slack view.
    pub problems: Vec<String>,
    /// The IDs of the pings this poll wrote, new ones and threads or DMs moved to a newer
    /// message, which its judge reads.
    pub fresh: Vec<String>,
}

/// Polls Slack. It fails when Slack can't be read at all: no session, or Slack refused it.
pub fn poll(state: &Path, settings: &Settings) -> Result<Report> {
    let started = Timestamp::now();
    let Some(slack) = Slack::from_keychain(settings)? else {
        signin::needed(state, &Why::Missing);
        return Err(format!(
            "Rotom finds no Slack session in {}",
            crate::secrets::kept_in()
        ));
    };
    let mut report = Report {
        added: 0,
        problems: Vec::new(),
        fresh: Vec::new(),
    };
    match link_swap(state, settings, &slack, started) {
        Ok(added) => report.added += added,
        Err(slack::Error::SignedOut(error)) => {
            let reason = format!(
                "Slack refused the session in {} ({error})",
                crate::secrets::kept_in()
            );
            signin::needed(state, &Why::Refused(error));
            return Err(reason);
        }
        Err(error) => report.problems.push(error.to_string()),
    }
    let lists_read_whole = pings(state, settings, &slack, started, &mut report);
    if let Err(problem) = judge::judge(state, settings, &report.fresh) {
        report.problems.push(problem);
    }
    if let Err(problem) = tasks::prune(state, Timestamp::now(), lists_read_whole) {
        report.problems.push(problem);
    }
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
    let messages = search::devin_link_messages(slack, since, &settings.devin_url)?;
    signin::clear(state);
    // Dropped when the pass ends, which stops Rotom's Cua daemon if a lookup started it.
    let mut lookup = Lookup::new(state, settings);
    // Before the new tasks, so a task this poll adds isn't looked up twice.
    retry_failed(state, &mut lookup, started).map_err(slack::Error::Failed)?;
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
            state: State::Failed,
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
                    prs: Vec::new(),
                })
                .collect(),
            problem: None,
            reason: None,
            from: None,
            text: None,
            reaction: None,
            closed: None,
            suggestion: None,
            draft: None,
            reply_ts: None,
            seen_at: None,
            created_at: now.clone(),
            updated_at: now,
        };
        look_up(&mut task, &mut lookup);
        tasks::write(state, &task).map_err(slack::Error::Failed)?;
        added += 1;
    }
    let path = state.join(state::SLACK_CURSOR);
    eevee_os::fs::write_atomic(&path, format!("{started}\n").as_bytes(), 0o600).map_err(
        |error| slack::Error::Failed(format!("can't write {}: {error}", path.display())),
    )?;
    Ok(added)
}

/// Adds a ping task for each new ping in the Activity view, then the Threads view, up to
/// `MAX_NEW_PINGS`, then updates the pings already there from what the views listed
/// ([`reconcile`]). A view that fails is a problem in `report` and in `slack-pings-problem`; the
/// other view still runs. Returns whether it read both views to the end and recorded what they
/// listed, so the prune may take a dismissed ping they no longer list as gone from them.
fn pings(
    state: &Path,
    settings: &Settings,
    slack: &Slack,
    started: Timestamp,
    report: &mut Report,
) -> bool {
    let views: [(&str, View); 2] = [("Activity", activity::unread), ("Threads", threads::unread)];
    let mut names = Names::default();
    let mut room = MAX_NEW_PINGS;
    let mut problems = Vec::new();
    // The task IDs and message `ts`s of every ping the views listed, also those past `room`, and
    // whether Rotom read each view to its end, in the order of `views`.
    let mut listed = HashSet::new();
    let mut listed_ts = HashSet::new();
    let mut read_threads = HashSet::new();
    let mut complete = [false; 2];
    for ((view, unread), complete) in views.into_iter().zip(&mut complete) {
        let added = unread(slack).map_err(|error| (0, error)).and_then(|found| {
            *complete = found.complete;
            listed.extend(found.pings.iter().map(task_id));
            listed_ts.extend(found.pings.iter().map(|ping| ping.ts.clone()));
            read_threads.extend(
                found
                    .read_threads
                    .iter()
                    .map(|(channel, thread_ts)| tasks::thread_id(channel, thread_ts)),
            );
            add_pings(
                state,
                settings,
                slack,
                &mut names,
                found.pings,
                &mut room,
                started,
                &mut report.fresh,
            )
        });
        let added = match added {
            Ok(added) => added,
            Err((added, slack::Error::SignedOut(error))) => {
                report.added += added;
                report.problems.push(format!(
                    "Slack refused the session in {} ({error})",
                    crate::secrets::kept_in()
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
    let [activity, threads] = complete;
    let lists = Lists {
        ids: &listed,
        ts: &listed_ts,
        read_threads: &read_threads,
        activity,
        threads,
    };
    let reconciled = reconcile(state, &lists, started);
    let read_whole = activity && threads && reconciled.is_ok();
    if let Err(error) = reconciled {
        problems.push(error);
    }
    let path = state.join(state::SLACK_PINGS_PROBLEM);
    if problems.is_empty() {
        let _ = std::fs::remove_file(&path);
    } else {
        let text = problems.join("; ");
        if let Err(error) = eevee_os::fs::write_atomic(&path, format!("{text}\n").as_bytes(), 0o600)
        {
            eprintln!("can't write {}: {error}", path.display());
        }
        report.problems.extend(problems);
    }
    read_whole
}

/// Writes a ping task for each of `found` that has none yet, and moves a thread's or DM's task to
/// a newer message, while `room` lasts, adding each one's ID to `fresh`. Returns how many tasks it
/// added; on a failure, how many it added before it, and the failure.
#[allow(clippy::too_many_arguments)]
fn add_pings(
    state: &Path,
    settings: &Settings,
    slack: &Slack,
    names: &mut Names,
    found: Vec<slack::Ping>,
    room: &mut usize,
    started: Timestamp,
    fresh: &mut Vec<String>,
) -> std::result::Result<usize, (usize, slack::Error)> {
    let mut added = 0;
    // A reply Rotom sent as Matt is no ping, whichever task sent it: a reply to a top-level
    // mention starts a thread whose task isn't the mention's.
    let sent: HashSet<String> = tasks::all(state)
        .map_err(|error| (0, slack::Error::Failed(error)))?
        .into_iter()
        .filter_map(|task| task.reply_ts)
        .collect();
    for ping in found {
        if sent.contains(&ping.ts) {
            continue;
        }
        let id = task_id(&ping);
        let old = if tasks::exists(state, &id) {
            // A file Rotom can't read is left as it is.
            match tasks::read(state, &id) {
                Ok(old) if moves(&ping, &old) => Some(old),
                _ => continue,
            }
        } else {
            None
        };
        if *room == 0 {
            break;
        }
        let task =
            ping_task(settings, slack, names, id.clone(), ping, started).and_then(|mut task| {
                if let Some(old) = &old {
                    task.created_at.clone_from(&old.created_at);
                }
                tasks::write(state, &task).map_err(slack::Error::Failed)
            });
        match task {
            Ok(()) => fresh.push(id),
            Err(error) => return Err((added, error)),
        }
        *room -= 1;
        if old.is_none() {
            added += 1;
        }
    }
    Ok(added)
}

/// The ID of `ping`'s task: one per thread, one per DM conversation, and else one per message.
fn task_id(ping: &slack::Ping) -> String {
    match (ping.reason, &ping.thread_ts) {
        (Reason::Thread, Some(thread_ts)) => tasks::thread_id(&ping.channel, thread_ts),
        (Reason::Dm, _) => tasks::dm_id(&ping.channel),
        _ => tasks::ping_id(&ping.channel, &ping.ts),
    }
}

/// Whether `ping` moves its thread's or DM's task `old` to its message: when the message is newer
/// than the one `old` shows, and `old` is open or done as its row shows it. A skipped task stays as
/// Matt left it.
fn moves(ping: &slack::Ping, old: &Task) -> bool {
    matches!(crate::draft::acting_state(old), State::Open | State::Done)
        && slack::ts_order(&ping.ts) > slack::ts_order(&old.ts)
}

/// What one poll's views listed.
struct Lists<'a> {
    /// The task IDs of every ping they listed ([`task_id`]).
    ids: &'a HashSet<String>,
    /// The message `ts` of every ping they listed.
    ts: &'a HashSet<String>,
    /// The thread pings the Threads view showed read.
    read_threads: &'a HashSet<String>,
    /// Whether Rotom read the Activity view, and the Threads view, to the end.
    activity: bool,
    threads: bool,
}

/// Updates the ping tasks from what the views listed (`lists`):
/// - moves each open ping they don't list to Done as read in Slack, and logs it, when Rotom read
///   every view that could list it to the end: Activity for any ping, and Threads too for a
///   thread's; and a thread's ping the Threads view showed read, however far Rotom read it;
/// - records `now` as `seen_at` on each ping Matt dismissed that they list, under its ID or as its
///   reply (`reply_ts`), however far Rotom read them, so the prune keeps it while Slack can still
///   bring it back.
fn reconcile(state: &Path, lists: &Lists, now: Timestamp) -> Result<()> {
    for mut task in tasks::all(state)? {
        if task.dismissed() {
            let reply_listed = (task.reply_ts.as_ref()).is_some_and(|ts| lists.ts.contains(ts));
            if lists.ids.contains(&task.id) || reply_listed {
                task.seen_at = Some(now.to_string());
                tasks::write(state, &task)?;
            }
            continue;
        }
        let read_whole = match task.reason {
            Some(Reason::Thread) => lists.activity && lists.threads,
            _ => lists.activity,
        };
        let read =
            (read_whole && !lists.ids.contains(&task.id)) || lists.read_threads.contains(&task.id);
        if task.kind != Kind::Ping || crate::draft::acting_state(&task) != State::Open || !read {
            continue;
        }
        task.state = State::Done;
        task.closed = Some(Closed::ReadInSlack);
        task.updated_at = now.to_string();
        tasks::write(state, &task)?;
        log::append(
            state,
            json!({"action": "read_in_slack", "task": task.id, "ok": true}),
        );
    }
    Ok(())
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
        state: State::Open,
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
        closed: None,
        suggestion: None,
        draft: None,
        reply_ts: None,
        seen_at: None,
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

/// Finds each link's pull request (`devin.rs`): the task is `ready` when every link has one, else
/// `failed` with why.
fn look_up(task: &mut Task, lookup: &mut Lookup) {
    let mut problems = Vec::new();
    for link in &mut task.links {
        if !link.prs.is_empty() {
            continue;
        }
        match lookup.prs_for(&link.session) {
            Ok(prs) if prs.is_empty() => {
                problems.push(format!("session {} has no pull request yet", link.session));
            }
            Ok(prs) => link.prs = prs,
            Err(why) => problems.push(why),
        }
    }
    problems.dedup();
    task.state = if problems.is_empty() {
        State::Ready
    } else {
        State::Failed
    };
    task.problem = (!problems.is_empty()).then(|| problems.join("; "));
}

/// Looks the failed tasks of the last `RETRY_FOR` up again, so adding the Devin token, signing in
/// to Devin, or a session opening its pull request, fixes them at the next poll.
fn retry_failed(state: &Path, lookup: &mut Lookup, now: Timestamp) -> Result<()> {
    for mut task in tasks::all(state)? {
        let recent = task
            .created_at
            .parse::<Timestamp>()
            .is_ok_and(|created| now.duration_since(created) < RETRY_FOR);
        if task.kind != Kind::LinkSwap || task.state != State::Failed || !recent {
            continue;
        }
        let before = (task.state, task.problem.clone());
        look_up(&mut task, lookup);
        if (task.state, task.problem.clone()) != before {
            task.updated_at = now.to_string();
            tasks::write(state, &task)?;
        }
    }
    Ok(())
}
