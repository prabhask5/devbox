package gateway_test

import (
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/gateway"
)

// ARCHITECTURE.md § Gateway, Why it is awake: what restarts the idle countdown, what never does,
// and what the gateway says about each restart and each decision about sleep and waking.

// gatewayIdle is the gateway's own idle time, as /__devbox/status says it now.
func (h *harness) gatewayIdle() int {
	h.t.Helper()
	status := h.status()
	if status.Idle == nil {
		h.t.Fatal("no idle report")
	}
	return status.Idle.GatewayIdleMs
}

// settled waits for the requests just made to have been counted, if they count: two polls.
func settled() { time.Sleep(60 * time.Millisecond) }

func TestWhatABrowserFetchesByItselfNeverCountsWhateverItsPath(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	owner := cookie(signedCookie(t, h.clock.Now().Add(24*time.Hour)))
	const worker = "/_static/out/browser/serviceWorker.js"
	h.clock.Advance(5 * time.Minute)
	for _, by := range []requestOption{
		header("Service-Worker", "script"),
		header("Sec-Fetch-Dest", "serviceworker"),
		header("Sec-Fetch-Dest", "sharedworker"),
		header("Sec-Fetch-Dest", "manifest"),
		header("Sec-Fetch-Dest", "empty"),
	} {
		if resp := h.get(codeHost, worker, owner, by); resp.code != 200 {
			t.Fatalf("HTTP %d", resp.code)
		}
	}
	settled()
	if got := h.gatewayIdle(); got != 5*60000 {
		t.Errorf("what the browser fetched by itself restarted the countdown: idle %d ms", got)
	}
	// The same path, asked for by a person, counts.
	h.get(codeHost, worker, owner)
	settled()
	if got := h.gatewayIdle(); got != 0 {
		t.Errorf("a request of the user did not count: idle %d ms", got)
	}
	cause := h.status().Idle.LastActivity
	if cause == nil || cause.Kind != gateway.ActivityEditor || cause.Detail != "editor: GET "+worker {
		t.Errorf("the cause: %+v", cause)
	}
	if !strings.Contains(h.logs.String(), "idle countdown restarted: editor: GET "+worker) {
		t.Errorf("the journal does not say why the countdown restarted:\n%s", h.logs)
	}
}

func TestRequestsOfSomeoneNotLoggedInAreNeverActivity(t *testing.T) {
	h := start(t, withFakeClock(), withCodeServerLogin(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	h.awake()
	// An internet scanner, a crawler, a link preview: every 30 s for 15 minutes.
	for step := 1; step <= 29; step++ {
		h.clock.Advance(30 * time.Second)
		h.get(codeHost, "/", page)
		h.get(codeHost, "/stable-FAKE/static/x.js")
		if step%10 == 0 {
			settled()
			if got := h.gatewayIdle(); got != step*30000 {
				t.Fatalf("after %d anonymous requests the gateway has been idle %d ms", step, got)
			}
		}
	}
	h.clock.Advance(30 * time.Second)
	eventually(t, "the devbox to sleep on time", h.asleep)
}

func TestTheGatewaysOwnPagesAreNeverActivity(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	owner := cookie(signedCookie(t, h.clock.Now().Add(24*time.Hour)))
	h.advance(7 * time.Minute)
	for _, path := range []string{"/__devbox/awake", "/__devbox/status", "/__devbox/health", "/__devbox/history"} {
		if resp := h.get(codeHost, path, owner, page); resp.code != 200 {
			t.Fatalf("%s: HTTP %d", path, resp.code)
		}
	}
	settled()
	if got := h.gatewayIdle(); got != 7*60000 {
		t.Errorf("the gateway's own pages restarted the countdown: idle %d ms", got)
	}
}

func TestTheStatusSaysTheCountdownAsOfNowNotAsOfTheLastPoll(t *testing.T) {
	h := start(t, withFakeClock(), withTimings(func(t *gateway.Timings) { t.Poll = time.Hour }))
	h.awake()
	h.clock.Advance(4 * time.Minute)
	idle := h.status().Idle
	if idle.GatewayIdleMs != 4*60000 || idle.IdleMs != 4*60000 {
		t.Errorf("between polls: %+v", idle)
	}
	if idle.SleepsAt == nil || *idle.SleepsAt != int(h.clock.Now().Add(11*time.Minute).UnixMilli()) {
		t.Errorf("when it sleeps: %v", idle.SleepsAt)
	}
}

// A wake 2 minutes ago with an idle limit of 5 minutes sleeps 10 minutes after
// the wake (sleep.min_up), 8 minutes from now, and the status says that floor is what holds it.
func TestTheFloorAfterAWakeIsSaidWhenItIsWhatHoldsTheSleep(t *testing.T) {
	h := start(t, withFakeClock(), withTimings(func(t *gateway.Timings) { t.Poll = time.Hour }),
		withConfig("[sleep]\nidle = \"5m\"\nmin_up = \"10m\""))
	h.awake()
	h.clock.Advance(2 * time.Minute)
	idle := h.status().Idle
	if idle.SleepsAt == nil || *idle.SleepsAt != int(h.clock.Now().Add(8*time.Minute).UnixMilli()) {
		t.Errorf("when it sleeps: %v", idle.SleepsAt)
	}
	if idle.AfterWakeMs == nil || *idle.AfterWakeMs != 10*60000 {
		t.Errorf("the floor is not said: %v", idle.AfterWakeMs)
	}
	// past the floor, the idle limit holds it, and the floor is not said
	h.clock.Advance(9 * time.Minute)
	if idle := h.status().Idle; idle.AfterWakeMs != nil {
		t.Errorf("the floor is said past it: %v", *idle.AfterWakeMs)
	}
}

// The editor's page wakes as `ssh devbox` does, by a button as that does by Enter. Chrome marks a
// load its user began (Sec-Fetch-User: ?1); WebKit, every browser on iOS, never does. No page load
// wakes the VM, with ?1, without it or without any fetch metadata: the page shows the button, and
// the button wakes.
func TestNoPageLoadWakesTheVMOnlyTheButton(t *testing.T) {
	h := start(t, stoppedVM(true))
	owner := cookie(signedCookie(t, time.Now().Add(24*time.Hour)))
	for name, how := range map[string][]requestOption{
		"begun by its user (?1)": {header("Sec-Fetch-Mode", "navigate"), header("Sec-Fetch-User", "?1")},
		"not begun by its user":  {header("Sec-Fetch-Mode", "navigate"), header("Sec-Fetch-Dest", "document")},
		"no fetch metadata":      nil,
	} {
		boot := h.get(codeHost, "/", append([]requestOption{page, owner}, how...)...).boot(t)
		if boot["askWake"] != true || boot["needsAuth"] != false {
			t.Errorf("%s: the boot screen: %v", name, boot)
		}
	}
	never(t, "a wake for a page load", func() bool { return len(h.incus.StateChanges()) > 0 })
	// The page's button (a key on the page posts the same)
	if resp := h.do("POST", codeHost, "/__devbox/wake", "{}", jsonBody, owner); resp.code/100 != 2 {
		t.Fatalf("the button: HTTP %d %s", resp.code, resp.body)
	}
	if wake := h.wakeDone(); !wake.Done || wake.Cause != "the boot screen's button" {
		t.Errorf("the wake: %+v", wake)
	}
}

// decisionsOf is /__devbox/history's decisions.
func (h *harness) decisions() []gateway.Decision {
	h.t.Helper()
	resp := h.get(codeHost, "/__devbox/history", cookie(signedCookie(h.t, h.now().Add(24*time.Hour))))
	var history struct {
		Decisions []gateway.Decision `json:"decisions"`
	}
	resp.json(h.t, &history)
	return history.Decisions
}

func hasDecision(decisions []gateway.Decision, kind, text string) bool {
	for _, decision := range decisions {
		if decision.Kind == kind && strings.Contains(decision.Text, text) {
			return true
		}
	}
	return false
}

func TestEverySleepAndWakeDecisionIsInTheJournalAndTheHistory(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	h.awake()
	h.clock.Advance(15 * time.Minute)
	h.stopRecorded()
	<-h.gw.RequestWake("ssh", "Rex (iPhone) reconnected")
	h.wakeDone()

	want := []struct{ kind, text string }{
		{gateway.DecisionCheck, "nothing keeps the devbox awake"},
		{gateway.DecisionSleep, "going to sleep: idle 15m"},
		{gateway.DecisionMaintain, "the maintenance before the sleep is not due"},
		{gateway.DecisionSlept, "asleep (memory saved): idle 15m"},
		{gateway.DecisionWake, "waking: Rex (iPhone) reconnected"},
		{gateway.DecisionWake, "awake: Rex (iPhone) reconnected"},
	}
	decisions := h.decisions()
	journal := h.logs.String()
	for _, w := range want {
		if !hasDecision(decisions, w.kind, w.text) {
			t.Errorf("no %s decision %q in %+v", w.kind, w.text, decisions)
		}
		if !strings.Contains(journal, "decision: "+w.text) {
			t.Errorf("no journal line for %q", w.text)
		}
	}
	// Kept across a restart of the gateway.
	data, err := os.ReadFile(filepath.Join(h.stateDir, "decisions.json"))
	if err != nil || !strings.Contains(string(data), "Rex (iPhone) reconnected") {
		t.Errorf("decisions.json: %s %v", data, err)
	}
}

func TestEveryPlaceSaysAsleepAfterASleepAndAwakeAfterAStartByHand(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	if status, health := h.status(), h.health(); status.State != gateway.StateAwake || health.State != gateway.StateAwake {
		t.Errorf("awake: %s and %s", status.State, health.State)
	}
	<-h.gw.Sleep("test", false)
	if status, health := h.status(), h.health(); status.State != gateway.StateAsleep || health.State != gateway.StateAsleep {
		t.Errorf("after a sleep: %s and %s", status.State, health.State)
	}
	// `incus start` by hand.
	h.incus.SetInstance("devbox", "Running", false)
	h.advance(time.Second)
	eventually(t, "the gateway to see it awake", func() bool {
		return h.status().State == gateway.StateAwake && h.health().State == gateway.StateAwake
	})
	if !strings.Contains(h.logs.String(), "the devbox was started outside the gateway") {
		t.Errorf("the journal does not say the devbox was started outside the gateway:\n%s", h.logs)
	}
	if !hasDecision(h.decisions(), gateway.DecisionStarted, "started outside the gateway") {
		t.Errorf("decisions: %+v", h.decisions())
	}
}

func TestDevboxSleepOnTheHostPutsTheVMToSleepAsYours(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	request := gateway.SleepRequest{V: 1, At: h.clock.Now().UnixMilli(), Force: true}
	data, _ := json.Marshal(request)
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), string(data), 0o644)
	stop := h.stopRecorded()
	if stop.By != "you" || stop.Reason != "put to sleep by you" {
		t.Errorf("the stop: %+v", stop)
	}
	if asked := h.status().SleepAsked; asked == nil || asked.State != "asleep" || asked.At != request.At {
		t.Errorf("the answer: %+v", asked)
	}
	// Asked again, asleep already: refused, with why, and nothing changes.
	request.At += 1000
	data, _ = json.Marshal(request)
	h.writeFile(filepath.Join(h.configDir, gateway.SleepRequestFile), string(data), 0o644)
	eventually(t, "the second request to be answered", func() bool {
		asked := h.status().SleepAsked
		return asked != nil && asked.At == request.At && asked.State == "refused" && asked.Why == "the devbox is not awake"
	})
}

func TestTheFixtureOfASleepRequestIsReadAsTheCLIWritesIt(t *testing.T) {
	var request gateway.SleepRequest
	if err := json.Unmarshal([]byte(readContract(t, "sleep-request.json")), &request); err != nil {
		t.Fatal(err)
	}
	if request.V != 1 || request.At != 1790000000000 || !request.Force || request.IfIdle {
		t.Errorf("sleep-request.json: %+v", request)
	}
}

func TestRefusedSSHConnectionsAreNeverActivity(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	h.clock.Advance(10 * time.Minute)
	stranger, _ := newKey(t)
	for range 100 {
		// Once: the harness's h.ssh retries a refusal for two seconds.
		if client, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig("dev", stranger)); err == nil {
			_ = client.Close()
			t.Fatal("a key nobody paired logged in")
		}
	}
	settled()
	if got := h.gatewayIdle(); got != 10*60000 {
		t.Errorf("refused connections restarted the countdown: idle %d ms", got)
	}
}

func TestTheSafetyNetTellsThePhoneOnceADayWhenNobodyIsThere(t *testing.T) {
	n := newNtfy(t)
	h := start(t, withFakeClock(), withNtfy(n))
	r := h.runs(readContract(t, "busy.busy.json"))
	h.awake()
	safety := func() []string {
		var said []string
		for _, push := range n.got() {
			if strings.Contains(push, "with nobody connected") {
				said = append(said, push)
			}
		}
		return said
	}
	h.checked(r)
	h.advance(5*time.Hour + 59*time.Minute)
	h.checked(r)
	if got := safety(); len(got) != 0 {
		t.Fatalf("before six hours: %v", got)
	}
	h.advance(time.Minute)
	h.checked(r)
	eventually(t, "the push", func() bool { return len(safety()) == 1 })
	if got := safety()[0]; !strings.Contains(got, "Click: https://"+codeHost+"/__devbox/awake") || !strings.Contains(got, "claude on pts/3") {
		t.Errorf("the push: %s", got)
	}
	h.advance(23 * time.Hour)
	h.checked(r)
	never(t, "a second push the same day", func() bool { return len(safety()) > 1 })
	h.advance(time.Hour)
	h.checked(r)
	eventually(t, "the next day's push", func() bool { return len(safety()) == 2 })
}

func TestAWakeOverSSHSaysWhoseConnectionWokeIt(t *testing.T) {
	for _, c := range []struct{ client, cause string }{
		{"SSH-2.0-rex_1.0.1", "Rex (laptop) reconnected"},
		{"SSH-2.0-OpenSSH_9.6", "an SSH login (laptop)"},
	} {
		t.Run(c.client, func(t *testing.T) {
			h := start(t, stoppedVM(true))
			config := h.clientConfig(vmUser, h.pair())
			config.ClientVersion = c.client
			var client *ssh.Client
			eventually(t, "a login", func() bool {
				var err error
				client, err = ssh.Dial("tcp", h.sshAddr, config)
				return err == nil
			})
			defer client.Close()
			wakeByKey(t, client)
			if wake := h.wakeDone(); wake.Cause != c.cause || wake.Reason != "ssh" {
				t.Errorf("the wake: cause %q, reason %q", wake.Cause, wake.Reason)
			}
			if !hasDecision(h.decisions(), gateway.DecisionWake, "waking: "+c.cause) {
				t.Errorf("decisions: %+v", h.decisions())
			}
		})
	}
}

func TestDevboxSleepInTheVMReachesTheGatewayThroughBusy(t *testing.T) {
	h := start(t, withFakeClock())
	// Something runs, which the user was shown and chose to sleep over.
	busy := strings.Replace(busyWith(programJSON("1-1", "node vite", "pts/2", "")), `"v":1}`,
		`"sleep_request":{"at":`+strconv.FormatInt(h.clock.Now().UnixMilli(), 10)+`,"force":true,"if_idle":false,"v":1},"v":1}`, 1)
	h.runs(busy)
	h.awake()
	stop := h.stopRecorded()
	if stop.By != "you" || stop.Reason != "put to sleep by you" {
		t.Errorf("the stop: %+v", stop)
	}
}

func TestAnOlderDevboxInTheVMIsAskedAsBefore(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	var asked []string
	var mu sync.Mutex
	h.program(".local/bin/devbox", func(args []string) (string, uint32) {
		mu.Lock()
		defer mu.Unlock()
		asked = append(asked, strings.Join(args, " "))
		if args[0] != "busy" {
			return "", 0
		}
		for _, arg := range args {
			if arg == "--idle-secs" {
				return "error: unexpected argument '--idle-secs' found\n", 2 // clap's usage error
			}
		}
		return readContract(t, "busy.busy.json"), 0
	})
	h.awake()
	h.clock.Advance(16 * time.Minute)
	never(t, "sleeping while an agent runs", h.asleep)
	mu.Lock()
	defer mu.Unlock()
	joined := strings.Join(asked, "\n")
	if !strings.Contains(joined, "busy --json --idle-secs 900") || !strings.Contains(joined, "busy --json\n") {
		t.Errorf("asked: %s", joined)
	}
}

func TestTheAwakePageSaysWhatEachAgentDoesAndWhyTheCountdownRestarted(t *testing.T) {
	h := start(t, withFakeClock())
	waiting := programJSON("9-9", "claude", "pts/2", `,"agent":true,"quiet_secs":1200,"state":"waiting","keeps_awake":false`)
	working := programJSON("8-8", "codex", "pts/4", `,"agent":true,"quiet_secs":3,"state":"working","doing":"cargo test","keeps_awake":true`)
	r := h.runs(busyWith(waiting, working))
	h.awake()
	h.checked(r)
	owner := cookie(signedCookie(t, h.clock.Now().Add(24*time.Hour)))
	page := h.get(codeHost, "/__devbox/awake", owner).body
	for _, want := range []string{
		"<title>1 program keeps devbox awake</title>",
		"Agent waiting for you for 20m; it does not keep devbox awake",
		"Agent at work: running cargo test",
		"The countdown restarted at 00:06 EST: in the devbox: x.",
		"<li>00:06 EST keeps the devbox awake: x — found ",
	} {
		if !strings.Contains(page, want) {
			t.Errorf("the page has no %q:\n%s", want, page)
		}
	}
}

func TestWhoWokeTheVMAndWhatRunsIsTheUsersAlone(t *testing.T) {
	h := start(t, stoppedVM(true))
	<-h.gw.RequestWake("ssh", "Rex (iPhone) reconnected")
	h.wakeDone()
	viaProxy := header("X-Forwarded-For", "198.51.100.7")
	for _, path := range []string{"/__devbox/status"} {
		body := h.get(codeHost, path, viaProxy).body
		if strings.Contains(body, "iPhone") || strings.Contains(body, "lastActivity") || strings.Contains(body, `"cause"`) {
			t.Errorf("someone not logged in sees: %s", body)
		}
		owner := cookie(signedCookie(t, time.Now().Add(24*time.Hour)))
		if body := h.get(codeHost, path, viaProxy, owner).body; !strings.Contains(body, `"cause":"Rex (iPhone) reconnected"`) {
			t.Errorf("the user does not see who woke it: %s", body)
		}
	}
}

func TestThePhoneHearsOnceAnHourBeforeAClosedTerminalsProgramStops(t *testing.T) {
	n := newNtfy(t)
	h := start(t, withFakeClock(), withNtfy(n))
	now := h.clock.Now().Unix()
	closedAt := now - 23*3600 - 30*60
	leftover := func(stopsAt int64, stopped string) string {
		item := `{"id":"3000-30000","name":"node qa-session","closed_at":` + strconv.FormatInt(closedAt, 10) + `,"stops_at":` + strconv.FormatInt(stopsAt, 10) + `}`
		return strings.Replace(busyWith(programJSON("3000-30000", "node qa-session", "terminal-x", "")), `"v":1}`, `"leftovers":[`+item+`]`+stopped+`,"v":1}`, 1)
	}
	r := h.runs(leftover(now+30*60, ""))
	h.awake()
	h.checked(r)
	h.checked(r)
	told := func() []string {
		var said []string
		for _, push := range n.got() {
			if strings.Contains(push, "stops in an hour") {
				said = append(said, push)
			}
		}
		return said
	}
	eventually(t, "the push", func() bool { return len(told()) == 1 })
	if got := told()[0]; !strings.Contains(got, "node qa-session (from a Rex terminal closed yesterday at 00:36 EST) stops at 00:36 EST. Keep it: `devbox awake keep 3000-30000`") {
		t.Errorf("the push: %s", got)
	}
	never(t, "a second push", func() bool { return len(told()) > 1 })
	r.set(strings.Replace(busyWith(), `"v":1}`, `"leftovers_stopped":[{"id":"3000-30000","name":"node qa-session","closed_at":`+strconv.FormatInt(closedAt, 10)+`,"stopped_at":`+strconv.FormatInt(now, 10)+`}],"v":1}`, 1), 0)
	h.checked(r)
	if !hasDecision(h.decisions(), gateway.DecisionStopped, "stopped node qa-session, left running by a Rex terminal closed at 00:36 EST") {
		t.Errorf("decisions: %+v", h.decisions())
	}
}

// Someone logged in to code-server and not to the gateway (a browser that followed a wake into
// the editor without the wake password) is using the editor: what code-server answers as to its
// own session counts, its WebSocket from the 101 on.
func TestSomeoneLoggedInToCodeServerAloneIsUsingTheEditor(t *testing.T) {
	h := start(t, withFakeClock(), withCodeServerLogin(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nactivity_bytes_per_min = 4096"))
	h.awake()
	session := cookie("code-server-session=" + codeSession)

	h.advance(5 * time.Minute)
	if resp := h.get(codeHost, "/", page, session); resp.code != 200 {
		t.Fatalf("code-server's page: HTTP %d", resp.code)
	}
	settled()
	if got := h.gatewayIdle(); got != 0 {
		t.Errorf("a page code-server served to its session did not count: idle %d ms", got)
	}
	if last := h.status().Idle.LastActivity; last == nil || last.Kind != gateway.ActivityEditor || last.Detail != "editor: GET /" {
		t.Errorf("last activity: %+v", last)
	}

	h.advance(5 * time.Minute)
	h.do("POST", codeHost, "/upload", strings.Repeat("x", 30000), session)
	settled()
	if got := h.gatewayIdle(); got != 0 {
		t.Errorf("an upload to code-server's session did not count: idle %d ms", got)
	}
	var tuning struct{ BytesPerMinute []struct{ Bytes int64 } }
	eventually(t, "the upload in the traffic log", func() bool {
		h.get(codeHost, "/__devbox/history", cookie(signedCookie(t, h.clock.Now().Add(time.Hour)))).json(t, &tuning)
		for _, minute := range tuning.BytesPerMinute {
			if minute.Bytes >= 30000 {
				return true
			}
		}
		return false
	})

	socket, code := h.dialWS(codeHost, "/ws", "Cookie: code-server-session="+codeSession)
	if code != 101 {
		t.Fatalf("code-server's WebSocket: %d", code)
	}
	h.advance(5 * time.Minute)
	socket.echo(t, strings.Repeat("x", 5000)) // typing and pasting
	eventually(t, "the WebSocket's input to count", func() bool { return h.gatewayIdle() == 0 })

	// The wake cookie counts as before, whatever code-server answers.
	h.advance(5 * time.Minute)
	if resp := h.get(codeHost, "/", page, cookie(signedCookie(t, h.clock.Now().Add(time.Hour)))); resp.code != http.StatusFound {
		t.Fatalf("without code-server's session: HTTP %d", resp.code)
	}
	settled()
	if got := h.gatewayIdle(); got != 0 {
		t.Errorf("a request with the wake cookie did not count: idle %d ms", got)
	}
}

// Without either login, code-server sends a page to its login and refuses the rest: none of it,
// nor its login page and static files, which it serves to anybody, is someone using the editor.
func TestCodeServersLoginAndRefusalsAreNotUse(t *testing.T) {
	h := start(t, withFakeClock(), withCodeServerLogin(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nactivity_bytes_per_min = 4096"))
	h.awake()
	h.advance(5 * time.Minute)
	if resp := h.get(codeHost, "/", page); resp.code != http.StatusFound || !strings.Contains(resp.header.Get("Location"), "login") {
		t.Fatalf("without a session: HTTP %d to %q", resp.code, resp.header.Get("Location"))
	}
	if resp := h.get(codeHost, "/login", page); resp.code != 200 {
		t.Fatalf("code-server's login page: HTTP %d", resp.code)
	}
	h.get(codeHost, "/_static/out/browser/serviceWorker.js")
	if resp := h.do("POST", codeHost, "/upload", strings.Repeat("x", 30000)); resp.code != http.StatusUnauthorized {
		t.Fatalf("an upload without a session: HTTP %d", resp.code)
	}
	if _, code := h.dialWS(codeHost, "/ws", "Cookie: code-server-session=FAKE-not-it"); code == 101 {
		t.Fatal("code-server let a WebSocket in without its session")
	}
	settled()
	if got := h.gatewayIdle(); got != 5*60000 {
		t.Errorf("requests code-server did not let in restarted the countdown: idle %d ms", got)
	}
	var tuning struct{ BytesPerMinute []struct{ Bytes int64 } }
	h.get(codeHost, "/__devbox/history", cookie(signedCookie(t, h.clock.Now().Add(time.Hour)))).json(t, &tuning)
	for _, minute := range tuning.BytesPerMinute {
		if minute.Bytes >= 30000 {
			t.Errorf("a refused upload's bytes were counted: %+v", tuning.BytesPerMinute)
		}
	}
}

// `devbox status --why` reads decisions.json on the host: the file has the shape of the shared
// fixture, which the Rust tests read too. Were the two to disagree, `--why` would say
// the gateway decided nothing in a day it decided all day.
func TestTheHistoryFileHasTheShapeTheCLIReads(t *testing.T) {
	fixture := readContract(t, "decisions.json")
	var decisions []gateway.Decision
	if err := json.Unmarshal([]byte(fixture), &decisions); err != nil {
		t.Fatal(err)
	}
	data, err := json.MarshalIndent(decisions, "", " ")
	if err != nil || string(data)+"\n" != fixture {
		t.Errorf("the gateway writes\n%s\nthe fixture is\n%s", data, fixture)
	}

	h := start(t, withFakeClock())
	r := h.runs(readContract(t, "busy.busy.json"))
	h.awake()
	h.checked(r)
	written, err := os.ReadFile(filepath.Join(h.stateDir, "decisions.json"))
	if err != nil || !strings.HasPrefix(string(written), "[\n {\n  \"at\": ") {
		t.Errorf("decisions.json: %s %v", written, err)
	}
}

// An idle check that finds what the one before found is one entry that counts, not an entry
// each, nor none; it says why the agent is at work.
func TestAnIdleCheckThatFindsTheSameAgainIsCountedAndSaysWhy(t *testing.T) {
	h := start(t, withFakeClock())
	r := h.runs(readContract(t, "busy.busy.json"))
	h.awake()
	for range 3 {
		h.checked(r)
		h.advance(time.Minute)
	}
	h.checked(r)
	var checks []gateway.Decision
	for _, decision := range h.decisions() {
		if decision.Kind == gateway.DecisionCheck {
			checks = append(checks, decision)
		}
	}
	if len(checks) != 1 {
		t.Fatalf("checks: %+v", checks)
	}
	if got := checks[0]; got.Count < 3 || got.Until <= got.At || got.Text != "keeps the devbox awake: claude on pts/3 (claude: just seen)" {
		t.Errorf("the check: %+v", got)
	}
}

// The VM says when it sleeps: the gateway tells `devbox busy` when that is, with
// its floor after a wake, and an older devbox in the VM is asked as before.
func TestTheVMIsToldWhenItSleeps(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"10m\""))
	var asked []string
	var mu sync.Mutex
	h.program(".local/bin/devbox", func(args []string) (string, uint32) {
		mu.Lock()
		defer mu.Unlock()
		asked = append(asked, strings.Join(args, " "))
		return readContract(t, "busy.idle.json"), 0
	})
	h.awake()
	h.clock.Advance(time.Minute)
	eventually(t, "a check that says when", func() bool {
		mu.Lock()
		defer mu.Unlock()
		return strings.Contains(strings.Join(asked, "\n"), " --sleeps-at ")
	})
	idle := h.status().Idle
	if idle == nil || idle.SleepsAt == nil {
		t.Fatalf("the gateway does not know when it sleeps: %+v", idle)
	}
}

// The Rex app on a computer retries all day while the devbox sleeps. Were each held reconnect an
// entry of its own, hundreds in a day would push the sleeps and wakes out of the history
// `status --why` shows: one device's reconnects are one entry a sleep, which counts them and says
// from when to when.
func TestHeldReconnectsAreOneEntryASleepAndPushNoSleepOutOfTheHistory(t *testing.T) {
	h := start(t, stoppedVM(true))
	signer := h.pair()
	count := func() (entries, total int) {
		for _, d := range h.decisions() {
			if d.Kind == gateway.DecisionHeld {
				entries++
				total += max(d.Count, 1)
			}
		}
		return entries, total
	}
	// Each stays connected until the gateway has counted it: one that hangs up before its request
	// was looked at was never held. The gateway serves 32 at a time, so a batch and the one before
	// it, which is still hanging up, fit together.
	held := func(n int) {
		for batch := 0; batch < n; batch += 16 {
			size := min(16, n-batch)
			_, before := count()
			clients := make(chan *ssh.Client, size)
			for range size {
				go func() {
					client := h.mustSSH(signer)
					if session, err := client.NewSession(); err == nil {
						_ = session.Start("rex __internal dial-stdio")
					}
					clients <- client
				}()
			}
			eventually(t, "the batch to be held", func() bool { _, total := count(); return total == before+size })
			for range size {
				_ = (<-clients).Close()
			}
		}
	}
	held(600)
	eventually(t, "600 held reconnects", func() bool { _, total := count(); return total == 600 })
	if entries, _ := count(); entries != 1 {
		t.Fatalf("%d entries for one device in one sleep: %v", entries, h.decisions())
	}
	// A wake and a sleep, then the same device again: an entry of the new sleep.
	<-h.gw.RequestWake("test", "a test")
	h.wakeDone()
	<-h.gw.Sleep("test", false)
	held(3)
	eventually(t, "the next sleep's entry", func() bool { entries, _ := count(); return entries == 2 })
	slept := 0
	for _, d := range h.decisions() {
		if d.Kind == gateway.DecisionSlept {
			slept++
		}
	}
	if slept == 0 {
		t.Errorf("the sleep is gone from the history: %v", h.decisions())
	}
	for _, d := range h.decisions() {
		if d.Kind == gateway.DecisionHeld && d.Count == 600 && d.Until < d.At {
			t.Errorf("the entry says no end: %+v", d)
		}
	}
}
