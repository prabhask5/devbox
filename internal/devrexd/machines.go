package devrexd

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Heavy work goes to a machine of GitHub's, so that devbox's memory is for agents. standards has
// them: `standards machine` hires one for the checkout it runs in, sends the files, runs the command
// and gives back its output. Here is only where a command goes, which `devbox machine` (what `qa` is)
// asks, what each took the last time, and which session has a machine now.

const (
	// A command that took this long the last time is heavy, whatever memory it needs.
	heavyMS = 90_000
	// lookEvery is how often a session's machine is asked after.
	lookEvery = 30 * time.Second
)

// Where a command runs.
const (
	onDevbox = "devbox"
	onGitHub = "github"
	onMac    = "mac" // a Mac of GitHub's; the user's own is `mac run`'s
)

// spot is where a command goes, and why.
type spot struct {
	On    string `json:"on"`
	Why   string `json:"why"`
	Heavy bool   `json:"heavy,omitempty"` // for devbox: one of these runs at a time
}

type wants struct {
	On    string `json:"on"` // "" is for devbox to say
	Shell string `json:"shell"`
}

// heavyWords are commands nobody ran here yet that need a machine: whole builds and suites, stacks,
// many browsers, emulators.
var heavyWords = regexp.MustCompile(`(?:^|[\s;&|(])(?:` +
	`cargo\s+(?:build|test|nextest|clippy|bench)|go\s+test\s+(?:\S+\s+)*\./\.\.\.|go\s+build\s+(?:\S+\s+)*\./\.\.\.|` +
	`(?:pnpm|npm|yarn|bun)\s+(?:run\s+|-r\s+|--\S+\s+)*(?:build|test|e2e)\b|(?:npx\s+)?(?:playwright\s+test|vitest\s+run|jest)|` +
	`pytest|tox|docker\s+(?:compose|build|buildx)|make\b|gradle|\./gradlew|mvn|xcodebuild|emulator|standards\s+(?:run|check))`)

// itself are commands that go to GitHub by themselves, with the sign-in that is only here.
var itself = regexp.MustCompile(`(?:^|[\s;&|(])(?:standards\s+(?:machine|iphone|wait)\b|standards\s+run\s.*--on[ =]ci|gh\s)`)

// ofGitHubs reports whether a directory is a copy of a repository of GitHub's.
func (d *Daemon) ofGitHubs(ctx context.Context, dir string) bool {
	url, err := d.git(ctx, dir, "config", "--get", "remote.origin.url") // as it is written, whatever git makes of it
	if err != nil {
		return false
	}
	url = strings.TrimSpace(url)
	for _, front := range []string{"https://github.com/", "git@github.com:", "ssh://git@github.com/"} {
		if strings.HasPrefix(url, front) {
			return true
		}
	}
	return false
}

// choose says where a command goes. What a command needed the last time counts most.
func (d *Daemon) choose(ctx context.Context, k kept, w wants) spot {
	switch w.On {
	case onDevbox, onGitHub, onMac:
		return spot{On: w.On, Why: "you said so"}
	}
	if itself.MatchString(w.Shell) {
		return spot{On: onDevbox, Why: "it needs the sign-in that is here"}
	}
	var memory, ms int64
	_ = d.db.QueryRowContext(ctx, `SELECT memory, ms FROM needs WHERE command = ?`, needKey(k.Repo, w.Shell)).Scan(&memory, &ms)
	free := memoryFree()
	heavy, why := false, "it is small"
	switch {
	case memory > 0 && (memory > free*2/3 || memory > 1<<30 || ms > heavyMS):
		heavy, why = true, fmt.Sprintf("the last time it took %d MB and %d s", memory>>20, ms/1000)
	case memory == 0 && heavyWords.MatchString(w.Shell):
		heavy, why = true, "it is a whole build or suite"
	case memory > 0:
		why = fmt.Sprintf("the last time it took %d MB", memory>>20)
	}
	if !heavy {
		return spot{On: onDevbox, Why: why}
	}
	if err := d.mayHaveMachine(ctx, k); err != nil {
		return spot{On: onDevbox, Why: why + ", but " + err.Error(), Heavy: true}
	}
	return spot{On: onGitHub, Why: why}
}

func needKey(repo, shell string) string {
	return repo + "\x00" + strings.Join(strings.Fields(shell), " ")
}

func memoryFree() int64 {
	data, _ := os.ReadFile("/proc/meminfo")
	for line := range strings.Lines(string(data)) {
		if rest, ok := strings.CutPrefix(line, "MemAvailable:"); ok {
			kb, _ := strconv.ParseInt(strings.TrimSpace(strings.TrimSuffix(strings.TrimSpace(rest), "kB")), 10, 64)
			return kb << 10
		}
	}
	return 0
}

// mayHaveMachine says why a session cannot have a machine, or nothing. Whether there is one now, and
// whether the repository follows the standard, standards says when it is asked for one.
func (d *Daemon) mayHaveMachine(ctx context.Context, k kept) error {
	switch {
	case k.Repo == "" || k.Dir == "":
		return errors.New("this session has no repository")
	case !hasStandards():
		return errNoStandards
	case !d.ofGitHubs(ctx, k.Dir):
		return errors.New("this is no repository of GitHub's")
	}
	return nil
}

var errNoStandards = errors.New("`standards`, which has GitHub's machines, is not on this devbox")

func hasStandards() bool {
	_, err := exec.LookPath("standards")
	return err == nil
}

// needed is what a command took on devbox, for the next time.
func (d *Daemon) needed(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	var v struct {
		Shell  string `json:"shell"`
		Memory int64  `json:"memory"`
		MS     int64  `json:"ms"`
	}
	if err := body(r, &v); err != nil {
		return err
	}
	_, err = d.db.ExecContext(r.Context(), `INSERT INTO needs (command, memory, ms, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (command) DO UPDATE SET memory = ?2, ms = ?3, at = ?4`,
		needKey(s.now().Repo, v.Shell), max(1, v.Memory), v.MS, d.now())
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// whereOf answers where a command goes.
func (d *Daemon) whereOf(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	var want wants
	if err := body(r, &want); err != nil {
		return err
	}
	return ok(w, d.choose(r.Context(), s.now(), want))
}

// machines are the sessions that are looked after because they have a machine, or asked for one.
type machines struct {
	mu sync.Mutex
	of map[string]chan struct{} // by session: a word to look at once
	is map[string]string        // by session and place: standards' word for how it stands
}

// hired is told that a session asks for a machine, or has one now, and says whether one was up a
// moment ago.
func (d *Daemon) hired(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	d.lookAfter(s)
	var v struct {
		On string `json:"on"`
	}
	if err := body(r, &v); err != nil {
		return err
	}
	d.machines.mu.Lock()
	defer d.machines.mu.Unlock()
	return ok(w, map[string]bool{"up": d.machines.is[s.now().ID+" "+v.On] == "ready"})
}

// lookAfter has the page say which machine a session has, until it has none.
func (d *Daemon) lookAfter(s *session) {
	k := s.now()
	if s.bot == nil || k.Repo == "" || !hasStandards() {
		return
	}
	d.machines.mu.Lock()
	defer d.machines.mu.Unlock()
	if now := d.machines.of[k.ID]; now != nil {
		select {
		case now <- struct{}{}:
		default:
		}
		return
	}
	now := make(chan struct{}, 1)
	d.machines.of[k.ID] = now
	d.wg.Go(func() {
		defer func() {
			d.machines.mu.Lock()
			delete(d.machines.of, k.ID)
			delete(d.machines.is, k.ID+" "+onGitHub)
			delete(d.machines.is, k.ID+" "+onMac)
			d.machines.mu.Unlock()
		}()
		since := map[string]int64{}
		// One that was only just asked for is not in standards' list yet.
		for none := 0; none < 3 && !s.over(); {
			if m, err := d.machineOf(k, since); err == nil {
				if m == nil && d.waitOf(k.ID) == nil {
					none++
				} else {
					none = 0
				}
				s.chat.meta(map[string]any{"machine": d.withWait(k, m)})
			}
			next := lookEvery
			if none > 0 || d.waitOf(k.ID) != nil {
				next /= 10
			}
			select {
			case <-d.ctx.Done():
				return
			case <-now:
			case <-time.After(next):
			}
		}
	})
}

// systems are standards' words for them, and a page's.
var systems = []struct{ word, name, on string }{{"linux", "Linux", onGitHub}, {"macos", "macOS", onMac}}

// machineOf is a session's machine as `standards machine list` says it, a line for each system:
// "linux: ready, 1 at work, https://…" or "macos: none". since keeps when each was first seen.
func (d *Daemon) machineOf(k kept, since map[string]int64) (*devapi.Machine, error) {
	ctx, done := context.WithTimeout(d.ctx, time.Minute)
	defer done()
	said, err := d.o.Run.Run(ctx, Command{Dir: k.Dir, Args: []string{"standards", "machine", "list"}})
	if err != nil {
		return nil, err
	}
	var m *devapi.Machine
	for line := range strings.Lines(said) {
		word, how, _ := strings.Cut(strings.TrimSpace(line), ": ")
		for _, system := range systems {
			if word != system.word {
				continue
			}
			state, _, _ := strings.Cut(how, ",")
			d.machines.mu.Lock()
			d.machines.is[k.ID+" "+system.on] = state
			d.machines.mu.Unlock()
			if state == "none" || state == "" {
				delete(since, word)
				delete(since, word+" up")
				continue
			}
			is := devapi.Machine{System: system.name, State: "starting"}
			key := word
			switch state {
			case "ready":
				is.State, key = "up", word+" up"
			case "waits for GitHub":
				is.State = "waits"
			}
			if since[key] == 0 {
				since[key] = d.now()
			}
			is.Since = since[key]
			if m == nil {
				m = &is
				continue
			}
			// Both: the page has room for one, which says that there are two.
			m.System += " and " + is.System
			m.Since = min(m.Since, is.Since)
			if is.State == "up" {
				m.State = is.State
			}
		}
	}
	return m, nil
}

// withWait is a session's machine with the command that waits for one, once it waited a moment.
func (d *Daemon) withWait(k kept, m *devapi.Machine) *devapi.Machine {
	w := d.waitOf(k.ID)
	if w == nil || d.now()-w.since < d.part(shownAfter) || d.comes(k.ID, w, 0) {
		return m
	}
	is := devapi.Machine{System: "Linux", State: "waits", Since: w.since, Step: w.step, Here: w.kept && w.here()}
	if w.On == onMac {
		is.System = "macOS"
	}
	return &is
}

// over reports whether the session is being closed.
func (s *session) over() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.closing
}

// letGo ends a session's machines, before its copy of the repository, by which standards knows them,
// goes. One that cannot be told ends by itself ten minutes after its last command.
func (d *Daemon) letGo(ctx context.Context, k kept) {
	d.machines.mu.Lock()
	if now := d.machines.of[k.ID]; now != nil {
		select {
		case now <- struct{}{}:
		default:
		}
	}
	d.machines.mu.Unlock()
	if k.Repo == "" || !isDir(k.Dir) || !hasStandards() {
		return
	}
	ctx, done := context.WithTimeout(context.WithoutCancel(ctx), 30*time.Second)
	defer done()
	if _, err := d.o.Run.Run(ctx, Command{Dir: k.Dir, Args: []string{"standards", "machine", "stop"}}); err != nil {
		d.log.Warn("a session's machine was not let go", "session", k.ID, "error", err)
	}
}
