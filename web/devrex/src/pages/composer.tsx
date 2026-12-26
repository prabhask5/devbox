import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useUi } from "../context.ts";
import { AGENT } from "../text.ts";
import type { Chat, Found, Model, Session } from "../types.ts";
import { ICON } from "../ui/icons.tsx";
import { Choice } from "../ui/kit.tsx";

type Menu = "plus" | "at" | "slash" | "model";
interface Row {
  key: string;
  icon: JSX.Element;
  name: string;
  about: string;
  take: () => void;
}

/** The word the caret is in, when it starts with @ or is a / at the very start. */
function trigger(text: string, at: number): { menu: Menu; word: string; from: number } | undefined {
  const before = text.slice(0, at);
  const file = /(?:^|\s)@([^\s@]*)$/.exec(before);
  if (file !== null) {
    const word = file[1] ?? "";
    return { menu: "at", word, from: at - word.length - 1 };
  }
  const command = /^\/(\S*)$/.exec(before);
  return command === null ? undefined : { menu: "slash", word: command[1] ?? "", from: 0 };
}

/** The found letters stand out in what was found. */
function Lit({ text, word }: { text: string; word: string }): JSX.Element {
  const at = word === "" ? -1 : text.toLowerCase().indexOf(word.toLowerCase());
  if (at < 0) return <b>{text}</b>;
  return (
    <b>
      {text.slice(0, at)}
      <em>{text.slice(at, at + word.length)}</em>
      {text.slice(at + word.length)}
    </b>
  );
}

/** What @file and /command look like in the message while it is written. */
const marked = (text: string): (JSX.Element | string)[] =>
  text
    .split(/((?:^|(?<=\s))@\S+|^\/\S+)/)
    .map((p, i) => (/^[@/]\S/.test(p) && i % 2 === 1 ? <u key={i}>{p}</u> : p));

/** The message box: pictures, files, commands, the model, a plan, Send and Stop. */
export function Composer({
  s,
  chat,
  dead,
  sent,
}: {
  s: Session;
  chat: Chat;
  dead: boolean;
  /** Shows the message at once, and takes it back when devbox did not take it. */
  sent: (id: string, text: string) => () => void;
}): JSX.Element {
  const { backend, toast } = useUi();
  const [text, type] = useState("");
  const [images, attach] = useState<{ src: string; id?: string }[]>([]);
  const [menu, open] = useState<Menu>();
  const [plan, planning] = useState(false);
  const [found, find] = useState<Found[]>([]);
  const [at, point] = useState(0);
  const area = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const [word, look] = useState({ word: "", from: 0 });

  useEffect(() => {
    if (menu !== "at") return;
    let on = true;
    backend
      .read<Found[]>(`find?session=${encodeURIComponent(s.id)}&q=${encodeURIComponent(word.word)}`)
      .then(
        (list) => {
          if (on) find(list);
        },
        () => {
          if (on) find([]);
        },
      );
    return () => {
      on = false;
    };
  }, [menu, word.word]);
  // A tap beside a menu closes it.
  useEffect(() => {
    if (menu === undefined) return;
    const away = (e: PointerEvent): void => {
      if (!(e.target instanceof Element) || e.target.closest(".comp") === null) open(undefined);
    };
    addEventListener("pointerdown", away);
    return () => {
      removeEventListener("pointerdown", away);
    };
  }, [menu]);

  const fit = (): void => {
    const t = area.current;
    if (t === null) return;
    t.style.height = "auto";
    t.style.height = `${String(Math.min(160, t.scrollHeight))}px`;
  };
  useEffect(fit, [text]);
  const write = (value: string, caret: number): void => {
    type(value);
    const t = trigger(value, caret);
    if (t !== undefined) {
      look(t);
      point(0);
      open(t.menu);
    } else if (menu === "at" || menu === "slash") open(undefined);
  };
  /** Puts something in place of the word that opened the menu. */
  const put = (value: string): void => {
    const caret = area.current?.selectionStart ?? text.length;
    type(`${text.slice(0, word.from)}${value} ${text.slice(caret)}`);
    open(undefined);
    area.current?.focus();
  };
  const add = (files: Iterable<File>): void => {
    for (const f of files) {
      if (!f.type.startsWith("image/")) {
        void backend.upload(f).then(
          (id) => {
            type((t) => `${t}${t === "" || t.endsWith(" ") ? "" : " "}@${id} `);
          },
          () => {
            toast(`${f.name} was not taken`);
          },
        );
        continue;
      }
      const src = URL.createObjectURL(f);
      attach((l) => [...l, { src }]);
      backend.upload(f).then(
        (id) => {
          attach((l) => l.map((x) => (x.src === src ? { ...x, id } : x)));
        },
        () => {
          attach((l) => l.filter((x) => x.src !== src));
          toast(`${f.name} was not taken`);
        },
      );
    }
  };
  const start = (ch: "@" | "/"): void => {
    const next =
      ch === "/" ? `/${text}` : `${text}${text === "" || text.endsWith(" ") ? "" : " "}@`;
    type(next);
    look({ word: "", from: ch === "/" ? 0 : next.length - 1 });
    point(0);
    open(ch === "/" ? "slash" : "at");
    area.current?.focus();
  };
  const rows: Row[] =
    menu === "plus"
      ? [
          {
            key: "img",
            icon: ICON.image,
            name: "Photos and screenshots",
            about: "or paste",
            take: () => {
              open(undefined);
              picker.current?.click();
            },
          },
          {
            key: "file",
            icon: ICON.file,
            name: "A file or folder",
            about: "@",
            take: () => {
              start("@");
            },
          },
          {
            key: "doc",
            icon: ICON.doc,
            name: "A doc",
            about: "@",
            take: () => {
              start("@");
            },
          },
          {
            key: "cmd",
            icon: ICON.command,
            name: "A command",
            about: "/",
            take: () => {
              start("/");
            },
          },
        ]
      : menu === "at"
        ? found.slice(0, 5).map((f) => ({
            key: f.value,
            icon: f.kind === "doc" ? ICON.doc : ICON.file,
            name: f.name,
            about: f.where,
            take: () => {
              put(`@${f.value}`);
            },
          }))
        : menu === "slash"
          ? chat.commands
              .filter((c) => c.name.toLowerCase().includes(word.word.toLowerCase()))
              .slice(0, 5)
              .map((c) => ({
                key: c.name,
                icon: ICON.command,
                name: `/${c.name}`,
                about: c.about,
                take: () => {
                  put(`/${c.name}`);
                },
              }))
          : [];

  const ready = text.trim() !== "" || images.length > 0;
  const send = (): void => {
    if (!ready || dead) return;
    if (images.some((i) => i.id === undefined)) {
      toast("A picture is still on its way");
      return;
    }
    const id = crypto.randomUUID();
    const words = text.trim();
    const had = images;
    const back = sent(id, words);
    type("");
    attach([]);
    open(undefined);
    backend
      .act({
        do: "send",
        session: s.id,
        text: words,
        id,
        ...(had.length === 0 ? {} : { images: had.map((i) => i.id ?? "") }),
        ...(plan ? { plan: true } : {}),
      })
      .then(
        () => {
          planning(false);
        },
        () => {
          back();
          type(words);
          attach(had);
          toast("devbox did not take the message");
        },
      );
  };
  const stop = (): void => {
    backend.act({ do: "interrupt", session: s.id }).catch(() => {
      toast("It did not stop");
    });
  };
  const waits = s.state !== "run" || ready;
  return (
    <form
      class="comp"
      onSubmit={(e) => {
        e.preventDefault();
        send();
      }}
      onPaste={(e) => {
        const files = [...(e.clipboardData?.files ?? [])];
        if (files.length === 0) return;
        e.preventDefault();
        add(files);
      }}
      onDragOver={(e) => {
        e.preventDefault();
      }}
      onDrop={(e) => {
        e.preventDefault();
        add(e.dataTransfer?.files ?? []);
      }}
    >
      {menu === "model" ? (
        <Models
          models={chat.models}
          model={chat.model}
          effort={chat.effort}
          set={(model, effort) => {
            backend.act({ do: "model", session: s.id, model, effort }).catch(() => {
              toast("The model was not changed");
            });
          }}
        />
      ) : rows.length > 0 ? (
        <div class={`cmenu ${menu === "plus" ? "nar" : ""}`} role="listbox" aria-label="Add">
          {rows.map((r, i) => (
            <button
              type="button"
              role="option"
              aria-selected={i === at}
              class={i === at ? "sel" : ""}
              key={r.key}
              onPointerMove={() => {
                point(i);
              }}
              onClick={r.take}
            >
              {r.icon}
              <Lit text={r.name} word={menu === "at" ? word.word : ""} />
              <span>{r.about}</span>
            </button>
          ))}
        </div>
      ) : null}
      {images.length === 0 ? null : (
        <div class="atts">
          {images.map((i) => (
            <div key={i.src}>
              <img src={i.src} alt="" />
              <button
                type="button"
                class="x"
                aria-label="Take it out"
                onClick={() => {
                  attach((l) => l.filter((x) => x.src !== i.src));
                }}
              >
                {ICON.cross}
              </button>
            </div>
          ))}
        </div>
      )}
      <input
        ref={picker}
        type="file"
        multiple
        hidden
        onChange={(e) => {
          add(e.currentTarget.files ?? []);
          e.currentTarget.value = "";
        }}
      />
      <div class="field">
        <p class="under" aria-hidden="true">
          {marked(text)}
        </p>
        <textarea
          ref={area}
          rows={1}
          value={text}
          disabled={dead}
          aria-label={`Message ${AGENT[s.agent]}`}
          placeholder={dead ? "Resume it to go on" : `Message ${AGENT[s.agent]}`}
          onInput={(e) => {
            write(e.currentTarget.value, e.currentTarget.selectionStart);
          }}
          onKeyDown={(e) => {
            if (rows.length > 0 && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
              e.preventDefault();
              point((n) => (n + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length);
            } else if (rows.length > 0 && (e.key === "Enter" || e.key === "Tab")) {
              e.preventDefault();
              rows[at]?.take();
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              if (menu !== undefined) open(undefined);
              else if (s.state === "run") stop();
            } else if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
              e.preventDefault();
              send();
            }
          }}
        />
      </div>
      <div class="r">
        <button
          type="button"
          class="ib at"
          aria-label="Add"
          onClick={() => {
            point(0);
            open(menu === "plus" ? undefined : "plus");
          }}
        >
          {ICON.plus}
        </button>
        <button
          type="button"
          class="chip"
          onClick={() => {
            open(menu === "model" ? undefined : "model");
          }}
        >
          {ICON.model}
          {chat.model}
          {chat.effort === "" ? "" : `, ${chat.effort.toLowerCase()}`}
        </button>
        <button
          type="button"
          class={`chip ${plan ? "on" : ""}`}
          aria-pressed={plan}
          onClick={() => {
            planning(!plan);
          }}
        >
          {ICON.plan}Plan
        </button>
        {waits ? (
          <button type="submit" class="ib p" aria-label="Send" disabled={dead}>
            {ICON.up}
          </button>
        ) : (
          <button type="button" class="ib" aria-label="Stop" onClick={stop}>
            {ICON.stop}
          </button>
        )}
      </div>
    </form>
  );
}

/** The model and how hard it thinks, over the message box and in the new-session sheet. */
export function Models({
  models,
  model,
  effort,
  set,
}: {
  models: Model[];
  model: string;
  effort: string;
  set: (model: string, effort: string) => void;
}): JSX.Element {
  const efforts = models.find((m) => m.name === model)?.efforts ?? [];
  return (
    <div class="cmenu nar">
      <h5>Model</h5>
      {models.map((m) => (
        <button
          type="button"
          key={m.name}
          class={m.name === model ? "sel" : ""}
          aria-pressed={m.name === model}
          onClick={() => {
            set(m.name, m.efforts.includes(effort) ? effort : (m.efforts.at(-1) ?? ""));
          }}
        >
          {m.name === model ? <i class="acc">{ICON.tick}</i> : <i />}
          <b>{m.name}</b>
          <span>{m.about}</span>
        </button>
      ))}
      {efforts.length === 0 ? null : (
        <>
          <h5>Effort</h5>
          <Choice
            options={efforts}
            value={effort}
            pick={(e) => {
              set(model, e);
            }}
          />
        </>
      )}
    </div>
  );
}
