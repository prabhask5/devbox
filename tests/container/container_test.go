//go:build container

// Package container_test runs the gateway against a "VM" that is a container with the real
// OpenSSH server and the real Rex (vm/Dockerfile), and reaches it with the real OpenSSH client and
// the real Rex client. The fakes elsewhere are checked against these programs here. Asleep is a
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
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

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
	t         *testing.T
	dir       string
	vm        string // the VM container's name
	client    string // the container the Rex client runs in
	incus     *incusfake.Server
	gw        *gateway.Gateway
	sshAddr   string // the gateway's SSH server, as the host reaches it
	sshPort   string
	sshConfig string // an OpenSSH client config for `ssh devbox` from the host
	httpAddr  string
	etc       string // the gateway's configuration directory
	logs      *lockedBuffer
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
	owner := newKey(t, filepath.Join(e.dir, "client", "id_ed25519"), "owner")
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
[ssh]
wake_timeout = "60s"
%s`, codePort, vmPort, hostKey, config), 0o644)
	write(filepath.Join(etc, "secrets.toml"), "version = 1\nwake_password_hash = '$argon2id$v=19$m=64,t=1,p=1$RkFLRXNhbHRGQUtFc2FsdA$RkFLRWhhc2hGQUtFaGFzaEZBS0VoYXNoRkFLRWhhc2g'\ncookie_secret = \"FAKE-cookie-secret\"\n", 0o600)
	write(filepath.Join(etc, "authorized_keys"), owner+"\n", 0o640)

	if self != "" {
		write(filepath.Join(etc, "dev.json"), `{"v":1,"host":"dev.example.com","code":"code.example.com","party":"example.com"}`, 0o644)
		giveRoot(t, e.vm)
	}

	// The gateway's SSH server. The client container reaches the host through Docker's gateway
	// address, so on Linux it listens on every address; Docker Desktop forwards to loopback.
	listen := "127.0.0.1:0"
	if runtime.GOOS == "linux" {
		listen = "0.0.0.0:0"
	}
	var lc net.ListenConfig
	sshListener, err := lc.Listen(context.Background(), "tcp", listen)
	if err != nil {
		t.Fatal(err)
	}
	httpListener, err := lc.Listen(context.Background(), "tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	_, e.sshPort, _ = net.SplitHostPort(sshListener.Addr().String())
	e.httpAddr = httpListener.Addr().String()
	e.etc = etc
	e.sshAddr = "127.0.0.1:" + e.sshPort
	timings := gateway.DefaultTimings()
	timings.Poll, timings.Probe = 200*time.Millisecond, 100*time.Millisecond
	e.gw = gateway.New(gateway.Options{
		ConfigDir: etc, StateDir: state, Self: self, IncusSocket: e.incus.Socket(), Version: "container",
		HTTP: httpListener, SSH: sshListener, FS: sys.OS(), Clock: sys.SystemClock(), Timings: timings,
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
	gatewayKey := filepath.Join(state, "ssh", "host_ed25519_key.pub")
	waitFor(t, "the gateway's keys", 10*time.Second, func() bool { _, err := os.Stat(gatewayKey); return err == nil })
	pinned, _ := os.ReadFile(gatewayKey)
	pinnedKey := strings.Join(strings.Fields(string(pinned))[:2], " ")

	// `ssh devbox` from the host, pinned to the gateway's host key.
	write(filepath.Join(e.dir, "client", "known_hosts"), fmt.Sprintf("[127.0.0.1]:%s %s\n[host.docker.internal]:%s %s\n", e.sshPort, pinnedKey, e.sshPort, pinnedKey), 0o644)
	e.sshConfig = filepath.Join(e.dir, "client", "config")
	write(e.sshConfig, clientConfig("127.0.0.1", e.sshPort, filepath.Join(e.dir, "client"), false), 0o644)
	waitFor(t, "the devbox's sshd", 20*time.Second, func() bool {
		out, err := exec.Command("ssh", "-F", e.sshConfig, "devbox", "true").CombinedOutput()
		return err == nil && len(out) == 0
	})
	return e
}

// clientConfig is an OpenSSH config for `ssh devbox` with the files in dir. multiplex puts
// every command on one connection, as the Rex app does.
func clientConfig(hostname, port, dir string, multiplex bool) string {
	config := fmt.Sprintf(`Host devbox
  Hostname %s
  Port %s
  User dev
  IdentityFile %s/id_ed25519
  IdentitiesOnly yes
  UserKnownHostsFile %s/known_hosts
  StrictHostKeyChecking yes
  BatchMode yes
  LogLevel ERROR
`, hostname, port, dir, dir)
	if multiplex {
		config += "  ControlMaster auto\n  ControlPath /tmp/devbox-%C\n  ControlPersist 60\n"
	}
	return config
}

// wakeFromTerminal wakes the sleeping devbox as its owner does: Enter in a terminal that
// `ssh devbox` opened.
func (e *env) wakeFromTerminal() {
	e.t.Helper()
	cmd := exec.Command("ssh", "-F", e.sshConfig, "-tt", "devbox", "true")
	cmd.Stdin = strings.NewReader("\r")
	if out, err := cmd.CombinedOutput(); err != nil || !strings.Contains(string(out), "Press Enter to wake it") {
		e.t.Fatalf("the wake from a terminal: %q, %v", out, err)
	}
}

// ssh runs `ssh devbox` with args from the host.
func (e *env) ssh(stdin string, args ...string) (stdout, stderr string, code int) {
	cmd := exec.Command("ssh", append([]string{"-F", e.sshConfig, "devbox"}, args...)...)
	var out, errOut bytes.Buffer
	cmd.Stdin, cmd.Stdout, cmd.Stderr = strings.NewReader(stdin), &out, &errOut
	var exit *exec.ExitError
	if err := cmd.Run(); errors.As(err, &exit) {
		code = exit.ExitCode()
	} else if err != nil {
		e.t.Fatal(err)
	}
	return out.String(), errOut.String(), code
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
	// A wake still finishing calls a sleep off (a command goes through once Rex answers, before
	// the wake's last phases): wait for it first, as a person would.
	waitFor(e.t, "the wake to finish", 30*time.Second, func() bool { return e.status().Phase != gateway.PhaseWaking })
	<-e.gw.Sleep("test", false)
	waitFor(e.t, "the devbox to sleep", 30*time.Second, func() bool {
		status, _ := e.incus.Instance("devbox")
		return status == "Stopped" && docker(e.t, "inspect", "-f", "{{.State.Paused}}", e.vm) == "true"
	})
}

// rexClient starts the container the Rex client runs in, with `ssh devbox` set up to reach the
// gateway, and a socket that bridges to `rex __internal dial-stdio` over it: the path the Rex
// app takes, one SSH connection with several exec channels and no terminal.
func (e *env) rexClient() {
	e.t.Helper()
	e.client = randomName("devbox-client-")
	docker(e.t, "run", "-d", "--rm", "--name", e.client, "--add-host=host.docker.internal:host-gateway", image, "sleep", "600")
	e.t.Cleanup(func() { _ = exec.Command("docker", "rm", "-f", e.client).Run() })
	dir := filepath.Join(e.dir, "client")
	if err := os.WriteFile(filepath.Join(dir, "config.client"), []byte(clientConfig("host.docker.internal", e.sshPort, "/home/dev/.ssh", true)), 0o644); err != nil {
		e.t.Fatal(err)
	}
	for _, f := range [][2]string{{"id_ed25519", "id_ed25519"}, {"known_hosts", "known_hosts"}, {"config.client", "config"}} {
		docker(e.t, "cp", filepath.Join(dir, f[0]), e.client+":/home/dev/.ssh/"+f[1])
	}
	docker(e.t, "exec", e.client, "chown", "-R", "dev:dev", "/home/dev/.ssh")
	docker(e.t, "exec", "-d", "-u", "dev", "-e", "HOME=/home/dev", e.client, "sh", "-c",
		`mkdir -p /tmp/rex && exec socat UNIX-LISTEN:/tmp/rex/bridge.sock,fork EXEC:"ssh devbox rex __internal dial-stdio"`)
	waitFor(e.t, "the bridge", 10*time.Second, func() bool {
		return exec.Command("docker", "exec", e.client, "test", "-S", "/tmp/rex/bridge.sock").Run() == nil
	})
}

// rex runs the real Rex client in the client container, against the VM's Rex server through
// the bridge.
func (e *env) rex(args ...string) (string, error) {
	full := append([]string{"exec", "-u", "dev", "-e", "HOME=/home/dev", e.client, "rex", "-S", "unix:///tmp/rex/bridge.sock", "--autostart=false", "--timeout", "90s"}, args...)
	out, err := exec.Command("docker", full...).CombinedOutput()
	return string(out), err
}

func TestOpenSSHThroughTheGatewayToARealSSHD(t *testing.T) {
	t.Parallel()
	e := start(t)

	// Awake: the command's bytes, and its exit status, exactly.
	if stdout, stderr, code := e.ssh("", "printf out; printf err >&2; exit 3"); stdout != "out" || stderr != "err" || code != 3 {
		t.Errorf("an awake VM: stdout %q, stderr %q, exit %d", stdout, stderr, code)
	}
	// Input reaches the command, and its end too.
	if stdout, _, code := e.ssh("from the client\n", "cat"); stdout != "from the client\n" || code != 0 {
		t.Errorf("stdin: %q, exit %d", stdout, code)
	}
	// A terminal.
	out, err := exec.Command("ssh", "-F", e.sshConfig, "-tt", "devbox", "tty; echo TERM=$TERM").CombinedOutput()
	if err != nil || !strings.Contains(string(out), "/dev/pts/") {
		t.Errorf("a terminal: %q, %v", out, err)
	}

	// Asleep: a command without a terminal does not wake it, waits, and once a terminal's
	// Enter wakes it gets nothing but what the VM sends.
	e.sleep()
	type result struct {
		stdout, stderr string
		code           int
	}
	done := make(chan result, 1)
	go func() {
		stdout, stderr, code := e.ssh("", "echo woken")
		done <- result{stdout, stderr, code}
	}()
	select {
	case got := <-done:
		t.Fatalf("a command without a terminal went through a sleeping VM: %+v", got)
	case <-time.After(3 * time.Second):
	}
	if status, _ := e.incus.Instance("devbox"); status == "Running" {
		t.Errorf("a command without a terminal woke the devbox")
	}
	e.wakeFromTerminal()
	if got := <-done; got.stdout != "woken\n" || got.stderr != "" || got.code != 0 {
		t.Errorf("a sleeping VM: stdout %q, stderr %q, exit %d", got.stdout, got.stderr, got.code)
	}
	if status, _ := e.incus.Instance("devbox"); status != "Running" {
		t.Errorf("after the wake Incus says %s", status)
	}
}

// ARCHITECTURE.md § The gateway's SSH server: the real Rex client, through `rex __internal dial-stdio` relayed by
// the gateway, across a wake: its protocol arrives intact, and the session it made is there
// after the VM sleeps and wakes again.
func TestTheRealRexClientThroughTheGatewayAcrossAWake(t *testing.T) {
	t.Parallel()
	e := start(t)
	e.rexClient()

	// Awake.
	if out, err := e.rex("session", "ls"); err != nil || !strings.HasPrefix(out, "LABEL") {
		t.Fatalf("rex session ls on an awake VM: %q, %v", out, err)
	}

	// Asleep: the app's command waits, held, until a terminal's Enter wakes the VM, and goes
	// through once Rex answers.
	e.sleep()
	began := time.Now()
	type answer struct {
		id  string
		err error
	}
	done := make(chan answer, 1)
	go func() {
		id, err := e.rex("new", "--", "sleep", "3600")
		done <- answer{id, err}
	}()
	time.Sleep(2 * time.Second)
	e.wakeFromTerminal()
	got := <-done
	id, err := got.id, got.err
	if err != nil || strings.TrimSpace(id) == "" {
		t.Fatalf("rex new on a sleeping VM: %q, %v", id, err)
	}
	t.Logf("rex new through a wake took %s", time.Since(began).Round(time.Millisecond))
	status := e.status()
	if status.Wake == nil || status.Wake.Phases.Rex == nil || status.Wake.Phases.Rex.End == nil || (status.Wake.Phases.Rex.Skipped != nil && *status.Wake.Phases.Rex.Skipped) {
		t.Errorf("the wake did not wait for Rex: %+v", status.Wake)
	}

	// The session lives on through another sleep, as the VM's memory does.
	e.sleep()
	made := strings.TrimSpace(id)
	e.wakeFromTerminal()
	out, err := e.rex("session", "ls")
	if err != nil || !strings.Contains(out, made[len(made)-6:]) { // listed by its last six digits
		t.Errorf("after another sleep: %q, %v (made %q)", out, err, id)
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
// awake again, and under it its prompt with what was typed, with no key pressed: the client is
// attached and sizes its terminal again while the line is drawn.
func TestARexShellShowsItsPromptAgainUnderTheAwakeLine(t *testing.T) {
	t.Parallel()
	e := start(t)
	e.devbox()
	e.rexClient()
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
	// The app's size for its terminal, which it asks for whenever it attaches.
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
	e.wakeFromTerminal()
	// The app is back the moment the devbox is, and sizes its terminal as it attaches.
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
