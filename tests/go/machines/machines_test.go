// Package machines_test runs a session's heavy work the whole way: `devbox machine` in a session, the
// real devrexd, and a stand-in for `standards`, which has the machines of GitHub's.
package machines_test

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/tests/fakes/box"
)

func TestMain(m *testing.M) {
	if code, done := box.Program(os.Args[1:]); done {
		os.Exit(code)
	}
	os.Exit(m.Run())
}

// standards answers as the real one does (docs/architecture/outside-programs-as-measured.md): a machine
// for each checkout and system, 3 where there is none, a command's own exit code, and an interrupt
// that ends the command there.
const standards = `echo "$*" >>"$HOME/standards.log"
[ "$1" = machine ] || exit 2
what=$2; shift 2; on=linux
[ "$1" != --mac ] || { on=macos; shift; }
is="$HOME/machine-$on"
case $what in
  start)
    [ ! -e "$HOME/ci-waits" ] || { echo "standards: no machine now: CI waits for a runner. Run it here, or try again later" >&2; exit 3; }
    [ -e "$is" ] || { echo "A machine of GitHub's is asked for ($on)" >&2; echo asked >"$is"; while [ -e "$HOME/slow" ]; do sleep 0.05; done; echo ready >"$is"; echo hired >>"$HOME/hired"; }
    echo "ready: docker 28.0.4" ;;
  run)
    [ -e "$is" ] || { echo "standards: there is no machine" >&2; exit 3; }
    [ "$1" = -- ] && shift
    far=$(mktemp -d); cp -r "$(git rev-parse --show-toplevel)" "$far/w"; cd "$far/w"
    setsid bash -c "$1" 2>&1 & far=$!
    trap 'kill -TERM -$far; echo stopped >>"$HOME/standards.log"; exit 130' INT
    wait $far ;;
  list)
    for on in linux macos; do
      if [ -e "$HOME/machine-$on" ]; then sed "s/asked/waits for GitHub/; s|\$|, 0 at work, https://github.com/dev/atlas/actions/runs/1|; s/^/$on: /" "$HOME/machine-$on"; else echo "$on: none"; fi
    done ;;
  stop) rm -f "$HOME/machine-linux" "$HOME/machine-macos" ;;
esac`

type world struct {
	t    *testing.T
	box  *box.Box
	id   string // of the session
	copy string // its copy of the repository
}

func start(t *testing.T, programs map[string]string) *world {
	t.Helper()
	log := slog.New(slog.DiscardHandler)
	if testing.Verbose() {
		log = slog.New(slog.NewTextHandler(os.Stderr, nil))
	}
	b, err := box.OpenWith(log, programs, "atlas")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(b.Close)
	w := &world{t: t, box: b}
	config := exec.Command("git", "config", "remote.origin.url", "git@github.com:dev/atlas.git")
	config.Dir = filepath.Join(b.Home, "code", "atlas")
	if out, err := config.CombinedOutput(); err != nil {
		t.Fatalf("%v %s", err, out)
	}
	var made struct{ ID string }
	w.ask("POST", "/sessions", map[string]string{"agent": "cc", "repo": "atlas", "text": "say Ready"}, &made)
	w.id = made.ID
	w.until("the session to be idle", func() bool {
		var is struct{ State string }
		w.ask("GET", "/sessions/"+w.id, nil, &is)
		return is.State == devapi.Idle || is.State == devapi.Asking
	})
	dirs, _ := filepath.Glob(filepath.Join(b.Home, "work", "*", "atlas"))
	if len(dirs) != 1 {
		t.Fatalf("its copy: %v", dirs)
	}
	w.copy = dirs[0]
	return w
}

func (w *world) until(what string, is func() bool) {
	w.t.Helper()
	for end := time.Now().Add(20 * time.Second); !is(); time.Sleep(30 * time.Millisecond) {
		if time.Now().After(end) {
			w.t.Fatalf("timed out waiting for %s\n%s", what, w.file("standards.log"))
		}
	}
}

func (w *world) client() *http.Client {
	return &http.Client{Transport: &http.Transport{DisableKeepAlives: true, DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", w.box.Socket)
	}}}
}

func (w *world) ask(method, path string, v, into any) {
	w.t.Helper()
	data, _ := json.Marshal(v)
	req, _ := http.NewRequest(method, "http://devrexd"+path, bytes.NewReader(data))
	resp, err := w.client().Do(req)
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

// machine is what the session's page says of its machine, as somebody who opens it now sees it.
func (w *world) machine() *devapi.Machine {
	w.t.Helper()
	c, _, err := websocket.Dial(w.t.Context(), "ws://devrexd/sessions/"+w.id+"/chat", &websocket.DialOptions{HTTPClient: w.client()})
	if err != nil {
		w.t.Fatal(err)
	}
	defer c.CloseNow()
	c.SetReadLimit(-1)
	_, data, err := c.Read(w.t.Context())
	if err != nil {
		w.t.Fatal(err)
	}
	var first struct{ Chat devapi.Chat }
	if err := json.Unmarshal(data, &first); err != nil {
		w.t.Fatal(err)
	}
	return first.Chat.Machine
}

func (w *world) command(args ...string) *exec.Cmd {
	self, _ := os.Executable()
	cmd := exec.Command(self, append([]string{"machine"}, args...)...)
	cmd.Dir = w.copy
	cmd.Env = append(os.Environ(), "HOME="+w.box.Home, "DEVREX_SESSION="+w.id, "DEVREXD_SOCKET="+w.box.Socket)
	return cmd
}

// run is a command an agent runs in the session.
func (w *world) run(args ...string) (stdout, stderr string, code int) {
	w.t.Helper()
	cmd := w.command(args...)
	var out, bad bytes.Buffer
	cmd.Stdout, cmd.Stderr = &out, &bad
	_ = cmd.Run()
	return out.String(), bad.String(), cmd.ProcessState.ExitCode()
}

func (w *world) file(path string) string {
	data, _ := os.ReadFile(filepath.Join(w.box.Home, path))
	return string(data)
}

func (w *world) put(path string) {
	w.t.Helper()
	if err := os.WriteFile(filepath.Join(w.box.Home, path), nil, 0o600); err != nil {
		w.t.Fatal(err)
	}
}

func TestACommandRunsOnAMachineOfGitHubs(t *testing.T) {
	w := start(t, map[string]string{"standards": standards})
	if err := os.WriteFile(filepath.Join(w.copy, "note.txt"), []byte("not committed\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	w.put("slow")
	type said struct {
		out, bad string
		code     int
	}
	done := make(chan said)
	go func() {
		out, bad, code := w.run("run", "--on", "github", "--", "cat note.txt; exit 3")
		done <- said{out, bad, code}
	}()
	w.until("the page to say that one is coming", func() bool { m := w.machine(); return m != nil && m.State == "starting" && m.System == "Linux" })
	if err := os.Remove(filepath.Join(w.box.Home, "slow")); err != nil {
		t.Fatal(err)
	}
	// Its own 3 is the command's, and no missing machine.
	if got := <-done; got.out != "not committed\n" || got.code != 3 || !strings.HasPrefix(got.bad, "qa: on github: you said so\n") || strings.Contains(got.bad, "on devbox") {
		t.Fatalf("it said %q, and %q, and ended with %d", got.out, got.bad, got.code)
	}
	w.until("the page to say that it is there", func() bool { m := w.machine(); return m != nil && m.State == "up" && m.Since > 0 })
	// The next ones have the same, also two at once.
	other := make(chan string)
	go func() { out, _, _ := w.run("run", "--", "make --version >/dev/null; echo one"); other <- out }()
	if out, _, _ := w.run("run", "--", "cargo build --version; echo two"); !strings.HasSuffix(out, "two\n") {
		t.Errorf("a whole build: %q", out)
	}
	if out := <-other; out != "one\n" {
		t.Errorf("beside it: %q", out)
	}
	if n := strings.Count(w.file("hired"), "hired"); n != 1 {
		t.Errorf("%d machines were hired", n)
	}
	// One that ended by itself is not on the page any more; the next command hires another.
	if err := os.Remove(filepath.Join(w.box.Home, "machine-linux")); err != nil {
		t.Fatal(err)
	}
	w.ask("POST", "/sessions/"+w.id+"/machine", struct{}{}, nil)
	w.until("the page to say that it is gone", func() bool { return w.machine() == nil })
	if out, _, code := w.run("run", "--on", "mac", "--", "echo three"); out != "three\n" || code != 0 {
		t.Errorf("on a Mac: %q %d", out, code)
	}
	w.until("the page to say Mac", func() bool { m := w.machine(); return m != nil && m.System == "macOS" })
	// It goes with its session, before the files by which standards knows it.
	w.ask("DELETE", "/sessions/"+w.id, struct{}{}, nil)
	w.until("the machine to be let go", func() bool { return strings.Contains(w.file("standards.log"), "machine stop") })
	w.until("its files to be gone", func() bool { _, err := os.Stat(w.copy); return os.IsNotExist(err) })
	if _, err := os.Stat(filepath.Join(w.box.Home, "machine-macos")); err == nil {
		t.Error("the machine goes on")
	}
}

func TestWhatIsEndedHereEndsThere(t *testing.T) {
	w := start(t, map[string]string{"standards": standards})
	for _, end := range []syscall.Signal{syscall.SIGTERM, syscall.SIGKILL} {
		_ = os.Remove(filepath.Join(w.box.Home, "standards.log"))
		cmd := w.command("run", "--on", "github", "--", "touch $HOME/began; sleep 60")
		cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
		if err := cmd.Start(); err != nil {
			t.Fatal(err)
		}
		w.until("the command to run there", func() bool { return os.Remove(filepath.Join(w.box.Home, "began")) == nil })
		_ = syscall.Kill(-cmd.Process.Pid, end) // the whole group, as `qa stop` and an agent's time limit do
		_ = cmd.Wait()
		w.until("it to end there", func() bool { return strings.Contains(w.file("standards.log"), "stopped") })
	}
}

func TestWithoutAMachineItRunsOnDevbox(t *testing.T) {
	w := start(t, map[string]string{"standards": standards})
	if out, bad, code := w.run("run", "--", "echo", "it's", "$HOME"); out != "it's $HOME\n" || code != 0 || !strings.HasPrefix(bad, "qa: on devbox: it is small") {
		t.Errorf("a small one: %q %q %d", out, bad, code)
	}
	for command, on := range map[string]string{
		"cargo test --workspace": "github", "standards check": "github", "standards run e2e --on ci": "devbox", "make && gh pr create": "devbox", "standards machine run -- make": "devbox",
	} {
		if out, _, _ := w.run("where", "--", command); out != on+"\n" {
			t.Errorf("%q would go to %q", command, out)
		}
	}
	if out, _, _ := w.run("where", "--on", "devbox", "--", "cargo test"); out != "devbox\n" {
		t.Errorf("one that was told where: %q", out)
	}
	w.put("ci-waits")
	if out, bad, code := w.run("run", "--", "go build ./... 2>/dev/null; echo here"); out != "here\n" || code != 0 || !strings.Contains(bad, "CI waits for a runner") || !strings.Contains(bad, "qa: on devbox after all: ") {
		t.Errorf("while CI waits: %q %q %d", out, bad, code)
	}
	if out, bad, code := w.run("run", "--on", "github", "--", "echo no"); out != "" || code != 3 || !strings.Contains(bad, "there is no machine of GitHub's now") {
		t.Errorf("told to go there: %q %q %d", out, bad, code)
	}
	if _, _, code := w.run("start"); code != 3 {
		t.Errorf("one asked for early: %d", code)
	}

	bare := start(t, nil)
	if _, err := exec.LookPath("standards"); err == nil {
		t.Skip("this computer has standards")
	}
	if out, bad, code := bare.run("run", "--", "go build ./... 2>/dev/null; echo here"); out != "here\n" || code != 0 || !strings.Contains(bad, "`standards`, which has GitHub's machines, is not on this devbox") {
		t.Errorf("without standards: %q %q %d", out, bad, code)
	}
}
