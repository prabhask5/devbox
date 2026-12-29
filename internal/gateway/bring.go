package gateway

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"strings"
	"sync"
	"time"
)

// devrexd is this same program under another name (cmd/devbox-gateway), so the gateway puts its own
// binary in the VM: the two sides of DevRex's API are always of one release. The user's service
// manager keeps it running; an update restarts it, and the sessions, which are Rex's, go on.

const (
	vmDevrexd     = "$HOME/.local/lib/devbox/devrexd"
	vmDevrexdUnit = "$HOME/.config/systemd/user/devrexd.service"
	// vmUserServices is what a command over SSH needs to reach the user's service manager.
	vmUserServices = `export XDG_RUNTIME_DIR=/run/user/$(id -u); `
	vmDevrexdSaid  = `echo "$XDG_RUNTIME_DIR/devrexd.sock"`
	// vmDevrexdMissing is what vmHasDevrexd exits with when the VM has another devrexd or none.
	vmDevrexdMissing = 4
)

const devrexdUnit = `[Unit]
Description=DevRex in this devbox: its sessions, agents, artifacts and pictures
After=rex.service
StartLimitIntervalSec=0

[Service]
ExecStart=%h/.local/lib/devbox/devrexd/devrexd
Restart=always
RestartSec=1

[Install]
WantedBy=default.target
`

// vmHasDevrexd starts the VM's devrexd if it is the one whose SHA-256 is sum, under the unit it
// reads, and says where it listens.
func vmHasDevrexd(sum string) string {
	return fmt.Sprintf(vmUserServices+`s=$(sha256sum %[1]s/devrexd 2>/dev/null) && [ "${s%%%% *}" = %[2]s ] && cmp -s - %[3]s && systemctl --user is-enabled --quiet devrexd || exit %[4]d; systemctl --user start devrexd && `+vmDevrexdSaid, vmDevrexd, sum, vmDevrexdUnit, vmDevrexdMissing)
}

// vmInstallDevrexd puts the devrexd it reads into the VM and starts it: written beside the old one
// and moved into place, so it is never half a file.
func vmInstallDevrexd() string {
	return fmt.Sprintf(vmUserServices+`d=%[1]s u=%[2]s && mkdir -p "$d" "${u%%/*}" && cat >"$d/.devrexd.new" && chmod 755 "$d/.devrexd.new" && mv -f "$d/.devrexd.new" "$d/devrexd" && echo %[3]s | base64 -d >"$u.new" && mv -f "$u.new" "$u" && systemctl --user daemon-reload && systemctl --user enable --quiet devrexd && systemctl --user restart devrexd && `+vmDevrexdSaid,
		vmDevrexd, vmDevrexdUnit, base64.StdEncoding.EncodeToString([]byte(devrexdUnit)))
}

// brought is where devrexd listens in the VM, once this gateway has seen that it is its own.
type brought struct {
	mu     sync.Mutex
	socket string
	sum    string // of the program that is brought
	tried  time.Time
	failed error
}

func (b *brought) at() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.socket
}

// bringDevrexd makes sure that the VM runs this release's devrexd. A VM that has it is asked one
// question. Nothing is asked again until the VM starts anew or devrexd is not found where it was.
func (g *Gateway) bringDevrexd(ctx context.Context) (err error) {
	b := &g.brought
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.socket != "" {
		return nil
	}
	if g.opt.Devrexd != "" {
		b.socket = g.opt.Devrexd
		return nil
	}
	// A VM that only just started may not have its service manager yet.
	if b.failed != nil && g.now().Sub(b.tried) < time.Second {
		return b.failed
	}
	defer func() { b.tried, b.failed = g.now(), err }()
	sum, err := g.sumOfSelf()
	if err != nil {
		return fmt.Errorf("the gateway's own program can't be read: %w", err)
	}
	var said string
	line := func(text []byte) { said = strings.TrimSpace(string(text)) }
	err = g.runInVMWith(ctx, vmHasDevrexd(sum), strings.NewReader(devrexdUnit), line)
	var failed *vmError
	if errors.As(err, &failed) && failed.code == vmDevrexdMissing {
		program, err := g.fs.Open(g.opt.Self)
		if err != nil {
			return err
		}
		defer program.Close() //nolint:errcheck // only read
		if err = g.runInVMWith(ctx, vmInstallDevrexd(), program, line); err != nil {
			return err
		}
		g.log.Info("devrexd was put into the devbox", "release", g.opt.Version)
	} else if err != nil {
		return err
	}
	if !strings.HasPrefix(said, "/") {
		return fmt.Errorf("the devbox did not say where devrexd listens: %q", said)
	}
	b.socket = said
	return nil
}

// sumOfSelf is the SHA-256 of the gateway's own program, read once: the file of a running release
// does not change.
func (g *Gateway) sumOfSelf() (string, error) {
	if b := &g.brought; b.sum != "" {
		return b.sum, nil
	}
	program, err := g.fs.Open(g.opt.Self)
	if err != nil {
		return "", err
	}
	defer program.Close() //nolint:errcheck // only read
	hash := sha256.New()
	if _, err := io.Copy(hash, program); err != nil {
		return "", err
	}
	g.brought.sum = hex.EncodeToString(hash.Sum(nil))
	return g.brought.sum, nil
}

// lookForDevrexd lets the next look ask the VM again.
func (g *Gateway) lookForDevrexd() {
	g.brought.mu.Lock()
	defer g.brought.mu.Unlock()
	g.brought.socket = ""
}

// keepDevrexd brings devrexd into a devbox that runs already: the gateway was updated, or DevRex
// was just turned on.
func (g *Gateway) keepDevrexd(ctx context.Context) {
	v := g.view.Load()
	if !v.running || v.phase != PhaseIdle || g.devHost.Load() == nil {
		return
	}
	g.brought.mu.Lock()
	wait := g.brought.socket != "" || !g.brought.tried.IsZero() && g.now().Sub(g.brought.tried) < 10*time.Second
	g.brought.mu.Unlock()
	if wait {
		return
	}
	ctx, cancel := context.WithTimeout(ctx, time.Minute)
	defer cancel()
	if err := g.bringDevrexd(ctx); err != nil && ctx.Err() == nil {
		g.log.Warn("devrexd could not be put into the devbox", "error", err)
	}
}
