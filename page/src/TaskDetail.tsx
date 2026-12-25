import { For, Show } from "solid-js";
import { ArrowLeftIcon, Button, formatLocalTime, StatusDot } from "solid-ditto";
import type { DevinLink, TaskView } from "./api.gen";
import { entryKey, entryWords, reasonWords, slackTime } from "./format";
import { Draft } from "./Draft";
import { RowActions, titleId } from "./RowActions";
import type { PageStore } from "./store";

const STATES: Record<TaskView["state"], string> = {
  ready: "Ready to send",
  failed: "Failed",
  done: "Done",
  skipped: "Skipped",
  open: "Open in Pings",
  drafting: "Drafting a reply",
};

/** One task: its row's title and actions, where and when its message is, the message's text, the
 * judge's suggestion, a ping's draft to edit and send, the Devin links found with their pull
 * requests, its problem, and its history from the action log. Slack's text, and the drafts and
 * suggestions written from it, are untrusted, so every part of them is drawn as text, never as
 * HTML. */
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
            <h2 class="r-title" id={titleId(shown().task)}>{shown().task.row.title}</h2>
            <p class="r-state">
              <StatusDot status={shown().task.row.dot} /> {STATES[shown().task.state]}
              <Show when={shown().task.closed === "read_in_slack"}> · you read it in Slack</Show>
            </p>
            <RowActions task={shown().task} store={props.store} describedBy={titleId(shown().task)} omit={hasDraft(shown().task) ? ["send", "redraft"] : []} />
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
                <h3 id="problem">Problem</h3>
                <p class="r-problem">{shown().task.problem}</p>
              </section>
            </Show>
            <Show when={shown().task.text !== null}>
              <section aria-labelledby="message">
                <h3 id="message">Message</h3>
                <pre class="r-text">{shown().task.text}</pre>
              </section>
            </Show>
            <Show when={shown().task.suggestion}>
              {(suggestion) => (
                <section aria-labelledby="suggestion">
                  <h3 id="suggestion">Suggestion</h3>
                  <p>
                    {suggestion().action === "reply" ? "Reply" : "Nothing to do"}: {suggestion().why}
                  </p>
                </section>
              )}
            </Show>
            <Show when={hasDraft(shown().task)}>
              <Draft task={shown().task} store={props.store} />
            </Show>
            <Show when={shown().task.state !== "ready" && shown().task.draft}>
              {(draft) => (
                <section aria-labelledby="sent">
                  <h3 id="sent">{shown().task.reply_ts ? "Reply sent" : "Draft"}</h3>
                  <pre class="r-text">{draft()}</pre>
                </section>
              )}
            </Show>
            <Show when={shown().task.links.length > 0}>
              <section aria-labelledby="links">
                <h3 id="links">Devin links</h3>
                <ul class="r-links">
                  <For each={shown().task.links} keyed={(link: DevinLink) => link.url}>
                    {(link) => (
                      <li>
                        <span class="r-mono">{link().url}</span>
                        <span class="r-mono">{link().prs.length > 0 ? `→ ${link().prs.join(", ")}` : "→ no pull request found"}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </section>
            </Show>
            <section aria-labelledby="history">
              <h3 id="history">History</h3>
              <ol class="r-history">
                <li>
                  <span class="r-time">{formatLocalTime(shown().task.created_at)}</span> Found by a poll
                </li>
                <For each={shown().history} keyed={entryKey}>
                  {(entry) => (
                    <li data-failed={entry().ok ? undefined : ""}>
                      <span class="r-time">{formatLocalTime(entry().at)}</span> {entryWords(entry())}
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

/** Whether the task is a ping whose draft waits to be edited and sent. */
const hasDraft = (task: TaskView) => task.kind === "ping" && task.state === "ready" && task.draft !== null;
