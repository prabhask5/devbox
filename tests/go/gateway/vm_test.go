package gateway_test

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"reflect"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/gateway"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

// What the gateway runs in the VM over its own SSH (ARCHITECTURE.md § Gateway and § Automatic updates): `devbox busy` for
// the idle decision, `devbox maintain` before a sleep, `rex server status` and `devbox wake`
// during a wake. The VM is the fake sshd with the stand-ins of tests/fakes/vmcmd; a test
// replaces a stand-in to make the VM say something else.

// program replaces a command in the fake VM: it prints out and exits with code.
func (h *harness) program(name string, run func(args []string) (out string, code uint32)) {
	h.vm.sshd.Program(name, func(args []string, _ io.Reader, stdout, _ io.Writer) uint32 {
		h.vm.ran(strings.TrimPrefix(name, ".local/bin/") + " " + strings.Join(args, " "))
		out, code := run(args)
		_, _ = io.WriteString(stdout, out)
		return code
	})
}

// devbox replaces one devbox subcommand and keeps the stand-ins for the others.
func (h *harness) devbox(command string, run func() (string, uint32)) {
	busy, synced := readContract(h.t, "busy.idle.json"), readContract(h.t, "wake.synced.jsonl")
	h.program(".local/bin/devbox", func(args []string) (string, uint32) {
		if args[0] == command {
			return run()
		}
		switch args[0] {
		case "busy":
			return busy, 0
		case "wake":
			return synced, 0
		case "nudge":
			return "", 2 // as the stand-in of tests/fakes/vmcmd
		}
		return `{"due":false,"last":0,"ran":false,"v":1}` + "\n", 0
	})
}

func TestTheSharedOutputOfDevboxIsReadAsTheVMWritesIt(t *testing.T) {
	busy, err := gateway.ParseBusy([]byte(readContract(t, "busy.busy.json")))
	if err != nil {
		t.Fatal(err)
	}
	if !busy.Busy || busy.IdleSecs != 0 || len(busy.Reasons) != 1 || busy.Reasons[0].String() != "claude on pts/3" || *busy.Reasons[0].PID != 4242 {
		t.Errorf("busy: %+v", busy)
	}
	idle, err := gateway.ParseBusy([]byte(readContract(t, "busy.idle.json")))
	if err != nil || idle.Busy || idle.IdleSecs != 3600 || len(idle.Reasons) != 0 {
		t.Errorf("idle: %+v %v", idle, err)
	}
	if _, err := gateway.ParseBusy([]byte(`{"busy":false,"idle_secs":0,"reasons":[],"v":2}`)); err == nil {
		t.Error("a version this gateway does not know was read")
	}
	for _, name := range []string{"wake.synced.jsonl", "wake.joined.jsonl"} {
		var types []string
		for line := range strings.Lines(readContract(t, name)) {
			parsed, err := gateway.ParseWakeLine([]byte(line))
			if err != nil {
				t.Fatalf("%s: %v", name, err)
			}
			types = append(types, parsed.Type)
		}
		if types[0] != "clock" || types[len(types)-1] != "result" {
			t.Errorf("%s: %v", name, types)
		}
	}
	line, _ := gateway.ParseWakeLine([]byte(`{"detail":"2 new commits","name":"api","status":"updated","type":"repo","v":1}`))
	if line.Name != "api" || line.Status != "updated" || line.Detail != "2 new commits" {
		t.Errorf("repository line: %+v", line)
	}
}

func TestAnAgentRunningInTheVMKeepsItAwake(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	busy := readContract(t, "busy.busy.json")
	h.devbox("busy", func() (string, uint32) { return busy, 0 })
	h.awake()
	h.clock.Advance(16 * time.Minute)
	never(t, "sleeping while an agent runs", h.asleep)
	idle := h.status().Idle
	if idle == nil || !reflect.DeepEqual(idle.VMBusy, []string{"claude on pts/3"}) || idle.VMIdleMs == nil || *idle.VMIdleMs != 0 {
		t.Fatalf("idle: %+v", idle)
	}
	if idle.GatewayIdleMs < int((15 * time.Minute).Milliseconds()) {
		t.Errorf("nobody used the editor, so the gateway saw no activity: %+v", idle)
	}

	// The agent finishes. The idle period starts with the first check that finds nothing.
	h.devbox("busy", func() (string, uint32) { return readContract(h.t, "busy.idle.json"), 0 })
	eventually(t, "a check that finds nothing", func() bool { return len(h.status().Idle.VMBusy) == 0 })
	h.clock.Advance(14 * time.Minute)
	never(t, "sleeping before the devbox was idle for sleep.idle", h.asleep)
	h.clock.Advance(time.Minute)
	if reason := h.stopRecorded().Reason; reason != "idle 15m" {
		t.Errorf("reason: %s", reason)
	}
}

// runs is a VM whose `devbox busy` the test decides: the answer, or an exit code.
type runs struct {
	mu     sync.Mutex
	out    string
	code   uint32
	asks   int
	actual []string // what `devbox awake` was asked
}

func (r *runs) set(out string, code uint32) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.out, r.code = out, code
}

func (h *harness) runs(out string) *runs {
	r := &runs{out: out}
	synced := readContract(h.t, "wake.synced.jsonl")
	h.program(".local/bin/devbox", func(args []string) (string, uint32) {
		r.mu.Lock()
		defer r.mu.Unlock()
		switch args[0] {
		case "busy":
			r.asks++
			return r.out, r.code
		case "awake":
			r.actual = append(r.actual, strings.Join(args[1:], " "))
			return "", 0
		case "wake":
			return synced, 0
		}
		return `{"due":false,"last":0,"ran":false,"v":1}` + "\n", 0
	})
	return r
}

// checked waits until the VM was asked again, and once more, so that the answer was used.
func (h *harness) checked(r *runs) {
	h.t.Helper()
	count := func() int {
		r.mu.Lock()
		defer r.mu.Unlock()
		return r.asks
	}
	before := count()
	eventually(h.t, "two more checks", func() bool { return count() >= before+2 })
}

// A VM out of memory under a test run may not answer a check for half a minute. No answer is
// never taken for idle: that would put the VM to sleep under the agent.
func TestAVMThatDoesNotAnswerStaysAwake(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	r := h.runs(readContract(t, "busy.busy.json"))
	h.awake()
	h.advance(157 * time.Minute) // the user is away; the agent works
	h.checked(r)

	for _, silence := range []struct {
		out  string
		code uint32
	}{{"", 127}, {"", 0}, {"not JSON\n", 0}, {`{"busy":false,"idle_secs":9999,"reasons":[],"v":2}` + "\n", 0}} {
		r.set(silence.out, silence.code)
		h.checked(r)
		h.advance(time.Hour)
		never(t, "sleeping without an answer", h.asleep)
	}
	if idle := h.status().Idle; idle.IdleMs != 0 || idle.VMIdleMs != nil || idle.CheckFailedMs < int((3*time.Hour).Milliseconds()) {
		t.Errorf("idle while the devbox does not answer: %+v", idle)
	}
	want := "VM does not say whether anything runs, so it stays awake: devbox busy: version 2 is not supported"
	if problems := h.health().Problems; !slices.Contains(problems, want) {
		t.Errorf("health: %q", problems)
	}
	if n := strings.Count(h.logs.String(), "did not say whether anything runs"); n != 1 {
		t.Errorf("the silence is in the log %d times", n)
	}

	// It answers: nothing runs. A whole idle period of such answers comes first, whatever the VM
	// thinks (idle_secs is an hour).
	r.set(readContract(t, "busy.idle.json"), 0)
	h.checked(r)
	h.advance(14 * time.Minute)
	never(t, "sleeping before a whole idle period of answers", h.asleep)
	r.set("", 1) // one is missed, and the count starts again
	h.checked(r)
	r.set(readContract(t, "busy.idle.json"), 0)
	h.checked(r)
	h.advance(14 * time.Minute)
	never(t, "sleeping after a missed check", h.asleep)
	h.advance(time.Minute)
	if reason := h.stopRecorded().Reason; reason != "idle 15m" {
		t.Errorf("reason: %s", reason)
	}
}

func TestWhatBeginsDuringTheMaintenanceCallsTheSleepOff(t *testing.T) {
	for name, then := range map[string]struct {
		out, why string
		code     uint32
	}{
		"an agent":  {readContract(t, "busy.busy.json"), `why="running: claude on pts/3"`, 0},
		"no answer": {"", `why="the devbox does not say whether anything runs"`, 1},
	} {
		t.Run(name, func(t *testing.T) {
			h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
			var mu sync.Mutex
			maintained := false
			h.program(".local/bin/devbox", func(args []string) (string, uint32) {
				mu.Lock()
				defer mu.Unlock()
				if args[0] == "maintain" {
					maintained = true
					return `{"ok":true,"ran":true,"rolled_back":[],"v":1}` + "\n", 0
				}
				if maintained {
					return then.out, then.code
				}
				return readContract(t, "busy.idle.json"), 0
			})
			h.awake()
			h.clock.Advance(15 * time.Minute)
			eventually(t, "the sleep to be called off", func() bool {
				return strings.Contains(h.logs.String(), `msg="sleep: called off" `+then.why) && h.status().Phase == gateway.PhaseIdle
			})
			never(t, "a stop", func() bool { return len(h.incus.StateChanges()) > 0 })
		})
	}
}

// program is one program of `devbox busy --json`.
func programJSON(id, name, terminal string, more string) string {
	return fmt.Sprintf(`{"age_secs":7500,"agent":false,"beside_agent":false,"dir":"~/code/feed","id":%q,"kept":false,"name":%q,"pid":1,"processes":2,"quiet_secs":null,"rss_kb":430080,"terminal":%q%s}`, id, name, terminal, more)
}

func busyWith(programs ...string) string {
	return `{"alerts":{"after_secs":7200,"again_secs":21600},"busy":true,"idle_secs":0,"programs":[` + strings.Join(programs, ",") + `],"reasons":[{"comm":"x","kind":"background","pid":1,"tty":null}],"v":1}` + "\n"
}

func TestThePhoneHearsThatLeftoversKeepTheVMAwake(t *testing.T) {
	h := start(t, withFakeClock())
	h.takesPushes()
	agent := func(quiet int) string {
		return programJSON("9-9", "claude", "pts/7", fmt.Sprintf(`,"agent":true,"quiet_secs":%d`, quiet))
	}
	vite, postgres := programJSON("1-1", "node vite", "pts/2", ""), programJSON("2-2", "postgres", "pts/2", "")
	r := h.runs(busyWith(vite, postgres, agent(5)))
	// The alerts about leftovers, not the day's safety net (TestTheSafetyNetTellsThePhoneOnceADayWhenNobodyIsThere).
	still := func() []string {
		var alerts []string
		for _, push := range h.onPhone() {
			if strings.Contains(push, "devbox is still awake") {
				alerts = append(alerts, push)
			}
		}
		return alerts
	}
	h.awake()
	pass := func(d time.Duration) {
		t.Helper()
		h.checked(r)
		h.advance(d)
		h.checked(r)
	}

	pass(10 * time.Hour) // an agent at work, however long, is no reason
	if got := still(); len(got) != 0 {
		t.Fatalf("while an agent works: %v", got)
	}
	r.set(busyWith(vite, postgres), 0)
	pass(119 * time.Minute)
	never(t, "an alert before two hours", func() bool { return len(still()) > 0 })
	pass(time.Minute)
	eventually(t, "the alert", func() bool { return len(still()) == 1 })
	want := "devbox is still awake: 2 programs are running | node vite (~/code/feed), running for 2h 05m\npostgres (~/code/feed), running for 2h 05m | /devbox"
	if got := still()[0]; got != want {
		t.Errorf("alert:\n got %s\nwant %s", got, want)
	}
	pass(359 * time.Minute)
	never(t, "another within six hours", func() bool { return len(still()) > 1 })
	pass(time.Minute)
	eventually(t, "another after six hours", func() bool { return len(still()) == 2 })

	// Kept programs are no news; an agent that waits for its owner is.
	kept := strings.Replace(vite, `"kept":false`, `"kept":true`, 1)
	r.set(busyWith(kept), 0)
	pass(24 * time.Hour)
	never(t, "an alert about a kept program", func() bool { return len(still()) > 2 })
	r.set(busyWith(kept, agent(7300)), 0)
	pass(2 * time.Hour)
	eventually(t, "the alert about the waiting agent", func() bool { return len(still()) == 3 })
	if got := still()[2]; !strings.Contains(got, "1 program is running") || !strings.Contains(got, "claude (~/code/feed), waiting for you for 2h 01m |") || strings.Contains(got, "vite") {
		t.Errorf("alert: %s", got)
	}
	// Turned off in the dotfiles.
	r.set(strings.Replace(busyWith(vite), `"after_secs":7200`, `"after_secs":0`, 1), 0)
	pass(24 * time.Hour)
	never(t, "an alert that is turned off", func() bool { return len(still()) > 3 })
	never(t, "sleeping meanwhile", h.asleep)
}

func TestThePhoneHearsThatTheVMDoesNotSayWhatRuns(t *testing.T) {
	h := start(t, withFakeClock())
	h.takesPushes()
	r := h.runs(readContract(t, "busy.busy.json"))
	h.awake()
	r.set("", 1)
	h.checked(r)
	h.advance(14 * time.Minute)
	h.checked(r)
	never(t, "an alert at once", func() bool { return len(h.onPhone()) > 0 })
	h.advance(time.Minute)
	eventually(t, "the alert", func() bool {
		got := h.onPhone()
		return len(got) == 1 && strings.Contains(got[0], "devbox can't tell if anything is running | ")
	})
	h.advance(time.Hour)
	never(t, "another", func() bool { return len(h.onPhone()) > 1 })
}

func TestMaintenanceRunsBeforeAnIdleSleepAndNotBeforeOneAskedFor(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	h.devbox("maintain", func() (string, uint32) {
		return `{"ok":true,"ran":true,"rolled_back":[],"v":1}` + "\n", 0
	})
	h.awake()
	h.clock.Advance(16 * time.Minute)
	h.stopRecorded()
	commands := h.vm.Commands()
	if !slices.Contains(commands, "devbox maintain --json") {
		t.Fatalf("commands in the devbox: %v", commands)
	}
	if health := h.health(); health.Status != gateway.HealthOK {
		t.Errorf("health after a maintenance that went well: %+v", health)
	}

	// A sleep the user asks for is for now: no maintenance.
	h.vm.mu.Lock()
	h.vm.commands = nil
	h.vm.mu.Unlock()
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	<-h.gw.Sleep("requested", false)
	if slices.Contains(h.vm.Commands(), "devbox maintain --json") {
		t.Errorf("maintenance before a sleep asked for: %v", h.vm.Commands())
	}
}

func TestAMaintenanceThatPutSomethingBackIsAHealthProblem(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	h.devbox("maintain", func() (string, uint32) {
		return `{"ok":false,"ran":true,"rolled_back":["code-server"],"v":1}` + "\n", 1
	})
	h.awake()
	h.clock.Advance(16 * time.Minute)
	h.stopRecorded()
	eventually(t, "the failed maintenance in health", func() bool {
		return slices.ContainsFunc(h.health().Problems, func(p string) bool {
			return strings.HasPrefix(p, "last maintenance failed: .local/bin/devbox maintain --json exited with 1")
		})
	})
}

// Before its memory is saved, a sleep is called off at once by the user, the maintenance
// included: nobody who wants the editor waits minutes for the maintenance to finish. The
// maintenance itself is never interrupted: it goes on in the VM to its end, and the VM is never
// stopped.
func TestTheUserArrivingDuringMaintenanceCallsTheSleepOffAtOnceAndNeverInterruptsIt(t *testing.T) {
	h := start(t, withConfig("[sleep]\nidle = \"1h\"\nmin_up = \"0s\""))
	release := make(chan struct{})
	started := make(chan struct{})
	ended := make(chan struct{})
	var once sync.Once
	h.devbox("maintain", func() (string, uint32) {
		once.Do(func() { close(started) })
		<-release // nothing interrupts it
		defer close(ended)
		return `{"ok":true,"ran":true,"rolled_back":[],"v":1}` + "\n", 0
	})
	h.awake()
	slept := h.gw.Sleep("idle 60m", true)
	<-started
	if phase := h.status().Phase; phase != gateway.PhaseMaintaining {
		t.Fatalf("phase during maintenance: %s", phase)
	}

	// At once: the wake has nothing to wait for, and the state is awake while the maintenance runs.
	select {
	case <-h.gw.RequestWake("page load", api.By{Cause: "a test", Name: "a test"}):
	case <-time.After(2 * time.Second):
		t.Fatal("the wake waited for the maintenance")
	}
	status := h.status()
	if status.Phase != gateway.PhaseIdle || status.State != gateway.StateAwake || status.Sleeping != nil || status.Lifecycle != gateway.LifeCountdown {
		t.Errorf("after the user arrived: phase %s, state %s, lifecycle %s, sleeping %+v", status.Phase, status.State, status.Lifecycle, status.Sleeping)
	}
	if !hasDecision(h.decisions(), gateway.DecisionCalledOff, "sleep called off: a wake was asked for: a test") {
		t.Errorf("the history: %+v", h.decisions())
	}
	select {
	case <-ended:
		t.Fatal("the maintenance was interrupted")
	default:
	}
	close(release)
	<-slept
	<-ended
	never(t, "a stop after the sleep was called off", func() bool { return h.asleep() || len(h.incus.StateChanges()) != 0 })
	if h.status().Lifecycle != gateway.LifeCountdown {
		t.Errorf("the lifecycle once the maintenance ended: %s", h.status().Lifecycle)
	}
}

func TestAWakeGoesOnWithoutASyncThatTakesLongerThanSyncWaitButNeverStopsIt(t *testing.T) {
	h := start(t, stoppedVM(true), withConfig("[wake]\nsync_wait = \"200ms\""))
	release := make(chan struct{})
	t.Cleanup(func() {
		select {
		case <-release:
		default:
			close(release)
		}
	})
	h.devbox("wake", func() (string, uint32) {
		<-release
		return readContract(h.t, "wake.joined.jsonl"), 0
	})
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if !wake.Done || wake.Phases.Sync == nil || wake.Phases.Sync.Skipped == nil || wake.Sync == nil || wake.Sync.State != "running" {
		t.Fatalf("wake: done %v, sync phase %+v, sync %+v", wake.Done, wake.Phases.Sync, wake.Sync)
	}
	close(release)
	eventually(t, "the sync that went on to be shown when it ends", func() bool {
		sync := h.status().Wake.Sync
		return sync.State == "done" && len(sync.Results) == 2 && sync.Results[1].Status == "conflict" && *sync.Reason == "a sync that was already running"
	})
}

func TestAWakeGoesOnWhenRexDoesNotAnswer(t *testing.T) {
	h := start(t, stoppedVM(true))
	h.program("rex", func([]string) (string, uint32) { return "", 1 })
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if !wake.Done || wake.Phases.Rex == nil || wake.Phases.Rex.Skipped == nil || !*wake.Phases.Rex.Skipped {
		t.Errorf("wake: %+v", wake)
	}
	if log := strings.Join(wake.Log, "\n"); !strings.Contains(log, "Rex did not answer within") {
		t.Errorf("log:\n%s", log)
	}
}

// No wake is ever pushed: who woke the devbox is there and sees it, and a failed wake is said where
// they are, on the page.
func TestNoWakeIsEverPushedToThePhone(t *testing.T) {
	t.Run("a wake from the editor's page", func(t *testing.T) {
		h := start(t, stoppedVM(true))
		h.takesPushes()
		h.press("wake")
		h.wakeDone()
		never(t, "a push", func() bool { return len(h.onPhone()) > 0 })
	})
	t.Run("a wake that fails", func(t *testing.T) {
		h := start(t, stoppedVM(true))
		h.takesPushes()
		eventually(t, "the first poll", func() bool { return h.status().VM == gateway.VMStopped })
		h.incus.Fail(incusfake.FailStart, "Failed to start device \"eth0\"")
		<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
		if wake := h.wakeDone(); wake.Error == nil {
			t.Fatalf("wake: %+v", wake)
		}
		never(t, "a push", func() bool { return len(h.onPhone()) > 0 })
	})
}

// That no wake is pushed changes nothing of what keeps the VM awake. A program in a Rex terminal
// and an agent at work keep it awake, for hours, with no push about it; once both end, it sleeps
// after its idle period.
func TestAProgramInARexTerminalAndAnAgentAtWorkStillKeepTheVMAwake(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	h.takesPushes()
	var busy map[string]any
	if err := json.Unmarshal([]byte(readContract(t, "busy.busy.json")), &busy); err != nil {
		t.Fatal(err)
	}
	busy["programs"] = append(busy["programs"].([]any), map[string]any{
		"age_secs": 600, "agent": false, "beside_agent": false, "dir": "", "id": "5151-200",
		"keeps_awake": true, "kept": false, "name": "sleep 600", "pid": 5151, "processes": 1,
		"quiet_secs": 0, "rss_kb": 100, "terminal": "pts/4", "why": "it runs",
	})
	busy["reasons"] = append(busy["reasons"].([]any), map[string]any{"comm": "sleep", "kind": "terminal", "pid": 5151, "tty": "pts/4"})
	out, err := json.Marshal(busy)
	if err != nil {
		t.Fatal(err)
	}
	r := h.runs(string(out) + "\n")
	h.awake()
	for range 8 { // two hours, the user away
		h.checked(r)
		h.advance(15 * time.Minute)
		never(t, "a sleep while they work", h.asleep)
	}
	reasons := strings.Join(h.status().Idle.VMBusy, ", ")
	for _, want := range []string{"claude", "sleep"} {
		if !strings.Contains(reasons, want) {
			t.Errorf("what keeps it awake does not name %s: %s", want, reasons)
		}
	}
	for _, push := range h.onPhone() {
		if strings.Contains(push, "Waking devbox") || strings.Contains(push, "devbox is ready") || strings.Contains(push, "The devbox is asleep") {
			t.Errorf("a wake push: %s", push)
		}
	}
	// Both end: it sleeps after its idle period, as before.
	r.set(readContract(t, "busy.idle.json"), 0)
	h.checked(r)
	h.advance(16 * time.Minute)
	// No count of checks here: the sleep may begin at the first one, and a sleep asks nothing.
	eventually(t, "the sleep once nothing runs", h.asleep)
}

// kumaPushes records what reaches an Uptime Kuma push monitor: path and query of each request.
func kumaPushes(t *testing.T) (url string, got func() []string) {
	var mu sync.Mutex
	var pushes []string
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		pushes = append(pushes, r.Method+" "+r.URL.Path+"?"+r.URL.RawQuery)
		mu.Unlock()
		_, _ = io.WriteString(w, `{"ok":true}`)
	}))
	t.Cleanup(server.Close)
	return server.URL + "/api/push/FAKEpushtoken?status=up&msg=OK&ping=", func() []string {
		mu.Lock()
		defer mu.Unlock()
		return append([]string{}, pushes...)
	}
}

func TestEachMaintenanceThatRanIsReportedToTheUpdatesMonitor(t *testing.T) {
	for _, c := range []struct {
		name, answer string
		code         uint32
		want         string
	}{
		{"went well", `{"ok":true,"ran":true,"rolled_back":[],"v":1}`, 0, "GET /api/push/FAKEpushtoken?status=up&msg=devbox%20maintain%3A%20the%20devbox%20is%20up%20to%20date"},
		{"put something back", `{"ok":false,"ran":true,"rolled_back":["code-server"],"v":1}`, 1, "GET /api/push/FAKEpushtoken?status=down&msg=devbox%20maintain%3A%20put%20back%20code-server%20after%20a%20failed%20upgrade"},
		{"failed", "", 255, "GET /api/push/FAKEpushtoken?status=down&msg=devbox%20maintain%3A%20failed%3A%20.local%2Fbin%2Fdevbox%20maintain%20--json%20exited%20with%20255"},
	} {
		t.Run(c.name, func(t *testing.T) {
			url, got := kumaPushes(t)
			h := start(t, withFakeClock(), withConfig(fmt.Sprintf("[sleep]\nidle = \"15m\"\nmin_up = \"0s\"\n[monitor]\nupdates_url = %q", url)))
			h.devbox("maintain", func() (string, uint32) { return c.answer + "\n", c.code })
			h.awake()
			h.clock.Advance(16 * time.Minute)
			h.stopRecorded()
			eventually(t, "the push", func() bool { return len(got()) == 1 })
			if got()[0] != c.want {
				t.Errorf("push:\n got %s\nwant %s", got()[0], c.want)
			}
			if strings.Contains(h.logs.String(), "FAKEpushtoken") {
				t.Error("the push URL, whose token lets anyone report, is in the log")
			}
		})
	}
}

func TestAMaintenanceThatWasNotDueIsNotReported(t *testing.T) {
	url, got := kumaPushes(t)
	h := start(t, withFakeClock(), withConfig(fmt.Sprintf("[sleep]\nidle = \"15m\"\nmin_up = \"0s\"\n[monitor]\nupdates_url = %q", url)))
	h.devbox("maintain", func() (string, uint32) { return `{"ok":true,"ran":false,"rolled_back":[],"v":1}` + "\n", 0 })
	h.awake()
	h.clock.Advance(16 * time.Minute)
	h.stopRecorded()
	never(t, "a push for a maintenance that did nothing", func() bool { return len(got()) > 0 })
}

func TestWhatTheVMSaysOfItselfIsAHealthProblemWhileItRuns(t *testing.T) {
	h := start(t)
	const sync = "no sync has succeeded in 25 h while the devbox was awake: example: fetch failed"
	const clean = "session cleanup failed: terminal 01a26005: a directory could not be removed"
	idle := readContract(t, "busy.idle.json")
	withProblems := strings.Replace(idle, `"programs"`, `"problems":["`+sync+`","`+clean+`"],"programs"`, 1)
	h.devbox("busy", func() (string, uint32) { return withProblems, 0 })
	h.awake()
	h.problems("the devbox's own problems", sync, clean)
	// They are said again with every answer, and go with the answer that has none.
	h.devbox("busy", func() (string, uint32) { return idle, 0 })
	h.problems("an answer without problems")
}

// `devbox sleep` in the VM pokes the gateway through the `devbox nudge --wait` it keeps waiting
// there: the gateway asks the VM afresh at once, begins the sleep within seconds, not at its next
// look, and tells the VM it did (crates/devbox-cli/src/nudge.rs). The look every BusyPoll is an
// hour here, so nothing else explains a sleep.
func TestASleepAskedInTheVMBeginsWithinSecondsAndTheVMIsTold(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.Poll = 100 * time.Millisecond; t.BusyPoll = time.Hour }))
	idle := readContract(t, "busy.idle.json")
	poked := make(chan struct{})
	var asked atomic.Int64 // the request's time, once `devbox sleep` has written it
	var answer syncBuffer
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, stdin io.Reader, stdout, _ io.Writer) uint32 {
		switch {
		case args[0] == "busy":
			at := asked.Load()
			if at == 0 {
				_, _ = io.WriteString(stdout, idle)
				return 0
			}
			var report map[string]any
			_ = json.Unmarshal([]byte(idle), &report)
			report["sleep_request"] = map[string]any{"v": 1, "at": at, "force": true, "if_idle": false}
			_ = json.NewEncoder(stdout).Encode(report)
		case args[0] == "nudge" && slices.Contains(args, "--answer"):
			_, _ = io.Copy(&answer, stdin)
		case args[0] == "nudge":
			select {
			case <-poked:
				_, _ = io.WriteString(stdout, "nudged 1\n")
			case <-time.After(5 * time.Second):
				_, _ = io.WriteString(stdout, "quiet\n")
			}
		case args[0] == "maintain":
			_, _ = io.WriteString(stdout, `{"due":false,"last":0,"ran":false,"v":1}`+"\n")
		}
		return 0
	})
	h.awake()
	time.Sleep(300 * time.Millisecond) // the gateway's first look is done, and its wait in the VM begun

	at := time.Now()
	asked.Store(at.UnixMilli())
	close(poked)
	eventually(t, "the sleep to begin", func() bool {
		return strings.Contains(h.logs.String(), "decision: going to sleep: put to sleep by you")
	})
	if took := time.Since(at); took > 3*time.Second {
		t.Errorf("from the request in the devbox to the sleep took %s, want under 3 s", took)
	}
	eventually(t, "the devbox to be told", func() bool { return strings.Contains(answer.String(), "The gateway began the sleep at") })
	var told struct {
		At    int64 `json:"at"`
		Began bool  `json:"began"`
	}
	// The first answer; the VM is told again when its memory is being saved.
	if err := json.NewDecoder(strings.NewReader(answer.String())).Decode(&told); err != nil || told.At != at.UnixMilli() || !told.Began {
		t.Errorf("the answer to the devbox: %s (%v)", answer.String(), err)
	}
	eventually(t, "the devbox to be asleep", h.asleep)
}

// What GitHub said of its list is a result of the sync and no repository: it is shown, and not
// counted, so the count reaches "2 of 2" only when both repositories are done.
func TestASyncCountsItsRepositoriesAndNothingElse(t *testing.T) {
	h := start(t, stoppedVM(true))
	lines := []string{
		`{"drift_ms":null,"fixed":false,"type":"clock","v":1}`,
		`{"total":2,"type":"start","v":1}`,
		`{"detail":"GitHub could not be asked; nothing was cloned","name":"github","status":"skipped","type":"repo","v":1}`,
		`{"name":"fetching","type":"begin","v":1}`,
		`{"name":"api","type":"begin","v":1}`,
		`{"detail":"2 new commits","name":"api","status":"updated","type":"repo","v":1}`,
		`{"name":"~/dotfiles","type":"begin","v":1}`,
		`{"detail":"up to date on main","name":"~/dotfiles","status":"current","type":"repo","v":1}`,
		`{"type":"done","v":1}`,
		`{"ok":true,"took_ms":0,"type":"result","v":1}`,
	}
	h.devbox("wake", func() (string, uint32) { return strings.Join(lines, "\n") + "\n", 0 })
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	sync := h.wakeDone().Sync
	if sync == nil || sync.State != "done" {
		t.Fatalf("the sync did not end with the wake: %+v", sync)
	}
	if sync.Done != 2 || sync.Total != 2 || len(sync.Results) != 3 {
		t.Errorf("the count is %d of %d with %d results, want 2 of 2 with 3", sync.Done, sync.Total, len(sync.Results))
	}
}

// A problem that sleeping does not fix stays a health problem while the VM sleeps: its disk is as
// full asleep as it was awake, and a monitor that went "up" at the sleep would say it was over.
// What a wake puts right (a sync that did not run) goes with the sleep.
func TestAFullDiskIsAHealthProblemWhileTheVMSleepsToo(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	const disk = "VM's disk is 90% full: 5.8 GiB free of 58.0 GiB; `devbox clean` in the devbox shows what takes it"
	const sync = "no sync has succeeded in 25 h while the devbox was awake: example: fetch failed"
	idle := readContract(t, "busy.idle.json")
	withProblems := strings.Replace(idle, `"programs"`, `"problems":["`+disk+`","`+sync+`"],"programs"`, 1)
	h.devbox("busy", func() (string, uint32) { return withProblems, 0 })
	h.awake()
	h.problems("the devbox's own problems", disk, sync)
	h.clock.Advance(16 * time.Minute)
	h.stopRecorded()
	h.problems("asleep, the disk is as full", disk)
}

// Repositories are synced side by side: each is counted when it is done, whichever began last, and
// keeps its place. When all but one are done, the wake goes on without that one.
func TestAWakeGoesOnWithoutTheRepositoryThatIsSlow(t *testing.T) {
	h := start(t, stoppedVM(true), withTimings(func(timings *gateway.Timings) { timings.SyncQuiet = 300 * time.Millisecond }))
	in := h.signedIn()
	begun, release := make(chan struct{}), make(chan struct{})
	free := sync.OnceFunc(func() { close(release) })
	t.Cleanup(free)
	busy := readContract(t, "busy.idle.json")
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, _ io.Reader, stdout, _ io.Writer) uint32 {
		say := func(lines ...string) { _, _ = io.WriteString(stdout, strings.Join(lines, "\n")+"\n") }
		switch args[0] {
		case "busy":
			_, _ = io.WriteString(stdout, busy)
		case "nudge":
			return 2
		case "wake":
			say(`{"names":["api","pictures","web"],"total":3,"type":"start","v":1}`,
				`{"name":"api","type":"begin","v":1}`, `{"name":"pictures","type":"begin","v":1}`)
			<-begun
			say(`{"commits":2,"detail":"pulled 2 commits","name":"api","status":"updated","type":"repo","v":1}`,
				`{"name":"web","type":"begin","v":1}`,
				`{"detail":"up to date","name":"web","status":"current","type":"repo","v":1}`)
			<-release
			say(`{"detail":"up to date","name":"pictures","status":"current","type":"repo","v":1}`,
				`{"type":"done","v":1}`, `{"ok":true,"took_ms":0,"type":"result","v":1}`)
		default:
			say(`{"due":false,"last":0,"ran":false,"v":1}`)
		}
		return 0
	})
	done := h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	shown := func(want string) func() bool {
		return func() bool {
			p := h.power(in)
			if p.Wake == nil {
				return false
			}
			var is []string
			for _, r := range p.Wake.Repos {
				is = append(is, fmt.Sprintf("%s %s %d", r.Name, r.State, r.Commits))
			}
			return strings.Join(is, ", ") == want
		}
	}
	eventually(t, "both that are fetched to be shown at it", shown("api get 0, pictures get 0, web wait 0"))
	close(begun)
	eventually(t, "each done in its place", shown("api ok 2, pictures get 0, web ok 0"))
	<-done
	wake := h.wakeDone()
	if !wake.Done || wake.Sync == nil || wake.Sync.State != "running" || wake.Sync.Done != 2 || wake.Sync.Total != 3 || wake.Sync.Current == nil || *wake.Sync.Current != "pictures" {
		t.Fatalf("the wake did not go on as it should: %+v %+v", wake, wake.Sync)
	}
	if log := strings.Join(wake.Log, "\n"); !strings.Contains(log, "The sync goes on with pictures; the devbox is ready") {
		t.Errorf("log:\n%s", log)
	}
	free()
	eventually(t, "the slow one to be done too", func() bool {
		sync := h.status().Wake.Sync
		return sync.State == "done" && sync.Done == 3
	})
}
