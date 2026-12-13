package gateway

import (
	"encoding/json"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// What the gateway decides about sleep and waking, and why, so that the owner can see it
// (ARCHITECTURE.md § Gateway, Why it is awake): every restart of the idle countdown with its
// cause, and every decision, each in the journal at info level and in a history of the last
// 24 hours that /__devbox/history, the awake page and `devbox status --why` show.

// The kinds of activity that restart the idle countdown.
const (
	ActivityEditor    = "editor"     // a request or traffic of the editor, from someone logged in
	ActivitySSHVM     = "ssh-vm"     // typing in a terminal of the VM over the gateway's SSH
	ActivityVMProgram = "vm-program" // something that runs in the VM, as `devbox busy` says
	ActivityWake      = "wake"       // a wake, which gives the VM a whole idle period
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
	DecisionHeld      = "held"       // a login to the sleeping devbox was held, and did not wake it
	DecisionMaintain  = "maintain"   // the maintenance before a sleep
	DecisionStarted   = "started"    // the VM was found running without the gateway starting it
	DecisionStopped   = "stopped"    // a program a closed terminal left was stopped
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
		g.log.Info("idle countdown restarted: "+detail, "kind", kind)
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
	g.log.Info("decision: "+text, "kind", kind)
	g.decisions = append(g.decisions, Decision{At: int(now.UnixMilli()), Kind: kind, Text: text})
	cut := 0
	for cut < len(g.decisions) && now.Sub(time.UnixMilli(int64(g.decisions[cut].At))) > decisionsKept {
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

// recentDecisions is the history of the last 24 hours, oldest first. The caller holds mu.
func (g *Gateway) recentDecisions() []Decision {
	now := g.now()
	var recent []Decision
	for _, decision := range g.decisions {
		if now.Sub(time.UnixMilli(int64(decision.At))) <= decisionsKept {
			recent = append(recent, decision)
		}
	}
	return recent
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
// whatever runs (the owner was told what and said so), IfIdle only when nothing would stop an
// idle sleep.
type SleepRequest struct {
	At     int64 `json:"at"`
	Force  bool  `json:"force"`
	IfIdle bool  `json:"if_idle"`
	V      int   `json:"v"`
}

// sleepAsk is the sleep asked for last, and what became of it.
type sleepAsk struct {
	at     int64
	force  bool
	ifIdle bool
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
// the VM (fromVM) is answered there, before the VM freezes: `devbox sleep` waits for it.
func (g *Gateway) askedToSleep(request SleepRequest, fromVM bool) {
	g.mu.Lock()
	if g.sleepAsked != nil && g.sleepAsked.at == request.At {
		g.mu.Unlock()
		return
	}
	ask := &sleepAsk{at: request.At, force: request.Force, ifIdle: request.IfIdle, state: "waiting"}
	g.sleepAsked = ask
	refuse := func(why string) {
		ask.state, ask.why = "refused", why
		g.decide(DecisionRefused, "you asked for a sleep, and it was not tried: "+why)
		g.publishLocked()
		g.mu.Unlock()
		if fromVM {
			g.answerVM(request.At, "Not asleep: the gateway did not try, because "+why+".", false)
		}
	}
	switch {
	case g.vm != VMRunning:
		refuse("the VM is not awake")
		return
	case g.phase != PhaseIdle:
		refuse("the VM is " + string(g.phase))
		return
	case g.pool.blocked():
		refuse(g.pool.problem())
		return
	}
	ask.state = "sleeping"
	g.publishLocked()
	began := g.now()
	g.mu.Unlock()
	if fromVM {
		g.answerVM(request.At, "The gateway began the sleep at "+began.UTC().Format("15:04:05")+" UTC: its maintenance first when it is due, then this terminal freezes.", true)
	}
	// Without --if-idle, `devbox sleep` has listed what runs and the owner said to sleep: force.
	g.sleep("put to sleep by you", "you", true, request.Force || !request.IfIdle)
}

// answerAsk says what became of the sleep asked for, when one was. The caller holds mu.
func (g *Gateway) answerAsk(state, why string) {
	if ask := g.sleepAsked; ask != nil && (ask.state == "waiting" || ask.state == "sleeping") {
		ask.state, ask.why = state, why
	}
}

// readSleepRequest reads sleep-request.json, written by `devbox sleep` on the host.
func (g *Gateway) readSleepRequest() {
	data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, SleepRequestFile))
	if err != nil {
		return
	}
	var request SleepRequest
	if json.Unmarshal(data, &request) != nil || request.V != 1 || request.At == 0 {
		return
	}
	// A request is for now: one older than a few minutes was meant for another moment.
	if g.now().Sub(time.UnixMilli(request.At)) > 5*time.Minute {
		return
	}
	g.askedToSleep(request, false)
}
