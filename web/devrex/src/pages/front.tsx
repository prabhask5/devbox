import type { JSX } from "preact";
import { useEffect, useMemo, useRef } from "preact/hooks";
import { App } from "../App.tsx";
import { arrive } from "../arrival.ts";
import type { Ui } from "../context.ts";
import { Devbox } from "../net/devbox.ts";
import { Http } from "../net/http.ts";
import { startWorker } from "../net/worker.ts";
import { newVersion, offerHome } from "../ui/notices.ts";
import { Editor } from "./editor.tsx";

/** DevRex, over devbox's API: the app at its own address, and the way in at the editor's. */
export function Front({ api, beside }: { api: string; beside: boolean }): JSX.Element {
  const backend = useMemo(
    () =>
      new Devbox(new Http({ origin: api }), beside, (path) => {
        location.assign(path);
      }),
    [api, beside],
  );
  const ui = useRef<Ui | undefined>(undefined);
  useEffect(() => {
    void backend.open();
    if (beside) return;
    // Once somebody is in, and had a look.
    let id: ReturnType<typeof setTimeout> | undefined;
    const isIn = (): boolean =>
      backend.store.state.line === "live" && backend.store.state.gate === undefined;
    return backend.store.on(() => {
      if (isIn())
        id ??= setTimeout(() => {
          if (isIn()) offerHome();
          else id = undefined;
        }, 8000);
    });
  }, [backend]);
  useEffect(() => {
    if (beside) return;
    if (location.search.includes("sleeps="))
      history.replaceState(
        history.state,
        "",
        arrive(backend, backend.store, location.pathname + location.search),
      );
    startWorker(
      (path) => {
        ui.current?.go(arrive(backend, backend.store, path));
      },
      () => {
        newVersion(() => {
          location.reload();
        });
      },
    );
  }, [beside]);
  if (beside) return <Editor backend={backend} />;
  return (
    <App
      store={backend.store}
      backend={backend}
      base=""
      onUi={(now) => {
        ui.current = now;
      }}
    />
  );
}
