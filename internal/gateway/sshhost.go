package gateway

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
	"time"

	"golang.org/x/crypto/ssh"
)

// The host's shell. A client that logs in as the SSH user `host`, with a key of the host
// shell's own list (host_authorized_keys, apart from the VM's), is relayed to the host's own
// sshd on 127.0.0.1:22 as the user's account on the host, with a key of the gateway's own that
// only that user lets in. It never wakes the VM, never counts as activity, does not end when
// the VM sleeps, and forwards no ports: sessions only, with or without a terminal.

// hostShellUser is the SSH user name that asks for the host instead of the VM.
const hostShellUser = "host"

var errHostShellKeyChanged = errors.New("the server's SSH host key changed")

// hostSession is one client connection to the host's shell.
type hostSession struct {
	client      *ssh.ServerConn
	fingerprint string
}

// hostShellKey decides on a key offered for the user `host` while the host shell is on.
func (s *sshServer) hostShellKey(key ssh.PublicKey) (*ssh.Permissions, error) {
	if !s.keys.hostShell.allowed(key) {
		// A key that was added a moment ago logs in at once, not at the next look at the file.
		s.reloadHostKeys()
		if !s.keys.hostShell.allowed(key) {
			return nil, errors.New(refusedNotHostKey)
		}
	}
	return &ssh.Permissions{Extensions: map[string]string{"fingerprint": ssh.FingerprintSHA256(key), "to": "host"}}, nil
}

// reloadHostKeys reads host_authorized_keys again when it changed, and ends the host sessions of
// keys that are no longer in it, and every host session once the host shell is turned off.
func (s *sshServer) reloadHostKeys() {
	warnings, changed := s.keys.hostShell.reload()
	for _, warning := range warnings {
		s.g.log.Warn(warning)
	}
	settings := s.g.settings()
	off := settings == nil || settings.host.HostShell == nil
	s.mu.Lock()
	if len(s.hosts) == 0 || (!changed && !off) {
		s.mu.Unlock()
		return
	}
	var ended []*hostSession
	for session := range s.hosts {
		if off || !s.keys.hostShell.allowedFingerprint(session.fingerprint) {
			ended = append(ended, session)
		}
	}
	s.mu.Unlock()
	for _, session := range ended {
		why := "its key was removed"
		if off {
			why = "the server's own shell was turned off"
		}
		s.g.log.Info("ssh: closing a session of the server's own shell", "key", session.fingerprint, "because", why)
		_ = session.client.Close()
	}
}

// serveHost relays a connection that logged in as `host` to the host's sshd, until either side
// ends it. Each session is logged when it starts and when it ends, with its key and address.
func (s *sshServer) serveHost(ctx context.Context, client *ssh.ServerConn, channels <-chan ssh.NewChannel, requests <-chan *ssh.Request, source string) {
	fingerprint := client.Permissions.Extensions["fingerprint"]
	// The one name of the key: the one it was paired under for the devbox, when it was.
	name := s.keys.name(fingerprint)
	if name == "" {
		name = s.keys.hostShell.name(fingerprint)
	}
	started := s.g.now()
	session := &hostSession{client: client, fingerprint: fingerprint}
	s.mu.Lock()
	s.hosts[session] = true
	s.mu.Unlock()
	s.g.log.Info("ssh: a session of the server's own shell started", "from", source, "key", fingerprint, "name", name)
	ending := "the client closed it"
	defer func() {
		_ = client.Close()
		s.mu.Lock()
		delete(s.hosts, session)
		s.mu.Unlock()
		s.g.log.Info("ssh: a session of the server's own shell ended", "from", source, "key", fingerprint, "name", name,
			"started", started.UTC().Format(time.RFC3339), "lasted", s.g.now().Sub(started).Round(time.Second).String(), "how", ending)
	}()

	upstream, upChannels, upRequests, err := s.dialHost(ctx)
	if err != nil {
		ending = "no connection to the server's sshd"
		s.g.log.Warn("ssh: no connection to the server's sshd", "error", err)
		go ssh.DiscardRequests(requests)
		// The client is told why on the first channel it opens (OpenSSH prints it), then the
		// connection ends.
		select {
		case asked, open := <-channels:
			if open {
				_ = asked.Reject(ssh.ConnectionFailed, err.Error())
			}
		case <-time.After(s.g.t.ProbeTimeout * 10):
		case <-ctx.Done():
		}
		return
	}
	defer upstream.Close() //nolint:errcheck // closing a finished connection
	go func() {
		// The host's own host keys are not the client's business, and nothing else it asks
		// of the whole connection is needed by a session.
		for request := range upRequests {
			if request.WantReply {
				_ = request.Reply(false, nil)
			}
		}
	}()
	go func() {
		// sshd opens channels towards the client only for what was asked and refused here:
		// forwards and the agent.
		for asked := range upChannels {
			_ = asked.Reject(ssh.Prohibited, "the server's own shell forwards nothing")
		}
	}()
	go func() {
		for request := range requests {
			// Keepalives are answered here; port forwards (tcpip-forward,
			// streamlocal-forward@openssh.com) and everything else are refused.
			if request.WantReply {
				_ = request.Reply(request.Type == "keepalive@openssh.com", nil)
			}
		}
	}()
	go func() {
		for asked := range channels {
			go s.hostChannel(upstream, asked)
		}
	}()
	ended := make(chan string, 2)
	go func() { _ = client.Wait(); ended <- "the client closed it" }()
	go func() { _ = upstream.Wait(); ended <- "the server's sshd closed it" }()
	select {
	case ending = <-ended:
	case <-ctx.Done():
		ending = "the gateway stopped"
	}
}

// hostChannel relays one channel of the host's shell: a session, with or without a terminal.
// Forwarded ports and sockets are refused.
func (s *sshServer) hostChannel(upstream ssh.Conn, asked ssh.NewChannel) {
	if asked.ChannelType() != "session" {
		_ = asked.Reject(ssh.Prohibited, "the server's own shell forwards no ports")
		return
	}
	opened, openedRequests, err := upstream.OpenChannel(asked.ChannelType(), asked.ExtraData())
	if err != nil {
		reject(asked, err)
		return
	}
	channel, requests, err := asked.Accept()
	if err != nil {
		_ = opened.Close()
		return
	}
	// The server's own shell is never the VM's activity: typing in it restarts nothing.
	pipe(s.g, channel, hostRequests(requests), opened, openedRequests, notActivity, false, "")
}

// hostRequests passes a session's requests on, except the agent's (auth-agent-req@openssh.com),
// which is refused: the user's keys are not lent to the host. (x11-req is refused by forward.)
func hostRequests(requests <-chan *ssh.Request) <-chan *ssh.Request {
	passed := make(chan *ssh.Request)
	go func() {
		defer close(passed)
		for request := range requests {
			if strings.HasPrefix(request.Type, "auth-agent-req") {
				if request.WantReply {
					_ = request.Reply(false, nil)
				}
				continue
			}
			passed <- request
		}
	}()
	return passed
}

// dialHost opens the gateway's own SSH connection to the host's sshd: to the address in the
// config, to the host key recorded there and no other, as the user's account on the host, with the
// host shell's key.
func (s *sshServer) dialHost(ctx context.Context) (ssh.Conn, <-chan ssh.NewChannel, <-chan *ssh.Request, error) {
	settings := s.g.settings()
	if settings == nil || settings.host.HostShell == nil {
		return nil, nil, nil, errors.New("the server's own shell is off")
	}
	shell := settings.host.HostShell
	signer, err := loadHostShellKey(filepath.Join(s.keys.dir, hostShellKeyFile))
	if err != nil {
		return nil, nil, nil, fmt.Errorf("the gateway's key for the server cannot be used (%w); run `devbox up --host-shell` on the server", err)
	}
	pinned, _, _, _, err := ssh.ParseAuthorizedKey([]byte(shell.SSHHostKey))
	if err != nil {
		return nil, nil, nil, errors.New("the server's SSH host key that `devbox up` recorded is not a key; run `devbox up --host-shell` on the server")
	}
	config := &ssh.ClientConfig{
		User:              shell.User,
		Auth:              []ssh.AuthMethod{ssh.PublicKeys(signer)},
		Timeout:           s.g.t.ProbeTimeout,
		HostKeyAlgorithms: []string{pinned.Type()},
		HostKeyCallback: func(_ string, _ net.Addr, key ssh.PublicKey) error {
			if !bytes.Equal(pinned.Marshal(), key.Marshal()) {
				return errHostShellKeyChanged
			}
			return nil
		},
	}
	conn, err := (&net.Dialer{Timeout: s.g.t.ProbeTimeout}).DialContext(ctx, "tcp", shell.Address)
	if err != nil {
		return nil, nil, nil, fmt.Errorf("the server's sshd cannot be reached at %s: %w", shell.Address, err)
	}
	_ = conn.SetDeadline(time.Now().Add(10 * s.g.t.ProbeTimeout))
	upstream, channels, requests, err := ssh.NewClientConn(conn, shell.Address, config)
	if err != nil {
		_ = conn.Close()
		switch {
		case strings.Contains(err.Error(), errHostShellKeyChanged.Error()):
			return nil, nil, nil, errors.New("the server's SSH host key is not the one `devbox up` recorded; run `devbox up` on the server")
		case strings.Contains(err.Error(), "unable to authenticate"):
			return nil, nil, nil, fmt.Errorf("the server's sshd did not let the gateway in as %s; run `devbox up --host-shell` on the server", shell.User)
		}
		return nil, nil, nil, fmt.Errorf("the server's sshd did not accept the gateway: %w", err)
	}
	_ = conn.SetDeadline(time.Time{})
	return upstream, channels, requests, nil
}

// loadHostShellKey reads the host shell's private key, which `devbox up --host-shell` makes and
// the gateway never does: without it there is no host shell. Like the gateway's other keys, one
// that others may read is made private again, or not used.
func loadHostShellKey(path string) (ssh.Signer, error) {
	info, err := os.Stat(path)
	if err != nil {
		return nil, err
	}
	if info.Mode().Perm()&0o077 != 0 {
		if err := os.Chmod(path, 0o600); err != nil {
			return nil, fmt.Errorf("%s is readable by others and cannot be made private: %w", path, err)
		}
	}
	data, err := os.ReadFile(path) //nolint:gosec // the gateway's own state
	if err != nil {
		return nil, err
	}
	signer, err := ssh.ParsePrivateKey(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	if signer.PublicKey().Type() != ssh.KeyAlgoED25519 {
		return nil, fmt.Errorf("%s is not an ed25519 key", path)
	}
	return signer, nil
}

// hostShellStats is the host shell for /__devbox/status: nil while it is off.
func (s *sshServer) hostShellStats() *HostShellStats {
	settings := s.g.settings()
	if settings == nil || settings.host.HostShell == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return &HostShellStats{Open: len(s.hosts)}
}
