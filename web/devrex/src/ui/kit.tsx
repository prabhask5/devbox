import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { usePart, useUi } from "../context.ts";
import { Mech } from "../mech/Mech.tsx";
import { after, later, stagger, useRoll, useSize } from "../motion.ts";
import { Empty } from "./empty.tsx";
import { ICON } from "./icons.tsx";

interface Kids {
  children?: ComponentChildren;
}
type Css = Record<string, string | number>;

export const css = (v: Css): Css => v;

/** A choice of a few, with a highlight that slides to the one chosen. */
export function Choice<T extends string>({
  options,
  value,
  pick,
  class: name = "fl",
  lit,
}: {
  options: readonly (T | { value: T; label: string })[];
  value: T;
  pick: (v: T) => void;
  class?: string;
  lit?: T | undefined;
}): JSX.Element {
  const box = useRef<HTMLSpanElement>(null);
  const thumb = useRef<HTMLElement>(null);
  const placed = useRef(false);
  // Many choices do not fit a phone: the row scrolls, and the one chosen comes into view.
  // It goes on scrolling when one goes: a row of keys doesn't turn into another kind of row in the hand.
  const scrolls = useRef(false);
  scrolls.current ||= options.length > 5;
  const many = scrolls.current;
  const place = (): void => {
    const on = box.current?.querySelector<HTMLElement>("[aria-pressed=true]");
    const i = thumb.current;
    if (on === null || on === undefined || i === null) return;
    const b = box.current;
    if (many && b !== null && b.scrollWidth > b.clientWidth + 4)
      b.scrollTo({
        left: on.offsetLeft - b.clientWidth / 2 + on.offsetWidth / 2,
        behavior: placed.current ? "smooth" : "instant",
      });
    if (!placed.current) i.style.transition = "none";
    i.style.width = `${String(on.offsetWidth)}px`;
    i.style.transform = `translateX(${String(on.offsetLeft)}px)`;
    if (!placed.current && on.offsetWidth > 0) {
      i.getBoundingClientRect(); // laid out without the transition first
      i.style.transition = "";
      placed.current = true;
    }
  };
  useLayoutEffect(place, [value, options.length, lit]);
  useSize(box, place);
  return (
    <span class={name} ref={box} data-fl={many ? "" : undefined}>
      {options.map((o) => {
        const v = typeof o === "string" ? o : o.value;
        return (
          <button
            key={v}
            type="button"
            aria-pressed={v === value}
            class={lit === v ? "lit" : ""}
            onClick={() => {
              pick(v);
            }}
          >
            {typeof o === "string" ? o : o.label}
          </button>
        );
      })}
      <i ref={thumb} />
    </span>
  );
}

export const Switch = ({
  on,
  set,
  label,
}: {
  on: boolean;
  set: (v: boolean) => void;
  label: string;
}): JSX.Element => (
  <button
    type="button"
    class="sw"
    role="switch"
    aria-checked={on}
    aria-pressed={on}
    aria-label={label}
    onClick={() => {
      set(!on);
    }}
  />
);

/** A number that rolls when it changes; on a page's first look it counts up from nothing. */
export function Roll({
  value,
  digits = 0,
  suffix = "",
  ms = 700,
  fresh = false,
  class: name = "",
}: {
  value: number;
  digits?: number;
  suffix?: string;
  ms?: number;
  fresh?: boolean;
  class?: string;
}): JSX.Element {
  const shown = useRoll(value, fresh ? 900 : ms, fresh ? 0 : undefined);
  return <span class={`roll ${name}`}>{shown.toFixed(digits) + suffix}</span>;
}

/** A count that hops when it changes. */
export function Count({ value }: { value: number }): JSX.Element {
  const had = useRef(value);
  const [hop, set] = useState(false);
  useEffect(() => {
    if (had.current === value) return;
    had.current = value;
    set(true);
    return after(500, () => {
      set(false);
    });
  }, [value]);
  return <span class={`count roll ${hop ? "tick" : ""}`}>{value}</span>;
}

export const Bar = ({ part, colour }: { part: number; colour?: string }): JSX.Element => (
  <span class="bar">
    <Fill part={part} {...(colour === undefined ? {} : { colour })} />
  </span>
);

function Fill({ part, colour }: { part: number; colour?: string }): JSX.Element {
  const [w, set] = useState(0);
  useEffect(
    () =>
      after(w === 0 ? 150 : 0, () => {
        set(part);
      }),
    [part],
  );
  return (
    <i
      style={css({
        "--w": `${(w * 100).toFixed(1)}%`,
        ...(colour === undefined ? {} : { "--c": colour }),
      })}
    />
  );
}

/** The title of a page: a header on the website, a navigation bar on the phone. */
export function Head({
  title,
  about,
  right,
  back,
  bare = false,
}: {
  title: ComponentChildren;
  /** Only the bar: what is under it has the title. */
  bare?: boolean;
  about?: ComponentChildren;
  right?: ComponentChildren;
  back?: { to: string; label: string };
}): JSX.Element {
  const { phone, go } = useUi();
  if (!phone) {
    return (
      <header class="hd it">
        <div>
          {back === undefined ? null : <Back to={back.to} label={back.label} go={go} />}
          <h1 class="h">{title}</h1>
          {about !== undefined && about !== "" ? <p class="hs">{about}</p> : null}
        </div>
        <div class="chips">{right}</div>
      </header>
    );
  }
  return (
    <header class={`nb ${back === undefined ? "" : "detailh"} it`}>
      {back === undefined ? (
        <div class="row1">
          <h1 class="h">{title}</h1>
          {right}
        </div>
      ) : (
        <>
          <div class="row1">
            <Back to={back.to} label={back.label} go={go} />
            {right}
          </div>
          {bare ? null : <h1 class="h">{title}</h1>}
        </>
      )}
      {about !== undefined && about !== "" ? <p class="hs">{about}</p> : null}
    </header>
  );
}

const Back = ({
  to,
  label,
  go,
}: {
  to: string;
  label: string;
  go: (p: string, how: "pop") => void;
}): JSX.Element => (
  <button
    type="button"
    class="bk"
    onClick={() => {
      go(to, "pop");
    }}
  >
    {ICON.back}
    <span class="cut8">{label}</span>
  </button>
);

export const Section = ({ children }: Kids): JSX.Element => <h2 class="sec it">{children}</h2>;

/** A button for what takes a moment: it is pressed once. That it is at work is shown on it (busy.ts), as wide as it was. */
export function Does({
  class: name,
  icon,
  does,
  children,
}: Kids & { class: string; icon?: JSX.Element; does: () => Promise<unknown> }): JSX.Element {
  const [asked, ask] = useState(false);
  return (
    <button
      type="button"
      class={name}
      disabled={asked}
      onClick={() => {
        ask(true);
        void does().finally(() => {
          ask(false);
        });
      }}
    >
      {icon}
      {children}
    </button>
  );
}

/** In place of what only an awake devbox can show. */
export function Sleeping({ about }: { about: string }): JSX.Element {
  const { backend } = useUi();
  return (
    <Empty scene="moon" title="devbox is asleep" about={about}>
      <button
        type="button"
        class="btn p"
        onClick={() => {
          void backend.act({ do: "wake" });
        }}
      >
        {ICON.power}Power up
      </button>
    </Empty>
  );
}

/** The page: its own shape while it is read, then its parts, one after another. */
export function Page({
  ready,
  shape,
  children,
  fixed,
  of,
  class: name = "",
}: Kids & {
  ready: boolean;
  shape: ComponentChildren;
  /** What the page is made of, by its paths in the API: it says when one of them can't be read. */
  of?: string[];
  fixed?: boolean;
  class?: string;
}): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  const [first] = useState(ready);
  const [mode, set] = useState<"arrive" | "shown">("arrive");
  const [charge, light] = useState(ready ? -1 : 0);

  useLayoutEffect(() => {
    if (root.current !== null) stagger(root.current);
  });
  useEffect(() => {
    if (!ready) {
      const a = after(30, () => {
        light(0.38);
      });
      const b = after(900, () => {
        light(0.76);
      });
      return () => {
        a();
        b();
      };
    }
    if (!first) {
      light(1);
      const a = after(400, () => {
        light(-1);
      });
      const b = after(1600, () => {
        set("shown");
      });
      return () => {
        a();
        b();
      };
    }
    return after(1600, () => {
      set("shown");
    });
  }, [ready, first]);

  const { backend, phone } = useUi();
  const line = usePart((s) => s.line);
  const asleep = usePart((s) => s.power.state === "asleep" || s.power.state === "stopped");
  const why = usePart((s) => of?.map((p) => s.failed?.[p]).find((p) => p !== undefined));
  const [long, is] = useState(false);
  useEffect(() => {
    is(false);
    return ready
      ? undefined
      : later(900, () => {
          is(true);
        });
  }, [ready]);
  const cut = line === "offline" || line === "trying";
  // A computer has the sleeping devbox over the whole page.
  const slept = phone && asleep && !cut && why !== undefined;
  const lost = !ready && (slept || (long && (cut || why !== undefined)));
  return (
    <>
      <i
        class="charge"
        style={{
          opacity: charge >= 0 ? 1 : 0,
          width: `${String(Math.max(0, charge < 0 && !first ? 1 : charge) * 100)}%`,
        }}
      />
      <div
        class={`pg ${ready ? mode : lost ? "arrive" : "loading"} ${fixed === true ? "fixed" : ""} ${name}`}
        ref={root}
        key={ready ? "page" : lost ? "lost" : "shape"}
        aria-busy={!ready && !lost}
        data-scroll
      >
        {ready ? (
          children
        ) : slept ? (
          <Sleeping about="Its memory is saved. Everything goes on where it was." />
        ) : lost ? (
          <Empty
            scene={cut ? "signal" : "belt"}
            title={cut ? "Not on this device yet" : "This did not arrive"}
            about={
              cut
                ? "Without a line to devbox only what you opened before is here."
                : (why?.text ?? "devbox did not answer.")
            }
          >
            <button
              type="button"
              class="btn p"
              data-local
              onClick={() => {
                is(false);
                backend.again();
                later(1500, () => {
                  is(true);
                });
              }}
            >
              Try again
            </button>
          </Empty>
        ) : (
          <>
            {shape}
            {long ? (
              <div class="fetch9" role="status">
                <span>
                  <Mech clip="walk" />
                </span>
                Fetching it from devbox
              </div>
            ) : null}
          </>
        )}
      </div>
    </>
  );
}

// The blocks a page's shape is made of.
export const Block = ({
  w,
  h = 12,
  style = {},
}: {
  w: number | string;
  h?: number;
  style?: Css;
}): JSX.Element => (
  <span
    class="sk"
    style={{
      ...style,
      width: typeof w === "number" ? `${String(w)}px` : w,
      height: `${String(h)}px`,
    }}
  />
);
export const ShapeCard = ({
  i,
  style = {},
  children,
}: Kids & { i: number; style?: Css }): JSX.Element => (
  <div class="skc" style={{ ...css({ "--i": i }), ...style }}>
    {children}
  </div>
);
const LONG = [52, 40, 58, 46, 50];
const SHORT = [30, 36, 26, 34, 28];
export const ShapeRows = ({ n }: { n: number }): JSX.Element => (
  <>
    {Array.from({ length: n }, (_, j) => (
      <div class="skr" key={j}>
        <span class="sk" />
        <span style={{ display: "grid", gap: "8px" }}>
          <Block w={`${String(LONG[j % 5])}%`} h={13} />
          <Block w={`${String(SHORT[j % 5])}%`} h={10} />
        </span>
        <span class="sk" />
      </div>
    ))}
  </>
);
export function ShapeHead(): JSX.Element {
  const { phone } = useUi();
  return phone ? (
    <div class="skh">
      <Block w={190} h={30} style={{ borderRadius: "10px" }} />
    </div>
  ) : (
    <div
      style={{
        minHeight: "48px",
        marginBottom: "20px",
        display: "grid",
        gap: "9px",
        alignContent: "center",
      }}
    >
      <Block w={230} h={26} style={{ borderRadius: "9px" }} />
      <Block w={320} />
    </div>
  );
}

/** A small list of what can be done; it closes with a choice, Escape or a tap beside it. */
export function Menu({
  close,
  children,
  class: name = "",
  style = {},
}: Kids & { close: () => void; class?: string; style?: Css }): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const away = (e: PointerEvent): void => {
      if (e.target instanceof Node && box.current?.contains(e.target) !== true) close();
    };
    const key = (e: KeyboardEvent): void => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      close();
    };
    // The press that opened it is not one beside it.
    const id = setTimeout(() => {
      addEventListener("pointerdown", away);
    });
    addEventListener("keydown", key, true);
    return () => {
      clearTimeout(id);
      removeEventListener("pointerdown", away);
      removeEventListener("keydown", key, true);
    };
  }, []);
  return (
    <div class={`menu ${name}`} ref={box} style={style}>
      {children}
    </div>
  );
}

/** Something that floats over the page and closes with Escape or a tap beside it. */
export function Overlay({
  open,
  close,
  class: name,
  children,
  label,
  width,
}: Kids & {
  open: boolean;
  close: () => void;
  class: string;
  label: string;
  width?: number | undefined;
}): JSX.Element | null {
  const [is, set] = useState(open);
  const [out, leave] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const pull = useRef<{ y: number; at: number; by: number }>(undefined);
  /** A sheet is pulled down by its handle: it follows, and goes when it is let go far or fast enough. */
  const drag = {
    onPointerDown: (e: PointerEvent & { currentTarget: HTMLDivElement }): void => {
      if (!(e.target instanceof Element) || e.target.closest(".grab") === null) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      e.currentTarget.classList.add("held");
      pull.current = { y: e.clientY, at: e.timeStamp, by: 0 };
    },
    onPointerMove: (e: PointerEvent & { currentTarget: HTMLDivElement }): void => {
      const p = pull.current;
      if (p === undefined) return;
      p.by = e.clientY - p.y;
      // Upwards it gives a little, as something heavy would.
      const y = p.by > 0 ? p.by : -((-p.by) ** 0.7);
      e.currentTarget.style.transform = `translateY(${y.toFixed(1)}px)`;
    },
    onPointerUp: (e: PointerEvent & { currentTarget: HTMLDivElement }): void => {
      const p = pull.current;
      if (p === undefined) return;
      pull.current = undefined;
      const sheet = e.currentTarget;
      const fast = p.by / Math.max(1, e.timeStamp - p.at) > 0.5;
      const goes = p.by > 110 || (fast && p.by > 24);
      const from = sheet.style.transform;
      sheet.style.transform = "";
      if (!goes) {
        sheet.animate([{ transform: from }, { transform: "none" }], {
          duration: 340,
          easing: "cubic-bezier(.3,1.35,.5,1)",
        });
        return;
      }
      sheet.animate([{ transform: from }, { transform: "translateY(105%)" }], {
        duration: 200,
        easing: "ease-in",
        fill: "forwards",
      });
      close();
    },
  };
  useEffect(() => {
    if (open) {
      set(true);
      leave(false);
      return;
    }
    if (!is) return;
    leave(true);
    return after(240, () => {
      set(false);
      leave(false);
    });
  }, [open]);
  useLayoutEffect(() => {
    if (!open) return;
    const had = document.activeElement;
    const key = (e: KeyboardEvent): void => {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
      }
    };
    addEventListener("keydown", key);
    return () => {
      removeEventListener("keydown", key);
      if (had instanceof HTMLElement) had.focus({ preventScroll: true });
    };
  }, [open]);
  if (!is && !open) return null;
  return (
    <div
      class={`ov ${name} on ${out ? "out" : ""}`}
      ref={box}
      role="dialog"
      aria-modal="true"
      aria-label={label}
      onPointerDown={(e) => {
        if (e.target === box.current) close();
      }}
    >
      <div
        class="sheet"
        style={width === undefined ? {} : { width: `${String(width)}px` }}
        {...drag}
        onPointerCancel={drag.onPointerUp}
      >
        {children}
      </div>
    </div>
  );
}
