// The opening's own thread: the page may be as busy with its start as it likes, and no frame waits for it.
import { runs } from "./opening-draw.ts";
import type { Said, Size } from "./opening-draw.ts";

let run: ReturnType<typeof runs> | undefined;
addEventListener("message", (e: MessageEvent<{ canvas?: OffscreenCanvas; size: Size }>) => {
  const { canvas, size } = e.data;
  if (canvas === undefined) run?.fit(size);
  else
    run = runs(canvas, size, (what: Said) => {
      (self as unknown as { postMessage: (m: Said) => void }).postMessage(what);
    });
});
