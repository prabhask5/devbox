package gateway_test

import (
	"path/filepath"
	"strings"
	"testing"

	"github.com/prabhask5/devbox/internal/gateway"
)

const devHost = "dev.example.com"

func TestTheDevFileMatchesItsContract(t *testing.T) {
	matchesContract[gateway.DevFile](t, readContract(t, "dev.json"))
}

func TestWithoutADevFileEveryHostIsTheEditors(t *testing.T) {
	h := start(t)
	h.awake()
	if resp := h.get(devHost, "/", page, h.in); resp.body != "<html>code-server</html>" {
		t.Errorf("%d %s", resp.code, resp.body)
	}
}

func TestDevRexAnswersAtItsOwnHostOnly(t *testing.T) {
	h := start(t, stoppedVM(true), withDev())
	for _, path := range []string{"/", "/sessions", "/demo", "/demo/sessions/list"} {
		resp := h.get(devHost, path, page)
		if resp.code != 200 || !strings.Contains(resp.body, "<title>DevRex</title>") {
			t.Errorf("%s: %d %.80s", path, resp.code, resp.body)
		}
	}
	if resp := h.get(devHost+":443", "/", page); !strings.Contains(resp.body, "<title>DevRex</title>") {
		t.Errorf("with a port: %d", resp.code)
	}
	if resp := h.get(codeHost, "/", page); strings.Contains(resp.body, "<title>DevRex</title>") {
		t.Error("the editor's host shows DevRex")
	}
	if resp := h.get(devHost, "/api/v1/live"); resp.code != 404 || !strings.Contains(resp.body, "error") {
		t.Errorf("api: %d %s", resp.code, resp.body)
	}
	if resp := h.get(devHost, "/__devbox/health"); resp.code != 200 {
		t.Errorf("health at DevRex's host: %d", resp.code)
	}
}

func TestNothingAtDevRexsAddressWakesTheVMOrCounts(t *testing.T) {
	h := start(t, stoppedVM(true), withDev())
	for _, path := range []string{"/", "/demo", "/api/v1/live", "/assets/none.js"} {
		h.get(devHost, path, page, h.in)
		h.do("POST", devHost, path, "x", h.in)
	}
	if status := h.status(); status.VM != gateway.VMStopped || status.Phase != gateway.PhaseIdle {
		t.Errorf("the VM is %s, %s", status.VM, status.Phase)
	}
}

func withDev() option {
	return func(s *setup) { s.dev = true }
}

func writeDev(h *harness) {
	h.writeFile(filepath.Join(h.configDir, "dev.json"), readContract(h.t, "dev.json"), 0o644)
}
