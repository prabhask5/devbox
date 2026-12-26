package gateway_test

import (
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/gateway"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

// The sleep's lifecycle, held to ARCHITECTURE.md § Sleep and wake: its table of states × events is
// read here, and each cell is one test. A cell reads
//
//	→ **state**[, then **state**]: prose with "texts in quotes"
//
// The first state is the lifecycle right after the event; the second is where it ends when
// nothing else happens (the warning's minute passes, the maintenance and the save end). Every
// text in quotes must be on a surface: the history (`status --why`), what the terminals in the
// VM were told, the screen of the client that made the event, or the status (the page reads it).
// A cell that begins with — says why the event cannot meet the state, and is no test.

// lifeStates and lifeEvents are the table's rows and columns, in its order.
var (
	lifeStates = []string{gateway.LifeAwake, gateway.LifeCountdown, gateway.LifeWarning, gateway.LifeMaintenance, gateway.LifeLastLook, gateway.LifeSaving, gateway.LifeAsleep, gateway.LifeWaking}
	lifeEvents = []string{
		"a click or a key on the page", "a manual `ssh devbox`", "Rex reconnecting", "typing in an open terminal",
		"an agent starting or working", "a program starting", "`devbox sleep` in the devbox", "`devbox sleep --yes` on the server",
		"`devbox sleep --if-idle` on the server", "`devbox up` or `update`", "a server reboot", "the pool full", "the save failing",
	}
)

// lifeCell is one cell of the table.
type lifeCell struct {
	state, event string
	first, then  string   // the lifecycle after the event, and where it ends ("" when the cell does not say)
	said         []string // the texts in quotes
	never        string   // why it cannot happen, for a cell that is no test
}

// lifeTable reads the table between the lifecycle markers of docs/architecture/sleep-and-wake.md.
func lifeTable(t *testing.T) []lifeCell {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("..", "..", "..", "docs", "architecture", "sleep-and-wake.md"))
	if err != nil {
		t.Fatal(err)
	}
	_, after, found := strings.Cut(string(data), "<!-- lifecycle:events -->")
	table, _, closed := strings.Cut(after, "<!-- /lifecycle:events -->")
	if !found || !closed {
		t.Fatal("docs/architecture/sleep-and-wake.md has no lifecycle:events table")
	}
	cell := regexp.MustCompile(`^→ \*\*([a-z ]+)\*\*(?:, then \*\*([a-z ]+)\*\*)?: (.+)$`)
	quoted := regexp.MustCompile(`"([^"]+)"`)
	var cells []lifeCell
	var rows []string
	for _, line := range strings.Split(strings.TrimSpace(table), "\n") {
		fields := strings.Split(strings.Trim(strings.TrimSpace(line), "|"), " | ")
		for i := range fields {
			fields[i] = strings.TrimSpace(fields[i])
		}
		switch {
		case len(rows) == 0 && len(cells) == 0 && strings.HasPrefix(fields[0], "State"):
			if !slices.Equal(fields[1:], lifeEvents) {
				t.Fatalf("the table's events:\n%q\nwant\n%q", fields[1:], lifeEvents)
			}
			continue
		case strings.HasPrefix(fields[0], "---"):
			continue
		}
		state := strings.Trim(fields[0], "*")
		rows = append(rows, state)
		if len(fields) != len(lifeEvents)+1 {
			t.Fatalf("the row of %q has %d cells, want %d", state, len(fields)-1, len(lifeEvents))
		}
		for i, text := range fields[1:] {
			c := lifeCell{state: state, event: lifeEvents[i]}
			if why, no := strings.CutPrefix(text, "— "); no {
				c.never = why
			} else if m := cell.FindStringSubmatch(text); m != nil {
				c.first, c.then = m[1], m[2]
				for _, q := range quoted.FindAllStringSubmatch(m[3], -1) {
					c.said = append(c.said, q[1])
				}
			} else {
				t.Fatalf("the cell of %q × %q is not in the table's form: %q", state, c.event, text)
			}
			cells = append(cells, c)
		}
	}
	if !slices.Equal(rows, lifeStates) {
		t.Fatalf("the table's states: %q, want %q", rows, lifeStates)
	}
	return cells
}

// lifeRun is one gateway brought to a state of the lifecycle.
type lifeRun struct {
	t        *testing.T
	h        *harness
	timings  func(*gateway.Timings)
	busy     atomic.Pointer[string] // what `devbox busy` answers; nil: nothing runs
	told     syncBuffer             // what `devbox nudge --tell` wrote on the terminals
	maintain chan struct{}          // closed: the maintenance ends
	look     chan struct{}          // closed: the last look is answered
	save     chan struct{}          // closed: Incus ends the save, for a cell that acts during it
	once     map[string]*sync.Once
	looking  atomic.Bool // the maintenance ended: `busy` is held while the last look lasts
	asked    atomic.Bool // a held `busy` arrived
	terminal io.Writer   // an open terminal of the VM, when the state has one
	clock    func()      // lets a held wake go on
	stopped  bool        // the gateway was restarted: nothing of the old one goes on
	owner    requestOption
	seen     map[string]struct{} // every line a surface has said since the start
	screens  []*syncBuffer       // the screens of the event's own clients, which go on being drawn
	// What Incus had been asked when the terminals were told of the save: nothing, if they heard
	// it before they dropped.
	stopsWhenTold atomic.Int32
	// The notices that came as a warning (`--tell --warning`): the VM says a key typed in any
	// terminal only while one holds.
	warnings syncBuffer
}

func (r *lifeRun) release(gate string) {
	r.once[gate].Do(func() {
		switch gate {
		case "maintain":
			close(r.maintain)
		case "look":
			close(r.look)
		case "save":
			close(r.save)
		}
	})
}

// settled waits until nothing writes the gateway's state any more. A gateway that was restarted
// in the middle of a sleep or a wake is a process that died; here its goroutines live on, and
// once let go they end what they began. That is waited for, so that nothing writes into the
// test's directory while it is removed.
func (r *lifeRun) settled() {
	r.h.incus.SetDelays(0, 0)
	stamp := func() string {
		var all strings.Builder
		entries, _ := os.ReadDir(r.h.stateDir)
		for _, entry := range entries {
			if info, err := entry.Info(); err == nil {
				fmt.Fprintf(&all, "%s %d %d\n", entry.Name(), info.Size(), info.ModTime().UnixNano())
			}
		}
		return all.String()
	}
	last, since := stamp(), time.Now()
	for deadline := time.Now().Add(6 * time.Second); time.Now().Before(deadline) && time.Since(since) < 400*time.Millisecond; {
		time.Sleep(20 * time.Millisecond)
		if now := stamp(); now != last {
			last, since = now, time.Now()
		}
	}
}

// A program that is no agent, as `devbox busy --json` says it.
const lifeProgram = `{"alerts":{"after_secs":7200,"again_secs":21600},"busy":true,"idle_secs":0,"programs":[{"age_secs":5,"agent":false,"beside_agent":false,"dir":"","id":"5151-100","keeps_awake":true,"kept":false,"name":"cargo","pid":5151,"processes":1,"rss_kb":400,"state":"","terminal":"pts/4","why":""}],"reasons":[{"comm":"cargo","kind":"terminal","pid":5151,"tty":"pts/4"}],"v":1}`

func (r *lifeRun) life() string { return r.h.status().Lifecycle }

// reached waits for the lifecycle to be state, and says what it is and what was said if not.
func (r *lifeRun) reached(state string) {
	r.t.Helper()
	deadline := time.Now().Add(8 * time.Second)
	for {
		r.read("")
		if r.life() == state {
			return
		}
		if time.Now().After(deadline) {
			r.t.Fatalf("the lifecycle is %q, want %q:\n%s", r.life(), state, r.all())
		}
		time.Sleep(3 * time.Millisecond)
	}
}

// says waits until a surface has said every text.
func (r *lifeRun) says(texts []string) {
	r.t.Helper()
	deadline := time.Now().Add(4 * time.Second)
	for {
		r.read("")
		all := r.all()
		missing := slices.DeleteFunc(slices.Clone(texts), func(text string) bool { return strings.Contains(all, text) })
		if len(missing) == 0 {
			return
		}
		if time.Now().After(deadline) {
			r.t.Fatalf("no surface says %q:\n%s", missing, all)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func (r *lifeRun) all() string {
	lines := make([]string, 0, len(r.seen))
	for line := range r.seen {
		lines = append(lines, line)
	}
	slices.Sort(lines)
	return strings.Join(lines, "\n")
}

// reach starts a gateway and brings it to state, for event (a save that fails is told to before
// it begins). A save goes on until it is released.
func reach(t *testing.T, state, event string) *lifeRun {
	t.Helper()
	r := &lifeRun{t: t, maintain: make(chan struct{}), look: make(chan struct{}), save: make(chan struct{}), once: map[string]*sync.Once{"maintain": {}, "look": {}, "save": {}}, seen: map[string]struct{}{}}
	r.timings = func(timings *gateway.Timings) {
		timings.Warn = time.Minute
		timings.SaveWatch = 30 * time.Millisecond
		timings.ProbeTimeout = 8 * time.Second // a held look is not a VM that does not answer, however slow the machine
	}
	options := []option{withFakeClock(), withTimings(r.timings)}
	asleep := state == gateway.LifeAsleep || state == gateway.LifeWaking
	if asleep {
		options = append(options, stoppedVM(true))
	}
	h := start(t, options...)
	r.h = h
	h.incus.SetPool("default", "zfs", "", 100*gib, 40*gib)
	r.owner = cookie(signedCookie(t, h.now().Add(24*time.Hour)))
	t.Cleanup(func() {
		if r.clock != nil {
			r.clock()
		}
		r.release("maintain")
		r.release("look")
		r.release("save")
		if r.stopped {
			r.h.shutdown() // the new gateway first: it writes its state as long as it runs
			r.settled()
		}
	})
	idle := readContract(t, "busy.idle.json")
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, stdin io.Reader, stdout, _ io.Writer) uint32 {
		switch {
		case args[0] == "busy":
			// Held as long as the last look lasts: the look's own question and any the poll
			// asks beside it, which must not take the hold from it. A sleep that is called
			// off, or the gateway restarted, lets them go.
			for held := r.looking.Load(); held; {
				r.asked.Store(true)
				select {
				case <-r.look:
					held = false
				case <-time.After(5 * time.Millisecond):
					held = !strings.Contains(h.logs.String(), "sleep: called off")
				}
			}
			out := idle
			if said := r.busy.Load(); said != nil {
				out = *said
			}
			_, _ = io.WriteString(stdout, out)
		case args[0] == "nudge" && slices.Contains(args, "--tell"):
			if slices.Contains(args, "--sleeping") {
				r.stopsWhenTold.Store(int32(len(h.incus.StateChanges())) + 1)
			}
			text, _ := io.ReadAll(stdin)
			_, _ = r.told.Write(text)
			if slices.Contains(args, "--warning") {
				_, _ = r.warnings.Write(text)
			}
			_, _ = io.WriteString(stdout, `{"told":1,"v":1}`+"\n")
		case args[0] == "nudge" && slices.Contains(args, "--answer"):
			_, _ = io.Copy(&r.told, stdin)
		case args[0] == "nudge":
			return 2 // as a devbox older than the poke: the gateway asks at every poll
		case args[0] == "maintain":
			<-r.maintain
			r.looking.Store(true)
			_, _ = io.WriteString(stdout, `{"due":false,"last":0,"ran":false,"v":1}`+"\n")
		case args[0] == "wake":
			_, _ = io.WriteString(stdout, readContract(t, "wake.synced.jsonl"))
		}
		return 0
	})
	if asleep {
		h.incus.SetDelays(1500*time.Millisecond, 0) // a wake long enough to be seen, and acted in
		r.reached(gateway.LifeAsleep)
		if state == gateway.LifeWaking {
			reachedClock, release := h.logs.holdAt("Set the devbox's clock")
			r.clock = release
			r.click()
			<-reachedClock
			r.reached(gateway.LifeWaking)
		}
		return r
	}
	if state == gateway.LifeAwake {
		program := lifeProgram
		r.busy.Store(&program)
	}
	h.awake()
	h.pool("seen", func(p gateway.Pool) bool { return p.FreeBytes == int(60*gib) })
	// A terminal of the VM, open before anything: typing in it is the user's.
	session, err := h.mustSSH(h.pair()).NewSession()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = session.Close() })
	var screen syncBuffer
	session.Stdout = &screen
	r.terminal, _ = session.StdinPipe()
	if err := session.RequestPty("xterm-256color", 40, 120, ssh.TerminalModes{}); err != nil {
		t.Fatal(err)
	}
	if err := session.Shell(); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the open terminal's shell", func() bool { return strings.Contains(screen.String(), "Welcome to the fake VM") })
	if state == gateway.LifeAwake || state == gateway.LifeCountdown {
		r.reached(state)
		return r
	}
	h.clock.Advance(14*time.Minute + 30*time.Second)
	r.reached(gateway.LifeWarning)
	if state == gateway.LifeWarning {
		return r
	}
	h.incus.SetDelays(0, 1200*time.Millisecond) // the save, long enough to act during it
	h.clock.Advance(61 * time.Second)
	r.reached(gateway.LifeMaintenance)
	if state == gateway.LifeMaintenance {
		return r
	}
	measured := func() (n int) {
		for _, request := range h.incus.Requests() {
			if strings.HasPrefix(request.Path, "/1.0/storage-pools/") && strings.HasSuffix(request.Path, "/resources") {
				n++
			}
		}
		return n
	}
	before := measured()
	r.release("maintain")
	r.reached(gateway.LifeLastLook)
	// The room for the save is measured first, and only then is the devbox asked.
	eventually(t, "the room for the save to be measured", func() bool { return measured() > before })
	eventually(t, "the last look to ask the devbox", func() bool { return r.asked.Load() })
	if state == gateway.LifeLastLook {
		return r
	}
	if event == "the save failing" {
		h.incus.Fail(incusfake.FailStop, "Instance is busy running a backup")
		r.release("look")
		return r
	}
	h.incus.SetDelays(0, 0)
	h.incus.HoldStops(r.save)
	r.release("look")
	r.reached(gateway.LifeSaving)
	return r
}

// click is a click or a key on the page that is shown: the editor while the VM is awake (its
// traffic, and the bar's own answer during the warning), else the boot screen's Wake it.
func (r *lifeRun) click() string {
	h := r.h
	switch r.life() {
	case gateway.LifeAwake, gateway.LifeCountdown, gateway.LifeWarning:
		h.get(codeHost, "/", page, r.owner)
		return h.do("POST", codeHost, "/__devbox/keep-awake", "{}", jsonBody, r.owner).body
	}
	return h.do("POST", codeHost, "/__devbox/wake", "{}", jsonBody, r.owner).body
}

// session opens a session on a new connection, with a terminal or without, presses Enter when
// it is told to, and returns what it was shown.
func (r *lifeRun) session(pty bool) string {
	client := r.h.mustSSH(r.h.pair())
	session, err := client.NewSession()
	if err != nil {
		r.t.Fatal(err)
	}
	r.t.Cleanup(func() { _ = session.Close() })
	screen := &syncBuffer{}
	r.screens = append(r.screens, screen)
	session.Stdout = screen
	stdin, _ := session.StdinPipe()
	if pty {
		if err := session.RequestPty("xterm-256color", 40, 120, ssh.TerminalModes{}); err != nil {
			r.t.Fatal(err)
		}
		err = session.Shell()
	} else {
		err = session.Start("rex server status")
	}
	if err != nil {
		r.t.Fatal(err)
	}
	deadline := time.Now().Add(1500 * time.Millisecond)
	if !pty {
		deadline = time.Now().Add(400 * time.Millisecond)
	}
	pressed := false
	for time.Now().Before(deadline) {
		shown := screen.String()
		if pty && !pressed && strings.Contains(shown, "Press Enter") {
			_, _ = io.WriteString(stdin, "\r")
			pressed = true
			deadline = time.Now().Add(600 * time.Millisecond)
		}
		if strings.Contains(shown, "Welcome to the fake VM") {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}
	if !pty && screen.String() == "" {
		return "no byte"
	}
	return screen.String()
}

func (r *lifeRun) sleepOnHost(ifIdle bool) {
	at := r.h.now().UnixMilli()
	request := fmt.Sprintf(`{"v":1,"at":%d,"force":%t,"if_idle":%t,"by":"devbox sleep (a test)"}`, at, !ifIdle, ifIdle)
	r.h.writeFile(filepath.Join(r.h.configDir, "sleep-request.json"), request+"\n", 0o644)
	eventually(r.t, "the gateway to take the request", func() bool {
		asked := r.h.status().SleepAsked
		return asked != nil && asked.At == at
	})
}

func (r *lifeRun) restart() {
	r.stopped = true
	r.h.shutdown()
	r.release("look") // the old gateway's look is gone with it
	r.release("save") // Incus ends it by itself
	r.h.run(r.h.clock, func() gateway.Timings { timings := testTimings(); r.timings(&timings); return timings }())
}

// event makes the event of a column, and returns what its own client was shown.
func (r *lifeRun) event(event string) string {
	h := r.h
	switch event {
	case "a click or a key on the page":
		return r.click()
	case "a manual `ssh devbox`":
		return r.session(true)
	case "Rex reconnecting":
		return r.session(false)
	case "typing in an open terminal":
		_, _ = io.WriteString(r.terminal, "x")
	case "an agent starting or working":
		agent := readContract(r.t, "busy.busy.json")
		r.busy.Store(&agent)
	case "a program starting":
		program := lifeProgram
		r.busy.Store(&program)
	case "`devbox sleep` in the devbox":
		var report map[string]any
		said := readContract(r.t, "busy.idle.json")
		if now := r.busy.Load(); now != nil {
			said = *now
		}
		_ = json.Unmarshal([]byte(said), &report)
		report["sleep_request"] = map[string]any{"at": h.now().UnixMilli(), "force": true, "if_idle": false}
		data, _ := json.Marshal(report)
		asked := string(data)
		r.busy.Store(&asked)
	case "`devbox sleep --yes` on the server":
		r.sleepOnHost(false)
	case "`devbox sleep --if-idle` on the server":
		r.sleepOnHost(true)
	case "`devbox up` or `update`":
		r.restart()
	case "a server reboot":
		// Incus stops every instance that runs as the host goes down, without its memory; one
		// that sleeps keeps the memory it saved.
		r.stopped = true
		h.shutdown()
		r.release("look")
		if status, _ := h.incus.Instance("devbox"); status == "Running" {
			h.incus.SetInstance("devbox", "Stopped", false)
		}
		r.release("save")
		h.run(h.clock, func() gateway.Timings { timings := testTimings(); r.timings(&timings); return timings }())
	case "the pool full":
		h.incus.SetPool("default", "zfs", "", 100*gib, 99*gib)
		if h.status().Phase == gateway.PhaseIdle { // it measures the pool between sleeps and wakes, and before a save
			eventually(r.t, "the gateway to see the full pool", func() bool {
				pool := h.status().Pool
				return pool != nil && pool.Low
			})
		}
	case "the save failing":
		// Told to fail before it began (reach).
	default:
		r.t.Fatalf("no such event: %s", event)
	}
	return ""
}

// goesOn lets what was held go on, so that the state ends where it does when nothing else
// happens.
func (r *lifeRun) goesOn(cell lifeCell) {
	if r.stopped {
		return
	}
	switch cell.state {
	case gateway.LifeWarning:
		if r.life() == gateway.LifeWarning {
			r.h.clock.Advance(61 * time.Second)
		}
	case gateway.LifeWaking:
		r.clock()
	case gateway.LifeSaving:
		// The save goes on until the gateway has taken the event up: what it says of it, or the
		// wake it promises for after the save.
		if cell.then == gateway.LifeAsleep {
			// (That the request is asleep is said when it is.)
			r.says(slices.DeleteFunc(slices.Clone(cell.said), func(text string) bool { return text == "asked: asleep" }))
		} else {
			eventually(r.t, "the wake after the save to be promised", func() bool {
				sleeping := r.h.status().Sleeping
				return sleeping != nil && sleeping.WakesAfter != ""
			})
			r.read("")
		}
	}
	r.release("maintain")
	r.release("look")
	r.release("save")
}

// read reads everything the user can read, now: the history (`status --why`), what the
// terminals were told, the status (the page's, and `devbox status`'s) and health, and the
// event's own client.
func (r *lifeRun) read(client string) {
	add := func(line string) {
		if line = strings.TrimSpace(line); line != "" {
			r.seen[line] = struct{}{}
		}
	}
	for _, screen := range r.screens {
		client += "\n" + screen.String()
	}
	for _, line := range strings.Split(client+"\n"+r.told.String(), "\n") {
		add(strings.ReplaceAll(line, `\"`, `"`))
	}
	for _, decision := range r.h.decisions() {
		add(decision.Kind + " " + decision.Text)
	}
	now := r.h.status()
	if asked := now.SleepAsked; asked != nil {
		add("asked: " + asked.State + " " + asked.Why)
	}
	if sleeping := now.Sleeping; sleeping != nil && sleeping.WakesAfter != "" {
		add("wakes after the save: " + sleeping.WakesAfter)
	}
	if idle := now.Idle; idle != nil && idle.LastActivity != nil {
		add("last activity: " + idle.LastActivity.Detail)
	}
	if now.Warning != nil {
		add("warning: " + now.Warning.Text)
	}
	if now.KeptAwake != nil {
		add("kept awake: " + now.KeptAwake.Text)
	}
	add("health: " + strings.Join(r.h.health().Problems, "; "))
}

func TestTheSleepsLifecycleIsItsTableInTheArchitecture(t *testing.T) {
	cells := lifeTable(t)
	tests := 0
	for _, cell := range cells {
		if cell.never != "" {
			continue
		}
		tests++
		t.Run(cell.state+" × "+cell.event, func(t *testing.T) {
			t.Parallel()
			r := reach(t, cell.state, cell.event)
			client := r.event(cell.event)
			if cell.state == gateway.LifeLastLook && !r.stopped {
				if cell.event == "typing in an open terminal" {
					// The key is on its way through the gateway: a look answered before it
					// arrived would find nobody there, and the save would begin.
					eventually(t, "the key to reach the gateway", func() bool {
						return hasDecision(r.h.decisions(), gateway.DecisionCalledOff, "typing in a terminal of the devbox")
					})
				}
				r.release("look") // the look's answer, with the event in it
			}
			if cell.state == gateway.LifeAwake && cell.event == "typing in an open terminal" {
				// A program is at work, and each look at it is the newest cause of the countdown a few
				// milliseconds later: `devbox status` may never be seen to name the key. The journal does.
				const key = "idle countdown restarted: typing in a terminal of the devbox"
				eventually(t, "the journal to name the key", func() bool { return strings.Contains(r.h.logs.String(), key) })
				r.seen[key] = struct{}{}
			}
			r.read(client)
			r.reached(cell.first)
			if cell.then != "" {
				r.goesOn(cell)
				r.reached(cell.then)
			}
			r.says(cell.said)
		})
	}
	t.Logf("%d cells, %d of them tests, %d that cannot happen", len(cells), tests, len(cells)-tests)
	if len(cells) != len(lifeStates)*len(lifeEvents) {
		t.Errorf("%d cells, want %d", len(cells), len(lifeStates)*len(lifeEvents))
	}
}

// warned starts a gateway whose VM is awake and idle, with the warning on, a terminal's worth of
// `devbox nudge --tell` recorded, and brings it to the warning.
func warned(t *testing.T) (*harness, *atomic.Pointer[string], *syncBuffer, io.Writer) {
	t.Helper()
	return warnedWith(t, `{"told":2,"v":1}`+"\n", nil)
}

// warnedWith is [warned] with what `devbox nudge --tell` answers (nothing, as a devbox from
// before it counted), and, with poke, a `devbox nudge --wait` that answers when it is sent to.
func warnedWith(t *testing.T, tellSays string, poke chan struct{}) (*harness, *atomic.Pointer[string], *syncBuffer, io.Writer) {
	t.Helper()
	h := start(t, withFakeClock(), withTimings(func(timings *gateway.Timings) { timings.Warn = time.Minute }))
	var busy atomic.Pointer[string]
	told := &syncBuffer{}
	idle := readContract(t, "busy.idle.json")
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, stdin io.Reader, stdout, _ io.Writer) uint32 {
		switch {
		case args[0] == "busy":
			out := idle
			if said := busy.Load(); said != nil {
				out = *said
			}
			_, _ = io.WriteString(stdout, out)
		case args[0] == "nudge" && slices.Contains(args, "--tell"):
			_, _ = io.Copy(told, stdin)
			// How it was run, for the tests that hold the warning's seconds.
			_, _ = io.WriteString(told, "["+strings.Join(args, " ")+"]\n")
			_, _ = io.WriteString(stdout, tellSays)
		case args[0] == "nudge" && poke != nil && slices.Contains(args, "--wait"):
			select {
			case <-poke:
				_, _ = io.WriteString(stdout, "nudged 1790000000000.1\n")
			case <-time.After(2 * time.Second):
				_, _ = io.WriteString(stdout, "quiet\n")
			}
		case args[0] == "nudge":
			return 2
		case args[0] == "maintain":
			_, _ = io.WriteString(stdout, `{"due":false,"last":0,"ran":false,"v":1}`+"\n")
		case args[0] == "wake":
			_, _ = io.WriteString(stdout, readContract(t, "wake.synced.jsonl"))
		}
		return 0
	})
	h.awake()
	// A terminal of the VM, open since before the warning.
	session, err := h.mustSSH(h.pair()).NewSession()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = session.Close() })
	var screen syncBuffer
	session.Stdout = &screen
	terminal, _ := session.StdinPipe()
	if err := session.RequestPty("xterm-256color", 40, 120, ssh.TerminalModes{}); err != nil {
		t.Fatal(err)
	}
	if err := session.Shell(); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the terminal's shell", func() bool { return strings.Contains(screen.String(), "Welcome to the fake VM") })
	h.clock.Advance(14*time.Minute + 15*time.Second)
	eventually(t, "the warning", func() bool { return h.status().Warning != nil })
	return h, &busy, told, terminal
}

// 60 s before an idle sleep every terminal and the page are told, with the
// seconds and the reason, and it is a state of its own in the status. A key in a terminal, a
// click on the page and an agent that begins each cancel it, and every surface says so.
func TestAWarningIsCancelledByAKeyAClickAndAnAgent(t *testing.T) {
	const warning = "devbox goes to sleep in 60s (idle 15m): press any key to keep it awake"
	for name, act := range map[string]func(t *testing.T, h *harness, busy *atomic.Pointer[string], terminal io.Writer) string{
		"a key in a terminal": func(_ *testing.T, _ *harness, _ *atomic.Pointer[string], terminal io.Writer) string {
			_, _ = io.WriteString(terminal, "x")
			return "typing in a terminal of the devbox (laptop)"
		},
		"a click on the page": func(t *testing.T, h *harness, _ *atomic.Pointer[string], _ io.Writer) string {
			owner := cookie(signedCookie(t, h.now().Add(24*time.Hour)))
			if resp := h.do("POST", codeHost, "/__devbox/keep-awake", "{}", jsonBody, owner); resp.code/100 != 2 {
				t.Fatalf("the bar's answer: HTTP %d %s", resp.code, resp.body)
			}
			return "a key or a click on the editor page"
		},
		"an agent that begins": func(t *testing.T, _ *harness, busy *atomic.Pointer[string], _ io.Writer) string {
			busy.Store(busyNow(t))
			return "in the devbox: claude"
		},
	} {
		t.Run(name, func(t *testing.T) {
			t.Parallel()
			h, busy, told, terminal := warned(t)
			status := h.status()
			if status.Lifecycle != gateway.LifeWarning || status.Warning.Text != warning || status.Warning.Reason != "idle 15m" ||
				status.Warning.SleepsAt-status.Warning.Began != 60_000 {
				t.Fatalf("the warning: lifecycle %q, %+v", status.Lifecycle, status.Warning)
			}
			eventually(t, "the terminals to be told", func() bool { return strings.Contains(told.String(), warning) })
			why := act(t, h, busy, terminal)
			eventually(t, "it to be kept awake", func() bool { return h.status().Warning == nil && h.status().KeptAwake != nil })
			kept := h.status().KeptAwake
			if !strings.Contains(kept.Why, why) || !strings.HasPrefix(kept.Text, "devbox was kept awake: ") {
				t.Errorf("kept awake: %+v, want its cause to name %q", kept, why)
			}
			eventually(t, "the terminals to hear it was kept awake", func() bool { return strings.Contains(told.String(), kept.Text) })
			if !hasDecision(h.decisions(), gateway.DecisionWarned, warning) || !hasDecision(h.decisions(), gateway.DecisionKeptAwake, "kept awake: "+kept.Why) {
				t.Errorf("the history: %+v", h.decisions())
			}
			// The minute passes: it does not sleep, and a whole idle period began.
			h.clock.Advance(61 * time.Second)
			never(t, "a sleep after it was kept awake", func() bool { return h.status().Sleeping != nil || h.asleep() })
			if strings.Count(told.String(), warning) != 1 {
				t.Errorf("warned again:\n%s", told.String())
			}
		})
	}
}

// A warning never says "warned every terminal and the page" when no terminal showed it. The
// history's entry says how many terminals the VM told, and that
// only the page was warned when it told none or did not say; the notice carries the warning's
// seconds, during which the VM says a key in any terminal.
func TestAWarningSaysHowManyTerminalsItReached(t *testing.T) {
	const warning = "devbox goes to sleep in 60s (idle 15m): press any key to keep it awake"
	for name, c := range map[string]struct{ tellSays, want string }{
		"two terminals":              {`{"told":2,"v":1}` + "\n", "warned 2 terminals and the page: " + warning},
		"one terminal":               {`{"told":1,"v":1}` + "\n", "warned 1 terminal and the page: " + warning},
		"no shell at its prompt":     {`{"told":0,"v":1}` + "\n", "warned the page only: no terminal in the devbox has a shell at its prompt: " + warning},
		"a devbox that does not say": {"", "warned the page only: the devbox did not say that it told its terminals: " + warning},
	} {
		t.Run(name, func(t *testing.T) {
			t.Parallel()
			h, _, told, _ := warnedWith(t, c.tellSays, nil)
			eventually(t, "the history to say whom the warning reached", func() bool {
				return hasDecision(h.decisions(), gateway.DecisionWarned, c.want)
			})
			if hasDecision(h.decisions(), gateway.DecisionWarned, "every terminal") {
				t.Errorf("the history: %+v", h.decisions())
			}
			if !strings.Contains(told.String(), "[nudge --tell --warning 60]") {
				t.Errorf("the notice was run as:\n%s", told.String())
			}
			if c.tellSays != "" && !strings.Contains(h.logs.String(), "told the terminals in the devbox") {
				t.Errorf("the journal does not say how many terminals were told:\n%s", h.logs.String())
			}
		})
	}
}

// A key in a Rex tab during the warning does not wait for the gateway's next count of forwarded
// bytes, which can be seconds before the sleep. The VM pokes the gateway when a
// key is typed in any of its terminals during the warning, and `devbox busy` names the terminal:
// it is kept awake at once, by name, for a terminal of Rex's, the editor's and any other.
func TestAKeyInATerminalTheGatewayDoesNotRelayKeepsItAwakeAtOnce(t *testing.T) {
	for of, why := range map[string]string{
		"rex":      "typing in a Rex terminal (pts/2)",
		"editor":   "typing in a terminal of the editor (pts/2)",
		"terminal": "typing in a terminal of the devbox (pts/2)",
	} {
		t.Run(of, func(t *testing.T) {
			t.Parallel()
			poke := make(chan struct{}, 1)
			h, busy, told, _ := warnedWith(t, `{"told":1,"v":1}`+"\n", poke)
			typed := strings.Replace(readContract(t, "busy.typed.json"), `"of":"rex"`, `"of":"`+of+`"`, 1)
			busy.Store(&typed)
			poke <- struct{}{} // the VM's `nudge --wait` saw the key
			eventually(t, "it to be kept awake", func() bool { return h.status().Warning == nil && h.status().KeptAwake != nil })
			if kept := h.status().KeptAwake; kept.Why != why {
				t.Errorf("kept awake: %+v, want %q", kept, why)
			}
			if !hasDecision(h.decisions(), gateway.DecisionKeptAwake, "kept awake: "+why) {
				t.Errorf("the history: %+v", h.decisions())
			}
			eventually(t, "the terminals to hear it", func() bool { return strings.Contains(told.String(), "devbox was kept awake: "+why) })
			if cause := h.status().Idle.LastActivity; cause == nil || cause.Kind != gateway.ActivityKept {
				t.Errorf("the last activity: %+v", cause)
			}
			// The same answer after the warning (the VM has not heard yet) restarts nothing.
			h.clock.Advance(61 * time.Second)
			never(t, "a sleep after it was kept awake", func() bool { return h.status().Sleeping != nil || h.asleep() })
		})
	}
}

// The user's own sleeps do not warn: they asked for it.
func TestTheOwnersOwnSleepIsNotWarned(t *testing.T) {
	h := start(t, withFakeClock(), withTimings(func(timings *gateway.Timings) { timings.Warn = time.Minute }))
	h.awake()
	request := gateway.SleepRequest{V: 1, At: h.now().UnixMilli(), Force: true, By: "devbox sleep (a test)"}
	data, _ := json.Marshal(request)
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), string(data), 0o644)
	eventually(t, "the devbox asleep", h.asleep)
	if decisions := h.decisions(); hasDecision(decisions, gateway.DecisionWarned, "") || !hasDecision(decisions, gateway.DecisionSleep, "going to sleep: put to sleep by you") {
		t.Errorf("the history: %+v", decisions)
	}
	if h.status().Warning != nil {
		t.Errorf("a warning: %+v", h.status().Warning)
	}
}

// Typing in a terminal calls an idle sleep off during its maintenance, at once: the state is
// awake while the maintenance still runs, which nothing interrupts, and the VM is never stopped.
func TestMaintenanceIsCalledOffByTypingAtOnce(t *testing.T) {
	r := reach(t, gateway.LifeMaintenance, "")
	_, _ = io.WriteString(r.terminal, "x")
	r.reached(gateway.LifeCountdown) // while the maintenance is held
	status := r.h.status()
	if status.Phase != gateway.PhaseIdle || status.Sleeping != nil || status.KeptAwake == nil || !strings.Contains(status.KeptAwake.Why, "typing in a terminal of the devbox") {
		t.Errorf("after the key: phase %s, sleeping %+v, kept awake %+v", status.Phase, status.Sleeping, status.KeptAwake)
	}
	if !hasDecision(r.h.decisions(), gateway.DecisionCalledOff, "sleep called off: you came back: typing in a terminal of the devbox") {
		t.Errorf("the history: %+v", r.h.decisions())
	}
	eventually(t, "the terminals to hear it", func() bool { return strings.Contains(r.told.String(), "devbox was kept awake: you came back: typing") })
	r.release("maintain")
	never(t, "a stop after the sleep was called off", func() bool { return r.h.asleep() || len(r.h.incus.StateChanges()) != 0 })
}

// A key in a Rex terminal reaches the gateway only in the VM's own answer (`typed`), which the
// VM gives while a warning holds. The maintenance before an idle sleep holds one: every shell at
// its prompt says in the warning's place that the maintenance runs, and a key calls the sleep off
// as it does during the warning, until the memory begins to be saved.
func TestAKeyInARexTerminalCallsTheMaintenanceOffAndTheShellsSayItRuns(t *testing.T) {
	r := reach(t, gateway.LifeMaintenance, "")
	const says = "devbox runs its maintenance, then sleeps: a key in this terminal calls it off"
	eventually(t, "the shells to say that the maintenance runs, as a warning", func() bool {
		return strings.Contains(r.warnings.String(), says)
	})
	typed := readContract(t, "busy.typed.json")
	r.busy.Store(&typed)
	r.reached(gateway.LifeCountdown) // while the maintenance is held
	if !hasDecision(r.h.decisions(), gateway.DecisionCalledOff, "sleep called off: you came back: typing in a Rex terminal (pts/2)") {
		t.Errorf("the history: %+v", r.h.decisions())
	}
	eventually(t, "the terminals to hear it", func() bool {
		return strings.Contains(r.told.String(), "devbox was kept awake: you came back: typing in a Rex terminal")
	})
	r.release("maintain")
	never(t, "a stop after the sleep was called off", func() bool { return r.h.asleep() || len(r.h.incus.StateChanges()) != 0 })
}

// A click on the page during the save is never left unanswered for the length of the save (a
// minute and more). The answer is in the status at once, which the page shows as "Waking as soon
// as the save ends (about Ns)", and the VM wakes the moment it ends.
func TestAClickDuringTheSaveIsAnsweredAtOnceAndWakesWhenTheSaveEnds(t *testing.T) {
	r := reach(t, gateway.LifeSaving, "")
	// The terminals hear it before they drop: the gateway asks Incus to stop only after it said so.
	eventually(t, "the terminals to be told of the save", func() bool {
		return strings.Contains(r.told.String(), "devbox is saving its memory, then sleeps (about 30s): its terminals stop then; ssh devbox or the editor wakes it")
	})
	if asked := r.stopsWhenTold.Load(); asked != 1 {
		t.Errorf("Incus had been asked %d things when the terminals were told", asked-1)
	}
	clicked := time.Now()
	if resp := r.h.do("POST", codeHost, "/__devbox/wake", "{}", jsonBody, r.owner); resp.code/100 != 2 {
		t.Fatalf("the button: HTTP %d %s", resp.code, resp.body)
	}
	status := r.h.status() // the first status after the click
	if status.Sleeping == nil || status.Sleeping.Step != "saving" || status.Sleeping.WakesAfter != "the boot screen's button" {
		t.Fatalf("the status after the click: %+v", status.Sleeping)
	}
	if took := time.Since(clicked); took > time.Second {
		t.Errorf("answered after %s", took)
	}
	if status.Lifecycle != gateway.LifeSaving {
		t.Errorf("the save was stopped: %s", status.Lifecycle)
	}
	r.release("save")
	r.reached(gateway.LifeCountdown) // awake again
	if got := kinds(r.h.incus.StateChanges()); !slices.Equal(got, []string{"stop stateful=true", "start stateful=true"}) {
		t.Errorf("state changes: %v", got)
	}
	if wake := r.h.wakeDone(); !wake.Done || wake.Cause != "the boot screen's button" {
		t.Errorf("the wake: %+v", wake)
	}
}

// Nothing stops an agent at work when a forced
// sleep saves the memory: it is frozen with the VM. The history, the shells' line and the
// status say that, in the same words, and nothing says "cut".
func TestAnAgentAtWorkWhenAForcedSleepSavesIsFrozenAndNeverCalledCut(t *testing.T) {
	h := start(t, withFakeClock())
	working := busyWith(programJSON("8-8", "claude", "pts/5", `,"agent":true,"quiet_secs":3,"state":"working","doing":"sleep 60","keeps_awake":true`))
	var told syncBuffer
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, stdin io.Reader, stdout, _ io.Writer) uint32 {
		switch {
		case args[0] == "busy":
			_, _ = io.WriteString(stdout, working)
		case args[0] == "nudge" && slices.Contains(args, "--tell"):
			_, _ = io.Copy(&told, stdin)
			_, _ = io.WriteString(stdout, `{"told":1,"v":1}`+"\n")
		case args[0] == "nudge":
			return 2
		case args[0] == "maintain":
			_, _ = io.WriteString(stdout, `{"due":false,"last":0,"ran":false,"v":1}`+"\n")
		}
		return 0
	})
	h.awake()
	eventually(t, "the agent found at work", func() bool {
		return hasDecision(h.decisions(), gateway.DecisionCheck, "keeps the devbox awake: ")
	})
	request := gateway.SleepRequest{V: 1, At: h.now().UnixMilli(), Force: true, By: "devbox sleep (a test)"}
	data, _ := json.Marshal(request)
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), string(data), 0o644)
	eventually(t, "the devbox asleep", h.asleep)

	const frozen = "claude on pts/5 was at work: frozen with the devbox, goes on after the wake"
	decisions := h.decisions()
	if !hasDecision(decisions, gateway.DecisionFrozen, frozen) || gateway.DecisionFrozen != "frozen" {
		t.Errorf("the history has no %q %q: %+v", gateway.DecisionFrozen, frozen, decisions)
	}
	if want := "devbox is saving its memory, then sleeps (about 30s): its terminals stop then; ssh devbox or the editor wakes it; " + frozen + "\n"; told.String() != want {
		t.Errorf("the shells were told\n%q, want\n%q", told.String(), want)
	}
	status, _ := json.Marshal(h.status())
	written, _ := os.ReadFile(filepath.Join(h.stateDir, "decisions.json"))
	for surface, said := range map[string]string{
		"the history":        fmt.Sprintf("%+v", decisions),
		"the history's file": string(written),
		"the shells' line":   told.String(),
		"the status":         string(status),
		"the journal":        h.logs.String(),
	} {
		if regexp.MustCompile(`(?i)\bcut\b`).MatchString(said) {
			t.Errorf("%s says cut:\n%s", surface, said)
		}
	}
}

// After a wake the save's line must not stay the last word on every terminal, as if it were
// still true. The shells that are there again (a wake from saved memory) are told
// that the devbox is awake again, and from when to when it slept.
func TestAfterAWakeFromSavedMemoryTheShellsAreToldItIsAwakeAgain(t *testing.T) {
	r := reach(t, gateway.LifeSaving, "")
	r.release("save")
	eventually(t, "the devbox asleep", r.h.asleep)
	r.h.clock.Advance(8 * time.Minute)
	r.click()
	eventually(t, "the shells to be told it is awake again", func() bool {
		return regexp.MustCompile(`✓ devbox is awake again \(asleep \d\d:\d\d–\d\d:\d\d [A-Z]+\)\n`).MatchString(r.told.String())
	})
	if said := strings.Count(r.told.String(), "awake again"); said != 1 {
		t.Errorf("told %d times:\n%s", said, r.told.String())
	}
}
