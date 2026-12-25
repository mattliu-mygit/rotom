import { createEffect, createSignal, Show } from "solid-js";
import { formatLocalTime } from "solid-ditto";
import { AgentChat, AgentPicker, ChatHistory, CONTEXT_BUDGETS, NewChatButton, type AgentChoice, type AgentChoices, type Ai, type ChatState, type ChatSummary } from "solid-ditto/chat";
import type { RequestState } from "./api.gen";
import type { PageStore } from "./store";

const STATES: Record<RequestState, string> = {
  queued: "Waiting for Rotom to take it",
  running: "Running",
  done: "Done",
  failed: "Failed",
  stopped: "Stopped",
};

/** The chat before Matt's first request, and after New request: empty, its composer starting one. */
const NONE: ChatState = { format: 1, id: "", status: "idle", items: [], queue: [], queue_held: false, context: null };

/** The AIs the composer's picker offers, as eevee-chat names them. */
const AIS = [
  { id: "claude", label: "Claude Code" },
  { id: "codex", label: "Codex CLI" },
  { id: "devin", label: "Devin" },
] as const;

/** The history's names for the AIs: eevee-chat's, and the settings' names a request made before
 * Rotom chose models keeps. */
const HISTORY_AIS = [...AIS, ...AIS.map(({ label }) => ({ id: label, label }))];

/** What the picker shows before Rotom says what the next request starts with. */
const FIRST: AgentChoice = { ai: "claude" };

export const requestRoute = (id: string) => `/request/${encodeURIComponent(id)}`;

/** The Request tab: a request's chat, drawn by solid-ditto's AgentChat: Matt's words, the agent's
 * messages and tool steps, and the approvals and questions it asks, each answered through Prompting
 * Time's confirmation. AgentChat draws every text as text, since the agent's come from web pages
 * and Slack. Its header holds the title, the past requests (Ditto's ChatHistory, from
 * `request-list`, each opened by its route), and New request; the picker by Send chooses the AI,
 * model, and effort for the next request (`request-choose`), and Ditto's context ring beside it
 * shows how full the agent's context is, with the last turn's tokens and the request's, and offers
 * the size the next request's agent compacts at (`request-choose` too). Each message is a new
 * request, and one runs at a time, so Rotom never queues a message; while one runs, a message
 * isn't sent. */
export function Request(props: { store: PageStore }) {
  const response = () => props.store.state.request;
  // After New request, the chat is empty until the next message starts one.
  const [fresh, setFresh] = createSignal(false);
  const request = () => (fresh() ? null : (response()?.request ?? null));
  const outcome = () => props.store.state.requestOutcome;
  const words = () => {
    const shown = outcome();
    if (!shown) return "";
    if (shown.state === "running") return shown.action === "request-answer" ? "Waiting for your confirmation in Prompting Time…" : "";
    if (shown.state === "cancelled") return "You cancelled the confirmation; nothing was answered.";
    return shown.words;
  };

  /** What the next request starts with, which the picker shows. */
  const choice = (): AgentChoice => response()?.next ?? FIRST;
  const [choices, setChoices] = createSignal<AgentChoices | undefined>(undefined);
  const [loading, setLoading] = createSignal(false);
  const [listError, setListError] = createSignal<string | null>(null);
  // Each AI's list is refreshed at most once a visit when it comes back stale.
  const refreshed = new Set<string>();
  const list = async (ai: Ai, refresh: boolean) => {
    if (refresh) setLoading(true);
    try {
      const listed = await props.store.choices(ai, refresh);
      setListError(null);
      if (choice().ai === ai) setChoices(listed);
      if (listed.stale && !refreshed.has(ai)) {
        refreshed.add(ai);
        void list(ai, true);
      }
    } catch (error) {
      setListError(`Can't list ${AIS.find((known) => known.id === ai)?.label ?? ai}'s models: ${error instanceof Error ? error.message : String(error)}`);
    } finally {
      if (refresh) setLoading(false);
    }
  };
  // The picker's AI's list, read when the AI changes.
  let asked: Ai | undefined;
  createEffect(
    () => choice().ai,
    (ai) => {
      if (ai === asked) return;
      asked = ai;
      setChoices(undefined);
      void list(ai, false);
    },
  );

  // The past requests: the first page for the search, read again when the shown request or its
  // state changes, so the list's times and running dots keep up; Load more appends older pages.
  const [requests, setRequests] = createSignal<readonly ChatSummary[]>([]);
  const [older, setOlder] = createSignal<string | null>(null);
  const [listing, setListing] = createSignal(false);
  const [historyError, setHistoryError] = createSignal<string | null>(null);
  let query = "";
  let listings = 0;
  const listRequests = async (more: boolean) => {
    const number = ++listings;
    setListing(true);
    try {
      const page = await props.store.listRequests(query, more ? older() : null);
      if (number !== listings) return;
      setRequests(more ? [...requests(), ...page.chats] : page.chats);
      setOlder(page.next);
      setHistoryError(null);
    } catch (error) {
      if (number === listings) setHistoryError(`Can't list your requests: ${error instanceof Error ? error.message : String(error)}`);
    } finally {
      if (number === listings) setListing(false);
    }
  };
  createEffect(
    () => `${response()?.request?.id ?? ""} ${response()?.chat?.status ?? ""}`,
    () => void listRequests(false),
  );

  const send = async (text: string) => {
    const started = await props.store.startRequest(text);
    if (started) setFresh(false);
    return started;
  };
  const choose = (picked: AgentChoice) => void props.store.choose(picked);
  const open = (id: string) => {
    setFresh(false);
    props.store.open(requestRoute(id));
  };
  return (
    <section class="r-request" aria-labelledby="request-heading">
      <p class="r-quiet">
        The agent works in Chrome and Slack's desktop app as you, without asking first: it can click, type, and send messages in Slack. Anything else it wants to run waits for your answer here, which Prompting Time confirms. Each message starts a new request.
      </p>
      <Show when={request()}>
        {(shown) => (
          <p class="r-state">
            {shown().ai}
            {shown().model ? ` (${shown().model})` : ""} · {STATES[shown().state]} · {formatLocalTime(shown().created_at)}
          </p>
        )}
      </Show>
      <Show when={words() || listError() || historyError()}>
        <p class="r-outcome" role="status" data-failed={outcome()?.state === "failed" || (!words() && (listError() || historyError())) ? "" : undefined}>
          {words() || listError() || historyError()}
        </p>
      </Show>
      <AgentChat
        class="r-chat"
        state={(request() && response()?.chat) || NONE}
        // A new request, still empty, has no older items, whatever the request it replaces holds.
        hasOlder={request() !== null && props.store.hasOlder()}
        onLoadOlder={props.store.loadOlder}
        label="Request"
        placeholder="Ask Rotom to do something in Chrome or Slack…"
        header={
          <>
            <h1 id="request-heading">Ask Rotom's agent</h1>
            <ChatHistory
              label="Your requests"
              chats={requests()}
              current={request()?.id}
              ais={HISTORY_AIS}
              loading={listing()}
              onOpen={open}
              onSearch={(text) => {
                query = text;
                void listRequests(false);
              }}
              onMore={older() ? () => void listRequests(true) : undefined}
            />
            <NewChatButton label="New request" onClick={() => setFresh(true)} />
          </>
        }
        contextBudgets={CONTEXT_BUDGETS[choice().ai]}
        contextBudget={choice().context_budget}
        onContextBudget={(size) => choose({ ...choice(), context_budget: size })}
        composerToolbarEnd={
          <AgentPicker
            variant="compact"
            ais={AIS}
            choice={choice()}
            choices={choices()}
            loading={loading()}
            onChoose={choose}
            onNewChat={(ai) => choose({ ai })}
            onRefresh={() => void list(choice().ai, true)}
          />
        }
        empty={<p class="r-quiet">{response() ? "Your requests show here. Try: open the Devin session in my last ping and tell me its PR." : "Reading your requests…"}</p>}
        actions={{
          send,
          // Enter while a request runs; startRequest says why nothing is sent.
          steer: (message) => ("text" in message ? send(message.text) : false),
          stop: () => void (request() && props.store.stopRequest(request()!.id)),
          answer: (item, reply) => void (request() && props.store.answer(request()!.id, item, reply)),
          // Nothing is ever queued.
          queueEdit: () => {},
          queueRemove: () => {},
          queueResume: () => {},
        }}
      />
    </section>
  );
}
