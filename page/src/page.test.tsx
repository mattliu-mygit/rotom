import { fireEvent, waitFor, within } from "@testing-library/dom";
import { CallError } from "solid-ditto/plugin-page";
import { describe, expect, it } from "vitest";
import manifest from "../../prompting-time-plugin.json";
import type { LogResponse, TaskView } from "./api.gen";
import { GROUPS } from "./Digest";
import { donePing, draftedPing, entry, failedSwap, logOf, openPing, readySwap, suggestedPing, taskAnswer, tasksOf } from "./fixtures";
import { renderWithFakeHost } from "./test/host";
import appCss from "./app.css?raw";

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
    expect(buttons(openPing.row.title)).toEqual(["Open in Slack", "Done", "Skip"]);
    expect(buttons(donePing.row.title)).toEqual(["Open in Slack"]);
  });

  it("describes each row's buttons by the row's task, so a list of buttons tells them apart", async () => {
    const fake = rotom([openPing, readySwap]);
    const { container } = renderWithFakeHost({ actions: fake.actions });
    await within(container).findByText(readySwap.row.title);
    const skips = within(container).getAllByRole("button", { name: "Skip" });
    // Each Skip is described by its own row, which reads its title first.
    const rows = skips.map((skip) => document.getElementById(skip.getAttribute("aria-describedby") ?? ""));
    expect(rows.map((row) => row?.textContent?.startsWith(readySwap.row.title) ? "swap" : row?.textContent?.startsWith(openPing.row.title) ? "ping" : null)).toEqual(["swap", "ping"]);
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
    await within(container).findByRole("heading", { level: 2, name: swap.row.title });
    expect(container.textContent).toContain("→ https://github.com/o/r/pull/7");
    expect(container.textContent).toContain("→ no pull request found");
    expect(within(container).getByText("Slack said ratelimited", { selector: ".r-problem" })).toBeInTheDocument();
    expect(container.textContent).toContain("Found by a poll");
    expect(within(container).getByText(/Send failed: Slack said ratelimited/)).toBeInTheDocument();
    expect(within(container).getByRole("button", { name: "Send…" })).toBeInTheDocument();
  });

  it("keeps the same links and history rows when Rotom's files change and the task is read again", async () => {
    const fake = rotom([readySwap], logOf([]), { [readySwap.id]: [entry("send", readySwap.id, false, "Slack said ratelimited")] });
    const { host, container } = renderWithFakeHost({ actions: fake.actions, openOnReady: `/tasks/${readySwap.id}` });
    const link = (await within(container).findByText("→ https://github.com/o/r/pull/7")).closest("li");
    const history = within(container).getByText(/Send failed: Slack said ratelimited/).closest("li");
    const reads = fake.counts.task;
    host.send({ type: "changed", files: [`tasks/${readySwap.id}.json`] });
    await waitFor(() => expect(fake.counts.task).toBeGreaterThan(reads));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(within(container).getByText("→ https://github.com/o/r/pull/7").closest("li")).toBe(link);
    expect(within(container).getByText(/Send failed: Slack said ratelimited/).closest("li")).toBe(history);
  });

  it("shows a ping's text as text", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([openPing]).actions, openOnReady: `/tasks/${openPing.id}` });
    await within(container).findByRole("heading", { level: 2, name: openPing.row.title });
    expect(container.querySelector(".r-text")?.textContent).toBe(openPing.text);
    expect(container.querySelector(".r-text *")).toBeNull();
    expect(container.textContent).toContain("Mentioned you");
  });

  it("opens from a digest row and goes back", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([openPing, readySwap]).actions });
    fireEvent.click(await within(container).findByRole("button", { name: new RegExp(openPing.row.title.replace(/[()]/g, "\\$&")) }));
    await within(container).findByRole("heading", { level: 2, name: openPing.row.title });
    fireEvent.click(within(container).getByRole("button", { name: "Digest" }));
    await within(container).findByText(readySwap.row.title);
  });

  it("says why when Rotom has no such task", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([]).actions, openOnReady: "/tasks/swap-C9-9" });
    expect(await within(container).findByRole("alert")).toHaveTextContent("rotom: Rotom has no task swap-C9-9");
  });
});

describe("replies", () => {
  it("lists a suggested reply in Needs you, with Reply first, which drafts one", async () => {
    const replied: string[][] = [];
    const fake = rotom([openPing, suggestedPing, draftedPing]);
    const { container } = renderWithFakeHost({ actions: { ...fake.actions, reply: (args) => (replied.push(args), "Drafted a reply to Cy in #team; edit it on Rotom's page, or Send it.\n") } });
    await within(container).findByText(suggestedPing.row.title);
    expect(headings(container)).toEqual(["Ready to send", "Suggested replies", "Pings"]);
    const row = rowOf(container, suggestedPing.row.title);
    const reply = within(row).getByRole("button", { name: "Reply" });
    expect(within(row).queryAllByRole("button").map((button) => button.textContent).slice(1)).toEqual(["Reply", "Open in Slack", "Done", "Skip"]);
    expect(within(rowOf(container, draftedPing.row.title)).queryAllByRole("button").map((button) => button.textContent).slice(1)).toEqual(["Send…", "Redraft", "Open in Slack", "Skip"]);
    fireEvent.click(reply);
    await within(row).findByText(/Drafted a reply to Cy/);
    expect(replied).toEqual([["--item", suggestedPing.id]]);
  });

  it("edits a draft, saves it, and sends it after Prompting Time's confirmation", async () => {
    const fake = rotom([{ ...draftedPing }]);
    const calls: { action: string; args: string[] }[] = [];
    const { container } = renderWithFakeHost({
      actions: {
        ...fake.actions,
        "edit-draft": (args) => {
          calls.push({ action: "edit-draft", args });
          fake.tasks[0] = { ...fake.tasks[0], draft: args[3], row: { ...fake.tasks[0].row, detail: args[3] } };
          return "Saved the draft; Slack is unchanged.\n";
        },
        send: (args) => (calls.push({ action: "send", args }), "Replied in a DM.\n"),
      },
      confirmActions: ["send"],
      confirm: (action, args) => (calls.push({ action: `confirm ${action}`, args }), true),
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const box = (await within(container).findByRole("textbox", { name: "Draft reply" })) as HTMLTextAreaElement;
    expect(box.value).toBe(draftedPing.draft);
    // The detail offers Send… and Redraft beside the draft, not twice.
    expect(within(container).getAllByRole("button", { name: "Send…" })).toHaveLength(1);
    const save = within(container).getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();

    fireEvent.input(box, { target: { value: "- Here: <https://github.com/o/r/pull/7>, merging today" } });
    await within(container).findByText(/You have unsaved changes\./);
    await waitFor(() => expect(save).toBeEnabled());
    fireEvent.click(save);
    await within(container).findByText("Saved the draft; Slack is unchanged.");
    expect(calls).toEqual([{ action: "edit-draft", args: ["--item", draftedPing.id, "--", "- Here: <https://github.com/o/r/pull/7>, merging today"] }]);
    await waitFor(() => expect(save).toBeDisabled());
    expect(box.value).toBe("- Here: <https://github.com/o/r/pull/7>, merging today");

    fireEvent.click(within(container).getByRole("button", { name: "Send…" }));
    await within(container).findByText("Replied in a DM.");
    expect(calls.slice(1)).toEqual([
      { action: "confirm send", args: ["--item", draftedPing.id] },
      { action: "send", args: ["--item", draftedPing.id] },
    ]);
    expect(container.textContent).toContain('Send posts it as you in a DM, with the last line "sent by Rotom AI".');
  });

  it("saves an unsaved edit before Send…, and sends nothing when the save fails", async () => {
    const fake = rotom([{ ...draftedPing }]);
    const calls: string[] = [];
    let refuse = true;
    const { container } = renderWithFakeHost({
      actions: {
        ...fake.actions,
        "edit-draft": (args) => {
          calls.push(`edit-draft ${args[3]}`);
          if (refuse) throw new CallError("rotom: the draft is empty", { stage: "run", exit_code: 1, stderr: "rotom: the draft is empty\n" });
          return "Saved the draft; Slack is unchanged.\n";
        },
        send: () => (calls.push("send"), "Replied in a DM.\n"),
      },
      confirmActions: ["send"],
      confirm: () => true,
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const box = await within(container).findByRole("textbox", { name: "Draft reply" });
    fireEvent.input(box, { target: { value: "Edited" } });
    fireEvent.click(within(container).getByRole("button", { name: "Send…" }));
    await within(container).findByText("rotom: the draft is empty");
    expect(calls).toEqual(["edit-draft Edited"]);
    refuse = false;
    fireEvent.click(within(container).getByRole("button", { name: "Send…" }));
    await within(container).findByText("Replied in a DM.");
    expect(calls).toEqual(["edit-draft Edited", "edit-draft Edited", "send"]);
  });

  it("redrafts with the note typed", async () => {
    const redrafts: string[][] = [];
    const { container } = renderWithFakeHost({
      actions: { ...rotom([draftedPing]).actions, redraft: (args) => (redrafts.push(args), "Drafted a reply to Di in a DM; edit it on Rotom's page, or Send it.\n") },
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const note = await within(container).findByRole("textbox", { name: /Note for a redraft/ });
    fireEvent.input(note, { target: { value: " shorter " } });
    fireEvent.click(within(container).getByRole("button", { name: "Redraft" }));
    await within(container).findByText(/Drafted a reply to Di/);
    expect(redrafts).toEqual([["--item", draftedPing.id, "--note", "shorter"]]);
  });

  it("saves an unsaved edit before it redrafts, so the agent redrafts from it", async () => {
    const calls: string[] = [];
    const { container } = renderWithFakeHost({
      actions: {
        ...rotom([draftedPing]).actions,
        "edit-draft": (args) => (calls.push(`edit-draft ${args[3]}`), "Saved the draft; Slack is unchanged.\n"),
        redraft: () => (calls.push("redraft"), "Drafted a reply to Di in a DM; edit it on Rotom's page, or Send it.\n"),
      },
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const box = await within(container).findByRole("textbox", { name: "Draft reply" });
    fireEvent.input(box, { target: { value: "Edited" } });
    fireEvent.click(within(container).getByRole("button", { name: "Redraft" }));
    await within(container).findByText(/Drafted a reply to Di/);
    expect(calls).toEqual(["edit-draft Edited", "redraft"]);
  });

  it("saves an edit left on the task page before a digest row's Redraft", async () => {
    const calls: string[] = [];
    const { container } = renderWithFakeHost({
      actions: {
        ...rotom([draftedPing]).actions,
        "edit-draft": (args) => (calls.push(`edit-draft ${args[3]}`), "Saved the draft; Slack is unchanged.\n"),
        redraft: () => (calls.push("redraft"), "Drafted a reply to Di in a DM; edit it on Rotom's page, or Send it.\n"),
      },
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const box = await within(container).findByRole("textbox", { name: "Draft reply" });
    fireEvent.input(box, { target: { value: "My unsaved edit" } });
    fireEvent.click(within(container).getByRole("button", { name: "Digest" }));
    await within(container).findByText(draftedPing.row.title);
    fireEvent.click(within(container).getByRole("button", { name: "Redraft" }));
    await within(container).findByText(/Drafted a reply to Di/);
    expect(calls).toEqual(["edit-draft My unsaved edit", "redraft"]);
  });

  it("drops the edit once sent, and a digest row's Send skips a cleared box", async () => {
    const calls: string[] = [];
    const { container } = renderWithFakeHost({
      actions: {
        ...rotom([draftedPing]).actions,
        "edit-draft": (args) => (calls.push(`edit-draft ${args[3]}`), "Saved the draft; Slack is unchanged.\n"),
        send: () => (calls.push("send"), "Replied in a DM.\n"),
      },
      confirmActions: ["send"],
      confirm: () => true,
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const box = await within(container).findByRole("textbox", { name: "Draft reply" });
    fireEvent.input(box, { target: { value: "Edited" } });
    fireEvent.click(within(container).getByRole("button", { name: "Send…" }));
    await within(container).findByText("Replied in a DM.");
    expect(calls).toEqual(["edit-draft Edited", "send"]);

    // The same DM's next draft isn't overwritten by the sent edit, and a cleared box isn't saved.
    fireEvent.click(within(container).getByRole("button", { name: "Digest" }));
    await within(container).findByText(draftedPing.row.title);
    fireEvent.click(within(container).getByRole("button", { name: "Send…" }));
    await waitFor(() => expect(calls).toEqual(["edit-draft Edited", "send", "send"]));
    fireEvent.click(within(container).getByRole("button", { name: new RegExp(draftedPing.row.title.replace(/[()]/g, "\\$&")) }));
    fireEvent.input(await within(container).findByRole("textbox", { name: "Draft reply" }), { target: { value: "  " } });
    fireEvent.click(within(container).getByRole("button", { name: "Digest" }));
    await within(container).findByText(draftedPing.row.title);
    fireEvent.click(within(container).getByRole("button", { name: "Send…" }));
    await waitFor(() => expect(calls).toEqual(["edit-draft Edited", "send", "send", "send"]));
  });

  it("drops a saved edit once the draft is redrafted another way, so Send doesn't write it back", async () => {
    const fake = rotom([{ ...draftedPing }]);
    const calls: string[] = [];
    const { host, container } = renderWithFakeHost({
      actions: {
        ...fake.actions,
        "edit-draft": (args) => {
          calls.push(`edit-draft ${args[3]}`);
          fake.tasks[0] = { ...fake.tasks[0], draft: args[3] };
          return "Saved the draft; Slack is unchanged.\n";
        },
        send: () => (calls.push("send"), "Replied in a DM.\n"),
      },
      confirmActions: ["send"],
      confirm: () => true,
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const box = (await within(container).findByRole("textbox", { name: "Draft reply" })) as HTMLTextAreaElement;
    fireEvent.input(box, { target: { value: "My saved edit" } });
    fireEvent.click(await within(container).findByRole("button", { name: "Save" }));
    await within(container).findByText("Saved the draft; Slack is unchanged.");

    // A Redraft from Prompting Time's row writes a new draft; the page reads it.
    fake.tasks[0] = { ...fake.tasks[0], draft: "The agent's new draft" };
    host.send({ type: "changed", files: [`tasks/${draftedPing.id}.json`] });
    await waitFor(() => expect(box.value).toBe("The agent's new draft"));
    expect(container.textContent).not.toContain("You have unsaved changes");
    fireEvent.click(within(container).getByRole("button", { name: "Send…" }));
    await waitFor(() => expect(calls).toEqual(["edit-draft My saved edit", "send"]));
  });

  it("redrafts from the saved draft when the draft box is cleared, without saving the blank", async () => {
    const calls: string[] = [];
    const { container } = renderWithFakeHost({
      actions: {
        ...rotom([draftedPing]).actions,
        "edit-draft": (args) => {
          calls.push(`edit-draft ${args[3]}`);
          throw new CallError("rotom: the draft is empty", { stage: "run", exit_code: 1, stderr: "rotom: the draft is empty\n" });
        },
        redraft: () => (calls.push("redraft"), "Drafted a reply to Di in a DM; edit it on Rotom's page, or Send it.\n"),
      },
      openOnReady: `/tasks/${draftedPing.id}`,
    });
    const box = await within(container).findByRole("textbox", { name: "Draft reply" });
    fireEvent.input(box, { target: { value: "  " } });
    fireEvent.click(within(container).getByRole("button", { name: "Redraft" }));
    await within(container).findByText(/Drafted a reply to Di/);
    expect(calls).toEqual(["redraft"]);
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
    await within(container).findByRole("heading", { level: 2, name: readySwap.row.title });
  });

  it("opens from its tab", async () => {
    const { container } = renderWithFakeHost({ actions: rotom([readySwap], logOf([])).actions });
    await within(container).findByText(readySwap.row.title);
    fireEvent.click(within(container).getByRole("tab", { name: "Log" }));
    await within(container).findByText("Rotom hasn't acted on anything yet.");
  });

  it("sets entries further apart than an entry's own lines, so a wrapped title stays with its time", () => {
    const style = document.createElement("style");
    style.textContent = appCss;
    document.head.append(style);
    const list = document.createElement("ol");
    list.className = "r-history r-log";
    const item = document.createElement("li");
    list.append(item);
    document.body.append(list);
    try {
      // jsdom leaves Ditto's variables unresolved, so the rule that wins shows by its variable.
      expect(getComputedStyle(list).gap).toBe("var(--s-space-12)");
      expect(getComputedStyle(item).rowGap).toBe("var(--s-space-4)");
    } finally {
      style.remove();
      list.remove();
    }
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

describe("the page's colors", () => {
  it("draws a failed outcome in the error color, a request's and a row's alike", () => {
    const style = document.createElement("style");
    style.textContent = appCss;
    document.head.append(style);
    const outcome = document.createElement("p");
    outcome.className = "r-outcome";
    outcome.setAttribute("data-failed", "");
    const note = document.createElement("p");
    note.className = "r-outcome";
    document.body.append(outcome, note);
    try {
      // jsdom leaves Ditto's variables unresolved, so the rule that wins shows by its variable.
      expect(getComputedStyle(outcome).color).toBe("var(--s-error)");
      expect(getComputedStyle(note).color).toBe("var(--s-text-secondary)");
    } finally {
      style.remove();
      outcome.remove();
      note.remove();
    }
  });
});
