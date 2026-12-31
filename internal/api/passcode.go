package api

import (
	"context"
	"database/sql"
	"errors"
	"net/http"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/password"
)

// The passcode opens DevRex everywhere, whatever else does. Its page is open to the internet, so
// that wrong tries are counted together, whoever makes them, and wait longer and longer; who is in
// already, and a passkey, go on meanwhile.
const (
	leastDigits = 6
	mostDigits  = 12
	freeTries   = 5
	firstWait   = 30 * time.Second
	longestWait = time.Hour
)

// What is kept beside the passcode in the table of keys: how many digits it has, and that this
// DevRex's user was asked for one and said not now.
const (
	keyDigits = "passcode-digits"
	keyAsked  = "passcode-asked"
)

type passcode struct {
	hash   string // "" while there is none
	digits int
	wrong  int
	until  time.Time // none is looked at before
}

// passcode reads it. One that says nothing of its length has six digits, as every one had once.
func (a *API) passcode(ctx context.Context) (p passcode, err error) {
	var until int64
	err = a.db.QueryRowContext(ctx, `SELECT hash, wrong, locked, coalesce((SELECT CAST(v AS INTEGER) FROM keys WHERE name = ?), ?) FROM pin`, keyDigits, leastDigits).
		Scan(&p.hash, &p.wrong, &until, &p.digits)
	if errors.Is(err, sql.ErrNoRows) {
		return passcode{}, nil
	}
	p.until = time.UnixMilli(until)
	return p, err
}

// waits is how long none is looked at now.
func (p passcode) waits(now time.Time) time.Duration { return max(0, p.until.Sub(now)) }

func seconds(d time.Duration) int64 { return int64((d + time.Second - 1) / time.Second) }

// waitAfter is how long it waits after so many wrong tries in a row.
func waitAfter(wrong int) time.Duration {
	if wrong < freeTries {
		return 0
	}
	wait := firstWait
	for range wrong - freeTries {
		if wait *= 2; wait >= longestWait {
			return longestWait
		}
	}
	return wait
}

// tried is what became of a passcode that somebody gave.
type tried struct {
	right  bool
	looked bool          // it was looked at: while everybody waits, none is
	none   bool          // there is none that it could be
	over   bool          // whoever sent it was let out meanwhile: it says nothing of the passcode
	wait   time.Duration // before another is looked at
}

// attempt is who gives one.
type attempt struct {
	still func() bool // whether they are still in; nil: nobody in particular
	token bool        // it came with a token, which is told where there is no passcode
}

// try looks at a passcode, and counts one that is wrong. One is looked at at a time: each takes
// 64 MiB, and many at once are no more tries than one after another. That takes time, so whether
// who gave it may still ask is looked at when its turn has come, and again when it was looked at.
func (a *API) try(ctx context.Context, given string, by attempt) (tried, error) {
	a.tries.Verifying.Lock()
	defer a.tries.Verifying.Unlock()
	over := func() bool { return by.still != nil && !by.still() }
	if over() {
		return tried{over: true}, nil
	}
	is, err := a.passcode(ctx)
	if err != nil {
		return tried{}, err
	}
	if by.token && is.hash == "" {
		return tried{none: true}, nil
	}
	now := a.now()
	if wait := is.waits(now); wait > 0 {
		return tried{wait: wait}, nil
	}
	good, _ := password.Verify(is.hash, given)
	if over() {
		return tried{over: true}, nil
	}
	if is.hash == "" || !good {
		wait := waitAfter(is.wrong + 1)
		_, err := a.db.ExecContext(ctx, `UPDATE pin SET wrong = wrong + 1, locked = ?`, now.Add(wait).UnixMilli())
		return tried{looked: true, wait: wait}, err
	}
	_, err = a.db.ExecContext(ctx, `UPDATE pin SET wrong = 0, locked = 0`)
	return tried{right: err == nil, looked: true}, err
}

// right looks at a browser's passcode, and answers itself for one that is not right. `in`: for
// somebody who is signed in, and has to be still.
func (a *API) right(w http.ResponseWriter, r *http.Request, given string, in bool) bool {
	var by attempt
	if in {
		by.still = func() bool { return a.visitor(r) != nil }
	}
	is, err := a.try(r.Context(), given, by)
	switch {
	case err != nil:
		a.failed(w, r, err)
	case is.over:
		devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeSignIn, signInFirst)
	case is.right:
		return true
	case !is.looked:
		devapi.RefuseFor(w, http.StatusTooManyRequests, devapi.CodeWait, "Too many wrong tries. It waits a while.", is.wait)
	case is.wait > 0:
		devapi.RefuseFor(w, http.StatusUnauthorized, devapi.CodeRefused, "Not that one.", is.wait)
	default:
		devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeRefused, "Not that one.")
	}
	return false
}

type givenPasscode struct {
	Passcode string `json:"passcode"`
	Was      string `json:"was,omitempty"` // the one there is, to change it
}

// usePasscode signs in with it.
func (a *API) usePasscode(w http.ResponseWriter, r *http.Request) {
	body, ok := read[givenPasscode](w, r)
	if ok && a.right(w, r, body.Passcode, false) {
		a.enter(w, r, browser(r.UserAgent())+", passcode", nil)
	}
}

// checkPasscode looks at it for somebody who is in: before it is changed, and for the lock of a
// device whose passcode was changed on another.
func (a *API) checkPasscode(w http.ResponseWriter, r *http.Request, v *visitor) {
	if v.isProgram() { // it was looked at, as the token's proof
		devapi.Write(w, http.StatusOK, struct{}{})
		return
	}
	body, ok := read[givenPasscode](w, r)
	if ok && a.right(w, r, body.Passcode, true) {
		devapi.Write(w, http.StatusOK, struct{}{})
	}
}

// setPasscode chooses it: with a link of the server's, which signs in as well, or signed in, with
// the one there is. A token sends that one as its proof, and changes it for nobody but who knows it.
func (a *API) setPasscode(w http.ResponseWriter, r *http.Request) {
	link, v := a.linkIn(r), a.visitor(r)
	token := bearer(r) != ""
	if token {
		if v == nil {
			devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeSignIn, tokenIsOver)
			return
		}
		if !a.proven(w, r) {
			return
		}
		link = "" // (a token signs nobody in)
	}
	if link == "" && v == nil {
		devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeSignIn, "The link is over. Run `devbox passcode` on your server for a new one.")
		return
	}
	body, ok := read[givenPasscode](w, r)
	if !ok {
		return
	}
	if n := len(body.Passcode); n < leastDigits || n > mostDigits || strings.Trim(body.Passcode, "0123456789") != "" {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "A passcode is 6 to 12 digits.")
		return
	}
	if link == "" && !token {
		is, err := a.passcode(r.Context())
		if err != nil {
			a.failed(w, r, err)
			return
		}
		if is.hash != "" && !a.right(w, r, body.Was, true) {
			return
		}
	}
	hash, err := password.Hash(body.Passcode)
	if err == nil {
		err = a.keepPasscode(r.Context(), hash, len(body.Passcode), link)
	}
	if err != nil {
		a.failed(w, r, err)
		return
	}
	a.Say("settings", nil)
	if link == "" {
		devapi.Write(w, http.StatusOK, devapi.Me{Version: a.o.Version})
		return
	}
	clearCookie(w, cookieLink)
	a.enter(w, r, browser(r.UserAgent())+", passcode", nil)
}

func (a *API) keepPasscode(ctx context.Context, hash string, digits int, link string) error {
	tx, err := a.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback() //nolint:errcheck // after a commit it does nothing
	if _, err := tx.ExecContext(ctx, `INSERT INTO pin (one, hash) VALUES (1, ?1) ON CONFLICT (one) DO UPDATE SET hash = ?1, wrong = 0, locked = 0`, hash); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `INSERT OR REPLACE INTO keys (name, v) VALUES (?, ?)`, keyDigits, digits); err != nil {
		return err
	}
	if link != "" {
		if _, err := tx.ExecContext(ctx, `UPDATE links SET used = ? WHERE hash = ?`, a.now().UnixMilli(), link); err != nil {
			return err
		}
	}
	return tx.Commit()
}

// toChoose says whether somebody who is in is to be asked for a passcode: there is none, and nobody
// was asked yet.
func (a *API) toChoose(ctx context.Context) (yes bool, err error) {
	err = a.db.QueryRowContext(ctx, `SELECT NOT EXISTS (SELECT 1 FROM pin WHERE hash <> '') AND NOT EXISTS (SELECT 1 FROM keys WHERE name = ?)`, keyAsked).Scan(&yes)
	return yes, err
}

// notNow is what somebody says who does not want a passcode yet: it is not asked for again.
func (a *API) notNow(w http.ResponseWriter, r *http.Request, _ *visitor) {
	if _, err := a.db.ExecContext(r.Context(), `INSERT OR REPLACE INTO keys (name, v) VALUES (?, 1)`, keyAsked); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}
