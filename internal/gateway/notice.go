package gateway

import (
	"github.com/prabhask5/devbox/internal/api"
)

// push tells the user's phone about devbox itself (ARCHITECTURE.md § In the devbox, Pushes), in
// the background: whoever tells holds the gateway's lock, and a notification may wait for the
// database. A wake is never pushed. Without DevRex's database there is nobody to tell.
func (g *Gateway) push(title, body string) {
	if !g.devrexOn() {
		return
	}
	g.operations.Go(func() {
		g.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: title, Body: body, Path: "/devbox", Tag: title})
	})
}

// devrexOn says whether DevRex is set up and its database open.
func (g *Gateway) devrexOn() bool { return g.devHost.Load() != nil && g.api != nil }
