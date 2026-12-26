package devrexd

import (
	"bufio"
	"cmp"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/coder/websocket"
)

const machineHelp = `usage:
  devbox machine run [--on devbox|github|mac] -- <command…>    runs it where it fits: on devbox, or on a
                       machine of GitHub's that this session has to itself. Its output, exit code,
                       ports and what it changes come back as if it had run here
  devbox machine where [--on …] -- <command…>                  says where that would be, and why
qa run and qa start use it.
`

func machineCLI(args []string) int {
	if len(args) == 0 || args[0] != "run" && args[0] != "where" {
		fmt.Fprint(os.Stderr, machineHelp)
		return 2
	}
	want := wants{}
	rest := args[1:]
	for len(rest) > 0 && rest[0] != "--" {
		switch {
		case rest[0] == "--on" && len(rest) > 1:
			want.On, rest = rest[1], rest[2:]
		case strings.HasPrefix(rest[0], "--on="):
			want.On, rest = strings.TrimPrefix(rest[0], "--on="), rest[1:]
		default:
			fmt.Fprint(os.Stderr, machineHelp)
			return 2
		}
	}
	if want.On == "auto" {
		want.On = ""
	}
	if len(rest) < 2 || want.On != "" && want.On != onDevbox && want.On != onGitHub && want.On != onMac {
		fmt.Fprint(os.Stderr, machineHelp)
		return 2
	}
	want.Shell = shellOf(rest[1:])
	want.Dir, _ = os.Getwd()
	id := os.Getenv("DEVREX_SESSION")
	if args[0] == "where" {
		at := spot{On: onDevbox, Why: "this is no session of DevRex"}
		if id != "" {
			if err := asks("/sessions/"+id+"/where", want, &at); err != nil {
				return complain(err)
			}
		}
		fmt.Println(at.On)
		fmt.Fprintln(os.Stderr, at.Why)
		return 0
	}
	if id == "" {
		return runHere(want.Shell, "", false)
	}
	code, here, heavy, err := runElsewhere(id, want)
	switch {
	case err != nil && want.On != "" && want.On != onDevbox:
		return complain(err)
	case err != nil || here:
		return runHere(want.Shell, id, heavy)
	}
	return code
}

// shellOf is a command as bash reads it. A single argument is a line of the shell's already.
func shellOf(argv []string) string {
	if len(argv) == 1 {
		return argv[0]
	}
	var b strings.Builder
	for i, a := range argv {
		if i > 0 {
			b.WriteByte(' ')
		}
		if a != "" && strings.Trim(a, "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_./:=@%+,") == "" {
			b.WriteString(a)
			continue
		}
		b.WriteString("'" + strings.ReplaceAll(a, "'", `'\''`) + "'")
	}
	return b.String()
}

func runElsewhere(id string, want wants) (code int, here, heavy bool, err error) {
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM, syscall.SIGHUP)
	defer stop()
	runtime := cmp.Or(os.Getenv("XDG_RUNTIME_DIR"), fmt.Sprintf("/run/user/%d", os.Getuid()))
	c, _, err := websocket.Dial(ctx, "ws://devrexd/sessions/"+id+"/run", &websocket.DialOptions{HTTPClient: client(socketOf(runtime), 0)}) //nolint:bodyclose // the library's
	if err != nil {
		return 0, false, false, errors.New("DevRex does not run here")
	}
	defer c.CloseNow() //nolint:errcheck // over either way
	c.SetReadLimit(-1)
	data, err := json.Marshal(want)
	if err != nil {
		return 0, false, false, err
	}
	if err := c.Write(ctx, websocket.MessageText, data); err != nil {
		return 0, false, false, err
	}
	for {
		_, r, err := c.Reader(ctx)
		if ctx.Err() != nil {
			return 130, false, false, nil
		}
		if err != nil {
			return 0, false, false, errors.New("the line to the machine broke")
		}
		in := bufio.NewReader(r)
		kind, err := in.ReadByte()
		if err != nil {
			continue
		}
		switch kind {
		case frameOut:
			_, _ = io.Copy(os.Stdout, in)
		case frameErr:
			_, _ = io.Copy(os.Stderr, in)
		case frameSay:
			text, _ := io.ReadAll(in)
			fmt.Fprintf(os.Stderr, "qa: %s\n", text)
		case frameHere:
			b, _ := in.ReadByte()
			return 0, true, b == 1, nil
		case frameExit:
			var n [4]byte
			_, _ = io.ReadFull(in, n[:])
			return int(binary.BigEndian.Uint32(n[:])), false, false, nil
		}
	}
}

// runHere runs it on devbox, and writes down what it needed, for the next time.
func runHere(shell, session string, heavy bool) int {
	if heavy {
		if f := oneAtATime(); f != nil {
			defer f.Close() //nolint:errcheck // it only holds the lock
		}
	}
	cmd := exec.Command("bash", "-c", shell) //nolint:gosec,noctx // what was asked for; signals go on to it below
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	signals := make(chan os.Signal, 4)
	signal.Notify(signals, syscall.SIGINT, syscall.SIGTERM, syscall.SIGHUP)
	began := time.Now()
	if err := cmd.Start(); err != nil {
		return complain(err)
	}
	ended := make(chan struct{})
	most := make(chan int64, 1)
	go func() {
		var peak int64
		tick := time.NewTicker(500 * time.Millisecond)
		defer tick.Stop()
		for {
			select {
			case s := <-signals:
				_ = cmd.Process.Signal(s)
			case <-tick.C:
				peak = max(peak, memoryOf(cmd.Process.Pid))
			case <-ended:
				most <- peak
				return
			}
		}
	}()
	err := cmd.Wait()
	close(ended)
	peak := <-most
	if session != "" {
		_ = asks("/sessions/"+session+"/needed", map[string]any{"shell": shell, "memory": peak, "ms": time.Since(began).Milliseconds()}, &struct{}{})
	}
	var exit *exec.ExitError
	if errors.As(err, &exit) {
		if status, ok := exit.Sys().(syscall.WaitStatus); ok && status.Signaled() {
			return 128 + int(status.Signal())
		}
		return exit.ExitCode()
	}
	if err != nil {
		return complain(err)
	}
	return 0
}

// oneAtATime waits until no other heavy command runs on devbox, and holds the turn.
func oneAtATime() *os.File {
	home, err := os.UserHomeDir()
	if err != nil {
		return nil
	}
	dir := filepath.Join(home, ".local", "state", "devbox")
	if os.MkdirAll(dir, 0o700) != nil {
		return nil
	}
	f, err := os.OpenFile(filepath.Join(dir, "heavy.lock"), os.O_CREATE|os.O_RDWR, 0o600)
	if err != nil {
		return nil
	}
	if syscall.Flock(int(f.Fd()), syscall.LOCK_EX|syscall.LOCK_NB) != nil {
		fmt.Fprintln(os.Stderr, "qa: another heavy command runs on devbox; this one is next")
		_ = syscall.Flock(int(f.Fd()), syscall.LOCK_EX)
	}
	return f
}

// memoryOf is what a program and everything it started have in memory.
func memoryOf(pid int) int64 {
	parents, sizes := map[int]int{}, map[int]int64{}
	entries, _ := os.ReadDir("/proc")
	page := int64(os.Getpagesize())
	for _, e := range entries {
		id, err := strconv.Atoi(e.Name())
		if err != nil {
			continue
		}
		data, err := os.ReadFile(filepath.Join("/proc", e.Name(), "stat"))
		if err != nil {
			continue
		}
		_, rest, ok := strings.Cut(string(data), ") ") // its name may hold anything, a space too
		f := strings.Fields(rest)
		if !ok || len(f) < 22 {
			continue
		}
		parents[id], _ = strconv.Atoi(f[1])
		pages, _ := strconv.ParseInt(f[21], 10, 64)
		sizes[id] = pages * page
	}
	var sum int64
	for id, size := range sizes {
		for at, n := id, 0; at > 1 && n < 64; at, n = parents[at], n+1 {
			if at == pid {
				sum += size
				break
			}
		}
	}
	return sum
}
