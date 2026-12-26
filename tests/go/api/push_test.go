package api_test

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/ecdh"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/hkdf"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"io"
	"math/big"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/api"
)

// pushServices are the browser makers' push services, as the gateway reaches them: each device's
// address holds what came, which only the device's own key opens.
type pushServices struct {
	t       *testing.T
	mu      sync.Mutex
	devices map[string]*pushDevice
	answers []int // what they answer next; then 201
	// The standards dashboard at ci.example.com; elsewhere there is a page.
	far *httptest.Server
}

type pushDevice struct {
	key    *ecdh.PrivateKey
	secret []byte
	server string // the key the gateway gave the browser
	got    []api.Notice
	urgent []string
}

func (p *pushServices) device(url, server string) map[string]any {
	key, _ := ecdh.P256().GenerateKey(rand.Reader)
	secret := make([]byte, 16)
	_, _ = rand.Read(secret)
	p.mu.Lock()
	p.devices[url] = &pushDevice{key: key, secret: secret, server: server}
	p.mu.Unlock()
	enc := base64.RawURLEncoding.EncodeToString
	return map[string]any{"endpoint": url, "expirationTime": nil, "keys": map[string]string{"p256dh": enc(key.PublicKey().Bytes()), "auth": enc(secret)}}
}

func (p *pushServices) got(url string) []string {
	p.mu.Lock()
	defer p.mu.Unlock()
	var all []string
	for _, n := range p.devices[url].got {
		all = append(all, n.Title+" | "+n.Body+" | "+n.Path)
	}
	return all
}

func (p *pushServices) RoundTrip(r *http.Request) (*http.Response, error) {
	switch {
	case r.URL.Host == "ci.example.com":
		out := r.Clone(r.Context())
		out.URL.Host = p.far.Listener.Addr().String()
		return p.far.Client().Transport.RoundTrip(out)
	case strings.HasSuffix(r.URL.Host, ".example.com"):
		return &http.Response{StatusCode: 200, Header: http.Header{"Content-Type": {"text/html"}}, Body: io.NopCloser(strings.NewReader("<h1>Sign in")), Request: r}, nil
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	answer := func(code int) (*http.Response, error) {
		return &http.Response{StatusCode: code, Status: http.StatusText(code), Header: http.Header{}, Body: io.NopCloser(strings.NewReader("")), Request: r}, nil
	}
	d := p.devices[r.URL.String()]
	if d == nil {
		return answer(410)
	}
	if len(p.answers) > 0 {
		code := p.answers[0]
		p.answers = p.answers[1:]
		return answer(code)
	}
	d.signed(p.t, r)
	body, _ := io.ReadAll(r.Body)
	var n api.Notice
	if err := json.Unmarshal(d.open(p.t, body), &n); err != nil {
		p.t.Error(err)
	}
	d.got = append(d.got, n)
	d.urgent = append(d.urgent, r.Header.Get("Urgency"))
	return answer(201)
}

// signed checks who says to send: a token for this service, by the key the browser was given.
func (d *pushDevice) signed(t *testing.T, r *http.Request) {
	auth, ok := strings.CutPrefix(r.Header.Get("Authorization"), "vapid t=")
	token, key, ok2 := strings.Cut(auth, ", k=")
	parts := strings.Split(token, ".")
	if !ok || !ok2 || len(parts) != 3 || key != d.server {
		t.Errorf("signed as %q", auth)
		return
	}
	dec := func(s string) []byte { b, _ := base64.RawURLEncoding.DecodeString(s); return b }
	public, err := ecdsa.ParseUncompressedPublicKey(elliptic.P256(), dec(key))
	if err != nil {
		t.Error(err)
		return
	}
	sum, sig := sha256.Sum256([]byte(parts[0]+"."+parts[1])), dec(parts[2])
	if len(sig) != 64 || !ecdsa.Verify(public, sum[:], new(big.Int).SetBytes(sig[:32]), new(big.Int).SetBytes(sig[32:])) {
		t.Error("the signature is not its key's")
	}
	var claims map[string]any
	_ = json.Unmarshal(dec(parts[1]), &claims)
	if claims["aud"] != "https://"+r.URL.Host || claims["sub"] != "https://"+dev {
		t.Errorf("claims: %v", claims)
	}
}

// open is what the browser does with a message (RFC 8291, section 3.4).
func (d *pushDevice) open(t *testing.T, body []byte) []byte {
	salt, size, n := body[:16], binary.BigEndian.Uint32(body[16:]), int(body[20])
	theirs, err := ecdh.P256().NewPublicKey(body[21 : 21+n])
	if err != nil || len(body) > int(size) {
		t.Fatal(err, len(body))
	}
	shared, _ := d.key.ECDH(theirs)
	ikm, _ := hkdf.Key(sha256.New, shared, d.secret, "WebPush: info\x00"+string(d.key.PublicKey().Bytes())+string(theirs.Bytes()), 32)
	key, _ := hkdf.Key(sha256.New, ikm, salt, "Content-Encoding: aes128gcm\x00", 16)
	nonce, _ := hkdf.Key(sha256.New, ikm, salt, "Content-Encoding: nonce\x00", 12)
	block, _ := aes.NewCipher(key)
	gcm, _ := cipher.NewGCM(block)
	text, err := gcm.Open(nil, nonce, body[21+n:], nil)
	if err != nil || text[len(text)-1] != 2 {
		t.Fatalf("it does not open: %v", err)
	}
	return text[:len(text)-1]
}

const (
	onPhone = "https://web.push.apple.com/QPhone"
	onMac   = "https://web.push.apple.com/QMac"
)

func TestNotificationsReachTheDevicesThatTakeThem(t *testing.T) {
	w := start(t)
	d := w.devrexd()
	w.clock.Advance(time.Until(time.Date(2027, 1, 4, 12, 0, 0, 0, time.UTC))) // noon, so not in quiet hours
	b := w.browser(mac)
	passkey := b.arrive("KEY")
	server := b.want(200, "GET", "push", nil)["key"].(string)
	b.want(200, "PUT", "push", w.services.device(onMac, server))
	for _, url := range []string{"http://web.push.apple.com/x", "https://evil.example.com/x", "https://push.apple.com.evil.example.com/x", "https://web.push.apple.com:8443/x", "https://10.0.0.1/x"} {
		b.want(400, "PUT", "push", w.services.device(url, server))
	}

	// A new sign-in is told to the devices that were there.
	p := w.browser(ios)
	p.use(passkey)
	eventually(t, "the news of the sign-in", func() bool { return len(w.services.got(onMac)) == 1 })
	if got := w.services.got(onMac)[0]; !strings.HasPrefix(got, "New sign-in | iPhone signed in to DevRex.") || !strings.HasSuffix(got, " | /settings") {
		t.Errorf("a new sign-in: %s", got)
	}
	p.want(200, "PUT", "push", w.services.device(onPhone, server))

	// An agent asks: both hear of it. A failure of GitHub's is for the phone.
	w.box.set("awake")
	w.api.PowerChanged()
	d.said <- `{"k":"needs","v":{"id":"s1","title":"Fix the login","text":"Which database?"}}`
	eventually(t, "the question", func() bool { return len(w.services.got(onPhone)) == 1 && len(w.services.got(onMac)) == 2 })
	if got := w.services.got(onPhone)[0]; got != "Fix the login | Which database? | /sessions/s1" {
		t.Errorf("the question: %s", got)
	}
	w.api.Notify(api.Notice{Kind: api.NoticeCI, Title: "main is red", Body: "feed", Path: "/runs/feed/1"})
	eventually(t, "the red main", func() bool { return len(w.services.got(onPhone)) == 2 })

	// Not about what is open on a screen; and again once it is in the background.
	c := p.live("")
	next(t, c)
	look := func(path string) {
		if err := c.Write(t.Context(), websocket.MessageText, []byte(`{"look":"`+path+`"}`)); err != nil {
			t.Fatal(err)
		}
		time.Sleep(50 * time.Millisecond)
	}
	look("/sessions/s1")
	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "Fix the login", Body: "Done", Path: "/sessions/s1"})
	time.Sleep(50 * time.Millisecond)
	if n := len(w.services.got(onPhone)); n != 2 {
		t.Errorf("a notification about what is on the screen: %d", n)
	}
	look("")
	w.api.Notify(api.Notice{Kind: api.NoticeNeeds, Title: "Fix the login", Body: "Done", Path: "/sessions/s1"})
	eventually(t, "it, in the background", func() bool { return len(w.services.got(onPhone)) == 3 })

	// The service stumbles: once more. The address is gone: never again.
	w.services.mu.Lock()
	w.services.answers = []int{503}
	w.services.mu.Unlock()
	w.api.Notify(api.Notice{Kind: api.NoticeCI, Title: "again", Body: "x", Path: "/"})
	eventually(t, "the second try", func() bool { return slices.Contains(w.services.got(onPhone), "again | x | /") })
	w.services.mu.Lock()
	w.services.answers = []int{410}
	w.services.mu.Unlock()
	w.api.Notify(api.Notice{Kind: api.NoticeCI, Title: "gone", Body: "x", Path: "/"})
	time.Sleep(50 * time.Millisecond)
	w.api.Notify(api.Notice{Kind: api.NoticeCI, Title: "after", Body: "x", Path: "/"})
	time.Sleep(50 * time.Millisecond)
	if got := w.services.got(onPhone); len(got) != 4 {
		t.Errorf("after it was gone: %v", got)
	}
}

// In the quiet hours only what needs the user rings; the rest is one summary after them. A kind
// that comes together does so every 30 minutes.
func TestQuietHoursAndTogether(t *testing.T) {
	w := start(t)
	w.clock.Advance(time.Until(time.Date(2027, 1, 4, 23, 0, 0, 0, time.UTC)))
	b := w.browser(ios)
	b.arrive("KEY")
	server := b.want(200, "GET", "push", nil)["key"].(string)
	b.want(200, "PUT", "push", w.services.device(onPhone, server))
	time.Sleep(30 * time.Millisecond)
	tell := func(kind, title, path string) {
		w.api.Notify(api.Notice{Kind: kind, Title: title, Body: "x", Path: path, Tag: path})
	}
	tell(api.NoticeNeeds, "asks", "/sessions/1")
	tell(api.NoticeCI, "main is red", "/runs/app/1")
	tell(api.NoticeCI, "main is red again", "/runs/app/1")
	tell(api.NoticeCI, "nightly failed", "/runs/app/2")
	eventually(t, "the question", func() bool { return len(w.services.got(onPhone)) == 1 })
	time.Sleep(50 * time.Millisecond)
	if got := w.services.got(onPhone); len(got) != 1 {
		t.Fatalf("in the quiet hours: %v", got)
	}
	w.clock.Advance(9 * time.Hour)
	eventually(t, "the summary", func() bool { return len(w.services.got(onPhone)) == 3 })
	got := w.services.got(onPhone)[1:]
	slices.Sort(got)
	// The first sign-in was in the quiet hours too.
	if got[0] != "2 things on GitHub | main is red again\nnightly failed | /pulls" || !strings.HasPrefix(got[1], "New sign-in") {
		t.Errorf("after them: %v", got)
	}
	b.want(200, "PATCH", "settings", map[string]any{"notify": map[string]string{"needs": "batch", "ci": "off", "system": "now"}})
	tell(api.NoticeCI, "nothing", "/runs/app/3")
	tell(api.NoticeNeeds, "one", "/sessions/1")
	w.clock.Advance(20 * time.Minute)
	tell(api.NoticeNeeds, "two", "/sessions/2")
	time.Sleep(50 * time.Millisecond)
	if n := len(w.services.got(onPhone)); n != 3 {
		t.Errorf("before the half hour: %d", n)
	}
	w.clock.Advance(11 * time.Minute)
	eventually(t, "them together", func() bool { return len(w.services.got(onPhone)) == 4 })
	if got := w.services.got(onPhone)[3]; got != "2 sessions need you | one\ntwo | /" {
		t.Errorf("together: %s", got)
	}
}
