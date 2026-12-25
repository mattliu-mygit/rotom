import { onSettled } from "solid-js";
import { createFakeHost, type FakeHostOptions, type HostLink } from "solid-ditto/plugin-page";
import { App } from "../App";
import { createPageStore, type PageStore } from "../store";
import { render } from "./render";

/**
 * Renders the page wired to solid-ditto's fake Prompting Time. Messages go both ways through
 * structuredClone in a microtask, as postMessage delivers them.
 */
export function renderWithFakeHost(options: FakeHostOptions) {
  const host = createFakeHost(options);
  const link: HostLink = {
    post: (message) => queueMicrotask(() => host.post(structuredClone(message))),
    listen: (receive) => host.listen((data) => queueMicrotask(() => receive(data))),
  };
  let store!: PageStore;
  const container = render(() => {
    store = createPageStore(link);
    onSettled(() => {
      store.ready();
      return store.dispose;
    });
    return <App store={store} />;
  });
  return { host, container, store };
}
