package api

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
	"github.com/prabhask5/devbox/internal/machine"
)

// The machines of GitHub's that sessions have (internal/machine). devrexd starts them, with the
// user's own sign-in at GitHub, and works with them; they call here, because this is what the
// internet reaches. The gateway checks who calls, joins the line to devrexd, and counts the minutes.

const (
	freeMinutes = 2000 // of a private repository's in a month, on GitHub's free plan
	macMinutes  = 10   // a minute of a Mac is as many
	// A machine that had no line for this long has given up (cmd/devbox-machine).
	machineGone = 12 * time.Minute
	// One that never called has no runner, or a workflow that failed.
	machineLate = 10 * time.Minute
)

// machineAsked is what devrexd wants, and says of one.
type machineAsked struct {
	ID      string `json:"id"`
	Session string `json:"session"`
	Title   string `json:"title"`
	Repo    string `json:"repo"` // owner/name
	System  string `json:"system"`
	Private bool   `json:"private"`
	CPUs    int    `json:"cpus"`
	Memory  int64  `json:"memory"`
	// Used and Free are the month's minutes as GitHub counts them, when it says so.
	Used *int `json:"used"`
	Free *int `json:"free"`
}

// machineAnswer does what devrexd asks about machines.
func (a *API) machineAnswer(ctx context.Context, do string, v json.RawMessage) (any, error) {
	var q machineAsked
	if err := json.Unmarshal(v, &q); err != nil {
		return nil, err
	}
	switch do {
	case "start":
		return a.startMachine(ctx, q)
	case "is":
		_, err := a.db.ExecContext(ctx, `UPDATE machines SET cpus = ?, memory = ? WHERE id = ?`, q.CPUs, q.Memory, q.ID)
		a.Say("machine", nil)
		return struct{}{}, err
	case "over":
		return struct{}{}, a.machineOver(ctx, q.ID)
	}
	return nil, &devapi.Problem{Code: devapi.CodeWrong, Text: "The server does not know how to do that. It may need an update."}
}

func (a *API) startMachine(ctx context.Context, q machineAsked) (any, error) {
	s := a.setup.Load()
	if s == nil || len(s.Places) == 0 {
		return nil, errors.New("DevRex has no address")
	}
	if q.Used != nil && q.Free != nil {
		data, _ := json.Marshal(map[string]any{"used": *q.Used, "free": *q.Free, "month": a.now().UTC().Format("2006-01"), "at": a.now().UnixMilli()}) //nolint:errchkjson // numbers and a string
		if _, err := a.db.ExecContext(ctx, `INSERT INTO settings (key, v) VALUES ('minutes', ?1) ON CONFLICT (key) DO UPDATE SET v = ?1`, string(data)); err != nil {
			return nil, err
		}
	}
	if q.Private {
		used, free, err := a.minutes(ctx)
		if err != nil {
			return nil, err
		}
		if used >= free {
			return nil, &devapi.Problem{Code: "minutes", Text: "This month's free minutes of GitHub's machines are used up."}
		}
	}
	id := token()[:22]
	_, err := a.db.ExecContext(ctx, `INSERT INTO machines (id, session, title, repo, system, private, made) VALUES (?, ?, ?, ?, ?, ?, ?)`,
		id, q.Session, q.Title, q.Repo, q.System, q.Private, a.now().UnixMilli())
	if err != nil {
		return nil, err
	}
	a.Say("machine", nil)
	return map[string]string{"id": id, "address": "https://" + s.Places[0].Host}, nil
}

// minutes are the month's: as GitHub counts them, with what ran since it was asked, or what was
// counted here.
func (a *API) minutes(ctx context.Context) (used, free int, err error) {
	now := a.now()
	since := time.Date(now.UTC().Year(), now.UTC().Month(), 1, 0, 0, 0, 0, time.UTC).UnixMilli()
	free = freeMinutes
	var text string
	var said struct {
		Used, Free int
		Month      string
		At         int64
	}
	if err := a.db.QueryRowContext(ctx, `SELECT v FROM settings WHERE key = 'minutes'`).Scan(&text); err == nil && json.Unmarshal([]byte(text), &said) == nil {
		free = said.Free
		if said.Month == now.UTC().Format("2006-01") {
			used, since = said.Used, said.At
		}
	}
	rows, err := a.db.QueryContext(ctx, `SELECT system, max(up, ?1), CASE WHEN ended = 0 THEN ?2 ELSE ended END FROM machines WHERE private = 1 AND up > 0 AND (ended = 0 OR ended > ?1)`, since, now.UnixMilli())
	if err != nil {
		return 0, 0, err
	}
	defer rows.Close() //nolint:errcheck // read to its end
	for rows.Next() {
		var system string
		var up, ended int64
		if err := rows.Scan(&system, &up, &ended); err != nil {
			return 0, 0, err
		}
		n := int((ended-up)/time.Minute.Milliseconds()) + 1 // GitHub rounds up
		if system == "mac" {
			n *= macMinutes
		}
		used += n
	}
	return used, free, rows.Err()
}

func (a *API) getMachines(w http.ResponseWriter, r *http.Request, _ *visitor) {
	type one struct {
		ID      string `json:"id"`
		Session string `json:"session"`
		Title   string `json:"title"`
		System  string `json:"system"`
		CPUs    int    `json:"cpus,omitempty"`
		Memory  int64  `json:"memory,omitempty"`
		State   string `json:"state"`
		Since   int64  `json:"since"`
	}
	used, free, err := a.minutes(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	now := []one{}
	rows, err := a.db.QueryContext(r.Context(), `SELECT id, session, title, system, cpus, memory, made, up FROM machines WHERE ended = 0 ORDER BY made`)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	defer rows.Close() //nolint:errcheck // read to its end
	for rows.Next() {
		m := one{State: "starting"}
		var up int64
		if err := rows.Scan(&m.ID, &m.Session, &m.Title, &m.System, &m.CPUs, &m.Memory, &m.Since, &up); err != nil {
			a.failed(w, r, err)
			return
		}
		m.System = map[string]string{"mac": "macOS"}[m.System]
		if m.System == "" {
			m.System = "Linux"
		}
		if up > 0 {
			m.State, m.Since = "up", up
		}
		now = append(now, m)
	}
	if err := rows.Err(); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, map[string]any{"used": used, "free": free, "now": now})
}

func (a *API) machineOver(ctx context.Context, id string) error {
	if _, err := a.db.ExecContext(ctx, `UPDATE machines SET ended = ? WHERE id = ? AND ended = 0`, a.now().UnixMilli(), id); err != nil {
		return err
	}
	a.mu.Lock()
	end := a.machineLines[id]
	a.mu.Unlock()
	if end != nil {
		end()
	}
	a.Say("machine", nil)
	return nil
}

func (a *API) dropMachine(w http.ResponseWriter, r *http.Request, _ *visitor) {
	id := r.PathValue("id")
	// devrexd lets it go in good order; without it the line ends, and the machine with it.
	_ = a.box.ask(r.Context(), http.MethodDelete, "/machines/"+url.PathEscape(id), nil, struct{}{}, nil)
	if err := a.machineOver(r.Context(), id); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

// tidyMachines ends those that are gone by themselves, and forgets those of the months before.
func (a *API) tidyMachines(ctx context.Context) error {
	now := a.now()
	a.mu.Lock()
	for id := range a.machineLines {
		a.machineSeen[id] = now
	}
	seen := make(map[string]time.Time, len(a.machineSeen))
	for id, at := range a.machineSeen {
		if seen[id] = at; now.Sub(at) > 2*machineGone {
			delete(a.machineSeen, id)
		}
	}
	a.mu.Unlock()
	rows, err := a.db.QueryContext(ctx, `SELECT id, made, up FROM machines WHERE ended = 0`)
	if err != nil {
		return err
	}
	var over []string
	for rows.Next() {
		var id string
		var made, up int64
		if err := rows.Scan(&id, &made, &up); err != nil {
			_ = rows.Close()
			return err
		}
		last, limit := time.UnixMilli(made), machineLate
		if up > 0 {
			last, limit = time.UnixMilli(up), machineGone
		}
		if at := seen[id]; at.After(last) {
			last = at
		}
		if now.Sub(last) > limit {
			over = append(over, id)
		}
	}
	if err := errors.Join(rows.Err(), rows.Close()); err != nil {
		return err
	}
	for _, id := range over {
		if err := a.machineOver(ctx, id); err != nil {
			return err
		}
	}
	_, err = a.db.ExecContext(ctx, `DELETE FROM machines WHERE ended > 0 AND ended < ?`, now.AddDate(0, -2, 0).UnixMilli())
	return err
}

// machineCalls joins a machine to its session.
func (a *API) machineCalls(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	word, err := a.judge.Read(r.Context(), bearer(r), httpx.RequestHost(r))
	if err != nil {
		a.log.Warn("a machine was not let in", "machine", id, "error", err)
		devapi.Refuse(w, http.StatusForbidden, devapi.CodeRefused, "That is not a machine of devbox's.")
		return
	}
	var repo string
	var ended int64
	err = a.db.QueryRowContext(r.Context(), `SELECT repo, ended FROM machines WHERE id = ?`, id).Scan(&repo, &ended)
	switch {
	case errors.Is(err, sql.ErrNoRows), err == nil && ended > 0:
		devapi.Refuse(w, http.StatusGone, devapi.CodeGone, "devbox does not need this machine any more.")
		return
	case err != nil:
		a.failed(w, r, err)
		return
	case !strings.EqualFold(word.Repository, repo) || word.Event != "workflow_dispatch":
		a.log.Warn("a machine of another repository called", "machine", id, "repository", word.Repository, "event", word.Event)
		devapi.Refuse(w, http.StatusForbidden, devapi.CodeRefused, "That is not a machine of devbox's.")
		return
	}
	ctx, end := context.WithCancel(a.closing)
	defer end()
	inner, resp, err := websocket.Dial(ctx, "ws://devrexd/machines/"+url.PathEscape(id)+"/line", &websocket.DialOptions{ //nolint:bodyclose // the library's
		HTTPClient:      &http.Client{Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) { return a.o.Devbox.Dial(ctx) }}},
		CompressionMode: websocket.CompressionDisabled,
	})
	if err != nil {
		if resp != nil && resp.StatusCode == http.StatusGone {
			_ = a.machineOver(r.Context(), id)
			devapi.Refuse(w, http.StatusGone, devapi.CodeGone, "devbox does not need this machine any more.")
			return
		}
		devapi.Refuse(w, http.StatusServiceUnavailable, devapi.CodeAsleep, "devbox is not there now.")
		return
	}
	defer inner.CloseNow() //nolint:errcheck // over either way
	outer, err := websocket.Accept(w, r, &websocket.AcceptOptions{CompressionMode: websocket.CompressionDisabled})
	if err != nil {
		return
	}
	defer outer.CloseNow() //nolint:errcheck // over either way
	a.mu.Lock()
	a.machineLines[id] = end
	a.mu.Unlock()
	defer func() {
		a.mu.Lock()
		delete(a.machineLines, id)
		a.machineSeen[id] = a.now()
		a.mu.Unlock()
	}()
	if _, err := a.db.ExecContext(ctx, `UPDATE machines SET up = ? WHERE id = ? AND up = 0`, a.now().UnixMilli(), id); err != nil {
		a.log.Error("a machine was not counted", "error", err)
	}
	a.log.Info("a machine is there", "machine", id, "repository", repo, "run", word.Run)
	a.Say("machine", nil)
	inner.SetReadLimit(-1)
	outer.SetReadLimit(-1)
	machine.Splice(websocket.NetConn(ctx, outer, websocket.MessageBinary), websocket.NetConn(ctx, inner, websocket.MessageBinary))
}
