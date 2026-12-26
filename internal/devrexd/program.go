package devrexd

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"time"
)

// What runs in a session's terminal is this program first: it goes into the session's own
// network, and becomes the agent there. How is in a file of the session's own.
const (
	planFile = "start.json"
	envFile  = "env.json"
)

// plan is how a session's program starts.
type plan struct {
	Dir   string            `json:"dir"`
	Env   map[string]string `json:"env"`
	Args  []string          `json:"args,omitempty"`  // empty: the user's shell
	Enter []string          `json:"enter,omitempty"` // what goes in front, to be in its network
	// Beside is a program that runs as long as Args does; Wait is the socket it makes first, or
	// Port the port it listens on.
	Beside []string `json:"beside,omitempty"`
	Wait   string   `json:"wait,omitempty"`
	Port   int      `json:"port,omitempty"`
	// Thread is the flag that says which conversation it opens, which devrexd makes once the
	// program beside it is there.
	Thread string `json:"thread,omitempty"`

	servers map[string][]string // the user's connections, as programs an agent runs
}

// Session is `devrexd session <directory>`: the first program of a session's terminal.
func Session(args []string) int {
	if len(args) == 0 {
		return usage()
	}
	dir := args[0]
	data, err := os.ReadFile(filepath.Join(dir, planFile))
	if err != nil {
		return complain(err)
	}
	var p plan
	if err := json.Unmarshal(data, &p); err != nil {
		return complain(err)
	}
	if len(args) > 1 {
		// In its network: sudo cleared the environment, and it is taken from where it was kept.
		return inside(dir, p, args[1] == "shell")
	}
	env, _ := json.Marshal(os.Environ())
	if err := os.WriteFile(filepath.Join(dir, envFile), env, 0o600); err != nil {
		return complain(err)
	}
	self, err := os.Executable()
	if err != nil {
		return complain(err)
	}
	argv := slices.Concat(p.Enter, []string{self, "session", dir, "in"})
	path, err := exec.LookPath(argv[0])
	if err != nil {
		return complain(err)
	}
	return complain(syscall.Exec(path, argv, os.Environ())) //nolint:gosec // as the daemon wrote it
}

func usage() int {
	fmt.Fprintln(os.Stderr, "usage: devrexd session <directory>")
	return 2
}

func complain(err error) int {
	if err == nil {
		return 0
	}
	fmt.Fprintln(os.Stderr, "devrexd:", err)
	return 1
}

func inside(dir string, p plan, shell bool) int {
	var environ []string
	if data, err := os.ReadFile(filepath.Join(dir, envFile)); err == nil {
		_ = json.Unmarshal(data, &environ)
	}
	for _, line := range environ {
		if name, v, ok := strings.Cut(line, "="); ok {
			_ = os.Setenv(name, v)
		}
	}
	for name, v := range p.Env {
		_ = os.Setenv(name, v)
	}
	if err := os.Chdir(p.Dir); err != nil {
		return complain(err)
	}
	_ = os.Setenv("PWD", p.Dir)
	home, _ := os.UserHomeDir()
	_ = os.Setenv("PATH", strings.Join([]string{filepath.Join(home, ".local", "bin"), filepath.Join(home, ".local", "share", "mise", "shims"), filepath.Join(home, ".cargo", "bin"), os.Getenv("PATH")}, ":"))
	if len(p.Args) == 0 || shell {
		sh := os.Getenv("SHELL")
		if sh == "" {
			sh = "/bin/bash"
		}
		return complain(syscall.Exec(sh, []string{"-" + filepath.Base(sh)}, os.Environ())) //nolint:gosec // the user's own shell
	}
	path, err := exec.LookPath(p.Args[0])
	if err != nil {
		return complain(fmt.Errorf("%s is not installed", p.Args[0]))
	}
	if len(p.Beside) == 0 {
		return complain(syscall.Exec(path, p.Args, os.Environ())) //nolint:gosec // as the daemon wrote it
	}
	return together(dir, p, path)
}

// together runs an agent's own server and its terminal, and ends the one with the other.
func together(dir string, p plan, path string) int {
	if p.Wait != "" {
		_ = os.Remove(p.Wait)
	}
	up := func() bool {
		if p.Port > 0 {
			c, err := (&net.Dialer{Timeout: time.Second}).DialContext(context.Background(), "tcp", fmt.Sprintf("127.0.0.1:%d", p.Port))
			if err == nil {
				_ = c.Close()
			}
			return err == nil
		}
		_, err := os.Stat(p.Wait)
		return err == nil
	}
	said := filepath.Join(dir, "server.log")
	log, err := os.OpenFile(said, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
	if err != nil {
		return complain(err)
	}
	server := exec.Command(p.Beside[0], p.Beside[1:]...) //nolint:gosec,noctx // as the daemon wrote it, for as long as the terminal
	server.Stdout, server.Stderr = log, log
	server.SysProcAttr = &syscall.SysProcAttr{Pdeathsig: syscall.SIGTERM, Setpgid: true}
	if err := server.Start(); err != nil {
		return complain(err)
	}
	ended := make(chan struct{})
	go func() { _ = server.Wait(); close(ended) }()
	for i := 0; ; i++ {
		if up() {
			break
		}
		select {
		case <-ended:
			data, _ := os.ReadFile(said)
			fmt.Fprintln(os.Stderr, lastLines(string(data), 10))
			return 1
		case <-time.After(50 * time.Millisecond):
		}
		if i > 600 {
			return complain(fmt.Errorf("%s did not start in 30 s", p.Beside[0]))
		}
	}
	if p.Thread != "" {
		resp, err := client(os.Getenv("DEVREXD_SOCKET"), time.Minute).Get("http://devrexd/sessions/" + os.Getenv("DEVREX_SESSION") + "/thread") //nolint:noctx // the client has its time
		if err != nil {
			return complain(err)
		}
		id, _ := io.ReadAll(io.LimitReader(resp.Body, 200))
		_ = resp.Body.Close()
		if resp.StatusCode != http.StatusOK {
			return complain(fmt.Errorf("%s did not open its conversation", p.Beside[0]))
		}
		p.Args = append(p.Args, p.Thread, string(id))
	}
	// The keys of the terminal are the agent's, and not this program's.
	signal.Ignore(syscall.SIGINT, syscall.SIGQUIT, syscall.SIGTSTP)
	front := exec.Command(path, p.Args[1:]...) //nolint:gosec,noctx // as above
	front.Stdin, front.Stdout, front.Stderr = os.Stdin, os.Stdout, os.Stderr
	front.SysProcAttr = &syscall.SysProcAttr{Pdeathsig: syscall.SIGTERM}
	err = front.Run()
	_ = syscall.Kill(-server.Process.Pid, syscall.SIGTERM)
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		_ = syscall.Kill(-server.Process.Pid, syscall.SIGKILL)
	}
	if front.ProcessState != nil {
		return front.ProcessState.ExitCode()
	}
	return complain(err)
}

// Hook is `devrexd hook`: an agent's hook, which tells the daemon what its input says.
func Hook() int {
	id := os.Getenv("DEVREX_SESSION")
	socket := os.Getenv("DEVREXD_SOCKET")
	if id == "" || socket == "" {
		return 0
	}
	data, err := io.ReadAll(io.LimitReader(os.Stdin, 4<<20))
	if err != nil {
		return 0
	}
	resp, err := client(socket, 3*time.Second).Post("http://devrexd/sessions/"+id+"/hook", "application/json", strings.NewReader(string(data))) //nolint:noctx // the client has its time
	if err == nil {
		_ = resp.Body.Close()
	}
	return 0 // whatever becomes of it, the agent goes on
}

// client talks to devrexd from inside a session: its socket is a file, which every network sees.
func client(socket string, most time.Duration) *http.Client {
	return &http.Client{Timeout: most, Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", socket)
	}}}
}
