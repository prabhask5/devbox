package gateway

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"path"
	"strings"
	"sync"
	"time"
)

// The editor's one sign-in. The gateway lets nobody through to code-server without its own cookie,
// and logs in to code-server itself, with the password code-server has in the VM: the user never
// sees a second login. code-server keeps that password on purpose. What else can reach its port (a
// container in the VM, a gateway of an earlier release that passes everybody on) meets its login
// instead of an open editor.

// vmEditorLogin prints how code-server wants to be logged in to: its `auth` and its `password`.
const vmEditorLogin = `sed -n -e 's/^auth: */auth /p' -e 's/^password: */password /p' "$HOME/.config/code-server/config.yaml"`

const (
	editorLoginTimeout = 5 * time.Second
	// After a login that failed, code-server's own is what the user gets for this long.
	editorLoginPause = 10 * time.Second
	// A session refused so soon after it was made is no session: asking for another changes nothing.
	editorSessionTrusted = 10 * time.Second
)

// editorSession is the gateway's session with code-server.
type editorSession struct {
	mu     sync.Mutex // held while one request logs in: the others wait for its answer
	cookie string     // "name=value"; empty for a code-server that asks nobody
	since  time.Time  // when it was made; zero when there is none
	failed time.Time  // when a login last failed
}

var (
	// code-server does not answer: a request says so itself, and nothing is held against the login.
	errEditorDown = errors.New("code-server does not answer")
	// The gateway cannot log in: code-server's own login is then the user's way in.
	errNoEditorLogin = errors.New("the gateway cannot log in to code-server")
)

// signInEarly logs in before the first page asks for it. One that fails (the VM's SSH server is
// not up yet) counts for nothing: the first page tries again.
func (g *Gateway) signInEarly(ctx context.Context, s *settings) {
	if _, err := g.signIn(ctx, s); err != nil {
		g.editor.mu.Lock()
		g.editor.failed = time.Time{}
		g.editor.mu.Unlock()
	}
}

// signIn returns the cookie that lets a request in to code-server, logging in when there is none.
func (g *Gateway) signIn(ctx context.Context, s *settings) (string, error) {
	e := &g.editor
	e.mu.Lock()
	defer e.mu.Unlock()
	if !e.since.IsZero() {
		return e.cookie, nil
	}
	if !e.failed.IsZero() && g.clock.Now().Sub(e.failed) < editorLoginPause {
		return "", errNoEditorLogin
	}
	ctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), editorLoginTimeout)
	defer cancel()
	cookie, err := g.editorLogin(ctx, s)
	switch {
	case errors.Is(err, errEditorDown):
		return "", err
	case err != nil:
		e.failed = g.clock.Now()
		g.log.Warn("the gateway cannot log in to code-server: it asks for its own password", "error", err)
		return "", errNoEditorLogin
	}
	e.cookie, e.since, e.failed = cookie, g.clock.Now(), time.Time{}
	return cookie, nil
}

// signedOut forgets cookie, which code-server refused, and reports whether another login may help.
func (g *Gateway) signedOut(cookie string) bool {
	e := &g.editor
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.since.IsZero() || e.cookie != cookie {
		return true // another request has seen it, and the next one logs in
	}
	fresh := g.clock.Now().Sub(e.since) < editorSessionTrusted
	e.cookie, e.since = "", time.Time{}
	if fresh {
		e.failed = g.clock.Now()
	}
	return !fresh
}

// editorLogin logs in to code-server as a person does, through its login form.
func (g *Gateway) editorLogin(ctx context.Context, s *settings) (string, error) {
	auth, password := "", ""
	err := g.runInVM(ctx, vmEditorLogin, func(line []byte) {
		switch key, value, _ := strings.Cut(string(line), " "); key {
		case "auth":
			auth = strings.TrimSpace(value)
		case "password":
			password = strings.Trim(strings.TrimSpace(value), `"'`)
		}
	})
	switch {
	case err != nil:
		return "", fmt.Errorf("its password cannot be read: %w", err)
	case auth == "none":
		return "", nil
	case password == "":
		return "", errors.New("its configuration has no password")
	}
	form := url.Values{"password": {password}}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, s.code.JoinPath("/login").String(), strings.NewReader(form.Encode()))
	if err != nil {
		return "", err
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	resp, err := g.transport.RoundTrip(req) // the redirect after a login is not followed
	if err != nil {
		return "", fmt.Errorf("%w: %w", errEditorDown, err)
	}
	defer resp.Body.Close() //nolint:errcheck // nothing more is read
	_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 64<<10))
	var cookies []string
	for _, c := range resp.Cookies() {
		if strings.HasPrefix(c.Name, editorCookie) && c.Value != "" {
			cookies = append(cookies, c.Name+"="+c.Value)
		}
	}
	if len(cookies) == 0 {
		return "", fmt.Errorf("it gave no session (HTTP %d)", resp.StatusCode)
	}
	return strings.Join(cookies, "; "), nil
}

// editorCookie begins the name of code-server's session cookie; a `cookie-suffix` may follow.
const editorCookie = "code-server-session"

// withSession replaces what cookies says of code-server's session with session.
func withSession(cookies []string, session string) string {
	var kept []string
	for _, header := range cookies {
		for pair := range strings.SplitSeq(header, ";") {
			if pair = strings.TrimSpace(pair); pair != "" && !strings.HasPrefix(pair, editorCookie) {
				kept = append(kept, pair)
			}
		}
	}
	if session != "" {
		kept = append(kept, session)
	}
	return strings.Join(kept, "; ")
}

// openToAnyone reports whether a request without the cookie goes to code-server: what a browser
// fetches without cookies (the web manifest, icons) and the static files of code-server's own
// release, which are the same for everybody. Only a plain read of a plain path: nothing encoded,
// and no way out of the folder.
func openToAnyone(r *http.Request) bool {
	if r.Method != http.MethodGet && r.Method != http.MethodHead || r.Header.Get("Upgrade") != "" ||
		r.URL.RawPath != "" || strings.ContainsAny(r.URL.Path, `\%`) || path.Clean(r.URL.Path) != r.URL.Path {
		return false
	}
	switch r.URL.Path {
	case "/healthz", "/manifest.json", "/robots.txt", "/favicon.ico":
		return true
	}
	return strings.HasPrefix(r.URL.Path, "/_static/")
}

// sessionKey is the request context's key for the code-server session the gateway sent.
type sessionKey struct{}

// checkSession keeps code-server's session between the gateway and code-server: its cookie never
// reaches the browser, and a page that was sent to code-server's login (its password changed) is
// loaded once more, with a new session.
func (g *Gateway) checkSession(resp *http.Response) {
	session, ours := resp.Request.Context().Value(sessionKey{}).(string)
	if !ours {
		return
	}
	if set := resp.Header.Values("Set-Cookie"); len(set) > 0 {
		resp.Header.Del("Set-Cookie")
		for _, cookie := range set {
			if !strings.HasPrefix(cookie, editorCookie) {
				resp.Header.Add("Set-Cookie", cookie)
			}
		}
	}
	// An app of the user's behind the editor's port forwarding has a login of its own and answers
	// the same way: code-server itself says whether the session still holds.
	if !asksForLogin(resp) || g.sessionHolds(resp.Request, session) {
		return
	}
	if g.signedOut(session) && isPage(resp.Request) {
		resp.StatusCode, resp.Status = http.StatusFound, ""
		resp.Header.Set("Location", resp.Request.URL.RequestURI())
		resp.Header.Set("Cache-Control", "no-store")
	}
}

// sessionHolds asks the code-server that answered r whether it still takes session.
func (g *Gateway) sessionHolds(r *http.Request, session string) bool {
	ctx, cancel := context.WithTimeout(r.Context(), editorLoginTimeout)
	defer cancel()
	root := url.URL{Scheme: r.URL.Scheme, Host: r.URL.Host, Path: "/"}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, root.String(), http.NoBody)
	if err != nil {
		return true
	}
	if session != "" {
		req.Header.Set("Cookie", session)
	}
	resp, err := g.transport.RoundTrip(req)
	if err != nil {
		return true // it says nothing: the session is kept
	}
	defer resp.Body.Close() //nolint:errcheck // only the answer's head matters
	return !asksForLogin(resp)
}

// asksForLogin reports whether an answer is the one to somebody who is not logged in: 401, or a
// redirect to a login page.
func asksForLogin(resp *http.Response) bool {
	if resp.StatusCode < 300 || resp.StatusCode >= 400 {
		return resp.StatusCode == http.StatusUnauthorized
	}
	target, _, _ := strings.Cut(resp.Header.Get("Location"), "?")
	return path.Base(target) == "login"
}
