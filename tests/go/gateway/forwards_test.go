package gateway_test

import (
	"bytes"
	"io"
	"net"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
)

// listenAndDiscard takes whatever is sent to a listener, as a server in the VM would.
func listenAndDiscard(t *testing.T, network, address string) net.Listener {
	t.Helper()
	listener, err := net.Listen(network, address)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = listener.Close() })
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			go func() { _, _ = io.Copy(io.Discard, conn); _ = conn.Close() }()
		}
	}()
	return listener
}

// rexSocket is the Rex server's socket in the VM, where `rex server run` listens.
func rexSocket(t *testing.T) string {
	t.Helper()
	dir, err := os.MkdirTemp("/tmp", "rex") // a socket's path is short
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.RemoveAll(dir) })
	path := filepath.Join(dir, "run", "user", "1000", "rex", "server.sock")
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	listenAndDiscard(t, "unix", path)
	return path
}

// idleSleepSaving has an idle sleep begin, and returns while the VM's memory is saved.
func idleSleepSaving(t *testing.T, h *harness) {
	t.Helper()
	h.incus.SetDelays(0, 800*time.Millisecond) // the save, long enough for several minutes of the gateway's
	h.clock.Advance(15 * time.Minute)
	eventually(t, "the save to begin", func() bool {
		s := h.status()
		return s.Sleeping != nil && s.Sleeping.Step == "saving"
	})
}

// ARCHITECTURE.md § The gateway's SSH server, What counts as the user: the Rex client of a
// computer reaches the Rex server through an SSH forward of its socket, and what it sends there
// by itself (its requests when a terminal's size changes, its data connections made again) is
// the app's, like the Rex app's commands without a terminal. A devbox with two Rex tabs open on
// a Mac woke itself after every idle sleep: the app's 8323 bytes in the first minute of the
// save were "the editor or a forwarded port".
func TestWhatTheRexClientSendsOverItsForwardedSocketIsNeverTheOwnerWorking(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nactivity_bytes_per_min = 4096"))
	h.awake()
	client := h.mustSSH(h.pair())
	rex, err := client.Dial("unix", rexSocket(t))
	if err != nil {
		t.Fatal(err)
	}
	defer rex.Close()

	// Awake: it restarts no countdown.
	h.clock.Advance(10 * time.Minute)
	idle := func() int {
		if s := h.status(); s.Idle != nil {
			return s.Idle.GatewayIdleMs
		}
		return -1
	}
	eventually(t, "ten idle minutes", func() bool { return idle() >= 10*60000 })
	if _, err := rex.Write(bytes.Repeat([]byte("x"), 8323)); err != nil {
		t.Fatal(err)
	}
	never(t, "the Rex client's traffic counted as activity", func() bool { return idle() < 10*60000 })

	// During the save of an idle sleep: the devbox sleeps, and stays asleep.
	idleSleepSaving(t, h)
	if _, err := rex.Write(bytes.Repeat([]byte("x"), 8323)); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the devbox asleep", h.asleep)
	never(t, "the devbox woke itself", func() bool {
		return !h.asleep() || hasDecision(h.decisions(), gateway.DecisionWake, "you started working")
	})
}

// A port of the VM the user forwards and uses (a dev server opened in a browser) is the user
// working, as before: its bytes restart the countdown, and during the save of an idle sleep
// they wake the devbox again.
func TestAForwardedPortTheOwnerUsesIsTheOwnerWorking(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nactivity_bytes_per_min = 4096"))
	h.awake()
	client := h.mustSSH(h.pair())
	server := listenAndDiscard(t, "tcp", "127.0.0.1:0")
	for name, dial := range map[string]func() (net.Conn, error){
		"a port":   func() (net.Conn, error) { return client.Dial("tcp", server.Addr().String()) },
		"a socket": func() (net.Conn, error) { return client.Dial("unix", otherSocket(t)) },
	} {
		port, err := dial()
		if err != nil {
			t.Fatal(name, err)
		}
		defer port.Close()
		h.clock.Advance(10 * time.Minute)
		eventually(t, "ten idle minutes", func() bool { s := h.status(); return s.Idle != nil && s.Idle.GatewayIdleMs >= 10*60000 })
		if _, err := port.Write(bytes.Repeat([]byte("x"), 5000)); err != nil {
			t.Fatal(name, err)
		}
		eventually(t, name+" to count as activity", func() bool {
			s := h.status()
			return s.Idle != nil && s.Idle.GatewayIdleMs < 60000 && s.Idle.LastActivity != nil && s.Idle.LastActivity.Kind == gateway.ActivityEditor
		})
	}

	port, err := client.Dial("tcp", server.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	defer port.Close()
	idleSleepSaving(t, h)
	if _, err := port.Write(bytes.Repeat([]byte("x"), 5000)); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the wake right after the save", func() bool {
		return hasDecision(h.decisions(), gateway.DecisionWake, "you started working while it went to sleep (the editor or a forwarded port: 5000 bytes in a minute)")
	})
}

// otherSocket is a socket in the VM that is not Rex's: a program of the user's.
func otherSocket(t *testing.T) string {
	t.Helper()
	dir, err := os.MkdirTemp("/tmp", "sock")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.RemoveAll(dir) })
	path := filepath.Join(dir, "server.sock")
	listenAndDiscard(t, "unix", path)
	return path
}
