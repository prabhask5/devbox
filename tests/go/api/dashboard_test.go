package api_test

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/devapi"
)

// dashboard is standards' own, as its description says it answers (dashboard/openapi.json and
// docs/dashboard.md of prabhask5/standards): pairing for a program no browser comes back to, the
// stream of names, tags, notices, and what it refuses.
type dashboard struct {
	mu        sync.Mutex
	challenge string
	yes, no   bool
	token     string
	streams   int
	names     chan string
	notices   string
	seen      []string
}

func (d *dashboard) wrong(w http.ResponseWriter, status int, code, text string) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(map[string]string{"error": text, "code": code})
}

func (d *dashboard) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	path := strings.TrimPrefix(r.URL.Path, "/api/v1/")
	answer := func(v string) {
		tag := fmt.Sprintf(`"%x"`, len(v))
		w.Header().Set("ETag", tag)
		w.Header().Set("Content-Type", "application/json")
		if r.Header.Get("If-None-Match") == tag {
			w.WriteHeader(http.StatusNotModified)
			return
		}
		_, _ = io.WriteString(w, v)
	}
	switch path {
	case "instance":
		answer(`{"name":"standards-dashboard","api":1,"ready":true}`)
		return
	case "pair":
		var in struct{ Verifier string }
		_ = json.NewDecoder(r.Body).Decode(&in)
		d.mu.Lock()
		defer d.mu.Unlock()
		switch {
		case hashed(in.Verifier) != d.challenge || !d.yes && !d.no:
			d.wrong(w, 409, "not_yet", "Nobody has said yes yet.")
		case d.no:
			d.wrong(w, 409, "old_code", "It was refused.")
		default:
			d.token = "FAKE-dashboard-key"
			answer(`{"token":"FAKE-dashboard-key","id":"a1","name":"DevRex"}`)
		}
		return
	}
	d.mu.Lock()
	in := d.token != "" && r.Header.Get("Authorization") == "Bearer "+d.token
	d.seen = append(d.seen, r.Method+" "+r.URL.RequestURI())
	d.mu.Unlock()
	if !in {
		d.wrong(w, 401, "signed_out", "Pair again.")
		return
	}
	switch path {
	case "events":
		w.Header().Set("Content-Type", "text/event-stream")
		d.mu.Lock()
		d.streams++
		d.mu.Unlock()
		defer func() { d.mu.Lock(); d.streams--; d.mu.Unlock() }()
		_, _ = io.WriteString(w, "data: build:1\n\n")
		w.(http.Flusher).Flush()
		for {
			select {
			case <-r.Context().Done():
				return
			case name := <-d.names:
				if name == "cut" {
					return
				}
				_, _ = io.WriteString(w, "data: "+name+"\n\n")
			case <-time.After(20 * time.Millisecond):
				_, _ = io.WriteString(w, "data: here\n\n")
			}
			w.(http.Flusher).Flush()
		}
	case "notices":
		d.mu.Lock()
		defer d.mu.Unlock()
		answer(d.notices)
	case "pulls":
		answer(`[{"repo":"dev/feed","number":7}]`)
	case "pulls/dev/feed/7/merge":
		body, _ := io.ReadAll(r.Body)
		if !strings.Contains(string(body), "abc") {
			d.wrong(w, 409, "moved_on", "There is a newer commit.")
			return
		}
		answer(`{"repo":"dev/feed","number":7,"state":"merged"}`)
	case "runs/dev/feed/9":
		d.wrong(w, 404, "not_there", "It is not there.")
	case "device":
		d.mu.Lock()
		d.token = ""
		d.mu.Unlock()
		answer(`{"ok":true}`)
	default:
		d.wrong(w, 404, "not_there", "No such thing.")
	}
}

func hashed(secret string) string { return api.Challenge(secret) }

func TestPullRequestsAndRunsAreTheDashboards(t *testing.T) {
	w := start(t)
	d := &dashboard{names: make(chan string), notices: `{"last":4,"notices":[{"id":4,"kind":"ci","mood":"bad","what":"main","title":"old news","text":"x","repo":"dev/feed"}]}`}
	far := httptest.NewTLSServer(d)
	t.Cleanup(far.Close)
	w.services.Else = at(far)
	b := w.browser(ios)
	b.arrive("KEY")
	server := b.want(200, "GET", "push", nil)["key"].(string)
	b.want(200, "PUT", "push", w.services.Device(onPhone, server))
	b.want(200, "PATCH", "settings", map[string]any{"quiet": map[string]any{"on": false, "from": "22:00", "to": "07:00", "zone": "UTC"}})

	if v := b.want(409, "GET", "pulls", nil); v["code"] != "not-connected" {
		t.Fatalf("without a dashboard: %v", v)
	}
	asked := b.want(200, "GET", "dashboard/pair", nil)
	signs := asked["signs"].(string)
	if len(signs) != 6 || asked["state"] != "waits" {
		t.Fatalf("before it is asked: %v", asked)
	}
	if v := b.want(409, "POST", "dashboard/pair", map[string]string{"address": "elsewhere.example.com"}); v["code"] != "not-dashboard" {
		t.Errorf("something else at the address: %v", v)
	}
	b.want(400, "POST", "dashboard/pair", map[string]string{"address": "http://ci.example.com"})
	open, _ := url.Parse(b.want(200, "POST", "dashboard/pair", map[string]string{"address": "ci.example.com"})["url"].(string))
	if open.Host != "ci.example.com" || open.Path != "/pair" || !strings.HasPrefix(open.Query().Get("challenge"), signs) || open.Query().Has("back") {
		t.Fatalf("its page: %s", open)
	}
	d.mu.Lock()
	d.challenge = open.Query().Get("challenge")
	d.mu.Unlock()
	time.Sleep(30 * time.Millisecond)
	if s := b.want(200, "GET", "dashboard/pair", nil)["state"]; s != "waits" {
		t.Fatalf("before the yes: %v", s)
	}
	d.mu.Lock()
	d.yes = true
	d.mu.Unlock()
	eventually(t, "the yes", func() bool { return b.want(200, "GET", "dashboard/pair", nil)["state"] == "in" })
	if a := b.want(200, "GET", "dashboard", nil)["address"]; a != "ci.example.com" {
		t.Errorf("connected to %v", a)
	}

	// Its answers come as they are, with their tags; devbox sleeps all the while.
	status, body, h := b.raw("GET", "pulls", nil)
	if status != 200 || string(body) != `[{"repo":"dev/feed","number":7}]` || h.Get("ETag") != `"20"` {
		t.Errorf("pulls: %d %s %v", status, body, h)
	}
	if v := b.want(409, "POST", "pulls/dev/feed/7/merge", map[string]string{"commit": "old"}); v["code"] != "moved-on" || v["text"] != "There is a newer commit." {
		t.Errorf("a newer commit: %v", v)
	}
	b.want(200, "POST", "pulls/dev/feed/7/merge", map[string]string{"commit": "abc"})
	if v := b.want(404, "GET", "runs/dev/feed/9", nil); v["code"] != "gone" {
		t.Errorf("a run that is gone: %v", v)
	}
	if w.box.dials != 0 || w.box.done() != "" {
		t.Errorf("devbox was asked for: %d, %s", w.box.dials, w.box.done())
	}

	// Its names are events, on one stream; what is red is a notification, once.
	eventually(t, "its stream", func() bool { d.mu.Lock(); defer d.mu.Unlock(); return d.streams == 1 })
	c := b.live("")
	heard := func(kind, id string) {
		t.Helper()
		for end := time.Now().Add(5 * time.Second); time.Now().Before(end); {
			if e := next(t, c); e.Kind == kind && strings.Contains(string(e.V), id) {
				return
			}
		}
		t.Fatalf("nothing was heard of %s %s", kind, id)
	}
	heard("ready", "") // from here on nothing is missed
	d.names <- "live:dev/feed/9"
	heard("live", "dev/feed/9")
	d.names <- "a-new-word:dev/feed"
	d.names <- "pull:dev/feed#7"
	heard("pull", "dev/feed#7")
	d.mu.Lock()
	d.notices = `{"last":7,"notices":[{"id":5,"kind":"ci","mood":"good","what":"green","title":"main is green","text":"x","repo":"dev/feed"},
		{"id":6,"kind":"ci","mood":"bad","what":"failed","title":"#7 failed twice","text":"3 tests","repo":"dev/feed","pull":7,"run":9},
		{"id":7,"kind":"ci","mood":"bad","what":"nightly","title":"The nightly failed","text":"x","repo":"dev/feed","run":11}]}`
	d.mu.Unlock()
	d.names <- "notice"
	// (Its own sign-in reaches the phone too when it is sent after the phone asked for pushes.)
	told := func() []string {
		return slices.DeleteFunc(w.services.Got(onPhone), func(n string) bool { return strings.HasPrefix(n, "New sign-in") })
	}
	eventually(t, "the notifications", func() bool { return len(told()) == 2 })
	if got := strings.Join(told(), "; "); !strings.Contains(got, "#7 failed twice | 3 tests | /pulls/feed/7") || !strings.Contains(got, "The nightly failed | x | /runs/feed/11") {
		t.Errorf("notifications: %s", got)
	}

	// The stream is cut, by a deployment say: it comes back by itself, and pages read again.
	d.names <- "cut"
	heard("run", "null")
	eventually(t, "its stream again", func() bool { d.mu.Lock(); defer d.mu.Unlock(); return d.streams == 1 })

	// Removed at the dashboard's end.
	d.mu.Lock()
	d.token = "FAKE-another"
	d.mu.Unlock()
	if v := b.want(409, "GET", "pulls", nil); v["code"] != "refused" {
		t.Errorf("after it was removed there: %v", v)
	}
	d.names <- "cut"
	b.want(200, "DELETE", "dashboard", nil)
	if v := b.want(409, "GET", "waits", nil); v["code"] != "not-connected" {
		t.Errorf("after it was removed here: %v", v)
	}
}

func TestADashboardThatIsAwayIsSaid(t *testing.T) {
	w := start(t)
	d := &dashboard{names: make(chan string), notices: `{"last":0,"notices":[]}`, yes: true}
	far := httptest.NewTLSServer(d)
	w.services.Else = at(far)
	b := w.browser(ios)
	b.arrive("KEY")
	b.want(200, "GET", "dashboard/pair", nil)
	open, _ := url.Parse(b.want(200, "POST", "dashboard/pair", map[string]string{"address": "https://ci.example.com/pulls"})["url"].(string))
	d.mu.Lock()
	d.challenge = open.Query().Get("challenge")
	d.mu.Unlock()
	eventually(t, "the yes", func() bool { return b.want(200, "GET", "dashboard/pair", nil)["state"] == "in" })
	eventually(t, "its stream", func() bool { d.mu.Lock(); defer d.mu.Unlock(); return d.streams == 1 })
	far.CloseClientConnections()
	far.Close()
	eventually(t, "it to be missed", func() bool {
		s, v := b.do("GET", "pulls", nil)
		return s == 502 && v["code"] == devapi.CodeLine
	})
	time.Sleep(100 * time.Millisecond)
	if got := w.api.Trouble(); len(got) != 0 {
		t.Errorf("said at once: %v", got)
	}
	w.clock.Advance(16 * time.Minute)
	if got := w.api.Trouble(); len(got) != 1 || !strings.HasPrefix(got[0], "standards dashboard unreachable: ") {
		t.Errorf("after a quarter of an hour: %v", got)
	}
}

// at reaches the standards dashboard at ci.example.com, which a test runs; elsewhere there is a page.
func at(far *httptest.Server) http.RoundTripper {
	return internet(func(r *http.Request) (*http.Response, error) {
		if r.URL.Host != "ci.example.com" {
			return &http.Response{StatusCode: 200, Header: http.Header{"Content-Type": {"text/html"}}, Body: io.NopCloser(strings.NewReader("<h1>Sign in")), Request: r}, nil
		}
		out := r.Clone(r.Context())
		out.URL.Host = far.Listener.Addr().String()
		return far.Client().Transport.RoundTrip(out)
	})
}

type internet func(*http.Request) (*http.Response, error)

func (f internet) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }
