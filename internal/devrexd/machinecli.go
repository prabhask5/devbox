package devrexd

import (
	"cmp"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const machineHelp = `usage:
  devbox machine run [--on devbox|github|mac] -- <command…>    runs it where it fits: on devbox, or on a
                       machine of GitHub's, which ` + "`standards machine`" + ` hires for this checkout. Its
                       output and exit code come back; what it changes there comes with
                       ` + "`standards machine get`" + `
  devbox machine start [--on github|mac]                       has the machine there before it is needed
  devbox machine where [--on …] -- <command…>                  says where a command goes, and why
qa run and qa start use it.
`

// noMachine is the exit code when there is none to be had now, as standards has it.
const noMachine = 3

// comes is how long a command waits for GitHub to give a machine when it was devbox's idea to use
// one: after that it runs here.
const comes = 6 * time.Minute

func machineCLI(args []string) int {
	help := func() int {
		fmt.Fprint(os.Stderr, machineHelp)
		return 2
	}
	if len(args) == 0 || args[0] != "run" && args[0] != "where" && args[0] != "start" {
		return help()
	}
	do, want := args[0], wants{}
	rest := args[1:]
	for len(rest) > 0 && rest[0] != "--" {
		switch {
		case rest[0] == "--on" && len(rest) > 1:
			want.On, rest = rest[1], rest[2:]
		case strings.HasPrefix(rest[0], "--on="):
			want.On, rest = strings.TrimPrefix(rest[0], "--on="), rest[1:]
		default:
			return help()
		}
	}
	if want.On == "auto" {
		want.On = ""
	}
	if want.On != "" && want.On != onDevbox && want.On != onGitHub && want.On != onMac {
		return help()
	}
	id := os.Getenv("DEVREX_SESSION")
	if do == "start" {
		if len(rest) > 0 || want.On == onDevbox {
			return help()
		}
		if err := hire(id, cmp.Or(want.On, onGitHub), want.On == ""); err != nil {
			fmt.Fprintln(os.Stderr, "qa: "+err.Error())
			return noMachine
		}
		return 0
	}
	if len(rest) < 2 {
		return help()
	}
	want.Shell = shellOf(rest[1:])
	at := spot{On: cmp.Or(want.On, onDevbox), Why: "you said so"}
	if want.On == "" {
		at.Why = "this is no session of DevRex"
		if id != "" {
			if err := asks("/sessions/"+id+"/where", want, &at); err != nil {
				at = spot{On: onDevbox, Why: "DevRex does not answer"}
			}
		}
	}
	if do == "where" {
		fmt.Println(at.On)
		fmt.Fprintln(os.Stderr, at.Why)
		return 0
	}
	if at.On == onDevbox {
		if want.On == "" && id != "" {
			fmt.Fprintln(os.Stderr, "qa: on devbox: "+at.Why)
		}
		return runHere(want.Shell, id, at.Heavy)
	}
	fmt.Fprintf(os.Stderr, "qa: on %s: %s\n", at.On, at.Why)
	if err := hire(id, at.On, want.On == ""); err != nil {
		if want.On != "" {
			fmt.Fprintln(os.Stderr, "qa: "+err.Error())
			return noMachine
		}
		fmt.Fprintln(os.Stderr, "qa: on devbox after all: "+err.Error())
		return runHere(want.Shell, id, true)
	}
	return runThere(at.On, want.Shell)
}

// hire has the checkout's machine there. standards says itself what it waits for; mine: devbox chose
// it, so it is not waited for as long as it takes.
func hire(session, on string, mine bool) error {
	program, err := exec.LookPath("standards")
	if err != nil {
		return errNoStandards
	}
	// Two commands that begin at once would hire two.
	if f := turn("machine-" + on + "-" + checkout()); f != nil {
		defer f.Close() //nolint:errcheck // it only holds the lock
	}
	if session != "" {
		_ = asks("/sessions/"+session+"/machine", struct{}{}, &struct{}{})
	}
	cmd := exec.Command(program, append([]string{"machine", "start"}, system(on)...)...) //nolint:gosec,noctx // it ends below
	cmd.Stderr = os.Stderr
	if err := cmd.Start(); err != nil {
		return err
	}
	late := make(chan struct{})
	if mine {
		limit := time.AfterFunc(comes, func() {
			close(late)
			_ = cmd.Process.Signal(os.Interrupt) // which has it taken back
		})
		defer limit.Stop()
	}
	signals := make(chan os.Signal, 4)
	signal.Notify(signals, syscall.SIGINT, syscall.SIGTERM, syscall.SIGHUP)
	defer signal.Stop(signals)
	ended := make(chan error, 1)
	go func() { ended <- cmd.Wait() }()
	for {
		select {
		case s := <-signals:
			leave(cmd.Process, s)
		case err := <-ended:
			select {
			case <-late:
				return errors.New("GitHub gave no machine within six minutes")
			default:
			}
			if err != nil {
				return errors.New("there is no machine of GitHub's now")
			}
			if session != "" {
				_ = asks("/sessions/"+session+"/machine", struct{}{}, &struct{}{})
			}
			return nil
		}
	}
}

// leave gives a signal on to what waits for a machine. Whoever has a time limit for its commands asks
// again, and goes on with the machine that was asked for: only an interrupt takes it back.
func leave(waits *os.Process, s os.Signal) {
	_ = waits.Signal(s)
	if s != syscall.SIGINT {
		os.Exit(128 + int(s.(syscall.Signal))) //nolint:forcetypeassert // every signal here is one
	}
}

// system is standards' flag for where a command goes.
func system(on string) []string {
	if on == onMac {
		return []string{"--mac"}
	}
	return nil
}

// checkout is a name for the repository's copy this runs in.
func checkout() string {
	dir, _ := exec.Command("git", "rev-parse", "--show-toplevel").Output() //nolint:noctx // it answers at once
	if len(dir) == 0 {
		at, _ := os.Getwd()
		dir = []byte(at)
	}
	sum := sha256.Sum256(dir)
	return hex.EncodeToString(sum[:6])
}

// runThere runs it on the checkout's machine. Whatever ends it here ends it there: standards does
// that when it is interrupted, so it is out of reach of a signal to this program's group, and is
// interrupted when this program is gone.
func runThere(on, shell string) int {
	runtime.LockOSThread() // the signal at the end of its parent is at the end of the parent's thread
	defer runtime.UnlockOSThread()
	cmd := exec.Command("standards", append(append([]string{"machine", "run"}, system(on)...), "--", shell)...) //nolint:gosec,noctx // what was asked for; signals go on to it below
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true, Pdeathsig: syscall.SIGINT}
	signals := make(chan os.Signal, 4)
	signal.Notify(signals, syscall.SIGINT, syscall.SIGTERM, syscall.SIGHUP)
	if err := cmd.Start(); err != nil {
		return complain(err)
	}
	go func() {
		for range signals {
			_ = cmd.Process.Signal(os.Interrupt)
		}
	}()
	return codeOf(cmd.Wait())
}

// codeOf is a command's exit code as a shell has it.
func codeOf(err error) int {
	var exit *exec.ExitError
	if errors.As(err, &exit) {
		if status, ok := exit.Sys().(syscall.WaitStatus); ok && status.Signaled() {
			return 128 + int(status.Signal())
		}
		return exit.ExitCode()
	}
	return complain(err)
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
	return codeOf(err)
}

// oneAtATime waits until no other heavy command runs on devbox, and holds the turn.
func oneAtATime() *os.File { return turn("heavy") }

// turn waits for its turn at something that one command does at a time, and holds it.
func turn(at string) *os.File {
	home, err := os.UserHomeDir()
	if err != nil {
		return nil
	}
	dir := filepath.Join(home, ".local", "state", "devbox")
	if os.MkdirAll(dir, 0o700) != nil {
		return nil
	}
	f, err := os.OpenFile(filepath.Join(dir, at+".lock"), os.O_CREATE|os.O_RDWR, 0o600)
	if err != nil {
		return nil
	}
	if syscall.Flock(int(f.Fd()), syscall.LOCK_EX|syscall.LOCK_NB) != nil {
		if at == "heavy" {
			fmt.Fprintln(os.Stderr, "qa: another heavy command runs on devbox; this one is next")
		}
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
