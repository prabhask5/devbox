package gateway_test

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/gateway"
)

// passwordTry is one connection that wants to log in with a password, as a scanner does. The
// gateway offers only keys, so it gets no further than asking; it does not get in.
func (h *harness) passwordTry(user string) {
	h.t.Helper()
	config := &ssh.ClientConfig{User: user, Auth: []ssh.AuthMethod{ssh.Password("hunter2")}, HostKeyCallback: ssh.InsecureIgnoreHostKey(), Timeout: 5 * time.Second}
	if client, err := ssh.Dial("tcp", h.sshAddr, config); err == nil {
		_ = client.Close()
		h.t.Fatal("a password got in")
	}
}

// keyTry is one connection that offers keys, as an SSH agent does, one after another; it reports
// whether one got in, and the banner the client was sent.
func (h *harness) keyTry(user string, signers ...ssh.Signer) (bool, string) {
	h.t.Helper()
	config := h.clientConfig(user, signers[0])
	config.Auth = []ssh.AuthMethod{ssh.PublicKeys(signers...)}
	var banner strings.Builder
	config.BannerCallback = func(message string) error {
		banner.WriteString(message)
		return nil
	}
	client, err := ssh.Dial("tcp", h.sshAddr, config)
	if err == nil {
		_ = client.Close()
	}
	return err == nil, banner.String()
}

// hostShellUser is the SSH user that asks for the host instead of the VM.
const hostShellUser = "host"

// failuresAre waits until the gateway has counted n connections that did not log in: it counts
// one once it has seen it end, a moment after the client did.
func (h *harness) failuresAre(n int) {
	h.t.Helper()
	eventually(h.t, fmt.Sprintf("%d failures counted", n), func() bool { return h.status().SSH.Failures == n })
}

func stranger(t testing.TB) ssh.Signer {
	t.Helper()
	_, private, _ := ed25519.GenerateKey(rand.Reader)
	signer, err := ssh.NewSignerFromKey(private)
	if err != nil {
		t.Fatal(err)
	}
	return signer
}

// ARCHITECTURE.md § The gateway's SSH server: the SSH port faces the internet. An address that
// wants passwords is banned for a while after five connections, even with a good key; what
// it did is logged and counted; the ban ends by itself.
func TestAnAddressThatAsksForPasswordsIsBannedForAWhile(t *testing.T) {
	h := start(t, withFakeClock())
	owner := h.pair()
	for range 5 {
		h.clock.Advance(7 * time.Second) // under the limit of connections a minute
		h.passwordTry(vmUser)
	}
	h.failuresAre(5)
	if in, _ := h.keyTry(vmUser, owner); in {
		t.Fatal("a banned address got in")
	}
	if !strings.Contains(h.logs.String(), `msg="ssh: banned an address" from=127.0.0.1 for=15m0s after="5 connections that offered no key"`) {
		t.Errorf("the ban is not in the log:\n%s", h.logs.String())
	}
	stats := h.status().SSH
	if stats.Failures != 5 || stats.Bans != 1 || stats.Banned != 1 || len(stats.BannedAddresses) != 1 {
		t.Fatalf("while banned: %+v", stats)
	}
	if ban := stats.BannedAddresses[0]; ban.Address != "127.0.0.1" || ban.After != "5 connections that offered no key" || ban.House ||
		ban.Until != h.clock.Now().Add(15*time.Minute).UnixMilli() {
		t.Errorf("the ban: %+v", ban)
	}
	if got := kinds(h.incus.StateChanges()); len(got) != 0 {
		t.Errorf("a refused connection changed the devbox: %v", got)
	}

	// Fifteen minutes later it may try again.
	h.clock.Advance(15 * time.Minute)
	_ = h.mustSSH(owner).Close()
	if stats := h.status().SSH; stats.Banned != 0 || stats.Bans != 1 || len(stats.BannedAddresses) != 0 {
		t.Errorf("after the ban: %+v", stats)
	}
	// A day later the counts are gone.
	h.clock.Advance(24 * time.Hour)
	if stats := h.status().SSH; stats.Failures != 0 || stats.Bans != 0 {
		t.Errorf("a day later: %+v", stats)
	}
}

// A connection that looks at the host key and hangs up without trying to log in is a scan:
// five of them ban an address that no key logged in from. ssh-keyscan, `devbox doctor` and an
// app checking the host before it trusts it come from the house, or from where a key logged in.
func TestLookingAtTheHostKeyIsAScanUnlessAKeyLoggedInFromThere(t *testing.T) {
	look := func(h *harness, times int) {
		t.Helper()
		for range times {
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
		// The gateway counts a connection once it has seen it end.
		eventually(t, "the looks counted", func() bool {
			return h.status().SSH.Failures >= times || h.status().SSH.Banned > 0 ||
				strings.Count(h.logs.String(), "the house read the banner and left") >= times
		})
	}

	// doctor's own probe of port 22 comes from the house: a check, not a failed login of a
	// stranger.
	t.Run("from the house", func(t *testing.T) {
		h := start(t, withFakeClock(), withHouse("127.0.0.1"))
		look(h, 6)
		if stats := h.status().SSH; stats.Failures != 0 || stats.Banned != 0 {
			t.Errorf("the house's checks: %+v", stats)
		}
	})

	t.Run("from where a key logged in", func(t *testing.T) {
		h := start(t, withFakeClock())
		owner := h.pair()
		_ = h.mustSSH(owner).Close()
		look(h, 12)
		_ = h.mustSSH(owner).Close()
		if strings.Contains(h.logs.String(), "ssh: banned an address") {
			t.Errorf("looking at the host key got a trusted address banned:\n%s", h.logs.String())
		}
	})
	t.Run("from anywhere else", func(t *testing.T) {
		h := start(t, withFakeClock())
		look(h, 5)
		if stats := h.status().SSH; stats.Banned != 1 || stats.BannedAddresses[0].After != "5 connections that did not try to log in" {
			t.Errorf("five scans: %+v", stats)
		}
	})
}

// Clients offer every key of their agent, one after another: an agent with three keys the
// gateway does not know and then the paired one logs in, with nothing held against it.
func TestAnAgentThatOffersUnknownKeysFirstLogsIn(t *testing.T) {
	h := start(t, withFakeClock())
	owner := h.pair()
	for range 6 {
		h.clock.Advance(7 * time.Second)
		if in, _ := h.keyTry(vmUser, stranger(t), stranger(t), stranger(t), owner); !in {
			t.Fatal("the paired key after three unknown ones did not get in")
		}
	}
	if stats := h.status().SSH; stats.Failures != 0 || stats.Bans != 0 || stats.Banned != 0 {
		t.Errorf("a login with unknown keys first was counted: %+v", stats)
	}
}

// A device whose key is not let in retries by itself (the Rex app ten times): that is not an
// attack, and the device is told why in a banner. Only far more failures than any device
// retries ban the address.
func TestARefusedKeyIsToldWhyAndRetryingIsNotAnAttack(t *testing.T) {
	h := start(t, withFakeClock())
	device := stranger(t)
	tries := 0
	try := func(user string, signers ...ssh.Signer) string {
		t.Helper()
		h.clock.Advance(7 * time.Second) // under the limit of connections a minute
		_, banner := h.keyTry(user, signers...)
		tries++
		h.failuresAre(tries)
		return banner
	}
	eventually(t, "the SSH host's name read", func() bool {
		return strings.Contains(try(vmUser, device), "devbox.example.com")
	})
	if banner, want := try(vmUser, device), "This key may not reach dev@devbox.example.com (not a key of the devbox). On the server: devbox pair\n"; banner != want {
		t.Errorf("the banner:\n got %q\nwant %q", banner, want)
	}
	// Once a connection: the second unknown key is not told again.
	if banner := try(vmUser, device, stranger(t)); strings.Count(banner, "This key") != 1 {
		t.Errorf("two banners in one connection: %q", banner)
	}
	if banner := try(hostShellUser, device); banner != "This key may not reach host@devbox.example.com (the server's own shell is off). On the server: devbox pair\n" {
		t.Errorf("the server's own shell's banner: %q", banner)
	}
	if banner := try("root", device); !strings.Contains(banner, "(not the devbox user, which is dev@ (and host@ for the server itself))") {
		t.Errorf("another user's banner: %q", banner)
	}
	// Under a program that embeds devbox, the command named is the one its owner types.
	h.writeFile(filepath.Join(h.configDir, "ssh-host.json"), readContract(t, "ssh-host.embedded.json"), 0o644)
	if banner := try(vmUser, device); !strings.HasSuffix(banner, "On the server: moi devbox pair\n") {
		t.Errorf("the banner under an embedder: %q", banner)
	}
	// Up to twenty in ten minutes: not banned.
	for tries < 20 {
		try(vmUser, device)
	}
	if stats := h.status().SSH; stats.Banned != 0 {
		t.Fatalf("twenty refusals banned the address: %+v", stats)
	}
	try(vmUser, device)
	stats := h.status().SSH
	if stats.Banned != 1 || stats.BannedAddresses[0].After != "21 logins that failed: not a key of the devbox" {
		t.Errorf("the 21st: %+v", stats)
	}
}

// The house's own address, where the SSH host's name points, is never banned: every device in
// the house comes from it. A key that logged in in the last day keeps its address from a ban too.
func TestTheHouseAndAnAddressAKeyLoggedInFromAreNeverBanned(t *testing.T) {
	t.Run("the house", func(t *testing.T) {
		h := start(t, withFakeClock(), withHouse("127.0.0.1", "2001:db8::7"))
		for range 8 {
			h.clock.Advance(7 * time.Second)
			h.passwordTry(vmUser)
		}
		h.failuresAre(8)
		if stats := h.status().SSH; stats.Banned != 0 || stats.Failures != 8 {
			t.Errorf("the house's address: %+v", stats)
		}
		if !strings.Contains(h.logs.String(), `msg="ssh: did not ban the house's own address" from=127.0.0.1`) {
			t.Errorf("the log does not say why:\n%s", h.logs.String())
		}
	})
	t.Run("a key logged in a day ago", func(t *testing.T) {
		h := start(t, withFakeClock())
		_ = h.mustSSH(h.pair()).Close()
		h.clock.Advance(23 * time.Hour)
		for range 8 {
			h.clock.Advance(7 * time.Second)
			h.passwordTry(vmUser)
		}
		if stats := h.status().SSH; stats.Banned != 0 {
			t.Errorf("an address a key logged in from: %+v", stats)
		}
		h.failuresAre(8)
		h.clock.Advance(time.Hour)
		for range 5 {
			h.clock.Advance(7 * time.Second)
			h.passwordTry(vmUser)
		}
		h.failuresAre(13)
		if stats := h.status().SSH; stats.Banned != 1 {
			t.Errorf("a day and more later: %+v", stats)
		}
	})
}

// probe asks the gateway whether it would let key in, as `devbox pair` and `doctor` do: the
// address offers a key that is let in, without logging in.
func (h *harness) probe(key ssh.PublicKey) {
	h.t.Helper()
	data, err := os.ReadFile(h.sshFile("host_ed25519_key.pub"))
	if err != nil {
		h.t.Fatal(err)
	}
	hostKey, _, _, _, _ := ssh.ParseAuthorizedKey(data)
	eventually(h.t, "the key let in", func() bool {
		accepted, err := gateway.ProbeKey(context.Background(), h.sshAddr, hostKey, key, vmUser, 5*time.Second)
		return err == nil && accepted
	})
}

// banFrom has this address banned: five connections that ask for a password.
func (h *harness) banFrom() {
	h.t.Helper()
	for range 5 {
		h.clock.Advance(7 * time.Second)
		h.passwordTry(vmUser)
	}
	eventually(h.t, "the ban", func() bool { return h.status().SSH.Banned == 1 })
}

// A ban goes to the user's phone only when the address could be theirs; with the port open to
// the internet, scanners are banned several times a day, and a push that is almost always a
// stranger teaches the user to ignore pushes. A stranger's is counted.
func TestAStrangersBanIsCountedAndNotPushed(t *testing.T) {
	n := newNtfy(t)
	h := start(t, withFakeClock(), withNtfy(n), withHouse("192.0.2.1"))
	h.banFrom()
	stats := h.status().SSH
	if stats.Bans != 1 || stats.YoursBans != 0 || len(stats.BannedAddresses) != 1 || stats.BannedAddresses[0].Yours {
		t.Errorf("a stranger's ban: %+v", stats)
	}
	h.clock.Advance(time.Second)
	time.Sleep(100 * time.Millisecond) // a push would have gone by now
	if got := n.got(); len(got) != 0 {
		t.Errorf("a stranger's ban was pushed: %v", got)
	}
	if !strings.Contains(h.logs.String(), `msg="ssh: banned an address" from=127.0.0.1 for=15m0s after="5 connections that offered no key" yours=false`) {
		t.Errorf("the log:\n%s", h.logs.String())
	}
}

// An address that offered a key that is let in could be the user's (a Mac whose agent is not
// loaded, say): its ban is pushed, with the command as the user types it, read from
// ssh-host.json. `devbox ssh unban` writes ssh-unban.json; the gateway lifts the ban at its next
// look at the config files. A ban that came after the request stands. The phone is told once a
// day for the address.
func TestABanOfAnAddressThatCouldBeYoursIsPushedAndLiftedWhenAsked(t *testing.T) {
	n := newNtfy(t)
	h := start(t, withFakeClock(), withNtfy(n), withHouse("192.0.2.1"))
	h.writeFile(filepath.Join(h.configDir, "ssh-host.json"), readContract(t, "ssh-host.embedded.json"), 0o644)
	h.probe(h.pair().PublicKey())
	h.banFrom()
	eventually(t, "the push", func() bool { return len(n.got()) == 1 })
	if got := n.got()[0]; !strings.Contains(got, "Title: SSH: banned 127.0.0.1") ||
		!strings.Contains(got, "after 5 connections that offered no key. A key that is let in came from it before. If it is yours, on the server: moi devbox ssh unban 127.0.0.1") {
		t.Errorf("the push: %s", got)
	}
	// Its end in the host's time with the zone, as everywhere a person reads.
	if !regexp.MustCompile(`may not connect until \d\d:\d\d EST, after`).MatchString(n.got()[0]) {
		t.Errorf("the ban's end is not local with its zone: %s", n.got()[0])
	}
	if strings.Contains(n.got()[0], ": devbox ssh") {
		t.Errorf("a bare devbox command under moi: %s", n.got()[0])
	}
	if stats := h.status().SSH; stats.YoursBans != 1 || !stats.BannedAddresses[0].Yours {
		t.Errorf("the ban: %+v", stats)
	}
	unban := func(at time.Time) {
		h.writeFile(filepath.Join(h.configDir, "ssh-unban.json"), fmt.Sprintf(`{"v":1,"unban":[{"address":"127.0.0.1","at":%d}]}`, at.UnixMilli()), 0o644)
	}
	unban(h.clock.Now())
	eventually(t, "the ban lifted", func() bool { return h.status().SSH.Banned == 0 })
	if !strings.Contains(h.logs.String(), `msg="ssh: lifted a ban" from=127.0.0.1`) {
		t.Errorf("the log:\n%s", h.logs.String())
	}
	// Banned again: an older request does not lift it, and the phone is not told twice a day.
	asked := h.clock.Now()
	h.banFrom()
	unban(asked)
	h.clock.Advance(time.Second)
	time.Sleep(100 * time.Millisecond) // several of the gateway's looks at its files
	if h.status().SSH.Banned != 1 {
		t.Error("a request from before the ban lifted it")
	}
	if len(n.got()) != 1 {
		t.Errorf("pushed again: %v", n.got())
	}
}

// An address a key logged in from is not banned at all, so nothing is pushed or counted.
func TestAnAddressAKeyLoggedInFromIsNeitherBannedNorPushed(t *testing.T) {
	n := newNtfy(t)
	h := start(t, withFakeClock(), withNtfy(n), withHouse("192.0.2.1"))
	_ = h.mustSSH(h.pair()).Close()
	for range 5 {
		h.clock.Advance(7 * time.Second)
		h.passwordTry(vmUser)
	}
	h.failuresAre(5)
	if stats := h.status().SSH; stats.Banned != 0 || stats.Bans != 0 {
		t.Errorf("an address a key logged in from: %+v", stats)
	}
	if got := n.got(); len(got) != 0 {
		t.Errorf("pushed: %v", got)
	}
}

// What `devbox pair` and `doctor` ask: whether the gateway would let a public key in as a user,
// without the private key. Asking is neither a login nor a failure.
func TestTheGatewayIsAskedWhetherItWouldLetAKeyIn(t *testing.T) {
	h := start(t, withFakeClock())
	owner := h.pair()
	other := stranger(t)
	data, err := os.ReadFile(h.sshFile("host_ed25519_key.pub"))
	if err != nil {
		t.Fatal(err)
	}
	hostKey, _, _, _, _ := ssh.ParseAuthorizedKey(data)
	ask := func(key ssh.PublicKey, user string) bool {
		t.Helper()
		accepted, err := gateway.ProbeKey(context.Background(), h.sshAddr, hostKey, key, user, 5*time.Second)
		if err != nil {
			t.Fatal(err)
		}
		return accepted
	}
	eventually(t, "the paired key", func() bool { return ask(owner.PublicKey(), vmUser) })
	if ask(other.PublicKey(), vmUser) || ask(owner.PublicKey(), hostShellUser) || ask(owner.PublicKey(), "root") {
		t.Error("a key was taken where it may not go")
	}
	for range 12 {
		h.clock.Advance(7 * time.Second)
		ask(owner.PublicKey(), vmUser)
	}
	if stats := h.status().SSH; stats.Banned != 0 {
		t.Errorf("asking got the address banned: %+v", stats)
	}
	if strings.Contains(h.logs.String(), `msg="ssh: logged in"`) {
		t.Error("asking was a login")
	}
	if _, err := gateway.ProbeKey(context.Background(), h.sshAddr, other.PublicKey(), owner.PublicKey(), vmUser, 5*time.Second); err == nil {
		t.Error("a gateway with another host key was asked")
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
		client := h.mustSSH(signer)
		// The client knows that it logged in before the gateway counts it; an answer comes after.
		if _, _, err := client.SendRequest("keepalive@openssh.com", true, nil); err != nil {
			t.Fatalf("connection %d was not kept: %v", len(open)+1, err)
		}
		open = append(open, client)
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

// Logins that come at the same moment share what room is left, and no more: each is counted
// where the room is checked.
func TestLoginsAtOnceNeverPassTheCap(t *testing.T) {
	h := start(t)
	signer := h.pair()
	answers := func(client *ssh.Client) bool {
		_, _, err := client.SendRequest("keepalive@openssh.com", true, nil)
		return err == nil
	}
	for n := range 30 {
		if !answers(h.mustSSH(signer)) {
			t.Fatalf("connection %d was not kept", n+1)
		}
	}
	const at = 4 // as many as one address may have in the middle of logging in
	for round := range 5 {
		clients := make(chan *ssh.Client, at)
		for range at {
			go func() {
				client, err := ssh.Dial("tcp", h.sshAddr, h.clientConfig(vmUser, signer))
				if err != nil {
					client = nil
				}
				clients <- client
			}()
		}
		var kept []*ssh.Client
		for range at {
			if client := <-clients; client != nil && answers(client) {
				kept = append(kept, client)
			} else if client != nil {
				_ = client.Close()
			}
		}
		if len(kept) > 2 {
			t.Fatalf("round %d: %d more were kept beside 30 of 32", round+1, len(kept))
		}
		for _, client := range kept {
			_ = client.Close()
		}
		// The gateway has seen them go once there is room for two again.
		eventually(t, "the room of the round to be free again", func() bool {
			one, err := h.ssh(vmUser, signer)
			if err != nil {
				return false
			}
			defer one.Close() //nolint:errcheck // a finished connection
			two, err := h.ssh(vmUser, signer)
			if err != nil {
				return false
			}
			defer two.Close() //nolint:errcheck // a finished connection
			return answers(one) && answers(two)
		})
	}
}

// After a Mac restarts, its agent offers the paired key's public half and never signs, which
// must not read in the log as doctor's own probe does ("a key that may log in was asked about").
// A device that does so is said once for the connection, by the key's name, and the status keeps
// the last time for each key; a probe from this host is still only a question.
func TestAKeyAcceptedAndNeverSignedWithIsSaidByName(t *testing.T) {
	h := start(t, withFakeClock(), sshFrom("198.51.100.7"))
	owner := h.pair()
	h.probe(owner.PublicKey()) // from "elsewhere": the agent that has the public half only
	want := `msg="ssh: the key laptop was accepted, but the client never signed with it (its SSH agent may not hold the private key)" from=198.51.100.7`
	// The gateway says it when the connection has ended, which is after the client saw it end.
	eventually(t, "the key that was never signed with to be said", func() bool { return strings.Contains(h.logs.String(), want) })
	if logs := h.logs.String(); strings.Count(logs, want) != 1 {
		t.Errorf("said %d times:\n%s", strings.Count(logs, want), logs)
	}
	unsigned := h.status().SSH.Unsigned
	if len(unsigned) != 1 || unsigned[0].Name != "laptop" || unsigned[0].From != "198.51.100.7" || unsigned[0].At != h.clock.Now().UnixMilli() {
		t.Errorf("the status: %+v", unsigned)
	}
	if stats := h.status().SSH; stats.Banned != 0 || stats.Failures != 0 {
		t.Errorf("counted as a failure: %+v", stats)
	}
	var public gateway.Status
	h.get(codeHost, "/__devbox/status", header("X-Forwarded-For", "203.0.113.9")).json(t, &public)
	if public.SSH != nil && public.SSH.Unsigned != nil {
		t.Errorf("the public status names the device: %+v", public.SSH.Unsigned)
	}
}

// A key that was accepted and never signed with is named by `ssh status` and doctor for as long
// as the device cannot log in: kept in memory only, a restart of the gateway (every release)
// would forget it. A client that offers and quits is kept in keys-unsigned.json, read again by the next gateway, and
// gone only when a login with that key works.
func TestAKeyNeverSignedWithIsKeptUntilALoginWithItWorks(t *testing.T) {
	h := start(t, withFakeClock(), sshFrom("198.51.100.7"))
	owner := h.pair()
	fingerprint := ssh.FingerprintSHA256(owner.PublicKey())
	h.probe(owner.PublicKey()) // offers the key, is told it would be let in, and quits
	eventually(t, "the offer in the status", func() bool { return len(h.status().SSH.Unsigned) == 1 })
	kept := func() string {
		data, _ := os.ReadFile(h.sshFile("keys-unsigned.json"))
		return string(data)
	}
	eventually(t, "the offer on disk", func() bool {
		return strings.Contains(kept(), fingerprint) && strings.Contains(kept(), `"from": "198.51.100.7"`) && strings.Contains(kept(), `"name": "laptop"`)
	})
	if info, err := os.Stat(h.sshFile("keys-unsigned.json")); err != nil || info.Mode().Perm() != 0o600 {
		t.Errorf("keys-unsigned.json: %v %v", info, err)
	}
	client, err := h.ssh(vmUser, owner)
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	eventually(t, "a login to clear it", func() bool {
		return len(h.status().SSH.Unsigned) == 0 && !strings.Contains(kept(), fingerprint)
	})
}

// A gateway that starts finds the offers the one before it kept, and says them for as long as
// the key is let in.
func TestTheKeysNeverSignedWithAreReadAgainByTheNextGateway(t *testing.T) {
	signer, line := newKey(t)
	fingerprint := ssh.FingerprintSHA256(signer.PublicKey())
	h := start(t, withUnsigned(`{"v":1,"keys":[{"name":"laptop","fingerprint":"`+fingerprint+`","from":"198.51.100.7","at":1790000000000}]}`))
	h.authorize(line + " laptop paired 2026-03-04")
	eventually(t, "the offer the gateway before kept", func() bool {
		unsigned := h.status().SSH.Unsigned
		return len(unsigned) == 1 && unsigned[0] == gateway.Unsigned{Name: "laptop", Fingerprint: fingerprint, From: "198.51.100.7", At: 1790000000000}
	})
	h.authorize()
	eventually(t, "a removed key to be no device's", func() bool { return len(h.status().SSH.Unsigned) == 0 })
}

// The same from this host is `pair` or `doctor` asking, and leaves no record.
func TestAKeyAskedAboutFromThisHostIsNoUnsignedRecord(t *testing.T) {
	h := start(t, withFakeClock())
	h.probe(h.pair().PublicKey())
	if unsigned := h.status().SSH.Unsigned; unsigned != nil {
		t.Errorf("a probe was recorded: %+v", unsigned)
	}
	if !strings.Contains(h.logs.String(), `msg="ssh: a key that may log in was asked about"`) {
		t.Error("the probe was not logged as one")
	}
}
