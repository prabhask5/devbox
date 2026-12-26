// Package gateway is the front door of a devbox: it proxies the editor to the VM, wakes the VM when someone arrives, puts it to sleep when idle, proxies SSH, and
// reports health.
package gateway

import (
	"context"
	"errors"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"sync"
	"sync/atomic"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
	"github.com/prabhask5/devbox/internal/incus"
	"github.com/prabhask5/devbox/internal/site"
	"github.com/prabhask5/devbox/internal/sys"
)

// Timings are the intervals and timeouts of the gateway. Tests shorten them.
type Timings struct {
	Poll          time.Duration // between polls of Incus, the VM's services and the idle decision
	ConfigPoll    time.Duration // between checks for changed config files
	Probe         time.Duration // between readiness probes during a wake
	ProbeTimeout  time.Duration // for one probe of code-server or sshd
	CodeTimeout   time.Duration // for code-server to come up during a wake
	StopTimeout   time.Duration // Incus gives the guest this long to stop
	IncusWait     time.Duration // for an Incus start or stop operation
	Shutdown      time.Duration // for in-flight requests when the gateway stops
	Minute        time.Duration // length of one activity bucket
	EventsPing    time.Duration // between keep-alive comments on the event stream
	WakeFailedFor time.Duration // a failed wake is a health problem this long
	StopFailedFor time.Duration // a failed sleep is a health problem this long
	SettleFor     time.Duration // a running VM has this long before unanswered services are a problem
	OverIdleBy    time.Duration // staying awake this long past the idle limit is a problem
	RexTimeout    time.Duration // for the Rex server in the VM to answer during a wake
	BusyPoll      time.Duration // between asking the VM whether it is busy, while it runs
	NudgeWait     time.Duration // the longest `devbox nudge --wait` waits in the VM for a poke
	BusyFailedFor time.Duration // a VM that has not said this long whether it is busy is a problem
	PushTimeout   time.Duration // for one push to ntfy
	PoolPoll      time.Duration // between looks at how full the VM's storage pool is
	SaveWatch     time.Duration // while the VM's memory is saved, between asks whether an agent or program began
	Warn          time.Duration // an idle sleep is said this long before, on every terminal and the page; 0: never
	// the VM up this long has not had its maintenance, which runs only before a sleep
	MaintainMaxWait time.Duration
	SSHPending      int           // SSH connections that may be in the middle of logging in at once
	SSHHandshake    time.Duration // for a new SSH connection to finish its key exchange
	SSHAuthIdle     time.Duration // between its attempts to log in, once that is done
	API             api.Timings   // DevRex's own
}

// DefaultTimings are the production values.
func DefaultTimings() Timings {
	return Timings{
		Poll:            15 * time.Second,
		ConfigPoll:      2 * time.Second,
		Probe:           400 * time.Millisecond,
		ProbeTimeout:    2 * time.Second,
		CodeTimeout:     180 * time.Second,
		StopTimeout:     120 * time.Second,
		IncusWait:       10 * time.Minute,
		Shutdown:        10 * time.Second,
		Minute:          time.Minute,
		EventsPing:      20 * time.Second,
		WakeFailedFor:   30 * time.Minute,
		StopFailedFor:   time.Hour,
		SettleFor:       3 * time.Minute,
		OverIdleBy:      10 * time.Minute,
		RexTimeout:      60 * time.Second,
		BusyPoll:        15 * time.Second,
		NudgeWait:       5 * time.Minute,
		BusyFailedFor:   15 * time.Minute,
		PushTimeout:     15 * time.Second,
		PoolPoll:        5 * time.Minute,
		Warn:            60 * time.Second,
		SaveWatch:       5 * time.Second,
		MaintainMaxWait: 7 * 24 * time.Hour,
		SSHPending:      128,
		SSHHandshake:    10 * time.Second,
		SSHAuthIdle:     20 * time.Second,
		API:             api.DefaultTimings(),
	}
}

// Options configure a [Gateway].
type Options struct {
	ConfigDir   string // holds gateway.toml, secrets.toml and ntfy.toml
	StateDir    string // holds wake history, the last stop and traffic counts
	IncusSocket string // the Incus unix socket
	Version     string // commit the binary was built from

	HTTP net.Listener // serves the proxy and /__devbox/*
	SSH  net.Listener // serves the SSH proxy; nil turns it off

	FS      sys.FS
	Disks   sys.Disks // the host's file systems, for the storage pool; nil is the real host
	Clock   sys.Clock
	Timings Timings
	Log     *slog.Logger
	// Self is the gateway's own program, which is devrexd in the VM.
	Self string
	// Devrexd is where devrexd listens in the VM, for tests that run their own; "" is what the VM
	// says once the gateway put it there.
	Devrexd string
	// Web is how DevRex reaches the internet: push services, the standards dashboard. Nil is directly.
	Web http.RoundTripper
	// Resolve looks a host name up, for the house's own address (sshtrust.go); nil is the
	// system's resolver.
	Resolve func(ctx context.Context, host string) ([]string, error)
}

// Gateway is one running gateway.
type Gateway struct {
	opt   Options
	t     Timings
	clock sys.Clock
	fs    sys.FS
	disks sys.Disks
	log   *slog.Logger
	sshd  atomic.Pointer[sshServer] // set by Run; nil when its keys could not be read or made

	// Read on every request without locking.
	loaded       atomic.Pointer[loaded]
	view         atomic.Pointer[view]
	lastActivity atomic.Int64 // Unix time in ms
	minuteBytes  atomic.Int64 // client bytes in the current activity bucket, from someone logged in
	activity     activityLog  // what last restarted the idle countdown
	// While a sleep is under way: when it began (Unix ms, 0 when none), whether the user
	// requested it, and the first activity of the user since, which wakes the VM again once its
	// memory is saved. Lock-free: markActivity is called with and without mu.
	sleepBegan   atomic.Int64
	sleepByOwner atomic.Bool
	wantedBack   atomic.Pointer[string]
	carriedBytes atomic.Int64 // the minute's traffic from before the sleep began: counted, never as activity
	// The idle sleep's warning while one is said; lock-free for the same reason.
	warning atomic.Pointer[Warning]

	proxy     *http.Server
	transport *http.Transport // the connection pool to the VM
	toCode    http.Handler
	site      *site.Handler            // the DevRex web app
	devHost   atomic.Pointer[[]string] // the hosts it answers at; nil when there is none
	// DevRex's API: set once, by New or by the config loop when dev.json comes, before devHost is.
	api       *api.API
	apiReady  chan struct{} // closed when api is there
	devrexd   devrexdLink   // the way to devrexd in the VM
	brought   brought       // where it listens there
	linkRead  string        // the last passkey.json that was taken
	probes    *http.Client
	editor    editorSession
	pushes    *http.Client // to ntfy
	login     *httpx.LoginLimiter
	pairLimit *httpx.LoginLimiter // guesses at a pairing link
	pollNow   chan struct{}       // asks the poll loop to run without waiting for its tick
	closing   chan struct{}       // closed when the gateway stops, to end event streams

	operations sync.WaitGroup // wakes and stops in progress

	connMu sync.Mutex
	conns  map[*trackedConn]struct{} // hijacked and SSH connections, closed when the VM stops
	// Proxied requests still being answered, ended when the VM stops: a stopped VM says nothing
	// more, and an open event stream would otherwise wait for it in silence.
	flights    map[uint64]context.CancelFunc
	nextFlight uint64

	// Everything below is guarded by mu.
	mu        sync.Mutex
	client    *incus.Client
	clientFor string // the instance client was made for
	vm        VMState
	vmStatus  string // the Incus status behind vm, for the health message
	phase     Phase
	wake      *wakeRun
	wakeDone  chan struct{} // closed when the wake in progress, or waiting for a stop, ends
	stopDone  chan struct{} // closed when the stop in progress ends
	// closed when the maintenance before a sleep ends; set while it runs
	maintainDone chan struct{}
	rexHold      chan struct{}   // closed when the wake running now has Rex up: what held channels wait for
	vmBusy       busyWatch       // what `devbox busy` says
	sleptWith    []string        // what the VM said last of itself that stays true while it sleeps
	maintenance  *maintenanceRun // the last one before a sleep
	pool         poolWatch       // how full the storage pool under the VM is
	upSince      time.Time
	codeOKAt     time.Time
	// Counts wakes and stops as they begin and end, so a poll can tell that the answer it got
	// from Incus is from before one of them.
	transitions uint64
	incusOKAt   time.Time
	incusErr    string
	idle        *Idle
	lastStop    *LastStop
	writes      SleepWrites // what the sleeps of a day wrote to the server's disk
	saved       lastSave    // the save of the sleep the VM is in
	stopErr     string
	stopErrAt   time.Time
	clockErr    string // why the VM's clock was not set after its last wake from saved memory
	clockErrAt  time.Time
	history     []wakeRecord
	traffic     []trafficMinute
	subs        map[chan struct{}]struct{}
	decisions   []Decision     // what was decided about sleep and waking, the last 24 hours
	vmStateful  bool           // Incus says the stopped VM has its memory saved
	wokeBy      string         // what began the wake the VM is up from, or how it came up
	sleptBy     string         // who put it to sleep: "you", or why it slept
	found       string         // what the last idle check found keeps the VM awake, as the history says it
	refused     string         // why a sleep that was due was last not tried
	presenceAt  time.Time      // when somebody was last connected: a session of the VM, an editor
	safetyTold  time.Time      // when the phone was last told the VM stays awake with nobody there
	sleepAsked  *sleepAsk      // a sleep `devbox sleep` asked for, until it is done
	sleeping    *SleepProgress // the sleep under way: what it does now, for status, the page and the VM
	offCalled   bool           // the sleep under way was called off before its save: its goroutine ends at its next step
	keptAwake   *KeptAwake     // the last warning or sleep before its save that activity ended
	// What was said of a closed terminal's leftovers: "warn <id>" and "stopped <id>".
	leftoversTold map[string]bool
	vmDisk        *VMDiskSeen        // the VM's own disk, as it last said
	powerLog      []devapi.PowerNote // every sleep and wake of 30 days, for DevRex
	devrexdOKAt   time.Time
	savedNow      uint64 // while its memory is saved: what is in the pool already
	vmDiskTold    bool   // the phone was told it is nearly full, and it has not been below vmDiskProblem since
}

// view is the part of the state the proxy needs for every request.
type view struct {
	running   bool // the VM is running
	phase     Phase
	saving    bool   // its memory is being saved
	codeReady bool   // during a wake: code-server answered
	wakeID    string // the wake in progress, for the skip cookie
}

// New creates a gateway. It reads the config and state directories but starts nothing until
// [Gateway.Run].
func New(opt Options) *Gateway {
	g := &Gateway{
		opt: opt, t: opt.Timings, clock: opt.Clock, fs: opt.FS, log: opt.Log,
		vm: VMUnknown, phase: PhaseIdle,
		pollNow:   make(chan struct{}, 1),
		closing:   make(chan struct{}),
		conns:     map[*trackedConn]struct{}{},
		flights:   map[uint64]context.CancelFunc{},
		subs:      map[chan struct{}]struct{}{},
		login:     httpx.NewLoginLimiter(),
		pairLimit: httpx.NewLoginLimiter(),
		apiReady:  make(chan struct{}),
	}
	if g.disks = opt.Disks; g.disks == nil {
		g.disks = sys.OSDisks()
	}
	g.probes = &http.Client{
		Timeout: g.t.ProbeTimeout,
		Transport: &http.Transport{
			DialContext:         (&net.Dialer{Timeout: g.t.ProbeTimeout}).DialContext,
			MaxIdleConnsPerHost: 2,
			IdleConnTimeout:     time.Minute,
		},
	}
	g.pushes = &http.Client{Timeout: g.t.PushTimeout}
	g.transport = newTransport()
	g.toCode = g.newForwarder(g.transport, func(s *settings) *url.URL { return s.code })
	g.site = site.New()
	g.proxy = &http.Server{Handler: http.HandlerFunc(g.serveHTTP), ReadHeaderTimeout: 30 * time.Second, ErrorLog: slog.NewLogLogger(slog.DiscardHandler, 0)}
	g.proxy.RegisterOnShutdown(func() { close(g.closing) })
	g.lastActivity.Store(g.clock.Now().UnixMilli())
	g.reload()
	g.loadState()
	g.readDev()
	g.publish()
	return g
}

// Run serves until ctx is cancelled, then shuts down gracefully: in-flight requests get
// Timings.Shutdown to finish, WebSockets are closed with "going away" so clients reconnect, and
// the VM is left exactly as it is (a wake or stop already under way is not interrupted).
func (g *Gateway) Run(ctx context.Context) error {
	var background sync.WaitGroup
	if sshd, err := newSSHServer(g); err != nil {
		g.log.Error("the SSH server is off: its keys cannot be read or made", "error", err)
	} else {
		g.sshd.Store(sshd)
		sshd.refreshTrust(ctx)
	}
	loops := []func(context.Context){g.pollLoop, g.configLoop, g.minuteLoop, g.heedLoop, g.apiLoop}
	if g.opt.SSH != nil {
		loops = append(loops, g.sshLoop)
	}
	loopCtx, stopLoops := context.WithCancel(ctx)
	for _, loop := range loops {
		background.Add(1)
		go func() {
			defer background.Done()
			loop(loopCtx)
		}()
	}

	served := make(chan error, 1)
	go func() { served <- g.proxy.Serve(g.opt.HTTP) }()
	var err error
	select {
	case err = <-served:
	case <-ctx.Done():
	}
	stopLoops()

	grace, cancel := context.WithTimeout(context.Background(), g.t.Shutdown)
	defer cancel()
	g.closeConns(true)
	if shutdownErr := g.proxy.Shutdown(grace); shutdownErr != nil {
		_ = g.proxy.Close()
	}
	g.closeConns(true) // those hijacked while shutting down
	background.Wait()
	// A wake or stop in progress gets the rest of the grace period to record its outcome; Incus
	// finishes the operation either way.
	finished := make(chan struct{})
	go func() {
		g.operations.Wait()
		close(finished)
	}()
	select {
	case <-finished:
	case <-grace.Done():
	}
	g.mu.Lock()
	if g.client != nil {
		g.client.Close()
	}
	g.mu.Unlock()
	if errors.Is(err, http.ErrServerClosed) {
		return nil
	}
	return err
}

// settings returns the config in force, or nil when the gateway is not configured.
func (g *Gateway) settings() *settings { return g.loaded.Load().settings }

// reload reads the config directory. Invalid files never replace settings that work: the
// previous ones stay in force and health reports the problem.
func (g *Gateway) reload() {
	stamp := stampOf(g.fs, g.opt.ConfigDir)
	previous := g.loaded.Load()
	if previous != nil && previous.stamp == stamp {
		return
	}
	next := &loaded{stamp: stamp}
	next.settings, next.problem = loadSettings(g.fs, g.opt.ConfigDir)
	if next.settings == nil && previous != nil && previous.settings != nil && next.problem != problemNotConfigured {
		next.settings = previous.settings
	}
	g.loaded.Store(next)
	if previous != nil {
		if next.problem != "" {
			g.log.Warn("config not applied", "problem", next.problem)
		} else {
			g.log.Info("config reloaded")
		}
		g.update(func() {})
	}
}

func (g *Gateway) configLoop(ctx context.Context) {
	ticker := time.NewTicker(g.t.ConfigPoll)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			g.reload()
			g.readDev()
			g.readSleepRequest()
			if sshd := g.sshd.Load(); sshd != nil {
				sshd.reloadKeys()
				sshd.refreshTrust(ctx)
			}
		}
	}
}

// update changes the state under the lock, then refreshes the lock-free view and tells the
// event streams.
func (g *Gateway) update(change func()) {
	g.mu.Lock()
	change()
	g.publishLocked()
	g.mu.Unlock()
}

func (g *Gateway) publish() {
	g.mu.Lock()
	g.publishLocked()
	g.mu.Unlock()
}

func (g *Gateway) publishLocked() {
	v := &view{running: g.vm == VMRunning, phase: g.phase, saving: g.sleeping != nil && !g.offCalled && g.sleeping.Step == "saving"}
	if g.wake != nil && g.phase == PhaseWaking {
		v.wakeID = g.wake.id
		v.codeReady = g.wake.finished(StepCode)
	}
	g.view.Store(v)
	for sub := range g.subs {
		select {
		case sub <- struct{}{}:
		default: // already has a change to pick up
		}
	}
}

// incusClient returns the client for the configured instance. The caller holds mu.
func (g *Gateway) incusClient(s *settings) *incus.Client {
	if g.client == nil || g.clientFor != s.host.Instance {
		if g.client != nil {
			g.client.Close()
		}
		g.client = incus.New(g.opt.IncusSocket, s.host.Instance)
		g.client.Wait = g.t.IncusWait
		g.clientFor = s.host.Instance
	}
	return g.client
}

func (g *Gateway) now() time.Time { return g.clock.Now() }

// requestPoll makes the poll loop run now.
func (g *Gateway) requestPoll() {
	select {
	case g.pollNow <- struct{}{}:
	default:
	}
}
