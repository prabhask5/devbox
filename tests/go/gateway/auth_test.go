package gateway_test

import (
	"net/http"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
)

func TestOnlySomebodySignedInWakesOrStopsTheVM(t *testing.T) {
	h := start(t, stoppedVM(true))
	eventually(t, "the first poll", func() bool { return h.status().VM == gateway.VMStopped })
	from := header("Origin", "https://"+devHost)
	for _, what := range []string{"wake", "sleep"} {
		if resp := h.do("POST", devHost, "/api/v1/power/"+what, "", from); resp.code != http.StatusUnauthorized {
			t.Errorf("%s, signed out: HTTP %d %s", what, resp.code, resp.body)
		}
		// The editor's cookie is the editor's: at DevRex's address it is nobody's.
		if resp := h.do("POST", devHost, "/api/v1/power/"+what, "", from, h.in); resp.code != http.StatusUnauthorized {
			t.Errorf("%s, with the editor's cookie: HTTP %d %s", what, resp.code, resp.body)
		}
		// Another site's page sends the cookie along, and may do nothing with it.
		if resp := h.do("POST", devHost, "/api/v1/power/"+what, "", h.signIn().dev, header("Origin", "https://evil.example")); resp.code != http.StatusForbidden {
			t.Errorf("%s, from another site: HTTP %d %s", what, resp.code, resp.body)
		}
		// What 1.x had for it is gone.
		if resp := h.do("POST", codeHost, "/__devbox/"+what, "{}", jsonBody, h.in); resp.code != http.StatusNotFound {
			t.Errorf("the old way to %s: HTTP %d", what, resp.code)
		}
	}
	never(t, "a wake by a stranger", func() bool { return len(h.incus.StateChanges()) > 0 })
	if resp := h.press("sleep"); resp.code != http.StatusConflict {
		t.Errorf("sleep while asleep: HTTP %d %s", resp.code, resp.body)
	}
	h.press("wake")
	if wake := h.wakeDone(); !wake.Done || wake.Reason != "app" {
		t.Errorf("wake: %+v", wake)
	}
	h.press("sleep")
	eventually(t, "the devbox to be stopped", h.asleep)
	eventually(t, "the stop to be recorded", func() bool { s := h.status().LastStop; return s != nil && s.Reason == "put to sleep by you" })
}

// A wake that the status says is over is over: a sleep asked for at that moment is carried out,
// never accepted and then dropped. The gateway is held at the last thing a wake does after it
// has published its end, which is to log it.
func TestASleepAcceptedAsAWakeEndsIsCarriedOut(t *testing.T) {
	h := start(t, stoppedVM(true))
	eventually(t, "the first poll", func() bool { return h.status().VM == gateway.VMStopped })
	reached, release := h.logs.holdAt("Ready in")
	defer release()
	if resp := h.press("wake"); resp.code != http.StatusAccepted {
		t.Fatalf("wake: HTTP %d", resp.code)
	}
	select {
	case <-reached:
	case <-time.After(8 * time.Second):
		t.Fatal("the wake did not end")
	}
	if wake := h.wakeDone(); !wake.Done {
		t.Fatalf("wake: %+v", wake)
	}
	if resp := h.press("sleep"); resp.code != http.StatusAccepted {
		t.Fatalf("sleep: HTTP %d %s", resp.code, resp.body)
	}
	release()
	eventually(t, "the devbox to be stopped", h.asleep)
}
