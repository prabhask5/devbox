import type { JSX } from "preact";
import { useEffect, useMemo, useRef } from "preact/hooks";
import { App } from "../App.tsx";
import type { Ui } from "../context.ts";
import { Devbox } from "../net/devbox.ts";
import { Http } from "../net/http.ts";
import { startWorker } from "../net/worker.ts";
import { say } from "../ui/slip.tsx";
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
  }, [backend]);
  useEffect(() => {
    if (!beside)
      startWorker(
        (path) => {
          ui.current?.go(path);
        },
        () => {
          say({
            text: "A new version is ready.",
            closes: true,
            mood: "good",
            key: "version",
            button: {
              label: "Reload",
              do: () => {
                location.reload();
              },
            },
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
