import { fireEvent, waitFor, within } from "@testing-library/dom";
import { CallError } from "solid-ditto/plugin-page";
import { describe, expect, it } from "vitest";
import type { PollView, TasksResponse } from "./api.gen";
import { logOf, openPing, pollingAs, POLLING } from "./fixtures";
import { clockTime } from "./format";
import { lastWords, scheduleWords } from "./Header";
import { renderWithFakeHost } from "./test/host";
import appCss from "./app.css?raw";

/** A fake Rotom whose `round`, `pause`, and `resume` change its poll state as Rotom's do, keeping
 * every call. */
function rotom(poll: Partial<PollView> = {}) {
  const fake = { poll: { ...POLLING, ...poll } as PollView, calls: [] as string[], roundFails: null as string | null };
  const actions = {
    tasks: (): TasksResponse => pollingAs(fake.poll, openPing),
    log: () => logOf([]),
    round: () => {
      fake.calls.push("round");
      if (fake.roundFails) throw new CallError(fake.roundFails, { stage: "run", exit_code: 1, stderr: `rotom: ${fake.roundFails}\n` });
      return "Rotom is polling now.\n";
    },
    pause: () => (fake.calls.push("pause"), (fake.poll = { ...fake.poll, paused: true }), ""),
    resume: () => (fake.calls.push("resume"), (fake.poll = { ...fake.poll, paused: false }), ""),
  };
  return { fake, actions };
}

const header = (container: HTMLElement) => container.querySelector("header")!;

describe("the header", () => {
  it("names Rotom in the page's h1, in its main landmark, and says how it polls and how the last poll went", async () => {
    const { actions } = rotom();
    const { container } = renderWithFakeHost({ actions });
    const top = await within(container).findByRole("heading", { level: 1, name: "Rotom" });
    expect(top.closest("main")).not.toBeNull();
    await within(header(container)).findByText(`Polls every 10 min · next ${clockTime(POLLING.next_at!)}`);
    expect(header(container)).toHaveTextContent(`Last poll ${clockTime(POLLING.last!.at)} · 2 new`);
    expect(within(header(container)).getByRole("button", { name: "Poll now" })).toBeEnabled();
    expect(within(header(container)).getByRole("button", { name: "Pause" })).toBeEnabled();
  });

  it("Poll now runs round and says so until that poll is the last one", async () => {
    const { fake, actions } = rotom();
    const { container, host } = renderWithFakeHost({ actions });
    await within(header(container)).findByText(/^Polls every/);
    fireEvent.click(within(header(container)).getByRole("button", { name: "Poll now" }));
    await within(header(container)).findByRole("status");
    expect(within(header(container)).getByRole("status")).toHaveTextContent("Rotom is polling now.");
    expect(fake.calls).toEqual(["round"]);

    fake.poll = { ...fake.poll, last: { at: "2026-12-18T09:41:00Z", trigger: "round", added: 0, error: null } };
    host.send({ type: "changed", files: ["last-poll"] });
    await within(header(container)).findByText(`Last poll ${clockTime("2026-12-18T09:41:00Z")} · nothing new`);
    expect(within(header(container)).queryByRole("status")).toBeNull();
  });

  it("Pause runs pause and shows Resume, which resumes", async () => {
    const { fake, actions } = rotom();
    const { container } = renderWithFakeHost({ actions });
    await within(header(container)).findByText(/^Polls every/);
    fireEvent.click(within(header(container)).getByRole("button", { name: "Pause" }));
    await within(header(container)).findByText("Paused: Rotom polls only when you press Poll now.");
    // Poll now still polls while paused.
    expect(within(header(container)).getByRole("button", { name: "Poll now" })).toBeEnabled();
    fireEvent.click(within(header(container)).getByRole("button", { name: "Resume" }));
    await within(header(container)).findByRole("button", { name: "Pause" });
    expect(header(container)).toHaveTextContent("Polls every 10 min");
    expect(fake.calls).toEqual(["pause", "resume"]);
  });

  it("opens paused with Resume, and Poll now still polls", async () => {
    const { fake, actions } = rotom({ paused: true });
    const { container } = renderWithFakeHost({ actions });
    await within(header(container)).findByText("Paused: Rotom polls only when you press Poll now.");
    expect(within(header(container)).queryByRole("button", { name: "Pause" })).toBeNull();
    expect(within(header(container)).getByRole("button", { name: "Resume" })).toBeEnabled();
    fireEvent.click(within(header(container)).getByRole("button", { name: "Poll now" }));
    await waitFor(() => expect(fake.calls).toEqual(["round"]));
  });

  it("in a narrow pane, wraps Poll now and Pause under the name rather than past the edge", () => {
    const css = appCss.replace(/\/\*[\s\S]*?\*\//g, "");
    const rule = (selector: string) => new RegExp(`(^|\\})\\s*${selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\{([^}]*)\\}`).exec(css)?.[2] ?? "";
    expect(rule(".r-header-line")).toMatch(/display:\s*flex/);
    expect(rule(".r-header-line")).toMatch(/flex-wrap:\s*wrap/);
    expect(rule(".r-buttons")).toMatch(/flex-wrap:\s*wrap/);
  });

  it("while Rotom doesn't run, says so and turns Poll now off, saying why", async () => {
    const { actions } = rotom({ running: false });
    const { container } = renderWithFakeHost({ actions });
    await within(header(container)).findByText("Not running, so Rotom doesn't poll. Prompting Time starts it.");
    const pollNow = within(header(container)).getByRole("button", { name: "Poll now" });
    expect(pollNow).toBeDisabled();
    expect(pollNow.getAttribute("title")).toMatch(/isn't running/);
    // Pause still writes the file `rotom run` reads as it starts, so it stays on, saying it applies from then.
    const pause = within(header(container)).getByRole("button", { name: "Pause on start" });
    expect(pause).toBeEnabled();
    expect(pause.getAttribute("title")).toBe("Rotom isn't running; this skips its scheduled polls from when Prompting Time starts it, until you resume.");
  });

  it("while Rotom doesn't run, Pause on start pauses, and Resume on start resumes", async () => {
    const { fake, actions } = rotom({ running: false });
    const { container } = renderWithFakeHost({ actions });
    fireEvent.click(await within(header(container)).findByRole("button", { name: "Pause on start" }));
    await within(header(container)).findByText("Paused, and not running, so Rotom doesn't poll. Prompting Time starts it.");
    fireEvent.click(within(header(container)).getByRole("button", { name: "Resume on start" }));
    await within(header(container)).findByRole("button", { name: "Pause on start" });
    expect(fake.calls).toEqual(["pause", "resume"]);
  });

  it("while Rotom's state is still being read, turns Poll now off and says it waits for that state", async () => {
    const { actions } = rotom();
    const { container } = renderWithFakeHost({ actions: { ...actions, tasks: () => new Promise<TasksResponse>(() => {}) } });
    const pollNow = await within(header(container)).findByRole("button", { name: "Poll now" });
    expect(pollNow).toBeDisabled();
    expect(pollNow.getAttribute("title")).toBe("Waiting for Rotom's state before Poll now can poll.");
    const pause = within(header(container)).getByRole("button", { name: "Pause" });
    expect(pause).toBeDisabled();
    expect(pause.getAttribute("title")).toBe("Waiting for Rotom's state before Pause can pause.");
  });

  it("stopped and paused, says Paused as Prompting Time's row does, with Poll now off", async () => {
    const { actions } = rotom({ running: false, paused: true });
    const { container } = renderWithFakeHost({ actions });
    // Poll now is off, so the line doesn't point at it.
    await within(header(container)).findByText("Paused, and not running, so Rotom doesn't poll. Prompting Time starts it.");
    expect(header(container)).not.toHaveTextContent("Poll now.");
    const pollNow = within(header(container)).getByRole("button", { name: "Poll now" });
    expect(pollNow).toBeDisabled();
    expect(pollNow.getAttribute("title")).toMatch(/isn't running/);
    // Resume, like Pause, applies from when Prompting Time starts Rotom, and says so.
    const resume = within(header(container)).getByRole("button", { name: "Resume on start" });
    expect(resume).toBeEnabled();
    expect(resume.getAttribute("title")).toBe("Rotom isn't running; this polls on schedule again from when Prompting Time starts it.");
  });

  it("shows a failed Poll now and a failed last poll in red", async () => {
    const { fake, actions } = rotom({ last: { at: POLLING.last!.at, trigger: "schedule", added: null, error: "Slack said invalid_auth" } });
    fake.roundFails = "Rotom isn't running, so nothing can poll; start it in Prompting Time";
    const { container } = renderWithFakeHost({ actions });
    const last = await within(header(container)).findByText(/failed: Slack said invalid_auth/);
    expect(within(header(container)).getByRole("button", { name: "Poll now" })).toBeEnabled();
    expect(last).toHaveClass("r-error");
    fireEvent.click(within(header(container)).getByRole("button", { name: "Poll now" }));
    const alert = await within(header(container)).findByRole("alert");
    expect(alert).toHaveTextContent("Rotom isn't running");
    expect(alert).toHaveClass("r-error");
  });
});

describe("the header's words", () => {
  it("say what the polls do and how the last went", () => {
    expect(scheduleWords({ ...POLLING, next_at: null })).toBe("Polls every 10 min");
    expect(scheduleWords({ ...POLLING, paused: true })).toMatch(/^Paused/);
    expect(scheduleWords({ ...POLLING, running: false })).toMatch(/^Not running/);
    // Paused before not running, as Prompting Time's row says.
    expect(scheduleWords({ ...POLLING, running: false, paused: true })).toBe("Paused, and not running, so Rotom doesn't poll. Prompting Time starts it.");
    const at = POLLING.last!.at;
    expect(lastWords({ at, trigger: "round", added: 1, error: null })).toBe(`Last poll ${clockTime(at)} · 1 new`);
    expect(lastWords({ at, trigger: "round", added: 3, error: "Threads: ratelimited" })).toBe(`Last poll ${clockTime(at)} · 3 new, but part of it failed: Threads: ratelimited`);
    expect(lastWords({ at, trigger: "round", added: null, error: null })).toBe(`Last poll ${clockTime(at)} failed`);
  });

  it("give a time today as its clock time, another day's with its date", () => {
    const now = new Date(2026, 11, 18, 15, 0);
    expect(clockTime(new Date(2026, 11, 18, 13, 40).toISOString(), now)).not.toMatch(/Dec/);
    expect(clockTime(new Date(2026, 11, 17, 13, 40).toISOString(), now)).toMatch(/Dec 17/);
    expect(clockTime("not a time", now)).toBe("not a time");
  });
});
