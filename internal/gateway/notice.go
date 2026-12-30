package gateway

import (
	"fmt"
	"strconv"
	"time"

	"github.com/prabhask5/devbox/internal/api"
)

// push tells the user's phone about devbox itself (ARCHITECTURE.md § In the devbox, Pushes), in
// the background: whoever tells holds the gateway's lock, and a notification may wait for the
// database. Without DevRex's database there is nobody to tell.
func (g *Gateway) push(title, body string) {
	if !g.devrexOn() {
		return
	}
	g.operations.Go(func() {
		g.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: title, Body: body, Path: "/devbox", Tag: title})
	})
}

// Every sleep is told once, as it begins or a minute before, and every wake that came from
// somewhere else than the device in the user's hand. They take each other's place, so their order
// counts: tell runs them one after another, and never while the lock is held. The caller holds mu.
func (g *Gateway) tell(one func()) {
	if !g.devrexOn() {
		return
	}
	g.toTell = append(g.toTell, one)
	if g.telling {
		return
	}
	g.telling = true
	g.operations.Go(func() {
		for {
			g.mu.Lock()
			if len(g.toTell) == 0 {
				g.telling = false
				g.mu.Unlock()
				return
			}
			next := g.toTell[0]
			g.toTell = g.toTell[1:]
			g.mu.Unlock()
			next()
		}
	})
}

const (
	goingTitle = "devbox is going to sleep"
	// powerTag is one for all of them: the newer takes the place of the older.
	powerTag = "power"
)

// tellIdle is the notification of an idle sleep's warning. A tap on it names the sleep it calls
// off, so that one that comes late does nothing. The caller holds mu.
func (g *Gateway) tellIdle(limit time.Duration, sleeps int64) {
	g.tell(func() {
		at, idle := g.api.Clock(time.UnixMilli(sleeps)), minutes(limit)
		g.api.Notify(api.Notice{
			Kind: api.NoticePower, Title: goingTitle, Tag: powerTag,
			Body: fmt.Sprintf("Idle for %s. It sleeps at %s. Tap to keep it awake.", idle, at),
			Path: "/devbox?sleeps=" + strconv.FormatInt(sleeps, 10),
			Later: &api.Notice{
				Kind: api.NoticePower, Title: "devbox is asleep", Tag: powerTag, Path: "/devbox",
				Body: fmt.Sprintf("Idle for %s, it went to sleep at %s.", idle, at),
			},
		})
	})
}

// tellGoing is the notification of a sleep that somebody asked for, on a device or not (""). The
// caller holds mu.
func (g *Gateway) tellGoing(body, device string) {
	at := g.now()
	g.tell(func() {
		g.api.Notify(api.Notice{
			Kind: api.NoticePower, Title: goingTitle, Body: body, Tag: powerTag, Path: "/devbox", Knows: []string{device},
			Later: &api.Notice{
				Kind: api.NoticePower, Title: "devbox is asleep", Tag: powerTag, Path: "/devbox", Knows: []string{device},
				Body: body + " That was at " + g.api.Clock(at) + ".",
			},
		})
	})
}

// tellNothing takes back what was not sent yet of a sleep that was called off. The caller holds mu.
func (g *Gateway) tellNothing() { g.tell(func() { g.api.Withdraw() }) }

// tellAwake is the notification of a wake, for all but the devices that asked for it. The caller
// holds mu.
func (g *Gateway) tellAwake(body string, wakers []string) {
	g.tell(func() {
		g.api.Notify(api.Notice{Kind: api.NoticePower, Title: "devbox is awake", Body: body, Tag: powerTag, Path: "/devbox", Knows: wakers})
	})
}

// said is how long something took, as a notification says it: "9 s", "1 min 12 s".
func said(d time.Duration) string {
	secs := wholeSecs(d)
	if secs < 60 {
		return strconv.Itoa(secs) + " s"
	}
	if secs%60 == 0 {
		return strconv.Itoa(secs/60) + " min"
	}
	return fmt.Sprintf("%d min %d s", secs/60, secs%60)
}

// minutes is a time without activity: "5 minutes".
func minutes(d time.Duration) string {
	n := max(1, int(d.Round(time.Minute).Minutes()))
	if n == 1 {
		return "1 minute"
	}
	return strconv.Itoa(n) + " minutes"
}

// devrexOn says whether DevRex is set up and its database open.
func (g *Gateway) devrexOn() bool { return g.devHost.Load() != nil && g.api != nil }
