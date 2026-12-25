import { For, Show } from "solid-js";
import { Button } from "solid-ditto";
import type { TaskView } from "./api.gen";
import type { PageStore, RowAction, TaskAction } from "./store";

const LABELS: Record<RowAction, string> = { send: "Send…", reply: "Reply", redraft: "Redraft", skip: "Skip", open: "Open in Slack", done: "Done" };

const RUNNING: Record<TaskAction, string> = {
  send: "Waiting for your confirmation in Prompting Time…",
  reply: "Drafting… This can take a few minutes.",
  redraft: "Drafting… This can take a few minutes.",
  "edit-draft": "Saving the draft…",
  skip: "Skipping…",
  open: "Opening in Slack…",
  done: "Marking done…",
};

/** The ID of a task's row or title, which its buttons are described by. */
export const titleId = (task: TaskView) => `task-${task.id}`;

const isRowAction = (action: string): action is RowAction => Object.hasOwn(LABELS, action);

/** The row actions status gives the task, as buttons, less those in `omit`, which the page offers
 * elsewhere, and what became of the last action on it. Send runs only after Prompting Time's
 * confirmation. Each button is described by the element `describedBy` names, the task's row or
 * title, so a screen reader's list of buttons tells one row's Skip from another's. */
export function RowActions(props: { task: TaskView; store: PageStore; omit?: readonly RowAction[]; describedBy: string }) {
  const actions = () => props.task.row.actions.filter(isRowAction).filter((action) => !props.omit?.includes(action));
  // Send and Redraft save an edit left unsaved on the task page first, as its own buttons do.
  const run = (action: RowAction) => {
    const { id, draft } = props.task;
    if (action === "send") return props.store.sendDraft(id, draft);
    if (action === "redraft") return props.store.redraft(id, draft);
    return props.store.act(action, id);
  };
  const outcome = () => props.store.state.outcomes[props.task.id];
  const running = () => outcome()?.state === "running";
  const words = () => {
    const shown = outcome();
    if (!shown) return "";
    if (shown.state === "running") return RUNNING[shown.action];
    if (shown.state === "cancelled") return "You cancelled the confirmation; nothing was sent.";
    return shown.words;
  };
  return (
    <div class="r-actions">
      <Show when={actions().length > 0}>
        <div class="r-buttons">
          <For each={actions()}>
            {(action) => (
              <Button variant={action === "send" || (action === "reply" && props.task.row.group === "suggested") ? "primary" : "plain"} disabled={running()} aria-describedby={props.describedBy} onClick={() => void run(action)}>
                {LABELS[action]}
              </Button>
            )}
          </For>
        </div>
      </Show>
      <p class="r-outcome" role="status" data-failed={outcome()?.state === "failed" ? "" : undefined}>
        {words()}
      </p>
    </div>
  );
}
