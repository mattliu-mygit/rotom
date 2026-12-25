//! Rotom's tasks, one JSON file each in `<state>/tasks/<id>.json`, which `status` reads into rows.
//! A task's ID names its message, such as `swap-C0123-1700000000-000100`, so a poll that finds the
//! same message again sees its task and skips it. A thread's ping is named by its thread and a
//! DM's by its conversation, so each has one row: when Slack lists a newer unread message there,
//! the poll moves the row to that message, and back to Pings if it was done. A ping's file stays
//! after Done or Skip, so it stays done while Slack lists nothing newer, and a skipped one stays
//! skipped. An open ping Slack no longer lists as unread is moved to done by the poll.
//!
//! Each poll deletes the tasks done more than `DONE_KEPT` ago that no poll will find again
//! ([`prune`]): link swaps sent or skipped, pings the poll closed as read in Slack, and pings Matt
//! marked Done, skipped, or answered through Rotom once Slack's unread lists have left them out for
//! `DONE_KEPT` too (`seen_at`). Until then a dismissed ping's file is what keeps it done or
//! skipped, and its reply (`reply_ts`) from coming back as a ping. The action log keeps what Rotom
//! did with the deleted ones. Tasks still to act on stay.
//!
//! A ping goes `open` → `drafting` → `ready` when Matt chooses Reply (`draft.rs`), and `ready` →
//! `done` when he sends the draft (`send.rs`); a poll's judge may give an open ping a suggestion
//! first (`judge.rs`).
//!
//! `rotom run` and the actions each rewrite a task file whole, without a lock. The poll changes
//! `failed` link swaps and `open` and `done` pings, and the actions change `ready`, `failed`,
//! `open`, and `drafting` ones, so a Skip on a failed task while a poll retries it, or a Done,
//! Skip, or Reply on a ping while a poll updates or judges it, can lose to the poll's write. Add a
//! lock if that shows up.

use std::path::{Path, PathBuf};
use std::{fs, io};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{Result, state};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "TaskKind")]
pub enum Kind {
    /// Swap the Devin session links in Matt's message for their pull requests.
    LinkSwap,
    /// Something in Slack's Activity or Threads view that pinged Matt: a mention, a DM, a reply in
    /// a thread he follows, or a reaction to his message.
    Ping,
}

/// Why a ping pinged Matt, from the Activity view's item type or the Threads view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "PingReason")]
pub enum Reason {
    /// `@Matt` (`at_user`), also in a channel he hasn't joined (`unjoined_channel_mention`).
    Mention,
    /// `@channel`, `@here`, `@everyone`, or a user group he is in.
    GroupMention,
    /// One of his highlight words (`keyword`).
    Keyword,
    /// New replies in a thread he follows (`thread_v2`, or the Threads view).
    Thread,
    /// A direct message, from a person or a bot (`dm`, `bot_dm_bundle`).
    Dm,
    /// A reaction to his message (`message_reaction`).
    Reaction,
}

/// Why the poll, not Matt, moved a ping to Done.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "PingClosed")]
pub enum Closed {
    /// Slack stopped listing it as unread: Matt read it in Slack, or resolved it there.
    ReadInSlack,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "TaskState")]
pub enum State {
    /// Waits for Matt to Send.
    Ready,
    /// Rotom couldn't prepare it; `problem` says why. Each poll tries again.
    Failed,
    /// Sent.
    Done,
    /// Matt chose Skip; Rotom leaves it alone.
    Skipped,
    /// A ping waiting in Pings until Matt marks it Done or skips it, replies, or reads it in Slack.
    Open,
    /// A ping whose reply an agent is drafting (`draft.rs`).
    Drafting,
}

impl State {
    /// The state as the task file spells it, such as `failed`.
    pub fn name(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Failed => "failed",
            State::Done => "done",
            State::Skipped => "skipped",
            State::Open => "open",
            State::Drafting => "drafting",
        }
    }
}

/// A Devin session link and the pull requests its session opened, oldest first; none until Rotom
/// finds them.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(rename = "DevinLink")]
pub struct Link {
    pub url: String,
    pub session: String,
    pub prs: Vec<String>,
}

/// What the AI judge suggests doing with a ping (`judge.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "SuggestedAction")]
pub enum Suggested {
    /// Matt should reply; the row offers Reply in Suggested replies.
    Reply,
    /// Nothing to do but read it.
    None,
}

/// The judge's suggestion for a ping, and why, in the model's words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
pub struct Suggestion {
    pub action: Suggested,
    pub why: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub kind: Kind,
    pub state: State,
    pub channel: String,
    /// `#name`, `a DM`, or `a group DM`.
    pub channel_label: String,
    pub ts: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
    pub permalink: String,
    /// A link swap's links; none on a ping.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// A ping's reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    /// Who pinged: the person's Slack name, or their user ID when Slack didn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The message's text as Slack had it when the poll found the ping; None when Slack no longer
    /// had the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The emoji's name of a reaction ping, such as `tada`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Why the poll moved this ping to Done; None while it's open, or when Matt moved it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
    /// A ping's suggestion from the judge of the poll that found it; None until a judge answered
    /// for it, and for a ping no judge was asked about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<Suggestion>,
    /// A ping's reply as drafted, or as Matt last saved it on the page; what `send` posts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// The `ts` of the reply `send` posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_ts: Option<String>,
    /// On a ping Matt dismissed ([`Task::dismissed`]), when a poll last found it in Slack's unread
    /// lists, under its ID or as its reply (`reply_ts`); None until a poll has since he dismissed
    /// it, and on every other task. RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<String>,
    /// RFC 3339.
    pub created_at: String,
    pub updated_at: String,
}

impl Task {
    /// The thread a reply to this ping goes in: the ping's thread, or a new one under its message;
    /// None for a DM's message outside a thread, which is answered in the DM itself.
    pub fn reply_thread(&self) -> Option<&str> {
        match (&self.thread_ts, self.reason) {
            (Some(thread_ts), _) => Some(thread_ts),
            (None, Some(Reason::Dm)) => None,
            (None, _) => Some(&self.ts),
        }
    }

    /// Whether Matt took this ping out of Pings himself: marked it Done, skipped it, or answered
    /// it through Rotom, rather than the poll closing it as read in Slack.
    pub fn dismissed(&self) -> bool {
        self.kind == Kind::Ping
            && matches!(self.state, State::Done | State::Skipped)
            && self.closed.is_none()
    }
}

/// The ID of the link swap for the message `ts` in `channel`.
pub fn link_swap_id(channel: &str, ts: &str) -> String {
    format!("swap-{channel}-{}", ts.replace('.', "-"))
}

/// The ID of the ping for the message `ts` in `channel`: a mention, a keyword, or a reaction.
pub fn ping_id(channel: &str, ts: &str) -> String {
    format!("ping-{channel}-{}", ts.replace('.', "-"))
}

/// The ID of the ping for new replies in the thread under `thread_ts`: one per thread, which shows
/// the newest unread reply.
pub fn thread_id(channel: &str, thread_ts: &str) -> String {
    format!("thread-{channel}-{}", thread_ts.replace('.', "-"))
}

/// The ID of the ping for new messages in the DM `channel`: one per conversation, which shows the
/// newest unread message.
pub fn dm_id(channel: &str) -> String {
    format!("dm-{channel}")
}

/// The file of task `id`; refuses an ID that could name a file outside `tasks/`, since IDs arrive
/// as `--item` arguments.
fn path(state: &Path, id: &str) -> Result<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("Rotom has no task {id:?}"));
    }
    Ok(state.join(state::TASKS).join(format!("{id}.json")))
}

/// How long a task that no poll finds again stays after it was done ([`prune`]): a week of Done
/// on the page and in Prompting Time's rows, so `status` and `tasks`, which read every task file,
/// stay quick however long Rotom runs.
pub const DONE_KEPT: SignedDuration = SignedDuration::from_hours(7 * 24);

/// Whether `task` was done more than [`DONE_KEPT`] before `now` and no poll will find it again:
/// - a link swap sent or skipped, whose message is older than any search's window (an hour before
///   the cursor);
/// - a ping the poll closed as read in Slack, which Slack lists again only for a newer message,
///   which then makes a task as it would have moved this one;
/// - a ping Matt dismissed ([`Task::dismissed`]) that Slack's unread lists last showed more than
///   `DONE_KEPT` ago (`seen_at`), or not since he dismissed it. Only a poll that read those lists
///   to the end and recorded what they showed (`lists_read_whole`) judges it, so a view that
///   failed or ran past its page limit deletes none. Until then its file is what keeps it done,
///   and a sent reply's `reply_ts` from coming back as a ping; if Slack lists it again after, as
///   when Matt marks it unread there, it comes back as a new ping.
fn prunable(task: &Task, now: Timestamp, lists_read_whole: bool) -> bool {
    let long_ago =
        |at: &str| (at.parse::<Timestamp>()).is_ok_and(|at| now.duration_since(at) > DONE_KEPT);
    let finished = match task.kind {
        Kind::LinkSwap => matches!(task.state, State::Done | State::Skipped),
        Kind::Ping if task.closed == Some(Closed::ReadInSlack) => task.state == State::Done,
        Kind::Ping => {
            task.dismissed() && lists_read_whole && task.seen_at.as_deref().is_none_or(long_ago)
        }
    };
    finished && long_ago(&task.updated_at)
}

/// Deletes the task files [`prunable`] at `now`, given whether this poll read Slack's unread lists
/// whole (`lists_read_whole`), and returns how many it deleted.
pub fn prune(state: &Path, now: Timestamp, lists_read_whole: bool) -> Result<usize> {
    let mut pruned = 0;
    for task in all(state)? {
        if prunable(&task, now, lists_read_whole) {
            let path = path(state, &task.id)?;
            match fs::remove_file(&path) {
                Ok(()) => pruned += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("can't delete {}: {error}", path.display())),
            }
        }
    }
    Ok(pruned)
}

pub fn exists(state: &Path, id: &str) -> bool {
    path(state, id).is_ok_and(|path| path.exists())
}

pub fn read(state: &Path, id: &str) -> Result<Task> {
    let path = path(state, id)?;
    let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("Rotom has no task {id}"),
        _ => format!("can't read {}: {error}", path.display()),
    })?;
    serde_json::from_str(&text)
        .map_err(|error| format!("{} is not a task: {error}", path.display()))
}

pub fn write(state: &Path, task: &Task) -> Result<()> {
    let path = path(state, &task.id)?;
    let text = serde_json::to_string_pretty(task).expect("a task is JSON") + "\n";
    eevee_os::fs::write_atomic(&path, text.as_bytes(), 0o600)
        .map_err(|error| format!("can't write {}: {error}", path.display()))
}

/// Every task, in no order; none while `tasks/` doesn't exist. Fails on a task file Rotom can't
/// read or parse, rather than act as if that task were gone: a poll would then add it again, and
/// its row would vanish without a word.
pub fn all(state: &Path) -> Result<Vec<Task>> {
    let folder = state.join(state::TASKS);
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("can't read {}: {error}", folder.display())),
    };
    let mut tasks = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| format!("can't read {}: {error}", folder.display()))?
            .path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("can't read {}: {error}", path.display()))?;
        let task = serde_json::from_str(&text)
            .map_err(|error| format!("{} is not a task: {error}", path.display()))?;
        tasks.push(task);
    }
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_is_empty_without_a_tasks_folder_and_fails_on_a_file_it_cant_parse() {
        let state = tempfile::tempdir().unwrap();
        assert!(all(state.path()).unwrap().is_empty());

        let folder = state.path().join(state::TASKS);
        fs::create_dir_all(&folder).unwrap();
        // A write a crash left half done is skipped: it isn't a .json file yet.
        fs::write(folder.join(".ping-C1.json.a1b2c3"), "{").unwrap();
        assert!(all(state.path()).unwrap().is_empty());

        fs::write(folder.join("ping-C1.json"), "{").unwrap();
        let error = all(state.path()).unwrap_err();
        assert!(error.contains("ping-C1.json is not a task"), "{error}");
    }

    /// `days` ago, in RFC 3339.
    fn ago(days: i64) -> String {
        (Timestamp::now() - SignedDuration::from_hours(days * 24)).to_string()
    }

    /// A task `id` of `kind` in `state`, closed as `closed`, last changed `days` ago.
    fn task(id: &str, kind: &str, state: &str, closed: Option<&str>, days: i64) -> Task {
        let mut task = serde_json::json!({
            "id": id, "kind": kind, "state": state, "channel": "C1", "channel_label": "#general",
            "ts": "1700000000.000100", "permalink": "https://example.slack.com/archives/C1/p1",
            "created_at": ago(days), "updated_at": ago(days),
        });
        if let Some(closed) = closed {
            task["closed"] = closed.into();
        }
        serde_json::from_value(task).unwrap()
    }

    /// `task`, last found in Slack's unread lists `days` ago.
    fn seen(mut task: Task, days: i64) -> Task {
        task.seen_at = Some(ago(days));
        task
    }

    /// The IDs of the tasks left after a prune at `lists_read_whole` of `tasks`, sorted.
    fn left_after_prune(tasks: &[Task], lists_read_whole: bool) -> Vec<String> {
        let state = tempfile::tempdir().unwrap();
        fs::create_dir_all(state.path().join(state::TASKS)).unwrap();
        for task in tasks {
            write(state.path(), task).unwrap();
        }
        let pruned = prune(state.path(), Timestamp::now(), lists_read_whole).unwrap();
        let mut left: Vec<String> = (all(state.path()).unwrap().into_iter())
            .map(|task| task.id)
            .collect();
        assert_eq!(pruned + left.len(), tasks.len());
        left.sort();
        left
    }

    #[test]
    fn prune_deletes_only_what_was_done_over_a_week_ago_and_no_poll_finds_again() {
        let mut answered = task("ping-answered", "ping", "done", None, 30);
        answered.reply_ts = Some("1700000001.000100".into());
        let tasks = [
            task("swap-sent", "link_swap", "done", None, 8),
            task("swap-skipped", "link_swap", "skipped", None, 8),
            task("ping-read", "ping", "done", Some("read_in_slack"), 8),
            // Dismissed by Matt, and out of Slack's unread lists for over a week, or since then.
            seen(task("ping-skipped-gone", "ping", "skipped", None, 30), 8),
            answered,
            // Dismissed by Matt, and in Slack's unread lists within the week: only their files
            // keep them done or skipped.
            seen(task("ping-done-listed", "ping", "done", None, 30), 1),
            seen(task("ping-skipped-listed", "ping", "skipped", None, 30), 6),
            // Still to act on, however old.
            task("swap-failed", "link_swap", "failed", None, 30),
            task("ping-open", "ping", "open", None, 30),
            // Done within the week.
            task("ping-read-lately", "ping", "done", Some("read_in_slack"), 6),
            task("swap-sent-lately", "link_swap", "done", None, 6),
            seen(task("ping-done-lately", "ping", "done", None, 6), 8),
        ];
        assert_eq!(
            left_after_prune(&tasks, true),
            [
                "ping-done-lately",
                "ping-done-listed",
                "ping-open",
                "ping-read-lately",
                "ping-skipped-listed",
                "swap-failed",
                "swap-sent-lately"
            ]
        );
    }

    #[test]
    fn a_poll_that_didnt_read_slacks_lists_whole_deletes_no_ping_matt_dismissed() {
        let tasks = [
            task("swap-sent", "link_swap", "done", None, 8),
            task("ping-read", "ping", "done", Some("read_in_slack"), 8),
            seen(task("ping-skipped-gone", "ping", "skipped", None, 30), 8),
            task("ping-done-unseen", "ping", "done", None, 30),
        ];
        assert_eq!(
            left_after_prune(&tasks, false),
            ["ping-done-unseen", "ping-skipped-gone"]
        );
    }
}
