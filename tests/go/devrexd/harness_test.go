// Package devrexd_test runs devrexd whole, over its socket. With DEVREX_REAL=1 it is with the
// real Rex and the three real agents, each talking to a model that does what its message says
// (tests/fakes/model): so it runs in tests/container. Otherwise Rex and Claude Code are the ones
// of tests/fakes, which the same tests hold to the real ones.
package devrexd_test

import (
	"bytes"
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/devrexd"
	"github.com/prabhask5/devbox/tests/fakes/agents"
	"github.com/prabhask5/devbox/tests/fakes/claude"
	"github.com/prabhask5/devbox/tests/fakes/model"
	"github.com/prabhask5/devbox/tests/fakes/rex"
	"github.com/prabhask5/devbox/tests/go/described"
)

var real = os.Getenv("DEVREX_REAL") != ""

func TestMain(m *testing.M) {
	// The test is also the program that runs in a session.
	if len(os.Args) > 1 {
		switch os.Args[1] {
		case "fake-claude":
			os.Exit(claude.Main(os.Args[2:]))
		case "fake-codex":
			os.Exit(agents.Codex(os.Args[2:]))
		case "fake-opencode":
			os.Exit(agents.OpenCode(os.Args[2:]))
		case "session", "hook", "relay", "mcp", "artifact", "doc", "ask", "show", "schedule", "machine", "mac", "check":
			os.Exit(devrexd.Main("test", os.Args[1:]))
		}
		if !strings.HasPrefix(os.Args[1], "-") {
			os.Exit(1) // a command of devbox's that is not devrexd's: there is no devbox here
		}
	}
	os.Exit(m.Run())
}

type harness struct {
	t      *testing.T
	home   string
	http   *http.Client
	model  *model.Model
	d      *devrexd.Daemon
	stop   context.CancelFunc
	done   chan struct{}
	o      devrexd.Options
	mu     sync.Mutex
	events []devapi.Event
}

func command(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command(args[0], args[1:]...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "GIT_CONFIG_GLOBAL=/dev/null", "GIT_AUTHOR_NAME=dev", "GIT_AUTHOR_EMAIL=dev@example.com", "GIT_COMMITTER_NAME=dev", "GIT_COMMITTER_EMAIL=dev@example.com")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("%v: %v\n%s", args, err, out)
	}
	return strings.TrimSpace(string(out))
}

func start(t *testing.T) *harness {
	t.Helper()
	// Not under /tmp: Codex will not work from there.
	base := cmp.Or(os.Getenv("DEVREX_TEST_DIR"), "/var/tmp")
	home, err := os.MkdirTemp(base, "dx")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.RemoveAll(home) })
	h := &harness{t: t, home: home, model: model.Serve()}
	t.Cleanup(h.model.Close)
	h.setUpAgents()
	self, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", filepath.Join(home, ".local/bin")+":"+os.Getenv("PATH"))
	// The commands of devbox's that agents use are devrexd's.
	h.program("devbox", "exec '"+self+"' \"$@\"")
	if !real {
		for _, name := range []string{"claude", "codex", "opencode"} {
			h.program(name, "exec '"+self+"' fake-"+name+" \"$@\"")
		}
	}
	h.repo("app")
	runtime := filepath.Join(home, "run")
	if err := os.MkdirAll(runtime, 0o700); err != nil {
		t.Fatal(err)
	}
	h.rex(runtime)
	h.o = devrexd.Options{
		Home: home, Data: filepath.Join(home, "data"), State: filepath.Join(home, "state"), Runtime: runtime, Code: filepath.Join(home, "code"), Work: filepath.Join(home, "work"),
		Artifacts: filepath.Join(home, "artifacts"), Rex: filepath.Join(runtime, "rex", "server.sock"), Socket: filepath.Join(runtime, "devrexd.sock"), Self: self,
		Run: devrexd.System{Env: []string{"HOME=" + home, "GIT_CONFIG_GLOBAL=" + filepath.Join(home, ".gitconfig")}}, World: devrexd.Shared{}, Version: "test", Quick: 50 * time.Millisecond,
		Env: map[string]string{
			"HOME": home, "IS_SANDBOX": "1", "ANTHROPIC_BASE_URL": h.model.URL, "ANTHROPIC_API_KEY": "FAKEFAKEFAKEFAKEFAKE", "FAKE_KEY": "FAKE",
			"CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_AUTOUPDATER": "1", "NO_PROXY": "127.0.0.1,localhost", "SHELL": "/bin/bash",
			// Rex adds what /etc/environment sets, and a machine of GitHub's sets this one there: OpenCode
			// would read that home's configuration.
			"XDG_CONFIG_HOME": filepath.Join(home, ".config"),
		},
	}
	if testing.Verbose() {
		h.o.Log = slog.New(slog.NewTextHandler(os.Stderr, &slog.HandlerOptions{Level: slog.LevelDebug}))
	}
	h.http = &http.Client{Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		var d net.Dialer
		return d.DialContext(ctx, "unix", h.o.Socket)
	}}}
	h.open()
	t.Cleanup(h.close)
	return h
}

func (h *harness) write(path, text string) {
	h.t.Helper()
	path = filepath.Join(h.home, path)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		h.t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
		h.t.Fatal(err)
	}
}

// program puts a command on the path of everything that runs in the test.
func (h *harness) program(name, text string) {
	h.t.Helper()
	h.write(".local/bin/"+name, "#!/bin/sh\n"+text+"\n")
	if err := os.Chmod(filepath.Join(h.home, ".local/bin", name), 0o700); err != nil {
		h.t.Fatal(err)
	}
}

func (h *harness) setUpAgents() {
	h.write(".gitconfig", "[user]\n\tname = dev\n\temail = dev@example.com\n")
	h.write(".claude.json", `{"theme":"dark","customApiKeyResponses":{"approved":["FAKEFAKEFAKEFAKEFAKE"],"rejected":[]}}`)
	h.write(".codex/config.toml", fmt.Sprintf(`model = "gpt-5.5-codex"
model_provider = "fake"
[model_providers.fake]
name = "fake"
base_url = "%s/v1"
wire_api = "responses"
env_key = "FAKE_KEY"
`, h.model.URL))
	h.write(".config/opencode/opencode.json", fmt.Sprintf(`{"model":"fake/fake","small_model":"fake/fake","provider":{"fake":{"npm":"@ai-sdk/openai-compatible","name":"Fake","options":{"baseURL":"%s/v1","apiKey":"FAKE"},"models":{"fake":{"name":"Fake","attachment":true,"modalities":{"input":["text","image"],"output":["text"]}}}}}}`, h.model.URL))
}

// repo makes a repository with a commit on GitHub's side and here.
func (h *harness) repo(name string) {
	dir, far := filepath.Join(h.home, "code", name), filepath.Join(h.home, "github", name+".git")
	h.write("code/"+name+"/README.md", "# "+name+"\n")
	command(h.t, h.home, "git", "init", "-q", "--bare", "-b", "main", far)
	command(h.t, dir, "git", "init", "-q", "-b", "main")
	command(h.t, dir, "git", "add", ".")
	command(h.t, dir, "git", "commit", "-qm", "First")
	command(h.t, dir, "git", "remote", "add", "origin", far)
	command(h.t, dir, "git", "push", "-q", "-u", "origin", "main")
	command(h.t, dir, "git", "remote", "set-head", "origin", "main")
}

func (h *harness) rex(runtime string) {
	// Nothing of whoever runs the tests reaches the agents.
	env := []string{"PATH=" + os.Getenv("PATH"), "HOME=" + h.home, "XDG_RUNTIME_DIR=" + runtime, "SHELL=/bin/bash", "LANG=C.UTF-8", "USER=dev"}
	for _, name := range []string{"HTTPS_PROXY", "NODE_EXTRA_CA_CERTS", "SSL_CERT_FILE"} { // the way out, where there is one
		if v := os.Getenv(name); v != "" {
			env = append(env, name+"="+v, "NO_PROXY=127.0.0.1,localhost")
		}
	}
	socket := filepath.Join(runtime, "rex", "server.sock")
	if !real {
		s, err := rex.Serve(socket, env)
		if err != nil {
			h.t.Fatal(err)
		}
		h.t.Cleanup(s.Close)
		return
	}
	cmd := exec.Command("rex", "server", "run")
	cmd.Dir, cmd.Env = h.home, env
	cmd.SysProcAttr = &syscall.SysProcAttr{Pdeathsig: syscall.SIGKILL}
	if err := cmd.Start(); err != nil {
		h.t.Fatal(err)
	}
	h.t.Cleanup(func() { _ = cmd.Process.Kill(); _ = cmd.Wait() })
	h.until("Rex to start", 10*time.Second, func() bool { _, err := os.Stat(socket); return err == nil })
}

func (h *harness) open() {
	ctx, stop := context.WithCancel(context.Background())
	d, err := devrexd.New(ctx, h.o)
	if err != nil {
		h.t.Fatal(err)
	}
	_ = os.Remove(h.o.Socket)
	l, err := net.Listen("unix", h.o.Socket)
	if err != nil {
		h.t.Fatal(err)
	}
	h.d, h.stop, h.done = d, stop, make(chan struct{})
	go func() { _ = d.Serve(ctx, l); d.Close(); close(h.done) }()
	go h.listen(ctx)
}

func (h *harness) close() {
	// Nothing of a session outlives its test.
	var all []devapi.Session
	if h.call(http.MethodGet, "sessions", nil, &all) == nil {
		for _, s := range all {
			_ = h.call(http.MethodDelete, "sessions/"+s.ID, nil, nil)
		}
	}
	h.stop()
	<-h.done
	h.http.CloseIdleConnections()
}

func (h *harness) listen(ctx context.Context) {
	c, _, err := websocket.Dial(ctx, "ws://devrexd/events", &websocket.DialOptions{HTTPClient: h.http})
	if err != nil {
		return
	}
	c.SetReadLimit(1 << 24)
	for {
		_, data, err := c.Read(ctx)
		if err != nil {
			return
		}
		var e devapi.Event
		_ = json.Unmarshal(data, &e)
		h.mu.Lock()
		h.events = append(h.events, e)
		h.mu.Unlock()
	}
}

func (h *harness) until(what string, most time.Duration, f func() bool) {
	h.t.Helper()
	for end := time.Now().Add(most); time.Now().Before(end); time.Sleep(30 * time.Millisecond) {
		if f() {
			return
		}
	}
	h.t.Fatalf("timed out waiting for: %s", what)
}

// inside is what only devbox's own programs ask for.
var inside = regexp.MustCompile(`^(artifact|schedule|gateway|ready|mac)\b`)

func (h *harness) call(method, path string, v, into any) error {
	h.t.Helper()
	var in io.Reader = http.NoBody
	if v != nil {
		data, _ := json.Marshal(v)
		in = bytes.NewReader(data)
	}
	req, _ := http.NewRequest(method, "http://devrexd/"+path, in)
	resp, err := h.http.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	data, _ := io.ReadAll(resp.Body)
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("%s %s: %s %s", method, path, resp.Status, data)
	}
	if !inside.MatchString(path) {
		if err := described.Check(method, path, data); err != nil {
			h.t.Error(err)
		}
	}
	if into != nil {
		return json.Unmarshal(data, into)
	}
	return nil
}

func (h *harness) must(method, path string, v, into any) {
	h.t.Helper()
	if err := h.call(method, path, v, into); err != nil {
		h.t.Fatal(err)
	}
}

func (h *harness) begin(s devapi.Start) string {
	h.t.Helper()
	var made struct {
		ID string `json:"id"`
	}
	h.must(http.MethodPost, "sessions", s, &made)
	return made.ID
}

func (h *harness) session(id string) devapi.Session {
	h.t.Helper()
	var s devapi.Session
	h.must(http.MethodGet, "sessions/"+id, nil, &s)
	return s
}

func (h *harness) stands(id, state string) devapi.Session {
	h.t.Helper()
	var s devapi.Session
	end := time.Now().Add(60 * time.Second)
	for time.Now().Before(end) {
		if s = h.session(id); s.State == state {
			return s
		}
		time.Sleep(30 * time.Millisecond)
	}
	h.t.Fatalf("the session is %s (%s), not %s\n%s\n%s", s.State, s.Status, state, h.chat(id), h.screen(id))
	return s
}

// look is a chat as a page has it now, from its own connection.
type look struct {
	devapi.Chat
}

func (l look) String() string {
	var b strings.Builder
	for _, it := range l.Items {
		data, _ := json.Marshal(it)
		b.Write(data)
		b.WriteByte('\n')
	}
	return b.String()
}

func (h *harness) chat(id string) look {
	h.t.Helper()
	ctx, done := context.WithTimeout(context.Background(), 10*time.Second)
	defer done()
	c, _, err := websocket.Dial(ctx, "ws://devrexd/sessions/"+id+"/chat", &websocket.DialOptions{HTTPClient: h.http})
	if err != nil {
		h.t.Fatal(err)
	}
	defer c.CloseNow()
	c.SetReadLimit(1 << 24)
	_, data, err := c.Read(ctx)
	if err != nil {
		h.t.Fatal(err)
	}
	var m struct {
		Chat devapi.Chat `json:"chat"`
	}
	if err := json.Unmarshal(data, &m); err != nil {
		h.t.Fatal(err)
	}
	return look{m.Chat}
}

// screen is what stands on a session's terminal.
func (h *harness) screen(id string) string {
	ctx, done := context.WithTimeout(context.Background(), 5*time.Second)
	defer done()
	c, _, err := websocket.Dial(ctx, "ws://devrexd/sessions/"+id+"/terminal?cols=120&rows=36", &websocket.DialOptions{HTTPClient: h.http})
	if err != nil {
		return err.Error()
	}
	defer c.CloseNow()
	c.SetReadLimit(1 << 24)
	_, data, err := c.Read(ctx)
	if err != nil {
		return err.Error()
	}
	return string(data)
}
