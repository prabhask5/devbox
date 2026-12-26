package live_test

import (
	"context"
	"math/rand/v2"
	"path/filepath"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/live"
	"github.com/prabhask5/devbox/internal/store"
	"github.com/prabhask5/devbox/internal/sys"
)

func open(t *testing.T, path string, clock sys.Clock) *live.Hub {
	t.Helper()
	db, err := store.Open(context.Background(), path, live.Schema)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	hub, err := live.Open(context.Background(), db, clock)
	if err != nil {
		t.Fatal(err)
	}
	return hub
}

func take(t *testing.T, line *live.Line, n int) []devapi.Event {
	t.Helper()
	var got []devapi.Event
	for range n {
		select {
		case e, ok := <-line.C:
			if !ok {
				t.Fatalf("the line ended after %d of %d", len(got), n)
			}
			got = append(got, e)
		case <-time.After(5 * time.Second):
			t.Fatalf("only %d of %d came", len(got), n)
		}
	}
	return got
}

// Cut at random moments, a client that always says the last number it saw has every event once.
func TestADroppedConnectionLosesNoEvent(t *testing.T) {
	hub := open(t, filepath.Join(t.TempDir(), "g.db"), sys.SystemClock())
	const all = 3000
	last := hub.Last()
	first := last
	go func() {
		for i := range all {
			hub.Say("n", i)
			if i%97 == 0 {
				time.Sleep(time.Millisecond)
			}
		}
	}()
	want := 0
	for want < all {
		line, _, known := hub.Follow(last)
		if !known {
			// It fell too far behind, which is said: from here it reads again.
			line.Close()
			t.Fatalf("event %d was not kept", want)
		}
		for range 1 + rand.IntN(200) {
			if want == all {
				break
			}
			e, ok := <-line.C
			if !ok {
				break // too slow: it connects again
			}
			if e.N != last+1 {
				t.Fatalf("event %d came after %d", e.N, last)
			}
			last = e.N
			want++
		}
		line.Close()
	}
	if last != first+all {
		t.Fatalf("ended at %d, not %d", last, first+all)
	}
}

func TestWhatIsTooOldOrUnknownIsReadAgain(t *testing.T) {
	clock := sys.NewFakeClock(time.UnixMilli(1_798_000_000_000))
	hub := open(t, filepath.Join(t.TempDir(), "g.db"), clock)
	start := hub.Last()
	hub.Say("old", 1)
	clock.Advance(live.Kept + time.Minute)
	hub.Say("new", 2)
	for name, c := range map[string]struct {
		after int64
		known bool
	}{
		"before the oldest kept": {start, false},
		"the last but one":       {start + 1, true},
		"the last":               {start + 2, true},
		"one that never was":     {start + 50, false},
		"a client's first time":  {0, false},
	} {
		line, last, known := hub.Follow(c.after)
		line.Close()
		if known != c.known || last != start+2 {
			t.Errorf("%s: known %v, last %d", name, known, last)
		}
	}
}

func TestTheSequenceGoesOnAfterARestart(t *testing.T) {
	path := filepath.Join(t.TempDir(), "g.db")
	clock := sys.NewFakeClock(time.UnixMilli(1_798_000_000_000))
	hub := open(t, path, clock)
	hub.Say("a", 1)
	hub.Say("b", 2)
	seen := hub.Last() - 1
	if err := hub.Keep(context.Background()); err != nil {
		t.Fatal(err)
	}
	hub.Say("lost in the crash", 3)
	lost := hub.Last()

	again := open(t, path, clock)
	line, _, known := again.Follow(seen)
	defer line.Close()
	if !known {
		t.Fatal("what was kept is not known")
	}
	if e := take(t, line, 1)[0]; e.Kind != "b" || string(e.V) != "2" {
		t.Fatalf("got %+v", e)
	}
	// A client that saw what the crash lost reads everything again.
	if other, _, known := again.Follow(lost); known {
		t.Fatal("an event that was lost counts as seen")
	} else {
		other.Close()
	}
	again.Say("c", 4)
	if e := take(t, line, 1)[0]; e.N <= lost {
		t.Fatalf("the number %d was given out before", e.N)
	}
}

func TestAClientThatDoesNotReadIsLetGo(t *testing.T) {
	hub := open(t, filepath.Join(t.TempDir(), "g.db"), sys.SystemClock())
	line, _, _ := hub.Follow(hub.Last())
	for i := range 600 {
		hub.Say("n", i)
	}
	n := 0
	for range line.C {
		n++
	}
	if n == 0 || n >= 600 {
		t.Fatalf("it got %d", n)
	}
	line.Close() // twice is fine
}
