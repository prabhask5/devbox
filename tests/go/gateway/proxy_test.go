package gateway_test

import (
	"bufio"
	"io"
	"net/http"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
)

func TestProxiesToTheEditor(t *testing.T) {
	h := start(t)
	h.awake()
	if resp := h.get(codeHost, "/", page, h.in); resp.code != 200 || resp.body != "<html>code-server</html>" {
		t.Errorf("code host: %d %s", resp.code, resp.body)
	}
	// The editor is the only app behind the gateway: any host reaches it.
	if resp := h.get("anything.example.com", "/", page, h.in); resp.body != "<html>code-server</html>" {
		t.Errorf("unknown host: %s", resp.body)
	}
	if resp := h.do("POST", codeHost, "/upload", strings.Repeat("x", 100000), h.in); resp.body != "received 100000" {
		t.Errorf("request body: %s", resp.body)
	}
}

func TestDevboxPathsAreNeverProxied(t *testing.T) {
	h := start(t)
	h.awake()
	for _, path := range []string{"/__devbox/health", "/__devbox/nope", "/__devbox/"} {
		if resp := h.get(codeHost, path); strings.Contains(resp.body, "upstream must never see this") {
			t.Errorf("%s reached the upstream", path)
		}
	}
	if resp := h.get(codeHost, "/__devbox/nope"); resp.code != 404 || resp.body != "{\"error\":\"not found\"}\n" {
		t.Errorf("unknown endpoint: %d %q", resp.code, resp.body)
	}
	if got := h.vm.seen("GET code /__devbox/health"); got != 0 {
		t.Errorf("the upstream saw %d requests for /__devbox/health", got)
	}
}

func TestForwardedHeaders(t *testing.T) {
	h := start(t)
	h.awake()
	var seen map[string][]string
	h.get(codeHost, "/headers", h.in, header("X-Custom", "kept")).json(t, &seen)
	if seen["Host"][0] != codeHost || seen["X-Forwarded-Host"][0] != codeHost || seen["X-Forwarded-Proto"][0] != "https" ||
		seen["X-Forwarded-For"][0] != "127.0.0.1" || seen["X-Custom"][0] != "kept" {
		t.Errorf("direct request: %v", seen)
	}
	// Behind Traefik: what it reported is kept, and this hop is added to the chain.
	h.get("devbox-gateway:8080", "/headers", h.in, header("X-Forwarded-Host", codeHost), header("X-Forwarded-Proto", "http"),
		header("X-Forwarded-For", "203.0.113.9, 198.51.100.2")).json(t, &seen)
	if seen["X-Forwarded-Host"][0] != codeHost || seen["X-Forwarded-Proto"][0] != "http" || seen["X-Forwarded-For"][0] != "203.0.113.9, 198.51.100.2, 127.0.0.1" {
		t.Errorf("behind a proxy: %v", seen)
	}
}

func TestDuplicateResponseHeadersAndStatusSurvive(t *testing.T) {
	h := start(t)
	h.awake()
	resp := h.get(codeHost, "/cookies", h.in)
	if resp.code != http.StatusTeapot || !reflect.DeepEqual(resp.header.Values("Set-Cookie"), []string{"a=1; Path=/", "b=2; Path=/"}) ||
		!reflect.DeepEqual(resp.header.Values("X-Custom"), []string{"one", "two"}) {
		t.Errorf("HTTP %d, headers %v", resp.code, resp.header)
	}
}

func TestEventStreamsAreNotBuffered(t *testing.T) {
	h := start(t)
	h.awake()
	req, _ := http.NewRequest("GET", h.base+"/stream", nil)
	req.Host = codeHost
	h.in(req)
	resp, err := client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	reader := bufio.NewReader(resp.Body)
	began := time.Now()
	var arrivals []time.Duration
	for range 3 {
		line, err := reader.ReadString('\n')
		if err != nil || !strings.HasPrefix(line, "data: ") {
			t.Fatalf("event: %q, %v", line, err)
		}
		arrivals = append(arrivals, time.Since(began))
		_, _ = reader.ReadString('\n')
	}
	// The upstream writes one event every 150 ms; buffered, all three would arrive together.
	if arrivals[0] > 100*time.Millisecond || arrivals[2]-arrivals[0] < 200*time.Millisecond {
		t.Errorf("events arrived at %v", arrivals)
	}
}

func TestWebSocketEcho(t *testing.T) {
	h := start(t)
	h.awake()
	socket, code := h.dialWS(codeHost, "/ws", "Cookie: "+h.cookie())
	if code != http.StatusSwitchingProtocols {
		t.Fatalf("upgrade: HTTP %d", code)
	}
	if got := socket.header.Get("X-Forwarded-Host-Seen"); got != codeHost {
		t.Errorf("the upstream saw X-Forwarded-Host %q on the upgrade", got)
	}
	for _, size := range []int{0, 5, 125, 126, 70000} {
		socket.echo(t, strings.Repeat("a", size))
	}
}

func TestUpstreamDown(t *testing.T) {
	h := start(t)
	h.awake()
	h.vm.codeUp.Store(false)
	resp := h.get(codeHost, "/", page, h.in)
	if boot := resp.boot(t); resp.code != http.StatusBadGateway || boot["upstreamDown"] != true || boot["app"] != "code" {
		t.Errorf("page: HTTP %d %v", resp.code, boot)
	}
	if resp := h.get(codeHost, "/headers", h.in); resp.code != http.StatusBadGateway || resp.body != "{\"error\":\"devbox upstream not responding\"}\n" {
		t.Errorf("request: HTTP %d %q", resp.code, resp.body)
	}
	if _, code := h.dialWS(codeHost, "/ws", "Cookie: "+h.cookie()); code != http.StatusBadGateway {
		t.Errorf("websocket: HTTP %d", code)
	}
	// The editor is back as soon as it answers.
	h.vm.codeUp.Store(true)
	if resp := h.get(codeHost, "/", page, h.in); resp.body != "<html>code-server</html>" {
		t.Errorf("after code-server came back: %d %s", resp.code, resp.body)
	}
}

func TestAsleepPagesGetTheBootScreenAndRequestsGetTheStatus(t *testing.T) {
	h := start(t, stoppedVM(true))
	eventually(t, "the first poll", func() bool { return h.status().VM == gateway.VMStopped })

	resp := h.get(codeHost, "/some/path?q=1", page)
	boot := resp.boot(t)
	if resp.code != 200 || boot["needsAuth"] != true || boot["host"] != codeHost || boot["app"] != "code" || resp.header.Get("Cache-Control") != "no-store" {
		t.Errorf("page: HTTP %d %v %v", resp.code, boot, resp.header)
	}
	resp = h.get(codeHost, "/api/state")
	var status gateway.Status
	resp.json(t, &status)
	if resp.code != http.StatusServiceUnavailable || status.VM != gateway.VMStopped || status.Authed == nil || *status.Authed || status.V != 1 {
		t.Errorf("request: HTTP %d %+v", resp.code, status)
	}
	if _, code := h.dialWS(codeHost, "/ws"); code != http.StatusServiceUnavailable {
		t.Errorf("websocket while asleep: HTTP %d", code)
	}

	// None of that woke the VM: only a signed-in page load, or the wake endpoint, does.
	wakeCookie := signedCookie(t, time.Now().Add(time.Hour))
	resp = h.get(codeHost, "/api/state", cookie(wakeCookie))
	resp.json(t, &status)
	if resp.code != http.StatusServiceUnavailable || !*status.Authed {
		t.Errorf("signed-in request: HTTP %d %+v", resp.code, status)
	}
	never(t, "a wake without a signed-in page load", func() bool { return len(h.incus.StateChanges()) > 0 })

	// A signed-in page shows the button and wakes nothing either: the button does.
	if boot := h.get(codeHost, "/", page, cookie(wakeCookie)).boot(t); boot["needsAuth"] != false || boot["askWake"] != true {
		t.Errorf("signed-in page: %v", boot)
	}
	never(t, "a wake for a signed-in page load", func() bool { return len(h.incus.StateChanges()) > 0 })
	h.do("POST", codeHost, "/__devbox/wake", "{}", jsonBody, cookie(wakeCookie))
	if wake := h.wakeDone(); !wake.Done || wake.Cause != "the boot screen's button" {
		t.Errorf("wake: %+v", wake)
	}
}

func TestDuringAWakePagesWaitButAssetsFlow(t *testing.T) {
	h := start(t, stoppedVM(true))
	// The wake stops right after code-server answered, before it is done.
	reached, release := h.logs.holdAt("code-server is up")
	defer release()
	wakeCookie := h.login()
	<-reached
	w := h.status().Wake
	if w == nil || !finished(w.Phases.Code) || w.Done {
		t.Fatalf("wake: %+v", w)
	}
	wakeID := w.ID

	// Requests and WebSockets reach code-server; pages still show the boot screen.
	if resp := h.get(codeHost, "/headers", h.in); resp.code != 200 {
		t.Errorf("asset during the wake: HTTP %d", resp.code)
	}
	if socket, code := h.dialWS(codeHost, "/ws", "Cookie: "+h.cookie()); code != http.StatusSwitchingProtocols {
		t.Errorf("websocket during the wake: HTTP %d", code)
	} else {
		socket.echo(t, "hello")
	}
	if resp := h.get(codeHost, "/", page, cookie(wakeCookie)); resp.boot(t)["needsAuth"] != false {
		t.Errorf("page during the wake: %s", resp.body)
	}

	// "Open now": the skip cookie for this wake lets pages through.
	resp := h.do("POST", codeHost, "/__devbox/skip", "{}", jsonBody)
	skip := cookieFrom(t, resp, "devbox_skip")
	if resp.code != 200 || skip != "devbox_skip="+wakeID || !strings.Contains(resp.header.Get("Set-Cookie"), "Max-Age=3600") {
		t.Errorf("skip: HTTP %d %v", resp.code, resp.header)
	}
	if resp := h.get(codeHost, "/", page, h.in, cookie(skip)); resp.body != "<html>code-server</html>" {
		t.Errorf("page with the skip cookie: %s", resp.body)
	}
	if resp := h.get(codeHost, "/", page, h.in, cookie("devbox_skip=another-wake")); !strings.Contains(resp.body, "devbox-boot") {
		t.Errorf("a skip cookie from another wake must not skip: %s", resp.body)
	}

	release()
	h.wakeDone()
	if resp := h.get(codeHost, "/", page, h.in); resp.body != "<html>code-server</html>" {
		t.Errorf("page after the wake: %s", resp.body)
	}
}

func TestBeforeCodeServerIsUpDuringAWakeRequestsGet503(t *testing.T) {
	h := start(t, stoppedVM(false), withCodeDown(), withTimings(func(t *gatewayTimings) { t.CodeTimeout = 3 * time.Second }))
	h.gw.RequestWake("test", "a test")
	eventually(t, "the code phase", func() bool {
		w := h.status().Wake
		return w != nil && w.Current != nil && *w.Current == gateway.StepCode
	})
	resp := h.get(codeHost, "/headers", h.in)
	var status gateway.Status
	resp.json(t, &status)
	if resp.code != http.StatusServiceUnavailable || status.Phase != gateway.PhaseWaking || status.Wake == nil {
		t.Errorf("code-server is not up yet: HTTP %d %+v", resp.code, status)
	}
	h.vm.codeUp.Store(true)
	if wake := h.wakeDone(); !wake.Done {
		t.Errorf("wake: %+v", wake)
	}
	if resp := h.get(codeHost, "/headers", h.in); resp.code != 200 {
		t.Errorf("after the wake: HTTP %d", resp.code)
	}
}

func TestPagesAreRefusedWhileStopping(t *testing.T) {
	h := start(t)
	h.awake()
	h.incus.SetDelays(0, 250*time.Millisecond)
	stopped := h.gw.Sleep("test", false)
	eventually(t, "the stop to begin", func() bool { return h.status().Phase == gateway.PhaseStopping })
	if resp := h.get(codeHost, "/headers"); resp.code != http.StatusServiceUnavailable {
		t.Errorf("request while stopping: HTTP %d", resp.code)
	}
	if resp := h.get(codeHost, "/", page); !strings.Contains(resp.body, "devbox-boot") {
		t.Errorf("page while stopping: %s", resp.body)
	}
	<-stopped
}

func TestOpenStreamsEndWhenTheVMIsPutToSleep(t *testing.T) {
	h := start(t)
	h.awake()
	req, _ := http.NewRequest("GET", h.base+"/forever", nil)
	req.Host = codeHost
	h.in(req)
	resp, err := client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	reader := bufio.NewReader(resp.Body)
	if line, err := reader.ReadString('\n'); err != nil || line != "data: open\n" {
		t.Fatalf("event: %q, %v", line, err)
	}
	ended := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(ended)
	}()
	never(t, "the stream to end while the devbox runs", func() bool {
		select {
		case <-ended:
			return true
		default:
			return false
		}
	})
	// A stopped VM says nothing more: a client left waiting would never learn it went to sleep.
	<-h.gw.Sleep("test", false)
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		t.Fatal("the stream is still open after the devbox went to sleep")
	}
}
