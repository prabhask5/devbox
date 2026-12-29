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
	w.clock.Advance(time.Until(time.Date(2027, 1, 4, 12, 0, 0, 0, time.UTC))) // noon, so not in quiet hours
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

	// The Mac takes none from here on, so that the service's answers are to the phone. It
	// stumbles: once more. The address is gone: never again.
	b.want(200, "DELETE", "push", nil)
	w.services.Answer(503)
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "again", Body: "x", Path: "/"})
	eventually(t, "the second try", func() bool { return slices.Contains(w.services.Got(onPhone), "again | x | /") })
	w.services.Answer(410)
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "gone", Body: "x", Path: "/"})
	time.Sleep(50 * time.Millisecond)
	w.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: "after", Body: "x", Path: "/"})
	time.Sleep(50 * time.Millisecond)
	if got := w.services.Got(onPhone); len(got) != 4 {
		t.Errorf("after it was gone: %v", got)
	}
}

// In the quiet hours only what needs the user rings; the rest is one summary after them. A kind
// that comes together does so every 30 minutes.
func TestQuietHoursAndTogether(t *testing.T) {
	w := start(t)
	w.clock.Advance(time.Until(time.Date(2027, 1, 4, 23, 0, 0, 0, time.UTC)))
	b := w.browser(ios)
	b.arrive("KEY")
	server := b.want(200, "GET", "push", nil)["key"].(string)
	b.want(200, "PUT", "push", w.services.Device(onPhone, server))
	time.Sleep(30 * time.Millisecond)
	tell := func(kind, title, path string) {
		w.api.Notify(api.Notice{Kind: kind, Title: title, Body: "x", Path: path, Tag: path})
	}
	tell(api.NoticeNeeds, "asks", "/sessions/1")
	tell(api.NoticeSystem, "devbox is filling up", "/devbox")
	tell(api.NoticeSystem, "devbox is full", "/devbox")
	tell(api.NoticeSystem, "the update failed", "/settings")
	eventually(t, "the question", func() bool { return len(w.services.Got(onPhone)) == 1 })
	time.Sleep(50 * time.Millisecond)
	if got := w.services.Got(onPhone); len(got) != 1 {
		t.Fatalf("in the quiet hours: %v", got)
	}
	w.clock.Advance(9 * time.Hour)
	eventually(t, "the summary", func() bool { return len(w.services.Got(onPhone)) == 2 })
	// The first sign-in was in the quiet hours too, and of one thing only the last word counts.
	if got := w.services.Got(onPhone)[1]; got != "3 notices from devbox | New sign-in\ndevbox is full\nthe update failed | /devbox" {
		t.Errorf("after them: %s", got)
	}
	b.want(400, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "sometimes", "system": "off"}})
	b.want(200, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "batched", "system": "off"}})
	tell(api.NoticeSystem, "nothing", "/devbox")
	tell(api.NoticeNeeds, "one", "/sessions/1")
	w.clock.Advance(20 * time.Minute)
	tell(api.NoticeNeeds, "two", "/sessions/2")
	time.Sleep(50 * time.Millisecond)
	if n := len(w.services.Got(onPhone)); n != 2 {
		t.Errorf("before the half hour: %d", n)
	}
	w.clock.Advance(11 * time.Minute)
	eventually(t, "them together", func() bool { return len(w.services.Got(onPhone)) == 3 })
	if got := w.services.Got(onPhone)[2]; got != "2 sessions need you | one\ntwo | /" {
		t.Errorf("together: %s", got)
	}
}
