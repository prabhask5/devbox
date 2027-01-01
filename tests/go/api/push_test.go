package api_test

import (
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
)

const (
	onPhone = "https://web.push.apple.com/QPhone"
	onMac   = "https://web.push.apple.com/QMac"
)

func TestNotificationsReachTheDevicesThatTakeThem(t *testing.T) {
	w := start(t)
	d := w.devrexd()
	b := w.browser(mac)
	passkey := b.arrive("KEY")
	server := b.want(200, "GET", "push", nil)["key"].(string)
	b.want(200, "PUT", "push", w.services.Device(onMac, server))
	for _, url := range []string{"http://web.push.apple.com/x", "https://evil.example.com/x", "https://push.apple.com.evil.example.com/x", "https://web.push.apple.com:8443/x", "https://10.0.0.1/x"} {
		b.want(400, "PUT", "push", w.services.Device(url, server))
	}

	// A new sign-in is told to the devices that were there.
	p := w.browser(ios)
	p.use(passkey)
	eventually(t, "the news of the sign-in", func() bool { return len(w.services.Got(onMac)) == 1 })
	if got := w.services.Got(onMac)[0]; !strings.HasPrefix(got, "New sign-in | iPhone signed in to DevRex.") || !strings.HasSuffix(got, " | /settings/devices") {
		t.Errorf("a new sign-in: %s", got)
	}
	p.want(200, "PUT", "push", w.services.Device(onPhone, server))

	// An agent asks, and devbox itself has something to say: both hear of it.
	w.box.set("awake")
	w.api.PowerChanged()
	d.said <- `{"k":"needs","v":{"id":"s1","title":"Fix the login","text":"Which database?"}}`
	eventually(t, "the question", func() bool { return len(w.services.Got(onPhone)) == 1 && len(w.services.Got(onMac)) == 2 })
	if got := w.services.Got(onPhone)[0]; got != "Fix the login | Which database? | /sessions/s1" {
		t.Errorf("the question: %s", got)
	}
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "devbox is full", Body: "12 GB left", Path: "/devbox"})
	eventually(t, "the full disk", func() bool { return len(w.services.Got(onPhone)) == 2 && len(w.services.Got(onMac)) == 3 })

	// Not about what is open on a screen; and again once it is in the background.
	c := p.live("")
	c.next()
	b.want(404, "PUT", "live/"+c.line, map[string]string{"look": "/"}) // another device's
	look := func(path string) {
		p.want(200, "PUT", "live/"+c.line, map[string]string{"look": path})
	}
	look("/sessions/s1")
	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "Fix the login", Body: "Done", Path: "/sessions/s1"})
	time.Sleep(50 * time.Millisecond)
	if n := len(w.services.Got(onPhone)); n != 2 {
		t.Errorf("a notification about what is on the screen: %d", n)
	}
	look("")
	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "Fix the login", Body: "Done", Path: "/sessions/s1"})
	eventually(t, "it, in the background", func() bool { return len(w.services.Got(onPhone)) == 3 })

	// One to see that they come goes to the device that asks, and to no other.
	macs := len(w.services.Got(onMac))
	p.want(200, "POST", "push/test", nil)
	if got := w.services.Got(onPhone); got[len(got)-1] != "Notifications work | This is how DevRex reaches this device. | /settings/notifications" {
		t.Errorf("the test: %v", got)
	}
	if n := len(w.services.Got(onMac)); n != macs {
		t.Errorf("the test went to another device too: %d", n-macs)
	}
	rings := func(b *browser) bool {
		for _, d := range b.want(200, "GET", "devices", nil)["list"].([]any) {
			if d := d.(map[string]any); d["here"] == true {
				return d["rings"].(bool)
			}
		}
		return false
	}
	if !rings(b) {
		t.Error("the Mac takes notifications, and its list of devices says no")
	}

	// The Mac takes none from here on, so that the service's answers are to the phone. It
	// stumbles: once more. The address is gone: never again.
	b.want(200, "DELETE", "push", nil)
	b.want(409, "POST", "push/test", nil)
	if rings(b) {
		t.Error("the Mac takes none, and its list of devices says it does")
	}
	w.services.Answer(503)
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "again", Body: "x", Path: "/"})
	eventually(t, "the second try", func() bool { return slices.Contains(w.services.Got(onPhone), "again | x | /") })
	w.services.Answer(410)
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "gone", Body: "x", Path: "/"})
	time.Sleep(50 * time.Millisecond)
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "after", Body: "x", Path: "/"})
	time.Sleep(50 * time.Millisecond)
	if got := w.services.Got(onPhone); len(got) != 5 {
		t.Errorf("after it was gone: %v", got)
	}
}

// Every kind follows its own setting at every hour: at once, together every 30 minutes, or not at
// all. What the release before held back for the morning is sent with the first look.
func TestEachKindFollowsItsSettingAtEveryHour(t *testing.T) {
	w := start(t)
	w.clock.Advance(time.Until(time.Date(2027, 1, 4, 23, 0, 0, 0, time.UTC)))
	b := w.browser(ios)
	b.arrive("KEY")
	b.takes(onPhone)
	tell := func(kind, title, path string) {
		w.api.Notify(api.Notice{Kind: kind, Title: title, Body: "x", Path: path, Tag: path})
	}
	got := func() []string { return w.services.Got(onPhone) }
	tell(api.NoticeNeeds, "asks", "/sessions/1")
	eventually(t, "the question", func() bool { return len(got()) == 1 })
	tell(api.NoticeSystem, "devbox is full", "/devbox")
	eventually(t, "the full disk, at night", func() bool { return len(got()) == 2 })

	for _, title := range []string{"the update failed", "a limit"} {
		w.sql(`INSERT INTO notices (at, kind, body) VALUES (?, 'system', ?)`, w.clock.Now().UnixMilli(), `{"kind":"system","title":"`+title+`","body":"x","path":"/`+title+`","tag":"`+title+`"}`)
	}
	eventually(t, "what waited for the morning", func() bool { return len(got()) >= 3 })
	if all := strings.Join(got()[2:], "\n"); !strings.Contains(all, "the update failed") {
		t.Errorf("what waited: %s", all)
	}
	eventually(t, "all of it", func() bool { return strings.Contains(strings.Join(got(), "\n"), "a limit") })
	was := len(got())

	b.want(400, "PATCH", "settings", map[string]any{"quiet": map[string]any{"on": true, "from": "22:00", "to": "07:00", "zone": "UTC"}})
	b.want(400, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "sometimes", "system": "off", "power": "now"}})
	b.want(200, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "batched", "system": "off", "power": "now"}})
	tell(api.NoticeSystem, "nothing", "/devbox")
	tell(api.NoticeNeeds, "one", "/sessions/1")
	w.clock.Advance(20 * time.Minute)
	tell(api.NoticeNeeds, "two", "/sessions/2")
	tell(api.NoticeNeeds, "two, again", "/sessions/2")
	time.Sleep(50 * time.Millisecond)
	if n := len(got()); n != was {
		t.Errorf("before the half hour: %d, had %d", n, was)
	}
	w.clock.Advance(11 * time.Minute)
	eventually(t, "them together", func() bool { return len(got()) == was+1 })
	if last := got()[was]; last != "2 sessions need you | one\ntwo, again | /" {
		t.Errorf("together: %s", last)
	}
}

// takes has a device take notifications at an address.
// A test that its push service does not take says so, and a device it no longer knows is off from then on.
func TestATestNotificationSaysWhatBecameOfIt(t *testing.T) {
	w := start(t)
	p := w.browser(ios)
	p.arrive("KEY")
	p.takes(onPhone)
	w.services.Answer(503, 503, 503)
	p.want(502, "POST", "push/test", nil)
	w.services.Answer(410)
	p.want(409, "POST", "push/test", nil)
	p.want(409, "POST", "push/test", nil)
	if got := w.services.Got(onPhone); len(got) != 0 {
		t.Errorf("what came all the same: %v", got)
	}
}

func (b *browser) takes(url string) {
	b.w.t.Helper()
	server := b.want(200, "GET", "push", nil)["key"].(string)
	b.want(200, "PUT", "push", b.w.services.Device(url, server))
}

// going and awake are what the gateway says of a sleep and of a wake.
func going(body string) api.Notice {
	return api.Notice{Kind: api.NoticePower, Title: "going", Body: body, Path: "/devbox?sleeps=5", Tag: "power",
		Later: &api.Notice{Kind: api.NoticePower, Title: "asleep", Body: body, Path: "/devbox", Tag: "power"}}
}

func awake(body string, knows ...string) api.Notice {
	return api.Notice{Kind: api.NoticePower, Title: "awake", Body: body, Path: "/devbox", Tag: "power", Knows: knows}
}

// A sleep or a wake goes to every device but the one it is about and those that show the page of
// devbox, takes the place of the one before, and is given up after an hour.
func TestSleepAndWakeReachTheOtherDevices(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	passkey := b.arrive("KEY")
	b.takes(onMac)
	p := w.browser(ios)
	p.use(passkey)
	p.takes(onPhone)
	eventually(t, "the news of the sign-in", func() bool { return len(w.services.Got(onMac)) == 1 })
	onlyPhone := func(what string, n api.Notice) {
		t.Helper()
		phone, mac := len(w.services.Got(onPhone)), len(w.services.Got(onMac))
		w.api.Notify(n)
		eventually(t, what, func() bool { return len(w.services.Got(onPhone)) == phone+1 })
		time.Sleep(20 * time.Millisecond)
		if len(w.services.Got(onMac)) != mac {
			t.Errorf("%s: the Mac got %v", what, w.services.Got(onMac)[mac:])
		}
	}
	var macID string
	if err := w.db.QueryRowContext(t.Context(), `SELECT id FROM devices WHERE kind <> 'phone'`).Scan(&macID); err != nil {
		t.Fatal(err)
	}
	onlyPhone("a wake by the Mac", awake("by the Mac", macID))

	// The page of devbox is open on the Mac: only the Mac is left out, and only with this kind.
	line := b.live("")
	line.next()
	b.want(200, "PUT", "live/"+line.line, map[string]string{"look": "/devbox"})
	onlyPhone("a sleep, with the page open on the Mac", going("idle"))
	b.want(200, "PUT", "live/"+line.line, map[string]string{"look": "/"})
	was := len(w.services.Got(onMac))
	w.api.Notify(awake("by a schedule"))
	eventually(t, "it, on both", func() bool { return len(w.services.Got(onMac)) == was+1 && len(w.services.Got(onPhone)) == 3 })

	how := w.services.How(onPhone)
	for _, h := range how {
		if h != how[0] || !strings.HasPrefix(h, "3600 high ") {
			t.Errorf("told the push service %q", how)
		}
	}

	// The push service stumbles over a sleep, and devbox is awake again before the next try: the
	// sleep never takes the wake's place.
	b.want(200, "DELETE", "push", nil)
	w.services.Answer(503)
	w.api.Notify(going("stale"))
	w.api.Notify(awake("the last word"))
	eventually(t, "the wake", func() bool { return slices.Contains(w.services.Got(onPhone), "awake | the last word | /devbox") })
	time.Sleep(40 * time.Millisecond)
	if got := w.services.Got(onPhone); !strings.HasPrefix(got[len(got)-1], "awake") {
		t.Errorf("after the wake: %v", got)
	}
}

// A push service stumbles over a question, and the same session asks another before the next try: the
// older one never takes the newer one's place. Another session's is tried again all the same.
func TestAnOlderQuestionNeverTakesTheNewerOnesPlace(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	b.takes(onMac)
	asks := func(session, text string) {
		w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "Fix the login", Body: text, Path: "/sessions/" + session, Tag: session})
	}
	w.services.Answer(503, 503)
	asks("s1", "older")
	asks("s2", "another's")
	eventually(t, "both stumbles", func() bool { return w.services.Left() == 0 })
	asks("s1", "newer")
	got := func(what string) int {
		return slices.IndexFunc(w.services.Got(onMac), func(n string) bool { return strings.Contains(n, what) })
	}
	eventually(t, "the newer and the other session's", func() bool { return got("newer") >= 0 && got("another's") >= 0 })
	time.Sleep(60 * time.Millisecond)
	// (a try of the older one that was made before the newer was asked is no mistake)
	if got("older") > got("newer") {
		t.Errorf("the older question stands over the newer: %v", w.services.Got(onMac))
	}
}

func TestSleepAndWakeTogetherAndOff(t *testing.T) {
	w := start(t)
	// A server from before this kind has two fields, and the kind comes at once.
	w.sql(`INSERT INTO settings (key, v) VALUES ('notify', '{"needs":"now","system":"off"}')`)
	b := w.browser(ios)
	b.arrive("KEY")
	b.takes(onPhone)
	got := func() []string { return w.services.Got(onPhone) }
	had := b.want(200, "GET", "settings", nil)["notify"].(map[string]any)
	if had["power"] != "now" || had["system"] != "off" || len(had) != 3 {
		t.Fatalf("the settings of an older server: %v", had)
	}
	w.api.Notify(awake("at once"))
	eventually(t, "it, at once", func() bool { return len(got()) == 1 })

	had["power"] = "batched"
	b.want(200, "PATCH", "settings", map[string]any{"notify": had})
	w.api.Notify(awake("first"))
	w.api.Notify(going("then"))
	w.clock.Advance(31 * time.Minute)
	eventually(t, "the last state", func() bool { return len(got()) == 2 })
	if got()[1] != "asleep | then | /devbox" {
		t.Errorf("together: %s", got()[1])
	}
	// One that was called off is as if it had not been.
	w.api.Notify(awake("first"))
	w.api.Notify(going("called off"))
	w.api.Withdraw()
	w.clock.Advance(31 * time.Minute)
	eventually(t, "the state before", func() bool { return len(got()) == 3 })
	if got()[2] != "awake | first | /devbox" {
		t.Errorf("after one that was called off: %s", got()[2])
	}

	had["power"] = "off"
	b.want(200, "PATCH", "settings", map[string]any{"notify": had})
	w.api.Notify(awake("nothing"))
	w.clock.Advance(31 * time.Minute)
	time.Sleep(50 * time.Millisecond)
	if len(got()) != 3 {
		t.Errorf("while it is off: %v", got()[3:])
	}
}
