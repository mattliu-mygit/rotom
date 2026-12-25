import { createStore, reconcile, snapshot } from "solid-js";
import type { AgentChoice, AgentChoices, Ai, ChatList, ChatReply } from "solid-ditto/chat";
import { CallError, connectHost, createReader, type HostLink } from "solid-ditto/plugin-page";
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

/** The header's actions on Rotom's polls: Poll now, Pause, and Resume. */
export type PollAction = "round" | "pause" | "resume";

/** The page's actions on a request: starting one, stopping it, answering its agent, and choosing
 * the next one's model. */
export type RequestAction = "request" | "request-stop" | "request-answer" | "request-choose";

/** What became of the last action on a task, which the page shows beside it. */
export type Outcome =
  | { state: "running"; action: TaskAction }
  | { state: "done"; action: TaskAction; words: string }
  | { state: "cancelled"; action: TaskAction }
  | { state: "failed"; action: TaskAction; words: string };

/** How many of a request's chat items the page reads at a time: the newest at first and on each
 * change, then older ones as the reader asks (eevee-chat's `WINDOW_DEFAULT`). */
export const CHAT_WINDOW = 80;

/** The most items one `request-view` returns (eevee-chat's `WINDOW_MAX`). */
export const CHAT_WINDOW_MAX = 500;

/**
 * The request `held` with the chat items of the window `read` put in by seq (an item changes in
 * place, keeping its seq, so the read's replaces the held one): one run of items from the oldest
 * held or read to the newest. A read of another request, or a window that doesn't meet the items
 * held, as when more than a window's items came between two reads, is the read alone. The rest
 * (the request, its chat's status and queue, what runs) is the read's, or with `keepHead` the held
 * one's, for an older window read while newer reads may have landed.
 */
export function mergeRequest(held: RequestResponse | null, read: RequestResponse, keepHead = false): RequestResponse {
  const same = held !== null && held.request !== null && held.request.id === read.request?.id;
  const was = same ? held.chat : null;
  const got = read.chat;
  if (!was || !got || !held) return read;
  const wasEnd = was.first_seq + was.items.length;
  const gotEnd = got.first_seq + got.items.length;
  if (got.first_seq > wasEnd || gotEnd < was.first_seq) return read;
  const first = Math.min(was.first_seq, got.first_seq);
  const end = Math.max(wasEnd, gotEnd);
  const items = [];
  for (let seq = first; seq < end; seq++) items.push(seq >= got.first_seq && seq < gotEnd ? got.items[seq - got.first_seq] : was.items[seq - was.first_seq]);
  const head = keepHead ? held : read;
  const chat = keepHead ? was : got;
  return { ...head, chat: { ...chat, items, first_seq: first, has_older: first > 0, has_newer: end < chat.total, total: chat.total } };
}

/** The arguments of request-view for the window of `limit` items before `before`, or the newest,
 * of the request `id`, or the newest request. */
export function windowArgs(limit: number, before: number | null = null, id: string | null = null): string[] {
  return [...(id ? ["--id", id] : []), ...(before !== null ? ["--before", String(before)] : []), "--limit", String(limit)];
}

/** What a change to `files` in Rotom's state folder makes the page read again: the tasks for a
 * task's file, the log for log.jsonl, the request for its chats, the list of them, or the next
 * one's choice; nothing for the poll's schedule and cursor, locks, Cua's files, confirmation
 * requests, secrets, and caches; everything for any other file, or for an unknown change. */
export function readsFor(files: readonly string[] | null): { tasks: boolean; log: boolean; request: boolean } {
  if (files === null || files.length === 0) return { tasks: true, log: true, request: true };
  const under = (file: string, ...names: string[]) => names.some((name) => file === name || file.startsWith(`${name}/`) || file.startsWith(`${name}.`));
  const isTasks = (file: string) => file.startsWith("tasks/");
  const isLog = (file: string) => under(file, "log.jsonl");
  const isRequest = (file: string) => under(file, "chats", "request-chats", "request-choice.json");
  // How Rotom polls comes with the tasks (`TasksResponse.poll`).
  const isPoll = (file: string) => under(file, "next-poll", "last-poll", "paused", "run.lock");
  const quiet = (file: string) => under(file, "poll-now", "slack-cursor", "locks", "request.lock", "requests", "secrets", "choices", "devin-pages.json") || file.startsWith("cua");
  const other = files.some((file) => !isTasks(file) && !isPoll(file) && !isLog(file) && !isRequest(file) && !quiet(file));
  return { tasks: other || files.some((file) => isTasks(file) || isPoll(file)), log: other || files.some(isLog), request: other || files.some(isRequest) };
}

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
  /** The request shown on the Request tab, or null until first read there: its chat's newest
   * `CHAT_WINDOW` items, and the older ones the reader asked for (`loadOlder`), one run by seq. */
  request: RequestResponse | null;
  /** What became of the last request action, or null before one. */
  requestOutcome: { state: "running" | "done" | "cancelled" | "failed"; action: RequestAction; words: string } | null;
  /** What became of the header's last Poll now, Pause, or Resume, or null before one, with the
   * time of the last poll when it ran (`lastAt`), so the header tells when Poll now's poll is done. */
  pollOutcome: { state: "running" | "done" | "failed"; action: PollAction; words: string; lastAt: string | null } | null;
}

export type PageStore = ReturnType<typeof createPageStore>;

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

/**
 * The page's state, read from Rotom through Prompting Time with page protocol 2: `tasks` and `log`
 * on every read, and `task --item <id>` while a task is open. It reads again what files changed in
 * Rotom's state folder affect (`readsFor`), and everything after each row action. Prompting Time
 * runs a page's calls at once, so two reads can answer in either order; each read takes the next
 * number, and an answer older than one already shown, or for a route the user left, is dropped.
 */
export function createPageStore(link: HostLink) {
  const [state, setState] = createStore<PageState>({ route: "/", tasks: null, task: null, log: null, loadError: null, outcomes: {}, edits: {}, notes: {}, request: null, requestOutcome: null, pollOutcome: null });
  // The open route, and the drafts and notes typed, kept beside the store, whose changes apply only
  // at its next flush, so a click right after typing reads what was typed.
  let route = "/";
  const typed = { edits: {} as Record<string, string>, notes: {} as Record<string, string> };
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
    changed: (files) => read(readsFor(files)),
  });
  /** Reads through the host without piling up identical reads, as change notices come faster than
   * a read answers while a request's agent works. */
  const reader = createReader(host);

  function fail(asked: string, error: unknown) {
    if (route === asked)
      setState((s) => {
        s.loadError = message(error);
      });
  }

  /** Reads what `what` names, everything by default: the tasks, the log, and the open task when
   * either changed, and the request on the Request tab. */
  function read(what = { tasks: true, log: true, request: true }) {
    const number = ++started;
    const asked = route;
    const place = placeOf(asked);
    if (what.tasks) readTasks(number, asked, place);
    if (what.log) readLog(number, asked, place);
    if (place.kind === "request" && what.request) readRequest(number, asked, place.id);
    if (place.kind === "task" && (what.tasks || what.log))
      (reader.read("task", ["--item", place.id]) as Promise<TaskResponse>).then(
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

  function readTasks(number: number, asked: string, place: Place) {
    (reader.read("tasks") as Promise<TasksResponse>).then(
      (tasks) => {
        if (newest("tasks", number))
          setState((s) => {
            // Reconciled, not replaced: a task that didn't change keeps its row as it was.
            if (s.tasks) reconcile(tasks, "id")(s.tasks);
            else s.tasks = tasks;
            if (place.kind === "digest" && route === asked) s.loadError = null;
          });
      },
      (error) => place.kind !== "task" && fail(asked, error),
    );
  }

  function readLog(number: number, asked: string, place: Place) {
    (reader.read("log") as Promise<LogResponse>).then(
      (log) => {
        if (newest("log", number))
          setState((s) => {
            s.log = log;
            if (place.kind === "log" && route === asked) s.loadError = null;
          });
      },
      (error) => place.kind === "log" && fail(asked, error),
    );
  }

  /** Puts the requests `reads` printed, windows of its chat, the newest first, into the request
   * shown (`mergeRequest`); the request and its chat's state are the newest window's, as an older
   * window is read after it. Reconciled, not replaced, so the conversation redraws only the items
   * that changed. */
  function showRequest(...reads: RequestResponse[]) {
    const held = state.request ? snapshot(state.request) : null;
    const request = reads.reduce<RequestResponse | null>((merged, read, at) => mergeRequest(merged, read, at > 0), held)!;
    setState((s) => {
      if (s.request?.request && s.request.request.id === request.request?.id) reconcile(request, "id")(s.request);
      else s.request = request;
      s.loadError = null;
    });
  }

  /**
   * Reads the request `id` names, or the newest: its chat's newest `CHAT_WINDOW` items, and the
   * older items the page holds of it, since an answered approval or a finished step changes in
   * place; at most `CHAT_WINDOW_MAX` a read, as eevee-chat's use-eevee skill says. Without older
   * items held, one read.
   */
  function readRequest(number: number, asked: string, id: string | null) {
    (async () => {
      const newestRead = (await reader.read("request-view", windowArgs(CHAT_WINDOW, null, id))) as RequestResponse;
      const reads = [newestRead];
      const held = state.request?.chat;
      const shownId = newestRead.request?.id ?? null;
      if (held && shownId !== null && state.request?.request?.id === shownId && newestRead.chat) {
        // From the newest window down to the oldest item held, while they meet.
        for (let before = newestRead.chat.first_seq; before > held.first_seq && before <= held.first_seq + held.items.length; ) {
          const limit = Math.min(CHAT_WINDOW_MAX, before - held.first_seq);
          reads.push((await reader.read("request-view", windowArgs(limit, before, shownId))) as RequestResponse);
          before -= limit;
        }
      }
      if (route === asked && newest("request", number)) showRequest(...reads);
    })().catch((error) => fail(asked, error));
  }

  /** Reads the `CHAT_WINDOW` items before the oldest the page holds of the request shown, for the
   * conversation's Show older (Ditto's AgentChat `onLoadOlder`); rejects when the read fails,
   * after saying why. */
  async function loadOlder() {
    const id = state.request?.request?.id;
    const held = state.request?.chat;
    if (!id || !held?.has_older) return;
    try {
      const older = (await reader.read("request-view", windowArgs(CHAT_WINDOW, held.first_seq, id))) as RequestResponse;
      if (state.request?.request?.id !== id) return;
      const request = mergeRequest(snapshot(state.request), older, true);
      setState((s) => {
        if (s.request) reconcile(request, "id")(s.request);
      });
    } catch (error) {
      setState((s) => {
        s.loadError = message(error);
      });
      throw error;
    }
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

  /** Runs a request action with args, keeping what became of it, then reads again. An answer asks
   * Prompting Time's confirmation first. Returns whether it ran to its end. */
  async function requestAct(action: RequestAction, args: string[]): Promise<boolean> {
    setState((s) => {
      s.requestOutcome = { state: "running", action, words: "" };
    });
    let outcome: NonNullable<PageState["requestOutcome"]>;
    try {
      const printed = await host.call(action, args);
      outcome = { state: "done", action, words: typeof printed === "string" ? printed.trim() : "" };
    } catch (error) {
      outcome = error instanceof CallError && error.failure.stage === "cancelled" ? { state: "cancelled", action, words: "" } : { state: "failed", action, words: message(error) };
    }
    setState((s) => {
      s.requestOutcome = outcome;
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

  function forget(kind: "edits" | "notes", id: string) {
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
    /** Hands `text` to the agent as a new request, then shows the newest request. Rotom runs one
     * at a time, so while one runs, nothing is sent and the page says why, quoting the text. */
    startRequest: async (text: string): Promise<boolean> => {
      text = text.trim();
      if (!text) return false;
      if (state.request?.running) {
        setState((s) => {
          s.requestOutcome = { state: "failed", action: "request", words: `Rotom runs one request at a time; stop this one or wait for it to end. Not sent: "${text}"` };
        });
        return false;
      }
      // "--" ends the options, so a request starting with "-" is still the request.
      const started = await requestAct("request", ["--", text]);
      if (started && route !== "/request") open("/request");
      return started;
    },
    /** A page of the requests, newest activity first, for the header's history: those whose
     * title holds `query`, after the cursor `before`. */
    listRequests: (query: string, before: string | null) =>
      host.call("request-list", [...(query ? ["--query", query] : []), ...(before ? ["--before", before] : [])]) as Promise<ChatList>,
    /** The models and efforts `ai` offers, for the picker; with `refresh`, asked of its CLI now. */
    choices: (ai: Ai, refresh: boolean) => host.call("request-choices", [...(refresh ? ["--refresh"] : []), ai]) as Promise<AgentChoices>,
    /** Chooses what the next request starts with. Returns whether Rotom took it; a refusal shows
     * where request actions' outcomes show. */
    choose: async (choice: AgentChoice): Promise<boolean> => {
      try {
        const next = (await host.call("request-choose", [JSON.stringify(choice)])) as AgentChoice;
        setState((s) => {
          if (s.request) s.request.next = next;
        });
        return true;
      } catch (error) {
        setState((s) => {
          s.requestOutcome = { state: "failed", action: "request-choose", words: message(error) };
        });
        return false;
      } finally {
        read();
      }
    },
    /** Whether the request shown has chat items older than those the page holds. */
    hasOlder: () => state.request?.chat?.has_older ?? false,
    /** Reads the request's chat items before the oldest held (loadOlder). */
    loadOlder,
    /** Stops request id. */
    stopRequest: (id: string) => requestAct("request-stop", ["--item", id]),
    /** Answers the approval or question `item` of request `request` with `reply`, after Prompting
     * Time's confirmation. */
    answer: (request: string, item: string, reply: ChatReply) => {
      const args = "option" in reply ? [reply.option, ...(reply.guidance ? ["--guide", reply.guidance] : [])] : reply.answers.flatMap((answer) => ["--answer", answer]);
      return requestAct("request-answer", [request, item, ...args]);
    },
    /** Runs Poll now, Pause, or Resume, keeping what became of it for the header, then reads
     * again, so the header shows the poll's state as Rotom has it. */
    poll: async (action: PollAction): Promise<void> => {
      const lastAt = state.tasks?.poll.last?.at ?? null;
      setState((s) => {
        s.pollOutcome = { state: "running", action, words: "", lastAt };
      });
      let outcome: NonNullable<PageState["pollOutcome"]>;
      try {
        const printed = await host.call(action, []);
        outcome = { state: "done", action, words: typeof printed === "string" ? printed.trim() : "", lastAt };
      } catch (error) {
        outcome = { state: "failed", action, words: message(error), lastAt };
      }
      setState((s) => {
        s.pollOutcome = outcome;
      });
      read({ tasks: true, log: false, request: false });
    },
    /** Tells Prompting Time the page listens; it then sends the theme and the route to show. */
    ready: () => {
      host.ready();
      read();
    },
    dispose: () => host.close(),
  };
}
