import type { JSX } from "preact";
import { useState } from "preact/hooks";
import { useUi } from "../context.ts";
import { later } from "../motion.ts";
import { ICON } from "./icons.tsx";

/** Something to take along: a press anywhere on it copies it, and its sign says that it did. */
export function Copy({
  text,
  shown = text,
  label,
  class: name = "",
}: {
  text: string;
  shown?: string;
  label?: string;
  class?: string;
}): JSX.Element {
  const { toast } = useUi();
  const [ok, set] = useState(false);
  return (
    <button
      type="button"
      data-local
      class={`copy9 ${name} ${ok ? "ok" : ""}`}
      aria-label={label ?? `Copy ${shown}`}
      onClick={() => {
        navigator.clipboard.writeText(text).then(
          () => {
            set(true);
            later(1600, () => {
              set(false);
            });
          },
          () => {
            toast("This browser does not let a page copy", { mood: "bad" });
          },
        );
      }}
    >
      <code>{shown}</code>
      <span class="cs9">
        {ICON.copy}
        {ICON.tick}
      </span>
    </button>
  );
}
