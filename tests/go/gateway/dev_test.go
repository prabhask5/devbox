package gateway_test

import (
	"net/http"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"github.com/prabhask5/devbox/internal/gateway"
)

func TestTheDevFileMatchesItsContract(t *testing.T) {
	matchesContract[gateway.DevFile](t, readContract(t, "dev.json"))
}

func TestWithoutADevFileEveryPageSaysWhatToRun(t *testing.T) {
	h := start(t, func(s *setup) { s.noDev = true })
	h.awake()
	for _, host := range []string{devHost, codeHost} {
		if resp := h.get(host, "/", page); resp.code != 503 || resp.body != "devbox is not set up yet. On the server: devbox up\n" {
			t.Errorf("%s: %d %s", host, resp.code, resp.body)
		}
	}
	if resp := h.get(codeHost, "/__devbox/health"); resp.code != 503 || !strings.Contains(resp.body, `"not configured"`) {
		t.Errorf("health: %d %s", resp.code, resp.body)
	}
	// devbox up gives the addresses out.
	h.serveDevrexd()
	writeDev(h)
	eventually(t, "DevRex", func() bool { return h.get(devHost, "/", page).code == 200 })
	if resp := h.get("evil.example.com", "/", page); resp.code != http.StatusMisdirectedRequest {
		t.Errorf("another name: %d", resp.code)
	}
}

func TestDevRexAnswersAtItsOwnHostOnly(t *testing.T) {
	h := start(t, stoppedVM(true))
	for path, title := range map[string]string{"/": "DevRex", "/sessions": "DevRex", "/demo": "DevRex demo", "/demo/sessions/list": "DevRex demo"} {
		resp := h.get(devHost, path, page)
		if resp.code != 200 || !strings.Contains(resp.body, "<title>"+title+"</title>") {
			t.Errorf("%s: %d %.80s", path, resp.code, resp.body)
		}
	}
	if resp := h.get(devHost+":443", "/", page); !strings.Contains(resp.body, "<title>DevRex</title>") {
		t.Errorf("with a port: %d", resp.code)
	}
	if resp := h.get(devHost, "/api/v1/live"); resp.code != 401 || !strings.Contains(resp.body, `"code":"sign-in"`) {
		t.Errorf("api: %d %s", resp.code, resp.body)
	}
	eventually(t, "health at DevRex's host, once Incus was asked", func() bool { return h.get(devHost, "/__devbox/health").code == 200 })
}

func TestNothingAtDevRexsAddressWakesTheVMOrCounts(t *testing.T) {
	h := start(t, stoppedVM(true))
	for _, path := range []string{"/", "/demo", "/api/v1/live", "/assets/none.js"} {
		h.get(devHost, path, page, h.in)
		h.do("POST", devHost, path, "x", h.in)
	}
	if status := h.status(); status.VM != gateway.VMStopped || status.Phase != gateway.PhaseIdle {
		t.Errorf("the VM is %s, %s", status.VM, status.Phase)
	}
}

func writeDev(h *harness) {
	h.writeFile(filepath.Join(h.configDir, "dev.json"), readContract(h.t, "dev.json"), 0o644)
}

// A tab of devbox's has DevRex's icon, whichever page it shows: the boot screen at the editor's
// address too, before anybody signed in, and a page that names no icon.
func TestEveryPageHasAnIcon(t *testing.T) {
	h := start(t, stoppedVM(true))
	icon := func(host, path string) {
		t.Helper()
		if resp := h.get(host, path); resp.code != 200 || resp.header.Get("Content-Type") != "image/png" || !strings.HasPrefix(resp.body, "\x89PNG") {
			t.Errorf("%s%s: %d %s", host, path, resp.code, resp.header.Get("Content-Type"))
		}
	}
	for _, host := range []string{devHost, codeHost} {
		body := h.get(host, "/", page).body
		named := regexp.MustCompile(`<link rel="(?:icon|apple-touch-icon)"[^>]* href="([^"]+)"`).FindAllStringSubmatch(body, -1)
		if len(named) != 3 {
			t.Fatalf("%s names %d icons", host, len(named))
		}
		for _, m := range named {
			icon(host, m[1])
		}
	}
	icon(devHost, "/favicon.ico")
	icon("nowhere.example.com", "/favicon.ico")
}
