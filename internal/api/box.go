package api

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/http/httputil"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
)

// boxParts are the parts of the API devrexd answers.
var boxParts = []string{
	"sessions", "uploads", "find", "artifacts", "docs", "history", "load", "awake", "agents", "connections", "repos", "shots",
}

// BoxParts are those, for the API's description.
func BoxParts() []string { return boxParts }

// lists are what is kept of devrexd's answers, so that a page opened while devbox sleeps shows
// how it stood.
var lists = map[string]bool{
	"sessions": true, "artifacts": true, "history": true, "load": true, "agents": true, "connections": true, "repos": true,
}

// asOf says on a kept answer when it was true, in ms.
const asOf = "X-Devbox-As-Of"

// box is devrexd as the gateway reaches it: a proxy, and a line of its events.
type box struct {
	a     *API
	proxy *httputil.ReverseProxy
	try   chan struct{} // connect now, without waiting

	mu    sync.Mutex
	awake bool
	rex   *devapi.Mismatch // Rex speaks another version than devrexd knows
	up    chan struct{}    // closed while the line of its events is connected
}

func newBox(a *API) *box {
	b := &box{a: a, try: make(chan struct{}, 1), up: make(chan struct{})}
	transport := &http.Transport{
		DialContext:           func(ctx context.Context, _, _ string) (net.Conn, error) { return a.o.Devbox.Dial(ctx) },
		MaxIdleConnsPerHost:   4,
		IdleConnTimeout:       30 * time.Second,
		ResponseHeaderTimeout: a.o.Timings.Answer,
		DisableCompression:    true,
	}
	b.proxy = &httputil.ReverseProxy{
		Transport: transport,
		Rewrite: func(p *httputil.ProxyRequest) {
			p.Out.URL.Scheme, p.Out.URL.Host, p.Out.Host = "http", "devrexd", "devrexd"
			p.Out.URL.Path = "/" + strings.TrimPrefix(p.In.URL.Path, devapi.Version+"/")
			p.Out.URL.RawPath = ""
			// Who somebody is ends at the gateway.
			p.Out.Header.Del("Cookie")
			p.Out.Header.Del("Authorization")
			p.Out.Header.Del("Origin")
			// Where a page that leads elsewhere, a sign-in, comes back to.
			p.Out.Header.Set("X-Devbox-Origin", "https://"+httpx.RequestHost(p.In))
		},
		FlushInterval: -1,
		ErrorHandler: func(w http.ResponseWriter, r *http.Request, err error) {
			if r.Context().Err() != nil {
				return
			}
			a.log.Info("devrexd did not answer", "path", r.URL.Path, "error", err)
			b.missing(w, r)
		},
		ModifyResponse: b.keep,
	}
	return b
}

// serve passes a request on. While devbox sleeps the lists are given as they stood.
func (b *box) serve(w http.ResponseWriter, r *http.Request, v *visitor) {
	if b.a.o.Devbox.Power().State != "awake" {
		b.missing(w, r)
		return
	}
	if r.Header.Get("Upgrade") != "" {
		// A chat or a terminal: it ends with its device.
		ctx, let := b.a.hold(r.Context(), v.device)
		defer let()
		r = r.WithContext(ctx)
	}
	b.proxy.ServeHTTP(w, r)
}

func (b *box) part(r *http.Request) string { return strings.TrimPrefix(r.URL.Path, devapi.Version+"/") }

// missing answers for a devbox that isn't there now.
func (b *box) missing(w http.ResponseWriter, r *http.Request) {
	part := b.part(r)
	if r.Method == http.MethodGet && lists[part] && r.URL.RawQuery == "" {
		var at int64
		var body []byte
		err := b.a.db.QueryRowContext(r.Context(), `SELECT at, body FROM kept WHERE path = ?`, part).Scan(&at, &body)
		if err == nil {
			h := w.Header()
			h.Set("Content-Type", "application/json")
			h.Set("Cache-Control", "no-store")
			h.Set(asOf, jsonNumber(at))
			_, _ = w.Write(body)
			return
		}
	}
	if b.a.o.Devbox.Power().State != "awake" {
		devapi.Refuse(w, http.StatusServiceUnavailable, devapi.CodeAsleep, "devbox is asleep.")
		return
	}
	devapi.Refuse(w, http.StatusBadGateway, devapi.CodeLine, "devbox did not answer. It is tried again by itself.")
}

func jsonNumber(n int64) string {
	data, _ := json.Marshal(n)
	return string(data)
}

const keptMax = 4 << 20

// keep holds on to a list as it passes.
func (b *box) keep(resp *http.Response) error {
	r := resp.Request
	part := strings.TrimPrefix(r.URL.Path, "/")
	if r.Method != http.MethodGet || resp.StatusCode != http.StatusOK || !lists[part] || r.URL.RawQuery != "" {
		return nil
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, keptMax+1))
	if err != nil {
		return err
	}
	rest := resp.Body
	resp.Body = struct {
		io.Reader
		io.Closer
	}{io.MultiReader(bytes.NewReader(body), rest), rest}
	if len(body) <= keptMax {
		b.store(r.Context(), part, body)
	}
	return nil
}

func (b *box) store(ctx context.Context, part string, body []byte) {
	_, err := b.a.db.ExecContext(ctx, `INSERT INTO kept (path, at, body) VALUES (?1, ?2, ?3) ON CONFLICT (path) DO UPDATE SET at = ?2, body = ?3`, part, b.a.now().UnixMilli(), body)
	if err != nil && ctx.Err() == nil {
		b.a.log.Warn("a list was not kept", "part", part, "error", err)
	}
}

// nudge says that devbox came up, or went.
func (b *box) nudge(awake bool) {
	b.mu.Lock()
	changed := awake && !b.awake
	b.awake = awake
	b.mu.Unlock()
	if changed {
		select {
		case b.try <- struct{}{}:
		default:
		}
	}
}

// connected waits for the line of devrexd's events, when devbox is awake, for as long as a page
// is willing to wait for "ready".
func (b *box) connected(ctx context.Context) {
	b.mu.Lock()
	up := b.up
	b.mu.Unlock()
	if b.a.o.Devbox.Power().State != "awake" {
		return
	}
	wait := time.NewTimer(2 * time.Second)
	defer wait.Stop()
	select {
	case <-up:
	case <-wait.C:
	case <-ctx.Done():
	}
}

// Link says whether devrexd's line is connected.
func (b *box) linked() bool {
	b.mu.Lock()
	defer b.mu.Unlock()
	select {
	case <-b.up:
		return true
	default:
		return false
	}
}

// Linked says whether devrexd answers, for health.
func (a *API) Linked() bool { return a.box.linked() }

// follow keeps the line of devrexd's events connected while devbox is awake, and passes each on
// under a number of the gateway's own.
func (b *box) follow(ctx context.Context) {
	pause := b.a.o.Timings.Again
	for ctx.Err() == nil {
		if b.a.o.Devbox.Power().State == "awake" {
			if b.listen(ctx) {
				pause = b.a.o.Timings.Again
			}
		} else {
			pause = b.a.o.Timings.Longest
		}
		wait := time.NewTimer(pause)
		select {
		case <-ctx.Done():
		case <-wait.C:
			pause = min(2*pause, b.a.o.Timings.Longest)
		case <-b.try:
			pause = b.a.o.Timings.Again
		}
		wait.Stop()
	}
}

// listen follows the events until the line ends, and says whether it was up at all.
func (b *box) listen(ctx context.Context) bool {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	client := &http.Client{Transport: &http.Transport{
		DialContext:       func(ctx context.Context, _, _ string) (net.Conn, error) { return b.a.o.Devbox.Dial(ctx) },
		DisableKeepAlives: true,
	}}
	dctx, done := context.WithTimeout(ctx, b.a.o.Timings.Answer)
	c, resp, err := websocket.Dial(dctx, "ws://devrexd/events", &websocket.DialOptions{HTTPClient: client})
	done()
	if resp != nil && resp.Body != nil {
		_ = resp.Body.Close()
	}
	if err != nil {
		return false
	}
	defer c.CloseNow() //nolint:errcheck // the line is over either way
	c.SetReadLimit(1 << 20)
	b.mu.Lock()
	up := b.up
	b.mu.Unlock()
	close(up)
	// What changed while nobody listened is read again by every page.
	b.a.Say("box", map[string]bool{"up": true})
	b.hears(ctx)
	defer func() {
		b.mu.Lock()
		b.up = make(chan struct{})
		b.mu.Unlock()
		b.a.Say("box", map[string]bool{"up": false})
	}()
	for {
		// devrexd beats too: silence is a dead line, as after a sleep.
		rctx, stop := context.WithTimeout(ctx, 3*b.a.o.Timings.Beat)
		_, data, err := c.Read(rctx)
		stop()
		if err != nil {
			return true
		}
		var e devapi.Event
		if json.Unmarshal(data, &e) != nil {
			continue
		}
		switch e.Kind {
		case "beat":
		case "rex":
			go b.hears(ctx)
		case "typed":
			var said struct {
				Text string `json:"text"`
			}
			_ = json.Unmarshal(e.V, &said)
			b.a.o.Devbox.Active(said.Text)
		case "needs":
			var n struct{ ID, Title, Text string }
			if json.Unmarshal(e.V, &n) == nil {
				b.a.Notify(Notice{Kind: NoticeNeeds, Title: n.Title, Body: n.Text, Path: "/sessions/" + n.ID, Tag: n.ID})
			}
		case "limit":
			var n struct{ ID, Title, Text string }
			if json.Unmarshal(e.V, &n) == nil {
				b.a.Notify(Notice{Kind: NoticeSystem, Title: "Usage limit reached", Body: n.Title + ": " + n.Text, Path: "/sessions/" + n.ID, Tag: "limit"})
			}
		case "ask-gateway":
			go b.a.asked(ctx, e.V)
		default:
			b.a.Say(e.Kind, e.V)
		}
	}
}

// hears asks devrexd whether it understands Rex.
func (b *box) hears(ctx context.Context) {
	var is struct {
		Mismatch *devapi.Mismatch `json:"mismatch"`
	}
	if b.ask(ctx, http.MethodGet, "/ready", nil, nil, &is) != nil {
		return
	}
	b.mu.Lock()
	b.rex = is.Mismatch
	b.mu.Unlock()
	b.a.PowerChanged()
}

// powerNow is how devbox stands, with what devrexd says of Rex.
func (a *API) powerNow() devapi.Power {
	p := a.o.Devbox.Power()
	if p.State == "awake" {
		a.box.mu.Lock()
		p.Mismatch = a.box.rex
		a.box.mu.Unlock()
	}
	return p
}
