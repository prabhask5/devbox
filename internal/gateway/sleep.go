package gateway

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/config"
)

// Sleep stops the VM and returns a channel that is closed when the stop ends. A stop already
// running is joined; a wake in progress, or pending, wins and nothing is stopped. With
// sleep.mode "stateful" the VM's memory is saved; if that fails it is shut down cleanly instead.
//
// A stop that saves the memory is not tried when the storage pool has no room for it: the VM
// stays on, and health says why.
//
// With maintain, `devbox maintain` runs in the VM first (it does nothing unless it is due): the
// VM is idle, so nobody waits for it. A wake asked for while it runs waits for it, never
// interrupts it, and calls the sleep off. Then the VM is asked once more whether anything runs:
// what began since, or no answer, calls the sleep off too.
func (g *Gateway) Sleep(reason string, maintain bool) <-chan struct{} {
	return g.sleep(reason, nil, maintain, false)
}

// sleep is Sleep, with who asked for it (nil for the gateway itself), and force to sleep whatever runs in the VM: the user was told what, and confirmed.
//
// The last look at the VM is right before its memory is saved, never before the maintenance
// only: a look before the maintenance can be minutes old by then. An idle sleep the user turns
// out to want back while its memory is saved (they type, use the editor, an agent or a program
// begins) cannot be cancelled in Incus, so the VM is woken again the moment the save ends, and
// the history says why.
func (g *Gateway) sleep(reason string, asked *api.By, maintain, force bool) <-chan struct{} {
	by := "" // as the status says it
	if asked != nil {
		by = "you"
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.stopDone != nil {
		return g.stopDone
	}
	s := g.settings()
	if s == nil || g.wakeDone != nil {
		if g.wakeDone != nil {
			g.decide(DecisionCalledOff, "a sleep ("+reason+") was not begun: a wake is under way")
			g.answerAsk("called-off", "a wake is under way")
		}
		return closedChan
	}
	g.decide(DecisionSleep, "going to sleep: "+reason)
	done := make(chan struct{})
	g.stopDone = done
	g.phase = PhaseStopping
	began := g.now()
	// Without the maintenance there is no look either: nothing comes before the save, which
	// cannot be stopped (a wake asked for from here on waits for it, and is said so).
	g.sleeping = &SleepProgress{Began: began.UnixMilli(), By: by, Reason: reason, Step: "saving", StepBegan: began.UnixMilli()}
	if g.lastStop != nil && g.lastStop.Mode == string(config.SleepStateful) {
		g.sleeping.ExpectMs = g.lastStop.Ms
	}
	if maintain {
		g.phase, g.maintainDone = PhaseMaintaining, make(chan struct{})
		g.sleeping.Step = "maintenance"
	}
	// The countdown has ended: status says the sleep, not a countdown. A stop that fails
	// puts it back, so health still sees how long the VM has stayed awake.
	g.idleBefore, g.idle = g.idle, nil
	g.wantedBack.Store(nil)
	g.offCalled, g.keptAwake = false, nil
	warned := g.warning.Swap(nil) // its minute has passed: the sleep is what every surface shows now
	g.sleepByOwner.Store(by != "")
	g.sleepBegan.Store(began.UnixMilli())
	g.sleepsFor = 0
	switch {
	case asked != nil:
		g.tellGoing("Put to sleep by "+asked.Name+".", asked.Knows())
	case warned != nil:
		g.sleepsFor = warned.SleepsAt // which its notification still calls off, until the save
	}
	g.carriedBytes.Add(g.minuteBytes.Swap(0))
	g.transitions++
	g.publishLocked()
	client := g.incusClient(s)
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		defer g.sleepBegan.Store(0)
		ctx := context.Background()
		if maintain && by == "" {
			// In the warning's place, which would otherwise stay at its last second for as long
			// as the maintenance runs; and as a warning, so that the VM goes on saying a key
			// typed in a terminal the gateway does not relay.
			g.tellTerminals(maintenanceText, "", maintenanceHolds)
		}
		calledOff := func() bool {
			g.mu.Lock()
			defer g.mu.Unlock()
			return g.endIfCalledOff(done)
		}
		if maintain && !g.maintainFirst(ctx, done) {
			return // the user arrived
		}
		size := g.sizeAsked()
		if calledOff() || size == nil && !g.roomToSleep(ctx, client, s, done) {
			return // called off by the user, or the pool has no room for the VM's memory
		}
		if calledOff() || maintain && !g.stillIdle(ctx, done, by != "", force) {
			return // something runs, or the user is back
		}
		started := g.now()
		g.mu.Lock()
		if g.endIfCalledOff(done) {
			g.mu.Unlock()
			return
		}
		// From here the save cannot be stopped: the user's activity wakes the VM as soon as it ends.
		if g.sleeping != nil {
			g.sleeping.Step, g.sleeping.StepBegan = "saving", started.UnixMilli()
		}
		g.savedNow = 0
		told, step := g.savingBegins(size)
		g.publishLocked()
		g.mu.Unlock()
		g.tellTerminals(told, step, 0) // waited for: the terminals hear it before the VM freezes
		timeout := int(g.t.StopTimeout.Seconds())
		mode := string(s.host.Sleep.Mode)
		g.log.Info("sleep: stopping the devbox", "reason", reason, "mode", mode)
		if by != "" {
			g.tellVMSaving(started)
		}
		watching, stopWatching := context.WithCancel(ctx)
		go g.watchDuringSave(watching, by == "" && !force)

		var err error
		switch {
		case size != nil:
			mode = modeResized
			if err = client.Stop(ctx, false, timeout); err == nil {
				g.resize(ctx, client, size)
			}
		case s.host.Sleep.Mode == config.SleepStateful:
			if err = client.Stop(ctx, true, timeout); err != nil {
				g.log.Warn("sleep: stateful stop failed, shutting down cleanly instead", "error", err)
				mode = "shutdown (stateful failed)"
				err = client.Stop(ctx, false, timeout)
			}
		default:
			mode = string(config.SleepShutdown)
			err = client.Stop(ctx, false, timeout)
		}
		stopWatching()

		if err == nil {
			g.closeConns(false)
			g.endFlights()
			g.devrexd.drop()
			g.transport.CloseIdleConnections()
		}
		back := g.wantedBack.Swap(nil)
		g.mu.Lock()
		if err != nil {
			g.stopErr, g.stopErrAt = err.Error(), g.now()
			if g.idle == nil {
				g.idle = g.idleBefore
			}
			g.log.Warn("sleep: stop failed", "error", err)
			g.tellNothing()
			g.decide(DecisionRefused, "the sleep failed: "+err.Error())
			g.answerAsk("refused", "Incus could not stop the devbox's VM: "+err.Error())
		} else {
			g.vm, g.vmStatus = VMStopped, "Stopped"
			g.vmStateful = mode == string(config.SleepStateful)
			if g.vmStateful {
				g.countSave()
			}
			g.upSince, g.codeOKAt = time.Time{}, time.Time{}
			g.sleptWith = g.vmBusy.staysAsleep()
			g.idle, g.stopErr, g.vmBusy = nil, "", busyWatch{}
			g.found, g.refused, g.sleptBy = "", "", reason
			g.lastStop = &LastStop{At: int(g.now().UnixMilli()), By: by, Reason: reason, Mode: mode, Ms: int(g.now().Sub(started).Milliseconds()), Wrote: g.wroteLast()}
			g.decide(DecisionSlept, "asleep ("+modeWords(mode)+"): "+reason)
			g.answerAsk("asleep", "")
			g.writeState(lastStopFile, g.lastStop)
			g.noteSlept(reason, by, mode)
			if g.wake != nil && (g.wake.done || g.wake.err != "") {
				g.wake = nil
			}
			if back != nil {
				g.decide(DecisionWake, "you started working while it went to sleep ("+*back+"): it woke again")
			}
		}
		g.phase = PhaseIdle
		g.sleeping = nil
		g.transitions++
		g.stopDone = nil
		g.publishLocked()
		g.mu.Unlock()
		close(done)
		if err == nil && back != nil {
			g.RequestWake("activity during the sleep", api.By{Cause: "you started working while it went to sleep"})
		}
	}()
	return done
}

// watchDuringSave asks the VM, while its memory is saved, whether an agent or a program began:
// the VM still runs until the save ends, and for an idle sleep (wantBack) an agent's hook saying
// "working" counts as the user. Typing and the editor are counted by markActivity. A
// `devbox sleep` typed in the VM meanwhile joins this sleep. An answer that does not come
// says nothing: the VM is busy saving.
func (g *Gateway) watchDuringSave(ctx context.Context, wantBack bool) {
	for {
		pause(ctx, g.t.SaveWatch)
		if ctx.Err() != nil {
			return
		}
		report, err := g.askVM(ctx)
		if err != nil || report == nil {
			continue
		}
		if report.SleepRequest != nil {
			request := *report.SleepRequest
			request.V = 1
			go g.askedToSleep(request, true) //nolint:gosec // the sleep asked for outlives the look that found it
		}
		if !wantBack || !report.Busy || g.wantedBack.Load() != nil {
			continue
		}
		watch := busyWatch{last: report}
		why := "in the devbox: " + strings.Join(watch.reasons(), ", ")
		g.wantedBack.CompareAndSwap(nil, &why)
	}
}

// maintainFirst runs the VM's maintenance before a sleep. It returns false, having ended the
// sleep, when a wake was asked for meanwhile.
func (g *Gateway) maintainFirst(ctx context.Context, done chan struct{}) bool {
	g.log.Info("sleep: the devbox's maintenance first")
	var report maintainReport
	err := g.runInVM(ctx, vmMaintain, func(data []byte) { _ = json.Unmarshal(data, &report) })
	switch {
	case err != nil:
		g.log.Warn("sleep: maintenance did not run", "error", err)
	case !report.Ran:
		g.log.Info("sleep: maintenance is not due")
	default:
		g.log.Info("sleep: maintenance done", "ok", report.OK, "rolled_back", strings.Join(report.RolledBack, ","))
	}
	g.reportMaintenance(err, report)
	g.mu.Lock()
	defer g.mu.Unlock()
	switch {
	case err != nil:
		g.decide(DecisionMaintain, "the maintenance before the sleep did not run: "+err.Error())
	case !report.Ran:
		g.decide(DecisionMaintain, "the maintenance before the sleep is not due")
	case len(report.RolledBack) > 0:
		g.decide(DecisionMaintain, "maintenance before the sleep: put back "+strings.Join(report.RolledBack, " and ")+" after a failed upgrade")
	default:
		g.decide(DecisionMaintain, "maintenance before the sleep: done")
	}
	close(g.maintainDone)
	g.maintainDone = nil
	g.maintenance = &maintenanceRun{at: g.now(), err: err, report: report}
	if g.offCalled {
		g.endIfCalledOff(done) // the user came back during it: called off then, at once
		return false
	}
	if g.wakeDone == nil {
		g.phase = PhaseStopping
		if g.sleeping != nil {
			g.sleeping.Step, g.sleeping.StepBegan = "looking", g.now().UnixMilli()
		}
		g.publishLocked()
		return true
	}
	g.log.Info("sleep: called off, the user arrived during the maintenance")
	g.decide(DecisionCalledOff, "sleep called off: a wake was asked for during the maintenance")
	g.answerAsk("called-off", "a wake was asked for during the maintenance")
	g.stopDone, g.sleeping = nil, nil
	g.transitions++
	g.publishLocked()
	close(done)
	return false
}

// reportMaintenance tells the updates monitor (`monitor.updates_url`, an Uptime Kuma push
// monitor, the one `devbox update` reports to) how a maintenance that ran went, so that a
// failure reaches the user like any other alert. One that was not due is not reported.
func (g *Gateway) reportMaintenance(err error, report maintainReport) {
	s := g.settings()
	if s == nil || s.host.Monitor.UpdatesURL == nil || (err == nil && !report.Ran) {
		return
	}
	status, message := "up", "devbox maintain: the devbox is up to date"
	switch {
	case report.Ran && len(report.RolledBack) > 0:
		status, message = "down", "devbox maintain: put back "+strings.Join(report.RolledBack, " and ")+" after a failed upgrade"
	case err != nil:
		status, message = "down", "devbox maintain: failed: "+err.Error()
	}
	base, _, _ := strings.Cut(*s.host.Monitor.UpdatesURL, "?")
	target := base + "?status=" + status + "&msg=" + queryEscape(message)
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		ctx, cancel := context.WithTimeout(context.Background(), g.t.ReportTimeout)
		defer cancel()
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, target, http.NoBody)
		if err == nil {
			var resp *http.Response
			if resp, err = g.reports.Do(req); err == nil {
				_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 64<<10))
				_ = resp.Body.Close()
				if resp.StatusCode/100 != 2 {
					err = fmt.Errorf("the monitor answered %s", resp.Status)
				}
			}
		}
		if err != nil {
			// The URL holds the monitor's token: it is left out of the log.
			g.log.Warn("monitor: the maintenance report failed", "status", status, "error", strings.ReplaceAll(err.Error(), base, "<updates_url>"))
			return
		}
		g.log.Info("monitor: maintenance reported", "status", status)
	}()
}

// queryEscape percent-encodes all but letters, digits and -_.~, as `devbox update` does for
// the same monitor.
func queryEscape(text string) string {
	var b strings.Builder
	for _, c := range []byte(text) {
		if c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || strings.IndexByte("-_.~", c) >= 0 {
			b.WriteByte(c)
		} else {
			fmt.Fprintf(&b, "%%%02X", c)
		}
	}
	return b.String()
}

// maintainReport is what the gateway reads of `devbox maintain --json`.
type maintainReport struct {
	Ran        bool     `json:"ran"`
	OK         bool     `json:"ok"`
	RolledBack []string `json:"rolled_back"`
}

// maintenanceRun is the last maintenance the gateway ran.
type maintenanceRun struct {
	at     time.Time
	err    error
	report maintainReport
}

// problem is what health says about it, or "".
func (m *maintenanceRun) problem() string {
	switch {
	case m == nil:
		return ""
	case m.err != nil:
		return "last maintenance failed: " + m.err.Error()
	case m.report.Ran && len(m.report.RolledBack) > 0:
		return "last maintenance put back " + strings.Join(m.report.RolledBack, " and ") + " after a failed upgrade"
	}
	return ""
}

func (g *Gateway) pollLoop(ctx context.Context) {
	ticker := time.NewTicker(g.t.Poll)
	defer ticker.Stop()
	for {
		g.poll(ctx)
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		case <-g.pollNow:
		}
	}
}

// poll refreshes what the gateway knows about the VM (so a manual `incus start` or `stop` is
// noticed), probes its services, and puts it to sleep when it has been idle long enough.
func (g *Gateway) poll(ctx context.Context) {
	s := g.settings()
	if s == nil {
		return
	}
	g.mu.Lock()
	client := g.incusClient(s)
	asked := g.transitions
	g.mu.Unlock()

	instance, err := client.Get(ctx)
	if err != nil {
		g.update(func() { g.incusErr = err.Error() })
		return
	}
	running := instance.Status == "Running"
	busy, maintaining := false, false
	g.update(func() {
		maintaining = g.phase == PhaseMaintaining
		g.incusOKAt, g.incusErr = g.now(), ""
		// A wake or stop in progress owns the VM state, and one that began or ended since
		// Incus was asked has made the answer old news: the next poll asks again.
		busy = g.phase != PhaseIdle || g.transitions != asked
		if busy {
			return
		}
		g.vmStatus = instance.Status
		switch {
		case running:
			switch at := clock(g.now()); {
			case g.phase == PhaseWaking:
				// The gateway's own wake, seen before it recorded the VM as running.
			case g.vm == VMStopped:
				// Started outside the gateway (`incus start`, a backup): a full idle period.
				g.markActivity(ActivityWake, "the devbox was started outside the gateway")
				g.decide(DecisionStarted, "the devbox was started outside the gateway (found running at "+at+"): it gets a whole idle period")
				g.wokeBy = "started outside the gateway at " + at
				g.tellAwake("Started on the server itself: by a command there, or a backup.", nil)
				g.operations.Go(g.catchUp)
			case g.vm != VMRunning:
				// The gateway's first look since it started.
				g.markActivity(ActivityWake, "the gateway started and found the devbox awake")
				g.decide(DecisionStarted, "the gateway started and found the devbox awake: it gets a whole idle period")
			}
			g.setRunning()
		case instance.Status == "Stopped":
			g.vm = VMStopped
		default:
			g.vm = VMError
		}
		g.vmStateful = instance.Stateful
		if !running {
			g.upSince, g.codeOKAt = time.Time{}, time.Time{}
			g.idle = nil
			if g.vmBusy.last != nil {
				g.sleptWith = g.vmBusy.staysAsleep()
			}
			g.vmBusy = busyWatch{}
		}
	})
	if !busy {
		g.watchPool(ctx, client, s, instance)
	}
	if maintaining && running {
		// The maintenance before a sleep is the VM idle: an agent that begins calls it off at
		// once, seen here as well as from its poke.
		g.askBusy(ctx)
	}
	if busy || !running {
		return
	}

	codeOK := g.codeHealthy(ctx, s)
	g.noticePresence(g.now())
	g.askBusy(ctx)
	now := g.now()
	gatewayIdle := now.Sub(time.UnixMilli(g.lastActivity.Load()))
	idle := gatewayIdle
	report := &Idle{IdleMs: int(idle.Milliseconds()), GatewayIdleMs: int(gatewayIdle.Milliseconds())}
	g.mu.Lock()
	limit := g.idleLimit(s)
	report.LimitMs = int(limit.Milliseconds())
	// Only a VM that has said every time, for as long as sleep.idle, that nothing runs may sleep.
	// One that does not answer may be too busy to: it counts as busy.
	vmIdle := g.vmBusy.idleFor(now)
	idle = min(idle, vmIdle)
	report.IdleMs, report.VMBusy = int(idle.Milliseconds()), g.vmBusy.reasons()
	if g.vmBusy.failedAt.IsZero() {
		ms := int(vmIdle.Milliseconds())
		report.VMIdleMs = &ms
	} else {
		report.CheckFailedMs = int(now.Sub(g.vmBusy.failedAt).Milliseconds())
	}
	g.alertAwake(s, now, gatewayIdle)
	g.safetyNet(now)
	g.mu.Unlock()

	sleep := false
	g.update(func() {
		if g.phase != PhaseIdle || g.vm != VMRunning {
			return // a wake or stop began while probing
		}
		if g.devrexOn() && g.api.Linked() {
			g.devrexdOKAt = now
		}
		if codeOK {
			g.codeOKAt = now
		}
		g.idle = report
		// A sleep that would not fit in the storage pool is not tried: the pool is looked at
		// again every Timings.PoolPoll, and the VM sleeps once there is room.
		due := s.host.Sleep.Mode != config.SleepOff && idle >= limit && now.Sub(g.upSince) >= s.minUp
		// A minute before, every terminal and the page are told, and any activity keeps it
		// awake; the sleep waits for that minute to pass.
		near := s.host.Sleep.Mode != config.SleepOff && !g.pool.blocked() && now.Add(g.t.Warn).Sub(g.upSince) >= s.minUp
		switch {
		case g.warning.Load() != nil && (!near || idle < limit-g.t.Warn):
			why := "the user is active"
			switch {
			case g.pool.blocked():
				why = "the sleep is not tried: " + g.pool.problem()
			case s.host.Sleep.Mode == config.SleepOff:
				why = "sleep was turned off"
			case len(report.VMBusy) > 0:
				why = "in the devbox: " + strings.Join(report.VMBusy, ", ")
			case g.lastCause() != nil:
				why = g.lastCause().Detail
			}
			g.keepAwake(why)
		case near:
			due = g.warnOrSleep(now, idle, limit, due)
		}
		sleep = due && !g.pool.blocked()
		if refused := ""; due && !sleep {
			refused = g.pool.problem()
			if refused != g.refused {
				g.decide(DecisionRefused, "a sleep is due and is not tried: "+refused)
			}
			g.refused = refused
		} else {
			g.refused = ""
		}
	})
	if sleep {
		g.Sleep(fmt.Sprintf("idle %dm", int(idle.Round(time.Minute).Minutes())), true)
	}
}

// noticePresence remembers when somebody was last connected: an editor's
// WebSocket, or traffic of the editor in the last minute.
func (g *Gateway) noticePresence(now time.Time) {
	g.connMu.Lock()
	connected := len(g.conns) > 0
	g.connMu.Unlock()
	if connected || g.minuteBytes.Load() > 0 {
		g.mu.Lock()
		g.presenceAt = now
		g.mu.Unlock()
	}
}

// modeWords is how a sleep is said in the history: the mode's own names are Incus's and an
// interface of the status (`lastStop.mode`), which a person does not read.
func modeWords(mode string) string {
	switch mode {
	case string(config.SleepStateful):
		return "memory saved"
	case "shutdown (stateful failed)":
		return "shut down: its memory could not be saved"
	case modeResized:
		return "shut down for its new size"
	case string(config.SleepShutdown):
		return "shut down"
	}
	return mode
}
