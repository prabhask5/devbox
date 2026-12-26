package gateway_test

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// services stands in for the VM user's service manager: what it is told is in a file, and a unit
// that was enabled stays so.
func services(t *testing.T) (home, calls string) {
	home = t.TempDir()
	bin := filepath.Join(home, "bin")
	if err := os.MkdirAll(bin, 0o755); err != nil {
		t.Fatal(err)
	}
	calls = filepath.Join(home, "calls")
	script := `#!/bin/sh
shift
echo "$*" >>"$HOME/calls"
case "$1" in enable) touch "$HOME/enabled" ;; is-enabled) [ -e "$HOME/enabled" ] ;; esac
`
	if err := os.WriteFile(filepath.Join(bin, "systemctl"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("HOME", home)
	t.Setenv("PATH", bin+":"+os.Getenv("PATH"))
	return home, calls
}

// The gateway is devrexd in the VM: it puts itself there when DevRex is turned on, asks one question
// of a VM that has it, and puts a new release in the place of the one before.
func TestTheGatewayBringsDevrexd(t *testing.T) {
	home, calls := services(t)
	self := filepath.Join(t.TempDir(), "devbox-gateway")
	program := strings.Repeat("FAKE devrexd 1\n", 50000)
	write := func(text string) {
		if err := os.WriteFile(self, []byte(text), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	read := func(path string) string { data, _ := os.ReadFile(path); return string(data) }
	write(program)
	h := start(t, func(s *setup) { s.self, s.noDev = self, true })
	there := filepath.Join(home, ".local/lib/devbox/devrexd/devrexd")
	if read(there) != "" {
		t.Fatal("it is there with DevRex off")
	}
	writeDev(h)
	eventually(t, "devrexd to start", func() bool { return strings.HasSuffix(read(calls), "restart devrexd\n") })
	info, err := os.Stat(there)
	if err != nil || read(there) != program || info.Mode().Perm() != 0o755 {
		t.Fatalf("devrexd in the devbox: %v, %d bytes", err, len(read(there)))
	}
	if unit := read(filepath.Join(home, ".config/systemd/user/devrexd.service")); !strings.Contains(unit, "ExecStart=%h/.local/lib/devbox/devrexd/devrexd\n") {
		t.Errorf("its unit: %s", unit)
	}
	if got := read(calls); got != "daemon-reload\nenable --quiet devrexd\nrestart devrexd\n" {
		t.Errorf("what was asked of the service manager: %q", got)
	}

	// Another gateway of the same release: devrexd goes on as it is.
	_ = os.Remove(calls)
	h.shutdown()
	h.run(sysClock(), testTimings())
	eventually(t, "the question", func() bool { return strings.HasSuffix(read(calls), "start devrexd\n") })
	if got := read(calls); got != "is-enabled --quiet devrexd\nstart devrexd\n" {
		t.Errorf("a devbox that has it was asked: %q", got)
	}

	// The next release.
	_ = os.Remove(calls)
	write(program + "2")
	h.shutdown()
	h.run(sysClock(), testTimings())
	eventually(t, "the new one", func() bool { return strings.HasSuffix(read(calls), "restart devrexd\n") })
	if read(there) != program+"2" {
		t.Error("the old one is still there")
	}
}
