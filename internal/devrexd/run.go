package devrexd

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os/exec"
	"strings"
	"syscall"
	"time"
)

// Runner runs a program and gives what it printed. Everything devrexd starts that is not in a
// terminal goes through one.
type Runner interface {
	Run(ctx context.Context, c Command) (string, error)
	// Talk starts a program that is spoken with: line by line, until it ends or is ended.
	Talk(ctx context.Context, c Command) (*Talk, error)
}

// Talk is a program under way. What it prints, wherever it prints it, comes from Out.
type Talk struct {
	In  io.WriteCloser
	Out io.ReadCloser
	// End ends it, and whatever it started; it returns once it is gone, with how it ended.
	End func() error
}

// Command is a program to run.
type Command struct {
	Dir  string
	Args []string
	In   string
	Env  []string // added to devrexd's own
}

// Failure is a program that ended badly, with what it said.
type Failure struct {
	Name string
	Code int
	Said string
}

func (f *Failure) Error() string {
	if f.Said == "" {
		return fmt.Sprintf("%s ended with exit code %d", f.Name, f.Code)
	}
	return f.Said
}

// System runs programs for real.
type System struct{ Env []string }

// Run implements [Runner].
func (s System) Run(ctx context.Context, c Command) (string, error) {
	cmd := exec.CommandContext(ctx, c.Args[0], c.Args[1:]...) //nolint:gosec // devrexd's own commands, each argument by itself
	cmd.Dir = c.Dir
	cmd.Env = append(append(cmd.Environ(), s.Env...), c.Env...)
	if c.In != "" {
		cmd.Stdin = strings.NewReader(c.In)
	}
	cmd.WaitDelay = time.Second
	var out, bad bytes.Buffer
	cmd.Stdout, cmd.Stderr = &out, &bad
	err := cmd.Run()
	var exit *exec.ExitError
	if errors.As(err, &exit) {
		return out.String(), &Failure{Name: c.Args[0], Code: exit.ExitCode(), Said: lastLines(bad.String(), 3)}
	}
	return out.String(), err
}

// Talk implements [Runner].
func (s System) Talk(ctx context.Context, c Command) (*Talk, error) {
	ctx, stop := context.WithCancel(ctx)
	cmd := exec.CommandContext(ctx, c.Args[0], c.Args[1:]...) //nolint:gosec // as in Run
	cmd.Dir = c.Dir
	cmd.Env = append(append(cmd.Environ(), s.Env...), c.Env...)
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	cmd.Cancel = func() error { return syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL) }
	cmd.WaitDelay = time.Second
	in, err := cmd.StdinPipe()
	if err != nil {
		stop()
		return nil, err
	}
	out, into := io.Pipe()
	cmd.Stdout, cmd.Stderr = into, into
	if err := cmd.Start(); err != nil {
		stop()
		return nil, err
	}
	var ended error
	gone := make(chan struct{})
	go func() {
		ended = cmd.Wait()
		_ = into.Close()
		stop()
		close(gone)
	}()
	return &Talk{In: in, Out: out, End: func() error {
		stop()
		_ = out.Close()
		<-gone
		return ended
	}}, nil
}

func lastLines(s string, n int) string {
	lines := strings.Split(strings.TrimSpace(s), "\n")
	return strings.TrimSpace(strings.Join(lines[max(0, len(lines)-n):], "\n"))
}

func (d *Daemon) run(ctx context.Context, args ...string) (string, error) {
	return d.o.Run.Run(ctx, Command{Args: args})
}

func (d *Daemon) git(ctx context.Context, dir string, args ...string) (string, error) {
	out, err := d.o.Run.Run(ctx, Command{Dir: dir, Args: append([]string{"git"}, args...), Env: []string{"GIT_TERMINAL_PROMPT=0", "GIT_OPTIONAL_LOCKS=0"}})
	return strings.TrimRight(out, "\n"), err
}

// World is what makes a session feel alone: a network of its own, with its own localhost.
type World interface {
	// Make gives network n, which is there already or is made.
	Make(ctx context.Context, n int) error
	// Drop removes it.
	Drop(ctx context.Context, n int) error
	// Enter is the program and arguments that run argv in it, as the user.
	Enter(n int, argv []string) []string
	// Address is where a program in it that listens on every address is reached from outside.
	Address(n int) string
}

// Networks are the kernel's network namespaces, made through devbox-root (vm/root/devbox-root).
type Networks struct{ Run Runner }

const root = "/usr/local/sbin/devbox-root"

// Make implements [World].
func (w Networks) Make(ctx context.Context, n int) error {
	_, err := w.Run.Run(ctx, Command{Args: []string{"sudo", "-n", root, "session-net", fmt.Sprint(n)}})
	return err
}

// Drop implements [World].
func (w Networks) Drop(ctx context.Context, n int) error {
	_, err := w.Run.Run(ctx, Command{Args: []string{"sudo", "-n", root, "session-net-remove", fmt.Sprint(n)}})
	return err
}

// Enter implements [World].
func (w Networks) Enter(n int, argv []string) []string {
	return append([]string{"sudo", "-n", root, "session-enter", fmt.Sprint(n)}, argv...)
}

// Address implements [World].
func (w Networks) Address(n int) string { return fmt.Sprintf("10.201.%d.%d", n/64, n%64*4+2) }

// Shared is no network of its own: for the tests, and for a plain terminal.
type Shared struct{}

// Make implements [World].
func (Shared) Make(context.Context, int) error { return nil }

// Drop implements [World].
func (Shared) Drop(context.Context, int) error { return nil }

// Enter implements [World].
func (Shared) Enter(_ int, argv []string) []string { return argv }

// Address implements [World].
func (Shared) Address(int) string { return "127.0.0.1" }
