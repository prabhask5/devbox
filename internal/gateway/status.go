package gateway

import (
	"fmt"
	"net"
	"net/http"
	"time"

	"github.com/prabhask5/devbox/internal/config"
)

// status returns the gateway status for /__devbox/status and the event stream.
func (g *Gateway) status() Status {
	g.mu.Lock()
	defer g.mu.Unlock()
	status := Status{
		V:          StatusVersion,
		Version:    g.opt.Version,
		ServerNow:  int(g.now().UnixMilli()),
		Configured: g.settings() != nil,
		VM:         g.vm,
		State:      g.stateWord(),
		Phase:      g.phase,
		Idle:       g.idleNow(),
		LastStop:   g.lastStop,
		Pool:       g.pool.report(),
		Writes:     g.sleepWrites(),
		Typical: Typical{
			Restore: estimate(g.history, WakeRestore),
			Cold:    estimate(g.history, WakeCold),
		},
	}
	if d := g.vmDisk; d != nil {
		seen := *d
		status.VMDisk = &seen
	}
	status.Lifecycle, status.Warning, status.KeptAwake = g.lifeWord(), g.warning.Load(), g.keptAwake
	if p := g.sleeping; p != nil && !g.offCalled {
		progress := *p
		if back := g.wantedBack.Load(); back != nil {
			progress.WakesAfter = *back
		}
		status.Sleeping = &progress
	}
	if ask := g.sleepAsked; ask != nil {
		status.SleepAsked = &SleepAnswer{At: ask.at, State: ask.state, Why: ask.why}
	}
	if sshd := g.sshd.Load(); sshd != nil {
		stats := sshd.guard.stats(g.now(), sshd.trust.isHouse, sshd.trust.inRange)
		stats.ReachedFromOutside = sshd.outsideAt.Load()
		if a := g.apiNow(); a != nil {
			for _, c := range a.Computers() {
				stats.Computers = append(stats.Computers, KnownComputer{Name: c.Name, Fingerprint: c.Fingerprint, Out: c.Out})
			}
		}
		if unsigned := sshd.unsignedKeys(); len(unsigned) > 0 {
			stats.Unsigned = unsigned
		}
		status.SSH = &stats
	}
	if w := g.wake; w != nil {
		// The wake keeps writing to its timings; hand out copies made under the lock.
		timing := func(id WakePhaseID) *PhaseTiming {
			live := w.phases[id]
			if live == nil {
				return nil
			}
			snapshot := *live
			return &snapshot
		}
		wake := &Wake{
			ID: w.id, Kind: w.kind, Reason: w.reason, Cause: w.cause, RequestedAt: int(w.requestedAt.UnixMilli()),
			Current: w.current, Done: w.done, ETA: w.eta, Sync: w.sync.snapshot(),
			Phases: WakePhases{
				Maintenance: timing(StepMaintenance), Start: timing(StepStart), Rex: timing(StepRex),
				Code: timing(StepCode), Sync: timing(StepSync),
			},
			Log: append([]string{}, w.log[max(0, len(w.log)-wakeLogKept):]...),
		}
		if w.err != "" {
			wake.Error = &w.err
		}
		status.Wake = wake
	}
	return status
}

// diskProblemBegins is how the VM's health string for a nearly full disk begins
// (`devbox_core::sessions`): the one problem of the VM's own that stays while it sleeps.
const diskProblemBegins = "VM's disk is "

// health computes /__devbox/health from what the gateway already knows; it never touches the
// VM. Asleep is healthy. The messages are stable: monitors match on them.
func (g *Gateway) health() Health {
	loaded := g.loaded.Load()
	g.mu.Lock()
	defer g.mu.Unlock()
	now := g.now()
	problems := []string{}
	add := func(problem string) { problems = append(problems, problem) }

	if loaded.problem != "" {
		add(loaded.problem)
	} else if g.devHost.Load() == nil {
		add(problemNotConfigured)
	}
	if s := loaded.settings; s != nil {
		// A few polls without an answer, and never less than a second: a machine that is busy
		// for a moment is not an Incus that is gone.
		stale := max(4*g.t.Poll, time.Second)
		if now.Sub(g.incusOKAt) > stale {
			if g.incusErr != "" {
				add("Incus API unreachable: " + g.incusErr)
			} else {
				add("Incus API unreachable")
			}
		}
		if g.vm == VMError {
			add(fmt.Sprintf("VM is in state %q", g.vmStatus))
		}
		if g.wake != nil && g.wake.err != "" && now.Sub(g.wake.requestedAt) < g.t.WakeFailedFor {
			add("last wake failed: " + g.wake.err)
		}
		if g.clockErr != "" && g.vm == VMRunning && now.Sub(g.clockErrAt) < g.t.WakeFailedFor {
			add("VM clock not set after its wake: " + g.clockErr)
		}
		if g.stopErr != "" && now.Sub(g.stopErrAt) < g.t.StopFailedFor {
			add("last sleep failed: " + g.stopErr)
		}
		if problem := g.resizeProblem(); problem != "" {
			add(problem)
		}
		if problem := g.maintenance.problem(); problem != "" && now.Sub(g.maintenance.at) < g.t.StopFailedFor {
			add(problem)
		}
		if g.vm == VMRunning && !g.upSince.IsZero() && now.Sub(g.upSince) >= g.t.MaintainMaxWait {
			add("VM has not slept in " + waited(g.t.MaintainMaxWait) + ", so its maintenance has not run")
		}
		if g.pool.low {
			add(g.pool.problem())
		}
		if sshd := g.sshd.Load(); sshd != nil {
			for _, problem := range sshd.problems(now, g.t.WakeFailedFor) {
				add(problem)
			}
		}
		// What the VM says about itself, from its last answer, while it runs. Asleep, what it
		// said last that a sleep does not put right ([busyWatch.staysAsleep]): a monitor that went
		// "up" at the sleep would say a full disk was over.
		if b := g.vmBusy; g.vm == VMRunning && b.last != nil {
			for _, problem := range b.last.Problems {
				add(problem)
			}
		} else if g.vm != VMRunning {
			for _, problem := range g.sleptWith {
				add(problem)
			}
		}
		if g.vm == VMRunning && g.phase == PhaseIdle && !g.upSince.IsZero() && now.Sub(g.upSince) >= g.t.SettleFor {
			if now.Sub(g.codeOKAt) > stale {
				add("VM is up but code-server is not responding")
			}
			if g.devrexOn() {
				if !g.api.Linked() && now.Sub(g.devrexdOKAt) >= time.Minute {
					add("devrexd is not responding")
				}
			}
			if b := g.vmBusy; !b.failedAt.IsZero() && now.Sub(b.failedAt) >= g.t.BusyFailedFor {
				add("VM does not say whether anything runs, so it stays awake: " + b.err.Error())
			}
		}
		// A sleep that failed is tried again and again, and says it for as long as one is tried too.
		idle := g.idle
		if idle == nil && g.stopErr != "" {
			idle = g.idleBefore
		}
		if g.vm == VMRunning && !g.upSince.IsZero() && now.Sub(g.upSince) >= g.t.SettleFor && s.host.Sleep.Mode != config.SleepOff &&
			idle != nil && idle.IdleMs > int((g.idleLimit(s)+g.t.OverIdleBy).Milliseconds()) {
			add("VM stayed awake long past the idle limit")
		}
	}

	health := Health{
		V: HealthVersion, Status: HealthOK, Problems: problems,
		VM: g.vm, State: g.stateWord(), Phase: g.phase, CheckedAt: int(now.UnixMilli()),
	}
	if len(problems) > 0 {
		health.Status = HealthProblem
	}
	return health
}

// stateWord is the VM's state in the one word every place uses: asleep (stopped with its memory
// saved), stopped, waking or awake. The caller holds mu.
func (g *Gateway) stateWord() string {
	switch {
	case g.phase == PhaseWaking:
		return StateWaking
	case g.vm == VMRunning:
		return StateAwake
	case g.vm == VMStopped && g.vmStateful:
		return StateAsleep
	case g.vm == VMStopped:
		return StateStopped
	}
	return string(g.vm)
}

// idleNow is the idle accounting of the last poll, brought to this moment: the countdown is
// asked for between polls. The caller holds mu.
func (g *Gateway) idleNow() *Idle {
	if g.idle == nil {
		return nil
	}
	now := g.now()
	idle := *g.idle
	gatewayIdle := now.Sub(time.UnixMilli(g.lastActivity.Load()))
	idle.GatewayIdleMs = int(gatewayIdle.Milliseconds())
	total := gatewayIdle
	if g.vmBusy.failedAt.IsZero() {
		vmIdle := g.vmBusy.idleFor(now)
		ms := int(vmIdle.Milliseconds())
		idle.VMIdleMs = &ms
		total = min(total, vmIdle)
	} else {
		total = 0
	}
	idle.IdleMs = int(total.Milliseconds())
	idle.LastActivity = g.lastCause()
	if s := g.settings(); s != nil && s.host.Sleep.Mode != config.SleepOff && len(idle.VMBusy) == 0 && idle.CheckFailedMs == 0 {
		floor := s.minUp - now.Sub(g.upSince)
		limit := g.idleLimit(s)
		left := max(limit-total, floor, 0)
		at := int(now.Add(left).UnixMilli())
		idle.SleepsAt = &at
		if floor > limit-total && floor > 0 {
			ms := int(s.minUp.Milliseconds())
			idle.AfterWakeMs = &ms
		}
	}
	if last := g.vmBusy.last; last != nil {
		idle.Leftovers = last.Leftovers
		for _, program := range last.Programs {
			if !program.Agent {
				continue
			}
			agent := AgentNow{Name: program.Name, Terminal: program.Terminal, State: program.State, Doing: program.Doing, KeepsAwake: program.keepsAwake(), Why: program.Why}
			if agent.State == "" {
				agent.State = "working"
			}
			if agent.State == "waiting" && program.QuietSecs != nil {
				since := int(g.vmBusy.askedAt.Add(-time.Duration(*program.QuietSecs) * time.Second).UnixMilli())
				agent.WaitingSince = &since
			}
			idle.Agents = append(idle.Agents, agent)
		}
	}
	return &idle
}

// forAnyone is the status as anyone may see it, logged in or not: without what names a device,
// a key, a request or what runs in the VM, which only the user, on a page or on this host, sees.
func (s Status) forAnyone() Status {
	if s.Wake != nil {
		wake := *s.Wake
		wake.Cause = ""
		s.Wake = &wake
	}
	if s.Idle != nil {
		idle := *s.Idle
		idle.LastActivity, idle.Agents, idle.Leftovers = nil, nil, nil
		s.Idle = &idle
	}
	if s.SSH != nil {
		ssh := *s.SSH
		ssh.Unsigned, ssh.Computers = nil, nil // they name a device and its address
		s.SSH = &ssh
	}
	// What became of a request stays, without why (it names what runs): a command on this host
	// that the gateway does not take for this host's must still hear its answer, or
	// it would wait for a refusal it never sees.
	if s.SleepAsked != nil {
		s.SleepAsked = &SleepAnswer{At: s.SleepAsked.At, State: s.SleepAsked.State}
	}
	// That it was kept awake stays, without what did it (a device, a program).
	if s.KeptAwake != nil {
		s.KeptAwake = &KeptAwake{At: s.KeptAwake.At, Text: keptText("you came back")}
	}
	return s
}

// fromThisHost reports whether the request came from this host itself, not through the proxy in
// front of the gateway: `devbox status` asks where the gateway listens, which is the loopback, or
// on a Dokploy host the Docker bridge's address (172.18.0.1). A connection from the host to its
// own bridge does not come from the bridge's address: Docker's masquerade rule gives it another
// address of the host (Docker 29.x: to 172.17.0.1 from the host's LAN address), and the host's
// own commands would be taken for anyone, and told no reason. So it is this host's when it comes
// from any address that is this host's own. Traefik's container connects from an address of its
// own, and says whom it forwards.
func fromThisHost(r *http.Request) bool {
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil || r.Header.Get("X-Forwarded-For") != "" {
		return false
	}
	ip := net.ParseIP(host)
	if ip == nil {
		return false
	}
	if ip.IsLoopback() {
		return true
	}
	if local, ok := r.Context().Value(http.LocalAddrContextKey).(net.Addr); ok {
		if at, _, err := net.SplitHostPort(local.String()); err == nil && net.ParseIP(at).Equal(ip) {
			return true
		}
	}
	return ownAddress(ip)
}

// ownAddress reports whether ip is an address of this host. The kernel is asked which address
// it would send to ip from (a UDP socket connected to it, which sends nothing): to an address of
// its own it sends from that address, to any other from the interface toward it. Not by binding
// to it, which `net.ipv4.ip_nonlocal_bind` allows for any address, and not by listing the
// interfaces, which needs a netlink socket the gateway's unit does not allow.
func ownAddress(ip net.IP) bool {
	conn, err := net.DialUDP("udp", nil, &net.UDPAddr{IP: ip, Port: 9})
	if err != nil {
		return false
	}
	defer conn.Close() //nolint:errcheck // nothing was sent
	local, ok := conn.LocalAddr().(*net.UDPAddr)
	return ok && local.IP.Equal(ip)
}
