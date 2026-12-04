package gateway

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/config"
)

// Sleep stops the VM and returns a channel that is closed when the stop ends. A stop already
// running is joined; a wake in progress, or pending, wins and nothing is stopped. With
// sleep.mode "stateful" the VM's memory is saved; if that fails it is shut down cleanly instead.
//
// With maintain, `devbox maintain` runs in the VM first (it does nothing unless it is due): the
// VM is idle, so nobody waits for it. A wake asked for while it runs waits for it, never
// interrupts it, and calls the sleep off.
func (g *Gateway) Sleep(reason string, maintain bool) <-chan struct{} {
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.stopDone != nil {
		return g.stopDone
	}
	s := g.settings()
	if s == nil || g.wakeDone != nil {
		return closedChan
	}
	done := make(chan struct{})
	g.stopDone = done
	g.phase = PhaseStopping
	if maintain {
		g.phase, g.maintainDone = PhaseMaintaining, make(chan struct{})
	}
	g.transitions++
	g.publishLocked()
	client := g.incusClient(s)
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		ctx := context.Background()
		if maintain && !g.maintainFirst(ctx, done) {
			return // the owner arrived
		}
		started := g.now()
		timeout := int(g.t.StopTimeout.Seconds())
		mode := string(s.host.Sleep.Mode)
		g.log.Info("sleep: stopping the VM", "reason", reason, "mode", mode)

		var err error
		if s.host.Sleep.Mode == config.SleepStateful {
			if err = client.Stop(ctx, true, timeout); err != nil {
				g.log.Warn("sleep: stateful stop failed, shutting down cleanly instead", "error", err)
				mode = "shutdown (stateful failed)"
				err = client.Stop(ctx, false, timeout)
			}
		} else {
			mode = string(config.SleepShutdown)
			err = client.Stop(ctx, false, timeout)
		}

		if err == nil {
			g.closeConns(false)
			g.endFlights()
			g.transport.CloseIdleConnections()
		}
		g.mu.Lock()
		if err != nil {
			g.stopErr, g.stopErrAt = err.Error(), g.now()
			g.log.Warn("sleep: stop failed", "error", err)
		} else {
			g.vm, g.vmStatus = VMStopped, "Stopped"
			g.upSince, g.codeOKAt = time.Time{}, time.Time{}
			g.idle, g.stopErr = nil, ""
			g.lastStop = &LastStop{At: int(g.now().UnixMilli()), Reason: reason, Mode: mode, Ms: int(g.now().Sub(started).Milliseconds())}
			g.writeState(lastStopFile, g.lastStop)
			if g.wake != nil && (g.wake.done || g.wake.err != "") {
				g.wake = nil
			}
		}
		g.phase = PhaseIdle
		g.transitions++
		g.stopDone = nil
		g.publishLocked()
		g.mu.Unlock()
		close(done)
	}()
	return done
}

// maintainFirst runs the VM's maintenance before a sleep. It returns false, having ended the
// sleep, when a wake was asked for meanwhile.
func (g *Gateway) maintainFirst(ctx context.Context, done chan struct{}) bool {
	g.log.Info("sleep: the VM's maintenance first")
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
	close(g.maintainDone)
	g.maintainDone = nil
	g.maintenance = &maintenanceRun{at: g.now(), err: err, report: report}
	if g.wakeDone == nil {
		g.phase = PhaseStopping
		g.publishLocked()
		return true
	}
	g.log.Info("sleep: called off, the owner arrived during the maintenance")
	g.stopDone = nil
	g.transitions++
	g.publishLocked()
	close(done)
	return false
}

// reportMaintenance tells the updates monitor (`monitor.updates_url`, an Uptime Kuma push
// monitor, the one `devbox update` reports to) how a maintenance that ran went, so that a
// failure reaches the owner like any other alert. One that was not due is not reported.
func (g *Gateway) reportMaintenance(err error, report maintainReport) {
	s := g.settings()
	if s == nil || s.host.Monitor.UpdatesURL == nil || (err == nil && !report.Ran) {
		return
	}
	status, message := "up", "devbox maintain: the VM is up to date"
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
		ctx, cancel := context.WithTimeout(context.Background(), g.t.PushTimeout)
		defer cancel()
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, target, http.NoBody)
		if err == nil {
			var resp *http.Response
			if resp, err = g.pushes.Do(req); err == nil {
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
	busy := false
	g.update(func() {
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
			if g.vm != VMRunning {
				g.markActivity() // started by hand: give it a full idle period
			}
			g.setRunning()
		case instance.Status == "Stopped":
			g.vm = VMStopped
		default:
			g.vm = VMError
		}
		if !running {
			g.upSince, g.codeOKAt = time.Time{}, time.Time{}
			g.idle = nil
			g.busyAskedAt, g.vmActiveAt, g.vmBusyReasons = time.Time{}, time.Time{}, nil
		}
	})
	if busy || !running {
		return
	}

	codeOK := g.codeHealthy(ctx, s)
	g.askBusy(ctx)
	now := g.now()
	gatewayIdle := now.Sub(time.UnixMilli(g.lastActivity.Load()))
	idle := gatewayIdle
	report := &Idle{IdleMs: int(idle.Milliseconds()), GatewayIdleMs: int(gatewayIdle.Milliseconds()), LimitMs: int(s.idle.Milliseconds())}
	g.mu.Lock()
	if !g.vmActiveAt.IsZero() {
		// The VM answered: what runs in it counts too. A VM that does not answer counts as idle.
		vmIdle := max(0, now.Sub(g.vmActiveAt))
		idle = min(idle, vmIdle)
		ms := int(vmIdle.Milliseconds())
		report.VMIdleMs, report.VMBusy, report.IdleMs = &ms, g.vmBusyReasons, int(idle.Milliseconds())
	}
	g.mu.Unlock()

	sleep := false
	g.update(func() {
		if g.phase != PhaseIdle || g.vm != VMRunning {
			return // a wake or stop began while probing
		}
		if codeOK {
			g.codeOKAt = now
		}
		g.idle = report
		sleep = s.host.Sleep.Mode != config.SleepOff && idle >= s.idle && now.Sub(g.upSince) >= s.minUp
	})
	if sleep {
		g.Sleep(fmt.Sprintf("idle %dm", int(idle.Round(time.Minute).Minutes())), true)
	}
}

// askBusy asks the VM whether anything in it is running, at most every BusyPoll. The answer is
// kept by the gateway's clock: the VM gives seconds since it was last busy, by its uptime.
func (g *Gateway) askBusy(ctx context.Context) {
	g.mu.Lock()
	due := g.busyAskedAt.IsZero() || g.now().Sub(g.busyAskedAt) >= g.t.BusyPoll
	if due {
		g.busyAskedAt = g.now()
	}
	g.mu.Unlock()
	if !due {
		return
	}
	probe, cancel := context.WithTimeout(ctx, 4*g.t.ProbeTimeout)
	defer cancel()
	var report *BusyReport
	err := g.runInVM(probe, vmBusy, func(data []byte) {
		if parsed, err := ParseBusy(data); err == nil {
			report = parsed
		}
	})
	g.mu.Lock()
	defer g.mu.Unlock()
	if err != nil || report == nil {
		g.vmActiveAt, g.vmBusyReasons = time.Time{}, nil
		return
	}
	g.vmActiveAt = g.now().Add(-time.Duration(report.IdleSecs) * time.Second)
	g.vmBusyReasons = nil
	for _, reason := range report.Reasons {
		g.vmBusyReasons = append(g.vmBusyReasons, reason.String())
	}
}
