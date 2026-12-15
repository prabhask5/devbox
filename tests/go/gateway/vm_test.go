package gateway_test

import (
	"bufio"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"reflect"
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
		t.Errorf("repo line: %+v", line)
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
	never(t, "sleeping before the VM was idle for sleep.idle", h.asleep)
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

// The VM of the owner ran out of memory under a test run for half a minute (2026-12-08). One
// check got no answer, the gateway took that for idle, and put the VM to sleep under the agent.
func TestAVMThatDoesNotAnswerStaysAwake(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	r := h.runs(readContract(t, "busy.busy.json"))
	h.awake()
	h.advance(157 * time.Minute) // the owner is away; the agent works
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
		t.Errorf("idle while the VM does not answer: %+v", idle)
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
		"no answer": {"", `why="the VM does not say whether anything runs"`, 1},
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
	n := newNtfy(t)
	h := start(t, withFakeClock(), withNtfy(n))
	agent := func(quiet int) string {
		return programJSON("9-9", "claude", "pts/7", fmt.Sprintf(`,"agent":true,"quiet_secs":%d`, quiet))
	}
	vite, postgres := programJSON("1-1", "node vite", "pts/2", ""), programJSON("2-2", "postgres", "pts/2", "")
	r := h.runs(busyWith(vite, postgres, agent(5)))
	// The alerts about leftovers, not the day's safety net (TestTheSafetyNetTellsThePhoneOnceADayWhenNobodyIsThere).
	still := func() []string {
		var alerts []string
		for _, push := range n.got() {
			if strings.Contains(push, "Title: devbox is still awake") {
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
	want := "POST /" + ntfyTopic + " | Authorization: Bearer FAKE-ntfy-token | Title: devbox is still awake: 2 programs are running | Priority: 3 | Tags: bulb | Click: https://" + codeHost + "/__devbox/awake | " +
		"node vite (~/code/feed), running for 2 h 5 min\npostgres (~/code/feed), running for 2 h 5 min\nTap to stop."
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
	if got := still()[2]; !strings.Contains(got, "1 program is running") || !strings.Contains(got, "claude (~/code/feed), waiting for you for 2 h 1 min\n") || strings.Contains(got, "vite") {
		t.Errorf("alert: %s", got)
	}
	// Turned off in the dotfiles.
	r.set(strings.Replace(busyWith(vite), `"after_secs":7200`, `"after_secs":0`, 1), 0)
	pass(24 * time.Hour)
	never(t, "an alert that is turned off", func() bool { return len(still()) > 3 })
	never(t, "sleeping meanwhile", h.asleep)
}

func TestThePhoneHearsThatTheVMDoesNotSayWhatRuns(t *testing.T) {
	n := newNtfy(t)
	h := start(t, withFakeClock(), withNtfy(n))
	r := h.runs(readContract(t, "busy.busy.json"))
	h.awake()
	r.set("", 1)
	h.checked(r)
	h.advance(14 * time.Minute)
	h.checked(r)
	never(t, "an alert at once", func() bool { return len(n.got()) > 0 })
	h.advance(time.Minute)
	eventually(t, "the alert", func() bool {
		got := n.got()
		return len(got) == 1 && strings.Contains(got[0], "Title: devbox can't tell if anything is running | Priority: 4")
	})
	h.advance(time.Hour)
	never(t, "another", func() bool { return len(n.got()) > 1 })
}

func TestTheAwakePageStopsAndKeepsPrograms(t *testing.T) {
	h := start(t, withFakeClock())
	r := h.runs(busyWith(
		programJSON("1-10", "node <vite>", "pts/2", ""),
		programJSON("2-20", "claude", "pts/5", `,"agent":true,"quiet_secs":7300`),
		programJSON("3-30", "redis", "pts/5", `,"beside_agent":true,"kept":true`),
	))
	h.awake()
	const path = "/__devbox/awake"
	noFollow := func(form string, options ...requestOption) response {
		options = append([]requestOption{header("Content-Type", "application/x-www-form-urlencoded"), header("Origin", "https://"+codeHost), header("X-Forwarded-Proto", "https")}, options...)
		return h.do("POST", codeHost, path, form, options...)
	}
	asked := func() []string {
		r.mu.Lock()
		defer r.mu.Unlock()
		return append([]string{}, r.actual...)
	}

	// Without the wake cookie: the password first, and nothing of what runs.
	for _, resp := range []response{h.get(codeHost, path), noFollow("action=leftovers")} {
		if resp.code != 401 || strings.Contains(resp.body, "redis") || !strings.Contains(resp.body, `"next":"/__devbox/awake"`) {
			t.Errorf("without a cookie: HTTP %d\n%s", resp.code, resp.body[:min(len(resp.body), 300)])
		}
	}
	in := cookie(h.login())
	shown := h.get(codeHost, path, in)
	for _, want := range []string{
		"<h1>3 programs keep devbox awake</h1>", "Terminal 2", "node &lt;vite&gt;", "~/code/feed · 2 h 5 min · 420 MB",
		"Agent, quiet for 2 h 1 min", "An agent in this terminal may be using it. No alerts about it", "Alert me again",
		"Stop everything except agents", "devbox sleeps 15 minutes after the last of these ends",
	} {
		if !strings.Contains(shown.body, want) {
			t.Errorf("the page has no %q:\n%s", want, shown.body)
		}
	}
	if csp := shown.header.Get("Content-Security-Policy"); !strings.Contains(csp, "default-src 'none'") || shown.header.Get("X-Frame-Options") != "DENY" {
		t.Errorf("headers: %v", shown.header)
	}

	// A leftover is stopped at once; an agent, and what is beside one, after a question.
	if resp := noFollow("action=stop&id=1-10", in); resp.code != 303 || resp.header.Get("Location") != path {
		t.Errorf("stop: HTTP %d %v", resp.code, resp.header)
	}
	for id, why := range map[string]string{"2-20": "what it is doing ends with it", "3-30": "may be using it"} {
		if resp := noFollow("action=stop&id="+id, in); resp.code != 200 || !strings.Contains(resp.body, why) {
			t.Errorf("stop %s: HTTP %d\n%s", id, resp.code, resp.body)
		}
	}
	noFollow("action=stop&sure=yes&id=2-20", in)
	noFollow("action=keep&id=1-10", in)
	noFollow("action=unkeep&id=3-30", in)
	noFollow("action=leftovers", in)
	want := []string{"stop 1-10", "stop 2-20", "keep 1-10", "keep 3-30 --undo", "stop --leftovers"}
	if got := asked(); !slices.Equal(got, want) {
		t.Errorf("asked of the VM:\n got %q\nwant %q", got, want)
	}

	// Nothing but an id gets into the VM's command line, and nothing from another site does.
	for _, id := range []string{"", "1", "1-10;reboot", "1-10%0Areboot", "--leftovers", "$(id)-1"} {
		if resp := noFollow("action=stop&sure=yes&id="+id, in); resp.code != 400 {
			t.Errorf("id %q: HTTP %d", id, resp.code)
		}
	}
	if resp := noFollow("action=leftovers", in, header("Origin", "https://evil.example")); resp.code != 403 {
		t.Errorf("from another site: HTTP %d", resp.code)
	}
	if got := asked(); len(got) != len(want) {
		t.Errorf("asked of the VM: %q", got[len(want):])
	}

	r.set(readContract(t, "busy.idle.json"), 0)
	h.checked(r)
	if body := h.get(codeHost, path, in).body; !strings.Contains(body, "Nothing is running. devbox sleeps in 15 min if it stays that way.") {
		t.Errorf("idle:\n%s", body)
	}
	r.set("", 1)
	if body := h.get(codeHost, path, in).body; !strings.Contains(body, "The VM does not say what runs, so it stays awake") {
		t.Errorf("no answer:\n%s", body)
	}
	// Asleep: it says so, and wakes nothing.
	<-h.gw.Sleep("requested", false)
	h.clock.Advance(2 * time.Hour)
	if body := h.get(codeHost, path, in).body; !strings.Contains(body, "devbox fell asleep 2 h ago (requested)") {
		t.Errorf("asleep:\n%s", body)
	}
	if !h.asleep() {
		t.Error("looking at the page woke the VM")
	}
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
		t.Fatalf("commands in the VM: %v", commands)
	}
	if health := h.health(); health.Status != gateway.HealthOK {
		t.Errorf("health after a maintenance that went well: %+v", health)
	}

	// A sleep the owner asks for is for now: no maintenance.
	h.vm.mu.Lock()
	h.vm.commands = nil
	h.vm.mu.Unlock()
	<-h.gw.RequestWake("test", "a test")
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

func TestTheOwnerArrivingDuringMaintenanceWaitsForItAndCallsTheSleepOff(t *testing.T) {
	h := start(t, withConfig("[sleep]\nidle = \"1h\"\nmin_up = \"0s\""))
	release := make(chan struct{})
	started := make(chan struct{})
	var once sync.Once
	h.devbox("maintain", func() (string, uint32) {
		once.Do(func() { close(started) })
		<-release // nothing interrupts it
		return `{"ok":true,"ran":true,"rolled_back":[],"v":1}` + "\n", 0
	})
	h.awake()
	slept := h.gw.Sleep("idle 60m", true)
	<-started
	if phase := h.status().Phase; phase != gateway.PhaseMaintaining {
		t.Fatalf("phase during maintenance: %s", phase)
	}

	woken := h.gw.RequestWake("page load", "a test")
	eventually(t, "the wake to wait for the maintenance", func() bool {
		w := h.status().Wake
		return w != nil && w.Current != nil && *w.Current == "maintenance"
	})
	never(t, "the wake to go on before the maintenance ends", func() bool {
		w := h.status().Wake
		return w == nil || w.Current == nil || *w.Current != "maintenance"
	})
	close(release)
	<-slept
	<-woken
	wake := h.wakeDone()
	if !wake.Done || wake.Kind != gateway.WakeAttach || wake.Phases.Maintenance == nil || wake.Phases.Maintenance.End == nil {
		t.Errorf("wake: %+v", wake)
	}
	if h.asleep() || len(h.incus.StateChanges()) != 0 {
		t.Errorf("the VM was stopped: %v", h.incus.StateChanges())
	}
	if !strings.Contains(h.logs.String(), "sleep: called off, the owner arrived during the maintenance") {
		t.Errorf("log:\n%s", h.logs.String())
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
	<-h.gw.RequestWake("test", "a test")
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
	<-h.gw.RequestWake("test", "a test")
	wake := h.wakeDone()
	if !wake.Done || wake.Phases.Rex == nil || wake.Phases.Rex.Skipped == nil || !*wake.Phases.Rex.Skipped {
		t.Errorf("wake: %+v", wake)
	}
	if log := strings.Join(wake.Log, "\n"); !strings.Contains(log, "Rex did not answer within") {
		t.Errorf("log:\n%s", log)
	}
}

// ntfyServer is a fake ntfy that keeps every request it gets.
type ntfyServer struct {
	*httptest.Server
	mu       sync.Mutex
	requests []string // "METHOD path | header: value | … | body"
	status   int
}

func newNtfy(t *testing.T) *ntfyServer {
	n := &ntfyServer{status: http.StatusOK}
	n.Server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		line := r.Method + " " + r.URL.Path
		for _, name := range []string{"Authorization", "Title", "Priority", "Tags", "X-Sequence-Id", "Click", "Actions"} {
			if value := r.Header.Get(name); value != "" {
				line += " | " + name + ": " + value
			}
		}
		if len(body) > 0 {
			line += " | " + string(body)
		}
		n.mu.Lock()
		n.requests = append(n.requests, line)
		status := n.status
		n.mu.Unlock()
		w.WriteHeader(status)
	}))
	t.Cleanup(n.Close)
	return n
}

func (n *ntfyServer) got() []string {
	n.mu.Lock()
	defer n.mu.Unlock()
	return append([]string{}, n.requests...)
}

const ntfyTopic = "devbox-FAKEtopicFAKEtopic12"

// withNtfy has the gateway push to n. A wake there takes as long as a restore, in
// proportion: long enough for the Rex app's channel to be held.
func withNtfy(n *ntfyServer) option {
	return withNtfyFile(fmt.Sprintf("version = 1\nurl = %q\ntopic = %q\ntoken = \"FAKE-ntfy-token\"\n", n.URL, ntfyTopic))
}

// slowStart makes a start take as long as a restore, in proportion: long enough for the Rex
// app's channel to be held.
func (h *harness) slowStart() { h.incus.SetDelays(300*time.Millisecond, 0) }

// rexApp connects as the Rex app does: an exec channel without a terminal. On a sleeping
// devbox that is held, and does not wake it: then someone at a terminal on the same key wakes it
// with Enter, which is the wake these tests are about.
func (h *harness) rexApp() {
	h.t.Helper()
	signer := h.pair()
	client := h.mustSSH(signer)
	done := make(chan int, 1)
	go func() {
		_, _, status := run(h.t, client, "true")
		done <- status
	}()
	var status int
	select {
	case status = <-done:
	case <-time.After(heldFor):
		// Held only while the devbox sleeps; during a wake it waits for it, and goes on.
		if h.status().Phase != gateway.PhaseWaking {
			wakeByKey(h.t, h.mustSSH(signer))
		}
		status = <-done
	}
	if status != 0 {
		h.t.Fatalf("exit status %d", status)
	}
}

// heldFor is how long a login that goes straight through takes at most: one that takes longer
// is held at a sleeping devbox.
const heldFor = 700 * time.Millisecond

func TestAWakeTheRexAppStartsIsAnnouncedOnThePhoneAndSaysWhenItIsReady(t *testing.T) {
	n := newNtfy(t)
	h := start(t, stoppedVM(true), withNtfy(n))
	h.slowStart()
	h.rexApp()
	wake := h.wakeDone()
	eventually(t, "the notification, its clear and the ready push", func() bool { return len(n.got()) == 3 })
	got := n.got()
	sequence := "devbox-wake-" + wake.ID
	want := fmt.Sprintf("POST /%s | Authorization: Bearer FAKE-ntfy-token | Title: Waking devbox | Priority: 3 | Tags: hourglass | X-Sequence-Id: %s | Ready in ~", ntfyTopic, sequence)
	if !strings.HasPrefix(got[0], want) || !strings.HasSuffix(got[0], " s") {
		t.Errorf("notification:\n got %s\nwant %s…", got[0], want)
	}
	if got[1] != fmt.Sprintf("PUT /%s/%s/clear | Authorization: Bearer FAKE-ntfy-token", ntfyTopic, sequence) {
		t.Errorf("clear: %s", got[1])
	}
	// A notification of its own, which stays: one with the waking one's sequence id would not
	// replace it on iOS but stand beside it, and the waking one is taken back just before.
	ready := fmt.Sprintf("POST /%s | Authorization: Bearer FAKE-ntfy-token | Title: devbox is ready | Priority: 3 | Tags: white_check_mark | X-Sequence-Id: devbox-ready-%s | Woke in ", ntfyTopic, wake.ID)
	if !strings.HasPrefix(got[2], ready) || !strings.HasSuffix(got[2], " s") {
		t.Errorf("ready:\n got %s\nwant %s…", got[2], ready)
	}
	// Another connection while it is awake is not a wake.
	h.rexApp()
	never(t, "a second notification", func() bool { return len(n.got()) > 3 })
	if strings.Contains(h.logs.String(), ntfyTopic) {
		t.Error("the topic, which is the secret, is in the log")
	}
}

// The notification is sent once, so it waits until Incus has said what kind of wake it is: the
// estimate of a VM that runs already is half a second.
func TestTheNotificationSaysHowLongThisKindOfWakeTakes(t *testing.T) {
	history := `[{"kind":"restore","at":1,"total":40000,"phases":{"start":37000,"rex":200,"code":10,"sync":2200}}]`
	ready := func(t *testing.T, n *ntfyServer) string {
		eventually(t, "the notification", func() bool { return len(n.got()) >= 1 })
		return n.got()[0]
	}
	t.Run("from the Rex app", func(t *testing.T) {
		n := newNtfy(t)
		h := start(t, stoppedVM(true), withNtfy(n), withHistory(history))
		h.slowStart()
		h.rexApp()
		if got := ready(t, n); !strings.HasSuffix(got, "| Ready in ~37 s") {
			t.Errorf("notification: %s", got)
		}
	})
	t.Run("every wake, asked for while the VM goes to sleep", func(t *testing.T) {
		n := newNtfy(t)
		h := start(t, withConfig("[ntfy]\nwake = \"all\""), withNtfy(n), withHistory(history))
		h.awake()
		h.incus.SetDelays(300*time.Millisecond, 200*time.Millisecond)
		h.gw.Sleep("test", false)
		<-h.gw.RequestWake("page load", "a test")
		if got := ready(t, n); !strings.HasSuffix(got, "| Ready in ~37 s") {
			t.Errorf("notification: %s", got)
		}
	})
	t.Run("a start that takes longer than usual takes nothing from what follows", func(t *testing.T) {
		n := newNtfy(t)
		h := start(t, stoppedVM(true), withFakeClock(), withNtfy(n),
			withHistory(`[{"kind":"restore","at":1,"total":20000,"phases":{"start":5000,"rex":9000,"code":10,"sync":2200}}]`))
		h.incus.SetDelays(1500*time.Millisecond, 0)
		h.gw.RequestWake("page load", "a test")
		eventually(t, "the start to begin", func() bool { w := h.status().Wake; return w != nil && w.Phases.Start != nil })
		h.clock.Advance(time.Minute)
		h.rexApp()
		if got := ready(t, n); !strings.HasSuffix(got, "| Ready in ~9 s") {
			t.Errorf("notification: %s", got)
		}
	})
}

func TestAWakeThatFailsBeforeItsNotificationSaysWhy(t *testing.T) {
	n := newNtfy(t)
	h := start(t, stoppedVM(true), withConfig("[ntfy]\nwake = \"all\""), withNtfy(n))
	eventually(t, "the first poll", func() bool { return h.status().VM == gateway.VMStopped })
	h.incus.Pause()
	<-h.gw.RequestWake("test", "a test")
	eventually(t, "the failure on the phone", func() bool {
		got := n.got()
		return len(got) == 1 && strings.Contains(got[0], "Title: devbox didn't wake") && strings.Contains(got[0], "can't reach Incus")
	})
}

func TestOnlyTheWakesTheSettingsSayAreAnnounced(t *testing.T) {
	t.Run("rex: a browser sees the boot screen and is not announced", func(t *testing.T) {
		n := newNtfy(t)
		h := start(t, stoppedVM(true), withNtfy(n))
		h.slowStart()
		h.get(codeHost, "/", page, cookie(h.login()))
		h.wakeDone()
		never(t, "a notification", func() bool { return len(n.got()) > 0 })
	})
	t.Run("all", func(t *testing.T) {
		n := newNtfy(t)
		h := start(t, stoppedVM(true), withConfig("[ntfy]\nwake = \"all\""), withNtfy(n))
		h.slowStart()
		<-h.gw.RequestWake("page load", "a test")
		eventually(t, "the notification", func() bool {
			got := n.got()
			return len(got) >= 1 && strings.Contains(got[0], "Title: Waking devbox")
		})
	})
	t.Run("off", func(t *testing.T) {
		n := newNtfy(t)
		h := start(t, stoppedVM(true), withConfig("[ntfy]\nwake = \"off\""), withNtfy(n))
		h.slowStart()
		h.rexApp()
		h.wakeDone()
		never(t, "a notification", func() bool { return len(n.got()) > 0 })
	})
	t.Run("no ntfy.toml", func(t *testing.T) {
		h := start(t, stoppedVM(true))
		h.rexApp()
		if wake := h.wakeDone(); !wake.Done {
			t.Errorf("wake: %+v", wake)
		}
	})
}

func TestAFailedWakeThatWasAnnouncedSaysWhy(t *testing.T) {
	n := newNtfy(t)
	h := start(t, stoppedVM(true), withNtfy(n))
	h.slowStart()
	h.incus.Fail(incusfake.FailStart, "Failed to start device \"eth0\"")
	signer := h.pair()
	client := h.mustSSH(signer)
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	_ = session.Start("true")
	wakeByKey(t, h.mustSSH(signer))
	wake := h.wakeDone()
	if wake.Error == nil {
		t.Fatalf("wake: %+v", wake)
	}
	eventually(t, "the failure on the phone", func() bool {
		got := n.got()
		return len(got) == 2 && strings.Contains(got[1], "Title: devbox didn't wake | Priority: 4 | Tags: warning") &&
			strings.HasSuffix(got[1], "| incus: Failed to start device \"eth0\"")
	})
}

func TestAWakeThatFailsAfterRexAnsweredIsNotAFailureOnThePhone(t *testing.T) {
	n := newNtfy(t)
	h := start(t, stoppedVM(true), withCodeDown(), withNtfy(n))
	h.slowStart()
	h.rexApp()
	if wake := h.wakeDone(); wake.Error == nil {
		t.Fatalf("wake: %+v", wake)
	}
	eventually(t, "the notification, its clear and the ready push", func() bool { return len(n.got()) == 3 })
	never(t, "a failure on the phone: the Rex app works", func() bool { return len(n.got()) > 3 })
}

func TestAPushThatFailsDelaysNothingAndKeepsTheTopicOutOfTheLog(t *testing.T) {
	n := newNtfy(t)
	n.status = http.StatusForbidden
	h := start(t, stoppedVM(true), withNtfy(n))
	h.slowStart()
	h.rexApp()
	if wake := h.wakeDone(); !wake.Done {
		t.Errorf("wake: %+v", wake)
	}
	eventually(t, "the failure in the log", func() bool {
		return strings.Contains(h.logs.String(), `msg="ntfy: push failed" title="Waking devbox"`) && strings.Contains(h.logs.String(), "403 Forbidden")
	})
	scanner := bufio.NewScanner(strings.NewReader(h.logs.String()))
	for scanner.Scan() {
		if strings.Contains(scanner.Text(), ntfyTopic) {
			t.Errorf("the topic is in the log: %s", scanner.Text())
		}
	}
}

func TestNtfySettingsOthersCanReadAreRefused(t *testing.T) {
	n := newNtfy(t)
	h := start(t)
	h.writeFile(filepath.Join(h.configDir, "ntfy.toml"), fmt.Sprintf("version = 1\nurl = %q\ntopic = %q\n", n.URL, ntfyTopic), 0o644)
	eventually(t, "the problem in health", func() bool {
		return slices.Contains(h.health().Problems, "config invalid: ntfy.toml: readable by group or others (mode 0644); run chmod 600")
	})
	if err := os.Chmod(filepath.Join(h.configDir, "ntfy.toml"), 0o600); err != nil {
		t.Fatal(err)
	}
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
		{"went well", `{"ok":true,"ran":true,"rolled_back":[],"v":1}`, 0, "GET /api/push/FAKEpushtoken?status=up&msg=devbox%20maintain%3A%20the%20VM%20is%20up%20to%20date"},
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
	const sync = "no sync has succeeded in 25 h while the VM was awake: example: fetch failed"
	const clean = "session cleanup failed: terminal 01a26005: a directory could not be removed"
	idle := readContract(t, "busy.idle.json")
	withProblems := strings.Replace(idle, `"programs"`, `"problems":["`+sync+`","`+clean+`"],"programs"`, 1)
	h.devbox("busy", func() (string, uint32) { return withProblems, 0 })
	h.awake()
	h.problems("the VM's own problems", sync, clean)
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
		t.Errorf("from the request in the VM to the sleep took %s, want under 3 s", took)
	}
	eventually(t, "the VM to be told", func() bool { return strings.Contains(answer.String(), "The gateway began the sleep at") })
	var told struct {
		At    int64 `json:"at"`
		Began bool  `json:"began"`
	}
	if err := json.Unmarshal([]byte(answer.String()), &told); err != nil || told.At != at.UnixMilli() || !told.Began {
		t.Errorf("the answer to the VM: %s (%v)", answer.String(), err)
	}
	eventually(t, "the VM to be asleep", h.asleep)
}

// MM of QA pass 3: a devbox opened in the Rex app on the phone, or by VS Code Remote, while it
// sleeps was held for ever: neither has a terminal to be told to press Enter, and Rex gives the
// gateway no sign of whether a person opened it or the app came back by itself. A client that
// cannot be told and still waits after OfferWake is offered a wake on the phone, once a sleep: the
// button opens the editor's page, which a person's load wakes. Until then the devbox sleeps.
func TestAClientThatCannotBeToldIsOfferedAWakeOnThePhoneOnceASleep(t *testing.T) {
	for _, client := range []struct{ name, command string }{
		{"the Rex app", "rex __internal dial-stdio"},
		{"VS Code Remote", "bash"},
	} {
		t.Run(client.name, func(t *testing.T) {
			n := newNtfy(t)
			h := start(t, stoppedVM(true), withNtfy(n),
				withTimings(func(t *gateway.Timings) { t.OfferWake = 300 * time.Millisecond }))
			signer := h.pair()
			for range 2 { // the app comes back again: one offer a sleep
				go func(c *ssh.Client) {
					if session, err := c.NewSession(); err == nil {
						_ = session.Run(client.command) // held until the test ends
					}
				}(h.mustSSH(signer))
			}
			eventually(t, "the offer", func() bool { return len(n.got()) >= 1 })
			got := n.got()[0]
			for _, want := range []string{
				"Title: The devbox is asleep",
				"Priority: 4",
				"Click: https://" + codeHost + "/",
				"Actions: view, Wake, https://" + codeHost + "/, clear=true",
				" is waiting for the devbox, which is asleep. Tap Wake to wake it: it is ready in about ",
				// The user and the SSH name this server has (gateway.toml's user, ssh-host.json).
				" Without the button: ssh " + vmUser + "@devbox.example.com in a terminal, then Enter.",
			} {
				if !strings.Contains(got, want) {
					t.Errorf("the offer has no %q:\n%s", want, got)
				}
			}
			never(t, "a second offer, or a wake nobody asked for", func() bool {
				return len(n.got()) > 1 || h.status().Wake != nil
			})
			if !hasDecision(h.decisions(), gateway.DecisionHeld, "the phone was offered a wake: ") {
				t.Errorf("no decision for the offer: %v", h.decisions())
			}
		})
	}
}
