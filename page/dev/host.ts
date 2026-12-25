import { createFakeHost } from "solid-ditto/plugin-page";
import type { ChatItem } from "solid-ditto/chat";
import type { PollView } from "../src/api.gen";
import { draftedPing, entry, failedSwap, logOf, openPing, pollingAs, readySwap, requestAnswer, suggestedPing, workingItems } from "../src/fixtures";

// Shows the page as Prompting Time will: in an iframe sandboxed to scripts only, so the page talks
// to this window through postMessage alone, here with a fake host that answers from the fixtures.
// ?route=/request (or /log, /tasks/<id>) opens that view; ?theme=dark or ?theme=light sets the
// theme; ?long=1 gives the request a long conversation ending in an approval; ?state=empty shows
// no request yet; ?poll=paused, ?poll=stopped, or ?poll=failed sets how Rotom polls. Nothing here
// is real data.
const frame = document.createElement("iframe");
frame.title = "Rotom";
frame.sandbox.add("allow-scripts");
frame.src = `/index.html${location.search}`;
document.body.append(frame);

const params = new URLSearchParams(location.search);
const theme = params.get("theme");
const route = params.get("route");

/** A long conversation: many back-and-forths, then the agent's call waiting on Matt. */
function longItems(): ChatItem[] {
  const items: ChatItem[] = [];
  for (let turn = 0; turn < 30; turn++) {
    items.push({ kind: "user", id: `u${turn}`, text: `Step ${turn + 1}: open the next ping's Devin session and tell me its pull request.`, at: 1797675300000 + turn * 60000 });
    items.push({ kind: "assistant", id: `a${turn}`, text: `Session ${turn + 1} opened pull request ${turn + 7} in o/r. It changes the build script and adds a test.`, streaming: false });
  }
  return [...items, ...workingItems.slice(1)];
}

const request = params.get("state") === "empty" ? { format: 1, request: null, chat: null, running: null, next: { ai: "claude" } } : requestAnswer({ status: "needs_you", items: params.get("long") ? longItems() : workingItems });

const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const pollParam = params.get("poll");
let poll: Partial<PollView> = {
  running: pollParam !== "stopped",
  paused: pollParam === "paused",
  next_at: minutesAgo(-6),
  last: pollParam === "failed" ? { at: minutesAgo(4), trigger: "schedule", added: null, error: "Slack said invalid_auth: copy a new session into the Keychain" } : { at: minutesAgo(4), trigger: "schedule", added: 2, error: null },
};

const actions: Record<string, (args: string[]) => unknown> = {
  tasks: () => pollingAs(poll, readySwap, failedSwap, suggestedPing, draftedPing, openPing),
  round: () => ((poll = { ...poll, last: { at: new Date().toISOString(), trigger: "round", added: 0, error: null } }), "Rotom is polling now.\n"),
  pause: () => ((poll = { ...poll, paused: true }), ""),
  resume: () => ((poll = { ...poll, paused: false }), ""),
  log: () => logOf([entry("send", readySwap.id), entry("redraft", draftedPing.id, false, "the AI didn't answer in time")]),
  task: (args) => ({ format: 1, task: [readySwap, failedSwap, suggestedPing, draftedPing, openPing].find((task) => task.id === args[1]) ?? null, history: [] }),
  "request-view": () => request,
  "request-list": () => ({ chats: [], next: null }),
  "request-choices": (args) => ({ ai: args.at(-1), fetchedAt: "2026-12-24T09:30:00Z", stale: false, families: [{ id: "opus", label: "Opus", options: [{ model: "opus", label: "Opus", effort: null, fast: false, window: null }] }] }),
  "request-choose": (args) => JSON.parse(args[0]),
};
const host = createFakeHost({ confirm: (action, args) => window.confirm(`Run ${action} ${args.join(" ")}?`), confirmActions: ["send", "request-answer"], actions });
host.listen((message) => frame.contentWindow?.postMessage(message, "*"));
let opened = false;
window.addEventListener("message", (event) => {
  if (event.source !== frame.contentWindow) return;
  host.post(event.data);
  if (theme === "dark" || theme === "light") host.send({ type: "theme", mode: theme });
  if (route && !opened) {
    opened = true;
    host.send({ type: "open", route });
  }
});
