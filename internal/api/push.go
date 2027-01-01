package api

import (
	"bytes"
	"cmp"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/ecdh"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/hkdf"
	"crypto/rand"
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"slices"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Notifications go out from here, so that they come with every page closed and devbox asleep.
// Web Push: a browser gives an address at its maker's service and a key; what is sent there is
// encrypted to that key (RFC 8291) and signed with the gateway's own (RFC 8292).

// The kinds of a notification, as Settings has them.
const (
	NoticeNeeds  = "needs"  // an agent asks, finished or stopped
	NoticeSystem = "system" // devbox itself
	NoticePower  = "power"  // devbox goes to sleep, or was woken
)

// Notice is one notification.
type Notice struct {
	Kind  string `json:"kind"`
	Title string `json:"title"`
	Body  string `json:"body"`
	Path  string `json:"path"` // what a tap opens
	Tag   string `json:"tag"`  // a later one with the same takes its place
	// Knows are the devices it is about, whose user need not be told. No device is sent them.
	Knows []string `json:"knows,omitempty"`
	// Later is what is sent in its place once it waited for others of its kind: what was about to
	// happen has happened by then.
	Later *Notice `json:"later,omitempty"`
}

const (
	noticeEvery = 30 * time.Minute // for the kinds that are sent together
	pushTries   = 3
	pushLasts   = 12 * time.Hour // how long a push service keeps it for a device that is off
	powerLasts  = time.Hour      // and one about a sleep or a wake, which is worth nothing once it is old
)

// pushServices are where a browser's address may be: the gateway calls no other.
var pushServices = []string{"fcm.googleapis.com", "updates.push.services.mozilla.com", "push.apple.com", "notify.windows.com"}

type subscription struct {
	Endpoint string `json:"endpoint"`
	Keys     struct {
		P256dh string `json:"p256dh"`
		Auth   string `json:"auth"`
	} `json:"keys"`
}

func (s subscription) check() error {
	u, err := url.Parse(s.Endpoint)
	if err != nil || u.Scheme != "https" || u.User != nil || u.Port() != "" || len(s.Endpoint) > 2000 {
		return errors.New("not a push address")
	}
	if !slices.ContainsFunc(pushServices, func(name string) bool {
		return u.Hostname() == name || strings.HasSuffix(u.Hostname(), "."+name)
	}) {
		return fmt.Errorf("%s is no push service that is known", u.Hostname())
	}
	if _, err := s.key(); err != nil {
		return err
	}
	if secret, err := unbase64(s.Keys.Auth); err != nil || len(secret) != 16 {
		return errors.New("its secret is not one")
	}
	return nil
}

func unbase64(s string) ([]byte, error) {
	return base64.RawURLEncoding.DecodeString(strings.TrimRight(s, "="))
}

func (s subscription) key() (*ecdh.PublicKey, error) {
	raw, err := unbase64(s.Keys.P256dh)
	if err != nil {
		return nil, err
	}
	return ecdh.P256().NewPublicKey(raw)
}

// seal encrypts text to a subscription as one aes128gcm record (RFC 8188, 8291).
func (s subscription) seal(text []byte) ([]byte, error) {
	theirs, err := s.key()
	if err != nil {
		return nil, err
	}
	secret, err := unbase64(s.Keys.Auth)
	if err != nil {
		return nil, err
	}
	ours, err := ecdh.P256().GenerateKey(rand.Reader)
	if err != nil {
		return nil, err
	}
	shared, err := ours.ECDH(theirs)
	if err != nil {
		return nil, err
	}
	salt := make([]byte, 16)
	_, _ = rand.Read(salt)
	info := "WebPush: info\x00" + string(theirs.Bytes()) + string(ours.PublicKey().Bytes())
	ikm, err := hkdf.Key(sha256.New, shared, secret, info, 32)
	if err != nil {
		return nil, err
	}
	key, err := hkdf.Key(sha256.New, ikm, salt, "Content-Encoding: aes128gcm\x00", 16)
	if err != nil {
		return nil, err
	}
	nonce, err := hkdf.Key(sha256.New, ikm, salt, "Content-Encoding: nonce\x00", 12)
	if err != nil {
		return nil, err
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, err
	}
	gcm, err := cipher.NewGCM(block)
	if err != nil {
		return nil, err
	}
	out := append([]byte{}, salt...)
	out = binary.BigEndian.AppendUint32(out, 4096)
	out = append(out, 65) // the length of the key after it, which is a point as it is written out
	out = append(out, ours.PublicKey().Bytes()...)
	return gcm.Seal(out, nonce, append(slices.Clone(text), 2), nil), nil
}

// pushKey is the gateway's own key for push services, made once.
func (a *API) pushKey(ctx context.Context) (*ecdsa.PrivateKey, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.vapid != nil {
		return a.vapid, nil
	}
	var raw []byte
	err := a.db.QueryRowContext(ctx, `SELECT v FROM keys WHERE name = 'push'`).Scan(&raw)
	if errors.Is(err, sql.ErrNoRows) {
		made, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
		if err != nil {
			return nil, err
		}
		if raw, err = made.Bytes(); err != nil {
			return nil, err
		}
		if _, err := a.db.ExecContext(ctx, `INSERT INTO keys (name, v) VALUES ('push', ?)`, raw); err != nil {
			return nil, err
		}
	} else if err != nil {
		return nil, err
	}
	key, err := ecdsa.ParseRawPrivateKey(elliptic.P256(), raw)
	if err != nil {
		return nil, err
	}
	a.vapid = key
	return key, nil
}

// proof is what tells a push service who sends (RFC 8292).
func (a *API) proof(ctx context.Context, endpoint string) (string, error) {
	key, err := a.pushKey(ctx)
	if err != nil {
		return "", err
	}
	u, err := url.Parse(endpoint)
	if err != nil {
		return "", err
	}
	contact := "https://github.com/prabhask5/devbox"
	if s := a.setup.Load(); s != nil && len(s.Places) > 0 {
		contact = "https://" + s.Places[0].Host
	}
	claims, _ := json.Marshal(map[string]any{"aud": u.Scheme + "://" + u.Host, "exp": a.now().Add(12 * time.Hour).Unix(), "sub": contact})
	enc := base64.RawURLEncoding.EncodeToString
	text := enc([]byte(`{"typ":"JWT","alg":"ES256"}`)) + "." + enc(claims)
	sum := sha256.Sum256([]byte(text))
	r, s, err := ecdsa.Sign(rand.Reader, key, sum[:])
	if err != nil {
		return "", err
	}
	sig := append(r.FillBytes(make([]byte, 32)), s.FillBytes(make([]byte, 32))...)
	public, err := key.PublicKey.Bytes()
	if err != nil {
		return "", err
	}
	return "vapid t=" + text + "." + enc(sig) + ", k=" + enc(public), nil
}

func (a *API) getPush(w http.ResponseWriter, r *http.Request, _ *visitor) {
	public, err := a.pushPublic(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, map[string]string{"key": public})
}

// pushPublic is DevRex's own key, as a browser makes its address with it.
func (a *API) pushPublic(ctx context.Context) (string, error) {
	key, err := a.pushKey(ctx)
	if err != nil {
		return "", err
	}
	public, err := key.PublicKey.Bytes()
	return base64.RawURLEncoding.EncodeToString(public), err
}

func (a *API) setPush(w http.ResponseWriter, r *http.Request, v *visitor) {
	s, ok := read[subscription](w, r)
	if !ok {
		return
	}
	if err := s.check(); err != nil {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "This browser gave no address that notifications can go to: "+err.Error()+".")
		return
	}
	data, _ := json.Marshal(s)
	// A browser that signed in again is another device with the same address.
	if _, err := a.db.ExecContext(r.Context(), `UPDATE devices SET push = '' WHERE push = ?`, string(data)); err != nil {
		a.failed(w, r, err)
		return
	}
	if _, err := a.db.ExecContext(r.Context(), `UPDATE devices SET push = ? WHERE id = ?`, string(data), v.device); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

func (a *API) dropPush(w http.ResponseWriter, r *http.Request, v *visitor) {
	if _, err := a.db.ExecContext(r.Context(), `UPDATE devices SET push = '' WHERE id = ?`, v.device); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

// What a device hears that got no test.
const (
	notOn    = "Notifications are off on this device."
	notKnown = "The push service no longer knows this device. Switch notifications on again."
	notTaken = "The push service did not take it. Try again in a moment."
)

// topicOf is what a notification is about, as a push service takes it: a newer one takes its place there
// too.
func topicOf(about string) string {
	sum := sha256.Sum256([]byte(about))
	return base64.RawURLEncoding.EncodeToString(sum[:18])
}

// testPush sends one to the device that asks, whatever the settings say of the kinds, and waits for what
// its push service answers.
func (a *API) testPush(w http.ResponseWriter, r *http.Request, v *visitor) {
	if v.isProgram() {
		a.testPushOfApp(w, r, strings.TrimPrefix(v.device, tokenID))
		return
	}
	var data string
	if err := a.db.QueryRowContext(r.Context(), `SELECT push FROM devices WHERE id = ?`, v.device).Scan(&data); err != nil {
		a.failed(w, r, err)
		return
	}
	var s subscription
	if data == "" || json.Unmarshal([]byte(data), &s) != nil {
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, notOn)
		return
	}
	err := a.deliver(r.Context(), s, theTest, word{counts: always})
	switch {
	case errors.Is(err, errPushGone):
		if _, err := a.db.ExecContext(r.Context(), `UPDATE devices SET push = '' WHERE id = ?`, v.device); err != nil {
			a.failed(w, r, err)
			return
		}
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, notKnown)
	case err != nil:
		a.log.Warn("the test notification was not sent", "device", v.device, "error", err)
		devapi.Refuse(w, http.StatusBadGateway, devapi.CodeRefused, notTaken)
	default:
		devapi.Write(w, http.StatusOK, struct{}{})
	}
}

// Notify sends a notification as the settings say: at once, with others of its kind, or not at
// all. One about what somebody has open on a screen is not sent.
func (a *API) Notify(n Notice) {
	ctx, done := context.WithTimeout(context.Background(), 10*time.Second)
	defer done()
	if strings.TrimSpace(n.Title) == "" || strings.TrimSpace(n.Body) == "" {
		a.log.Warn("a notification without a title or a text was not sent", "path", n.Path)
		return
	}
	if n.Kind == NoticePower {
		a.powerSaid.Add(1) // what is still on its way is older than this one
	} else if a.shown(n) {
		return
	}
	var kinds map[string]string
	if err := a.setting(ctx, "notify", &kinds); err != nil {
		a.log.Warn("the settings cannot be read", "error", err)
	}
	how := kinds[n.Kind]
	if how == "off" {
		return
	}
	if how == "batched" {
		data, _ := json.Marshal(n)
		if _, err := a.db.ExecContext(ctx, `INSERT INTO notices (at, kind, body) VALUES (?, ?, ?)`, a.now().UnixMilli(), n.Kind, string(data)); err != nil {
			a.log.Warn("a notification was not kept for later", "error", err)
		}
		return
	}
	a.send(n)
}

// Withdraw takes back what waits to be sent about a sleep that was called off.
func (a *API) Withdraw() {
	ctx, done := context.WithTimeout(context.Background(), 10*time.Second)
	defer done()
	a.powerSaid.Add(1)
	if _, err := a.db.ExecContext(ctx, `DELETE FROM notices WHERE kind = ? AND json_extract(body, '$.later') IS NOT NULL`, NoticePower); err != nil {
		a.log.Warn("a notification that waited was not taken back", "error", err)
	}
}

// send sends n in the background. One that is not the last word on its subject any more is given
// up: a sleep or a question that is tried once more after a push service stumbled would otherwise
// take the place of the newer one. Those about sleep and wake go one after another as well.
func (a *API) send(n Notice) {
	if n.Kind != NoticePower {
		is := a.lastWord(n.Tag)
		a.behind(func() { a.push(n, is) })
		return
	}
	is := a.powerSaid.Load()
	a.behind(func() {
		a.powerSends.Lock()
		defer a.powerSends.Unlock()
		a.push(n, word{counts: func() bool { return a.powerSaid.Load() == is }})
	})
}

// word is what is sent about something: counts says whether it is still the last.
type word struct {
	counts func() bool
	turn   turn
}

// turn is whose try is on its way: an older one that was sent off a moment before a newer one could
// arrive after it. nil: there is nothing to wait for.
type turn chan struct{}

// turnWaits is how long a newer one waits for that at the most: a service that hangs does not hold it up.
const turnWaits = time.Second

// take waits for the turn, and gives back what ends it.
func (t turn) take(ctx context.Context) func() {
	if t == nil {
		return func() {}
	}
	select {
	case t <- struct{}{}:
		return func() { <-t }
	case <-ctx.Done():
	case <-time.After(turnWaits):
	}
	return func() {}
}

// said is what was sent about one tag: how many, and whose turn it is.
type said struct {
	n    int
	turn turn
}

// lastWord makes what is sent now the last word of its tag.
func (a *API) lastWord(tag string) word {
	if tag == "" {
		return word{counts: always}
	}
	a.saying.Lock()
	defer a.saying.Unlock()
	if a.said == nil {
		a.said = map[string]*said{}
	}
	about := a.said[tag]
	if about == nil {
		about = &said{turn: make(turn, 1)}
		a.said[tag] = about
	}
	about.n++
	is := about.n
	return word{turn: about.turn, counts: func() bool {
		a.saying.Lock()
		defer a.saying.Unlock()
		return about.n == is
	}}
}

// behind runs a push in the background. What is told while the server stops (a wake that ends then) is
// sent before whoever tells it goes on: the gateway waits for those, and nobody for a new push.
func (a *API) behind(push func()) {
	a.pushing.Lock()
	if a.ended {
		a.pushing.Unlock()
		push()
		a.leaveApps() // after the browsers
		return
	}
	a.pushes.Go(push)
	a.pushing.Unlock()
}

// flush sends what waited: a kind that comes together every 30 minutes, and what waited for
// another reason (its kind comes at once by now) with the next look.
func (a *API) flush(ctx context.Context) {
	rows, err := a.db.QueryContext(ctx, `SELECT kind, min(at) FROM notices GROUP BY kind`)
	if err != nil {
		return
	}
	first := map[string]int64{}
	for rows.Next() {
		var at int64
		var kind string
		if rows.Scan(&kind, &at) == nil {
			first[kind] = at
		}
	}
	_ = rows.Close()
	if rows.Err() != nil || len(first) == 0 {
		return
	}
	var kinds map[string]string
	_ = a.setting(ctx, "notify", &kinds)
	for kind, since := range first {
		if kinds[kind] == "batched" && a.now().UnixMilli()-since < noticeEvery.Milliseconds() {
			continue
		}
		// (what is taken out is what is sent: another may have come since the list was read)
		list, err := a.takeNotices(ctx, kind)
		if err != nil {
			a.log.Warn("the notifications that waited were not cleared", "error", err)
			continue
		}
		if len(list) > 0 {
			a.send(summary(kind, list))
		}
	}
}

// takeNotices takes out what waited of a kind, the oldest first.
func (a *API) takeNotices(ctx context.Context, kind string) ([]Notice, error) {
	rows, err := a.db.QueryContext(ctx, `DELETE FROM notices WHERE kind = ? RETURNING at, rowid, body`, kind)
	if err != nil {
		return nil, err
	}
	defer func() { _ = rows.Close() }()
	type waited struct {
		at, row int64
		n       Notice
	}
	var all []waited
	for rows.Next() {
		var w waited
		var body string
		if err := rows.Scan(&w.at, &w.row, &body); err != nil {
			return nil, err
		}
		if json.Unmarshal([]byte(body), &w.n) == nil {
			all = append(all, w)
		}
	}
	slices.SortFunc(all, func(x, y waited) int { return cmp.Or(cmp.Compare(x.at, y.at), cmp.Compare(x.row, y.row)) })
	var list []Notice
	for _, w := range all {
		list = append(list, w.n)
	}
	return list, rows.Err()
}

// summary is one notification for several. The last word on each thing counts, and devbox is one
// thing: asleep or awake.
func summary(kind string, list []Notice) Notice {
	if kind == NoticePower {
		n := list[len(list)-1]
		if n.Later != nil {
			return *n.Later
		}
		return n
	}
	last := map[string]int{}
	for i, n := range list {
		last[n.Tag+"\x00"+n.Path] = i
	}
	var kept []Notice
	for i, n := range list {
		if last[n.Tag+"\x00"+n.Path] == i {
			kept = append(kept, n)
		}
	}
	if len(kept) == 1 {
		return kept[0]
	}
	what := map[string]string{NoticeNeeds: "sessions need you", NoticeSystem: "notices from devbox"}[kind]
	path := map[string]string{NoticeNeeds: "/", NoticeSystem: "/devbox"}[kind]
	var lines []string
	for _, n := range kept[:min(len(kept), 4)] {
		lines = append(lines, n.Title)
	}
	if more := len(kept) - 4; more > 0 {
		lines = append(lines, fmt.Sprintf("and %d more", more))
	}
	return Notice{Kind: kind, Title: fmt.Sprintf("%d %s", len(kept), what), Body: strings.Join(lines, "\n"), Path: path, Tag: "summary-" + kind}
}

// push sends a notification to every device that takes them, while it counts.
func (a *API) push(n Notice, is word) {
	ctx, done := context.WithTimeout(context.Background(), 2*time.Minute)
	defer done()
	type to struct {
		id string
		s  subscription
	}
	knows := n.Knows
	if n.Kind == NoticePower {
		// Who looks at the page of devbox sees it there; the others are told all the same.
		knows = append(slices.Clone(knows), a.showing("/devbox")...)
	}
	n.Knows, n.Later = nil, nil
	a.ringApps(ctx, n, knows, is.counts) // before the browsers' rows are open: two lists at once wait for each other's connection
	rows, err := a.db.QueryContext(ctx, `SELECT id, push FROM devices WHERE push <> ''`)
	if err != nil {
		a.log.Warn("a notification was not sent", "title", n.Title, "error", err)
		return
	}
	var all []to
	for rows.Next() {
		var t to
		var data string
		if rows.Scan(&t.id, &data) == nil && !slices.Contains(knows, t.id) && json.Unmarshal([]byte(data), &t.s) == nil {
			all = append(all, t)
		}
	}
	_ = rows.Close()
	if err := rows.Err(); err != nil {
		a.log.Warn("a notification was not sent", "title", n.Title, "error", err)
	}
	for _, t := range all {
		err := a.deliver(ctx, t.s, n, is)
		switch {
		case errors.Is(err, errOver):
			a.log.Info("a notification was not sent: something newer is", "title", n.Title)
			return
		case errors.Is(err, errPushGone):
			// Its user turned notifications off, or removed the app.
			_, _ = a.db.ExecContext(ctx, `UPDATE devices SET push = '' WHERE id = ?`, t.id)
			a.log.Info("a device takes no more notifications", "device", t.id)
		case err != nil:
			a.log.Warn("a notification was not sent", "title", n.Title, "device", t.id, "error", err)
		}
	}
	if len(all) > 0 {
		a.log.Info("a notification was sent", "kind", n.Kind, "title", n.Title, "devices", len(all))
	}
}

var (
	errPushGone = errors.New("the address is gone")
	errOver     = errors.New("it is not the last word any more")
)

// tell asks the push service once, where it is still the last word.
func (a *API) tell(req *http.Request, is word) (*http.Response, error) {
	defer is.turn.take(req.Context())()
	if !is.counts() {
		return nil, errOver
	}
	resp, err := a.web.Do(req)
	if err != nil {
		return nil, err
	}
	_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 4<<10))
	return resp, resp.Body.Close()
}

func (a *API) deliver(ctx context.Context, s subscription, n Notice, is word) error {
	text, err := json.Marshal(n)
	if err != nil {
		return err
	}
	if len(text) > 3000 {
		n.Body = string([]rune(n.Body)[:500]) + "…"
		text, _ = json.Marshal(n)
	}
	var last error
	for try := range pushTries {
		if try > 0 {
			select {
			case <-ctx.Done():
				return ctx.Err()
			case <-time.After(time.Duration(try) * a.o.Timings.Push):
			}
		}
		body, err := s.seal(text)
		if err != nil {
			return err
		}
		proof, err := a.proof(ctx, s.Endpoint)
		if err != nil {
			return err
		}
		req, err := http.NewRequestWithContext(ctx, http.MethodPost, s.Endpoint, bytes.NewReader(body))
		if err != nil {
			return err
		}
		req.Header.Set("Authorization", proof)
		req.Header.Set("Content-Encoding", "aes128gcm")
		req.Header.Set("Content-Type", "application/octet-stream")
		// A sleep is told a minute before: a phone that waits for a good moment would hear of it
		// too late to stop it.
		lasts, urgency := pushLasts, "high"
		switch n.Kind {
		case NoticePower:
			lasts = powerLasts
		case NoticeSystem:
			urgency = "normal"
		}
		req.Header.Set("TTL", fmt.Sprint(int(lasts.Seconds())))
		req.Header.Set("Urgency", urgency)
		if n.Tag != "" {
			req.Header.Set("Topic", topicOf(n.Tag))
		}
		resp, err := a.tell(req, is)
		if errors.Is(err, errOver) {
			return err
		}
		if err != nil {
			last = err
			continue
		}
		switch {
		case resp.StatusCode/100 == 2:
			return nil
		case resp.StatusCode == http.StatusNotFound || resp.StatusCode == http.StatusGone:
			return errPushGone
		}
		last = fmt.Errorf("the push service answered %s", resp.Status)
		if resp.StatusCode/100 == 4 && resp.StatusCode != http.StatusTooManyRequests {
			return last
		}
	}
	return last
}
