import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { inUse } from "../backend.ts";
import type { Begin } from "../context.ts";
import { usePart, useUi } from "../context.ts";
import { AGENT, few, size } from "../text.ts";
import type { AgentKind } from "../types.ts";
import { Models } from "../pages/composer.tsx";
import { ScheduleSheet } from "../pages/sheets.tsx";
import { Avatar, ICON } from "./icons.tsx";
import { Choice, Overlay } from "./kit.tsx";

const KINDS: AgentKind[] = ["cc", "cx", "oc", "tm"];
const LAST = "devrex-last";
interface Last {
  agent?: AgentKind;
  repo?: string;
}
function last(): Last {
  try {
    return JSON.parse(localStorage.getItem(LAST) ?? "{}") as Last;
  } catch {
    return {};
  }
}
/** What one agent needs to start, as devbox measures it. */
const NEEDS = 700 * 1024 ** 2;

/** The new-session sheet: a new one, or an open one that is given what is in it. */
export function NewSession({
  first,
  close,
}: {
  first: Begin | undefined;
  close: () => void;
}): JSX.Element {
  const { phone } = useUi();
  // What it was opened with stays while it leaves.
  const [shown, keep] = useState(first);
  useEffect(() => {
    if (first !== undefined) keep(first);
  }, [first]);
  const o = first ?? shown ?? {};
  return (
    <Overlay open={first !== undefined} close={close} class="nw" label="New session">
      {phone ? <div class="grab" /> : null}
      <Sheet o={o} close={close} />
    </Overlay>
  );
}

function Sheet({ o, close }: { o: Begin; close: () => void }): JSX.Element {
  const { backend, go, toast, sheet, phone } = useUi();
  const load = usePart((s) => s.load);
  const settings = usePart((s) => s.settings);
  const power = usePart((s) => s.power.state);
  const sessions = usePart((s) => s.sessions);
  const asleep = power === "asleep" || power === "stopped";
  const { from, doc } = o;
  const [kind, take] = useState<AgentKind>(() => {
    if (o.terminal === true) return "tm";
    const a = settings?.start.agent;
    return a === undefined || a === "last" ? (last().agent ?? "cc") : a;
  });
  const [text, type] = useState(
    o.text ?? (doc === undefined ? "" : `Read the ${doc.title}, then build the first step.`),
  );
  const [repo, choose] = useState(from?.repo ?? last().repo ?? "");
  const [branch, on] = useState(from?.branch);
  const [model, set] = useState<{ model: string; effort: string }>();
  const [plan, planning] = useState(false);
  const [menu, open] = useState<"model" | "branch">();
  const [to, whom] = useState<"new" | "open">("new");
  const [session, pick] = useState("");
  const [images, attach] = useState<{ src: string; id: string }[]>([]);
  const [branches, know] = useState<string[]>([]);
  const area = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    area.current?.focus({ preventScroll: true });
    return backend.need("settings", "load");
  }, []);
  const repos = settings?.repos ?? [];
  const place = repo === "" ? (repos[0]?.name ?? "") : repo;
  useEffect(() => {
    if (menu !== "branch" || place === "") return;
    backend.read<string[]>(`repos/${place}/branches`).then(know, () => {
      know([]);
    });
  }, [menu, place]);
  const mine = settings?.agents.find((a) => a.kind === kind);
  const models = mine?.models ?? [];
  const start = settings?.start;
  const out = kind !== "tm" && to === "new" && mine?.signedIn === false;
  const at = model ?? {
    model: models.some((m) => m.name === start?.model)
      ? (start?.model ?? "")
      : (models[0]?.name ?? ""),
    effort: start?.effort ?? "",
  };
  const agents = (sessions ?? []).filter((s) => s.agent !== "tm" && s.state !== "stop");
  const chosen = agents.find((s) => s.id === session) ?? agents[0];
  const full = load !== undefined && load.room <= 0;
  const free = load === undefined ? 0 : load.memory.total - inUse(load);
  const fit = asleep
    ? "devbox is asleep. It powers up first"
    : full
      ? `It needs about ${size(NEEDS)}; ${size(free)} is free`
      : kind === "tm"
        ? "A shell on devbox"
        : load !== undefined && load.room < 2
          ? `Its own copy of the repo. Room for ${few(load.room)} more`
          : "Its own copy of the repo";
  const words = [text.trim(), ...(from?.bad === undefined ? [] : [from.note])]
    .filter(Boolean)
    .join("\n\n");
  const signIn = (): void => {
    backend.act({ do: "set", key: `agent.${kind}`, value: "signin" }).then(
      ({ id }) => {
        if (id === undefined) return;
        close();
        go(id, "swap");
      },
      (e: unknown) => {
        toast(e instanceof Error ? e.message : "devbox did not answer");
      },
    );
  };
  const send = (): void => {
    const go1 = (path: string): void => {
      close();
      go(path, "swap");
    };
    try {
      localStorage.setItem(LAST, JSON.stringify({ agent: kind, repo: place }));
    } catch {
      // Without storage it proposes Claude Code and the first repository.
    }
    if (asleep) void backend.act({ do: "wake" });
    if (to === "open" && chosen !== undefined) {
      backend.act({ do: "send", session: chosen.id, text: words, id: crypto.randomUUID() }).then(
        () => {
          go1(`/sessions/${chosen.id}`);
        },
        () => {
          toast("devbox did not take the message");
        },
      );
      return;
    }
    backend
      .act({
        do: "start",
        start: {
          agent: kind,
          repo: place,
          text: kind === "tm" ? "" : words,
          ...(branch === undefined ? {} : { branch }),
          ...(doc === undefined ? {} : { doc: doc.id }),
          ...(kind === "tm" ? {} : at),
          ...(plan ? { plan } : {}),
          ...(images.length === 0 ? {} : { images: images.map((i) => i.id) }),
        },
      })
      .then(
        ({ id }) => {
          // From somewhere else the user goes with it; otherwise it lands in the list.
          if (id !== undefined && (from !== undefined || doc !== undefined)) go(`/sessions/${id}`);
        },
        (e: unknown) => {
          toast(e instanceof Error ? e.message : "The session did not start");
        },
      );
    if (from === undefined && doc === undefined) go1("/sessions");
    else close();
  };
  return (
    <>
      <h3>
        {from === undefined
          ? "New session"
          : from.bad === undefined
            ? "Ask an agent"
            : "Send to an agent"}
      </h3>
      {from === undefined ? null : (
        <div class="towho">
          <Choice
            options={[
              { value: "new", label: "New session" },
              { value: "open", label: "An open one" },
            ]}
            value={to}
            pick={whom}
          />
        </div>
      )}
      {to === "open" ? (
        <div class="goes pick8">
          {agents.length === 0 ? <p>No session is open.</p> : null}
          {agents.map((s) => (
            <button
              type="button"
              key={s.id}
              class={s.id === chosen?.id ? "on" : ""}
              onClick={() => {
                pick(s.id);
              }}
            >
              <Avatar kind={s.agent} small />
              <span>
                {s.title}
                <small>
                  {s.place}, {s.status.toLowerCase()}
                </small>
              </span>
            </button>
          ))}
        </div>
      ) : (
        <div class="kinds" role="radiogroup" aria-label="Agent">
          {KINDS.map((k) => (
            <button
              key={k}
              type="button"
              role="radio"
              aria-checked={k === kind}
              class={k === kind ? "on" : ""}
              onClick={() => {
                take(k);
                set(undefined);
              }}
            >
              <Avatar kind={k} />
              {AGENT[k]}
            </button>
          ))}
        </div>
      )}
      {kind === "tm" ? null : (
        <textarea
          ref={area}
          class="prompt"
          value={text}
          aria-label="What should it do?"
          placeholder="What should it do?"
          onInput={(e) => {
            type(e.currentTarget.value);
          }}
          onPaste={(e) => {
            const files = [...(e.clipboardData?.files ?? [])].filter((f) =>
              f.type.startsWith("image/"),
            );
            if (files.length === 0) return;
            e.preventDefault();
            for (const f of files)
              backend.upload(f).then(
                (id) => {
                  attach((l) => [...l, { src: URL.createObjectURL(f), id }]);
                },
                () => {
                  toast(`${f.name} was not taken`);
                },
              );
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) send();
          }}
        />
      )}
      {images.length === 0 ? null : (
        <div class="atts">
          {images.map((i) => (
            <div key={i.id}>
              <img src={i.src} alt="" />
            </div>
          ))}
        </div>
      )}
      <div class="chips opts8" style={kind === "tm" ? { marginTop: "12px" } : {}}>
        {doc === undefined ? null : (
          <span class="chip dc">
            {ICON.doc}
            {doc.title}
          </span>
        )}
        {from === undefined ? null : (
          <>
            <span class="chip pr1">
              {ICON.pull}
              {from.chips[0]}
            </span>
            {from.bad === undefined ? null : <span class="chip bad1">{from.bad}</span>}
          </>
        )}
        {to === "open" ? null : (
          <>
            {from !== undefined ? null : (
              <label class="chip pickc">
                {ICON.branch}
                {place === "" ? "No repo" : place}
                <select
                  aria-label="Repository"
                  value={place}
                  onChange={(e) => {
                    choose(e.currentTarget.value);
                    on(undefined);
                  }}
                >
                  {repos.map((r) => (
                    <option key={r.name} value={r.name}>
                      {r.name}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {kind === "tm" || from?.branch !== undefined ? (
              from?.branch === undefined || kind === "tm" ? null : (
                <span class="chip">{from.branch}</span>
              )
            ) : (
              <label class="chip pickc">
                {branch ?? "New branch from main"}
                <select
                  aria-label="Branch"
                  value={branch ?? ""}
                  onPointerDown={() => {
                    open("branch");
                  }}
                  onFocus={() => {
                    open("branch");
                  }}
                  onChange={(e) => {
                    on(e.currentTarget.value === "" ? undefined : e.currentTarget.value);
                  }}
                >
                  <option value="">New branch from main</option>
                  {branches.map((b) => (
                    <option key={b} value={b}>
                      {b}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {kind === "tm" ? null : (
              <>
                <span class="menuw">
                  {menu === "model" ? (
                    <Models
                      models={models}
                      model={at.model}
                      effort={at.effort}
                      set={(m, effort) => {
                        set({ model: m, effort });
                      }}
                    />
                  ) : null}
                  <button
                    type="button"
                    class="chip"
                    aria-expanded={menu === "model"}
                    onClick={() => {
                      open(menu === "model" ? undefined : "model");
                    }}
                  >
                    {ICON.model}
                    {[at.model, at.effort.toLowerCase()].filter(Boolean).join(", ")}
                  </button>
                </span>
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
                {from !== undefined || doc !== undefined ? null : (
                  <button
                    type="button"
                    class="chip"
                    onClick={() => {
                      close();
                      sheet(
                        (shut) => (
                          <>
                            {phone ? <div class="grab" /> : null}
                            <ScheduleSheet
                              close={shut}
                              first={{ agent: kind, text, repo: place, ...at }}
                            />
                          </>
                        ),
                        "New session, later",
                        500,
                      );
                    }}
                  >
                    {ICON.clock}Now
                  </button>
                )}
              </>
            )}
          </>
        )}
      </div>
      <div class="shf">
        <span class="fit">
          {to === "open"
            ? "It reads this at its next step"
            : out
              ? `${AGENT[kind]} isn't signed in yet`
              : fit}
        </span>
        <button
          type="button"
          class="btn p"
          data-start
          disabled={
            (to === "open" && chosen === undefined) ||
            (!out && from !== undefined && kind !== "tm" && words === "")
          }
          onClick={out ? signIn : send}
        >
          {out
            ? "Sign in"
            : asleep
              ? "Power up"
              : to === "open"
                ? "Send"
                : full
                  ? "Start anyway"
                  : "Start"}
        </button>
      </div>
    </>
  );
}
