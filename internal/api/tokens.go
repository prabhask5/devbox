package api

import (
	"context"
	"net/http"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
)

// A token of the API is for a program of the user's: the iPhone app, a script. It does not run
// out, and can do what the app does. To let somebody in, or change who may, it needs the passcode
// with that very request (proof.go).
const (
	tokenStart = "dr_"    // how every one begins
	tokenID    = "token." // how its visitor's id does
	tokenShown = 7        // how much of one the list shows
	tokensMax  = 50
)

// program is the visitor a token is, or nil.
func (a *API) program(ctx context.Context, key string) (*visitor, error) {
	if !strings.HasPrefix(key, tokenStart) {
		return nil, nil
	}
	v := &visitor{hash: digest(key)}
	var err error
	v.device, v.until, err = a.in.find(v.hash, func() (id string, until int64, err error) {
		err = a.db.QueryRowContext(ctx, `SELECT id FROM api_tokens WHERE hash = ?`, v.hash).Scan(&id)
		return tokenID + id, a.now().AddDate(100, 0, 0).UnixMilli(), err
	})
	if err != nil || v.device == "" {
		return nil, err
	}
	return v, nil
}

func (a *API) getTokens(w http.ResponseWriter, r *http.Request, v *visitor) {
	rows, err := a.db.QueryContext(r.Context(), `SELECT id, name, start, made, seen, EXISTS (SELECT 1 FROM app_phones WHERE app = api_tokens.id AND kind = 'device') FROM api_tokens ORDER BY made DESC`)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	list := []devapi.Token{}
	for rows.Next() {
		var t devapi.Token
		if err := rows.Scan(&t.ID, &t.Name, &t.Start, &t.Made, &t.Seen, &t.Rings); err != nil {
			a.failed(w, r, err)
			return
		}
		t.This = v.device == tokenID+t.ID
		list = append(list, t)
	}
	if err := rows.Err(); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, list)
}

func (a *API) makeToken(w http.ResponseWriter, r *http.Request, _ *visitor) {
	body, ok := read[struct {
		Name string `json:"name"`
	}](w, r)
	if !ok {
		return
	}
	name := strings.TrimSpace(body.Name)
	if name == "" || len(name) > 80 {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "Say in a few words what it is for.")
		return
	}
	secret := tokenStart + token()
	made := devapi.NewToken{
		Token:  devapi.Token{ID: token()[:16], Name: name, Start: secret[:tokenShown], Made: a.now().UnixMilli()},
		Secret: secret, URL: "https://" + httpx.RequestHost(r),
	}
	res, err := a.db.ExecContext(r.Context(), `INSERT INTO api_tokens (id, hash, name, start, made) SELECT ?, ?, ?, ?, ? WHERE (SELECT count(*) FROM api_tokens) < ?`,
		made.ID, digest(secret), made.Name, made.Start, made.Made, tokensMax)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	if n, _ := res.RowsAffected(); n == 0 {
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "There are fifty tokens already. Stop one you don't need.")
		return
	}
	a.Say("token", nil)
	devapi.Write(w, http.StatusOK, made)
}

// stopToken ends one, and what it has open.
func (a *API) stopToken(w http.ResponseWriter, r *http.Request, _ *visitor) {
	if err := a.stop(r.Context(), r.PathValue("id")); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

const writeWait = 10 * time.Second
