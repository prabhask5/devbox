import type { JSX } from "preact";
import { useEffect, useMemo } from "preact/hooks";
import { App } from "../App.tsx";
import { Devbox } from "../net/devbox.ts";
import { Http } from "../net/http.ts";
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
  useEffect(() => {
    void backend.open();
  }, [backend]);
  if (api !== "") return <Editor backend={backend} />;
  return <App store={backend.store} backend={backend} base="" />;
}
