import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useNow } from "../context.ts";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { frames, reduced, useRoll } from "../motion.ts";
import { plural, short, span } from "../text.ts";
import type { Down, Power, RepoSync, Wake } from "../types.ts";
import { Dock } from "../ui/dock.tsx";
import { Eyes } from "../ui/eyes.tsx";
import { ICON, Tick } from "../ui/icons.tsx";

/** The ring and the machine in it, which go to where they are told as a heavy thing would. Only they
 * are drawn on every frame of it, and nothing of the page around them. */
function Heavy({
  segments,
  to,
  from,
  still = false,
  clip,
  as,
}: {
  segments: number;
  to: number;
  from: number;
  /** It is where it is, at once. */
  still?: boolean;
  clip: ClipName;
  /** How far in its clip the machine is by then; it plays by itself without. */
  as?: (done: number) => number;
}): JSX.Element {
  const gone = useGlide(to, from);
  const done = still ? to : gone;
  return (
    <>
      <Dock segments={segments} done={done} />
      <Mech clip={clip} {...(as === undefined ? {} : { progress: as(done) })} />
    </>
  );
}

/** The hangar: the whole screen, always dark, with the machine in its ring. */
export function Stage({
  segments = 1,
  done = 0,
  look = "",
  clip,
  ring,
  title,
  about,
  children,
}: {
  segments?: number;
  done?: number;
  look?: "" | "standby" | "bad" | "flash";
  clip: ClipName;
  /** The ring and the machine, where they move with what is under way. */
  ring?: JSX.Element;
  title: string;
  about: string;
  children?: ComponentChildren;
}): JSX.Element {
  return (
    <section class="full">
      <div class={`dock ${look}`}>
        {ring ?? (
          <>
            <Dock segments={segments} done={done} />
            <Mech clip={clip} />
          </>
        )}
      </div>
      <h2 key={title}>{title}</h2>
      <p class="says" key={about.replace(/\d+/g, "")}>
        {about}
      </p>
      {children}
    </section>
  );
}

const PHASES = [
  { name: "Waking the VM", says: "Opening one eye." },
  { name: "Restoring memory", says: "Remembering where everything was." },
  { name: "Starting Rex", says: "Warming up the servos." },
  { name: "Starting DevRex", says: "Finding its claws." },
  { name: "Syncing repos", says: "Fetching what happened without it." },
];

/** A value that goes to where it is told as a heavy thing would: it never jumps and never goes back. */
function useGlide(to: number, from: number): number {
  const [shown, show] = useState(from);
  const at = useRef({ v: from, to });
  at.current.to = Math.max(at.current.to, to);
  useEffect(() => {
    if (reduced()) return;
    return frames((ms) => {
      const s = at.current;
      const left = s.to - s.v;
      if (left < 0.0004) return;
      s.v += left * Math.min(1, ms / 260);
      show(s.v);
    });
  }, []);
  return reduced() ? at.current.to : shown;
}

/** Milliseconds since something began, counting on ten times a second. */
function useCount(began: number, runs: boolean): number {
  const [now, tick] = useState(Date.now);
  useEffect(() => {
    if (!runs) return;
    tick(Date.now());
    const id = setInterval(() => {
      tick(Date.now());
    }, 100);
    return () => {
      clearInterval(id);
    };
  }, [began, runs]);
  return Math.max(0, now - began);
}
const secs = (ms: number): string => `${(ms / 1000).toFixed(1)} s`;

/** Where the wake is between two answers of the gateway, by the time each phase usually takes. */
function useWake(wake: Wake): { began: number; part: number } {
  // The server's clock may be another: only this page's own is counted with.
  const at = useRef<{ phase: number; part: number; t: number; began: number }>(undefined);
  const now = Date.now();
  if (at.current === undefined) {
    const before = wake.took.reduce((a, t) => a + t, 0);
    const gone = now - wake.began - before;
    const had = gone > 0 && gone < 120_000 ? gone : 0; // else the two clocks don't agree
    at.current = { phase: wake.phase, part: wake.part, t: now, began: now - had };
  } else if (at.current.phase !== wake.phase)
    at.current = { phase: wake.phase, part: wake.part, t: now, began: now };
  else if (at.current.part !== wake.part) at.current = { ...at.current, part: wake.part, t: now };
  const each = Math.max(500, wake.each?.[wake.phase] ?? wake.usual / 5);
  // As steady as time, and past what it usually takes ever slower: it never ends a phase by itself.
  const t = (now - at.current.t) / each;
  const gone = t < 1 ? 0.92 * t : 0.92 + 0.07 * (1 - Math.exp(1 - t));
  const left = 1 - wake.part;
  return {
    began: at.current.began,
    part: wake.phase >= 5 ? 0 : wake.part + left * gone,
  };
}

/** How far the whole wake is. Each phase counts by the time it usually takes, and a short one for a
 * little: most of a wake is its memory, and the ring goes on all through it. */
function farOf(wake: Wake, part: number): number {
  const whole = PHASES.map((_, i) => wake.each?.[i] ?? wake.usual / 5);
  const all = whole.reduce((a, t) => a + t, 0);
  const share = whole.map((t) => Math.max(t, all * 0.06));
  const sum = share.reduce((a, t) => a + t, 0);
  return (
    share.reduce((a, t, i) => a + (i < wake.phase ? t : i === wake.phase ? t * part : 0), 0) / sum
  );
}

/** Power-up, by the real wake: a fin for each phase, and a belt of the repositories as they sync. */
export function PowerUp({
  wake,
  retry,
  editor = false,
}: {
  wake: Wake;
  retry: () => void;
  /** At `code.`: the editor comes after it. */
  editor?: boolean;
}): JSX.Element {
  const [more, tell] = useState(false);
  const runs = wake.error === undefined && wake.phase < 5;
  const { began, part } = useWake(wake);
  const here = useCount(began, runs);
  // The last phase is over before the gateway says how long it took: what was counted stands.
  const counted = useRef<number[]>([]);
  if (runs) counted.current[wake.phase] = here;
  const tookOf = (i: number): number => wake.took[i] ?? counted.current[i] ?? 0;
  const ready = wake.phase >= 5;
  const to = farOf(wake, part);
  const all = PHASES.slice(0, Math.min(5, wake.phase + 1)).reduce(
    (a, _, i) => a + (i < wake.phase ? tookOf(i) : here),
    0,
  );
  if (wake.error !== undefined) {
    return (
      <Stage
        segments={5}
        done={farOf(wake, wake.part)}
        look="bad"
        clip="fault"
        title="It did not wake"
        about={wake.error}
      >
        <div class="pk">
          <button type="button" class="btn p" onClick={retry}>
            Try again
          </button>
          {wake.detail === undefined ? null : (
            <button
              type="button"
              class="btn"
              aria-expanded={more}
              onClick={() => {
                tell(!more);
              }}
            >
              What happened
            </button>
          )}
        </div>
        {more ? <pre class="what8">{wake.detail}</pre> : null}
      </Stage>
    );
  }
  const commits = wake.repos.reduce((a, r) => a + r.commits, 0);
  const synced = wake.repos.filter((r) => r.state === "ok").length;
  const many = wake.repos.length;
  const usual = Math.round(wake.usual / 1000);
  return (
    <Stage
      look={ready ? "flash" : ""}
      clip={ready ? "ready" : "boot"}
      ring={
        <Heavy
          segments={5}
          to={ready ? 1 : to}
          from={Math.max(0, to - 0.06)}
          still={ready}
          clip={ready ? "ready" : "boot"}
          {...(ready ? {} : { as: (done: number) => done })}
        />
      }
      title={ready ? "Ready" : editor ? "Opening the editor" : "Powering up"}
      about={
        ready
          ? `${synced < many ? `${String(synced)} of ${String(many)}` : String(many)} ${plural(many, "repo")} synced, ${String(commits)} new ${plural(commits, "commit")}`
          : (PHASES[wake.phase]?.says ?? "")
      }
    >
      <p class="clock9" aria-hidden="true">
        <b>{secs(all)}</b>
        {ready
          ? ""
          : all > wake.usual * 1.1
            ? ", longer than usual"
            : ` of about ${String(usual)} s`}
      </p>
      <div class="phs">
        {PHASES.map((p, i) => {
          const is = i < wake.phase ? "ok" : i === wake.phase ? "on" : "";
          return (
            <div key={p.name} class={is} style={{ "--p": is === "on" ? part.toFixed(3) : "0" }}>
              <i class="ph9">{ICON.tick}</i>
              <b>{p.name}</b>
              <span>{is === "ok" ? secs(tookOf(i)) : is === "on" ? secs(here) : ""}</span>
            </div>
          );
        })}
      </div>
      {wake.phase < 4 || many === 0 ? null : <Repos list={wake.repos} />}
    </Stage>
  );
}

/** Pixels a second a long name goes by with: read as it passes. */
const PACE = 42;
/** Between a long name and its next time round, as in parts.css. */
const GAP = 28;

/** A name that is longer than its badge goes by in it, like the news under a picture, and comes round
 * again. The badge keeps its size, and what moves is one transform. */
function Name({ children }: { children: string }): JSX.Element {
  const box = useRef<HTMLSpanElement>(null);
  const [turn, turns] = useState(0);
  useLayoutEffect(() => {
    const [b, one] = [box.current, box.current?.querySelector("span > span")];
    if (b === null || !(one instanceof HTMLElement) || reduced()) return;
    turns(one.offsetWidth > b.clientWidth + 1 ? (one.offsetWidth + GAP) / PACE : 0);
  }, [children]);
  const long = turn > 0;
  return (
    <span
      ref={box}
      class={`nm9 ${long ? "long" : ""}`}
      style={long ? { "--turn": `${turn.toFixed(2)}s` } : {}}
    >
      <span>
        <span>{children}</span>
        {long ? <span aria-hidden="true">{children}</span> : null}
      </span>
    </span>
  );
}
/** One repository's badge. It keeps its size through all of it: the commits that came are a bubble on
 * its corner, so that no badge moves when another is done. */
function Badge({ repo: r, i }: { repo: RepoSync; i: number }): JSX.Element {
  return (
    <li
      class={r.state}
      style={{ "--i": String(i) }}
      aria-label={`${r.name}: ${
        r.state === "ok"
          ? r.commits > 0
            ? `${String(r.commits)} new ${plural(r.commits, "commit")}`
            : "current"
          : r.state === "fail"
            ? "not synced"
            : r.state === "get"
              ? "syncing"
              : "waits"
      }`}
    >
      <span class="in">
        {r.state === "get" ? <u /> : null}
        <b>
          <i>
            {r.state === "wait" ? (
              <s />
            ) : r.state === "get" ? (
              <Eyes mood="work" />
            ) : r.state === "fail" ? (
              ICON.warn
            ) : (
              <Tick />
            )}
          </i>
          <Name>{r.name}</Name>
        </b>
      </span>
      {r.state === "ok" && r.commits > 0 ? <em>+{r.commits}</em> : null}
    </li>
  );
}

/** What parts.css leaves above and below the badges for what goes out from them. */
const ROOM = 14;

/** A badge for each repository, all of them in sight and each in its place from the start. Several sync at
 * once: a light goes round each, and it bursts when it is done. More than there is room for go by as they
 * are synced. */
function Repos({ list }: { list: RepoSync[] }): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  const rows = useRef<HTMLUListElement>(null);
  const over = list.filter((r) => r.state === "ok" || r.state === "fail").length;
  const now = list.findIndex((r) => r.state === "get" || r.state === "wait");
  const at = now < 0 ? list.length - 1 : now;
  useLayoutEffect(() => {
    const [b, u] = [box.current, rows.current];
    const e = u?.children[at];
    if (b === null || u === null || !(e instanceof HTMLElement)) return;
    const room = b.clientHeight - 2 * ROOM;
    const more = Math.max(0, u.offsetHeight - room);
    b.classList.toggle("more", more > 1);
    const up = Math.min(more, Math.max(0, e.offsetTop - (room - e.offsetHeight) / 2));
    u.style.transform = `translateY(${String(-up)}px)`;
  }, [at, list.length]);
  return (
    <div class="rps">
      <p>
        <b>{over}</b> of {list.length} {plural(list.length, "repo")}
      </p>
      <div ref={box}>
        <ul ref={rows} class={over === list.length ? "all" : ""}>
          {list.map((r, i) => (
            <Badge key={r.name} repo={r} i={i} />
          ))}
        </ul>
      </div>
    </div>
  );
}

/** Its memory is being saved. It cannot be stopped halfway, but it can wake right after. */
export function GoingDown({ down, wake }: { down: Down; wake: () => void }): JSX.Element {
  const [again, ask] = useState(down.again);
  const of = (n: number): string => (n / 1024 ** 3).toFixed(1);
  const [heard, hear] = useState({ left: down.left, at: Date.now() });
  useEffect(() => {
    hear({ left: down.left, at: Date.now() });
  }, [down.left]);
  const gone = useCount(heard.at, down.phase < 2);
  const left = Math.max(1, Math.round((heard.left - gone) / 1000));
  const saved = useRoll(down.saved, 600);
  return (
    <Stage
      clip="down"
      ring={
        <Heavy
          segments={3}
          to={Math.min(1, (down.phase + down.part) / 3)}
          from={0}
          clip="down"
          as={(done) => Math.min(1, done * 1.15)}
        />
      }
      title="Going to sleep"
      about={
        down.phase === 0
          ? "Upkeep first: updates and cleaning, while nothing runs."
          : down.phase === 1
            ? `About ${String(left)} ${plural(left, "second")} left.`
            : "Its memory is saved."
      }
    >
      <div class="phs t3">
        {[
          ["Upkeep", down.upkeep === undefined ? "" : secs(down.upkeep)],
          ["Saving memory", down.phase < 1 ? "" : `${of(saved)} of ${of(down.total)} GiB`],
          ["Asleep", ""],
        ].map(([name, about], i) => {
          const is = i < down.phase ? "ok" : i === down.phase ? "on" : "";
          return (
            <div key={name} class={is} style={{ "--p": is === "on" ? down.part.toFixed(3) : "0" }}>
              <i class="ph9">{ICON.tick}</i>
              <b>{name}</b>
              <span>{about}</span>
            </div>
          );
        })}
      </div>
      <div class="pk">
        <button
          type="button"
          class="btn p"
          disabled={again}
          onClick={() => {
            ask(true);
            wake();
          }}
        >
          {again ? "It wakes right after" : "Wake it right after"}
        </button>
      </div>
    </Stage>
  );
}

/** "12 minutes", "3 h 20 minutes"; from two days on, days. */
const long = (ms: number): string =>
  ms < 2 * 86_400_000 ? span(ms).replace(/ min$/, " minutes") : short(ms);

/** devbox sleeps and somebody signed in is here: only their press wakes it. */
export function Standby({ power, wake }: { power: Power; wake: () => void }): JSX.Element {
  const now = useNow();
  return (
    <Stage
      look="standby"
      clip="off"
      title="devbox is powered down"
      about={
        power.since === 0
          ? "Its memory is saved. Everything goes on where it was."
          : `It went to sleep ${long(now - power.since)} ago, ${power.why ?? "with nothing running"}.`
      }
    >
      <div class="pk">
        <button type="button" class="btn p" onClick={wake}>
          {ICON.power}Power up
        </button>
      </div>
    </Stage>
  );
}

export function Mismatch({ speaks, tested }: { speaks: number; tested: number }): JSX.Element {
  return (
    <Stage
      done={1}
      look="bad"
      clip="fault"
      title="Rex changed under DevRex"
      about={`Rex now speaks API revision ${String(speaks)}. DevRex is tested up to ${String(tested)}, so it stops rather than guess.`}
    >
      <div class="pk">
        <button
          type="button"
          class="btn p"
          onClick={() => {
            void navigator.clipboard.writeText("devbox update");
          }}
        >
          Copy: devbox update
        </button>
        <a
          class="btn"
          href="https://github.com/prabhask5/devbox/releases"
          target="_blank"
          rel="noreferrer"
        >
          What changed
        </a>
      </div>
    </Stage>
  );
}
