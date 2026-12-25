import { Match, Show, Switch } from "solid-js";
import { Tabs } from "solid-ditto";
import { Digest } from "./Digest";
import { Header } from "./Header";
import { Log } from "./Log";
import { Request } from "./Request";
import { placeOf, type PageStore } from "./store";
import { TaskDetail } from "./TaskDetail";

const TABS = [
  { value: "digest", label: "Digest" },
  { value: "request", label: "Request" },
  { value: "log", label: "Log" },
];

/** Rotom's page: its header (how Rotom polls, Poll now, Pause), then the digest at "/", a task at
 * "/tasks/<id>" (which Prompting Time opens from a row), requests to the agent at "/request" (and
 * "/request/<id>", a request's row), and the action log at "/log". Prompting Time's
 * `open {route}` picks what shows. */
export function App(props: { store: PageStore }) {
  const place = () => placeOf(props.store.state.route);
  const taskId = () => {
    const shown = place();
    return shown.kind === "task" ? shown.id : null;
  };
  return (
    // The Request tab fills the page's height, its chat scrolling in its own box; the others grow
    // with their content.
    <main class="r-page" data-fill={place().kind === "request" ? "" : undefined}>
      <Header store={props.store} />
      <Tabs label="Rotom" tabs={TABS} value={place().kind === "log" || place().kind === "request" ? place().kind : "digest"} onChange={(value) => props.store.open(value === "log" ? "/log" : value === "request" ? "/request" : "/")}>
        <Show when={props.store.state.loadError}>
          {(error) => (
            <p class="r-error" role="alert">
              {error()}
            </p>
          )}
        </Show>
        <Switch>
          <Match when={taskId()} keyed>
            {(id: string) => <TaskDetail store={props.store} id={id} />}
          </Match>
          <Match when={place().kind === "request"}>
            <Request store={props.store} />
          </Match>
          <Match when={place().kind === "log"}>
            <Log store={props.store} />
          </Match>
          <Match when={true}>
            <Digest store={props.store} />
          </Match>
        </Switch>
      </Tabs>
    </main>
  );
}
