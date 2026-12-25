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
	Longer       bool   `json:"longer,omitempty"`       // the longer idle time of this day was said
	LongerIdleMs int    `json:"longerIdleMs,omitempty"` // only in the status: the idle time now, when it is longer than sleep.idle
}

// lastSave is what the sleep the VM is in counted for its save, until the pool says how much of it
// was written.
type lastSave struct {
	day     string
	before  uint64 // what the pool held just before the save
	counted uint64
}

// wroteToday returns the writes of the day it is now; the caller holds mu.
func (g *Gateway) wroteToday() SleepWrites {
	if day := g.now().Local().Format(time.DateOnly); g.writes.Day != day {
		return SleepWrites{Day: day}
	}
	return g.writes
}

// wroteLast is what the last measured save took, or 0; the caller holds mu.
func (g *Gateway) wroteLast() uint64 {
	if g.lastStop == nil {
		return 0
	}
	return g.lastStop.Wrote
}

// countSave adds a sleep that saved the VM's memory to the day's writes; the caller holds mu. As
// much as the save before it at first, or all of the memory, which is the most a save writes;
// [Gateway.settleSave] puts it right.
func (g *Gateway) countSave() {
	counted := g.pool.need
	if last := g.wroteLast(); last > 0 {
		counted = min(last, counted)
	}
	today := g.wroteToday()
	today.Bytes += counted
	today.Sleeps++
	g.writes = today
	g.saved = lastSave{day: today.Day, before: g.pool.space.Used, counted: counted}
	g.writeState(writesFile, g.writes)
}

// settleSave counts what the save under the sleeping VM takes in the pool instead of all of its
// memory: Incus leaves out what the VM does not use, and the pool may compress the rest, so the two
// can be far apart. Where the pool shows no difference (its driver cannot say, or not yet), the
// memory stays counted. The caller holds mu.
func (g *Gateway) settleSave() {
	last := &g.saved
	if last.counted == 0 || last.day != g.writes.Day || g.pool.space.Used <= last.before {
		return
	}
	wrote := g.pool.space.Used - last.before
	if wrote > g.pool.memory {
		return
	}
	if g.lastStop != nil && g.lastStop.Wrote != wrote {
		stop := *g.lastStop
		stop.Wrote = wrote
		g.lastStop = &stop
		g.writeState(lastStopFile, g.lastStop)
	}
	if wrote != last.counted {
		g.writes.Bytes = g.writes.Bytes - last.counted + wrote
		last.counted = wrote
		g.writeState(writesFile, g.writes)
	}
}

// sayLonger puts the longer idle time of a day into the history, once, when the VM is awake again;
// the caller holds mu.
func (g *Gateway) sayLonger(s *settings) {
	g.saved = lastSave{}
	if today := g.wroteToday(); today.Bytes >= writesOfADay && !today.Longer && s.host.Sleep.Mode == config.SleepStateful {
		g.writes.Longer = true
		g.writeState(writesFile, g.writes)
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
	today.Longer = false // the history's
	if s := g.settings(); s != nil {
		if limit := g.idleLimit(s); limit > s.idle {
			today.LongerIdleMs = int(limit.Milliseconds())
		}
	}
	return &today
}
