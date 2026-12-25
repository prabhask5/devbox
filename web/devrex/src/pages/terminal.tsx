import { SearchAddon } from "@xterm/addon-search";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { TerminalLine } from "../backend.ts";
import { usePart, useUi } from "../context.ts";
import { ICON } from "../ui/icons.tsx";

const THEME = {
  background: "#090c1a",
  foreground: "#dbe3f5",
  cursor: "#8fe8cf",
  cursorAccent: "#090c1a",
  selectionBackground: "#2b3460",
  black: "#1d2445",
  red: "#f2b0a9",
  green: "#8fe8cf",
  yellow: "#f3d596",
  blue: "#b1c3f8",
  magenta: "#c0b2f4",
  cyan: "#a8dcf2",
  white: "#dbe3f5",
  brightBlack: "#7c87a8",
  brightRed: "#f7c8c3",
  brightGreen: "#b4f1df",
  brightYellow: "#f8e4b8",
  brightBlue: "#cbd7fb",
  brightMagenta: "#d5ccf8",
  brightCyan: "#c6e8f7",
  brightWhite: "#f1f2fb",
};
const KEYS: Record<string, string> = {
  esc: "\u001b",
  tab: "\t",
  "↑": "\u001b[A",
  "↓": "\u001b[B",
  "←": "\u001b[D",
  "→": "\u001b[C",
};

/** A Rex terminal. It connects when it is first shown and stays connected while its page is open. */
export function Terminal({
  session,
  on,
  search = false,
}: {
  session: string;
  on: boolean;
  search?: boolean;
}): JSX.Element {
  const { backend, phone } = useUi();
  const keys = usePart((s) => s.settings?.keys) ?? ["esc", "tab", "ctrl", "↑", "↓", "|", "~", "/"];
  const host = useRef<HTMLDivElement>(null);
  const term = useRef<Xterm>(undefined);
  const line = useRef<TerminalLine>(undefined);
  const finder = useRef<SearchAddon>(undefined);
  const [seen, see] = useState(on);
  const [up, live] = useState(true);
  const [ctrl, hold] = useState(false);
  const [find, look] = useState<string>();
  const held = useRef(false);
  held.current = ctrl;
  useEffect(() => {
    if (on) see(true);
  }, [on]);

  useEffect(() => {
    if (!seen || host.current === null) return;
    const el = host.current;
    const t = new Xterm({
      theme: THEME,
      fontFamily: '"JetBrains Mono Variable","JetBrains Mono",ui-monospace,monospace',
      fontSize: phone ? 12 : 13,
      lineHeight: 1.35,
      cursorBlink: true,
      scrollback: 10_000,
      allowProposedApi: true,
      macOptionIsMeta: true,
    });
    const s = new SearchAddon();
    t.loadAddon(s);
    t.open(el);
    // The graphics card draws the website's large terminal where there is one. The phone's few
    // cells are drawn by the browser, which keeps them sharp at every density.
    if (!phone) {
      try {
        const gl = new WebglAddon();
        gl.onContextLoss(() => {
          gl.dispose();
        });
        t.loadAddon(gl);
      } catch {
        /* drawn by the browser */
      }
    }
    term.current = t;
    finder.current = s;
    const l = backend.terminal(session, {
      screen: (d) => {
        t.reset();
        t.write(d);
      },
      data: (d) => {
        t.write(d);
      },
      line: live,
      ended: () => {
        t.write("\r\n\u001b[2mThis terminal has ended.\u001b[0m\r\n");
      },
    });
    line.current = l;
    t.onData((d) => {
      if (held.current && d.length === 1) {
        hold(false);
        l.write(String.fromCharCode(d.toUpperCase().charCodeAt(0) & 31));
      } else l.write(d);
    });
    const fit = (): void => {
      const cell = el.querySelector(".xterm-screen")?.getBoundingClientRect();
      if (cell === undefined || cell.width === 0 || el.clientWidth === 0) return;
      const cols = Math.max(20, Math.floor(el.clientWidth / (cell.width / t.cols)));
      const rows = Math.max(5, Math.floor(el.clientHeight / (cell.height / t.rows)));
      if (cols !== t.cols || rows !== t.rows) {
        t.resize(cols, rows);
        l.resize(cols, rows);
      }
    };
    const o = new ResizeObserver(fit);
    o.observe(el);
    void document.fonts.ready.then(() => {
      t.clearTextureAtlas();
      fit();
    });
    return () => {
      o.disconnect();
      l.close();
      t.dispose();
    };
  }, [seen, session]);

  useEffect(() => {
    if (on && !phone) term.current?.focus();
  }, [on, seen]);

  return (
    <div class={`term ${up ? "" : "waits"}`} aria-label="Terminal">
      <div class="xt" ref={host} />
      {search && !phone ? (
        <div class="tfind">
          {find === undefined ? (
            <button
              type="button"
              class="btn"
              onClick={() => {
                look("");
              }}
            >
              {ICON.search}Search scrollback
            </button>
          ) : (
            <input
              ref={(e) => {
                if (find === "") e?.focus();
              }}
              type="search"
              value={find}
              placeholder="Search scrollback"
              aria-label="Search scrollback"
              onInput={(e) => {
                look(e.currentTarget.value);
                finder.current?.findPrevious(e.currentTarget.value, { incremental: true });
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  if (e.shiftKey) finder.current?.findNext(find);
                  else finder.current?.findPrevious(find);
                }
                if (e.key === "Escape") {
                  look(undefined);
                  finder.current?.clearDecorations();
                  term.current?.focus();
                }
              }}
            />
          )}
        </div>
      ) : null}
      {phone ? (
        <div class="keys">
          {keys.map((k) => (
            <button
              key={k}
              type="button"
              aria-pressed={k === "ctrl" ? ctrl : undefined}
              onPointerDown={(e) => {
                e.preventDefault(); // the keyboard stays up
                if (k === "ctrl") hold(!ctrl);
                else line.current?.write(KEYS[k] ?? k);
              }}
            >
              {k}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
