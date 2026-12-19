import { Match, Show, Switch } from "solid-js";
import { Tabs } from "solid-ditto";
import { Digest } from "./Digest";
import { Log } from "./Log";
import { placeOf, type PageStore } from "./store";
import { TaskDetail } from "./TaskDetail";

const TABS = [
  { value: "digest", label: "Digest" },
  { value: "log", label: "Log" },
];

/** Rotom's page: the digest at "/", a task at "/tasks/<id>" (which Prompting Time opens from a
 * row), and the action log at "/log". Prompting Time's `open {route}` picks what shows. */
export function App(props: { store: PageStore }) {
  const place = () => placeOf(props.store.state.route);
  const taskId = () => {
    const shown = place();
    return shown.kind === "task" ? shown.id : null;
  };
  return (
    <div class="r-page">
      <Tabs label="Rotom" tabs={TABS} value={place().kind === "log" ? "log" : "digest"} onChange={(value) => props.store.open(value === "log" ? "/log" : "/")}>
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
          <Match when={place().kind === "log"}>
            <Log store={props.store} />
          </Match>
          <Match when={true}>
            <Digest store={props.store} />
          </Match>
        </Switch>
      </Tabs>
    </div>
  );
}
