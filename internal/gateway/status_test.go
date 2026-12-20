package gateway

import (
	"context"
	"net"
	"net/http"
	"net/http/httptest"
	"testing"
)

// On a Dokploy host the gateway listens on the Docker bridge (172.18.0.1), and `devbox status`
// on the host connects from that same address. Seen on a real server: taken for anyone, it was
// shown neither the agents nor the leftovers, nor what last restarted the countdown.
func TestARequestFromThisHostIsKnownOnTheBridgeAsOnTheLoopback(t *testing.T) {
	request := func(remote, local, forwarded string) *http.Request {
		r := httptest.NewRequestWithContext(t.Context(), http.MethodGet, "/__devbox/status", nil)
		r.RemoteAddr = remote
		if local != "" {
			addr, err := net.ResolveTCPAddr("tcp", local)
			if err != nil {
				t.Fatal(err)
			}
			r = r.WithContext(context.WithValue(r.Context(), http.LocalAddrContextKey, addr))
		}
		if forwarded != "" {
			r.Header.Set("X-Forwarded-For", forwarded)
		}
		return r
	}
	for _, c := range []struct {
		name, remote, local, forwarded string
		want                           bool
	}{
		{"the loopback", "127.0.0.1:50000", "127.0.0.1:8080", "", true},
		{"the bridge, from this host", "172.18.0.1:50000", "172.18.0.1:8080", "", true},
		{"Traefik's container", "172.18.0.5:50000", "172.18.0.1:8080", "", false},
		{"through Traefik from this host", "172.18.0.1:50000", "172.18.0.1:8080", "203.0.113.9", false},
		{"an address that is not this host's, and no local address", "203.0.113.9:50000", "", "", false},
		{"another host on the network", "203.0.113.9:50000", "172.18.0.1:8080", "", false},
	} {
		if got := fromThisHost(request(c.remote, c.local, c.forwarded)); got != c.want {
			t.Errorf("%s: %v, want %v", c.name, got, c.want)
		}
	}
}
