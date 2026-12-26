import { fireEvent, waitFor, within } from "@testing-library/dom";
import { describe, expect, it } from "vitest";
import type { AgentChoice, AgentChoices, ChatItem, ChatStatus, ChatSummary } from "solid-ditto/chat";
import type { RequestResponse } from "./api.gen";
import { stateWords } from "./Request";
import { APPROVAL_ID, REQUEST_ID, requestAnswer, workingItems } from "./fixtures";
import { renderWithFakeHost } from "./test/host";
import appCss from "./app.css?raw";

/** Claude Code's models, as `request-choices claude` lists them. */
const CLAUDE: AgentChoices = {
  ai: "claude",
  families: [
    {
      id: "opus",
      label: "Opus",
      options: [
        { model: "opus", label: "Opus", effort: null, fast: false, window: null },
        { model: "opus", label: "Opus", effort: "high", fast: false, window: null },
      ],
    },
  ],
  fetchedAt: "2026-12-24T09:30:00Z",
  stale: false,
};

/** A fake Rotom whose `request-view` prints `view()`, recording each call's arguments by action. */
function rotom(view: () => RequestResponse, chats: ChatSummary[] = []) {
  const calls: Record<string, string[][]> = {};
  const record = (action: string, args: string[]) => (calls[action] ??= []).push(args);
  let next: AgentChoice | null = null;
  const actions: Record<string, (args: string[]) => unknown> = {
    tasks: () => ({ format: 1, tasks: [] }),
    log: () => ({ format: 1, entries: [], total: 0 }),
    "request-view": (args) => (record("request-view", args), { ...view(), ...(next ? { next } : {}) }),
    "request-list": (args) => {
      record("request-list", args);
      const query = args.includes("--query") ? args[args.indexOf("--query") + 1].toLowerCase() : "";
      return { chats: chats.filter((chat) => (chat.title ?? "").toLowerCase().includes(query)), next: null };
    },
    "request-choices": (args) => (record("request-choices", args), CLAUDE),
    "request-choose": (args) => (record("request-choose", args), (next = JSON.parse(args[0]) as AgentChoice)),
  };
  return { calls, actions };
}

const waiting = () => requestAnswer({ status: "needs_you", items: workingItems });

describe("the Request tab", () => {
  it("opens from its tab, and from a request's row with its ID", async () => {
    const fake = rotom(() => requestAnswer());
    const { container, host } = renderWithFakeHost({ actions: fake.actions });
    fireEvent.click(await within(container).findByRole("tab", { name: "Request" }));
    await within(container).findByRole("heading", { level: 2, name: "Ask Rotom" });
    expect(fake.calls["request-view"].at(-1)).toEqual(["--limit", "80"]);
    host.send({ type: "open", route: `/request/${REQUEST_ID}` });
    await waitFor(() => expect(fake.calls["request-view"].at(-1)).toEqual(["--id", REQUEST_ID, "--limit", "80"]));
  });

  it("shows the request's chat as text, each step with its status, and that the agent waits on Matt", async () => {
    const fake = rotom(waiting);
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    await within(container).findByText("Open the Devin session in my last ping and tell me its PR", { selector: "p" });
    expect(container.textContent).toContain('The page says <img src="x" onerror="alert(1)"> <b>PR 7</b>');
    expect(container.querySelector(".r-chat img, .r-chat b")).toBeNull();
    // Ditto names an MCP tool by its server and words, the name in its tooltip.
    expect(within(container).getAllByText("cua · get window state")).toHaveLength(1);
    expect(within(container).getByText("Done")).toBeInTheDocument();
    expect(within(container).getByText("Waiting")).toBeInTheDocument();
    // The line above the chat says what the chat's status line says, not that the request runs.
    expect(within(container).getByText(/Claude Code · Waiting for you/)).toBeInTheDocument();
    expect(within(container).queryByText(/Running/)).toBeNull();
    // The approval's title sits under the h2 "Ask Rotom".
    expect(within(container).getByRole("heading", { level: 3, name: "gh pr view 7" })).toBeInTheDocument();
    expect(within(container).getByRole("button", { name: "1 approval waiting" })).toBeInTheDocument();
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
    // One runs at a time: Steer sends nothing while it runs.
    fireEvent.input(box, { target: { value: "another" } });
    const steer = await within(container).findByRole("button", { name: "Steer" });
    await waitFor(() => expect(steer).toBeEnabled());
    fireEvent.click(steer);
    await within(container).findByText('Rotom runs one request at a time; stop this one or wait for it to end. Not sent: "another"');
    expect(asked).toHaveLength(1);
  });

  it("names a request's AI as the picker does, Codex for a request the settings' Codex CLI ran", async () => {
    const fake = rotom(() => requestAnswer({ status: "idle" }, { state: "done", ai: "Codex CLI" }));
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    await within(container).findByText(/^Codex · Done/);
    expect(container.textContent).not.toContain("Codex CLI");
    fireEvent.click(await within(container).findByRole("button", { name: /^Agent: / }));
    const menu = await within(document.body).findByRole("menu");
    expect(within(within(menu).getByRole("group", { name: /^AI/ })).getAllByRole("menuitemradio").map((item) => item.textContent)).toEqual(["Claude Code", "Codex", "Devin"]);
  });

  it("an empty chat says what to ask, with suggestions that each start a request", async () => {
    const asked: string[][] = [];
    const fake = rotom(() => ({ ...requestAnswer(), request: null, chat: null, running: null }));
    const { container } = renderWithFakeHost({ actions: { ...fake.actions, request: (args) => (asked.push(args), "Rotom started your request with Claude Code; follow it on Rotom's page.\n") }, openOnReady: "/request" });
    const empty = (await within(container).findByText("Ask Rotom to do something in Chrome or Slack")).closest(".sc-empty") as HTMLElement;
    expect(empty).toHaveTextContent("without asking first");
    expect(empty).toHaveTextContent("Each message starts a new request");
    const suggestions = within(within(empty).getByRole("list", { name: "Try" })).getAllByRole("button");
    expect(suggestions.length).toBeGreaterThan(1);
    // A click sends, so no suggestion asks the agent to open unread conversations, which Slack would mark read.
    expect(suggestions.map((button) => button.textContent).join("\n")).not.toMatch(/unread|DMs?\b|thread|channel|ping/i);
    fireEvent.click(suggestions[0]);
    await waitFor(() => expect(asked).toEqual([["--", suggestions[0].textContent!]]));
  });

  it("says how the agent runs in a chip by the composer, rather than a paragraph above the chat", async () => {
    const fake = rotom(waiting);
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    // Ditto draws a chip with nothing to choose as words, not a button; a screen reader reads its label.
    const chip = (await within(container).findByText("Permissions: Ask")).closest(".sc-composer-chip") as HTMLElement;
    expect(chip.closest(".sc-composer")).not.toBeNull();
    expect(within(container).queryByRole("button", { name: "Permissions: Ask" })).toBeNull();
    expect(chip).toHaveTextContent("Ask");
    expect(chip.getAttribute("title")).toMatch(/Chrome and Slack.*without asking.*asks/);
    // The intro moved into the empty chat; a request's chat starts at its first message.
    expect(within(container).queryByText(/without asking first/)).toBeNull();
  });

  it("lays the chat out in a column the page's height, so the thread scrolls in its own box", () => {
    const css = appCss.replace(/\/\*[\s\S]*?\*\//g, "");
    const rule = (selector: string) => new RegExp(`(^|\\})\\s*${selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\{([^}]*)\\}`).exec(css)?.[2] ?? "";
    expect(rule(".r-page[data-fill]")).toMatch(/block-size:\s*100%/);
    expect(rule(".r-request")).toMatch(/flex-direction:\s*column/);
    expect(rule(".r-chat")).toMatch(/flex:\s*1 1 0/);
    expect(rule(".r-chat")).toMatch(/min-block-size:\s*0/);
  });

  it("Stop stops the running request", async () => {
    const fake = rotom(waiting);
    const stopped: string[][] = [];
    const { container } = renderWithFakeHost({ actions: { ...fake.actions, "request-stop": (args) => (stopped.push(args), "Stopped your request.\n") }, openOnReady: "/request" });
    fireEvent.click(await within(container).findByRole("button", { name: "Stop" }));
    await waitFor(() => expect(stopped).toEqual([["--item", REQUEST_ID]]));
  });

  it("the header's history lists past requests through request-list, searches them, and opens one", async () => {
    const earlier = "ffeeddccbbaa99887766554433221100";
    const chats: ChatSummary[] = [
      { id: REQUEST_ID, title: "Open the Devin session in my last ping and tell me its PR", started_at: 1, last_at: Date.now() - 60_000, ai: "claude", model: null, status: "idle", messages: 1 },
      { id: earlier, title: "Say hello", started_at: 1, last_at: Date.now() - 86_400_000, ai: "Devin", model: null, status: "idle", messages: 1 },
      { id: "00112233445566778899aabbccddeeff", title: null, started_at: 1, last_at: Date.now() - 2 * 86_400_000, ai: "claude", model: null, status: "idle", messages: 0 },
    ];
    const fake = rotom(() => requestAnswer({ status: "idle" }, { state: "failed" }), chats);
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    const heading = await within(container).findByRole("heading", { level: 2, name: "Ask Rotom" });
    const header = heading.parentElement as HTMLElement;
    expect(within(header).getByRole("button", { name: "New request" })).toBeInTheDocument();
    fireEvent.click(within(header).getByRole("button", { name: "Your requests" }));
    const history = await within(document.body).findByRole("dialog", { name: "Your requests" });
    await waitFor(() => expect(within(history).getAllByRole("option")).toHaveLength(3));
    // The list speaks of requests, not chats.
    expect(within(history).getByRole("listbox", { name: "Requests" })).toBeInTheDocument();
    expect(within(history).getAllByRole("option")[2]).toHaveTextContent("New request");
    // A request from before Rotom chose models names its AI as the settings do.
    expect(history).toHaveTextContent("Devin");
    fireEvent.input(within(history).getByRole("combobox", { name: "Search your requests" }), { target: { value: "nothing like it" } });
    await within(history).findByText("No requests match.");
    fireEvent.input(within(history).getByRole("combobox", { name: "Search your requests" }), { target: { value: "hello" } });
    await waitFor(() => expect(fake.calls["request-list"].at(-1)).toEqual(["--query", "hello"]));
    await waitFor(() => expect(within(history).getAllByRole("option")).toHaveLength(1));
    fireEvent.click(within(history).getByRole("option"));
    await waitFor(() => expect(fake.calls["request-view"].at(-1)).toEqual(["--id", earlier, "--limit", "80"]));
  });

  it("New request empties the chat until the next message starts one", async () => {
    const fake = rotom(() => requestAnswer({ status: "idle", items: [workingItems[0]] }, { state: "done" }));
    const { container } = renderWithFakeHost({ actions: { ...fake.actions, request: () => "Rotom started your request with Claude Code; follow it on Rotom's page.\n" }, openOnReady: "/request" });
    await within(container).findByText("Open the Devin session in my last ping and tell me its PR", { selector: "p" });
    fireEvent.click(within(container).getByRole("button", { name: "New request" }));
    await waitFor(() => expect(within(container).queryByText("Open the Devin session in my last ping and tell me its PR", { selector: "p" })).toBeNull());
    expect(within(container).queryByText(/Claude Code · Done/)).toBeNull();
    fireEvent.input(within(container).getByRole("textbox", { name: "Message" }), { target: { value: "Say hello" } });
    fireEvent.click(await within(container).findByRole("button", { name: "Send" }));
    await within(container).findByText("Open the Devin session in my last ping and tell me its PR", { selector: "p" });
  });

  it("the picker by Send chooses the next request's model, and the context ring the size its agent compacts at", async () => {
    const context = {
      used: 120_000,
      window: 1_000_000,
      compacts_at: 500_000,
      last_turn: { input: 2_000, cache_read: 100_000, cache_write: 5_000, output: 3_000 },
      turns_total: { input: 9_000, cache_read: 300_000, cache_write: 20_000, output: 6_000 },
    };
    const fake = rotom(() => requestAnswer({ status: "idle", context }, { state: "done" }));
    const { container } = renderWithFakeHost({ actions: fake.actions, openOnReady: "/request" });
    const picker = await within(container).findByRole("button", { name: /^Agent: / });
    expect(picker.closest(".sc-composer")).not.toBeNull();
    await waitFor(() => expect(fake.calls["request-choices"]).toEqual([["claude"]]));
    // The picker no longer offers the size; the ring's popover does.
    fireEvent.click(picker);
    const menu = await within(document.body).findByRole("menu");
    expect(within(menu).queryByRole("group", { name: /^Compacts at/ })).toBeNull();
    fireEvent.keyDown(menu, { key: "Escape" });
    // The ring shows how full the shown request's context is, and its popover the last turn's
    // tokens, the request's, and the sizes the next request's agent may compact at.
    const ring = await within(container).findByRole("button", { name: "Context: 120k of 500k tokens before it compacts" });
    fireEvent.click(ring);
    const popover = await within(container).findByRole("dialog");
    expect(within(popover).getByText(/^Last turn: /).textContent).toBe("Last turn: 100k read from cache · 2k new · 5k written to cache · 3k output");
    expect(within(popover).getByText(/^This chat: /).textContent).toBe("This chat: 300k read from cache · 9k new · 20k written to cache · 6k output");
    const sizes = within(within(popover).getByRole("group", { name: "Compacts at" }));
    expect(sizes.getAllByRole("radio").map((radio) => radio.closest("label")!.textContent)).toEqual(["Default", "200k", "300k", "400k", "500k"]);
    expect(sizes.getByRole("radio", { name: "Default" })).toHaveProperty("checked", true);
    fireEvent.change(sizes.getByRole("radio", { name: "300k" }));
    await waitFor(() => expect(fake.calls["request-choose"]).toEqual([[JSON.stringify({ ai: "claude", context_budget: 300_000 })]]));
    await waitFor(() => expect(sizes.getByRole("radio", { name: "300k" })).toHaveProperty("checked", true));
    // Another AI is what the next request starts with.
    fireEvent.click(picker);
    const again = await within(document.body).findByRole("menu");
    fireEvent.click(within(within(again).getByRole("group", { name: /^AI/ })).getByRole("menuitemradio", { name: "Devin" }));
    await waitFor(() => expect(fake.calls["request-choose"].at(-1)).toEqual([JSON.stringify({ ai: "devin" })]));
    await waitFor(() => expect(fake.calls["request-choices"].at(-1)).toEqual(["devin"]));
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

describe("the line above the chat", () => {
  // A Record, so a chat status Ditto adds fails the typecheck until it has a row here.
  const running: Record<ChatStatus, string> = {
    idle: "Working",
    waiting: "Starting",
    running: "Working",
    needs_you: "Waiting for you",
    stopping: "Stopping",
  };
  it.each(Object.entries(running) as [ChatStatus, string][])("says a running request whose chat is %s is %s", (status, words) => {
    expect(stateWords("running", status)).toBe(words);
  });

  it("says Running before the chat's status is read, and a request's own state once it isn't running", () => {
    expect(stateWords("running", undefined)).toBe("Running");
    for (const status of Object.keys(running) as ChatStatus[]) {
      expect(stateWords("queued", status)).toBe("Waiting for Rotom to take it");
      expect(stateWords("done", status)).toBe("Done");
      expect(stateWords("failed", status)).toBe("Failed");
      expect(stateWords("stopped", status)).toBe("Stopped");
    }
  });
});
