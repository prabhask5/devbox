package gateway_test

import (
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

// stopRecorded waits until the gateway has finished putting the VM to sleep and returns what
// it recorded.
func (h *harness) stopRecorded() gateway.LastStop {
	h.t.Helper()
	var stop gateway.LastStop
	eventually(h.t, "the stop to be recorded", func() bool {
		status := h.status()
		if status.LastStop == nil || status.Phase != gateway.PhaseIdle || status.VM != gateway.VMStopped {
			return false
		}
		stop = *status.LastStop
		return true
	})
	return stop
}

func (h *harness) asleep() bool {
	status, _ := h.incus.Instance("devbox")
	return status == "Stopped"
}

func lastStop(t testing.TB, h *harness) gateway.LastStop {
	t.Helper()
	var stop gateway.LastStop
	data, err := os.ReadFile(filepath.Join(h.stateDir, "last-stop.json"))
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(data, &stop); err != nil {
		t.Fatal(err)
	}
	return stop
}

func TestSleepsWhenTheGatewayHasBeenIdle(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()

	// Idle for less than sleep.idle (15m): stays up.
	h.clock.Advance(14 * time.Minute)
	eventually(t, "the idle report", func() bool { idle := h.status().Idle; return idle != nil && idle.IdleMs == 14*60000 })
	idle := h.status().Idle
	if idle.GatewayIdleMs != 14*60000 || idle.LimitMs != 15*60000 {
		t.Errorf("idle report: %+v", idle)
	}
	never(t, "sleeping before the idle limit", h.asleep)

	h.clock.Advance(time.Minute)
	eventually(t, "the VM to be put to sleep", h.asleep)
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"stop stateful=true"}) {
		t.Errorf("state changes: %v", got)
	}
	if got := h.incus.StateChanges()[0]["timeout"]; got != float64(1) {
		t.Errorf("stop timeout sent to Incus: %v", got)
	}
	h.stopRecorded()
	status := h.status()
	if status.VM != gateway.VMStopped || status.Phase != gateway.PhaseIdle || status.Idle != nil ||
		status.LastStop.Reason != "idle 15m" || status.LastStop.Mode != "stateful" || status.LastStop.At != int(h.clock.Now().UnixMilli()) {
		t.Errorf("status after sleeping: %+v, last stop %+v", status, status.LastStop)
	}
	if stop := lastStop(t, h); stop != *status.LastStop {
		t.Errorf("last-stop.json: %+v", stop)
	}
	// Asleep is healthy, once a poll has seen Incus at the new time.
	eventually(t, "asleep to be healthy", func() bool {
		health := h.health()
		return health.Status == gateway.HealthOK && health.VM == gateway.VMStopped
	})
}

func TestMinUpAndModeOffKeepTheVMAwake(t *testing.T) {
	t.Run("min_up", func(t *testing.T) {
		h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"1m\"\nmin_up = \"30m\""))
		h.awake()
		h.clock.Advance(29 * time.Minute)
		never(t, "sleeping before min_up", h.asleep)
		h.clock.Advance(time.Minute)
		if reason := h.stopRecorded().Reason; reason != "idle 30m" {
			t.Errorf("reason: %s", reason)
		}
	})
	t.Run("mode off", func(t *testing.T) {
		h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nmode = \"off\""))
		h.awake()
		h.clock.Advance(10 * time.Hour)
		never(t, "sleeping with sleep.mode = off", h.asleep)
		if health := h.health(); health.Status != gateway.HealthOK {
			t.Errorf("a VM that never sleeps by choice is healthy: %+v", health)
		}
	})
	t.Run("mode shutdown", func(t *testing.T) {
		h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nmode = \"shutdown\""))
		h.awake()
		h.clock.Advance(16 * time.Minute)
		eventually(t, "the VM to be shut down", h.asleep)
		if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"stop"}) {
			t.Errorf("state changes: %v", got)
		}
		if mode := h.stopRecorded().Mode; mode != "shutdown" {
			t.Errorf("mode: %s", mode)
		}
	})
}

func TestAFailedStatefulStopFallsBackToACleanShutdown(t *testing.T) {
	h := start(t)
	h.awake()
	h.incus.Fail(incusfake.FailStatefulStop, "Failed to save instance state: not enough disk space")
	<-h.gw.Sleep("test", false)
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"stop stateful=true", "stop"}) {
		t.Errorf("state changes: %v", got)
	}
	status := h.status()
	if status.VM != gateway.VMStopped || status.LastStop.Mode != "shutdown (stateful failed)" || status.LastStop.Reason != "test" {
		t.Errorf("after the fallback: %s %+v", status.VM, status.LastStop)
	}
	if health := h.health(); health.Status != gateway.HealthOK {
		t.Errorf("health: %+v", health)
	}
	// The next wake is a cold boot: there is no saved state.
	<-h.gw.RequestWake("test", "a test")
	if wake := h.wakeDone(); wake.Kind != gateway.WakeCold {
		t.Errorf("wake after a clean shutdown: %s", wake.Kind)
	}
}

func TestAFailedStopIsAHealthProblemForAnHour(t *testing.T) {
	// An idle limit beyond the hour, so that no sleep of its own fails again meanwhile.
	h := start(t, withFakeClock(), withConfig("[sleep]\nmin_up = \"5m\"\nidle = \"2h\""))
	h.awake()
	h.incus.Fail(incusfake.FailStop, "Instance is busy running a backup")
	<-h.gw.Sleep("test", false)
	status := h.status()
	if status.VM != gateway.VMRunning || status.Phase != gateway.PhaseIdle || status.LastStop != nil {
		t.Errorf("after a failed stop: %+v", status)
	}
	problem := "last sleep failed: incus: Instance is busy running a backup"
	if health := h.health(); !reflect.DeepEqual(health.Problems, []string{problem}) {
		t.Errorf("health: %+v", health)
	}
	if resp := h.get(codeHost, "/", page); resp.body != "<html>code-server</html>" {
		t.Errorf("the VM still serves: %s", resp.body)
	}
	h.clock.Advance(61 * time.Minute)
	eventually(t, "health to recover an hour after the failed stop", func() bool { return h.health().Status == gateway.HealthOK })
}

func TestProxiedRequestsCountAsActivityExceptStreamsAndHealthChecks(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	// Only someone logged in uses the devbox.
	owner := cookie(signedCookie(t, h.clock.Now().Add(24*time.Hour)))
	idleMs := func() int {
		h.t.Helper()
		before := h.status().ServerNow
		var idle *gateway.Idle
		eventually(t, "a fresh idle report", func() bool {
			status := h.status()
			idle = status.Idle
			return idle != nil && status.ServerNow >= before
		})
		time.Sleep(60 * time.Millisecond) // two polls, so the report reflects the requests made before
		return h.status().Idle.GatewayIdleMs
	}

	h.clock.Advance(10 * time.Minute)
	eventually(t, "a poll at the new time", func() bool { return h.health().Status == gateway.HealthOK })
	for _, request := range [][2]string{
		{codeHost, "/healthz"}, {codeHost, "/__devbox/status"}, {codeHost, "/__devbox/health"},
	} {
		if resp := h.get(request[0], request[1]); resp.code != 200 {
			t.Fatalf("%s%s: HTTP %d", request[0], request[1], resp.code)
		}
	}
	if resp := h.do(http.MethodHead, codeHost, "/__devbox/health", ""); resp.code != 200 {
		t.Fatalf("HEAD /__devbox/health: HTTP %d", resp.code)
	}
	if got := idleMs(); got != 10*60000 {
		t.Errorf("after streams and health checks the gateway has been idle %d ms, want 10 minutes", got)
	}

	if resp := h.get(codeHost, "/headers", owner); resp.code != 200 {
		t.Fatal(resp.code)
	}
	if got := idleMs(); got != 0 {
		t.Errorf("after an API request the gateway has been idle %d ms, want 0", got)
	}
	h.clock.Advance(5 * time.Minute)
	if resp := h.get(codeHost, "/", page, owner); resp.code != 200 {
		t.Fatal(resp.code)
	}
	if got := idleMs(); got != 0 {
		t.Errorf("after a page load the gateway has been idle %d ms, want 0", got)
	}
}

func TestWebSocketTrafficCountsAsActivityOnlyAboveTheThreshold(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nactivity_bytes_per_min = 4096"))
	h.awake()
	socket, code := h.dialWS(codeHost, "/ws", "Cookie: "+signedCookie(t, h.clock.Now().Add(24*time.Hour)))
	if code != 101 {
		t.Fatal(code)
	}
	gatewayIdle := func() int { return h.status().Idle.GatewayIdleMs }

	// Keep-alives of an idle tab: a few small frames per minute are not activity.
	h.clock.Advance(14 * time.Minute)
	for range 5 {
		socket.echo(t, "ping")
		time.Sleep(50 * time.Millisecond) // more than one activity bucket apart
	}
	eventually(t, "the idle report", func() bool { return gatewayIdle() == 14*60000 })
	// A tab opening its socket again (after a wake, on a phone back in signal) is not activity.
	again, code := h.dialWS(codeHost, "/ws", "Cookie: "+signedCookie(t, h.clock.Now().Add(24*time.Hour)))
	if code != 101 {
		t.Fatal(code)
	}
	again.echo(t, "ping")
	never(t, "a socket opened again to count as activity", func() bool { return gatewayIdle() != 14*60000 })

	// Typing and pasting: more than the threshold within a minute is.
	socket.echo(t, strings.Repeat("x", 5000))
	eventually(t, "the traffic to count as activity", func() bool { return gatewayIdle() == 0 })
	never(t, "sleeping right after activity", h.asleep)

	// Idle again for the full limit: the VM sleeps and the open socket is closed.
	h.clock.Advance(15 * time.Minute)
	eventually(t, "the VM to be put to sleep", h.asleep)
	if opcode, _ := socket.receive(); opcode != 0 {
		t.Errorf("the WebSocket is still open after the VM went to sleep (opcode %d)", opcode)
	}

	// The traffic log for tuning the threshold is kept and served to the owner.
	var tuning struct {
		History        []json.RawMessage
		BytesPerMinute []struct{ At, Bytes int64 }
		Threshold      int
	}
	h.get(codeHost, "/__devbox/history", cookie(signedCookie(t, h.clock.Now().Add(time.Hour)))).json(t, &tuning)
	var most int64
	for _, minute := range tuning.BytesPerMinute {
		most = max(most, minute.Bytes)
	}
	if tuning.Threshold != 4096 || most < 5000 || most > 5100 || len(tuning.BytesPerMinute) > 60 {
		t.Errorf("history: threshold %d, busiest minute %d bytes, %d minutes", tuning.Threshold, most, len(tuning.BytesPerMinute))
	}
	if resp := h.get(codeHost, "/__devbox/history"); resp.code != 401 {
		t.Errorf("history without the wake cookie: HTTP %d", resp.code)
	}
	if _, err := os.Stat(filepath.Join(h.stateDir, "traffic.json")); err != nil {
		t.Errorf("traffic.json: %v", err)
	}
}

func TestRequestBodiesCountTowardsTheThreshold(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	// Signed in: what someone not signed in sends is never the owner's activity.
	h.do("POST", codeHost, "/upload", strings.Repeat("x", 30000), cookie(signedCookie(t, h.clock.Now().Add(time.Hour))))
	var tuning struct{ BytesPerMinute []struct{ Bytes int64 } }
	eventually(t, "the upload in the traffic log", func() bool {
		h.get(codeHost, "/__devbox/history", cookie(signedCookie(t, h.clock.Now().Add(time.Hour)))).json(t, &tuning)
		for _, minute := range tuning.BytesPerMinute {
			if minute.Bytes == 30000 {
				return true
			}
		}
		return false
	})
}

func TestAManualStartIsNoticedAndGetsAFullIdlePeriod(t *testing.T) {
	h := start(t, stoppedVM(true), withFakeClock())
	eventually(t, "the first poll", func() bool { return h.status().VM == gateway.VMStopped })
	h.clock.Advance(5 * time.Hour)
	h.incus.SetInstance("devbox", "Running", false) // `incus start devbox` on the host
	h.awake()
	if resp := h.get(codeHost, "/headers"); resp.code != 200 {
		t.Errorf("after a manual start: HTTP %d", resp.code)
	}
	never(t, "sleeping right after a manual start", h.asleep)
	h.incus.SetInstance("devbox", "Stopped", false) // and `incus stop devbox`
	eventually(t, "the manual stop to be noticed", func() bool { return h.status().VM == gateway.VMStopped })
	if resp := h.get(codeHost, "/headers"); resp.code != 503 {
		t.Errorf("after a manual stop: HTTP %d", resp.code)
	}
	h.incus.SetInstance("devbox", "Frozen", false)
	eventually(t, "the odd state to be noticed", func() bool { return h.status().VM == gateway.VMError })
	if health := h.health(); !reflect.DeepEqual(health.Problems, []string{`VM is in state "Frozen"`}) {
		t.Errorf("health: %+v", health)
	}
}

// Seen on a real server: an editor tab nobody used restarted the countdown with "17603 bytes in
// a minute". VS Code's remote protocol keeps itself alive by itself, with frames of 13 bytes;
// only messages with something in them, as typing sends, count.
func TestAnEditorTabsOwnKeepAlivesAreNotActivityHoweverMany(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nactivity_bytes_per_min = 4096"))
	h.awake()
	socket, code := h.dialWS(codeHost, "/ws", "Cookie: "+signedCookie(t, h.clock.Now().Add(24*time.Hour)))
	if code != 101 {
		t.Fatal(code)
	}
	gatewayIdle := func() int { return h.status().Idle.GatewayIdleMs }
	h.clock.Advance(10 * time.Minute)
	// 13 bytes 400 times: 5200 bytes in a minute, above the threshold, and none of it typed.
	for range 400 {
		socket.echo(t, "0123456789abc")
	}
	time.Sleep(100 * time.Millisecond) // more than one activity bucket
	eventually(t, "the idle report", func() bool { return gatewayIdle() == 10*60000 })

	// Typing: messages with something in them.
	for range 30 {
		socket.echo(t, strings.Repeat("k", 200))
	}
	eventually(t, "typing to count as activity", func() bool { return gatewayIdle() == 0 })
	if cause := h.status().Idle.LastActivity; cause == nil || !strings.Contains(cause.Detail, "6000 bytes") {
		t.Errorf("the cause: %+v", cause)
	}
}
