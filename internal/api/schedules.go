package api

import (
	"bytes"
	"cmp"
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Schedules are the gateway's, since devbox sleeps through their time: when one is due it wakes
// devbox, waits for devrexd and has it start the session. What was missed while the server was off
// runs once when it is back.

const (
	schedulesKept = 200
	scheduleWakes = 5 * time.Minute  // between two tries to wake devbox for one
	scheduleAgain = 15 * time.Second // after devrexd could not start one
)

// Next is the first time after now that a schedule runs, or zero for one that does not.
func Next(s devapi.Schedule, zone *time.Location, now time.Time) time.Time {
	at, err := time.Parse("15:04", s.At)
	if err != nil || !s.On {
		return time.Time{}
	}
	here := now.In(zone)
	for day := range 8 {
		// The day's own hour, also on the days the clock is changed: one that is skipped is an hour
		// later, one that comes twice is taken the first time.
		t := time.Date(here.Year(), here.Month(), here.Day()+day, at.Hour(), at.Minute(), 0, 0, zone)
		if t.Hour() != at.Hour() {
			t = time.Date(here.Year(), here.Month(), here.Day()+day, 0, 0, 0, 0, zone).Add(time.Duration(at.Hour())*time.Hour + time.Duration(at.Minute())*time.Minute)
		}
		if !t.After(now) {
			continue
		}
		switch s.Repeat {
		case "once", "daily":
			return t
		case "weekdays":
			if t.Weekday() != time.Saturday && t.Weekday() != time.Sunday {
				return t
			}
		case "weekly":
			if s.Day != nil && int(t.Weekday()) == *s.Day {
				return t
			}
		}
	}
	return time.Time{}
}

type scheduled struct {
	devapi.Schedule
	zone string
	owed bool // it was due, and its session has not started yet
}

func (a *API) schedules(ctx context.Context) ([]scheduled, error) {
	rows, err := a.db.QueryContext(ctx, `SELECT body, zone, next, last, owed FROM schedules ORDER BY made`)
	if err != nil {
		return nil, err
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	list := []scheduled{}
	for rows.Next() {
		var s scheduled
		var data string
		var next, last int64
		if err := rows.Scan(&data, &s.zone, &next, &last, &s.owed); err != nil {
			return nil, err
		}
		if err := json.Unmarshal([]byte(data), &s.Schedule); err != nil {
			return nil, err
		}
		s.Next, s.Last = next, last
		list = append(list, s)
	}
	return list, rows.Err()
}

func (a *API) getSchedules(w http.ResponseWriter, r *http.Request, _ *visitor) {
	list, err := a.schedules(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	out := []devapi.Schedule{}
	for _, s := range list {
		out = append(out, s.Schedule)
	}
	// What runs next stands first, and what is off last.
	slices.SortStableFunc(out, func(x, y devapi.Schedule) int {
		if (x.Next == 0) != (y.Next == 0) {
			return cmp.Compare(y.Next, x.Next)
		}
		return cmp.Compare(x.Next, y.Next)
	})
	devapi.Write(w, http.StatusOK, out)
}

// wrongSchedule says what a schedule lacks, for a person.
func wrongSchedule(s devapi.Schedule) string {
	switch {
	case strings.TrimSpace(s.Text) == "" || len(s.Text) > 100_000:
		return "A schedule needs words for its agent."
	case !slices.Contains([]string{devapi.Claude, devapi.Codex, devapi.OpenCode}, s.Agent):
		return "A schedule needs an agent."
	case !slices.Contains([]string{"once", "daily", "weekdays", "weekly"}, s.Repeat):
		return "A schedule runs once, daily, on weekdays or weekly."
	case s.Repeat == "weekly" && (s.Day == nil || *s.Day < 0 || *s.Day > 6):
		return "A weekly schedule needs its day."
	}
	if _, err := time.Parse("15:04", s.At); err != nil {
		return "A time is hours and minutes, like 08:30."
	}
	return ""
}

// zone is the user's time zone: what a page says, or what the last page said.
func (a *API) zone(ctx context.Context, name string) (string, *time.Location) {
	if name == "" {
		_ = a.setting(ctx, "zone", &name)
	}
	if where := zoneOf(name); where != nil {
		return name, where
	}
	return "UTC", time.UTC
}

// zoneOf is the time zone of that name, or nil.
func zoneOf(name string) *time.Location {
	if name == "" || name == "Local" {
		return nil
	}
	where, err := time.LoadLocation(name)
	if err != nil {
		return nil
	}
	return where
}

// Clock is a moment as the user's own clock has it, "22:41": in the zone of the last page, or the
// server's own while none was open yet.
func (a *API) Clock(at time.Time) string {
	ctx, done := context.WithTimeout(context.Background(), 5*time.Second)
	defer done()
	var name string
	_ = a.setting(ctx, "zone", &name)
	if where := zoneOf(name); where != nil {
		return at.In(where).Format("15:04")
	}
	return at.Local().Format("15:04")
}

// keepSchedule writes a new one or changes one.
func (a *API) keepSchedule(ctx context.Context, s devapi.Schedule, zone string) (devapi.Schedule, error) {
	name, where := a.zone(ctx, zone)
	fresh := s.ID == ""
	if fresh {
		s.ID = rand.Text()[:10]
	}
	if s.Repeat != "weekly" {
		s.Day = nil
	}
	if s.Title = strings.TrimSpace(s.Title); s.Title == "" {
		s.Title, _, _ = strings.Cut(strings.TrimSpace(s.Text), "\n")
		if words := []rune(s.Title); len(words) > 60 {
			s.Title = string(words[:59]) + "…"
		}
	}
	s.Next, s.Last = 0, 0
	if next := Next(s, where, a.now()); !next.IsZero() {
		s.Next = next.UnixMilli()
	}
	kept := s
	kept.Next = 0
	data, err := json.Marshal(kept)
	if err != nil {
		return s, err
	}
	if fresh {
		_, err = a.db.ExecContext(ctx, `INSERT INTO schedules (id, made, body, zone, next) VALUES (?, ?, ?, ?, ?)`, s.ID, a.now().UnixMilli(), string(data), name, s.Next)
	} else {
		var done sql.Result
		done, err = a.db.ExecContext(ctx, `UPDATE schedules SET body = ?, zone = ?, next = ? WHERE id = ?`, string(data), name, s.Next, s.ID)
		if err == nil {
			if n, _ := done.RowsAffected(); n == 0 {
				return s, errGone
			}
		}
	}
	if err == nil {
		a.Say("schedule", map[string]string{"id": s.ID})
	}
	return s, err
}

var errGone = errors.New("it is not there any more")

func (a *API) putSchedule(w http.ResponseWriter, r *http.Request, _ *visitor) {
	body, ok := read[struct {
		devapi.Schedule
		Zone string `json:"zone"`
	}](w, r)
	if !ok {
		return
	}
	s := body.Schedule
	s.ID = r.PathValue("id")
	if why := wrongSchedule(s); why != "" {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, why)
		return
	}
	if s.ID == "" {
		var n int
		if err := a.db.QueryRowContext(r.Context(), `SELECT count(*) FROM schedules`).Scan(&n); err != nil {
			a.failed(w, r, err)
			return
		}
		if n >= schedulesKept {
			devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "There are 200 schedules already. Remove one first.")
			return
		}
	}
	s, err := a.keepSchedule(r.Context(), s, body.Zone)
	switch {
	case errors.Is(err, errGone):
		devapi.Refuse(w, http.StatusNotFound, devapi.CodeGone, "This schedule is not there any more.")
	case err != nil:
		a.failed(w, r, err)
	default:
		devapi.Write(w, http.StatusOK, s)
	}
}

// oneSchedule runs a change of one schedule, and answers when there is none.
func (a *API) oneSchedule(w http.ResponseWriter, r *http.Request, query string) {
	done, err := a.db.ExecContext(r.Context(), query, r.PathValue("id"))
	if err != nil {
		a.failed(w, r, err)
		return
	}
	if n, _ := done.RowsAffected(); n == 0 {
		devapi.Refuse(w, http.StatusNotFound, devapi.CodeGone, "This schedule is not there any more.")
		return
	}
	a.Say("schedule", map[string]string{"id": r.PathValue("id")})
	devapi.Write(w, http.StatusOK, struct{}{})
}

func (a *API) dropSchedule(w http.ResponseWriter, r *http.Request, _ *visitor) {
	a.oneSchedule(w, r, `DELETE FROM schedules WHERE id = ?`)
}

func (a *API) runSchedule(w http.ResponseWriter, r *http.Request, _ *visitor) {
	a.oneSchedule(w, r, `UPDATE schedules SET owed = 1 WHERE id = ?`)
	a.due(r.Context())
}

// due starts what is due. It is called every second, and one at a time.
func (a *API) due(ctx context.Context) {
	a.dueNow.Lock()
	defer a.dueNow.Unlock()
	list, err := a.schedules(ctx)
	if err != nil {
		if ctx.Err() == nil {
			a.log.Warn("the schedules cannot be read", "error", err)
		}
		return
	}
	now := a.now()
	for _, s := range list {
		if s.Next != 0 && s.Next <= now.UnixMilli() {
			_, where := a.zone(ctx, s.zone)
			next, once := int64(0), s.Repeat == "once"
			if t := Next(s.Schedule, where, now); !once && !t.IsZero() {
				next = t.UnixMilli()
			}
			// Only what is due by what is written now: it may have been changed or turned off since it was read.
			res, err := a.db.ExecContext(ctx, `UPDATE schedules SET body = CASE WHEN ? THEN json_set(body, '$.on', json('false')) ELSE body END, next = ?, owed = 1 WHERE id = ? AND next = ?`, once, next, s.ID, s.Next)
			if err != nil {
				a.log.Warn("a schedule was not written", "error", err)
				continue
			}
			if n, _ := res.RowsAffected(); n == 0 {
				continue
			}
			s.owed = true
			a.Say("schedule", map[string]string{"id": s.ID})
		}
		if s.owed {
			a.start(ctx, s)
		}
	}
}

// start starts a schedule's session, or wakes devbox for it.
func (a *API) start(ctx context.Context, s scheduled) {
	now := a.now()
	switch a.o.Devbox.Power().State {
	case "asleep", "stopped":
		if now.Sub(a.wokeFor[s.ID]) >= scheduleWakes {
			a.wokeFor[s.ID] = now
			a.o.Devbox.Wake(By{Cause: "The schedule “" + s.Title + "”", Name: "the schedule “" + s.Title + "”"})
		}
		return
	case "awake":
	default:
		return
	}
	if !a.box.linked() || now.Sub(a.triedFor[s.ID]) < scheduleAgain {
		return
	}
	a.triedFor[s.ID] = now
	var made struct {
		ID string `json:"id"`
	}
	err := a.box.ask(ctx, http.MethodPost, "/sessions", http.Header{"X-Devbox-Schedule": {s.ID}}, devapi.Start{
		Agent: s.Agent, Text: s.Text, Repo: s.Repo, Model: s.Model, Effort: s.Effort, Title: s.Title,
	}, &made)
	var said *devapi.Problem
	switch {
	case err == nil:
		a.log.Info("a schedule began a session", "schedule", s.Title, "session", made.ID)
	case errors.As(err, &said) && said.Code != devapi.CodeLine:
		// It will not be another time either: its repository is gone, say.
		a.log.Warn("a schedule could not begin its session", "schedule", s.Title, "error", err)
	default:
		return // it is tried again
	}
	delete(a.wokeFor, s.ID)
	delete(a.triedFor, s.ID)
	if _, err := a.db.ExecContext(ctx, `UPDATE schedules SET owed = 0, last = ? WHERE id = ?`, now.UnixMilli(), s.ID); err != nil {
		a.log.Warn("a schedule was not written", "error", err)
	}
	a.Say("schedule", map[string]string{"id": s.ID})
}

// ask is a request of the gateway's own to devrexd.
func (b *box) ask(ctx context.Context, method, path string, h http.Header, v, into any) error {
	ctx, done := context.WithTimeout(ctx, b.a.o.Timings.Answer)
	defer done()
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, method, "http://devrexd"+path, bytes.NewReader(data))
	if err != nil {
		return err
	}
	for k, one := range h {
		req.Header[k] = one
	}
	client := &http.Client{Transport: &http.Transport{
		DialContext:       func(ctx context.Context, _, _ string) (net.Conn, error) { return b.a.o.Devbox.Dial(ctx) },
		DisableKeepAlives: true,
	}}
	resp, err := client.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	data, err = io.ReadAll(io.LimitReader(resp.Body, keptMax))
	if err != nil {
		return err
	}
	if resp.StatusCode/100 != 2 {
		var p devapi.Problem
		if json.Unmarshal(data, &p) != nil || p.Code == "" {
			return fmt.Errorf("devrexd answered %s", resp.Status)
		}
		return &p
	}
	if into == nil {
		return nil
	}
	return json.Unmarshal(data, into)
}

// What devrexd asks of the gateway, for a command in a session: the answer goes back to it.

func (a *API) asked(ctx context.Context, v json.RawMessage) {
	var q struct {
		ID   string          `json:"id"`
		What string          `json:"what"`
		V    json.RawMessage `json:"v"`
	}
	if json.Unmarshal(v, &q) != nil {
		return
	}
	answer, err := a.answer(ctx, q.What, q.V)
	if err != nil {
		var p *devapi.Problem
		if !errors.As(err, &p) {
			a.log.Warn("a question of devrexd's was not answered", "what", q.What, "error", err)
			p = &devapi.Problem{Code: devapi.CodeRefused, Text: "The server could not do it. Its log says why."}
		}
		answer = p
	}
	if err := a.box.ask(ctx, http.MethodPost, "/gateway/"+q.ID, nil, answer, nil); err != nil && ctx.Err() == nil {
		a.log.Warn("devrexd did not take an answer", "what", q.What, "error", err)
	}
}

func (a *API) answer(ctx context.Context, what string, v json.RawMessage) (any, error) {
	do, ok := strings.CutPrefix(what, "schedule-")
	if !ok {
		return nil, &devapi.Problem{Code: devapi.CodeWrong, Text: "The server does not know how to do that. It may need an update."}
	}
	var s devapi.Schedule
	if err := json.Unmarshal(v, &s); err != nil {
		return nil, err
	}
	switch do {
	case "add":
		s.ID, s.On = "", true
		if why := wrongSchedule(s); why != "" {
			return nil, &devapi.Problem{Code: devapi.CodeWrong, Text: why}
		}
		s, err := a.keepSchedule(ctx, s, "")
		if err != nil {
			return nil, err
		}
		_, where := a.zone(ctx, "")
		return devapi.Said{Text: fmt.Sprintf("Scheduled as %s: %s, next %s.\n", s.ID, s.Title, time.UnixMilli(s.Next).In(where).Format("Mon 2 Jan 15:04 MST"))}, nil
	case "remove":
		done, err := a.db.ExecContext(ctx, `DELETE FROM schedules WHERE id = ?`, s.ID)
		if err != nil {
			return nil, err
		}
		if n, _ := done.RowsAffected(); n == 0 {
			return nil, &devapi.Problem{Code: devapi.CodeGone, Text: "There is no schedule " + s.ID + ". `devbox schedule list` has them."}
		}
		a.Say("schedule", map[string]string{"id": s.ID})
		return devapi.Said{Text: "Removed.\n"}, nil
	case "list":
		list, err := a.schedules(ctx)
		if err != nil {
			return nil, err
		}
		if len(list) == 0 {
			return devapi.Said{Text: "Nothing is scheduled.\n"}, nil
		}
		var text strings.Builder
		for _, s := range list {
			_, where := a.zone(ctx, s.zone)
			when := "off"
			if s.Next != 0 {
				when = "next " + time.UnixMilli(s.Next).In(where).Format("Mon 2 Jan 15:04 MST")
			}
			fmt.Fprintf(&text, "%s  %s, %s at %s, %s\n", s.ID, s.Title, s.Repeat, s.At, when)
		}
		return devapi.Said{Text: text.String()}, nil
	}
	return nil, &devapi.Problem{Code: devapi.CodeWrong, Text: "`devbox schedule` has add, list and remove."}
}
