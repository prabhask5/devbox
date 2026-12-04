import type { PhaseTiming, Wake, WakePhaseId } from "./status.ts";

/** The phases of a wake, in order, with what the boot screen calls them. */
const ALL_PHASES: readonly { id: WakePhaseId; label: string }[] = [
  { id: "maintenance", label: "Finishing the VM's maintenance" },
  { id: "start", label: "Starting the VM" },
  { id: "rex", label: "Starting Rex" },
  { id: "code", label: "Waiting for code-server" },
  { id: "sync", label: "Syncing repos from GitHub" },
];

/** The phases this wake has: maintenance only when it had to wait for it. */
export function phasesOf(wake: Wake): readonly { id: WakePhaseId; label: string }[] {
  return ALL_PHASES.filter(
    ({ id }) => id !== "maintenance" || wake.phases.maintenance !== undefined,
  );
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

/** A duration for display: one decimal below ten seconds, whole seconds from there. */
export function seconds(ms: number): string {
  return ms < 10000 ? `${(ms / 1000).toFixed(1)}s` : `${String(Math.round(ms / 1000))}s`;
}
