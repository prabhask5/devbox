package gateway_test

import (
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
)

// The wake password is the editor's one lock: without the cookie it opens nothing, whatever the
// browser says of code-server's own session, and an awake devbox asks for it as a sleeping one does.
func TestWithoutTheWakePasswordTheEditorIsClosed(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nactivity_bytes_per_min = 4096"))
	h.awake()
	h.advance(5 * time.Minute)
	for _, session := range []string{"other=1", "code-server-session=" + codeSession("FAKE-editor-password"), "devbox_wake=" + "1.FAKE", signedCookie(t, h.now().Add(-time.Hour))} {
		resp := h.get(codeHost, "/workbench", page, cookie(session))
		if boot := resp.boot(t); resp.code != 200 || boot["needsAuth"] != true || boot["awake"] != true || resp.header.Get("Cache-Control") != "no-store" {
			t.Errorf("a page with %s: HTTP %d %v", session, resp.code, boot)
		}
		if resp := h.do("POST", codeHost, "/upload", strings.Repeat("x", 30000), cookie(session)); resp.code != http.StatusUnauthorized {
			t.Errorf("an upload with %s: HTTP %d", session, resp.code)
		}
		if _, code := h.dialWS(codeHost, "/ws", "Cookie: "+session); code != http.StatusUnauthorized {
			t.Errorf("a WebSocket with %s: HTTP %d", session, code)
		}
	}
	// Not code-server's login either, which would be a second place to guess at.
	if resp := h.do("POST", codeHost, "/login", "password=FAKE-editor-password", header("Content-Type", "application/x-www-form-urlencoded")); resp.code != http.StatusUnauthorized {
		t.Errorf("code-server's login: HTTP %d", resp.code)
	}
	for _, request := range []string{"GET code /workbench", "POST code /upload", "GET code /ws", "POST code /login"} {
		if h.vm.seen(request) != 0 {
			t.Errorf("code-server saw %s", request)
		}
	}
	// None of it is anybody using the devbox.
	settled()
	if got := h.gatewayIdle(); got != 5*60000 {
		t.Errorf("refused requests restarted the countdown: idle %d ms", got)
	}
}

// What browsers fetch without cookies, and the static files of code-server's release, are served
// to anybody: only by a plain read, and by no path that leads elsewhere.
func TestTheEditorsStaticFilesNeedNoSignIn(t *testing.T) {
	h := start(t)
	h.awake()
	if resp := h.get(codeHost, "/_static/out/browser/serviceWorker.js"); resp.code != 200 || !strings.Contains(resp.body, "addEventListener") {
		t.Errorf("a static file: HTTP %d %s", resp.code, resp.body)
	}
	if resp := h.get(codeHost, "/healthz"); resp.code != 200 {
		t.Errorf("code-server's health: HTTP %d", resp.code)
	}
	if resp := h.do("POST", codeHost, "/_static/x", "x"); resp.code != http.StatusUnauthorized {
		t.Errorf("a write to a static file: HTTP %d", resp.code)
	}
	if _, code := h.dialWS(codeHost, "/_static/../ws"); code != http.StatusUnauthorized {
		t.Errorf("a WebSocket below the static files: HTTP %d", code)
	}
	for _, way := range []string{"/_static/../workbench", "/_static/%2e%2e/workbench", "/_static/..%2fworkbench", "/_static/%5c..%5cworkbench", "/_static//../workbench", "/_static/./x"} {
		req, _ := http.NewRequest("GET", h.base, nil)
		req.URL.Opaque = way
		req.Host = codeHost
		resp, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		body, _ := io.ReadAll(resp.Body)
		resp.Body.Close()
		if resp.StatusCode != http.StatusUnauthorized {
			t.Errorf("%s: HTTP %d %s", way, resp.StatusCode, body)
		}
	}
}

// Signed in to the gateway, the user never meets code-server's login: the gateway logs in with
// the password code-server has in the VM, once, and keeps the session from the browser.
func TestTheGatewayLogsInToCodeServerForItsUser(t *testing.T) {
	h := start(t)
	h.awake()
	for range 3 {
		if resp := h.get(codeHost, "/workbench", page, h.in); resp.code != 200 || !strings.Contains(resp.body, "workbench") || len(resp.header.Values("Set-Cookie")) != 0 {
			t.Fatalf("the editor: HTTP %d %v %s", resp.code, resp.header, resp.body)
		}
	}
	if got := h.vm.seen("POST code /login"); got != 1 {
		t.Errorf("logged in %d times", got)
	}
	// What the browser sends of a session of code-server's is replaced, and nothing else is.
	var seen map[string][]string
	h.get(codeHost, "/headers", h.in, cookie("code-server-session=FAKE-old; theme=dark")).json(t, &seen)
	cookies := strings.Join(seen["Cookie"], "; ")
	if strings.Contains(cookies, "FAKE-old") || !strings.Contains(cookies, "theme=dark") || !strings.Contains(cookies, "code-server-session="+codeSession("FAKE-editor-password")) {
		t.Errorf("the cookies code-server saw: %s", cookies)
	}
	socket, code := h.dialWS(codeHost, "/ws", "Cookie: "+h.cookie())
	if code != http.StatusSwitchingProtocols {
		t.Fatalf("the editor's WebSocket: HTTP %d", code)
	}
	socket.echo(t, "typed")
}

// The password is read from the file as `devbox up` writes it, by a real shell.
func TestCodeServersPasswordIsReadFromItsConfiguration(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	h := start(t)
	h.vm.sshd.Program("sed", nil)
	h.vm.setCodePassword("FAKE+pass/word=")
	if err := os.MkdirAll(filepath.Join(home, ".config/code-server"), 0o700); err != nil {
		t.Fatal(err)
	}
	h.writeFile(filepath.Join(home, ".config/code-server/config.yaml"), "bind-addr: 0.0.0.0:8080\nauth: password\npassword: FAKE+pass/word=\ncert: false\n", 0o600)
	h.awake()
	if resp := h.get(codeHost, "/workbench", page, h.in); resp.code != 200 || !strings.Contains(resp.body, "workbench") {
		t.Errorf("the editor: HTTP %d\n%s", resp.code, h.logs)
	}
}

// A VM made again has a code-server with another password: the page that finds out is loaded once
// more, and nobody is asked for anything.
func TestANewPasswordOfCodeServersIsTakenUp(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	if resp := h.get(codeHost, "/workbench", page, h.in); resp.code != 200 {
		t.Fatalf("the editor: HTTP %d", resp.code)
	}
	h.advance(time.Minute)
	h.vm.setCodePassword("FAKE-another-password")
	h.program("sed", func([]string) (string, uint32) { return "auth password\npassword \"FAKE-another-password\"\n", 0 })
	resp := h.get(codeHost, "/workbench?folder=/home/dev/code", page, h.in)
	if resp.code != http.StatusFound || resp.header.Get("Location") != "/workbench?folder=/home/dev/code" {
		t.Fatalf("the page that found out: HTTP %d to %q", resp.code, resp.header.Get("Location"))
	}
	if resp := h.get(codeHost, "/workbench", page, h.in); resp.code != 200 || !strings.Contains(resp.body, "workbench") {
		t.Errorf("loaded once more: HTTP %d %s", resp.code, resp.body)
	}
}

// The login of an app the user runs behind the editor's port forwarding is the app's, not
// code-server's: it is passed on, and the session is kept.
func TestTheLoginOfAnAppBehindTheEditorIsItsOwn(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	for range 3 {
		h.advance(time.Minute)
		if resp := h.get(codeHost, "/proxy/3000/", page, h.in); resp.code != http.StatusFound || resp.header.Get("Location") != "/proxy/3000/login" {
			t.Errorf("the app's redirect: HTTP %d to %q", resp.code, resp.header.Get("Location"))
		}
	}
	if got := h.vm.seen("POST code /login"); got != 1 {
		t.Errorf("logged in to code-server %d times", got)
	}
}

// When the gateway cannot log in, code-server's own login is the way in, for whoever gave the
// wake password; and the gateway tries again by itself.
func TestCodeServersLoginIsTheWayInWhenTheGatewayCannotLogIn(t *testing.T) {
	h := start(t, withFakeClock())
	h.program("sed", func([]string) (string, uint32) { return "", 2 })
	h.awake()
	if resp := h.get(codeHost, "/", page, h.in); resp.code != http.StatusFound || !strings.Contains(resp.header.Get("Location"), "login") {
		t.Fatalf("the editor: HTTP %d to %q", resp.code, resp.header.Get("Location"))
	}
	if resp := h.get(codeHost, "/login", page, h.in); resp.code != 200 || !strings.Contains(resp.body, "code-server's login") {
		t.Errorf("code-server's login page: HTTP %d %s", resp.code, resp.body)
	}
	resp := h.do("POST", codeHost, "/login", "password=FAKE-editor-password", h.in, header("Content-Type", "application/x-www-form-urlencoded"))
	session := cookieFrom(t, resp, "code-server-session")
	if resp := h.get(codeHost, "/workbench", page, h.in, cookie(session)); resp.code != 200 {
		t.Errorf("logged in by hand: HTTP %d", resp.code)
	}
	if !strings.Contains(h.logs.String(), "cannot log in to code-server") || strings.Contains(h.logs.String(), "FAKE-editor-password") {
		t.Errorf("the log:\n%s", h.logs.String())
	}
	h.program("sed", func([]string) (string, uint32) { return "auth password\npassword FAKE-editor-password\n", 0 })
	h.advance(time.Minute)
	if resp := h.get(codeHost, "/workbench", page, h.in); resp.code != 200 {
		t.Errorf("the gateway did not try again: HTTP %d", resp.code)
	}
}

// A password that is not code-server's is tried once, not by every request of a page.
func TestAPasswordCodeServerRefusesIsNotTriedByEveryRequest(t *testing.T) {
	h := start(t, withFakeClock())
	h.program("sed", func([]string) (string, uint32) { return "auth password\npassword FAKE-wrong\n", 0 })
	h.awake()
	for i := range 5 {
		h.get(codeHost, fmt.Sprintf("/headers?%d", i), h.in)
	}
	if got := h.vm.seen("POST code /login"); got != 1 {
		t.Errorf("a refused password was tried %d times", got)
	}
}

// The editor's "Sign out" signs out of the gateway: the next page asks for the wake password.
func TestSigningOutOfTheEditorSignsOutOfTheGateway(t *testing.T) {
	h := start(t)
	h.awake()
	resp := h.get(codeHost, "/logout?base=.&href=x", page, h.in)
	if resp.code != http.StatusFound || resp.header.Get("Location") != "/" || !strings.Contains(resp.header.Get("Set-Cookie"), "devbox_wake=; Path=/; Max-Age=0") {
		t.Errorf("sign out: HTTP %d %v", resp.code, resp.header)
	}
	if got := h.vm.seen("GET code /logout"); got != 0 {
		t.Error("code-server saw the sign out, which would end the gateway's session")
	}
}

// Signed in while the devbox is awake, the browser goes on to the page it asked for, and that
// is no wake.
func TestSigningInToAnAwakeDevboxOpensTheEditor(t *testing.T) {
	h := start(t)
	h.awake()
	resp := h.do("POST", codeHost, "/__devbox/login", "password="+wakePass+"&next=/workbench", header("Content-Type", "application/x-www-form-urlencoded"))
	if resp.code != http.StatusSeeOther || resp.header.Get("Location") != "/workbench" {
		t.Fatalf("sign in: HTTP %d %v %s", resp.code, resp.header, resp.body)
	}
	in := cookieFrom(t, resp, "devbox_wake")
	if resp := h.get(codeHost, "/workbench", page, cookie(in)); resp.code != 200 || !strings.Contains(resp.body, "workbench") {
		t.Errorf("after signing in: HTTP %d %s", resp.code, resp.body)
	}
	if status := h.status(); status.Wake != nil || status.Phase != gateway.PhaseIdle {
		t.Errorf("signing in began a wake: %+v", status.Wake)
	}
}
