package api

import (
	"encoding/json"
	"net/http"
	"strings"

	"github.com/prabhask5/devbox/internal/devapi"
)

// getPower says whether devbox is there. Somebody who is not in gets what the powered-down
// screen shows, and nothing of what runs or is called in it.
func (a *API) getPower(w http.ResponseWriter, r *http.Request) {
	p := a.powerNow()
	if a.visitor(r) == nil {
		p = forAnyone(p)
	}
	devapi.Write(w, http.StatusOK, p)
}

func forAnyone(p devapi.Power) devapi.Power {
	p.Mismatch = nil
	if p.Wake != nil {
		wake := *p.Wake
		wake.Repos, wake.Detail = []devapi.RepoSync{}, ""
		if wake.Error != "" {
			wake.Error = "It did not wake. Sign in to see why."
		}
		p.Wake = &wake
	}
	return p
}

func (a *API) getLog(w http.ResponseWriter, _ *http.Request, _ *visitor) {
	list := a.o.Devbox.Log()
	if list == nil {
		list = []devapi.PowerNote{}
	}
	devapi.Write(w, http.StatusOK, list)
}

// PowerChanged says how devbox stands, when that is not what was said last.
func (a *API) PowerChanged() {
	p := a.powerNow()
	data, err := json.Marshal(p)
	if err != nil {
		return
	}
	a.mu.Lock()
	same := a.power == string(data)
	a.power = string(data)
	a.mu.Unlock()
	if same {
		return
	}
	a.Say("power", json.RawMessage(data))
	a.box.nudge(p.State == "awake")
}

func (a *API) name(r *http.Request, v *visitor) string {
	name := "a device"
	if id, ok := strings.CutPrefix(v.device, tokenID); ok {
		_ = a.db.QueryRowContext(r.Context(), `SELECT name FROM api_tokens WHERE id = ?`, id).Scan(&name)
		return name
	}
	_ = a.db.QueryRowContext(r.Context(), `SELECT name FROM devices WHERE id = ?`, v.device).Scan(&name)
	return name
}

func (a *API) wake(w http.ResponseWriter, r *http.Request, v *visitor) {
	a.o.Devbox.Wake("You, on " + a.name(r, v))
	devapi.Write(w, http.StatusAccepted, struct{}{})
}

func (a *API) sleep(w http.ResponseWriter, r *http.Request, v *visitor) {
	if err := a.o.Devbox.Sleep("You, on " + a.name(r, v)); err != nil {
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, err.Error())
		return
	}
	devapi.Write(w, http.StatusAccepted, struct{}{})
}

func (a *API) stay(w http.ResponseWriter, r *http.Request, v *visitor) {
	a.o.Devbox.Stay("You, on " + a.name(r, v))
	devapi.Write(w, http.StatusAccepted, struct{}{})
}
