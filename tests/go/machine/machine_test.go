// Package machine_test runs both ends of a machine on one connection, with real repositories.
package machine_test

import (
	"bytes"
	"context"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/machine"
)

func git(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "GIT_CONFIG_GLOBAL=/dev/null", "GIT_AUTHOR_NAME=dev", "GIT_AUTHOR_EMAIL=dev@example.com", "GIT_COMMITTER_NAME=dev", "GIT_COMMITTER_EMAIL=dev@example.com")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
	return strings.TrimSpace(string(out))
}

func write(t *testing.T, dir, name, text string) {
	t.Helper()
	path := filepath.Join(dir, name)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

func read(dir, name string) string {
	data, err := os.ReadFile(filepath.Join(dir, name))
	if err != nil {
		return "none"
	}
	return string(data)
}

// both are a session's repository and a machine with what is on GitHub of it.
func both(t *testing.T) (here, there string, c *machine.Client, over chan bool) {
	t.Helper()
	root := t.TempDir()
	far, here, there := filepath.Join(root, "far.git"), filepath.Join(root, "here"), filepath.Join(root, "there")
	git(t, root, "init", "-q", "--bare", "-b", "main", far)
	git(t, root, "clone", "-q", far, here)
	git(t, here, "switch", "-qc", "main")
	write(t, here, "README.md", "first\n")
	write(t, here, "old.txt", "old\n")
	write(t, here, ".gitignore", ".env\ntarget/\n")
	git(t, here, "add", ".")
	git(t, here, "commit", "-qm", "First")
	git(t, here, "push", "-q", "-u", "origin", "main")
	git(t, root, "clone", "-q", far, there)
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	over = make(chan bool, 1)
	go func() {
		away, err := l.Accept()
		if err != nil {
			return
		}
		done, _ := (&machine.Server{Dir: there}).Serve(context.Background(), away)
		over <- done
	}()
	near, err := net.Dial("tcp", l.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	c, err = machine.Connect(near)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(c.Bye)
	return here, there, c, over
}

func TestTheFilesGoOverAsTheyAreAndComeBackAsTheyWereChanged(t *testing.T) {
	here, there, c, _ := both(t)
	ctx := t.Context()
	// A commit that is not on GitHub, changes that are in no commit, a secret git ignores.
	git(t, here, "switch", "-qc", "devrex/saved")
	write(t, here, "src/a.txt", "one\n")
	git(t, here, "add", ".")
	git(t, here, "commit", "-qm", "Second")
	write(t, here, "src/a.txt", "two\n")
	write(t, here, "src/new file.sh", "echo ran\n")
	if err := os.Chmod(filepath.Join(here, "src/new file.sh"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("a.txt", filepath.Join(here, "src/link")); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(filepath.Join(here, "old.txt")); err != nil {
		t.Fatal(err)
	}
	write(t, here, ".env", "KEY=FAKE\n")
	if err := c.Send(ctx, here); err != nil {
		t.Fatal(err)
	}
	if read(there, "src/a.txt") != "two\n" || read(there, "src/link") != "two\n" || read(there, "old.txt") != "none" || read(there, ".env") != "none" {
		t.Errorf("there: %q %q %q %q", read(there, "src/a.txt"), read(there, "src/link"), read(there, "old.txt"), read(there, ".env"))
	}
	if head, want := git(t, there, "rev-parse", "HEAD"), git(t, here, "rev-parse", "HEAD"); head != want || git(t, there, "branch", "--show-current") != "devrex/saved" {
		t.Errorf("it is at %s, not %s", head, want)
	}
	if a, b := git(t, there, "status", "--short"), git(t, here, "status", "--short"); a != b {
		t.Errorf("git status there:\n%s\nhere:\n%s", a, b)
	}

	// What a command does there is as if it had run here.
	var out, bad bytes.Buffer
	code, err := c.Run(ctx, "src", `"./new file.sh"; echo oh >&2; echo three >a.txt; echo made >b.txt; rm link; mkdir -p ../target && echo big >../target/x; exit 7`, nil, &out, &bad)
	if err != nil || code != 7 || out.String() != "ran\n" || bad.String() != "oh\n" {
		t.Errorf("it ended with %d %v, and said %q and %q", code, err, out.String(), bad.String())
	}
	came, kept, err := c.Fetch(ctx, here)
	if err != nil || len(kept) > 0 || strings.Join(came, " ") != "src/a.txt src/b.txt src/link" {
		t.Errorf("came back: %v, kept: %v, %v", came, kept, err)
	}
	if read(here, "src/a.txt") != "three\n" || read(here, "src/b.txt") != "made\n" || read(here, "src/link") != "none" || read(here, "target/x") != "none" {
		t.Error("here is not as it is there")
	}
	// Nothing is new: nothing goes or comes.
	if err := c.Send(ctx, here); err != nil {
		t.Fatal(err)
	}
	if came, kept, err := c.Fetch(ctx, here); err != nil || len(came)+len(kept) > 0 {
		t.Errorf("with nothing changed: %v %v %v", came, kept, err)
	}

	// What changed here while the command ran stays.
	if _, err := c.Run(ctx, "", "echo there >README.md", nil, io.Discard, io.Discard); err != nil {
		t.Fatal(err)
	}
	write(t, here, "README.md", "mine, meanwhile\n")
	came, kept, err = c.Fetch(ctx, here)
	if err != nil || len(came) > 0 || strings.Join(kept, " ") != "README.md" || read(here, "README.md") != "mine, meanwhile\n" {
		t.Errorf("came: %v, kept: %v, %v, and here is %q", came, kept, err, read(here, "README.md"))
	}
}

func TestAPortOfTheMachineIsReached(t *testing.T) {
	_, _, c, _ := both(t)
	before, err := c.Ports(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	web := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { _, _ = io.WriteString(w, "hello") }))
	defer web.Close()
	port := web.Listener.Addr().(*net.TCPAddr).Port
	now, err := c.Ports(t.Context())
	if err != nil || len(now) != len(before)+1 {
		t.Fatalf("ports: %v, then %v (%v), and not %d", before, now, err, port)
	}
	far := &http.Client{Transport: &http.Transport{DialContext: func(context.Context, string, string) (net.Conn, error) { return c.Dial(port) }}}
	resp, err := far.Get("http://machine/")
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if data, _ := io.ReadAll(resp.Body); string(data) != "hello" {
		t.Errorf("%q", data)
	}
}

func TestWhatACommandStartedEndsWithWhoeverAskedForIt(t *testing.T) {
	here, _, c, over := both(t)
	mark := filepath.Join(t.TempDir(), "mark")
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan error, 1)
	go func() {
		_, err := c.Run(ctx, "", "(while :; do date +%s%N >"+mark+"; sleep 0.05; done) & echo up; wait", nil, io.Discard, io.Discard)
		done <- err
	}()
	for end := time.Now().Add(5 * time.Second); read(filepath.Dir(mark), "mark") == "none"; time.Sleep(10 * time.Millisecond) {
		if time.Now().After(end) {
			t.Fatal("it did not start")
		}
	}
	cancel()
	if err := <-done; err == nil {
		t.Error("a command that was called off ended well")
	}
	time.Sleep(500 * time.Millisecond)
	last := read(filepath.Dir(mark), "mark")
	time.Sleep(200 * time.Millisecond)
	if read(filepath.Dir(mark), "mark") != last {
		t.Error("what it started goes on")
	}
	if _, err := c.Run(t.Context(), "../elsewhere", "true", nil, io.Discard, io.Discard); err != nil {
		t.Log(err)
	}
	c.Bye()
	select {
	case said := <-over:
		if !said {
			t.Error("the machine does not know that it may go")
		}
	case <-time.After(5 * time.Second):
		t.Error("the machine goes on")
	}
	_ = here
}
