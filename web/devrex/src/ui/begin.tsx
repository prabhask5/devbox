import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { inUse } from "../backend.ts";
import type { Begin } from "../context.ts";
import { usePart, useUi } from "../context.ts";
import { AGENT, few, size } from "../text.ts";
import type { AgentKind } from "../types.ts";
import { ScheduleSheet } from "../pages/sheets.tsx";
import { signInTo } from "../pages/signin.tsx";
import { Avatar, ICON } from "./icons.tsx";
import { startsWith } from "./model.tsx";
import type { Picked } from "./model.tsx";
import { Mood } from "./mood.tsx";
import { Overlay } from "./kit.tsx";
import { during } from "./busy.ts";
import { useDraft } from "../draft.ts";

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

/** The new-session sheet. */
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
  const ui = useUi();
  const { backend, go, toast, refused, sheet } = ui;
  const load = usePart((s) => s.load);
  const settings = usePart((s) => s.settings);
  const power = usePart((s) => s.power.state);
  const asleep = power === "asleep" || power === "stopped";
  const { artifact } = o;
  const [kind, take] = useState<AgentKind>(() => {
    if (o.terminal === true) return "tm";
    const a = settings?.start.agent;
    return a === undefined || a === "last" ? (last().agent ?? "cc") : a;
  });
  const [text, type] = useDraft(
    o.text === undefined && artifact === undefined ? "new" : undefined,
    o.text ??
      (artifact === undefined ? "" : `Read the ${artifact.title}, then build the first step.`),
  );
  const [repo, choose] = useState(last().repo ?? "");
  const [branch, on] = useState<string>();
  const [picked, set] = useState<Picked>();
  const [plan, planning] = useState(false);
  const [looks, look] = useState(false);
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
    if (!looks || place === "") return;
    void during(
      backend.read<string[]>(`repos/${place}/branches`).then(know, () => {
        know([]);
      }),
      "",
      true,
    );
  }, [looks, place]);
  const mine = settings?.agents.find((a) => a.kind === kind);
  const models = mine?.models ?? [];
  const out = kind !== "tm" && mine?.signedIn === false;
  const at = picked ?? (kind === "tm" ? { model: "", effort: "" } : startsWith(settings, kind));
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
  const send = (): void => {
    try {
      localStorage.setItem(LAST, JSON.stringify({ agent: kind, repo: place }));
    } catch {
      // Without storage it proposes Claude Code and the first repository.
    }
    if (asleep) void backend.act({ do: "wake" });
    backend
      .act({
        do: "start",
        start: {
          agent: kind,
          repo: place,
          text: kind === "tm" ? "" : text.trim(),
          ...(branch === undefined ? {} : { branch }),
          ...(artifact === undefined ? {} : { artifact: artifact.id }),
          ...(at.model === "" ? {} : { model: at.model }),
          ...(at.effort === "" ? {} : { effort: at.effort }),
          ...(plan ? { plan } : {}),
          ...(images.length === 0 ? {} : { images: images.map((i) => i.id) }),
        },
      })
      .then(
        ({ id }) => {
          // It is sent: what stands there next time is not this.
          type("");
          // From an artifact the user goes with it; otherwise it lands in the list.
          if (id !== undefined && artifact !== undefined) go(`/sessions/${id}`);
        },
        () => {
          refused();
        },
      );
    close();
    if (artifact === undefined) go("/sessions", "swap");
  };
  return (
    <>
      <h3>New session</h3>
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
              during(backend.upload(f)).then(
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
        {artifact === undefined ? null : (
          <span class="chip dc">
            {ICON.artifact}
            {artifact.title}
          </span>
        )}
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
        {kind === "tm" ? null : (
          <label class="chip pickc">
            {branch ?? "New branch from main"}
            <select
              aria-label="Branch"
              value={branch ?? ""}
              onPointerDown={() => {
                look(true);
              }}
              onFocus={() => {
                look(true);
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
            {out ? null : <Mood models={models} value={at} set={set} />}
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
            {artifact !== undefined ? null : (
              <button
                type="button"
                class="chip"
                onClick={() => {
                  close();
                  sheet(
                    (shut) => (
                      <ScheduleSheet
                        close={shut}
                        first={{ agent: kind, text, repo: place, ...at }}
                      />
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
      </div>
      <div class="shf">
        <span class="fit">{out ? `${AGENT[kind]} isn't signed in yet` : fit}</span>
        <button
          type="button"
          class="btn p"
          data-start
          onClick={
            out
              ? () => {
                  signInTo(ui, kind);
                }
              : send
          }
        >
          {out ? "Sign in" : asleep ? "Power up" : full ? "Start anyway" : "Start"}
        </button>
      </div>
    </>
  );
}
