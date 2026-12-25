import { fireEvent, waitFor, within } from "@testing-library/dom";
import { describe, expect, it } from "vitest";
import type { ChatItem } from "solid-ditto/chat";
import type { RequestResponse } from "./api.gen";
import { donePing, logOf, openPing, REQUEST_ID, requestAnswer, tasksOf } from "./fixtures";
import { CHAT_WINDOW, mergeRequest, readsFor } from "./store";
import { renderWithFakeHost } from "./test/host";

const message = (seq: number, text = `message ${seq}`): ChatItem => ({ kind: "user", id: `u${seq}`, text, at: seq });
const texts = (request: RequestResponse | null) => (request?.chat?.items ?? []).map((item) => (item.kind === "user" ? item.text : item.id));

/** The request-view answer holding `items` from seq `first` of a chat of `total`. */
const windowOf = (items: ChatItem[], first: number, total: number, id = REQUEST_ID) =>
  requestAnswer({ items, first_seq: first, has_older: first > 0, has_newer: first + items.length < total, total, status: "idle" }, { id, state: "done" });

describe("readsFor", () => {
  it("reads again only what the files changed affect", () => {
    expect(readsFor(["tasks/ping-C1-1.json"])).toEqual({ tasks: true, log: false, request: false });
    expect(readsFor(["log.jsonl"])).toEqual({ tasks: false, log: true, request: false });
    expect(readsFor([`chats/${REQUEST_ID}/items.jsonl`, "request-chats"])).toEqual({ tasks: false, log: false, request: true });
    // How Rotom polls comes with the tasks, for the header.
    expect(readsFor(["next-poll", "last-poll", "paused", "run.lock/pid"])).toEqual({ tasks: true, log: false, request: false });
    // The poll's cursor, the other locks, and Cua's files change nothing the page shows.
    expect(readsFor(["poll-now", "slack-cursor", "request.lock", "cua-request.pid", "requests/answer-1.json"])).toEqual({ tasks: false, log: false, request: false });
    // Any other file, or an unknown change, reads everything.
    expect(readsFor(["settings.toml"])).toEqual({ tasks: true, log: true, request: true });
    expect(readsFor(null)).toEqual({ tasks: true, log: true, request: true });
  });
});

describe("mergeRequest", () => {
  it("puts a window's items in by seq, the read's replacing the held, and an older window in front", () => {
    const held = windowOf([message(2), message(3)], 2, 4);
    expect(texts(mergeRequest(held, windowOf([message(3, "edited"), message(4)], 3, 5)))).toEqual(["message 2", "edited", "message 4"]);
    const merged = mergeRequest(held, windowOf([message(0), message(1)], 0, 4), true);
    expect(texts(merged)).toEqual(["message 0", "message 1", "message 2", "message 3"]);
    expect(merged.chat).toMatchObject({ first_seq: 0, has_older: false, has_newer: false, total: 4 });
  });

  it("takes the read alone for another request or a window that doesn't meet the items held", () => {
    const held = windowOf([message(0)], 0, 1);
    const other = windowOf([message(0)], 0, 1, "f".repeat(32));
    expect(mergeRequest(held, other)).toBe(other);
    const far = windowOf([message(5)], 5, 6);
    expect(mergeRequest(held, far)).toBe(far);
  });
});

/** A fake Rotom with a request of `count` chat items, whose request-view reads windows of it as
 * eevee-chat does, counting each read action and keeping request-view's arguments. */
function rotom(count: number) {
  const fake = { items: Array.from({ length: count }, (_, seq) => message(seq)), views: [] as string[][], calls: {} as Record<string, number>, tasks: tasksOf(openPing, donePing) };
  const counted = (action: string, answer: (args: string[]) => unknown) => (args: string[]) => ((fake.calls[action] = (fake.calls[action] ?? 0) + 1), answer(args));
  const arg = (args: string[], name: string) => (args.includes(name) ? Number(args[args.indexOf(name) + 1]) : null);
  const actions = {
    tasks: counted("tasks", () => fake.tasks),
    log: counted("log", () => logOf([])),
    "request-list": () => ({ chats: [], next: null }),
    "request-choices": (args: string[]) => ({ ai: args.at(-1), families: [], fetchedAt: "2026-12-24T09:30:00Z", stale: false }),
    "request-view": counted("request-view", (args) => {
      fake.views.push(args);
      const total = fake.items.length;
      const end = Math.min(arg(args, "--before") ?? total, total);
      const first = Math.max(0, end - (arg(args, "--limit") ?? total));
      const read = windowOf(fake.items.slice(first, end), first, total);
      // An older window's state, which a Rotom before request-view read the newest items for it
      // said as its own window's; the page keeps the newest window's.
      return args.includes("--before") ? { ...read, request: { ...read.request!, state: "stopped" as const } } : read;
    }),
  };
  return { fake, actions };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 30));

describe("the page's reads", () => {
  it("reads a request's newest window, older items as asked, and both again on a change, keeping what didn't change", async () => {
    const { fake, actions } = rotom(200);
    const { host, container, store } = renderWithFakeHost({ actions, openOnReady: "/request" });
    await waitFor(() => expect(store.state.request?.chat?.first_seq).toBe(200 - CHAT_WINDOW));
    await within(container).findByText("message 199");
    expect(within(container).queryByText("message 0")).toBeNull();
    expect(store.hasOlder()).toBe(true);

    await store.loadOlder();
    expect(fake.views.at(-1)).toEqual(["--id", REQUEST_ID, "--before", "120", "--limit", String(CHAT_WINDOW)]);
    expect(store.state.request?.chat).toMatchObject({ first_seq: 40, has_older: true, total: 200 });
    const unchanged = store.state.request!.chat!.items[110];

    fake.items[50] = message(50, "edited");
    fake.items.push(message(200));
    fake.views.length = 0;
    host.send({ type: "changed", files: [`chats/${REQUEST_ID}/items.jsonl`] });
    await waitFor(() => expect(store.state.request?.chat?.total).toBe(201));
    await waitFor(() => expect(store.state.request!.chat!.items[10]).toMatchObject({ text: "edited" }));
    expect(fake.views).toEqual([
      ["--limit", String(CHAT_WINDOW)],
      ["--id", REQUEST_ID, "--before", "121", "--limit", "81"],
    ]);
    expect(store.state.request!.chat!.items).toHaveLength(161);
    expect(store.state.request!.chat!.items[110]).toBe(unchanged);
    expect(store.state.request?.request?.state).toBe("done");
  });

  it("reads the items before the oldest shown when the reader asks AgentChat for older messages, and shows them", async () => {
    const { fake, actions } = rotom(200);
    const { container } = renderWithFakeHost({ actions, openOnReady: "/request" });
    const page = within(container);
    await page.findByText("message 199");
    expect(page.queryByText("message 119")).toBeNull();

    fireEvent.click(await page.findByRole("button", { name: "Show older messages" }));
    await page.findByText("message 119");
    expect(fake.views.at(-1)).toEqual(["--id", REQUEST_ID, "--before", "120", "--limit", String(CHAT_WINDOW)]);
    expect(page.getByText("message 40")).toBeInTheDocument();
    expect(page.queryByText("message 39")).toBeNull();
  });

  it("reads nothing for the poll's cursor, the tasks alone for the poll's schedule and a task's file, and keeps the tasks that didn't change", async () => {
    const { fake, actions } = rotom(1);
    const { host, store } = renderWithFakeHost({ actions });
    await waitFor(() => expect(store.state.tasks).not.toBeNull());
    await settle();
    let before = { ...fake.calls };
    host.send({ type: "changed", files: ["slack-cursor", "poll-now"] });
    await settle();
    expect(fake.calls).toEqual(before);
    // The header's poll state comes with the tasks.
    host.send({ type: "changed", files: ["last-poll", "next-poll"] });
    await settle();
    expect(fake.calls).toEqual({ ...before, tasks: before.tasks + 1 });
    before = { ...fake.calls };

    const kept = store.state.tasks!.tasks[1];
    fake.tasks = tasksOf({ ...openPing, row: { ...openPing.row, title: "A newer message" } }, donePing);
    host.send({ type: "changed", files: [`tasks/${openPing.id}.json`] });
    await waitFor(() => expect(store.state.tasks!.tasks[0].row.title).toBe("A newer message"));
    await settle();
    expect(fake.calls).toEqual({ ...before, tasks: before.tasks + 1 });
    expect(store.state.tasks!.tasks[1]).toBe(kept);
  });

  it("reads once more, not once per notice, for change notices that come while a read runs", async () => {
    const { fake, actions } = rotom(1);
    const { host, store } = renderWithFakeHost({ actions });
    await waitFor(() => expect(store.state.tasks).not.toBeNull());
    await settle();
    const before = fake.calls.tasks;
    for (let i = 0; i < 5; i++) host.send({ type: "changed", files: [`tasks/${openPing.id}.json`] });
    await settle();
    expect(fake.calls.tasks - before).toBe(2);
  });
});
