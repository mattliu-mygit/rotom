import { fireEvent, waitFor, within } from "@testing-library/dom";
import { describe, expect, it } from "vitest";
import type { ChatItem } from "solid-ditto/chat";
import type { RequestResponse } from "./api.gen";
import { APPROVAL_ID, REQUEST_ID, requestAnswer, workingItems } from "./fixtures";
import { renderWithFakeHost } from "./test/host";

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

const waiting = () => requestAnswer({ status: "needs_you", items: workingItems });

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

  it("shows the request's chat as text, each step with its status, and that the agent waits on Matt", async () => {
    const fake = rotom(waiting);
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    await within(container).findByText("Open the Devin session in my last ping and tell me its PR", { selector: "p" });
    expect(container.textContent).toContain('The page says <img src="x" onerror="alert(1)"> <b>PR 7</b>');
    expect(container.querySelector(".r-chat img, .r-chat b")).toBeNull();
    expect(within(container).getAllByText("mcp__cua__get_window_state")).toHaveLength(1);
    expect(within(container).getByText("Done")).toBeInTheDocument();
    expect(within(container).getByText("Waiting")).toBeInTheDocument();
    expect(within(container).getByText(/Claude Code · Running/)).toBeInTheDocument();
    expect(within(container).getByRole("heading", { name: "gh pr view 7" })).toBeInTheDocument();
    expect(within(container).getByRole("button", { name: "1 request waiting" })).toBeInTheDocument();
  });

  it("Send hands the typed request to Rotom, and while one runs, sends nothing and says why", async () => {
    let view = requestAnswer({ status: "idle" }, { state: "done" });
    const fake = rotom(() => view);
    const asked: string[][] = [];
    const { container } = renderWithFakeHost({
      actions: { ...fake.actions, request: (args) => (asked.push(args), (view = requestAnswer({ items: [workingItems[0]] })), "Rotom started your request with Claude Code; follow it on Rotom's page.\n") },
      openOnReady: "/request",
    });
    const box = await within(container).findByRole("textbox", { name: "Message" });
    fireEvent.input(box, { target: { value: "-v check #team" } });
    fireEvent.click(await within(container).findByRole("button", { name: "Send" }));
    await waitFor(() => expect(asked).toEqual([["--", "-v check #team"]]));
    await within(container).findByText("Rotom started your request with Claude Code; follow it on Rotom's page.");
    // One runs at a time: Steer and Queue send nothing while it runs.
    const steer = await within(container).findByRole("button", { name: "Steer" });
    fireEvent.input(box, { target: { value: "another" } });
    await waitFor(() => expect(steer).toBeEnabled());
    fireEvent.click(steer);
    await within(container).findByText('Rotom runs one request at a time; stop this one or wait for it to end. Not sent: "another"');
    expect(asked).toHaveLength(1);
  });

  it("Stop stops the running request", async () => {
    const fake = rotom(waiting);
    const stopped: string[][] = [];
    const { container } = renderWithFakeHost({ actions: { ...fake.actions, "request-stop": (args) => (stopped.push(args), "Stopped your request.\n") }, openOnReady: "/request" });
    fireEvent.click(await within(container).findByRole("button", { name: "Stop" }));
    await waitFor(() => expect(stopped).toEqual([["--item", REQUEST_ID]]));
  });

  it("lists the requests before it, each opening its own", async () => {
    const earlier = { id: "ffeeddccbbaa99887766554433221100", text: "Say hello", ai: "Devin", state: "done" as const, created_at: "2026-12-18T09:00:00Z" };
    const fake = rotom(() => {
      const view = requestAnswer({ status: "idle" }, { state: "failed" });
      return { ...view, requests: [...view.requests, earlier] };
    });
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    fireEvent.click(await within(container).findByRole("button", { name: "Say hello" }));
    await waitFor(() => expect(fake.calls["request-view"].at(-1)).toEqual(["--id", earlier.id]));
  });
});

describe("an approval card", () => {
  it("answers with an option once Prompting Time's confirmation is confirmed", async () => {
    const fake = rotom(waiting);
    const answered: string[][] = [];
    const confirmed: string[][] = [];
    const { container, host } = renderWithFakeHost({
      actions: { ...fake.actions, "request-answer": (args) => (answered.push(args), "Answered gh pr view 7: Allow\n") },
      confirmActions: ["request-answer"],
      confirm: (_action, args) => (confirmed.push(args), true),
    });
    host.send({ type: "open", route: "/request" });
    const card = (await within(container).findByRole("heading", { name: "gh pr view 7" })).closest("article")!;
    fireEvent.click(within(card).getByRole("button", { name: "Allow" }));
    await waitFor(() => expect(answered).toEqual([[REQUEST_ID, APPROVAL_ID, "allow"]]));
    expect(confirmed).toEqual([[REQUEST_ID, APPROVAL_ID, "allow"]]);
  });

  it("sends guidance with the option that rejects once, and shows a cancelled confirmation", async () => {
    const fake = rotom(waiting);
    const answered: string[][] = [];
    let confirm = false;
    const { container } = renderWithFakeHost({
      actions: { ...fake.actions, "request-answer": (args) => (answered.push(args), "answered") },
      confirmActions: ["request-answer"],
      confirm: () => confirm,
      openOnReady: "/request",
    });
    const card = (await within(container).findByRole("heading", { name: "gh pr view 7" })).closest("article")!;
    fireEvent.click(within(card).getByRole("button", { name: "Deny with guidance…" }));
    fireEvent.input(await within(card).findByRole("textbox"), { target: { value: "use the API instead" } });
    const send = within(card).getByRole("button", { name: "Deny and send" });
    await waitFor(() => expect(send).toBeEnabled());
    fireEvent.click(send);
    await within(container).findByText("You cancelled the confirmation; nothing was answered.");
    expect(answered).toEqual([]);
    confirm = true;
    fireEvent.click(within(card).getByRole("button", { name: "Deny and send" }));
    await waitFor(() => expect(answered).toEqual([[REQUEST_ID, APPROVAL_ID, "deny", "--guide", "use the API instead"]]));
  });

  it("shows how an approval was answered once it no longer waits", async () => {
    const items = workingItems.map((item) => (item.kind === "approval" ? { ...item, status: "answered" as const, answer: "deny" } : item));
    const fake = rotom(() => requestAnswer({ status: "idle", items }, { state: "done" }));
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    const card = (await within(container).findByRole("heading", { name: "gh pr view 7" })).closest("article")!;
    expect(card).toHaveTextContent("Answered: Deny");
    expect(within(card).queryAllByRole("button")).toEqual([]);
  });

  it("answers the agent's question with --answer", async () => {
    const question: ChatItem = {
      kind: "question",
      id: APPROVAL_ID,
      questions: [{ id: "Which color?", question: "Which color?", options: [{ option_id: "BLUE", label: "Blue" }], multiple: false }],
      status: "waiting",
      answers: [],
    };
    const fake = rotom(() => requestAnswer({ status: "needs_you", items: [workingItems[0], question] }));
    const answered: string[][] = [];
    const { container } = renderWithFakeHost({
      actions: { ...fake.actions, "request-answer": (args) => (answered.push(args), "Answered the agent's question.\n") },
      confirmActions: ["request-answer"],
      confirm: () => true,
      openOnReady: "/request",
    });
    fireEvent.click(await within(container).findByRole("radio", { name: "Blue" }));
    const answer = within(container).getByRole("button", { name: "Answer" });
    await waitFor(() => expect(answer).toBeEnabled());
    fireEvent.click(answer);
    await waitFor(() => expect(answered).toEqual([[REQUEST_ID, APPROVAL_ID, "--answer", "BLUE"]]));
  });
});
