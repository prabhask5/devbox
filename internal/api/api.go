// Package api is DevRex's API as the gateway serves it: who may come in, whether devbox is
// awake, the one line of live events, and what is passed on to devrexd in the devbox. Nothing here
// wakes devbox by itself or counts as somebody being there: only a person's own press does, and
// says so.
package api

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"database/sql"
	"errors"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
	"github.com/prabhask5/devbox/internal/live"
	"github.com/prabhask5/devbox/internal/sys"
)

// Place is an address DevRex answers at, with the editor's beside it. Both names of a place are
// one sign-in; a cookie never leaves the name it was set for.
type Place struct {
	Host string // dev.example.com
	Code string // code.example.com; "" when this place has no editor
}

// Setup is what `devbox up` told the gateway of DevRex.
type Setup struct {
	Places []Place
	Party  string // what passkeys are bound to: "example.com"; a place outside it has the passcode only
}

// Devbox is what the gateway does with the VM, as the API needs it.
type Devbox interface {
	// Power is whether devbox is there; Log is every sleep and wake kept, the newest first.
	Power() devapi.Power
	Log() []devapi.PowerNote
	// Wake, Sleep and Stay are a person's own presses, cause what the history says of them.
	Wake(by By)
	Sleep(by By) error
	Stay(cause string)
	// StayFrom is a tap on the notification of a sleep, the one announced for sleeps (Unix ms): it
	// calls that one off, and says whether it did. Unlike Stay it never leads to a wake.
	StayFrom(cause string, sleeps int64) bool
	// Active is a person typing in DevRex, which keeps devbox awake.
	Active(detail string)
	// Dial reaches devrexd. It fails while devbox sleeps, and never wakes it.
	Dial(ctx context.Context) (net.Conn, error)
}

// By is who or what asks for a wake or a sleep.
type By struct {
	Cause  string // what the history says: "You, on Mac"
	Name   string // what a notification says it was by: "Mac", "the schedule “Morning check”"
	Device string // whose own press it is, and who is told nothing of it; "" for none
	App    string // the same of an iPhone app or another program: its token, as a visitor's id
}

// Knows is who need not be told of it: a device, or an app.
func (b By) Knows() string {
	if b.Device != "" {
		return b.Device
	}
	return b.App
}

// Options are what an [API] is made of.
type Options struct {
	DB      *sql.DB
	Clock   sys.Clock
	Log     *slog.Logger
	Devbox  Devbox
	Version string
	Timings Timings
	// Web is how the gateway reaches the internet: push services. Nil is directly.
	Web http.RoundTripper
	// Relays is how it reaches the relays of iPhone apps, whose addresses come from the apps. Nil is directly,
	// and only where such a one may be.
	Relays http.RoundTripper
	// Health answers any monitor how the gateway and devbox stand.
	Health http.Handler
}

// Timings are the API's intervals; tests shorten them.
type Timings struct {
	Beat    time.Duration // between heartbeats of the live stream
	Again   time.Duration // before the first try to reach devrexd again; it doubles
	Longest time.Duration // between such tries
	Answer  time.Duration // for devrexd to answer a request that is no stream
	Look    time.Duration // between looks at what is due
	Push    time.Duration // before a push service is asked again
	Relay   time.Duration // for the relay of an iPhone app to answer, whatever drips in
	Body    time.Duration // for a request to arrive whole; twelve times as long for what devrexd gets
}

// DefaultTimings are the production values.
func DefaultTimings() Timings {
	return Timings{Beat: 20 * time.Second, Again: 250 * time.Millisecond, Longest: 5 * time.Second, Answer: 30 * time.Second, Look: 5 * time.Second, Push: 2 * time.Second, Relay: appPatience, Body: 10 * time.Second}
}

// Schema are the API's tables in gateway.db.
var Schema = append([]string{
	`DROP TABLE IF EXISTS computers`,
	`CREATE TABLE IF NOT EXISTS passkeys (id BLOB PRIMARY KEY, public BLOB NOT NULL, count INTEGER NOT NULL, name TEXT NOT NULL, made INTEGER NOT NULL, seen INTEGER NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS pin (one INTEGER PRIMARY KEY CHECK (one = 1), hash TEXT NOT NULL DEFAULT '', wrong INTEGER NOT NULL DEFAULT 0, locked INTEGER NOT NULL DEFAULT 0)`,
	`CREATE TABLE IF NOT EXISTS links (hash TEXT PRIMARY KEY, until INTEGER NOT NULL, opened INTEGER NOT NULL DEFAULT 0, used INTEGER NOT NULL DEFAULT 0, holder TEXT NOT NULL DEFAULT '')`,
	`CREATE TABLE IF NOT EXISTS tickets (hash TEXT PRIMARY KEY, device TEXT NOT NULL, host TEXT NOT NULL, until INTEGER NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS devices (id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, how TEXT NOT NULL, passkey BLOB, made INTEGER NOT NULL, seen INTEGER NOT NULL, push TEXT NOT NULL DEFAULT '')`,
	`CREATE TABLE IF NOT EXISTS tokens (hash TEXT PRIMARY KEY, device TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE, host TEXT NOT NULL, until INTEGER NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS api_tokens (id TEXT PRIMARY KEY, hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL, start TEXT NOT NULL, made INTEGER NOT NULL, seen INTEGER NOT NULL DEFAULT 0)`,
	`CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, v TEXT NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS schedules (id TEXT PRIMARY KEY, made INTEGER NOT NULL, body TEXT NOT NULL, zone TEXT NOT NULL, next INTEGER NOT NULL DEFAULT 0, last INTEGER NOT NULL DEFAULT 0, owed INTEGER NOT NULL DEFAULT 0)`,
	`CREATE TABLE IF NOT EXISTS keys (name TEXT PRIMARY KEY, v BLOB NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS notices (at INTEGER NOT NULL, kind TEXT NOT NULL, body TEXT NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS kept (path TEXT PRIMARY KEY, at INTEGER NOT NULL, body BLOB NOT NULL)`,
	appsSchema,
}, live.Schema...)

// API serves /api/v1.
type API struct {
	o     Options
	db    *sql.DB
	hub   *live.Hub
	log   *slog.Logger
	setup atomic.Pointer[Setup]
	mux   http.Handler
	all   []Route
	tries *httpx.LoginLimiter
	in    signIns
	box   *box

	mu         sync.Mutex
	challenges map[string]time.Time
	// What is open for each device, ended when it is removed.
	open  map[string]map[*context.CancelCauseFunc]struct{}
	power string // the last power event, so that nothing is said twice
	// Sleep and wake are told one after another; the number goes up with each, and one that is not
	// the last any more is not sent.
	powerSends sync.Mutex
	powerSaid  atomic.Int64
	// said has what was sent about each tag: one tag for a session or a sign-in, so it stays small.
	saying   sync.Mutex
	said     map[string]*said
	closing  context.Context
	endLines context.CancelFunc

	// One look at what is due at a time; when devbox was woken for a schedule, and when devrexd was
	// last asked to start it.
	web     *http.Client
	vapid   *ecdsa.PrivateKey   // of its push notifications
	apps    apps                // the iPhone apps
	lines   map[string]*watched // the open streams, by what "ready" called them
	pushes  sync.WaitGroup
	pushing sync.Mutex // guards ended, and that nothing joins pushes once they are waited for
	ended   bool

	dueNow            sync.Mutex
	wokeFor, triedFor map[string]time.Time
}

// New makes the API. It answers nothing until [API.SetUp] says where it is.
func New(ctx context.Context, o Options) (*API, error) {
	hub, err := live.Open(ctx, o.DB, o.Clock)
	if err != nil {
		return nil, err
	}
	a := &API{
		o: o, db: o.DB, hub: hub, log: o.Log, tries: httpx.NewLoginLimiter(),
		challenges: map[string]time.Time{}, open: map[string]map[*context.CancelCauseFunc]struct{}{},
		lines: map[string]*watched{}, web: &http.Client{Transport: o.Web, Timeout: 30 * time.Second},
		wokeFor: map[string]time.Time{}, triedFor: map[string]time.Time{},
	}
	if o.Relays == nil {
		o.Relays = a.relayWeb()
	}
	a.apps.web = &http.Client{Transport: o.Relays, Timeout: o.Timings.Relay, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	a.apps.slots, a.apps.tests, a.apps.lanes = make(chan struct{}, appsAtOnce), map[string]time.Time{}, map[string]*lane{}
	a.apps.shown, a.apps.owed = map[string]*shownActivity{}, map[string]*owedStart{}
	a.apps.moved.Store(true) // what ended while no gateway ran is owed
	a.closing, a.endLines = context.WithCancel(context.Background())
	a.box = newBox(a)
	a.routes()
	return a, nil
}

// SetUp says where DevRex is.
func (a *API) SetUp(s *Setup) { a.setup.Store(s) }

// Run keeps the live line's sources connected and what must outlast a restart written, until
// ctx ends. Then the open lines are ended, so that clients come again to the next gateway.
func (a *API) Run(ctx context.Context) {
	var all sync.WaitGroup
	all.Go(func() { a.box.follow(ctx) })
	all.Go(func() {
		tick := time.NewTicker(5 * time.Second)
		defer tick.Stop()
		for n := 1; ; n++ {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
				if err := a.hub.Keep(ctx); err != nil && ctx.Err() == nil {
					a.log.Warn("the live events were not kept", "error", err)
				}
				if n%12 == 0 {
					a.tidy(ctx)
				}
			}
		}
	})
	all.Go(func() {
		tick := time.NewTicker(a.o.Timings.Look)
		defer tick.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
				a.due(ctx)
				a.flush(ctx)
			}
		}
	})
	all.Go(func() { // by itself: a devbox that does not answer holds up no schedule
		tick := time.NewTicker(a.o.Timings.Look)
		defer tick.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-tick.C:
				a.lookActivities(ctx)
			}
		}
	})
	<-ctx.Done()
	a.endLines()
	all.Wait()
	a.pushing.Lock()
	a.ended = true
	a.pushing.Unlock()
	a.pushes.Wait()
	a.leaveApps()
	last, cancel := context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
	defer cancel()
	if err := a.hub.Keep(last); err != nil {
		a.log.Warn("the live events were not kept", "error", err)
	}
}

// tidy forgets what is over.
func (a *API) tidy(ctx context.Context) {
	now := a.now()
	a.tries.Prune(now)
	a.mu.Lock()
	for c, until := range a.challenges {
		if now.After(until) {
			delete(a.challenges, c)
		}
	}
	a.mu.Unlock()
	for _, q := range []string{
		`DELETE FROM tickets WHERE until < ?1`,
		`DELETE FROM links WHERE until < ?1 - 3600000`,
		`DELETE FROM tokens WHERE until < ?1`,
		`DELETE FROM devices WHERE made < ?1 - 60000 AND id NOT IN (SELECT device FROM tokens)`,
	} {
		if _, err := a.db.ExecContext(ctx, q, now.UnixMilli()); err != nil && ctx.Err() == nil {
			a.log.Warn("what is over was not cleared", "error", err)
			return
		}
	}
}

func (a *API) now() time.Time { return a.o.Clock.Now() }

// Say adds an event to the live line.
func (a *API) Say(kind string, v any) { a.hub.Say(kind, v) }

// Place is the place a request is for, by the host it was sent to: DevRex's own or its editor's.
func (a *API) Place(host string) (p Place, code, ok bool) {
	s := a.setup.Load()
	if s == nil {
		return Place{}, false, false
	}
	for _, p := range s.Places {
		if strings.EqualFold(host, p.Host) {
			return p, false, true
		}
		if p.Code != "" && strings.EqualFold(host, p.Code) {
			return p, true, true
		}
	}
	return Place{}, false, false
}

// Route is a path of the API: its method and the rest of it after /api/v1/, and who it answers.
type Route struct {
	Pattern string
	Who     string // Anyone, SignedIn, Proven or DeviceOnly
}

// Who may ask for a route.
const (
	Anyone     = "anyone"
	SignedIn   = "signed in"                              // a device, or a program with a token
	Proven     = "a device, or a token with the passcode" // who may come in (proof.go)
	DeviceOnly = "a device"                               // never a token: it is about the browser itself
)

const (
	notForTokens = "A token can't do that. Do it in DevRex, in Settings."
	tokenIsOver  = "This token is no good any more. Make another in Settings, API tokens."
)

// Routes are the gateway's own, for the API's description.
func (a *API) Routes() []Route { return a.all }

const (
	signInFirst = "Sign in first."
	notWhole    = "The request is not whole."
)

// whole takes the body of a request in, for as long as one may take, before anything is done with it. It
// answers itself for one that does not arrive.
func (a *API) whole(w http.ResponseWriter, r *http.Request) bool {
	return takeIn(w, r, bodyLimit, a.o.Timings.Body)
}

// wholeForBox is the same for what goes on to devrexd, which may be longer. A file alone goes through as
// it arrives.
func (a *API) wholeForBox(w http.ResponseWriter, r *http.Request) bool {
	return a.box.part(r) == "uploads" || takeIn(w, r, boxLimit, 12*a.o.Timings.Body)
}

func takeIn(w http.ResponseWriter, r *http.Request, most int64, within time.Duration) bool {
	if r.Body == nil || r.Body == http.NoBody {
		return true
	}
	c := http.NewResponseController(w)
	_ = c.SetReadDeadline(time.Now().Add(within))
	data, err := io.ReadAll(http.MaxBytesReader(w, r.Body, most))
	if err != nil { // the time stays over: the server would wait for the rest before it answers
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, notWhole)
		return false
	}
	_ = c.SetReadDeadline(time.Time{})
	r.Body, r.ContentLength = io.NopCloser(bytes.NewReader(data)), int64(len(data))
	return true
}

// routes ties each path to what answers it.
func (a *API) routes() {
	m := http.NewServeMux()
	open := func(pattern string, h http.HandlerFunc) {
		a.all = append(a.all, Route{pattern, Anyone})
		m.HandleFunc(at(pattern), func(w http.ResponseWriter, r *http.Request) {
			if a.whole(w, r) {
				h(w, r)
			}
		})
	}
	// `take` waits for the whole request before anything is done. Whoever was let out meanwhile is out.
	with := func(pattern, who string, take func(http.ResponseWriter, *http.Request) bool, h func(http.ResponseWriter, *http.Request, *visitor)) {
		a.all = append(a.all, Route{pattern, who})
		m.HandleFunc(at(pattern), func(w http.ResponseWriter, r *http.Request) {
			v, err := a.visitor(r)
			if v != nil {
				if !take(w, r) {
					return
				}
				v, err = a.visitor(r)
			}
			if err != nil {
				a.untold(w, r, err)
				return
			}
			if v == nil {
				text := signInFirst
				if bearer(r) != "" {
					text = tokenIsOver
				}
				devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeSignIn, text)
				return
			}
			if who == DeviceOnly && v.isProgram() {
				devapi.Refuse(w, http.StatusForbidden, devapi.CodeRefused, notForTokens)
				return
			}
			if who == Proven && v.isProgram() && !a.proven(w, r) {
				return
			}
			a.seen(w, r, v)
			h(w, r, v)
		})
	}
	in := func(pattern string, h func(http.ResponseWriter, *http.Request, *visitor)) {
		with(pattern, SignedIn, a.whole, h)
	}
	own := func(pattern string, h func(http.ResponseWriter, *http.Request, *visitor)) {
		with(pattern, DeviceOnly, a.whole, h)
	}
	proof := func(pattern string, h func(http.ResponseWriter, *http.Request, *visitor)) {
		with(pattern, Proven, a.whole, h)
	}

	open("GET instance", a.getInstance)
	open("GET openapi.json", a.getDescription)
	open("GET me", a.getMe)
	open("POST auth/passcode", a.usePasscode)
	open("PUT auth/passcode", a.setPasscode)
	proof("POST auth/passcode/check", a.checkPasscode)
	own("POST auth/passcode/later", a.notNow)
	open("GET auth/passkey", a.askPasskey)
	open("POST auth/passkey", a.usePasskey)
	own("PUT auth/passkey", a.makePasskey)
	in("GET auth/passkeys", a.getPasskeys)
	proof("DELETE auth/passkeys/{id}", a.dropPasskey)
	open("GET auth/link/{key}", a.linkState)
	open("POST auth/link/{key}", a.openLink)
	own("POST auth/ticket", a.makeTicket)
	proof("POST auth/out", a.signOut)
	proof("POST auth/out/everywhere", a.signOutAll)
	in("GET devices", a.getDevices)
	proof("POST devices", a.addDevice)
	proof("DELETE devices/{id}", a.dropDevice)
	in("GET tokens", a.getTokens)
	proof("POST tokens", a.makeToken)
	proof("DELETE tokens/{id}", a.stopToken)

	if a.o.Health != nil {
		open("GET health", a.o.Health.ServeHTTP)
	}
	open("GET power", a.getPower)
	in("GET power/log", a.getLog)
	in("POST power/wake", a.wake)
	in("POST power/sleep", a.sleep)
	in("POST power/stay", a.stay)
	in("GET live", a.serveLive)
	in("PUT live/{line}", a.look)

	in("GET settings", a.getSettings)
	in("PATCH settings", a.setSettings)

	own("GET push", a.getPush)
	own("PUT push", a.setPush)
	own("DELETE push", a.dropPush)
	in("POST push/test", a.testPush)
	in("POST push/app", a.ringApp)
	in("DELETE push/app", a.hushApp)
	in("POST push/app/test", a.testApp)

	in("GET schedules", a.getSchedules)
	in("POST schedules", a.putSchedule)
	in("PUT schedules/{id}", a.putSchedule)
	in("DELETE schedules/{id}", a.dropSchedule)
	in("POST schedules/{id}/run", a.runSchedule)

	// Everything else that devrexd knows. Pictures go through it too, as they arrive.
	for _, part := range boxParts {
		with(part, SignedIn, a.wholeForBox, a.box.serve)
		with(part+"/{rest...}", SignedIn, a.wholeForBox, a.box.serve)
	}
	a.all = slices.DeleteFunc(a.all, func(r Route) bool { return !strings.Contains(r.Pattern, " ") })
	m.HandleFunc("/", func(w http.ResponseWriter, _ *http.Request) {
		devapi.Refuse(w, http.StatusNotFound, devapi.CodeGone, "There is nothing at this address.")
	})
	a.mux = devapi.Tagged(m)
}

// at puts a route's path under /api/v1: "GET me" is "GET /api/v1/me".
func at(pattern string) string {
	method, path, ok := strings.Cut(pattern, " ")
	if !ok {
		return devapi.Version + "/" + pattern
	}
	return method + " " + devapi.Version + "/" + path
}

const (
	bodyLimit = 1 << 20
	boxLimit  = 32 << 20 // the most devrexd reads
)

// editors says whether the editor's pages may ask for something, at DevRex's address or at their
// own: what the boot screen and the warning of a sleep need, and no more. Any page may run at the
// editor's address, an app behind its port forwarding too.
func editors(r *http.Request) bool {
	what := strings.TrimPrefix(r.URL.Path, devapi.Version+"/")
	switch r.Method {
	case http.MethodGet:
		return what == "me" || what == "health" || what == "power" || what == "live" || what == "auth/passkey"
	case http.MethodPost:
		return what == "auth/passkey" || what == "auth/passcode" || what == "auth/ticket" || what == "power/wake" || what == "power/stay"
	}
	return r.Method == http.MethodOptions
}

// ServeHTTP answers at a place's /api/v1. The boot screen at the editor's address asks at DevRex's,
// across origins, so that signing in there opens both; and at its own where DevRex's can't be
// reached.
func (a *API) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	p, code, ok := a.Place(httpx.RequestHost(r))
	if !ok {
		devapi.Refuse(w, http.StatusNotFound, devapi.CodeGone, "DevRex is not at this address.")
		return
	}
	h := w.Header()
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("Referrer-Policy", "same-origin")
	h.Add("Vary", "Origin")
	if code {
		if key, ok := strings.CutPrefix(r.URL.Path, devapi.Version+"/auth/ticket/"); ok && r.Method == http.MethodGet {
			a.useTicket(w, r, key)
			return
		}
		if !editors(r) {
			devapi.Refuse(w, http.StatusNotFound, devapi.CodeGone, "That is at DevRex's own address.")
			return
		}
	}
	origin, here := originHost(r), p.Host
	if code {
		here = p.Code
	}
	if origin != "" && !strings.EqualFold(origin, here) {
		if code || p.Code == "" || !strings.EqualFold(origin, p.Code) || !editors(r) {
			devapi.Refuse(w, http.StatusForbidden, devapi.CodeRefused, "Another site asked for this.")
			return
		}
		h.Set("Access-Control-Allow-Origin", r.Header.Get("Origin"))
		h.Set("Access-Control-Allow-Credentials", "true")
		if r.Method == http.MethodOptions {
			h.Set("Access-Control-Allow-Methods", "GET, POST, PUT, PATCH, DELETE")
			h.Set("Access-Control-Allow-Headers", "Content-Type, If-None-Match")
			h.Set("Access-Control-Max-Age", "600")
			w.WriteHeader(http.StatusNoContent)
			return
		}
	}
	// A browser names the page a change comes from; a program that has a token has none.
	if r.Method != http.MethodGet && r.Method != http.MethodHead && origin == "" && bearer(r) == "" {
		devapi.Refuse(w, http.StatusForbidden, devapi.CodeRefused, "The request does not say which page it comes from.")
		return
	}
	a.mux.ServeHTTP(w, r)
}

// originHost is the host of the page a request comes from, "null" for a page without one, and ""
// when it does not say.
func originHost(r *http.Request) string {
	origin := r.Header.Get("Origin")
	if origin == "" {
		return ""
	}
	u, err := url.Parse(origin)
	if err != nil || u.Host == "" {
		return "null"
	}
	return u.Hostname()
}

// failed answers for an error of devbox's own, which the journal has and a person does not need.
func (a *API) failed(w http.ResponseWriter, r *http.Request, err error) {
	if errors.Is(err, context.Canceled) {
		return
	}
	a.log.Error("the API failed", "path", r.URL.Path, "error", err)
	devapi.Refuse(w, http.StatusInternalServerError, devapi.CodeRefused, "Something went wrong on the server. Its log says what.")
}
