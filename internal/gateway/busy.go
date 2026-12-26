package gateway

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strconv"
	"strings"
	"time"
)

// What runs in the VM, and what the gateway does about it: an idle VM sleeps, a busy one never,
// and the user hears when it is only leftovers that keep it awake (ARCHITECTURE.md § Gateway).

// The user's alert settings when the VM does not give them.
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
	leftTold   time.Time // when the user was last told so
	failedTold time.Time // when the user was last told that checks fail
}

// staysAsleep is what the VM last said of itself that a sleep does not put right: its disk is as
// full asleep as it was awake. A sync that did not run and a cleanup that failed are tried again
// at the wake, and are no problem of a sleeping VM.
func (b *busyWatch) staysAsleep() []string {
	var stays []string
	if b.last != nil {
		for _, problem := range b.last.Problems {
			if strings.HasPrefix(problem, diskProblemBegins) {
				stays = append(stays, problem)
			}
		}
	}
	return stays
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

// evidence is why each agent that keeps the VM awake is at work, as `devbox busy` saw it:
// "claude: its terminal printed 3.1 KB in the last 2m".
func (b *busyWatch) evidence() string {
	if b.last == nil {
		return ""
	}
	var parts []string
	for _, program := range b.last.Programs {
		if program.Agent && program.Why != "" && program.keepsAwake() && program.State != "waiting" {
			parts = append(parts, program.Name+": "+program.Why)
		}
	}
	return strings.Join(parts, "; ")
}

// askVM runs `devbox busy` in the VM.
func (g *Gateway) askVM(ctx context.Context) (*BusyReport, error) {
	probe, cancel := context.WithTimeout(ctx, 4*g.t.ProbeTimeout)
	defer cancel()
	var report *BusyReport
	var unread error
	read := func(data []byte) {
		if parsed, err := ParseBusy(data); err == nil {
			report = parsed
		} else {
			unread = err
		}
	}
	command := vmBusy
	if s := g.settings(); s != nil && s.idle > 0 {
		command += " --idle-secs " + strconv.Itoa(int(s.idle.Seconds()))
	}
	// When it sleeps if nothing changes, for `devbox awake` and `status` in the VM to say.
	g.mu.Lock()
	if idle := g.idleNow(); idle != nil && idle.SleepsAt != nil {
		command += " --sleeps-at " + strconv.Itoa(*idle.SleepsAt/1000)
	}
	// A sleep under way: `devbox awake` and `status` in the VM say so, with its step, never a
	// countdown that has run out.
	if p := g.sleeping; p != nil && !g.offCalled {
		took := g.now().UnixMilli() - p.StepBegan
		if took < 0 {
			took = 0
		}
		// The step, how long it has run, how long the last one took (0: not known) and how long
		// the whole sleep has run, which a `devbox sleep` typed in the VM meanwhile says.
		command += fmt.Sprintf(" --sleeping %s:%d:%d:%d", p.Step, took, p.ExpectMs, max(0, g.now().UnixMilli()-p.Began))
	}
	g.mu.Unlock()
	err := g.runInVM(probe, command, read)
	var refused *vmError
	if errors.As(err, &refused) && refused.code == 2 && command != vmBusy {
		// A devbox in the VM older than this gateway does not know --idle-secs, --sleeps-at or --sleeping (until the next
		// wake brings this release): ask it as it was asked before.
		err = g.runInVM(probe, vmBusy, read)
	}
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

// checkNow asks the VM what runs now, when it is awake and nothing else is under way, so that
// the status that follows is not a minute old.
func (g *Gateway) checkNow(ctx context.Context) {
	g.mu.Lock()
	// During the maintenance before a sleep too: an agent that begins calls it off at once.
	awake := g.vm == VMRunning && (g.phase == PhaseIdle || g.phase == PhaseMaintaining)
	if awake {
		g.vmBusy.askedAt = g.now()
	}
	g.mu.Unlock()
	if awake {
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
			g.log.Warn("sleep: the devbox did not say whether anything runs; it stays awake", "error", err)
		}
		return false
	}
	if !b.failedAt.IsZero() {
		g.log.Info("sleep: the devbox says again what runs", "after", g.now().Sub(b.failedAt).Round(time.Second).String())
	}
	b.last, b.err, b.failedAt = report, nil, time.Time{}
	// A key in a terminal the gateway does not relay as a pty, during the warning: the user's
	// own activity, at once, as a key in `ssh devbox` is.
	// Before the save of an idle sleep too (its maintenance, its last look): the sleep is called
	// off, as a key in `ssh devbox` calls it off. Never the user's own sleep, which they typed.
	beforeSave := g.sleeping != nil && g.sleeping.Step != "saving" && !g.sleepByOwner.Load()
	if report.Typed != nil && (g.warning.Load() != nil || beforeSave) {
		detail := report.Typed.String()
		g.lastActivity.Store(g.now().UnixMilli())
		g.noteActivity(g.now(), ActivitySSHVM, detail)
		g.keepAwake(detail)
		if beforeSave {
			g.callOff("you came back: " + detail)
		}
	}
	found := "nothing keeps the devbox awake"
	if report.Busy {
		found = "keeps the devbox awake: " + strings.Join(b.reasons(), ", ")
		g.noteActivity(g.now(), ActivityVMProgram, "in the devbox: "+strings.Join(b.reasons(), ", "))
		// An agent or a program that begins ends the warning; an agent at work calls off an idle
		// sleep's maintenance at once. The last look sees the rest itself.
		g.keepAwake("in the devbox: " + strings.Join(b.reasons(), ", "))
		if p := g.sleeping; p != nil && p.Step == "maintenance" && !g.sleepByOwner.Load() {
			for _, program := range report.Programs {
				if program.Agent && program.State == "working" {
					g.callOff("in the devbox: " + program.Name + " began working")
					break
				}
			}
		}
	}
	if found != g.found {
		text := found
		if evidence := b.evidence(); evidence != "" {
			text += " (" + evidence + ")"
		}
		g.decide(DecisionCheck, text)
		g.found = found
	} else {
		g.sameAgain(DecisionCheck)
	}
	g.leftovers(report)
	g.watchDisk(report)
	if report.SleepRequest != nil {
		request := *report.SleepRequest
		request.V = 1
		go g.askedToSleep(request, true) //nolint:gosec // the sleep asked for outlives the look that found it
	}
	if report.Busy {
		b.idleSince = time.Time{}
		return false
	}
	if b.idleSince.IsZero() {
		b.idleSince = g.now()
	}
	return true
}

// The VM's own disk: from vmDiskPush percent full the user's phone is told, once, until it is
// below vmDiskProblem again (the health problem, which `devbox busy` adds itself, starts there).
const (
	vmDiskProblem = 85
	vmDiskPush    = 90
)

// watchDisk keeps what the VM said of its disk, and tells the phone when it crosses
// vmDiskPush: at 100% agents, git and builds fail, and nothing else says so. The caller
// holds mu.
func (g *Gateway) watchDisk(report *BusyReport) {
	if report.Disk == nil {
		return
	}
	g.vmDisk = &VMDiskSeen{VMDisk: *report.Disk, At: g.now().UnixMilli()}
	percent := report.Disk.percent()
	switch {
	case percent < vmDiskProblem:
		g.vmDiskTold = false
	case percent >= vmDiskPush && !g.vmDiskTold:
		g.vmDiskTold = true
		text := fmt.Sprintf("%d%% full, %s free. At 100%% agents, git and builds fail. In the devbox, `devbox clean` frees build output and caches, and lists what takes the rest.", percent, gibText(report.Disk.Free))
		g.decide(DecisionCheck, "the phone was told: the devbox's disk is "+text)
		if s := g.settings(); s != nil && g.pushesTo(s) {
			g.sendPush(s.ntfy, push{title: "The devbox's disk is nearly full", body: text, priority: 4, tags: []string{"floppy_disk"}})
		}
	}
}

// gibText is bytes in GiB with one decimal, as devbox_core::pool::gib writes them.
func gibText(bytes int64) string {
	tenths := (bytes*10 + (1<<30)/2) / (1 << 30)
	return fmt.Sprintf("%d.%d GiB", tenths/10, tenths%10)
}

// stillIdle asks the VM one last time before an idle sleep stops it. When something runs, when
// it does not answer, or when the user was active meanwhile, it ends the sleep and returns false.
// A sleep the user requested is not called off by their own activity (typing `devbox sleep`
// is some), and one forced is called off only by a wake.
func (g *Gateway) stillIdle(ctx context.Context, done chan struct{}, asked, force bool) bool {
	idle := force || g.checkBusy(ctx)
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.endIfCalledOff(done) {
		return false // the user came back during the look: called off then, at once
	}
	s := g.settings()
	why := ""
	switch {
	case !idle && g.vmBusy.err != nil:
		why = "the devbox does not say whether anything runs"
	case !idle:
		why = "running: " + strings.Join(g.vmBusy.reasons(), ", ")
	case g.wakeDone != nil:
		why = "the user arrived"
	case !asked && s != nil && g.now().Sub(time.UnixMilli(g.lastActivity.Load())) < s.idle:
		why = "the user is active"
		if cause := g.lastCause(); cause != nil {
			why += " (" + cause.Detail + ")"
		}
	default:
		return true
	}
	g.log.Info("sleep: called off", "why", why)
	g.decide(DecisionCalledOff, "sleep called off: "+why)
	g.answerAsk("called-off", why)
	g.phase, g.stopDone, g.sleeping = PhaseIdle, nil, nil
	g.transitions++
	g.publishLocked()
	close(done)
	return false
}

// alertAwake tells the user's phone when only leftovers have kept the VM awake for long, and
// when the VM has not said for long whether anything runs. The caller holds mu.
func (g *Gateway) alertAwake(s *settings, now time.Time, gatewayIdle time.Duration) {
	b := &g.vmBusy
	if !g.pushesTo(s) || g.phase != PhaseIdle || g.vm != VMRunning {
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
				title: "devbox can't tell if anything is running", body: "It stays awake until it can. The devbox may be out of memory or stuck.",
				priority: 4, tags: []string{"warning"}, click: page,
			})
		}
		return // leftSince stays: what ran still runs, as far as anyone knows
	}

	// Leftovers are what keeps the VM awake when no agent is at work and the user is away. An
	// agent that has waited for its owner for a whole idle period is one, for this and nothing else.
	var left []Program
	working := false
	if b.last != nil {
		for _, program := range b.last.Programs {
			working = working || program.working(s.idle)
			if !program.Kept && program.keepsAwake() {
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
	g.log.Info("sleep: leftovers keep the devbox awake", "programs", strings.Join(lines, "; "))
	g.sendPush(s.ntfy, push{
		title: "devbox is still awake: " + what + " running", body: strings.Join(lines, "\n") + "\nTap to stop.",
		priority: 3, tags: []string{"bulb"}, click: page,
	})
}

// safetyNet tells the phone, at most once a day, when the VM has been awake for 6 hours with
// nobody connected (no session of the VM, no editor): whatever keeps it awake that devbox cannot
// tell from work. The caller holds mu.
func (g *Gateway) safetyNet(s *settings, now time.Time) {
	if !g.pushesTo(s) || g.phase != PhaseIdle || g.vm != VMRunning || g.upSince.IsZero() {
		return
	}
	since := g.presenceAt
	if since.Before(g.upSince) {
		since = g.upSince
	}
	if now.Sub(since) < safetyAfter || !g.safetyTold.IsZero() && now.Sub(g.safetyTold) < safetyAgain {
		return
	}
	g.safetyTold = now
	what := "nothing devbox can name"
	if reasons := g.vmBusy.reasons(); len(reasons) > 0 {
		what = strings.Join(reasons, ", ")
	} else if cause := g.lastCause(); cause != nil {
		what = cause.Detail
	}
	page := ""
	if host := s.host.HTTP.Host; host != nil {
		page = "https://" + *host + awakePath
	}
	g.decide(DecisionCheck, "awake "+ago(int64(now.Sub(since).Seconds()))+" with nobody connected; the phone was told: "+what)
	g.sendPush(s.ntfy, push{
		title:    "devbox has been awake " + waited(now.Sub(since)) + " with nobody connected",
		body:     "What keeps it awake: " + what + "\nTap to see it and stop it.",
		priority: 3, tags: []string{"zzz"}, click: page,
	})
}

// The safety net: awake this long with nobody connected is said, at most this often.
const (
	safetyAfter = 6 * time.Hour
	safetyAgain = 24 * time.Hour
)

// summary is the program in one line of an alert.
func (p Program) summary() string {
	line := p.Name
	if p.Dir != "" {
		line += " (" + p.Dir + ")"
	}
	if p.Agent && p.QuietSecs != nil && p.State != "working" {
		return line + ", waiting for you for " + ago(*p.QuietSecs)
	}
	if p.Agent && p.Doing != "" {
		return line + ", at work: running " + p.Doing
	}
	return line + ", running for " + ago(p.AgeSecs)
}

// ago is a time in seconds as people say it.
func ago(secs int64) string {
	switch {
	case secs < 60:
		return fmt.Sprintf("%ds", secs)
	case secs < 3600:
		return fmt.Sprintf("%dm", secs/60)
	case secs%3600 < 60:
		return fmt.Sprintf("%dh", secs/3600)
	}
	return fmt.Sprintf("%dh %02dm", secs/3600, secs%3600/60)
}

// Leftover is a program of a closed Rex terminal that stops at StopsAt, or was stopped at
// StoppedAt (Unix seconds), as `devbox busy --json` says.
type Leftover struct {
	ClosedAt  int64  `json:"closed_at"`
	ID        string `json:"id"`
	Name      string `json:"name"`
	StoppedAt int64  `json:"stopped_at"`
	StopsAt   int64  `json:"stops_at"`
}

// leftoverWarning is how long before a closed terminal's leftover stops the phone hears it.
const leftoverWarning = time.Hour

// leftovers tells the phone, once, an hour before a closed terminal's leftover stops, and
// records what was stopped. The caller holds mu.
func (g *Gateway) leftovers(report *BusyReport) {
	if g.leftoversTold == nil {
		g.leftoversTold = map[string]bool{}
	}
	now := g.now()
	at := func(secs int64) string { return clock(time.Unix(secs, 0)) }
	for _, left := range report.Leftovers {
		stops := time.Unix(left.StopsAt, 0)
		key := "warn " + left.ID
		if g.leftoversTold[key] || stops.Sub(now) > leftoverWarning || !stops.After(now) {
			continue
		}
		g.leftoversTold[key] = true
		closed := "at " + at(left.ClosedAt)
		if time.Unix(left.ClosedAt, 0).Local().YearDay() != stops.Local().YearDay() {
			closed = "yesterday at " + at(left.ClosedAt)
		}
		text := left.Name + " (from a Rex terminal closed " + closed + ") stops at " + at(left.StopsAt) + ". Keep it: `devbox awake keep " + left.ID + "`"
		g.decide(DecisionCheck, "the phone was told: "+text)
		if s := g.settings(); s != nil && g.pushesTo(s) {
			page := ""
			if host := s.host.HTTP.Host; host != nil {
				page = "https://" + *host + awakePath
			}
			g.sendPush(s.ntfy, push{title: "A closed terminal's program stops in an hour", body: text, priority: 3, tags: []string{"hourglass"}, click: page})
		}
	}
	for _, left := range report.LeftoversStopped {
		key := "stopped " + left.ID
		if g.leftoversTold[key] {
			continue
		}
		g.leftoversTold[key] = true
		g.decide(DecisionStopped, "stopped "+left.Name+", left running by a Rex terminal closed at "+at(left.ClosedAt)+"; devbox clean removes what it made")
	}
}

// answerVM tells `devbox sleep` in the VM what became of the sleep it asked for at at (Unix
// ms), and whether it began. An answer that cannot be given leaves the command to say it had
// none in time. With progress, the answer says the sleep's step, when it began and how long it
// is expected to take, all in the gateway's clock with its "now" beside them: the VM's clock
// may be off, and `devbox sleep` counts from the gateway's.
func (g *Gateway) answerVM(at int64, text string, began bool, progress *SleepProgress) {
	fields := map[string]any{"at": at, "text": text, "began": began}
	if progress != nil {
		fields["step"], fields["step_began"], fields["now"] = progress.Step, progress.StepBegan, g.now().UnixMilli()
		if progress.ExpectMs > 0 {
			fields["expect_ms"] = progress.ExpectMs
		}
	}
	answer, err := json.Marshal(fields)
	if err != nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*g.t.ProbeTimeout)
	defer cancel()
	if err := g.runInVMWith(ctx, vmAnswer, bytes.NewReader(answer), nil); err != nil {
		g.log.Info("sleep: the devbox was not told the answer to its request", "error", err)
	}
}

// heedLoop keeps one `devbox nudge --wait` waiting in the VM while it is awake. Whatever in the
// VM asks the gateway for something (`devbox sleep`, a program kept or stopped, an agent saying it
// works or waits, leftovers cleaned) pokes it; the command answers at once, and the gateway asks
// the VM afresh, as `?fresh=1` does, rather than at its next look. A devbox in the VM older than
// the poke, or no answer, leaves the look every BusyPoll, which goes on regardless.
func (g *Gateway) heedLoop(ctx context.Context) {
	after := ""
	var unknownAt uint64 // one more than the transitions count at which the VM's devbox did not know the poke
	for ctx.Err() == nil {
		g.mu.Lock()
		awake, at := g.vm == VMRunning && (g.phase == PhaseIdle || g.phase == PhaseMaintaining), g.transitions
		g.mu.Unlock()
		if !awake || g.sshd.Load() == nil || at+1 == unknownAt {
			pause(ctx, max(g.t.Probe, g.t.Poll))
			continue
		}
		command := vmNudge + strconv.Itoa(int(g.t.NudgeWait.Seconds()))
		if after != "" {
			command += " --after " + after
		}
		wait, cancel := context.WithTimeout(ctx, g.t.NudgeWait+2*g.t.ProbeTimeout)
		// A sleep or wake meanwhile ends the wait: a frozen VM answers nothing, and after the
		// wake the gateway asks again.
		go func() {
			for wait.Err() == nil {
				pause(wait, g.t.Probe)
				g.mu.Lock()
				moved := g.transitions != at
				g.mu.Unlock()
				if moved {
					cancel()
				}
			}
		}()
		nudged, quiet := "", false
		err := g.runInVM(wait, command, func(line []byte) {
			if stamp, ok := strings.CutPrefix(string(line), "nudged "); ok {
				nudged = stamp
			}
			quiet = quiet || string(line) == "quiet"
		})
		cancel()
		var refused *vmError
		switch {
		case nudged != "":
			after = nudged
			g.checkNow(ctx)
		case errors.As(err, &refused) && refused.code == 2:
			// A devbox older than the poke: the next wake brings this release.
			unknownAt = at + 1
		case (err != nil || !quiet) && ctx.Err() == nil:
			// No answer, or not one of the poke's: the look every BusyPoll stays.
			pause(ctx, max(g.t.BusyPoll, g.t.Poll))
		}
	}
}

// pause waits for d, or until ctx is done.
func pause(ctx context.Context, d time.Duration) {
	timer := time.NewTimer(d)
	defer timer.Stop()
	select {
	case <-ctx.Done():
	case <-timer.C:
	}
}
