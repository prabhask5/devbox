package gateway

import (
	"context"
	"encoding/json"
	"net"
	"path/filepath"
	"sync"
	"time"
)

// What the SSH server knows beyond its keys, from two files `devbox` writes as root in the config
// directory and the gateway only reads:
//
//   - ssh-host.json, written by `devbox up`: the SSH host's public name. It is in what a refused
//     client is told, and the addresses it resolves to are the house's own, which are never
//     banned: the name points at the house, kept current by a DDNS updater. Under a program that
//     embeds devbox it also has the command its owner types (`moi devbox`), which what the gateway
//     tells a person names.
//   - ssh-unban.json, written by `devbox ssh unban`: addresses whose ban is lifted, each with
//     when that was asked. A ban that began after it stands.
const (
	sshHostFile   = "ssh-host.json"
	sshUnbanFile  = "ssh-unban.json"
	houseFreshFor = 5 * time.Minute // between lookups of the SSH host's name
	houseLookup   = 2 * time.Second
)

// SSHHostFile is ssh-host.json.
type SSHHostFile struct {
	V    int    `json:"v"`
	Host string `json:"host"`
	// Command is how the owner types devbox's commands; absent: `devbox`.
	Command string `json:"command,omitempty"`
}

// sshHost reads ssh-host.json; empty when `devbox up` has not written it. Read when what it
// says is told to a person, which is seldom.
func (g *Gateway) sshHost() SSHHostFile {
	var file SSHHostFile
	if data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, sshHostFile)); err == nil {
		_ = json.Unmarshal(data, &file)
	}
	return file
}

// command is how the owner types devbox's commands, for what the gateway tells a person: `devbox`,
// or what ssh-host.json says (`moi devbox`).
func (g *Gateway) command() string {
	if command := g.sshHost().Command; command != "" {
		return command
	}
	return "devbox"
}

// SSHUnbanFile is ssh-unban.json.
type SSHUnbanFile struct {
	V     int          `json:"v"`
	Unban []SSHUnbanAt `json:"unban"`
}

// SSHUnbanAt is one address whose ban is lifted, and when that was asked (Unix ms).
type SSHUnbanAt struct {
	Address string `json:"address"`
	At      int64  `json:"at"`
}

// sshTrust is the SSH host's name, the house's addresses it resolves to, and the unbans already
// applied.
type sshTrust struct {
	mu         sync.Mutex
	host       string
	house      map[string]bool
	resolvedAt time.Time
	resolving  bool
	unbanStamp string
}

// hostName is the SSH host's public name, "" when `devbox up` has not written it.
func (t *sshTrust) hostName() string {
	t.mu.Lock()
	defer t.mu.Unlock()
	return t.host
}

// inRange reports whether addr is in the house's range, where a device of the owner's may be: an
// address that is not from the internet (the home network, a tailnet, a provider's shared range),
// but not the loopback, which is a program on the host itself; or one in the same /56 as an IPv6
// address of the house, the prefix a provider delegates to a home. An IPv4 address of the house is
// one address, the house itself (never banned), and its neighbours are other customers.
func (t *sshTrust) inRange(addr string) bool {
	ip := net.ParseIP(addr)
	if ip == nil || ip.IsLoopback() {
		return false
	}
	if !fromInternet(addr) {
		return true
	}
	if ip.To4() != nil {
		return false
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	prefix := net.CIDRMask(56, 128)
	for house := range t.house {
		if h := net.ParseIP(house); h != nil && h.To4() == nil && h.Mask(prefix).Equal(ip.Mask(prefix)) {
			return true
		}
	}
	return false
}

// isHouse reports whether addr is one the SSH host's name resolved to, as last looked up.
func (t *sshTrust) isHouse(addr string) bool {
	t.mu.Lock()
	defer t.mu.Unlock()
	return t.house[addr]
}

// refreshTrust reads ssh-host.json and ssh-unban.json again, lifts the bans the second asks for,
// and looks the house's addresses up again in the background once they are older than
// houseFreshFor. It runs with the config files' poll.
func (s *sshServer) refreshTrust(ctx context.Context) {
	var file SSHHostFile
	if data, err := s.g.fs.ReadFile(filepath.Join(s.g.opt.ConfigDir, sshHostFile)); err == nil {
		_ = json.Unmarshal(data, &file)
	}
	now := s.g.now()
	t := &s.trust
	t.mu.Lock()
	if t.host != file.Host {
		t.host, t.house, t.resolvedAt = file.Host, nil, time.Time{}
	}
	stale := t.host != "" && !t.resolving && now.Sub(t.resolvedAt) >= houseFreshFor
	if stale {
		t.resolving = true
	}
	t.mu.Unlock()
	if stale {
		go s.resolveHouse(ctx)
	}
	s.applyUnbans(now)
}

// resolveHouse looks the SSH host's name up. An answer that fails keeps the addresses known
// before.
func (s *sshServer) resolveHouse(ctx context.Context) {
	t := &s.trust
	host := t.hostName()
	lookup, cancel := context.WithTimeout(ctx, houseLookup)
	defer cancel()
	resolve := s.g.opt.Resolve
	if resolve == nil {
		resolve = net.DefaultResolver.LookupHost
	}
	addrs, err := resolve(lookup, host)
	t.mu.Lock()
	defer t.mu.Unlock()
	t.resolving = false
	t.resolvedAt = s.g.now()
	if err != nil || t.host != host {
		if err != nil {
			s.g.log.Warn("ssh: the SSH host's name did not resolve; the house's address is the one known before", "host", host, "error", err)
		}
		return
	}
	t.house = map[string]bool{}
	for _, addr := range addrs {
		if ip := net.ParseIP(addr); ip != nil {
			t.house[ip.String()] = true
		}
	}
}

// houseNow is isHouse with an answer at most houseFreshFor old: it looks the name up first when
// it must. It is asked only when an address is about to be banned.
func (s *sshServer) houseNow(ctx context.Context, addr string) bool {
	t := &s.trust
	t.mu.Lock()
	fresh := t.host == "" || s.g.now().Sub(t.resolvedAt) < houseFreshFor
	busy := t.resolving
	if !fresh && !busy {
		t.resolving = true
	}
	t.mu.Unlock()
	if !fresh && !busy {
		s.resolveHouse(ctx)
	}
	return t.isHouse(addr)
}

// applyUnbans lifts the bans ssh-unban.json asks for, when it changed.
func (s *sshServer) applyUnbans(now time.Time) {
	path := filepath.Join(s.g.opt.ConfigDir, sshUnbanFile)
	data, err := s.g.fs.ReadFile(path)
	stamp := ""
	if err == nil {
		stamp = string(data)
	}
	t := &s.trust
	t.mu.Lock()
	same := stamp == t.unbanStamp
	t.unbanStamp = stamp
	t.mu.Unlock()
	if same || stamp == "" {
		return
	}
	var file SSHUnbanFile
	if json.Unmarshal(data, &file) != nil {
		s.g.log.Warn("ssh: " + sshUnbanFile + " is not valid: no ban is lifted from it")
		return
	}
	for _, asked := range file.Unban {
		if s.guard.unban(asked.Address, now, time.UnixMilli(asked.At)) {
			s.g.log.Info("ssh: lifted a ban", "from", asked.Address, "because", "devbox ssh unban asked")
		}
	}
}
