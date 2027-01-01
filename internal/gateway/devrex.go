package gateway

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/config"
	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/store"
)

// What DevRex's API (internal/api) needs of the gateway: how devbox stands, a person's own
// presses, and the way to devrexd in the VM.

// databaseFile is DevRex's part of the gateway's state: who may come in, schedules, events.
const databaseFile = "gateway.db"

// startAPI opens the database and makes the API. Without it the gateway goes on serving the
// editor.
func (g *Gateway) startAPI() {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	db, err := store.Open(ctx, filepath.Join(g.opt.StateDir, databaseFile), api.Schema)
	if err != nil {
		g.log.Error("DevRex is off: its database cannot be opened", "error", err)
		return
	}
	made, err := api.New(ctx, api.Options{DB: db, Clock: g.clock, Log: g.log, Devbox: (*devbox)(g), Version: g.opt.Version, Timings: g.t.API, Web: g.opt.Web, Relays: g.opt.Relays,
		Health: http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { g.serveHealth(w) })})
	if err != nil {
		g.log.Error("DevRex is off: its database cannot be read", "error", err)
		_ = db.Close()
		return
	}
	g.api = made
	close(g.apiReady)
}

// apiLoop runs the API, and tells it when how devbox stands changes.
func (g *Gateway) apiLoop(ctx context.Context) {
	select {
	case <-ctx.Done():
		return
	case <-g.apiReady:
	}
	changes := make(chan struct{}, 1)
	g.mu.Lock()
	g.subs[changes] = struct{}{}
	g.mu.Unlock()
	defer func() {
		g.mu.Lock()
		delete(g.subs, changes)
		g.mu.Unlock()
	}()
	var running sync.WaitGroup
	running.Go(func() { g.api.Run(ctx) })
	g.api.PowerChanged()
	// While its memory is saved, how much is there is said each second.
	tick := time.NewTicker(time.Second)
	defer tick.Stop()
	var bringing atomic.Bool
	bring := func() {
		if !bringing.Swap(true) {
			running.Go(func() { defer bringing.Store(false); g.keepDevrexd(ctx) })
		}
	}
	bring()
	for {
		select {
		case <-ctx.Done():
			running.Wait()
			return
		case <-changes:
			g.api.PowerChanged()
		case <-tick.C:
			if v := g.view.Load(); v.saving {
				g.watchSave(ctx)
				g.api.PowerChanged()
			}
			bring()
		}
	}
}

// watchSave measures what the save under way has written.
func (g *Gateway) watchSave(ctx context.Context) {
	s := g.settings()
	if s == nil || s.host.Sleep.Mode != config.SleepStateful {
		return
	}
	g.mu.Lock()
	client, name, before := g.incusClient(s), g.pool.name, g.pool.space.Used
	g.mu.Unlock()
	if name == "" {
		return
	}
	found, err := client.Pool(ctx, name)
	if err != nil || found.Used <= before {
		return
	}
	g.mu.Lock()
	g.savedNow = found.Used - before
	g.mu.Unlock()
}

// linkFiles hold the hash of a one-time link's key, and until when it holds: `devbox passcode` writes
// the first in the config directory, and an embedder that has not taken it over yet the second.
var linkFiles = []string{"passcode.json", "passkey.json"}

// PasscodeLink is passcode.json.
type PasscodeLink struct {
	V     int    `json:"v"`
	Hash  string `json:"hash"`  // SHA-256 of the key, in hex
	Until int64  `json:"until"` // Unix ms
}

func (g *Gateway) readLinks() {
	if g.api == nil {
		return
	}
	for _, name := range linkFiles {
		data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, name))
		if err != nil || string(data) == g.linksRead[name] {
			continue
		}
		var link PasscodeLink
		if json.Unmarshal(data, &link) != nil || link.V != 1 || len(link.Hash) != 64 {
			continue
		}
		if until := time.UnixMilli(link.Until); until.After(g.now()) {
			ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			err := g.api.AddLink(ctx, link.Hash, until)
			cancel()
			if err != nil {
				g.log.Warn("the link of `devbox passcode` was not taken", "error", err)
				continue
			}
			g.log.Info("a one-time link of `devbox passcode` was taken")
		}
		g.linksRead[name] = string(data)
	}
}

// The gateway as the API sees it.
type devbox Gateway

func (d *devbox) Wake(by api.By) { (*Gateway)(d).RequestWake("app", by) }

func (d *devbox) Active(detail string) { (*Gateway)(d).markActivity(ActivityDevRex, detail) }

func (d *devbox) Stay(cause string) {
	g := (*Gateway)(d)
	if g.warning.Load() != nil || g.sleepBegan.Load() != 0 {
		g.markActivity(ActivityDevRex, cause)
	}
}

// StayFrom is a tap on the notification of the idle sleep that was announced for sleeps: it calls
// that sleep off while it still can be. All of it is one step, so that a tap that comes as the
// save begins is not the activity that wakes devbox after it.
func (d *devbox) StayFrom(cause string, sleeps int64) bool {
	g := (*Gateway)(d)
	g.mu.Lock()
	defer g.mu.Unlock()
	if w := g.warning.Load(); w != nil && w.SleepsAt == sleeps {
		g.keepAwake(cause)
		return true
	}
	return g.sleeping != nil && g.sleepsFor == sleeps && g.callOff(cause)
}

// Sleep is Put to sleep on the page, which named what runs and asked.
func (d *devbox) Sleep(by api.By) error {
	g := (*Gateway)(d)
	if v := g.view.Load(); !v.running || v.phase != PhaseIdle {
		return errors.New("devbox is not awake, or is on its way already")
	}
	g.mu.Lock()
	blocked, why := g.pool.blocked(), g.pool.problem()
	g.mu.Unlock()
	if blocked {
		return errors.New("There is no room on the server's disk for its memory: " + why)
	}
	g.sleep("put to sleep by you", &by, true, true)
	return nil
}

func (d *devbox) Power() devapi.Power {
	g := (*Gateway)(d)
	g.mu.Lock()
	defer g.mu.Unlock()
	p := devapi.Power{State: StateAwake}
	if s := g.settings(); s != nil && s.host.Sleep.Mode != config.SleepOff {
		p.After = s.idle.Milliseconds()
	}
	switch {
	case g.phase == PhaseWaking || g.wake != nil && g.wake.err != "" && g.vm != VMRunning:
		p.State, p.Since, p.Wake = StateWaking, g.wake.requestedAt.UnixMilli(), g.wakeNow(g.wake)
	case g.sleeping != nil && !g.offCalled:
		p.State, p.Since, p.Down = "stopping", g.sleeping.Began, g.downNow()
	case g.vm == VMRunning:
		if !g.upSince.IsZero() {
			p.Since = g.upSince.UnixMilli()
		}
		if w := g.warning.Load(); w != nil {
			p.Sleeps = w.SleepsAt
		}
	case g.vm == VMStopped:
		if p.State = StateStopped; g.vmStateful {
			p.State = StateAsleep
		}
		if g.lastStop != nil {
			p.Since, p.Why = int64(g.lastStop.At), whySlept(g.lastStop)
		}
	default:
		p.State = "unknown"
	}
	return p
}

func whySlept(last *LastStop) string {
	if last.By != "" {
		return "because you asked"
	}
	return "with nothing running"
}

// devrexPhases are the five phases of a wake as DevRex shows them, each with the steps it is.
var devrexPhases = [][]WakePhaseID{{StepStart}, {StepMemory}, {StepRex}, {StepDevrexd, StepCode}, {StepSync}}

// wakeNow is a wake in DevRex's phases. The caller holds mu.
func (g *Gateway) wakeNow(w *wakeRun) *devapi.Wake {
	kind := w.kind
	if !w.known {
		if kind = WakeCold; g.vmStateful {
			kind = WakeRestore
		}
	}
	usual := g.usual(kind)
	out := &devapi.Wake{Began: w.requestedAt.UnixMilli(), Took: []int64{}, Each: usual, Repos: g.reposNow(w)}
	for _, ms := range usual {
		out.Usual += ms
	}
	now := g.now().UnixMilli()
	for i := range devrexPhases {
		began, ended := phaseSpan(w, i)
		if ended != 0 {
			out.Took = append(out.Took, ended-began)
			out.Phase = i + 1
			continue
		}
		out.Phase = i
		if began != 0 && usual[i] > 0 {
			out.Part = min(0.96, float64(now-began)/float64(usual[i]))
		}
		break
	}
	if n := len(out.Repos); out.Phase == 4 && n > 0 {
		done := 0.0
		for _, r := range out.Repos {
			done += r.Part
		}
		out.Part = done / float64(n)
	}
	if w.err != "" {
		out.Error, out.Detail = wakeFailure(w, out.Phase), strings.Join(append(w.log[max(0, len(w.log)-wakeLogKept):len(w.log):len(w.log)], w.err), "\n")
	}
	return out
}

// phaseSpan is when one of DevRex's phases began and ended (Unix ms), 0 for not yet.
func phaseSpan(w *wakeRun, i int) (began, ended int64) {
	steps := devrexPhases[i]
	if first := w.phases[steps[0]]; first != nil {
		began = int64(first.Start)
	} else if len(steps) > 1 && w.phases[steps[len(steps)-1]] != nil {
		began = int64(w.phases[steps[len(steps)-1]].Start)
	}
	if last := w.phases[steps[len(steps)-1]]; last != nil && last.End != nil {
		ended = int64(*last.End)
	}
	// The VM is waking until Incus took the start on; a VM that ran already has neither.
	if i == 0 {
		if memory := w.phases[StepMemory]; memory != nil {
			ended = int64(memory.Start)
		} else if start := w.phases[StepStart]; start == nil || start.Skipped == nil {
			ended = 0
		}
	}
	if start := w.phases[StepStart]; i == 1 && w.phases[StepMemory] == nil && start != nil && start.Skipped != nil {
		began, ended = int64(*start.End), int64(*start.End)
	}
	return began, ended
}

// usual is what each of DevRex's phases takes, by the last wakes of a kind.
func (g *Gateway) usual(kind WakeKind) []int64 {
	whole := estimate(g.history, kind).Phases
	each := map[WakePhaseID][]int{}
	for i := len(g.history) - 1; i >= 0; i-- {
		if r := g.history[i]; r.Kind == kind {
			for _, id := range []WakePhaseID{StepMemory, StepDevrexd} {
				if ms, ok := r.Phases[id]; ok && len(each[id]) < historySampled {
					each[id] = append(each[id], ms)
				}
			}
		}
	}
	memory, devrexd := max(0, whole.Start-300), 500
	if seen := each[StepMemory]; len(seen) > 0 {
		memory = min(whole.Start, median(seen))
	}
	if seen := each[StepDevrexd]; len(seen) > 0 {
		devrexd = median(seen)
	}
	return []int64{int64(whole.Start - memory), int64(memory), int64(whole.Rex), int64(devrexd + whole.Code), int64(whole.Sync)}
}

// reposNow is the sync of a wake, one repository after another. The caller holds mu.
func (g *Gateway) reposNow(w *wakeRun) []devapi.RepoSync {
	repos := []devapi.RepoSync{}
	if w.sync == nil {
		return repos
	}
	done := map[string]SyncResult{}
	for _, r := range w.sync.Results {
		done[r.Name] = r
	}
	ended := func(r SyncResult) devapi.RepoSync {
		state := "ok"
		if r.Status == "conflict" || r.Status == "error" {
			state = "fail"
		}
		return devapi.RepoSync{Name: r.Name, State: state, Part: 1, Commits: r.Commits}
	}
	// Each keeps its place from the first moment on, whichever is done first.
	for _, name := range w.names {
		r := devapi.RepoSync{Name: name, State: "wait"}
		if result, ok := done[name]; ok {
			r = ended(result)
		} else if part, begun := w.parts[name]; begun {
			r.State, r.Part = "get", part
		}
		repos = append(repos, r)
	}
	for _, r := range w.sync.Results {
		if !slices.Contains(w.names, r.Name) {
			repos = append(repos, ended(r))
		}
	}
	return repos
}

// wakeFailure says why a wake failed, for a person.
func wakeFailure(w *wakeRun, phase int) string {
	lower := strings.ToLower(w.err)
	switch {
	case strings.Contains(lower, "no space left") || strings.Contains(lower, "not enough space"):
		return "Restoring its memory failed: not enough room on the server's disk. Nothing was lost."
	case strings.Contains(lower, "can't reach incus"):
		return "Incus, which runs devbox, does not answer on the server. Nothing was lost."
	case phase <= 1:
		return "Incus could not start devbox. Nothing was lost."
	case strings.Contains(lower, "code-server"):
		return "devbox runs, but its editor did not come up in time. Nothing was lost."
	}
	return "devbox runs, but not everything in it answered in time. Nothing was lost."
}

// downNow is the sleep under way. The caller holds mu.
func (g *Gateway) downNow() *devapi.Down {
	p := g.sleeping
	down := &devapi.Down{Total: int64(g.wroteLast()), Usual: int64(p.ExpectMs), Again: g.wantedBack.Load() != nil} //nolint:gosec // sizes of disks
	if down.Total == 0 {
		down.Total = int64(g.pool.memory) //nolint:gosec // as above
	}
	took := g.now().UnixMilli() - p.StepBegan
	if p.Step != "saving" {
		down.Left = int64(p.ExpectMs)
		return down
	}
	down.Phase = 1
	if p.StepBegan-p.Began > 1000 {
		down.Upkeep = p.StepBegan - p.Began
	}
	down.Left = max(1000, g.saveLeft().Milliseconds())
	down.Part = min(0.97, float64(took)/float64(max(took+down.Left, 1)))
	if g.savedNow > 0 {
		// What is really there now; a save may turn out larger than the last one.
		down.Saved = int64(g.savedNow) //nolint:gosec // as above
		down.Total = max(down.Total, down.Saved)
	} else {
		down.Saved = int64(down.Part * float64(down.Total))
	}
	return down
}

// Log is every sleep and wake of the last 30 days, from the decisions that are kept.
func (d *devbox) Log() []devapi.PowerNote {
	g := (*Gateway)(d)
	g.mu.Lock()
	defer g.mu.Unlock()
	notes := []devapi.PowerNote{}
	if g.vm == VMRunning && g.phase == PhaseIdle {
		why := "Nothing is running."
		if idle := g.idleNow(); idle != nil && len(idle.VMBusy) > 0 {
			why = strings.Join(idle.VMBusy, ", ")
		}
		notes = append(notes, devapi.PowerNote{At: g.now().UnixMilli(), What: "awake", Text: "Awake", Why: why})
	}
	for i := len(g.powerLog) - 1; i >= 0; i-- {
		notes = append(notes, g.powerLog[i])
	}
	return notes
}

const (
	powerLogFile = "power.json"
	powerLogKept = 30 * 24 * time.Hour
	powerLogMax  = 2000
)

// notePower adds a sleep, a wake or a sleep called off to the log. The caller holds mu.
func (g *Gateway) notePower(what, text, why string) {
	now := g.now()
	g.powerLog = append(g.powerLog, devapi.PowerNote{At: now.UnixMilli(), What: what, Text: text, Why: why})
	cut := max(0, len(g.powerLog)-powerLogMax)
	for cut < len(g.powerLog) && now.Sub(time.UnixMilli(g.powerLog[cut].At)) > powerLogKept {
		cut++
	}
	g.powerLog = g.powerLog[cut:]
	g.writeState(powerLogFile, g.powerLog)
}

// noteSlept adds a sleep to the log, with what caused it and what it saved. The caller holds mu.
func (g *Gateway) noteSlept(reason, by, mode string) {
	why := "Nothing had run for " + strings.TrimPrefix(reason, "idle ")
	if by != "" {
		why = "You asked"
	}
	if minutes, ok := strings.CutSuffix(strings.TrimPrefix(reason, "idle "), "m"); ok && by == "" {
		why = "Nothing had run for " + minutes + " minutes"
	}
	if wrote := g.wroteLast(); wrote > 0 && mode == string(config.SleepStateful) {
		why += ". " + gib(wrote) + " saved"
	}
	g.notePower("slept", "Went to sleep", why)
}

// devrexdLink is the gateway's SSH connection for devrexd: one, for everything DevRex asks.
type devrexdLink struct {
	mu     sync.Mutex
	client *ssh.Client
}

func (l *devrexdLink) drop() {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.client != nil {
		_ = l.client.Close()
		l.client = nil
	}
}

var (
	errAsleep     = errors.New("devbox is asleep")
	errNotBrought = errors.New("devrexd is not in the devbox yet")
)

// Dial opens a connection to devrexd over SSH, which is the only way into the VM.
func (d *devbox) Dial(ctx context.Context) (net.Conn, error) {
	g := (*Gateway)(d)
	if v := g.view.Load(); !v.running {
		return nil, errAsleep
	}
	link := g.link.Load()
	if link == nil {
		return nil, errNoVMSSH
	}
	socket := g.brought.at()
	if socket == "" {
		return nil, errNotBrought
	}
	l := &g.devrexd
	for again := false; ; again = true {
		l.mu.Lock()
		client := l.client
		if client == nil {
			conn, channels, requests, err := link.dial(ctx)
			if err != nil {
				l.mu.Unlock()
				return nil, err
			}
			client = ssh.NewClient(conn, channels, requests)
			l.client = client
			go func() {
				_ = client.Wait()
				l.mu.Lock()
				if l.client == client {
					l.client = nil
				}
				l.mu.Unlock()
			}()
		}
		l.mu.Unlock()
		conn, err := client.DialContext(ctx, "unix", socket)
		var refused *ssh.OpenChannelError
		if err == nil || errors.As(err, &refused) || again || ctx.Err() != nil {
			if err != nil {
				if refused != nil {
					g.lookForDevrexd()
				}
				return nil, fmt.Errorf("devrexd cannot be reached: %w", err)
			}
			return conn, nil
		}
		l.drop() // the connection had ended: one more, on a new one
	}
}

// devrexdAnswers reports whether devrexd is up.
func (g *Gateway) devrexdAnswers(ctx context.Context) bool {
	ctx, cancel := context.WithTimeout(ctx, 2*g.t.ProbeTimeout)
	defer cancel()
	client := &http.Client{Transport: &http.Transport{
		DialContext:       func(ctx context.Context, _, _ string) (net.Conn, error) { return (*devbox)(g).Dial(ctx) },
		DisableKeepAlives: true,
	}}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, "http://devrexd/ready", http.NoBody)
	if err != nil {
		return false
	}
	resp, err := client.Do(req)
	if err != nil {
		return false
	}
	_ = resp.Body.Close()
	return resp.StatusCode == http.StatusOK
}
