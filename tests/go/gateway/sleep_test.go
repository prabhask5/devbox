package gateway_test

import (
	"encoding/json"
	"io"
	"net"
	"net/http"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
)

// The sleep's path: the last look before the memory is saved, the user working during the save,
// `--if-idle` refused at once, a request from an earlier awake period, and an editor page open
// through a sleep.

// vmSays makes the fake VM's devbox answer busy with what busy holds (idle when it is empty),
// keep each answer it is given, and say its maintenance is not due.
func (h *harness) vmSays(busy *atomic.Pointer[string], answers *syncBuffer) {
	idle := readContract(h.t, "busy.idle.json")
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, stdin io.Reader, stdout, _ io.Writer) uint32 {
		switch {
		case args[0] == "busy":
			out := idle
			if said := busy.Load(); said != nil {
				out = *said
			}
			_, _ = io.WriteString(stdout, out)
		case args[0] == "nudge" && slices.Contains(args, "--answer"):
			if answers != nil {
				_, _ = io.Copy(answers, stdin)
				_, _ = io.WriteString(answers, "\n")
			}
		case args[0] == "nudge":
			return 2
		case args[0] == "maintain":
			_, _ = io.WriteString(stdout, `{"due":false,"last":0,"ran":false,"v":1}`+"\n")
		case args[0] == "wake":
			_, _ = io.WriteString(stdout, readContract(h.t, "wake.synced.jsonl"))
		}
		return 0
	})
}

func busyNow(t *testing.T) *string {
	out := readContract(t, "busy.busy.json")
	return &out
}

// The user begins to work while the VM's memory is saved (an agent says it works): the save
// cannot be stopped, so the VM wakes again the moment it ends, and the history says why.
func TestAnIdleSleepTheUserWantsBackDuringTheSaveWakesAgainAtOnce(t *testing.T) {
	h := start(t, withFakeClock(), withTimings(func(t *gateway.Timings) { t.SaveWatch = 50 * time.Millisecond }))
	var busy atomic.Pointer[string]
	h.vmSays(&busy, nil)
	h.awake()
	h.incus.SetDelays(0, 800*time.Millisecond)
	h.clock.Advance(15 * time.Minute) // idle: the poll puts it to sleep
	eventually(t, "the sleep to begin", func() bool { return h.status().Sleeping != nil })
	eventually(t, "the save to begin", func() bool {
		s := h.status()
		return s.Sleeping != nil && s.Sleeping.Step == "saving"
	})
	if s := h.status(); s.Idle != nil {
		t.Errorf("an idle countdown while it goes to sleep: %+v", s.Idle)
	}
	busy.Store(busyNow(t)) // claude says it works, during the save
	eventually(t, "the wake right after", func() bool {
		return hasDecision(h.decisions(), gateway.DecisionWake, "you started working while it went to sleep (in the devbox: claude")
	})
	h.wakeDone()
	eventually(t, "the devbox awake again", func() bool { return h.status().State == gateway.StateAwake })
}

// An idle sleep looks at the VM last right before the save, after the maintenance: what
// began meanwhile calls it off.
func TestTheLastLookIsRightBeforeTheSave(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.BusyPoll = time.Hour }))
	var busy atomic.Pointer[string]
	h.vmSays(&busy, nil)
	h.awake()
	busy.Store(busyNow(t))
	<-h.gw.Sleep("idle 5m", true)
	if !hasDecision(h.decisions(), gateway.DecisionCalledOff, "sleep called off: running: claude") {
		t.Errorf("decisions: %+v", h.decisions())
	}
	if h.asleep() {
		t.Error("asleep under an agent at work")
	}
}

// `devbox sleep --if-idle` with a program at work never waits on it: the gateway asks what runs
// before anything else, and refuses at once by name.
func TestASleepAskedIfIdleWithAProgramAtWorkIsRefusedAtOnceByName(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.BusyPoll = time.Hour }))
	var busy atomic.Pointer[string]
	h.vmSays(&busy, nil)
	h.awake()
	busy.Store(busyNow(t))
	request := gateway.SleepRequest{V: 1, At: time.Now().UnixMilli(), IfIdle: true}
	data, _ := json.Marshal(request)
	asked := time.Now()
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), string(data), 0o644)
	eventually(t, "the refusal", func() bool {
		a := h.status().SleepAsked
		return a != nil && a.At == request.At && a.State == "refused"
	})
	// The gateway reads its request file every ConfigPoll: the answer follows it within a second.
	if took := time.Since(asked); took > 3*time.Second {
		t.Errorf("refused after %s", took)
	}
	if a := h.status().SleepAsked; !strings.Contains(a.Why, "claude") {
		t.Errorf("the refusal does not name what runs: %+v", a)
	}
	if h.status().Phase != gateway.PhaseIdle {
		t.Errorf("a sleep began: %s", h.status().Phase)
	}
}

// A `devbox sleep` typed in the VM while it saves its memory is read after the next wake, and
// would put the VM to sleep again a second later. A request from before the VM's last sleep ended
// is for another awake period: refused, and the VM stays awake.
func TestASleepRequestFromBeforeTheLastSleepIsDropped(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.BusyPoll = 100 * time.Millisecond; t.Poll = 100 * time.Millisecond }))
	var busy atomic.Pointer[string]
	var answers syncBuffer
	h.vmSays(&busy, &answers)
	h.awake()
	before := time.Now().UnixMilli()
	<-h.gw.Sleep("test", false)
	<-h.gw.RequestWake("test", "a test")
	h.wakeDone()
	var report map[string]any
	_ = json.Unmarshal([]byte(readContract(t, "busy.idle.json")), &report)
	report["sleep_request"] = map[string]any{"v": 1, "at": before, "force": true, "if_idle": false}
	out, _ := json.Marshal(report)
	said := string(out) + "\n"
	busy.Store(&said)
	eventually(t, "the old request refused", func() bool {
		a := h.status().SleepAsked
		return a != nil && a.At == before && a.State == "refused" && strings.Contains(a.Why, "before the devbox last went to sleep")
	})
	eventually(t, "the devbox told", func() bool { return strings.Contains(answers.String(), "Not asleep") })
	never(t, "a sleep", func() bool { return h.status().Phase != gateway.PhaseIdle || h.asleep() })
}

// A request while a sleep is under way joins it: the VM is told how far it is.
func TestASleepAskedInTheVMWhileOneIsUnderWayJoinsIt(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.SaveWatch = 50 * time.Millisecond; t.BusyPoll = time.Hour }))
	var busy atomic.Pointer[string]
	var answers syncBuffer
	h.vmSays(&busy, &answers)
	h.awake()
	h.incus.SetDelays(0, 1500*time.Millisecond)
	done := h.gw.Sleep("idle 5m", false)
	eventually(t, "the sleep under way", func() bool { return h.status().Phase == gateway.PhaseStopping })
	var report map[string]any
	_ = json.Unmarshal([]byte(readContract(t, "busy.idle.json")), &report)
	report["sleep_request"] = map[string]any{"v": 1, "at": time.Now().UnixMilli(), "force": true, "if_idle": false}
	out, _ := json.Marshal(report)
	said := string(out) + "\n"
	busy.Store(&said)
	eventually(t, "the devbox told it joined", func() bool {
		return strings.Contains(answers.String(), `"began":true`) && strings.Contains(answers.String(), "Already going to sleep: ")
	})
	<-done
}

// An editor tab open while the user puts the VM to sleep must not wake it again, nor stay on
// screen over the sleeping VM. Every editor page carries the gateway's script, which puts the
// gateway's page in its place when a sleep begins; a page load during the save shows the sleep
// and queues no wake; after it, the VM stays asleep until a click or a key.
func TestAnEditorPageThroughASleepTheUserRequestedNeverWakesTheVM(t *testing.T) {
	h := start(t)
	h.awake()
	owner := cookie(h.login())
	workbench := h.get(codeHost, "/workbench", page, owner).body
	if !strings.Contains(workbench, `<script src="/__devbox/editor.js" defer></script></head>`) {
		t.Errorf("the editor's page has no script of the gateway's:\n%s", workbench)
	}
	// The editor's page keeps the boot page's background until the editor draws: no white between.
	if !strings.Contains(workbench, `<style>html{background:#0b0d10}</style>`) {
		t.Errorf("the editor's page does not keep the boot page's background:\n%s", workbench)
	}
	if tokens := readContract(t, filepath.Join("..", "..", "..", "web", "gateway-ui", "tokens.json")); !strings.Contains(tokens, `"bg": "#0b0d10"`) {
		t.Error("the boot page's background is no longer the colour the editor's page is given")
	}
	script := h.get(codeHost, "/__devbox/editor.js").body
	for _, want := range []string{`new EventSource("/__devbox/events")`, `location.replace("/__devbox/asleep?next="`} {
		if !strings.Contains(script, want) {
			t.Errorf("the script has no %q:\n%s", want, script)
		}
	}

	h.incus.SetDelays(0, 800*time.Millisecond)
	done := h.gw.Sleep("put to sleep by you", false)
	eventually(t, "the sleep under way", func() bool { return h.status().Phase == gateway.PhaseStopping })
	// The tab reloads during the save, as a person's load would: it is shown the sleep, no wake.
	during := h.get(codeHost, "/", page, owner, header("Sec-Fetch-User", "?1"), header("Sec-Fetch-Mode", "navigate")).body
	if !strings.Contains(during, `"askWake":true`) {
		t.Errorf("a page load during the save was not asked first:\n%s", during)
	}
	<-done
	never(t, "a wake nobody asked for", func() bool { return h.status().Wake != nil || !h.asleep() })
	asleep := h.get(codeHost, "/__devbox/asleep?next=/workbench", page, owner).body
	if !strings.Contains(asleep, `"askWake":true`) || !strings.Contains(asleep, `"next":"/workbench"`) {
		t.Errorf("the asleep page:\n%s", asleep)
	}
	// Somewhere else is never where it returns to.
	if away := h.get(codeHost, "/__devbox/asleep?next=//example.com/", page, owner).body; !strings.Contains(away, `"next":"/"`) {
		t.Errorf("the asleep page returns elsewhere:\n%s", away)
	}
	never(t, "a wake from the asleep page", func() bool { return h.status().Wake != nil })
	// Nor does a page load after the sleep, whatever the browser says of how it began:
	// the page's button does.
	h.get(codeHost, "/", page, owner, header("Sec-Fetch-User", "?1"), header("Sec-Fetch-Mode", "navigate"))
	never(t, "a wake from a page load", func() bool { return h.status().Wake != nil || !h.asleep() })
	if resp := h.do("POST", codeHost, "/__devbox/wake", "{}", jsonBody, owner); resp.code/100 != 2 {
		t.Fatalf("the button's wake: %d", resp.code)
	}
	if wake := h.wakeDone(); !wake.Done || wake.Cause != "the boot screen's button" {
		t.Errorf("the wake: %+v", wake)
	}
}

// While a sleep is under way the gateway tells the VM its step with every look, so that
// `devbox awake` and `status` there say "going to sleep now", never a countdown that ran out.
func TestTheVMIsToldTheSleepUnderWayWithEachLook(t *testing.T) {
	h := start(t, withFakeClock(), withTimings(func(t *gateway.Timings) { t.SaveWatch = 50 * time.Millisecond }))
	idle := readContract(t, "busy.idle.json")
	var mu sync.Mutex
	var told []string
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, _ io.Reader, stdout, _ io.Writer) uint32 {
		if args[0] == "busy" {
			mu.Lock()
			told = append(told, strings.Join(args, " "))
			mu.Unlock()
			_, _ = io.WriteString(stdout, idle)
		}
		return 0
	})
	h.awake()
	h.incus.SetDelays(0, 800*time.Millisecond)
	h.clock.Advance(15 * time.Minute)
	eventually(t, "the devbox told of the save", func() bool {
		mu.Lock()
		defer mu.Unlock()
		for _, args := range told {
			if strings.Contains(args, " --sleeping saving:") {
				return true
			}
		}
		return false
	})
	mu.Lock()
	defer mu.Unlock()
	if strings.Contains(told[0], "--sleeping") {
		t.Errorf("before the sleep, the devbox is told of no sleep under way: %q", told[0])
	}
}

// A command on this host whose request the gateway does not take for this host's gets the public
// status, and must still hear the refusal the gateway made, or it would wait for an answer that
// never comes. The public status keeps what became of the request, without why, which names what
// runs.
func TestTheAnswerToASleepRequestIsInThePublicStatusWithoutWhy(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.BusyPoll = time.Hour }))
	var busy atomic.Pointer[string]
	h.vmSays(&busy, nil)
	h.awake()
	busy.Store(busyNow(t))
	request := gateway.SleepRequest{V: 1, At: time.Now().UnixMilli(), IfIdle: true}
	data, _ := json.Marshal(request)
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), string(data), 0o644)
	eventually(t, "the refusal", func() bool {
		a := h.status().SleepAsked
		return a != nil && a.At == request.At && a.State == "refused"
	})
	var public gateway.Status
	h.get(codeHost, "/__devbox/status", header("X-Forwarded-For", "203.0.113.9")).json(t, &public)
	if a := public.SleepAsked; a == nil || a.At != request.At || a.State != "refused" || a.Why != "" {
		t.Fatalf("the public status says %+v", a)
	}
}

// The host's own commands are never taken for anyone and given the public status: a refused
// `devbox sleep --if-idle` says why, and `status` what kept the VM awake. A connection from a host
// to its own Docker bridge does not come from the bridge's address: Docker's masquerade rule
// gives it another of the host's (Docker 29.x: to 172.17.0.1 from 10.77.0.10). Here the
// status is asked over real connections, from the loopback and from every other address of this
// machine: each gets the refusal's reason and what kept the VM awake.
func TestThisHostsOwnCommandsGetTheReasonsFromAnyOfItsAddresses(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.BusyPoll = time.Hour }))
	var busy atomic.Pointer[string]
	h.vmSays(&busy, nil)
	h.awake()
	busy.Store(busyNow(t))
	request := gateway.SleepRequest{V: 1, At: time.Now().UnixMilli(), IfIdle: true}
	data, _ := json.Marshal(request)
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), string(data), 0o644)
	eventually(t, "the refusal", func() bool {
		a := h.status().SleepAsked
		return a != nil && a.At == request.At && a.State == "refused"
	})
	from := []net.IP{net.IPv4(127, 0, 0, 1)}
	addrs, _ := net.InterfaceAddrs()
	for _, addr := range addrs {
		if network, ok := addr.(*net.IPNet); ok && network.IP.To4() != nil && !network.IP.IsLoopback() {
			from = append(from, network.IP)
		}
	}
	if len(from) == 1 {
		t.Log("this machine has no address but the loopback: only the loopback was tried")
	}
	for _, ip := range from {
		dialer := &net.Dialer{LocalAddr: &net.TCPAddr{IP: ip}, Timeout: 5 * time.Second}
		own := &http.Client{Transport: &http.Transport{DialContext: dialer.DialContext, DisableKeepAlives: true}}
		resp, err := own.Get(h.base + "/__devbox/status")
		if err != nil {
			t.Fatalf("from %s: %v", ip, err)
		}
		var status gateway.Status
		err = json.NewDecoder(resp.Body).Decode(&status)
		_ = resp.Body.Close()
		if err != nil {
			t.Fatalf("from %s: %v", ip, err)
		}
		if a := status.SleepAsked; a == nil || !strings.HasPrefix(a.Why, "running: ") {
			t.Errorf("from %s, this server's own address, the refusal has no reason: %+v", ip, a)
		}
		if status.Idle == nil || status.Idle.LastActivity == nil {
			t.Errorf("from %s: what last restarted the countdown is left out", ip)
		}
	}
	// Anyone else still gets no reason: through the proxy, whatever address it comes from.
	var public gateway.Status
	h.get(codeHost, "/__devbox/status", header("X-Forwarded-For", "203.0.113.9")).json(t, &public)
	if a := public.SleepAsked; a == nil || a.Why != "" {
		t.Errorf("the public status says %+v", a)
	}
}

// A request in a version this gateway does not read is refused aloud, naming both, never
// ignored: the command that wrote it waits for an answer.
func TestASleepRequestOfAnUnknownVersionIsRefusedNamingBoth(t *testing.T) {
	h := start(t)
	h.awake()
	at := time.Now().UnixMilli()
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), `{"v":2,"at":`+strconv.FormatInt(at, 10)+`,"force":false,"if_idle":true,"by":"moi (devbox-core 1.9.9)"}`, 0o644)
	eventually(t, "the refusal", func() bool {
		a := h.status().SleepAsked
		return a != nil && a.At == at && a.State == "refused"
	})
	why := h.status().SleepAsked.Why
	if !strings.Contains(why, "the request is version 2, which this gateway (devbox ") || !strings.Contains(why, "does not read: update moi (devbox-core 1.9.9), or the gateway") {
		t.Errorf("why: %q", why)
	}
	if h.status().Phase != gateway.PhaseIdle {
		t.Errorf("a sleep began: %s", h.status().Phase)
	}
}
