package api

import (
	"cmp"
	"encoding/json"
	"fmt"
	"io"
	"maps"
	"net/http"
	"slices"
	"strconv"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// serveLive is the one stream every page and every program follows, as server-sent events. "ready"
// comes at once, then a "change" for whatever was missed since the number the client saw last
// (`?after=`, or Last-Event-ID), then one for each thing as it changes, and a comment every 20
// seconds. It never wakes devbox, and holding it open never keeps devbox awake.
func (a *API) serveLive(w http.ResponseWriter, r *http.Request, v *visitor) {
	after, _ := strconv.ParseInt(cmp.Or(r.URL.Query().Get("after"), r.Header.Get("Last-Event-ID")), 10, 64)
	ctx, let := a.hold(r.Context(), v.device)
	defer let()
	id := token()[:16]
	a.mu.Lock()
	a.lines[id] = &watched{device: v.device}
	a.mu.Unlock()
	defer func() {
		a.mu.Lock()
		delete(a.lines, id)
		a.mu.Unlock()
	}()

	h := w.Header()
	h.Set("Content-Type", "text/event-stream")
	h.Set("Cache-Control", "no-cache, no-transform")
	h.Set("X-Accel-Buffering", "no") // a proxy in front passes each on as it comes
	out := http.NewResponseController(w)
	send := func(text string) error {
		_ = out.SetWriteDeadline(time.Now().Add(writeWait))
		if _, err := io.WriteString(w, text); err != nil {
			return err
		}
		return out.Flush()
	}
	event := func(name string, n int64, data any) error {
		text, err := json.Marshal(data)
		if err != nil {
			return err
		}
		return send(fmt.Sprintf("event: %s\nid: %d\ndata: %s\n\n", name, n, text))
	}
	change := func(e devapi.Event) error {
		return event("change", e.N, devapi.Change{Event: e, Names: names(e)})
	}

	line, last, known := a.hub.Follow(after)
	defer line.Close()
	from := last
	if after != 0 && known {
		from = after
	}
	if event("ready", from, devapi.Ready{N: from, Line: id, Again: after == 0 || !known}) != nil {
		return
	}
	beat := time.NewTicker(a.o.Timings.Beat)
	defer beat.Stop()
	for {
		select {
		case e, ok := <-line.C:
			// One that is too slow for it comes again, and is told what it missed or to read again.
			if !ok || change(e) != nil {
				return
			}
		case <-beat.C:
			if send(": beat\n\n") != nil {
				return
			}
		case <-ctx.Done():
			return
		}
	}
}

// names are the paths of this API that answer something else after an event.
func names(e devapi.Event) []string {
	var of struct {
		ID string `json:"id"`
	}
	_ = json.Unmarshal(e.V, &of)
	one := func(list string, more ...string) []string {
		all := []string{list}
		if of.ID != "" && of.ID != "~" {
			all = append(all, list+"/"+of.ID)
		}
		return append(all, more...)
	}
	switch e.Kind {
	case "power":
		return []string{"power", "power/log", "instance"}
	case "box":
		return slices.Sorted(maps.Keys(lists))
	case "session":
		return one("sessions", "history")
	case "screens":
		return []string{"sessions/" + of.ID + "/screens"}
	case "artifact":
		return one("artifacts")
	case "schedule":
		return []string{"schedules"}
	case "settings":
		return []string{"settings", "me"}
	case "passkey":
		return []string{"auth/passkeys", "me"}
	case "device", "token", "computer", "agent", "connection", "repo":
		return []string{e.Kind + "s"}
	}
	return []string{e.Kind}
}

// watched is what a stream's client has on its screen.
type watched struct{ device, look string }

// look hears what is open on a client's screen: a path while somebody looks at it, "" while it is in
// the background. No notification is sent about that.
func (a *API) look(w http.ResponseWriter, r *http.Request, v *visitor) {
	body, ok := read[struct {
		Look string `json:"look"`
	}](w, r)
	if !ok {
		return
	}
	a.mu.Lock()
	line := a.lines[r.PathValue("line")]
	if ok = line != nil && line.device == v.device; ok {
		line.look = body.Look
	}
	a.mu.Unlock()
	if !ok {
		devapi.Refuse(w, http.StatusNotFound, devapi.CodeGone, "That stream is over.")
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

// showing are the devices that have path in front of somebody.
func (a *API) showing(path string) []string {
	a.mu.Lock()
	defer a.mu.Unlock()
	var all []string
	for _, line := range a.lines {
		if line.look == path {
			all = append(all, line.device)
		}
	}
	return all
}

// shown says whether a page that shows path is in front of somebody. Home shows every question.
func (a *API) shown(n Notice) bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	for _, line := range a.lines {
		if line.look != "" && (line.look == n.Path || line.look == "/" && n.Kind == NoticeNeeds) {
			return true
		}
	}
	return false
}
