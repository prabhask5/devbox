package gateway

import "slices"

// The JSON the gateway serves (fields in the order of their JSON names, which is the order
// they are written in, as v1 wrote them): /__devbox/status (and its event stream) for the boot screen,
// and /__devbox/health for monitors. The boot screen's types (web/gateway-ui/src/status.ts)
// are written to match; the boot fixtures in tests/fixtures/boot hold both to the same shape.

// Versions of what the gateway serves.
const (
	StatusVersion = 1
	HealthVersion = 1
)

// VMState is what the gateway knows of the VM.
type VMState string

// The VM states.
const (
	VMUnknown VMState = "unknown"
	VMRunning VMState = "running"
	VMStopped VMState = "stopped"
	VMError   VMState = "error"
)

// Phase is what the gateway is doing to the VM.
type Phase string

// The gateway's phases.
const (
	PhaseIdle        Phase = "idle"
	PhaseWaking      Phase = "waking"
	PhaseMaintaining Phase = "maintaining" // `devbox maintain` before an idle sleep
	PhaseStopping    Phase = "stopping"
)

// WakeKind is how the VM comes up.
type WakeKind string

// The kinds of wake: from saved memory, a fresh boot, or a VM that was already running.
const (
	WakeRestore WakeKind = "restore"
	WakeCold    WakeKind = "cold"
	WakeAttach  WakeKind = "attach"
)

// WakePhaseID names a step of a wake.
type WakePhaseID string

// The steps of a wake, in order. Maintenance is a step only of a wake that came while the
// VM's maintenance ran, which it waits for.
const (
	StepMaintenance WakePhaseID = "maintenance"
	StepStart       WakePhaseID = "start"
	StepRex         WakePhaseID = "rex"
	StepCode        WakePhaseID = "code"
	StepSync        WakePhaseID = "sync"
)

// PhaseTiming is when one step of a wake ran (Unix ms).
type PhaseTiming struct {
	End     *int  `json:"end,omitempty"`
	Skipped *bool `json:"skipped,omitempty"` // the wake went on without it
	Start   int   `json:"start"`
}

// PhaseDurations holds a duration in ms per step.
type PhaseDurations struct {
	Code  int `json:"code"`
	Rex   int `json:"rex"`
	Start int `json:"start"`
	Sync  int `json:"sync"`
}

// WakeEstimate is the expected duration of each step, and how many past wakes it comes from.
type WakeEstimate struct {
	Phases  PhaseDurations `json:"phases"`
	Samples int            `json:"samples"`
}

// WakePhases holds the timing of each step started so far.
type WakePhases struct {
	Code        *PhaseTiming `json:"code,omitempty"`
	Maintenance *PhaseTiming `json:"maintenance,omitempty"`
	Rex         *PhaseTiming `json:"rex,omitempty"`
	Start       *PhaseTiming `json:"start,omitempty"`
	Sync        *PhaseTiming `json:"sync,omitempty"`
}

// SyncStatus is the outcome for one repository.
type SyncStatus string

// SyncResult is one repository's outcome in a sync run.
type SyncResult struct {
	Detail string     `json:"detail"`
	Name   string     `json:"name"`
	Status SyncStatus `json:"status"` // cloned, updated, current, skipped, conflict or error
}

// SyncState is the progress of a repo sync during a wake.
type SyncState struct {
	Current    *string      `json:"current,omitempty"`
	Done       int          `json:"done"`
	FinishedAt *int         `json:"finishedAt,omitempty"`
	Reason     *string      `json:"reason,omitempty"`
	Results    []SyncResult `json:"results"`
	RunID      *string      `json:"runId,omitempty"`
	StartedAt  *int         `json:"startedAt,omitempty"`
	State      string       `json:"state"` // idle, running or done
	Total      int          `json:"total"`
}

// snapshot is a copy that later changes do not reach: the sync of a wake goes on changing
// while a copy of the status is written out. Its pointers are only ever replaced, never
// written through, so they are shared.
func (s *SyncState) snapshot() *SyncState {
	if s == nil {
		return nil
	}
	copied := *s
	copied.Results = slices.Clone(s.Results)
	return &copied
}

// Wake is one wake, in progress or finished.
type Wake struct {
	Current     *WakePhaseID `json:"current,omitempty"`
	Done        bool         `json:"done"`
	Error       *string      `json:"error,omitempty"`
	ETA         WakeEstimate `json:"eta"`
	ID          string       `json:"id"`
	Kind        WakeKind     `json:"kind"`
	Log         []string     `json:"log"`
	Phases      WakePhases   `json:"phases"`
	Reason      string       `json:"reason"`
	RequestedAt int          `json:"requestedAt"`
	Sync        *SyncState   `json:"sync,omitempty"`
}

// Idle is the idle accounting of the last poll while the VM runs, in ms.
type Idle struct {
	CheckFailedMs int      `json:"checkFailedMs,omitempty"` // how long `devbox busy` has not answered; the VM stays awake meanwhile
	GatewayIdleMs int      `json:"gatewayIdleMs"`
	IdleMs        int      `json:"idleMs"`
	LimitMs       int      `json:"limitMs"`
	VMBusy        []string `json:"vmBusy,omitempty"`   // what `devbox busy` last said keeps the VM awake
	VMIdleMs      *int     `json:"vmIdleMs,omitempty"` // how long every `devbox busy` has found nothing running; absent when the VM did not answer
}

// LastStop is the last time the VM was put to sleep.
type LastStop struct {
	At     int    `json:"at"`   // Unix ms
	Mode   string `json:"mode"` // stateful, shutdown, or shutdown (stateful failed)
	Ms     int    `json:"ms"`
	Reason string `json:"reason"`
}

// Typical holds the expected wake times, from past wakes.
type Typical struct {
	Cold    WakeEstimate `json:"cold"`
	Restore WakeEstimate `json:"restore"`
}

// Status is /__devbox/status.
type Status struct {
	Authed     *bool           `json:"authed,omitempty"` // only on /__devbox/status
	Configured bool            `json:"configured"`
	Idle       *Idle           `json:"idle,omitempty"`
	LastStop   *LastStop       `json:"lastStop,omitempty"`
	Phase      Phase           `json:"phase"`
	Pool       *Pool           `json:"pool,omitempty"` // the storage pool under the VM, once Incus has been asked
	ServerNow  int             `json:"serverNow"`
	SSH        *SSHStats       `json:"ssh,omitempty"`
	HostShell  *HostShellStats `json:"hostShell,omitempty"` // only while the host shell is on
	Typical    Typical         `json:"typical"`
	V          int             `json:"v"`
	Version    string          `json:"version"`
	VM         VMState         `json:"vm"`
	Wake       *Wake           `json:"wake,omitempty"`
}

// Pool is how full the storage pool under the VM is, in bytes, as Incus and the file system
// say. Known is "yes", "at-most" (no more than FreeBytes can be written, maybe less: btrfs
// whose own count cannot be read) or "no" (nothing is known, and the sizes are 0).
type Pool struct {
	Cap        string `json:"cap,omitempty"` // what holds FreeBytes below the pool's own count: "metadata" (btrfs has no room for it) or "file" (the disk under the pool's file)
	CheckedAt  int    `json:"checkedAt"`
	Driver     string `json:"driver,omitempty"`
	Error      string `json:"error,omitempty"` // why Incus could not be asked
	FreeBytes  int    `json:"freeBytes"`
	Known      string `json:"known"`
	Low        bool   `json:"low"` // nearly full: the health problem
	Name       string `json:"name"`
	SleepBytes int    `json:"sleepBytes"` // what the next sleep writes: the VM's memory, or 0 when it is saved already or not saved at all
	SleepFits  bool   `json:"sleepFits"`  // false: the VM is not put to sleep
	TotalBytes int    `json:"totalBytes"`
	UsedBytes  int    `json:"usedBytes"`
}

// SSHStats is what the SSH server turned away: connections that did not log in and addresses
// banned for it, in the last 24 hours, and the addresses banned now, each with when its ban ends
// and why it came.
type SSHStats struct {
	Banned          int      `json:"banned"`
	BannedAddresses []SSHBan `json:"bannedAddresses"`
	Bans            int      `json:"bans"`
	Failures        int      `json:"failures"`
}

// HostShellStats is the host's shell, while it is on: how many sessions of it are open.
type HostShellStats struct {
	Open int `json:"open"`
}

// Health is /__devbox/health: "ok", or "problem" with one stable sentence per problem.
type Health struct {
	CheckedAt int      `json:"checkedAt"`
	Phase     Phase    `json:"phase"`
	Problems  []string `json:"problems"`
	Status    string   `json:"status"`
	V         int      `json:"v"`
	VM        VMState  `json:"vm"`
}

// The values of Health.Status.
const (
	HealthOK      = "ok"
	HealthProblem = "problem"
)
