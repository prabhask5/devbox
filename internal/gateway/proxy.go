package gateway

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/prabhask5/devbox/internal/httpx"
)

// newForwarder returns a reverse proxy to one of the VM's services. The target is read from
// the settings for each request, so a config reload changes it without touching connections.
func (g *Gateway) newForwarder(transport http.RoundTripper, target func(*settings) *url.URL) http.Handler {
	return &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			to := target(g.settings())
			pr.Out.URL.Scheme, pr.Out.URL.Host = to.Scheme, to.Host
			pr.Out.Host = pr.In.Host
			// The gateway sits behind Traefik: keep what it reported about the client, and fill
			// in what a direct client leaves out.
			header := pr.Out.Header
			if host := pr.In.Header.Get("X-Forwarded-Host"); host != "" {
				header.Set("X-Forwarded-Host", host)
			} else {
				header.Set("X-Forwarded-Host", pr.In.Host)
			}
			if scheme := pr.In.Header.Get("X-Forwarded-Proto"); scheme != "" {
				header.Set("X-Forwarded-Proto", scheme)
			} else {
				header.Set("X-Forwarded-Proto", "https")
			}
			peer, _, _ := net.SplitHostPort(pr.In.RemoteAddr)
			if prior := pr.In.Header.Values("X-Forwarded-For"); len(prior) > 0 {
				peer = strings.Join(prior, ", ") + ", " + peer
			}
			header.Set("X-Forwarded-For", peer)
			// A page is asked for unencoded, so that the gateway can add its script to it.
			if isPage(pr.In) {
				header.Del("Accept-Encoding")
			}
		},
		ModifyResponse: addEditorScript,
		Transport:      transport,
		FlushInterval:  -1, // event streams reach the client as they are written
		BufferPool:     copyBuffers{},
		ErrorLog:       slog.NewLogLogger(slog.DiscardHandler, 0),
		ErrorHandler:   g.upstreamFailed,
	}
}

// editorScript is what the gateway adds to each of code-server's pages: when the VM starts going
// to sleep, the page turns into the gateway's, which says so and wakes the VM only on a click or
// a key in it (4AF of QA pass 4: VS Code stayed on screen over a sleeping VM). The address is
// the gateway's own, which code-server's policy allows as 'self'.
const editorScript = `<script src="` + editorScriptPath + `" defer></script>`

// pageMax is the largest page the gateway reads to add its script; a larger one goes untouched.
const pageMax = 4 << 20

// addEditorScript adds [editorScript] to an HTML page of code-server's, before </head>.
func addEditorScript(resp *http.Response) error {
	if resp.Request == nil || !isPage(resp.Request) || resp.StatusCode != http.StatusOK ||
		!strings.HasPrefix(resp.Header.Get("Content-Type"), "text/html") || resp.Header.Get("Content-Encoding") != "" {
		return nil
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, pageMax+1))
	_ = resp.Body.Close()
	if err != nil {
		return err
	}
	if at := strings.Index(strings.ToLower(string(body)), "</head>"); at >= 0 && len(body) <= pageMax {
		body = append(body[:at:at], append([]byte(editorScript), body[at:]...)...)
	}
	resp.Body = io.NopCloser(bytes.NewReader(body))
	resp.ContentLength = int64(len(body))
	resp.Header.Set("Content-Length", strconv.Itoa(len(body)))
	return nil
}

// newTransport returns the connection pool to the VM.
func newTransport() *http.Transport {
	return &http.Transport{
		DialContext:           (&net.Dialer{Timeout: 5 * time.Second, KeepAlive: 30 * time.Second}).DialContext,
		MaxIdleConns:          256,
		MaxIdleConnsPerHost:   128,
		IdleConnTimeout:       90 * time.Second,
		DisableCompression:    true, // pass the upstream's encoding through untouched
		ExpectContinueTimeout: time.Second,
	}
}

// copyBuffers pools the 32 KiB buffers the proxy copies bodies with.
type copyBuffers struct{}

var bufferPool = sync.Pool{New: func() any { return new([32 << 10]byte) }}

func (copyBuffers) Get() []byte { return bufferPool.Get().(*[32 << 10]byte)[:] }

func (copyBuffers) Put(buffer []byte) { bufferPool.Put((*[32 << 10]byte)(buffer)) }

// upstreamFailed answers a request whose upstream connection failed: pages get the boot
// screen in its reconnecting state, everything else a 502. The VM is polled again at once.
func (g *Gateway) upstreamFailed(w http.ResponseWriter, r *http.Request, _ error) {
	g.requestPoll()
	if isPage(r) {
		g.serveBoot(w, r, bootData{UpstreamDown: true}, http.StatusBadGateway)
		return
	}
	writeJSON(w, http.StatusBadGateway, map[string]string{"error": "devbox upstream not responding"})
}

func isPage(r *http.Request) bool {
	return r.Method == http.MethodGet && strings.Contains(r.Header.Get("Accept"), "text/html")
}

// countsAsActivity reports whether a proxied request shows the owner is using the devbox.
// Health checks do not, nor does what a browser asks for by itself, whatever its path: a service
// worker and its update checks (code-server's is /_static/out/browser/serviceWorker.js, which a
// browser fetches again whenever any page of the address is opened, the awake page included),
// a shared worker, a web manifest, and a fetch no person started. Only the request's own headers
// say so, and a browser sets them itself.
func countsAsActivity(r *http.Request) bool {
	return r.URL.Path != "/healthz" && !byItself(r)
}

// byItself reports whether a browser made a request without anybody asking for it.
func byItself(r *http.Request) bool {
	if r.Header.Get("Service-Worker") == "script" {
		return true
	}
	switch r.Header.Get("Sec-Fetch-Dest") {
	case "serviceworker", "sharedworker", "manifest":
		return true
	case "empty":
		// A fetch from a script; one a click started carries the user's activation.
		return r.Header.Get("Sec-Fetch-User") != "?1"
	}
	return false
}

// inFront reports whether a page load comes from a person: one the browser marks as begun by
// its user (typed, clicked, reloaded by hand), or one without the browser's fetch metadata at all
// (an older browser, a tool). A browser restoring its tabs, or a phone reloading a tab in the
// background, sends neither.
func inFront(r *http.Request) bool {
	return r.Header.Get("Sec-Fetch-User") == "?1" || r.Header.Get("Sec-Fetch-Mode") == ""
}

// fetchedHow is what a browser said of how a page load began, for the history: which of its
// Sec-Fetch headers made it a person's (4AF of QA pass 4 could not tell).
func fetchedHow(r *http.Request) string {
	var parts []string
	for _, name := range []string{"Sec-Fetch-User", "Sec-Fetch-Mode", "Sec-Fetch-Dest", "Sec-Fetch-Site"} {
		if value := r.Header.Get(name); value != "" {
			parts = append(parts, name+": "+pathShown(value))
		}
	}
	if len(parts) == 0 {
		return "no Sec-Fetch headers"
	}
	return strings.Join(parts, ", ")
}

func (g *Gateway) serveHTTP(w http.ResponseWriter, r *http.Request) {
	if strings.HasPrefix(r.URL.Path, "/__devbox/") {
		g.serveDevbox(w, r)
		return
	}
	s := g.settings()
	if s == nil {
		if isPage(r) {
			g.serveBoot(w, r, bootData{Unconfigured: true}, http.StatusServiceUnavailable)
			return
		}
		g.serveUnavailable(w, r, nil)
		return
	}

	ready := false
	v := g.view.Load()
	if v.running {
		switch v.phase {
		case PhaseIdle:
			ready = true
		case PhaseWaking:
			// Assets and WebSockets flow as soon as code-server answers, while pages still
			// show the boot screen until the wake (repo sync included) is done.
			ready = v.codeReady
		}
	}
	authed := g.authed(r, s)
	if isPage(r) && (!ready || v.phase == PhaseWaking && !g.skips(r, v.wakeID)) {
		// A wake already under way is shown to anyone, live: the password starts a wake, and
		// the boot screen follows one that runs without it.
		data := bootData{NeedsAuth: !authed}
		switch {
		case authed && (v.phase == PhaseStopping || v.phase == PhaseMaintaining):
			// Going to sleep: a page load never queues a wake behind it (4AF of QA pass 4: an
			// editor tab left open woke the VM 40 s after the owner put it to sleep). The page
			// shows the sleep, and a click or a key in it wakes the VM.
			data.AskWake = true
		case authed && v.phase != PhaseWaking && !inFront(r):
			// Nobody may be looking: a restored tab, a reload in the background.
			data.AskWake = true
		case authed:
			g.RequestWake("page load "+httpx.RequestHost(r), "the editor ("+httpx.RequestHost(r)+", "+fetchedHow(r)+")")
		}
		g.serveBoot(w, r, data, http.StatusOK)
		return
	}
	if !ready {
		g.serveUnavailable(w, r, s)
		return
	}

	// Only someone logged in uses the devbox, to the gateway (the wake cookie) or to code-server
	// (it answered as it does only to its own session): an internet scanner, a crawler or a link
	// preview of the address is not activity. Without the cookie, it is known once code-server
	// has answered.
	if countsAsActivity(r) {
		what := "editor: " + r.Method + " " + pathShown(r.URL.Path)
		switch {
		case authed && r.Header.Get("Upgrade") != "":
			// A tab opening its socket again (after a wake, a lost network) is not someone at
			// work: what is typed over it is, counted by its frames.
		case authed:
			g.markActivity(ActivityEditor, what)
			if r.ContentLength != 0 {
				r.Body = &countedBody{ReadCloser: r.Body, g: g}
			}
		case !publicOfCodeServer(r.URL.Path) && r.Header.Get("Upgrade") == "":
			answer := &codeAnswer{ResponseWriter: w, g: g, what: what}
			if r.ContentLength != 0 {
				r.Body = &countedBody{ReadCloser: r.Body, g: g, answer: answer}
			}
			w = answer
		}
	}
	if r.Header.Get("Upgrade") != "" {
		// The reverse proxy takes the connection over only when code-server answered 101, which
		// it does only to someone logged in to it, or with the wake cookie.
		w = &upgradeWriter{ResponseWriter: w, g: g, websocket: strings.EqualFold(r.Header.Get("Upgrade"), "websocket"), counts: countsAsActivity(r), authed: authed, what: "editor: WebSocket " + pathShown(r.URL.Path)}
	}
	ctx, cancel := context.WithCancel(r.Context())
	g.connMu.Lock()
	g.nextFlight++
	flight := g.nextFlight
	g.flights[flight] = cancel
	g.connMu.Unlock()
	defer func() {
		g.connMu.Lock()
		delete(g.flights, flight)
		g.connMu.Unlock()
		cancel()
	}()
	g.toCode.ServeHTTP(w, r.WithContext(ctx))
}

// endFlights ends every proxied request that is still being answered.
func (g *Gateway) endFlights() {
	g.connMu.Lock()
	defer g.connMu.Unlock()
	for _, cancel := range g.flights {
		cancel()
	}
}

func (g *Gateway) skips(r *http.Request, wakeID string) bool {
	cookie, err := r.Cookie(skipCookie)
	return err == nil && cookie.Value == wakeID
}

// serveUnavailable answers a request that cannot be proxied with the gateway status.
func (g *Gateway) serveUnavailable(w http.ResponseWriter, r *http.Request, s *settings) {
	status := g.status()
	authed := g.authed(r, s)
	status.Authed = &authed
	writeJSON(w, http.StatusServiceUnavailable, status)
}

func writeJSON(w http.ResponseWriter, code int, value any) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(code)
	_ = json.NewEncoder(w).Encode(value)
}

// countedBody counts the bytes of a request body as client activity. With an answer still to
// come from code-server, they are kept until it says whether its sender was logged in.
type countedBody struct {
	io.ReadCloser
	g      *Gateway
	answer *codeAnswer
}

func (b *countedBody) Read(p []byte) (int, error) {
	n, err := b.ReadCloser.Read(p)
	if b.answer != nil && !b.answer.accepted.Load() {
		b.answer.pending.Add(int64(n))
		if b.answer.accepted.Load() { // accepted meanwhile: these bytes count too
			b.g.minuteBytes.Add(b.answer.pending.Swap(0))
		}
		return n, err
	}
	b.g.minuteBytes.Add(int64(n))
	return n, err
}

// publicOfCodeServer reports whether code-server serves path to anybody, logged in or not: its
// login and logout, its static files and manifest, its health. An answer there says nothing of
// who asked.
func publicOfCodeServer(path string) bool {
	switch path {
	case "/login", "/logout", "/healthz", "/manifest.json", "/robots.txt", "/favicon.ico":
		return true
	}
	return strings.HasPrefix(path, "/_static/") || strings.HasPrefix(path, "/login/")
}

// codeAnswer watches code-server's answer to a request without the wake cookie: one it answers
// as to its own session (not a redirect to its login page, not 401, not an error) is the owner's
// use of the editor.
type codeAnswer struct {
	http.ResponseWriter
	g        *Gateway
	what     string
	answered bool
	accepted atomic.Bool
	pending  atomic.Int64 // body bytes read before the answer
}

// Unwrap lets http.ResponseController reach the real writer.
func (a *codeAnswer) Unwrap() http.ResponseWriter { return a.ResponseWriter }

// WriteHeader implements [http.ResponseWriter].
func (a *codeAnswer) WriteHeader(code int) {
	a.see(code)
	a.ResponseWriter.WriteHeader(code)
}

func (a *codeAnswer) Write(p []byte) (int, error) {
	a.see(http.StatusOK)
	return a.ResponseWriter.Write(p)
}

func (a *codeAnswer) see(code int) {
	if a.answered {
		return
	}
	a.answered = true
	if !codeServersOwn(code, a.Header().Get("Location")) {
		return
	}
	a.accepted.Store(true)
	a.g.markActivity(ActivityEditor, a.what)
	a.g.minuteBytes.Add(a.pending.Swap(0))
}

// codeServersOwn reports whether code-server answered as it does to someone logged in to it:
// not with its login page (a redirect there, or 401) and not with an error.
func codeServersOwn(code int, location string) bool {
	switch {
	case code == http.StatusUnauthorized, code >= 400:
		return false
	case code >= 300 && code < 400:
		target := location
		if i := strings.IndexAny(target, "?#"); i >= 0 {
			target = target[:i]
		}
		return !strings.HasSuffix(target, "/login") && target != "login" && !strings.HasSuffix(target, "/login/")
	}
	return true
}

// upgradeWriter hands the reverse proxy a tracked connection when it takes over the client
// connection for a WebSocket.
type upgradeWriter struct {
	http.ResponseWriter
	g         *Gateway
	websocket bool
	counts    bool // its bytes count as activity once code-server answered 101
	authed    bool // the wake cookie: marked when the request came
	what      string
}

// Unwrap lets http.ResponseController reach the real writer for everything but Hijack.
func (u *upgradeWriter) Unwrap() http.ResponseWriter { return u.ResponseWriter }

// Hijack implements [http.Hijacker].
func (u *upgradeWriter) Hijack() (net.Conn, *bufio.ReadWriter, error) {
	conn, buffered, err := http.NewResponseController(u.ResponseWriter).Hijack()
	if err != nil {
		return nil, nil, err
	}
	tracked := u.g.track(conn, u.websocket)
	// Hijacked only after code-server answered 101: it let the client in.
	// Its opening is not activity, as a reconnecting tab's is not; what is typed over it is.
	tracked.counts = u.counts
	return tracked, buffered, nil
}

// trackedConn is a client connection the gateway copies bytes over itself: an upgraded
// WebSocket or SSH. Bytes read from the client count as activity, and the gateway can close it
// when the VM stops or the gateway shuts down.
type trackedConn struct {
	net.Conn
	g         *Gateway
	websocket bool
	counts    bool // what the client sends counts as activity

	writing sync.Mutex
	frames  frameTracker // what the gateway writes to the client
	read    frameTracker // what the client sends, for a WebSocket: only its typing counts
}

func (g *Gateway) track(conn net.Conn, websocket bool) *trackedConn {
	tracked := &trackedConn{Conn: conn, g: g, websocket: websocket}
	g.connMu.Lock()
	g.conns[tracked] = struct{}{}
	g.connMu.Unlock()
	return tracked
}

func (c *trackedConn) Read(p []byte) (int, error) {
	n, err := c.Conn.Read(p)
	if c.counts {
		bytes := int64(n)
		if c.websocket {
			// An open tab talks by itself: VS Code's remote protocol sends a keep-alive every
			// 5 s and acknowledges what it gets, each a frame of 13 bytes. A person typing, or
			// asking for something, sends messages with something in them.
			c.read.advance(p[:n])
			bytes = c.read.takeCounted()
		}
		c.g.minuteBytes.Add(bytes)
	}
	return n, err
}

func (c *trackedConn) Write(p []byte) (int, error) {
	c.writing.Lock()
	defer c.writing.Unlock()
	if c.websocket {
		c.frames.advance(p)
	}
	return c.Conn.Write(p)
}

// Close implements [net.Conn].
func (c *trackedConn) Close() error {
	c.g.connMu.Lock()
	delete(c.g.conns, c)
	c.g.connMu.Unlock()
	return c.Conn.Close()
}

// goAway closes the connection; a WebSocket first gets a close frame with status 1001 ("going
// away") so the client reconnects, unless the upstream is in the middle of a frame.
func (c *trackedConn) goAway() {
	if c.websocket {
		c.writing.Lock()
		if c.frames.betweenFrames() {
			_ = c.SetWriteDeadline(time.Now().Add(time.Second))
			_, _ = c.Conn.Write([]byte{0x88, 0x02, 0x03, 0xe9})
		}
		c.writing.Unlock()
	}
	_ = c.Close()
}

// closeConns closes every tracked connection.
func (g *Gateway) closeConns(goingAway bool) {
	g.connMu.Lock()
	conns := make([]*trackedConn, 0, len(g.conns))
	for conn := range g.conns {
		conns = append(conns, conn)
	}
	g.connMu.Unlock()
	for _, conn := range conns {
		if goingAway {
			conn.goAway()
		} else {
			_ = conn.Close()
		}
	}
}

// frameTracker follows the WebSocket frames written to a client so the gateway knows when it
// is between two of them (RFC 6455 section 5.2).
type frameTracker struct {
	header  [14]byte
	have    int    // header bytes seen of the frame being read
	need    int    // header bytes this frame has; known after the first two
	payload uint64 // payload bytes still to come

	counts  bool  // the frame being read is a data frame larger than [talkFrameMax]
	counted int64 // payload bytes of such frames since takeCounted
}

// talkFrameMax is the largest WebSocket frame payload a tab sends by itself: VS Code's
// keep-alives and acknowledgements are 13 bytes, its protocol's header alone. A message larger
// than this carries something: a key typed, a file saved, a command.
const talkFrameMax = 32

// takeCounted is the payload bytes of data frames larger than [talkFrameMax] since it was last
// asked, and forgets them.
func (f *frameTracker) takeCounted() int64 {
	n := f.counted
	f.counted = 0
	return n
}

func (f *frameTracker) betweenFrames() bool { return f.have == 0 && f.payload == 0 }

func (f *frameTracker) advance(p []byte) {
	for len(p) > 0 {
		if f.payload > 0 {
			n := min(uint64(len(p)), f.payload)
			f.payload -= n
			if f.counts {
				f.counted += int64(len(p[:n])) // n is at most len(p), an int
			}
			p = p[n:]
			continue
		}
		f.header[f.have] = p[0]
		f.have++
		p = p[1:]
		if f.have == 2 {
			f.need = 2
			switch f.header[1] & 0x7f {
			case 126:
				f.need += 2
			case 127:
				f.need += 8
			}
			if f.header[1]&0x80 != 0 {
				f.need += 4 // masking key
			}
		}
		if f.have >= 2 && f.have == f.need {
			switch length := f.header[1] & 0x7f; length {
			case 126:
				f.payload = uint64(f.header[2])<<8 | uint64(f.header[3])
			case 127:
				f.payload = 0
				for _, b := range f.header[2:10] {
					f.payload = f.payload<<8 | uint64(b)
				}
			default:
				f.payload = uint64(length)
			}
			// Continuation (0), text (1) and binary (2) frames carry data; the rest are control.
			f.counts = f.header[0]&0x0f <= 2 && f.payload > talkFrameMax
			f.have = 0
		}
	}
}
