package gateway

import (
	"context"
	_ "embed"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/httpx"
)

// bootData is what the gateway tells the boot screen about the request it is answering.
type bootData struct {
	Host         string `json:"host"`
	App          string `json:"app"` // always "code": the editor is the only app behind the gateway
	NeedsAuth    bool   `json:"needsAuth"`
	Awake        bool   `json:"awake,omitempty"`   // the VM is up: signing in opens the editor and wakes nothing
	AskWake      bool   `json:"askWake,omitempty"` // logged in, but the page may be in the background: a button wakes the VM
	Error        string `json:"error,omitempty"`
	Next         string `json:"next,omitempty"` // after a failed sign-in: the page still to return to
	UpstreamDown bool   `json:"upstreamDown,omitempty"`
	Unconfigured bool   `json:"unconfigured,omitempty"`
}

// bootPage is the boot screen: one self-contained HTML file built from web/gateway-ui by
// `pnpm -C web run build:boot`. The data for a request goes into its devbox-boot script element.
//
//go:embed boot.gen.html
var bootPage string

// bootBefore and bootAfter are the page around the JSON of its devbox-boot element.
var bootBefore, bootAfter = func() (string, string) {
	const open = `<script id="devbox-boot" type="application/json">`
	slot := regexp.MustCompile(open + `\s*\{\}\s*</script>`).FindStringIndex(bootPage)
	if slot == nil {
		panic("boot.gen.html has no empty devbox-boot element; run `pnpm -C web run build:boot`")
	}
	return bootPage[:slot[0]] + open, "</script>" + bootPage[slot[1]:]
}()

// The gateway's script in code-server's pages, and the page it goes to when a sleep begins.
const (
	editorScriptPath = "/__devbox/editor.js"
	asleepPath       = "/__devbox/asleep"
	keepAwakePath    = "/__devbox/keep-awake"
)

// editorScriptBody follows the gateway's events and, the moment the VM starts going to sleep (or
// is found asleep), puts the gateway's page in place of the editor. It counts for nothing: what
// the gateway serves for itself is never the user's activity.
const editorScriptBody = `(() => {
  const gone = (s) => s.phase === "stopping" || s.phase === "maintaining" || s.state === "asleep" || s.state === "stopped";
  // The bar: an idle sleep's warning, with its countdown, and "kept awake" once it ended.
  let bar = null, tick = null, kept = 0;
  const show = (text) => {
    if (!bar) {
      bar = document.createElement("div");
      bar.setAttribute("role", "status");
      bar.style.cssText = "position:fixed;top:0;left:0;right:0;z-index:2147483647;padding:6px 12px;font:13px/1.4 system-ui,sans-serif;background:#1f6feb;color:#fff;text-align:center";
      document.documentElement.appendChild(bar);
    }
    bar.textContent = text;
  };
  const hide = () => { if (bar) { bar.remove(); bar = null; } };
  const keep = () => {
    if (!tick) return;
    fetch("` + keepAwakePath + `", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" }).catch(() => {});
  };
  addEventListener("keydown", keep, true);
  addEventListener("pointerdown", keep, true);
  const follow = (s) => {
    clearInterval(tick); tick = null;
    if (s.warning) {
      const draw = () => {
        const left = Math.round((s.warning.sleepsAt - Date.now()) / 1000);
        show(s.warning.text.replace(/in \d+s/, left > 0 ? "in " + left + "s" : "now"));
      };
      draw();
      tick = setInterval(draw, 1000);
    } else if (s.keptAwake && s.keptAwake.at > kept) {
      kept = s.keptAwake.at;
      if (Date.now() - kept < 15000) { show(s.keptAwake.text); setTimeout(hide, 5000); } else hide();
    } else if (Date.now() - kept > 5000) hide();
  };
  const connect = () => {
    const events = new EventSource("/__devbox/events");
    events.onmessage = (event) => {
      try {
        const s = JSON.parse(event.data);
        if (gone(s)) {
          events.close();
          location.replace("` + asleepPath + `?next=" + encodeURIComponent(location.pathname + location.search + location.hash));
          return;
        }
        follow(s);
      } catch {}
    };
    events.onerror = () => { events.close(); setTimeout(connect, 3000); };
  };
  connect();
})();
`

// serveBoot answers a page load with the boot screen.
func (g *Gateway) serveBoot(w http.ResponseWriter, r *http.Request, data bootData, code int) {
	data.Host, data.App = httpx.RequestHost(r), "code"
	if v := g.view.Load(); v.running && v.phase == PhaseIdle {
		data.Awake = data.NeedsAuth
	}
	// encoding/json escapes <, > and &, so the data cannot end the script element.
	injected, _ := json.Marshal(data) //nolint:errchkjson // strings and booleans
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(code)
	_, _ = io.WriteString(w, bootBefore)
	_, _ = w.Write(injected)
	_, _ = io.WriteString(w, bootAfter)
}

func (g *Gateway) serveDevbox(w http.ResponseWriter, r *http.Request) {
	s := g.settings()
	route := func(method string, needsJSON, needsAuth bool, handle func()) {
		switch {
		case r.Method != method:
			w.Header().Set("Allow", method)
			writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		case needsJSON && !httpx.IsJSON(r):
			// Browsers cannot send JSON across sites without asking first, which keeps another
			// site from triggering these.
			writeJSON(w, http.StatusUnsupportedMediaType, map[string]string{"error": "Content-Type must be application/json"})
		case needsAuth && !g.authed(r, s):
			writeJSON(w, http.StatusUnauthorized, map[string]string{"error": "login required"})
		default:
			handle()
		}
	}
	accepted := func() { writeJSON(w, http.StatusAccepted, map[string]bool{"ok": true}) }

	if token, ok := strings.CutPrefix(r.URL.Path, "/__devbox/pair/"); ok {
		g.servePair(w, r, token)
		return
	}

	switch r.URL.Path {
	case editorScriptPath:
		route(http.MethodGet, false, false, func() {
			w.Header().Set("Content-Type", "text/javascript; charset=utf-8")
			w.Header().Set("Cache-Control", "no-cache")
			if _, front := g.front(r); front {
				_, _ = w.Write(g.site.Script())
				return
			}
			_, _ = io.WriteString(w, editorScriptBody)
		})
	case asleepPath:
		// Where an editor page goes when the VM starts going to sleep: the boot screen, which
		// follows the sleep and wakes the VM only on a click or a key.
		route(http.MethodGet, false, false, func() {
			data := bootData{NeedsAuth: !g.authed(r, s), AskWake: true, Next: "/"}
			if next := r.URL.Query().Get("next"); strings.HasPrefix(next, "/") && !strings.HasPrefix(next, "//") && !strings.HasPrefix(next, "/__devbox/") {
				data.Next = next
			}
			g.serveBoot(w, r, data, http.StatusOK)
		})
	case awakePath:
		g.serveAwake(w, r, s)
	case "/__devbox/health":
		// Monitors and dashboards ask with HEAD first: it gets the status code and headers of a
		// GET, and no body (which net/http leaves out by itself).
		method := http.MethodGet
		if r.Method == http.MethodHead {
			method = http.MethodHead
		}
		route(method, false, false, func() {
			g.serveHealth(w)
		})
	case "/__devbox/status":
		route(http.MethodGet, false, false, func() {
			authed := g.authed(r, s)
			// `devbox sleep` acts on what runs now, not on the last check: `?fresh=1` asks the VM
			// first, for the user and for this host.
			if r.URL.Query().Get("fresh") == "1" && (authed || fromThisHost(r)) {
				g.checkNow(r.Context())
			}
			status := g.status()
			status.Authed = &authed
			if !authed && !fromThisHost(r) {
				status = status.forAnyone()
			}
			writeJSON(w, http.StatusOK, status)
		})
	case "/__devbox/events":
		route(http.MethodGet, false, false, func() { g.serveEvents(w, r, g.authed(r, s) || fromThisHost(r)) })
	case "/__devbox/login":
		route(http.MethodPost, false, false, func() { g.serveLogin(w, r, s) })
	case keepAwakePath:
		// A key or a click on the editor page while its bar says a sleep is near: the user's
		// own answer to "press any key to keep it awake". The editor's typing
		// counts only by its bytes in a minute, which can be after the sleep.
		route(http.MethodPost, true, true, func() {
			if g.warning.Load() != nil {
				g.markActivity(ActivityEditor, "a key or a click on the editor page")
			}
			accepted()
		})
	case "/__devbox/wake":
		route(http.MethodPost, true, true, func() {
			g.RequestWake("app", "the boot screen's button")
			accepted()
		})
	case "/__devbox/sleep":
		route(http.MethodPost, true, true, func() {
			if v := g.view.Load(); !v.running || v.phase != PhaseIdle {
				writeJSON(w, http.StatusConflict, map[string]string{"error": "the devbox is not running and idle"})
				return
			}
			g.mu.Lock()
			blocked, why := g.pool.blocked(), g.pool.problem()
			g.mu.Unlock()
			if blocked {
				writeJSON(w, http.StatusConflict, map[string]string{"error": why})
				return
			}
			g.sleep("requested", "you", false, true)
			accepted()
		})
	case "/__devbox/skip":
		route(http.MethodPost, true, false, func() {
			if v := g.view.Load(); v.wakeID != "" {
				httpx.SetCookie(w, skipCookie, v.wakeID, skipCookieFor)
			}
			writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
		})
	case "/__devbox/history":
		route(http.MethodGet, false, true, func() {
			g.mu.Lock()
			history := append([]wakeRecord{}, g.history[max(0, len(g.history)-30):]...)
			traffic := append([]trafficMinute{}, g.traffic...)
			decisions := g.recentDecisions()
			g.mu.Unlock()
			writeJSON(w, http.StatusOK, map[string]any{
				"history": history, "bytesPerMinute": traffic, "threshold": s.host.Sleep.ActivityBytesPerMin,
				"decisions": decisions,
			})
		})
	default:
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "not found"})
	}
}

// serveLogin checks the wake password, sets the wake cookie and starts a wake. The boot
// screen's form posts here and is redirected; a JSON request gets a status instead.
func (g *Gateway) serveLogin(w http.ResponseWriter, r *http.Request, s *settings) {
	asJSON := httpx.IsJSON(r)
	next := "/"
	fail := func(code int, message string) {
		if asJSON {
			writeJSON(w, code, map[string]string{"error": message})
			return
		}
		g.serveBoot(w, r, bootData{NeedsAuth: true, Error: message, Next: next}, code)
	}
	if s == nil {
		fail(http.StatusServiceUnavailable, "devbox is not set up yet")
		return
	}
	if !asJSON && !httpx.SameOrigin(r) {
		fail(http.StatusForbidden, "This form was sent from another site.")
		return
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, loginBodyLimit))
	if err != nil {
		fail(http.StatusRequestEntityTooLarge, "The request is too large.")
		return
	}
	var form struct {
		Password string `json:"password"`
		Next     string `json:"next"`
	}
	if asJSON {
		if err := json.Unmarshal(body, &form); err != nil {
			fail(http.StatusBadRequest, "The request is not valid JSON.")
			return
		}
	} else {
		values, _ := url.ParseQuery(string(body))
		form.Password, form.Next = values.Get("password"), values.Get("next")
	}
	next = safeNext(form.Next)

	if !g.login.Allow(httpx.ClientAddress(r), g.now()) {
		fail(http.StatusTooManyRequests, "Too many attempts, wait a minute.")
		return
	}
	if !g.checkPassword(s, form.Password) {
		g.login.Failed(g.now())
		fail(http.StatusUnauthorized, "Wrong password.")
		return
	}
	httpx.SetCookie(w, wakeCookie, httpx.Sign(s.secrets.CookieSecret.Expose(), g.now().Add(wakeCookieFor), ""), wakeCookieFor)
	g.RequestWake("login", "the wake password")
	if asJSON {
		writeJSON(w, http.StatusAccepted, map[string]bool{"ok": true})
		return
	}
	http.Redirect(w, r, next, http.StatusSeeOther)
}

// serveEvents streams the gateway status: once at the start, then whenever it changes.
func (g *Gateway) serveEvents(w http.ResponseWriter, r *http.Request, trusted bool) {
	changes := make(chan struct{}, 1)
	g.mu.Lock()
	g.subs[changes] = struct{}{}
	g.mu.Unlock()
	defer func() {
		g.mu.Lock()
		delete(g.subs, changes)
		g.mu.Unlock()
	}()

	w.Header().Set("Content-Type", "text/event-stream")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Accel-Buffering", "no")
	flusher := http.NewResponseController(w)
	send := func(text string) bool {
		if _, err := io.WriteString(w, text); err != nil {
			return false
		}
		return flusher.Flush() == nil
	}
	event := func() bool {
		status := g.status()
		if !trusted {
			status = status.forAnyone()
		}
		data, _ := json.Marshal(status) //nolint:errchkjson // plain struct
		return send("data: " + string(data) + "\n\n")
	}
	if !event() {
		return
	}
	ping := time.NewTicker(g.t.EventsPing)
	defer ping.Stop()
	for {
		select {
		case <-changes:
			if !event() {
				return
			}
		case <-ping.C:
			if !send(": ping\n\n") {
				return
			}
		case <-r.Context().Done():
			return
		case <-g.closing:
			return
		}
	}
}

// minuteLoop closes one activity bucket per minute: enough client bytes in it count as
// activity (the keep-alives of an idle tab stay below the threshold).
func (g *Gateway) minuteLoop(ctx context.Context) {
	ticker := time.NewTicker(g.t.Minute)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
		// What came before a sleep began was counted by the decision to sleep; what came since
		// is the user's, and wants the VM back. A minute's bytes from before a sleep never
		// restart the countdown after it.
		bytes := g.minuteBytes.Swap(0)
		carried := g.carriedBytes.Swap(0)
		if s := g.settings(); s != nil && bytes > 0 && bytes >= int64(s.host.Sleep.ActivityBytesPerMin) {
			g.markActivity(ActivityEditor, fmt.Sprintf("the editor or a forwarded port: %d bytes in a minute", bytes))
		}
		bytes += carried
		g.login.Prune(g.now())
		g.pairLimit.Prune(g.now())
		g.mu.Lock()
		g.traffic = append(g.traffic, trafficMinute{At: g.now().UnixMilli(), Bytes: bytes})
		if len(g.traffic) > trafficKept {
			g.traffic = g.traffic[len(g.traffic)-trafficKept:]
		}
		g.writeState(trafficFile, g.traffic)
		g.mu.Unlock()
	}
}

// serveHealth says how the gateway and the devbox stand, for any monitor. It touches nothing.
func (g *Gateway) serveHealth(w http.ResponseWriter) {
	health := g.health()
	code := http.StatusOK
	if health.Status != HealthOK {
		code = http.StatusServiceUnavailable
	}
	body, _ := json.Marshal(health) //nolint:errchkjson // strings and numbers
	w.Header().Set("Content-Length", strconv.Itoa(len(body)+1))
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(code)
	_, _ = w.Write(append(body, '\n'))
}
