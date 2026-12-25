package gateway

import (
	"encoding/json"
	"net"
	"net/http"
	"path/filepath"
	"strings"
)

// DevRex's own address. dev.json, written by `devbox up`, names the host the web app answers at;
// without it the gateway serves the editor alone, as before. The file is its own, not a key of
// gateway.toml, so that the release before reads its configuration as this one leaves it.
const devFile = "dev.json"

// DevFile is dev.json.
type DevFile struct {
	V    int    `json:"v"`
	Host string `json:"host"`
}

// readDev reads dev.json again. A file that is not whole changes nothing.
func (g *Gateway) readDev() {
	data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, devFile))
	if err != nil {
		g.devHost.Store(nil)
		return
	}
	var file DevFile
	if json.Unmarshal(data, &file) != nil || file.V != 1 || file.Host == "" {
		return
	}
	if had := g.devHost.Load(); had == nil || *had != file.Host {
		g.devHost.Store(&file.Host)
	}
}

// forDev says whether a request is for DevRex's address.
func (g *Gateway) forDev(r *http.Request) bool {
	want := g.devHost.Load()
	if want == nil {
		return false
	}
	host := r.Host
	if name, _, err := net.SplitHostPort(host); err == nil {
		host = name
	}
	return strings.EqualFold(host, *want)
}

// serveDev answers at DevRex's address. No request there wakes the devbox or counts as activity.
func (g *Gateway) serveDev(w http.ResponseWriter, r *http.Request) {
	if r.URL.Path == "/api" || strings.HasPrefix(r.URL.Path, "/api/") {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "no such address"})
		return
	}
	g.site.ServeHTTP(w, r)
}
