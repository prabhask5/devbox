package api

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"

	"github.com/prabhask5/devbox/internal/devapi"
)

// A token with the passcode. Who may come in is no token's to say: one may lie in a script, or be
// found by a program. But an iPhone app does all that the page does. So such a route takes a token
// that sends the passcode with that very request, in its body: `"proof": {"passcode": "…"}`. It
// opens nothing for the next one, is counted with everybody's tries, and is taken out of the body
// before anything else reads that.

// proven looks at the passcode that a token sent, leaves the rest of the body to the route, and
// answers itself where it is not right. The token was looked at before, and is once more right before
// the try and right after it, which may wait for others: one that is stopped meanwhile learns nothing
// here, counts for nothing, and does nothing.
func (a *API) proven(w http.ResponseWriter, r *http.Request) bool {
	data, err := io.ReadAll(http.MaxBytesReader(w, r.Body, bodyLimit))
	body := map[string]json.RawMessage{}
	if err == nil && len(bytes.TrimSpace(data)) > 0 {
		err = json.Unmarshal(data, &body)
	}
	if err != nil {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "The request is not whole.")
		return false
	}
	var proof struct {
		Passcode *string `json:"passcode"`
	}
	if json.Unmarshal(body["proof"], &proof) != nil || proof.Passcode == nil {
		devapi.Refuse(w, http.StatusForbidden, devapi.CodeNeedsProof, "This needs your passcode with it.")
		return false
	}
	delete(body, "proof")
	rest, err := json.Marshal(body)
	if err != nil {
		a.failed(w, r, err)
		return false
	}
	r.Body, r.ContentLength = io.NopCloser(bytes.NewReader(rest)), int64(len(rest))
	is, err := a.try(r.Context(), *proof.Passcode, attempt{still: func() bool { return a.visitor(r) != nil }, token: true})
	switch {
	case err != nil:
		a.failed(w, r, err)
	case is.over:
		devapi.Refuse(w, http.StatusUnauthorized, devapi.CodeSignIn, tokenIsOver)
	case is.right:
		return true
	case is.none:
		devapi.Refuse(w, http.StatusConflict, devapi.CodeNoPasscode, "There is no passcode yet: choose one in DevRex first.")
	case is.wait > 0:
		text := "Too many wrong tries. It waits a while."
		if is.looked {
			text = "Not that one. It waits a while now."
		}
		devapi.Waits(w, text, is.wait, is.looked)
	default:
		// (not a 401: an app takes that for the end of its token)
		devapi.Refuse(w, http.StatusForbidden, devapi.CodeWrongPasscode, "Not that one.")
	}
	return false
}

// stop ends a token, and what it has open.
func (a *API) stop(ctx context.Context, id string) error {
	if _, err := a.db.ExecContext(ctx, `DELETE FROM api_tokens WHERE id = ?`, id); err != nil {
		return err
	}
	a.in.forget()
	a.endAll(tokenID + id)
	a.Say("token", nil)
	return nil
}
