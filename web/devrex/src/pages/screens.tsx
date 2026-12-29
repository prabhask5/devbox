import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import { useLive } from "../store.ts";
import { AGENT, plural } from "../text.ts";
import type { FileDiff, Shot, Shots } from "../types.ts";
import { Empty } from "../ui/empty.tsx";
import { ICON } from "../ui/icons.tsx";
import { Block, Choice, Head, Page, ShapeCard, ShapeHead } from "../ui/kit.tsx";
import { DiffLines } from "./chat.tsx";
import { counts } from "./session.tsx";

const titleOf = (id: string): string =>
  usePart((s) => s.sessions?.find((x) => x.id === id)?.title) ?? "Session";

/** On a computer a session's own pages have no bar: its name leads back to it, and so does Escape. */
function Up({ id, title }: { id: string; title: string }): JSX.Element {
  const { go } = useUi();
  return (
    <button
      type="button"
      class="plain quiet8"
      onClick={() => {
        go(`/sessions/${id}`, "pop");
      }}
    >
      {title}
    </button>
  );
}
function useEscape(to: string): void {
  const { go } = useUi();
  useEffect(() => {
    const key = (e: KeyboardEvent): void => {
      if (e.key === "Escape" && !e.defaultPrevented && document.querySelector(".ov.on") === null)
        go(to, "pop");
    };
    addEventListener("keydown", key);
    return () => {
      removeEventListener("keydown", key);
    };
  }, [to]);
}

/** Every screen a session changed, as its agent photographed them. */
export function Screens({ id }: { id: string }): JSX.Element {
  const { backend, phone, go, toast, refused } = useUi();
  const now = useNow();
  const title = titleOf(id);
  const { value } = useLive<Shots>(backend, `sessions/${id}/screens`);
  const [size, sized] = useState<"All" | "Phone" | "Computer">("All");
  const [asks, lit] = useState<"Day" | "Night">();
  const [asked, ask] = useState(false);
  const back = { to: `/sessions/${id}`, label: title };
  useEscape(back.to);
  const all = value?.list ?? [];
  // It opens where there is something to see.
  const light = asks ?? (all.length > 0 && all.every((x) => x.night) ? "Night" : "Day");
  const list = all.filter(
    (x) => x.night === (light === "Night") && (size === "All" || x.phone === (size === "Phone")),
  );
  const mins = Math.max(0, Math.round((now - (value?.taken ?? now)) / 60_000));
  const again = (
    <button
      type="button"
      class="btn"
      disabled={asked}
      onClick={() => {
        ask(true);
        backend.act({ do: "shots", session: id }).then(
          () => {
            toast("Asked its agent to take them again");
          },
          () => {
            ask(false);
            refused();
          },
        );
      }}
    >
      Take them again
    </button>
  );
  return (
    <Page ready={value !== undefined} of={[`sessions/${id}/screens`]} shape={<Shape />}>
      <Head
        title="Screens"
        back={back}
        {...(phone
          ? {}
          : {
              about: (
                <>
                  <Up id={id} title={title} />, {all.length} {plural(all.length, "picture")} taken{" "}
                  {mins === 0 ? "just now" : `${String(mins)} ${plural(mins, "minute")} ago`}
                </>
              ),
              right: again,
            })}
      />
      <div class="chips it" style={{ marginBottom: "16px" }}>
        <Choice options={["All", "Phone", "Computer"]} value={size} pick={sized} />
        <Choice options={["Day", "Night"]} value={light} pick={lit} />
      </div>
      {list.length === 0 ? (
        <Empty
          scene="camera"
          title="No such picture"
          about="Its agent takes them when a change shows on a screen."
        />
      ) : (
        <div class="shg it">
          {list.map((x) => (
            <figure key={x.id} class={x.phone ? "" : "w"}>
              <button
                type="button"
                class={`pic ${x.phone ? "p" : ""}`}
                aria-label={`${x.name}, ${x.phone ? "phone" : "computer"}`}
                onClick={() => {
                  go(`/sessions/${id}/screens/${encodeURIComponent(x.id)}`, "push");
                }}
              >
                <img src={x.src} alt="" loading="lazy" />
              </button>
              <figcaption>
                <span>{x.name}</span>
                {x.before === undefined ? null : <b>changed</b>}
              </figcaption>
            </figure>
          ))}
        </div>
      )}
      {phone ? (
        <div class="it" style={{ marginTop: "18px" }}>
          {again}
        </div>
      ) : null}
    </Page>
  );
}

/** One picture: how it is, how it was, and what to say about a spot of it. */
export function Screen({ id, shot }: { id: string; shot: string }): JSX.Element {
  const { backend, phone, toast, refused } = useUi();
  const { value } = useLive<Shots>(backend, `sessions/${id}/screens`);
  const agent = usePart((s) => s.sessions?.find((x) => x.id === id)?.agent) ?? "cc";
  const x = value?.list.find((s) => s.id === shot);
  const [view, see] = useState<"Compare" | "After">("Compare");
  const [spot, put] = useState<{ x: number; y: number }>();
  const waiting = (value?.list ?? []).flatMap((s) => s.notes).filter((n) => !n.sent).length;
  const back = { to: `/sessions/${id}/screens`, label: "Screens" };
  useEscape(back.to);
  return (
    <Page ready={value !== undefined} of={[`sessions/${id}/screens`]} shape={<Shape />}>
      <Head
        title={x === undefined ? "Screen" : `${x.name}, ${x.phone ? "phone" : "computer"}`}
        back={back}
        {...(phone || x === undefined
          ? {}
          : {
              about: `${x.night ? "Night" : "Day"}, ${x.engine}.${x.before === undefined ? "" : " Drag to compare with before."}`,
              ...(x.before === undefined
                ? {}
                : { right: <Choice options={["Compare", "After"]} value={view} pick={see} /> }),
            })}
      />
      {x === undefined ? (
        <Empty
          scene="camera"
          title="That picture is gone"
          about="Its agent took newer ones, or it was kept for as long as they are."
        />
      ) : (
        <div class={`vw it ${x.phone ? "p" : ""}`}>
          <Compare
            x={x}
            both={x.before !== undefined && view === "Compare"}
            spot={spot}
            press={put}
          />
          <div style={{ display: "grid", gap: "10px" }}>
            {x.notes.map((n, i) => (
              <div class="cmt" key={n.id}>
                <small>
                  {i + 1}, on {x.name}
                </small>
                {n.text}
              </div>
            ))}
            {spot === undefined ? null : (
              <Say
                close={() => {
                  put(undefined);
                }}
                add={(text) => {
                  put(undefined);
                  backend
                    .act({
                      do: "spot",
                      session: id,
                      shot: x.id,
                      ...spot,
                      text,
                      id: crypto.randomUUID(),
                    })
                    .catch(() => {
                      refused();
                    });
                }}
              />
            )}
            {waiting === 0 ? null : (
              <button
                type="button"
                class="btn p"
                onClick={() => {
                  backend.act({ do: "spots-send", session: id }).then(
                    () => {
                      toast(`Sent to ${AGENT[agent]}`);
                    },
                    () => {
                      refused();
                    },
                  );
                }}
              >
                Send to {AGENT[agent]}
              </button>
            )}
            <p class="note2" style={{ margin: 0 }}>
              {phone ? "Tap" : "Click"} a picture to comment on that spot. Comments go to the
              session together.
            </p>
          </div>
        </div>
      )}
    </Page>
  );
}

function Say({ add, close }: { add: (t: string) => void; close: () => void }): JSX.Element {
  const [text, type] = useState("");
  const area = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    area.current?.focus({ preventScroll: true });
  }, []);
  return (
    <div class="cmt in8">
      <textarea
        ref={area}
        class="own8"
        rows={2}
        value={text}
        placeholder="What should change here?"
        aria-label="Comment"
        onInput={(e) => {
          type(e.currentTarget.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && text.trim() !== "") add(text.trim());
          if (e.key === "Escape") close();
        }}
      />
      <div class="chips">
        <button type="button" class="btn" onClick={close}>
          Cancel
        </button>
        <button
          type="button"
          class="btn p"
          disabled={text.trim() === ""}
          onClick={() => {
            add(text.trim());
          }}
        >
          Add
        </button>
      </div>
    </div>
  );
}

function Compare({
  x,
  both,
  spot,
  press,
}: {
  x: Shot;
  both: boolean;
  spot: { x: number; y: number } | undefined;
  press: (at: { x: number; y: number }) => void;
}): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  const [at, move] = useState(50);
  const [held, hold] = useState(false);
  const part = (e: PointerEvent | MouseEvent): { x: number; y: number } => {
    const r = box.current?.getBoundingClientRect();
    if (r === undefined) return { x: 0, y: 0 };
    // In parts of its width and height, as the API has it.
    const p = (v: number): number => Math.round(Math.min(1, Math.max(0, v)) * 1000) / 1000;
    return {
      x: p((e.clientX - r.left) / r.width),
      y: p((e.clientY - r.top) / r.height),
    };
  };
  return (
    <div
      class={`ba ${x.phone ? "p" : ""}`}
      ref={box}
      style={{ "--x": `${String(at)}%` }}
      onClick={(e) => {
        if (!(e.target instanceof Element) || e.target.closest(".hd2") !== null) return;
        press(part(e));
      }}
    >
      <img
        src={both ? x.before : x.src}
        alt={both ? `${x.name}, before` : x.name}
        draggable={false}
      />
      {both ? (
        <>
          <div class="af">
            <img src={x.src} alt={`${x.name}, now`} draggable={false} />
          </div>
          <div
            class="hd2"
            role="slider"
            tabIndex={0}
            aria-label="Before and after"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(at)}
            onPointerDown={(e) => {
              e.currentTarget.setPointerCapture(e.pointerId);
              hold(true);
            }}
            onPointerMove={(e) => {
              if (held) move(part(e).x * 100);
            }}
            onPointerUp={() => {
              hold(false);
            }}
            onKeyDown={(e) => {
              if (e.key === "ArrowLeft") move((v) => Math.max(0, v - 4));
              if (e.key === "ArrowRight") move((v) => Math.min(100, v + 4));
            }}
          />
        </>
      ) : null}
      {[...x.notes, ...(spot === undefined ? [] : [{ ...spot, id: "new" }])].map((n, i) => (
        <span
          class="cpin"
          key={n.id}
          style={{ "--l": `${String(n.x * 100)}%`, "--t": `${String(n.y * 100)}%` }}
        >
          {i + 1}
        </span>
      ))}
    </div>
  );
}

/** The files a session changed, each with its changes. */
export function Changes({ id }: { id: string }): JSX.Element {
  const { backend, phone } = useUi();
  const title = titleOf(id);
  const { value } = useLive<{ files: FileDiff[]; pushed: boolean }>(
    backend,
    `sessions/${id}/changes`,
  );
  const [open, set] = useState<string[]>();
  useEscape(`/sessions/${id}`);
  const files = value?.files ?? [];
  const shown = open ?? files.slice(0, 1).map((f) => f.path);
  return (
    <Page ready={value !== undefined} of={[`sessions/${id}/changes`]} shape={<Shape />}>
      <Head
        title="Changes"
        back={{ to: `/sessions/${id}`, label: title }}
        {...(phone
          ? {}
          : {
              about: (
                <>
                  <Up id={id} title={title} />, {files.length} {plural(files.length, "file")},{" "}
                  {value?.pushed === true ? "all on GitHub" : "not on GitHub yet"}
                </>
              ),
            })}
      />
      {files.length === 0 ? (
        <Empty
          scene="search"
          title="Nothing is changed yet"
          about="Every file its agent touches shows here, line by line."
        />
      ) : null}
      {files.map((f) => {
        const on = shown.includes(f.path);
        return (
          <div class={`card it filec ${on ? "on" : ""}`} key={f.path}>
            <button
              type="button"
              class="srow g plain"
              aria-expanded={on}
              onClick={() => {
                set(on ? shown.filter((p) => p !== f.path) : [...shown, f.path]);
              }}
            >
              <span class="av tm">{ICON.file}</span>
              <span>
                <b>{f.path}</b>
              </span>
              <span class="val">{counts(f.added, f.removed)}</span>
            </button>
            <div class="fold8">
              <div>
                <DiffLines lines={f.lines} />
              </div>
            </div>
          </div>
        );
      })}
    </Page>
  );
}

const Shape = (): JSX.Element => (
  <>
    <ShapeHead />
    <Block w={260} h={38} style={{ borderRadius: "19px", marginBottom: "16px" }} />
    {[0, 1, 2].map((i) => (
      <ShapeCard key={i} i={i} style={{ marginBottom: "10px" }}>
        <Block w="46%" h={14} />
        <Block w="100%" h={110} style={{ marginTop: "14px", borderRadius: "14px" }} />
      </ShapeCard>
    ))}
  </>
);
