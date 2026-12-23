import { For, Show } from "solid-js";
import { AgentChat, type ChatState } from "solid-ditto/chat";
import type { RequestState } from "./api.gen";
import { localTime } from "./format";
import type { PageStore } from "./store";

const STATES: Record<RequestState, string> = {
  queued: "Waiting for Rotom to take it",
  running: "Running",
  done: "Done",
  failed: "Failed",
  stopped: "Stopped",
};

/** The chat before Matt's first request: empty, its composer starting one. */
const NONE: ChatState = { format: 1, id: "", status: "idle", items: [], queue: [], queue_held: false };

export const requestRoute = (id: string) => `/request/${encodeURIComponent(id)}`;

/** The Request tab: a box to ask the agent (Claude Code, Devin, or Codex, as Rotom's settings say) to do
 * something in Chrome or Slack, and a request's chat, drawn by solid-ditto's AgentChat: Matt's
 * words, the agent's messages and tool steps, and the approvals and questions it asks, each answered through
 * Prompting Time's confirmation. AgentChat draws every text as text, since the agent's come from
 * web pages and Slack. Each message is a new request, and one runs at a time, so Rotom never
 * queues a message; while one runs, a message isn't sent. */
export function Request(props: { store: PageStore }) {
  const response = () => props.store.state.request;
  const request = () => response()?.request ?? null;
  const outcome = () => props.store.state.requestOutcome;
  const words = () => {
    const shown = outcome();
    if (!shown) return "";
    if (shown.state === "running") return shown.action === "request-answer" ? "Waiting for your confirmation in Prompting Time…" : "";
    if (shown.state === "cancelled") return "You cancelled the confirmation; nothing was answered.";
    return shown.words;
  };
  return (
    <section class="r-request" aria-labelledby="request-heading">
      <h1 id="request-heading">Ask Rotom's agent</h1>
      <p class="r-quiet">
        The agent works in Chrome and Slack's desktop app as you, without asking first: it can click, type, and send messages in Slack. Anything else it wants to run waits for your answer here, which Prompting Time confirms. Each message starts a new request.
      </p>
      <Show when={request()}>
        {(shown) => (
          <p class="r-state">
            {shown().ai} · {STATES[shown().state]} · {localTime(shown().created_at)}
          </p>
        )}
      </Show>
      <Show when={words()}>
        <p class="r-outcome" role="status" data-failed={outcome()?.state === "failed" ? "" : undefined}>
          {words()}
        </p>
      </Show>
      <AgentChat
        class="r-chat"
        state={response()?.chat ?? NONE}
        label="Request"
        empty={<p class="r-quiet">{response() ? "Your requests show here. Try: open the Devin session in my last ping and tell me its PR." : "Reading your requests…"}</p>}
        actions={{
          send: (text) => void props.store.startRequest(text),
          // Enter while a request runs; startRequest says why nothing is sent.
          steer: (message) => void ("text" in message && props.store.startRequest(message.text)),
          stop: () => void (request() && props.store.stopRequest(request()!.id)),
          answer: (item, reply) => void (request() && props.store.answer(request()!.id, item, reply)),
          // Nothing is ever queued.
          queueEdit: () => {},
          queueRemove: () => {},
          queueResume: () => {},
        }}
      />
      <Show when={(response()?.requests.length ?? 0) > 1}>
        <nav aria-labelledby="earlier">
          <h2 id="earlier">Your requests</h2>
          <ul class="r-earlier">
            <For each={response()?.requests ?? []}>
              {(earlier) => (
                <li>
                  <button type="button" class="r-link" aria-current={earlier.id === request()?.id ? "true" : undefined} onClick={() => props.store.open(requestRoute(earlier.id))}>
                    {earlier.text}
                  </button>{" "}
                  <span class="r-time">
                    {STATES[earlier.state]} · {localTime(earlier.created_at)}
                  </span>
                </li>
              )}
            </For>
          </ul>
        </nav>
      </Show>
    </section>
  );
}
