// Package machines_test runs a session's heavy work the whole way: `devbox machine run` in a
// session, the real devrexd, the gateway's API, a stand-in for GitHub that starts the real
// devbox-machine, which proves itself, takes the files and runs the command.
package machines_test

import (
	"bytes"
	"context"
	"crypto"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"io"
	"log/slog"
	"math/big"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/machine"
	"github.com/prabhask5/devbox/internal/store"
	"github.com/prabhask5/devbox/internal/sys"
	"github.com/prabhask5/devbox/tests/fakes/box"
	"github.com/prabhask5/devbox/tests/go/repo"
)

func TestMain(m *testing.M) {
	if code, done := box.Program(os.Args[1:]); done {
		os.Exit(code)
	}
	os.Exit(m.Run())
}

// inside is the devbox as the gateway has it: awake, with devrexd at a socket.
type inside struct{ socket atomic.Pointer[string] }

func (i *inside) Power() devapi.Power     { return devapi.Power{State: "awake"} }
func (i *inside) Log() []devapi.PowerNote { return nil }
func (i *inside) Wake(string)             {}
func (i *inside) Sleep(string) error      { return nil }
func (i *inside) Stay(string)             {}
func (i *inside) Active(string)           {}
func (i *inside) Dial(ctx context.Context) (net.Conn, error) {
	return (&net.Dialer{}).DialContext(ctx, "unix", *i.socket.Load())
}

// github signs words for the runs it starts, and has the keys for whoever checks them.
type github struct {
	key *rsa.PrivateKey
	// what the next run says it is
	mu         sync.Mutex
	repository string
}

func (g *github) word(audience string) string {
	part := func(v any) string { data, _ := json.Marshal(v); return base64.RawURLEncoding.EncodeToString(data) }
	g.mu.Lock()
	defer g.mu.Unlock()
	body := part(map[string]string{"alg": "RS256", "kid": "k1"}) + "." + part(map[string]any{
		"iss": machine.Issuer, "aud": audience, "exp": time.Now().Add(5 * time.Minute).Unix(), "nbf": time.Now().Unix(), "repository": g.repository, "event_name": "workflow_dispatch", "run_id": "1",
	})
	sum := sha256.Sum256([]byte(body))
	signed, _ := rsa.SignPKCS1v15(rand.Reader, g.key, crypto.SHA256, sum[:])
	return body + "." + base64.RawURLEncoding.EncodeToString(signed)
}

func (g *github) RoundTrip(r *http.Request) (*http.Response, error) {
	w := httptest.NewRecorder()
	_ = json.NewEncoder(w).Encode(map[string]any{"keys": []map[string]string{{
		"kid": "k1", "kty": "RSA", "n": base64.RawURLEncoding.EncodeToString(g.key.N.Bytes()), "e": base64.RawURLEncoding.EncodeToString(big.NewInt(int64(g.key.E)).Bytes()),
	}}})
	resp := w.Result()
	resp.Request = r
	return resp, nil
}

type world struct {
	t      *testing.T
	github *github
	api    *api.API
	box    *box.Box
	id     string // of the session
	copy   string // its copy of the repository
}

// far is what GitHub's CLI does in the devbox.
const gh = `echo "$*" >>"$HOME/gh.log"
case "$*" in
  "api repos/dev/atlas/contents/"*) [ ! -e "$HOME/no-workflow" ] ;;
  "repo view dev/atlas"*) echo "true main" ;;
  "workflow run session.yml --repo dev/atlas --ref main"*)
    for a; do case $a in machine=*) id=${a#*=} ;; address=*) at=${a#*=} ;; esac; done
    dir=$(mktemp -d) && git clone -q "$HOME/github/atlas.git" "$dir/w" && cd "$dir/w" || exit 1
    . "$HOME/runner.env"
    nohup "$MACHINE" "$at" "$id" >>"$HOME/machine.log" 2>&1 & ;;
  *) exit 1 ;;
esac`

func start(t *testing.T) *world {
	t.Helper()
	key, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatal(err)
	}
	w := &world{t: t, github: &github{key: key, repository: "dev/atlas"}}
	program := filepath.Join(t.TempDir(), "devbox-machine")
	build := exec.Command("go", "build", "-o", program, "./cmd/devbox-machine")
	build.Dir = repo.Root(t)
	if out, err := build.CombinedOutput(); err != nil {
		t.Fatalf("%v\n%s", err, out)
	}

	log := slog.New(slog.DiscardHandler)
	if testing.Verbose() {
		log = slog.New(slog.NewTextHandler(os.Stderr, nil))
	}
	db, err := store.Open(t.Context(), filepath.Join(t.TempDir(), "gateway.db"), api.Schema)
	if err != nil {
		t.Fatal(err)
	}
	b, err := box.OpenWith(log, map[string]string{"gh": gh}, "atlas")
	if err != nil {
		t.Fatal(err)
	}
	w.box = b
	in := &inside{}
	in.socket.Store(&b.Socket)
	timings := api.DefaultTimings()
	timings.Again, timings.Longest = 10*time.Millisecond, 50*time.Millisecond
	w.api, err = api.New(t.Context(), api.Options{DB: db, Clock: sys.SystemClock(), Log: log, Devbox: in, Version: "2.0.0", Timings: timings, Web: w.github})
	if err != nil {
		t.Fatal(err)
	}
	w.api.SetUp(&api.Setup{Party: "example.com", Places: []api.Place{{Host: "dev.example.com"}}})
	ctx, stop := context.WithCancel(context.Background())
	over := make(chan struct{})
	go func() { w.api.Run(ctx); close(over) }()
	t.Cleanup(func() {
		b.Close()
		stop()
		<-over
		_ = db.Close()
	})

	// The internet, as the runner has it: one proxy, behind which dev.example.com is the gateway.
	cert, ca := certificate(t)
	web := httptest.NewUnstartedServer(w.api)
	web.TLS = &tls.Config{Certificates: []tls.Certificate{cert}}
	web.StartTLS()
	t.Cleanup(web.Close)
	proxy := httptest.NewServer(http.HandlerFunc(func(rw http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodConnect || r.Host != "dev.example.com:443" {
			http.Error(rw, "no", http.StatusForbidden)
			return
		}
		far, err := net.Dial("tcp", web.Listener.Addr().String())
		if err != nil {
			return
		}
		near, _, err := http.NewResponseController(rw).Hijack()
		if err != nil {
			return
		}
		_, _ = io.WriteString(near, "HTTP/1.1 200 OK\r\n\r\n")
		machine.Splice(near, far)
	}))
	t.Cleanup(proxy.Close)
	words := httptest.NewServer(http.HandlerFunc(func(rw http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer FAKE-run" {
			http.Error(rw, "no", http.StatusForbidden)
			return
		}
		_ = json.NewEncoder(rw).Encode(map[string]string{"value": w.github.word(r.URL.Query().Get("audience"))})
	}))
	t.Cleanup(words.Close)
	env := "export HTTPS_PROXY=" + proxy.URL + " NO_PROXY=127.0.0.1 SSL_CERT_FILE=" + ca + " ACTIONS_ID_TOKEN_REQUEST_URL='" + words.URL + "/?a=1' ACTIONS_ID_TOKEN_REQUEST_TOKEN=FAKE-run MACHINE=" + program + "\n"
	if err := os.WriteFile(filepath.Join(b.Home, "runner.env"), []byte(env), 0o600); err != nil {
		t.Fatal(err)
	}
	config := exec.Command("git", "config", "remote.origin.url", "git@github.com:dev/atlas.git")
	config.Dir = filepath.Join(b.Home, "code", "atlas")
	if out, err := config.CombinedOutput(); err != nil {
		t.Fatalf("%v %s", err, out)
	}

	var made struct{ ID string }
	w.ask("POST", "/sessions", map[string]string{"agent": "cc", "repo": "atlas", "text": "say Ready"}, &made)
	w.id = made.ID
	for end := time.Now().Add(20 * time.Second); ; time.Sleep(50 * time.Millisecond) {
		var is struct{ State string }
		if w.ask("GET", "/sessions/"+w.id, nil, &is); is.State == devapi.Idle || is.State == devapi.Asking {
			break
		}
		if time.Now().After(end) {
			t.Fatalf("the session is %q", is.State)
		}
	}
	dirs, _ := filepath.Glob(filepath.Join(b.Home, "work", "*", "atlas"))
	if len(dirs) != 1 {
		dirs, _ = filepath.Glob(filepath.Join(b.Home, "work", "*"))
	}
	if len(dirs) != 1 {
		t.Fatalf("its copy: %v", dirs)
	}
	w.copy = dirs[0]
	return w
}

func certificate(t *testing.T) (tls.Certificate, string) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	about := &x509.Certificate{
		SerialNumber: big.NewInt(1), Subject: pkix.Name{CommonName: "dev.example.com"}, DNSNames: []string{"dev.example.com"}, IsCA: true, BasicConstraintsValid: true,
		NotBefore: time.Now().Add(-time.Hour), NotAfter: time.Now().Add(time.Hour), KeyUsage: x509.KeyUsageDigitalSignature | x509.KeyUsageCertSign, ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}
	der, err := x509.CreateCertificate(rand.Reader, about, about, &key.PublicKey, key)
	if err != nil {
		t.Fatal(err)
	}
	file := filepath.Join(t.TempDir(), "ca.pem")
	if err := os.WriteFile(file, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	return tls.Certificate{Certificate: [][]byte{der}, PrivateKey: key}, file
}

func (w *world) ask(method, path string, v, into any) {
	w.t.Helper()
	c := &http.Client{Transport: &http.Transport{DisableKeepAlives: true, DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", w.box.Socket)
	}}}
	data, _ := json.Marshal(v)
	req, _ := http.NewRequest(method, "http://devrexd"+path, bytes.NewReader(data))
	resp, err := c.Do(req)
	if err != nil {
		w.t.Fatal(err)
	}
	defer resp.Body.Close()
	data, _ = io.ReadAll(resp.Body)
	if resp.StatusCode/100 != 2 {
		w.t.Fatalf("%s %s: %d %s", method, path, resp.StatusCode, data)
	}
	if into != nil {
		_ = json.Unmarshal(data, into)
	}
}

// run is a command an agent runs in the session.
func (w *world) run(args ...string) (stdout, stderr string, code int) {
	w.t.Helper()
	self, _ := os.Executable()
	ctx, stop := context.WithTimeout(w.t.Context(), 60*time.Second)
	defer stop()
	cmd := exec.CommandContext(ctx, self, append([]string{"machine"}, args...)...)
	cmd.Dir = w.copy
	cmd.Env = append(os.Environ(), "HOME="+w.box.Home, "DEVREX_SESSION="+w.id, "DEVREXD_SOCKET="+w.box.Socket)
	var out, bad bytes.Buffer
	cmd.Stdout, cmd.Stderr = &out, &bad
	_ = cmd.Run()
	return out.String(), bad.String(), cmd.ProcessState.ExitCode()
}

func (w *world) file(path string) string {
	data, _ := os.ReadFile(filepath.Join(w.box.Home, path))
	return string(data)
}

func TestACommandRunsOnAMachineOfGitHubs(t *testing.T) {
	w := start(t)
	if err := os.WriteFile(filepath.Join(w.copy, "note.txt"), []byte("not committed\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	out, bad, code := w.run("run", "--on", "github", "--", "cat note.txt; echo made there >made.txt; echo $DEVBOX_MACHINE; env | grep -c ACTIONS_ID; exit 3")
	if out != "not committed\ngithub\n0\n" || code != 3 {
		t.Fatalf("it said %q, and %q, and ended with %d\nthe machine: %s", out, bad, code, w.file("machine.log"))
	}
	if !strings.HasPrefix(bad, "qa: on github: starting a machine") || !strings.Contains(bad, "qa: on github: Linux, ") || !strings.HasSuffix(bad, "qa: it changed made.txt, which are here now\n") {
		t.Errorf("what qa says of it: %q", bad)
	}
	if data, _ := os.ReadFile(filepath.Join(w.copy, "made.txt")); string(data) != "made there\n" {
		t.Errorf("what it made: %q", data)
	}
	// The next one is there at once, on the same machine.
	began := time.Now()
	if out, bad, code := w.run("run", "--on", "github", "--", "ls"); code != 0 || !strings.Contains(out, "made.txt") || time.Since(began) > 5*time.Second {
		t.Errorf("the second: %q %q %d", out, bad, code)
	}
	if n := strings.Count(w.file("gh.log"), "workflow run"); n != 1 {
		t.Errorf("%d machines were started", n)
	}
	// It goes with its session.
	w.ask("DELETE", "/sessions/"+w.id, struct{}{}, nil)
	for end := time.Now().Add(10 * time.Second); !strings.Contains(w.file("machine.log"), "devbox let this machine go"); time.Sleep(50 * time.Millisecond) {
		if time.Now().After(end) {
			t.Fatalf("the machine goes on: %s", w.file("machine.log"))
		}
	}
}

func TestAMachineOfAnotherRepositoryIsNotLetIn(t *testing.T) {
	w := start(t)
	w.github.mu.Lock()
	w.github.repository = "somebody/else"
	w.github.mu.Unlock()
	done := make(chan struct{})
	go func() { defer close(done); w.run("run", "--on", "github", "--", "true") }()
	for end := time.Now().Add(20 * time.Second); !strings.Contains(w.file("machine.log"), "devbox does not know this machine"); time.Sleep(50 * time.Millisecond) {
		if time.Now().After(end) {
			t.Fatalf("it was not turned away: %s", w.file("machine.log"))
		}
	}
	// The command waits for one that is let in; its session's end ends it.
	w.ask("DELETE", "/sessions/"+w.id, struct{}{}, nil)
	<-done
}

func TestWhatIsSmallOrHasNoWorkflowRunsOnDevbox(t *testing.T) {
	w := start(t)
	if out, bad, code := w.run("run", "--", "echo", "it's", "$HOME"); out != "it's $HOME\n" || code != 0 || !strings.HasPrefix(bad, "qa: on devbox: it is small") {
		t.Errorf("a small one: %q %q %d", out, bad, code)
	}
	if out, _, _ := w.run("where", "--", "cargo test --workspace"); out != "github\n" {
		t.Errorf("a whole suite would go to %q", out)
	}
	if out, _, _ := w.run("where", "--on", "devbox", "--", "cargo test"); out != "devbox\n" {
		t.Errorf("one that was told where: %q", out)
	}
	// It is asked again after a while only: another devrexd asks at once.
	if err := os.WriteFile(filepath.Join(w.box.Home, "no-workflow"), nil, 0o600); err != nil {
		t.Fatal(err)
	}
	w2 := start(t)
	if err := os.WriteFile(filepath.Join(w2.box.Home, "no-workflow"), nil, 0o600); err != nil {
		t.Fatal(err)
	}
	if out, bad, code := w2.run("run", "--", "go build ./... || echo here"); out != "here\n" || code != 0 || !strings.Contains(bad, "dev/atlas has no workflow for a session's machine") {
		t.Errorf("without a workflow: %q %q %d", out, bad, code)
	}
	if _, bad, code := w2.run("run", "--on", "github", "--", "true"); code != 125 || !strings.Contains(bad, "has no workflow") {
		t.Errorf("told to go there: %q %d", bad, code)
	}
}
