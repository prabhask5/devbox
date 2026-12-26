// Command harness runs the devbox stack for end-to-end tests: a fake Incus, the real gateway
// and a fake VM (code-server, sshd), behind a TLS front that plays Traefik. Browser tests reach
// the editor on an HTTPS port and steer the fakes through a small control API.
package main

import (
	"context"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"io/fs"
	"log/slog"
	"math/big"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"os/signal"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"golang.org/x/crypto/argon2"
	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/internal/httpx"
	"github.com/prabhask5/devbox/internal/sys"
	"github.com/prabhask5/devbox/tests/fakes/authenticator"
	"github.com/prabhask5/devbox/tests/fakes/box"
	"github.com/prabhask5/devbox/tests/fakes/ci"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
	"github.com/prabhask5/devbox/tests/fakes/sshd"
	"github.com/prabhask5/devbox/tests/fakes/vmcmd"
	"github.com/prabhask5/devbox/tests/fakes/wsecho"
)

// What the tests know about the stack.
const (
	codeHost     = "code.example.com"
	devHost      = "dev.example.com"
	wakePassword = "FAKE-password"
)

func main() {
	if code, done := box.Program(os.Args[1:]); done {
		os.Exit(code)
	}
	// Below 32768: above it Linux picks the ports of outgoing connections, and one that holds one of
	// these, Playwright's own question whether the harness is ready included, would keep it from starting.
	control := flag.String("control", "127.0.0.1:27100", "address of the control API (plain HTTP)")
	code := flag.String("code", "127.0.0.1:27101", "HTTPS address that is the editor's host")
	dev := flag.String("dev", "127.0.0.1:27102", "HTTPS address that is DevRex's host")
	flag.Parse()
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	err := run(ctx, *control, *code, *dev)
	stop()
	if err != nil {
		fmt.Fprintln(os.Stderr, "harness:", err)
		os.Exit(1)
	}
}

// vm is the fake VM. Its services answer only while the fake Incus says the instance runs.
type vm struct {
	incus *incusfake.Server

	mu     sync.Mutex
	codeUp bool
}

// codeSession is code-server's session cookie in the fake.
const codeSession = "FAKE-code-server-session"

// loggedIn reports whether code-server lets r in. As the real one does, it sends a page without
// its session to its login and answers anything else with 401.
func loggedIn(r *http.Request) bool {
	if r.URL.Path == "/login" || r.URL.Path == "/healthz" || strings.HasPrefix(r.URL.Path, "/_static/") {
		return true
	}
	c, err := r.Cookie("code-server-session")
	return err == nil && c.Value == codeSession
}

func (v *vm) up(service *bool) bool {
	status, _ := v.incus.Instance("devbox")
	v.mu.Lock()
	defer v.mu.Unlock()
	return status == "Running" && *service
}

// refuse drops the connection, like a port nothing listens on.
func refuse(w http.ResponseWriter) {
	if conn, _, err := http.NewResponseController(w).Hijack(); err == nil {
		_ = conn.Close()
	}
}

func (v *vm) codeServer() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) { _, _ = io.WriteString(w, `{"status":"alive"}`) })
	mux.HandleFunc("GET /ws", wsecho.ServeEcho)
	// code-server's service worker, at its path and with its scope (the whole origin), and a
	// page that registers it as code-server's does. Browsers fetch it again by themselves.
	mux.HandleFunc("GET /_static/out/browser/serviceWorker.js", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/javascript")
		w.Header().Set("Service-Worker-Allowed", "/")
		_, _ = io.WriteString(w, "self.addEventListener('install', () => self.skipWaiting());\n"+
			"self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()));\n"+
			"self.addEventListener('fetch', (event) => event.respondWith(fetch(event.request)));\n")
	})
	mux.HandleFunc("GET /with-worker", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		_, _ = io.WriteString(w, `<!doctype html><title>code-server</title><h1>code-server</h1><p id="worker">registering</p>`+
			`<script>navigator.serviceWorker.register("/_static/out/browser/serviceWorker.js", {scope: "/"}).then(() => navigator.serviceWorker.ready).then(() => { document.getElementById("worker").textContent = "ready"; })</script>`)
	})
	// code-server's own login, when it asks for one: the gateway knows the password.
	mux.HandleFunc("GET /login", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		fmt.Fprintf(w, `<!doctype html><title>code-server</title><h1>code-server's login</h1><form method="post"><input type="hidden" name="to" value="%s"><label>Password <input name="password" type="password"></label><button>Submit</button></form>`,
			strings.ReplaceAll(r.URL.Query().Get("to"), `"`, ""))
	})
	mux.HandleFunc("POST /login", func(w http.ResponseWriter, r *http.Request) {
		if r.PostFormValue("password") != vmcmd.EditorPassword {
			_, _ = io.WriteString(w, "Incorrect password")
			return
		}
		http.SetCookie(w, &http.Cookie{Name: "code-server-session", Value: codeSession, Path: "/", HttpOnly: true, Secure: true})
		to := r.FormValue("to")
		if !strings.HasPrefix(to, "/") || strings.HasPrefix(to, "//") {
			to = "/"
		}
		http.Redirect(w, r, to, http.StatusFound)
	})
	// The editor: what is typed goes to code-server over its WebSocket, as in VS Code. Its page
	// has a head, as code-server's has, which is where the gateway adds its script.
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		fmt.Fprintf(w, `<!doctype html><html><head><title>code-server</title></head><h1>code-server</h1><p id="url">%s</p><p id="host">%s</p>`+
			`<label>Editor <textarea id="editor"></textarea></label><p id="socket">connecting</p>`+
			`<script>const socket = new WebSocket((location.protocol === "https:" ? "wss://" : "ws://") + location.host + "/ws");`+
			`socket.onopen = () => { document.getElementById("socket").textContent = "open"; };`+
			`document.getElementById("editor").addEventListener("input", (event) => socket.send(event.target.value));</script>`,
			r.URL.RequestURI(), r.Header.Get("X-Forwarded-Host"))
	})
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !v.up(&v.codeUp) {
			refuse(w)
			return
		}
		if !loggedIn(r) {
			if r.Method == http.MethodGet && r.Header.Get("Upgrade") == "" {
				http.Redirect(w, r, "/login?to="+url.QueryEscape(r.URL.RequestURI()), http.StatusFound)
				return
			}
			http.Error(w, "Unauthorized", http.StatusUnauthorized)
			return
		}
		mux.ServeHTTP(w, r)
	})
}

func listen(address string) (net.Listener, error) {
	return (&net.ListenConfig{}).Listen(context.Background(), "tcp", address)
}

func portOf(listener net.Listener) int {
	return listener.Addr().(*net.TCPAddr).Port
}

// selfSigned returns a certificate for 127.0.0.1 and localhost, valid for a day.
func selfSigned() (tls.Certificate, error) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return tls.Certificate{}, err
	}
	template := &x509.Certificate{
		SerialNumber: big.NewInt(1), Subject: pkix.Name{CommonName: "devbox e2e"},
		NotBefore: time.Now().Add(-time.Hour), NotAfter: time.Now().Add(24 * time.Hour),
		KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
		IPAddresses: []net.IP{net.IPv4(127, 0, 0, 1)}, DNSNames: []string{"localhost"},
	}
	der, err := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	if err != nil {
		return tls.Certificate{}, err
	}
	return tls.Certificate{Certificate: [][]byte{der}, PrivateKey: key}, nil
}

// front plays Traefik for one public host: it terminates TLS and forwards to the gateway with
// the X-Forwarded-* headers set, as if the browser had asked for that host by name. gatewayAddr
// is read per request: a reset starts a new gateway.
func front(gatewayAddr *atomic.Pointer[string], host string) http.Handler {
	return &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.SetURL(&url.URL{Scheme: "http", Host: *gatewayAddr.Load()})
			pr.Out.Host = host
			pr.Out.Header.Set("X-Forwarded-Host", host)
			pr.Out.Header.Set("X-Forwarded-Proto", "https")
			pr.Out.Header.Set("X-Forwarded-For", "203.0.113.10")
			// The browser knows this host by its loopback address; behind a real Traefik its
			// Origin would name the public host.
			if origin, err := url.Parse(pr.In.Header.Get("Origin")); err == nil && origin.Host == pr.In.Host {
				pr.Out.Header.Set("Origin", "https://"+host)
			}
		},
		FlushInterval: -1,
	}
}

func run(ctx context.Context, controlAddr, codeAddr, devAddr string) error {
	dir, err := os.MkdirTemp("", "dbx-e2e-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(dir)
	incus, err := incusfake.Start(filepath.Join(dir, "incus.sock"))
	if err != nil {
		return err
	}
	defer incus.Close()
	machine := &vm{incus: incus}

	codeListener, err := listen("127.0.0.1:0")
	if err != nil {
		return err
	}
	// The VM's sshd, with stand-ins for what the gateway runs in the VM (tests/fakes/vmcmd).
	vmSSH, err := sshd.New("dev", dir)
	if err != nil {
		return err
	}
	defer vmSSH.Close()
	vmSSH.SetRunning(func() bool {
		status, _ := incus.Instance("devbox")
		return status == "Running"
	})
	if err := vmcmd.Install(vmSSH, nil); err != nil {
		return err
	}
	go http.Serve(codeListener, machine.codeServer()) // ends with the process

	salt := []byte("FAKEsaltFAKEsalt")
	hash := fmt.Sprintf("$argon2id$v=19$m=64,t=1,p=1$%s$%s", base64.RawStdEncoding.EncodeToString(salt),
		base64.RawStdEncoding.EncodeToString(argon2.IDKey([]byte(wakePassword), salt, 1, 64, 1, 32)))
	writeConfig := func(idle string) error {
		config := fmt.Sprintf("version = 1\nuser = \"dev\"\n[vm]\naddress = \"127.0.0.1\"\ncode_port = %d\nssh_port = %s\nssh_host_key = %q\n[http]\nhost = %q\n[sleep]\nidle = %q\nmin_up = \"0s\"\n",
			portOf(codeListener), vmSSH.Addr()[strings.LastIndexByte(vmSSH.Addr(), ':')+1:], vmSSH.HostKey(), codeHost, idle)
		tmp := filepath.Join(dir, "etc", "gateway.toml.new")
		if err := os.WriteFile(tmp, []byte(config), 0o644); err != nil {
			return err
		}
		return os.Rename(tmp, filepath.Join(dir, "etc", "gateway.toml"))
	}
	secrets := fmt.Sprintf("version = 1\nwake_password_hash = '%s'\ncookie_secret = \"FAKE-cookie-secret\"\n", hash)
	if err := os.MkdirAll(filepath.Join(dir, "etc"), 0o755); err != nil {
		return err
	}
	if err := writeConfig("15m"); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(dir, "etc", "secrets.toml"), []byte(secrets), 0o600); err != nil {
		return err
	}

	// Production behaviour at a pace tests can wait for.
	timings := gateway.DefaultTimings()
	timings.Poll = 100 * time.Millisecond
	timings.ConfigPoll = 100 * time.Millisecond
	timings.Probe = 50 * time.Millisecond
	timings.ProbeTimeout = time.Second
	timings.CodeTimeout = 3 * time.Second
	timings.SettleFor = 500 * time.Millisecond
	timings.Shutdown = 2 * time.Second
	timings.Minute = 2 * time.Second // what is typed shows as activity within a test
	// An idle sleep's warning takes a minute, which no scenario waits for: there is none unless
	// a test asks for one with its reset (`POST /reset?warn=10s`).
	timings.Warn = 0

	// What is on the internet: the user's standards dashboard, and nothing else.
	answers, err := os.ReadFile(filepath.Join("tests", "fixtures", "dashboard", "answers.json"))
	if err != nil {
		return err
	}
	var web atomic.Pointer[ci.Dashboard]
	webListener, err := listen("127.0.0.1:0")
	if err != nil {
		return err
	}
	go http.Serve(webListener, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { web.Load().ServeHTTP(w, r) })) // ends with the process
	internet := func(r *http.Request) (*http.Response, error) {
		if r.URL.Host != "ci.example.com" {
			return nil, fmt.Errorf("%s is not on this internet", r.URL.Host)
		}
		there := r.Clone(r.Context())
		there.URL.Scheme, there.URL.Host = "http", webListener.Addr().String()
		return http.DefaultTransport.RoundTrip(there)
	}

	// startGateway runs a fresh gateway with empty state and returns how to stop it.
	var gatewayAddr, sshAddr atomic.Pointer[string]
	generation := 0
	var inside *box.Box // the devrexd of the devbox, for the tests that ask for one
	startGateway := func() (stop func(), err error) {
		generation++
		httpListener, err := listen("127.0.0.1:0")
		if err != nil {
			return nil, err
		}
		sshProxy, err := listen("127.0.0.1:0")
		if err != nil {
			return nil, err
		}
		// What `devbox up` does before the gateway starts: the VM lets the gateway's key in.
		state := filepath.Join(dir, "state", strconv.Itoa(generation))
		if err := vmSSH.AuthorizeGateway(filepath.Join(state, "ssh")); err != nil {
			return nil, err
		}
		devrexd := ""
		if inside != nil {
			devrexd = inside.Socket
		}
		gw := gateway.New(gateway.Options{
			Devrexd: devrexd, Web: roundTrip(internet),
			ConfigDir: filepath.Join(dir, "etc"), StateDir: state,
			IncusSocket: incus.Socket(), Version: "e2e", HTTP: httpListener, SSH: sshProxy,
			FS: sys.OS(), Clock: sys.SystemClock(), Timings: timings, Log: slog.New(slog.NewTextHandler(os.Stderr, nil)),
		})
		gatewayCtx, cancel := context.WithCancel(ctx)
		done := make(chan struct{})
		go func() {
			if err := gw.Run(gatewayCtx); err != nil {
				fmt.Fprintln(os.Stderr, "harness: gateway:", err)
			}
			close(done)
		}()
		// What `devbox up` does: let the gateway's key into the VM.
		upstream := filepath.Join(dir, "state", strconv.Itoa(generation), "ssh", "upstream_ed25519_key.pub")
		for deadline := time.Now().Add(10 * time.Second); ; time.Sleep(20 * time.Millisecond) {
			if key, err := os.ReadFile(upstream); err == nil {
				vmSSH.Authorize(string(key))
				break
			}
			if time.Now().After(deadline) {
				cancel()
				<-done
				return nil, fmt.Errorf("the gateway made no SSH key in %s", upstream)
			}
		}
		address, sshAddress := httpListener.Addr().String(), sshProxy.Addr().String()
		gatewayAddr.Store(&address)
		sshAddr.Store(&sshAddress)
		return func() {
			cancel()
			<-done
		}, nil
	}

	// reset puts everything back to "asleep with saved memory, all services fine" behind a
	// gateway that remembers nothing.
	var stopGateway func()
	reset := func(warn time.Duration, withSite, withDevRex bool) error {
		timings.Warn = warn
		if stopGateway != nil {
			stopGateway()
		}
		if inside != nil {
			inside.Close()
			inside = nil
		}
		dashboard, err := ci.New(answers)
		if err != nil {
			return err
		}
		web.Store(dashboard)
		devFile := filepath.Join(dir, "etc", "dev.json")
		if withSite || withDevRex {
			dev := gateway.DevFile{V: 1, Host: devHost}
			if withDevRex {
				dev.Code, dev.Party = codeHost, "example.com"
			}
			file, _ := json.Marshal(dev)
			if err := os.WriteFile(devFile, file, 0o644); err != nil {
				return err
			}
		} else if err := os.Remove(devFile); err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
		if withDevRex {
			if inside, err = box.Open(slog.New(slog.NewTextHandler(os.Stderr, nil)), "atlas", "harbor"); err != nil {
				return err
			}
		}
		if err := writeConfig("15m"); err != nil {
			return err
		}
		_ = incus.Resume()
		for _, failure := range []incusfake.Failure{incusfake.FailStart, incusfake.FailRestore, incusfake.FailStop, incusfake.FailStatefulStop} {
			incus.Fail(failure, "")
		}
		incus.SetDelays(1200*time.Millisecond, 0)
		incus.SetInstance("devbox", "Stopped", true)
		incus.ForgetRequests()
		machine.mu.Lock()
		machine.codeUp = true
		machine.mu.Unlock()
		stopGateway, err = startGateway()
		return err
	}
	if err := reset(0, true, false); err != nil {
		return err
	}

	certificate, err := selfSigned()
	if err != nil {
		return err
	}
	codeListenerTLS, err := listen(codeAddr)
	if err != nil {
		return err
	}
	server := &http.Server{Handler: front(&gatewayAddr, codeHost), ReadHeaderTimeout: time.Minute}
	go server.Serve(tls.NewListener(codeListenerTLS, &tls.Config{Certificates: []tls.Certificate{certificate}, MinVersion: tls.VersionTLS12}))

	devListener, err := listen(devAddr)
	if err != nil {
		return err
	}
	devServer := &http.Server{Handler: front(&gatewayAddr, devHost), ReadHeaderTimeout: time.Minute}
	go devServer.Serve(tls.NewListener(devListener, &tls.Config{Certificates: []tls.Certificate{certificate}, MinVersion: tls.VersionTLS12}))

	control := http.NewServeMux()
	control.HandleFunc("GET /ready", func(w http.ResponseWriter, _ *http.Request) { _, _ = io.WriteString(w, "ok") })
	var resetting sync.Mutex
	// POST /reset[?warn=<duration>][&site=1][&devrex=1]: with the warning an idle sleep gives, that long
	// before it; with DevRex's address, for its demo; with a whole devrexd in the devbox (tests/fakes/box).
	control.HandleFunc("POST /reset", func(w http.ResponseWriter, r *http.Request) {
		resetting.Lock()
		defer resetting.Unlock()
		warn, _ := time.ParseDuration(r.URL.Query().Get("warn"))
		if err := reset(warn, r.URL.Query().Get("site") != "", r.URL.Query().Get("devrex") != ""); err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		_, _ = io.WriteString(w, "ok")
	})
	// POST /set?incus=down|up&code=down|up&start=fail|ok&startMs=<n>&idle=<duration>
	control.HandleFunc("POST /set", func(w http.ResponseWriter, r *http.Request) {
		query := r.URL.Query()
		machine.mu.Lock()
		if value := query.Get("code"); value != "" {
			machine.codeUp = value == "up"
		}
		machine.mu.Unlock()
		switch query.Get("incus") {
		case "down":
			incus.Pause()
		case "up":
			_ = incus.Resume()
		}
		switch query.Get("start") {
		case "fail":
			incus.Fail(incusfake.FailStart, "Failed to start device \"eth0\"")
		case "ok":
			incus.Fail(incusfake.FailStart, "")
		}
		if idle := query.Get("idle"); idle != "" {
			if err := writeConfig(idle); err != nil {
				http.Error(w, err.Error(), http.StatusInternalServerError)
				return
			}
		}
		if ms, err := strconv.Atoi(query.Get("startMs")); err == nil {
			incus.SetDelays(time.Duration(ms)*time.Millisecond, 0)
		}
		_, _ = io.WriteString(w, "ok")
	})
	// POST /link: what `devbox passkey` writes for the gateway. It answers with the link's path.
	control.HandleFunc("POST /link", func(w http.ResponseWriter, _ *http.Request) {
		link, err := makeLink(filepath.Join(dir, "etc", "passkey.json"), "http://"+*gatewayAddr.Load())
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		_, _ = io.WriteString(w, "/link/"+link)
	})
	// POST /let-in?page=<url>: the owner of the standards dashboard opens the page a pairing leads to.
	control.HandleFunc("POST /let-in", func(_ http.ResponseWriter, r *http.Request) {
		if page, err := http.NewRequestWithContext(r.Context(), http.MethodGet, r.URL.Query().Get("page"), nil); err == nil {
			if answer, err := internet(page); err == nil {
				_ = answer.Body.Close()
			}
		}
	})
	// POST /session: a browser that signed in with the passkey, as the cookie it has. The passkey is
	// made with a link of `devbox passkey` by a stand-in for the system's.
	control.HandleFunc("POST /session", func(w http.ResponseWriter, _ *http.Request) {
		cookie, err := signIn(filepath.Join(dir, "etc", "passkey.json"), "http://"+*gatewayAddr.Load())
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		_, _ = io.WriteString(w, cookie)
	})
	// POST /pair?token=<t>&name=<n>: what `devbox pair` writes for the gateway, a link
	// that works for ten minutes. GET /pair-received: what the gateway kept of the key it got.
	control.HandleFunc("POST /pair", func(w http.ResponseWriter, r *http.Request) {
		sum := sha256.Sum256([]byte(r.URL.Query().Get("token")))
		request, _ := json.Marshal(map[string]any{
			"v": 1, "tokenSha256": hex.EncodeToString(sum[:]), "name": r.URL.Query().Get("name"),
			"expires": time.Now().Add(10 * time.Minute).UnixMilli(),
		})
		if err := os.WriteFile(filepath.Join(dir, "etc", "pair.json"), request, 0o644); err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		_, _ = io.WriteString(w, "ok")
	})
	control.HandleFunc("GET /pair-received", func(w http.ResponseWriter, _ *http.Request) {
		resetting.Lock()
		defer resetting.Unlock()
		data, err := os.ReadFile(filepath.Join(dir, "state", strconv.Itoa(generation), "pair-received.json"))
		if err != nil {
			http.Error(w, err.Error(), http.StatusNotFound)
			return
		}
		_, _ = w.Write(data)
	})
	// POST /ssh-wake: a paired device logs in over the gateway's SSH to a terminal, is told the
	// devbox is asleep, and presses Enter: that wakes the VM. It answers at once; the login waits
	// for the wake.
	control.HandleFunc("POST /ssh-wake", func(w http.ResponseWriter, _ *http.Request) {
		public, private, err := ed25519.GenerateKey(rand.Reader)
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		signer, _ := ssh.NewSignerFromKey(private)
		line, _ := ssh.NewPublicKey(public)
		keys := strings.TrimSpace(string(ssh.MarshalAuthorizedKey(line))) + " phone\n"
		if err := os.WriteFile(filepath.Join(dir, "etc", "authorized_keys"), []byte(keys), 0o644); err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		go func() {
			config := &ssh.ClientConfig{User: "dev", Auth: []ssh.AuthMethod{ssh.PublicKeys(signer)}, HostKeyCallback: ssh.InsecureIgnoreHostKey(), Timeout: 10 * time.Second}
			for deadline := time.Now().Add(10 * time.Second); time.Now().Before(deadline); time.Sleep(50 * time.Millisecond) {
				client, err := ssh.Dial("tcp", *sshAddr.Load(), config)
				if err != nil {
					continue // the key is read within a poll
				}
				if session, err := client.NewSession(); err == nil {
					pressEnter(session)
				}
				_ = client.Close()
				return
			}
		}()
		_, _ = io.WriteString(w, "ok")
	})
	// GET /owner-status: /__devbox/status as the user sees it, with a wake cookie the harness
	// signs; a page's own cookies are left alone.
	control.HandleFunc("GET /owner-status", func(w http.ResponseWriter, _ *http.Request) {
		request, _ := http.NewRequest(http.MethodGet, "http://"+*gatewayAddr.Load()+"/__devbox/status", nil)
		request.Host = codeHost
		request.AddCookie(&http.Cookie{Name: "devbox_wake", Value: httpx.Sign("FAKE-cookie-secret", time.Now().Add(time.Hour), "")})
		answer, err := http.DefaultClient.Do(request)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		defer answer.Body.Close()
		w.Header().Set("Content-Type", "application/json")
		_, _ = io.Copy(w, answer.Body)
	})
	control.HandleFunc("GET /incus", func(w http.ResponseWriter, _ *http.Request) {
		status, stateful := incus.Instance("devbox")
		_ = json.NewEncoder(w).Encode(map[string]any{"status": status, "stateful": stateful, "stateChanges": incus.StateChanges()})
	})
	controlListener, err := listen(controlAddr)
	if err != nil {
		return err
	}
	controlServer := &http.Server{Handler: control, ReadHeaderTimeout: time.Minute}
	go controlServer.Serve(controlListener)
	fmt.Fprintf(os.Stderr, "harness: control http://%s, code https://%s\n", controlAddr, codeAddr)

	<-ctx.Done()
	_ = controlServer.Close()
	resetting.Lock()
	stopGateway()
	if inside != nil {
		inside.Close()
	}
	return nil
}

// api asks DevRex's API as a page of its own does.
func api(base, method, path string, body any, cookies ...*http.Cookie) (*http.Response, error) {
	data, _ := json.Marshal(body)
	r, err := http.NewRequest(method, base+"/api/v1/"+path, strings.NewReader(string(data)))
	if err != nil {
		return nil, err
	}
	r.Host = devHost
	r.Header.Set("Origin", "https://"+devHost)
	r.Header.Set("Content-Type", "application/json")
	r.Header.Set("User-Agent", "Mozilla/5.0 (Macintosh) Version/26.0 Safari/605.1.15")
	for _, c := range cookies {
		r.AddCookie(c)
	}
	return http.DefaultClient.Do(r)
}

// makeLink writes a one-time link for the gateway, and returns its key once the gateway has it.
func makeLink(file, base string) (string, error) {
	link := make([]byte, 24)
	_, _ = rand.Read(link)
	text := hex.EncodeToString(link)
	sum := sha256.Sum256([]byte(text))
	data, _ := json.Marshal(gateway.PasskeyLink{V: 1, Hash: hex.EncodeToString(sum[:]), Until: time.Now().Add(10 * time.Minute).UnixMilli()})
	if err := os.WriteFile(file, data, 0o644); err != nil {
		return "", err
	}
	for end := time.Now().Add(5 * time.Second); time.Now().Before(end); time.Sleep(20 * time.Millisecond) {
		answer, err := api(base, http.MethodGet, "auth/link/"+text, nil)
		if err != nil {
			return "", err
		}
		body, _ := io.ReadAll(answer.Body)
		_ = answer.Body.Close()
		if strings.Contains(string(body), `"new"`) {
			return text, nil
		}
	}
	return "", errors.New("the gateway did not take the link")
}

// signIn makes a passkey and returns the cookie of who is in.
func signIn(file, base string) (string, error) {
	link, err := makeLink(file, base)
	if err != nil {
		return "", err
	}
	opened, err := api(base, http.MethodPost, "auth/link/"+link, struct{}{})
	if err != nil {
		return "", err
	}
	_ = opened.Body.Close()
	asked, err := api(base, http.MethodGet, "auth/passkey", nil)
	if err != nil {
		return "", err
	}
	defer asked.Body.Close()
	var ask struct{ Challenge string }
	if err := json.NewDecoder(asked.Body).Decode(&ask); err != nil {
		return "", err
	}
	made := authenticator.New(authenticator.ES256, "example.com", "https://"+devHost).Create(ask.Challenge)
	made["challenge"] = ask.Challenge
	done, err := api(base, http.MethodPut, "auth/passkey", made, opened.Cookies()...)
	if err != nil {
		return "", err
	}
	_ = done.Body.Close()
	for _, c := range done.Cookies() {
		if c.Name == "devbox_in" {
			return c.Value, nil
		}
	}
	return "", fmt.Errorf("signing in answered %s", done.Status)
}

type roundTrip func(*http.Request) (*http.Response, error)

func (f roundTrip) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

// pressEnter runs a command in a terminal, and presses Enter once the gateway says the devbox is
// asleep, as its owner does to wake it.
func pressEnter(session *ssh.Session) {
	stdout, _ := session.StdoutPipe()
	stdin, _ := session.StdinPipe()
	if session.RequestPty("xterm-256color", 24, 80, ssh.TerminalModes{}) != nil || session.Start("true") != nil {
		return
	}
	seen := make([]byte, 0, 256)
	buf := make([]byte, 256)
	for !strings.Contains(string(seen), "Press Enter") {
		n, err := stdout.Read(buf)
		if err != nil {
			return
		}
		seen = append(seen, buf[:n]...)
	}
	_, _ = io.WriteString(stdin, "\r")
	go func() { _, _ = io.Copy(io.Discard, stdout) }()
	_ = session.Wait()
}
