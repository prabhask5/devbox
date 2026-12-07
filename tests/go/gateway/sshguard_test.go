package gateway_test

import (
	"crypto/ed25519"
	"crypto/rand"
	"io"
	"net"
	"strings"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/gateway"
)

// ARCHITECTURE.md § The gateway's SSH server: the SSH port faces the internet. An address whose connections keep failing to
// log in is banned for a while, even with a good key; what it did is logged and counted; a
// login from it before the ban forgives what it got wrong.
func TestAnAddressThatKeepsFailingIsBannedForAWhile(t *testing.T) {
	h := start(t, withFakeClock())
	owner := h.pair()
	_, private, _ := ed25519.GenerateKey(rand.Reader)
	stranger, _ := ssh.NewSignerFromKey(private)
	fail := func(times int) {
		t.Helper()
		for range times {
			h.clock.Advance(7 * time.Second)                                                             // under the limit of connections a minute
			if client, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, stranger)); err == nil { // once
				_ = client.Close()
				t.Fatal("a key that is not paired got in")
			}
		}
	}

	// Four failures, then the owner: forgiven.
	fail(4)
	_ = h.mustSSH(owner).Close()
	fail(4)
	_ = h.mustSSH(owner).Close()
	if stats := h.status().SSH; stats == nil || stats.Failures != 8 || stats.Bans != 0 || stats.Banned != 0 {
		t.Fatalf("after eight failures with logins between: %+v", stats)
	}

	// Five in a row: banned, the owner's key too.
	fail(5)
	if client, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, owner)); err == nil {
		_ = client.Close()
		t.Fatal("a banned address got in")
	}
	if !strings.Contains(h.logs.String(), `msg="ssh: banned an address" from=127.0.0.1 for=15m0s`) {
		t.Errorf("the ban is not in the log:\n%s", h.logs.String())
	}
	if stats := h.status().SSH; stats.Failures != 13 || stats.Bans != 1 || stats.Banned != 1 {
		t.Errorf("while banned: %+v", stats)
	}
	if got := kinds(h.incus.StateChanges()); len(got) != 0 {
		t.Errorf("a refused connection changed the VM: %v", got)
	}

	// Fifteen minutes later it may try again.
	h.clock.Advance(15 * time.Minute)
	_ = h.mustSSH(owner).Close()
	if stats := h.status().SSH; stats.Banned != 0 || stats.Bans != 1 {
		t.Errorf("after the ban: %+v", stats)
	}
	// A day later the counts are gone.
	h.clock.Advance(24 * time.Hour)
	if stats := h.status().SSH; stats.Failures != 0 || stats.Bans != 0 {
		t.Errorf("a day later: %+v", stats)
	}
}

// A connection that only looks at the host key and hangs up offers nothing to log in with:
// ssh-keyscan, `devbox doctor`, an app checking the host before it trusts it. However many of
// them come from an address, it is not banned for them; the owner's key still gets in.
func TestLookingAtTheHostKeyIsNeverHeldAgainstAnAddress(t *testing.T) {
	h := start(t, withFakeClock())
	owner := h.pair()
	for range 12 {
		h.clock.Advance(7 * time.Second) // under the limit of connections a minute
		conn, err := net.Dial("tcp", h.sshAddr)
		if err != nil {
			t.Fatal(err)
		}
		seen := make(chan struct{})
		config := &ssh.ClientConfig{
			User: vmUser,
			HostKeyCallback: func(string, net.Addr, ssh.PublicKey) error {
				close(seen)
				return io.EOF // hang up with the key, as ssh-keyscan does
			},
		}
		_, _, _, _ = ssh.NewClientConn(conn, h.sshAddr, config)
		_ = conn.Close()
		<-seen
	}
	_ = h.mustSSH(owner).Close()
	if strings.Contains(h.logs.String(), "ssh: banned an address") {
		t.Errorf("looking at the host key got an address banned:\n%s", h.logs.String())
	}
	if stats := h.status().SSH; stats == nil || stats.Failures != 0 || stats.Bans != 0 {
		t.Errorf("looking at the host key was counted: %+v", stats)
	}
}

// A connection has seconds to finish its key exchange, and seconds between attempts to log in
// after it: nobody holds a place by going quiet.
func TestAConnectionThatGoesQuietBeforeLoggingInIsClosed(t *testing.T) {
	h := start(t, withTimings(func(t *gateway.Timings) {
		t.SSHHandshake, t.SSHAuthIdle = 300*time.Millisecond, 600*time.Millisecond
	}))
	closedWithin := func(conn net.Conn, limit time.Duration) time.Duration {
		t.Helper()
		began := time.Now()
		_ = conn.SetReadDeadline(time.Now().Add(5 * time.Second))
		_, err := io.Copy(io.Discard, conn)
		took := time.Since(began)
		if err != nil || took > limit {
			t.Fatalf("closed after %s (%v)", took, err)
		}
		return took
	}

	// Says its version and nothing else.
	conn, err := net.Dial("tcp", h.sshAddr)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	_, _ = io.WriteString(conn, "SSH-2.0-quiet\r\n")
	closedWithin(conn, 2*time.Second)

	// Finishes the key exchange and then asks for nothing: the client's handshake hangs on a
	// callback that never returns until the server gives up.
	raw, err := net.Dial("tcp", h.sshAddr)
	if err != nil {
		t.Fatal(err)
	}
	defer raw.Close()
	done := make(chan error, 1)
	go func() {
		config := &ssh.ClientConfig{
			User:            vmUser,
			HostKeyCallback: ssh.InsecureIgnoreHostKey(),
			Auth: []ssh.AuthMethod{ssh.PasswordCallback(func() (string, error) {
				time.Sleep(3 * time.Second)
				return "", io.EOF
			})},
		}
		_, _, _, err := ssh.NewClientConn(raw, h.sshAddr, config)
		done <- err
	}()
	select {
	case err := <-done:
		if err == nil {
			t.Fatal("a connection without a key logged in")
		}
	case <-time.After(5 * time.Second):
		t.Fatal("a connection that went quiet after the key exchange was kept")
	}
}

// Only so many connections may be logged in at once.
func TestLoggedInConnectionsAreCapped(t *testing.T) {
	h := start(t)
	signer := h.pair()
	var open []*ssh.Client
	defer func() {
		for _, client := range open {
			_ = client.Close()
		}
	}()
	for range 32 {
		open = append(open, h.mustSSH(signer))
	}
	if client, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, signer)); err == nil {
		// The handshake succeeds; the server closes the connection right after it.
		if _, _, err := client.SendRequest("keepalive@openssh.com", true, nil); err == nil {
			t.Error("a 33rd connection was kept")
		}
		_ = client.Close()
	}
	_ = open[0].Close()
	open = open[1:]
	eventually(t, "room for one more", func() bool {
		client, err := h.ssh(vmUser, signer)
		if err != nil {
			return false
		}
		_, _, err = client.SendRequest("keepalive@openssh.com", true, nil)
		_ = client.Close()
		return err == nil
	})
}
