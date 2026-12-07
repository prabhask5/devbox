package gateway

import (
	"sync"
	"time"
)

// The SSH server faces the internet (ARCHITECTURE.md § The gateway's SSH server). Before a connection has logged in it
// costs the gateway little and learns nothing: each address may try a few times a minute and
// have a few connections in the middle of logging in; an address that keeps failing is banned
// for a while; and the server takes only so many connections at once.
const (
	sshAttemptsPerMin = 10 // connections an address may open in a minute
	sshPendingPerAddr = 4  // of them in the middle of logging in at once
	sshBanAfter       = 5  // connections that did not log in, within sshBanWindow
	sshBanWindow      = 10 * time.Minute
	sshBanFor         = 15 * time.Minute
	sshSessionsMax    = 32 // logged-in connections at once: the Rex app holds one
	sshStatsFor       = 24 * time.Hour
	sshAddrsKept      = 4096 // addresses remembered; past it the oldest are forgotten
)

// sshGuard keeps the counts per address. Every method takes the time, so that it works on the
// gateway's clock.
type sshGuard struct {
	mu       sync.Mutex
	addrs    map[string]*sshAddr
	pending  int
	failures []time.Time // the last 24 hours', for the status
	bans     []time.Time
}

type sshAddr struct {
	opened  []time.Time // connections in the last minute
	failed  []time.Time // that did not log in, in the last sshBanWindow
	pending int
	banned  time.Time // until
	seen    time.Time
}

// guardVerdict is why a connection is turned away before its handshake.
type guardVerdict int

const (
	guardAdmit guardVerdict = iota
	guardBanned
	guardTooFast
	guardTooMany
)

func newSSHGuard() *sshGuard { return &sshGuard{addrs: map[string]*sshAddr{}} }

// admit decides on a new connection from addr. One that is admitted must be ended with done.
func (g *sshGuard) admit(addr string, now time.Time, pendingMax int) guardVerdict {
	g.mu.Lock()
	defer g.mu.Unlock()
	a := g.addr(addr, now)
	switch {
	case now.Before(a.banned):
		return guardBanned
	case g.pending >= pendingMax || a.pending >= sshPendingPerAddr:
		return guardTooMany
	}
	a.opened = within(a.opened, now, time.Minute)
	if len(a.opened) >= sshAttemptsPerMin {
		return guardTooFast
	}
	a.opened = append(a.opened, now)
	a.pending++
	g.pending++
	return guardAdmit
}

// done ends an admitted connection's time before login. failed is a connection that offered
// something to log in with and was refused. It reports whether the address is now banned, which
// happens when it failed sshBanAfter times within sshBanWindow.
func (g *sshGuard) done(addr string, now time.Time, loggedIn, failed bool) (banned bool) {
	g.mu.Lock()
	defer g.mu.Unlock()
	a := g.addr(addr, now)
	a.pending--
	g.pending--
	if loggedIn {
		// The owner: what this address got wrong before does not count against it.
		a.failed, a.opened = nil, a.opened[:max(0, len(a.opened)-1)]
		return false
	}
	if !failed {
		return false
	}
	g.failures = append(within(g.failures, now, sshStatsFor), now)
	a.failed = append(within(a.failed, now, sshBanWindow), now)
	if len(a.failed) < sshBanAfter {
		return false
	}
	a.failed, a.banned = nil, now.Add(sshBanFor)
	g.bans = append(within(g.bans, now, sshStatsFor), now)
	return true
}

// stats are the counts of the last 24 hours, and the addresses banned now.
func (g *sshGuard) stats(now time.Time) SSHStats {
	g.mu.Lock()
	defer g.mu.Unlock()
	g.failures, g.bans = within(g.failures, now, sshStatsFor), within(g.bans, now, sshStatsFor)
	stats := SSHStats{Failures: len(g.failures), Bans: len(g.bans)}
	for _, a := range g.addrs {
		if now.Before(a.banned) {
			stats.Banned++
		}
	}
	return stats
}

// addr is what is known of an address, made when it is new. The caller holds mu.
func (g *sshGuard) addr(addr string, now time.Time) *sshAddr {
	a := g.addrs[addr]
	if a == nil {
		if len(g.addrs) >= sshAddrsKept {
			g.forget(now)
		}
		a = &sshAddr{}
		g.addrs[addr] = a
	}
	a.seen = now
	return a
}

// forget drops the addresses that are neither banned nor connected nor recent, and, if that
// is not enough, the ones seen least recently that are not connected.
func (g *sshGuard) forget(now time.Time) {
	var oldest string
	for addr, a := range g.addrs {
		if a.pending == 0 && !now.Before(a.banned) && now.Sub(a.seen) > sshBanWindow {
			delete(g.addrs, addr)
		}
	}
	for len(g.addrs) >= sshAddrsKept {
		oldest = ""
		for addr, a := range g.addrs {
			if a.pending == 0 && (oldest == "" || a.seen.Before(g.addrs[oldest].seen)) {
				oldest = addr
			}
		}
		if oldest == "" {
			return
		}
		delete(g.addrs, oldest)
	}
}

// within keeps the times of the last d, in place.
func within(times []time.Time, now time.Time, d time.Duration) []time.Time {
	kept := times[:0]
	for _, at := range times {
		if now.Sub(at) < d {
			kept = append(kept, at)
		}
	}
	return kept
}
