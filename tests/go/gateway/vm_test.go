package gateway_test

import (
	"bufio"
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
	"testing"
	"time"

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

	// The agent finishes. Its last busy moment is when the VM last said so, by the gateway's
	// clock: the idle period starts there.
	ended := h.clock.Now()
	h.devbox("busy", func() (string, uint32) {
		idle := int(h.clock.Now().Sub(ended).Seconds())
		return fmt.Sprintf(`{"busy":false,"idle_secs":%d,"reasons":[],"v":1}`+"\n", idle), 0
	})
	h.clock.Advance(14 * time.Minute)
	never(t, "sleeping before the VM was idle for sleep.idle", h.asleep)
	h.clock.Advance(time.Minute)
	if reason := h.stopRecorded().Reason; reason != "idle 15m" {
		t.Errorf("reason: %s", reason)
	}
}

func TestAVMThatDoesNotAnswerCountsAsIdle(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	h.devbox("busy", func() (string, uint32) { return "", 127 })
	h.awake()
	h.clock.Advance(16 * time.Minute)
	h.stopRecorded()
	if idle := h.status().Idle; idle != nil {
		t.Errorf("idle after the sleep: %+v", idle)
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
	<-h.gw.RequestWake("test")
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

	woken := h.gw.RequestWake("page load")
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
	<-h.gw.RequestWake("test")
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
	<-h.gw.RequestWake("test")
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
		for _, name := range []string{"Authorization", "Title", "Priority", "Tags", "X-Sequence-Id"} {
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

// rexApp connects as the Rex app does: an exec channel without a terminal.
func (h *harness) rexApp() {
	h.t.Helper()
	client := h.mustSSH(h.pair())
	if _, _, status := run(h.t, client, "true"); status != 0 {
		h.t.Fatalf("exit status %d", status)
	}
}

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
		<-h.gw.RequestWake("page load")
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
	client := h.mustSSH(h.pair())
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	_ = session.Start("true")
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
