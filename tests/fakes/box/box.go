// Package box is what is in a devbox with DevRex, whole and on this computer: the real devrexd over
// its socket, with two repositories, and Rex and Claude Code as tests/fakes has them. What an agent
// is asked to do it does (tests/fakes/model says how a message is a script).
package box

import (
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/devrexd"
	"github.com/prabhask5/devbox/tests/fakes/claude"
	"github.com/prabhask5/devbox/tests/fakes/model"
	"github.com/prabhask5/devbox/tests/fakes/rex"
)

// Program is what the test's own program is when it is started inside a session: devrexd's helper, or
// Claude Code. Call it before anything else; done is false for the test itself.
func Program(args []string) (code int, done bool) {
	if len(args) == 0 {
		return 0, false
	}
	switch args[0] {
	case "fake-claude":
		return claude.Main(args[1:]), true
	case "session", "hook", "relay", "mcp", "artifact", "ask", "show", "schedule", "machine":
		return devrexd.Main("test", args), true
	}
	return 0, false
}

// Box is one that runs.
type Box struct {
	Socket string
	Home   string
	stop   func()
}

// Close ends everything in it.
func (b *Box) Close() { b.stop() }

// Patience is how long a command waits for a machine before its user is asked, and Mac is the port the
// user's own Mac is at.
var (
	Patience = 10 * time.Minute
	Mac      = "1"
)

// Open makes one in a directory of its own, with these repositories.
func Open(log *slog.Logger, repos ...string) (*Box, error) { return OpenWith(log, nil, repos...) }

// OpenWith is Open with more programs on the path of everything in it: their scripts, by name.
func OpenWith(log *slog.Logger, programs map[string]string, repos ...string) (*Box, error) {
	home, err := os.MkdirTemp("", "box")
	if err != nil {
		return nil, err
	}
	b := &Box{Home: home}
	var ends []func()
	b.stop = func() {
		for i := len(ends) - 1; i >= 0; i-- {
			ends[i]()
		}
	}
	ends = append(ends, func() { _ = os.RemoveAll(home) })
	fail := func(err error) (*Box, error) {
		b.stop()
		return nil, err
	}
	self, err := os.Executable()
	if err != nil {
		return fail(err)
	}
	talks := model.Serve()
	ends = append(ends, talks.Close)
	runtime := filepath.Join(home, "run")
	b.Socket = filepath.Join(runtime, "devrexd.sock")
	files := map[string]string{
		".gitconfig":        "[user]\n\tname = dev\n\temail = dev@example.com\n",
		".local/bin/devbox": "#!/bin/sh\nexec '" + self + "' \"$@\"\n",
		".local/bin/claude": "#!/bin/sh\nexec '" + self + "' fake-claude \"$@\"\n",
		"run/.keep":         "",
	}
	for name, script := range programs {
		files[filepath.Join(".local", "bin", name)] = "#!/bin/sh\n" + script + "\n"
	}
	for path, text := range files {
		path = filepath.Join(home, path)
		if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
			return fail(err)
		}
		if err := os.WriteFile(path, []byte(text), 0o700); err != nil {
			return fail(err)
		}
	}
	for _, name := range repos {
		if err := repo(home, name); err != nil {
			return fail(err)
		}
	}
	socket := filepath.Join(runtime, "rex", "server.sock")
	terminals, err := rex.Serve(socket, []string{"PATH=" + os.Getenv("PATH"), "HOME=" + home, "XDG_RUNTIME_DIR=" + runtime, "SHELL=/bin/bash", "LANG=C.UTF-8", "USER=dev"})
	if err != nil {
		return fail(err)
	}
	ends = append(ends, terminals.Close)
	// What devrexd runs it finds as its unit would (internal/devrexd/program.go).
	path := os.Getenv("PATH")
	_ = os.Setenv("PATH", filepath.Join(home, ".local", "bin")+":"+path)
	ends = append(ends, func() { _ = os.Setenv("PATH", path) })
	ctx, stop := context.WithCancel(context.Background())
	d, err := devrexd.New(ctx, devrexd.Options{
		Home: home, Data: filepath.Join(home, "data"), State: filepath.Join(home, "state"), Runtime: runtime, Code: filepath.Join(home, "code"), Work: filepath.Join(home, "work"),
		Artifacts: filepath.Join(home, "artifacts"), Rex: socket, Socket: b.Socket, Self: self,
		Run:   devrexd.System{Env: []string{"HOME=" + home, "GIT_CONFIG_GLOBAL=" + filepath.Join(home, ".gitconfig")}},
		World: devrexd.Shared{}, Version: "test", Quick: 50 * time.Millisecond, Patience: Patience, Mac: Mac, Log: log,
		Env: map[string]string{"HOME": home, "ANTHROPIC_BASE_URL": talks.URL, "ANTHROPIC_API_KEY": "FAKE", "NO_PROXY": "127.0.0.1,localhost", "SHELL": "/bin/bash"},
	})
	if err != nil {
		stop()
		return fail(err)
	}
	l, err := net.Listen("unix", b.Socket)
	if err != nil {
		stop()
		d.Close()
		return fail(err)
	}
	done := make(chan struct{})
	go func() {
		_ = d.Serve(ctx, l)
		d.Close()
		close(done)
	}()
	ends = append(ends, func() {
		b.closeSessions()
		stop()
		<-done
	})
	return b, nil
}

// closeSessions ends what runs in the terminals: nothing outlives its test.
func (b *Box) closeSessions() {
	c := &http.Client{Timeout: 5 * time.Second, Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", b.Socket)
	}}}
	defer c.CloseIdleConnections()
	resp, err := c.Get("http://devrexd/sessions")
	if err != nil {
		return
	}
	var all []devapi.Session
	_ = json.NewDecoder(resp.Body).Decode(&all)
	_ = resp.Body.Close()
	for _, one := range all {
		if req, err := http.NewRequest(http.MethodDelete, "http://devrexd/sessions/"+one.ID, http.NoBody); err == nil {
			if resp, err := c.Do(req); err == nil {
				_ = resp.Body.Close()
			}
		}
	}
}

// repo makes a repository with a commit, on GitHub's side and here.
func repo(home, name string) error {
	dir, far := filepath.Join(home, "code", name), filepath.Join(home, "github", name+".git")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(dir, "README.md"), []byte("# "+name+"\n"), 0o600); err != nil {
		return err
	}
	for _, args := range [][]string{
		{"init", "-q", "--bare", "-b", "main", far}, {"init", "-q", "-b", "main"}, {"add", "."}, {"commit", "-qm", "First"},
		{"remote", "add", "origin", far}, {"push", "-q", "-u", "origin", "main"}, {"remote", "set-head", "origin", "main"},
	} {
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(), "GIT_CONFIG_GLOBAL="+filepath.Join(home, ".gitconfig"))
		if out, err := cmd.CombinedOutput(); err != nil {
			return fmt.Errorf("git %v: %w: %s", args, err, out)
		}
	}
	return nil
}
