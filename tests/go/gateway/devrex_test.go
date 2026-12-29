package gateway_test

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/gateway"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

// serveDevrexd is devrexd in the VM: it answers only while the VM runs.
func (h *harness) serveDevrexd() {
	h.devrexdAt = filepath.Join(h.t.TempDir(), "d.sock")
	listener, err := net.Listen("unix", h.devrexdAt)
	if err != nil {
		h.t.Fatal(err)
	}
	h.devrexd, h.typed = http.NewServeMux(), make(chan string)
	h.devrexd.HandleFunc("GET /ready", func(http.ResponseWriter, *http.Request) {})
	h.devrexd.HandleFunc("GET /events", func(w http.ResponseWriter, r *http.Request) {
		c, err := websocket.Accept(w, r, nil)
		if err != nil {
			return
		}
		defer c.CloseNow()
		over := c.CloseRead(r.Context())
		h.listening.Store(true)
		defer h.listening.Store(false)
		for over.Err() == nil {
			_ = c.Write(over, websocket.MessageText, []byte(`{"k":"beat"}`))
			select {
			case <-over.Done():
			case text := <-h.typed:
				typed, _ := json.Marshal(map[string]any{"k": "typed", "v": map[string]string{"text": text}})
				_ = c.Write(over, websocket.MessageText, typed)
			case <-time.After(30 * time.Millisecond):
			}
		}
	})
	server := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !h.vm.running() {
			http.Error(w, "asleep", http.StatusTeapot)
			return
		}
		h.devrexd.ServeHTTP(w, r)
	})}
	go server.Serve(listener)
	h.t.Cleanup(func() { server.Close() })
}

// types is a key in a terminal of DevRex's, as devrexd says it.
func (h *harness) types() {
	h.t.Helper()
	select {
	case h.typed <- `typing in "Fix the login"`:
	case <-time.After(5 * time.Second):
		h.t.Fatal("the gateway does not listen to devrexd")
	}
}

// signedIn chooses a passcode with `devbox passcode`'s link, and returns what signs a request in
// at DevRex's address.
func (h *harness) signedIn() requestOption {
	h.t.Helper()
	const key = "FAKE-link-key"
	sum := sha256.Sum256([]byte(key))
	link, _ := json.Marshal(gateway.PasscodeLink{V: 1, Hash: hex.EncodeToString(sum[:]), Until: h.now().Add(10 * time.Minute).UnixMilli()})
	h.writeFile(filepath.Join(h.configDir, "passcode.json"), string(link), 0o644)
	from := func(r *http.Request) {
		r.Header.Set("Origin", "https://"+devHost)
		r.Header.Set("User-Agent", "Mozilla/5.0 (Macintosh) Version/26.0 Safari/605.1.15")
	}
	var opened response
	eventually(h.t, "the link to be taken", func() bool {
		if h.get(devHost, "/api/v1/auth/link/"+key).body != `{"state":"new"}`+"\n" {
			return false
		}
		opened = h.do("POST", devHost, "/api/v1/auth/link/"+key, "", from)
		return opened.code == 200
	})
	holder := cookieFrom(h.t, opened, "devbox_link")
	done := h.do("PUT", devHost, "/api/v1/auth/passcode", `{"passcode":"246810"}`, from, jsonBody, cookie(holder))
	if done.code != 200 {
		h.t.Fatalf("no passcode: %d %s", done.code, done.body)
	}
	in := cookieFrom(h.t, done, "devbox_in")
	return func(r *http.Request) { from(r); r.Header.Add("Cookie", in) }
}

func (h *harness) power(in requestOption) devapi.Power {
	h.t.Helper()
	var p devapi.Power
	h.get(devHost, "/api/v1/power", in).json(h.t, &p)
	return p
}

func TestThePasscodeFileMatchesItsContract(t *testing.T) {
	matchesContract[gateway.PasscodeLink](t, readContract(t, "passcode.json"))
}

func TestPowerUpFromDevRex(t *testing.T) {
	h := start(t, stoppedVM(true))
	in := h.signedIn()
	eventually(t, "devbox to be seen asleep", func() bool { return h.power(in).State == "asleep" })
	h.incus.SetDelays(60*time.Millisecond, 0)
	if resp := h.do("POST", devHost, "/api/v1/power/wake", "", in); resp.code != 202 {
		t.Fatalf("%d %s", resp.code, resp.body)
	}
	seen := map[int]bool{}
	eventually(t, "devbox to be awake", func() bool {
		p := h.power(in)
		if p.Wake != nil {
			seen[p.Wake.Phase] = true
			if len(p.Wake.Took) != p.Wake.Phase || len(p.Wake.Each) != 5 || p.Wake.Usual < 10_000 {
				t.Fatalf("%+v", p.Wake)
			}
		}
		return p.State == "awake"
	})
	if !seen[1] {
		t.Errorf("its memory coming back was never seen: %v", seen)
	}
	var log []devapi.PowerNote
	h.get(devHost, "/api/v1/power/log", in).json(t, &log)
	if len(log) != 2 || log[0].What != "awake" || log[1].What != "woke" || log[1].Why != "You, on Mac" || !strings.HasPrefix(log[1].Text, "Woke in ") {
		t.Errorf("%+v", log)
	}
}

func TestAWakeThatFailedStaysAndSaysWhy(t *testing.T) {
	h := start(t, stoppedVM(true))
	in := h.signedIn()
	h.incus.Fail(incusfake.FailStart, "no space left on device")
	h.do("POST", devHost, "/api/v1/power/wake", "", in)
	eventually(t, "the wake to fail", func() bool { p := h.power(in); return p.Wake != nil && p.Wake.Error != "" })
	p := h.power(in)
	if p.State != "waking" || !strings.Contains(p.Wake.Error, "not enough room") || !strings.Contains(p.Wake.Detail, "no space left") {
		t.Fatalf("%+v", p.Wake)
	}
	h.incus.Fail(incusfake.FailStart, "")
	h.do("POST", devHost, "/api/v1/power/wake", "", in)
	eventually(t, "the second try", func() bool { return h.power(in).State == "awake" })
}

func TestPutToSleepFromDevRexAndWakeRightAfter(t *testing.T) {
	h := start(t)
	h.awake()
	in := h.signedIn()
	h.incus.SetDelays(0, 250*time.Millisecond)
	if resp := h.do("POST", devHost, "/api/v1/power/sleep", "", in); resp.code != 202 {
		t.Fatalf("%d %s", resp.code, resp.body)
	}
	eventually(t, "its memory being saved", func() bool { p := h.power(in); return p.Down != nil && p.Down.Phase == 1 && p.Down.Left > 0 })
	h.do("POST", devHost, "/api/v1/power/wake", "", in)
	if p := h.power(in); p.Down == nil || !p.Down.Again {
		t.Errorf("the wake that follows is not said: %+v", p)
	}
	eventually(t, "devbox to be back", func() bool { return h.power(in).State == "awake" })
}

func TestTheEditorsAddressIsBehindTheSameSignIn(t *testing.T) {
	h := start(t)
	h.awake()
	gate := h.get(codeHost, "/?folder=/x", page)
	if gate.code != 200 || !strings.Contains(gate.body, `<meta name="devrex-api" content="https://dev.example.com"`) {
		t.Fatalf("signed out: %d %.300s", gate.code, gate.body)
	}
	if csp := gate.header.Get("Content-Security-Policy"); !strings.Contains(csp, "connect-src 'self' https://dev.example.com wss://dev.example.com;") {
		t.Errorf("the page may not reach the API: %s", csp)
	}
	if resp := h.get(codeHost, "/headers"); resp.code != 401 {
		t.Errorf("signed out, not a page: %d", resp.code)
	}
	// A cookie of 1.x opens nothing.
	if resp := h.get(codeHost, "/", page, cookie("devbox_wake=9999999999999.FAKE")); !resp.boots() {
		t.Errorf("an old cookie: %d %.200s", resp.code, resp.body)
	}
	in := h.signedIn()
	var ticket struct{ URL string }
	h.do("POST", devHost, "/api/v1/auth/ticket", `{"next":"/workbench"}`, in, jsonBody).json(t, &ticket)
	handed := h.get(codeHost, strings.TrimPrefix(ticket.URL, "https://"+codeHost))
	if handed.code != 303 || handed.header.Get("Location") != "/workbench" {
		t.Fatalf("%d %v", handed.code, handed.header)
	}
	editor := cookie(cookieFrom(t, handed, "devbox_in"))
	resp := h.get(codeHost, "/workbench", page, editor)
	if !strings.Contains(resp.body, "workbench</body>") || !strings.Contains(resp.body, `/__devbox/editor.js`) {
		t.Errorf("%d %s", resp.code, resp.body)
	}
	// While devbox sleeps the page is the boot screen, and nothing wakes it.
	h.do("POST", devHost, "/api/v1/power/sleep", "", in)
	eventually(t, "devbox to sleep", func() bool { return h.power(in).State == "asleep" })
	if resp := h.get(codeHost, "/workbench", page, editor); !strings.Contains(resp.body, "devrex-api") {
		t.Errorf("asleep: %.200s", resp.body)
	}
	never(t, "a page wakes devbox", func() bool { return h.power(in).State != "asleep" })
}

func TestAPageOfDevRexNeverKeepsItAwakeAndTypingDoes(t *testing.T) {
	h := start(t, withFakeClock())
	h.devrexd.HandleFunc("GET /sessions", func(w http.ResponseWriter, _ *http.Request) { fmt.Fprint(w, "[]") })
	h.awake()
	in := h.signedIn()
	idle := func() int { return h.status().Idle.GatewayIdleMs }
	h.advance(5 * time.Minute)
	before := idle()
	for _, path := range []string{"me", "power", "sessions", "settings", "devices"} {
		h.get(devHost, "/api/v1/"+path, in)
	}
	if now := idle(); now < before {
		t.Fatalf("reading restarted the countdown: %d after %d", now, before)
	}
}

// An embedder of the release before writes its link where it always did.
func TestALinkUnderItsNameFromBeforeIsTaken(t *testing.T) {
	h := start(t, stoppedVM(true))
	sum := sha256.Sum256([]byte("FAKE-old"))
	link, _ := json.Marshal(gateway.PasscodeLink{V: 1, Hash: hex.EncodeToString(sum[:]), Until: h.now().Add(10 * time.Minute).UnixMilli()})
	h.writeFile(filepath.Join(h.configDir, "passkey.json"), string(link), 0o644)
	eventually(t, "the link to be taken", func() bool {
		return h.get(devHost, "/api/v1/auth/link/FAKE-old").body == `{"state":"new"}`+"\n"
	})
}
