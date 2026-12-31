package api_test

import (
	"encoding/json"
	"maps"
	"net/http"
	"os"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/api"
	inside "github.com/prabhask5/devbox/internal/devrexd"
)

// app is a program with a token: it has no cookies and names no page.
func (b *browser) app(name string) (*browser, map[string]any) {
	b.w.t.Helper()
	made := b.want(200, "POST", "tokens", map[string]string{"name": name})
	a := b.w.browser("DevRex/1 CFNetwork")
	a.token, a.origin = made["token"].(string), ""
	return a, made
}

func TestATokenDoesWhatTheAppDoes(t *testing.T) {
	w := start(t)
	w.inner.HandleFunc("GET /sessions/x/chat", func(rw http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "" {
			t.Error("devrexd was given the token")
		}
		c, err := websocket.Accept(rw, r, nil)
		if err != nil {
			return
		}
		_ = c.Write(r.Context(), websocket.MessageText, []byte(`{"chat":{}}`))
		<-r.Context().Done()
	})
	b := w.browser(mac)
	b.arrive("KEY")
	b.want(400, "POST", "tokens", map[string]string{"name": " "})
	a, made := b.app("iPhone app")
	secret := made["token"].(string)
	if !strings.HasPrefix(secret, "dr_") || len(secret) < 40 || made["url"] != "https://"+dev || !strings.HasPrefix(secret, made["start"].(string)) {
		t.Fatalf("%v", made)
	}
	a.want(200, "GET", "settings", nil)
	a.want(200, "PATCH", "settings", map[string]any{"look": "day"})
	a.want(202, "POST", "power/wake", nil)
	if got := w.box.done(); got != "wake: You, on iPhone app (the API token “iPhone app”)" {
		t.Fatal(got)
	}
	if v := a.want(200, "GET", "me", nil); gate(v) != "" || v["choose"] == true {
		t.Fatalf("%v", v)
	}
	// It lets nobody in, and changes nothing of who may come in.
	for path, method := range map[string]string{
		"auth/passcode/check": "POST", "auth/passcode/later": "POST", "auth/passkey": "PUT", "auth/passkeys/x": "DELETE", "auth/out": "POST", "auth/out/everywhere": "POST",
		"auth/ticket": "POST", "devices": "POST", "devices/x": "DELETE", "tokens": "POST", "tokens/x": "DELETE", "push": "PUT",
	} {
		a.want(403, method, path, map[string]string{})
	}
	a.want(403, "PUT", "auth/passcode", passcode("777777"))
	// The list has its beginning and its name, and never the rest.
	w.clock.Advance(2 * time.Minute)
	a.want(200, "GET", "devices", nil)
	_, data, _ := b.raw("GET", "tokens", nil)
	if strings.Contains(string(data), secret) || strings.Contains(w.dump(), secret) {
		t.Fatal("the token is kept")
	}
	var list []map[string]any
	_ = json.Unmarshal(data, &list)
	if len(list) != 1 || list[0]["name"] != "iPhone app" || list[0]["seen"] != float64(w.clock.Now().UnixMilli()) {
		t.Fatalf("%s", data)
	}
	// It opens the chat; stopped, everything it has open ends at once.
	w.box.set("awake")
	chat, _, err := websocket.Dial(t.Context(), "wss://"+dev+"/api/v1/sessions/x/chat", &websocket.DialOptions{HTTPClient: a.c, HTTPHeader: http.Header{"Authorization": {"Bearer " + secret}}})
	if err != nil {
		t.Fatal(err)
	}
	defer chat.CloseNow()
	if _, _, err := chat.Read(t.Context()); err != nil {
		t.Fatal(err)
	}
	c := a.live("")
	c.next()
	began := time.Now()
	b.want(200, "DELETE", "tokens/"+list[0]["id"].(string), nil)
	for ok := true; ok; {
		_, ok = c.read()
	}
	for err == nil {
		_, _, err = chat.Read(t.Context())
	}
	if time.Since(began) > time.Second {
		t.Fatalf("its streams ended after %s", time.Since(began))
	}
	for _, path := range []string{"settings", "me", "live"} {
		if v := a.want(401, "GET", path, nil); problem(v) != "sign-in" {
			t.Fatalf("%s: %v", path, v)
		}
	}
	a.token = "dr_WRONG"
	a.want(401, "GET", "settings", nil)
}

func TestATokenDoesNotOpenTheEditor(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	a, _ := b.app("script")
	req, _ := http.NewRequest(http.MethodGet, "https://"+code+"/", nil)
	req.Header.Set("Authorization", "Bearer "+a.token)
	if w.api.SignedIn(req) {
		t.Fatal("it opens the editor")
	}
}

func TestAnybodyMayAskWhatIsHere(t *testing.T) {
	w := start(t)
	b := w.browser("App")
	b.origin = ""
	v := b.want(200, "GET", "instance", nil)
	if v["name"] != "DevRex" || v["version"] != "2.0.0" || v["api_version"] != 1.0 || v["configured"] != false || v["power"] != "asleep" {
		t.Fatalf("%v", v)
	}
	w.browser(mac).chooses("KEY", code6)
	if v := b.want(200, "GET", "instance", nil); v["configured"] != true {
		t.Fatalf("%v", v)
	}
}

func TestEveryErrorHasOneShape(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	for path, want := range map[string]string{"nowhere": "gone", "sessions": "asleep"} {
		_, v := b.do("GET", path, nil)
		if problem(v) != want {
			t.Errorf("%s: %v", path, v)
		}
	}
	if _, _, h := b.raw("GET", "sessions", nil); h.Get("Retry-After") == "" {
		t.Error("503 does not say when to come again")
	}
}

// Every route there is stands in the description, and nothing else does.
func TestTheDescriptionHasEveryRoute(t *testing.T) {
	w := start(t)
	var d struct {
		OpenAPI string
		Info    struct{ Version string }
		Paths   map[string]map[string]struct {
			Summary   string
			Security  []map[string]any
			Responses map[string]any
		}
		Components struct{ Schemas map[string]any }
	}
	out := w.browser("App")
	out.origin = ""
	status, data, _ := out.raw("GET", "openapi.json", nil)
	if err := json.Unmarshal(data, &d); err != nil || status != 200 {
		t.Fatalf("%d %v", status, err)
	}
	there := map[string]bool{}
	for path, ops := range d.Paths {
		for method, op := range ops {
			there[strings.ToUpper(method)+" "+strings.TrimPrefix(path, "/api/v1/")] = true
			if op.Summary == "" || len(op.Security) == 0 || op.Responses["default"] == nil {
				t.Errorf("%s %s is not described: %+v", method, path, op)
			}
		}
	}
	are := map[string]bool{"GET health": true}
	for _, r := range w.api.Routes() {
		are[strings.ReplaceAll(r.Pattern, "...}", "}")] = true
	}
	for _, pattern := range inside.Patterns() {
		method, path, _ := strings.Cut(pattern, " /")
		if first, _, _ := strings.Cut(path, "/"); slices.Contains(api.BoxParts(), first) {
			are[method+" "+path] = true
		}
	}
	for r := range are {
		if !there[r] {
			t.Errorf("%s is not in the description", r)
		}
	}
	for r := range there {
		if !are[r] {
			t.Errorf("%s is described, and is not there", r)
		}
	}
	if d.Info.Version != "2.0.0" || !strings.HasPrefix(d.OpenAPI, "3.1") {
		t.Errorf("%+v", d.Info)
	}
	// The same as a file, without the version: a change to the API is seen in the pull request that makes it.
	var all map[string]any
	if err := json.Unmarshal(data, &all); err != nil {
		t.Fatal(err)
	}
	delete(all["info"].(map[string]any), "version")
	now, err := json.MarshalIndent(all, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	const file = "../../../docs/openapi.json"
	if os.Getenv("UPDATE_GOLDEN") != "" {
		if err := os.WriteFile(file, append(now, '\n'), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if was, err := os.ReadFile(file); err != nil || string(was) != string(now)+"\n" {
		t.Errorf("docs/openapi.json is not what the API is now (%v): UPDATE_GOLDEN=1 go test ./tests/go/api -run '^TestTheDescriptionHasEveryRoute$', and read what changed for the apps that use it", err)
	}
	for _, ref := range refs(data) {
		if d.Components.Schemas[ref] == nil {
			t.Errorf("%s is named, and is not there; there are %v", ref, slices.Sorted(maps.Keys(d.Components.Schemas)))
		}
	}
}

func refs(data []byte) []string {
	var out []string
	for _, piece := range strings.Split(string(data), `"#/components/schemas/`)[1:] {
		name, _, _ := strings.Cut(piece, `"`)
		out = append(out, name)
	}
	return out
}
