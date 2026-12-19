import { createStore } from "solid-js";
import { CallError, connectHost, type HostLink } from "solid-ditto/plugin-page";
import type { LogResponse, RequestResponse, TaskResponse, TasksResponse } from "./api.gen";

/** What a route shows: the digest at "/", one task at "/tasks/<id>", the action log at "/log", or
 * a request to the agent at "/request" (the newest) or "/request/<id>". Any other route, such as a
 * blocker's "/settings", shows the digest. */
export type Place = { kind: "digest" } | { kind: "task"; id: string } | { kind: "log" } | { kind: "request"; id: string | null };

export function placeOf(route: string): Place {
  if (route === "/log") return { kind: "log" };
  if (route === "/request") return { kind: "request", id: null };
  const request = /^\/request\/([^/]+)$/.exec(route);
  if (request) return { kind: "request", id: decodeURIComponent(request[1]) };
  const task = /^\/tasks\/([^/]+)$/.exec(route);
  if (task) return { kind: "task", id: decodeURIComponent(task[1]) };
  return { kind: "digest" };
}

/** The row actions, as the manifest's `status.item_actions` names them. */
export type RowAction = "send" | "reply" | "redraft" | "skip" | "open" | "done";

/** The actions the page runs on a task: the row actions, and saving a draft. */
export type TaskAction = RowAction | "edit-draft";

/** The page's actions on a request: starting one, stopping it, and answering its agent. */
export type RequestAction = "request" | "request-stop" | "request-answer";

/** What became of the last action on a task, which the page shows beside it. */
export type Outcome =
  | { state: "running"; action: TaskAction }
  | { state: "done"; action: TaskAction; words: string }
  | { state: "cancelled"; action: TaskAction }
  | { state: "failed"; action: TaskAction; words: string };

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
  /** The last action's outcome, by task ID. */
  outcomes: Record<string, Outcome>;
  /** A draft's text as edited on the page and not yet saved, by task ID. */
  edits: Record<string, string>;
  /** The note for a redraft as typed, by task ID. */
  notes: Record<string, string>;
  /** The request shown on the Request tab, or null until first read there. */
  request: RequestResponse | null;
  /** The request typed in the composer, not yet sent. */
  composer: string;
  /** The guidance typed for an approval, by approval ID. */
  guidance: Record<string, string>;
  /** What became of the last request action: "request" and "request-stop" under "request", an
   * answer under its approval's ID. */
  requestOutcomes: Record<string, { state: "running" | "done" | "cancelled" | "failed"; action: RequestAction; words: string }>;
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
  const [state, setState] = createStore<PageState>({ route: "/", tasks: null, task: null, log: null, loadError: null, outcomes: {}, edits: {}, notes: {}, request: null, composer: "", guidance: {}, requestOutcomes: {} });
  // The open route, and the drafts and notes typed, kept beside the store, whose changes apply only
  // at its next flush, so a click right after typing reads what was typed.
  let route = "/";
  const typed = { edits: {} as Record<string, string>, notes: {} as Record<string, string>, guidance: {} as Record<string, string>, composer: "" };
  // The saved draft each edit started from, or was last saved as, by task ID: once the task's
  // saved draft moves another way, such as a Redraft from Prompting Time's row, the edit is over.
  const editedFrom: Record<string, string | null> = {};
  let started = 0;
  const shown = { tasks: 0, log: 0, task: 0, request: 0 };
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
    if (place.kind === "request")
      (host.call("request-view", place.id ? ["--id", place.id] : []) as Promise<RequestResponse>).then(
        (request) => {
          if (route === asked && newest("request", number))
            setState((s) => {
              s.request = request;
              s.loadError = null;
            });
        },
        (error) => fail(asked, error),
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

  /** Runs action on task id with args after `--item <id>`, and reads again. Send asks Prompting
   * Time's confirmation first, which Prompting Time adds itself; a cancelled confirmation shows as
   * cancelled, not as a failure. Returns whether the action ran to its end. */
  async function act(action: TaskAction, id: string, args: string[] = []): Promise<boolean> {
    setState((s) => {
      s.outcomes[id] = { state: "running", action };
    });
    let outcome: Outcome;
    try {
      const printed = await host.call(action, ["--item", id, ...args]);
      outcome = { state: "done", action, words: typeof printed === "string" ? printed.trim() : "" };
    } catch (error) {
      outcome = error instanceof CallError && error.failure.stage === "cancelled" ? { state: "cancelled", action } : { state: "failed", action, words: message(error) };
    }
    setState((s) => {
      s.outcomes[id] = outcome;
    });
    read();
    return outcome.state === "done";
  }

  /** Runs a request action with args, keeping what became of it under `key`, then reads again.
   * An answer asks Prompting Time's confirmation first. Returns whether it ran to its end. */
  async function requestAct(action: RequestAction, key: string, args: string[]): Promise<boolean> {
    setState((s) => {
      s.requestOutcomes[key] = { state: "running", action, words: "" };
    });
    let outcome: PageState["requestOutcomes"][string];
    try {
      const printed = await host.call(action, args);
      outcome = { state: "done", action, words: typeof printed === "string" ? printed.trim() : "" };
    } catch (error) {
      outcome = error instanceof CallError && error.failure.stage === "cancelled" ? { state: "cancelled", action, words: "" } : { state: "failed", action, words: message(error) };
    }
    setState((s) => {
      s.requestOutcomes[key] = outcome;
    });
    read();
    return outcome.state === "done";
  }

  /** The page's edit of task id's draft, whose saved text is `saved`, while it is an edit of that
   * draft; undefined without one, or once the saved draft moved another way. */
  function editOf(id: string, saved: string | null): string | undefined {
    const text = state.edits[id];
    return text !== undefined && editedFrom[id] === saved ? text : undefined;
  }

  /** The draft of task id as shown: as edited on the page, else as saved. */
  function draftOf(id: string, saved: string | null): string {
    return editOf(id, saved) ?? saved ?? "";
  }

  function forget(kind: "edits" | "notes" | "guidance", id: string) {
    delete typed[kind][id];
    if (kind === "edits") delete editedFrom[id];
    setState((s) => {
      delete s[kind][id];
    });
  }

  /** Saves the page's edit of task id's draft, whose saved text is `saved`, with edit-draft, which
   * changes only Rotom's task file. The edit stays on the page, so the text doesn't jump back while
   * the task is read again; once read, it equals the saved draft. A blank edit isn't saved, since
   * Rotom refuses a blank draft: Send and Redraft then use the saved draft. Returns whether it
   * saved, or had nothing to save. */
  async function saveDraft(id: string, saved: string | null): Promise<boolean> {
    const text = editedFrom[id] === saved ? typed.edits[id] : undefined;
    if (text === undefined || text.trim() === "" || text === saved) return true;
    // "--" ends the options, so a draft starting with "-" is still the draft.
    return act("edit-draft", id, ["--", text]);
  }

  return {
    state,
    open,
    act,
    draftOf,
    editOf,
    saveDraft,
    /** Keeps the page's edit of task id's draft, whose saved text is `saved`, until it is saved. */
    edit: (id: string, text: string, saved: string | null) => {
      if (typed.edits[id] === undefined || editedFrom[id] !== saved) editedFrom[id] = saved;
      typed.edits[id] = text;
      setState((s) => {
        s.edits[id] = text;
      });
    },
    /** Keeps the note typed for task id's redraft. */
    note: (id: string, text: string) => {
      typed.notes[id] = text;
      setState((s) => {
        s.notes[id] = text;
      });
    },
    /** Saves an unsaved edit, then sends the draft as saved, after Prompting Time's confirmation.
     * Once sent, the edit goes, so a later draft in the same thread or DM shows as drafted. */
    sendDraft: async (id: string, saved: string | null) => {
      if ((await saveDraft(id, saved)) && (await act("send", id))) forget("edits", id);
    },
    /** Saves an unsaved edit, so the agent redrafts from it, then drafts task id's reply again,
     * following the note typed for it. A cleared box isn't saved, so the agent redrafts from the saved
     * draft. */
    redraft: async (id: string, saved: string | null) => {
      if (!(await saveDraft(id, saved))) return;
      const note = (typed.notes[id] ?? "").trim();
      const done = await act("redraft", id, note ? ["--note", note] : []);
      if (done) {
        forget("notes", id);
        forget("edits", id);
      }
    },
    /** Keeps the request typed in the composer. */
    type: (text: string) => {
      typed.composer = text;
      setState((s) => {
        s.composer = text;
      });
    },
    /** Hands the typed request to the agent, then shows the newest request; the box empties once
     * Rotom took it. */
    startRequest: async () => {
      const text = typed.composer.trim();
      if (!text) return;
      // "--" ends the options, so a request starting with "-" is still the request.
      if (await requestAct("request", "request", ["--", text])) {
        typed.composer = "";
        setState((s) => {
          s.composer = "";
        });
        if (route !== "/request") open("/request");
      }
    },
    /** Stops request id. */
    stopRequest: (id: string) => requestAct("request-stop", "request", ["--item", id]),
    /** Keeps the guidance typed for approval id. */
    guide: (id: string, text: string) => {
      typed.guidance[id] = text;
      setState((s) => {
        s.guidance[id] = text;
      });
    },
    /** Answers approval `approval` of request `request` with `option`, after Prompting Time's
     * confirmation; with guide, also sends the guidance typed for it. */
    answer: async (request: string, approval: string, option: string, guide = false) => {
      const guidance = (typed.guidance[approval] ?? "").trim();
      const args = [request, approval, option, ...(guide && guidance ? ["--guide", guidance] : [])];
      if (await requestAct("request-answer", approval, args) && guide) forget("guidance", approval);
    },
    /** Tells Prompting Time the page listens; it then sends the theme and the route to show. */
    ready: () => {
      host.ready();
      read();
    },
    dispose: () => host.close(),
  };
}
