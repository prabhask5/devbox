import type { GatewayStatus, SyncState, Wake } from "./status.ts";
import {
  estimateOf,
  phasesOf,
  progress,
  readyHow,
  rowsOf,
  seconds,
  spoken,
  waitedMs,
} from "./wake.ts";

/** What the gateway tells the page about the request it answered with the boot screen. */
export interface Boot {
  host: string;
  /** The app the request was for; code-server is the only one. */
  app: "code";
  needsAuth: boolean;
  /** The devbox was awake when the page was served, before the first status arrives. */
  awake?: boolean;
  error?: string;
  /** After a failed sign-in: the page the form should still return to. */
  next?: string;
  upstreamDown?: boolean;
  unconfigured?: boolean;
  /** A page load nobody may be looking at (a restored tab): the VM is woken only by a click. */
  askWake?: boolean;
}

export interface AppProps {
  boot: Boot;
  /** The latest gateway status; absent until the event stream delivers one. */
  status?: GatewayStatus | undefined;
  /** The gateway's clock, in ms. */
  now: number;
  /** The page to return to after signing in. */
  next: string;
  onSkip: () => void;
  onRetry: () => void;
  /** Wakes the VM, from the button a page that asks shows. */
  onWake?: () => void;
  /**
   * The page saw this wake under way. A page without the cookie, or one that asks, follows only
   * such a wake: the status keeps the last wake after it ended.
   */
  followed?: boolean;
}

type Dot = "" | "live" | "ok" | "bad";

interface Headline {
  dot: Dot;
  title: string;
  sub: string;
}

/** What the page should do by itself once it shows a state. */
export type Followup = "none" | "open" | "reconnect";

/** Where a wake came from, in words; no device or address, which only the user sees. */
function startedFrom(reason: string): string {
  if (reason === "ssh") return "Rex or SSH";
  if (reason === "login") return "the wake password";
  if (reason === "app" || reason.startsWith("page load")) return "the editor";
  return "elsewhere";
}

const CLOCK = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
  timeZoneName: "short",
});

/** Hours and minutes in this device's zone, with the zone: "20:35 EST", as devbox says times. */
function clock(ms: number): string {
  return CLOCK.format(new Date(ms));
}

/** A sleep under way, in words, at `now` (server time, ms). */
function sleepStep(status: GatewayStatus, now: number): string {
  const sleeping = status.sleeping;
  if (!sleeping) return "Saving its memory.";
  const took = seconds(Math.max(0, now - sleeping.stepBegan));
  switch (sleeping.step) {
    case "maintenance":
      return `Its maintenance first (${took}), then its memory is saved.`;
    case "looking":
      return "A last look at what runs, then its memory is saved.";
    case "saving": {
      // A save's spans as every other place says them.
      const saved = spoken(Math.max(0, now - sleeping.stepBegan));
      return sleeping.expectMs !== undefined
        ? `Saving its memory: ${saved} of about ${spoken(sleeping.expectMs)}.`
        : `Saving its memory: ${saved}.`;
    }
  }
}

/**
 * The save, which cannot be stopped: that it sleeps then, with the one estimate of a save every
 * place gives (how long it has left by the last one's length), or, once a wake was asked, at
 * once "waking as soon as the save ends", so that a click during the save shows something.
 */
function savingSays(status: GatewayStatus, now: number, asked = false): string | undefined {
  const sleeping = status.sleeping;
  if (sleeping?.step !== "saving") return undefined;
  const took = Math.max(0, now - sleeping.stepBegan);
  const left = sleeping.expectMs !== undefined ? Math.max(0, sleeping.expectMs - took) : 30000;
  const about = spoken(Math.max(1000, left));
  if (asked || sleeping.wakesAfter) return `Waking as soon as the save ends (about ${about}).`;
  return `Saving its memory, then it sleeps (about ${about}): this can't be stopped. Press Wake it, or any key, to wake it as soon as the save ends.`;
}

/** Who put it to sleep and when: "put to sleep by you at 20:35 EST". */
function sleptWhen(status: GatewayStatus): string {
  const stop = status.lastStop;
  if (!stop) return "";
  const who = stop.by === "you" ? "put to sleep by you" : `asleep since it was ${stop.reason}`;
  return stop.by === "you" ? `${who} at ${clock(stop.at)}` : `${who}, at ${clock(stop.at)}`;
}

/**
 * The footer: the sleep under way, from when it began, while one is; "Went to sleep at …" only
 * once it has slept, or it would name the sleep before while this one saves its memory. Both
 * from the records `--why` reads: the sleep's own, then `lastStop`.
 */
function sleepFooter(status: GatewayStatus | undefined): string {
  const sleeping = status?.sleeping;
  if (sleeping) return `Going to sleep since ${clock(sleeping.began)} (${sleeping.reason})`;
  const stop = status?.lastStop;
  if (
    !stop ||
    status.state === "awake" ||
    status.phase === "stopping" ||
    status.phase === "maintaining"
  )
    return "";
  return `Went to sleep at ${clock(stop.at)} (${stop.reason})`;
}

/**
 * The wake the page shows. A page without the cookie, or one that asks before waking, shows a
 * wake under way, started anywhere, and then the one it followed; a page signed in shows the last.
 */
export function shownWake(
  boot: Boot,
  status: GatewayStatus | undefined,
  followed = false,
): Wake | undefined {
  if (boot.unconfigured || !status) return undefined;
  const wake = status.wake;
  if (!boot.needsAuth && !boot.askWake) return wake;
  if (!wake) return undefined;
  const underWay = status.phase === "waking" && !wake.done && wake.error === undefined;
  return underWay || followed ? wake : undefined;
}

/** The devbox is awake, so that signing in opens the editor and wakes nothing. */
function opens(boot: Boot, status: GatewayStatus | undefined): boolean {
  return status ? status.vm === "running" && status.phase === "idle" : boot.awake === true;
}

function headline(
  boot: Boot,
  status: GatewayStatus | undefined,
  followed: boolean,
  now: number,
): Headline {
  if (boot.unconfigured) {
    return {
      dot: "",
      title: "devbox is not set up yet",
      sub: "Run devbox up on the server to finish setting it up.",
    };
  }
  const live = shownWake(boot, status, followed);
  if (boot.needsAuth && live && !live.done && live.error === undefined) {
    return {
      dot: "live",
      title: `Waking: started from ${startedFrom(live.reason)} at ${clock(live.requestedAt)}`,
      sub: "It asks for your wake password when it is ready.",
    };
  }
  if (boot.askWake && live && !live.done && live.error === undefined) {
    return {
      dot: "live",
      title: `Waking: started from ${startedFrom(live.reason)} at ${clock(live.requestedAt)}`,
      sub: "It opens by itself when it is ready.",
    };
  }
  if (boot.needsAuth && !live && opens(boot, status)) {
    return {
      dot: "",
      title: "Devbox is awake",
      sub: "Enter your wake password to open it. This device will be remembered.",
    };
  }
  if (boot.needsAuth && !live) {
    return {
      dot: "",
      title: "Devbox is asleep",
      sub: "Enter your wake password to start it. This device will be remembered.",
    };
  }
  if (boot.askWake && !live) {
    // The headline follows the phase: going to sleep, asleep; a click or a key wakes it.
    if (status && (status.phase === "stopping" || status.phase === "maintaining")) {
      return {
        dot: "live",
        title: "Going to sleep…",
        sub:
          savingSays(status, now) ??
          `${sleepStep(status, now)} Press Wake it, or any key, to keep it awake.`,
      };
    }
    if (status?.state === "awake") {
      return {
        dot: "",
        title: "Devbox is awake",
        sub: "Press Wake it, or any key, to open it.",
      };
    }
    const when = status ? sleptWhen(status) : "";
    return {
      dot: "",
      title: "Devbox is asleep",
      sub: `${when ? `It was ${when}. ` : ""}Press Wake it, or any key, to wake it: opening this page never does.`,
    };
  }
  if (!status) return { dot: "", title: "Connecting…", sub: "" };
  const wake = live;
  if (boot.upstreamDown && (!wake || wake.done)) {
    return {
      dot: "live",
      title: "Reconnecting…",
      sub: "The devbox is up but code-server isn't answering yet.",
    };
  }
  if (status.phase === "stopping") {
    return {
      dot: "live",
      title: "Going to sleep…",
      sub:
        savingSays(status, now, true) ??
        `${sleepStep(status, now)} You asked to wake it: it wakes as soon as that is done.`,
    };
  }
  if (status.phase === "maintaining" && !wake) {
    return {
      dot: "live",
      title: "Finishing maintenance…",
      sub: "Updates run while nobody uses the devbox; it wakes right after.",
    };
  }
  if (!wake) {
    return {
      dot: "",
      title: status.vm === "running" ? "Almost there…" : "Waking your devbox",
      sub: "",
    };
  }
  if (wake.error !== undefined) {
    return { dot: "bad", title: "Couldn't wake the devbox", sub: wake.error };
  }
  if (wake.done) {
    return {
      dot: "ok",
      title: "Ready",
      sub: boot.needsAuth ? "It asks for your wake password next." : "Opening VS Code…",
    };
  }
  const titles = {
    restore: "Waking your devbox",
    cold: "Booting your devbox",
    attach: "Getting things ready",
  };
  const samples = wake.kind === "attach" ? 0 : status.typical[wake.kind].samples;
  const total = phasesOf(wake).reduce((sum, { id }) => sum + estimateOf(wake, id), 0);
  return {
    dot: "live",
    title: titles[wake.kind],
    sub:
      samples > 0
        ? `Usually takes about ${seconds(total)} (median of last ${String(samples)})`
        : "First wake — learning how long this takes",
  };
}

/** What the page does next in the state it shows: reload into the app, retry, or wait. */
export function followup(
  boot: Boot,
  status: GatewayStatus | undefined,
  followed = false,
): Followup {
  if (boot.unconfigured || !status) return "none";
  const wake = shownWake(boot, status, followed);
  if (boot.needsAuth || boot.askWake) {
    return wake?.done && status.phase !== "stopping" && status.vm === "running" ? "open" : "none";
  }
  if (boot.upstreamDown && (!wake || wake.done)) return "reconnect";
  if (status.phase !== "stopping" && wake?.done) return "open";
  return "none";
}

function Check() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
      <path
        d="M3 8.5l3.2 3L13 4.5"
        fill="none"
        stroke="var(--ok)"
        stroke-width="2.2"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  );
}

function syncLine(sync: SyncState | undefined): string {
  if (!sync || sync.total === 0) return "";
  const current = sync.current === undefined ? "" : ` · ${shownName(sync.current)}`;
  return `${String(sync.done)} of ${String(sync.total)} repositories${current}`;
}

function Phases({ wake, now }: { wake: Wake; now: number }) {
  // The time before the first step began is shown too, so that the steps add up to the clock
  // above them, which runs from the request.
  const waited = waitedMs(wake);
  return (
    <ol>
      {waited >= 1000 && (
        <li key="waiting" class="done">
          <span class="ic">
            <Check />
          </span>
          <span class="lbl">
            Waiting to start
            <small>Its last sleep was still being saved</small>
          </span>
          <span class="t">{seconds(waited)}</span>
        </li>
      )}
      {rowsOf(wake, now).map(({ id, label, folded }) => {
        const timing = wake.phases[id];
        const eta = estimateOf(wake, id);
        let state = "pending";
        let icon = <span class="ring" />;
        let time = eta > 0 ? `~${seconds(eta)}` : "";
        let more = "";
        if (timing?.skipped) {
          state = "skipped";
          icon = <span class="dash">–</span>;
          time = "skipped";
        } else if (timing?.end !== undefined) {
          state = "done";
          icon = <Check />;
          // With the steps after it that took no time to speak of.
          time = seconds(timing.end - timing.start + folded);
        } else if (timing && wake.current === id) {
          state = "active";
          icon = <span class="spin" />;
          // Past its estimate a step never counts below zero: it says so.
          const running = now - timing.start;
          time = seconds(running);
          if (eta > 0 && running > eta) more = "a few more seconds";
          else if (eta > 0) time += ` / ~${seconds(eta)}`;
        }
        let detail = "";
        if (id === "start" && wake.kind === "restore") {
          detail = "Restoring saved memory — your sessions pick up where they left off";
        } else if (id === "start" && wake.kind === "cold") {
          detail = "Fresh boot";
        } else if (id === "rex") {
          detail = "Your terminals and agents in the Rex app";
        } else if (id === "maintenance") {
          detail = "Updates run while nobody uses the devbox; never stopped half-way";
        } else if (id === "sync") {
          detail = syncLine(wake.sync);
        }
        return (
          <li key={id} class={state}>
            <span class="ic">{icon}</span>
            <span class="lbl">
              {label}
              {detail && <small>{detail}</small>}
            </span>
            <span class="t">
              {time}
              {more && <span class="more">{more}</span>}
            </span>
          </li>
        );
      })}
    </ol>
  );
}

/** `~/dotfiles` as a sync names it: the copy shells and agents read, not the repository. */
const MIRROR = "~/dotfiles";

/** A repository's name as the page shows it: the live copy of the dotfiles says what it is. */
function shownName(name: string): string {
  return name === MIRROR ? "dotfiles (live copy)" : name;
}

const MARKS: Partial<Record<string, string>> = { updated: " ↓", conflict: " ⚠", error: " ✕" };

/** What each chip's state is, said on hover: no chip is a colour alone. */
const STATES: Record<string, string> = {
  current: "up to date, nothing to do",
  updated: "updated from GitHub",
  cloned: "cloned",
  conflict: "left as it was",
  skipped: "skipped",
  error: "failed",
};

function Repos({ sync }: { sync: SyncState | undefined }) {
  // The one being synced is drawn until its result is there, never beside it.
  const running =
    sync?.current !== undefined && !sync.results.some((repo) => repo.name === sync.current)
      ? sync.current
      : undefined;
  return (
    <div class="repos">
      {sync?.results.map((repo) => {
        const state = STATES[repo.status] ?? repo.status;
        const said = repo.detail ? `${state}: ${repo.detail}` : state;
        const what =
          repo.name === MIRROR
            ? `${MIRROR}, the copy of your dotfiles that shells and agents read: `
            : "";
        return (
          <span key={repo.name} class={`chip ${repo.status}`} title={what + said}>
            {shownName(repo.name)}
            {MARKS[repo.status] ?? ""}
          </span>
        );
      })}
      {running !== undefined && (
        <span class="chip syncing" title="being synced now">
          {shownName(running)}…
        </span>
      )}
    </div>
  );
}

function WakeProgress({ wake, now, onSkip, onRetry, boot }: { wake: Wake } & AppProps) {
  const { percent, elapsedMs, remainingMs, overrun } = progress(wake, now);
  let left = "";
  if (wake.done) left = readyHow(wake) ? `done: ${readyHow(wake)}` : "done";
  else if (wake.error === undefined && remainingMs > 500)
    left = `about ${seconds(remainingMs)} left`;
  else if (overrun) left = "a few more seconds";
  return (
    <section>
      <div
        class="bar"
        role="progressbar"
        aria-label="Wake progress"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(percent)}
      >
        <i style={{ width: `${String(percent)}%` }} />
      </div>
      <div class="meta">
        <span>{seconds(elapsedMs)}</span>
        <span>{left}</span>
      </div>
      <Phases wake={wake} now={now} />
      {/* The buttons stand above the repositories, which grow below them and move nothing. */}
      <div class="row">
        {wake.current === "sync" && !wake.done && !boot.needsAuth && (
          <button type="button" class="ghost" onClick={onSkip}>
            Open now
          </button>
        )}
        {/* Ready keeps the button's place for the moment before the editor opens. */}
        {wake.done && !boot.needsAuth && <span class="kept" aria-hidden="true" />}
        {wake.error !== undefined && (
          <button type="button" onClick={onRetry}>
            Try again
          </button>
        )}
      </div>
      <Repos sync={wake.sync} />
      <details>
        <summary>Details</summary>
        <pre>{wake.log.join("\n")}</pre>
      </details>
    </section>
  );
}

/** The boot screen: one page for every state between "asleep" and "ready". */
export function App(props: AppProps) {
  const { boot, status, next } = props;
  const followed = props.followed ?? false;
  const { dot, title, sub } = headline(boot, status, followed, props.now);
  const wake = shownWake(boot, status, followed);
  return (
    <>
      <div class="brand">
        <span class={`dot ${dot}`} />
        <span>{boot.host || "devbox"}</span>
      </div>
      <div aria-live="polite">
        <h1>{title}</h1>
        <p class="sub">{sub}</p>
      </div>
      {boot.askWake && !boot.unconfigured && !wake && (
        <section>
          <div class="row">
            <button type="button" onClick={props.onWake}>
              Wake it
            </button>
          </div>
        </section>
      )}
      {boot.needsAuth && !boot.unconfigured && !wake && (
        <section>
          <form class="auth" method="post" action="/__devbox/login">
            <input
              type="password"
              name="password"
              placeholder="Wake password"
              aria-label="Wake password"
              autocomplete="current-password"
              autofocus
              required
            />
            <input type="hidden" name="next" value={next} />
            <button type="submit">{opens(boot, status) ? "Open" : "Wake"}</button>
          </form>
          {boot.error && (
            <p class="err" role="alert">
              {boot.error}
            </p>
          )}
        </section>
      )}
      {wake && <WakeProgress {...props} wake={wake} />}
      <footer>{boot.needsAuth ? "" : sleepFooter(status)}</footer>
    </>
  );
}
