import type { ComponentChildren, JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useNow } from "../context.ts";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { short, span } from "../text.ts";
import type { Down, Power, RepoSync, Wake } from "../types.ts";
import { Dock } from "../ui/dock.tsx";
import { ICON, Tick } from "../ui/icons.tsx";

/** The hangar: the whole screen, always dark, with the machine in its ring. */
export function Stage({
  segments = 1,
  done = 0,
  look = "",
  clip,
  progress,
  title,
  about,
  children,
}: {
  segments?: number;
  done?: number;
  look?: "" | "standby" | "bad";
  clip: ClipName;
  progress?: number;
  title: string;
  about: string;
  children?: ComponentChildren;
}): JSX.Element {
  return (
    <section class="full">
      <div class={`dock ${look}`}>
        <Dock segments={segments} done={done} />
        <Mech clip={clip} {...(progress === undefined ? {} : { progress })} />
      </div>
      <h2>{title}</h2>
      <p>{about}</p>
      {children}
    </section>
  );
}

const PHASES = [
  "Waking the VM",
  "Restoring memory",
  "Starting Rex",
  "Starting DevRex",
  "Syncing repos",
];

/** Power-up, by the real wake: a fin for each phase, and a tag for each repository while they sync. */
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
  const [, look] = useState(0);
  const [more, tell] = useState(false);
  // Between two answers of the gateway the part goes on by the time the phase usually takes.
  const at = useRef({ phase: wake.phase, part: wake.part, t: performance.now() });
  if (at.current.phase !== wake.phase || at.current.part !== wake.part)
    at.current = { phase: wake.phase, part: wake.part, t: performance.now() };
  useEffect(() => {
    if (wake.error !== undefined || wake.phase >= 5) return;
    const id = setInterval(() => {
      look((n) => n + 1);
    }, 50);
    return () => {
      clearInterval(id);
    };
  }, [wake.phase, wake.error]);
  const each = Math.max(500, wake.each?.[wake.phase] ?? wake.usual / 5);
  const part =
    wake.phase >= 5
      ? 0
      : wake.phase === 4 && wake.repos.length > 0
        ? wake.part
        : Math.min(0.96, wake.part + (performance.now() - at.current.t) / each);
  const done = Math.min(1, (wake.phase + part) / 5);
  if (wake.error !== undefined) {
    return (
      <Stage
        segments={5}
        done={Math.min(1, (wake.phase + wake.part) / 5)}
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
  const ready = wake.phase >= 5;
  const commits = wake.repos.reduce((a, r) => a + r.commits, 0);
  return (
    <Stage
      segments={5}
      done={done}
      clip={ready ? "ready" : "boot"}
      {...(ready ? {} : { progress: done })}
      title={ready ? "Ready" : editor ? "Opening the editor" : "Powering up"}
      about={
        ready
          ? `${String(wake.repos.length)} repos synced, ${String(commits)} new commits`
          : `${editor ? "Powering up first. " : ""}Usually about ${String(Math.round(wake.usual / 1000))} seconds.`
      }
    >
      <div class="phs">
        {PHASES.map((p, i) => (
          <div key={p} class={i < wake.phase ? "ok" : i === wake.phase ? "on" : ""}>
            {p}
            <span>
              {i < wake.phase
                ? `${((wake.took[i] ?? 0) / 1000).toFixed(1)} s`
                : i === 4 && wake.phase === 4 && wake.repos.length > 0
                  ? `${String(wake.repos.filter((r) => r.state === "ok" || r.state === "fail").length)} of ${String(wake.repos.length)}`
                  : ""}
            </span>
          </div>
        ))}
      </div>
      <div class={`rps ${wake.phase >= 4 ? "on" : ""}`}>
        {wake.repos.map((r, i) => (
          <Repo key={r.name} r={r} i={i} />
        ))}
      </div>
    </Stage>
  );
}

const Repo = ({ r, i }: { r: RepoSync; i: number }): JSX.Element => (
  <div class={r.state} style={{ "--i": String(i), "--f": String(r.state === "ok" ? 1 : r.part) }}>
    <i>{r.state === "wait" ? <u /> : r.state === "get" ? <span class="spin" /> : <Tick />}</i>
    <span>{r.name}</span>
    <em>{r.state === "ok" && r.commits > 0 ? `+${String(r.commits)}` : ""}</em>
  </div>
);

/** Its memory is being saved. It cannot be stopped halfway, but it can wake right after. */
export function GoingDown({ down, wake }: { down: Down; wake: () => void }): JSX.Element {
  const [again, ask] = useState(down.again);
  const of = (n: number): string => (n / 1024 ** 3).toFixed(1);
  const left = Math.max(1, Math.round(down.left / 1000));
  return (
    <Stage
      segments={3}
      done={Math.min(1, (down.phase + down.part) / 3)}
      clip="down"
      title="Going to sleep"
      about={
        down.phase === 0
          ? "Upkeep first: updates and cleaning, while nothing runs."
          : down.phase === 1
            ? `Saving its memory: ${of(down.saved)} of ${of(down.total)} GiB, about ${String(left)} seconds left.`
            : "Its memory is saved."
      }
    >
      <div class="phs t3">
        {[
          [
            "Upkeep",
            down.upkeep === undefined ? "" : `${String(Math.round(down.upkeep / 1000))} s`,
          ],
          ["Saving memory", down.phase < 1 ? "" : `${of(down.saved)} of ${of(down.total)} GiB`],
          ["Asleep", ""],
        ].map(([name, about], i) => (
          <div key={name} class={i < down.phase ? "ok" : i === down.phase ? "on" : ""}>
            {name}
            <span>{about}</span>
          </div>
        ))}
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
