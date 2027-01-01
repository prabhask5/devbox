// Package relay stands in for the standards dashboard that an iPhone app was installed from: it gives
// addresses, checks who sends there, opens what was sealed as the phone does, and takes it, refuses it,
// stumbles or says nothing.
package relay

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
	"encoding/json"
	"errors"
	"io"
	"math/big"
	"net/http"
	"strings"
	"sync"
	"testing"
	"time"
)

// Hangs is an answer that never comes.
const Hangs = 0

// Host is where it is.
const Host = "ci.example.org"

// Relay is one, as the gateway reaches it.
type Relay struct {
	T testing.TB
	// Sender is the key of the one server that may send here, as its `instance` says it.
	Sender string

	mu    sync.Mutex
	next  map[string][]int
	slow  time.Duration
	got   []Got
	phone *ecdh.PrivateKey
	auth  []byte
}

// Got is a push it was given.
type Got struct {
	To   string
	Head http.Header
	Size int
	Says map[string]any // what was sealed, or for an activity what stands in `aps`
	At   time.Time
}

// New is a relay, and the phone behind it.
func New(t testing.TB) *Relay {
	key, err := ecdh.P256().GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	r := &Relay{T: t, next: map[string][]int{}, phone: key, auth: make([]byte, 16)}
	_, _ = rand.Read(r.auth)
	return r
}

// Address gives another address.
func (r *Relay) Address() string {
	b := make([]byte, 32)
	_, _ = rand.Read(b)
	return "https://" + Host + "/hooks/apps/push/" + base64.RawURLEncoding.EncodeToString(b)
}

// Keys are what the app made for what comes to it.
func (r *Relay) Keys() map[string]string {
	enc := base64.RawURLEncoding.EncodeToString
	return map[string]string{"p256dh": enc(r.phone.PublicKey().Bytes()), "auth": enc(r.auth)}
}

// Answers has it answer the next pushes to an address with these; then 201. A negative one is a proxy's,
// before the relay.
func (r *Relay) Answers(to string, all ...int) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.next[to] = all
}

// Slow has the next push take so long to get there.
func (r *Relay) Slow(d time.Duration) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.slow = d
}

// Sent says that the slow push is on its way.
func (r *Relay) Sent() bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.slow == 0
}

// Got is what came to an address.
func (r *Relay) Got(to string) (out []Got) {
	r.mu.Lock()
	defer r.mu.Unlock()
	for _, g := range r.got {
		if g.To == to {
			out = append(out, g)
		}
	}
	return out
}

// Says is what came to a phone: "title | body | url" each.
func (r *Relay) Says(to string) (out []string) {
	for _, g := range r.Got(to) {
		title, _ := g.Says["title"].(string)
		body, _ := g.Says["body"].(string)
		url, _ := g.Says["url"].(string)
		out = append(out, title+" | "+body+" | "+url)
	}
	return out
}

// RoundTrip is the way there.
func (r *Relay) RoundTrip(req *http.Request) (*http.Response, error) {
	body, _ := io.ReadAll(req.Body)
	r.mu.Lock()
	late := r.slow
	r.slow = 0
	r.mu.Unlock()
	time.Sleep(late)
	g := Got{To: req.URL.String(), Head: req.Header, Size: len(body), At: time.Now()}
	if req.URL.Host != Host || req.Method != http.MethodPost || req.Header.Get("TTL") == "" {
		r.T.Errorf("it came as %s %s with %v", req.Method, req.URL, req.Header)
	}
	r.signed(req.Header.Get("Authorization"))
	if req.Header.Get("Content-Encoding") == "aes128gcm" {
		g.Says = r.open(body)
	} else {
		var said struct {
			Aps map[string]any `json:"aps"`
		}
		if err := json.Unmarshal(body, &said); err != nil || req.Header.Get("Content-Type") != "application/json" {
			r.T.Errorf("an activity came as %s: %s", req.Header.Get("Content-Type"), body)
		}
		g.Says = said.Aps
	}
	r.mu.Lock()
	r.got = append(r.got, g)
	is := http.StatusCreated
	if next := r.next[g.To]; len(next) > 0 {
		is, r.next[g.To] = next[0], next[1:]
	}
	r.mu.Unlock()
	if is == Hangs {
		<-req.Context().Done()
		return nil, errors.New("it said nothing")
	}
	head := http.Header{"X-Push-Relay": {"1"}}
	if is < 0 {
		is, head = -is, http.Header{}
	}
	return &http.Response{StatusCode: is, Header: head, Body: io.NopCloser(strings.NewReader("")), Request: req}, nil
}

// signed checks who says to send, as RFC 8292 has it.
func (r *Relay) signed(said string) {
	token, key, ok := strings.Cut(strings.TrimPrefix(said, "vapid t="), ", k=")
	parts := strings.Split(token, ".")
	if !ok || len(parts) != 3 || key != r.Sender {
		r.T.Errorf("signed as %q, not by %q", said, r.Sender)
		return
	}
	dec := base64.RawURLEncoding.DecodeString
	raw, _ := dec(key)
	mark, _ := dec(parts[2])
	claims, _ := dec(parts[1])
	public, err := ecdsa.ParseUncompressedPublicKey(elliptic.P256(), raw)
	sum := sha256.Sum256([]byte(parts[0] + "." + parts[1]))
	var is struct {
		Aud string `json:"aud"`
	}
	if err != nil || len(mark) != 64 || !ecdsa.Verify(public, sum[:], new(big.Int).SetBytes(mark[:32]), new(big.Int).SetBytes(mark[32:])) || json.Unmarshal(claims, &is) != nil || is.Aud != "https://"+Host {
		r.T.Errorf("the signature is wrong, or for %q", is.Aud)
	}
}

// open is what the app's notification service does (RFC 8291).
func (r *Relay) open(body []byte) (says map[string]any) {
	if len(body) < 102 || len(body) > 2800 {
		r.T.Errorf("%d bytes are sealed", len(body))
		return nil
	}
	salt, sender, sealed := body[:16], body[21:86], body[86:]
	theirs, err := ecdh.P256().NewPublicKey(sender)
	if err != nil {
		r.T.Error(err)
		return nil
	}
	shared, _ := r.phone.ECDH(theirs)
	ikm, _ := hkdf.Key(sha256.New, shared, r.auth, "WebPush: info\x00"+string(r.phone.PublicKey().Bytes())+string(sender), 32)
	key, _ := hkdf.Key(sha256.New, ikm, salt, "Content-Encoding: aes128gcm\x00", 16)
	nonce, _ := hkdf.Key(sha256.New, ikm, salt, "Content-Encoding: nonce\x00", 12)
	block, _ := aes.NewCipher(key)
	gcm, _ := cipher.NewGCM(block)
	text, err := gcm.Open(nil, nonce, sealed, nil)
	if err != nil || json.Unmarshal(text[:len(text)-1], &says) != nil {
		r.T.Errorf("the phone cannot open it: %v", err)
	}
	return says
}
