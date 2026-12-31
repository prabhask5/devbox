// Package devrexd is what runs in devbox for DevRex: its sessions and their agents, their
// chats, terminals, artifacts and pictures, and what devbox is busy with. It listens on one socket of
// the user's, and the gateway is what asks. ARCHITECTURE.md § DevRex says how the parts fit.
package devrexd

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"log/slog"
	"net"
	"net/http"
	"path/filepath"
	"sync"
	"sync/atomic"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/rex"
	"github.com/prabhask5/devbox/internal/store"
)

// Options say where devrexd works, and with what.
type Options struct {
	Home      string // the user's
	Data      string // devrex.db, uploads and pictures: ~/.local/share/devbox/devrex
	State     string // the sessions' own directories: ~/.local/state/devbox
	Runtime   string // XDG_RUNTIME_DIR
	Code      string // the repositories: ~/code
	Work      string // the sessions' copies of them: ~/work
	Artifacts string // the artifacts: ~/artifacts
	Rex       string // the Rex server's socket
	Socket    string // devrexd's own
	Self      string // the program, for what runs in a session's terminal

	Run    Runner
	World  World
	Env    map[string]string // more for every session, for the tests
	Proc   string            // /proc, or the one of the tests
	Docker string            // Docker's own socket
	Now    func() time.Time
	Log    *slog.Logger

	Version string
	// Patience is how long a command waits for a machine of GitHub's before its user is asked; 10
	// minutes when 0, and the tests shorten it.
	Patience time.Duration
	// Quick is what waits for something outside look for it this often; the tests shorten it.
	Quick time.Duration
}

var schema = []string{
	`CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, started INTEGER NOT NULL, ended INTEGER, body TEXT NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS cards (id TEXT PRIMARY KEY, ended INTEGER NOT NULL, body TEXT NOT NULL)`,
	`CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5 (session UNINDEXED, text, tokenize = 'trigram')`,
	`CREATE TABLE IF NOT EXISTS screens (id TEXT PRIMARY KEY, session TEXT NOT NULL, screen TEXT NOT NULL, taken INTEGER NOT NULL, body TEXT NOT NULL)`,
	`CREATE INDEX IF NOT EXISTS screens_session ON screens (session, taken)`,
	`CREATE TABLE IF NOT EXISTS spots (id TEXT PRIMARY KEY, session TEXT NOT NULL, shot TEXT NOT NULL, x REAL NOT NULL, y REAL NOT NULL, text TEXT NOT NULL, sent INTEGER NOT NULL DEFAULT 0)`,
	`CREATE TABLE IF NOT EXISTS readings (at INTEGER PRIMARY KEY, every INTEGER NOT NULL, memory INTEGER NOT NULL, cpu REAL NOT NULL, disk INTEGER NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS needs (command TEXT PRIMARY KEY, memory INTEGER NOT NULL, ms INTEGER NOT NULL, at INTEGER NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS connections (id TEXT PRIMARY KEY, body TEXT NOT NULL)`,
	`CREATE TABLE IF NOT EXISTS facts (name TEXT PRIMARY KEY, body TEXT NOT NULL)`,
}

// Daemon is devrexd.
type Daemon struct {
	o   Options
	log *slog.Logger
	db  *sql.DB
	mux *http.ServeMux
	ctx context.Context //nolint:containedctx // the daemon's own life

	lines hub

	mu       sync.Mutex
	rex      *rex.Client
	rexUp    chan struct{} // closed while Rex answers
	mismatch int           // the revision of a Rex that speaks another
	sessions map[string]*session
	writing  sync.Mutex // devrexd.json
	early    []rex.Event
	asking   sync.Mutex // of agents for their models
	// claudeFile is held by whoever has ~/.claude.json written; claudeAsked ends the Claude Code that is asked for its models.
	claudeFile  sync.Mutex
	claudeAsked atomic.Pointer[context.CancelFunc]
	signs       map[string]*signing // the sign-ins to agents under way, by the agent
	trees       sync.Map            // a repository's directory: *sync.Mutex, for its branches and copies
	order       []string
	leaving     []*leaving // the closed sessions whose things are still being taken away
	wg          sync.WaitGroup

	docker    *dockers
	asks      askers
	loads     load
	conns     conns
	passed    passed
	artifacts *artifacts

	machines machines
	waits    waits
}

// New opens devrexd's own state.
func New(ctx context.Context, o Options) (*Daemon, error) {
	if o.Now == nil {
		o.Now = time.Now
	}
	if o.Log == nil {
		o.Log = slog.New(slog.DiscardHandler)
	}
	if o.Quick == 0 {
		o.Quick = 100 * time.Millisecond
	}
	db, err := store.Open(ctx, filepath.Join(o.Data, "devrex.db"), schema)
	if err != nil {
		return nil, err
	}
	d := &Daemon{o: o, log: o.Log, db: db, mux: http.NewServeMux(), ctx: ctx, sessions: map[string]*session{}, rexUp: make(chan struct{})}
	d.machines.of, d.machines.is = map[string]chan struct{}{}, map[string]string{}
	d.waits.of = map[string]*wait{}
	d.lines.views = map[chan devapi.Event]bool{}
	if o.Docker != "" {
		d.docker = newDockers(d)
	}
	if d.artifacts, err = openArtifacts(d); err != nil {
		_ = db.Close()
		return nil, err
	}
	d.routes(d.handle)
	d.handle("/", func(http.ResponseWriter, *http.Request) error {
		return problem{http.StatusNotFound, devapi.CodeGone, "There is nothing at this address."}
	})
	return d, nil
}

// Close ends it; sessions go on in Rex.
func (d *Daemon) Close() {
	d.wg.Wait()
	_ = d.db.Close()
}

func (d *Daemon) now() int64 { return d.o.Now().UnixMilli() }

// Serve answers on a listener until ctx ends.
func (d *Daemon) Serve(ctx context.Context, l net.Listener) error {
	s := &http.Server{Handler: devapi.Tagged(d.mux), ReadHeaderTimeout: 10 * time.Second, BaseContext: func(net.Listener) context.Context { return ctx }}
	if err := d.restore(ctx); err != nil {
		return err
	}
	d.wg.Go(func() { d.keepRex(ctx) })
	d.wg.Go(func() { d.measure(ctx) })
	d.wg.Go(func() { d.askModels(ctx) })
	d.wg.Go(func() { d.artifacts.keep(ctx) })
	d.wg.Go(func() { d.forget(ctx) })
	d.wg.Go(func() {
		<-ctx.Done()
		stop, done := context.WithTimeout(context.Background(), time.Second)
		defer done()
		_ = s.Shutdown(stop) //nolint:contextcheck // ctx is over
		_ = s.Close()
	})
	if err := s.Serve(l); !errors.Is(err, http.ErrServerClosed) {
		return err
	}
	return nil
}

func (d *Daemon) handle(pattern string, f func(w http.ResponseWriter, r *http.Request) error) {
	d.mux.HandleFunc(pattern, func(w http.ResponseWriter, r *http.Request) {
		err := f(w, r)
		var p problem
		switch {
		case err == nil:
		case errors.As(err, &p):
			devapi.Refuse(w, p.status, p.code, p.text)
		case errors.Is(err, rex.ErrMismatch):
			devapi.Refuse(w, http.StatusBadGateway, devapi.CodeRex, "Rex speaks a version of its interface that DevRex was not tested with.")
		default:
			d.log.Warn("a request failed", "path", r.URL.Path, "error", err)
			devapi.Refuse(w, http.StatusInternalServerError, devapi.CodeRefused, sentence(err))
		}
	})
}

// problem is an answer other than the one asked for.
type problem struct {
	status     int
	code, text string
}

func (p problem) Error() string { return p.text }

func gone(what string) error {
	return problem{http.StatusNotFound, devapi.CodeGone, what + " is not there any more."}
}

func refused(text string) error { return problem{http.StatusConflict, devapi.CodeRefused, text} }
func wrong(text string) error   { return problem{http.StatusBadRequest, devapi.CodeWrong, text} }

func sentence(err error) string {
	text := err.Error()
	if text == "" {
		return "It did not work."
	}
	return "It did not work: " + text
}

func body(r *http.Request, into any) error {
	r.Body = http.MaxBytesReader(nil, r.Body, 4<<20)
	if err := json.NewDecoder(r.Body).Decode(into); err != nil {
		return wrong("The request is not readable.")
	}
	return nil
}

func ok(w http.ResponseWriter, v any) error {
	if v == nil {
		v = struct{}{}
	}
	devapi.Write(w, http.StatusOK, v)
	return nil
}

// hub is everyone who follows the events: the gateway, on one connection.
type hub struct {
	mu    sync.Mutex
	views map[chan devapi.Event]bool
}

// say tells the gateway that something changed.
func (d *Daemon) say(kind string, v any) {
	data, err := json.Marshal(v)
	if err != nil {
		return
	}
	d.lines.mu.Lock()
	defer d.lines.mu.Unlock()
	for ch := range d.lines.views {
		select {
		case ch <- devapi.Event{Kind: kind, V: data}:
		default:
			delete(d.lines.views, ch)
			close(ch)
		}
	}
}

func (d *Daemon) events(w http.ResponseWriter, r *http.Request) error {
	ws, err := accept(w, r)
	if err != nil {
		return nil //nolint:nilerr // it was answered
	}
	defer ws.CloseNow() //nolint:errcheck // over either way
	ch := make(chan devapi.Event, 1024)
	d.lines.mu.Lock()
	d.lines.views[ch] = true
	d.lines.mu.Unlock()
	defer func() {
		d.lines.mu.Lock()
		delete(d.lines.views, ch)
		d.lines.mu.Unlock()
	}()
	ctx := ws.CloseRead(r.Context())
	beat := time.NewTicker(beats)
	defer beat.Stop()
	for {
		e := devapi.Event{Kind: "beat"}
		select {
		case <-ctx.Done():
			return nil
		case <-beat.C:
		case got, open := <-ch:
			if !open {
				_ = ws.Close(websocket.StatusTryAgainLater, "again")
				return nil
			}
			e = got
		}
		data, _ := json.Marshal(e)
		if !write(ctx, ws, data) {
			return nil
		}
	}
}

// keepRex holds the one connection to Rex, and makes a new one when it ends.
func (d *Daemon) keepRex(ctx context.Context) {
	pause := d.o.Quick
	for ctx.Err() == nil {
		dctx, done := context.WithTimeout(ctx, 10*time.Second)
		c, err := rex.Dial(dctx, d.o.Rex, d.o.Version, d.rexSaid)
		done()
		switch {
		case err == nil:
			pause = d.o.Quick
			d.mu.Lock()
			was := d.mismatch
			d.rex, d.mismatch = c, 0
			close(d.rexUp)
			d.mu.Unlock()
			if was != 0 {
				d.say("rex", nil)
				d.wrote()
			}
			d.attachAll(ctx)
			select {
			case <-c.Done():
			case <-ctx.Done():
				c.Close()
			}
			d.mu.Lock()
			d.rex, d.rexUp = nil, make(chan struct{})
			d.mu.Unlock()
		case errors.Is(err, rex.ErrMismatch):
			d.mu.Lock()
			was := d.mismatch
			d.mismatch = rex.Tested + 1
			d.mu.Unlock()
			if was == 0 {
				d.say("rex", nil)
				d.wrote()
			}
			d.log.Error("Rex speaks another version of its interface", "error", err)
			pause = 30 * time.Second
		}
		select {
		case <-ctx.Done():
		case <-time.After(pause):
		}
		pause = min(2*pause, 5*time.Second)
	}
}

// rexNow is the connection to Rex, once there is one.
func (d *Daemon) rexNow(ctx context.Context) (*rex.Client, error) {
	ctx, done := context.WithTimeout(ctx, rex.Stopped)
	defer done()
	for {
		d.mu.Lock()
		c, up, mismatch := d.rex, d.rexUp, d.mismatch
		d.mu.Unlock()
		if c != nil {
			return c, nil
		}
		if mismatch != 0 {
			return nil, rex.ErrMismatch
		}
		select {
		case <-up:
		case <-d.ctx.Done():
			return nil, d.ctx.Err()
		case <-ctx.Done():
			return nil, problem{http.StatusBadGateway, devapi.CodeLine, "Rex, which keeps the terminals, does not answer. It is tried again by itself."}
		}
	}
}

func (d *Daemon) ready(w http.ResponseWriter, _ *http.Request) error {
	d.mu.Lock()
	mismatch := d.mismatch
	d.mu.Unlock()
	answer := map[string]any{"version": d.o.Version}
	if mismatch != 0 {
		answer["mismatch"] = devapi.Mismatch{Speaks: mismatch, Tested: rex.Tested}
	}
	return ok(w, answer)
}

func (d *Daemon) fact(name string, into any) {
	var data string
	if d.db.QueryRowContext(d.ctx, `SELECT body FROM facts WHERE name = ?`, name).Scan(&data) == nil {
		_ = json.Unmarshal([]byte(data), into)
	}
}

func (d *Daemon) setFact(name string, v any) error {
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	_, err = d.db.ExecContext(d.ctx, `INSERT INTO facts (name, body) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET body = ?2`, name, string(data))
	return err
}

// forget lets go of what is kept for a while only: transcripts and pictures 7 days after their
// session closed, readings 30 days.
func (d *Daemon) forget(ctx context.Context) {
	for {
		week := d.o.Now().Add(-transcripts).UnixMilli()
		if err := d.forgetOld(ctx, week); err != nil && ctx.Err() == nil {
			d.log.Warn("old sessions were not cleared", "error", err)
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(time.Hour):
		}
	}
}

const transcripts = 7 * 24 * time.Hour

func decode(data string, into any) bool { return json.Unmarshal([]byte(data), into) == nil }
