import type { LogEntry, PingReason } from "./api.gen";

const DATE_TIME: Intl.DateTimeFormatOptions = { dateStyle: "medium", timeStyle: "short" };

/** An RFC 3339 time in local time, such as "Dec 18, 2026, 1:40 PM"; the text itself when it isn't one. */
export function localTime(at: string): string {
  const date = new Date(at);
  return Number.isNaN(date.getTime()) ? at : date.toLocaleString(undefined, DATE_TIME);
}

/** A Slack `ts`, seconds since 1970 such as "1700000000.000100", in local time. */
export function slackTime(ts: string): string {
  const seconds = Number(ts);
  return Number.isFinite(seconds) ? new Date(seconds * 1000).toLocaleString(undefined, DATE_TIME) : ts;
}

const REASONS: Record<PingReason, string> = {
  mention: "Mentioned you",
  group_mention: "Mentioned a group you're in",
  keyword: "Used one of your keywords",
  thread: "Replied in a thread you follow",
  dm: "Messaged you",
  reaction: "Reacted to your message",
};

export const reasonWords = (reason: PingReason) => REASONS[reason];

const ACTIONS: Record<string, string> = {
  send: "Sent",
  skip: "Skipped",
  done: "Marked done",
  read_in_slack: "Read in Slack, so moved to Done",
  judge: "Judged the new pings",
  suggest: "Suggested a reply",
  reply: "Drafted a reply",
  redraft: "Drafted the reply again",
  edit_draft: "Saved your edit of the draft",
  request: "Ran your request",
};

/** What a log entry says Rotom did, such as "Sent", or "Send failed: <why>". */
export function entryWords(entry: LogEntry): string {
  if (entry.ok) return ACTIONS[entry.action] ?? entry.action;
  const failed = `${entry.action.charAt(0).toUpperCase()}${entry.action.slice(1).replaceAll("_", " ")} failed`;
  return entry.error ? `${failed}: ${entry.error}` : failed;
}
