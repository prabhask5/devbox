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
	// StepMemory is the part of StepStart after Incus took the start on: the VM's memory is read
	// back, or it boots. DevRex shows it as a phase of its own.
	StepMemory WakePhaseID = "memory"
	// StepDevrexd is devrexd answering, DevRex's own service in the VM.
	StepDevrexd WakePhaseID = "devrexd"
	StepSync    WakePhaseID = "sync"
	// StepSSH is no step of the wake: how long the VM's SSH server took to answer once it
	// started, as an SSH login saw it. Recorded so that the SSH screen's estimate is measured
	// too: the SSH server of a restored VM can take far longer to answer than a fixed second.
	StepSSH WakePhaseID = "ssh"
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
	SSH   int `json:"ssh,omitempty"`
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
	Commits int        `json:"-"` // how many it got, for DevRex
	Detail  string     `json:"detail"`
	Name    string     `json:"name"`
	Status  SyncStatus `json:"status"` // cloned, updated, current, skipped, conflict or error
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
	Cause       string       `json:"cause,omitempty"` // what began it, for people: "Rex (iPhone) reconnected", "the editor (code.example.com)"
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

// Idle is the idle accounting while the VM runs, in ms, as of when it is asked.
type Idle struct {
	Agents        []AgentNow     `json:"agents,omitempty"`        // each agent in the VM, at work or waiting, as `devbox busy` last said
	CheckFailedMs int            `json:"checkFailedMs,omitempty"` // how long `devbox busy` has not answered; the VM stays awake meanwhile
	GatewayIdleMs int            `json:"gatewayIdleMs"`
	IdleMs        int            `json:"idleMs"`
	LastActivity  *ActivityCause `json:"lastActivity,omitempty"` // what last restarted the countdown
	Leftovers     []Leftover     `json:"leftovers,omitempty"`    // a closed terminal's programs that stop at a time
	LimitMs       int            `json:"limitMs"`
	SleepsAt      *int           `json:"sleepsAt,omitempty"`    // when it sleeps if nothing changes, Unix ms; absent when it does not
	AfterWakeMs   *int           `json:"afterWakeMs,omitempty"` // sleep.min_up, when that floor after a wake, not the idle limit, is what sleepsAt waits for
	VMBusy        []string       `json:"vmBusy,omitempty"`      // what `devbox busy` last said keeps the VM awake
	VMIdleMs      *int           `json:"vmIdleMs,omitempty"`    // how long every `devbox busy` has found nothing running; absent when the VM did not answer
}

// AgentNow is one agent in the VM, as `devbox busy` last said.
type AgentNow struct {
	Doing        string `json:"doing,omitempty"` // what it runs, when at work: "cargo test"
	KeepsAwake   bool   `json:"keepsAwake"`
	Name         string `json:"name"`
	State        string `json:"state"`                  // "working" or "waiting"
	Terminal     string `json:"terminal"`               // "pts/2"
	WaitingSince *int   `json:"waitingSince,omitempty"` // Unix ms, by the gateway's clock, when waiting
	Why          string `json:"why,omitempty"`          // the evidence: "its terminal printed 3.1 KB in the last 2m"
}

// LastStop is the last time the VM was put to sleep.
type LastStop struct {
	At     int    `json:"at"`           // Unix ms
	By     string `json:"by,omitempty"` // "you" when `devbox sleep` asked for it
	Mode   string `json:"mode"`         // stateful, shutdown, shutdown (stateful failed), or shutdown (new size)
	Ms     int    `json:"ms"`
	Reason string `json:"reason"`
	// Wrote is what the save took in the storage pool, in bytes, once a save was measured there:
	// this one's, or until then the one's before it.
	Wrote uint64 `json:"wrote,omitempty"`
}

// SleepProgress is a sleep under way, in /__devbox/status as "sleeping": what it does now, so
// that `status`, the editor's page and `devbox sleep` (on the host and in the VM) say "going to
// sleep now: saving its memory (about 2m)", never an idle countdown that has ended.
type SleepProgress struct {
	Began     int64  `json:"began"`        // Unix ms
	By        string `json:"by,omitempty"` // "you" when `devbox sleep` asked for it
	Reason    string `json:"reason"`
	Step      string `json:"step"`               // maintenance, looking (the last look before the save) or saving
	StepBegan int64  `json:"stepBegan"`          // Unix ms
	ExpectMs  int    `json:"expectMs,omitempty"` // how long saving its memory took the last time
	// The user's activity since the sleep began, when there was some: the VM wakes again as
	// soon as its memory is saved.
	WakesAfter string `json:"wakesAfter,omitempty"`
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
	Writes     *SleepWrites    `json:"sleepWrites,omitempty"` // what the sleeps since midnight wrote to the server's disk
	SleepAsked *SleepAnswer    `json:"sleepAsked,omitempty"`  // what became of the last sleep `devbox sleep` asked for
	Sleeping   *SleepProgress  `json:"sleeping,omitempty"`    // the sleep under way, while one is
	Lifecycle  string          `json:"lifecycle,omitempty"`   // the state of ARCHITECTURE.md § Sleep and wake's table: awake, counting down, warning, …
	Warning    *Warning        `json:"warning,omitempty"`     // the idle sleep's warning, while it is said
	KeptAwake  *KeptAwake      `json:"keptAwake,omitempty"`   // the last warning or sleep before its save that activity ended
	SSH        *SSHStats       `json:"ssh,omitempty"`
	State      string          `json:"state,omitempty"`     // asleep, stopped, waking or awake: the same word everywhere
	HostShell  *HostShellStats `json:"hostShell,omitempty"` // only while the host shell is on
	Typical    Typical         `json:"typical"`
	V          int             `json:"v"`
	Version    string          `json:"version"`
	VM         VMState         `json:"vm"`
	// The VM's own disk as it last said, kept while it sleeps; absent before it first did.
	VMDisk *VMDiskSeen `json:"vmDisk,omitempty"`
	Wake   *Wake       `json:"wake,omitempty"`
}

// VMDiskSeen is the VM's own disk, and when the VM said it (Unix ms).
type VMDiskSeen struct {
	VMDisk
	At int64 `json:"at"`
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
	// YoursBans: of Bans, those of addresses that could be the user's; the rest are strangers'.
	YoursBans int `json:"yoursBans"`
	Failures  int `json:"failures"`
	// When a connection last came from the internet, Unix ms; absent when none has since the
	// gateway started. The proof that the router's forwarding works.
	ReachedFromOutside int64 `json:"reachedFromOutside,omitempty"`
	// Unsigned: each key a device offered and never signed with, the last time, newest first;
	// absent when none has since the gateway started.
	Unsigned []Unsigned `json:"unsigned,omitempty"`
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
	State     string   `json:"state"` // asleep, stopped, waking or awake, as /__devbox/status says
	Status    string   `json:"status"`
	V         int      `json:"v"`
	VM        VMState  `json:"vm"`
}

// The words of Status.State and Health.State.
const (
	StateAsleep  = "asleep"  // stopped with its memory saved
	StateStopped = "stopped" // stopped: it boots fresh
	StateWaking  = "waking"
	StateAwake   = "awake"
)

// The values of Health.Status.
const (
	HealthOK      = "ok"
	HealthProblem = "problem"
)
