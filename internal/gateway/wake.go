package gateway

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net/http"
	"time"

	"github.com/prabhask5/devbox/internal/incus"
)

const wakeLogKept = 30 // lines of the wake log sent to clients

// wakeRun is one wake of the VM, in progress or finished. Guarded by Gateway.mu.
type wakeRun struct {
	id          string
	kind        WakeKind
	reason      string
	requestedAt time.Time
	current     *WakePhaseID
	phases      map[WakePhaseID]*PhaseTiming
	done        bool
	err         string
	eta         WakeEstimate
	log         []string
	sync        *SyncState
	fellBack    bool // the restore failed and the VM was booted fresh instead
}

func (w *wakeRun) finished(id WakePhaseID) bool {
	timing := w.phases[id]
	return timing != nil && timing.End != nil
}

var closedChan = func() chan struct{} {
	c := make(chan struct{})
	close(c)
	return c
}()

// RequestWake starts waking the VM unless it is awake or a wake is already running, and
// returns a channel that is closed when the wake ends (at once if there was nothing to do, as
// when the gateway is not configured). A wake requested while the VM is being stopped waits
// for the stop, then starts.
func (g *Gateway) RequestWake(reason string) <-chan struct{} {
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.wakeDone != nil {
		return g.wakeDone
	}
	if g.settings() == nil || g.vm == VMRunning && g.phase == PhaseIdle && !g.codeOKAt.IsZero() {
		return closedChan
	}
	done := make(chan struct{})
	g.wakeDone = done
	stopping := g.stopDone
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		if stopping != nil {
			<-stopping
		}
		g.runWake(reason) // which lets go of wakeDone as it publishes the wake's end
		close(done)
	}()
	return done
}

// errSkipped ends a phase the wake goes on without.
var errSkipped = errors.New("skipped")

func (g *Gateway) runWake(reason string) {
	ctx := context.Background()
	id := make([]byte, 8)
	_, _ = rand.Read(id)
	w := &wakeRun{id: hex.EncodeToString(id), reason: reason, requestedAt: g.now(), phases: map[WakePhaseID]*PhaseTiming{}, kind: WakeAttach}
	note := func(line string) {
		g.log.Info("wake: " + line)
		g.update(func() { w.log = append(w.log, line) })
	}
	g.markActivity()
	g.update(func() {
		g.wake, g.phase = w, PhaseWaking
		g.transitions++
		w.eta = estimate(g.history, w.kind)
	})

	err := g.wakeSteps(ctx, w, note)
	g.markActivity()
	g.update(func() {
		w.current = nil
		g.phase = PhaseIdle
		// In the same step as the phase: whoever reads "idle" may ask for a sleep at once, and a
		// sleep asked for while a wake still holds this is dropped.
		g.wakeDone = nil
		g.transitions++
		if err != nil {
			w.err = err.Error()
			return
		}
		w.done = true
		if w.kind == WakeAttach || w.fellBack {
			return // not a measurement of a normal wake
		}
		record := wakeRecord{Kind: w.kind, At: w.requestedAt.UnixMilli(), Total: g.now().Sub(w.requestedAt).Milliseconds(), Phases: map[WakePhaseID]int{}}
		for _, phase := range phaseOrder {
			if timing := w.phases[phase]; timing != nil && timing.End != nil && (timing.Skipped == nil || !*timing.Skipped) {
				record.Phases[phase] = *timing.End - timing.Start
			}
		}
		g.history = append(g.history, record)
		if len(g.history) > historyKept {
			g.history = g.history[len(g.history)-historyKept:]
		}
		g.writeState(historyFile, g.history)
	})
	g.requestPoll()
	if err != nil {
		g.log.Warn("wake failed", "error", err)
		return
	}
	note(fmt.Sprintf("Ready in %.1fs", g.now().Sub(w.requestedAt).Seconds()))
}

func (g *Gateway) wakeSteps(ctx context.Context, w *wakeRun, note func(string)) error {
	s := g.settings()
	if s == nil {
		return errors.New(problemNotConfigured)
	}
	g.mu.Lock()
	client := g.incusClient(s)
	g.mu.Unlock()

	// phase runs one step and records its timing. A step that returns errSkipped is marked
	// skipped and the wake goes on.
	phase := func(id WakePhaseID, step func() error) error {
		g.update(func() {
			w.current = &id
			w.phases[id] = &PhaseTiming{Start: int(g.now().UnixMilli())}
		})
		err := step()
		g.update(func() {
			end := int(g.now().UnixMilli())
			w.phases[id].End = &end
			if errors.Is(err, errSkipped) {
				skipped := true
				w.phases[id].Skipped = &skipped
			}
		})
		if errors.Is(err, errSkipped) {
			return nil
		}
		return err
	}

	instance, err := client.Get(ctx)
	if err != nil {
		g.update(func() { g.incusErr = err.Error() })
		return fmt.Errorf("can't reach Incus: %w", err)
	}
	g.update(func() {
		g.incusOKAt, g.incusErr = g.now(), ""
		switch {
		case instance.Status == "Running":
			w.kind = WakeAttach
		case instance.Stateful:
			w.kind = WakeRestore
		default:
			w.kind = WakeCold
		}
		w.eta = estimate(g.history, w.kind)
	})
	note(map[WakeKind]string{
		WakeRestore: "Restoring the VM from its saved memory",
		WakeCold:    "Booting the VM",
		WakeAttach:  "VM already running",
	}[w.kind])

	if err := phase(StepStart, func() error {
		if w.kind == WakeAttach {
			g.update(func() { g.setRunning() })
			return errSkipped
		}
		err := client.Start(ctx, w.kind == WakeRestore)
		if err != nil && w.kind == WakeRestore && incus.IsKind(err, incus.API) {
			// A broken saved state must never lock the owner out: boot fresh instead.
			note(fmt.Sprintf("Restore failed (%v); booting fresh instead", err))
			g.update(func() {
				w.kind, w.fellBack = WakeCold, true
				w.eta = estimate(g.history, w.kind)
			})
			err = client.Start(ctx, false)
		}
		if err != nil {
			return err
		}
		g.update(func() { g.setRunning() })
		return nil
	}); err != nil {
		return err
	}
	note("VM is running")

	if err := phase(StepCode, func() error {
		if !g.waitFor(ctx, g.t.CodeTimeout, g.t.Probe, func() bool { return g.codeHealthy(ctx, s) }) {
			return fmt.Errorf("code-server did not come up within %s", g.t.CodeTimeout)
		}
		g.update(func() { g.codeOKAt = g.now() })
		return nil
	}); err != nil {
		return err
	}
	note("code-server is up")

	// The repo sync of a wake is `devbox wake` in the VM, which the gateway does not run yet.
	_ = phase(StepSync, func() error { return errSkipped })
	return nil
}

// setRunning records that the VM is up. The caller holds mu.
func (g *Gateway) setRunning() {
	g.vm, g.vmStatus = VMRunning, "Running"
	if g.upSince.IsZero() {
		g.upSince = g.now()
	}
}

// waitFor calls ready every interval until it returns true or timeout passes.
func (g *Gateway) waitFor(ctx context.Context, timeout, interval time.Duration, ready func() bool) bool {
	deadline := time.Now().Add(timeout)
	for {
		if ready() {
			return true
		}
		if time.Now().After(deadline) {
			return false
		}
		select {
		case <-ctx.Done():
			return false
		case <-time.After(interval):
		}
	}
}

// codeHealthy reports whether code-server answers its health check.
func (g *Gateway) codeHealthy(ctx context.Context, s *settings) bool {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, s.code.String()+"/healthz", nil)
	if err != nil {
		return false
	}
	resp, err := g.probes.Do(req)
	if err != nil {
		return false
	}
	defer resp.Body.Close()                                      //nolint:errcheck // a probe
	_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 1<<20)) // so the connection is reused
	return resp.StatusCode == http.StatusOK
}
