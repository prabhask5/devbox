import type { JSX } from "preact";
import { useEffect, useMemo, useState } from "preact/hooks";
import { Power } from "../App.tsx";
import { UiContext, usePart } from "../context.ts";
import type { Ui } from "../context.ts";
import type { Devbox } from "../net/devbox.ts";
import { Slips, say as slip } from "../ui/slip.tsx";
import { Stage } from "./stages.tsx";

const KEY = "devrex-editor";

/** How often this page sent the browser on to the editor in the last half minute. */
function tries(now: number): number[] {
  try {
    const had = JSON.parse(sessionStorage.getItem(KEY) ?? "[]") as number[];
    return had.filter((t) => now - t < 30_000);
  } catch {
    return [];
  }
}

/** What stands at the editor's address while the editor can't: signing in, powering up, and then
 * the page that was asked for, with a cookie of this address handed over by DevRex's. */
export function Editor({ backend }: { backend: Devbox }): JSX.Element {
  const [bad, say] = useState<string>();
  const ui = useMemo<Ui>(
    () => ({
      store: backend.store,
      backend,
      phone: matchMedia(
        "(max-width: 899px), (max-width: 999px) and (max-height: 500px) and (pointer: coarse)",
      ).matches,
      now: Date.now,
      go: () => undefined,
      toast: (text) => {
        slip({ text, ms: 4000 });
      },
      refused: () => {
        slip({ text: "That was not done.", about: "Nothing was changed.", mood: "bad", ms: 6000 });
      },
      ask: () => undefined,
      begin: () => undefined,
      sheet: () => undefined,
      find: () => undefined,
    }),
    [backend],
  );
  const forget = (): void => {
    try {
      sessionStorage.removeItem(KEY);
    } catch {
      // Without storage there is nothing to forget.
    }
  };
  const open = (): void => {
    const now = Date.now();
    const had = tries(now);
    if (had.length >= 3) {
      say("The editor did not open. It may still be starting.");
      return;
    }
    try {
      sessionStorage.setItem(KEY, JSON.stringify([...had, now]));
    } catch {
      // Without storage it is tried each time.
    }
    // Asked at this address, the cookie is this address's already. An editor that is not there yet, or
    // just going, is asked for again a little later each time.
    if (backend.http.place.origin === "") {
      setTimeout(() => {
        location.reload();
      }, had.length * 700);
      return;
    }
    const next = location.pathname + location.search + location.hash;
    backend.http.call("POST", "auth/ticket", { next }).then(
      (v) => {
        location.replace((v as { url: string }).url);
      },
      (e: unknown) => {
        say(e instanceof Error ? e.message : "The editor did not open.");
      },
    );
  };
  return (
    <UiContext.Provider value={ui}>
      <div class={`app ${ui.phone ? "ph" : ""}`} data-night="1">
        {bad === undefined ? (
          <Power editor={open} />
        ) : (
          <Stage clip="fault" look="bad" title="The editor is not open" about={bad}>
            <Until
              away={() => {
                forget();
                say(undefined);
              }}
            />
            <div class="pk">
              <button
                type="button"
                class="btn p"
                onClick={() => {
                  forget();
                  location.reload();
                }}
              >
                Try again
              </button>
            </div>
          </Stage>
        )}
        <Slips />
      </div>
    </UiContext.Provider>
  );
}

/** devbox went to sleep meanwhile: that is what this page says then, with what wakes it. */
function Until({ away }: { away: () => void }): null {
  const state = usePart((s) => s.power.state);
  useEffect(() => {
    if (state !== "awake" && state !== "unknown") away();
  }, [state]);
  return null;
}
