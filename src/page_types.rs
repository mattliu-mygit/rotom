//! The JSON the page's actions print (`tasks`, `task --item <id>`, and `log`; `page.rs`), and its
//! TypeScript types, which the page imports from page/src/api.gen.ts. ts-rs renders them from the
//! same types the actions print, so the page's types follow the output; the test below fails when
//! api.gen.ts is stale, and `ROTOM_WRITE_PAGE_TYPES=1 cargo test --bin rotom page_types` (the
//! page's `npm run generate:types`) rewrites it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::status;
use crate::tasks::{Closed, Kind, Link, Reason, State, Suggestion, Task};

/// `tasks`: every task, newest first, also past the 50 rows `status` gives Prompting Time.
#[derive(Serialize, TS)]
pub struct TasksResponse {
    #[ts(type = "1")]
    pub format: u32,
    pub tasks: Vec<TaskView>,
}

/// `task --item <id>`: one task, and what Rotom did with it from the action log, oldest first.
#[derive(Serialize, TS)]
pub struct TaskResponse {
    #[ts(type = "1")]
    pub format: u32,
    pub task: TaskView,
    pub history: Vec<LogEntry>,
}

/// `log`: the action log's newest entries, newest first, at most `page::LOG_LIMIT` of them;
/// `total` counts every entry the log holds.
#[derive(Serialize, TS)]
pub struct LogResponse {
    #[ts(type = "1")]
    pub format: u32,
    pub entries: Vec<LogEntry>,
    pub total: u32,
}

/// A task as its file holds it, with the row `status` makes of it.
#[derive(Serialize, TS)]
pub struct TaskView {
    pub id: String,
    pub kind: Kind,
    pub state: State,
    pub channel: String,
    /// `#name`, `a DM`, or `a group DM`.
    pub channel_label: String,
    /// Slack's `ts` of the message, seconds since 1970 with a fraction, such as `1700000000.000100`.
    pub ts: String,
    pub thread_ts: Option<String>,
    pub permalink: String,
    /// A link swap's Devin links, each with its pull request when Rotom found one.
    pub links: Vec<Link>,
    pub reason: Option<Reason>,
    pub from: Option<String>,
    /// The message's text from Slack: untrusted, so the page shows it as text, never as HTML.
    pub text: Option<String>,
    pub reaction: Option<String>,
    pub problem: Option<String>,
    pub closed: Option<Closed>,
    /// A ping's suggestion from the poll's AI judge, once one answered for it.
    pub suggestion: Option<Suggestion>,
    /// A ping's reply as drafted, or as last saved with `edit-draft`: what Send posts, with the
    /// Rotom AI mark added. Written by an agent from Slack's text, so the page shows it as text.
    pub draft: Option<String>,
    /// The `ts` of the reply Send posted.
    pub reply_ts: Option<String>,
    /// RFC 3339.
    pub created_at: String,
    pub updated_at: String,
    pub row: RowView,
}

/// The task's row as `status` gives it to Prompting Time, so the page groups it and offers the
/// same actions.
#[derive(Serialize, TS)]
pub struct RowView {
    /// One of the manifest's `status.groups` ids: `ready`, `suggested`, `failed`, `pings`,
    /// `working`, `done`.
    pub group: String,
    pub title: String,
    pub detail: Option<String>,
    #[ts(type = r#""error" | "attention" | "success" | "running" | "idle""#)]
    pub dot: String,
    /// The row actions it offers, such as `send`, `reply`, and `skip`.
    pub actions: Vec<String>,
}

/// One line of the action log, `log.jsonl` (`log.rs`).
#[derive(Clone, Serialize, Deserialize, TS)]
pub struct LogEntry {
    /// RFC 3339.
    pub at: String,
    /// `send`, `skip`, `done`, `read_in_slack`, `judge`, `suggest`, `reply`, `redraft`, or
    /// `edit_draft` so far.
    pub action: String,
    #[serde(default)]
    pub task: Option<String>,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

impl From<&Task> for TaskView {
    fn from(task: &Task) -> TaskView {
        let item = status::item(task);
        let dot = serde_json::to_value(item.dot)
            .ok()
            .and_then(|dot| dot.as_str().map(String::from))
            .unwrap_or_else(|| "idle".into());
        TaskView {
            id: task.id.clone(),
            kind: task.kind,
            state: task.state,
            channel: task.channel.clone(),
            channel_label: task.channel_label.clone(),
            ts: task.ts.clone(),
            thread_ts: task.thread_ts.clone(),
            permalink: task.permalink.clone(),
            links: task.links.clone(),
            reason: task.reason,
            from: task.from.clone(),
            text: task.text.clone(),
            reaction: task.reaction.clone(),
            problem: task.problem.clone(),
            closed: task.closed,
            suggestion: task.suggestion.clone(),
            draft: task.draft.clone(),
            reply_ts: task.reply_ts.clone(),
            created_at: task.created_at.clone(),
            updated_at: task.updated_at.clone(),
            row: RowView {
                group: item.group,
                title: item.title,
                detail: item.detail,
                dot,
                actions: item.actions,
            },
        }
    }
}

#[cfg(test)]
const HEADER: &str = "// Generated from src/page_types.rs by ts-rs; don't edit. Regenerate with\n// `npm run generate:types`.\n";

/// page/src/api.gen.ts as the types render now; only the test below uses it.
#[cfg(test)]
fn render() -> String {
    let config = ts_rs::Config::default();
    let declarations = [
        TasksResponse::decl(&config),
        TaskResponse::decl(&config),
        LogResponse::decl(&config),
        TaskView::decl(&config),
        RowView::decl(&config),
        LogEntry::decl(&config),
        Link::decl(&config),
        Kind::decl(&config),
        State::decl(&config),
        Reason::decl(&config),
        Closed::decl(&config),
        Suggestion::decl(&config),
        crate::tasks::Suggested::decl(&config),
    ];
    let mut out = HEADER.to_string();
    for declaration in declarations {
        out.push_str("\nexport ");
        out.push_str(&declaration);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE_TYPES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/page/src/api.gen.ts");

    #[test]
    fn page_types_are_current() {
        let fresh = render();
        if std::env::var_os("ROTOM_WRITE_PAGE_TYPES").is_some() {
            std::fs::write(PAGE_TYPES, &fresh).unwrap();
        }
        let current = std::fs::read_to_string(PAGE_TYPES).unwrap_or_default();
        assert!(
            current == fresh,
            "page/src/api.gen.ts is stale; run `npm run generate:types` in page/"
        );
    }
}
