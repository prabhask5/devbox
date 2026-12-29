package api_test

import (
	"strconv"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/password"
	"github.com/prabhask5/devbox/tests/fakes/authenticator"
)

func passcode(text string) map[string]string { return map[string]string{"passcode": text} }

func TestAPasscodeHasSixToTwelveDigits(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", "123456789012")
	for _, bad := range []string{"", "12345", "1234567890123", "12345a", "１２３４５６", "123 456"} {
		b.want(400, "PUT", "auth/passcode", map[string]string{"passcode": bad, "was": "123456789012"})
	}
	if is := w.browser(ios).want(200, "GET", "me", nil)["gate"].(map[string]any); is["digits"] != 12.0 {
		t.Fatalf("the pad does not know how many: %v", is)
	}
}

func TestFiveWrongTriesWaitLongerAndLonger(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	d := b.arrive("KEY")
	in, home := w.browser(ios), w.browser(ios)
	in.want(200, "POST", "auth/passcode", passcode(code6))
	home.host, home.origin = "dev.home", "https://dev.home"
	is := home.want(200, "GET", "me", nil)["gate"].(map[string]any)
	if is["passcode"] != true || is["passkey"] == true {
		t.Fatalf("at home there is the passcode only: %v", is)
	}
	home.want(409, "GET", "auth/passkey", nil)
	// Whoever makes them, they count together.
	for n := range 4 {
		by := []*browser{home, w.browser(mac)}[n%2]
		if v := by.want(401, "POST", "auth/passcode", passcode("000000")); problem(v) != "refused" || v["error"].(map[string]any)["message"] != "Not that one." {
			t.Fatalf("%v", v)
		}
	}
	for _, wait := range []int{30, 60, 120, 240, 480, 960, 1920, 3600, 3600} {
		status, _, h := home.raw("POST", "auth/passcode", passcode("000000"))
		if status != 401 || h.Get("Retry-After") != strconv.Itoa(wait) {
			t.Fatalf("%d, again in %s, not %d", status, h.Get("Retry-After"), wait)
		}
		// The right one waits as well, and somebody who is in, and a passkey, do not.
		w.clock.Advance(time.Duration(wait-1) * time.Second)
		if status, v, h := home.raw("POST", "auth/passcode", passcode(code6)); status != 429 || h.Get("Retry-After") != "1" {
			t.Fatalf("%d %s %v", status, v, h)
		}
		if left := home.want(200, "GET", "me", nil)["gate"].(map[string]any)["wait"]; left != 1.0 {
			t.Fatalf("the page is told to wait %v", left)
		}
		in.want(200, "GET", "devices", nil)
		w.clock.Advance(time.Second)
	}
	if status, _ := w.browser(mac).use(d); status != 200 {
		t.Fatalf("the passkey does not open meanwhile: %d", status)
	}
	home.want(200, "POST", "auth/passcode", passcode(code6))
	// A right one begins again.
	other := w.browser(mac)
	if _, _, h := other.raw("POST", "auth/passcode", passcode("000000")); h.Get("Retry-After") != "" {
		t.Fatal("one wrong try after a right one waits")
	}
}

func TestARestartForgetsNoWrongTry(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	out := w.browser(ios)
	for range 6 {
		out.do("POST", "auth/passcode", passcode("000000"))
	}
	w.again()
	if left := out.want(200, "GET", "me", nil)["gate"].(map[string]any)["wait"]; left != 30.0 {
		t.Fatalf("after a restart it waits %v", left)
	}
	out.want(429, "POST", "auth/passcode", passcode(code6))
	b.want(200, "GET", "devices", nil)
}

func TestChangingThePasscodeAsksForTheOneThereIs(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	b.want(401, "PUT", "auth/passcode", passcode("86420864"))
	b.want(401, "PUT", "auth/passcode", map[string]string{"passcode": "86420864", "was": "000000"})
	b.want(401, "POST", "auth/passcode/check", passcode("000000"))
	b.want(200, "POST", "auth/passcode/check", passcode(code6))
	b.want(200, "PUT", "auth/passcode", map[string]string{"passcode": "86420864", "was": code6})
	p := w.browser(ios)
	p.want(401, "POST", "auth/passcode", passcode(code6))
	p.want(200, "POST", "auth/passcode", passcode("86420864"))
	// Forgotten: a link of the server's asks for none, and everybody who is in stays in.
	f := w.browser(mac)
	f.chooses("FORGOT", "111222")
	b.want(200, "GET", "devices", nil)
	p.want(200, "GET", "devices", nil)
	w.browser(ios).want(200, "POST", "auth/passcode", passcode("111222"))
}

// What the release before kept goes on working: its PIN is the passcode, and where there is only a
// passkey, a passcode is asked for once.
func TestWhatLetsOneInGoesOnAfterAnUpdate(t *testing.T) {
	w := start(t)
	hash, err := password.Hash("424242")
	if err != nil {
		t.Fatal(err)
	}
	w.sql(`INSERT INTO pin (one, hash, wrong, locked) VALUES (1, ?, 3, 0)`, hash)
	b := w.browser(mac)
	if is := b.want(200, "GET", "me", nil)["gate"].(map[string]any); is["passcode"] != true || is["digits"] != 6.0 {
		t.Fatalf("%v", is)
	}
	b.want(200, "POST", "auth/passcode", passcode("424242"))
	if v := b.want(200, "GET", "me", nil); v["choose"] == true {
		t.Fatalf("it asks for one there is: %v", v)
	}

	w = start(t)
	b = w.browser(mac)
	d := b.arrive("KEY")
	w.sql(`DELETE FROM pin`)
	p := w.browser(ios)
	if is := p.want(200, "GET", "me", nil)["gate"].(map[string]any); is["passcode"] == true || is["passkey"] != true || is["is"] != "out" {
		t.Fatalf("%v", is)
	}
	if status, _ := p.use(d); status != 200 {
		t.Fatal(status)
	}
	if v := p.want(200, "GET", "me", nil); v["choose"] != true {
		t.Fatalf("it does not ask: %v", v)
	}
	// The passkey is the only way in: it stays until there is a passcode.
	key := p.want(200, "GET", "auth/passkeys", nil)["list"].([]any)[0].(map[string]any)["id"].(string)
	p.want(409, "DELETE", "auth/passkeys/"+key, nil)
	p.want(200, "POST", "auth/passcode/later", nil)
	if v := b.want(200, "GET", "me", nil); v["choose"] == true {
		t.Fatalf("it asks again: %v", v)
	}
	p.want(200, "PUT", "auth/passcode", passcode(code6))
	p.want(200, "DELETE", "auth/passkeys/"+key, nil)
	b.want(200, "GET", "devices", nil)
}

func TestAPasskeyIsAddedByWhoIsIn(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	out := w.browser(ios)
	challenge := out.want(200, "GET", "auth/passkey", nil)["challenge"].(string)
	made := authenticator.New(authenticator.ES256, "example.com", "https://"+dev).Create(challenge)
	out.want(401, "PUT", "auth/passkey", with(made, "challenge", challenge))
	// A link that was opened lets nobody add one either: it is for a passcode.
	if err := w.api.AddLink(t.Context(), hash("NEXT"), w.clock.Now().Add(time.Hour)); err != nil {
		t.Fatal(err)
	}
	out.want(200, "POST", "auth/link/NEXT", nil)
	out.want(401, "PUT", "auth/passkey", with(made, "challenge", challenge))
}

func TestSignOutEverywhere(t *testing.T) {
	w := start(t)
	b, p := w.browser(mac), w.browser(ios)
	b.chooses("KEY", code6)
	p.want(200, "POST", "auth/passcode", passcode(code6))
	made := b.want(200, "POST", "tokens", map[string]string{"name": "iPhone app"})
	b.want(200, "POST", "auth/out/everywhere", nil)
	if g := gate(p.want(200, "GET", "me", nil)); g != "removed" {
		t.Fatalf("the phone is %q", g)
	}
	b.want(401, "GET", "devices", nil)
	app := w.browser("App")
	app.token, app.origin = made["token"].(string), ""
	app.want(200, "GET", "devices", nil)
}
