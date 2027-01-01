package api

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/netip"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Notifications to an iPhone app that is closed. iOS gives Web Push to no native app, and Apple's own
// service wants a key that only the maker of the app has. The standards dashboard that the app was
// installed from has it, and gives each installed app an address: the relay. For DevRex that is one more
// Web Push subscription, sealed for the phone as for a browser (push.go). What stands on the lock screen
// goes there too, unsealed, because iOS draws it by itself. An app is known by its API token, and what it
// registered goes with that.

const (
	appPatience   = 15 * time.Second // for one request to a relay, all of it
	appTries      = 4
	appSays       = 2600             // bytes before they are sealed: Apple takes 4,096, in which they stand as base64
	appsAtOnce    = 32               // requests to relays on their way
	appAtOnce     = 4                // of those, to one address
	appWaits      = 50               // pushes that wait for one address
	appMoment     = 5 * time.Second  // for what is on its way while the gateway stops
	activityAgain = 30 * time.Second // after one that did not arrive
	startLasts    = 10 * time.Minute // a start that did not arrive is no news after that
	appsAll       = 200              // registrations of every token together
	testEvery     = 5 * time.Second  // for one token
	testLasts     = 20 * time.Second // to all its phones
	activityLasts = 12 * time.Hour   // iOS ends an activity after 8 hours, and takes it off 4 later
	activityCalm  = 15 * time.Second // between two pushes that say only what is done now: iOS gives an app a share of them
)

// itsOwn is on every answer of a relay. Without it an answer is of something in between, as a proxy's while
// the dashboard starts anew: nobody is gone for that, and nothing is final.
const itsOwn = "X-Push-Relay"

// appsOf is what one token may register of a kind, the oldest going first.
var appsOf = map[string]int{"device": 4, "activity_start": 4, "activity": 16}

// appsSchema is the table of what iPhone apps registered.
const appsSchema = `CREATE TABLE IF NOT EXISTS app_phones (endpoint TEXT PRIMARY KEY, kind TEXT NOT NULL, p256dh TEXT NOT NULL, auth TEXT NOT NULL, wants TEXT NOT NULL, about TEXT NOT NULL, app TEXT NOT NULL REFERENCES api_tokens(id) ON DELETE CASCADE, made INTEGER NOT NULL)`

// aRelay is what an address of one looks like. It comes from whoever holds an API token, and no other is
// called.
var aRelay = regexp.MustCompile(`^https://(?:[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?\.)+[A-Za-z][A-Za-z0-9-]*/hooks/apps/push/[A-Za-z0-9_-]{43}$`)

// apps is what the API keeps of the iPhone apps.
type apps struct {
	web   *http.Client
	slots chan struct{}

	mu    sync.Mutex
	tests map[string]time.Time // when each token tested last
	lanes map[string]*lane     // what is on its way to each address, and waits for that
	ended bool                 // the gateway stops: what is told now has a moment

	// moved says that a session is not as it was, an app registered, or something is owed. shown is how
	// each activity stands, by its address; owed are the starts that did not arrive yet. Which sessions
	// were at work at the last look (nil before the first) is the look's own.
	moved atomic.Bool
	shown map[string]*shownActivity
	owed  map[string]*owedStart
	known map[string]bool
}

// shownActivity is what was sent last to an activity, and what became of that.
type shownActivity struct {
	event  string
	is     activity
	at     time.Time
	n      int // counts what is sent: only the last one's answer says how it stands
	going  bool
	there  bool      // it arrived
	before time.Time // after one that did not: nothing is sent again before
}

// owedStart is a session that an app is to show, until it does or that is no news any more.
type owedStart struct {
	until, before time.Time
	going         bool
}

// ---- where a relay may be

// relayWeb connects to a relay, and looks at the very address it connects to.
func (a *API) relayWeb() http.RoundTripper {
	return &http.Transport{
		DialContext: a.dialRelay, TLSHandshakeTimeout: appPatience, MaxResponseHeaderBytes: 64 << 10, IdleConnTimeout: time.Minute, ForceAttemptHTTP2: true,
	}
}

func (a *API) dialRelay(ctx context.Context, network, at string) (net.Conn, error) {
	name, _, err := net.SplitHostPort(at)
	if err != nil {
		return nil, err
	}
	var own []string
	if s := a.setup.Load(); s != nil {
		for _, p := range s.Places {
			own = append(own, p.Host)
		}
	}
	d := net.Dialer{Timeout: 5 * time.Second, Control: func(_, to string, _ syscall.RawConn) error {
		ip, err := netip.ParseAddrPort(to)
		if err != nil || !MayCall(ip.Addr().Unmap(), name, own) {
			return errors.New("its name leads to an address that is not called")
		}
		return nil
	}}
	return d.DialContext(ctx, network, at)
}

// parent is what a name belongs to: `example.com` for `ci.example.com`.
func parent(name string) string {
	if _, of, _ := strings.Cut(strings.ToLower(name), "."); strings.Contains(of, ".") {
		return of
	}
	return ""
}

var shared = netip.MustParsePrefix("100.64.0.0/10") // what a provider shares among its customers, which Tailscale uses too

// MayCall says whether a relay's name may lead to an address: never one of this machine or a link; one of
// a network at home only where the name is of the family of DevRex's own (`ci.example.com` for
// `dev.example.com`), since names at home lead straight into the house.
func MayCall(ip netip.Addr, name string, own []string) bool {
	switch {
	case ip.IsLoopback(), ip.IsUnspecified(), ip.IsMulticast(), ip.IsLinkLocalUnicast(), ip.Is4() && (ip.As4()[0] == 0 || ip.As4()[0] >= 240):
		return false
	case ip.IsPrivate(), shared.Contains(ip):
		of := parent(name)
		return of != "" && slices.ContainsFunc(own, func(o string) bool { return parent(o) == of })
	}
	return true
}

// ---- who registered

// appIn is what an app registers. What else it sends is left out: it may be newer than this gateway.
type appIn struct {
	Endpoint string    `json:"endpoint"`
	Kind     string    `json:"kind,omitempty" one:"device activity activity_start"`
	Keys     *appKeys  `json:"keys,omitempty"`
	Wants    *[]string `json:"wants,omitempty"`
	About    string    `json:"about,omitempty"`
}

type appKeys struct {
	P256dh string `json:"p256dh"`
	Auth   string `json:"auth"`
}

// appTo is a registration.
type appTo struct {
	s                subscription
	kind, about, app string
	name             string    // of the token
	wants            *[]string // nil: everything
}

func (t appTo) want(what string) bool { return t.wants == nil || slices.Contains(*t.wants, what) }

const (
	notARelay = "`endpoint` is the address that the app's standards dashboard gave it."
	notHere   = "This is for an iPhone app, which comes with an API token. A browser has notifications of its own."
)

func isRelay(endpoint string) bool { return len(endpoint) <= 300 && aRelay.MatchString(endpoint) }

// wrong is what is not right with it, or nothing.
func (in *appIn) wrong() string {
	if in.Kind == "" {
		in.Kind = "device"
	}
	keys := in.Kind != "device"
	if !keys && in.Keys != nil {
		s := in.to()
		_, err := s.key()
		secret, bad := unbase64(s.Keys.Auth)
		keys = err == nil && bad == nil && len(secret) == 16
	}
	switch {
	case !isRelay(in.Endpoint):
		return notARelay
	case appsOf[in.Kind] == 0:
		return "`kind` is device, activity or activity_start."
	case !keys:
		return "`keys` are p256dh and auth, which the app made: what comes is sealed with them."
	case in.Wants != nil && (len(*in.Wants) > 50 || slices.ContainsFunc(*in.Wants, func(w string) bool { return len(w) > 60 })):
		return "`wants` is a short list of words."
	case (in.Kind == "activity") != (in.About != "") || len(in.About) > 300:
		return "`about` says which activity it is, and comes with the kind activity alone."
	}
	return ""
}

func (in *appIn) to() (s subscription) {
	s.Endpoint = in.Endpoint
	if in.Keys != nil {
		s.Keys.P256dh, s.Keys.Auth = in.Keys.P256dh, in.Keys.Auth
	}
	return s
}

// ofApp is the API token that asks, and refuses a browser.
func ofApp(w http.ResponseWriter, v *visitor) (string, bool) {
	id, ok := strings.CutPrefix(v.device, tokenID)
	if !ok {
		devapi.Refuse(w, http.StatusForbidden, devapi.CodeRefused, notHere)
	}
	return id, ok
}

func (a *API) ringApp(w http.ResponseWriter, r *http.Request, v *visitor) {
	app, ok := ofApp(w, v)
	if !ok {
		return
	}
	in, ok := read[appIn](w, r)
	if !ok {
		return
	}
	if wrong := in.wrong(); wrong != "" {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, wrong)
		return
	}
	full, err := a.keepApp(r.Context(), app, in)
	switch {
	case err != nil:
		a.failed(w, r, err)
	case full:
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "DevRex keeps 200 of these, and has them. Stop an API token you don't need.")
	default:
		a.apps.moved.Store(true)
		a.Say("token", nil)
		devapi.Write(w, http.StatusOK, okay{true})
	}
}

// keepApp keeps a registration: the oldest of the same token's own go for it, and nothing of another's.
func (a *API) keepApp(ctx context.Context, app string, in appIn) (full bool, err error) {
	wants, _ := json.Marshal(in.Wants)
	s := in.to()
	if in.Kind != "device" {
		s.Keys.P256dh, s.Keys.Auth = "", ""
	}
	tx, err := a.db.BeginTx(ctx, nil)
	if err != nil {
		return false, err
	}
	defer tx.Rollback() //nolint:errcheck // after a commit it does nothing
	if _, err := tx.ExecContext(ctx, `INSERT OR REPLACE INTO app_phones (endpoint, kind, p256dh, auth, wants, about, app, made) VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
		s.Endpoint, in.Kind, s.Keys.P256dh, s.Keys.Auth, string(wants), in.About, app, a.now().UnixMilli()); err != nil {
		return false, err
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM app_phones WHERE app = ?1 AND kind = ?2 AND rowid NOT IN (SELECT rowid FROM app_phones WHERE app = ?1 AND kind = ?2 ORDER BY made DESC, rowid DESC LIMIT ?3)`,
		app, in.Kind, appsOf[in.Kind]); err != nil {
		return false, err
	}
	var n int
	if err := tx.QueryRowContext(ctx, `SELECT count(*) FROM app_phones`).Scan(&n); err != nil || n > appsAll {
		return err == nil, err
	}
	return false, tx.Commit()
}

// okay answers what has nothing to show.
type okay struct {
	OK bool `json:"ok"`
}

type appOut struct {
	Endpoint string `json:"endpoint"`
}

func (a *API) hushApp(w http.ResponseWriter, r *http.Request, v *visitor) {
	app, ok := ofApp(w, v)
	if !ok {
		return
	}
	in, ok := read[appOut](w, r)
	if !ok {
		return
	}
	if !isRelay(in.Endpoint) {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, notARelay)
		return
	}
	if _, err := a.db.ExecContext(r.Context(), `DELETE FROM app_phones WHERE endpoint = ? AND app = ?`, in.Endpoint, app); err != nil {
		a.failed(w, r, err)
		return
	}
	a.Say("token", nil)
	devapi.Write(w, http.StatusOK, okay{true})
}

// theTest is what somebody is sent who wants to see that notifications come.
var theTest = Notice{Kind: NoticeNeeds, Title: "Notifications work", Body: "This is how DevRex reaches this device.", Path: "/settings/notifications", Tag: "test"}

// appTested is what became of a test.
type appTested struct {
	Sent    int     `json:"sent"`
	Failed  int     `json:"failed"`
	Removed int     `json:"removed"` // their dashboard did not know them any more: they ask it for another address
	Error   *string `json:"error"`   // why the last that failed did
}

// testApp sends the test to the iPhones of the app that asks, and answers when their relay has.
func (a *API) testApp(w http.ResponseWriter, r *http.Request, v *visitor) {
	if app, ok := ofApp(w, v); ok {
		if out, ok := a.testApps(w, r, app); ok {
			devapi.Write(w, http.StatusOK, out)
		}
	}
}

// testPushOfApp is the same for an app that presses what the page has, and hears it as the page does.
func (a *API) testPushOfApp(w http.ResponseWriter, r *http.Request, app string) {
	out, ok := a.testApps(w, r, app)
	switch {
	case !ok:
	case out.Sent > 0:
		devapi.Write(w, http.StatusOK, struct{}{})
	case out.Failed > 0:
		devapi.Refuse(w, http.StatusBadGateway, devapi.CodeRefused, notTaken)
	case out.Removed > 0:
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, notKnown)
	default:
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, notOn)
	}
}

func (a *API) testApps(w http.ResponseWriter, r *http.Request, app string) (out appTested, ok bool) {
	now := time.Now()
	a.apps.mu.Lock()
	for id, at := range a.apps.tests {
		if now.Sub(at) >= testEvery {
			delete(a.apps.tests, id)
		}
	}
	_, just := a.apps.tests[app]
	if !just {
		a.apps.tests[app] = now
	}
	a.apps.mu.Unlock()
	if just {
		devapi.RefuseFor(w, http.StatusTooManyRequests, devapi.CodeWait, "A test went out a moment ago. Try again in a few seconds.", testEvery)
		return out, false
	}
	ctx, done := context.WithTimeout(r.Context(), testLasts)
	defer done()
	n := theTest
	n.Kind = "test"
	for _, to := range a.appTargets(ctx, "device") {
		if to.app != app {
			continue
		}
		err := a.toApp(ctx, to, appAlert(n), 1, word{counts: always})
		switch {
		case err == nil:
			out.Sent++
		case errors.Is(err, errPushGone):
			a.forgetApp(to)
			out.Removed++
		default:
			a.log.Warn("the test notification was not sent", "app", to.name, "error", err)
			out.Failed++
			says := strings.ToUpper(err.Error()[:1]) + err.Error()[1:] + "."
			out.Error = &says
		}
	}
	return out, true
}

func (a *API) appTargets(ctx context.Context, kind string) []appTo {
	rows, err := a.db.QueryContext(ctx, `SELECT p.endpoint, p.kind, p.p256dh, p.auth, p.wants, p.about, p.app, t.name FROM app_phones p JOIN api_tokens t ON t.id = p.app WHERE p.kind = ? ORDER BY p.made, p.rowid`, kind)
	if err != nil {
		if ctx.Err() == nil {
			a.log.Warn("which iPhone apps take notifications is not known", "error", err)
		}
		return nil
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	var all []appTo
	for rows.Next() {
		var t appTo
		var wants string
		if rows.Scan(&t.s.Endpoint, &t.kind, &t.s.Keys.P256dh, &t.s.Keys.Auth, &wants, &t.about, &t.app, &t.name) == nil && json.Unmarshal([]byte(wants), &t.wants) == nil {
			all = append(all, t)
		}
	}
	if err := rows.Err(); err != nil {
		a.log.Warn("which iPhone apps take notifications is not known", "error", err)
	}
	return all
}

func (a *API) forgetApp(to appTo) {
	ctx, done := context.WithTimeout(context.Background(), 5*time.Second)
	defer done()
	if _, err := a.db.ExecContext(ctx, `DELETE FROM app_phones WHERE endpoint = ?`, to.s.Endpoint); err != nil {
		a.log.Warn("an iPhone app that takes no more notifications was not forgotten", "app", to.name, "error", err)
	}
	a.Say("token", nil)
}

// ---- what is sent

// appPush is one push, before it is sealed.
type appPush struct {
	says  map[string]any
	high  bool // it is lost when it is read late: it breaks through a Focus
	topic string
	lasts time.Duration
}

func always() bool { return true }

// appAlert is a notification as an iPhone app gets it: what a browser gets, with what iOS wants to know
// besides.
func appAlert(n Notice) appPush {
	p := appPush{lasts: pushLasts}
	switch n.Kind {
	case NoticeNeeds:
		p.high = true
	case NoticePower:
		p.lasts = powerLasts
		p.high = strings.Contains(n.Path, "sleeps=") // it can still be stopped, for a minute
	}
	about := n.Tag
	if about == "" {
		about = n.Path
	}
	level := "active"
	if p.high {
		level = "time-sensitive"
	}
	p.topic = topicOf(about)
	p.says = map[string]any{"title": n.Title, "body": n.Body, "url": n.Path, "kind": n.Kind, "about": about, "thread": n.Kind, "category": n.Kind, "level": level}
	for text := []rune(n.Body); len(plainJSON(p.says)) > appSays && len(text) > 0; {
		text = text[:len(text)*3/4]
		p.says["body"] = string(text) + "…"
	}
	return p
}

// plainJSON writes it without the \u003c of a page: each is a byte less for the text.
func plainJSON(v any) []byte {
	var b bytes.Buffer
	enc := json.NewEncoder(&b)
	enc.SetEscapeHTML(false)
	if enc.Encode(v) != nil {
		return nil // it is made of words and numbers
	}
	return bytes.TrimSpace(b.Bytes())
}

// registered says whether an app still takes what goes to an address: its token may have been stopped, or
// its notifications switched off, since.
func (a *API) registered(ctx context.Context, to appTo) (yes bool, err error) {
	err = a.db.QueryRowContext(ctx, `SELECT EXISTS (SELECT 1 FROM app_phones WHERE endpoint = ? AND app = ?)`, to.s.Endpoint, to.app).Scan(&yes)
	return yes, err
}

// toApp hands one push to the relay of an app, and again where it stumbles or says nothing, while it
// counts and the app is registered. errPushGone: the address is no more.
func (a *API) toApp(ctx context.Context, to appTo, p appPush, tries int, last word) error {
	body, kind := plainJSON(p.says), "application/json"
	if to.kind == "device" {
		sealed, err := to.s.seal(body)
		if err != nil {
			return errors.New("the notification could not be sealed")
		}
		body, kind = sealed, "application/octet-stream"
	}
	until := a.now().Add(p.lasts)
	pause := a.o.Timings.Push
	why := errors.New("too many others are still on their way")
	for try := range tries {
		if try > 0 {
			select {
			case <-ctx.Done():
				return why
			case <-time.After(pause):
			}
		}
		select { // (not while it pauses: others have the slot then)
		case <-ctx.Done():
			return why
		case a.apps.slots <- struct{}{}:
		}
		status, after, err := a.askRelay(ctx, to, p, body, kind, until, try > 0, last)
		<-a.apps.slots
		if err != nil {
			if errors.Is(err, errOver) || errors.Is(err, errPushGone) {
				return err
			}
			why = err
		}
		pause = max(a.o.Timings.Push<<(2*try), after)
		switch status {
		case http.StatusOK, http.StatusCreated, http.StatusAccepted, http.StatusNoContent:
			return nil
		case http.StatusGone:
			return errPushGone
		case 0: // no answer, or none of its own
		case http.StatusTooManyRequests, http.StatusInternalServerError, http.StatusServiceUnavailable, http.StatusGatewayTimeout:
			why = fmt.Errorf("the relay of the app answered %d", status)
		default:
			return fmt.Errorf("the relay of the app answered %d", status)
		}
	}
	return why
}

// askRelay is one request. What Go says of one that failed names the address, and is left out.
func (a *API) askRelay(ctx context.Context, to appTo, p appPush, body []byte, kind string, until time.Time, again bool, last word) (status int, after time.Duration, err error) {
	defer last.turn.take(ctx)()
	if !last.counts() {
		return 0, 0, errOver
	}
	switch is, err := a.registered(ctx, to); {
	case err != nil:
		return 0, 0, errors.New("whether the app is registered cannot be looked up")
	case !is:
		return 0, 0, errOver
	}
	left := until.Sub(a.now())
	if again && left <= 0 {
		return 0, 0, errOver
	}
	proof, err := a.proof(ctx, to.s.Endpoint)
	if err != nil {
		return 0, 0, errors.New("it could not be signed")
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, to.s.Endpoint, bytes.NewReader(body))
	if err != nil {
		return 0, 0, errPushGone
	}
	urgency := "normal"
	if p.high {
		urgency = "high"
	}
	for name, v := range map[string]string{"Authorization": proof, "Content-Type": kind, "TTL": strconv.Itoa(max(0, int(left.Seconds()))), "Urgency": urgency} {
		req.Header.Set(name, v)
	}
	if to.kind == "device" {
		req.Header.Set("Content-Encoding", "aes128gcm")
	}
	if p.topic != "" {
		req.Header.Set("Topic", p.topic)
	}
	resp, err := a.apps.web.Do(req)
	if err != nil {
		return 0, 0, errors.New("the relay of the app cannot be reached")
	}
	_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 4<<10))
	_ = resp.Body.Close()
	if n, err := strconv.Atoi(resp.Header.Get("Retry-After")); err == nil {
		after = max(0, min(time.Duration(n)*time.Second, 10*time.Minute))
	}
	if resp.Header.Get(itsOwn) == "" {
		return 0, after, fmt.Errorf("something before the relay of the app answered %d", resp.StatusCode)
	}
	return resp.StatusCode, after, nil
}

// appSend is a push to one address. `about`: a newer one of the same takes its place while it waits.
type appSend struct {
	to     appTo
	p      appPush
	about  string
	counts func() bool
	done   func(error) // what became of it; nil: nobody asks
	turn   turn
	over   bool // another about the same gives way to it, and did not arrive yet: dropped, it would leave neither
}

// lane is what goes to one address: what waits holds up no other address, and takes nothing from it.
type lane struct {
	waiting []appSend
	running int
	going   []string // what those that run are about, between two tries too
	came    int
	newest  map[string]int  // the number of the last one about each thing
	turns   map[string]turn // and whose turn it is
}

// sendApp sends one push to one app in the background. No browser's notification waits for it, and neither
// does another phone. `ordered`: after what was sent there before, so that a sleep that is tried once more
// does not take the place of the wake after it. Two about the same may come here in either order: what is not
// the last word any more takes the place of nothing.
func (a *API) sendApp(s appSend, ordered bool) {
	key, most := s.to.s.Endpoint, appAtOnce
	if ordered {
		key, most = key+" in order", 1
	}
	var left []appSend
	a.apps.mu.Lock()
	l := a.apps.lanes[key]
	if l == nil {
		l = &lane{newest: map[string]int{}, turns: map[string]turn{}}
		a.apps.lanes[key] = l
	}
	// (here, where the lane is held: whoever is newer said so before it came)
	if !s.counts() {
		if l.running == 0 {
			delete(a.apps.lanes, key)
		}
		a.apps.mu.Unlock()
		if s.done != nil {
			s.done(errOver)
		}
		return
	}
	s.over = slices.Contains(l.going, s.about)
	l.waiting = slices.DeleteFunc(l.waiting, func(o appSend) bool {
		if o.about != s.about {
			return false
		}
		s.over, left = true, append(left, o)
		return true
	})
	l.came++
	n, counts := l.came, s.counts
	l.newest[s.about] = n
	if l.turns[s.about] == nil {
		l.turns[s.about] = make(turn, 1)
	}
	s.turn = l.turns[s.about]
	s.counts = func() bool { // what is late would stand over what is newer
		a.apps.mu.Lock()
		last := l.newest[s.about] == n
		a.apps.mu.Unlock()
		return last && counts()
	}
	l.waiting = append(l.waiting, s)
	// Where too many wait the oldest goes that no other gave way to. Where each has one that did, all stay: they are
	// no more than there may be and those that run.
	if i := slices.IndexFunc(l.waiting, func(o appSend) bool { return !o.over }); len(l.waiting) > appWaits && i >= 0 {
		left = append(left, l.waiting[i])
		l.waiting = slices.Delete(l.waiting, i, i+1)
		a.log.Warn("a push did not reach an iPhone app", "app", s.to.name, "error", "too many others wait")
	}
	if l.running < most {
		l.running++
		go a.runLane(key, l)
	}
	a.apps.mu.Unlock()
	for _, o := range left {
		if o.done != nil {
			o.done(errOver)
		}
	}
}

func (a *API) runLane(key string, l *lane) {
	for {
		a.apps.mu.Lock()
		if len(l.waiting) == 0 {
			if l.running--; l.running == 0 {
				delete(a.apps.lanes, key)
			}
			a.apps.mu.Unlock()
			return
		}
		s := l.waiting[0]
		l.waiting = slices.Delete(l.waiting, 0, 1)
		l.going = append(l.going, s.about)
		lasts := 2 * time.Minute
		if a.apps.ended {
			lasts = appMoment
		}
		a.apps.mu.Unlock()
		ctx, done := context.WithTimeout(context.Background(), lasts)
		err := a.toApp(ctx, s.to, s.p, appTries, word{counts: s.counts, turn: s.turn})
		done()
		a.apps.mu.Lock()
		i := slices.Index(l.going, s.about)
		l.going = slices.Delete(l.going, i, i+1)
		a.apps.mu.Unlock()
		switch {
		case err == nil, errors.Is(err, errOver):
		case errors.Is(err, errPushGone):
			a.forgetApp(s.to)
			a.log.Info("an iPhone app takes no more notifications", "app", s.to.name)
		default:
			a.log.Warn("a push did not reach an iPhone app", "app", s.to.name, "error", err)
		}
		if s.done != nil {
			s.done(err)
		}
	}
}

// leaveApps gives what is on its way a moment while the gateway stops: a relay that hangs does not hold up
// a restart.
func (a *API) leaveApps() {
	for end := time.Now().Add(appMoment); time.Now().Before(end); time.Sleep(10 * time.Millisecond) {
		a.apps.mu.Lock()
		a.apps.ended = true
		left := len(a.apps.lanes)
		a.apps.mu.Unlock()
		if left == 0 {
			return
		}
	}
}

// ringApps sends a notification to every iPhone app that wants its kind, and waits for none.
func (a *API) ringApps(ctx context.Context, n Notice, knows []string, counts func() bool) {
	p := appAlert(n)
	for _, to := range a.appTargets(ctx, "device") {
		if to.want(n.Kind) && !slices.Contains(knows, tokenID+to.app) {
			about := p.says["about"].(string)
			if n.Kind == NoticePower {
				about = NoticePower // the last word is the one that counts
			}
			a.sendApp(appSend{to: to, p: p, about: about, counts: counts}, n.Kind == NoticePower)
		}
	}
}

// ---- what stands on the lock screen

// activity is a session at work, as a lock screen shows it.
type activity struct {
	id, state, title, text string
	started                int64
}

func activityOf(s devapi.Session) activity {
	return activity{id: s.ID, state: s.State, title: s.Title, text: s.Status, started: s.Started / 1000}
}

// atWork says that a session is not at rest: its agent works, asks, or sleeps until its limit is over.
func atWork(s devapi.Session) bool {
	return s.State == devapi.Working || s.State == devapi.Asking || s.State == devapi.Paused
}

const sessionAbout = "session:"

// lookActivities brings what stands on the lock screens in step with the sessions: only where an app
// registered for it, only when something moved or is owed, and never by waking devbox.
func (a *API) lookActivities(ctx context.Context) {
	if !a.apps.moved.Load() || a.o.Devbox.Power().State != "awake" {
		return
	}
	a.apps.moved.Store(false) // first of all: what moves from here on is looked at again
	now := a.now()
	if _, err := a.db.ExecContext(ctx, `DELETE FROM app_phones WHERE kind = 'activity' AND made < ?`, now.Add(-activityLasts).UnixMilli()); err != nil {
		a.apps.moved.Store(true)
		return
	}
	on, starters := a.appTargets(ctx, "activity"), a.appTargets(ctx, "activity_start")
	if len(on)+len(starters) == 0 {
		a.apps.mu.Lock()
		clear(a.apps.shown)
		clear(a.apps.owed)
		a.apps.mu.Unlock()
		a.apps.known = nil
		return
	}
	var list []devapi.Session
	if err := a.box.ask(ctx, http.MethodGet, "/sessions", nil, nil, &list); err != nil {
		a.apps.moved.Store(true)
		return
	}
	sessions := map[string]devapi.Session{}
	for _, s := range list {
		sessions[s.ID] = s
	}
	there := map[string]bool{}
	for _, to := range on {
		there[to.s.Endpoint], there[to.app+" "+strings.TrimPrefix(to.about, sessionAbout)] = true, true
		a.showActivity(to, sessions, now)
	}
	known, first := map[string]bool{}, a.apps.known == nil
	a.apps.mu.Lock()
	for endpoint := range a.apps.shown {
		if !there[endpoint] {
			delete(a.apps.shown, endpoint)
		}
	}
	for id, s := range sessions {
		if !atWork(s) {
			continue
		}
		known[id] = true
		if !first && !a.apps.known[id] { // what began before the first look is no news
			for _, to := range starters {
				if to.want("session") {
					a.apps.owed[to.s.Endpoint+" "+id] = &owedStart{until: now.Add(startLasts)}
				}
			}
		}
	}
	a.apps.known = known
	a.apps.mu.Unlock()
	a.startActivities(starters, sessions, there, now)
}

// showActivity sends an activity how its session stands, where that is not what it has. The registration
// goes once the end arrived: until then it is owed.
func (a *API) showActivity(to appTo, sessions map[string]devapi.Session, now time.Time) {
	id := strings.TrimPrefix(to.about, sessionAbout)
	s, known := sessions[id]
	event, is := "update", activityOf(s)
	if !known {
		is = activity{id: id, state: "ended", title: "DevRex"}
	}
	if !atWork(s) {
		event = "end"
	}
	a.apps.mu.Lock()
	was := a.apps.shown[to.s.Endpoint]
	if was == nil {
		was = &shownActivity{}
		a.apps.shown[to.s.Endpoint] = was
	}
	same := was.event == event && was.is == is
	calm := was.event == event && was.is.state == is.state && was.is.title == is.title
	switch {
	case same && (was.going || was.there):
		a.apps.mu.Unlock()
		return
	case !was.going && now.Before(was.before), calm && !same && now.Sub(was.at) < activityCalm:
		a.apps.moved.Store(true) // it is owed
		a.apps.mu.Unlock()
		return
	}
	was.event, was.is, was.at, was.going, was.there = event, is, now, true, false
	was.n++
	n := was.n
	a.apps.mu.Unlock()
	a.sendActivity(to, event, is, calm, now, func(err error) {
		if err == nil && event == "end" {
			a.forgetApp(to)
		}
		a.apps.mu.Lock()
		defer a.apps.mu.Unlock()
		if was.n != n {
			return
		}
		if was.going, was.there = false, err == nil; err != nil {
			was.before = a.now().Add(activityAgain)
			a.apps.moved.Store(true)
		}
	})
}

// startActivities has the apps show what began, and again where that did not arrive.
func (a *API) startActivities(starters []appTo, sessions map[string]devapi.Session, there map[string]bool, now time.Time) {
	a.apps.mu.Lock()
	defer a.apps.mu.Unlock()
	for key, owed := range a.apps.owed {
		endpoint, id, _ := strings.Cut(key, " ")
		s := sessions[id]
		i := slices.IndexFunc(starters, func(t appTo) bool { return t.s.Endpoint == endpoint })
		if i < 0 || !atWork(s) || there[starters[i].app+" "+id] || now.After(owed.until) {
			delete(a.apps.owed, key)
			continue
		}
		if owed.going {
			continue
		}
		if now.Before(owed.before) {
			a.apps.moved.Store(true)
			continue
		}
		owed.going = true
		go a.sendActivity(starters[i], "start", activityOf(s), false, now, func(err error) {
			a.apps.mu.Lock()
			defer a.apps.mu.Unlock()
			if owed.going = false; err == nil {
				if a.apps.owed[key] == owed {
					delete(a.apps.owed, key)
				}
				return
			}
			owed.before = a.now().Add(activityAgain)
			a.apps.moved.Store(true)
		})
	}
}

func (a *API) sendActivity(to appTo, event string, is activity, calm bool, now time.Time, done func(error)) {
	about := sessionAbout + is.id
	aps := map[string]any{"timestamp": now.Unix(), "event": event, "content-state": map[string]any{
		"state": is.state, "title": is.title, "text": is.text, "done": nil, "started_at": is.started, "ends_at": nil, "version": now.UnixMilli(),
	}}
	switch event {
	case "start":
		aps["attributes-type"] = "DevRexActivityAttributes"
		aps["attributes"] = map[string]any{"what": "session", "about": about, "url": "/sessions/" + is.id}
		aps["alert"] = map[string]any{"title": is.title, "body": is.text}
	case "end": // how it ended can be read for a while; a session that was closed goes at once
		aps["dismissal-date"] = now.Unix()
		if is.state != "ended" {
			aps["dismissal-date"] = now.Add(5 * time.Minute).Unix()
		}
	}
	a.sendApp(appSend{to: to, p: appPush{says: map[string]any{"aps": aps}, high: !calm, lasts: 10 * time.Minute}, about: about, counts: always, done: done}, true)
}
