import { For, Show } from "solid-js";
import { ArrowLeftIcon, Button, StatusDot } from "solid-ditto";
import type { TaskView } from "./api.gen";
import { entryWords, localTime, reasonWords, slackTime } from "./format";
import { RowActions } from "./RowActions";
import type { PageStore } from "./store";

const STATES: Record<TaskView["state"], string> = {
  ready: "Ready to send",
  failed: "Failed",
  done: "Done",
  skipped: "Skipped",
  open: "Open in Pings",
};

/** One task: its row's title and actions, where and when its message is, the message's text, the
 * Devin links found with their pull requests, its problem, and its history from the action log.
 * Slack's text is untrusted, so every part of it is drawn as text, never as HTML. */
export function TaskDetail(props: { store: PageStore; id: string }) {
  const answer = () => {
    const task = props.store.state.task;
    return task?.task.id === props.id ? task : null;
  };
  return (
    <article class="r-detail">
      <Button class="r-back" onClick={() => props.store.open("/")}>
        <ArrowLeftIcon /> Digest
      </Button>
      <Show when={answer()} fallback={<Show when={!props.store.state.loadError}><p class="r-quiet">Reading the task…</p></Show>}>
        {(shown) => (
          <>
            <h1>{shown().task.row.title}</h1>
            <p class="r-state">
              <StatusDot status={shown().task.row.dot} /> {STATES[shown().task.state]}
              <Show when={shown().task.closed === "read_in_slack"}> · you read it in Slack</Show>
            </p>
            <RowActions task={shown().task} store={props.store} />
            <dl class="r-facts">
              <dt>Where</dt>
              <dd>{shown().task.channel_label}</dd>
              <dt>When</dt>
              <dd>{slackTime(shown().task.ts)}</dd>
              <Show when={shown().task.from}>
                <dt>From</dt>
                <dd>{shown().task.from}</dd>
              </Show>
              <Show when={shown().task.reason}>
                {(reason) => (
                  <>
                    <dt>Why</dt>
                    <dd>
                      {reasonWords(reason())}
                      <Show when={shown().task.reaction}>{(emoji) => ` :${emoji()}:`}</Show>
                    </dd>
                  </>
                )}
              </Show>
              <dt>Slack link</dt>
              <dd class="r-mono">{shown().task.permalink}</dd>
            </dl>
            <Show when={shown().task.problem}>
              <section aria-labelledby="problem">
                <h2 id="problem">Problem</h2>
                <p class="r-problem">{shown().task.problem}</p>
              </section>
            </Show>
            <Show when={shown().task.text !== null}>
              <section aria-labelledby="message">
                <h2 id="message">Message</h2>
                <pre class="r-text">{shown().task.text}</pre>
              </section>
            </Show>
            <Show when={shown().task.links.length > 0}>
              <section aria-labelledby="links">
                <h2 id="links">Devin links</h2>
                <ul class="r-links">
                  <For each={shown().task.links}>
                    {(link) => (
                      <li>
                        <span class="r-mono">{link.url}</span>
                        <span class="r-mono">{link.pr ? `→ ${link.pr}` : "→ no pull request found"}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </section>
            </Show>
            <section aria-labelledby="history">
              <h2 id="history">History</h2>
              <ol class="r-history">
                <li>
                  <span class="r-time">{localTime(shown().task.created_at)}</span> Found by a poll
                </li>
                <For each={shown().history}>
                  {(entry) => (
                    <li data-failed={entry.ok ? undefined : ""}>
                      <span class="r-time">{localTime(entry.at)}</span> {entryWords(entry)}
                    </li>
                  )}
                </For>
              </ol>
            </section>
          </>
        )}
      </Show>
    </article>
  );
}
