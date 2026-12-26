package api

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
	"github.com/prabhask5/devbox/internal/passkey"
	"github.com/prabhask5/devbox/internal/password"
)

// How long each way in holds.
const (
	signedInFor  = 30 * 24 * time.Hour
	renewAfter   = 24 * time.Hour
	challengeFor = 5 * time.Minute
	linkFor      = 10 * time.Minute
	ticketFor    = time.Minute
	pinTries     = 5
	pinLockedFor = 15 * time.Minute
	challenges   = 1000 // asked for at once, from anywhere
)

const (
	cookieIn   = "devbox_in"
	cookieLink = "devbox_link"
)

// visitor is somebody who is signed in.
type visitor struct {
	device string
	hash   string // of the token
	host   string
	until  time.Time
	cookie bool
}

func token() string {
	b := make([]byte, 32)
	_, _ = rand.Read(b)
	return base64.RawURLEncoding.EncodeToString(b)
}

// digest is how a token, a link or a ticket is kept: 32 random bytes need no slow hash.
func digest(key string) string {
	sum := sha256.Sum256([]byte(key))
	return hex.EncodeToString(sum[:])
}

func bearer(r *http.Request) string {
	key, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
	if !ok {
		return ""
	}
	return key
}

// visitor is who makes a request, or nil. A cookie counts only at the name it was set for.
func (a *API) visitor(r *http.Request) *visitor {
	key, host, cookie := bearer(r), "", false
	if key == "" {
		c, err := r.Cookie(cookieIn)
		if err != nil {
			return nil
		}
		key, host, cookie = c.Value, httpx.RequestHost(r), true
	}
	v := &visitor{hash: digest(key), host: host, cookie: cookie}
	v.device, v.until = a.in.find(v.hash+" "+host, func() (device string, until int64, err error) {
		err = a.db.QueryRowContext(r.Context(), `SELECT device, until FROM tokens WHERE hash = ? AND host = ?`, v.hash, host).Scan(&device, &until)
		return device, until, err
	})
	if !v.until.After(a.now()) {
		return nil
	}
	return v
}

// signIns remembers who is in, so that the editor's every request does not ask the database.
type signIns struct {
	mu   sync.Mutex
	turn int // counts what made it forget: an answer from before one of those is not kept
	all  map[string]signedIn
}

type signedIn struct {
	device string
	until  time.Time
}

const signInsMax = 256

func (s *signIns) find(key string, ask func() (string, int64, error)) (string, time.Time) {
	s.mu.Lock()
	is, ok := s.all[key]
	turn := s.turn
	s.mu.Unlock()
	if ok {
		return is.device, is.until
	}
	device, until, err := ask()
	if err != nil {
		return "", time.Time{}
	}
	is = signedIn{device, time.UnixMilli(until)}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.turn == turn {
		if s.all == nil || len(s.all) >= signInsMax {
			s.all = map[string]signedIn{}
		}
		s.all[key] = is
	}
	return is.device, is.until
}

// forget has everybody looked up again: a device was removed, or a sign-in renewed.
func (s *signIns) forget() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.turn++
	s.all = nil
}

// SignedIn says whether a request, at DevRex's address or the editor's, is somebody's who is in.
func (a *API) SignedIn(r *http.Request) bool { return a.visitor(r) != nil }

// seen notes that a device was here, and renews its sign-in once a day.
func (a *API) seen(w http.ResponseWriter, r *http.Request, v *visitor) {
	now := a.now()
	_, _ = a.db.ExecContext(r.Context(), `UPDATE devices SET seen = ?1 WHERE id = ?2 AND seen < ?1 - 60000`, now.UnixMilli(), v.device)
	if v.until.Sub(now) > signedInFor-renewAfter {
		return
	}
	until := now.Add(signedInFor)
	if _, err := a.db.ExecContext(r.Context(), `UPDATE tokens SET until = ? WHERE hash = ?`, until.UnixMilli(), v.hash); err != nil {
		return
	}
	a.in.forget()
	if !v.cookie {
		return
	}
	if c, err := r.Cookie(cookieIn); err == nil {
		httpx.SetCookie(w, cookieIn, c.Value, signedInFor)
	}
}

// signIn makes a device of who asks, and gives it its cookie.
func (a *API) signIn(w http.ResponseWriter, r *http.Request, how string, key []byte) error {
	name, kind := describe(r.UserAgent())
	now, id := a.now(), token()[:16]
	tx, err := a.db.BeginTx(r.Context(), nil)
	if err != nil {
		return err
	}
	defer tx.Rollback() //nolint:errcheck // after a commit it does nothing
	// The same browser signing in again is not another device.
	fresh := true
	if v := a.visitor(r); v != nil {
		id, fresh = v.device, false
		_, err = tx.ExecContext(r.Context(), `UPDATE devices SET how = ?, passkey = ?, seen = ? WHERE id = ?`, how, key, now.UnixMilli(), id)
	} else {
		_, err = tx.ExecContext(r.Context(), `INSERT INTO devices (id, name, kind, how, passkey, made, seen) VALUES (?, ?, ?, ?, ?, ?, ?)`,
			id, name, kind, how, key, now.UnixMilli(), now.UnixMilli())
	}
	if err != nil {
		return err
	}
	secret, err := grant(r.Context(), tx, id, httpx.RequestHost(r), now)
	if err != nil {
		return err
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	httpx.SetCookie(w, cookieIn, secret, signedInFor)
	a.Say("device", map[string]string{"id": id, "what": "added", "name": name})
	if fresh {
		a.Notify(Notice{Kind: NoticeSystem, Title: "New sign-in", Body: name + " signed in to DevRex. If that was not you, remove it in Settings.", Path: "/settings", Tag: "device-" + id})
	}
	return nil
}

type execer interface {
	ExecContext(ctx context.Context, query string, args ...any) (sql.Result, error)
}

func grant(ctx context.Context, db execer, device, host string, now time.Time) (string, error) {
	secret := token()
	_, err := db.ExecContext(ctx, `INSERT INTO tokens (hash, device, host, until) VALUES (?, ?, ?, ?)`, digest(secret), device, host, now.Add(signedInFor).UnixMilli())
	return secret, err
}

// describe names a device by what its browser says of itself.
func describe(agent string) (name, kind string) {
	has := func(s string) bool { return strings.Contains(agent, s) }
	name, kind = "A computer", "computer"
	switch {
	case has("iPhone"):
		name, kind = "iPhone", "phone"
	case has("iPad"):
		name, kind = "iPad", "tablet"
	case has("Android"):
		name, kind = "Android phone", "phone"
	case has("Macintosh"):
		name = "Mac"
	case has("Windows"):
		name = "Windows PC"
	case has("Linux"):
		name = "Linux PC"
	}
	return name, kind
}

func browser(agent string) string {
	for _, b := range [][2]string{{"Edg/", "Edge"}, {"Firefox/", "Firefox"}, {"FxiOS/", "Firefox"}, {"CriOS/", "Chrome"}, {"Chrome/", "Chrome"}, {"Safari/", "Safari"}} {
		if strings.Contains(agent, b[0]) {
			return b[1]
		}
	}
	return "a browser"
}

func (a *API) hasPasskey(ctx context.Context) (yes bool, err error) {
	err = a.db.QueryRowContext(ctx, `SELECT EXISTS (SELECT 1 FROM passkeys)`).Scan(&yes)
	return yes, err
}

// pinState is whether there is a PIN, and until when it is locked (0: it is not).
func (a *API) pinState(ctx context.Context) (hash string, locked int64, err error) {
	err = a.db.QueryRowContext(ctx, `SELECT hash, locked FROM pin`).Scan(&hash, &locked)
	if errors.Is(err, sql.ErrNoRows) {
		return "", 0, nil
	}
	if locked <= a.now().UnixMilli() {
		locked = 0
	}
	return hash, locked, err
}

// gate is what stands before the app for somebody who is not in.
func (a *API) gate(r *http.Request) (*devapi.Gate, error) {
	pin, locked, err := a.pinState(r.Context())
	if err != nil {
		return nil, err
	}
	if a.linkIn(r) != "" {
		return &devapi.Gate{Is: "first", PIN: pin != ""}, nil
	}
	any, err := a.hasPasskey(r.Context())
	if err != nil {
		return nil, err
	}
	if !any && pin == "" {
		return &devapi.Gate{Is: "setup"}, nil
	}
	return &devapi.Gate{Is: "out", Passkey: any && a.party(httpx.RequestHost(r)), PIN: pin != "", Locked: locked}, nil
}

// party says whether a passkey may be used at host: a passkey is bound to one domain.
func (a *API) party(host string) bool {
	s := a.setup.Load()
	return s != nil && s.Party != "" && (strings.EqualFold(host, s.Party) || strings.HasSuffix(strings.ToLower(host), "."+strings.ToLower(s.Party)))
}

func (a *API) whom(p Place) passkey.Party {
	s := a.setup.Load()
	party := passkey.Party{ID: s.Party, Origins: []string{"https://" + p.Host}}
	if p.Code != "" {
		party.Origins = append(party.Origins, "https://"+p.Code)
	}
	return party
}

func (a *API) getMe(w http.ResponseWriter, r *http.Request) {
	me := devapi.Me{Version: a.o.Version}
	if v := a.visitor(r); v != nil {
		a.seen(w, r, v)
		me.Device = v.device
	} else {
		gate, err := a.gate(r)
		if err != nil {
			a.failed(w, r, err)
			return
		}
		// A cookie that opens nothing any more: this device was removed, or was away for a month.
		if c, err := r.Cookie(cookieIn); err == nil && c.Value != "" && gate.Is == "out" {
			clearCookie(w, cookieIn)
			gate.Is = "removed"
		}
		me.Gate = gate
	}
	devapi.Write(w, http.StatusOK, me)
}

func clearCookie(w http.ResponseWriter, name string) {
	http.SetCookie(w, &http.Cookie{Name: name, Path: "/", MaxAge: -1, HttpOnly: true, Secure: true, SameSite: http.SameSiteLaxMode})
}

// allowed bounds the tries from one address, and says so when there were too many.
func (a *API) allowed(w http.ResponseWriter, r *http.Request) bool {
	if a.tries.Allow(httpx.ClientAddress(r), a.now()) {
		return true
	}
	devapi.Refuse(w, http.StatusTooManyRequests, devapi.CodeLocked, "Too many tries. Wait a minute.")
	return false
}

func read[T any](w http.ResponseWriter, r *http.Request) (v T, ok bool) {
	if !httpx.IsJSON(r) {
		devapi.Refuse(w, http.StatusUnsupportedMediaType, devapi.CodeWrong, "The request has to be JSON.")
		return v, false
	}
	data, err := io.ReadAll(http.MaxBytesReader(w, r.Body, bodyLimit))
	if err == nil {
		err = json.Unmarshal(data, &v)
	}
	if err != nil {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "The request is not whole.")
		return v, false
	}
	return v, true
}

// askPasskey gives the challenge a passkey answers, and which passkeys there are.
func (a *API) askPasskey(w http.ResponseWriter, r *http.Request) {
	p, _, _ := a.Place(httpx.RequestHost(r))
	if !a.party(p.Host) {
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "Passkeys don't work at this address. Use the PIN.")
		return
	}
	rows, err := a.db.QueryContext(r.Context(), `SELECT id FROM passkeys`)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	ids := []passkey.Bytes{}
	for rows.Next() {
		var id []byte
		if err := rows.Scan(&id); err != nil {
			a.failed(w, r, err)
			return
		}
		ids = append(ids, id)
	}
	if err := rows.Err(); err != nil {
		a.failed(w, r, err)
		return
	}
	challenge := token()
	a.mu.Lock()
	full := len(a.challenges) >= challenges
	if !full {
		a.challenges[challenge] = a.now().Add(challengeFor)
	}
	a.mu.Unlock()
	if full {
		devapi.Refuse(w, http.StatusTooManyRequests, devapi.CodeLocked, "Too many tries. Wait a few minutes.")
		return
	}
	devapi.Write(w, http.StatusOK, map[string]any{
		"challenge": challenge, "party": a.setup.Load().Party, "algorithms": passkey.Algorithms, "ids": ids,
	})
}

// answered takes a challenge back, once.
func (a *API) answered(challenge string) []byte {
	a.mu.Lock()
	defer a.mu.Unlock()
	until, ok := a.challenges[challenge]
	delete(a.challenges, challenge)
	if !ok || a.now().After(until) {
		return nil
	}
	raw, _ := base64.RawURLEncoding.DecodeString(challenge)
	return raw
}

func (a *API) usePasskey(w http.ResponseWriter, r *http.Request) {
	if !a.allowed(w, r) {
		return
	}
	body, ok := read[struct {
		Challenge string `json:"challenge"`
		passkey.Held
	}](w, r)
	if !ok {
		return
	}
	p, _, _ := a.Place(httpx.RequestHost(r))
	key := passkey.Key{ID: body.ID}
	err := a.db.QueryRowContext(r.Context(), `SELECT public, count FROM passkeys WHERE id = ?`, []byte(body.ID)).Scan(&key.Public, &key.Count)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		a.failed(w, r, err)
		return
	}
	count, bad := uint32(0), err
	if bad == nil {
		count, bad = a.whom(p).Use(body.Held, key, a.answered(body.Challenge))
	}
	if bad != nil {
		a.log.Info("a passkey was refused", "error", bad)
		a.tries.Failed(a.now())
		devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeRefused, "That passkey is not one of this devbox's.")
		return
	}
	if _, err := a.db.ExecContext(r.Context(), `UPDATE passkeys SET count = ?, seen = ? WHERE id = ?`, count, a.now().UnixMilli(), key.ID); err != nil {
		a.failed(w, r, err)
		return
	}
	a.enter(w, r, browser(r.UserAgent())+", passkey", key.ID)
}

// enter signs in and answers with who it is now.
func (a *API) enter(w http.ResponseWriter, r *http.Request, how string, key []byte) {
	if err := a.signIn(w, r, how, key); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, devapi.Me{Version: a.o.Version})
}

// makePasskey keeps a new passkey, for somebody who is in or who opened a link.
func (a *API) makePasskey(w http.ResponseWriter, r *http.Request) {
	link := a.linkIn(r)
	if a.visitor(r) == nil && link == "" {
		devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeSignIn, "The link is over. Run `devbox passkey` on your server for a new one.")
		return
	}
	body, ok := read[struct {
		Challenge string `json:"challenge"`
		passkey.Made
	}](w, r)
	if !ok {
		return
	}
	p, _, _ := a.Place(httpx.RequestHost(r))
	key, err := a.whom(p).Create(body.Made, a.answered(body.Challenge))
	if err != nil {
		a.log.Info("a new passkey was refused", "error", err)
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeRefused, "The passkey was not made. Try again.")
		return
	}
	name, _ := describe(r.UserAgent())
	now := a.now().UnixMilli()
	if _, err := a.db.ExecContext(r.Context(), `INSERT OR REPLACE INTO passkeys (id, public, count, name, made, seen) VALUES (?, ?, ?, ?, ?, ?)`, key.ID, key.Public, key.Count, name, now, now); err != nil {
		a.failed(w, r, err)
		return
	}
	if link != "" {
		if _, err := a.db.ExecContext(r.Context(), `UPDATE links SET used = ? WHERE hash = ?`, now, link); err != nil {
			a.failed(w, r, err)
			return
		}
		clearCookie(w, cookieLink)
	}
	a.enter(w, r, browser(r.UserAgent())+", passkey", key.ID)
}

func (a *API) usePIN(w http.ResponseWriter, r *http.Request) {
	if !a.allowed(w, r) {
		return
	}
	body, ok := read[struct {
		PIN string `json:"pin"`
	}](w, r)
	if !ok {
		return
	}
	a.tries.Verifying.Lock()
	defer a.tries.Verifying.Unlock()
	hash, locked, err := a.pinState(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	if locked != 0 {
		devapi.Refuse(w, http.StatusLocked, devapi.CodeLocked, "Five wrong tries. The PIN works again in 15 minutes; a passkey works now.")
		return
	}
	if good, _ := password.Verify(hash, body.PIN); hash == "" || !good {
		now := a.now()
		_, err := a.db.ExecContext(r.Context(), `UPDATE pin SET locked = CASE WHEN wrong + 1 >= ?1 THEN ?2 ELSE 0 END, wrong = CASE WHEN wrong + 1 >= ?1 THEN 0 ELSE wrong + 1 END`, pinTries, now.Add(pinLockedFor).UnixMilli())
		if err != nil {
			a.failed(w, r, err)
			return
		}
		devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeRefused, "That is not the PIN.")
		return
	}
	if _, err := a.db.ExecContext(r.Context(), `UPDATE pin SET wrong = 0, locked = 0`); err != nil {
		a.failed(w, r, err)
		return
	}
	a.enter(w, r, browser(r.UserAgent())+", PIN", nil)
}

func (a *API) setPIN(w http.ResponseWriter, r *http.Request, _ *visitor) {
	body, ok := read[struct {
		PIN string `json:"pin"`
	}](w, r)
	if !ok {
		return
	}
	if len(body.PIN) != 6 || strings.Trim(body.PIN, "0123456789") != "" {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "A PIN is six digits.")
		return
	}
	hash, err := password.Hash(body.PIN)
	if err == nil {
		_, err = a.db.ExecContext(r.Context(), `INSERT INTO pin (one, hash) VALUES (1, ?1) ON CONFLICT (one) DO UPDATE SET hash = ?1, wrong = 0, locked = 0`, hash)
	}
	if err != nil {
		a.failed(w, r, err)
		return
	}
	a.Say("settings", nil)
	devapi.Write(w, http.StatusOK, struct{}{})
}

func (a *API) dropPIN(w http.ResponseWriter, r *http.Request, _ *visitor) {
	if _, err := a.db.ExecContext(r.Context(), `DELETE FROM pin`); err != nil {
		a.failed(w, r, err)
		return
	}
	a.Say("settings", nil)
	devapi.Write(w, http.StatusOK, struct{}{})
}

// AddLink keeps a one-time link, by its hash: `devbox passkey` on the server makes the key and
// shows it, and the gateway never sees it before it is opened.
func (a *API) AddLink(ctx context.Context, hash string, until time.Time) error {
	if limit := a.now().Add(linkFor); until.After(limit) {
		until = limit
	}
	_, err := a.db.ExecContext(ctx, `INSERT OR IGNORE INTO links (hash, until) VALUES (?, ?)`, hash, until.UnixMilli())
	return err
}

// linkState tells who made a link what became of it: new, open, used or gone.
func (a *API) linkState(w http.ResponseWriter, r *http.Request) {
	var until, opened, used int64
	state := "gone"
	err := a.db.QueryRowContext(r.Context(), `SELECT until, opened, used FROM links WHERE hash = ?`, digest(r.PathValue("key"))).Scan(&until, &opened, &used)
	switch {
	case err != nil && !errors.Is(err, sql.ErrNoRows):
		a.failed(w, r, err)
		return
	case err != nil:
	case used != 0:
		state = "used"
	case until < a.now().UnixMilli():
	case opened != 0:
		state = "open"
	default:
		state = "new"
	}
	devapi.Write(w, http.StatusOK, map[string]string{"state": state})
}

// openLink ties a link to the browser that opens it first; another gets nothing from it.
func (a *API) openLink(w http.ResponseWriter, r *http.Request) {
	if !a.allowed(w, r) {
		return
	}
	now := a.now().UnixMilli()
	secret := token()
	res, err := a.db.ExecContext(r.Context(), `UPDATE links SET opened = ?1, holder = ?3 WHERE hash = ?2 AND opened = 0 AND until >= ?1`, now, digest(r.PathValue("key")), digest(secret))
	if err != nil {
		a.failed(w, r, err)
		return
	}
	if n, _ := res.RowsAffected(); n == 0 {
		if a.linkIn(r) == "" {
			devapi.Refuse(w, http.StatusGone, devapi.CodeGone, "This link was used, or is older than 10 minutes. Run `devbox passkey` on your server for a new one.")
			return
		}
	} else {
		httpx.SetCookie(w, cookieLink, secret, linkFor)
	}
	devapi.Write(w, http.StatusOK, devapi.Me{Version: a.o.Version, Gate: &devapi.Gate{Is: "first"}})
}

// linkIn is the link the request's browser opened, while it holds, or "".
func (a *API) linkIn(r *http.Request) string {
	c, err := r.Cookie(cookieLink)
	if err != nil {
		return ""
	}
	var hash string
	err = a.db.QueryRowContext(r.Context(), `SELECT hash FROM links WHERE holder = ? AND used = 0 AND until >= ?`, digest(c.Value), a.now().UnixMilli()).Scan(&hash)
	if err != nil {
		return ""
	}
	return hash
}

// makeTicket hands this sign-in over to the editor's address, once and within a minute: no
// cookie is ever set for the whole domain, where any other site under it would get it.
func (a *API) makeTicket(w http.ResponseWriter, r *http.Request, v *visitor) {
	p, _, _ := a.Place(httpx.RequestHost(r))
	if p.Code == "" {
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "There is no editor at this address.")
		return
	}
	body, ok := read[struct {
		Next string `json:"next"`
	}](w, r)
	if !ok {
		return
	}
	key := token()
	if _, err := a.db.ExecContext(r.Context(), `INSERT INTO tickets (hash, device, host, until) VALUES (?, ?, ?, ?)`, digest(key), v.device, p.Code, a.now().Add(ticketFor).UnixMilli()); err != nil {
		a.failed(w, r, err)
		return
	}
	to := url.URL{Scheme: "https", Host: p.Code, Path: devapi.Version + "/auth/ticket/" + key, RawQuery: url.Values{"next": {body.Next}}.Encode()}
	devapi.Write(w, http.StatusOK, map[string]string{"url": to.String()})
}

func (a *API) useTicket(w http.ResponseWriter, r *http.Request, key string) {
	host := httpx.RequestHost(r)
	var device string
	err := a.db.QueryRowContext(r.Context(), `DELETE FROM tickets WHERE hash = ? AND host = ? AND until >= ? RETURNING device`, digest(key), host, a.now().UnixMilli()).Scan(&device)
	if err == nil {
		var secret string
		if secret, err = grant(r.Context(), a.db, device, host, a.now()); err == nil {
			httpx.SetCookie(w, cookieIn, secret, signedInFor)
		}
	}
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		a.log.Error("a ticket was not taken", "error", err)
	}
	// Taken or not, the page says what is next: the editor, or signing in.
	http.Redirect(w, r, safeNext(r.URL.Query().Get("next")), http.StatusSeeOther) //nolint:gosec // safeNext lets only a path of this address through
}

// safeNext returns next if it is a path on this origin, else "/". Browsers treat "//host" and
// "/\host" as another site.
func safeNext(next string) string {
	if len(next) == 0 || next[0] != '/' || len(next) > 1 && (next[1] == '/' || next[1] == '\\') {
		return "/"
	}
	for _, c := range next {
		if c < ' ' || c == 0x7f {
			return "/"
		}
	}
	return next
}

// SignOut signs out whoever makes a request at the editor's address: code-server's own "Sign out".
func (a *API) SignOut(w http.ResponseWriter, r *http.Request) {
	if v := a.visitor(r); v != nil {
		if err := a.remove(r.Context(), v.device); err != nil {
			a.log.Warn("a device could not be signed out", "error", err)
		}
	}
	clearCookie(w, cookieIn)
}

func (a *API) signOut(w http.ResponseWriter, r *http.Request, v *visitor) {
	if err := a.remove(r.Context(), v.device); err != nil {
		a.failed(w, r, err)
		return
	}
	clearCookie(w, cookieIn)
	devapi.Write(w, http.StatusOK, struct{}{})
}
