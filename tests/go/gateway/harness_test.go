package gateway_test

import (
	"bufio"
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"golang.org/x/crypto/argon2"

	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/internal/sys"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
	"github.com/prabhask5/devbox/tests/fakes/sshd"
	"github.com/prabhask5/devbox/tests/fakes/vmcmd"
	"github.com/prabhask5/devbox/tests/fakes/wsecho"
)

// vmUser is the user of the VM, the only name SSH lets in.
const vmUser = "dev"

const (
	codeHost  = "code.example.com"
	wakePass  = "FAKE-password"
	cookieKey = "FAKE-cookie-secret"
)

// cheapHash is an argon2id hash of the wake password with parameters small enough that tests
// can log in many times; the gateway verifies with whatever parameters the hash names.
var cheapHash = func() string {
	salt := []byte("FAKEsaltFAKEsalt")
	hash := argon2.IDKey([]byte(wakePass), salt, 1, 64, 1, 32)
	return fmt.Sprintf("$argon2id$v=19$m=64,t=1,p=1$%s$%s", base64.RawStdEncoding.EncodeToString(salt), base64.RawStdEncoding.EncodeToString(hash))
}()

// fakeVM stands in for what runs inside the VM: code-server and sshd. Its services
// answer only while the fake Incus says the instance is running, and only when switched on.
type fakeVM struct {
	t     testing.TB
	incus *incusfake.Server

	code *httptest.Server
	sshd *sshd.Server // a real SSH server; with Up off its port accepts and sends no banner

	codeUp atomic.Bool
	// codePassword is what code-server's login takes. Without the session it gives, a page is
	// redirected to that login and anything else gets 401; its login page, static files and
	// health are served to anybody. A new password ends the sessions of the one before.
	codePassword atomic.Pointer[string]

	mu          sync.Mutex
	requests    []string // "METHOD host path" of every proxied request seen by a service
	commands    []string // what the gateway ran in the VM over SSH
	codeHandler http.Handler
}

// People read the gateway's times in the host's zone, never UTC: the tests
// run in a zone of their own, so that a time printed in UTC shows.
func init() { time.Local = time.FixedZone("EST", -5*60*60) }

func (vm *fakeVM) running() bool {
	status, _ := vm.incus.Instance("devbox")
	return status == "Running"
}

// guard refuses connections unless the VM is running and the service is up, like a port
// nothing listens on.
func (vm *fakeVM) guard(up *atomic.Bool, name string, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !vm.running() || !up.Load() {
			if conn, _, err := http.NewResponseController(w).Hijack(); err == nil {
				conn.Close()
			}
			return
		}
		vm.mu.Lock()
		vm.requests = append(vm.requests, r.Method+" "+name+" "+r.URL.Path)
		vm.mu.Unlock()
		next.ServeHTTP(w, r)
	})
}

func (vm *fakeVM) seen(request string) int {
	vm.mu.Lock()
	defer vm.mu.Unlock()
	count := 0
	for _, r := range vm.requests {
		if r == request {
			count++
		}
	}
	return count
}

func newFakeVM(t testing.TB, incus *incusfake.Server) *fakeVM {
	vm := &fakeVM{t: t, incus: incus}
	vm.codeUp.Store(true)
	vm.setCodePassword(vmcmd.EditorPassword)

	code := http.NewServeMux()
	code.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) { fmt.Fprint(w, `{"status":"alive"}`) })
	code.HandleFunc("GET /{$}", func(w http.ResponseWriter, _ *http.Request) { fmt.Fprint(w, "<html>code-server</html>") })
	// A page like code-server's workbench, with a head the gateway adds its script to.
	code.HandleFunc("GET /workbench", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		fmt.Fprint(w, "<!doctype html><html><head><title>code-server</title></head><body>workbench</body></html>")
	})
	code.HandleFunc("/headers", func(w http.ResponseWriter, r *http.Request) {
		headers := map[string][]string{"Host": {r.Host}}
		for name, values := range r.Header {
			headers[name] = values
		}
		_ = json.NewEncoder(w).Encode(headers)
	})
	code.HandleFunc("POST /upload", func(w http.ResponseWriter, r *http.Request) {
		n, _ := io.Copy(io.Discard, r.Body)
		fmt.Fprintf(w, "received %d", n)
	})
	code.HandleFunc("GET /cookies", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Add("Set-Cookie", "a=1; Path=/")
		w.Header().Add("Set-Cookie", "b=2; Path=/")
		w.Header().Add("X-Custom", "one")
		w.Header().Add("X-Custom", "two")
		w.WriteHeader(http.StatusTeapot)
	})
	code.HandleFunc("GET /stream", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/event-stream")
		for i := range 3 {
			fmt.Fprintf(w, "data: %d\n\n", i)
			_ = http.NewResponseController(w).Flush()
			select {
			case <-time.After(150 * time.Millisecond):
			case <-r.Context().Done():
				return
			}
		}
	})
	// A stream that never ends by itself.
	code.HandleFunc("GET /forever", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/event-stream")
		fmt.Fprint(w, "data: open\n\n")
		_ = http.NewResponseController(w).Flush()
		<-r.Context().Done()
	})
	code.HandleFunc("GET /slow", func(w http.ResponseWriter, _ *http.Request) {
		time.Sleep(300 * time.Millisecond)
		fmt.Fprint(w, "slow answer")
	})
	code.HandleFunc("GET /ws", wsecho.ServeEcho)
	// code-server's service worker, which browsers fetch again by themselves.
	code.HandleFunc("GET /_static/out/browser/serviceWorker.js", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/javascript")
		fmt.Fprint(w, "self.addEventListener('fetch', () => {})")
	})
	code.HandleFunc("/__devbox/health", func(w http.ResponseWriter, _ *http.Request) { fmt.Fprint(w, "the upstream must never see this") })
	vm.codeHandler = code
	code.HandleFunc("POST /login", func(w http.ResponseWriter, r *http.Request) {
		if r.PostFormValue("password") != *vm.codePassword.Load() {
			fmt.Fprint(w, "<html>code-server's login: Incorrect password</html>")
			return
		}
		w.Header().Set("Set-Cookie", "code-server-session="+codeSession(r.PostFormValue("password"))+"; Path=/; HttpOnly; SameSite=Lax")
		w.Header().Set("Location", "./")
		w.WriteHeader(http.StatusFound)
	})
	// An app of the user's behind the editor's port forwarding, with a login of its own.
	code.HandleFunc("GET /proxy/3000/", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Location", "/proxy/3000/login")
		w.WriteHeader(http.StatusFound)
	})
	code.HandleFunc("GET /login", func(w http.ResponseWriter, _ *http.Request) { fmt.Fprint(w, "<html>code-server's login</html>") })
	loggedIn := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !publicOfCodeServer(r.URL.Path) {
			if c, err := r.Cookie("code-server-session"); err != nil || c.Value != codeSession(*vm.codePassword.Load()) {
				if r.Method == http.MethodGet && r.Header.Get("Upgrade") == "" {
					http.Redirect(w, r, "./login?to="+url.QueryEscape(r.URL.Path), http.StatusFound)
					return
				}
				http.Error(w, "Unauthorized", http.StatusUnauthorized)
				return
			}
		}
		code.ServeHTTP(w, r)
	})
	vm.code = httptest.NewServer(vm.guard(&vm.codeUp, "code", loggedIn))

	vm.sshd = sshd.Start(t, vmUser)
	vm.sshd.SetRunning(vm.running)
	vm.standIns(t)
	t.Cleanup(func() {
		vm.code.CloseClientConnections()
		vm.code.Close()
	})
	return vm
}

// setCodePassword gives code-server another password, as a VM made again does.
func (vm *fakeVM) setCodePassword(password string) { vm.codePassword.Store(&password) }

// standIns installs what the gateway runs in the VM (tests/fakes/vmcmd).
func (vm *fakeVM) standIns(t testing.TB) {
	if err := vmcmd.Install(vm.sshd, vm.ran); err != nil {
		t.Fatal(err)
	}
}

// ran records a command the gateway ran in the VM.
func (vm *fakeVM) ran(command string) {
	vm.mu.Lock()
	defer vm.mu.Unlock()
	vm.commands = append(vm.commands, command)
}

// Commands returns what the gateway ran in the VM so far.
func (vm *fakeVM) Commands() []string {
	vm.mu.Lock()
	defer vm.mu.Unlock()
	return append([]string{}, vm.commands...)
}

func readContract(t testing.TB, name string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(vmcmd.Contracts(), name))
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func port(t testing.TB, address string) string {
	t.Helper()
	_, p, err := net.SplitHostPort(strings.TrimPrefix(address, "http://"))
	if err != nil {
		t.Fatal(err)
	}
	return p
}

// harness is a gateway under test with everything around it faked.
type harness struct {
	t     testing.TB
	incus *incusfake.Server
	vm    *fakeVM
	gw    *gateway.Gateway
	clock *sys.FakeClock // nil when the gateway runs on the real clock
	disks *sys.FakeDisks // the host's /proc, /sys and disks, as far as a test put them there
	// vmDevbox is vm.devbox of the gateway's config: the host release's devbox for the VM.
	vmDevbox string
	sshFrom  string
	// vmForgetsGateway leaves the gateway's key out of the VM, as before `devbox up` put it there.
	vmForgetsGateway bool
	resolve          func(context.Context, string) ([]string, error)

	configDir, stateDir string
	base                string // http://127.0.0.1:<port>
	sshAddr             string
	stop                context.CancelFunc
	stopped             chan error
	devrexd             *http.ServeMux // what devrexd in the VM answers, when DevRex has an address
	devrexdAt           string
	self                string // the gateway's own program
	logs                *syncBuffer
}

type setup struct {
	vmStatus   string
	stateful   bool
	config     string // extra TOML appended to gateway.toml
	fakeClock  bool
	configured bool
	timings    func(*gateway.Timings)
	history    string // content of history.json before the gateway starts
	unsigned   string // keys-unsigned.json, as an earlier run of the gateway left it
	codeDown   bool   // code-server does not answer until the test says so
	ntfy       string // content of ntfy.toml; "" for none
	vmDevbox   string // vm.devbox of gateway.toml; "" for none
	resolve    func(context.Context, string) ([]string, error)
	sshFrom    string // the address every SSH connection comes from, as the gateway sees it
	dev        bool
	self       string // DevRex has an address (dev.json)
}

type option func(*setup)

// sshFrom has every SSH connection come from addr, a device elsewhere, not this host.
func sshFrom(addr string) option { return func(s *setup) { s.sshFrom = addr } }

// fromListener is a listener whose connections come from another address.
type fromListener struct {
	net.Listener
	from net.Addr
}

type fromConn struct {
	net.Conn
	from net.Addr
}

func (c fromConn) RemoteAddr() net.Addr { return c.from }

func (l fromListener) Accept() (net.Conn, error) {
	conn, err := l.Listener.Accept()
	if err != nil {
		return nil, err
	}
	return fromConn{conn, l.from}, nil
}

func stoppedVM(stateful bool) option {
	return func(s *setup) { s.vmStatus, s.stateful = "Stopped", stateful }
}
func withConfig(toml string) option  { return func(s *setup) { s.config += toml + "\n" } }
func withCodeDown() option           { return func(s *setup) { s.codeDown = true } }
func withFakeClock() option          { return func(s *setup) { s.fakeClock = true } }
func unconfigured() option           { return func(s *setup) { s.configured = false } }
func withHistory(json string) option { return func(s *setup) { s.history = json } }

// withUnsigned starts the gateway with this keys-unsigned.json in its state, as a gateway that
// was restarted finds it.
func withUnsigned(json string) option             { return func(s *setup) { s.unsigned = json } }
func withTimings(f func(*gateway.Timings)) option { return func(s *setup) { s.timings = f } }
func withNtfyFile(toml string) option             { return func(s *setup) { s.ntfy = toml } }
func withVMDevbox(path string) option             { return func(s *setup) { s.vmDevbox = path } }

// withHouse has the SSH host's name, devbox.example.com, resolve to addrs: the house's own.
func withHouse(addrs ...string) option {
	return func(s *setup) {
		s.resolve = func(_ context.Context, host string) ([]string, error) {
			if host != "devbox.example.com" {
				return nil, errors.New("no such host")
			}
			return addrs, nil
		}
	}
}

func testTimings() gateway.Timings {
	t := gateway.DefaultTimings()
	t.Poll = 25 * time.Millisecond
	t.ConfigPoll = 15 * time.Millisecond
	t.Probe = 5 * time.Millisecond
	t.ProbeTimeout = 500 * time.Millisecond
	t.CodeTimeout = 400 * time.Millisecond
	t.StopTimeout = time.Second
	t.IncusWait = 5 * time.Second
	t.Shutdown = 2 * time.Second
	t.Minute = 40 * time.Millisecond
	t.EventsPing = 30 * time.Millisecond
	t.RexTimeout = 400 * time.Millisecond
	t.BusyPoll = 0 // every poll
	t.PoolPoll = 0 // every poll
	t.Warn = 0     // no warning before an idle sleep: the tests of the lifecycle turn it on
	return t
}

// syncBuffer collects the gateway's log.
type syncBuffer struct {
	mu   sync.Mutex
	buf  bytes.Buffer
	hold atomic.Pointer[logHold]
}

// logHold stops the gateway where it writes a line that contains text, until released.
type logHold struct {
	text     string
	reached  chan struct{}
	released chan struct{}
}

// holdAt makes the next log line that contains text wait: reached is closed when the gateway
// is there, and it goes on when release is called.
func (b *syncBuffer) holdAt(text string) (reached <-chan struct{}, release func()) {
	hold := &logHold{text: text, reached: make(chan struct{}), released: make(chan struct{})}
	b.hold.Store(hold)
	return hold.reached, sync.OnceFunc(func() { close(hold.released) })
}

// wait holds the gateway where it logs a line whose message contains the hold's text.
func (b *syncBuffer) wait(message string) {
	if hold := b.hold.Load(); hold != nil && strings.Contains(message, hold.text) && b.hold.CompareAndSwap(hold, nil) {
		close(hold.reached)
		<-hold.released
	}
}

// holdingHandler waits at a held line before the text handler takes its lock, so that a held
// line stops only the goroutine that logs it, as a slow line would not stop the others either.
type holdingHandler struct {
	slog.Handler
	logs *syncBuffer
}

func (h holdingHandler) Handle(ctx context.Context, r slog.Record) error {
	h.logs.wait(r.Message)
	return h.Handler.Handle(ctx, r)
}

func (h holdingHandler) WithAttrs(attrs []slog.Attr) slog.Handler {
	return holdingHandler{h.Handler.WithAttrs(attrs), h.logs}
}

func (h holdingHandler) WithGroup(name string) slog.Handler {
	return holdingHandler{h.Handler.WithGroup(name), h.logs}
}

func (b *syncBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *syncBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

// start runs a gateway against a fake Incus and a fake VM. By default the VM is running and
// the gateway is configured.
func start(t testing.TB, options ...option) *harness {
	t.Helper()
	s := setup{vmStatus: "Running", configured: true}
	for _, option := range options {
		option(&s)
	}
	h := &harness{t: t, incus: incusfake.StartT(t), configDir: t.TempDir(), stateDir: t.TempDir(), logs: &syncBuffer{}, disks: sys.NewFakeDisks()}
	h.incus.SetInstance("devbox", s.vmStatus, s.stateful)
	h.vm = newFakeVM(t, h.incus)
	h.vm.codeUp.Store(!s.codeDown)
	h.vmDevbox = s.vmDevbox
	h.self = s.self
	h.sshFrom = s.sshFrom
	h.resolve = s.resolve
	if h.resolve == nil {
		// Nothing the tests look up is on the internet.
		h.resolve = func(context.Context, string) ([]string, error) { return nil, errors.New("no network in tests") }
	}
	// What `devbox up` writes for the SSH server: the SSH host's public name.
	h.writeFile(filepath.Join(h.configDir, "ssh-host.json"), `{"v":1,"host":"devbox.example.com"}`+"\n", 0o644)
	if s.dev {
		writeDev(h)
		h.serveDevrexd()
	}
	if s.configured {
		h.writeConfig(s.config)
		h.writeSecrets(cheapHash, 0o600)
	}
	if s.ntfy != "" {
		h.writeFile(filepath.Join(h.configDir, "ntfy.toml"), s.ntfy, 0o600)
	}
	if s.unsigned != "" {
		if err := os.MkdirAll(filepath.Join(h.stateDir, "ssh"), 0o700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(h.stateDir, "ssh", "keys-unsigned.json"), []byte(s.unsigned), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	if s.history != "" {
		if err := os.WriteFile(filepath.Join(h.stateDir, "history.json"), []byte(s.history), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	timings := testTimings()
	if s.timings != nil {
		s.timings(&timings)
	}
	clock := sys.SystemClock()
	if s.fakeClock {
		h.clock = sys.NewFakeClock(time.Date(2026, 3, 4, 5, 6, 7, 0, time.UTC))
		clock = h.clock
	}
	h.run(clock, timings)
	t.Cleanup(h.shutdown)
	return h
}

func (h *harness) run(clock sys.Clock, timings gateway.Timings) {
	h.t.Helper()
	httpListener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		h.t.Fatal(err)
	}
	sshListener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		h.t.Fatal(err)
	}
	h.base, h.sshAddr = "http://"+httpListener.Addr().String(), sshListener.Addr().String()
	if h.sshFrom != "" {
		sshListener = fromListener{sshListener, &net.TCPAddr{IP: net.ParseIP(h.sshFrom), Port: 50123}}
	}
	// What `devbox up` does before the gateway starts: the VM lets the gateway's own key in.
	// The gateway asks the VM whether it is busy on its first poll.
	if !h.vmForgetsGateway {
		if err := h.vm.sshd.AuthorizeGateway(filepath.Join(h.stateDir, "ssh")); err != nil {
			h.t.Fatal(err)
		}
	}
	h.gw = gateway.New(gateway.Options{
		ConfigDir: h.configDir, StateDir: h.stateDir, IncusSocket: h.incus.Socket(), Version: "test-commit",
		HTTP: httpListener, SSH: sshListener, FS: sys.OS(), Disks: h.disks, Clock: clock, Timings: timings, Self: h.self, Devrexd: h.devrexdAt,
		Log: slog.New(holdingHandler{slog.NewTextHandler(h.logs, nil), h.logs}), Resolve: h.resolve,
	})
	ctx, cancel := context.WithCancel(context.Background())
	h.stop, h.stopped = cancel, make(chan error, 1)
	go func() { h.stopped <- h.gw.Run(ctx) }()
	// The public half of the upstream key is the last file the gateway makes, so with it there
	// the SSH server's files are all there.
	eventually(h.t, "the gateway's SSH keys", func() bool {
		_, err := os.Stat(filepath.Join(h.stateDir, "ssh", "upstream_ed25519_key.pub"))
		return err == nil
	})
}

// shutdown stops the gateway and waits for Run to return.
func (h *harness) shutdown() {
	h.t.Helper()
	if h.stop == nil {
		return
	}
	h.stop()
	h.stop = nil
	select {
	case err := <-h.stopped:
		if err != nil {
			h.t.Errorf("gateway.Run: %v", err)
		}
	case <-time.After(10 * time.Second):
		h.t.Error("the gateway did not stop")
	}
}

func (h *harness) writeConfig(extra string) {
	h.t.Helper()
	config := fmt.Sprintf(`version = 1
user = %q
[vm]
address = "127.0.0.1"
code_port = %s
ssh_port = %s
ssh_host_key = %q
%s[http]
host = "code.example.com"
%s%s%s`, vmUser, port(h.t, h.vm.code.URL), port(h.t, h.vm.sshd.Addr()), h.vm.sshd.HostKey(), vmDevboxLine(h.vmDevbox), sshDefaults(extra), sleepDefaults(extra), extra)
	h.writeFile(filepath.Join(h.configDir, "gateway.toml"), config, 0o644)
}

// vmDevboxLine is the vm.devbox line of a test's config, if it has one.
func vmDevboxLine(path string) string {
	if path == "" {
		return ""
	}
	return fmt.Sprintf("devbox = %q\n", path)
}

// sshDefaults is the [ssh] table of a test's config, unless the test writes its own.
func sshDefaults(extra string) string {
	if strings.Contains(extra, "[ssh]") {
		return ""
	}
	return "[ssh]\nwake_timeout = \"3s\"\n"
}

// sleepDefaults is the [sleep] table of a test's config, unless the test writes its own: the
// times the tests were written for (the defaults are 5m and 10m).
func sleepDefaults(extra string) string {
	if strings.Contains(extra, "[sleep]") {
		return ""
	}
	return "[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\n"
}

func (h *harness) writeSecrets(hash string, mode os.FileMode) {
	h.t.Helper()
	secrets := fmt.Sprintf("version = 1\nwake_password_hash = '%s'\ncookie_secret = %q\n", hash, cookieKey)
	h.writeFile(filepath.Join(h.configDir, "secrets.toml"), secrets, mode)
}

// writeFile replaces a file the way an editor or `devbox up` does: write aside, then rename.
func (h *harness) writeFile(path, content string, mode os.FileMode) {
	h.t.Helper()
	tmp := path + ".new"
	if err := os.WriteFile(tmp, []byte(content), mode); err != nil {
		h.t.Fatal(err)
	}
	if err := os.Chmod(tmp, mode); err != nil {
		h.t.Fatal(err)
	}
	if err := os.Rename(tmp, path); err != nil {
		h.t.Fatal(err)
	}
}

// response is what a request through the gateway came back with.
type response struct {
	code   int
	header http.Header
	body   string
}

func (r response) json(t testing.TB, into any) {
	t.Helper()
	if err := json.Unmarshal([]byte(r.body), into); err != nil {
		t.Fatalf("not JSON: %v: %s", err, r.body)
	}
}

// boot returns the data the gateway injected into a boot screen.
func (r response) boot(t testing.TB) map[string]any {
	t.Helper()
	_, rest, found := strings.Cut(r.body, `<script id="devbox-boot" type="application/json">`)
	if !found || !strings.HasPrefix(r.body, "<!doctype html>") || r.header.Get("Content-Type") != "text/html; charset=utf-8" {
		t.Fatalf("not a boot screen (HTTP %d, %s): %.300s", r.code, r.header.Get("Content-Type"), r.body)
	}
	data, _, _ := strings.Cut(rest, "</script>")
	var boot map[string]any
	if err := json.Unmarshal([]byte(data), &boot); err != nil {
		t.Fatal(err)
	}
	return boot
}

type requestOption func(*http.Request)

func page(r *http.Request) { r.Header.Set("Accept", "text/html,application/xhtml+xml") }
func cookie(value string) requestOption {
	return func(r *http.Request) { r.Header.Add("Cookie", value) }
}
func header(name, value string) requestOption {
	return func(r *http.Request) { r.Header.Set(name, value) }
}

// in signs a request in to the gateway, as a browser that gave the wake password.
func (h *harness) in(r *http.Request) { r.Header.Add("Cookie", h.cookie()) }

// cookie is a wake cookie that holds for a day, by the gateway's clock.
func (h *harness) cookie() string { return signedCookie(h.t, h.now().Add(24*time.Hour)) }

func jsonBody(r *http.Request) { r.Header.Set("Content-Type", "application/json") }

var client = &http.Client{
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	Transport:     &http.Transport{DisableCompression: true, MaxIdleConnsPerHost: 200},
}

// do sends one request to the gateway as if Traefik had routed host to it.
func (h *harness) do(method, host, path, body string, options ...requestOption) response {
	h.t.Helper()
	req, err := http.NewRequest(method, h.base+path, strings.NewReader(body))
	if err != nil {
		h.t.Fatal(err)
	}
	req.Host = host
	for _, option := range options {
		option(req)
	}
	resp, err := client.Do(req)
	if err != nil {
		h.t.Fatalf("%s %s%s: %v", method, host, path, err)
	}
	defer resp.Body.Close()
	data, _ := io.ReadAll(resp.Body)
	return response{resp.StatusCode, resp.Header, string(data)}
}

func (h *harness) get(host, path string, options ...requestOption) response {
	h.t.Helper()
	return h.do(http.MethodGet, host, path, "", options...)
}

// login signs in with the wake password and returns the wake cookie as a Cookie header value.
func (h *harness) login() string {
	h.t.Helper()
	resp := h.do(http.MethodPost, codeHost, "/__devbox/login", `{"password": "`+wakePass+`"}`, jsonBody)
	if resp.code != http.StatusAccepted {
		h.t.Fatalf("login: HTTP %d: %s", resp.code, resp.body)
	}
	return cookieFrom(h.t, resp, "devbox_wake")
}

func cookieFrom(t testing.TB, resp response, name string) string {
	t.Helper()
	for _, c := range (&http.Response{Header: resp.header}).Cookies() {
		if c.Name == name {
			return name + "=" + c.Value
		}
	}
	t.Fatalf("no %s cookie in %v", name, resp.header)
	return ""
}

func (h *harness) status() gateway.Status {
	h.t.Helper()
	var status gateway.Status
	h.get(codeHost, "/__devbox/status").json(h.t, &status)
	return status
}

func (h *harness) health() gateway.Health {
	h.t.Helper()
	var health gateway.Health
	h.get(codeHost, "/__devbox/health").json(h.t, &health)
	return health
}

// eventually waits until condition holds, failing the test after a few seconds.
func eventually(t testing.TB, what string, condition func() bool) {
	t.Helper()
	deadline := time.Now().Add(8 * time.Second)
	for !condition() {
		if time.Now().After(deadline) {
			t.Fatalf("timed out waiting for: %s", what)
		}
		time.Sleep(3 * time.Millisecond)
	}
}

// never checks that condition stays false for long enough for several polls to pass.
func never(t testing.TB, what string, condition func() bool) {
	t.Helper()
	deadline := time.Now().Add(200 * time.Millisecond)
	for time.Now().Before(deadline) {
		if condition() {
			t.Fatalf("must not happen: %s", what)
		}
		time.Sleep(3 * time.Millisecond)
	}
}

// awake waits until the gateway has noticed the running VM and its services.
func (h *harness) awake() {
	h.t.Helper()
	eventually(h.t, "the gateway to see the running VM", func() bool {
		status := h.status()
		return status.VM == gateway.VMRunning && status.Idle != nil
	})
}

// wakeDone waits for the wake in progress to end and returns it.
func (h *harness) wakeDone() gateway.Wake {
	h.t.Helper()
	var wake gateway.Wake
	eventually(h.t, "the wake to end", func() bool {
		status := h.status()
		if status.Wake == nil || status.Phase != gateway.PhaseIdle {
			return false
		}
		wake = *status.Wake
		return wake.Done || wake.Error != nil
	})
	return wake
}

// socket is a WebSocket client connection through the gateway.
type socket struct {
	conn   net.Conn
	reader *bufio.Reader
	header http.Header
}

// dialWS opens a WebSocket to host through the gateway. It returns the HTTP status when the
// gateway refuses the upgrade. headers are more header lines, like "Cookie: devbox_wake=…".
func (h *harness) dialWS(host, path string, headers ...string) (*socket, int) {
	h.t.Helper()
	conn, err := net.Dial("tcp", strings.TrimPrefix(h.base, "http://"))
	if err != nil {
		h.t.Fatal(err)
	}
	handshake := wsecho.Handshake(host, path)
	if len(headers) > 0 {
		handshake = strings.TrimSuffix(handshake, "\r\n") + strings.Join(headers, "\r\n") + "\r\n\r\n"
	}
	fmt.Fprint(conn, handshake)
	reader := bufio.NewReader(conn)
	resp, err := http.ReadResponse(reader, nil)
	if err != nil {
		h.t.Fatal(err)
	}
	if resp.StatusCode != http.StatusSwitchingProtocols {
		conn.Close()
		return nil, resp.StatusCode
	}
	h.t.Cleanup(func() { conn.Close() })
	return &socket{conn, reader, resp.Header}, resp.StatusCode
}

func (s *socket) send(t testing.TB, text string) {
	t.Helper()
	if err := wsecho.WriteFrame(s.conn, wsecho.Text, []byte(text), true); err != nil {
		t.Fatal(err)
	}
}

// receive returns the next frame's opcode and payload; opcode 0 means the connection ended.
func (s *socket) receive() (byte, string) {
	_ = s.conn.SetReadDeadline(time.Now().Add(5 * time.Second))
	opcode, payload, err := wsecho.ReadFrame(s.reader)
	if err != nil {
		return 0, err.Error()
	}
	return opcode, string(payload)
}

func (s *socket) echo(t testing.TB, text string) {
	t.Helper()
	s.send(t, text)
	if opcode, payload := s.receive(); opcode != 0x1 || payload != text {
		t.Fatalf("echo of %d bytes: opcode %d, %d bytes back", len(text), opcode, len(payload))
	}
}

func itoa(n int) string { return strconv.Itoa(n) }

type gatewayTimings = gateway.Timings

// signedCookie returns a wake cookie signed with the test secret, the way the gateway signs
// them: "<expiry in Unix ms>.<base64url HMAC-SHA256 of the expiry>".
func signedCookie(t testing.TB, expiry time.Time) string {
	t.Helper()
	stamp := strconv.FormatInt(expiry.UnixMilli(), 10)
	mac := hmac.New(sha256.New, []byte(cookieKey))
	mac.Write([]byte(stamp))
	return "devbox_wake=" + stamp + "." + base64.RawURLEncoding.EncodeToString(mac.Sum(nil))
}

func sysClock() sys.Clock { return sys.SystemClock() }

// advance moves the fake clock and waits for the gateway to poll Incus at the new time: until
// then its last successful poll looks old.
func (h *harness) advance(d time.Duration) {
	h.t.Helper()
	h.clock.Advance(d)
	eventually(h.t, "a poll at the new time", func() bool {
		for _, problem := range h.health().Problems {
			if strings.HasPrefix(problem, "Incus API unreachable") {
				return false
			}
		}
		return true
	})
}

// now is the gateway's time.
func (h *harness) now() time.Time {
	if h.clock != nil {
		return h.clock.Now()
	}
	return time.Now()
}

// codeSession is code-server's own session cookie in the fake, once logged in with password.
func codeSession(password string) string { return "FAKE-session-of-" + password }

// publicOfCodeServer is what code-server serves to anybody.
func publicOfCodeServer(path string) bool {
	return path == "/login" || path == "/healthz" || strings.HasPrefix(path, "/_static/")
}
