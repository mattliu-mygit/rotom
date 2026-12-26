import { Show } from "solid-js";
import { Button } from "solid-ditto";
import type { LastPoll, PollView } from "./api.gen";
import { clockTime } from "./format";
import type { PageStore } from "./store";

/** What Rotom's polls do now: paused, not running, or polling on schedule with the next one's time.
 * Paused comes first, as in Prompting Time's row (`src/status.rs`), so the two say the same. */
export function scheduleWords(poll: PollView): string {
  if (poll.paused) return poll.running ? "Paused: Rotom polls only when you press Poll now." : "Paused, and not running, so Rotom doesn't poll. Prompting Time starts it.";
  if (!poll.running) return "Not running, so Rotom doesn't poll. Prompting Time starts it.";
  const next = poll.next_at ? ` · next ${clockTime(poll.next_at)}` : "";
  return `Polls every ${poll.every_minutes} min${next}`;
}

/** Why Poll now is off, or what it does: off until Rotom's state is read, and while Rotom doesn't run. */
export function pollNowTitle(poll: PollView | null): string {
  if (!poll) return "Waiting for Rotom's state before Poll now can poll.";
  if (!poll.running) return "Rotom isn't running, so nothing can poll; Prompting Time starts it.";
  return "Polls Slack now, also while paused.";
}

/** What Pause does: skips the scheduled polls, at once or, while Rotom doesn't run, from when
 * Prompting Time starts it, since `pause` only writes the file `rotom run` reads. */
export function pauseTitle(poll: PollView | null): string {
  if (!poll) return "Waiting for Rotom's state before Pause can pause.";
  if (!poll.running) return "Rotom isn't running; this skips its scheduled polls from when Prompting Time starts it, until you resume.";
  return "Skips the scheduled polls until you resume; Poll now still polls.";
}

/** How the last poll went, such as "Last poll 1:30 PM · 2 new". */
export function lastWords(last: LastPoll): string {
  const at = `Last poll ${clockTime(last.at)}`;
  if (last.added === null) return `${at} failed${last.error ? `: ${last.error}` : ""}`;
  const found = last.added === 0 ? "nothing new" : `${last.added} new`;
  return last.error ? `${at} · ${found}, but part of it failed: ${last.error}` : `${at} · ${found}`;
}

/**
 * The page's header: Rotom's name, how it polls (not running, paused, or every N minutes and when
 * next) and how its last poll went, with Poll now and Pause or Resume, Rotom's `round`, `pause`,
 * and `resume`. Prompting Time's row says the same; the header puts it beside the digest.
 */
export function Header(props: { store: PageStore }) {
  const poll = () => props.store.state.tasks?.poll ?? null;
  const outcome = () => props.store.state.pollOutcome;
  const busy = () => outcome()?.state === "running";
  // Poll now's "Rotom is polling now." holds until that poll is the last one.
  const said = () => {
    const shown = outcome();
    if (!shown || shown.state === "running" || !shown.words) return null;
    if (shown.state === "done" && shown.action === "round" && poll()?.last?.at !== shown.lastAt) return null;
    return shown;
  };
  return (
    <header class="r-header">
      <div class="r-header-line">
        <h1>Rotom</h1>
        <div class="r-buttons">
          <Button
            onClick={() => void props.store.poll("round")}
            disabled={!poll()?.running || busy()}
            title={pollNowTitle(poll())}
          >
            {busy() && outcome()?.action === "round" ? "Polling…" : "Poll now"}
          </Button>
          <Show
            when={poll()?.paused}
            fallback={
              <Button onClick={() => void props.store.poll("pause")} disabled={!poll() || busy()} title={pauseTitle(poll())}>
                {poll() && !poll()!.running ? "Pause on start" : "Pause"}
              </Button>
            }
          >
            <Button onClick={() => void props.store.poll("resume")} disabled={busy()} title={poll()?.running ? "Polls on schedule again." : "Rotom isn't running; this polls on schedule again from when Prompting Time starts it."}>
              {poll()?.running ? "Resume" : "Resume on start"}
            </Button>
          </Show>
        </div>
      </div>
      <Show when={poll()}>
        {(shown) => (
          <>
            <p class="r-quiet">{scheduleWords(shown())}</p>
            <Show when={shown().last}>{(last) => <p class={last().error ? "r-error" : "r-quiet"}>{lastWords(last())}</p>}</Show>
          </>
        )}
      </Show>
      <Show when={said()}>
        {(shown) => (
          <p class={shown().state === "failed" ? "r-error" : "r-quiet"} role={shown().state === "failed" ? "alert" : "status"}>
            {shown().words}
          </p>
        )}
      </Show>
    </header>
  );
}
