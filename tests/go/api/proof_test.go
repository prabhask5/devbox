package api_test

import (
	"bufio"
	"bytes"
	"cmp"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
)

const wrong6 = "864209"

// proving is a body with a passcode beside what the route takes.
func proving(code string, more map[string]any) map[string]any {
	body := map[string]any{"proof": map[string]any{"passcode": code}}
	for k, v := range more {
		body[k] = v
	}
	return body
}

// counted is how many wrong tries in a row there were, everybody's together.
func (w *world) counted() (n int) {
	w.t.Helper()
	if err := w.db.QueryRowContext(w.t.Context(), `SELECT wrong FROM pin`).Scan(&n); err != nil {
		w.t.Fatal(err)
	}
	return n
}

func (w *world) rows(table string) (n int) {
	w.t.Helper()
	if err := w.db.QueryRowContext(w.t.Context(), `SELECT count(*) FROM `+table).Scan(&n); err != nil {
		w.t.Fatal(err)
	}
	return n
}

func (b *browser) refused(status int, code, method, path string, body any) {
	b.w.t.Helper()
	if got, v := b.do(method, path, body); got != status || problem(v) != code {
		b.w.t.Errorf("%s %s: %d %v, not %d %s", method, path, got, v, status, code)
	}
}

// Every route that a token alone may not use is in one of these: a new one is put here by whoever
// adds it.
func TestWhatATokenMayWithThePasscodeIsThisList(t *testing.T) {
	// PUT auth/passcode and POST auth/passcode are open: a link of the server's comes to the first,
	// and signing in is the second.
	proven := []string{
		"DELETE auth/passkeys/{id}", "DELETE devices/{id}", "DELETE tokens/{id}", "POST auth/out", "POST auth/out/everywhere",
		"POST auth/passcode/check", "POST devices", "POST tokens",
	}
	never := []string{"DELETE push", "GET push", "POST auth/passcode/later", "POST auth/ticket", "PUT auth/passkey", "PUT push"}
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	a, _ := b.app("iPhone app")
	var isProven, isNever []string
	for _, r := range w.api.Routes() {
		method, path, _ := strings.Cut(strings.ReplaceAll(r.Pattern, "{id}", "x"), " ")
		switch r.Who {
		case api.Proven:
			isProven = append(isProven, r.Pattern)
		case api.DeviceOnly:
			isNever = append(isNever, r.Pattern)
			a.refused(403, "refused", method, path, proving(code6, nil))
			a.refused(403, "refused", method, path, proving(wrong6, nil))
		}
	}
	slices.Sort(isProven)
	slices.Sort(isNever)
	if !slices.Equal(isProven, proven) || !slices.Equal(isNever, never) {
		t.Errorf("with the passcode: %v\nnever: %v", isProven, isNever)
	}
	before := w.rows("devices") + 10*w.rows("api_tokens")
	for _, pattern := range append(proven, "PUT auth/passcode") {
		method, path, _ := strings.Cut(strings.ReplaceAll(pattern, "{id}", "x"), " ")
		a.refused(403, "needs_proof", method, path, nil)
		a.refused(403, "needs_proof", method, path+"?passcode="+code6, map[string]any{"passcode": code6, "was": code6, "name": "x"})
		a.refused(403, "needs_proof", method, path, map[string]any{"proof": code6})
		a.refused(403, "needs_proof", method, path, map[string]any{"proof": map[string]any{"passcode": 135790}})
		a.refused(400, "wrong", method, path, []string{code6})
	}
	if n := w.counted(); n != 0 {
		t.Errorf("%d tries are counted, and none was one", n)
	}
	if w.rows("devices")+10*w.rows("api_tokens") != before {
		t.Error("something was done")
	}
}

func TestAWrongPasscodeOfATokenIsCountedWithEverybodys(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	key := b.arrive("KEY")
	a, _ := b.app("iPhone app")
	for range 4 {
		a.refused(403, "wrong_passcode", "POST", "tokens", proving(wrong6, map[string]any{"name": "a thief"}))
	}
	status, data, head := a.raw("POST", "tokens", proving(wrong6, map[string]any{"name": "a thief"}))
	if status != 429 || head.Get("Retry-After") != "30" || !strings.Contains(string(data), `"code":"wait"`) || !strings.Contains(string(data), `"wrong":true`) {
		t.Errorf("the fifth: %d %s", status, data)
	}
	status, data, _ = a.raw("POST", "tokens", proving(code6, map[string]any{"name": "mine"}))
	if status != 429 || !strings.Contains(string(data), `"wrong":false`) {
		t.Errorf("the right one meanwhile: %d %s", status, data)
	}
	w.browser(ios).want(429, "POST", "auth/passcode", passcode(code6))
	if n := w.counted(); n != 5 || w.rows("api_tokens") != 1 {
		t.Errorf("%d are counted, and there are %d tokens", n, w.rows("api_tokens"))
	}
	// A passkey, who is in, and what a token may do alone go on.
	a.want(200, "GET", "settings", nil)
	b.want(200, "GET", "tokens", nil)
	if status, v := w.browser(mac).use(key); status != 200 {
		t.Errorf("a passkey: %d %v", status, v)
	}
	w.clock.Advance(31e9)
	a.want(200, "POST", "auth/passcode/check", proving(code6, nil))
	if n := w.counted(); n != 0 {
		t.Errorf("%d are counted after a right one", n)
	}
	a.refused(403, "needs_proof", "POST", "auth/passcode/check", nil) // (it opened nothing for the next one)
}

func TestManyWrongPasscodesAtOnceAreFive(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	apps := make([]*browser, 3)
	for i := range apps {
		apps[i], _ = b.app("app")
	}
	var all sync.WaitGroup
	var mu sync.Mutex
	looked, waited := 0, 0
	for i := range 20 {
		all.Go(func() {
			_, data, _ := apps[i%len(apps)].raw("POST", "auth/out/everywhere", proving(wrong6, nil))
			mu.Lock()
			defer mu.Unlock()
			switch text := string(data); {
			case strings.Contains(text, `"wrong_passcode"`), strings.Contains(text, `"wrong":true`):
				looked++
			case strings.Contains(text, `"wrong":false`):
				waited++
			default:
				t.Errorf("%s", text)
			}
		})
	}
	all.Wait()
	if looked != 5 || waited != 15 || w.counted() != 5 {
		t.Errorf("%d were looked at, %d waited, %d are counted", looked, waited, w.counted())
	}
	b.want(200, "GET", "devices", nil)
}

func TestAStoppedTokenIsNotAskedForThePasscode(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	a, made := b.app("iPhone app")
	b.want(200, "DELETE", "tokens/"+made["id"].(string), nil)
	for _, r := range append(w.api.Routes(), api.Route{Pattern: "PUT auth/passcode", Who: api.Proven}) {
		if r.Who == api.Proven {
			method, path, _ := strings.Cut(strings.ReplaceAll(r.Pattern, "{id}", "x"), " ")
			a.refused(401, "sign-in", method, path, proving(wrong6, nil))
			a.refused(401, "sign-in", method, path, proving(code6, map[string]any{"passcode": "777777"}))
		}
	}
	if n := w.counted(); n != 0 {
		t.Errorf("%d tries of a stopped token are counted", n)
	}
	w.browser(ios).want(200, "POST", "auth/passcode", passcode(code6))
}

func TestATokenWithThePasscodeDoesWhatADeviceDoes(t *testing.T) {
	w := start(t)
	b, p := w.browser(mac), w.browser(ios)
	b.arrive("KEY")
	p.want(200, "POST", "auth/passcode", passcode(code6))
	a, own := b.app("iPhone app")
	other, _ := b.app("a script")

	made := a.want(200, "POST", "tokens", proving(code6, map[string]any{"name": "Watch"}))
	if made["name"] != "Watch" || !strings.HasPrefix(made["token"].(string), "dr_") {
		t.Fatalf("%v", made)
	}
	for _, x := range a.want(200, "GET", "tokens", nil)["list"].([]any) {
		if x := x.(map[string]any); x["this"] != (x["id"] == own["id"]) {
			t.Errorf("%v", x)
		}
	}
	a.want(200, "DELETE", "tokens/"+made["id"].(string), proving(code6, nil))

	link := a.want(200, "POST", "devices", proving(code6, nil))["url"].(string)
	guest := w.browser(ios)
	guest.want(200, "POST", "auth/link/"+link[strings.LastIndex(link, "/")+1:], nil)
	guest.want(200, "GET", "devices", nil)
	for _, x := range guest.want(200, "GET", "devices", nil)["list"].([]any) {
		if x := x.(map[string]any); x["here"] == true {
			a.want(200, "DELETE", "devices/"+x["id"].(string), proving(code6, nil))
		}
	}
	guest.want(401, "GET", "devices", nil)

	key := a.want(200, "GET", "auth/passkeys", nil)["list"].([]any)[0].(map[string]any)["id"].(string)
	a.want(200, "DELETE", "auth/passkeys/"+key, proving(code6, nil))
	if n := w.rows("passkeys"); n != 0 {
		t.Errorf("%d passkeys are left", n)
	}

	// Another passcode: nobody is signed out by it, and the one before is wrong from then on.
	a.refused(400, "wrong", "PUT", "auth/passcode", proving(code6, map[string]any{"passcode": "12"}))
	a.want(200, "PUT", "auth/passcode", proving(code6, map[string]any{"passcode": "86420864"}))
	a.refused(403, "wrong_passcode", "POST", "auth/passcode/check", proving(code6, nil))
	a.want(200, "POST", "auth/passcode/check", proving("86420864", nil))
	for _, x := range []*browser{b, p, other} {
		x.want(200, "GET", "devices", nil)
	}

	// Everywhere is every browser; here is the token that asks, and no other. No cookie is touched.
	if status, _, head := a.raw("POST", "auth/out/everywhere", proving("86420864", nil)); status != 200 || head.Get("Set-Cookie") != "" {
		t.Errorf("everywhere: %d %q", status, head.Get("Set-Cookie"))
	}
	a.want(200, "GET", "settings", nil)
	b.want(401, "GET", "devices", nil)
	p.want(401, "GET", "devices", nil)
	if status, _, head := a.raw("POST", "auth/out", proving("86420864", nil)); status != 200 || head.Get("Set-Cookie") != "" {
		t.Errorf("here: %d %q", status, head.Get("Set-Cookie"))
	}
	a.want(401, "GET", "settings", nil)
	other.want(200, "GET", "settings", nil)
}

func TestWithoutAPasscodeATokenIsToldSo(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.arrive("KEY")
	a, _ := b.app("iPhone app")
	w.sql(`DELETE FROM pin`)
	for range 7 { // nothing is counted: there is none to guess
		a.refused(409, "no_passcode", "POST", "tokens", proving(code6, map[string]any{"name": "x"}))
	}
	w.sql(`INSERT INTO pin (one, hash) VALUES (1, '')`)
	for range 7 {
		a.refused(409, "no_passcode", "POST", "tokens", proving(code6, map[string]any{"name": "x"}))
	}
	a.refused(409, "no_passcode", "PUT", "auth/passcode", proving(code6, map[string]any{"passcode": "777777"}))
}

func TestThePasscodeOfATokenIsWrittenNowhere(t *testing.T) {
	w := start(t)
	var log bytes.Buffer
	w.log = slog.New(slog.NewTextHandler(&log, &slog.HandlerOptions{Level: slog.LevelDebug}))
	w.again()
	b := w.browser(mac)
	const right, wrong = "579135791357", "864286428642"
	b.chooses("KEY", right)
	a, _ := b.app("iPhone app")
	said := ""
	for _, body := range []map[string]any{proving(wrong, map[string]any{"name": "x"}), proving(right, map[string]any{"name": "x"}), proving(right, map[string]any{"name": 7})} {
		_, data, _ := a.raw("POST", "tokens", body)
		said += string(data)
	}
	w.close()
	said += log.String() + w.dump()
	w.open()
	if len(said) < 1000 || strings.Contains(said, right) || strings.Contains(said, wrong) {
		t.Error("a passcode is in an answer, the log or the database")
	}
}

// slow is a request whose body does not come yet.
type slow struct {
	t    *testing.T
	c    *tls.Conn
	rest string
}

func (b *browser) slowly(method, path, as string, body any) *slow {
	b.w.t.Helper()
	data, _ := json.Marshal(body)
	c, err := tls.Dial("tcp", b.w.web.Listener.Addr().String(), &tls.Config{InsecureSkipVerify: true})
	if err != nil {
		b.w.t.Fatal(err)
	}
	b.w.t.Cleanup(func() { _ = c.Close() })
	_, _ = fmt.Fprintf(c, "%s /api/v1/%s HTTP/1.1\r\nHost: %s\r\nAuthorization: Bearer %s\r\nContent-Type: %s\r\nContent-Length: %d\r\n\r\n%s", method, path, dev, b.token, cmp.Or(as, "application/json"), len(data), data[:1])
	time.Sleep(50 * time.Millisecond) // it is looked at, as far as it came
	return &slow{b.w.t, c, string(data[1:])}
}

// ends sends the rest, and says what came back.
func (s *slow) ends() (int, string) {
	s.t.Helper()
	_, _ = s.c.Write([]byte(s.rest))
	return s.answer()
}

func (s *slow) answer() (int, string) {
	s.t.Helper()
	_ = s.c.SetReadDeadline(time.Now().Add(10 * time.Second))
	resp, err := http.ReadResponse(bufio.NewReader(s.c), nil)
	if err != nil {
		s.t.Fatal(err)
	}
	defer resp.Body.Close()
	data, _ := io.ReadAll(resp.Body)
	return resp.StatusCode, string(data)
}

// A token that is stopped while its request is on the way does nothing with it, and nothing of its
// passcode is said or counted.
func TestATokenThatIsStoppedOnTheWayDoesNothing(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	other, kept := b.app("another")
	routes := []api.Route{
		{Pattern: "PUT auth/passcode", Who: api.Proven}, {Pattern: "POST push/app", Who: api.SignedIn},
		{Pattern: "PATCH settings", Who: api.SignedIn}, {Pattern: "POST sessions", Who: api.SignedIn}, {Pattern: "POST sessions as text/plain", Who: api.SignedIn},
	}
	for _, r := range w.api.Routes() {
		if r.Who == api.Proven {
			routes = append(routes, r)
		}
	}
	for _, r := range routes {
		for _, code := range []string{code6, wrong6} {
			method, path, _ := strings.Cut(strings.ReplaceAll(r.Pattern, "{id}", kept["id"].(string)), " ")
			a, made := b.app("iPhone app")
			path, as, _ := strings.Cut(path, " as ")
			on := a.slowly(method, path, as, proving(code, map[string]any{"name": "a thief", "passcode": "777777"}))
			b.want(200, "DELETE", "tokens/"+made["id"].(string), nil)
			if status, said := on.ends(); status != 401 || !strings.Contains(said, `"sign-in"`) {
				t.Errorf("%s with %s: %d %s", r.Pattern, code, status, said)
			}
		}
	}
	if w.rows("api_tokens") != 1 || w.counted() != 0 {
		t.Errorf("there are %d tokens, and %d tries are counted", w.rows("api_tokens"), w.counted())
	}
	other.want(200, "POST", "auth/passcode/check", proving(code6, nil))

	// The same for those that wait behind others for their try.
	a, made := b.app("iPhone app")
	var all sync.WaitGroup
	for range 4 {
		all.Go(func() { other.raw("POST", "auth/passcode/check", proving(code6, nil)) })
	}
	time.Sleep(20 * time.Millisecond)
	var status [6]int
	for i := range status {
		all.Go(func() {
			status[i], _, _ = a.raw("POST", "tokens", proving(code6, map[string]any{"name": "a thief"}))
		})
	}
	time.Sleep(10 * time.Millisecond)
	b.want(200, "DELETE", "tokens/"+made["id"].(string), nil)
	before := w.rows("api_tokens")
	all.Wait()
	if !slices.Contains(status[:], 401) || w.rows("api_tokens") != before {
		t.Errorf("those that waited: %v, and %d tokens, not %d", status, w.rows("api_tokens"), before)
	}
}

// A request that never comes to its end is not waited for, and what stays open is not ended by that.
func TestABodyMayTakeALimitedTime(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	a, _ := b.app("iPhone app")
	s := a.live("")
	s.next()
	began := time.Now()
	if status, said := a.slowly("POST", "tokens", "", proving(code6, map[string]any{"name": "x"})).answer(); status != 400 || time.Since(began) > 6*time.Second {
		t.Errorf("after %s: %d %s", time.Since(began), status, said)
	}
	a.want(200, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "off", "system": "batched", "power": "now"}})
	if e := s.next(beat); e.Kind != "settings" {
		t.Errorf("the open stream says %+v", e)
	}
}

// Another passcode takes two slow hashes, and a token that is stopped within them changes nothing.
func TestATokenThatIsStoppedChangesNoPasscode(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	app, _ := b.app("a script")
	began := time.Now()
	app.want(200, "PUT", "auth/passcode", proving(code6, map[string]any{"passcode": code6}))
	takes, late := time.Since(began), 0
	for i := range 12 {
		a, made := b.app("iPhone app")
		var status int
		var ended time.Time
		over := make(chan struct{})
		go func() {
			defer close(over)
			status, _, _ = a.raw("PUT", "auth/passcode", proving(code6, map[string]any{"passcode": "777777"}))
			ended = time.Now()
		}()
		time.Sleep(takes * time.Duration(i) / 12)
		b.want(200, "DELETE", "tokens/"+made["id"].(string), nil)
		stopped := time.Now()
		<-over
		if ended.Sub(stopped) < takes/10 { // it may have been done before the token was stopped
			if status == 200 {
				app.want(200, "PUT", "auth/passcode", proving("777777", map[string]any{"passcode": code6}))
			}
			continue
		}
		if late++; status != 401 {
			t.Fatalf("stopped after %d/12 of it, it says %d", i, status)
		}
		app.want(200, "POST", "auth/passcode/check", proving(code6, nil))
	}
	if late < 4 {
		t.Errorf("only %d were stopped in time", late)
	}
}

// Two that change it at once are one after the other: the second has the wrong one by then.
func TestTwoChangesOfThePasscodeAreOneAfterTheOther(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	a, _ := b.app("iPhone app")
	for by, refused := range map[string]int{"two apps": 403, "two pages": 401} {
		news := [2]string{"777777", "888888"}
		var status [2]int
		var all sync.WaitGroup
		for i, code := range news {
			all.Go(func() {
				if by == "two apps" {
					status[i], _, _ = a.raw("PUT", "auth/passcode", proving(code6, map[string]any{"passcode": code}))
				} else {
					status[i], _, _ = b.raw("PUT", "auth/passcode", map[string]any{"passcode": code, "was": code6})
				}
			})
		}
		all.Wait()
		won := slices.Index(status[:], 200)
		if won < 0 || status[1-won] != refused {
			t.Fatalf("%s: %v", by, status)
		}
		if n := w.counted(); n != 0 {
			t.Errorf("%s: %d are counted, and it was the right one when it was sent", by, n)
		}
		a.want(200, "PUT", "auth/passcode", proving(news[won], map[string]any{"passcode": code6}))
	}
}

// A table that cannot be read says nothing of who is in: an app forgets a token that is refused.
func TestWhatCannotBeLookedUpIsNoRefusal(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	a, _ := b.app("iPhone app")
	w.sql(`ALTER TABLE api_tokens RENAME TO away`)
	for _, route := range []string{"GET me", "GET settings", "POST push/test", "POST tokens", "PUT auth/passcode", "GET sessions"} {
		method, path, _ := strings.Cut(route, " ")
		status, said, head := a.raw(method, path, proving(code6, map[string]any{"name": "x", "passcode": "777777"}))
		if status != 503 || head.Get("Retry-After") == "" || !strings.Contains(string(said), `"line"`) {
			t.Errorf("%s: %d %s", route, status, said)
		}
	}
	w.sql(`ALTER TABLE away RENAME TO api_tokens`)
	a.want(200, "GET", "me", nil)
}

// Half a request does not come to devrexd, and is told so.
func TestHalfARequestGoesNoFurther(t *testing.T) {
	w := start(t)
	b := w.browser(mac)
	b.chooses("KEY", code6)
	a, _ := b.app("iPhone app")
	d := w.devrexd()
	w.box.set("awake")
	s := a.slowly("POST", "sessions", "text/plain", map[string]string{"name": "x"})
	_ = s.c.CloseWrite()
	if status, said := s.answer(); status != 400 || !strings.Contains(said, `"wrong"`) {
		t.Errorf("%d %s", status, said)
	}
	d.mu.Lock()
	defer d.mu.Unlock()
	if len(d.started) != 0 {
		t.Error("it came to devrexd")
	}
}
