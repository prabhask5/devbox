package gateway

import (
	"encoding/json"
	"net"
	"net/http"
	"path/filepath"
	"slices"
	"strings"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
)

// DevRex's own address. dev.json, written by `devbox up`, names the host the web app answers at;
// without it the gateway serves the editor alone, as before. The file is its own, not a key of
// gateway.toml, so that the release before reads its configuration as this one leaves it.
const devFile = "dev.json"

// DevFile is dev.json.
type DevFile struct {
	V    int    `json:"v"`
	Host string `json:"host"`
	Code string `json:"code,omitempty"` // the editor's address beside it
	// Party is the domain passkeys are bound to: "example.com" for dev.example.com.
	Party string `json:"party,omitempty"`
	// Home are the same two at home, on a server moi runs, where a passkey does not reach.
	Home []DevHome `json:"home,omitempty"`
}

// DevHome is DevRex's address and the editor's under a name of the house.
type DevHome struct {
	Host string `json:"host"`
	Code string `json:"code,omitempty"`
}

// readDev reads dev.json again. A file that is not whole changes nothing.
func (g *Gateway) readDev() {
	data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, devFile))
	if err != nil {
		g.devHost.Store(nil)
		return
	}
	defer g.readPasskeyLink()
	var file DevFile
	if json.Unmarshal(data, &file) != nil || file.V != 1 || file.Host == "" {
		return
	}
	if g.api == nil {
		g.startAPI()
	}
	if g.api != nil {
		places := []api.Place{{Host: file.Host, Code: file.Code}}
		for _, home := range file.Home {
			places = append(places, api.Place{Host: home.Host, Code: home.Code})
		}
		g.api.SetUp(&api.Setup{Places: places, Party: file.Party})
	}
	hosts := []string{file.Host}
	for _, home := range file.Home {
		hosts = append(hosts, home.Host)
	}
	if had := g.devHost.Load(); had == nil || !slices.Equal(*had, hosts) {
		g.devHost.Store(&hosts)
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
	return slices.ContainsFunc(*want, func(name string) bool { return strings.EqualFold(host, name) })
}

// front says whether a request at the editor's address is under DevRex's sign-in, and which place
// it is.
func (g *Gateway) front(r *http.Request) (api.Place, bool) {
	if g.devHost.Load() == nil || g.api == nil {
		return api.Place{}, false
	}
	place, code, ok := g.api.Place(httpx.RequestHost(r))
	return place, ok && code
}

// serveDev answers at DevRex's address. No request there wakes the devbox or counts as activity.
func (g *Gateway) serveDev(w http.ResponseWriter, r *http.Request) {
	if r.URL.Path == "/api" || strings.HasPrefix(r.URL.Path, "/api/") {
		if g.api == nil {
			devapi.Refuse(w, http.StatusServiceUnavailable, devapi.CodeRefused, "DevRex could not open its database. The gateway's log says why.")
			return
		}
		g.api.ServeHTTP(w, r)
		return
	}
	g.site.ServeHTTP(w, r)
}
