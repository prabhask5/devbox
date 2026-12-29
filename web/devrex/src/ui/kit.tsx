import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useUi } from "../context.ts";
import { after, stagger, useRoll, useSize } from "../motion.ts";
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
  const many = options.length > 5;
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
  useLayoutEffect(place, [value]);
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
    {label}
  </button>
);

export const Section = ({ children }: Kids): JSX.Element => <h2 class="sec it">{children}</h2>;

/** The page: its own shape while it is read, then its parts, one after another. */
export function Page({
  ready,
  shape,
  children,
  fixed,
  class: name = "",
}: Kids & {
  ready: boolean;
  shape: ComponentChildren;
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
        class={`pg ${ready ? mode : "loading"} ${fixed === true ? "fixed" : ""} ${name}`}
        ref={root}
        key={ready ? "page" : "shape"}
        aria-busy={!ready}
        data-scroll
      >
        {ready ? children : shape}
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
  useEffect(() => {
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
      <div class="sheet" style={width === undefined ? {} : { width: `${String(width)}px` }}>
        {children}
      </div>
    </div>
  );
}
