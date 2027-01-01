package api_test

import (
	"bytes"
	"context"
	"fmt"
	"log/slog"
	"net/http"
	"net/netip"
	"slices"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/tests/fakes/relay"
)

// withApp is a DevRex, somebody who is signed in, and an iPhone app with the relay it came from.
func withApp(t *testing.T) (w *world, b, a *browser, r *relay.Relay, id string) {
	t.Helper()
	w = start(t)
	r = relay.New(t)
	w.close()
	w.relays = r
	w.open()
	b = w.browser(mac)
	b.arrive("KEY")
	a, made := b.app("iPhone app")
	r.Sender = a.want(200, "GET", "instance", nil)["push_key"].(string)
	return w, b, a, r, made["id"].(string)
}

// registers has the app say where it is reached.
func (b *browser) registers(r *relay.Relay, more map[string]any) string {
	b.w.t.Helper()
	at := r.Address()
	b.want(200, "POST", "push/app", registration(r, at, more))
	return at
}

func registration(r *relay.Relay, at string, more map[string]any) map[string]any {
	in := map[string]any{"endpoint": at}
	if k := more["kind"]; k == nil || k == "device" {
		in["keys"] = r.Keys()
	}
	for k, v := range more {
		in[k] = v
	}
	return in
}

func (w *world) phones(where string) (n int) {
	w.t.Helper()
	if err := w.db.QueryRowContext(w.t.Context(), `SELECT count(*) FROM app_phones WHERE `+where).Scan(&n); err != nil {
		w.t.Fatal(err)
	}
	return n
}

// rings is what the list of tokens says of one.
func (b *browser) rings(id string) any {
	b.w.t.Helper()
	for _, x := range b.want(200, "GET", "tokens", nil)["list"].([]any) {
		if x := x.(map[string]any); x["id"] == id {
			return x["rings"]
		}
	}
	return nil
}

func TestAnIPhoneAppRegistersAndGoesWithItsToken(t *testing.T) {
	w, b, a, r, id := withApp(t)
	c, _ := b.app("another")
	if v := b.want(200, "GET", "push", nil); v["key"] != r.Sender {
		t.Errorf("a browser is given %v", v)
	}
	if b.rings(id) != false {
		t.Error("it rings before it registered")
	}
	// What this gateway does not know is no reason to refuse it: the app may be newer.
	at := a.registers(r, map[string]any{"wants": []string{"needs", "later"}, "colour": 7})
	a.want(200, "POST", "push/app", registration(r, at, nil))
	a.registers(r, map[string]any{"kind": "activity", "about": "session:s1"})
	if w.phones("1") != 2 || b.rings(id) != true {
		t.Errorf("%d registrations, and it rings: %v", w.phones("1"), b.rings(id))
	}
	key := strings.TrimPrefix(at, "https://"+relay.Host)
	for _, wrong := range []map[string]any{
		{"endpoint": "https://web.push.apple.com/x"},
		{"endpoint": "http://" + relay.Host + key},
		{"endpoint": "https://" + relay.Host + ":8443" + key},
		{"endpoint": "https://me@" + relay.Host + key},
		{"endpoint": "https://127.0.0.1" + key},
		{"endpoint": "https://2130706433" + key},
		{"endpoint": "https://localhost" + key},
		{"endpoint": at + "/x"},
		{"endpoint": at + "?x=1"},
		{"keys": nil},
		{"keys": map[string]string{"p256dh": "x", "auth": "x"}},
		{"kind": "watch"},
		{"wants": "needs"},
		{"wants": make([]string, 51)},
		{"about": "session:s1"},
		{"kind": "activity"},
	} {
		a.want(400, "POST", "push/app", registration(r, at, wrong))
	}
	// A browser has notifications of its own, and one app takes nothing of another's away.
	b.want(403, "POST", "push/app", registration(r, at, nil))
	b.want(403, "DELETE", "push/app", map[string]string{"endpoint": at})
	b.want(403, "POST", "push/app/test", map[string]string{})
	c.want(200, "DELETE", "push/app", map[string]string{"endpoint": at})
	if w.phones("1") != 2 {
		t.Error("another app took it away")
	}
	// The oldest of its own go, and nothing of another's; and all of them together have an end.
	c.registers(r, nil)
	for range 6 {
		a.registers(r, nil)
	}
	for range 20 {
		a.registers(r, map[string]any{"kind": "activity", "about": "session:s1"})
	}
	if d, s := w.phones("kind = 'device'"), w.phones("kind = 'activity'"); d != 5 || s != 16 {
		t.Errorf("there are %d and %d", d, s)
	}
	last := a.registers(r, nil)
	for range 200 - w.phones("1") {
		w.sql(`INSERT INTO app_phones SELECT hex(randomblob(20)), 'activity', '', '', 'null', 'x', app, made FROM app_phones WHERE endpoint = ?`, last)
	}
	c.want(409, "POST", "push/app", registration(r, r.Address(), nil))
	a.want(200, "POST", "push/app", registration(r, last, nil))
	b.want(200, "DELETE", "tokens/"+id, nil)
	if n := w.phones("1"); n != 1 {
		t.Errorf("after the token was stopped there are %d", n)
	}
}

// What goes to a browser goes to an iPhone app: the same words, by the same settings, of what it wants.
func TestAnIPhoneAppIsToldWhatABrowserIsTold(t *testing.T) {
	w, b, a, r, id := withApp(t)
	b.takes(onMac)
	all := a.registers(r, nil)
	power := a.registers(r, map[string]any{"wants": []string{"power"}})

	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "Fix the login", Body: strings.Repeat("<Which> & ", 900), Path: "/sessions/s1", Tag: "s1"})
	eventually(t, "the question", func() bool { return len(r.Got(all)) == 1 && len(w.services.Got(onMac)) == 1 })
	g := r.Got(all)[0]
	body, _ := g.Says["body"].(string)
	if g.Says["title"] != "Fix the login" || !strings.HasSuffix(body, "…") || g.Size < 1500 || g.Says["url"] != "/sessions/s1" || g.Says["kind"] != "needs" || g.Says["about"] != "s1" || g.Says["thread"] != "needs" || g.Says["category"] != "needs" || g.Says["level"] != "time-sensitive" || len(g.Says) != 8 {
		t.Errorf("it says %v in %d bytes", g.Says, g.Size)
	}
	if h := g.Head; h.Get("TTL") != "43200" || h.Get("Urgency") != "high" || len(h.Get("Topic")) != 24 {
		t.Errorf("the relay is told %v", h)
	}
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "devbox is full", Body: "12 GB left", Path: "/devbox", Tag: "full"})
	eventually(t, "the full disk", func() bool { return len(r.Got(all)) == 2 })
	if g := r.Got(all)[1]; g.Says["level"] != "active" || g.Head.Get("Urgency") != "normal" {
		t.Errorf("%v %v", g.Says, g.Head)
	}
	w.api.Notify(going("Idle"))
	eventually(t, "the sleep", func() bool {
		return len(r.Got(power)) == 1 && len(r.Got(all)) == 3 && len(w.services.Got(onMac)) == 3
	})
	if g := r.Got(power)[0]; g.Says["level"] != "time-sensitive" || g.Says["url"] != "/devbox?sleeps=5" || g.Head.Get("TTL") != "3600" {
		t.Errorf("%v %v", g.Says, g.Head)
	}
	// Who pressed it on the phone is not told of it there; the browser is.
	w.api.Notify(awake("by the phone", "token."+id))
	eventually(t, "it, on the Mac", func() bool { return len(w.services.Got(onMac)) == 4 })
	time.Sleep(50 * time.Millisecond)
	if n := len(r.Got(all)); n != 3 {
		t.Errorf("the phone that did it was told: %d", n)
	}
	// The settings hold, as they do for a browser.
	b.want(200, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "off", "system": "batched", "power": "now"}})
	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "x", Body: "x", Path: "/"})
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "one", Body: "x", Path: "/1", Tag: "1"})
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "two", Body: "x", Path: "/2", Tag: "2"})
	w.clock.Advance(31 * time.Minute)
	eventually(t, "them together", func() bool { return len(r.Got(all)) == 4 })
	if said := r.Says(all)[3]; said != "2 notices from devbox | one\ntwo | /devbox" {
		t.Errorf("together: %s", said)
	}
	b.want(200, "DELETE", "tokens/"+id, nil)
	w.api.Notify(api.Notice{Kind: api.NoticePower, Title: "after", Body: "x", Path: "/devbox"})
	eventually(t, "it, on the Mac", func() bool { return slices.Contains(w.services.Got(onMac), "after | x | /devbox") })
	time.Sleep(50 * time.Millisecond)
	if slices.Contains(r.Says(power), "after | x | /devbox") {
		t.Error("an app whose token was stopped was notified")
	}
}

// The test and the switch of the page reach an app's iPhone, too: the same button, and the same words.
func TestTheTestAndTheSwitchReachAnApp(t *testing.T) {
	const test = "Notifications work | This is how DevRex reaches this device. | /settings/notifications"
	w, b, a, r, id := withApp(t)
	b.takes(onMac)
	a.want(409, "POST", "push/test", nil) // it is off
	again := func() { w.sql(`UPDATE api_tokens SET name = name`); time.Sleep(testPause) }
	again()
	at := a.registers(r, map[string]any{"wants": []string{}})
	a.want(200, "POST", "push/test", nil)
	if got := r.Says(at); !slices.Equal(got, []string{test}) || len(w.services.Got(onMac)) != 0 {
		t.Errorf("the phone got %v, and the Mac %v", got, w.services.Got(onMac))
	}
	if got := r.Got(at)[0].Says; got["kind"] != "test" {
		t.Errorf("%v", got)
	}
	// One at once is enough, by either address.
	if status, _, head := a.raw("POST", "push/app/test", nil); status != 429 || head.Get("Retry-After") != "5" {
		t.Errorf("a second one at once: %d", status)
	}
	again()
	if v := a.want(200, "POST", "push/app/test", nil); v["sent"] != 1.0 || v["error"] != nil {
		t.Errorf("%v", v)
	}
	again()
	r.Answers(at, 503)
	a.want(502, "POST", "push/test", nil)
	again()
	r.Answers(at, 410)
	a.want(409, "POST", "push/test", nil)
	if b.rings(id) != false {
		t.Error("a phone that is no more still rings, the list says")
	}
	// The switch: off, and nothing comes; on, and it does.
	at = a.registers(r, nil)
	if b.rings(id) != true {
		t.Error("it is on, and the list says no")
	}
	a.want(200, "DELETE", "push/app", map[string]string{"endpoint": at})
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "x", Body: "x", Path: "/"})
	eventually(t, "it, on the Mac", func() bool { return len(w.services.Got(onMac)) == 1 })
	time.Sleep(50 * time.Millisecond)
	if b.rings(id) != false || len(r.Got(at)) != 0 {
		t.Error("it is off, and rings")
	}
}

const testPause = 5100 * time.Millisecond

// kept is a log that a test reads.
type kept struct {
	mu sync.Mutex
	b  bytes.Buffer
}

func (s *kept) Write(p []byte) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.b.Write(p)
}

func (s *kept) String() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.b.String()
}

func TestWhatTheRelayAnswersIsTakenForWhatItSays(t *testing.T) {
	log := &kept{}
	w, _, a, r, _ := withApp(t)
	w.log = slog.New(slog.NewTextHandler(log, nil))
	w.again()
	for name, c := range map[string]struct {
		answers      []int
		asked, stays int
	}{
		"taken":            {nil, 1, 1},
		"busy at first":    {[]int{429, 500, 503}, 4, 1},
		"busy all along":   {[]int{503, 503, 503, 503}, 4, 1},
		"gone":             {[]int{410}, 1, 0},
		"a proxy's":        {[]int{-404, -410, -502}, 4, 1}, // the dashboard starts anew
		"a proxy's page":   {[]int{-200}, 2, 1},
		"its own 404":      {[]int{404}, 1, 1},
		"refused for good": {[]int{403}, 1, 1},
		"Apple refuses it": {[]int{502}, 1, 1},
		"sent on":          {[]int{307}, 1, 1},
	} {
		at := a.registers(r, nil)
		r.Answers(at, c.answers...)
		w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: name, Body: "x", Path: "/", Tag: name})
		there := func() int { return w.phones("endpoint = '" + at + "'") }
		eventually(t, name, func() bool { return len(r.Got(at)) >= c.asked && there() == c.stays })
		time.Sleep(20 * time.Millisecond)
		if got := len(r.Got(at)); got != c.asked {
			t.Errorf("%s: it was asked %d times", name, got)
		}
		a.want(200, "DELETE", "push/app", map[string]string{"endpoint": at})
	}
	if text := log.String(); !strings.Contains(text, "the relay of the app answered 403") || strings.Contains(text, "hooks/apps/push") || strings.Contains(text, "vapid") {
		t.Errorf("the log says %s", text)
	}
}

// A relay that hangs holds up neither the other phones nor a browser, also for what is told in order: the
// sleep, and the wake after it.
func TestAPhoneThatHangsHoldsUpNothingElse(t *testing.T) {
	w, b, a, r, _ := withApp(t)
	b.takes(onMac)
	bad, good := a.registers(r, nil), a.registers(r, nil)
	r.Answers(bad, relay.Hangs, relay.Hangs, relay.Hangs, relay.Hangs)
	began := time.Now()
	w.api.Notify(going("Idle"))
	eventually(t, "it hangs", func() bool { return len(r.Got(bad)) == 1 })
	w.api.Notify(awake("by the Mac", ""))
	eventually(t, "both, on the others", func() bool { return len(r.Got(good)) == 2 && len(w.services.Got(onMac)) == 2 })
	if took := time.Since(began); took > time.Second {
		t.Errorf("the others waited %s for the one that hangs", took)
	}
	// On that phone the wake comes after the sleep, which is not tried any more.
	eventually(t, "the wake, on the one that hung", func() bool { return len(r.Got(bad)) >= 2 })
	time.Sleep(50 * time.Millisecond)
	got := r.Got(bad)
	if last := got[len(got)-1]; !strings.Contains(last.Says["title"].(string), "awake") {
		t.Errorf("the last on that phone is %v", last.Says)
	}
	// And a stop of the gateway does not wait for it.
	r.Answers(bad, relay.Hangs, relay.Hangs, relay.Hangs, relay.Hangs)
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "x", Body: "x", Path: "/"})
	eventually(t, "it hangs again", func() bool { return len(r.Got(bad)) > len(got) })
	began = time.Now()
	w.again()
	if took := time.Since(began); took > 7*time.Second {
		t.Errorf("the gateway took %s to stop", took)
	}
}

// stands answers what devrexd knows of its sessions.
type stands struct {
	mu  sync.Mutex
	all []devapi.Session
	say chan string
}

func (w *world) sessions(all ...devapi.Session) *stands {
	d := w.devrexd()
	s := &stands{all: all, say: d.said}
	w.inner.HandleFunc("GET /sessions", func(rw http.ResponseWriter, _ *http.Request) {
		s.mu.Lock()
		defer s.mu.Unlock()
		devapi.Write(rw, http.StatusOK, s.all)
	})
	return s
}

func (s *stands) are(all ...devapi.Session) {
	s.mu.Lock()
	s.all = all
	s.mu.Unlock()
	s.say <- `{"k":"session","v":{"id":"s1"}}`
}

// What waits for an address that hangs takes nothing from another: not a worker, and not its push.
func TestManyThatHangTakeNothingFromAnother(t *testing.T) {
	w, b, a, r, _ := withApp(t)
	b.takes(onMac)
	bad, good := a.registers(r, nil), a.registers(r, map[string]any{"wants": []string{"needs"}})
	r.Answers(bad, slices.Repeat([]int{relay.Hangs}, 500)...)
	step := func(n int) (all []devapi.Session) {
		for _, id := range []string{"1", "2", "3", "4"} {
			all = append(all, devapi.Session{ID: id, Title: fmt.Sprint("step ", n), State: devapi.Working})
		}
		return all
	}
	s := w.sessions(step(0)...)
	var hung []string
	for _, id := range []string{"1", "2", "3", "4"} {
		at := a.registers(r, map[string]any{"kind": "activity", "about": "session:" + id})
		r.Answers(at, slices.Repeat([]int{relay.Hangs}, 4)...)
		hung = append(hung, at)
	}
	w.box.set("awake")
	w.api.PowerChanged()
	eventually(t, "the first step", func() bool { return len(r.Got(hung[0])) == 1 && len(r.Got(hung[3])) == 1 })
	for n := range 40 {
		s.are(step(n + 1)...)
		time.Sleep(12 * time.Millisecond)
	}
	for i := range 40 {
		w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: fmt.Sprint("question ", i), Body: "x", Path: "/", Tag: fmt.Sprint(i)})
	}
	eventually(t, "every question, on the other phone and the Mac", func() bool { return len(r.Got(good)) == 40 && len(w.services.Got(onMac)) == 40 })
	if n := len(r.Got(bad)); n > 4 {
		t.Errorf("%d are on their way at once to the one that hangs", n)
	}
	// Of an activity only how it stands now is sent, once it answers again.
	for _, at := range hung {
		r.Answers(at)
	}
	for _, at := range hung {
		eventually(t, "how it stands", func() bool {
			got := r.Got(at)
			return got[len(got)-1].Says["content-state"].(map[string]any)["title"] == "step 40"
		})
		if n := len(r.Got(at)); n > 3 {
			t.Errorf("%d steps were sent", n)
		}
	}
}

// A push that is tried again goes nowhere once its app is out, or wants none any more.
func TestNothingIsTriedAgainForAnAppThatIsOut(t *testing.T) {
	w, b, a, r, _ := withApp(t)
	c, other := b.app("another")
	off, out, stays := a.registers(r, nil), c.registers(r, nil), a.registers(r, nil)
	for _, at := range []string{off, out, stays} {
		r.Answers(at, relay.Hangs, 503)
	}
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "x", Body: "x", Path: "/"})
	eventually(t, "the first try", func() bool { return len(r.Got(off))+len(r.Got(out))+len(r.Got(stays)) == 3 })
	a.want(200, "DELETE", "push/app", map[string]string{"endpoint": off})
	b.want(200, "DELETE", "tokens/"+other["id"].(string), nil)
	eventually(t, "the third try, where it still counts", func() bool { return len(r.Got(stays)) == 3 })
	if n, m := len(r.Got(off)), len(r.Got(out)); n != 1 || m != 1 {
		t.Errorf("it was tried %d and %d times", n, m)
	}
}

// A question that stumbles does not come after what became of it.
func TestWhatIsLateGivesWayToWhatIsNewer(t *testing.T) {
	w, _, a, r, _ := withApp(t)
	at, other := a.registers(r, nil), a.registers(r, nil)
	r.Answers(at, relay.Hangs)
	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "old", Body: "x", Path: "/", Tag: "s1"})
	eventually(t, "the first try", func() bool { return len(r.Got(at)) == 1 && len(r.Got(other)) == 1 })
	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "new", Body: "x", Path: "/", Tag: "s1"})
	eventually(t, "the newer one", func() bool { return len(r.Got(at)) == 2 })
	time.Sleep(2300 * time.Millisecond) // the first one is given up after 2 s, and would be tried again
	if got := r.Says(at); len(got) != 2 || !strings.HasPrefix(got[1], "new") {
		t.Errorf("it got %v", got)
	}
}

// Two about the same at the same moment go off side by side, and may come to an address's line in either order:
// the newer one always arrives, and nothing stands over it. So on the Mac as on the iPhone.
func TestTwoAtOnceLeaveTheNewerOne(t *testing.T) {
	w, b, a, r, _ := withApp(t)
	b.takes(onMac)
	at := a.registers(r, nil)
	stands := func(all []string, tag string) string {
		for _, said := range slices.Backward(all) {
			if strings.Contains(said, tag+" ") {
				return said
			}
		}
		return ""
	}
	for i := range 100 {
		tag := fmt.Sprintf("s%d", i)
		for _, which := range []string{"older", "newer"} {
			w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: tag + " " + which, Body: "x", Path: "/", Tag: tag})
		}
		newer := tag + " newer"
		eventually(t, newer, func() bool {
			return strings.HasPrefix(stands(r.Says(at), tag), newer) && strings.HasPrefix(stands(w.services.Got(onMac), tag), newer)
		})
	}
	time.Sleep(50 * time.Millisecond)
	for i := range 100 {
		tag := fmt.Sprintf("s%d", i)
		for where, all := range map[string][]string{"iPhone": r.Says(at), "Mac": w.services.Got(onMac)} {
			if said := stands(all, tag); !strings.HasPrefix(said, tag+" newer") {
				t.Errorf("on the %s stands %q", where, said)
			}
		}
	}
}

// One that is on its way and slow does not arrive after the newer one; one that never arrives holds the newer one
// up for a moment only.
func TestTheNewerOneWaitsForTheOneOnItsWay(t *testing.T) {
	w, b, a, r, _ := withApp(t)
	b.takes(onMac)
	at := a.registers(r, nil)
	ask := func(text string) {
		w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: text, Body: "x", Path: "/", Tag: "s1"})
	}
	r.Slow(150 * time.Millisecond)
	w.services.Slow(150 * time.Millisecond)
	ask("older")
	eventually(t, "the older one on its way", func() bool { return r.Sent() && w.services.Sent() })
	ask("newer")
	for where, got := range map[string]func() []string{"iPhone": func() []string { return r.Says(at) }, "Mac": func() []string { return w.services.Got(onMac) }} {
		eventually(t, "both, on the "+where, func() bool { return len(got()) == 2 })
		if all := got(); !strings.HasPrefix(all[1], "newer") {
			t.Errorf("on the %s: %v", where, all)
		}
	}
}

// How a session stands on the lock screen is not told again once it stands otherwise.
func TestHowItStoodGivesWayToHowItStands(t *testing.T) {
	w, _, a, r, _ := withApp(t)
	one := devapi.Session{ID: "s1", Title: "One", State: devapi.Working}
	s := w.sessions(one)
	shown := a.registers(r, map[string]any{"kind": "activity", "about": "session:s1"})
	r.Answers(shown, relay.Hangs)
	w.box.set("awake")
	w.api.PowerChanged()
	eventually(t, "the first try", func() bool { return len(r.Got(shown)) == 1 })
	one.State = devapi.Idle
	s.are(one)
	eventually(t, "how it stands", func() bool { return len(r.Got(shown)) >= 2 })
	time.Sleep(300 * time.Millisecond)
	got := r.Got(shown)
	if first, last := fmt.Sprint(got[0].Says["content-state"]), fmt.Sprint(got[1].Says["content-state"]); len(got) != 2 || first == last {
		t.Errorf("%d came: first %s, then %s", len(got), first, last)
	}
}

// Where too many wait, none goes that another gave way to: neither would arrive.
func TestWhatTookAnothersPlaceIsNotDropped(t *testing.T) {
	w, _, a, r, _ := withApp(t)
	at := a.registers(r, nil)
	r.Answers(at, relay.Hangs, relay.Hangs, relay.Hangs, relay.Hangs)
	ask := func(tag, text string) {
		w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: text, Body: "x", Path: "/", Tag: tag})
	}
	for i := range 4 {
		ask(fmt.Sprintf("s%d", i), "older")
	}
	eventually(t, "four that hang", func() bool { return len(r.Got(at)) == 4 })
	ask("s0", "newer")
	time.Sleep(20 * time.Millisecond)
	for i := range 60 {
		ask(fmt.Sprintf("other%d", i), "other")
	}
	eventually(t, "the newer one", func() bool { return slices.Contains(r.Says(at), "newer | x | /") })
}

// What comes while the others are being sent together waits for the next time, and is not lost.
func TestWhatComesWhileTheOthersAreSentIsNotLost(t *testing.T) {
	w, b, _, _, _ := withApp(t)
	b.takes(onMac)
	b.want(200, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "now", "system": "batched", "power": "now"}})
	told := 0
	tell := func() {
		told++
		w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "one", Body: "x", Path: fmt.Sprintf("/%d", told), Tag: fmt.Sprint(told)})
	}
	came := func() (n int) {
		for _, said := range w.services.Got(onMac) {
			if many, _, ok := strings.Cut(said, " notices from devbox"); ok {
				k, _ := strconv.Atoi(many)
				n += k
			} else if strings.HasPrefix(said, "one ") {
				n++
			}
		}
		return n
	}
	for range 60 {
		tell()
		w.clock.Advance(31 * time.Minute)
		for range 12 { // about as long as until the next look
			tell()
			time.Sleep(time.Millisecond)
		}
		time.Sleep(20 * time.Millisecond) // what was sent together is there before the next
		w.clock.Advance(31 * time.Minute)
		eventually(t, "every one of them", func() bool { return came() == told })
	}
}

// What did not arrive is owed: the end of an activity, a start, and how one stands.
func TestWhatAnActivityWasNotToldIsOwed(t *testing.T) {
	w, _, a, r, _ := withApp(t)
	one, two := devapi.Session{ID: "s1", Title: "One", State: devapi.Working}, devapi.Session{ID: "s2", Title: "Two", State: devapi.Working}
	s := w.sessions(one)
	shown, starts := a.registers(r, map[string]any{"kind": "activity", "about": "session:s1"}), a.registers(r, map[string]any{"kind": "activity_start"})
	never := []int{503, 503, 503, 503}
	r.Answers(shown, never...)
	w.box.set("awake")
	w.api.PowerChanged()
	came := func(what, at string, n int) {
		t.Helper()
		eventually(t, what, func() bool { return len(r.Got(at)) >= n })
		time.Sleep(80 * time.Millisecond)
		if got := len(r.Got(at)); got != n {
			t.Fatalf("%s: %d came, not %d", what, got, n)
		}
	}
	came("four tries, and then a pause", shown, 4)
	w.clock.Advance(31 * time.Second)
	came("how it stands", shown, 5)

	r.Answers(starts, never...)
	s.are(one, two)
	came("four tries of a start", starts, 4)
	w.clock.Advance(31 * time.Second)
	came("the start", starts, 5)

	r.Answers(shown, never...)
	one.State = devapi.Idle
	s.are(one, two)
	came("four tries of the end", shown, 9)
	if w.phones("kind = 'activity'") != 1 {
		t.Error("it is forgotten, and still says that it runs")
	}
	w.again() // also by the gateway after this one
	came("the end", shown, 10)
	if got := r.Got(shown)[9].Says["event"]; got != "end" || w.phones("kind = 'activity'") != 0 {
		t.Errorf("the last is %v", got)
	}
	came("no other start", starts, 5)
}

// A devbox that does not answer holds up no schedule and no notification that waited.
func TestADevboxThatHangsHoldsUpNoSchedule(t *testing.T) {
	w, b, a, r, _ := withApp(t)
	b.takes(onMac)
	w.devrexd()
	asked, over := make(chan struct{}, 99), make(chan struct{})
	t.Cleanup(func() { close(over) })
	w.inner.HandleFunc("GET /sessions", func(http.ResponseWriter, *http.Request) {
		asked <- struct{}{}
		<-over
	})
	b.want(200, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "now", "system": "batched", "power": "now"}})
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "one", Body: "x", Path: "/1", Tag: "1"})
	a.registers(r, map[string]any{"kind": "activity", "about": "session:s1"})
	w.box.set("awake")
	w.api.PowerChanged()
	<-asked
	began := time.Now()
	w.clock.Advance(31 * time.Minute)
	eventually(t, "what waited", func() bool { return len(w.services.Got(onMac)) == 1 })
	if took := time.Since(began); took > time.Second {
		t.Errorf("it waited %s for devbox", took)
	}
}

// What is told while the gateway stops reaches a browser at once, whatever the phones do.
func TestTheLastWordOfAGatewayWaitsForNoPhone(t *testing.T) {
	w, b, a, r, _ := withApp(t)
	b.takes(onMac)
	bad, good := a.registers(r, nil), a.registers(r, nil)
	r.Answers(bad, relay.Hangs, relay.Hangs, relay.Hangs, relay.Hangs)
	ctx, stop := context.WithCancel(t.Context())
	stop()
	w.api.Run(ctx) // it ends at once, as when the gateway stops
	told := make(chan time.Duration, 1)
	began := time.Now()
	go func() {
		for len(w.services.Got(onMac)) == 0 && time.Since(began) < 4*time.Second {
			time.Sleep(2 * time.Millisecond)
		}
		told <- time.Since(began)
	}()
	w.api.Notify(awake("by the Mac", ""))
	took := time.Since(began)
	if heard := <-told; heard > time.Second || took > 7*time.Second || len(r.Got(good)) != 1 {
		t.Errorf("the Mac heard it after %s, the phone %d times, and it took %s", heard, len(r.Got(good)), took)
	}
}

// The name of a relay leads to nothing on this machine, and into this network only within the family of
// DevRex's own.
func TestARelayIsNoWayIn(t *testing.T) {
	own := []string{"dev.example.com", "dev.home"}
	for at, may := range map[string][2]bool{ // for a stranger's name, and for one of the family
		"203.0.113.9": {true, true}, "2001:db8::1": {true, true}, "192.168.1.10": {false, true}, "10.0.0.1": {false, true}, "100.100.1.2": {false, true}, "fd00::1": {false, true},
		"127.0.0.1": {}, "::1": {}, "0.0.0.0": {}, "::": {}, "169.254.169.254": {}, "fe80::1": {}, "224.0.0.1": {}, "255.255.255.255": {},
	} {
		ip := netip.MustParseAddr(at)
		if got := [2]bool{api.MayCall(ip, "ci.example.org", own), api.MayCall(ip, "CI.example.com", own)}; got != may {
			t.Errorf("%s: %v", at, got)
		}
	}
	if api.MayCall(netip.MustParseAddr("192.168.1.1"), "router.home", own) {
		t.Error("a name of one part is taken for a family")
	}
	// The real way there: a name that leads to this machine is not called, whatever listens there.
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	a, _ := b.app("iPhone app")
	r := relay.New(t)
	in := registration(r, strings.Replace(r.Address(), relay.Host, "localhost.localdomain", 1), nil)
	a.want(200, "POST", "push/app", in)
	if v := a.want(200, "POST", "push/app/test", nil); v["failed"] != 1.0 || v["error"] != "The relay of the app cannot be reached." {
		t.Errorf("%v", v)
	}
}

// A session stands on the lock screen while its agent is at work, and says at the end how it ended.
func TestASessionStandsOnTheLockScreen(t *testing.T) {
	w, _, a, r, _ := withApp(t)
	d := w.devrexd()
	var mu sync.Mutex
	sessions := []devapi.Session{{ID: "s1", Title: "Fix the login", State: devapi.Working, Status: "Thinking", Started: 5000}, {ID: "s2", Title: "At rest", State: devapi.Idle}}
	set := func(all ...devapi.Session) {
		mu.Lock()
		sessions = all
		mu.Unlock()
		d.said <- `{"k":"session","v":{"id":"s1"}}`
	}
	w.inner.HandleFunc("GET /sessions", func(rw http.ResponseWriter, _ *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		devapi.Write(rw, http.StatusOK, sessions)
	})
	starts := a.registers(r, map[string]any{"kind": "activity_start", "wants": []string{"session"}})
	none := a.registers(r, map[string]any{"kind": "activity_start", "wants": []string{}})
	shown := a.registers(r, map[string]any{"kind": "activity", "about": "session:s1"})
	time.Sleep(50 * time.Millisecond)
	if len(r.Got(shown)) != 0 {
		t.Fatal("something was read of a devbox that sleeps")
	}
	w.box.set("awake")
	w.api.PowerChanged()
	eventually(t, "how it stands", func() bool { return len(r.Got(shown)) == 1 })
	first := r.Got(shown)[0]
	is := first.Says["content-state"].(map[string]any)
	if first.Says["event"] != "update" || is["state"] != "run" || is["title"] != "Fix the login" || is["text"] != "Thinking" || is["started_at"] != 5.0 || is["ends_at"] != nil {
		t.Errorf("it shows %v", first.Says)
	}
	if h := first.Head; h.Get("Urgency") != "high" || h.Get("TTL") != "600" {
		t.Errorf("the relay is told %v", h)
	}
	if len(r.Got(starts)) != 0 {
		t.Error("what was at work before the first look was started")
	}
	// What is only another step waits; another session begins at once, where the app lets it.
	set(devapi.Session{ID: "s1", Title: "Fix the login", State: devapi.Working, Status: "Running tests", Started: 5000}, devapi.Session{ID: "s2", Title: "At rest", State: devapi.Working, Status: "Starting"})
	eventually(t, "the start", func() bool { return len(r.Got(starts)) == 1 })
	start := r.Got(starts)[0].Says
	if start["event"] != "start" || start["attributes-type"] != "DevRexActivityAttributes" || start["attributes"].(map[string]any)["about"] != "session:s2" || start["attributes"].(map[string]any)["url"] != "/sessions/s2" || start["alert"].(map[string]any)["title"] != "At rest" {
		t.Errorf("it starts with %v", start)
	}
	if n := len(r.Got(shown)); n != 1 {
		t.Errorf("another step came at once: %d", n)
	}
	w.clock.Advance(16 * time.Second)
	eventually(t, "the other step", func() bool { return len(r.Got(shown)) == 2 })
	if g := r.Got(shown)[1]; g.Head.Get("Urgency") != "normal" || g.Says["content-state"].(map[string]any)["text"] != "Running tests" {
		t.Errorf("%v", g.Says)
	}
	// It asks: that is said at once. It is done: the end, and the activity is forgotten.
	set(devapi.Session{ID: "s1", Title: "Fix the login", State: devapi.Asking, Status: "Waiting on you", Started: 5000})
	eventually(t, "the question", func() bool { return len(r.Got(shown)) == 3 })
	set(devapi.Session{ID: "s1", Title: "Fix the login", State: devapi.Idle, Status: "Finished", Started: 5000})
	eventually(t, "the end", func() bool { return len(r.Got(shown)) == 4 })
	end := r.Got(shown)[3].Says
	if end["event"] != "end" || end["content-state"].(map[string]any)["state"] != "idle" || end["dismissal-date"].(float64)-end["timestamp"].(float64) != 300 {
		t.Errorf("it ends with %v", end)
	}
	if left := w.phones("kind = 'activity'"); left != 0 || len(r.Got(none)) != 0 {
		t.Errorf("%d activities are left", left)
	}
}
