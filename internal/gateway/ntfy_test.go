package gateway

import (
	"bytes"
	"log/slog"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/prabhask5/devbox/internal/config"
)

// countingTransport counts the requests that would have reached ntfy.
type countingTransport struct{ sent atomic.Int32 }

func (c *countingTransport) RoundTrip(*http.Request) (*http.Response, error) {
	c.sent.Add(1)
	return &http.Response{StatusCode: http.StatusOK, Body: http.NoBody}, nil
}

// Every push goes through sendPushes, which refuses one without a title or a text: it would reach
// the phone as a blank notice with only its time (seen 2026-12-12). The log names who tried.
func TestABlankPushIsRefusedAndTheLogNamesWhoTried(t *testing.T) {
	var logs bytes.Buffer
	transport := &countingTransport{}
	g := &Gateway{log: slog.New(slog.NewTextHandler(&logs, nil)), pushes: &http.Client{Transport: transport}, t: DefaultTimings()}
	n := &config.Ntfy{URL: "https://ntfy.example.com"}
	for _, p := range []push{
		{title: "", body: "Woke in 3 s"},
		{title: "devbox is ready", body: ""},
		{title: "  ", body: "\n"},
	} {
		g.sendPush(n, p)
	}
	g.sendPushes(n, pushing{push{sequence: "devbox-wake-1"}, true}) // a clear has neither, and goes
	g.operations.Wait()
	if sent := transport.sent.Load(); sent != 1 {
		t.Errorf("%d requests went to ntfy, want only the clear", sent)
	}
	if got := strings.Count(logs.String(), `msg="ntfy: refused a push without a title or a text"`); got != 3 {
		t.Errorf("refusals logged: %d\n%s", got, logs.String())
	}
	if !strings.Contains(logs.String(), `from="gateway.TestABlankPushIsRefusedAndTheLogNamesWhoTried (ntfy_test.go:`) {
		t.Errorf("the log does not name who tried:\n%s", logs.String())
	}
}

// The house's range: where a device of the owner's may be.
func TestTheHousesRange(t *testing.T) {
	trust := &sshTrust{house: map[string]bool{"203.0.113.7": true, "2001:db8:aa:bb00::7": true}}
	for addr, want := range map[string]bool{
		"192.168.1.20":        true,  // the home network
		"100.101.102.103":     true,  // a tailnet, or a provider's shared range
		"fd00::20":            true,  // a private IPv6 address
		"2001:db8:aa:bb12::9": true,  // the same /56 as the house's IPv6 address
		"2001:db8:aa:cc00::9": false, // another home's
		"203.0.113.8":         false, // the house's IPv4 neighbour is another customer
		"198.51.100.4":        false,
		"127.0.0.1":           false, // a program on the host itself
		"not an address":      false,
	} {
		if got := trust.inRange(addr); got != want {
			t.Errorf("%s: %v, want %v", addr, got, want)
		}
	}
}
