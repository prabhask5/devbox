package gateway

import (
	"fmt"
	"time"

	"github.com/prabhask5/devbox/internal/config"
	"github.com/prabhask5/devbox/internal/pool"
)

const (
	// writesFile is what the sleeps of a day wrote, in the gateway's state.
	writesFile = "sleep-writes.json"
	// writesOfADay is what the sleeps of a day may write before the VM sleeps later: an SSD wears
	// with what is written, and each sleep writes the VM's memory.
	writesOfADay = 100 * pool.GiB
)

// SleepWrites is what the sleeps since midnight wrote to the server's disk, and the longer idle
// time until the next midnight once that was too much.
type SleepWrites struct {
	Day          string `json:"day"` // 2006-01-02, by the host's clock
	Bytes        uint64 `json:"bytes"`
	Sleeps       int    `json:"sleeps"`
	LongerIdleMs int    `json:"longerIdleMs,omitempty"` // only in the status: the idle time now, when it is longer than sleep.idle
}

// wroteToday returns the writes of the day it is now; the caller holds mu.
func (g *Gateway) wroteToday() SleepWrites {
	if day := g.now().Local().Format(time.DateOnly); g.writes.Day != day {
		return SleepWrites{Day: day}
	}
	return g.writes
}

// countSave adds a sleep that saved the VM's memory to the day's writes; the caller holds mu.
func (g *Gateway) countSave(s *settings) {
	before := g.wroteToday()
	g.writes = SleepWrites{Day: before.Day, Bytes: before.Bytes + g.pool.need, Sleeps: before.Sleeps + 1}
	g.writeState(writesFile, g.writes)
	if before.Bytes < writesOfADay && g.writes.Bytes >= writesOfADay && s.host.Sleep.Mode == config.SleepStateful {
		g.decide(DecisionLonger, fmt.Sprintf("%d sleeps wrote about %s to the server's disk today: until midnight the devbox sleeps after %s idle instead of %s",
			g.writes.Sleeps, gib(g.writes.Bytes), waited(2*s.idle), waited(s.idle)))
	}
}

// idleLimit is how long the VM is idle before it sleeps: sleep.idle, and twice that for the rest
// of a day whose sleeps wrote too much; the caller holds mu.
func (g *Gateway) idleLimit(s *settings) time.Duration {
	if s.host.Sleep.Mode == config.SleepStateful && g.wroteToday().Bytes >= writesOfADay {
		return 2 * s.idle
	}
	return s.idle
}

// idleLimitNow is [Gateway.idleLimit] for a caller that does not hold mu.
func (g *Gateway) idleLimitNow(s *settings) time.Duration {
	g.mu.Lock()
	defer g.mu.Unlock()
	return g.idleLimit(s)
}

// sleepWrites is the day's writes for the status, or nil before the first sleep of a day; the
// caller holds mu.
func (g *Gateway) sleepWrites() *SleepWrites {
	today := g.wroteToday()
	if today.Sleeps == 0 {
		return nil
	}
	if s := g.settings(); s != nil {
		if limit := g.idleLimit(s); limit > s.idle {
			today.LongerIdleMs = int(limit.Milliseconds())
		}
	}
	return &today
}
