// Generated from src/page_types.rs by ts-rs; don't edit. Regenerate with
// `npm run generate:types`.

export type TasksResponse = { format: 1, tasks: Array<TaskView>, };

export type TaskResponse = { format: 1, task: TaskView, history: Array<LogEntry>, };

export type LogResponse = { format: 1, entries: Array<LogEntry>, total: number, };

export type TaskView = { id: string, kind: TaskKind, state: TaskState, channel: string, 
/**
 * `#name`, `a DM`, or `a group DM`.
 */
channel_label: string, 
/**
 * Slack's `ts` of the message, seconds since 1970 with a fraction, such as `1700000000.000100`.
 */
ts: string, thread_ts: string | null, permalink: string, 
/**
 * A link swap's Devin links, each with its pull request when Rotom found one.
 */
links: Array<DevinLink>, reason: PingReason | null, from: string | null, 
/**
 * The message's text from Slack: untrusted, so the page shows it as text, never as HTML.
 */
text: string | null, reaction: string | null, problem: string | null, closed: PingClosed | null, 
/**
 * RFC 3339.
 */
created_at: string, updated_at: string, row: RowView, };

export type RowView = { 
/**
 * One of the manifest's `status.groups` ids: `ready`, `failed`, `pings`, `working`, `done`.
 */
group: string, title: string, detail: string | null, dot: "error" | "attention" | "success" | "running" | "idle", 
/**
 * The row actions it offers, such as `send` and `skip`.
 */
actions: Array<string>, };

export type LogEntry = { 
/**
 * RFC 3339.
 */
at: string, 
/**
 * `send`, `skip`, `done`, or `read_in_slack` so far.
 */
action: string, task: string | null, ok: boolean, error: string | null, };

export type DevinLink = { url: string, session: string, pr: string | null, };

export type TaskKind = "link_swap" | "ping";

export type TaskState = "ready" | "failed" | "done" | "skipped" | "open";

export type PingReason = "mention" | "group_mention" | "keyword" | "thread" | "dm" | "reaction";

export type PingClosed = "read_in_slack";
