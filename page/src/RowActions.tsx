import { For, Show } from "solid-js";
import { Button } from "solid-ditto";
import type { TaskView } from "./api.gen";
import type { PageStore, RowAction } from "./store";

const LABELS: Record<RowAction, string> = { send: "Send…", skip: "Skip", open: "Open", done: "Done" };

const RUNNING: Record<RowAction, string> = {
  send: "Waiting for your confirmation in Prompting Time…",
  skip: "Skipping…",
  open: "Opening in Slack…",
  done: "Marking done…",
};

const isRowAction = (action: string): action is RowAction => Object.hasOwn(LABELS, action);

/** The row actions status gives the task, as buttons, and what became of the last one. Send runs
 * only after Prompting Time's confirmation. */
export function RowActions(props: { task: TaskView; store: PageStore }) {
  const actions = () => props.task.row.actions.filter(isRowAction);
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
              <Button variant={action === "send" ? "primary" : "plain"} disabled={running()} onClick={() => void props.store.act(action, props.task.id)}>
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
