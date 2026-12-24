import { For, Show } from "solid-js";
import { formatLocalTime } from "solid-ditto";
import { taskRoute } from "./Digest";
import { entryKey, entryWords } from "./format";
import type { PageStore } from "./store";

/** The action log, `log.jsonl`, newest first: each action Rotom took, with the task's title when
 * Rotom still has the task. `log` prints the newest 500; past that the page says how many more. */
export function Log(props: { store: PageStore }) {
  const titles = () => new Map((props.store.state.tasks?.tasks ?? []).map((task) => [task.id, task.row.title]));
  const log = () => props.store.state.log;
  return (
    <Show when={log()} fallback={<p class="r-quiet">Reading the action log…</p>}>
      {(shown) => (
        <>
          <Show when={shown().total > shown().entries.length}>
            <p class="r-quiet">
              The newest {shown().entries.length} of {shown().total} actions; the rest are in log.jsonl in Rotom's state folder.
            </p>
          </Show>
          <Show when={shown().entries.length > 0} fallback={<p class="r-quiet">Rotom hasn't acted on anything yet.</p>}>
            <ol class="r-history r-log">
              <For each={shown().entries} keyed={entryKey}>
                {(entry) => (
                  <li data-failed={entry().ok ? undefined : ""}>
                    <span class="r-time">{formatLocalTime(entry().at)}</span> <span>{entryWords(entry())}</span>
                    <Show when={entry().task}>
                      {(id) => (
                        <button type="button" class="r-link" onClick={() => props.store.open(taskRoute(id()))}>
                          {titles().get(id()) ?? id()}
                        </button>
                      )}
                    </Show>
                  </li>
                )}
              </For>
            </ol>
          </Show>
        </>
      )}
    </Show>
  );
}
