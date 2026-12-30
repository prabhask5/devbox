package gateway_test

import (
	"fmt"
	"net/http"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/gateway"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

// Notifications of a sleep and of a wake (ARCHITECTURE.md § In the devbox, Which notifications
// there are): one for each sleep, and one for each wake that came from somewhere else.

// onDevice is one more device of the user's, signed in with the passcode, which takes notifications.
type onDevice struct {
	h  *harness
	in requestOption
	at string
}

func (h *harness) device(name, agent string) *onDevice {
	h.t.Helper()
	h.signIn() // which chooses the passcode
	from := func(r *http.Request) {
		r.Header.Set("Origin", "https://"+devHost)
		r.Header.Set("User-Agent", agent)
	}
	done := h.do("POST", devHost, "/api/v1/auth/passcode", `{"passcode":"246810"}`, from, jsonBody)
	if done.code != 200 {
		h.t.Fatalf("%s is not in: %d %s", name, done.code, done.body)
	}
	key := cookieFrom(h.t, done, "devbox_in")
	d := &onDevice{h: h, in: func(r *http.Request) { from(r); r.Header.Add("Cookie", key) }, at: "https://web.push.apple.com/Q" + name}
	h.subscribe(d.at, d.in)
	return d
}

func (d *onDevice) press(what string) response {
	d.h.t.Helper()
	return d.h.do("POST", devHost, "/api/v1/power/"+what, "", d.in)
}

// heard is what it was told of sleep and wake.
func (d *onDevice) heard() []string {
	return slices.DeleteFunc(d.h.phone.Got(d.at), func(n string) bool {
		return !strings.HasPrefix(n, "devbox is going to sleep |") && !strings.HasPrefix(n, "devbox is awake |") && !strings.HasPrefix(n, "devbox is asleep |")
	})
}

// hears waits until it was told n of them, and that no more come.
func (d *onDevice) hears(what string, n int) []string {
	d.h.t.Helper()
	eventually(d.h.t, what, func() bool { return len(d.heard()) >= n })
	time.Sleep(60 * time.Millisecond)
	if got := d.heard(); len(got) != n {
		d.h.t.Fatalf("%s: %q, want %d", what, got, n)
	}
	return d.heard()
}

const (
	aMac     = "Mozilla/5.0 (Macintosh) Version/26.0 Safari/605.1.15"
	anIPhone = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) Version/26.0 Mobile/15E148 Safari/604.1"
)

func TestAnIdleSleepIsToldAMinuteBeforeAndOnce(t *testing.T) {
	r := reach(t, gateway.LifeCountdown, "")
	h := r.h
	phone := h.device("Phone", anIPhone)
	warn := func() string {
		t.Helper()
		h.clock.Advance(14*time.Minute + 30*time.Second)
		r.reached(gateway.LifeWarning)
		return time.UnixMilli(h.power(h.owner.dev).Sleeps).Local().Format("15:04")
	}
	at := warn()
	sleeps := h.power(h.owner.dev).Sleeps
	want := fmt.Sprintf("devbox is going to sleep | Idle for 15 minutes. It sleeps at %s. Tap to keep it awake. | /devbox?sleeps=%d", at, sleeps)
	if got := phone.hears("the warning", 1)[0]; got != want {
		t.Errorf("%s\nwant\n%s", got, want)
	}

	// Kept awake: nothing more. The next warning is another sleep's.
	phone.press("stay")
	r.reached(gateway.LifeCountdown)
	phone.hears("nothing of the sleep that was called off", 1)
	at = warn()
	if got := phone.hears("the next warning", 2)[1]; !strings.Contains(got, "It sleeps at "+at+".") {
		t.Errorf("the next: %s", got)
	}
	h.clock.Advance(61 * time.Second)
	r.release("maintain")
	r.release("look")
	r.release("save")
	r.reached(gateway.LifeAsleep)
	phone.hears("nothing more of that sleep", 2)
}

func TestASleepThatWasAskedForSaysByWhat(t *testing.T) {
	for _, c := range []struct {
		name, want string
		ask        func(*lifeRun, *onDevice)
		itself     bool // the device that pressed is told nothing
	}{
		{"on a device", "Put to sleep by iPhone.", func(_ *lifeRun, d *onDevice) { d.press("sleep") }, true},
		{"with a token", "Put to sleep by the API token “Script”.", func(r *lifeRun, _ *onDevice) { r.h.withToken("Script", "sleep") }, false},
		{"on the server", "Put to sleep by “devbox sleep” on the server.", func(r *lifeRun, _ *onDevice) { r.sleepOnHost(false) }, false},
		{"on the server, by moi", "Put to sleep by “moi devbox sleep” on the server.", func(r *lifeRun, _ *onDevice) { r.requestSleep(false, "moi (devbox-core 2.10.0)") }, false},
		{"in devbox", "Put to sleep by “devbox sleep” in a terminal of devbox.", func(r *lifeRun, _ *onDevice) { r.event("`devbox sleep` in the devbox") }, false},
	} {
		t.Run(c.name, func(t *testing.T) {
			r := reach(t, gateway.LifeCountdown, "")
			phone, mac := r.h.device("Phone", anIPhone), r.h.device("Mac", aMac)
			c.ask(r, phone)
			r.release("maintain")
			r.release("look")
			r.release("save")
			r.reached(gateway.LifeAsleep)
			want := "devbox is going to sleep | " + c.want + " | /devbox"
			if got := mac.hears("the sleep", 1)[0]; got != want {
				t.Errorf("%s, want %s", got, want)
			}
			phone.hears("the sleep, on the phone", map[bool]int{true: 0, false: 1}[c.itself])
		})
	}
}

// withToken presses with a token of the API.
func (h *harness) withToken(name, what string) {
	h.t.Helper()
	var made struct{ Token string }
	h.do("POST", devHost, "/api/v1/tokens", `{"name":"`+name+`"}`, h.signIn().dev, jsonBody).json(h.t, &made)
	if resp := h.do("POST", devHost, "/api/v1/power/"+what, "", header("Authorization", "Bearer "+made.Token)); resp.code != 202 {
		h.t.Fatalf("%s with a token: %d %s", what, resp.code, resp.body)
	}
}

func TestAWakeIsToldToTheOtherDevices(t *testing.T) {
	asleep := func(t *testing.T) (r *harness, a, b, c *onDevice) {
		h := start(t, stoppedVM(true))
		h.incus.SetDelays(60*time.Millisecond, 0)
		a, b, c = h.device("A", aMac), h.device("B", aMac), h.device("C", anIPhone) // two have the same name
		eventually(t, "devbox to be seen asleep", func() bool { return h.power(a.in).State == "asleep" })
		return h, a, b, c
	}
	const byMac = "devbox is awake | Woken by Mac in 1 s. | /devbox"

	t.Run("by a device", func(t *testing.T) {
		h, a, b, c := asleep(t)
		a.press("wake")
		h.wakeDone()
		for _, d := range []*onDevice{b, c} {
			if got := d.hears("the wake", 1)[0]; got != byMac {
				t.Errorf("%s, want %s", got, byMac)
			}
		}
		a.hears("nothing of its own press", 0)
	})
	t.Run("by two at once", func(t *testing.T) {
		h, a, b, c := asleep(t)
		a.press("wake")
		c.press("wake")
		h.wakeDone()
		b.hears("the wake", 1)
		a.hears("nothing of its own press", 0)
		c.hears("nothing of its own press", 0)
	})
	t.Run("by a token", func(t *testing.T) {
		h, a, b, _ := asleep(t)
		h.withToken("Script", "wake")
		h.wakeDone()
		a.hears("the wake", 1)
		if got := b.hears("the wake", 1)[0]; got != "devbox is awake | Woken by the API token “Script” in 1 s. | /devbox" {
			t.Error(got)
		}
	})
	t.Run("by a schedule", func(t *testing.T) {
		h, a, _, _ := asleep(t)
		<-h.gw.RequestWake("app", api.By{Cause: "The schedule “Morning check”", Name: "the schedule “Morning check”"})
		if got := a.hears("the wake", 1)[0]; got != "devbox is awake | Woken by the schedule “Morning check” in 1 s. | /devbox" {
			t.Error(got)
		}
	})
	t.Run("on the server", func(t *testing.T) {
		h, a, _, _ := asleep(t)
		h.incus.SetInstance("devbox", "Running", false)
		if got := a.hears("the wake", 1)[0]; got != "devbox is awake | Started on the server itself: by a command there, or a backup. | /devbox" {
			t.Error(got)
		}
	})
	t.Run("that fails", func(t *testing.T) {
		h, a, b, _ := asleep(t)
		h.incus.Fail(incusfake.FailStart, "no space left on device")
		a.press("wake")
		if w := h.wakeDone(); w.Error == nil {
			t.Fatal("the wake did not fail")
		}
		b.hears("nothing of a wake that failed", 0)
	})
	t.Run("of one that runs", func(t *testing.T) {
		h := start(t)
		h.awake()
		a, b := h.device("A", aMac), h.device("B", aMac)
		a.press("wake")
		<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
		b.hears("nothing where nothing woke", 0)
	})
	t.Run("seen by a gateway that starts", func(t *testing.T) {
		h := start(t)
		h.awake()
		a := h.device("A", aMac)
		h.shutdown()
		h.run(sysClock(), testTimings())
		h.awake()
		a.hears("nothing of a restart", 0)
	})
}

// The user was active while the memory was saved: the wake that follows is no news.
func TestAWakeAfterActivityDuringTheSaveIsNotTold(t *testing.T) {
	r := reach(t, gateway.LifeSaving, "")
	phone := r.h.device("Phone", anIPhone)
	r.h.types()
	eventually(t, "the typing to be heard", func() bool {
		p := r.h.power(phone.in)
		return p.Down != nil && p.Down.Again
	})
	r.release("save")
	r.reached(gateway.LifeCountdown)
	phone.hears("nothing", 0)
}

func TestTheTapOnTheWarningKeepsDevboxAwake(t *testing.T) {
	tap := func(d *onDevice, sleeps int64) bool {
		d.h.t.Helper()
		var said struct{ Kept bool }
		d.h.do("POST", devHost, fmt.Sprintf("/api/v1/power/stay?sleeps=%d", sleeps), "", d.in).json(d.h.t, &said)
		return said.Kept
	}
	t.Run("during the warning", func(t *testing.T) {
		r := reach(t, gateway.LifeWarning, "")
		phone := r.h.device("Phone", anIPhone)
		sleeps := r.h.power(phone.in).Sleeps
		if tap(phone, sleeps-60_000) {
			t.Error("a tap on the notification of an earlier sleep called this one off")
		}
		r.reached(gateway.LifeWarning)
		// Opening the page reads, and that is no activity.
		r.h.get(devHost, "/devbox", page, phone.in)
		r.h.get(devHost, "/api/v1/power", phone.in)
		r.reached(gateway.LifeWarning)
		if !tap(phone, sleeps) {
			t.Error("it was not kept awake")
		}
		r.reached(gateway.LifeCountdown)
	})
	t.Run("during the maintenance", func(t *testing.T) {
		r := reach(t, gateway.LifeWarning, "")
		phone := r.h.device("Phone", anIPhone)
		sleeps := r.h.power(phone.in).Sleeps
		r.h.clock.Advance(61 * time.Second)
		r.reached(gateway.LifeMaintenance)
		if !tap(phone, sleeps) {
			t.Error("it was not kept awake")
		}
		r.release("maintain")
		r.reached(gateway.LifeCountdown)
	})
	t.Run("during the save and after it", func(t *testing.T) {
		r := reach(t, gateway.LifeWarning, "")
		phone := r.h.device("Phone", anIPhone)
		sleeps := r.h.power(phone.in).Sleeps
		r.h.incus.HoldStops(r.save)
		r.h.clock.Advance(61 * time.Second)
		r.release("maintain")
		r.release("look")
		r.reached(gateway.LifeSaving)
		if tap(phone, sleeps) {
			t.Error("a save cannot be called off")
		}
		r.release("save")
		r.reached(gateway.LifeAsleep)
		if tap(phone, sleeps) {
			t.Error("it is asleep")
		}
		never(t, "a wake", func() bool { return r.life() != gateway.LifeAsleep })
	})
}
