// Package live is the one sequence of events every client follows: the gateway's own, devrexd's
// and the standards dashboard's, each numbered as it comes. A client that was away says the last
// number it saw and gets what it missed; when that is too old it is told to read everything again.
package live

import (
	"context"
	"database/sql"
	"encoding/json"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/sys"
)

// How much is kept for those who were away.
const (
	Kept    = time.Hour
	KeptMax = 10_000
	// leap is how far the numbers go on after a start: past any that a crash left unwritten.
	leap = 1000
	// slow is how far behind a client may fall before it is told to read everything again.
	slow = 512
)

// Schema is the table the sequence is kept in, in gateway.db.
var Schema = []string{
	`CREATE TABLE IF NOT EXISTS events (n INTEGER PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, v TEXT NOT NULL)`,
}

type kept struct {
	devapi.Event
	at int64
}

// Hub numbers events and gives them out.
type Hub struct {
	db    *sql.DB
	clock sys.Clock

	mu      sync.Mutex
	list    []kept // the oldest first
	last    int64
	written int64
	// The numbers between what was kept and where this gateway began: an event that got one was
	// lost with the gateway before.
	gapFrom, gapTo int64
	subs           map[*Line]struct{}
}

// Line is one client's connection to the sequence.
type Line struct {
	hub  *Hub
	C    <-chan devapi.Event
	c    chan devapi.Event
	lost bool // it fell behind: guarded by hub.mu
}

// Open reads what an earlier gateway kept.
func Open(ctx context.Context, db *sql.DB, clock sys.Clock) (*Hub, error) {
	h := &Hub{db: db, clock: clock, subs: map[*Line]struct{}{}}
	rows, err := db.QueryContext(ctx, `SELECT n, at, kind, v FROM events WHERE at > ? ORDER BY n`, clock.Now().Add(-Kept).UnixMilli())
	if err != nil {
		return nil, err
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	for rows.Next() {
		var e kept
		var v string
		if err := rows.Scan(&e.N, &e.at, &e.Kind, &v); err != nil {
			return nil, err
		}
		e.V = json.RawMessage(v)
		h.list = append(h.list, e)
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	if n := len(h.list); n > 0 {
		h.gapFrom = h.list[n-1].N
		h.last = h.gapFrom + leap
		h.gapTo = h.last
	} else {
		// Never a number a client may have from before: the time is always past those.
		h.last = clock.Now().UnixMilli()
	}
	h.written = h.last
	return h, nil
}

// Say adds an event to the sequence. v is small: what changed, or its id.
func (h *Hub) Say(kind string, v any) {
	data, err := json.Marshal(v)
	if err != nil {
		return
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	h.last++
	now := h.clock.Now()
	e := kept{Event: devapi.Event{N: h.last, Kind: kind, V: data}, at: now.UnixMilli()}
	h.list = append(h.list, e)
	old := now.Add(-Kept).UnixMilli()
	cut := max(0, len(h.list)-KeptMax)
	for cut < len(h.list) && h.list[cut].at <= old {
		cut++
	}
	h.list = h.list[cut:]
	for line := range h.subs {
		line.give(e.Event)
	}
}

// Last is the number of the last event.
func (h *Hub) Last() int64 {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.last
}

// give hands an event over, or marks the line as one that fell behind. The caller holds mu.
func (l *Line) give(e devapi.Event) {
	if l.lost {
		return
	}
	select {
	case l.c <- e:
	default:
		l.lost = true
		delete(l.hub.subs, l)
		close(l.c)
	}
}

// Follow gives every event after the number a client saw last, then each as it comes. known is
// false when that number is too old, or of another devbox: the client reads everything again.
// The line's channel closes when the client is too slow for it.
func (h *Hub) Follow(after int64) (line *Line, last int64, known bool) {
	h.mu.Lock()
	defer h.mu.Unlock()
	c := make(chan devapi.Event, slow)
	line = &Line{hub: h, C: c, c: c}
	h.subs[line] = struct{}{}
	missed := 0
	for i := len(h.list) - 1; i >= 0 && h.list[i].N > after; i-- {
		missed++
	}
	oldest := h.last
	if len(h.list) > 0 {
		oldest = h.list[0].N - 1
	}
	if after > h.last || after < oldest || after > h.gapFrom && after < h.gapTo || missed >= slow {
		return line, h.last, false
	}
	for _, e := range h.list[len(h.list)-missed:] {
		c <- e.Event
	}
	return line, h.last, true
}

// Close ends a line.
func (l *Line) Close() {
	l.hub.mu.Lock()
	defer l.hub.mu.Unlock()
	if !l.lost {
		l.lost = true
		delete(l.hub.subs, l)
		close(l.c)
	}
}

// Keep writes what came since the last time, and drops what is too old. It is called every few
// seconds and when the gateway stops: what a crash loses is what clients read again.
func (h *Hub) Keep(ctx context.Context) error {
	h.mu.Lock()
	var fresh []kept
	for i := len(h.list) - 1; i >= 0 && h.list[i].N > h.written; i-- {
		fresh = append(fresh, h.list[i])
	}
	oldest := int64(0)
	if len(h.list) > 0 {
		oldest = h.list[0].N
	}
	to := h.last
	h.mu.Unlock()
	if len(fresh) == 0 {
		return nil
	}
	tx, err := h.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback() //nolint:errcheck // after a commit it does nothing
	for _, e := range fresh {
		if _, err := tx.ExecContext(ctx, `INSERT OR REPLACE INTO events (n, at, kind, v) VALUES (?, ?, ?, ?)`, e.N, e.at, e.Kind, string(e.V)); err != nil {
			return err
		}
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM events WHERE n < ?`, oldest); err != nil {
		return err
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	h.mu.Lock()
	h.written = max(h.written, to)
	h.mu.Unlock()
	return nil
}
