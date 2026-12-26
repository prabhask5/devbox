package gateway

import (
	"context"
	"encoding/json"
	"fmt"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// What the gateway decides about sleep and waking, and why, so that the user can see it
// (ARCHITECTURE.md § Gateway, Why it is awake): every restart of the idle countdown with its
// cause, and every decision, each in the journal at info level and in a history of the last
// 24 hours that /__devbox/history, the awake page and `devbox status --why` show.

// The kinds of activity that restart the idle countdown.
const (
	ActivityEditor    = "editor"     // a request or traffic of the editor, from someone logged in
	ActivitySSHVM     = "ssh-vm"     // typing in a terminal of the VM over the gateway's SSH
	ActivityVMProgram = "vm-program" // something that runs in the VM, as `devbox busy` says
	ActivityDevRex    = "devrex"     // somebody typing in DevRex, or pressing something while a sleep is near
	ActivityWake      = "wake"       // a wake, which gives the VM a whole idle period
	ActivityKept      = "kept-awake" // a warning that was cancelled, or a sleep called off before its save: a whole idle period
)

// ActivityCause is the last thing that restarted the idle countdown.
type ActivityCause struct {
	At     int    `json:"at"` // Unix ms
	Detail string `json:"detail"`
	Kind   string `json:"kind"`
}

// The kinds of decision in the history.
const (
	DecisionCheck     = "check"      // an idle check found something, or found it gone
	DecisionSleep     = "sleep"      // a sleep began
	DecisionCalledOff = "called-off" // a sleep was called off
	DecisionRefused   = "refused"    // a sleep was due and was not tried
	DecisionSlept     = "slept"      // the VM is asleep
	DecisionWake      = "wake"       // a wake began, and what began it
	DecisionHeld      = "held"       // a login to the sleeping devbox waits, and did not wake it
	DecisionMaintain  = "maintain"   // the maintenance before a sleep
	DecisionStarted   = "started"    // the VM was found running without the gateway starting it
	DecisionStopped   = "stopped"    // a program a closed terminal left was stopped
	DecisionWarned    = "warned"     // an idle sleep was said a minute before, on every terminal and the page
	DecisionKeptAwake = "kept-awake" // activity cancelled that warning
	DecisionLonger    = "longer"     // the day's sleeps wrote a lot: the idle time is longer until midnight
	DecisionResized   = "resized"    // the VM was given another size, or Incus refused it
	DecisionFrozen    = "frozen"     // an agent at work when the memory began to be saved: it goes on after the wake
)

// Decision is one entry of the history. An idle check that finds what the one before found is
// not an entry of its own: the entry counts it, and says until when.
type Decision struct {
	At    int    `json:"at"`              // Unix ms
	Count int    `json:"count,omitempty"` // how many checks found the same, when more than one
	Kind  string `json:"kind"`
	Text  string `json:"text"`
	Until int    `json:"until,omitempty"` // Unix ms: the last check that found the same
}

// repeats is how a decision made again reads after its text: " — 487 times, 06:02–18:16 EST"
// for one made again since the last sleep, " — found 12 times, until 18:16 EST" for a check
// that found the same again; "" for one made once.
func (d Decision) repeats() string {
	if d.Count < 2 || d.Until == 0 {
		return ""
	}
	if d.Kind == DecisionCheck {
		return fmt.Sprintf(" — found %d times, until %s", d.Count, clockMs(d.Until))
	}
	from := time.UnixMilli(int64(d.At)).Local().Format("15:04")
	return fmt.Sprintf(" — %d times, %s–%s", d.Count, from, clockMs(d.Until))
}

// last is when the decision was last made: its Until, when it was made again.
func (d Decision) last() time.Time {
	return time.UnixMilli(int64(max(d.At, d.Until)))
}

const (
	decisionsFile = "decisions.json"
	decisionsKept = 24 * time.Hour
	decisionsMax  = 500
	// A check that found the same again is written to the file once in this many.
	decisionsWriteEvery = 20
	// A cause of the countdown's restart is written to the journal at most this often.
	activityLogEvery = time.Minute
)

// activityLog is the last cause of each kind of activity, and when each cause was last written
// to the journal.
type activityLog struct {
	mu     sync.Mutex
	last   *ActivityCause
	logged map[string]time.Time
}

// markActivity restarts the idle countdown, for kind and detail: the cause is kept for
// /__devbox/status and the awake page, and written to the journal at most once a minute.
func (g *Gateway) markActivity(kind, detail string) {
	now := g.now()
	g.lastActivity.Store(now.UnixMilli())
	g.noteActivity(now, kind, detail)
	// The user working while an idle sleep saves the VM's memory wants it back. Their own
	// activity around a sleep they asked for (typing `devbox sleep`) does not: only a wake does.
	if kind != ActivityWake && g.sleepBegan.Load() != 0 && !g.sleepByOwner.Load() {
		g.wantedBack.CompareAndSwap(nil, &detail)
	}
	// Before the save, it keeps the VM awake at once: a warning ends, a sleep is called off.
	// Its caller may hold mu, so on a goroutine of its own.
	if kind != ActivityWake && (g.warning.Load() != nil || g.sleepBegan.Load() != 0) {
		g.operations.Add(1)
		go func() {
			defer g.operations.Done()
			g.ownerActive(detail)
		}()
	}
}

// noteActivity keeps the cause of activity at a moment, without restarting the gateway's own
// countdown: what runs in the VM is counted by `devbox busy`, apart.
func (g *Gateway) noteActivity(now time.Time, kind, detail string) {
	cause := &ActivityCause{At: int(now.UnixMilli()), Kind: kind, Detail: detail}
	a := &g.activity
	a.mu.Lock()
	a.last = cause
	if a.logged == nil {
		a.logged = map[string]time.Time{}
	}
	key := kind + "\x00" + detail
	due := now.Sub(a.logged[key]) >= activityLogEvery
	if due {
		a.logged[key] = now
		for old, at := range a.logged {
			if now.Sub(at) > time.Hour {
				delete(a.logged, old)
			}
		}
	}
	a.mu.Unlock()
	if due {
		g.log.Info("idle countdown restarted: "+detail, "kind", kind) //nolint:gosec // a log line of JSON: what a page says is quoted in it
	}
}

// lastCause is the last thing that restarted the countdown, or nil.
func (g *Gateway) lastCause() *ActivityCause {
	g.activity.mu.Lock()
	defer g.activity.mu.Unlock()
	if g.activity.last == nil {
		return nil
	}
	cause := *g.activity.last
	return &cause
}

// decide records a decision: in the journal at info level, and in the history. The caller
// holds mu.
func (g *Gateway) decide(kind, text string) {
	now := g.now()
	g.log.Info("decision: "+text, "kind", kind) //nolint:gosec // as above
	g.decisions = append(g.decisions, Decision{At: int(now.UnixMilli()), Kind: kind, Text: text})
	cut := 0
	for cut < len(g.decisions) && now.Sub(g.decisions[cut].last()) > decisionsKept {
		cut++
	}
	g.decisions = g.decisions[cut:]
	if len(g.decisions) > decisionsMax {
		g.decisions = g.decisions[len(g.decisions)-decisionsMax:]
	}
	g.writeState(decisionsFile, g.decisions)
}

// sameAgain counts one more check that found what the last entry of kind says, when it is the
// last entry. The file is written for it every [decisionsWriteEvery] checks. The caller holds mu.
func (g *Gateway) sameAgain(kind string) {
	n := len(g.decisions)
	if n == 0 || g.decisions[n-1].Kind != kind {
		return
	}
	last := &g.decisions[n-1]
	last.Count = max(last.Count, 1) + 1
	last.Until = int(g.now().UnixMilli())
	if last.Count%decisionsWriteEvery == 0 {
		g.writeState(decisionsFile, g.decisions)
	}
}

// decideOncePerSleep records a decision the first time it is made since the VM last went to
// sleep; each time after that, the entry counts it and says until when, so that a client that
// retries all day (the Rex app on a computer, every few minutes) is one entry and never pushes
// sleeps and wakes out of the history. The caller holds mu.
func (g *Gateway) decideOncePerSleep(kind, text string) {
	for i := len(g.decisions) - 1; i >= 0; i-- {
		d := &g.decisions[i]
		if d.Kind == DecisionSlept {
			break
		}
		if d.Kind == kind && d.Text == text {
			d.Count = max(d.Count, 1) + 1
			d.Until = int(g.now().UnixMilli())
			g.log.Debug("decision again: "+text, "kind", kind, "count", d.Count)
			if d.Count%decisionsWriteEvery == 0 {
				g.writeState(decisionsFile, g.decisions)
			}
			return
		}
	}
	g.decide(kind, text)
}

// recentDecisions is the history of the last 24 hours, oldest first. The caller holds mu.
func (g *Gateway) recentDecisions() []Decision {
	now := g.now()
	var recent []Decision
	for _, decision := range g.decisions {
		if now.Sub(decision.last()) <= decisionsKept {
			recent = append(recent, decision)
		}
	}
	return recent
}

// clock is a moment as people read it: the host's local time with its zone, "21:05 EST".
// Machines read Unix ms and RFC 3339 in UTC; a person never reads UTC.
func clock(t time.Time) string {
	return t.Local().Format("15:04 MST")
}

// clockMs is [clock] of a Unix ms.
func clockMs(ms int) string {
	return clock(time.UnixMilli(int64(ms)))
}

// pathShown is a request's path as the history and the journal show it: never its query, which
// may hold a token, and not longer than a line.
func pathShown(path string) string {
	if len(path) > 80 {
		path = path[:77] + "…"
	}
	return strings.ToValidUTF8(path, "?")
}

// SleepRequestFile is sleep-request.json, which `devbox sleep` writes in the config directory
// on the host (the VM says the same in `devbox busy --json`'s sleep_request): put the VM to
// sleep now.
const SleepRequestFile = "sleep-request.json"

// SleepRequest asks for a sleep now. At (Unix ms) tells one request from the next; Force sleeps
// whatever runs (the user was told what and confirmed), IfIdle only when nothing would stop an
// idle sleep.
type SleepRequest struct {
	At     int64  `json:"at"`
	Force  bool   `json:"force"`
	IfIdle bool   `json:"if_idle"`
	V      int    `json:"v"`
	By     string `json:"by,omitempty"` // the command that asked: "moi (devbox-core 1.0.0)"
}

// SleepRequestVersion is the one version of sleep-request.json this gateway reads.
const SleepRequestVersion = 1

// sleepAsk is the sleep asked for last, and what became of it.
type sleepAsk struct {
	at     int64
	force  bool
	ifIdle bool
	fromVM bool   // asked in the VM: its `devbox sleep` is told how the sleep goes
	state  string // waiting, sleeping, asleep, refused or called-off
	why    string
}

// SleepAnswer is what became of the last sleep `devbox sleep` asked for, in /__devbox/status.
type SleepAnswer struct {
	At    int64  `json:"at"`
	State string `json:"state"` // waiting, sleeping, asleep, refused or called-off
	Why   string `json:"why,omitempty"`
}

// askedToSleep puts the VM to sleep as `devbox sleep` asked, once per request. A request from
// the VM (fromVM) is answered there, before the VM freezes: `devbox sleep` waits for it, and is
// told each step until the memory is saved.
//
// With --if-idle, whether anything runs is asked first, before the maintenance or anything else:
// a program or an agent at work refuses the sleep at once, by name, so that the request never
// waits on what runs. A request made in the VM before its last sleep ended is from an earlier
// awake period and is dropped: one typed while the VM saved its memory would put it to sleep
// again right after the next wake. A request while a sleep is under way joins it.
func (g *Gateway) askedToSleep(request SleepRequest, fromVM bool) {
	g.mu.Lock()
	if g.sleepAsked != nil && g.sleepAsked.at == request.At {
		g.mu.Unlock()
		return
	}
	ask := &sleepAsk{at: request.At, force: request.Force, ifIdle: request.IfIdle, fromVM: fromVM, state: "waiting"}
	refuse := func(why string) {
		ask.state, ask.why = "refused", why
		g.decide(DecisionRefused, "you asked for a sleep, and it was not tried: "+why)
		g.publishLocked()
		g.mu.Unlock()
		if fromVM {
			g.answerVM(request.At, "Not asleep: the gateway did not try, because "+why+".", false, nil)
		}
	}
	if fromVM && g.lastStop != nil && request.At < int64(g.lastStop.At) {
		g.sleepAsked = ask
		refuse("it was asked before the devbox last went to sleep, at " + clockMs(g.lastStop.At) + ", and is not for this time awake")
		return
	}
	if (g.phase == PhaseStopping || g.phase == PhaseMaintaining) && g.sleeping != nil {
		// Already going to sleep: this request joins that sleep's progress.
		ask.state = "sleeping"
		if g.sleepAsked != nil && g.sleepAsked.state == "sleeping" {
			ask.fromVM = ask.fromVM || g.sleepAsked.fromVM
		}
		g.sleepAsked = ask
		progress := *g.sleeping
		g.publishLocked()
		g.mu.Unlock()
		if fromVM {
			g.answerVM(request.At, "Already going to sleep: "+progress.says(g.now())+".", true, &progress)
		}
		return
	}
	g.sleepAsked = ask
	switch {
	case g.stopDone != nil:
		// A sleep that was called off a moment ago still ends (its maintenance runs on in the VM).
		refuse("a sleep that was just called off is still ending: ask again in a moment")
		return
	case g.vm != VMRunning:
		refuse("the devbox is not awake")
		return
	case g.phase != PhaseIdle:
		refuse("the devbox is " + phaseWords(g.phase))
		return
	case g.pool.blocked():
		refuse(g.pool.problem())
		return
	}
	if request.IfIdle && !request.Force {
		g.mu.Unlock()
		idle := g.checkBusy(context.Background())
		g.mu.Lock()
		if g.sleepAsked != ask {
			g.mu.Unlock()
			return // a newer request took its place
		}
		switch {
		case !idle && g.vmBusy.err != nil:
			refuse("the devbox does not say whether anything runs")
			return
		case !idle:
			refuse("running: " + strings.Join(g.vmBusy.reasons(), ", "))
			return
		case g.vm != VMRunning || g.phase != PhaseIdle:
			refuse("the devbox is " + phaseWords(g.phase))
			return
		}
	}
	ask.state = "sleeping"
	g.publishLocked()
	began := g.now()
	g.mu.Unlock()
	if fromVM {
		g.answerVM(request.At, "The gateway began the sleep at "+clock(began)+": its maintenance first when it is due, then its memory is saved, and this terminal closes.", true, &SleepProgress{Began: began.UnixMilli(), Step: "maintenance", StepBegan: began.UnixMilli()})
	}
	// Without --if-idle, `devbox sleep` has listed what runs and the user confirmed: force.
	g.sleep("put to sleep by you", "you", true, request.Force || !request.IfIdle)
}

// says is a sleep's step in words, at now: "saving its memory, 40s of about 1m 30s".
// spoken is a span as devbox says it everywhere: 40s, 1m 05s, 2h 00m (devbox_core::ui::duration).
func spoken(d time.Duration) string {
	secs := int(d / time.Second)
	switch {
	case secs < 0:
		return "0s"
	case secs < 60:
		return fmt.Sprintf("%ds", secs)
	case secs < 3600:
		return fmt.Sprintf("%dm %02ds", secs/60, secs%60)
	}
	return fmt.Sprintf("%dh %02dm", secs/3600, secs/60%60)
}

func (p *SleepProgress) says(now time.Time) string {
	took := now.Sub(time.UnixMilli(p.StepBegan))
	switch p.Step {
	case "maintenance":
		return fmt.Sprintf("its maintenance first, %s so far", spoken(took))
	case "saving":
		// Past the estimate: never a countdown below zero. The same words as
		// devbox_core::setup::sleep::step_says, which the host and the VM say.
		expect := time.Duration(p.ExpectMs) * time.Millisecond
		if p.ExpectMs > 0 && took > expect {
			return fmt.Sprintf("saving its memory, %s: a few more seconds", spoken(took))
		}
		if p.ExpectMs > 0 {
			return fmt.Sprintf("saving its memory, %s of about %s", spoken(took), spoken(expect))
		}
		return fmt.Sprintf("saving its memory, %s so far", spoken(took))
	}
	return "a last look at what runs"
}

// tellVMSaving tells `devbox sleep` in the VM, when it asked, that its memory is being saved
// now: its last words before the freeze.
func (g *Gateway) tellVMSaving(started time.Time) {
	g.mu.Lock()
	ask, progress := g.sleepAsked, g.sleeping
	var copied SleepProgress
	if progress != nil {
		copied = *progress
	}
	g.mu.Unlock()
	if ask == nil || !ask.fromVM || progress == nil {
		return
	}
	copied.Step, copied.StepBegan = "saving", started.UnixMilli()
	g.answerVM(ask.at, "Saving its memory now: "+copied.says(started)+".", true, &copied)
}

// answerAsk says what became of the sleep asked for, when one was. The caller holds mu.
func (g *Gateway) answerAsk(state, why string) {
	if ask := g.sleepAsked; ask != nil && (ask.state == "waiting" || ask.state == "sleeping") {
		ask.state, ask.why = state, why
		// `devbox sleep` in the VM follows the sleep: it hears when it ends without one.
		if ask.fromVM && (state == "refused" || state == "called-off") {
			g.operations.Add(1)
			go func() {
				defer g.operations.Done()
				g.answerVM(ask.at, "Not asleep: "+why+".", false, nil)
			}()
		}
	}
}

// readSleepRequest reads sleep-request.json, written by `devbox sleep` on the host.
func (g *Gateway) readSleepRequest() {
	data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, SleepRequestFile))
	if err != nil {
		return
	}
	var request SleepRequest
	if json.Unmarshal(data, &request) != nil || request.At == 0 {
		return
	}
	// A request is for now: one older than a few minutes was meant for another moment.
	if g.now().Sub(time.UnixMilli(request.At)) > 5*time.Minute {
		return
	}
	g.mu.Lock()
	seen := g.sleepAsked != nil && g.sleepAsked.at == request.At
	if !seen && request.V != SleepRequestVersion {
		// Refused aloud, never ignored: the command that wrote it waits for an answer.
		by := request.By
		if by == "" {
			by = "the command that asked"
		}
		why := fmt.Sprintf("the request is version %d, which this gateway (devbox %s) does not read: update %s, or the gateway", request.V, g.opt.Version, by)
		g.sleepAsked = &sleepAsk{at: request.At, state: "refused", why: why}
		g.decide(DecisionRefused, "you asked for a sleep, and it was not tried: "+why)
		g.publishLocked()
		seen = true
	}
	g.mu.Unlock()
	if !seen {
		// Asked apart: with --if-idle it asks the VM what runs, which takes a moment.
		go g.askedToSleep(request, false)
	}
}

// phaseWords is what the VM is doing, for a person: the phases' own names are the status's.
func phaseWords(phase Phase) string {
	switch phase {
	case PhaseWaking:
		return "waking up"
	case PhaseMaintaining:
		return "running its maintenance before a sleep"
	case PhaseStopping:
		return "going to sleep already"
	}
	return string(phase)
}
