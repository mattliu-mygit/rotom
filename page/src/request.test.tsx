import { fireEvent, waitFor, within } from "@testing-library/dom";
import { describe, expect, it } from "vitest";
import type { RequestResponse } from "./api.gen";
import { APPROVAL_ID, requestAnswer, waitingApproval, workingEvents } from "./fixtures";
import { renderWithFakeHost } from "./test/host";

const REQUEST_ID = "request-20261219-101500-1a2b3c";

/** A fake Rotom whose `request-view` prints `view()`, recording each call's arguments by action. */
function rotom(view: () => RequestResponse) {
  const calls: Record<string, string[][]> = {};
  const record = (action: string, args: string[]) => (calls[action] ??= []).push(args);
  const actions: Record<string, (args: string[]) => unknown> = {
    tasks: () => ({ format: 1, tasks: [] }),
    log: () => ({ format: 1, entries: [], total: 0 }),
    "request-view": (args) => (record("request-view", args), view()),
  };
  return { calls, actions };
}

describe("the Request tab", () => {
  it("opens from its tab, and from a request's row with its ID", async () => {
    const fake = rotom(() => requestAnswer());
    const { container, host } = renderWithFakeHost({ actions: fake.actions });
    fireEvent.click(await within(container).findByRole("tab", { name: "Request" }));
    await within(container).findByRole("heading", { level: 1, name: "Ask Rotom's agent" });
    expect(fake.calls["request-view"].at(-1)).toEqual([]);
    host.send({ type: "open", route: `/request/${REQUEST_ID}` });
    await waitFor(() => expect(fake.calls["request-view"].at(-1)).toEqual(["--id", REQUEST_ID]));
  });

  it("shows the conversation as text, each step once with its latest status", async () => {
    const fake = rotom(() => requestAnswer({}, workingEvents, [waitingApproval], REQUEST_ID));
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    await within(container).findByText("Open the Devin session in my last ping and tell me its PR", { selector: "p" });
    expect(container.textContent).toContain('The page says <img src="x" onerror="alert(1)"> <b>PR 7</b>');
    expect(container.querySelector(".r-chat img, .r-chat b")).toBeNull();
    expect(within(container).getAllByText("mcp__cua__get_window_state")).toHaveLength(1);
    expect(within(container).getByText("Done")).toBeInTheDocument();
    expect(within(container).getByText("Claude Code is working…")).toBeInTheDocument();
    expect(within(container).getByRole("button", { name: "1 approval waits on you" })).toBeInTheDocument();
  });

  it("Ask hands the typed request to Rotom and empties the box", async () => {
    let view = requestAnswer({ state: "done" });
    const fake = rotom(() => view);
    const asked: string[][] = [];
    const { container } = renderWithFakeHost({
      actions: { ...fake.actions, request: (args) => (asked.push(args), (view = requestAnswer({ text: "-v check #team" }, [], [], REQUEST_ID)), "Rotom started your request with Claude Code; follow it on Rotom's page.\n") },
      openOnReady: "/request",
    });
    const box = await within(container).findByRole("textbox", { name: "Request" });
    const ask = within(container).getByRole("button", { name: "Ask" });
    expect(ask).toBeDisabled();
    fireEvent.input(box, { target: { value: "-v check #team" } });
    await waitFor(() => expect(ask).toBeEnabled());
    fireEvent.click(ask);
    await waitFor(() => expect(asked).toEqual([["--", "-v check #team"]]));
    await waitFor(() => expect(box).toHaveValue(""));
    await within(container).findByText("Rotom started your request with Claude Code; follow it on Rotom's page.");
    // One runs at a time: while it runs, Ask is off and says why.
    await within(container).findByText("Rotom runs one request at a time; stop this one or wait for it to end.");
    fireEvent.input(box, { target: { value: "another" } });
    await waitFor(() => expect(box).toHaveValue("another"));
    expect(within(container).getByRole("button", { name: "Ask" })).toBeDisabled();
  });

  it("Stop stops the running request", async () => {
    const fake = rotom(() => requestAnswer({}, workingEvents, [waitingApproval], REQUEST_ID));
    const stopped: string[][] = [];
    const { container } = renderWithFakeHost({ actions: { ...fake.actions, "request-stop": (args) => (stopped.push(args), "Stopped your request.\n") }, openOnReady: "/request" });
    fireEvent.click(await within(container).findByRole("button", { name: "Stop" }));
    await waitFor(() => expect(stopped).toEqual([["--item", REQUEST_ID]]));
  });
});

describe("an approval card", () => {
  it("answers with an option once Prompting Time's confirmation is confirmed", async () => {
    const fake = rotom(() => requestAnswer({}, workingEvents, [waitingApproval], REQUEST_ID));
    const answered: string[][] = [];
    const confirmed: string[][] = [];
    const { container, host } = renderWithFakeHost({
      actions: { ...fake.actions, "request-answer": (args) => (answered.push(args), "Answered gh pr view 7: Allow\n") },
      confirmActions: ["request-answer"],
      confirm: (_action, args) => (confirmed.push(args), true),
    });
    host.send({ type: "open", route: "/request" });
    const card = (await within(container).findByRole("heading", { name: "gh pr view 7" })).closest("article")!;
    fireEvent.click(within(card).getByRole("button", { name: "Allow…" }));
    await waitFor(() => expect(answered).toEqual([[REQUEST_ID, APPROVAL_ID, "allow"]]));
    expect(confirmed).toEqual([[REQUEST_ID, APPROVAL_ID, "allow"]]);
    const deny = within(card).getByRole("button", { name: "Deny…" });
    await waitFor(() => expect(deny).toBeEnabled());
    fireEvent.click(deny);
    await waitFor(() => expect(answered.at(-1)).toEqual([REQUEST_ID, APPROVAL_ID, "deny"]));
  });

  it("sends guidance with the option that rejects once, and shows a cancelled confirmation", async () => {
    const fake = rotom(() => requestAnswer({}, workingEvents, [waitingApproval], REQUEST_ID));
    const answered: string[][] = [];
    let confirm = false;
    const { container } = renderWithFakeHost({
      actions: { ...fake.actions, "request-answer": (args) => (answered.push(args), "answered") },
      confirmActions: ["request-answer"],
      confirm: () => confirm,
      openOnReady: "/request",
    });
    const card = (await within(container).findByRole("heading", { name: "gh pr view 7" })).closest("article")!;
    const guide = within(card).getByRole("button", { name: "Deny with guidance…" });
    expect(guide).toBeDisabled();
    fireEvent.input(within(card).getByRole("textbox", { name: /Guidance for the agent/ }), { target: { value: "use the API instead" } });
    await waitFor(() => expect(guide).toBeEnabled());
    fireEvent.click(guide);
    expect(await within(card).findByText("You cancelled the confirmation; nothing was answered.")).toHaveAttribute("role", "status");
    expect(answered).toEqual([]);
    confirm = true;
    fireEvent.click(within(card).getByRole("button", { name: "Deny with guidance…" }));
    await waitFor(() => expect(answered).toEqual([[REQUEST_ID, APPROVAL_ID, "deny", "--guide", "use the API instead"]]));
  });

  it("shows how an approval was answered once it no longer waits", async () => {
    const events = [...workingEvents, { type: "answered" as const, at: "2026-12-19T10:16:00Z", id: APPROVAL_ID, answer: "Deny", guidance: "use the API" }];
    const fake = rotom(() => requestAnswer({ state: "done" }, events));
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    const card = (await within(container).findByRole("heading", { name: "gh pr view 7" })).closest("article")!;
    expect(within(card).getByRole("status")).toHaveTextContent("You answered: Deny, with your guidance: use the API");
    expect(within(card).queryAllByRole("button")).toEqual([]);
  });
});
