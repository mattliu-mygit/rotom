import { Button, Textarea, TextField } from "solid-ditto";
import type { TaskView } from "./api.gen";
import type { PageStore } from "./store";

/** A ping's drafted reply, to edit before sending: Save keeps the edit in Rotom's task file
 * (edit-draft), and Send… saves an unsaved edit first, then sends the draft through Prompting
 * Time's confirmation, which shows the exact text. Redraft asks the AI again, with a note. The
 * draft came from an agent that read Slack's text, so it is drawn as text in a text box. */
export function Draft(props: { task: TaskView; store: PageStore }) {
  const id = () => props.task.id;
  const text = () => props.store.draftOf(id(), props.task.draft);
  const edited = () => {
    const edit = props.store.editOf(id(), props.task.draft);
    return edit !== undefined && edit !== props.task.draft;
  };
  const busy = () => props.store.state.outcomes[id()]?.state === "running";
  const where = () => (props.task.thread_ts !== null || props.task.reason !== "dm" ? `in the thread in ${props.task.channel_label}` : `in ${props.task.channel_label}`);
  return (
    <section class="r-draft" aria-labelledby="draft">
      <h3 id="draft">Draft reply</h3>
      <Textarea label="Draft reply" grow rows={4} value={text()} disabled={busy()} onInput={(event) => props.store.edit(id(), event.currentTarget.value, props.task.draft)} />
      <p class="r-quiet">
        Send posts it as you {where()}, with the last line "sent by Rotom AI".{edited() ? " You have unsaved changes." : ""}
      </p>
      <div class="r-buttons">
        <Button disabled={busy() || !edited() || text().trim() === ""} onClick={() => void props.store.saveDraft(id(), props.task.draft)}>
          Save
        </Button>
        <Button variant="primary" disabled={busy() || text().trim() === ""} onClick={() => void props.store.sendDraft(id(), props.task.draft)}>
          Send…
        </Button>
      </div>
      <div class="r-redraft">
        <TextField label="Note for a redraft" hint="Optional, such as: shorter, and mention the deploy." value={props.store.state.notes[id()] ?? ""} disabled={busy()} onInput={(event) => props.store.note(id(), event.currentTarget.value)} />
        <Button disabled={busy()} onClick={() => void props.store.redraft(id(), props.task.draft)}>
          Redraft
        </Button>
      </div>
    </section>
  );
}
