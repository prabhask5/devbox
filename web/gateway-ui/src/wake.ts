import type { PhaseTiming, Wake, WakePhaseId } from "./status.ts";

/** The phases of a wake, in order, with what the boot screen calls them. */
const ALL_PHASES: readonly { id: WakePhaseId; label: string }[] = [
  { id: "maintenance", label: "Finishing the devbox's maintenance" },
  { id: "start", label: "Starting the devbox" },
  { id: "rex", label: "Starting Rex" },
  { id: "code", label: "Waiting for code-server" },
  { id: "sync", label: "Syncing repositories from GitHub" },
];

/** The phases this wake has: maintenance only when it had to wait for it. */
export function phasesOf(wake: Wake): readonly { id: WakePhaseId; label: string }[] {
  return ALL_PHASES.filter(
    ({ id }) => id !== "maintenance" || wake.phases.maintenance !== undefined,
  );
}

/** The least a step takes to have a row of its own, here and on a terminal. */
const FOLD_UNDER_MS = 500;

/** The steps that always have a row: the others are part of the VM's start when they are quick. */
const OWN_ROW: readonly WakePhaseId[] = ["maintenance", "start", "sync"];

/**
 * The rows a wake is drawn as at `now`. A step that takes under half a second (as expected
 * before it ran, or as it took) has no row of its own: once done, its time is in the row before
 * it (`folded`), so that the rows still add up to the clock above them.
 */
export function rowsOf(
  wake: Wake,
  now: number,
): readonly { id: WakePhaseId; label: string; folded: number }[] {
  const rows: { id: WakePhaseId; label: string; folded: number }[] = [];
  for (const { id, label } of phasesOf(wake)) {
    const timing = wake.phases[id];
    const took =
      timing === undefined || timing.skipped === true
        ? estimateOf(wake, id)
        : (timing.end ?? Math.max(now, timing.start + estimateOf(wake, id))) - timing.start;
    const last = rows.at(-1);
    if (OWN_ROW.includes(id) || timing?.skipped === true || took >= FOLD_UNDER_MS || !last) {
      rows.push({ id, label, folded: 0 });
    } else if (timing?.end !== undefined) {
      last.folded += timing.end - timing.start;
    }
  }
  return rows;
}

/** The expected duration of a phase; maintenance has no estimate. */
export function estimateOf(wake: Wake, id: WakePhaseId): number {
  return id === "maintenance" ? 0 : wake.eta.phases[id];
}

interface Progress {
  /** Width of the progress bar, 0 to 100. */
  percent: number;
  /** Time since the wake was requested; frozen once it is done or failed. */
  elapsedMs: number;
  /** Expected time left: the estimates of the phases not started, plus what is left of the current one. */
  remainingMs: number;
  /** The current phase has run longer than its estimate. */
  overrun: boolean;
}

function finished(timing: PhaseTiming | undefined): boolean {
  return timing !== undefined && (timing.end !== undefined || timing.skipped === true);
}

/** Where a wake stands at `now` (server time, ms). */
export function progress(wake: Wake, now: number): Progress {
  let remainingMs = 0;
  let overrun = false;
  let lastEnd = wake.requestedAt;
  for (const { id } of phasesOf(wake)) {
    const timing = wake.phases[id];
    const eta = estimateOf(wake, id);
    if (timing?.end !== undefined) lastEnd = Math.max(lastEnd, timing.end);
    if (finished(timing)) continue;
    if (timing !== undefined && wake.current === id) {
      const running = now - timing.start;
      remainingMs += Math.max(0, eta - running);
      overrun = eta > 0 && running > eta;
    } else {
      remainingMs += eta;
    }
  }
  const ended = wake.done || wake.error !== undefined;
  const elapsedMs = Math.max(0, (ended ? lastEnd : now) - wake.requestedAt);
  const percent = wake.done
    ? 100
    : Math.min(97, (100 * elapsedMs) / Math.max(1, elapsedMs + remainingMs));
  return { percent, elapsedMs, remainingMs: ended ? 0 : remainingMs, overrun: !ended && overrun };
}

/**
 * The time from the request to the first step's start: a sleep still being saved, or
 * maintenance; 0 before it is known.
 */
export function waitedMs(wake: Wake): number {
  const first = phasesOf(wake)
    .map(({ id }) => wake.phases[id])
    .find((timing) => timing !== undefined && timing.skipped !== true);
  return first ? Math.max(0, first.start - wake.requestedAt) : 0;
}

/**
 * Where a finished wake's time went, on one clock from the request, so that its parts add up to
 * the whole: "waiting to start 6s, memory restored 34s".
 */
export function readyHow(wake: Wake): string {
  const parts: string[] = [];
  const waited = waitedMs(wake);
  if (waited >= 1000) parts.push(`waiting to start ${seconds(waited)}`);
  const start = wake.phases.start;
  if (start?.end !== undefined && start.skipped !== true) {
    const took = seconds(start.end - start.start);
    parts.push(wake.kind === "cold" ? `booted ${took}` : `memory restored ${took}`);
  }
  return parts.join(", ");
}

/** A span as devbox says it everywhere: 40s, 1m 19s, 2h 03m. */
export function spoken(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000));
  if (secs < 60) return `${String(secs)}s`;
  const two = (n: number): string => String(n).padStart(2, "0");
  if (secs < 3600) return `${String(Math.floor(secs / 60))}m ${two(secs % 60)}s`;
  return `${String(Math.floor(secs / 3600))}h ${two(Math.floor(secs / 60) % 60)}m`;
}

/** A duration for display: one decimal below ten seconds, whole seconds from there. */
export function seconds(ms: number): string {
  return ms < 10000 ? `${(ms / 1000).toFixed(1)}s` : `${String(Math.round(ms / 1000))}s`;
}
