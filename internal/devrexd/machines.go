package devrexd

import (
	"cmp"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/machine"
)

// Heavy work goes to a machine of GitHub's that the session has to itself (internal/machine), so
// that devbox's memory is for agents. `devbox machine run` (what `qa run` is) asks here where a
// command goes. devrexd starts the repository's session workflow with the user's own sign-in at
// GitHub, waits for the machine to call, brings the files into step, and has the command's output,
// its exit code, what it changed and its ports come back as if it had run here.

const (
	// sessionWorkflow is the workflow a repository has for it, from standards.
	sessionWorkflow = "session.yml"
	machineIdle     = 10 * time.Minute // without a command, it goes
	machineWait     = 6 * time.Minute  // for a runner
	portsEvery      = 2 * time.Second
	// A command that took this long the last time is heavy, whatever memory it needs.
	heavyMS = 90_000
)

// Where a command runs.
const (
	onDevbox = "devbox"
	onGitHub = "github"
	onMac    = "mac" // a Mac of GitHub's; the user's own is `mac run`'s
)

type machines struct {
	mu  sync.Mutex
	all map[string]*box // by session and system
}

// box is a session's machine, from when it is asked for.
type box struct {
	d       *Daemon
	key     string
	session string
	system  string
	dir     string
	net     int

	there chan struct{} // closed once it is there, or will not be
	gone  chan struct{} // closed when it is let go
	why   error         // it will not be

	mu      sync.Mutex
	id      string
	client  *machine.Client
	facts   machine.Facts
	running int
	used    time.Time
	over    bool
	relay   *relayed
	ports   map[int]net.Listener
	line    chan struct{} // closed when a line is there
}

// spot is where a command goes, and why.
type spot struct {
	On    string `json:"on"`
	Why   string `json:"why"`
	Heavy bool   `json:"heavy,omitempty"` // for devbox: one of these runs at a time
}

type wants struct {
	On    string `json:"on"` // "" is for devbox to say
	Shell string `json:"shell"`
	Dir   string `json:"dir"`
}

// heavyWords are commands nobody ran here yet that need a machine: whole builds and suites, stacks,
// many browsers, emulators.
var heavyWords = regexp.MustCompile(`(?:^|[\s;&|(])(?:` +
	`cargo\s+(?:build|test|nextest|clippy|bench)|go\s+test\s+(?:\S+\s+)*\./\.\.\.|go\s+build\s+(?:\S+\s+)*\./\.\.\.|` +
	`(?:pnpm|npm|yarn|bun)\s+(?:run\s+|-r\s+|--\S+\s+)*(?:build|test|e2e)\b|(?:npx\s+)?(?:playwright\s+test|vitest\s+run|jest)|` +
	`pytest|tox|docker\s+(?:compose|build|buildx)|make\b|gradle|\./gradlew|mvn|xcodebuild|emulator|standards\s+(?:run|check))`)

// repoOf is the repository on GitHub a directory is a copy of.
func (d *Daemon) repoOf(ctx context.Context, dir string) (string, error) {
	url, err := d.git(ctx, dir, "config", "--get", "remote.origin.url") // as it is written, whatever git makes of it
	if err != nil {
		return "", errors.New("this is no repository of GitHub's")
	}
	url = strings.TrimSuffix(strings.TrimSpace(url), ".git")
	for _, front := range []string{"https://github.com/", "git@github.com:", "ssh://git@github.com/"} {
		if name, ok := strings.CutPrefix(url, front); ok && strings.Count(name, "/") == 1 {
			return name, nil
		}
	}
	return "", errors.New("this is no repository of GitHub's")
}

// choose says where a command goes. What a command needed the last time counts most.
func (d *Daemon) choose(ctx context.Context, k kept, w wants) spot {
	switch w.On {
	case onDevbox, onGitHub, onMac:
		return spot{On: w.On, Why: "you said so"}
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

// mayHaveMachine says why a session's repository has no machine, or nothing.
func (d *Daemon) mayHaveMachine(ctx context.Context, k kept) error {
	if k.Repo == "" || k.Dir == "" || k.Net == 0 && d.o.World != (Shared{}) {
		return errors.New("this session has no repository of its own")
	}
	repo, err := d.repoOf(ctx, k.Dir)
	if err != nil {
		return err
	}
	// Asked once a while: a workflow comes with a pull request.
	name := "session-workflow-" + repo
	var known struct {
		Has bool  `json:"has"`
		At  int64 `json:"at"`
	}
	d.fact(name, &known)
	if known.At == 0 || d.now()-known.At > (10*time.Minute).Milliseconds() {
		_, err := d.run(ctx, "gh", "api", "repos/"+repo+"/contents/.github/workflows/"+sessionWorkflow, "--silent")
		known.Has, known.At = err == nil, d.now()
		if err := d.setFact(name, known); err != nil {
			return err
		}
	}
	if !known.Has {
		return errors.New(repo + " has no workflow for a session's machine")
	}
	return nil
}

// machineFor is the session's machine, started if there is none.
func (d *Daemon) machineFor(k kept, system string) *box {
	key := k.ID + "/" + system
	d.machines.mu.Lock()
	defer d.machines.mu.Unlock()
	if b := d.machines.all[key]; b != nil {
		return b
	}
	b := &box{
		d: d, key: key, session: k.ID, system: system, dir: k.Dir, net: k.Net, there: make(chan struct{}), gone: make(chan struct{}), line: make(chan struct{}),
		used: d.o.Now(), ports: map[int]net.Listener{},
	}
	d.machines.all[key] = b
	d.wg.Go(func() { b.start(k) })
	return b
}

// start asks the gateway for a machine's name, GitHub for the machine, and waits for it to call.
func (b *box) start(k kept) {
	d := b.d
	ctx, done := context.WithTimeout(d.ctx, machineWait)
	defer done()
	err := func() error {
		repo, err := d.repoOf(ctx, k.Dir)
		if err != nil {
			return err
		}
		ask := map[string]any{"session": k.ID, "title": k.Title, "repo": repo, "system": b.system}
		text, err := d.run(ctx, "gh", "repo", "view", repo, "--json", "isPrivate,defaultBranchRef", "--jq", `"\(.isPrivate) \(.defaultBranchRef.name)"`)
		if err != nil {
			return fmt.Errorf("GitHub did not answer: %w", err)
		}
		private, branch, _ := strings.Cut(strings.TrimSpace(text), " ")
		if ask["private"] = private != "false"; private != "false" {
			if used, free, ok := d.minutesOf(ctx); ok {
				ask["used"], ask["free"] = used, free
			}
		}
		raw, err := d.viaGateway(ctx, "machine-start", ask)
		if err != nil {
			return err
		}
		var made struct{ ID, Address string }
		if err := json.Unmarshal(raw, &made); err != nil {
			return err
		}
		b.mu.Lock()
		b.id = made.ID
		b.mu.Unlock()
		_, err = d.run(ctx, "gh", "workflow", "run", sessionWorkflow, "--repo", repo, "--ref", branch,
			"-f", "machine="+made.ID, "-f", "address="+made.Address, "-f", "on="+map[string]string{onGitHub: "linux", onMac: "mac"}[b.system], "-f", "version="+d.o.Version)
		if err != nil {
			return fmt.Errorf("GitHub did not start it: %w", err)
		}
		select {
		case <-b.line:
			return nil
		case <-b.gone:
			return errLetGo
		case <-ctx.Done():
			return errors.New("GitHub gave no machine within six minutes")
		}
	}()
	b.why = err
	close(b.there)
	if err != nil {
		b.end(err.Error())
	}
}

var errLetGo = errors.New("the machine was let go")

// minutesOf are the month's minutes of GitHub's machines as GitHub counts them. Not every sign-in
// may ask: then the gateway counts by itself.
func (d *Daemon) minutesOf(ctx context.Context) (used, free int, ok bool) {
	login, err := d.run(ctx, "gh", "api", "user", "--jq", `[.login, .plan.name // "free"] | join(" ")`)
	if err != nil {
		return 0, 0, false
	}
	name, plan, _ := strings.Cut(strings.TrimSpace(login), " ")
	free = map[string]int{"pro": 3000}[plan]
	if free == 0 {
		free = 2000
	}
	now := d.o.Now().UTC()
	// Only what the minutes are taken from: a public repository's are free, and their discount is all of it.
	text, err := d.run(ctx, "gh", "api", fmt.Sprintf("users/%s/settings/billing/usage?year=%d&month=%d", name, now.Year(), int(now.Month())),
		"--jq", `[.usageItems[] | select((.product | ascii_downcase) == "actions" and (.unitType | ascii_downcase) == "minutes") | .quantity * (if (.sku | ascii_downcase | contains("macos")) then 10 elif (.sku | ascii_downcase | contains("windows")) then 2 else 1 end)] | add // 0 | floor`)
	if err != nil {
		return 0, 0, false
	}
	used, err = strconv.Atoi(strings.TrimSpace(text))
	return used, free, err == nil
}

// machineLine is a machine's call, joined here by the gateway, which has checked who it is.
func (d *Daemon) machineLine(w http.ResponseWriter, r *http.Request) error {
	id := r.PathValue("id")
	b := d.machineByID(id)
	if b == nil {
		return problem{http.StatusGone, devapi.CodeGone, "devbox does not need this machine any more."}
	}
	c, err := websocket.Accept(w, r, &websocket.AcceptOptions{CompressionMode: websocket.CompressionDisabled})
	if err != nil {
		return nil //nolint:nilerr // it has answered
	}
	c.SetReadLimit(-1)
	defer c.CloseNow()                                                                   //nolint:errcheck // over either way
	client, err := machine.Connect(websocket.NetConn(d.ctx, c, websocket.MessageBinary)) //nolint:contextcheck // for as long as the machine
	if err != nil {
		d.log.Warn("a machine did not speak", "machine", id, "error", err)
		return nil
	}
	ctx, done := context.WithTimeout(d.ctx, time.Minute) //nolint:contextcheck // as above
	facts, err := client.Facts(ctx)
	done()
	if err != nil {
		client.Bye()
		return nil //nolint:nilerr // it comes again
	}
	b.mu.Lock()
	b.client, b.facts = client, facts
	line := b.line
	b.mu.Unlock()
	close(line)
	d.tellGateway("machine-is", map[string]any{"id": id, "cpus": facts.CPUs, "memory": facts.Memory})
	gone := make(chan struct{})
	go b.watch(client, gone) //nolint:contextcheck // as above
	_ = client.Wait()
	close(gone)
	b.mu.Lock()
	if b.client == client {
		b.client, b.line = nil, make(chan struct{})
	}
	b.mu.Unlock()
	return nil
}

func (d *Daemon) machineByID(id string) *box {
	d.machines.mu.Lock()
	defer d.machines.mu.Unlock()
	for _, b := range d.machines.all {
		b.mu.Lock()
		is := b.id == id && !b.over
		b.mu.Unlock()
		if is {
			return b
		}
	}
	return nil
}

func (d *Daemon) tellGateway(what string, v any) {
	d.wg.Go(func() {
		if _, err := d.viaGateway(d.ctx, what, v); err != nil && d.ctx.Err() == nil {
			d.log.Warn("the gateway was not told", "what", what, "error", err)
		}
	})
}

// watch has the machine's ports on the session's localhost, and lets it go when nothing uses it.
func (b *box) watch(client *machine.Client, gone <-chan struct{}) {
	tick := time.NewTicker(max(portsEvery, b.d.o.Quick))
	defer tick.Stop()
	for {
		select {
		case <-gone:
			return
		case <-b.d.ctx.Done():
			client.Bye()
			return
		case <-tick.C:
		}
		ctx, done := context.WithTimeout(b.d.ctx, 20*time.Second)
		ports, err := client.Ports(ctx)
		done()
		if err != nil {
			continue
		}
		b.listen(ports)
		b.mu.Lock()
		idle := b.running == 0 && len(ports) == 0 && b.d.o.Now().Sub(b.used) > machineIdle
		if len(ports) > 0 {
			b.used = b.d.o.Now() // a server that runs there is in use
		}
		b.mu.Unlock()
		if idle {
			b.end("")
			return
		}
	}
}

// listen has the relay in the session's network listen on what is listened on there.
func (b *box) listen(ports []int) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.over {
		return
	}
	same := len(ports) == len(b.ports)
	for _, p := range ports {
		same = same && b.ports[p] != nil
	}
	if same {
		return
	}
	front := filepath.Join(b.d.o.Runtime, "devrex", b.session[:8]+"-"+b.system)
	if err := os.MkdirAll(filepath.Dir(front), 0o700); err != nil {
		return
	}
	for p, l := range b.ports {
		if !slices.Contains(ports, p) {
			_ = l.Close()
			delete(b.ports, p)
		}
	}
	to := map[string]string{}
	for _, p := range ports {
		socket := fmt.Sprintf("%s-%d.sock", front, p)
		if b.ports[p] == nil {
			_ = os.Remove(socket)
			l, err := net.Listen("unix", socket) //nolint:noctx // for as long as the port
			if err != nil {
				b.d.log.Warn("a machine's port is not here", "port", p, "error", err)
				continue
			}
			_ = os.Chmod(socket, 0o600)
			b.ports[p] = l
			go b.pass(l, p)
		}
		to[strconv.Itoa(p)] = socket
	}
	if b.relay == nil {
		relay, err := startRelay(b.d.o.World, b.net, b.d.o.Self, front+".ports", b.d.log)
		if err != nil {
			b.d.log.Warn("a machine's ports are not on the session's localhost", "session", b.session, "error", err)
			return
		}
		b.relay = relay
	}
	b.relay.set("machine", to)
}

func (b *box) pass(l net.Listener, port int) {
	for {
		c, err := l.Accept()
		if err != nil {
			return
		}
		go func() {
			b.mu.Lock()
			client := b.client
			b.mu.Unlock()
			if client == nil {
				_ = c.Close()
				return
			}
			far, err := client.Dial(port)
			if err != nil {
				_ = c.Close()
				return
			}
			machine.Splice(c, far)
		}()
	}
}

// end lets a machine go. why is what went wrong, for the log.
func (b *box) end(why string) {
	d := b.d
	d.machines.mu.Lock()
	if d.machines.all[b.key] == b {
		delete(d.machines.all, b.key)
	}
	d.machines.mu.Unlock()
	b.mu.Lock()
	if b.over {
		b.mu.Unlock()
		return
	}
	b.over = true
	close(b.gone)
	id, client, relay := b.id, b.client, b.relay
	for _, l := range b.ports {
		_ = l.Close()
	}
	b.mu.Unlock()
	if relay != nil {
		relay.end()
	}
	if client != nil {
		client.Bye()
	}
	level := slog.LevelInfo
	if why != "" {
		level = slog.LevelWarn
	}
	d.log.Log(d.ctx, level, "a machine is let go", "machine", id, "session", b.session, "why", cmp.Or(why, "nothing uses it"))
	if id != "" {
		d.tellGateway("machine-over", map[string]any{"id": id})
	}
}

func (d *Daemon) dropMachine(w http.ResponseWriter, r *http.Request) error {
	if b := d.machineByID(r.PathValue("id")); b != nil {
		b.end("the user stopped it") //nolint:contextcheck // the gateway is told whoever asked
	}
	return ok(w, nil)
}

// endMachines lets go of a session's.
func (d *Daemon) endMachines(session string) {
	d.machines.mu.Lock()
	var mine []*box
	for _, b := range d.machines.all {
		if b.session == session {
			mine = append(mine, b)
		}
	}
	d.machines.mu.Unlock()
	for _, b := range mine {
		b.end("")
	}
}

// up is the machine once it is there. say hears that it takes a while.
func (b *box) up(ctx context.Context, say func(string)) (*machine.Client, error) {
	b.mu.Lock()
	client, line := b.client, b.line
	b.mu.Unlock()
	if client != nil {
		return client, nil
	}
	select {
	case <-b.there:
		if b.why != nil {
			return nil, b.why
		}
		say("on " + b.system + ": its line broke, and comes back by itself")
	default:
		say("on " + b.system + ": starting a machine, which takes about a minute")
	}
	limit := time.NewTimer(machineWait)
	defer limit.Stop()
	select {
	case <-line:
	case <-b.gone:
		select {
		case <-b.there:
			if b.why != nil {
				return nil, b.why
			}
		default:
		}
		return nil, errLetGo
	case <-limit.C:
		b.end("its line did not come back")
		return nil, errors.New("the machine did not come")
	case <-ctx.Done():
		return nil, ctx.Err()
	}
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.client == nil {
		return nil, errors.New("the machine's line broke")
	}
	return b.client, nil
}

// use counts who works on it, so that it stays.
func (b *box) use(n int) {
	b.mu.Lock()
	b.running += n
	b.used = b.d.o.Now()
	b.mu.Unlock()
}

// The line between `devbox machine run` and devrexd: frames of a first byte that says what they are.
const (
	frameOut  = 1 // to its standard output
	frameErr  = 2 // to its standard error
	frameSay  = 3 // of devbox's, for its standard error
	frameExit = 4 // four bytes: the code
	frameHere = 5 // it runs on devbox, by the program itself; a byte 1 after it: a heavy one
)

type frames struct {
	ctx  context.Context //nolint:containedctx // of one connection
	c    *websocket.Conn
	kind byte
}

func (f frames) Write(p []byte) (int, error) {
	return len(p), f.c.Write(f.ctx, websocket.MessageBinary, append([]byte{f.kind}, p...))
}

// runOn is the other end of `devbox machine run`.
func (d *Daemon) runOn(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	c, err := websocket.Accept(w, r, nil)
	if err != nil {
		return nil //nolint:nilerr // it has answered
	}
	defer c.CloseNow() //nolint:errcheck // over either way
	c.SetReadLimit(1 << 20)
	_, data, err := c.Read(r.Context())
	if err != nil {
		return nil //nolint:nilerr // whoever asked is gone
	}
	var want wants
	if json.Unmarshal(data, &want) != nil {
		return nil
	}
	ctx := c.CloseRead(r.Context()) // the program that asked ends: so does what it runs
	say := func(text string) { _, _ = io.WriteString(frames{ctx, c, frameSay}, text) }
	k := s.now()
	at := d.choose(ctx, k, want)
	if at.On == onDevbox {
		if want.On == "" {
			say("on devbox: " + at.Why)
		}
		here := []byte{frameHere, 0}
		if at.Heavy {
			here[1] = 1
		}
		_ = c.Write(ctx, websocket.MessageBinary, here)
		_ = c.Close(websocket.StatusNormalClosure, "")
		return nil
	}
	code, err := d.runThere(ctx, k, at.On, want, c, say)
	switch {
	case ctx.Err() != nil:
		return nil
	case err != nil && want.On == "":
		// It was devbox's own idea: then it runs here.
		say("on devbox after all: " + err.Error())
		_ = c.Write(ctx, websocket.MessageBinary, []byte{frameHere, 1})
	case err != nil:
		say("the machine: " + err.Error())
		code = 125
		fallthrough
	default:
		_ = c.Write(ctx, websocket.MessageBinary, append([]byte{frameExit}, binary.BigEndian.AppendUint32(nil, uint32(code))...))
	}
	_ = c.Close(websocket.StatusNormalClosure, "")
	return nil
}

func (d *Daemon) runThere(ctx context.Context, k kept, on string, want wants, c *websocket.Conn, say func(string)) (int, error) {
	if err := d.mayHaveMachine(ctx, k); err != nil {
		return 0, err
	}
	dir, err := filepath.Rel(k.Dir, cmp.Or(want.Dir, k.Dir))
	if err != nil || !filepath.IsLocal(dir) {
		return 0, errors.New("a machine has this session's repository only, and that directory is not in it")
	}
	b := d.machineFor(k, on) //nolint:contextcheck // it outlives the command
	b.use(1)
	defer b.use(-1)
	client, err := b.up(ctx, say)
	if err != nil {
		return 0, err
	}
	if err := client.Send(ctx, k.Dir); err != nil {
		return 0, fmt.Errorf("the files did not get there: %w", err)
	}
	b.mu.Lock()
	facts := b.facts
	b.mu.Unlock()
	say(fmt.Sprintf("on %s: %s, %d CPUs, %d GB", on, facts.System, facts.CPUs, (facts.Memory+1<<29)>>30))
	code, err := client.Run(ctx, dir, want.Shell, map[string]string{"DEVBOX_MACHINE": on}, frames{ctx, c, frameOut}, frames{ctx, c, frameErr})
	if err != nil {
		return 0, err
	}
	came, kept, err := client.Fetch(ctx, k.Dir)
	if err != nil {
		return code, fmt.Errorf("what it changed did not come back: %w", err)
	}
	if len(came) > 0 {
		say("it changed " + few(came) + ", which are here now")
	}
	if len(kept) > 0 {
		say("it changed " + few(kept) + " too, which changed here meanwhile: what is here stays")
	}
	return code, nil
}

// few names some of many files.
func few(names []string) string {
	if len(names) > 4 {
		return fmt.Sprintf("%s and %d more files", strings.Join(names[:3], ", "), len(names)-3)
	}
	return strings.Join(names, ", ")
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

// whereOf answers where a command would go, for `qa start`.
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
