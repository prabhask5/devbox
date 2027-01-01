// Package push stands in for the browser makers' push services: it opens what it is sent as the
// browser does, and checks who says to send it.
package push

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
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
)

// Services are the browser makers' push services, as the gateway reaches them: each device's
// address holds what came, which only the device's own key opens.
type Services struct {
	T testing.TB
	// Sender is DevRex's address, which each message must name.
	Sender string
	// Else answers what is not for a push service; nil is a page.
	Else http.RoundTripper

	mu      sync.Mutex
	devices map[string]*device
	answers []int // what they answer next; then 201
	slow    time.Duration
}

// Answer has them answer the next messages with these; then 201.
func (p *Services) Answer(codes ...int) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.answers = codes
}

// Left is how many of those answers were not given yet.
func (p *Services) Left() int {
	p.mu.Lock()
	defer p.mu.Unlock()
	return len(p.answers)
}

// Slow has the next message take so long to get there.
func (p *Services) Slow(d time.Duration) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.slow = d
}

// Sent says that the slow message is on its way.
func (p *Services) Sent() bool {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.slow == 0
}

type device struct {
	key    *ecdh.PrivateKey
	secret []byte
	server string // the key the gateway gave the browser
	got    []api.Notice
	how    []string
}

// Device is a browser's subscription at an address, made with the key the gateway gave it.
func (p *Services) Device(url, server string) map[string]any {
	key, _ := ecdh.P256().GenerateKey(rand.Reader)
	secret := make([]byte, 16)
	_, _ = rand.Read(secret)
	p.mu.Lock()
	if p.devices == nil {
		p.devices = map[string]*device{}
	}
	p.devices[url] = &device{key: key, secret: secret, server: server}
	p.mu.Unlock()
	enc := base64.RawURLEncoding.EncodeToString
	return map[string]any{"endpoint": url, "expirationTime": nil, "keys": map[string]string{"p256dh": enc(key.PublicKey().Bytes()), "auth": enc(secret)}}
}

// Got is what came to an address: "title | body | path" each.
func (p *Services) Got(url string) []string {
	p.mu.Lock()
	defer p.mu.Unlock()
	var all []string
	d := p.devices[url]
	if d == nil {
		return nil
	}
	for _, n := range d.got {
		all = append(all, n.Title+" | "+n.Body+" | "+n.Path)
	}
	return all
}

// How is what a push service was told of each message at an address: "3600 high <topic>".
func (p *Services) How(url string) []string {
	p.mu.Lock()
	defer p.mu.Unlock()
	if d := p.devices[url]; d != nil {
		return slices.Clone(d.how)
	}
	return nil
}

// RoundTrip is the internet as the gateway reaches it.
func (p *Services) RoundTrip(r *http.Request) (*http.Response, error) {
	switch {
	case p.Else != nil && !strings.Contains(r.URL.Host, "push"):
		return p.Else.RoundTrip(r)
	case strings.HasSuffix(r.URL.Host, ".example.com"):
		return &http.Response{StatusCode: 200, Header: http.Header{"Content-Type": {"text/html"}}, Body: io.NopCloser(strings.NewReader("<h1>Sign in")), Request: r}, nil
	}
	p.mu.Lock()
	if d := p.slow; d > 0 {
		p.slow = 0
		p.mu.Unlock()
		time.Sleep(d)
		p.mu.Lock()
	}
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
	d.signed(p.T, p.Sender, r)
	body, _ := io.ReadAll(r.Body)
	var n api.Notice
	if err := json.Unmarshal(d.open(p.T, body), &n); err != nil {
		p.T.Error(err)
	}
	if len(n.Knows) > 0 || n.Later != nil {
		p.T.Errorf("a device is told of the others: %+v", n)
	}
	d.got = append(d.got, n)
	d.how = append(d.how, r.Header.Get("TTL")+" "+r.Header.Get("Urgency")+" "+r.Header.Get("Topic"))
	return answer(201)
}

// signed checks who says to send: a token for this service, by the key the browser was given.
func (d *device) signed(t testing.TB, sender string, r *http.Request) {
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
	if claims["aud"] != "https://"+r.URL.Host || claims["sub"] != "https://"+sender {
		t.Errorf("claims: %v", claims)
	}
}

// open is what the browser does with a message (RFC 8291, section 3.4).
func (d *device) open(t testing.TB, body []byte) []byte {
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
