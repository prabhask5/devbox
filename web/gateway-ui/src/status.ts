// What the gateway serves on /__devbox/status and its event stream, written by hand to match
// internal/gateway. A change here is a change to the gateway's interface: change both sides.

/** State of the VM as the gateway sees it. */
type VmState = "unknown" | "stopped" | "running" | "error";

/** What the gateway is doing with the VM. */
type GatewayPhase = "idle" | "waking" | "maintaining" | "stopping";

/** How the VM comes up: from saved memory, from a cold boot, or it was already running. */
type WakeKind = "restore" | "cold" | "attach";

/** A phase of a wake. `maintenance` is one only of a wake that came while the VM's maintenance ran. */
export type WakePhaseId = "maintenance" | "start" | "rex" | "code" | "sync";

/** The phases of a wake that are estimated. */
type TimedPhaseId = Exclude<WakePhaseId, "maintenance">;

/** Outcome of syncing one repository. */
type SyncStatus = "current" | "updated" | "cloned" | "conflict" | "skipped" | "error";

/** How long the devbox has been idle. */
interface GatewayIdle {
  /** Idle time the sleep decision uses, in ms. */
  idleMs: number;
  /** Time since the last activity through the gateway, in ms. */
  gatewayIdleMs: number;
  /** Idle time after which the VM sleeps, in ms. */
  limitMs: number;
  /** Time since `devbox busy` last saw the VM busy, in ms; absent when the VM did not answer. */
  vmIdleMs?: number;
  /** What keeps the VM awake, e.g. `claude on pts/3`. */
  vmBusy?: string[];
}

export interface GatewayStatus {
  /** Version of this message. */
  v: number;
  /** Commit the gateway was built from. */
  version: string;
  /** The gateway's clock, so pages can compute elapsed times (Unix time, ms). */
  serverNow: number;
  /** False until `devbox up` has written the host config. */
  configured: boolean;
  /** Whether this request carries a valid wake cookie. Only on /__devbox/status. */
  authed?: boolean;
  vm: VmState;
  /** The VM's state in the word every place uses; absent from a gateway before it. */
  state?: "asleep" | "stopped" | "waking" | "awake";
  phase: GatewayPhase;
  idle?: GatewayIdle;
  lastStop?: LastStop;
  /** The sleep under way, while one is. */
  sleeping?: SleepProgress;
  /** The state of the sleep's lifecycle: awake, counting down, warning, maintenance, last look, saving, asleep or waking. */
  lifecycle?: string;
  /** An idle sleep's warning, while it is said. */
  warning?: { began: number; sleepsAt: number; reason: string; text: string };
  /** The last warning, or sleep before its save, that activity ended. */
  keptAwake?: { at: number; why?: string; text: string };
  wake?: Wake;
  /** Typical phase durations, from past wakes. */
  typical: { restore: WakeEstimate; cold: WakeEstimate };
}

/** A sleep under way: what it does now. */
interface SleepProgress {
  /** When it began (Unix time, ms). */
  began: number;
  /** `you` when the user requested it. */
  by?: string;
  reason: string;
  /** maintenance, looking (the last look at what runs) or saving (its memory). */
  step: "maintenance" | "looking" | "saving";
  stepBegan: number;
  /** How long saving its memory took the last time, in ms. */
  expectMs?: number;
  /** The user's activity since it began: the VM wakes again once its memory is saved. */
  wakesAfter?: string;
}

/** One sleep of the VM. */
interface LastStop {
  /** `you` when the user requested it. */
  by?: string;
  /** When the VM stopped (Unix time, ms). */
  at: number;
  /** Why, e.g. `idle 15m`. */
  reason: string;
  /** What a save took in the storage pool, in bytes, once one was measured. */
  wrote?: number;
  /** How: `stateful`, `shutdown`, `shutdown (stateful failed)`, or `shutdown (new size)`. */
  mode: string;
  /** How long stopping took, in ms. */
  ms: number;
}

/** One wake of the VM. */
export interface Wake {
  /** Identifies this wake, e.g. for the skip cookie. */
  id: string;
  kind: WakeKind;
  /** What asked for the wake: `ssh`, `login`, `app`, `page load <host>`. */
  reason: string;
  /** Who or what began it, like `Rex (iPhone) reconnected`; only for the user. */
  cause?: string;
  /** When the wake was requested (Unix time, ms). */
  requestedAt: number;
  current?: WakePhaseId;
  /** Timing of each phase started so far. */
  phases: Partial<Record<WakePhaseId, PhaseTiming>>;
  /** The wake finished successfully. */
  done: boolean;
  /** Why the wake failed. */
  error?: string;
  eta: WakeEstimate;
  /** The last lines of the wake log. */
  log: string[];
  sync?: SyncState;
}

/** When one wake phase ran. */
export interface PhaseTiming {
  /** When the phase began (Unix time, ms). */
  start: number;
  /** When it finished; absent while running (Unix time, ms). */
  end?: number;
  /** The phase timed out and the wake went on without it. */
  skipped?: boolean;
}

/** Expected phase durations for one kind of wake. */
interface WakeEstimate {
  phases: PhaseDurations;
  /** How many recorded wakes the medians come from. */
  samples: number;
}

/** Milliseconds per wake phase. */
type PhaseDurations = Record<TimedPhaseId, number>;

/** Progress of a repo sync run. */
export interface SyncState {
  /** Identifies the run; absent before the first run. */
  runId?: string;
  /** Whether a run is in progress. */
  state: "idle" | "running" | "done";
  /** When the run started (Unix time, ms). */
  startedAt?: number;
  /** When the run finished (Unix time, ms). */
  finishedAt?: number;
  /** Repositories in this run. */
  total: number;
  /** Repositories finished so far. */
  done: number;
  /** Repository being synced now. */
  current?: string;
  /** Outcome per finished repository. */
  results: SyncResult[];
  /** What started the run, e.g. `wake (restore)`. */
  reason?: string;
}

/** Outcome of syncing one repository. */
interface SyncResult {
  /** Repository directory name. */
  name: string;
  status: SyncStatus;
  /** One line for the user, e.g. `pulled 3`. */
  detail: string;
}
