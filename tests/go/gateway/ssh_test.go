package gateway_test

import (
	"bytes"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"
	"golang.org/x/crypto/ssh/agent"

	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/tests/fakes/sshd"
)

// newKey makes a client key and its authorized_keys line.
func newKey(t testing.TB) (ssh.Signer, string) {
	t.Helper()
	_, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	signer, err := ssh.NewSignerFromKey(private)
	if err != nil {
		t.Fatal(err)
	}
	return signer, strings.TrimSpace(string(ssh.MarshalAuthorizedKey(signer.PublicKey())))
}

func (h *harness) sshFile(name string) string { return filepath.Join(h.stateDir, "ssh", name) }

// authorizedKeys is the keys the gateway lets in: /etc/devbox/authorized_keys.
func (h *harness) authorizedKeys() string { return filepath.Join(h.configDir, "authorized_keys") }

// authorize rewrites the gateway's authorized_keys, as `devbox ssh keys` does.
func (h *harness) authorize(lines ...string) {
	h.t.Helper()
	path := h.authorizedKeys()
	if err := os.WriteFile(path+".new", []byte(strings.Join(lines, "\n")+"\n"), 0o640); err != nil {
		h.t.Fatal(err)
	}
	if err := os.Rename(path+".new", path); err != nil {
		h.t.Fatal(err)
	}
}

// pair makes a key and lets it in.
func (h *harness) pair() ssh.Signer {
	h.t.Helper()
	signer, line := newKey(h.t)
	h.authorize(line + " laptop paired 2026-03-04")
	return signer
}

func (h *harness) clientConfig(user string, signer ssh.Signer) *ssh.ClientConfig {
	h.t.Helper()
	data, err := os.ReadFile(h.sshFile("host_ed25519_key.pub"))
	if err != nil {
		h.t.Fatal(err)
	}
	hostKey, _, _, _, err := ssh.ParseAuthorizedKey(data)
	if err != nil {
		h.t.Fatal(err)
	}
	return &ssh.ClientConfig{User: user, Auth: []ssh.AuthMethod{ssh.PublicKeys(signer)}, HostKeyCallback: ssh.FixedHostKey(hostKey), Timeout: 10 * time.Second}
}

// ssh logs in on the TCP listener. A key that was just written is in force within one poll of
// the gateway, so a refusal is tried again for a moment.
func (h *harness) ssh(user string, signer ssh.Signer) (*ssh.Client, error) {
	h.t.Helper()
	var client *ssh.Client
	var err error
	for deadline := time.Now().Add(2 * time.Second); ; time.Sleep(20 * time.Millisecond) {
		if client, err = ssh.Dial("tcp", h.sshAddr, h.clientConfig(user, signer)); err == nil || time.Now().After(deadline) {
			break
		}
	}
	if err == nil {
		h.t.Cleanup(func() { _ = client.Close() })
	}
	return client, err
}

func (h *harness) mustSSH(signer ssh.Signer) *ssh.Client {
	h.t.Helper()
	client, err := h.ssh(vmUser, signer)
	if err != nil {
		h.t.Fatal(err)
	}
	return client
}

// run runs a command in a new session and returns what it wrote and its exit status.
func run(t testing.TB, client *ssh.Client, command string) (stdout, stderr string, status int) {
	t.Helper()
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	defer session.Close()
	var out, errOut bytes.Buffer
	session.Stdout, session.Stderr = &out, &errOut
	err = session.Run(command)
	var exit *ssh.ExitError
	switch {
	case err == nil:
	case errors.As(err, &exit):
		status = exit.ExitStatus()
	default:
		t.Fatalf("%s: %v (stderr %q)", command, err, errOut.String())
	}
	return out.String(), errOut.String(), status
}

func TestSSHKeysAreMadeOnTheFirstStartAndKept(t *testing.T) {
	h := start(t)
	modes := map[string]os.FileMode{
		"host_ed25519_key": 0o600, "host_ed25519_key.pub": 0o644, "upstream_ed25519_key": 0o600, "upstream_ed25519_key.pub": 0o644,
	}
	before := map[string]string{}
	for name, mode := range modes {
		info, err := os.Stat(h.sshFile(name))
		if err != nil || info.Mode().Perm() != mode {
			t.Errorf("%s: %v, %v", name, info, err)
		}
		data, _ := os.ReadFile(h.sshFile(name))
		before[name] = string(data)
	}
	if dir, _ := os.Stat(filepath.Join(h.stateDir, "ssh")); dir.Mode().Perm() != 0o700 {
		t.Errorf("the directory: %v", dir.Mode())
	}
	// The keys it lets in are devbox's config, which it only reads: none until `devbox ssh keys
	// add` writes the file.
	if _, err := os.Stat(h.authorizedKeys()); !os.IsNotExist(err) {
		t.Errorf("the gateway made %s: %v", h.authorizedKeys(), err)
	}
	if !strings.HasPrefix(before["host_ed25519_key"], "-----BEGIN OPENSSH "+"PRIVATE KEY-----") || !strings.HasPrefix(before["host_ed25519_key.pub"], "ssh-ed25519 AAAA") ||
		!strings.HasSuffix(before["upstream_ed25519_key.pub"], " devbox-gateway\n") || before["host_ed25519_key"] == before["upstream_ed25519_key"] {
		t.Errorf("keys: %q", before["host_ed25519_key.pub"]+before["upstream_ed25519_key.pub"])
	}
	// A gateway that starts again is the same host to its clients, and the same client to the VM.
	h.shutdown()
	h.run(sysClock(), testTimings())
	for name := range modes {
		if data, _ := os.ReadFile(h.sshFile(name)); string(data) != before[name] {
			t.Errorf("%s changed over a restart", name)
		}
	}
}

func TestOnlyAPairedKeyOfTheVMUserGetsInAndNothingElseWakesTheVM(t *testing.T) {
	h := start(t, stoppedVM(true))
	paired, pairedLine := newKey(t)
	stranger, _ := newKey(t)
	restricted, restrictedLine := newKey(t)
	h.authorize(pairedLine+" laptop paired 2026-03-04", `command="date" `+restrictedLine+" restricted", "not a key at all")
	eventually(t, "the warnings about lines that are not accepted", func() bool {
		return strings.Contains(h.logs.String(), "line 2 has options, which devbox does not apply: the key is refused") &&
			strings.Contains(h.logs.String(), "line 3 is not a public key: ignored")
	})

	refused := func(what, user string, signer ssh.Signer) {
		t.Helper()
		if _, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(user, signer)); err == nil || !strings.Contains(err.Error(), "unable to authenticate") {
			t.Errorf("%s: %v", what, err)
		}
	}
	refused("a key that is not paired", vmUser, stranger)
	refused("a paired key as another user", "root", paired)
	refused("a key whose line has options", vmUser, restricted)
	// Something that is not SSH at all.
	conn, err := net.Dial("tcp", h.sshAddr)
	if err != nil {
		t.Fatal(err)
	}
	banner := make([]byte, 16)
	if _, err := io.ReadFull(conn, banner); err != nil || string(banner) != "SSH-2.0-devbox\r\n" {
		t.Errorf("the gateway's banner: %q, %v", banner, err)
	}
	fmt.Fprint(conn, "GET / HTTP/1.1\r\n\r\n")
	_ = conn.SetReadDeadline(time.Now().Add(200 * time.Millisecond))
	_, _ = io.ReadAll(conn)
	_ = conn.Close()

	time.Sleep(150 * time.Millisecond)
	if changes := h.incus.StateChanges(); len(changes) != 0 || h.status().Wake != nil {
		t.Fatalf("a connection that did not authenticate woke the devbox: %v", changes)
	}
	if h.vm.sshd.Connections() != 0 {
		t.Error("a connection that did not authenticate reached the devbox")
	}

	// The paired key gets in, and a key pressed in its terminal is what wakes the VM.
	client := h.mustSSH(paired)
	wakeByKey(t, client)
	if out, _, status := run(t, client, "echo in"); out != "in\n" || status != 0 {
		t.Errorf("echo: %q, exit %d", out, status)
	}
	if wake := h.wakeDone(); wake.Reason != "ssh" {
		t.Errorf("wake: %+v", wake)
	}
	// Its use is recorded, for `devbox ssh keys`.
	used, _ := os.ReadFile(h.sshFile("keys-used.json"))
	if !strings.Contains(string(used), ssh.FingerprintSHA256(paired.PublicKey())) {
		t.Errorf("keys-used.json: %s", used)
	}

	// Taking the key away ends the session it opened, within a poll.
	gone := make(chan error, 1)
	go func() { gone <- client.Wait() }()
	h.authorize("# nobody")
	select {
	case <-gone:
	case <-time.After(3 * time.Second):
		t.Fatal("the session of a removed key stayed open")
	}
	refused("a key that was removed", vmUser, paired)
}

func TestAWaitingCommandGetsNothingButWhatTheVMSendsAndRunsWhenTheVMAnswers(t *testing.T) {
	h := start(t, stoppedVM(true))
	h.vm.sshd.Up.Store(false) // the VM comes up before its SSH server does
	signer := h.pair()
	client := h.mustSSH(signer)

	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	defer session.Close()
	var out, errOut syncBuffer
	session.Stdout, session.Stderr = &out, &errOut
	_ = session.Setenv("DEVBOX_TEST", "sent before the devbox was there")
	if err := session.Start(`printf '%s' "$DEVBOX_TEST"; exit 4`); err != nil {
		t.Fatal(err)
	}
	// Opened and asked for, with nothing behind it yet, and nothing said on it: a login without a
	// terminal does not wake the devbox (a client reconnecting by itself), and is held.
	never(t, "a login without a terminal to wake the devbox", func() bool { return h.status().Wake != nil })
	if !hasDecision(h.decisions(), gateway.DecisionHeld, "laptop tried to reconnect: it stays asleep until you wake it, in a terminal or DevRex") {
		t.Errorf("decisions: %+v", h.decisions())
	}
	// Someone at a terminal wakes it with a key; the held command goes on with the wake.
	wakeByKey(t, h.mustSSH(signer))
	eventually(t, "the wake", func() bool { return h.status().Wake != nil })
	never(t, "a byte on a channel without a terminal before the devbox sends one", func() bool { return out.String()+errOut.String() != "" })
	if h.vm.sshd.Connections() != 0 {
		t.Fatalf("before sshd answers: %d connections to it", h.vm.sshd.Connections())
	}
	h.vm.sshd.Up.Store(true)
	var exit *ssh.ExitError
	if err := session.Wait(); !errors.As(err, &exit) || exit.ExitStatus() != 4 {
		t.Fatalf("exit: %v", err)
	}
	if out.String() != "sent before the devbox was there" {
		t.Errorf("stdout: %q", out.String())
	}
	if errOut.String() != "" {
		t.Errorf("stderr: %q", errOut.String())
	}
	if got := kinds(h.incus.StateChanges()); len(got) != 1 || got[0] != "start stateful=true" {
		t.Errorf("state changes: %v", got)
	}
	// The command, and the terminal that woke the devbox: the two are relayed side by side, and
	// the command may end before the terminal's session reaches the VM.
	eventually(t, "the terminal's session to reach the devbox too", func() bool { return len(h.vm.sshd.Sessions()) == 2 })
	if sessions := h.vm.sshd.Sessions(); !slices.ContainsFunc(sessions, func(s sshd.Session) bool { return s.Env["DEVBOX_TEST"] != "" }) {
		t.Errorf("what reached the devbox: %+v", sessions)
	}

	// A second session on the same connection goes straight through, with nothing added.
	if stdout, stderr, status := run(t, client, "printf out; printf err >&2; exit 3"); stdout != "out" || stderr != "err" || status != 3 {
		t.Errorf("an awake VM: stdout %q, stderr %q, exit %d", stdout, stderr, status)
	}
}

// ARCHITECTURE.md § The gateway's SSH server and § Outside programs: a program over SSH opens a connection with exec channels that have no
// terminal, and retries a slow one. They are held until Rex answers in the VM and then all go
// at one moment; a terminal on the same wake does not wait for Rex; a channel after that
// moment does not wait at all.
func TestTheRexAppsChannelsAreHeldUntilRexAnswersAndReleasedTogether(t *testing.T) {
	h := start(t, stoppedVM(true), withTimings(func(t *gateway.Timings) { t.RexTimeout = 20 * time.Second }))
	var rexUp atomic.Bool
	var mu sync.Mutex
	var dialed []time.Time
	h.program("rex", func(args []string) (string, uint32) {
		if args[0] == "server" {
			if rexUp.Load() {
				return "", 0
			}
			return "", 1
		}
		mu.Lock()
		dialed = append(dialed, time.Now())
		mu.Unlock()
		return "from rex\n", 0
	})
	dials := func() int {
		mu.Lock()
		defer mu.Unlock()
		return len(dialed)
	}
	signer := h.pair()
	type result struct {
		out, errOut string
		err         error
	}
	results := make(chan result, 4)
	dial := func(client *ssh.Client) {
		session, err := client.NewSession()
		if err != nil {
			results <- result{err: err}
			return
		}
		defer session.Close()
		var out, errOut bytes.Buffer
		session.Stdout, session.Stderr = &out, &errOut
		err = session.Run("rex __internal dial-stdio")
		results <- result{out.String(), errOut.String(), err}
	}
	for range 2 { // a retried connection, two channels on each
		client := h.mustSSH(signer)
		go dial(client)
		go dial(client)
	}
	// A program over SSH reconnecting does not wake the devbox: its channels are held, without a byte.
	never(t, "a program's reconnect to wake the devbox", func() bool { return h.status().Wake != nil })

	// A terminal wakes it with a key, and goes as soon as the VM's SSH server answers.
	_, screen, typed := wakeByKey(t, h.mustSSH(signer))
	eventually(t, "the wake to wait for Rex", func() bool {
		w := h.status().Wake
		return w != nil && w.Current != nil && *w.Current == gateway.StepRex
	})
	eventually(t, "the terminal's shell during the wait for Rex", func() bool { return strings.Contains(screen.String(), "Welcome to the fake VM") })
	_, _ = io.WriteString(typed, "exit\n")
	never(t, "a held channel to reach the devbox before Rex answers", func() bool { return dials() > 0 })

	rexUp.Store(true)
	for range 4 {
		r := <-results
		if r.err != nil || r.out != "from rex\n" || r.errOut != "" {
			t.Errorf("a held channel: stdout %q, stderr %q, %v", r.out, r.errOut, r.err)
		}
	}
	mu.Lock()
	first, last := slices.MinFunc(dialed, time.Time.Compare), slices.MaxFunc(dialed, time.Time.Compare)
	mu.Unlock()
	if spread := last.Sub(first); spread > 250*time.Millisecond {
		t.Errorf("the held channels went %s apart, not together", spread)
	}

	// After the moment, nothing waits.
	go dial(h.mustSSH(signer))
	select {
	case r := <-results:
		if r.err != nil || r.out != "from rex\n" {
			t.Errorf("a channel after the release: %q, %v", r.out, r.err)
		}
	case <-time.After(2 * time.Second):
		t.Error("a channel after the release waited")
	}
}

func TestATerminalIsShownTheWakeAndThenTheShell(t *testing.T) {
	h := start(t, stoppedVM(true))
	client := h.mustSSH(h.pair())
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	defer session.Close()
	var screen syncBuffer
	session.Stdout = &screen
	stdin, _ := session.StdinPipe()
	_ = session.Setenv("LANG", "en_US.UTF-8")
	if err := session.RequestPty("xterm-256color", 40, 120, ssh.TerminalModes{}); err != nil {
		t.Fatal(err)
	}
	if err := session.Shell(); err != nil {
		t.Fatal(err)
	}
	// It is told the devbox sleeps, and nothing wakes it until a key is pressed.
	eventually(t, "the gateway to say the devbox is asleep", func() bool { return screen.String() == asleepSaid })
	never(t, "a terminal to wake the devbox before a key", func() bool { return h.status().Wake != nil })
	fmt.Fprint(stdin, "\r")
	eventually(t, "the shell of the devbox", func() bool { return strings.Contains(screen.String(), "Welcome to the fake VM") })
	text := strings.TrimPrefix(screen.String(), asleepSaid)
	before, _, _ := strings.Cut(text, "Welcome to the fake VM")
	// The SSH step has a line of its own only when it took half a second or more
	// (TestAStepUnderHalfASecondHasNoLineOfItsOwn), so none is asked for here.
	if !strings.HasPrefix(before, "devbox is asleep — waking it up (about ") || !strings.Contains(before, "\x1b[38;5;114m✓\x1b[0m Devbox ") ||
		!regexp.MustCompile(`  Ready in \d+s \([^)]*memory restored \d+s\)\.\r\n\r\n$`).MatchString(before) {
		t.Errorf("the screen before the shell:\n%q", before)
	}
	fmt.Fprintln(stdin, "echo typed after the wake")
	eventually(t, "what was typed to arrive", func() bool { return strings.Contains(screen.String(), "typed after the wake") })
	fmt.Fprintln(stdin, "exit")
	if err := session.Wait(); err != nil {
		t.Errorf("the end of the shell: %v", err)
	}
	if sessions := h.vm.sshd.Sessions(); len(sessions) != 1 || sessions[0].Term != "xterm-256color" || sessions[0].Cols != 120 || sessions[0].Env["LANG"] != "en_US.UTF-8" {
		t.Errorf("the pty that reached the devbox: %+v", sessions)
	}

	// Awake: the same again shows the shell and not one byte of the gateway's.
	session, _ = client.NewSession()
	defer session.Close()
	var awake syncBuffer
	session.Stdout = &awake
	stdin, _ = session.StdinPipe()
	_ = session.RequestPty("xterm-256color", 40, 120, ssh.TerminalModes{})
	_ = session.Shell()
	fmt.Fprintln(stdin, "exit")
	_ = session.Wait()
	if awake.String() != "Welcome to the fake VM\n" {
		t.Errorf("an awake devbox's screen: %q", awake.String())
	}
}

func TestAVMThatDoesNotAnswerIsSaidSoWithExit255(t *testing.T) {
	h := start(t, withConfig("[ssh]\nwake_timeout = \"300ms\""))
	h.vm.sshd.Up.Store(false)
	client := h.mustSSH(h.pair())
	stdout, stderr, status := run(t, client, "echo never")
	// Without a terminal, the reason is in the log, not on the channel.
	if stdout != "" || status != 255 || stderr != "" {
		t.Errorf("stdout %q, stderr %q, exit %d", stdout, stderr, status)
	}
}

func TestAVMThatRefusesTheGatewayOrChangedItsKeyIsAHealthProblem(t *testing.T) {
	h := start(t)
	signer := h.pair()
	problems := func() []string { return h.health().Problems }
	if stdout, _, status := run(t, h.mustSSH(signer), "echo fine"); stdout != "fine\n" || status != 0 || len(problems()) != 0 {
		t.Fatalf("to begin with: %q, exit %d, problems %v", stdout, status, problems())
	}

	// The VM no longer has the gateway's key.
	upstream, _ := os.ReadFile(h.sshFile("upstream_ed25519_key.pub"))
	h.vm.sshd.Forget()
	_, stderr, status := run(t, h.mustSSH(signer), "echo no")
	if status != 255 || stderr != "" || !strings.Contains(h.logs.String(), "the devbox rejected the gateway's SSH key; run `devbox up` on the server") {
		t.Errorf("stderr %q, exit %d", stderr, status)
	}
	if got := problems(); len(got) != 1 || got[0] != "the VM rejected the gateway's SSH key" {
		t.Errorf("health: %v", got)
	}
	// Put back: the next connection works and the problem is gone.
	h.vm.sshd.Authorize(string(upstream))
	if stdout, _, _ := run(t, h.mustSSH(signer), "echo back"); stdout != "back\n" || len(problems()) != 0 {
		t.Errorf("after the key is back: %q, problems %v", stdout, problems())
	}

	// The VM answers with another host key than the one `devbox up` recorded.
	h.vm.sshd.NewHostKey()
	_, stderr, status = run(t, h.mustSSH(signer), "echo no")
	if status != 255 || stderr != "" || !strings.Contains(h.logs.String(), "the devbox's SSH host key is not the one `devbox up` recorded") {
		t.Errorf("stderr %q, exit %d", stderr, status)
	}
	if got := problems(); len(got) != 1 || got[0] != "the VM's SSH host key changed" {
		t.Errorf("health: %v", got)
	}
	if h.vm.sshd.Sessions()[len(h.vm.sshd.Sessions())-1].Command == "echo no" {
		t.Error("a session reached a devbox whose host key is not the recorded one")
	}
}

func TestForwardsAndTheAgentGoThroughTheRelay(t *testing.T) {
	h := start(t)
	signer := h.pair()
	client := h.mustSSH(signer)

	// A server only the VM can reach (ssh -L, -D): the client asks the VM to connect to it.
	echo, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer echo.Close()
	go func() {
		for {
			conn, err := echo.Accept()
			if err != nil {
				return
			}
			go func() { _, _ = io.Copy(conn, conn); _ = conn.Close() }()
		}
	}()
	local, err := client.Dial("tcp", echo.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	fmt.Fprint(local, "through the devbox")
	reply := make([]byte, len("through the devbox"))
	if _, err := io.ReadFull(local, reply); err != nil || string(reply) != "through the devbox" {
		t.Errorf("direct-tcpip: %q, %v", reply, err)
	}
	_ = local.Close()
	// What the VM cannot connect to is refused with its reason.
	closed, _ := net.Listen("tcp", "127.0.0.1:0")
	gone := closed.Addr().String()
	_ = closed.Close()
	if _, err := client.Dial("tcp", gone); err == nil || !strings.Contains(err.Error(), "refused") {
		t.Errorf("a port nothing listens on: %v", err)
	}

	// A port on the VM that leads back to the client (ssh -R).
	remote, err := client.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	go func() {
		conn, err := remote.Accept()
		if err != nil {
			return
		}
		fmt.Fprint(conn, "from the client's side")
		_ = conn.Close()
	}()
	visitor, err := net.Dial("tcp", remote.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	if got, _ := io.ReadAll(visitor); string(got) != "from the client's side" {
		t.Errorf("forwarded-tcpip: %q", got)
	}
	_ = remote.Close()

	// The client's agent, used from inside the VM.
	keyring := agent.NewKeyring()
	_, private, _ := ed25519.GenerateKey(rand.Reader)
	if err := keyring.Add(agent.AddedKey{PrivateKey: private, Comment: "a key in the client's agent"}); err != nil {
		t.Fatal(err)
	}
	if err := agent.ForwardToAgent(client, keyring); err != nil {
		t.Fatal(err)
	}
	session, _ := client.NewSession()
	defer session.Close()
	if err := agent.RequestAgentForwarding(session); err != nil {
		t.Fatal(err)
	}
	listed, err := session.Output("devbox-test-agent-keys")
	if err != nil || !strings.HasSuffix(string(listed), " a key in the client's agent\n") {
		t.Errorf("the agent from the devbox: %q, %v", listed, err)
	}

	// X11 is not relayed.
	session, _ = client.NewSession()
	defer session.Close()
	if ok, _ := session.SendRequest("x11-req", true, nil); ok {
		t.Error("an X11 request was accepted")
	}
}

// ARCHITECTURE.md § Gateway: typing in a terminal is activity; a program's channels (commands without a
// terminal) are not, so an app left open does not keep the VM awake. Logging in is not either:
// the app logs in whenever it is opened.
func TestATerminalIsActivityAndTheRexAppIsNotAndSleepEndsBoth(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	client := h.mustSSH(h.pair())
	h.clock.Advance(10 * time.Minute)
	idleFor := func(d time.Duration) func() bool {
		return func() bool {
			idle := h.status().Idle
			return idle != nil && idle.GatewayIdleMs >= int(d.Milliseconds())
		}
	}
	eventually(t, "ten idle minutes", idleFor(10*time.Minute))

	// A command without a terminal, as a program over SSH runs, sending plenty.
	if stdout, _, _ := run(t, client, "cat >/dev/null; echo done"); stdout != "done\n" {
		t.Fatal(stdout)
	}
	app, _ := client.NewSession()
	defer app.Close()
	appIn, _ := app.StdinPipe()
	if err := app.Start("cat >/dev/null"); err != nil {
		t.Fatal(err)
	}
	_, _ = appIn.Write(bytes.Repeat([]byte("x"), 6000))
	never(t, "a program's traffic counted as activity", func() bool { return !idleFor(10 * time.Minute)() })

	// A terminal: one keystroke is activity.
	terminal, _ := client.NewSession()
	defer terminal.Close()
	if err := terminal.RequestPty("xterm-256color", 24, 80, ssh.TerminalModes{}); err != nil {
		t.Fatal(err)
	}
	typed, _ := terminal.StdinPipe()
	terminal.Stdout = io.Discard
	if err := terminal.Shell(); err != nil {
		t.Fatal(err)
	}
	_, _ = typed.Write([]byte("l"))
	eventually(t, "the keystroke to count", func() bool {
		idle := h.status().Idle
		return idle != nil && idle.GatewayIdleMs < int(time.Minute.Milliseconds()) &&
			idle.LastActivity != nil && idle.LastActivity.Kind == gateway.ActivitySSHVM
	})
	if cause := h.status().Idle.LastActivity; cause == nil || cause.Kind != gateway.ActivitySSHVM || !strings.HasPrefix(cause.Detail, "typing in a terminal of the devbox (") {
		t.Errorf("the countdown's cause: %+v", cause)
	}
	if !strings.Contains(h.logs.String(), "idle countdown restarted: typing in a terminal of the devbox") {
		t.Errorf("the journal does not say why the countdown restarted")
	}

	// Putting the VM to sleep ends the connection.
	gone := make(chan error, 1)
	go func() { gone <- client.Wait() }()
	h.gw.Sleep("test", false)
	select {
	case <-gone:
	case <-time.After(5 * time.Second):
		t.Error("the SSH connection survived the devbox going to sleep")
	}
}

// The files that decide who gets in are trusted only while nobody else can change or read them.
func TestSSHFailsClosedWhenItsFilesAreNotPrivate(t *testing.T) {
	h := start(t)
	signer := h.pair()
	_ = h.mustSSH(signer).Close()

	// Anybody could add a key to a file others may write: nobody gets in from it.
	if err := os.Chmod(h.authorizedKeys(), 0o666); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the warning", func() bool {
		return strings.Contains(h.logs.String(), h.authorizedKeys()+" is writable by others (mode 0666): no key is accepted until it is chmod 640")
	})
	if _, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, signer)); err == nil {
		t.Fatal("a key from a file anybody can write was accepted")
	}
	if err := os.Chmod(h.authorizedKeys(), 0o640); err != nil {
		t.Fatal(err)
	}
	_ = h.mustSSH(signer).Close()

	// A private key that became readable is made private again when the gateway starts.
	h.shutdown()
	for _, name := range []string{"host_ed25519_key", "upstream_ed25519_key"} {
		if err := os.Chmod(h.sshFile(name), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	h.run(sysClock(), testTimings())
	eventually(t, "the private keys to be private again", func() bool {
		for _, name := range []string{"host_ed25519_key", "upstream_ed25519_key"} {
			if info, _ := os.Stat(h.sshFile(name)); info.Mode().Perm() != 0o600 {
				return false
			}
		}
		return true
	})
}

func TestWeakKeysAreNotAcceptedEvenWhenListed(t *testing.T) {
	h := start(t)
	rsaSigner := func(bits int) (ssh.Signer, string) {
		private, err := rsa.GenerateKey(rand.Reader, bits)
		if err != nil {
			t.Fatal(err)
		}
		signer, err := ssh.NewSignerFromKey(private)
		if err != nil {
			t.Fatal(err)
		}
		return signer, strings.TrimSpace(string(ssh.MarshalAuthorizedKey(signer.PublicKey())))
	}
	weak, weakLine := rsaSigner(2048)
	strong, strongLine := rsaSigner(3072)
	ecdsaPrivate, _ := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	curve, _ := ssh.NewSignerFromKey(ecdsaPrivate)
	h.authorize(weakLine+" old-laptop", strongLine+" server", strings.TrimSpace(string(ssh.MarshalAuthorizedKey(curve.PublicKey())))+" phone")
	eventually(t, "the warning about the short key", func() bool {
		return strings.Contains(h.logs.String(), "line 1 is a ssh-rsa key, which is too weak or not supported: the key is refused")
	})
	_ = h.mustSSH(strong).Close()
	_ = h.mustSSH(curve).Close()
	if _, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, weak)); err == nil {
		t.Error("a 2048-bit RSA key was accepted")
	}
	// Each login and each refusal is in the log, with where it came from and which key it was.
	eventually(t, "the logins and the refusal in the log", func() bool {
		logs := h.logs.String()
		return strings.Contains(logs, `msg="ssh: logged in" from=127.0.0.1 key=`+ssh.FingerprintSHA256(strong.PublicKey())+" name=server") &&
			strings.Contains(logs, `msg="ssh: a connection did not log in" from=127.0.0.1`)
	})
}

func TestConnectionsThatHaveNotLoggedInAreBounded(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) { t.SSHPending = 2 }))
	signer := h.pair()
	_ = h.mustSSH(signer).Close()
	// The client knows a moment before the gateway counts it as logged in.
	eventually(t, "the login", func() bool { return strings.Contains(h.logs.String(), `msg="ssh: logged in"`) })
	// Two connections that say nothing hold the two places there are.
	var idle []net.Conn
	for range 2 {
		conn, err := net.Dial("tcp", h.sshAddr)
		if err != nil {
			t.Fatal(err)
		}
		banner := make([]byte, 16)
		if _, err := io.ReadFull(conn, banner); err != nil {
			t.Fatal(err)
		}
		idle = append(idle, conn)
	}
	if _, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, signer)); err == nil {
		t.Error("a third connection was let in while two were logging in")
	}
	// They do not hold them for long, and when they go there is room again.
	for _, conn := range idle {
		_ = conn.Close()
	}
	_ = h.mustSSH(signer).Close()
}

func TestASignalReachesTheCommandInTheVM(t *testing.T) {
	h := start(t)
	client := h.mustSSH(h.pair())
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	defer session.Close()
	var out syncBuffer
	session.Stdout = &out
	if err := session.Start("echo started; exec sleep 60"); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the command to run", func() bool { return out.String() == "started\n" })
	if err := session.Signal(ssh.SIGTERM); err != nil {
		t.Fatal(err)
	}
	ended := make(chan error, 1)
	go func() { ended <- session.Wait() }()
	select {
	case err := <-ended:
		var exit *ssh.ExitError
		if !errors.As(err, &exit) || exit.ExitStatus() == 0 {
			t.Errorf("a command that was signalled ended with %v", err)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("the signal did not reach the command")
	}
}

func TestAKeyThatWasJustAddedLogsInAtOnce(t *testing.T) {
	h := start(t)
	// Not at the gateway's next look at the file: whoever adds a key tries it at once.
	for range 5 {
		signer := h.pair()
		client, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, signer))
		if err != nil {
			t.Fatalf("the first connection with a new key: %v", err)
		}
		_ = client.Close()
	}
}

// hostKeyLine is the gateway's SSH host key as a client pins it: type and key, no comment.
func (h *harness) hostKeyLine() string {
	h.t.Helper()
	data, err := os.ReadFile(h.sshFile("host_ed25519_key.pub"))
	if err != nil {
		h.t.Fatal(err)
	}
	fields := strings.Fields(string(data))
	return fields[0] + " " + fields[1]
}

// asleepSaid is what a terminal that logs in to the sleeping devbox is told.
const asleepSaid = "devbox is asleep. Press Enter to wake it, or close this.\r\n"

// wakeByKey opens a terminal on client while the devbox sleeps, waits until the gateway says it
// is asleep, and presses Enter, which wakes it. It returns the session, its screen and its input.
func wakeByKey(t testing.TB, client *ssh.Client) (*ssh.Session, *syncBuffer, io.Writer) {
	t.Helper()
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = session.Close() })
	screen := &syncBuffer{}
	session.Stdout = screen
	stdin, _ := session.StdinPipe()
	if err := session.RequestPty("xterm-256color", 40, 120, ssh.TerminalModes{}); err != nil {
		t.Fatal(err)
	}
	if err := session.Shell(); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the gateway to say the devbox is asleep", func() bool { return strings.HasPrefix(screen.String(), asleepSaid) })
	_, _ = io.WriteString(stdin, "\r")
	return session, screen, stdin
}

// A restored VM's SSH server can take 24 s to answer after the VM started, which a fixed second
// would call "about 1s". The wait for SSH is measured like the other steps, recorded with each
// wake, and estimated from the last ones.
func TestATerminalsEstimateIsMeasuredFromPastWakesSSHIncluded(t *testing.T) {
	history := `[{"kind":"restore","at":1,"total":40000,"phases":{"start":10000,"rex":200,"code":10,"sync":2200,"ssh":24000}}]`
	h := start(t, stoppedVM(true), withHistory(history))
	_, screen, _ := wakeByKey(t, h.mustSSH(h.pair()))
	eventually(t, "the wake's first line", func() bool { return strings.Contains(screen.String(), "waking it up (about ") })
	if !strings.Contains(screen.String(), "waking it up (about 34s)") {
		t.Errorf("the estimate:\n%q", screen.String())
	}
	if got := h.status().Typical.Restore.Phases.SSH; got != 24000 {
		t.Errorf("the typical SSH wait: %d ms", got)
	}
	// The wake it made records how long its SSH took.
	h.wakeDone()
	eventually(t, "the wake recorded with its SSH", func() bool {
		var records []struct {
			Phases map[string]int `json:"phases"`
		}
		data, err := os.ReadFile(filepath.Join(h.stateDir, "history.json"))
		if err != nil || json.Unmarshal(data, &records) != nil || len(records) < 2 {
			return false
		}
		return records[len(records)-1].Phases["ssh"] > 0
	})
}

// The VM's SSH can answer while the start phase, which sets the VM's clock over that SSH, has
// not ended. Handed over then, the session would run the VM's login banner into a VM line still
// drawn as under way ("* VM 41.7s - a few more seconds"). Held at the clock, the bytes the client
// gets end with "Ready in …\r\n" before the first byte from the VM.
func TestTheWakeOnATerminalEndsWithItsReadyLineBeforeTheVMsFirstByte(t *testing.T) {
	h := start(t, stoppedVM(true))
	reached, release := h.logs.holdAt("Set the devbox's clock")
	defer release()
	client := h.mustSSH(h.pair())
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	defer session.Close()
	var screen syncBuffer
	session.Stdout = &screen
	stdin, _ := session.StdinPipe()
	_ = session.Setenv("LANG", "en_US.UTF-8")
	if err := session.RequestPty("xterm-256color", 40, 120, ssh.TerminalModes{}); err != nil {
		t.Fatal(err)
	}
	if err := session.Shell(); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the gateway to say the devbox is asleep", func() bool { return screen.String() == asleepSaid })
	fmt.Fprint(stdin, "\r")
	<-reached // the VM's SSH answers; its start phase has not ended
	eventually(t, "the shell of the devbox", func() bool { return strings.Contains(screen.String(), "Welcome to the fake VM") })
	before, _, _ := strings.Cut(strings.TrimPrefix(screen.String(), asleepSaid), "Welcome to the fake VM")
	if !regexp.MustCompile(`  Ready in \d+s \([^)]*\)\.\r\n\r\n$`).MatchString(before) || strings.Contains(before, "a few more seconds\x1b[K\x1b[0m\r\n  Ready") {
		t.Errorf("the screen before the shell:\n%q", before)
	}
	if !strings.Contains(before, "\x1b[38;5;114m✓\x1b[0m Devbox ") {
		t.Errorf("the devbox line did not end as done:\n%q", before)
	}
	release()
	fmt.Fprintln(stdin, "exit")
	_ = session.Wait()
}
