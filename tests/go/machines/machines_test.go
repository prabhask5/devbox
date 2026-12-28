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
	_ = os.Setenv("GORACE", "atexit_sleep_ms=0") // what the race detector waits at the end of every program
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
    [ ! -e "$HOME/no-minutes" ] || { echo "standards: no machine now: this month's free minutes for private repositories are used up; they begin again on 1 January. Run it here, or try again later" >&2; exit 3; }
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

// machine is what the session's page says of its machine.
func (w *world) machine() *devapi.Machine { return w.chat().Machine }

// chat is the session's page as somebody who opens it now sees it.
func (w *world) chat() devapi.Chat {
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
	return first.Chat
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
	w.until("the page to say that one is coming", func() bool { m := w.machine(); return m != nil && m.State == "waits" && m.System == "Linux" })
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

func TestWhatIsSmallOrCannotGoThereRunsOnDevbox(t *testing.T) {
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

	bare := start(t, nil)
	if _, err := exec.LookPath("standards"); err == nil {
		t.Skip("this computer has standards")
	}
	if out, bad, code := bare.run("run", "--", "go build ./... 2>/dev/null; echo here"); out != "here\n" || code != 0 || !strings.Contains(bad, "`standards`, which has GitHub's machines, is not on this devbox") {
		t.Errorf("without standards: %q %q %d", out, bad, code)
	}
}

// waiting starts a command while GitHub has no machine; what it gives comes on the channel.
type result struct {
	out, bad string
	code     int
}

func (w *world) later(args ...string) chan result {
	done := make(chan result, 1)
	go func() { out, bad, code := w.run(args...); done <- result{out, bad, code} }()
	return done
}

func (w *world) question() *devapi.Ask {
	for _, it := range w.chat().Items {
		if it.K == "ask" {
			return it.Ask
		}
	}
	return nil
}

func (w *world) asked(options ...string) *devapi.Ask {
	w.t.Helper()
	var q *devapi.Ask
	w.until("the question", func() bool { q = w.question(); return q != nil })
	var labels []string
	for _, o := range q.Questions[0].Options {
		labels = append(labels, o.Label)
	}
	if strings.Join(labels, "|") != strings.Join(options, "|") {
		w.t.Errorf("%q is answered with %q", q.Questions[0].Text, labels)
	}
	return q
}

func (w *world) answer(q *devapi.Ask, says string) {
	w.t.Helper()
	w.ask("POST", "/sessions/"+w.id+"/answer", map[string]any{"ask": q.ID, "answers": [][]string{{says}}}, nil)
}

func (w *world) state() string {
	var is struct{ State string }
	w.ask("GET", "/sessions/"+w.id, nil, &is)
	return is.State
}

func (w *world) gone(path string) {
	w.t.Helper()
	if err := os.Remove(filepath.Join(w.box.Home, path)); err != nil {
		w.t.Fatal(err)
	}
}

const (
	build = "go build ./... 2>/dev/null; echo here"
	wait  = "Keep waiting"
	here  = "Run it on devbox"
	skip  = "Skip it, let CI run it"
	mine  = "I'll connect my Mac"
)

func impatient(t *testing.T) {
	t.Helper()
	was := box.Patience
	box.Patience = 1200 * time.Millisecond
	t.Cleanup(func() { box.Patience = was })
}

func TestWithNoMachineFreeItWaitsAndThenAsks(t *testing.T) {
	impatient(t)
	w := start(t, map[string]string{"standards": standards})
	w.put("ci-waits")
	began := time.Now()
	done := w.later("run", "--", build)
	w.until("the page to say that it waits", func() bool { m := w.machine(); return m != nil && m.State == "waits" && !m.Here })
	q := w.asked(wait, here, skip)
	if took := time.Since(began); took < box.Patience {
		t.Errorf("it asked after %s", took)
	}
	if text := q.Questions[0].Text; !strings.HasPrefix(text, "No GitHub machine is free yet. "+build+" has waited 1 s") {
		t.Errorf("it asked %q", text)
	}
	if is := w.state(); is != devapi.Asking {
		t.Errorf("the session is %q", is)
	}
	// Nobody answers: it goes on asking GitHub, and a machine takes the question away.
	w.gone("ci-waits")
	if got := <-done; got.out != "here\n" || got.code != 0 || !strings.Contains(got.bad, "CI waits for a runner") || strings.Contains(got.bad, "on devbox") {
		t.Errorf("once there is one: %+v", got)
	}
	w.until("the question to go", func() bool { return w.question() == nil && w.state() == devapi.Idle })
	if !strings.Contains(w.file("standards.log"), "machine run -- "+build) {
		t.Error("it did not run there")
	}
}

func TestAYesIsForTheSession(t *testing.T) {
	impatient(t)
	w := start(t, map[string]string{"standards": standards})
	w.put("ci-waits")
	done := w.later("run", "--", build)
	w.answer(w.asked(wait, here, skip), here)
	if got := <-done; got.out != "here\n" || got.code != 0 || !strings.Contains(got.bad, "qa: on devbox: your user said so") {
		t.Errorf("sent to devbox: %+v", got)
	}
	// The next one tries GitHub for a shorter time, and asks nobody.
	began := time.Now()
	if got := <-w.later("run", "--", "make -v >/dev/null; echo here"); got.out != "here\n" || got.code != 0 {
		t.Errorf("the next: %+v", got)
	}
	if took := time.Since(began); took < box.Patience*3/10 {
		t.Errorf("GitHub was tried for %s", took)
	}
	if w.question() != nil {
		t.Error("it asked again")
	}
	if _, _, code := w.run("start", "--", "make up"); code != 4 {
		t.Errorf("a stack that is to run here: %d", code)
	}
	// What was meant for GitHub by name never runs here.
	done = w.later("run", "--on", "github", "--", "echo root")
	w.answer(w.asked(wait, skip), skip)
	if got := <-done; got.out != "" || got.code != 3 || !strings.Contains(got.bad, "qa: not run: your user says to skip it") {
		t.Errorf("skipped: %+v", got)
	}
}

func TestOneThatIsToWaitIsNotAskedAboutAgain(t *testing.T) {
	impatient(t)
	w := start(t, map[string]string{"standards": standards})
	w.put("ci-waits")
	// An agent's time limit cuts it off, and the agent starts it again: it is the same wait.
	cut := w.command("run", "--", build)
	if err := cut.Start(); err != nil {
		t.Fatal(err)
	}
	q := w.asked(wait, here, skip)
	_ = cut.Process.Signal(syscall.SIGTERM)
	_ = cut.Wait()
	if code := cut.ProcessState.ExitCode(); code != 128+15 {
		t.Errorf("cut off, it ended with %d", code)
	}
	done := w.later("run", "--", build)
	time.Sleep(box.Patience / 2)
	if now := w.question(); now == nil || now.ID != q.ID {
		t.Fatalf("it asks anew: %+v", now)
	}
	w.answer(q, wait)
	w.until("the page to offer devbox", func() bool { m := w.machine(); return m != nil && m.State == "waits" && m.Here })
	time.Sleep(box.Patience + box.Patience/4)
	if w.question() != nil {
		t.Error("it asked again")
	}
	w.ask("POST", "/sessions/"+w.id+"/wait/here", struct{}{}, nil)
	if got := <-done; got.out != "here\n" || got.code != 0 {
		t.Errorf("sent to devbox after all: %+v", got)
	}
	w.until("the page to say no more of it", func() bool { return w.machine() == nil })
	// One whose agent does not come back is over.
	other := w.command("run", "--on", "github", "--", "echo left")
	if err := other.Start(); err != nil {
		t.Fatal(err)
	}
	w.asked(wait, skip)
	_ = other.Process.Kill()
	_ = other.Wait()
	w.until("its question to go", func() bool { return w.question() == nil })
}

func TestWithNoMinutesLeftItAsksAtOnceAndOnce(t *testing.T) {
	for _, says := range []string{here, skip} {
		t.Run(says, func(t *testing.T) {
			w := start(t, map[string]string{"standards": standards}) // as patient as ever
			w.put("no-minutes")
			for i := range 2 {
				done := w.later("run", "--", build)
				if i == 0 {
					q := w.asked(here, skip)
					if text := q.Questions[0].Text; text != "This month's free GitHub minutes for private repositories are used up, so "+build+" can't run there." {
						t.Errorf("it asked %q", text)
					}
					w.answer(q, says)
				}
				got := <-done
				if says == here && (got.out != "here\n" || got.code != 0) || says == skip && (got.out != "" || got.code != 3) {
					t.Errorf("time %d: %+v", i+1, got)
				}
			}
		})
	}
}

func TestWithNoMacFreeTheUsersOwnDoes(t *testing.T) {
	impatient(t)
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	_, port, _ := net.SplitHostPort(l.Addr().String())
	_ = l.Close()
	was := box.Mac
	box.Mac = port
	defer func() { box.Mac = was }()
	w := start(t, map[string]string{"standards": standards, "mac": `echo "on my Mac: $*"`})
	w.put("ci-waits")
	done := w.later("run", "--on", "mac", "--", "xcodebuild test")
	q := w.asked(wait, skip, mine)
	if text := q.Questions[0].Text; !strings.HasPrefix(text, "No GitHub Mac is free yet.") {
		t.Errorf("it asked %q", text)
	}
	w.answer(q, mine)
	if l, err = net.Listen("tcp", "127.0.0.1:"+port); err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	if got := <-done; got.out != "on my Mac: run bash -c xcodebuild test\n" || got.code != 0 {
		t.Errorf("once it is connected: %+v", got)
	}
}
