import { fireEvent, waitFor, within } from "@testing-library/dom";
import { CallError } from "solid-ditto/plugin-page";
import { describe, expect, it } from "vitest";
import manifest from "../../prompting-time-plugin.json";
import type { LogResponse, TaskView } from "./api.gen";
import { GROUPS } from "./Digest";
import { donePing, entry, failedSwap, logOf, openPing, readySwap, taskAnswer, tasksOf } from "./fixtures";
import { renderWithFakeHost } from "./test/host";

/** The fake Rotom's read actions over `tasks`, counting each call by action. */
function rotom(tasks: TaskView[], log: LogResponse = logOf([]), history: Record<string, ReturnType<typeof entry>[]> = {}) {
  const counts: Record<string, number> = {};
  const count = (action: string) => (counts[action] = (counts[action] ?? 0) + 1);
  const actions = {
    tasks: () => (count("tasks"), tasksOf(...tasks)),
    log: () => (count("log"), log),
    task: (args: string[]) => {
      count("task");
      const task = tasks.find((shown) => shown.id === args[1]);
      if (!task) throw new CallError(`Rotom has no task ${args[1]}`, { stage: "run", exit_code: 1, stderr: `rotom: Rotom has no task ${args[1]}\n` });
      return taskAnswer(task, history[task.id] ?? []);
    },
  };
  return { tasks, counts, actions };
}

const headings = (container: HTMLElement) => within(container).queryAllByRole("heading", { level: 2 }).map((heading) => heading.textContent?.replace(/\s*\d+$/, ""));

const rowOf = (container: HTMLElement, title: string) => within(container).getByRole("button", { name: new RegExp(title.replace(/[()]/g, "\\$&")) }).closest("li")!;

describe("the digest", () => {
  it("groups every task as the sidebar does, each row with its actions", async () => {
    const fake = rotom([openPing, readySwap, donePing, failedSwap]);
    const { container } = renderWithFakeHost({ actions: fake.actions });
    await within(container).findByText(readySwap.row.title);
    expect(headings(container)).toEqual(["Ready to send", "Failed", "Pings", "Done"]);

    const buttons = (title: string) => within(rowOf(container, title)).queryAllByRole("button").map((button) => button.textContent).slice(1);
    expect(buttons(readySwap.row.title)).toEqual(["Send…", "Skip"]);
    expect(buttons(failedSwap.row.title)).toEqual(["Skip"]);
    expect(buttons(openPing.row.title)).toEqual(["Open", "Done", "Skip"]);
    expect(buttons(donePing.row.title)).toEqual(["Open"]);
  });

  it("lists the groups the manifest declares, in its order", () => {
    const declared = [...manifest.status.groups].sort((a, b) => a.order - b.order).map(({ id, title }) => ({ id, title }));
    expect(GROUPS).toEqual(declared);
  });

  it("shows a ping's text as text, never as markup", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([openPing]).actions });
    await within(container).findByText(openPing.row.title);
    expect(container.querySelector("b, img")).toBeNull();
    expect(container.textContent).toContain("<b>can you look</b> at this?");
  });

  it("reads again when Prompting Time says Rotom's files changed", async () => {
    const fake = rotom([readySwap]);
    const { host, container } = renderWithFakeHost({ actions: fake.actions });
    await within(container).findByText(readySwap.row.title);
    const before = fake.counts.tasks;
    fake.tasks.push(openPing);
    host.send({ type: "changed", files: ["tasks/ping-C1-1700000000-000100.json"] });
    await within(container).findByText(openPing.row.title);
    expect(fake.counts.tasks).toBe(before + 1);
    expect(headings(container)).toEqual(["Ready to send", "Pings"]);
  });
});

describe("row actions", () => {
  it("Send calls send for the task once Prompting Time's confirmation is confirmed, then reads again", async () => {
    const fake = rotom([readySwap]);
    const sent: string[][] = [];
    const confirmed: string[][] = [];
    const { host, container } = renderWithFakeHost({
      actions: { ...fake.actions, send: (args) => (sent.push(args), "Edited your message in a DM.\n") },
      confirmActions: ["send"],
      confirm: (_action, args) => (confirmed.push(args), true),
    });
    await within(container).findByText(readySwap.row.title);
    const before = fake.counts.tasks;
    fireEvent.click(within(rowOf(container, readySwap.row.title)).getByRole("button", { name: "Send…" }));
    await within(container).findByText("Edited your message in a DM.");
    expect(confirmed).toEqual([["--item", readySwap.id]]);
    expect(sent).toEqual([["--item", readySwap.id]]);
    expect(host.calls.some((call) => call.type === "call" && call.action === "send" && call.args.includes("--print"))).toBe(false);
    await waitFor(() => expect(fake.counts.tasks).toBe(before + 1));
  });

  it("Send shows the cancelled state when the confirmation is cancelled, and sends nothing", async () => {
    const fake = rotom([readySwap]);
    const sent: string[][] = [];
    const { container } = renderWithFakeHost({
      actions: { ...fake.actions, send: (args) => (sent.push(args), "sent") },
      confirmActions: ["send"],
      confirm: () => false,
    });
    await within(container).findByText(readySwap.row.title);
    const row = rowOf(container, readySwap.row.title);
    fireEvent.click(within(row).getByRole("button", { name: "Send…" }));
    const status = await within(row).findByText("You cancelled the confirmation; nothing was sent.");
    expect(status).toHaveAttribute("role", "status");
    expect(status).not.toHaveAttribute("data-failed");
    expect(sent).toEqual([]);
    expect(within(row).getByRole("button", { name: "Send…" })).toBeEnabled();
  });

  it("shows Rotom's reason when an action fails", async () => {
    const reason = "rotom: task ping-C1-1700000000-000100 is already done";
    const fake = rotom([openPing]);
    const { container } = renderWithFakeHost({
      actions: { ...fake.actions, done: () => { throw new CallError(reason, { stage: "run", exit_code: 1, stderr: `${reason}\n` }); } },
    });
    await within(container).findByText(openPing.row.title);
    const row = rowOf(container, openPing.row.title);
    fireEvent.click(within(row).getByRole("button", { name: "Done" }));
    expect(await within(row).findByText(reason)).toHaveAttribute("data-failed");
  });
});

describe("a task's page", () => {
  it("opens from the route Prompting Time sends, with the message, links, problem, and history", async () => {
    const swap = { ...readySwap, problem: "Slack said ratelimited" };
    const fake = rotom([swap], logOf([]), { [swap.id]: [entry("send", swap.id, false, "Slack said ratelimited")] });
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: `/tasks/${swap.id}` });
    await within(container).findByRole("heading", { level: 1, name: swap.row.title });
    expect(container.textContent).toContain("→ https://github.com/o/r/pull/7");
    expect(container.textContent).toContain("→ no pull request found");
    expect(within(container).getByText("Slack said ratelimited", { selector: ".r-problem" })).toBeInTheDocument();
    expect(container.textContent).toContain("Found by a poll");
    expect(within(container).getByText(/Send failed: Slack said ratelimited/)).toBeInTheDocument();
    expect(within(container).getByRole("button", { name: "Send…" })).toBeInTheDocument();
  });

  it("shows a ping's text as text", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([openPing]).actions, openOnReady: `/tasks/${openPing.id}` });
    await within(container).findByRole("heading", { level: 1, name: openPing.row.title });
    expect(container.querySelector(".r-text")?.textContent).toBe(openPing.text);
    expect(container.querySelector(".r-text *")).toBeNull();
    expect(container.textContent).toContain("Mentioned you");
  });

  it("opens from a digest row and goes back", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([openPing, readySwap]).actions });
    fireEvent.click(await within(container).findByRole("button", { name: new RegExp(openPing.row.title.replace(/[()]/g, "\\$&")) }));
    await within(container).findByRole("heading", { level: 1, name: openPing.row.title });
    fireEvent.click(within(container).getByRole("button", { name: "Digest" }));
    await within(container).findByText(readySwap.row.title);
  });

  it("says why when Rotom has no such task", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([]).actions, openOnReady: "/tasks/swap-C9-9" });
    expect(await within(container).findByRole("alert")).toHaveTextContent("rotom: Rotom has no task swap-C9-9");
  });
});

describe("the log", () => {
  it("lists what Rotom did, newest first, with each task's title, and says when it holds more", async () => {
    const log = logOf([entry("send", readySwap.id, true, null, "2026-12-18T12:00:00Z"), entry("read_in_slack", "ping-gone", true, null, "2026-12-18T11:00:00Z")], 501);
    const { container } = renderWithFakeHost({ actions: rotom([readySwap], log).actions, openOnReady: "/log" });
    await within(container).findByText("Sent");
    expect(within(container).getByRole("tab", { name: "Log" })).toHaveAttribute("aria-selected", "true");
    expect(container.textContent).toContain("The newest 2 of 501 actions");
    expect(within(container).getByText("Read in Slack, so moved to Done")).toBeInTheDocument();
    expect(within(container).getByRole("button", { name: "ping-gone" })).toBeInTheDocument();
    fireEvent.click(within(container).getByRole("button", { name: readySwap.row.title }));
    await within(container).findByRole("heading", { level: 1, name: readySwap.row.title });
  });

  it("opens from its tab", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([readySwap], logOf([])).actions });
    await within(container).findByText(readySwap.row.title);
    fireEvent.click(within(container).getByRole("tab", { name: "Log" }));
    await within(container).findByText("Rotom hasn't acted on anything yet.");
  });
});

it("follows Prompting Time's light and dark", async () => {
  const { host, container } = renderWithFakeHost({ actions: rotom([]).actions });
  await within(container).findByText(/Nothing yet/);
  host.send({ type: "theme", mode: "dark" });
  await waitFor(() => expect(document.documentElement).toHaveAttribute("data-theme", "dark"));
  host.send({ type: "theme", mode: "light" });
  await waitFor(() => expect(document.documentElement).toHaveAttribute("data-theme", "light"));
});
