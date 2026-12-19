import { createMemo, For, Show, type Accessor } from "solid-js";
import { Button, TextField } from "solid-ditto";
import { ApprovalCard, ChatView, Message, Step, type StepTone } from "solid-ditto/chat";
import type { AgentRequest, ApprovalView, RequestEvent, RequestResponse } from "./api.gen";
import { localTime } from "./format";
import type { PageStore } from "./store";

/** A request's event as the conversation shows it: a step once, at its first place, as its latest
 * event says; an answer inside its approval's card, not on its own. */
type Shown = Exclude<RequestEvent, { type: "answered" }>;

const STATES: Record<AgentRequest["state"], string> = {
  queued: "Waiting for Rotom to take it",
  starting: "Starting",
  running: "Running",
  done: "Done",
  failed: "Failed",
  stopped: "Stopped",
};

const STEP_TONES: Record<string, StepTone> = { pending: "neutral", running: "running", completed: "done", failed: "failed" };
const STEP_WORDS: Record<string, string> = { pending: "Waiting", running: "Running", completed: "Done", failed: "Failed" };

export const requestRoute = (id: string) => `/request/${encodeURIComponent(id)}`;

/** The conversation of `events`: each step at its first place, with its latest status. */
export function conversation(events: readonly RequestEvent[]): Shown[] {
  const latest = new Map<string, Shown>();
  for (const event of events) if (event.type === "step") latest.set(event.id, event);
  const shown: Shown[] = [];
  const placed = new Set<string>();
  for (const event of events) {
    if (event.type === "answered") continue;
    if (event.type === "step") {
      if (placed.has(event.id)) continue;
      placed.add(event.id);
      shown.push(latest.get(event.id)!);
    } else shown.push(event);
  }
  return shown;
}

const keyOf = (event: Shown, index: number) => (event.type === "step" ? `step-${event.id}` : event.type === "approval" ? `approval-${event.id}` : `${event.type}-${index}`);

/** The Request tab: a box to ask the agent (Claude Code or Devin, as Rotom's settings say) to do
 * something in Chrome or Slack, and the newest request's conversation: Matt's words, the agent's
 * messages and steps, and the approvals it waits on, each answered through Prompting Time's
 * confirmation. The agent's words come from web pages and Slack, so every one is drawn as text. */
export function Request(props: { store: PageStore }) {
  const response = () => props.store.state.request;
  const request = () => response()?.request ?? null;
  const items = createMemo(() => conversation(response()?.events ?? []).map((event, index) => ({ key: keyOf(event, index), event })));
  const running = () => response()?.running ?? null;
  const thisRuns = () => running() !== null && running() === request()?.id;
  const outcome = () => props.store.state.requestOutcomes.request;
  const busy = () => outcome()?.state === "running";
  const waitingCount = () => response()?.approvals.length ?? 0;
  return (
    <section class="r-request" aria-labelledby="request-heading">
      <h1 id="request-heading">Ask Rotom's agent</h1>
      <p class="r-quiet">
        The agent works in Chrome and Slack's desktop app as you, without asking first: it can click, type, and send messages in Slack. Anything else it wants to run waits for your answer here, which Prompting Time confirms.
      </p>
      <Show when={request()}>
        {(shown) => (
          <p class="r-state">
            {shown().ai} · {STATES[shown().state]} · {localTime(shown().created_at)}
            <Show when={shown().error}>{(error) => <span data-failed=""> · {error()}</span>}</Show>
          </p>
        )}
      </Show>
      <ChatView
        class="r-chat"
        items={items()}
        itemKey={(item) => item.key}
        renderItem={(item) => <Event event={item().event} response={response} store={props.store} />}
        empty={<p class="r-quiet">{response() ? "Your requests show here." : "Reading your requests…"}</p>}
        status={{
          label: thisRuns() ? `${request()?.ai ?? "The agent"} is working…` : null,
          attention: thisRuns() && waitingCount() > 0 ? { text: waitingCount() === 1 ? "1 approval waits on you" : `${waitingCount()} approvals wait on you`, onJump: () => document.querySelector(".r-approval")?.scrollIntoView() } : null,
        }}
        label="Your request"
        fieldLabel="Request"
        placeholder="Such as: open the Devin session in my last ping and tell me its PR"
        submitLabel="Ask"
        value={props.store.state.composer}
        onInput={(text) => props.store.type(text)}
        onSubmit={() => void props.store.startRequest()}
        running={running() !== null}
        onStop={running() ? () => void props.store.stopRequest(running()!) : undefined}
        stopDisabled={busy()}
        disabled={busy()}
        submitDisabled={busy() || running() !== null || props.store.state.composer.trim() === ""}
        disabledReason={running() !== null ? "Rotom runs one request at a time; stop this one or wait for it to end." : undefined}
        notice={
          <Show when={outcome() && outcome()!.state !== "running" && outcome()!.words !== ""}>
            <p class="r-outcome" role="status" data-failed={outcome()?.state === "failed" ? "" : undefined}>
              {outcome()?.words}
            </p>
          </Show>
        }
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

function Event(props: { event: Shown; response: Accessor<RequestResponse | null>; store: PageStore }) {
  const ai = () => props.response()?.request?.ai ?? "Agent";
  return (
    <>
      {(() => {
        const event = props.event;
        switch (event.type) {
          case "asked":
            return (
              <Message role="user" author="You" time={event.at}>
                <p class="r-chat-text">{event.text}</p>
              </Message>
            );
          case "message":
            return (
              <Message role="assistant" author={ai()} time={event.at}>
                <p class="r-chat-text">{event.text}</p>
              </Message>
            );
          case "step":
            return <Step as="div" title={event.title} status={STEP_WORDS[event.status] ?? event.status} tone={STEP_TONES[event.status] ?? "neutral"} note={event.detail ?? undefined} />;
          case "approval":
            return <Approval event={event} response={props.response} store={props.store} />;
          case "note":
            return (
              <Message role="system" time={event.at}>
                <p class="r-chat-text">{event.text}</p>
              </Message>
            );
          case "ended":
            return (
              <Message role="system" time={event.at}>
                <p class="r-chat-text" data-failed={event.state === "failed" ? "" : undefined}>
                  {event.state === "done" ? "The request ended." : `The request ${event.state}${event.error ? `: ${event.error}` : "."}`}
                </p>
              </Message>
            );
        }
      })()}
    </>
  );
}

/** An approval the agent asked for: its options while it waits, and else how it was answered. */
function Approval(props: { event: Extract<RequestEvent, { type: "approval" }>; response: Accessor<RequestResponse | null>; store: PageStore }) {
  const waiting = (): ApprovalView | undefined => props.response()?.approvals.find((approval) => approval.id === props.event.id);
  const answered = () => props.response()?.events.find((event): event is Extract<RequestEvent, { type: "answered" }> => event.type === "answered" && event.id === props.event.id);
  const outcome = () => props.store.state.requestOutcomes[props.event.id];
  const busy = () => outcome()?.state === "running";
  const guidance = () => props.store.state.guidance[props.event.id] ?? "";
  const status = () => {
    const shown = outcome();
    const done = answered();
    if (done) return `You answered: ${done.answer}${done.guidance ? `, with your guidance: ${done.guidance}` : ""}`;
    if (shown?.state === "running") return "Waiting for your confirmation in Prompting Time…";
    if (shown?.state === "cancelled") return "You cancelled the confirmation; nothing was answered.";
    if (shown?.state === "failed") return shown.words;
    if (!waiting()) return "It no longer waits.";
    return "";
  };
  return (
    <ApprovalCard
      class="r-approval"
      source={`${props.response()?.request?.ai ?? "The agent"} asks to run`}
      title={props.event.title}
      details={props.event.detail ? [{ term: "Detail", value: <span class="r-chat-text">{props.event.detail}</span> }] : undefined}
      actions={
        <Show when={waiting()}>
          {(approval) => (
            <>
              <For each={approval().options}>
                {(option) => (
                  <Button variant={option.kind.startsWith("allow") ? "primary" : "plain"} disabled={busy()} onClick={() => void props.store.answer(approval().request, approval().id, option.option_id)}>
                    {option.label}…
                  </Button>
                )}
              </For>
              <For each={approval().options.filter((option) => option.kind === "reject_once")}>
                {(option) => (
                  <div class="r-guide">
                    <TextField label="Guidance for the agent" hint="Rejects the call and sends your words to the agent." value={guidance()} disabled={busy()} onInput={(event) => props.store.guide(props.event.id, event.currentTarget.value)} />
                    <Button disabled={busy() || guidance().trim() === ""} onClick={() => void props.store.answer(approval().request, approval().id, option.option_id, true)}>
                      {option.label} with guidance…
                    </Button>
                  </div>
                )}
              </For>
            </>
          )}
        </Show>
      }
      status={status() || undefined}
    />
  );
}
