import type { LogEntry, PingReason } from "./api.gen";

const DATE_TIME: Intl.DateTimeFormatOptions = { dateStyle: "medium", timeStyle: "short" };

/** A Slack `ts`, seconds since 1970 such as "1700000000.000100", in local time. */
export function slackTime(ts: string): string {
  const seconds = Number(ts);
  return Number.isFinite(seconds) ? new Date(seconds * 1000).toLocaleString(undefined, DATE_TIME) : ts;
}

/** An RFC 3339 time in local time: its clock time when it falls today, such as "1:40 PM", else
 * with its date, such as "Dec 18, 1:40 PM". An unreadable time comes back as it is. */
export function clockTime(at: string, now = new Date()): string {
  const time = new Date(at);
  if (Number.isNaN(time.getTime())) return at;
  const today = time.toDateString() === now.toDateString();
  return time.toLocaleString(undefined, today ? { hour: "numeric", minute: "2-digit" } : { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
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

/** A log entry's key in a list, so a list read again keeps its rows: the log has no ids, and an
 * entry is its time, action, and task. */
export const entryKey = (entry: LogEntry) => `${entry.at} ${entry.action} ${entry.task ?? ""}`;

/** What a log entry says Rotom did, such as "Sent", or "Send failed: <why>". */
export function entryWords(entry: LogEntry): string {
  if (entry.ok) return ACTIONS[entry.action] ?? entry.action;
  const failed = `${entry.action.charAt(0).toUpperCase()}${entry.action.slice(1).replaceAll("_", " ")} failed`;
  return entry.error ? `${failed}: ${entry.error}` : failed;
}
