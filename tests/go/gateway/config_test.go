package gateway_test

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/gateway"
)

func TestUnconfiguredModeThenSetup(t *testing.T) {
	h := start(t, unconfigured(), stoppedVM(true))
	resp := h.get(codeHost, "/", page)
	if !resp.boots() { // which says what to run
		t.Errorf("page: HTTP %d %s", resp.code, resp.body)
	}
	resp = h.get(codeHost, "/api/state")
	var status gateway.Status
	resp.json(t, &status)
	if resp.code != 503 || status.Configured || status.VM != gateway.VMUnknown {
		t.Errorf("request: HTTP %d %+v", resp.code, status)
	}
	matchesContract[gateway.Status](t, resp.body)
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	if status := h.status(); status.Wake != nil || status.Phase != gateway.PhaseIdle {
		t.Errorf("a wake request without a config did something: %+v", status)
	}
	if got := len(h.incus.Requests()); got != 0 {
		t.Errorf("an unconfigured gateway made %d Incus requests", got)
	}

	// `devbox up` writes the file: the gateway picks it up without a restart.
	h.writeConfig("")
	eventually(t, "the config to be picked up", func() bool { return h.status().Configured })
	eventually(t, "health to be ok", func() bool { return h.health().Status == gateway.HealthOK })
	h.press("wake")
	h.wakeDone()
	if resp := h.get(codeHost, "/", page, h.in); resp.body != "<html>code-server</html>" {
		t.Errorf("after setup: %s", resp.body)
	}

	// `devbox down` removes it: back to unconfigured.
	os.Remove(filepath.Join(h.configDir, "gateway.toml"))
	eventually(t, "the removal to be noticed", func() bool { return !h.status().Configured })
	if health := h.health(); !reflect.DeepEqual(health.Problems, []string{"not configured"}) {
		t.Errorf("health: %+v", health)
	}
}

func TestInvalidConfigAtStartup(t *testing.T) {
	cases := []struct {
		name    string
		prepare func(h *harness)
		problem string
	}{
		{"invalid gateway.toml", func(h *harness) {
			h.writeFile(filepath.Join(h.configDir, "gateway.toml"), "version = 1\nuser = \"Dev\"\n[sleep]\nmode = \"hibernate\"\n", 0o644)
		}, "config invalid: gateway.toml: sleep.mode: expected one of: stateful, shutdown, off (and 2 more)"},
		{"newer config version", func(h *harness) {
			h.writeFile(filepath.Join(h.configDir, "gateway.toml"), "version = 2\n", 0o644)
		}, "config invalid: gateway.toml: version 2 is not supported (this devbox reads version 1); update devbox"},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			h := start(t, unconfigured())
			h.shutdown()
			c.prepare(h)
			h.run(sysClock(), testTimings())
			if health := h.health(); !reflect.DeepEqual(health.Problems, []string{c.problem}) {
				t.Errorf("health: %v\nwant:  [%s]", health.Problems, c.problem)
			}
		})
	}
}

func TestConfigReloadKeepsConnectionsAndAppliesChanges(t *testing.T) {
	h := start(t)
	h.awake()
	socket, code := h.dialWS(codeHost, "/ws", "Cookie: "+h.cookie())
	if code != 101 {
		t.Fatal(code)
	}
	socket.echo(t, "before the reload")

	h.writeConfig("[sleep]\nidle = \"42m\"")
	eventually(t, "the new idle limit", func() bool { idle := h.status().Idle; return idle != nil && idle.LimitMs == 42*60000 })
	socket.echo(t, "after the reload")
	if !strings.Contains(h.logs.String(), "config reloaded") {
		t.Errorf("the reload is not logged:\n%s", h.logs.String())
	}

	// A broken edit never replaces a config that works: it is reported and the old one stays.
	h.writeFile(filepath.Join(h.configDir, "gateway.toml"), "version = 1\nuser = \"dev\"\n[vm]\naddress = \"not an address\"\n", 0o644)
	problem := "config invalid: gateway.toml: vm.address: expected an IPv4 address like 10.0.0.2"
	eventually(t, "the problem in health", func() bool { return reflect.DeepEqual(h.health().Problems, []string{problem}) })
	if idle := h.status().Idle; idle == nil || idle.LimitMs != 42*60000 || !h.status().Configured {
		t.Errorf("the working config is no longer in force: %+v", idle)
	}
	socket.echo(t, "after the broken edit")
	if !strings.Contains(h.logs.String(), "config not applied") {
		t.Errorf("the refused reload is not logged:\n%s", h.logs.String())
	}

	h.writeConfig("")
	eventually(t, "the fixed config", func() bool { return h.health().Status == gateway.HealthOK })
	eventually(t, "the fixed idle limit", func() bool { idle := h.status().Idle; return idle != nil && idle.LimitMs == 15*60000 })
	socket.echo(t, "after the fix")
}

func TestProxiedRequestsCarryNoCredentialOfTheGateway(t *testing.T) {
	h := start(t)
	h.awake()
	var seen map[string][]string
	h.get(codeHost, "/headers", h.in).json(t, &seen)
	if len(seen["Authorization"]) != 0 {
		t.Errorf("a proxied request carried %v", seen["Authorization"])
	}
}
