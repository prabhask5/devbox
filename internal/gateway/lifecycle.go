package gateway

import (
	"context"
	"encoding/json"
	"fmt"
	"strconv"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/config"
)

// The sleep's lifecycle, as ARCHITECTURE.md § Sleep and wake's table has it:
// one word for the state every surface shows, and what the user is told on the way.
const (
	LifeAwake       = "awake"         // something keeps it awake, or it does not sleep
	LifeCountdown   = "counting down" // nothing keeps it awake: it sleeps at idle.sleepsAt
	LifeWarning     = "warning"       // an idle sleep in under Timings.Warn: any activity keeps it awake
	LifeMaintenance = "maintenance"   // `devbox maintain` before the sleep
	LifeLastLook    = "last look"     // what runs, asked once more before the save
	LifeSaving      = "saving"        // its memory is being saved: this cannot be stopped
	LifeAsleep      = "asleep"        // stopped, with its memory or without
	LifeWaking      = "waking"
)

// Warning is an idle sleep's warning: devbox sleeps at SleepsAt unless the user does something.
type Warning struct {
	Began    int64  `json:"began"`    // Unix ms
	SleepsAt int64  `json:"sleepsAt"` // Unix ms
	Reason   string `json:"reason"`   // "idle 5m"
	Text     string `json:"text"`     // what every terminal and the page were told
}

// KeptAwake is the last warning that activity cancelled.
type KeptAwake struct {
	At   int64  `json:"at"`  // Unix ms
	Why  string `json:"why"` // what kept it awake: "typing in a terminal of the devbox (…)"
	Text string `json:"text"`
}

// warnText is the warning every terminal and the page get.
func warnText(left time.Duration, reason string) string {
	return fmt.Sprintf("devbox goes to sleep in %ds (%s): press any key to keep it awake", int(left.Round(time.Second).Seconds()), reason)
}

// keptText is what they get once activity cancelled the warning.
func keptText(why string) string { return "devbox was kept awake: " + why }

// savingText is the save as it is said wherever it is: what happens, and the one estimate of
// it, how long the save has left by the last one's length, as devbox says every span.
func savingText(left time.Duration) string {
	return "devbox is saving its memory, then sleeps (about " + spoken(max(left, time.Second)) + ")"
}

// maintenanceText is what the shells in the VM say, where the warning was, while the maintenance
// before an idle sleep runs. It is drawn only by a shell at its prompt, where one key counts.
const maintenanceText = "devbox runs its maintenance, then sleeps: a key in this terminal calls it off"

// maintenanceHolds is how long the VM goes on saying a key typed in a terminal after it was told
// of the maintenance: longer than a maintenance takes. The save's own line, or "kept awake",
// ends it before.
const maintenanceHolds = time.Hour

// stopsText is what the shells in the VM are told with it: what becomes of their terminal, which
// closes, or, in an app that connects again by itself, stands still with what it showed last.
const stopsText = ": its terminals stop then; ssh devbox or the editor wakes it"

// frozenText is what the sleep does to agents (each "claude on pts/3") that were at work when
// their memory began to be saved: they are frozen with the VM, and go on.
func frozenText(agents []string) string {
	was, goes := " was", "goes"
	if len(agents) > 1 {
		was, goes = " were", "go"
	}
	return strings.Join(agents, ", ") + was + " at work: frozen with the devbox, " + goes + " on after the wake"
}

// wakeAfterText is what a click, a key or a login during the save is told at once.
func wakeAfterText(left time.Duration) string {
	return "waking as soon as the save ends (about " + spoken(max(left, time.Second)) + ")"
}

// awakeAgainText is what the shells in the VM are told after a wake from saved memory: the
// line that was true before the sleep is not left as the last word.
func awakeAgainText(slept, woke time.Time) string {
	if slept.IsZero() {
		return "✓ devbox is awake again"
	}
	return "✓ devbox is awake again (asleep " + slept.Local().Format("15:04") + "–" + clock(woke) + ")"
}

func wholeSecs(d time.Duration) int { return max(1, int(d.Round(time.Second).Seconds())) }

// lifeWord is the state of the lifecycle. The caller holds mu.
func (g *Gateway) lifeWord() string {
	switch {
	case g.phase == PhaseWaking:
		return LifeWaking
	case g.sleeping != nil && !g.offCalled:
		switch g.sleeping.Step {
		case "maintenance":
			return LifeMaintenance
		case "saving":
			return LifeSaving
		}
		return LifeLastLook
	case g.vm != VMRunning:
		return LifeAsleep
	case g.warning.Load() != nil:
		return LifeWarning
	}
	s := g.settings()
	if s == nil || s.host.Sleep.Mode == config.SleepOff || g.pool.blocked() {
		return LifeAwake // it does not sleep
	}
	// Before the first look after a wake or a sleep called off, a whole idle period has begun.
	if idle := g.idleNow(); idle == nil || idle.SleepsAt != nil && len(idle.VMBusy) == 0 {
		return LifeCountdown
	}
	return LifeAwake
}

// saveLeft is how long the save under way has left, by the last one's length: the one estimate
// of a save, wherever it is said. The caller holds mu.
func (g *Gateway) saveLeft() time.Duration {
	if p := g.sleeping; p != nil && p.Step == "saving" && p.ExpectMs > 0 {
		return max(0, time.Duration(p.ExpectMs)*time.Millisecond-g.now().Sub(time.UnixMilli(p.StepBegan)))
	}
	return 30 * time.Second // no save seen yet: what one takes for a few GiB
}

// tellTerminals has every shell in the VM that waits at its prompt draw text
// (`devbox nudge --tell`: the shell draws it itself, and a terminal with anything else in front
// gets nothing), with the sleep's step at that moment when sleeping is not empty, which an
// agent's hook reads, and for a warning the seconds it holds, which the VM counts down where
// the line is and during which it says a key typed in any terminal. A VM that does not answer,
// or whose devbox is older, is told nothing: it is never waited for. It returns how many shells
// drew it, and -1 when the VM did not say, so that nothing says "warned every terminal" of a
// notice that reached none.
func (g *Gateway) tellTerminals(text, sleeping string, warning time.Duration) int {
	command := vmTell
	if sleeping != "" {
		command += " --sleeping " + sleeping
	}
	if warning > 0 {
		command += " --warning " + strconv.Itoa(wholeSecs(warning))
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*g.t.ProbeTimeout)
	defer cancel()
	told := -1
	err := g.runInVMWith(ctx, command, strings.NewReader(text+"\n"), func(line []byte) {
		var said struct {
			Told *int `json:"told"`
		}
		if json.Unmarshal(line, &said) == nil && said.Told != nil {
			told = *said.Told
		}
	})
	switch {
	case err != nil:
		g.log.Info("the terminals in the devbox were not told", "text", text, "error", err)
		return -1
	case told < 0:
		g.log.Info("the devbox did not say how many terminals it told", "text", text)
	default:
		g.log.Info("told the terminals in the devbox", "terminals", told, "text", text)
	}
	return told
}

// tellTerminalsLater is tellTerminals on its own goroutine, which Run waits for.
func (g *Gateway) tellTerminalsLater(text, sleeping string) {
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		g.tellTerminals(text, sleeping, 0)
	}()
}

// warnedText is the history's entry for a warning: how many terminals drew it, each a shell at
// its prompt (-1: the VM did not say), and that the page was.
func warnedText(told int, text string) string {
	switch {
	case told < 0:
		return "warned the page only: the devbox did not say that it told its terminals: " + text
	case told == 0:
		return "warned the page only: no terminal in the devbox has a shell at its prompt: " + text
	case told == 1:
		return "warned 1 terminal and the page: " + text
	}
	return fmt.Sprintf("warned %d terminals and the page: %s", told, text)
}

// warnTerminals tells the terminals of a warning, and then says in the history's entry for it
// (made at at) how many it reached.
func (g *Gateway) warnTerminals(w *Warning, at int, left time.Duration) {
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		told := g.tellTerminals(w.Text, "", left)
		g.mu.Lock()
		defer g.mu.Unlock()
		for i := len(g.decisions) - 1; i >= 0; i-- {
			if d := &g.decisions[i]; d.Kind == DecisionWarned && d.At == at {
				d.Text = warnedText(told, w.Text)
				g.log.Info("decision: "+d.Text, "kind", d.Kind)
				g.writeState(decisionsFile, g.decisions)
				break
			}
		}
	}()
}

// warnOrSleep decides, at a poll whose idle sleep is due or nearly due, whether it warns, sleeps
// or waits for the warning's minute to pass. The caller holds mu; it returns whether to sleep.
func (g *Gateway) warnOrSleep(now time.Time, idle, limit time.Duration, due bool) bool {
	warn := g.t.Warn
	if warn <= 0 {
		return due
	}
	w := g.warning.Load()
	if w == nil && idle >= limit-warn {
		reason := fmt.Sprintf("idle %dm", int(limit.Round(time.Minute).Minutes()))
		left := max(warn, limit-idle)
		w = &Warning{Began: now.UnixMilli(), SleepsAt: now.Add(left).UnixMilli(), Reason: reason, Text: warnText(left, reason)}
		g.warning.Store(w)
		// The page is warned by the status; how many terminals were, the entry says once the
		// VM answered.
		g.decide(DecisionWarned, "warned the page, and telling the terminals: "+w.Text)
		g.warnTerminals(w, g.decisions[len(g.decisions)-1].At, left)
		return false
	}
	return due && w != nil && now.UnixMilli() >= w.SleepsAt
}

// keepAwake cancels the warning, when there is one, for why: every surface says so. The caller
// holds mu.
func (g *Gateway) keepAwake(why string) {
	if g.warning.Swap(nil) == nil {
		return
	}
	g.keptAwake = &KeptAwake{At: g.now().UnixMilli(), Why: why, Text: keptText(why)}
	g.restartCountdown(why)
	g.decide(DecisionKeptAwake, "kept awake: "+why)
	g.notePower("off", "Sleep called off", why)
	g.transitions++
	g.publishLocked()
	g.tellTerminalsLater(g.keptAwake.Text, "")
}

// restartCountdown gives the VM a whole idle period from now, for why: kept awake is not "warned
// again at the next look".
func (g *Gateway) restartCountdown(why string) {
	now := g.now()
	g.lastActivity.Store(now.UnixMilli())
	g.noteActivity(now, ActivityKept, "kept awake: "+why)
}

// personAtTerminal is a terminal opened on the VM (a session with a pty, which Rex's own
// connections never have) while a warning is said or a sleep has not begun its save: someone
// is there, who was not shown the warning. Logging in counts at no other time.
func (g *Gateway) personAtTerminal(who string) {
	if g.warning.Load() == nil && g.sleepBegan.Load() == 0 {
		return
	}
	detail := "a terminal opened (" + who + ")"
	g.markActivity(ActivitySSHVM, detail)
	if g.sleepByOwner.Load() {
		g.operations.Add(1)
		go func() {
			defer g.operations.Done()
			g.mu.Lock()
			defer g.mu.Unlock()
			g.callOff("you came back: " + detail)
		}()
	}
}

// ownerActive is the user's activity (kind and detail as markActivity has them) against the
// lifecycle: it cancels a warning, calls a sleep that has not begun its save off at once, and
// during the save it is told the wake that follows.
func (g *Gateway) ownerActive(detail string) {
	g.mu.Lock()
	defer g.mu.Unlock()
	g.keepAwake(detail)
	if g.sleeping != nil && !g.sleepByOwner.Load() {
		g.callOff("you came back: " + detail)
	}
}

// callOff calls the sleep under way off at once, when its memory is not being saved yet: the
// state is awake again, and the sleep's own goroutine, at its next step, ends without one
// (the maintenance included, which goes on in the VM to its end). It returns whether it did.
// The caller holds mu.
func (g *Gateway) callOff(why string) bool {
	if g.sleeping == nil || g.offCalled || g.sleeping.Step == "saving" {
		return false
	}
	g.log.Info("sleep: called off", "why", why)
	g.decide(DecisionCalledOff, "sleep called off: "+why)
	g.notePower("off", "Sleep called off", why)
	g.answerAsk("called-off", why)
	g.offCalled = true
	g.restartCountdown(why)
	g.wantedBack.Store(nil)
	if g.phase == PhaseStopping || g.phase == PhaseMaintaining {
		g.phase = PhaseIdle
	}
	g.keptAwake = &KeptAwake{At: g.now().UnixMilli(), Why: why, Text: keptText(why)}
	g.transitions++
	g.publishLocked()
	g.tellTerminalsLater(g.keptAwake.Text, "")
	return true
}

// endIfCalledOff ends the sleep's goroutine when the sleep was called off since its last step.
// The caller holds mu.
func (g *Gateway) endIfCalledOff(done chan struct{}) bool {
	if !g.offCalled {
		return false
	}
	g.offCalled = false
	g.sleeping, g.stopDone = nil, nil
	g.publishLocked()
	close(done)
	return true
}

// savingBegins is what the shells in the VM are told, before their terminals close, as the
// memory begins to be saved, with the step an agent's hook reads; when an agent was at work (a
// sleep the user forced), that it is frozen with the VM and goes on after the wake: nothing
// stops it. The caller holds mu.
func (g *Gateway) savingBegins(size *resizeAsk) (text, step string) {
	text = savingText(g.saveLeft()) + stopsText
	var frozen []string
	if size != nil {
		text = resizeText(size) // nothing is frozen: what runs ends
	} else if last := g.vmBusy.last; last != nil {
		for _, program := range last.Programs {
			if program.Agent && program.State == "working" {
				frozen = append(frozen, program.Name+" on "+program.Terminal)
			}
		}
	}
	if len(frozen) > 0 {
		text += "; " + frozenText(frozen)
		g.decide(DecisionFrozen, frozenText(frozen))
	}
	expect, whole := 0, int64(0)
	if g.sleeping != nil {
		expect, whole = g.sleeping.ExpectMs, max(0, g.now().UnixMilli()-g.sleeping.Began)
	}
	return text, fmt.Sprintf("saving:0:%d:%d", expect, whole)
}
