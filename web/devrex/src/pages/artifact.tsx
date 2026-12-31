import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { useUi } from "../context.ts";
import { after, later, reduced, words as split } from "../motion.ts";
import { useLive } from "../store.ts";
import { AGENT, plural } from "../text.ts";
import type { Author, Block as BlockData, Comment, Artifact } from "../types.ts";
import { Avatar, ICON, Tick } from "../ui/icons.tsx";
import { Menu } from "../ui/kit.tsx";
import { useDraft } from "../draft.ts";

// One artifact: the rendered page, which is also where it is edited and commented on. The markdown file
// on devbox is the truth; each element here is a part of it.

const EASE = "cubic-bezier(.2,.8,.2,1)";
const SPRING = "cubic-bezier(.3,1.35,.5,1)";

export const byline = (by: Author): string => (by === "you" ? "You" : AGENT[by]);

/** Opens an element's height, so that what is under it moves with it. */
function grow(e: HTMLElement, ms = 420): void {
  const h = e.offsetHeight;
  if (h === 0 || reduced()) return;
  const m = getComputedStyle(e).marginTop;
  e.style.overflow = "hidden";
  const a = e.animate(
    [
      { height: "0px", marginTop: "0px", opacity: 0, filter: "blur(6px)" },
      { height: `${String(h)}px`, marginTop: m, opacity: 1, filter: "none" },
    ],
    { duration: ms, easing: EASE },
  );
  a.onfinish = a.oncancel = () => {
    e.style.overflow = "";
  };
}

/** The inline marks of markdown: code, bold, links, and links to other artifacts. */
function Inline({ md }: { md: string }): JSX.Element {
  const { go } = useUi();
  const parts = md.split(
    /(`[^`]+`|\*\*[^*]+\*\*|\[\[[^\]]+\]\]|\[[^\]]+\]\(https?:\/\/[^)\s]+\)|~~[^~]+~~|(?<![\w*])\*[^*\s][^*]*\*)/,
  );
  return (
    <>
      {parts.map((p, i) => {
        if (i % 2 === 0) return p;
        if (p.startsWith("`")) return <code key={i}>{p.slice(1, -1)}</code>;
        if (p.startsWith("**")) return <strong key={i}>{p.slice(2, -2)}</strong>;
        if (p.startsWith("~~")) return <s key={i}>{p.slice(2, -2)}</s>;
        if (p.startsWith("[[")) {
          const name = p.slice(2, -2);
          return (
            <button
              type="button"
              class="wl"
              key={i}
              onClick={(e) => {
                e.stopPropagation();
                go(`/artifacts/~${encodeURIComponent(name)}`, "push");
              }}
            >
              {ICON.artifact}
              {name}
            </button>
          );
        }
        if (p.startsWith("[")) {
          const [, name = "", to = ""] = /^\[([^\]]+)\]\((.+)\)$/.exec(p) ?? [];
          return (
            <a
              class="lk1"
              key={i}
              href={to}
              target="_blank"
              rel="noreferrer"
              onClick={(e) => {
                e.stopPropagation();
              }}
            >
              {name}
            </a>
          );
        }
        return <em key={i}>{p.slice(1, -1)}</em>;
      })}
    </>
  );
}

const plain = (md: string): string => md.replace(/[`*~]|\[\[|\]\]/g, "");

/** Text that changed while it is looked at: old words are struck out, new ones write themselves in. */
function Changing({ md, mine }: { md: string; mine: boolean }): JSX.Element {
  const had = useRef(md);
  const [play, set] = useState<{ from: string; to: string }>();
  const [go, leave] = useState(false);
  if (had.current !== md) {
    const from = had.current;
    had.current = md;
    if (!mine && !reduced()) {
      // Set while drawing, so that the new words are never shown without their change.
      set({ from, to: md });
      leave(false);
    }
  }
  useEffect(() => {
    if (play === undefined) return;
    const a = later(950, () => {
      leave(true);
    });
    const b = later(2600, () => {
      set(undefined);
    });
    return () => {
      a();
      b();
    };
  }, [play]);
  if (play?.to !== md) return <Inline md={md} />;
  let n = 0;
  return (
    <>
      {split(play.from, play.to).map((p, i) =>
        p.op === " " ? (
          <Inline md={p.text} key={i} />
        ) : p.op === "-" ? (
          <del key={i} class={go ? "go" : ""}>
            {plain(p.text)}
          </del>
        ) : (
          <ins key={i}>
            {p.text.split(/(?<=\s)/).map((w, j) => (
              <span class="w" key={j} style={{ animationDelay: `${String(n++ * 55)}ms` }}>
                {plain(w)}
              </span>
            ))}
          </ins>
        ),
      )}
    </>
  );
}

function Drawing({ b }: { b: BlockData & { t: "drawing" } }): JSX.Element {
  const known = useRef<Set<string>>(undefined);
  const root = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const names = new Set(b.nodes.map((n) => n.name));
    const old = known.current;
    known.current = names;
    if (old === undefined || root.current === null || reduced()) return;
    // A node that joins opens between the two it was put between.
    for (const e of root.current.querySelectorAll<HTMLElement>("[data-n]")) {
      if (old.has(e.dataset.n ?? "")) continue;
      const w = e.offsetWidth;
      const box = e.classList.contains("dn");
      if (box) e.style.overflow = "hidden";
      e.animate(
        [
          { width: "0px", opacity: 0, paddingLeft: "0px", paddingRight: "0px", margin: "0px" },
          { width: `${String(w)}px`, opacity: 1 },
        ],
        { duration: 560, delay: box ? 140 : 0, fill: "backwards", easing: EASE },
      );
    }
  }, [b.nodes]);
  return (
    <div class="dia" ref={root}>
      {b.nodes.map((n, i) => (
        <>
          {i === 0 ? null : <span class="ar1" key={`${n.name}-`} data-n={n.name} />}
          <span class={`dn ${n.tone ?? ""}`} key={n.name} data-n={n.name}>
            {n.name}
          </span>
        </>
      ))}
    </div>
  );
}

/** What an element shows, without what can be done with it. */
export function Shown({
  b,
  mine = false,
  check,
}: {
  b: BlockData;
  mine?: boolean;
  check?: (done: boolean) => void;
}): JSX.Element {
  switch (b.t) {
    case "task":
      return (
        <div class="r">
          <button
            type="button"
            class="box8"
            role="checkbox"
            aria-checked={b.done}
            aria-label={plain(b.md)}
            tabIndex={check === undefined ? -1 : 0}
            onClick={(e) => {
              e.stopPropagation();
              check?.(!b.done);
              e.currentTarget.animate(
                [{ transform: "scale(.6)" }, { transform: "scale(1.25)" }, { transform: "none" }],
                { duration: 380 },
              );
            }}
          >
            {b.done ? ICON.tick : null}
          </button>
          <span class="tx">
            <Changing md={b.md} mine={mine} />
          </span>
        </div>
      );
    case "table":
      return (
        <table class="dtb">
          {b.rows.map((r, i) => (
            <tr key={i}>
              {r.map((c, j) => (
                <td key={j}>
                  <Inline md={c} />
                </td>
              ))}
            </tr>
          ))}
        </table>
      );
    case "drawing":
      return <Drawing b={b} />;
    case "code":
      return <pre>{b.code}</pre>;
    case "image":
      return <img class="dimg" src={b.src} alt={b.alt} loading="lazy" />;
    case "html":
      return <pre>{b.html}</pre>;
    case "rule":
      return <hr />;
    default:
      return (
        <span class="tx">
          <Changing md={b.md} mine={mine} />
        </span>
      );
  }
}

const CLASS: Record<BlockData["t"], string> = {
  h1: "h1",
  h2: "h2",
  h3: "h2",
  p: "p",
  li: "li",
  quote: "qt",
  task: "tk",
  table: "tb",
  drawing: "k-dia",
  code: "pre",
  image: "img",
  html: "pre",
  rule: "rule",
};
/** The markdown of one element, which is what is edited. */
export function source(b: BlockData): string {
  switch (b.t) {
    case "h1":
      return `# ${b.md}`;
    case "h2":
      return `## ${b.md}`;
    case "h3":
      return `### ${b.md}`;
    case "li":
      return `- ${b.md}`;
    case "quote":
      return `> ${b.md}`;
    case "task":
      return `- [${b.done ? "x" : " "}] ${b.md}`;
    case "table":
      return b.rows
        .flatMap((r, i) => [
          `| ${r.join(" | ")} |`,
          ...(i === 0 ? [`|${r.map(() => " --- |").join("")}`] : []),
        ])
        .join("\n");
    case "drawing":
      return `\`\`\`mermaid\n${b.code}\n\`\`\``;
    case "code":
      return `\`\`\`${b.lang}\n${b.code}\n\`\`\``;
    case "image":
      return `![${b.alt}](${b.src})`;
    case "html":
      return b.html;
    case "rule":
      return "---";
    default:
      return b.md;
  }
}

/** What an element's typed words are of: "## " makes a heading, "- [ ] " a step. */
const KIND: [RegExp, BlockData["t"]][] = [
  [/^# /, "h1"],
  [/^## /, "h2"],
  [/^### /, "h3"],
  [/^- \[[ x]\] /, "task"],
  [/^- /, "li"],
  [/^> /, "quote"],
];

/** The page of an artifact. */
function Page({
  artifact,
  still = false,
}: {
  artifact: Artifact;
  /** An old version: it is looked at, not changed. */
  still?: boolean;
}): JSX.Element {
  const { backend, phone, refused } = useUi();
  const [mine, edit] = useState<string>();
  const [chosen, choose] = useState<{ id: string; words?: string; write: boolean }>();
  const root = useRef<HTMLDivElement>(null);
  const known = useRef<Map<string, string>>(undefined);
  const [moved, move] = useState<Set<string>>(new Set());

  // What came or changed while it is looked at: new elements open, changed ones get an edge in mint
  // until they were scrolled past.
  useLayoutEffect(() => {
    const now = new Map(artifact.blocks.map((b) => [b.id, source(b)]));
    const old = known.current;
    known.current = now;
    if (old === undefined || root.current === null) return;
    const changed = new Set<string>();
    for (const [id, text] of now) {
      const had = old.get(id);
      if (had === text || id === mine) continue;
      changed.add(id);
      if (had === undefined) {
        const e = root.current.querySelector<HTMLElement>(`[data-b="${CSS.escape(id)}"]`);
        if (e !== null) grow(e, 360);
      }
    }
    if (changed.size > 0 && artifact.blocks.length - old.size < 2)
      move((had) => new Set([...had, ...changed]));
  }, [artifact.blocks]);
  useEffect(() => {
    if (moved.size === 0) return;
    const see = new IntersectionObserver((list) => {
      for (const x of list) {
        if (x.isIntersecting || x.boundingClientRect.top > (x.rootBounds?.top ?? 0)) continue;
        const id = (x.target as HTMLElement).dataset.b ?? "";
        move((had) => new Set([...had].filter((k) => k !== id)));
      }
    });
    for (const id of moved) {
      const e = root.current?.querySelector(`[data-b="${CSS.escape(id)}"]`);
      if (e != null) see.observe(e);
    }
    return () => {
      see.disconnect();
    };
  }, [moved]);

  /** The words that are selected in one element, to comment on just those. */
  const selected = (): { id: string; words: string } | undefined => {
    const s = getSelection();
    if (s === null || s.isCollapsed || s.anchorNode === null) return undefined;
    const e = (
      s.anchorNode instanceof Element ? s.anchorNode : s.anchorNode.parentElement
    )?.closest<HTMLElement>("[data-b]");
    const words = s.toString().trim();
    return e == null || words === "" || !(root.current?.contains(e) ?? false)
      ? undefined
      : { id: e.dataset.b ?? "", words };
  };
  const refuse = (): void => {
    refused();
  };
  return (
    <div class="artifact" data-artifact ref={root}>
      {artifact.reading === true ? <i class="scan" /> : null}
      {artifact.blocks.map((b) => {
        const notes = still ? [] : artifact.comments_.filter((c) => c.block === b.id);
        const open = notes.filter((c) => c.state !== "done");
        const is = chosen?.id === b.id ? chosen : undefined;
        const words = is?.words ?? open.find((c) => c.words !== undefined)?.words;
        return (
          <div
            key={b.id}
            data-b={b.id}
            class={[
              "bk",
              CLASS[b.t],
              b.t === "task" && b.done ? "ok" : "",
              open.length > 0 ? "has" : "",
              words !== undefined ? "wd" : "",
              moved.has(b.id) ? "chg" : "",
              mine === b.id ? "me" : "",
              is !== undefined && is.words === undefined ? "sel" : "",
            ].join(" ")}
            onClick={(e) => {
              if (still || e.target instanceof HTMLInputElement) return;
              const part = selected();
              if (part !== undefined) {
                choose({ ...part, write: false });
                return;
              }
              if (mine === b.id) return;
              // With nothing in it yet there is nothing to comment on.
              if (phone && !("md" in b && b.md === "")) choose({ id: b.id, write: false });
              else edit(b.id);
            }}
          >
            {mine === b.id ? (
              <Editing
                b={b}
                save={(markdown) => {
                  backend
                    .act({ do: "artifact-edit", artifact: artifact.id, block: b.id, markdown })
                    .catch(refuse);
                }}
                hold={(on) => {
                  // Without it the last to write wins, as ever.
                  backend
                    .act({ do: "artifact-hold", artifact: artifact.id, block: b.id, on })
                    .catch(() => undefined);
                }}
                close={() => {
                  edit(undefined);
                }}
              />
            ) : words === undefined || !("md" in b) ? (
              <Shown
                b={b}
                {...(still
                  ? {}
                  : {
                      check: (done: boolean) => {
                        backend
                          .act({ do: "artifact-check", artifact: artifact.id, block: b.id, done })
                          .catch(refuse);
                      },
                    })}
              />
            ) : (
              <Marked b={b} words={words} />
            )}
            {still || mine === b.id || is !== undefined ? null : (
              <button
                type="button"
                class="cb hover8"
                aria-label="Comment"
                onClick={(e) => {
                  e.stopPropagation();
                  choose({ id: b.id, write: true });
                }}
              >
                {ICON.comment}
              </button>
            )}
            {is === undefined ? null : is.write ? (
              <Write
                of={`comment ${artifact.id} ${b.id}`}
                close={() => {
                  choose(undefined);
                }}
                add={(text) => {
                  choose(undefined);
                  backend
                    .act({
                      do: "comment",
                      artifact: artifact.id,
                      block: b.id,
                      text,
                      id: crypto.randomUUID(),
                      ...(is.words === undefined ? {} : { words: is.words }),
                    })
                    .catch(refuse);
                }}
              />
            ) : (
              <div class="tapbar">
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    choose({ ...is, write: true });
                  }}
                >
                  Comment
                </button>
                {is.words === undefined ? (
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      choose(undefined);
                      edit(b.id);
                    }}
                  >
                    Edit
                  </button>
                ) : null}
              </div>
            )}
            {notes.map((c) => (
              <Note key={c.id} c={c} artifact={artifact} />
            ))}
            {still || !(artifact.kept ?? []).includes(b.id) ? null : (
              <div class="cm fold in">
                <Avatar kind={artifact.writing ?? "cc"} small />
                <span>Kept your words here</span>
              </div>
            )}
          </div>
        );
      })}
      {artifact.writing !== undefined && artifact.blocks.length === 0 ? (
        <span class="caret" />
      ) : null}
    </div>
  );
}

function Marked({ b, words }: { b: BlockData & { md: string }; words: string }): JSX.Element {
  const at = b.md.indexOf(words);
  const text =
    at < 0 ? (
      <Inline md={b.md} />
    ) : (
      <>
        <Inline md={b.md.slice(0, at)} />
        <mark class="grow">{words}</mark>
        <Inline md={b.md.slice(at + words.length)} />
      </>
    );
  if (b.t === "task")
    return (
      <div class="r">
        <span class={`box8 ${b.done ? "on" : ""}`}>{b.done ? ICON.tick : null}</span>
        <span class="tx">{text}</span>
      </div>
    );
  return <span class="tx">{text}</span>;
}

/** A field as high as its text. It is measured at no height, which makes the page shorter for that moment: the page
 * stays where it is scrolled to. */
function tall(t: HTMLTextAreaElement): void {
  const page = t.closest(".pg");
  const at = page?.scrollTop ?? 0;
  t.style.height = "0";
  t.style.height = `${String(t.scrollHeight)}px`;
  if (page !== null && page.scrollTop !== at) page.scrollTop = at;
}

/** An element as its markdown, in its own shape; it is saved as it is typed. */
/** How often devbox hears that somebody is still in an element: it forgets one it hears nothing of. */
const HOLD = 10_000;

function Editing({
  b,
  save,
  hold,
  close,
}: {
  b: BlockData;
  save: (markdown: string) => void;
  hold: (on: boolean) => void;
  close: () => void;
}): JSX.Element {
  const [text, type] = useState(() => source(b));
  const area = useRef<HTMLTextAreaElement>(null);
  const saved = useRef(text);
  const now = useRef(text);
  now.current = text;
  const kind = KIND.find(([re]) => re.test(text))?.[1];
  useLayoutEffect(() => {
    const t = area.current;
    if (t === null) return;
    tall(t);
  }, [text, kind]);
  const keep = (): void => {
    if (saved.current === now.current) return;
    saved.current = now.current;
    save(now.current);
  };
  useLayoutEffect(() => {
    const t = area.current;
    t?.focus({ preventScroll: true });
    t?.setSelectionRange(t.value.length, t.value.length);
    hold(true);
    const still = setInterval(() => {
      hold(true);
    }, HOLD);
    return () => {
      clearInterval(still);
      keep(); // leaving the element saves what was typed last
      hold(false);
    };
  }, []);
  useEffect(() => {
    const id = setTimeout(keep, 400);
    return () => {
      clearTimeout(id);
    };
  }, [text]);
  return (
    <textarea
      ref={area}
      class={`edit8 ${kind === undefined ? "" : CLASS[kind]}`}
      value={text}
      aria-label="Edit this element"
      spellcheck={false}
      onInput={(e) => {
        type(e.currentTarget.value);
      }}
      onBlur={close}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          close();
        }
      }}
    />
  );
}

function Write({
  of,
  add,
  close,
}: {
  /** What it is about: what is typed is kept with it. */
  of: string;
  add: (text: string) => void;
  close: () => void;
}): JSX.Element {
  const [text, type] = useDraft(of);
  const box = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    area.current?.focus({ preventScroll: true });
    box.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, []);
  const drop = (): void => {
    type("");
    close();
  };
  const done = (): void => {
    if (text.trim() === "") return;
    type("");
    add(text.trim());
  };
  return (
    <div
      class="cm in"
      ref={box}
      onClick={(e) => {
        e.stopPropagation();
      }}
    >
      <textarea
        ref={area}
        rows={1}
        value={text}
        placeholder="Say what you think"
        aria-label="Comment"
        onInput={(e) => {
          type(e.currentTarget.value);
          tall(e.currentTarget);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) done();
          if (e.key === "Escape") {
            e.stopPropagation();
            drop();
          }
        }}
      />
      <div class="bt">
        <button type="button" class="btn" onClick={drop}>
          Cancel
        </button>
        <button type="button" class="btn p" disabled={text.trim() === ""} onClick={done}>
          Add
        </button>
      </div>
    </div>
  );
}

/** A comment: waiting to be sent, being worked on, or done and folded to what was changed. */
function Note({ c, artifact }: { c: Comment; artifact: Artifact }): JSX.Element {
  const { backend, refused } = useUi();
  const [open, set] = useState(false);
  const [reply, type] = useState("");
  const box = useRef<HTMLDivElement>(null);
  const had = useRef<{ state: string; h: number }>(undefined);
  const now = `${c.state}${String(open)}`;
  useLayoutEffect(() => {
    const e = box.current;
    if (e === null) return;
    const h = e.offsetHeight;
    const old = had.current;
    had.current = { state: now, h };
    if (old === undefined || old.state === now || reduced()) return;
    e.animate([{ height: `${String(old.h)}px` }, { height: `${String(h)}px` }], {
      duration: 380,
      easing: open ? SPRING : EASE,
    });
  }, [now]);
  const stop = (e: Event): void => {
    e.stopPropagation();
  };
  if (c.state === "done" && !open) {
    return (
      <div class="cm fold in" ref={box} onClick={stop}>
        <Tick />
        <span>{c.answer ?? "Done"}</span>
        <button
          type="button"
          class="plain"
          onClick={() => {
            set(true);
          }}
        >
          Reopen
        </button>
      </div>
    );
  }
  return (
    <div class="cm" ref={box} onClick={stop}>
      {c.text}
      {c.state === "sent" ? (
        <small>
          <span class="spin" />
          {AGENT[artifact.writing ?? artifact.sessions[0]?.agent ?? "cc"]} is on it
        </small>
      ) : null}
      {c.answer === undefined || c.state === "sent" ? null : (
        <div class="ans8">
          <Avatar kind={artifact.sessions[0]?.agent ?? "cc"} small />
          <span>{c.answer}</span>
        </div>
      )}
      {c.reply === undefined ? null : <div class="mine8">{c.reply}</div>}
      {c.state === "done" ? (
        <input
          class="reply8"
          value={reply}
          placeholder="Reply"
          aria-label="Reply"
          autofocus
          onInput={(e) => {
            type(e.currentTarget.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              set(false);
            }
            if (e.key !== "Enter" || reply.trim() === "") return;
            set(false);
            type("");
            backend
              .act({ do: "comment-reply", artifact: artifact.id, id: c.id, text: reply.trim() })
              .catch(() => {
                refused();
              });
          }}
        />
      ) : c.state === "draft" ? (
        <button
          type="button"
          class="x8"
          aria-label="Take the comment out"
          onClick={() => {
            void backend.act({ do: "comment-drop", artifact: artifact.id, id: c.id });
          }}
        >
          {ICON.cross}
        </button>
      ) : null}
    </div>
  );
}

/** The bar that counts the comments and sends them. */
export function Send({ artifact, to }: { artifact: Artifact; to?: string }): JSX.Element | null {
  const { backend, toast, refused, phone } = useUi();
  const drafts = artifact.comments_.filter((c) => c.state === "draft").length;
  const [ask, who] = useState(false);
  const [out, leave] = useState(false);
  const [n, keep] = useState(drafts);
  const [hop, tick] = useState(false);
  useEffect(() => {
    if (drafts > 0) {
      leave(false);
      if (n > 0 && drafts !== n) {
        tick(true);
        after(500, () => {
          tick(false);
        });
      }
      keep(drafts);
    } else if (n > 0) {
      leave(true);
      return after(350, () => {
        keep(0);
      });
    }
    return undefined;
  }, [drafts]);
  const send = (session: string, title?: string): void => {
    who(false);
    backend.act({ do: "comments-send", artifact: artifact.id, to: session }).then(
      () => {
        if (title !== undefined) toast(`Sent to ${title}`);
      },
      () => {
        refused();
      },
    );
  };
  useEffect(() => {
    if (drafts === 0) return;
    const key = (e: KeyboardEvent): void => {
      if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey) || e.target instanceof HTMLTextAreaElement)
        return;
      if (to === undefined) who(true);
      else send(to);
    };
    addEventListener("keydown", key);
    return () => {
      removeEventListener("keydown", key);
    };
  }, [drafts, to]);
  if (n === 0) return null;
  return (
    <>
      {ask ? (
        <Menu
          class="who"
          close={() => {
            who(false);
          }}
        >
          {artifact.sessions.map((s) => (
            <button
              type="button"
              key={s.id}
              onClick={() => {
                send(s.id, s.title);
              }}
            >
              <Avatar kind={s.agent} small />
              <span>
                {s.title}
                <small>{s.about}</small>
              </span>
            </button>
          ))}
          <button
            type="button"
            onClick={() => {
              send("new");
            }}
          >
            <span class="av s dd">{ICON.plus}</span>
            <span>
              A new session<small>Starts with the artifact attached</small>
            </span>
          </button>
        </Menu>
      ) : null}
      <div class={`dsend ${out ? "out" : ""}`}>
        <span>
          {to === undefined
            ? phone
              ? "Who should do it?"
              : "Who should make these changes?"
            : "To this session"}
        </span>
        <button
          type="button"
          class={`btn p ${hop ? "tick" : ""}`}
          data-send
          onClick={() => {
            if (to === undefined) who(!ask);
            else send(to);
          }}
        >
          {ICON.up}
          Send {n} {plural(n, "comment")}
        </button>
      </div>
    </>
  );
}

const DOT: Record<Author, string> = { cc: "--pch", cx: "--blu", oc: "--lil", you: "--ink" };

/** The versions as a track under the finger. */
export function Versions({
  artifact,
  at,
  see,
  restored,
}: {
  artifact: Artifact;
  at: number;
  see: (n: number) => void;
  restored: (n: number) => void;
}): JSX.Element {
  const { backend, toast, refused } = useUi();
  const [held, hold] = useState(false);
  const all = artifact.versions;
  const i = Math.max(
    0,
    all.findIndex((v) => v.n === at),
  );
  const v = all[i];
  const step = 100 / Math.max(1, all.length - 1);
  const put = (e: PointerEvent, track: HTMLElement): void => {
    const r = track.getBoundingClientRect();
    const p = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    const n = all[Math.round(p * (all.length - 1))];
    if (n !== undefined && n.n !== at) see(n.n);
  };
  return (
    <div class="dver">
      <div class="l">
        <b>
          Version {i + 1} of {all.length}
        </b>
        <span>
          {v?.note}
          {v === undefined
            ? ""
            : `, ${new Date(v.at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`}
        </span>
        <button
          type="button"
          class="btn p"
          disabled={i === all.length - 1}
          style={i === all.length - 1 ? { opacity: 0.4 } : {}}
          onClick={() => {
            backend.act({ do: "artifact-version", artifact: artifact.id, version: at }).then(
              () => {
                toast(`Version ${String(i + 1)} is back on top`);
                restored(at);
              },
              () => {
                refused();
              },
            );
          }}
        >
          Restore
        </button>
      </div>
      <div
        class="trk"
        role="slider"
        tabIndex={0}
        aria-label="Version"
        aria-valuemin={1}
        aria-valuemax={all.length}
        aria-valuenow={i + 1}
        style={{ "--p": String(i * step) }}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          hold(true);
          put(e, e.currentTarget);
        }}
        onPointerMove={(e) => {
          if (held) put(e, e.currentTarget);
        }}
        onPointerUp={() => {
          hold(false);
        }}
        onKeyDown={(e) => {
          const to = all[i + (e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0)];
          if (to !== undefined && to.n !== at) see(to.n);
        }}
      >
        <u />
        {all.map((x, j) => (
          <i key={x.n} style={{ "--x": String(j * step), "--c": `var(${DOT[x.by]})` }} />
        ))}
        <span class={`kn ${held ? "on" : ""}`} />
      </div>
    </div>
  );
}

function Raw({ text }: { text: string }): JSX.Element {
  return (
    <div class="raw">
      {text.split("\n").map((l, i) => {
        const [, mark = "", rest = ""] = /^(#+ |- \[.\] |```\w*|\|)?(.*)$/.exec(l) ?? [];
        return (
          <div key={i} style={{ animationDelay: `${String(Math.min(i, 40) * 22)}ms` }}>
            {mark === "" ? null : <b>{mark}</b>}
            {rest.split(/(\[\[|\]\]|`)/).map((p, j) => (j % 2 === 1 ? <s key={j}>{p}</s> : p))}
          </div>
        );
      })}
    </div>
  );
}

/** The page turned over to its markdown, and back. */
export function Turned({
  artifact,
  raw,
  at,
}: {
  artifact: Artifact;
  raw: boolean;
  at?: number;
}): JSX.Element {
  const { backend } = useUi();
  const [side, show] = useState(raw);
  const [move, set] = useState("");
  const old = useLive<Artifact>(
    backend,
    at === undefined || at === artifact.versions.at(-1)?.n
      ? undefined
      : `artifacts/${artifact.id}/versions/${String(at)}`,
    true,
  );
  useEffect(() => {
    if (raw === side) return;
    set("flipo");
    const a = after(250, () => {
      show(raw);
      set("flipi");
    });
    const b = after(720, () => {
      set("");
    });
    return () => {
      a();
      b();
    };
  }, [raw]);
  const version = at !== undefined && at !== artifact.versions.at(-1)?.n;
  const shown = version ? (old.value ?? artifact) : artifact;
  return (
    <div class={`dsc ${artifact.reading === true ? "reads" : ""}`}>
      <div class={move}>
        {side ? <Raw text={shown.markdown} /> : <Page artifact={shown} still={version} />}
      </div>
    </div>
  );
}

/** What stands at the top of an artifact: versions, markdown and the rest. */
export function useTools(
  artifact: Artifact | undefined,
  o: { pin?: boolean; gone?: () => void } = {},
): { tools: JSX.Element | null; raw: boolean; at: number | undefined; see: (n?: number) => void } {
  const { backend, begin, toast, refused } = useUi();
  const [raw, turn] = useState(false);
  const [at, see] = useState<number>();
  const [more, open] = useState(false);
  const back = useMemo(() => ({ raw, at, see }), [raw, at]);
  if (artifact === undefined) return { tools: null, ...back };
  const act = (a: Parameters<typeof backend.act>[0], said?: string): void => {
    backend.act(a).then(
      () => {
        if (said !== undefined) toast(said);
      },
      () => {
        refused();
      },
    );
  };
  const one = (
    icon: JSX.Element,
    name: string,
    on: boolean | undefined,
    press: () => void,
  ): JSX.Element => (
    <button type="button" class="tb1" aria-label={name} aria-pressed={on} onClick={press}>
      {icon}
    </button>
  );
  const item = (icon: JSX.Element, name: string, press: () => void): ComponentChildren => (
    <button
      type="button"
      onClick={() => {
        open(false);
        press();
      }}
    >
      {icon}
      {name}
    </button>
  );
  const pin = (): void => {
    act(
      { do: "artifact-pin", artifact: artifact.id, pinned: !artifact.pinned },
      artifact.pinned ? "Unpinned" : "Pinned",
    );
  };
  return {
    ...back,
    tools: (
      <span class="dtl">
        {o.pin === true ? one(ICON.pin, "Pin", artifact.pinned, pin) : null}
        {one(ICON.clock, "Versions", at !== undefined, () => {
          see(at === undefined ? artifact.versions.at(-1)?.n : undefined);
        })}
        {one(ICON.raw, "Markdown", raw, () => {
          turn(!raw);
        })}
        {one(ICON.more, "More", undefined, () => {
          open(!more);
        })}
        {more ? (
          <Menu
            close={() => {
              open(false);
            }}
          >
            {item(ICON.pin, artifact.pinned ? "Unpin" : "Pin", pin)}
            {item(ICON.copy, "Copy as markdown", () => {
              navigator.clipboard.writeText(artifact.markdown).then(
                () => {
                  toast("Copied as markdown");
                },
                () => {
                  toast("This browser does not let a page copy");
                },
              );
            })}
            {item(ICON.download, "Download", () => {
              const a = document.createElement("a");
              a.href = URL.createObjectURL(
                new Blob([artifact.markdown], { type: "text/markdown" }),
              );
              a.download = `${artifact.title}.md`;
              a.click();
              URL.revokeObjectURL(a.href);
            })}
            {item(ICON.plus, "New session with this", () => {
              begin({ artifact: { id: artifact.id, title: artifact.title } });
            })}
            {item(ICON.bin, "Delete", () => {
              act({ do: "artifact-delete", artifact: artifact.id });
              toast(`Deleted ${artifact.title}`, {
                undo: () => {
                  act({ do: "artifact-restore", artifact: artifact.id });
                },
              });
              o.gone?.();
            })}
          </Menu>
        ) : null}
      </span>
    ),
  };
}
