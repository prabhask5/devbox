package gateway_test

import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/pem"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/tests/fakes/sshd"
)

// hostOwner is the user's account on the host, whom the host shell logs in as.
const hostOwner = "owner"

// hostShell is a gateway with the host shell on, the host's sshd stood in for by a fake one, and
// the VM asleep: what `devbox up --host-shell` leaves.
type hostShell struct {
	*harness
	host *sshd.Server // the host's own sshd
}

// startHostShell starts a gateway whose config has [host_shell], and does for the host's sshd
// what `devbox up --host-shell` does: makes the gateway's key for it and lets that key in.
func startHostShell(t *testing.T, options ...option) *hostShell {
	t.Helper()
	host := sshd.Start(t, hostOwner)
	table := fmt.Sprintf("[host_shell]\nuser = %q\naddress = %q\nssh_host_key = %q", hostOwner, host.Addr(), host.HostKey())
	h := start(t, append([]option{stoppedVM(true), withConfig(table)}, options...)...)
	_, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	block, err := ssh.MarshalPrivateKey(private, "devbox-gateway host shell")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(h.sshFile("host_shell_ed25519_key"), pem.EncodeToMemory(block), 0o600); err != nil {
		t.Fatal(err)
	}
	signer, err := ssh.NewSignerFromKey(private)
	if err != nil {
		t.Fatal(err)
	}
	host.Authorize(string(ssh.MarshalAuthorizedKey(signer.PublicKey())))
	return &hostShell{harness: h, host: host}
}

// allowHost rewrites host_authorized_keys, the keys that may reach the host, as `devbox up`
// does.
func (h *harness) allowHost(lines ...string) {
	h.t.Helper()
	h.writeFile(filepath.Join(h.configDir, "host_authorized_keys"), strings.Join(lines, "\n")+"\n", 0o640)
}

// refusedAs says whether a login as user with signer is refused.
func (h *harness) refusedAs(user string, signer ssh.Signer) bool {
	h.t.Helper()
	client, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(user, signer))
	if err == nil {
		_ = client.Close()
		return false
	}
	return strings.Contains(err.Error(), "unable to authenticate")
}

// asleepStill fails the test if anything woke the VM or reached it.
func (h *hostShell) asleepStill() {
	h.t.Helper()
	time.Sleep(100 * time.Millisecond)
	if changes := h.incus.StateChanges(); len(changes) != 0 || h.status().Wake != nil {
		h.t.Errorf("the server's own shell woke the devbox: %v", changes)
	}
	if h.vm.sshd.Connections() != 0 || len(h.vm.sshd.Sessions()) != 0 {
		h.t.Error("the server's own shell reached the devbox")
	}
}

func TestTheHostShellRelaysCommandsAndTerminalsToTheHostAndNeverWakesTheVM(t *testing.T) {
	h := startHostShell(t)
	phone, phoneLine := newKey(t)
	h.allowHost(phoneLine + " phone")

	client, err := h.ssh("host", phone)
	if err != nil {
		t.Fatal(err)
	}
	// A command without a terminal: what the Rex app runs (`rex __internal dial-stdio`).
	if out, errOut, status := run(t, client, "echo on the server; echo to stderr >&2; exit 3"); out != "on the server\n" || errOut != "to stderr\n" || status != 3 {
		t.Errorf("exec on the server: %q, %q, exit %d", out, errOut, status)
	}
	// A terminal: `ssh host@devbox.example.com` from a Mac.
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	var screen syncBuffer
	session.Stdout = &screen
	stdin, _ := session.StdinPipe()
	if err := session.RequestPty("xterm-256color", 40, 100, ssh.TerminalModes{}); err != nil {
		t.Fatal(err)
	}
	if err := session.Shell(); err != nil {
		t.Fatal(err)
	}
	fmt.Fprintln(stdin, "echo typed on the server")
	eventually(t, "the server's shell to answer", func() bool { return strings.Contains(screen.String(), "typed on the server") })
	fmt.Fprintln(stdin, "exit")
	if err := session.Wait(); err != nil {
		t.Errorf("the end of the shell: %v", err)
	}
	if !strings.HasPrefix(screen.String(), "Welcome to the fake VM\n") {
		t.Errorf("the gateway added to the server's terminal: %q", screen.String())
	}
	sessions := h.host.Sessions()
	if len(sessions) != 2 || sessions[0].Kind != "exec" || sessions[1].Kind != "shell" || sessions[1].Term != "xterm-256color" || sessions[1].Cols != 100 {
		t.Errorf("what reached the server's sshd: %+v", sessions)
	}
	if status := h.status(); status.HostShell == nil || status.HostShell.Open != 1 {
		t.Errorf("/__devbox/status while a server session is open: %+v", status.HostShell)
	}
	h.asleepStill()

	// Each session is logged when it starts and when it ends, with its key and address.
	_ = client.Close()
	fingerprint := ssh.FingerprintSHA256(phone.PublicKey())
	eventually(t, "the end of the server session in the log", func() bool {
		return strings.Contains(h.logs.String(), "ssh: a session of the server's own shell ended")
	})
	for _, line := range strings.Split(h.logs.String(), "\n") {
		if strings.Contains(line, "session of the server's own shell") && (!strings.Contains(line, "key="+fingerprint) || !strings.Contains(line, "from=127.0.0.1") || !strings.Contains(line, "name=phone")) {
			t.Errorf("a server session's log line without its key, address or name: %s", line)
		}
	}
	if !strings.Contains(h.logs.String(), "ssh: a session of the server's own shell started") || !strings.Contains(h.logs.String(), "lasted=") {
		t.Errorf("the log of the server session:\n%s", h.logs.String())
	}
	eventually(t, "the session to be counted no more", func() bool { return h.status().HostShell.Open == 0 })
}

func TestOnlyAKeyOfTheHostShellReachesTheHostAndItReachesNothingElse(t *testing.T) {
	h := startHostShell(t)
	vmOnly := h.pair() // let into the VM only
	phone, phoneLine := newKey(t)
	h.allowHost(phoneLine + " phone")

	if !h.refusedAs("host", vmOnly) {
		t.Error("a key that may only reach the devbox reached the server")
	}
	if !h.refusedAs(vmUser, phone) {
		t.Error("a key of the server's own shell reached the devbox")
	}
	if !h.refusedAs("root", phone) || !h.refusedAs(hostOwner, phone) {
		t.Error("a key of the server's own shell got in as another user")
	}
	if _, err := h.ssh("host", phone); err != nil {
		t.Errorf("the server's own shell's key: %v", err)
	}
	eventually(t, "the connection to the server's sshd", func() bool { return h.host.Connections() == 1 })
	h.asleepStill()
}

func TestTheHostShellIsRefusedWhileItIsOff(t *testing.T) {
	h := start(t, stoppedVM(true))
	phone, phoneLine := newKey(t)
	h.allowHost(phoneLine + " phone")
	time.Sleep(50 * time.Millisecond) // a poll of the config directory
	if !h.refusedAs("host", phone) {
		t.Error("user host got in with the server's own shell off")
	}
	if status := h.status(); status.HostShell != nil {
		t.Errorf("/__devbox/status shows a server's own shell that is off: %+v", status.HostShell)
	}
	if changes := h.incus.StateChanges(); len(changes) != 0 {
		t.Errorf("a refused login woke the devbox: %v", changes)
	}
}

func TestTheHostShellForwardsNoPortsAndLendsNoAgent(t *testing.T) {
	h := startHostShell(t)
	phone, phoneLine := newKey(t)
	h.allowHost(phoneLine + " phone")
	client, err := h.ssh("host", phone)
	if err != nil {
		t.Fatal(err)
	}
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	if _, err := client.Dial("tcp", listener.Addr().String()); err == nil || !strings.Contains(err.Error(), "forwards no ports") {
		t.Errorf("ssh -L through the server's own shell: %v", err)
	}
	if remote, err := client.Listen("tcp", "127.0.0.1:0"); err == nil {
		_ = remote.Close()
		t.Error("ssh -R through the server's own shell was allowed")
	}
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	defer session.Close()
	if ok, err := session.SendRequest("auth-agent-req@openssh.com", true, nil); ok || err != nil {
		t.Errorf("agent forwarding to the server: %v, %v", ok, err)
	}
	// The connection still works after what was refused.
	if out, _, status := run(t, client, "echo still"); out != "still\n" || status != 0 {
		t.Errorf("after the refusals: %q, exit %d", out, status)
	}
	h.asleepStill()
}

func TestTheHostShellEndsWhenItsKeyIsRemovedOrItIsTurnedOff(t *testing.T) {
	h := startHostShell(t)
	phone, phoneLine := newKey(t)
	h.allowHost(phoneLine + " phone")
	client, err := h.ssh("host", phone)
	if err != nil {
		t.Fatal(err)
	}
	gone := make(chan error, 1)
	go func() { gone <- client.Wait() }()
	h.allowHost("# nobody")
	select {
	case <-gone:
	case <-time.After(3 * time.Second):
		t.Fatal("the server session of a removed key stayed open")
	}

	h.allowHost(phoneLine + " phone")
	client, err = h.ssh("host", phone)
	if err != nil {
		t.Fatal(err)
	}
	go func() { gone <- client.Wait() }()
	h.writeConfig("") // `devbox up --no-host-shell`: no [host_shell]
	select {
	case <-gone:
	case <-time.After(3 * time.Second):
		t.Fatal("a server session stayed open after the server's own shell was turned off")
	}
	if !h.refusedAs("host", phone) {
		t.Error("user host got in after the server's own shell was turned off")
	}
}

func TestAHostWhoseKeyChangedOrWhichRefusesTheGatewayIsNotReached(t *testing.T) {
	h := startHostShell(t)
	phone, phoneLine := newKey(t)
	h.allowHost(phoneLine + " phone")

	h.host.NewHostKey()
	client, err := h.ssh("host", phone)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := client.NewSession(); err == nil || !strings.Contains(err.Error(), "not the one `devbox up` recorded") {
		t.Errorf("a server whose SSH host key changed: %v", err)
	}
	if !strings.Contains(h.logs.String(), "ssh: no connection to the server's sshd") {
		t.Errorf("the log: %s", h.logs.String())
	}
	h.asleepStill()
}

func TestTypingInTheHostShellIsNotActivityOfTheVM(t *testing.T) {
	h := startHostShell(t, func(s *setup) { s.vmStatus = "Running" })
	phone, phoneLine := newKey(t)
	h.allowHost(phoneLine + " phone")
	client, err := h.ssh("host", phone)
	if err != nil {
		t.Fatal(err)
	}
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	defer session.Close()
	stdin, _ := session.StdinPipe()
	_ = session.RequestPty("xterm-256color", 40, 100, ssh.TerminalModes{})
	if err := session.Shell(); err != nil {
		t.Fatal(err)
	}
	idle := func() int {
		if status := h.status(); status.Idle != nil {
			return status.Idle.GatewayIdleMs
		}
		return -1
	}
	eventually(t, "the gateway to count idle time", func() bool { return idle() >= 200 })
	before := idle()
	for range 5 {
		fmt.Fprintln(stdin, "echo typing")
		time.Sleep(20 * time.Millisecond)
	}
	if after := idle(); after < before {
		t.Errorf("typing in the server's shell reset the devbox's idle time: %d ms, then %d ms", before, after)
	}
}
