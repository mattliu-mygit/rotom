import type { AgentRequest, ApprovalView, LogEntry, LogResponse, RequestEvent, RequestResponse, TaskResponse, TasksResponse, TaskView } from "./api.gen";

/** A task as `tasks` prints it, with its row. */
export function taskView(task: Partial<TaskView> & Pick<TaskView, "id" | "row">): TaskView {
  return {
    kind: "ping",
    state: "open",
    channel: "C1",
    channel_label: "#team",
    ts: "1700000000.000100",
    thread_ts: null,
    permalink: "https://example.slack.com/archives/C1/p1700000000000100",
    links: [],
    reason: null,
    from: null,
    text: null,
    reaction: null,
    problem: null,
    closed: null,
    suggestion: null,
    draft: null,
    reply_ts: null,
    created_at: "2026-12-18T10:00:00Z",
    updated_at: "2026-12-18T10:00:00Z",
    ...task,
  };
}

export const readySwap = taskView({
  id: "swap-C2-1700000100-000200",
  kind: "link_swap",
  state: "ready",
  channel: "C2",
  channel_label: "a DM",
  links: [
    { url: "https://app.devin.ai/sessions/abc", session: "abc", prs: ["https://github.com/o/r/pull/7"] },
    { url: "https://app.devin.ai/sessions/def", session: "def", prs: [] },
  ],
  row: { group: "ready", title: "Swap 2 Devin links in your message in a DM (1:40 PM)", detail: "https://app.devin.ai/sessions/abc → https://github.com/o/r/pull/7", dot: "attention", actions: ["send", "skip"] },
});

export const failedSwap = taskView({
  id: "swap-C3-1700000200-000300",
  kind: "link_swap",
  state: "failed",
  problem: "Devin has no pull request for session ghi yet",
  row: { group: "failed", title: "Can't swap 1 Devin link in your message in #infra (1:45 PM)", detail: "Devin has no pull request for session ghi yet", dot: "error", actions: ["skip"] },
});

/** A ping whose text holds markup, which the page must show as text. */
export const openPing = taskView({
  id: "ping-C1-1700000000-000100",
  reason: "mention",
  from: "Ana",
  text: '<img src="x" onerror="alert(1)"> <b>can you look</b> at this?',
  row: { group: "pings", title: "Ana mentioned you in #team (1:30 PM)", detail: "<b>can you look</b> at this?", dot: "idle", actions: ["open", "done", "skip"] },
});

export const donePing = taskView({
  id: "thread-C1-1700000000-000050",
  reason: "thread",
  state: "done",
  from: "Bo",
  closed: "read_in_slack",
  row: { group: "done", title: "Bo replied in a thread you follow in #team (1:00 PM)", detail: null, dot: "success", actions: ["open"] },
});

/** A ping the judge suggests replying to. */
export const suggestedPing = taskView({
  id: "ping-C1-1700000300-000400",
  reason: "mention",
  from: "Cy",
  text: "can you send the PR?",
  suggestion: { action: "reply", why: "Cy asks for the PR." },
  row: { group: "suggested", title: "Cy mentioned you in #team (1:50 PM)", detail: "Suggested: Cy asks for the PR.\ncan you send the PR?", dot: "attention", actions: ["reply", "open", "done", "skip"] },
});

/** A DM whose drafted reply waits to be edited and sent. */
export const draftedPing = taskView({
  id: "dm-D1",
  state: "ready",
  channel: "D1",
  channel_label: "a DM",
  reason: "dm",
  from: "Di",
  text: "where's the PR?",
  draft: "It's <https://github.com/o/r/pull/7>",
  row: { group: "ready", title: "Reply to Di in a DM (2:00 PM)", detail: "It's <https://github.com/o/r/pull/7>", dot: "attention", actions: ["send", "redraft", "open", "skip"] },
});

export const tasksOf = (...tasks: TaskView[]): TasksResponse => ({ format: 1, tasks });

export const entry = (action: string, task: string | null, ok = true, error: string | null = null, at = "2026-12-18T11:00:00Z"): LogEntry => ({ at, action, task, ok, error });

export const logOf = (entries: LogEntry[], total = entries.length): LogResponse => ({ format: 1, entries, total });

export const taskAnswer = (task: TaskView, history: LogEntry[] = []): TaskResponse => ({ format: 1, task, history });

/** A request whose agent works and waits on an approval, as `request-view` prints it. */
export function requestAnswer(request: Partial<AgentRequest> = {}, events: RequestEvent[] = [], approvals: ApprovalView[] = [], running: string | null = null): RequestResponse {
  const shown: AgentRequest = {
    id: "request-20261219-101500-1a2b3c",
    text: "Open the Devin session in my last ping and tell me its PR",
    ai: "Claude Code",
    state: "running",
    created_at: "2026-12-19T10:15:00Z",
    updated_at: "2026-12-19T10:15:00Z",
    ended_at: null,
    error: null,
    answer: null,
    ...request,
  };
  return { format: 1, request: shown, events, approvals, running, requests: [shown] };
}

export const APPROVAL_ID = "0123456789abcdef0123456789abcdef";

export const workingEvents: RequestEvent[] = [
  { type: "asked", at: "2026-12-19T10:15:00Z", text: "Open the Devin session in my last ping and tell me its PR" },
  { type: "note", at: "2026-12-19T10:15:01Z", text: "Started Cua Driver for Chrome and Slack" },
  { type: "step", at: "2026-12-19T10:15:02Z", id: "toolu-1", title: "mcp__cua__get_window_state", status: "running", detail: null },
  { type: "message", at: "2026-12-19T10:15:03Z", id: "msg-1", text: 'The page says <img src="x" onerror="alert(1)"> <b>PR 7</b>' },
  { type: "step", at: "2026-12-19T10:15:04Z", id: "toolu-1", title: "mcp__cua__get_window_state", status: "completed", detail: null },
  { type: "approval", at: "2026-12-19T10:15:05Z", id: APPROVAL_ID, title: "gh pr view 7", detail: null },
];

export const waitingApproval: ApprovalView = {
  id: APPROVAL_ID,
  request: "request-20261219-101500-1a2b3c",
  title: "gh pr view 7",
  detail: null,
  options: [
    { option_id: "allow", label: "Allow", kind: "allow_once" },
    { option_id: "deny", label: "Deny", kind: "reject_once" },
  ],
  asked_at: "2026-12-19T10:15:05Z",
};
