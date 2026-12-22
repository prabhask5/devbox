package gateway

import (
	"sort"
	"strconv"
	"sync"
	"time"
)

// The SSH server faces the internet (ARCHITECTURE.md § The gateway's SSH server). Before a connection has logged in it
// costs the gateway little and learns nothing: each address may try a few times a minute and
// have a few connections in the middle of logging in; an address that behaves like an attacker
// is banned for a while; and the server takes only so many connections at once.
//
// A key the gateway does not know is not an attack: clients offer every key of their agent, one
// after another, and the Rex app retries by itself. What counts towards a ban is what the
// user's devices never do: asking for a password or keyboard-interactive login instead of
// offering a key, or connecting without trying to log in at all (a scan); and failing far more
// often than any device retries. Never banned: the house's own public address (where the SSH
// host's name points, which a DDNS updater keeps current), and an address a valid key logged in
// from in the last day.
//
// A ban is pushed to the user's phone only when the address could be the user's: one a key
// logged in from, one that offered a key that is let in, or one in the house's range (yours).
// With the port open to the internet, scanners are banned several times a day; a push that is
// almost always a stranger teaches the user to ignore pushes, so those are counted, not pushed.
const (
	sshAttemptsPerMin = 10 // connections an address may open in a minute
	sshPendingPerAddr = 4  // of them in the middle of logging in at once
	sshBanAfter       = 5  // connections that asked for a password or did not try, within sshBanWindow
	sshBanAfterFailed = 20 // connections that did not log in, past which an address is banned
	sshBanWindow      = 10 * time.Minute
	sshBanFor         = 15 * time.Minute
	sshTrustedFor     = 24 * time.Hour // after a login from an address
	sshSessionsMax    = 32             // logged-in connections at once: the Rex app holds one
	sshStatsFor       = 24 * time.Hour
	sshAddrsKept      = 4096                // addresses remembered; past it the oldest are forgotten
	sshYoursFor       = 30 * 24 * time.Hour // an address a let-in key came from stays "could be yours"
)

// sshGuard keeps the counts per address. Every method takes the time, so that it works on the
// gateway's clock.
type sshGuard struct {
	mu       sync.Mutex
	addrs    map[string]*sshAddr
	pending  int
	failures []time.Time // the last 24 hours', for the status
	bans     []time.Time
	yours    []time.Time // the bans of addresses that could be the user's, of the last 24 hours
}

type sshAddr struct {
	opened     []time.Time // connections in the last minute
	failed     []time.Time // that did not log in, in the last sshBanWindow
	suspicious []time.Time // that asked for a password or did not try, in the last sshBanWindow
	pending    int
	bannedAt   time.Time
	banned     time.Time // until
	banWhy     string    // what the connections that got it banned did
	loggedIn   time.Time // the last login of a valid key from it
	letIn      time.Time // the last time it offered a key that is let in, logged in or not
	seen       time.Time
}

// keyCame reports whether a key that is let in came from a within sshYoursFor: it could be the
// user's.
func (a *sshAddr) keyCame(now time.Time) bool {
	last := a.loggedIn
	if a.letIn.After(last) {
		last = a.letIn
	}
	return !last.IsZero() && now.Sub(last) < sshYoursFor
}

// guardVerdict is why a connection is turned away before its handshake.
type guardVerdict int

const (
	guardAdmit guardVerdict = iota
	guardBanned
	guardTooFast
	guardTooMany
)

// attempt is how a connection that did not log in ended.
type attempt struct {
	// suspicious: it asked for a password or keyboard-interactive login without offering a key,
	// or did not try to log in at all.
	suspicious bool
	// reason is what the log says of it: "not a key of the server's own shell", "asked for a password".
	reason string
}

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

// loggedIn ends an admitted connection that logged in with a valid key: what this address got
// wrong before does not count against it, and for a day it is not banned.
func (g *sshGuard) loggedIn(addr string, now time.Time) {
	g.mu.Lock()
	defer g.mu.Unlock()
	a := g.addr(addr, now)
	a.pending--
	g.pending--
	a.failed, a.suspicious, a.opened = nil, nil, a.opened[:max(0, len(a.opened)-1)]
	a.loggedIn, a.letIn = now, now
}

// left ends an admitted connection that neither logged in nor failed: it only asked whether a
// key may log in, and it may. The address offered a key that is let in: it could be the user's.
func (g *sshGuard) left(addr string, now time.Time) {
	g.mu.Lock()
	defer g.mu.Unlock()
	a := g.addr(addr, now)
	a.pending--
	g.pending--
	a.opened = a.opened[:max(0, len(a.opened)-1)]
	a.letIn = now
}

// failed ends an admitted connection that did not log in. It reports what the address did that
// would get it banned, when it did: then the caller decides, with ban, since an address of the
// house is never banned.
func (g *sshGuard) failed(addr string, now time.Time, what attempt) (banFor string) {
	g.mu.Lock()
	defer g.mu.Unlock()
	a := g.addr(addr, now)
	a.pending--
	g.pending--
	g.failures = append(within(g.failures, now, sshStatsFor), now)
	a.failed = append(within(a.failed, now, sshBanWindow), now)
	a.suspicious = within(a.suspicious, now, sshBanWindow)
	if what.suspicious {
		a.suspicious = append(a.suspicious, now)
	}
	if !a.loggedIn.IsZero() && now.Sub(a.loggedIn) < sshTrustedFor {
		return ""
	}
	switch {
	case len(a.suspicious) >= sshBanAfter:
		return plural(len(a.suspicious), "connection") + " that " + what.reason
	case len(a.failed) > sshBanAfterFailed:
		return plural(len(a.failed), "login") + " that failed: " + what.reason
	}
	return ""
}

// ban bans addr for sshBanFor, after what it did (as failed said it). inRange says whether the
// address is in the house's range. It reports whether the address could be the user's, which is
// when the ban is worth a push.
func (g *sshGuard) ban(addr string, now time.Time, after string, inRange bool) (yours bool) {
	g.mu.Lock()
	defer g.mu.Unlock()
	a := g.addr(addr, now)
	a.failed, a.suspicious = nil, nil
	a.bannedAt, a.banned, a.banWhy = now, now.Add(sshBanFor), after
	g.bans = append(within(g.bans, now, sshStatsFor), now)
	g.yours = within(g.yours, now, sshStatsFor)
	yours = inRange || a.keyCame(now)
	if yours {
		g.yours = append(g.yours, now)
	}
	return yours
}

// unban lifts the ban of addr when it began at or before asked. It reports whether there was
// one.
func (g *sshGuard) unban(addr string, now, asked time.Time) bool {
	g.mu.Lock()
	defer g.mu.Unlock()
	a := g.addrs[addr]
	if a == nil || !now.Before(a.banned) || a.bannedAt.After(asked) {
		return false
	}
	a.banned, a.failed, a.suspicious = time.Time{}, nil, nil
	return true
}

// SSHBan is an address banned now, for /__devbox/status.
type SSHBan struct {
	Address string `json:"address"`
	Until   int64  `json:"until"` // Unix ms
	After   string `json:"after"` // what its connections did: "5 logins that failed: not a key of the server's own shell"
	House   bool   `json:"house"` // it is where the SSH host's name points: the house's own address
	// Yours: it could be the user's (a key that is let in came from it, or it is in the house's
	// range). A ban that is not is a stranger's: a scanner on the internet, and nothing to do.
	Yours bool `json:"yours"`
}

// stats are the counts of the last 24 hours, and the addresses banned now; house tells whether
// an address is the house's, inRange whether it is in the house's range.
func (g *sshGuard) stats(now time.Time, house, inRange func(string) bool) SSHStats {
	g.mu.Lock()
	defer g.mu.Unlock()
	g.failures, g.bans = within(g.failures, now, sshStatsFor), within(g.bans, now, sshStatsFor)
	g.yours = within(g.yours, now, sshStatsFor)
	stats := SSHStats{Failures: len(g.failures), Bans: len(g.bans), YoursBans: len(g.yours), BannedAddresses: []SSHBan{}}
	for addr, a := range g.addrs {
		if now.Before(a.banned) {
			stats.Banned++
			stats.BannedAddresses = append(stats.BannedAddresses, SSHBan{
				Address: addr, Until: a.banned.UnixMilli(), After: a.banWhy, House: house(addr),
				Yours: house(addr) || inRange(addr) || a.keyCame(now),
			})
		}
	}
	sort.Slice(stats.BannedAddresses, func(i, j int) bool {
		return stats.BannedAddresses[i].Address < stats.BannedAddresses[j].Address
	})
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

// forget drops the addresses that are neither banned nor connected nor recent nor trusted, and,
// if that is not enough, the ones seen least recently that are not connected.
func (g *sshGuard) forget(now time.Time) {
	var oldest string
	for addr, a := range g.addrs {
		trusted := !a.loggedIn.IsZero() && now.Sub(a.loggedIn) < sshTrustedFor
		if a.pending == 0 && !now.Before(a.banned) && !trusted && !a.keyCame(now) && now.Sub(a.seen) > sshBanWindow {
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

// plural is "1 login", "5 logins".
func plural(n int, word string) string {
	if n == 1 {
		return "1 " + word
	}
	return strconv.Itoa(n) + " " + word + "s"
}
