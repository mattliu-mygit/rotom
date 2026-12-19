import { createStore } from "solid-js";
import { CallError, connectHost, type HostLink } from "solid-ditto/plugin-page";
import type { LogResponse, TaskResponse, TasksResponse } from "./api.gen";

/** What a route shows: the digest at "/", one task at "/tasks/<id>", or the action log at "/log".
 * Any other route, such as a blocker's "/settings", shows the digest. */
export type Place = { kind: "digest" } | { kind: "task"; id: string } | { kind: "log" };

export function placeOf(route: string): Place {
  if (route === "/log") return { kind: "log" };
  const task = /^\/tasks\/([^/]+)$/.exec(route);
  if (task) return { kind: "task", id: decodeURIComponent(task[1]) };
  return { kind: "digest" };
}

/** The row actions, as the manifest's `status.item_actions` names them. */
export type RowAction = "send" | "skip" | "open" | "done";

/** What became of the last row action on a task, which the page shows beside it. */
export type Outcome =
  | { state: "running"; action: RowAction }
  | { state: "done"; action: RowAction; words: string }
  | { state: "cancelled"; action: RowAction }
  | { state: "failed"; action: RowAction; words: string };

export interface PageState {
  route: string;
  /** Every task, newest first, or null until first read. */
  tasks: TasksResponse | null;
  /** The open task with its history, or null while it is read or on another route. */
  task: TaskResponse | null;
  /** The action log's newest entries, or null until first read. */
  log: LogResponse | null;
  /** Why the last read of the route failed, or null. */
  loadError: string | null;
  /** The last row action's outcome, by task ID. */
  outcomes: Record<string, Outcome>;
}

export type PageStore = ReturnType<typeof createPageStore>;

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

/**
 * The page's state, read from Rotom through Prompting Time with page protocol 2: `tasks` and `log`
 * on every read, and `task --item <id>` while a task is open. It reads again when files in Rotom's
 * state folder change, and after each row action. Prompting Time runs a page's calls at once, so
 * two reads can answer in either order; each read takes the next number, and an answer older than
 * one already shown, or for a route the user left, is dropped.
 */
export function createPageStore(link: HostLink) {
  const [state, setState] = createStore<PageState>({ route: "/", tasks: null, task: null, log: null, loadError: null, outcomes: {} });
  // The open route, kept beside the store, whose changes apply only at its next flush.
  let route = "/";
  let started = 0;
  const shown = { tasks: 0, log: 0, task: 0 };
  const newest = (kind: keyof typeof shown, number: number) => {
    if (number < shown[kind]) return false;
    shown[kind] = number;
    return true;
  };

  const host = connectHost(link, {
    open: (opened) => open(opened),
    changed: () => read(),
  });

  function fail(asked: string, error: unknown) {
    if (route === asked)
      setState((s) => {
        s.loadError = message(error);
      });
  }

  function read() {
    const number = ++started;
    const asked = route;
    const place = placeOf(asked);
    (host.call("tasks") as Promise<TasksResponse>).then(
      (tasks) => {
        if (newest("tasks", number))
          setState((s) => {
            s.tasks = tasks;
            if (place.kind === "digest" && route === asked) s.loadError = null;
          });
      },
      (error) => place.kind !== "task" && fail(asked, error),
    );
    (host.call("log") as Promise<LogResponse>).then(
      (log) => {
        if (newest("log", number))
          setState((s) => {
            s.log = log;
            if (place.kind === "log" && route === asked) s.loadError = null;
          });
      },
      (error) => place.kind === "log" && fail(asked, error),
    );
    if (place.kind === "task")
      (host.call("task", ["--item", place.id]) as Promise<TaskResponse>).then(
        (task) => {
          if (route === asked && newest("task", number))
            setState((s) => {
              s.task = task;
              s.loadError = null;
            });
        },
        (error) => fail(asked, error),
      );
  }

  /** Shows route, as when Prompting Time opens a row's route or the user picks a tab, and reads. */
  function open(next: string) {
    if (next !== route) {
      route = next;
      setState((s) => {
        s.route = next;
        s.task = null;
        s.loadError = null;
      });
    }
    read();
  }

  /** Runs a row action on task id. Send asks Prompting Time's confirmation first, which Prompting
   * Time adds itself; a cancelled confirmation shows as cancelled, not as a failure. */
  async function act(action: RowAction, id: string) {
    setState((s) => {
      s.outcomes[id] = { state: "running", action };
    });
    let outcome: Outcome;
    try {
      const printed = await host.call(action, ["--item", id]);
      outcome = { state: "done", action, words: typeof printed === "string" ? printed.trim() : "" };
    } catch (error) {
      outcome = error instanceof CallError && error.failure.stage === "cancelled" ? { state: "cancelled", action } : { state: "failed", action, words: message(error) };
    }
    setState((s) => {
      s.outcomes[id] = outcome;
    });
    read();
  }

  return {
    state,
    open,
    act,
    /** Tells Prompting Time the page listens; it then sends the theme and the route to show. */
    ready: () => {
      host.ready();
      read();
    },
    dispose: () => host.close(),
  };
}
