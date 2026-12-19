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
request: AgentRequest | null, 
/**
 * The request's events, oldest first.
 */
events: Array<RequestEvent>, 
/**
 * What the request's agent waits on Matt to answer, oldest first; empty once it ended.
 */
approvals: Array<ApprovalView>, 
/**
 * The ID of the request that runs now, if one does; Rotom runs one at a time.
 */
running: string | null, 
/**
 * The newest requests, newest first, at most 20.
 */
requests: Array<AgentRequest>, };

export type AgentRequest = { 
/**
 * Such as `request-20261219-101500-1a2b3c`.
 */
id: string, 
/**
 * Matt's words.
 */
text: string, 
/**
 * The AI that runs it, as the settings name it: `Claude Code` or `Devin`.
 */
ai: string, state: RequestState, 
/**
 * RFC 3339.
 */
created_at: string, updated_at: string, ended_at: string | null, 
/**
 * Why it failed or stopped.
 */
error: string | null, 
/**
 * The agent's last message, once it ended.
 */
answer: string | null, };

export type RequestState = "queued" | "starting" | "running" | "done" | "failed" | "stopped";

export type RequestEvent = { "type": "asked", at: string, text: string, } | { "type": "message", at: string, id: string, text: string, } | { "type": "step", at: string, id: string, title: string, status: "pending" | "running" | "completed" | "failed", detail: string | null, } | { "type": "approval", at: string, id: string, title: string, detail: string | null, } | { "type": "answered", at: string, id: string, answer: string, guidance: string | null, } | { "type": "note", at: string, text: string, } | { "type": "ended", at: string, state: RequestState, error: string | null, };

export type ApprovalView = { 
/**
 * 32 hex digits.
 */
id: string, 
/**
 * The request's ID.
 */
request: string, 
/**
 * What the agent asks to run.
 */
title: string, detail: string | null, options: Array<ApprovalOptionView>, 
/**
 * RFC 3339.
 */
asked_at: string, };

export type ApprovalOptionView = { option_id: string, label: string, 
/**
 * The option of kind `reject_once` also takes guidance (`--guide`).
 */
kind: "allow_once" | "allow_always" | "reject_once" | "reject_always", };
