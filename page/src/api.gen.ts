// Generated from src/page_types.rs by ts-rs; don't edit. Regenerate with
// `npm run generate:types`.

import type { AgentChoice, ChatWindow } from "solid-ditto/chat";

export type TasksResponse = { format: 1, tasks: Array<TaskView>, poll: PollView, };

export type PollView = { 
/**
 * Whether `rotom run` runs, holding its run lock; Poll now needs it.
 */
running: boolean, 
/**
 * Whether `pause` paused the scheduled polls; Poll now still polls.
 */
paused: boolean, 
/**
 * The settings' `poll_minutes`, 5 to 60, or its default while the settings can't be read.
 */
every_minutes: number, 
/**
 * When the next scheduled poll is due, RFC 3339, as `rotom run` last wrote it to
 * `next-poll`; None before it has. Stale while Rotom doesn't run.
 */
next_at: string | null, 
/**
 * The last poll, from `last-poll`; None before the first.
 */
last: LastPoll | null, };

export type LastPoll = { 
/**
 * RFC 3339, when it started.
 */
at: string, 
/**
 * `schedule`, or `round` for Poll now.
 */
trigger: string, 
/**
 * How many new tasks it found; None when it couldn't read Slack at all.
 */
added: number | null, 
/**
 * What failed: the whole poll when `added` is None, else a part of it.
 */
error: string | null, };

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
 * A ping's suggestion from the poll's AI judge, once one answered for it.
 */
suggestion: Suggestion | null, 
/**
 * A ping's reply as drafted, or as last saved with `edit-draft`: what Send posts, with the
 * Rotom AI mark added. Written by an agent from Slack's text, so the page shows it as text.
 */
draft: string | null, 
/**
 * The `ts` of the reply Send posted.
 */
reply_ts: string | null, 
/**
 * RFC 3339.
 */
created_at: string, updated_at: string, row: RowView, };

export type RowView = { 
/**
 * One of the manifest's `status.groups` ids: `ready`, `suggested`, `failed`, `pings`,
 * `working`, `done`.
 */
group: string, title: string, detail: string | null, dot: "error" | "attention" | "success" | "running" | "idle", 
/**
 * The row actions it offers, such as `send`, `reply`, and `skip`.
 */
actions: Array<string>, };

export type LogEntry = { 
/**
 * RFC 3339.
 */
at: string, 
/**
 * `send`, `skip`, `done`, `read_in_slack`, `judge`, `suggest`, `reply`, `redraft`,
 * `edit_draft`, or `request` so far.
 */
action: string, task: string | null, ok: boolean, error: string | null, };

export type DevinLink = { url: string, session: string, prs: Array<string>, };

export type TaskKind = "link_swap" | "ping";

export type TaskState = "ready" | "failed" | "done" | "skipped" | "open" | "drafting";

export type PingReason = "mention" | "group_mention" | "keyword" | "thread" | "dm" | "reaction";

export type PingClosed = "read_in_slack";

export type Suggestion = { action: SuggestedAction, why: string, };

export type SuggestedAction = "reply" | "none";

export type RequestResponse = { format: 1, 
/**
 * None before Matt's first request.
 */
request: RequestView | null, 
/**
 * The request's chat in eevee-chat's format, which solid-ditto's AgentChat draws, with the
 * window of items read (eevee-chat's `ChatWindow`): without a window, all of them from seq 0.
 * Every text in it but Matt's comes from the agent, which read web pages and Slack, so the
 * page shows it as text, never as HTML.
 */
chat: ChatWindow | null, 
/**
 * The ID of the request that runs now, if one does; Rotom runs one at a time.
 */
running: string | null, 
/**
 * The AI, model, effort, and context size the next request starts with, which the
 * composer's picker shows and `request-choose` sets.
 */
next: AgentChoice, };

export type RequestView = { 
/**
 * Its chat's ID, 32 hex digits.
 */
id: string, text: string, 
/**
 * As the settings name it: `Claude Code`, `Devin`, or `Codex CLI`.
 */
ai: string, 
/**
 * The model it runs, as its CLI's `--model` takes it; None for the CLI's default.
 */
model: string | null, state: RequestState, 
/**
 * RFC 3339.
 */
created_at: string, };

export type RequestState = "queued" | "running" | "done" | "failed" | "stopped";
