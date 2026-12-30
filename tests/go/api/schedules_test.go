package api_test

import (
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/devapi"
)

func eventually(t *testing.T, what string, f func() bool) {
	t.Helper()
	for end := time.Now().Add(5 * time.Second); time.Now().Before(end); time.Sleep(5 * time.Millisecond) {
		if f() {
			return
		}
	}
	t.Fatalf("timed out waiting for %s", what)
}

// devrexd is the part of it a schedule needs: its events, and what starts a session.
type devrexd struct {
	mu      sync.Mutex
	started []string
	refuse  int
	said    chan string // what the page's side hears on its events
	answers chan string
}

func (w *world) devrexd() *devrexd {
	d := &devrexd{said: make(chan string, 8), answers: make(chan string, 8)}
	w.inner.HandleFunc("GET /events", func(rw http.ResponseWriter, r *http.Request) {
		c, err := websocket.Accept(rw, r, nil)
		if err != nil {
			return
		}
		defer c.CloseNow()
		ctx := c.CloseRead(r.Context())
		tick := time.NewTicker(20 * time.Millisecond)
		defer tick.Stop()
		for {
			text := `{"k":"beat"}`
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
			case text = <-d.said:
			}
			if c.Write(ctx, websocket.MessageText, []byte(text)) != nil {
				return
			}
		}
	})
	w.inner.HandleFunc("POST /sessions", func(rw http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		d.mu.Lock()
		defer d.mu.Unlock()
		if d.refuse != 0 {
			devapi.Refuse(rw, d.refuse, map[bool]string{true: devapi.CodeLine, false: devapi.CodeWrong}[d.refuse == 502], "No.")
			return
		}
		d.started = append(d.started, r.Header.Get("X-Devbox-Schedule")+" "+string(body))
		devapi.Write(rw, http.StatusOK, map[string]string{"id": "s1"})
	})
	w.inner.HandleFunc("POST /gateway/{id}", func(rw http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		d.answers <- r.PathValue("id") + " " + string(body)
		devapi.Write(rw, http.StatusOK, nil)
	})
	return d
}

func (d *devrexd) all() []string {
	d.mu.Lock()
	defer d.mu.Unlock()
	return append([]string{}, d.started...)
}

func TestWhenAScheduleRuns(t *testing.T) {
	york, _ := time.LoadLocation("America/New_York")
	day := func(n int) *int { return &n }
	for _, c := range []struct {
		s         devapi.Schedule
		now, want string
	}{
		{devapi.Schedule{Repeat: "daily", At: "08:30"}, "2026-12-25 08:29", "2026-12-25 08:30"},
		{devapi.Schedule{Repeat: "daily", At: "08:30"}, "2026-12-25 08:30", "2026-12-26 08:30"},
		{devapi.Schedule{Repeat: "once", At: "23:00"}, "2026-12-31 23:30", "2027-01-01 23:00"},
		{devapi.Schedule{Repeat: "weekdays", At: "09:00"}, "2026-12-25 10:00", "2026-12-28 09:00"}, // a Friday
		{devapi.Schedule{Repeat: "weekly", At: "09:00", Day: day(5)}, "2026-12-25 10:00", "2027-01-01 09:00"},
		{devapi.Schedule{Repeat: "weekly", At: "09:00", Day: day(0)}, "2026-12-25 10:00", "2026-12-27 09:00"},
		// The clock goes forward over it: an hour later, that day. And back: once.
		{devapi.Schedule{Repeat: "daily", At: "02:30"}, "2026-03-07 03:00", "2026-03-08 03:30"},
		{devapi.Schedule{Repeat: "daily", At: "01:30"}, "2026-11-01 00:30", "2026-11-01 01:30"},
	} {
		c.s.On = true
		now, _ := time.ParseInLocation("2006-01-02 15:04", c.now, york)
		if got := api.Next(c.s, york, now).Format("2006-01-02 15:04"); got != c.want {
			t.Errorf("%s at %s after %s: %s, not %s", c.s.Repeat, c.s.At, c.now, got, c.want)
		}
	}
	if !api.Next(devapi.Schedule{Repeat: "daily", At: "08:30"}, york, time.Now()).IsZero() {
		t.Error("one that is off runs")
	}
}

// A schedule that is due wakes devbox, and its session starts once devrexd is there: once,
// whatever happened in between.
func TestAScheduleWakesDevboxAndBeginsItsSession(t *testing.T) {
	w := start(t)
	d := w.devrexd()
	b := w.browser(mac)
	b.arrive("KEY")
	at := w.clock.Now().UTC().Add(2 * time.Minute).Format("15:04")
	bad := b.want(400, "POST", "schedules", map[string]any{"agent": "cc", "text": "Look", "repeat": "weekly", "at": at, "on": true})
	if text := bad["error"].(map[string]any)["message"]; text != "A weekly schedule needs its day." {
		t.Errorf("refused with %v", text)
	}
	made := b.want(200, "POST", "schedules", map[string]any{"agent": "cc", "text": "Look at the nightly run\nand fix it", "repeat": "daily", "at": at, "on": true, "repo": "app", "zone": "UTC"})
	id := made["id"].(string)
	if made["title"] != "Look at the nightly run" || made["next"] == nil {
		t.Fatalf("made: %v", made)
	}
	time.Sleep(50 * time.Millisecond)
	if w.box.done() != "" || len(d.all()) != 0 {
		t.Fatalf("it ran before its time: %s", w.box.done())
	}
	w.clock.Advance(3 * time.Minute)
	eventually(t, "devbox to be woken", func() bool {
		return w.box.done() == "wake: The schedule “Look at the nightly run” (the schedule “Look at the nightly run”)"
	})
	// The wake takes a while, and is asked for once.
	w.box.set("waking")
	w.clock.Advance(time.Minute)
	time.Sleep(50 * time.Millisecond)
	w.box.set("awake")
	w.api.PowerChanged()
	eventually(t, "its session", func() bool { return len(d.all()) == 1 })
	if got := d.all()[0]; !strings.HasPrefix(got, id+" ") || !strings.Contains(got, `"repo":"app"`) || !strings.Contains(got, `"text":"Look at the nightly run\nand fix it"`) {
		t.Errorf("devrexd got %s", got)
	}
	time.Sleep(50 * time.Millisecond)
	list := b.want(200, "GET", "schedules", nil)["list"].([]any)[0].(map[string]any)
	next := time.UnixMilli(int64(list["next"].(float64)))
	if len(d.all()) != 1 || w.box.done() != "wake: The schedule “Look at the nightly run” (the schedule “Look at the nightly run”)" || next.Sub(w.clock.Now()) < 23*time.Hour || list["last"] == nil {
		t.Errorf("after it: %v, %v, %s", list, d.all(), w.box.done())
	}

	// Off: nothing. Now, by hand: at once. devrexd does not answer: again after a moment.
	b.want(200, "PUT", "schedules/"+id, map[string]any{"agent": "cx", "title": "Nightly", "text": "Look", "repeat": "daily", "at": at, "on": false})
	w.clock.Advance(48 * time.Hour)
	time.Sleep(50 * time.Millisecond)
	if len(d.all()) != 1 {
		t.Error("one that is off ran")
	}
	d.mu.Lock()
	d.refuse = 502
	d.mu.Unlock()
	b.want(200, "POST", "schedules/"+id+"/run", nil)
	time.Sleep(30 * time.Millisecond)
	d.mu.Lock()
	d.refuse = 0
	d.mu.Unlock()
	w.clock.Advance(20 * time.Second)
	eventually(t, "the second try", func() bool { return len(d.all()) == 2 })
	b.want(200, "DELETE", "schedules/"+id, nil)
	b.want(404, "DELETE", "schedules/"+id, nil)
	b.want(404, "POST", "schedules/"+id+"/run", nil)
}

func TestAnAgentSchedulesFromItsSession(t *testing.T) {
	w := start(t)
	d := w.devrexd()
	b := w.browser(mac)
	b.arrive("KEY")
	w.box.set("awake")
	w.api.PowerChanged()
	ask := func(what, v string) string {
		t.Helper()
		d.said <- `{"k":"ask-gateway","v":{"id":"q1","what":"` + what + `","v":` + v + `}}`
		select {
		case got := <-d.answers:
			body, _ := strings.CutPrefix(got, "q1 ")
			var said devapi.Said
			var p devapi.Problem
			_ = errors.Join(json.Unmarshal([]byte(body), &said), json.Unmarshal([]byte(body), &p))
			return said.Text + p.Text
		case <-time.After(5 * time.Second):
			t.Fatal("no answer")
		}
		return ""
	}
	if got := ask("schedule-list", "{}"); got != "Nothing is scheduled.\n" {
		t.Errorf("list: %q", got)
	}
	if got := ask("schedule-add", `{"text":"Check the docs","at":"25:00","repeat":"daily","agent":"cc"}`); got != "A time is hours and minutes, like 08:30." {
		t.Errorf("a wrong time: %q", got)
	}
	got := ask("schedule-add", `{"text":"Check the docs","at":"08:30","repeat":"weekdays","agent":"cc","repo":"app"}`)
	if !strings.HasPrefix(got, "Scheduled as ") || !strings.Contains(got, ": Check the docs, next ") {
		t.Errorf("add: %q", got)
	}
	id := strings.Fields(got)[2]
	if got := ask("schedule-list", "{}"); !strings.Contains(got, "Check the docs, weekdays at 08:30, next ") {
		t.Errorf("list: %q", got)
	}
	if got := ask("schedule-remove", `{"id":"`+strings.TrimSuffix(id, ":")+`"}`); got != "Removed.\n" {
		t.Errorf("remove: %q", got)
	}
	if got := ask("machine", "{}"); !strings.Contains(got, "may need an update") {
		t.Errorf("what it does not know: %q", got)
	}
}

// An agent's schedule is in the user's time zone: the one a page said last, and on a server from
// before that was a setting of its own, the one that is kept there, before any page is opened.
func TestAnAgentsScheduleKeepsTheUsersZone(t *testing.T) {
	w := start(t)
	w.sql(`INSERT INTO settings (key, v) VALUES ('quiet', '{"on":true,"from":"22:00","to":"07:00","zone":"America/New_York"}')`)
	d := w.devrexd()
	b := w.browser(mac)
	b.arrive("KEY")
	w.box.set("awake")
	w.api.PowerChanged()
	add := func() string {
		t.Helper()
		d.said <- `{"k":"ask-gateway","v":{"id":"q1","what":"schedule-add","v":{"text":"x","at":"08:30","repeat":"daily","agent":"cc"}}}`
		select {
		case got := <-d.answers:
			return got
		case <-time.After(5 * time.Second):
			t.Fatal("no answer")
		}
		return ""
	}
	zoneIn := func(name string) string {
		where, err := time.LoadLocation(name)
		if err != nil {
			t.Fatal(err)
		}
		return time.Date(2027, 1, 4, 8, 30, 0, 0, where).Format("15:04 MST")
	}
	w.clock.Advance(time.Until(time.Date(2027, 1, 4, 12, 0, 0, 0, time.UTC)))
	if got := add(); !strings.Contains(got, zoneIn("America/New_York")) {
		t.Errorf("on the server as it was: %s", got)
	}
	if v := b.want(200, "GET", "settings", nil); v["zone"] != "America/New_York" || v["quiet"] != nil {
		t.Errorf("what a page is told: %v", v)
	}
	b.want(200, "PATCH", "settings", map[string]any{"zone": "Asia/Tokyo"})
	if got := add(); !strings.Contains(got, zoneIn("Asia/Tokyo")) {
		t.Errorf("after a page in another zone: %s", got)
	}
}
