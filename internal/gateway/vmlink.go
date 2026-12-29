package gateway

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/pem"
	"errors"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"golang.org/x/crypto/ssh"
)

// The gateway's way into the VM: SSH as the VM's user, with a key of its own that the VM accepts
// only from the gateway's address, to the host key `devbox up` recorded and no other.

// linkKeyFile is the gateway's private key, in ssh/ of the state directory; its public half is
// beside it (`.pub`), where `devbox up` reads it.
const linkKeyFile = "upstream_ed25519_key"

var (
	errHostKeyChanged = errors.New("the VM's SSH host key changed")
	errNoHostKey      = errors.New("the devbox's SSH host key is not recorded")
)

// vmLink is the gateway as an SSH client of the VM.
type vmLink struct {
	g   *Gateway
	key ssh.Signer

	mu     sync.Mutex
	health struct {
		rejectedAt     time.Time // the VM last refused the gateway's key
		hostKeyChanged bool
	}
}

// newVMLink reads the gateway's key, or makes it. The private key never leaves the directory.
func newVMLink(g *Gateway) (*vmLink, error) {
	dir := filepath.Join(g.opt.StateDir, "ssh")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, err
	}
	key, err := loadOrCreateKey(filepath.Join(dir, linkKeyFile), "devbox-gateway")
	if err != nil {
		return nil, err
	}
	return &vmLink{g: g, key: key}, nil
}

// dial opens the gateway's own SSH connection to the VM: to the address in the config, to the
// host key recorded there and no other, as the VM's user, with the gateway's upstream key.
func (l *vmLink) dial(ctx context.Context) (ssh.Conn, <-chan ssh.NewChannel, <-chan *ssh.Request, error) {
	settings := l.g.settings()
	if settings == nil {
		return nil, nil, nil, errors.New("devbox is not set up")
	}
	var pinned ssh.PublicKey
	if recorded := settings.host.VM.SSHHostKey; recorded != nil {
		pinned, _, _, _, _ = ssh.ParseAuthorizedKey([]byte(*recorded))
	}
	config := &ssh.ClientConfig{
		User:    settings.host.User,
		Auth:    []ssh.AuthMethod{ssh.PublicKeys(l.key)},
		Timeout: l.g.t.ProbeTimeout,
		HostKeyCallback: func(_ string, _ net.Addr, key ssh.PublicKey) error {
			switch {
			case pinned == nil:
				return errNoHostKey
			case !bytes.Equal(pinned.Marshal(), key.Marshal()):
				return errHostKeyChanged
			}
			return nil
		},
	}
	if pinned != nil {
		config.HostKeyAlgorithms = []string{pinned.Type()}
	}
	conn, err := (&net.Dialer{Timeout: l.g.t.ProbeTimeout}).DialContext(ctx, "tcp", settings.ssh)
	if err != nil {
		return nil, nil, nil, fmt.Errorf("the devbox's SSH server cannot be reached: %w", err)
	}
	_ = conn.SetDeadline(time.Now().Add(10 * l.g.t.ProbeTimeout))
	upstream, channels, requests, err := ssh.NewClientConn(conn, settings.ssh, config)
	health := &l.health
	l.mu.Lock()
	defer l.mu.Unlock()
	if err != nil {
		_ = conn.Close()
		switch {
		case errors.Is(err, errHostKeyChanged) || strings.Contains(err.Error(), errHostKeyChanged.Error()):
			health.hostKeyChanged = true
			return nil, nil, nil, errors.New("the devbox's SSH host key is not the one `devbox up` recorded; run `devbox up` on the server if the devbox was rebuilt")
		case errors.Is(err, errNoHostKey) || strings.Contains(err.Error(), errNoHostKey.Error()):
			return nil, nil, nil, errors.New("the devbox's SSH host key is not recorded yet; run `devbox up` on the server")
		case strings.Contains(err.Error(), "unable to authenticate"):
			health.rejectedAt = l.g.now()
			return nil, nil, nil, errors.New("the devbox rejected the gateway's SSH key; run `devbox up` on the server")
		}
		return nil, nil, nil, fmt.Errorf("the devbox's SSH server did not accept the gateway: %w", err)
	}
	_ = conn.SetDeadline(time.Time{})
	health.rejectedAt, health.hostKeyChanged = time.Time{}, false
	return upstream, channels, requests, nil
}

// problems are the link's health problems, for /__devbox/health.
func (l *vmLink) problems(now time.Time, within time.Duration) []string {
	l.mu.Lock()
	defer l.mu.Unlock()
	var problems []string
	if !l.health.rejectedAt.IsZero() && now.Sub(l.health.rejectedAt) < within {
		problems = append(problems, "the VM rejected the gateway's SSH key")
	}
	if l.health.hostKeyChanged {
		problems = append(problems, "the VM's SSH host key changed")
	}
	return problems
}

// loadOrCreateKey reads an ed25519 private key in OpenSSH format, or makes one (0600) with
// its public half next to it (0644).
func loadOrCreateKey(path, comment string) (ssh.Signer, error) {
	data, err := os.ReadFile(path) //nolint:gosec // the gateway's own state
	if os.IsNotExist(err) {
		_, private, err := ed25519.GenerateKey(rand.Reader)
		if err != nil {
			return nil, err
		}
		block, err := ssh.MarshalPrivateKey(private, comment)
		if err != nil {
			return nil, err
		}
		data = pem.EncodeToMemory(block)
		if err := os.WriteFile(path, data, 0o600); err != nil {
			return nil, err
		}
	} else if err != nil {
		return nil, err
	}
	// A private key others can read is not private: it is made the gateway's alone again, and
	// a file that cannot be is not used.
	if info, err := os.Stat(path); err != nil {
		return nil, err
	} else if info.Mode().Perm()&0o077 != 0 {
		if err := os.Chmod(path, 0o600); err != nil {
			return nil, fmt.Errorf("%s is readable by others and cannot be made private: %w", path, err)
		}
	}
	signer, err := ssh.ParsePrivateKey(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	if signer.PublicKey().Type() != ssh.KeyAlgoED25519 {
		return nil, fmt.Errorf("%s is not an ed25519 key", path)
	}
	public := bytes.TrimSpace(ssh.MarshalAuthorizedKey(signer.PublicKey()))
	line := string(public) + " " + comment + "\n"
	if existing, err := os.ReadFile(path + ".pub"); err != nil || string(existing) != line { //nolint:gosec // as above
		if err := os.WriteFile(path+".pub", []byte(line), 0o644); err != nil { //nolint:gosec // a public key
			return nil, err
		}
	}
	return signer, nil
}
