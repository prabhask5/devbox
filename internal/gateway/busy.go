package gateway

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"time"
)

// What runs in the VM, and what the gateway does about it: an idle VM sleeps, a busy one never,
// and the owner hears when it is only leftovers that keep it awake (ARCHITECTURE.md § Gateway).

// The owner's alert settings when the VM does not give them.
const (
	awakeAlertAfter = 2 * time.Hour
	awakeAlertAgain = 6 * time.Hour
)

// busyWatch is what `devbox busy` has said since the VM woke, by the gateway's clock: the VM's
// own is behind after a restore. Guarded by Gateway.mu.
type busyWatch struct {
	askedAt   time.Time
	last      *BusyReport // the last answer; kept when a later check fails
	idleSince time.Time   // since when every check was answered and found nothing; zero when the last did not
	failedAt  time.Time   // since when no check was answered; zero when the last was
	err       error       // why

	leftSince  time.Time // since when only leftovers keep the VM awake
	leftTold   time.Time // when the owner was last told so
	failedTold time.Time // when the owner was last told that checks fail
}

// idleFor is how long the VM has been idle for certain.
func (b *busyWatch) idleFor(now time.Time) time.Duration {
	if b.idleSince.IsZero() {
		return 0
	}
	return max(0, now.Sub(b.idleSince))
}

func (b *busyWatch) reasons() []string {
	if b.last == nil {
		return nil
	}
	var reasons []string
	for _, reason := range b.last.Reasons {
		reasons = append(reasons, reason.String())
	}
	return reasons
}

// askVM runs `devbox busy` in the VM.
func (g *Gateway) askVM(ctx context.Context) (*BusyReport, error) {
	probe, cancel := context.WithTimeout(ctx, 4*g.t.ProbeTimeout)
	defer cancel()
	var report *BusyReport
	var unread error
	err := g.runInVM(probe, vmBusy, func(data []byte) {
		if parsed, err := ParseBusy(data); err == nil {
			report = parsed
		} else {
			unread = err
		}
	})
	switch {
	case errors.Is(err, context.DeadlineExceeded):
		return nil, fmt.Errorf("no answer in %s", waited(4*g.t.ProbeTimeout))
	case err != nil:
		return nil, err
	case report == nil && unread != nil:
		return nil, unread
	case report == nil:
		return nil, errors.New("devbox busy said nothing")
	}
	return report, nil
}

// askBusy asks the VM whether anything in it is running, at most every BusyPoll.
func (g *Gateway) askBusy(ctx context.Context) {
	g.mu.Lock()
	due := g.vmBusy.askedAt.IsZero() || g.now().Sub(g.vmBusy.askedAt) >= g.t.BusyPoll
	if due {
		g.vmBusy.askedAt = g.now()
	}
	g.mu.Unlock()
	if due {
		g.checkBusy(ctx)
	}
}

// checkBusy asks the VM and remembers the answer. It returns whether it is idle for certain.
func (g *Gateway) checkBusy(ctx context.Context) bool {
	g.mu.Lock()
	asked := g.transitions
	g.mu.Unlock()
	report, err := g.askVM(ctx)
	if ctx.Err() != nil {
		return false // the gateway is stopping: no news of the VM
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.transitions != asked {
		return false // the VM went to sleep or woke meanwhile: the answer is about before
	}
	b := &g.vmBusy
	if err != nil {
		b.idleSince, b.err = time.Time{}, err
		if b.failedAt.IsZero() {
			b.failedAt = g.now()
			g.log.Warn("sleep: the VM did not say whether anything runs; it stays awake", "error", err)
		}
		return false
	}
	if !b.failedAt.IsZero() {
		g.log.Info("sleep: the VM says again what runs", "after", g.now().Sub(b.failedAt).Round(time.Second).String())
	}
	b.last, b.err, b.failedAt = report, nil, time.Time{}
	if report.Busy {
		b.idleSince = time.Time{}
		return false
	}
	if b.idleSince.IsZero() {
		b.idleSince = g.now()
	}
	return true
}

// stillIdle asks the VM one last time before an idle sleep stops it. When something runs, when
// it does not answer, or when the owner was active meanwhile, it ends the sleep and returns false.
func (g *Gateway) stillIdle(ctx context.Context, done chan struct{}) bool {
	idle := g.checkBusy(ctx)
	g.mu.Lock()
	defer g.mu.Unlock()
	s := g.settings()
	why := ""
	switch {
	case !idle && g.vmBusy.err != nil:
		why = "the VM does not say whether anything runs"
	case !idle:
		why = "running: " + strings.Join(g.vmBusy.reasons(), ", ")
	case g.wakeDone != nil:
		why = "the owner arrived"
	case s != nil && g.now().Sub(time.UnixMilli(g.lastActivity.Load())) < s.idle:
		why = "the owner is active"
	default:
		return true
	}
	g.log.Info("sleep: called off", "why", why)
	g.phase, g.stopDone = PhaseIdle, nil
	g.transitions++
	g.publishLocked()
	close(done)
	return false
}

// alertAwake tells the owner's phone when only leftovers have kept the VM awake for long, and
// when the VM has not said for long whether anything runs. The caller holds mu.
func (g *Gateway) alertAwake(s *settings, now time.Time, gatewayIdle time.Duration) {
	b := &g.vmBusy
	if s.ntfy == nil || g.phase != PhaseIdle || g.vm != VMRunning {
		return
	}
	after, again := awakeAlertAfter, awakeAlertAgain
	if b.last != nil && b.last.Alerts != nil {
		after = time.Duration(b.last.Alerts.AfterSecs) * time.Second
		again = time.Duration(b.last.Alerts.AgainSecs) * time.Second
	}
	page := ""
	if host := s.host.HTTP.Host; host != nil {
		page = "https://" + *host + awakePath
	}
	due := func(told time.Time) bool { return told.IsZero() || now.Sub(told) >= again }

	if !b.failedAt.IsZero() {
		if now.Sub(b.failedAt) >= g.t.BusyFailedFor && due(b.failedTold) {
			b.failedTold = now
			g.sendPush(s.ntfy, push{
				title: "devbox can't tell if anything is running", body: "It stays awake until it can. The VM may be out of memory or stuck.",
				priority: 4, tags: []string{"warning"}, click: page,
			}, false)
		}
		return // leftSince stays: what ran still runs, as far as anyone knows
	}

	// Leftovers are what keeps the VM awake when no agent is at work and the owner is away. An
	// agent that has waited for its owner for a whole idle period is one, for this and nothing else.
	var left []Program
	working := false
	if b.last != nil {
		for _, program := range b.last.Programs {
			working = working || program.working(s.idle)
			if !program.Kept {
				left = append(left, program)
			}
		}
	}
	if working || len(left) == 0 || gatewayIdle < s.idle {
		b.leftSince = time.Time{}
		return
	}
	if b.leftSince.IsZero() {
		b.leftSince = now
	}
	if after <= 0 || now.Sub(b.leftSince) < after || !due(b.leftTold) {
		return
	}
	b.leftTold = now
	const shown = 4
	var lines []string
	for _, program := range left[:min(len(left), shown)] {
		lines = append(lines, program.summary())
	}
	if more := len(left) - shown; more > 0 {
		lines = append(lines, fmt.Sprintf("and %d more", more))
	}
	what := "1 program is"
	if len(left) > 1 {
		what = fmt.Sprintf("%d programs are", len(left))
	}
	g.log.Info("sleep: leftovers keep the VM awake", "programs", strings.Join(lines, "; "))
	g.sendPush(s.ntfy, push{
		title: "devbox is still awake: " + what + " running", body: strings.Join(lines, "\n") + "\nTap to stop.",
		priority: 3, tags: []string{"bulb"}, click: page,
	}, false)
}

// summary is the program in one line of an alert.
func (p Program) summary() string {
	line := p.Name
	if p.Dir != "" {
		line += " (" + p.Dir + ")"
	}
	if p.Agent && p.QuietSecs != nil {
		return line + ", waiting for you for " + ago(*p.QuietSecs)
	}
	return line + ", running for " + ago(p.AgeSecs)
}

// ago is a time in seconds as people say it.
func ago(secs int64) string {
	switch {
	case secs < 60:
		return fmt.Sprintf("%d s", secs)
	case secs < 3600:
		return fmt.Sprintf("%d min", secs/60)
	case secs%3600 < 60:
		return fmt.Sprintf("%d h", secs/3600)
	}
	return fmt.Sprintf("%d h %d min", secs/3600, secs%3600/60)
}
