import type { ComponentChildren, JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useNow } from "../context.ts";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { span } from "../text.ts";
import type { Power, RepoSync, Wake } from "../types.ts";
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
export function PowerUp({ wake, retry }: { wake: Wake; retry: () => void }): JSX.Element {
  const [, look] = useState(0);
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
  const each = Math.max(500, wake.usual / 5);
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
        done={1}
        look="bad"
        clip="fault"
        title="It did not wake"
        about={wake.error}
      >
        <div class="pk">
          <button type="button" class="btn p" onClick={retry}>
            Try again
          </button>
        </div>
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
      title={ready ? "Ready" : "Powering up"}
      about={
        ready
          ? `${String(wake.repos.length)} repos synced, ${String(commits)} new commits`
          : `Usually about ${String(Math.round(wake.usual / 1000))} seconds.`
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

/** devbox sleeps and somebody signed in is here: only their press wakes it. */
export function Standby({ power, wake }: { power: Power; wake: () => void }): JSX.Element {
  const now = useNow();
  return (
    <Stage
      look="standby"
      clip="off"
      title="devbox is powered down"
      about={`It went to sleep ${span(now - power.since).replace(/ min$/, " minutes")} ago, with nothing running.`}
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
      </div>
    </Stage>
  );
}
