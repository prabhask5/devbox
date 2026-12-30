package gateway_test

import (
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/internal/sys"
)

// Each sleep writes the devbox's memory to the server's disk. Once the sleeps of a day wrote
// 100 GiB, the devbox sleeps after twice its idle time until midnight, and the history says so
// once; the next day it sleeps as ever.
func TestADayOfManySleepsMakesTheIdleTimeLongerUntilMidnight(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"0s\""))
	h.incus.SetPool("default", "zfs", "tank", 900<<30, 100<<30) // the fake devbox has 8 GiB of memory
	// The morning of a day, by the host's clock.
	local := h.clock.Now().Local()
	h.clock.Advance(time.Date(local.Year(), local.Month(), local.Day()+1, 6, 0, 0, 0, time.Local).Sub(local))
	h.awake()
	eventually(t, "the pool to be looked at", func() bool { p := h.status().Pool; return p != nil && p.SleepBytes == 8<<30 })
	for range 12 {
		<-h.gw.Sleep("test", false)
		<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
		h.wakeDone()
	}
	if w := h.status().Writes; w == nil || w.Sleeps != 12 || w.Bytes != 96<<30 || w.LongerIdleMs != 0 {
		t.Fatalf("after 12 sleeps: %+v", w)
	}
	<-h.gw.Sleep("test", false)
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	h.wakeDone()
	h.awake()
	longer := func() bool { idle := h.status().Idle; return idle != nil && idle.LimitMs == 30*60000 }
	eventually(t, "the longer idle time", longer)
	if w := h.status().Writes; w.LongerIdleMs != 30*60000 {
		t.Errorf("the status: %+v", w)
	}
	const said = "13 sleeps wrote about 104.0 GiB to the server's disk today: until midnight the devbox sleeps after 30 minutes idle instead of 15 minutes"
	if !hasDecision(h.decisions(), gateway.DecisionLonger, said) {
		t.Errorf("decisions: %+v", h.decisions())
	}
	h.advance(16 * time.Minute)
	never(t, "a sleep before the longer time", h.asleep)
	h.advance(15 * time.Minute)
	eventually(t, "the sleep after it", h.asleep)
	// Incus says that it sleeps a moment before the gateway counts it, and it belongs to this day.
	eventually(t, "that sleep to be counted", func() bool { w := h.status().Writes; return w != nil && w.Sleeps == 14 })

	// The next day.
	h.clock.Advance(24 * time.Hour)
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	h.wakeDone()
	h.awake()
	eventually(t, "the usual idle time", func() bool { idle := h.status().Idle; return idle != nil && idle.LimitMs == 15*60000 })
	if w := h.status().Writes; w != nil {
		t.Errorf("a new day: %+v", w)
	}
	h.advance(16 * time.Minute)
	eventually(t, "the sleep of the new day", h.asleep)
}

// What is counted is what the save takes in the pool, once the pool says it: Incus leaves out what
// the devbox does not use of its memory. More than all of it is somebody else's writing.
func TestASaveCountsForWhatItTookInThePool(t *testing.T) {
	h := start(t, withFakeClock())
	const used = 100 << 30
	h.incus.SetPool("default", "zfs", "tank", 900<<30, used)
	h.awake()
	eventually(t, "the pool to be looked at", func() bool { p := h.status().Pool; return p != nil && p.SleepBytes == 8<<30 })
	bytes := func(want int) func() bool {
		return func() bool { w := h.status().Writes; return w != nil && w.Bytes == uint64(want) }
	}
	<-h.gw.Sleep("test", false)
	h.incus.SetPool("default", "zfs", "tank", 900<<30, used+2<<30)
	h.advance(time.Hour)
	eventually(t, "the save to count for 2 GiB", bytes(2<<30))
	h.incus.SetPool("default", "zfs", "tank", 900<<30, used+50<<30)
	h.advance(time.Hour)
	never(t, "another program's writes to count", func() bool { return !bytes(2 << 30)() })
	if stop := h.status().LastStop; stop == nil || stop.Wrote != 2<<30 {
		t.Errorf("the last stop: %+v", stop)
	}
	// The next save counts for as much until it is measured itself.
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	h.wakeDone()
	<-h.gw.Sleep("test", false)
	eventually(t, "the second save", func() bool { w := h.status().Writes; return w != nil && w.Sleeps == 2 })
	if w := h.status().Writes; w.Bytes != 4<<30 {
		t.Errorf("after the second save: %+v", w)
	}
}

// The day's writes outlive a restart of the gateway, which every update brings; a devbox that
// shuts down writes none.
func TestTheDaysWritesAreKeptAndAShutdownWritesNone(t *testing.T) {
	h := start(t)
	h.incus.SetPool("default", "zfs", "tank", 900<<30, 100<<30)
	h.awake()
	eventually(t, "the pool to be looked at", func() bool { p := h.status().Pool; return p != nil && p.SleepBytes == 8<<30 })
	<-h.gw.Sleep("test", false)
	h.shutdown()
	h.run(sys.SystemClock(), testTimings())
	if w := h.status().Writes; w == nil || w.Sleeps != 1 || w.Bytes != 8<<30 {
		t.Errorf("after a restart: %+v", w)
	}

	off := start(t, withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nmode = \"shutdown\""))
	off.awake()
	<-off.gw.Sleep("test", false)
	if w := off.status().Writes; w != nil {
		t.Errorf("a shutdown wrote %+v", w)
	}
}
