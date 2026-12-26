package gateway

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"strconv"
	"time"
)

// The gateway's own addresses, at any of its names. What a person does with devbox goes through
// DevRex's API; these are for monitors, and for the devbox command on this host.
const (
	healthPath  = "/__devbox/health"
	statusPath  = "/__devbox/status"
	historyPath = "/__devbox/history"
	// The app's part in code-server's pages (web/devrex/src/editor.ts): at the editor's own
	// address, which code-server's policy allows as 'self'.
	editorScriptPath = "/__devbox/editor.js"
)

func (g *Gateway) serveDevbox(w http.ResponseWriter, r *http.Request) {
	route := func(handle func()) {
		// Monitors and dashboards ask with HEAD first: it gets the status code and headers of a
		// GET, and no body (which net/http leaves out by itself).
		if r.Method != http.MethodGet && (r.Method != http.MethodHead || r.URL.Path != healthPath) {
			w.Header().Set("Allow", http.MethodGet)
			writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
			return
		}
		handle()
	}
	switch r.URL.Path {
	case editorScriptPath:
		route(func() {
			w.Header().Set("Content-Type", "text/javascript; charset=utf-8")
			w.Header().Set("Cache-Control", "no-cache")
			_, _ = w.Write(g.site.Script())
		})
	case healthPath:
		route(func() { g.serveHealth(w) })
	case statusPath:
		route(func() {
			ours := fromThisHost(r)
			// `devbox sleep` acts on what runs now, not on the last check: `?fresh=1` asks the VM
			// first, for this host.
			if ours && r.URL.Query().Get("fresh") == "1" {
				g.checkNow(r.Context())
			}
			status := g.status()
			if !ours {
				status = status.forAnyone()
			}
			writeJSON(w, http.StatusOK, status)
		})
	case historyPath:
		route(func() {
			if !fromThisHost(r) {
				writeJSON(w, http.StatusNotFound, map[string]string{"error": "not found"})
				return
			}
			g.mu.Lock()
			history := append([]wakeRecord{}, g.history[max(0, len(g.history)-30):]...)
			traffic := append([]trafficMinute{}, g.traffic...)
			decisions := g.recentDecisions()
			g.mu.Unlock()
			threshold := 0
			if s := g.settings(); s != nil {
				threshold = s.host.Sleep.ActivityBytesPerMin
			}
			writeJSON(w, http.StatusOK, map[string]any{
				"history": history, "bytesPerMinute": traffic, "threshold": threshold, "decisions": decisions,
			})
		})
	default:
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "not found"})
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
