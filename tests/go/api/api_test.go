// Package api_test drives DevRex's API as a browser does: over HTTPS, with its cookies and its
// passkey, against a devbox and a devrexd that the tests steer.
package api_test

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/cookiejar"
	"net/http/httptest"
	"net/url"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/store"
	"github.com/prabhask5/devbox/internal/sys"
	"github.com/prabhask5/devbox/tests/fakes/authenticator"
	"github.com/prabhask5/devbox/tests/fakes/push"
)

const (
	dev  = "dev.example.com"
	code = "code.example.com"
	mac  = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"
	ios  = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"
)

// box is the devbox behind the API.
type box struct {
	mu    sync.Mutex
	power devapi.Power
	did   []string
	inner *httptest.Server
	dials int
}

func (b *box) Power() devapi.Power {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.power
}
func (b *box) Log() []devapi.PowerNote {
	return []devapi.PowerNote{{At: 1, What: "slept", Text: "Went to sleep", Why: "Nothing ran"}}
}
func (b *box) note(s string) {
	b.mu.Lock()
	defer b.mu.Unlock()
	b.did = append(b.did, s)
}
func (b *box) Wake(cause string) { b.note("wake: " + cause) }
func (b *box) Sleep(cause string) error {
	b.note("sleep: " + cause)
	return nil
}
func (b *box) Stay(cause string)    { b.note("stay: " + cause) }
func (b *box) Active(detail string) { b.note("active: " + detail) }
func (b *box) Dial(ctx context.Context) (net.Conn, error) {
	b.mu.Lock()
	asleep := b.power.State != "awake"
	b.dials++
	b.mu.Unlock()
	if asleep {
		return nil, errors.New("asleep")
	}
	return (&net.Dialer{}).DialContext(ctx, "tcp", b.inner.Listener.Addr().String())
}
func (b *box) set(state string) {
	b.mu.Lock()
	b.power.State = state
	b.mu.Unlock()
}
func (b *box) done() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return strings.Join(b.did, "; ")
}

type world struct {
	services *push.Services
	t        *testing.T
	api      *api.API
	box      *box
	clock    *sys.FakeClock
	web      *httptest.Server
	inner    *http.ServeMux
}

func start(t *testing.T) *world {
	t.Helper()
	w := &world{t: t, clock: sys.NewFakeClock(time.Now().Truncate(time.Second)), inner: http.NewServeMux()}
	w.services = &push.Services{T: t, Sender: dev}
	w.box = &box{power: devapi.Power{State: "asleep", Since: 5}, inner: httptest.NewServer(w.inner)}
	t.Cleanup(w.box.inner.Close)
	db, err := store.Open(t.Context(), filepath.Join(t.TempDir(), "gateway.db"), api.Schema)
	if err != nil {
		t.Fatal(err)
	}
	w.api, err = api.New(t.Context(), api.Options{
		DB: db, Clock: w.clock, Log: slog.New(slog.DiscardHandler), Devbox: w.box, Version: "2.0.0",
		Timings: api.Timings{Beat: 50 * time.Millisecond, Again: 5 * time.Millisecond, Longest: 20 * time.Millisecond, Answer: 2 * time.Second, Look: 10 * time.Millisecond, Push: 5 * time.Millisecond}, Web: w.services,
	})
	if err != nil {
		t.Fatal(err)
	}
	w.api.SetUp(&api.Setup{Party: "example.com", Places: []api.Place{{Host: dev, Code: code}, {Host: "dev.home", Code: "code.home"}}})
	w.web = httptest.NewTLSServer(w.api)
	ctx, stop := context.WithCancel(context.Background())
	over := make(chan struct{})
	go func() { w.api.Run(ctx); close(over) }()
	t.Cleanup(func() {
		w.web.CloseClientConnections()
		stop()
		<-over
		w.web.Close()
		_ = db.Close()
	})
	return w
}

// browser is one of the user's: it keeps cookies by host, and says where its pages are from.
type browser struct {
	w      *world
	c      *http.Client
	agent  string
	origin string
	host   string
}

func (w *world) browser(agent string) *browser {
	jar, _ := cookiejar.New(nil)
	tr := w.web.Client().Transport.(*http.Transport).Clone()
	tr.DialContext = func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "tcp", w.web.Listener.Addr().String())
	}
	tr.TLSClientConfig.InsecureSkipVerify = true
	return &browser{w: w, agent: agent, host: dev, origin: "https://" + dev, c: &http.Client{
		Jar: jar, Transport: tr, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}}
}

func (b *browser) do(method, path string, body any) (int, map[string]any) {
	b.w.t.Helper()
	status, data, _ := b.raw(method, path, body)
	var v any
	_ = json.Unmarshal(data, &v)
	if m, ok := v.(map[string]any); ok {
		return status, m
	}
	return status, map[string]any{"list": v}
}

func (b *browser) raw(method, path string, body any) (int, []byte, http.Header) {
	b.w.t.Helper()
	var r io.Reader
	if body != nil {
		data, _ := json.Marshal(body)
		r = bytes.NewReader(data)
	}
	req, err := http.NewRequestWithContext(b.w.t.Context(), method, "https://"+b.host+"/api/v1/"+path, r)
	if err != nil {
		b.w.t.Fatal(err)
	}
	req.Header.Set("User-Agent", b.agent)
	if b.origin != "" {
		req.Header.Set("Origin", b.origin)
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := b.c.Do(req)
	if err != nil {
		b.w.t.Fatal(err)
	}
	defer resp.Body.Close()
	data, _ := io.ReadAll(resp.Body)
	return resp.StatusCode, data, resp.Header
}

func (b *browser) want(status int, method, path string, body any) map[string]any {
	b.w.t.Helper()
	got, v := b.do(method, path, body)
	if got != status {
		b.w.t.Fatalf("%s %s: %d %v, not %d", method, path, got, v, status)
	}
	return v
}

func hash(key string) string {
	sum := sha256.Sum256([]byte(key))
	return hex.EncodeToString(sum[:])
}

func with(more map[string]any, k string, v any) map[string]any {
	more[k] = v
	return more
}

// arrive brings a browser in as `devbox passkey` does, and returns its passkey.
func (b *browser) arrive(key string) *authenticator.Device {
	b.w.t.Helper()
	if err := b.w.api.AddLink(b.w.t.Context(), hash(key), b.w.clock.Now().Add(time.Hour)); err != nil {
		b.w.t.Fatal(err)
	}
	b.want(200, "POST", "auth/link/"+key, nil)
	device := authenticator.New(authenticator.ES256, "example.com", "https://"+dev)
	ask := b.want(200, "GET", "auth/passkey", nil)
	challenge := ask["challenge"].(string)
	b.want(200, "PUT", "auth/passkey", with(device.Create(challenge), "challenge", challenge))
	return device
}

func (b *browser) use(d *authenticator.Device) (int, map[string]any) {
	b.w.t.Helper()
	challenge := b.want(200, "GET", "auth/passkey", nil)["challenge"].(string)
	return b.do("POST", "auth/passkey", with(d.Use(challenge), "challenge", challenge))
}

func gate(v map[string]any) string {
	g, _ := v["gate"].(map[string]any)
	s, _ := g["is"].(string)
	return s
}

func TestTheFirstPasskeyIsMadeFromTheServersLink(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	if g := gate(b.want(200, "GET", "me", nil)); g != "setup" {
		t.Fatalf("before there is a passkey the gate is %q", g)
	}
	b.want(401, "PUT", "auth/passkey", map[string]any{})
	d := b.arrive("KEY")
	if v := b.want(200, "GET", "me", nil); gate(v) != "" || v["device"] == "" {
		t.Fatalf("not signed in: %v", v)
	}
	if s := b.want(200, "GET", "auth/link/KEY", nil)["state"]; s != "used" {
		t.Fatalf("the server hears the link is %v", s)
	}
	// Another browser: the link is over, the passkey opens.
	other := w.browser(ios)
	other.want(410, "POST", "auth/link/KEY", nil)
	if g := gate(other.want(200, "GET", "me", nil)); g != "out" {
		t.Fatalf("the gate is %q", g)
	}
	if status, v := other.use(d); status != 200 {
		t.Fatalf("the passkey does not open: %d %v", status, v)
	}
	devices := other.want(200, "GET", "devices", nil)["list"].([]any)
	if len(devices) != 3 || devices[0].(map[string]any)["name"] != "iPhone" || devices[0].(map[string]any)["here"] != true {
		t.Fatalf("devices: %v", devices)
	}
}

func TestALinkOpensOnceAndForTenMinutes(t *testing.T) {
	w := start(t)
	_ = w.api.AddLink(t.Context(), hash("OLD"), w.clock.Now().Add(time.Hour))
	w.clock.Advance(11 * time.Minute)
	b := w.browser(mac)
	b.want(410, "POST", "auth/link/OLD", nil)
	b.want(410, "POST", "auth/link/NEVER", nil)
	_ = w.api.AddLink(t.Context(), hash("NEW"), w.clock.Now().Add(time.Hour))
	b.want(200, "POST", "auth/link/NEW", nil)
	b.want(200, "POST", "auth/link/NEW", nil) // the page loaded again
	if g := gate(b.want(200, "GET", "me", nil)); g != "first" {
		t.Fatalf("the gate is %q", g)
	}
	w.browser(ios).want(410, "POST", "auth/link/NEW", nil)
	if s := b.want(200, "GET", "auth/link/NEW", nil)["state"]; s != "open" {
		t.Fatalf("the link is %v", s)
	}
}

func TestAPasskeyAnswersOneChallengeOnce(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	d := b.arrive("KEY")
	other := w.browser(ios)
	challenge := other.want(200, "GET", "auth/passkey", nil)["challenge"].(string)
	answer := with(d.Use(challenge), "challenge", challenge)
	other.want(200, "POST", "auth/passkey", answer)
	third := w.browser(ios)
	third.want(401, "POST", "auth/passkey", answer)
	stranger := authenticator.New(authenticator.ES256, "example.com", "https://"+dev)
	if status, _ := third.use(stranger); status != 401 {
		t.Fatalf("a stranger's passkey: %d", status)
	}
}

func TestFiveWrongPINsLockItFor15Minutes(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	b.want(400, "PUT", "auth/pin", map[string]string{"pin": "12345"})
	b.want(200, "PUT", "auth/pin", map[string]string{"pin": "123456"})
	p := w.browser(ios)
	p.host, p.origin = "dev.home", "https://dev.home"
	if v := p.want(200, "GET", "me", nil); v["gate"].(map[string]any)["pin"] != true || v["gate"].(map[string]any)["passkey"] == true {
		t.Fatalf("at home there is the PIN only: %v", v)
	}
	p.want(409, "GET", "auth/passkey", nil)
	for range 5 {
		p.want(401, "POST", "auth/pin", map[string]string{"pin": "000000"})
		w.clock.Advance(20 * time.Second)
	}
	p.want(423, "POST", "auth/pin", map[string]string{"pin": "123456"})
	w.clock.Advance(15 * time.Minute)
	p.want(200, "POST", "auth/pin", map[string]string{"pin": "123456"})
	if v := p.want(200, "GET", "me", nil); gate(v) != "" {
		t.Fatalf("not in: %v", v)
	}
	b.want(200, "DELETE", "auth/pin", nil)
}

func TestTriesFromOneAddressAreLimited(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	last := 0
	for range 8 {
		last, _ = b.do("POST", "auth/pin", map[string]string{"pin": "000000"})
	}
	if last != 429 {
		t.Fatalf("the eighth try in a minute: %d", last)
	}
}

func TestTheEditorsAddressGetsACookieOfItsOwnByATicket(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	passkey := b.arrive("KEY")
	at := &browser{w: w, c: b.c, agent: mac, host: code, origin: "https://" + code}
	// The editor's page asks at DevRex's address, across origins, with the cookie it has there.
	cross := &browser{w: w, c: b.c, agent: mac, host: dev, origin: "https://" + code}
	status, data, h := cross.raw("POST", "auth/ticket", map[string]string{"next": "/?folder=/home/dev"})
	if status != 200 || h.Get("Access-Control-Allow-Origin") != "https://"+code || h.Get("Access-Control-Allow-Credentials") != "true" {
		t.Fatalf("%d %s %v", status, data, h)
	}
	var ticket struct{ URL string }
	_ = json.Unmarshal(data, &ticket)
	u, _ := url.Parse(ticket.URL)
	if u.Host != code {
		t.Fatalf("the ticket is for %s", u.Host)
	}
	path := strings.TrimPrefix(u.Path, "/api/v1/") + "?" + u.RawQuery
	status, _, h = at.raw("GET", path, nil)
	if status != 303 || h.Get("Location") != "/?folder=/home/dev" || !strings.HasPrefix(h.Get("Set-Cookie"), "devbox_in=") || strings.Contains(h.Get("Set-Cookie"), "Domain") {
		t.Fatalf("%d %v", status, h)
	}
	req := httptest.NewRequest(http.MethodGet, "https://"+code+"/", nil)
	for _, c := range b.c.Jar.Cookies(&url.URL{Scheme: "https", Host: code}) {
		req.AddCookie(c)
	}
	if !w.api.SignedIn(req) {
		t.Fatal("the editor does not know the cookie")
	}
	req.Host = dev
	if w.api.SignedIn(req) {
		t.Fatal("the editor's cookie opens DevRex")
	}
	// Once only, and little else of the API is there: any page may run at the editor's address.
	again := w.browser(mac)
	again.host = code
	if _, _, h := again.raw("GET", path, nil); h.Get("Set-Cookie") != "" {
		t.Fatal("the ticket worked twice")
	}
	for _, x := range []*browser{at, cross} {
		x.want(200, "GET", "me", nil)
		x.want(200, "GET", "power", nil)
		x.want(202, "POST", "power/wake", nil)
	}
	for path, method := range map[string]string{"sessions": "GET", "devices": "GET", "settings": "PATCH", "power/sleep": "POST", "auth/link/x": "GET", "auth/pin": "DELETE"} {
		at.want(404, method, path, nil)
		cross.want(403, method, path, nil)
	}
	// Signed out there, the passkey opens it there too, also when DevRex's address can't be reached.
	alone := w.browser(mac)
	alone.host, alone.origin = code, "https://"+code
	alone.want(401, "POST", "power/wake", nil)
	alone.use(passkey)
	alone.want(202, "POST", "power/wake", nil)
	// A page it goes to next is a page of the editor.
	v := b.want(200, "POST", "auth/ticket", map[string]string{"next": "//evil.net/"})
	u, _ = url.Parse(v["url"].(string))
	if _, _, h := at.raw("GET", strings.TrimPrefix(u.Path, "/api/v1/")+"?"+u.RawQuery, nil); h.Get("Location") != "/" {
		t.Fatalf("it goes on to %s", h.Get("Location"))
	}
}

func TestAnotherSiteGetsNothingDone(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	for _, origin := range []string{"https://evil.net", "https://dev.example.com.evil.net", "null", "https://other.example.com"} {
		x := &browser{w: w, c: b.c, agent: mac, host: dev, origin: origin}
		x.want(403, "POST", "power/wake", nil)
		x.want(403, "GET", "devices", nil)
	}
	x := &browser{w: w, c: b.c, agent: mac, host: dev}
	x.want(403, "POST", "power/wake", nil) // a form that says nothing of itself
	if w.box.done() != "" {
		t.Fatalf("it did: %s", w.box.done())
	}
	nobody := w.browser(mac)
	for _, path := range []string{"devices", "settings", "power/log", "sessions", "live"} {
		nobody.want(401, "GET", path, nil)
	}
	nobody.host, nobody.origin = "other.example.com", "https://other.example.com"
	nobody.want(404, "GET", "me", nil)
}

func TestThePowerIsAPersonsAndSaysWhose(t *testing.T) {
	w := start(t)
	b := w.browser(ios)
	if v := b.want(200, "GET", "power", nil); v["state"] != "asleep" {
		t.Fatalf("signed out: %v", v)
	}
	b.want(401, "POST", "power/wake", nil)
	b.arrive("KEY")
	b.want(202, "POST", "power/wake", nil)
	b.want(202, "POST", "power/stay", nil)
	b.want(202, "POST", "power/sleep", nil)
	if got := w.box.done(); got != "wake: You, on iPhone; stay: You, on iPhone; sleep: You, on iPhone" {
		t.Fatal(got)
	}
	if n := len(b.want(200, "GET", "power/log", nil)["list"].([]any)); n != 1 {
		t.Fatalf("%d notes", n)
	}
}

func TestSomebodySignedOutIsNotToldWhatRuns(t *testing.T) {
	w := start(t)
	w.box.mu.Lock()
	w.box.power = devapi.Power{State: "waking", Wake: &devapi.Wake{Repos: []devapi.RepoSync{{Name: "secret-plans"}}, Error: "disk secret", Detail: "x"}}
	w.box.mu.Unlock()
	_, data, _ := w.browser(ios).raw("GET", "power", nil)
	if bytes.Contains(data, []byte("secret")) {
		t.Fatalf("%s", data)
	}
}

func (b *browser) live(after string) *websocket.Conn {
	b.w.t.Helper()
	c, resp, err := websocket.Dial(b.w.t.Context(), "wss://"+b.host+"/api/v1/live?after="+after, &websocket.DialOptions{
		HTTPClient: b.c, HTTPHeader: http.Header{"Origin": {b.origin}},
	})
	if err != nil {
		b.w.t.Fatalf("no live line: %v %v", err, resp)
	}
	b.w.t.Cleanup(func() { _ = c.CloseNow() })
	return c
}

func next(t *testing.T, c *websocket.Conn, skip ...string) devapi.Event {
	t.Helper()
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	for {
		_, data, err := c.Read(ctx)
		if err != nil {
			t.Fatalf("the line ended: %v", err)
		}
		var e devapi.Event
		if err := json.Unmarshal(data, &e); err != nil {
			t.Fatal(err)
		}
		skipped := false
		for _, s := range skip {
			skipped = skipped || e.Kind == s
		}
		if !skipped {
			return e
		}
	}
}

func TestTheLiveLine(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	c := b.live("")
	ready := next(t, c)
	if ready.Kind != "ready" || ready.N == 0 {
		t.Fatalf("first came %+v", ready)
	}
	if e := next(t, c); e.Kind != "beat" || e.N != ready.N {
		t.Fatalf("then %+v", e)
	}
	w.box.set("waking")
	w.api.PowerChanged()
	w.api.PowerChanged() // the same again is not said again
	w.api.Say("doc", "x")
	power := next(t, c, "beat")
	if power.Kind != "power" || power.N != ready.N+1 {
		t.Fatalf("%+v", power)
	}
	if e := next(t, c, "beat"); e.Kind != "doc" {
		t.Fatalf("%+v", e)
	}
	_ = c.CloseNow()
	// It was away: it gets what it missed, then "ready".
	c = b.live(jsonN(power.N))
	if e := next(t, c); e.Kind != "doc" || e.N != power.N+1 {
		t.Fatalf("%+v", e)
	}
	if e := next(t, c); e.Kind != "ready" {
		t.Fatalf("%+v", e)
	}
	c = b.live("7")
	if e := next(t, c); e.Kind != "reset" {
		t.Fatalf("away for too long: %+v", e)
	}
	if n := w.box.dials; n != 0 {
		t.Fatalf("a sleeping devbox was tried %d times", n)
	}
}

func jsonN(n int64) string {
	data, _ := json.Marshal(n)
	return string(data)
}

func TestARemovedDevicesLineEndsWithinASecond(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	d := b.arrive("KEY")
	p := w.browser(ios)
	if status, _ := p.use(d); status != 200 {
		t.Fatal(status)
	}
	c := p.live("")
	next(t, c)
	id := p.want(200, "GET", "me", nil)["device"].(string)
	began := time.Now()
	b.want(200, "DELETE", "devices/"+id, nil)
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	var err error
	for err == nil {
		_, _, err = c.Read(ctx)
	}
	if websocket.CloseStatus(err) != 4001 || time.Since(began) > time.Second {
		t.Fatalf("%v after %s", err, time.Since(began))
	}
	if g := gate(p.want(200, "GET", "me", nil)); g != "removed" {
		t.Fatalf("the gate is %q", g)
	}
	if g := gate(p.want(200, "GET", "me", nil)); g != "out" {
		t.Fatalf("then it is %q", g)
	}
}

func TestTheOnlyWayInIsNotRemoved(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	list := b.want(200, "GET", "devices", nil)["list"].([]any)
	key := list[1].(map[string]any)["id"].(string)
	b.want(409, "DELETE", "devices/"+key, nil)
	b.want(200, "PUT", "auth/pin", map[string]string{"pin": "123456"})
	b.want(200, "DELETE", "devices/"+key, nil)
}

func TestASignInHolds30DaysAndIsRenewed(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	for range 3 {
		w.clock.Advance(20 * 24 * time.Hour)
		b.want(200, "GET", "devices", nil)
	}
	w.clock.Advance(31 * 24 * time.Hour)
	b.want(401, "GET", "devices", nil)
}

func TestDevrexdAnswersThroughTheGateway(t *testing.T) {
	w := start(t)
	w.inner.HandleFunc("GET /sessions", func(rw http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Cookie") != "" || r.Header.Get("Origin") != "" {
			t.Errorf("devrexd was told who asks: %v", r.Header)
		}
		devapi.Write(rw, 200, []string{"one"})
	})
	w.inner.HandleFunc("POST /sessions/x/messages", func(rw http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		devapi.Write(rw, 200, map[string]string{"got": string(body)})
	})
	b := w.browser(mac)
	b.arrive("KEY")
	if v := b.want(503, "GET", "sessions", nil); v["code"] != "asleep" {
		t.Fatalf("never seen, and asleep: %v", v)
	}
	w.box.set("awake")
	b.want(200, "GET", "sessions", nil)
	if v := b.want(200, "POST", "sessions/x/messages", map[string]string{"text": "hi"}); v["got"] != `{"text":"hi"}` {
		t.Fatalf("%v", v)
	}
	at := w.clock.Now().UnixMilli()
	w.clock.Advance(time.Hour)
	w.box.set("asleep")
	status, data, h := b.raw("GET", "sessions", nil)
	if status != 200 || string(bytes.TrimSpace(data)) != `["one"]` || h.Get("X-Devbox-As-Of") != jsonN(at) {
		t.Fatalf("as it stood: %d %s %v", status, data, h)
	}
	if v := b.want(503, "POST", "sessions/x/messages", map[string]string{}); v["code"] != "asleep" {
		t.Fatalf("%v", v)
	}
	// It is awake, and devrexd is not there.
	w.box.set("awake")
	w.box.inner.Close()
	if v := b.want(502, "GET", "load", nil); v["code"] != "line" {
		t.Fatalf("%v", v)
	}
}

func TestDevrexdsEventsJoinTheLine(t *testing.T) {
	w := start(t)
	w.inner.HandleFunc("GET /events", func(rw http.ResponseWriter, r *http.Request) {
		c, err := websocket.Accept(rw, r, nil)
		if err != nil {
			return
		}
		defer c.CloseNow()
		for _, e := range []string{`{"k":"beat"}`, `{"k":"typed","v":{"text":"typing in a terminal"}}`, `{"k":"session","v":{"id":"a"}}`} {
			_ = c.Write(r.Context(), websocket.MessageText, []byte(e))
		}
		<-r.Context().Done()
	})
	b := w.browser(mac)
	b.arrive("KEY")
	c := b.live("")
	next(t, c)
	w.box.set("awake")
	w.api.PowerChanged()
	if e := next(t, c, "beat"); e.Kind != "power" {
		t.Fatalf("%+v", e)
	}
	up := next(t, c, "beat")
	if up.Kind != "box" || string(up.V) != `{"up":true}` {
		t.Fatalf("%+v", up)
	}
	if e := next(t, c, "beat"); e.Kind != "session" || e.N != up.N+1 {
		t.Fatalf("%+v", e)
	}
	if got := w.box.done(); got != "active: typing in a terminal" {
		t.Fatalf("did %q", got)
	}
	if !w.api.Linked() {
		t.Fatal("not linked")
	}
}

func TestWhatDidNotChangeIsNotSentAgain(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	_, data, h := b.raw("GET", "settings", nil)
	tag := h.Get("ETag")
	if tag == "" || len(data) == 0 {
		t.Fatalf("no tag: %v", h)
	}
	again := func() int {
		req, _ := http.NewRequestWithContext(t.Context(), "GET", "https://"+dev+"/api/v1/settings", nil)
		req.Header.Set("If-None-Match", tag)
		resp, err := b.c.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		return resp.StatusCode
	}
	if code := again(); code != 304 {
		t.Fatalf("the same: %d", code)
	}
	b.want(200, "PATCH", "settings", map[string]any{"look": "day"})
	if code := again(); code != 200 {
		t.Fatalf("another: %d", code)
	}
}

func TestSettingsAreKeptAndOnlyWhatTheyAre(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	v := b.want(200, "GET", "settings", nil)
	if v["pin"] != false || v["version"] != "2.0.0" || v["look"] != "system" {
		t.Fatalf("%v", v)
	}
	b.want(200, "PATCH", "settings", map[string]any{"look": "day", "quiet": map[string]any{"on": false, "from": "23:00", "to": "06:00", "zone": "Europe/Vienna"}})
	if v := b.want(200, "GET", "settings", nil); v["look"] != "day" || v["quiet"].(map[string]any)["on"] != false {
		t.Fatalf("%v", v)
	}
	for _, bad := range []map[string]any{{"other": 1}, {"look": 3}, {"notify": map[string]any{"needs": "now"}}, {"keys": "esc"}} {
		b.want(400, "PATCH", "settings", bad)
	}
}
