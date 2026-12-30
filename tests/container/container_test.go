//go:build container

// Package container_test runs the gateway against a "VM" that is a container with the real
// OpenSSH server and the real Rex (vm/Dockerfile). The fakes elsewhere are checked against these programs here. Asleep is a
// paused container: the fake Incus pauses it on a stop and unpauses it on a start, so that a
// wake restores a machine whose processes kept their memory, as a stateful stop does.
//
// It needs Docker and the network (to build the image once), so it is behind a build tag:
// `standards run container`, or `go test -tags=container ./tests/container`.
package container_test

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/internal/sys"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

const image = "devbox-test-vm"

// metricsPort is where the metrics agent listens in the VM (devbox_core::metrics::PORT).
const metricsPort = "45876"

// docker runs a docker command and returns its standard output.
func docker(t testing.TB, args ...string) string {
	t.Helper()
	cmd := exec.Command("docker", args...)
	var out, errOut bytes.Buffer
	cmd.Stdout, cmd.Stderr = &out, &errOut
	if err := cmd.Run(); err != nil {
		t.Fatalf("docker %s: %v\n%s", strings.Join(args, " "), err, errOut.String())
	}
	return strings.TrimSpace(out.String())
}

// buildVM makes the image, unless one that is there is to be used: behind a proxy, say, that the
// Dockerfile knows nothing of. The tests run beside each other, each with containers of its own, and
// the first makes it for all.
func buildVM(t testing.TB) {
	t.Helper()
	if err := built(); err != nil {
		t.Fatal(err)
	}
}

var built = sync.OnceValue(func() error {
	if os.Getenv("DEVBOX_TEST_VM") == "built" {
		return nil
	}
	if out, err := exec.Command("docker", "build", "-q", "-t", image, "vm").CombinedOutput(); err != nil {
		return fmt.Errorf("docker build: %w\n%s", err, out)
	}
	return nil
})

// env is the gateway in this process in front of the container.
type env struct {
	t        *testing.T
	dir      string
	vm       string // the VM container's name
	incus    *incusfake.Server
	gw       *gateway.Gateway
	httpAddr string
	etc      string // the gateway's configuration directory
	logs     *lockedBuffer
}

type lockedBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *lockedBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *lockedBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

func randomName(prefix string) string {
	b := make([]byte, 4)
	_, _ = rand.Read(b)
	return prefix + hex.EncodeToString(b)
}

// newKey writes an ed25519 key pair at path (OpenSSH format, 0600) and returns the public line.
func newKey(t testing.TB, path, comment string) string {
	t.Helper()
	_, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	block, err := ssh.MarshalPrivateKey(private, comment)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, pem.EncodeToMemory(block), 0o600); err != nil {
		t.Fatal(err)
	}
	public, _ := ssh.NewPublicKey(private.Public())
	return strings.TrimSpace(string(ssh.MarshalAuthorizedKey(public))) + " " + comment
}

func waitFor(t testing.TB, what string, within time.Duration, ready func() bool) {
	t.Helper()
	deadline := time.Now().Add(within)
	for !ready() {
		if time.Now().After(deadline) {
			t.Fatalf("timed out waiting for %s", what)
		}
		time.Sleep(100 * time.Millisecond)
	}
}

func start(t *testing.T) *env { return startWith(t, "") }

// startWith is start with more of gateway.toml: the settings of a test's own.
func startWith(t *testing.T, config string) *env { return startFor(t, config, "") }

// startFor is startWith, and with the gateway's own program given, with DevRex.
func startFor(t *testing.T, config, self string) *env {
	e := &env{t: t, dir: t.TempDir(), logs: &lockedBuffer{}}
	buildVM(t)

	// The VM: sshd in front, the user's Rex server behind it, as `rex server install` runs it.
	e.vm = randomName("devbox-vm-")
	docker(t, "run", "-d", "--rm", "--privileged", "--name", e.vm, "-p", "127.0.0.1::22", "-p", "127.0.0.1::"+metricsPort, image, "sh", "-c",
		"runuser -u dev -- env HOME=/home/dev rex server run >/tmp/rex.log 2>&1 & exec /usr/sbin/sshd -D -e")
	t.Cleanup(func() { _ = exec.Command("docker", "rm", "-f", e.vm).Run() })
	_, vmPort, _ := net.SplitHostPort(docker(t, "port", e.vm, "22/tcp"))
	hostKey := docker(t, "exec", e.vm, "cat", "/etc/ssh/ssh_host_ed25519_key.pub")
	hostKey = strings.Join(strings.Fields(hostKey)[:2], " ")

	// Incus, which knows the VM as running; a stop pauses the container, a start unpauses it.
	e.incus = incusfake.StartT(t)
	e.incus.SetInstance("devbox", "Running", false)
	e.incus.OnChange(func(_, action string, _ bool) error {
		verb := map[string]string{"start": "unpause", "stop": "pause"}[action]
		return exec.Command("docker", verb, e.vm).Run()
	})
	// code-server: not in the container, and always healthy.
	// Nobody here is logged in to it: it sends every page to its login, as code-server does.
	code := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/healthz" && r.URL.Path != "/login" {
			http.Redirect(w, r, "./login", http.StatusFound)
			return
		}
		_, _ = io.WriteString(w, "ok")
	}))
	t.Cleanup(code.Close)
	_, codePort, _ := net.SplitHostPort(strings.TrimPrefix(code.URL, "http://"))

	// What `devbox up` writes and installs before the gateway starts.
	etc, state := filepath.Join(e.dir, "etc"), filepath.Join(e.dir, "state")
	upstream := newKey(t, filepath.Join(state, "ssh", "upstream_ed25519_key"), "devbox-gateway")
	docker(t, "exec", e.vm, "sh", "-c", fmt.Sprintf("echo '%s' >> /home/dev/.ssh/authorized_keys", upstream))
	write := func(path, text string, mode os.FileMode) {
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(text), mode); err != nil {
			t.Fatal(err)
		}
	}
	write(filepath.Join(etc, "gateway.toml"), fmt.Sprintf(`version = 1
user = "dev"
[vm]
address = "127.0.0.1"
code_port = %s
ssh_port = %s
ssh_host_key = %q
[http]
host = "code.example.com"
%s`, codePort, vmPort, hostKey, config), 0o644)

	if self != "" {
		write(filepath.Join(etc, "dev.json"), `{"v":1,"host":"dev.example.com","code":"code.example.com","party":"example.com"}`, 0o644)
		giveRoot(t, e.vm)
	}

	var lc net.ListenConfig
	httpListener, err := lc.Listen(context.Background(), "tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	e.httpAddr = httpListener.Addr().String()
	e.etc = etc
	timings := gateway.DefaultTimings()
	timings.Poll, timings.Probe = 200*time.Millisecond, 100*time.Millisecond
	e.gw = gateway.New(gateway.Options{
		ConfigDir: etc, StateDir: state, Self: self, IncusSocket: e.incus.Socket(), Version: "container",
		HTTP: httpListener, FS: sys.OS(), Clock: sys.SystemClock(), Timings: timings,
		Log: slog.New(slog.NewTextHandler(e.logs, nil)),
	})
	ctx, cancel := context.WithCancel(context.Background())
	stopped := make(chan struct{})
	go func() { _ = e.gw.Run(ctx); close(stopped) }()
	t.Cleanup(func() {
		cancel()
		<-stopped
		if t.Failed() {
			t.Logf("gateway log:\n%s", e.logs.String())
		}
	})
	waitFor(t, "the devbox's sshd to answer", 20*time.Second, func() bool {
		conn, err := net.DialTimeout("tcp", "127.0.0.1:"+vmPort, time.Second)
		if err != nil {
			return false
		}
		defer conn.Close()
		_ = conn.SetReadDeadline(time.Now().Add(time.Second))
		banner := make([]byte, 4)
		_, err = io.ReadFull(conn, banner)
		return err == nil && string(banner) == "SSH-"
	})
	return e
}

// wake wakes the sleeping devbox, as a press on the page does.
func (e *env) wake() {
	e.t.Helper()
	<-e.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	waitFor(e.t, "the wake to finish", 60*time.Second, func() bool { return e.status().Phase != gateway.PhaseWaking })
}

// status is the gateway's /__devbox/status.
func (e *env) status() gateway.Status {
	e.t.Helper()
	resp, err := http.Get("http://" + e.httpAddr + "/__devbox/status")
	if err != nil {
		e.t.Fatal(err)
	}
	defer resp.Body.Close()
	var status gateway.Status
	if err := json.NewDecoder(resp.Body).Decode(&status); err != nil {
		e.t.Fatal(err)
	}
	return status
}

// sleep puts the VM to sleep and waits until its container is paused.
func (e *env) sleep() {
	e.t.Helper()
	// A wake still finishing calls a sleep off: wait for it first, as a person would.
	waitFor(e.t, "the wake to finish", 30*time.Second, func() bool { return e.status().Phase != gateway.PhaseWaking })
	<-e.gw.Sleep("test", false)
	waitFor(e.t, "the devbox to sleep", 30*time.Second, func() bool {
		status, _ := e.incus.Instance("devbox")
		return status == "Stopped" && docker(e.t, "inspect", "-f", "{{.State.Paused}}", e.vm) == "true"
	})
}

// rex runs the real Rex client in the VM, against its Rex server.
func (e *env) rex(args ...string) (string, error) {
	full := append([]string{"exec", "-u", "dev", "-e", "HOME=/home/dev", e.vm, "rex", "--autostart=false", "--timeout", "90s"}, args...)
	out, err := exec.Command("docker", full...).CombinedOutput()
	return string(out), err
}

// ARCHITECTURE.md § Gateway, Wake phases: over the real sshd, a wake waits for the real Rex, and a
// terminal made before the sleep is there after it.
func TestAWakeWaitsForTheRealRexOverARealSSHD(t *testing.T) {
	t.Parallel()
	e := start(t)
	id, err := e.rex("new", "--", "sleep", "3600")
	made := strings.TrimSpace(id)
	if err != nil || len(made) < 6 {
		t.Fatalf("rex new: %q, %v", id, err)
	}
	e.sleep()
	e.wake()
	status := e.status()
	if status.Wake == nil || status.Wake.Error != nil || status.Wake.Phases.Rex == nil || status.Wake.Phases.Rex.End == nil || (status.Wake.Phases.Rex.Skipped != nil && *status.Wake.Phases.Rex.Skipped) {
		t.Errorf("the wake did not wait for Rex: %+v", status.Wake)
	}
	if out, err := e.rex("session", "ls"); err != nil || !strings.Contains(out, made[len(made)-6:]) { // listed by its last six digits
		t.Errorf("after the sleep: %q, %v (made %q)", out, err, id)
	}
}

// cli builds `devbox`, once for all tests.
var cli = sync.OnceValue(func() error {
	build := exec.Command("cargo", "build", "--quiet", "-p", "devbox-cli")
	build.Dir = filepath.Join("..", "..")
	if out, err := build.CombinedOutput(); err != nil {
		return fmt.Errorf("building devbox: %w\n%s", err, out)
	}
	return nil
})

// devbox puts the built `devbox` into the VM, where `devbox up` installs it, and the line into
// the user's ~/.bashrc that has every interactive shell draw the gateway's notices itself; and
// stand-ins for sudo and the clock's setter, which a wake waits for (a container has one clock).
func (e *env) devbox() {
	e.t.Helper()
	if err := cli(); err != nil {
		e.t.Fatal(err)
	}
	docker(e.t, "exec", "-u", "dev", e.vm, "mkdir", "-p", "/home/dev/.local/bin")
	docker(e.t, "cp", filepath.Join("..", "..", "target", "debug", "devbox"), e.vm+":/home/dev/.local/bin/devbox")
	docker(e.t, "exec", e.vm, "chown", "dev:dev", "/home/dev/.local/bin/devbox")
	docker(e.t, "exec", e.vm, "sh", "-c", `printf '#!/bin/sh\n[ "$1" != -n ] || shift\nexec "$@"\n' > /usr/local/bin/sudo && printf '#!/bin/sh\n' > /usr/local/sbin/devbox-set-clock && chmod 755 /usr/local/bin/sudo /usr/local/sbin/devbox-set-clock`)
	docker(e.t, "exec", "-u", "dev", e.vm, "sh", "-c", `printf '%s\n' 'PS1="dev\$ "' 'case $- in *i*) eval "$("$HOME/.local/bin/devbox" session env 2>/dev/null)" ;; esac # devbox: session' >> /home/dev/.bashrc`)
}

// shows is the end of what a Rex terminal shows, as the app would draw it: its rows, without
// the empty ones under the cursor.
func (e *env) shows(block string) []string {
	out, err := e.rex("capture", "-b", block, "--trim")
	if err != nil {
		return []string{"rex capture: " + err.Error() + ": " + out}
	}
	return strings.Split(strings.TrimRight(out, "\n"), "\n")
}

// ARCHITECTURE.md § Sleep and wake, How the terminals are told: a shell in a Rex terminal with
// a line half typed, across a sleep and a wake. After the wake it shows that the devbox is
// awake again, and under it its prompt with what was typed, with no key pressed: a client sizes
// the terminal again while the line is drawn.
func TestARexShellShowsItsPromptAgainUnderTheAwakeLine(t *testing.T) {
	t.Parallel()
	e := start(t)
	e.devbox()
	out, err := e.rex("new", "--json")
	if err != nil {
		t.Fatalf("rex new: %q, %v", out, err)
	}
	var made struct {
		Session string `json:"session_id"`
		Windows []struct {
			Blocks []string `json:"block_ids"`
		} `json:"initial_windows"`
	}
	if err := json.Unmarshal([]byte(out), &made); err != nil || len(made.Windows) != 1 || len(made.Windows[0].Blocks) != 1 {
		t.Fatalf("rex new: %q, %v", out, err)
	}
	block := made.Windows[0].Blocks[0]
	last := func() string { rows := e.shows(block); return rows[len(rows)-1] }
	// A client's size for its terminal, which it asks for whenever it attaches.
	size := func() {
		args := fmt.Sprintf(`{"session_id":%q,"block_id":%q,"args":{"columns":100,"rows":30}}`, made.Session, block)
		if out, err := e.rex("api", "call", "-s", made.Session, "com.superlogical.terminal.resize", args); err != nil {
			t.Errorf("the client's size: %q, %v", out, err)
		}
	}
	size()
	waitFor(t, "the shell's prompt", 20*time.Second, func() bool { return last() == "dev$" })
	if out, err := e.rex("send", "-b", block, "echo hel"); err != nil {
		t.Fatalf("rex send: %q, %v", out, err)
	}
	waitFor(t, "the typed line", 10*time.Second, func() bool { return last() == "dev$ echo hel" })

	e.sleep()
	<-e.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	// DevRex is back the moment the devbox is, and sizes its terminal as it attaches.
	size()
	waitFor(t, "the awake line", 30*time.Second, func() bool {
		return strings.Contains(strings.Join(e.shows(block), "\n"), "devbox is awake again")
	})
	time.Sleep(2 * time.Second) // everything a shell does for a line is done by now
	rows := e.shows(block)
	if len(rows) < 2 || !strings.Contains(rows[len(rows)-2], "devbox is awake again") || rows[len(rows)-1] != "dev$ echo hel" {
		t.Errorf("after the wake the terminal ends with:\n%s\nwant the awake line, and under it the prompt with what was typed", strings.Join(rows[max(0, len(rows)-4):], "\n"))
	}
	if n := strings.Count(strings.Join(rows, "\n"), "devbox is awake again"); n != 1 {
		t.Errorf("the awake line is there %d times", n)
	}
}
