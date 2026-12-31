package api

import (
	"context"
	"errors"
	"net/http"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
)

var errRemoved = errors.New("this device was removed")

func (a *API) getDevices(w http.ResponseWriter, r *http.Request, v *visitor) {
	list := []devapi.Device{}
	rows, err := a.db.QueryContext(r.Context(), `SELECT id, name, how, kind, seen, push <> '' FROM devices ORDER BY id = ? DESC, seen DESC`, v.device)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	for rows.Next() {
		var d devapi.Device
		if err := rows.Scan(&d.ID, &d.Name, &d.How, &d.Kind, &d.Seen, &d.Rings); err != nil {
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
	devapi.Write(w, http.StatusOK, list)
}

// addDevice makes a link that lets one more device in, once.
func (a *API) addDevice(w http.ResponseWriter, r *http.Request, _ *visitor) {
	key := token()
	if err := a.AddLink(r.Context(), deviceLink+digest(key), a.now().Add(linkFor)); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, map[string]string{"url": "https://" + httpx.RequestHost(r) + "/link/" + key})
}

func (a *API) dropDevice(w http.ResponseWriter, r *http.Request, v *visitor) {
	id := r.PathValue("id")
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
	a.endAll(id)
	a.Say("device", map[string]string{"id": id, "what": "removed"})
	return nil
}

// endAll ends what a device or a token has open.
func (a *API) endAll(id string) {
	a.mu.Lock()
	defer a.mu.Unlock()
	for end := range a.open[id] {
		(*end)(errRemoved)
	}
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
