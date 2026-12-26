package api

import (
	"context"
	"encoding/base64"
	"errors"
	"net/http"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
)

var errRemoved = errors.New("this device was removed")

// A passkey in the list of devices has an id of this kind.
const keyID = "key."

func (a *API) getDevices(w http.ResponseWriter, r *http.Request, v *visitor) {
	list := []devapi.Device{}
	rows, err := a.db.QueryContext(r.Context(), `SELECT id, name, how, seen FROM devices ORDER BY id = ? DESC, seen DESC`, v.device)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	for rows.Next() {
		var d devapi.Device
		if err := rows.Scan(&d.ID, &d.Name, &d.How, &d.Seen); err != nil {
			a.failed(w, r, err)
			return
		}
		d.Here = d.ID == v.device
		list = append(list, d)
	}
	if err := rows.Err(); err != nil {
		a.failed(w, r, err)
		return
	}
	keys, err := a.db.QueryContext(r.Context(), `SELECT id, name, seen FROM passkeys ORDER BY made`)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	defer keys.Close() //nolint:errcheck // as above
	for keys.Next() {
		var id []byte
		d := devapi.Device{How: "The passkey itself"}
		if err := keys.Scan(&id, &d.Name, &d.Seen); err != nil {
			a.failed(w, r, err)
			return
		}
		d.ID, d.Name = keyID+base64.RawURLEncoding.EncodeToString(id), "Passkey made on "+d.Name
		list = append(list, d)
	}
	if err := keys.Err(); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, list)
}

// addDevice makes a link that brings one more device in, as `devbox passkey` does.
func (a *API) addDevice(w http.ResponseWriter, r *http.Request, _ *visitor) {
	key := token()
	if err := a.AddLink(r.Context(), digest(key), a.now().Add(linkFor)); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, map[string]string{"url": "https://" + httpx.RequestHost(r) + "/link/" + key})
}

func (a *API) dropDevice(w http.ResponseWriter, r *http.Request, v *visitor) {
	id := r.PathValue("id")
	if key, ok := strings.CutPrefix(id, keyID); ok {
		raw, err := base64.RawURLEncoding.DecodeString(key)
		if err != nil {
			devapi.Refuse(w, http.StatusNotFound, devapi.CodeGone, "That passkey is gone already.")
			return
		}
		var left int
		if err := a.db.QueryRowContext(r.Context(), `SELECT (SELECT count(*) FROM passkeys WHERE id <> ?) + (SELECT count(*) FROM pin WHERE hash <> '')`, raw).Scan(&left); err != nil {
			a.failed(w, r, err)
			return
		}
		if left == 0 {
			devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "This is the only way in. Make another passkey first, or set a PIN.")
			return
		}
		if _, err := a.db.ExecContext(r.Context(), `DELETE FROM passkeys WHERE id = ?`, raw); err != nil {
			a.failed(w, r, err)
			return
		}
		a.Say("device", map[string]string{"id": id, "what": "removed"})
		devapi.Write(w, http.StatusOK, struct{}{})
		return
	}
	if err := a.remove(r.Context(), id); err != nil {
		a.failed(w, r, err)
		return
	}
	if id == v.device {
		clearCookie(w, cookieIn)
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

// remove signs a device out, everywhere it has a cookie, and ends what it has open.
func (a *API) remove(ctx context.Context, id string) error {
	if _, err := a.db.ExecContext(ctx, `DELETE FROM devices WHERE id = ?`, id); err != nil {
		return err
	}
	a.in.forget()
	a.mu.Lock()
	for end := range a.open[id] {
		(*end)(errRemoved)
	}
	a.mu.Unlock()
	a.Say("device", map[string]string{"id": id, "what": "removed"})
	return nil
}

// hold ties something open to its device: the context ends when the device is removed or the
// gateway stops, with the reason as its cause.
func (a *API) hold(ctx context.Context, device string) (context.Context, func()) {
	ctx, cancel := context.WithCancelCause(ctx)
	end := &cancel
	a.mu.Lock()
	if a.open[device] == nil {
		a.open[device] = map[*context.CancelCauseFunc]struct{}{}
	}
	a.open[device][end] = struct{}{}
	a.mu.Unlock()
	stop := context.AfterFunc(a.closing, func() { cancel(context.Cause(a.closing)) })
	return ctx, func() {
		stop()
		cancel(nil)
		a.mu.Lock()
		delete(a.open[device], end)
		if len(a.open[device]) == 0 {
			delete(a.open, device)
		}
		a.mu.Unlock()
	}
}

// Looking says whether something of DevRex is open on a screen now.
func (a *API) Looking() bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	return len(a.open) > 0
}

const writeWait = 10 * time.Second
