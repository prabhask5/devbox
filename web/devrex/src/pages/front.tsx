import type { JSX } from "preact";
import { useEffect, useMemo, useRef } from "preact/hooks";
import { App } from "../App.tsx";
import type { Ui } from "../context.ts";
import { Devbox } from "../net/devbox.ts";
import { Http } from "../net/http.ts";
import { startWorker } from "../net/worker.ts";
import { Editor } from "./editor.tsx";

/** DevRex, over devbox's API: the app at its own address, and the way in at the editor's. */
export function Front({ api }: { api: string }): JSX.Element {
  const backend = useMemo(
    () =>
      new Devbox(new Http({ origin: api }), api !== "", (path) => {
        location.assign(path);
      }),
    [api],
  );
  const ui = useRef<Ui | undefined>(undefined);
  useEffect(() => {
    void backend.open();
  }, [backend]);
  useEffect(() => {
    if (api === "")
      startWorker((path) => {
        ui.current?.go(path);
      });
  }, [api]);
  if (api !== "") return <Editor backend={backend} />;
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
