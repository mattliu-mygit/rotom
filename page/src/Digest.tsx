import { For, Show } from "solid-js";
import { ChatIcon, ListRow, PullRequestIcon } from "solid-ditto";
import type { TaskView } from "./api.gen";
import { RowActions, titleId } from "./RowActions";
import type { PageStore } from "./store";

/** The manifest's `status.groups`, in their order; a test checks they match. */
export const GROUPS = [
  { id: "approval", title: "Waiting on your answer" },
  { id: "ready", title: "Ready to send" },
  { id: "suggested", title: "Suggested replies" },
  { id: "failed", title: "Failed" },
  { id: "pings", title: "Pings" },
  { id: "working", title: "Working" },
  { id: "done", title: "Done" },
] as const;

export const taskRoute = (id: string) => `/tasks/${encodeURIComponent(id)}`;

/** Every task, grouped as Prompting Time's sidebar groups them, newest first in each group, with
 * the same actions as the rows there. Unlike the sidebar, it lists them all, not the first 50. */
export function Digest(props: { store: PageStore }) {
  const tasks = () => props.store.state.tasks?.tasks ?? [];
  const inGroup = (group: string) => tasks().filter((task) => task.row.group === group);
  return (
    <Show when={props.store.state.tasks} fallback={<p class="r-quiet">Reading Rotom's tasks…</p>}>
      <Show when={tasks().length > 0} fallback={<p class="r-quiet">Nothing yet. After each poll, Rotom lists what it found in Slack here.</p>}>
        <For each={GROUPS}>
          {(group) => (
            <Show when={inGroup(group.id).length > 0}>
              <section class="r-group" aria-labelledby={`group-${group.id}`}>
                <h2 id={`group-${group.id}`}>
                  {group.title} <span class="r-count">{inGroup(group.id).length}</span>
                </h2>
                <ul>
                  <For each={inGroup(group.id)} keyed={(task: TaskView) => task.id}>
                    {(task) => (
                      <li class="r-row">
                        <ListRow
                          id={titleId(task())}
                          icon={task().kind === "link_swap" ? <PullRequestIcon /> : <ChatIcon />}
                          title={task().row.title}
                          meta={task().row.detail ?? undefined}
                          status={task().row.dot}
                          onClick={() => props.store.open(taskRoute(task().id))}
                        />
                        <RowActions task={task()} store={props.store} describedBy={titleId(task())} />
                      </li>
                    )}
                  </For>
                </ul>
              </section>
            </Show>
          )}
        </For>
      </Show>
    </Show>
  );
}
