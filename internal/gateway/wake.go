package gateway

import (
	"bytes"
	"cmp"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"maps"
	"net/http"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/incus"
)

const wakeLogKept = 30 // lines of the wake log sent to clients

// wakeRun is one wake of the VM, in progress or finished. Guarded by Gateway.mu.
type wakeRun struct {
	id          string
	kind        WakeKind
	reason      string
	cause       string // what began it, for people
	requestedAt time.Time
	current     *WakePhaseID
	phases      map[WakePhaseID]*PhaseTiming
	done        bool
	err         string
	eta         WakeEstimate
	log         []string
	sync        *SyncState
	syncJoined  bool               // the sync was already running: its results come alone, without a begin each
	known       bool               // Incus said what kind of wake it is, which the estimate depends on
	fellBack    bool               // the restore failed and the VM was booted fresh instead
	names       []string           // the repositories of its sync, in their order
	parts       map[string]float64 // of each that is begun: how far its fetch is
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
// for the stop, then starts. One requested during the maintenance before a sleep calls the
// sleep off and waits for the maintenance, which is never interrupted.
//
// by says for people what began it ("You, on Mac"): the history, the journal, `devbox status` and
// DevRex show its cause. By its name the other devices are told of the wake; without one nobody
// is, for a wake that only follows what the user does.
func (g *Gateway) RequestWake(reason string, by api.By) <-chan struct{} {
	g.mu.Lock()
	defer g.mu.Unlock()
	cause := by.Cause
	if g.wakeDone != nil {
		g.wakers = append(g.wakers, by.Knows()) // several may ask for one wake
		return g.wakeDone
	}
	// Before its save a sleep is called off at once, maintenance included; during the save, the
	// wake that follows it is what every surface says from now.
	if g.callOff("a wake was asked for: " + cause) {
		return closedChan
	}
	if g.sleeping != nil && g.sleeping.Step == "saving" {
		g.wantedBack.CompareAndSwap(nil, &cause)
		g.publishLocked()
	}
	if g.settings() == nil || g.vm == VMRunning && g.phase == PhaseIdle && !g.codeOKAt.IsZero() {
		return closedChan
	}
	done := make(chan struct{})
	g.wakeDone, g.wakers = done, []string{by.Knows()}
	stopping, maintaining := g.stopDone, g.maintainDone
	if maintaining != nil {
		stopping = nil // the sleep sees this wake and does not stop the VM
	}
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		if stopping != nil {
			<-stopping
		}
		g.runWake(reason, by, maintaining) // which lets go of wakeDone as it publishes the wake's end
		close(done)
	}()
	return done
}

// errSkipped ends a phase the wake goes on without.
var errSkipped = errors.New("skipped")

func (g *Gateway) runWake(reason string, by api.By, maintaining <-chan struct{}) {
	ctx, cause := context.Background(), by.Cause
	id := make([]byte, 8)
	_, _ = rand.Read(id)
	w := &wakeRun{id: hex.EncodeToString(id), reason: reason, cause: cause, requestedAt: g.now(), phases: map[WakePhaseID]*PhaseTiming{}, kind: WakeAttach}
	note := func(line string) {
		g.log.Info("wake: " + line)
		g.update(func() { w.log = append(w.log, line) })
	}
	g.markActivity(ActivityWake, "a wake: "+cause)
	g.update(func() {
		g.decide(DecisionWake, "waking: "+cause)
		g.wokeBy = cause
		g.wake, g.phase = w, PhaseWaking
		g.transitions++
		w.eta = estimate(g.history, w.kind)
	})

	err := g.wakeSteps(ctx, w, note, maintaining)
	g.markActivity(ActivityWake, "a wake: "+cause)
	g.update(func() {
		w.current = nil
		g.phase = PhaseIdle
		// In the same step as the phase: whoever reads "idle" may ask for a sleep at once, and a
		// sleep asked for while a wake still holds this is dropped.
		g.wakeDone = nil
		g.transitions++
		if err != nil {
			g.decide(DecisionWake, "the wake failed: "+err.Error())
		} else {
			g.decide(DecisionWake, "awake: "+cause)
			took := g.now().Sub(w.requestedAt)
			g.notePower("woke", "Woke in "+strconv.Itoa(wholeSecs(took))+" s", cause)
			if by.Name != "" && w.kind != WakeAttach {
				g.tellAwake("Woken by "+by.Name+" in "+said(took)+".", g.wakers)
			} else {
				g.tellNothing() // it is not asleep, whatever waits to say so
			}
		}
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
	if w.kind == WakeRestore && !w.fellBack {
		// The shells that were told of the save are there again, with that line still on them.
		g.mu.Lock()
		var slept time.Time
		if g.lastStop != nil {
			slept = time.UnixMilli(int64(g.lastStop.At))
		}
		g.mu.Unlock()
		g.tellTerminalsLater(awakeAgainText(slept, g.now()), "")
	}
	note(fmt.Sprintf("Ready in %.1fs", g.now().Sub(w.requestedAt).Seconds()))
}

func (g *Gateway) wakeSteps(ctx context.Context, w *wakeRun, note func(string), maintaining <-chan struct{}) error {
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

	if maintaining != nil {
		note("Waiting for the devbox's maintenance to finish")
		_ = phase(StepMaintenance, func() error {
			<-maintaining
			return nil
		})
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
		w.eta, w.known = estimate(g.history, w.kind), true
	})
	note(map[WakeKind]string{
		WakeRestore: "Restoring the devbox from its saved memory",
		WakeCold:    "Booting the devbox",
		WakeAttach:  "The devbox is already running",
	}[w.kind])

	if err := phase(StepStart, func() error {
		if w.kind == WakeAttach {
			g.update(func() { g.setRunning() })
			return errSkipped
		}
		begun := func() { g.stepBegins(w, StepMemory) }
		err := client.Start(ctx, w.kind == WakeRestore, begun)
		if err != nil && w.kind == WakeRestore && incus.IsKind(err, incus.API) {
			// A broken saved state must never lock the user out: boot fresh instead.
			note(fmt.Sprintf("Restore failed (%v); booting fresh instead", err))
			g.update(func() {
				w.kind, w.fellBack = WakeCold, true
				w.eta = estimate(g.history, w.kind)
			})
			err = client.Start(ctx, false, begun)
		}
		if err != nil {
			return err
		}
		g.update(func() { g.setRunning() })
		if w.kind == WakeRestore {
			g.setClock(ctx, note)
		}
		g.stepEnds(w, StepMemory)
		return nil
	}); err != nil {
		return err
	}
	note("The devbox is running")

	// Rex before code-server: DevRex's terminals wait for nothing else.
	rexErr := phase(StepRex, func() error {
		if g.waitFor(ctx, g.t.RexTimeout, g.t.Probe, func() bool { return g.rexAnswers(ctx) }) {
			return nil
		}
		return errSkipped
	})
	if rexErr == nil && w.finished(StepRex) && !g.skipped(w, StepRex) {
		note("Rex is up")
	} else {
		note(fmt.Sprintf("Rex did not answer within %s; going on without it", g.t.RexTimeout))
	}

	if g.api != nil && g.devHost.Load() != nil {
		_ = phase(StepDevrexd, func() error {
			var err error
			if g.waitFor(ctx, g.t.RexTimeout, g.t.Probe, func() bool {
				err = g.bringDevrexd(ctx)
				return err == nil && g.devrexdAnswers(ctx)
			}) {
				return nil
			}
			g.log.Warn("wake: devrexd does not answer", "error", err)
			return errSkipped
		})
	}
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
	g.operations.Go(func() { g.signInEarly(ctx, s) })

	_ = phase(StepSync, func() error {
		if w.kind == WakeAttach {
			return errSkipped // it was running: nothing to catch up on
		}
		g.bringRelease(ctx, s, note)
		return g.syncOnWake(w, s, note)
	})
	return nil
}

// stepBegins and stepEnds time a step that is part of another.
func (g *Gateway) stepBegins(w *wakeRun, id WakePhaseID) {
	g.update(func() { w.phases[id] = &PhaseTiming{Start: int(g.now().UnixMilli())} })
}

func (g *Gateway) stepEnds(w *wakeRun, id WakePhaseID) {
	g.update(func() {
		if timing := w.phases[id]; timing != nil {
			end := int(g.now().UnixMilli())
			timing.End = &end
		}
	})
}

// setClock steps the VM's clock to the host's, the first thing after a wake from saved memory,
// before Rex, code-server or the sync go on: a restored VM goes on from the time it went to
// sleep at until NTP catches up, minutes later.
// A failure is said in the wake's log and in the health, never passed over.
func (g *Gateway) setClock(ctx context.Context, note func(string)) {
	var err error
	set := g.waitFor(ctx, g.t.RexTimeout, g.t.Probe, func() bool {
		err = g.runInVM(ctx, vmSetClock(g.now()), nil)
		return err == nil
	})
	g.update(func() {
		if set {
			g.clockErr = ""
		} else {
			if err == nil {
				err = ctx.Err()
			}
			g.clockErr, g.clockErrAt = fmt.Sprint(err), g.now()
		}
	})
	if set {
		note("Set the devbox's clock to the server's")
	} else {
		note("The devbox's clock could not be set: " + fmt.Sprint(err))
		g.log.Warn("wake: the devbox's clock could not be set", "error", err)
	}
}

// skipped reports whether a step of the wake was skipped.
func (g *Gateway) skipped(w *wakeRun, id WakePhaseID) bool {
	g.mu.Lock()
	defer g.mu.Unlock()
	timing := w.phases[id]
	return timing != nil && timing.Skipped != nil && *timing.Skipped
}

// rexAnswers reports whether the user's Rex server in the VM answers.
func (g *Gateway) rexAnswers(ctx context.Context) bool {
	probe, cancel := context.WithTimeout(ctx, 4*g.t.ProbeTimeout)
	defer cancel()
	return g.runInVM(probe, vmRex, nil) == nil
}

// bringRelease gives a VM that slept through `devbox update` the devbox of the host's release,
// before `devbox wake` runs: `up` could not, without waking it. A VM that has it already is
// asked one quick question; one that does not gets the binary over the gateway's own SSH
// connection. A failure is logged, and the wake goes on with the devbox the VM has.
func (g *Gateway) bringRelease(ctx context.Context, s *settings, note func(string)) {
	if s.host.VM.Devbox == nil {
		return
	}
	binary := *s.host.VM.Devbox
	tag := filepath.Base(filepath.Dir(binary))
	if filepath.Base(binary) != "devbox" || !releaseName.MatchString(tag) {
		g.log.Warn("wake: vm.devbox is not a release's devbox", "path", binary)
		return
	}
	data, err := g.fs.ReadFile(binary)
	if err != nil {
		g.log.Warn("wake: the release for the devbox can't be read", "error", err)
		return
	}
	sum := sha256.Sum256(data)
	want := hex.EncodeToString(sum[:])
	// What the VM has under the release's name, by its checksum: the same file, another, or none.
	var was string
	err = g.runInVM(ctx, vmHasRelease(tag, want), func(line []byte) { was = strings.TrimSpace(string(line)) })
	if err == nil {
		return
	}
	var failed *vmError
	wrong := errors.As(err, &failed) && failed.code == vmWrongRelease
	if wrong {
		note("Replacing devbox " + tag + " in the devbox: the file there was not that release's")
	} else {
		note("Bringing devbox " + tag + " into the devbox")
	}
	if err := g.runInVMWith(ctx, vmInstallRelease(tag), bytes.NewReader(data), nil); err != nil {
		g.log.Warn("wake: devbox could not be brought into the devbox", "release", tag, "error", err)
		return
	}
	if wrong {
		g.log.Warn("wake: devbox in the devbox was not its release's file, and was replaced", "release", tag, "was", was, "now", want)
		return
	}
	g.log.Info("wake: brought devbox into the devbox", "release", tag)
}

// syncOnWake runs `devbox wake` in the VM, which sets the clock and syncs the repositories,
// and shows its progress. The repositories are synced side by side, so when the others are done and
// nothing more comes for a while, one is slow: the wake goes on without it, as it does after
// sync_wait. The sync is not interrupted (a sync stopped half-way could leave a repository in the
// middle of a merge).
func (g *Gateway) syncOnWake(w *wakeRun, s *settings, note func(string)) error {
	g.update(func() {
		reason := "wake (" + string(w.kind) + ")"
		w.sync = &SyncState{State: "running", Reason: &reason, Results: []SyncResult{}}
	})
	finished, done := make(chan error, 1), make(chan struct{}, 1)
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		finished <- g.runInVM(context.Background(), vmWake(g.now()), func(data []byte) {
			line, err := ParseWakeLine(data)
			if err != nil {
				g.log.Warn("wake: unexpected line from devbox wake", "error", err)
				return
			}
			var said string
			g.update(func() { said = g.applyWakeLine(w, line) })
			if said != "" {
				note(said)
			}
			if line.Type == "repo" {
				select {
				case done <- struct{}{}:
				default:
				}
			}
		})
	}()
	whole := time.After(s.syncWait)
	var slow <-chan time.Time
	for {
		select {
		case err := <-finished:
			if err != nil {
				g.update(func() {
					w.sync.State = "done"
					now := int(g.now().UnixMilli())
					w.sync.FinishedAt = &now
				})
				note("The sync did not run: " + err.Error())
				return errSkipped
			}
			return nil
		case <-done:
			slow = time.After(g.t.SyncQuiet)
		case <-slow:
			g.mu.Lock()
			under := strings.Join(w.underWay(), ", ")
			g.mu.Unlock()
			if under == "" {
				slow = nil // every repository is done: what is left is the sync's own end
				continue
			}
			note("The sync goes on with " + under + "; the devbox is ready")
			return errSkipped
		case <-whole:
			note(fmt.Sprintf("The sync goes on after %s; the devbox is ready", s.syncWait))
			return errSkipped
		}
	}
}

// underWay is the repositories whose sync is begun and not done, in their order. The caller holds
// Gateway.mu.
func (w *wakeRun) underWay() []string {
	left := maps.Clone(w.parts)
	for _, r := range w.sync.Results {
		delete(left, r.Name)
	}
	names := slices.Collect(maps.Keys(left))
	slices.SortFunc(names, func(a, b string) int {
		return cmp.Or(slices.Index(w.names, a)-slices.Index(w.names, b), strings.Compare(a, b))
	})
	return names
}

// applyWakeLine shows one line of `devbox wake --json`, and returns what to say about it in
// the wake log. The caller holds mu.
func (g *Gateway) applyWakeLine(w *wakeRun, line *WakeLine) string {
	sync, now := w.sync, int(g.now().UnixMilli())
	switch line.Type {
	case "clock":
		if line.Fixed && line.DriftMs != nil {
			return fmt.Sprintf("Set the devbox's clock, which was %.1fs off", float64(*line.DriftMs)/1000)
		} else if line.Error != "" {
			return "The devbox's clock could not be set: " + line.Error
		}
	case "joined":
		reason := "a sync that was already running"
		sync.Reason = &reason
		w.syncJoined = true
	case "start":
		sync.Total, sync.StartedAt = line.Total, &now
		w.names, w.parts = line.Names, map[string]float64{}
	case "progress":
		if w.parts != nil {
			w.parts[line.Name] = min(1, max(0, line.Part))
		}
	case "begin":
		name := line.Name
		sync.Current = &name
		if w.parts == nil {
			w.parts = map[string]float64{}
		}
		w.parts[name] = 0
	case "repo":
		sync.Results = append(sync.Results, SyncResult{Name: line.Name, Status: line.Status, Detail: line.Detail, Commits: line.Commits})
		// Only the repositories count, as `devbox sync` counts them: what GitHub said of its list
		// is a result too, and counting it says "14 of 14" while the last one is still synced. A
		// repository's result follows its begin; a sync that was joined gives its results alone.
		if _, begun := w.parts[line.Name]; w.syncJoined || begun {
			sync.Done++
			sync.Total = max(sync.Total, sync.Done)
		}
		if sync.Current != nil && *sync.Current == line.Name {
			sync.Current = nil
			if left := w.underWay(); len(left) > 0 {
				sync.Current = &left[0]
			}
		}
	case "done":
		sync.State, sync.Current, sync.FinishedAt = "done", nil, &now
	}
	return ""
}

// setRunning records that the VM is up. The caller holds mu.
func (g *Gateway) setRunning() {
	g.vm, g.vmStatus = VMRunning, "Running"
	if g.upSince.IsZero() {
		g.upSince = g.now()
		if s := g.settings(); s != nil {
			g.sayLonger(s)
		}
	}
}

// catchUp is what a wake does last, for a VM that somebody else started (`devbox update`, `devbox
// up`, `incus start`): no wake of the gateway's follows, and who comes next finds it running. Its
// clock is set, and its repositories are synced.
func (g *Gateway) catchUp() {
	ctx := context.Background()
	note := func(line string) { g.log.Info("started outside the gateway: " + line) }
	g.setClock(ctx, note)
	err := g.runInVM(ctx, vmWake(g.now()), func(data []byte) {
		if _, err := ParseWakeLine(data); err != nil {
			g.log.Warn("started outside the gateway: unexpected line from devbox wake", "error", err)
		}
	})
	if err != nil {
		note("the sync did not run: " + err.Error())
		return
	}
	note("synced")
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
