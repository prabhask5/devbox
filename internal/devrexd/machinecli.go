package devrexd

import (
	"bytes"
	"cmp"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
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
  devbox machine start [--on github|mac] [-- <command…>]       has the machine there before it is needed;
                       ends with 4 when the command is to run here, or on the user's own Mac
  devbox machine where [--on …] -- <command…>                  says where a command goes, and why
qa run and qa start use it.
`

const (
	// noMachine is the exit code when there is none to be had, as standards has it.
	noMachine = 3
	// notThere is `start`'s when the command is to run here, or on the user's own Mac.
	notThere = 4
)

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
		if want.On == onDevbox {
			return help()
		}
		on := cmp.Or(want.On, onGitHub)
		var now struct{ Up bool }
		if id != "" && asks("/sessions/"+id+"/machine", map[string]string{"on": on}, &now) == nil && now.Up {
			return 0
		}
		what := "the command"
		if len(rest) > 1 {
			what = shellOf(rest[1:])
		}
		switch got := hire(id, waitsFor{On: on, Shell: what, Forced: want.On != ""}); got {
		case hiredOne:
			return 0
		case hiredHere:
			return notThere
		case hiredNone:
			return noMachine
		default:
			return 127 - int(got)
		}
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
	switch got := hire(id, waitsFor{On: at.On, Shell: want.Shell, Forced: want.On != ""}); {
	case got == hiredOne:
		return runThere(at.On, want.Shell)
	case got == hiredHere && at.On == onMac:
		fmt.Fprintln(os.Stderr, "qa: on mac: your user's own is connected")
		return complain(syscall.Exec("/usr/bin/env", []string{"env", "mac", "run", "bash", "-c", want.Shell}, os.Environ())) //nolint:gosec // what was asked for
	case got == hiredHere:
		fmt.Fprintln(os.Stderr, "qa: on devbox: your user said so")
		return runHere(want.Shell, id, true)
	case got == hiredNone:
		return noMachine
	default:
		return 127 - int(got)
	}
}

// What came of asking for a machine.
type hiring int

const (
	hiredOne hiring = iota
	hiredNone
	hiredHere // devbox, or for a Mac the user's own, is where it goes
)

// hire has the checkout's machine there. In a session it is waited for until there is one, or until
// the user says otherwise (waits.go); elsewhere GitHub is asked once. standards says itself what it
// waits for.
func hire(session string, w waitsFor) hiring {
	program, err := exec.LookPath("standards")
	if err != nil {
		fmt.Fprintln(os.Stderr, "qa: "+errNoStandards.Error())
		return hiredNone
	}
	// Two commands that begin at once would hire two.
	if f := turn("machine-" + w.On + "-" + checkout()); f != nil {
		defer f.Close() //nolint:errcheck // it only holds the lock
	}
	signals := make(chan os.Signal, 4)
	signal.Notify(signals, syscall.SIGINT, syscall.SIGTERM, syscall.SIGHUP)
	defer signal.Stop(signals)
	var end chan waitEnd
	if session != "" {
		end = make(chan waitEnd, 1)
		go func() { end <- heldFor(session, w) }()
	}
	said := ""
	for again := time.Second; ; again = min(2*again, 30*time.Second) {
		var words bytes.Buffer
		cmd := exec.Command(program, append([]string{"machine", "start"}, system(w.On)...)...) //nolint:gosec,noctx // it ends below
		cmd.Stderr = &words
		if said == "" {
			cmd.Stderr = io.MultiWriter(os.Stderr, &words)
		}
		if err := cmd.Start(); err != nil {
			fmt.Fprintln(os.Stderr, "qa: "+err.Error())
			return hiredNone
		}
		ended := make(chan error, 1)
		go func() { ended <- cmd.Wait(); close(ended) }()
		var wrong error
		select {
		case s := <-signals:
			leave(cmd.Process, s)
			for range ended { // until it has
			}
			return hiredNone
		case e := <-end:
			_ = cmd.Process.Signal(os.Interrupt) // which has the machine taken back
			for range ended {                    // until it has
			}
			return e.tell(w)
		case wrong = <-ended:
		}
		if wrong == nil {
			if session != "" {
				_ = asks("/sessions/"+session+"/wait/says", map[string]any{"on": w.On, "there": true}, &struct{}{})
			}
			return hiredOne
		}
		if session == "" {
			return hiredNone // standards said why
		}
		if said == "" {
			fmt.Fprintln(os.Stderr, "qa: waiting for a machine: GitHub is asked again until there is one, and your user is asked if it takes long")
		}
		said = words.String()
		_ = asks("/sessions/"+session+"/wait/says", map[string]any{"on": w.On, "never": hopeless(said)}, &struct{}{})
		select {
		case s := <-signals:
			if s != syscall.SIGINT {
				return hiring(-1 - int(s.(syscall.Signal))) //nolint:forcetypeassert // every signal here is one
			}
			return hiredNone
		case e := <-end:
			return e.tell(w)
		case <-time.After(again):
		}
	}
}

// heldFor waits for the word on a wait, also over a devrexd that starts anew.
func heldFor(session string, w waitsFor) waitEnd {
	for {
		var e waitEnd
		err := asks("/sessions/"+session+"/wait", w, &e)
		if err == nil {
			return e
		}
		time.Sleep(2 * time.Second)
	}
}

// tell says what became of a wait, to the agent.
func (e waitEnd) tell(w waitsFor) hiring {
	switch e.Do {
	case waitHere:
		return hiredHere
	case waitOwn:
		return hiredHere
	}
	fmt.Fprintf(os.Stderr, "qa: not run: %s. Go on without it: CI runs what it runs. Say in the pull request that this was not run: %s\n", cmp.Or(e.Say, "nothing waits for a machine any more"), short(w.Shell, 200))
	return hiredNone
}

// hopeless says, for a person, why there will be no machine however long one waits, by what standards
// said; nothing when there may be one later.
func hopeless(said string) string {
	switch {
	case strings.Contains(said, "free minutes") && strings.Contains(said, "used up"):
		return "This month's free GitHub minutes for private repositories are used up"
	case strings.Contains(said, "cannot start a machine"):
		return "This repository can't start GitHub's machines yet"
	}
	return ""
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
