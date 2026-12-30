package devrexd

import (
	"cmp"
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/rex"
)

// kept is what is written down of a session.
type kept struct {
	ID        string       `json:"id"`
	Agent     string       `json:"agent"`
	Title     string       `json:"title"`
	Named     bool         `json:"named,omitempty"` // by the user, or by the agent: not made from the first words any more
	First     string       `json:"first,omitempty"` // the first message
	Place     string       `json:"place"`
	Repo      string       `json:"repo,omitempty"`
	Dir       string       `json:"dir"`              // where it works
	Branch    string       `json:"branch,omitempty"` // of its own copy
	Base      string       `json:"base,omitempty"`   // the commit it began at
	New       bool         `json:"new,omitempty"`    // the branch was made for it
	Net       int          `json:"net,omitempty"`    // its network, from 1
	Port      int          `json:"port,omitempty"`   // where its agent's own server listens
	Secret    string       `json:"secret,omitempty"` // and what it asks for
	Started   int64        `json:"started"`
	Ended     int64        `json:"ended,omitempty"`
	Model     string       `json:"model,omitempty"`
	Effort    string       `json:"effort,omitempty"`
	Terminal  rex.Terminal `json:"terminal"`
	Thread    string       `json:"thread,omitempty"` // what the agent calls this conversation
	Script    string       `json:"script,omitempty"` // where it writes it
	Artifacts []string     `json:"docs,omitempty"`
	Artifact  string       `json:"doc,omitempty"`
	Plan      bool         `json:"plan,omitempty"`
	State     string       `json:"state"`
	Status    string       `json:"status"`
	Resumes   int64        `json:"resumes,omitempty"`
	Tokens    int64        `json:"tokens,omitempty"`
	Schedule  string       `json:"schedule,omitempty"`
	Here      bool         `json:"here,omitempty"`  // its user lets heavy work run on devbox when GitHub has no machine
	Skips     bool         `json:"skips,omitempty"` // and has it skipped where GitHub cannot have one
	Asks      *asking      `json:"asks,omitempty"`  // what it asks now, where nothing else has it written down
}

// asking is a question as Claude Code's hook says it.
type asking struct {
	ID    string         `json:"id"`
	Input map[string]any `json:"input"`
}

type session struct {
	d    *Daemon
	chat *chat
	bot  agent

	mu      sync.Mutex
	k       kept
	ask     *devapi.Ask
	preview [][]devapi.Piece
	curve   [curveLong]int
	stop    context.CancelFunc // ends what follows its agent
	// closed when what followed its agent last has ended
	followed chan struct{}
	closing  bool
	turn     int64  // when the agent's turn began
	pending  bool   // its change is told soon
	files    string // a plain terminal's: what runs in it
	word     string // what devbox was last told it does, and at which uptime that began
	wordAt   int64

	first    *message            // what is said once its agent is there
	size     [2]int              // of its terminal
	pictures map[string][]string // of the messages sent from a page
	subs     map[string]string   // what its agent calls the ones it started
	counting bool
	argv     []string // what a terminal runs instead of a shell
	after    func()   // once that has ended
}

const (
	curveLong = 30
	curveEach = 10 * time.Second
)

func newID() string {
	var b [16]byte
	_, _ = rand.Read(b[:])
	b[6], b[8] = b[6]&0x0f|0x40, b[8]&0x3f|0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[:4], b[4:6], b[6:8], b[8:10], b[10:])
}

func (d *Daemon) newSession(k kept) *session {
	s := &session{d: d, k: k, turn: k.Started}
	s.chat = newChat(s.changed)
	s.chat.hired = func() { s.d.lookAfter(s) }
	switch k.Agent {
	case devapi.Claude:
		s.bot = &claude{s: s}
	case devapi.Codex:
		s.bot = &codex{s: s}
	case devapi.OpenCode:
		s.bot = &openCode{s: s}
	}
	return s
}

// shape is the session as the pages read it.
func (s *session) shape() devapi.Session {
	s.mu.Lock()
	defer s.mu.Unlock()
	k := &s.k
	out := devapi.Session{
		ID: k.ID, Agent: k.Agent, Title: k.Title, Place: k.Place, State: k.State, Status: k.Status, Started: k.Started,
		Preview: s.preview, Activity: s.curveNow(), Ask: s.ask, Artifacts: k.Artifacts, Artifact: k.Artifact, Repo: k.Repo, Branch: k.Branch, Resumes: k.Resumes,
	}
	if k.State == devapi.Stopped {
		out.Ended = k.Ended
	}
	if out.Preview == nil {
		out.Preview = [][]devapi.Piece{}
	}
	if out.Artifacts == nil {
		out.Artifacts = []string{}
	}
	if k.Agent == devapi.Plain {
		out.Note = cmp.Or(s.files, "bash")
	}
	return out
}

// curveNow is the last five minutes' output, 0 to 100, against the most of them.
func (s *session) curveNow() []int {
	most := 1
	for _, v := range s.curve {
		most = max(most, v)
	}
	out := make([]int, curveLong)
	for i, v := range s.curve {
		if v > 0 {
			out[i] = max(4, v*100/most)
		}
	}
	return out
}

// changed tells the pages, a moment later and once for everything that changed meanwhile.
func (s *session) changed() {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.pending || s.closing {
		return
	}
	s.pending = true
	time.AfterFunc(min(80*time.Millisecond, s.d.o.Quick), func() {
		s.mu.Lock()
		s.pending = false
		over := s.closing
		s.mu.Unlock()
		if over || s.d.ctx.Err() != nil {
			return
		}
		s.look()
		s.d.say("session", s.shape())
	})
}

// keep changes what is written down of a session, and tells the pages.
func (s *session) keep(change func(k *kept)) {
	s.mu.Lock()
	change(&s.k)
	data, err := json.Marshal(s.k)
	id, started := s.k.ID, s.k.Started
	s.mu.Unlock()
	if err == nil {
		_, err = s.d.db.ExecContext(s.d.ctx, `INSERT INTO sessions (id, started, body) VALUES (?1, ?2, ?3) ON CONFLICT (id) DO UPDATE SET body = ?3`, id, started, string(data))
	}
	if err != nil && s.d.ctx.Err() == nil {
		s.d.log.Warn("a session was not written down", "session", id, "error", err)
	}
	s.changed()
}

func (s *session) now() kept {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.k
}

// stands says how the session stands now.
func (s *session) stands(state, status string) {
	s.mu.Lock()
	same := s.k.State == state && s.k.Status == status
	was := s.k.State
	if state == devapi.Working && was != devapi.Working {
		s.turn = s.d.now()
	}
	s.mu.Unlock()
	if same {
		return
	}
	s.keep(func(k *kept) {
		k.State, k.Status = state, status
		if state != devapi.Paused {
			k.Resumes = 0
		}
	})
	if was != state {
		s.d.wrote()
	}
}

// asks says that the session waits for the user, or (nil) that it does not any more.
func (s *session) asks(a *devapi.Ask) {
	s.mu.Lock()
	s.ask = a
	s.mu.Unlock()
	if a != nil && !a.Stopped {
		if s.now().State != devapi.Asking && len(a.Questions) > 0 {
			s.needs(a.Questions[0].Text)
		}
		s.stands(devapi.Asking, "Waiting on you")
	}
	s.changed()
}

func (s *session) asked() *devapi.Ask {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.ask
}

// look makes what the session's card shows from its chat: the last things it did and said.
func (s *session) look() {
	if s.bot == nil {
		return
	}
	s.chat.mu.Lock()
	lines := [][]devapi.Piece{}
	add := func(p ...devapi.Piece) { lines = append(lines, p) }
	for i := len(s.chat.items) - 1; i >= 0 && len(lines) < 3; i-- {
		it := s.chat.items[i]
		switch it.K {
		case "say":
			text := strings.TrimSpace(it.Text)
			if text != "" {
				add(devapi.Piece{short(text[strings.LastIndexByte(text, '\n')+1:], 60)})
			}
		case "tools":
			for j := len(it.Tools) - 1; j >= 0 && len(lines) < 3; j-- {
				t := it.Tools[j]
				switch arg := " " + short(t.Arg, 52); {
				case t.Failed:
					add(devapi.Piece{"✕ " + t.Name, "bad"}, devapi.Piece{arg})
				case t.Ms == nil && !t.Stopped && t.Said == "":
					add(devapi.Piece{"▸", "ok"}, devapi.Piece{arg + "…"})
				case t.Name == "Run":
					add(devapi.Piece{"$", "dim"}, devapi.Piece{arg})
				default:
					add(devapi.Piece{t.Name, "dim"}, devapi.Piece{arg})
				}
			}
		case "ask":
			if it.Ask != nil && len(it.Ask.Questions) > 0 {
				add(devapi.Piece{"? " + short(it.Ask.Questions[0].Text, 56), "ask"})
			}
		case "note", "dead":
			if it.Text != "" {
				add(devapi.Piece{short(it.Text, 60), "dim"})
			}
		case "you":
			add(devapi.Piece{"you", "dim"}, devapi.Piece{" " + short(it.Text, 52)})
		}
	}
	s.chat.mu.Unlock()
	slices.Reverse(lines)
	s.mu.Lock()
	s.preview = lines
	s.mu.Unlock()
}

func short(s string, n int) string {
	s = squeeze(s)
	if r := []rune(s); len(r) > n {
		return strings.TrimRight(string(r[:n-1]), " ") + "…"
	}
	return s
}

// titled is a title from the first words of a message, until the agent or the user gives one.
func titled(text string) string {
	line, _, _ := strings.Cut(strings.TrimSpace(text), "\n")
	line = strings.TrimSpace(line)
	if i := strings.IndexAny(line, ".?!"); i > 8 {
		line = line[:i]
	}
	r := []rune(line)
	if len(r) <= 42 {
		return cmp.Or(line, "New session")
	}
	cut := string(r[:42])
	if i := strings.LastIndexByte(cut, ' '); i > 20 {
		cut = cut[:i]
	}
	return cut + "…"
}

func (d *Daemon) session(id string) (*session, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	if s := d.sessions[id]; s != nil {
		return s, nil
	}
	return nil, gone("The session")
}

func (d *Daemon) open() []*session {
	d.mu.Lock()
	defer d.mu.Unlock()
	out := make([]*session, 0, len(d.order))
	for i := len(d.order) - 1; i >= 0; i-- { // the newest first
		if s := d.sessions[d.order[i]]; s != nil {
			out = append(out, s)
		}
	}
	return out
}

func (d *Daemon) add(s *session) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.sessions[s.k.ID] = s
	d.order = append(d.order, s.k.ID)
}

// restore finds the sessions that were open when devrexd last ran.
func (d *Daemon) restore(ctx context.Context) error {
	rows, err := d.db.QueryContext(ctx, `SELECT body FROM sessions WHERE ended IS NULL ORDER BY started`)
	if err != nil {
		return err
	}
	defer rows.Close() //nolint:errcheck // read to its end
	for rows.Next() {
		var data string
		var k kept
		if err := rows.Scan(&data); err != nil {
			return err
		}
		if json.Unmarshal([]byte(data), &k) == nil {
			d.add(d.newSession(k))
		}
	}
	return rows.Err()
}

// attachAll follows every open session again after Rex was connected (again).
func (d *Daemon) attachAll(ctx context.Context) {
	for _, s := range d.open() {
		k := s.now()
		if s.bot != nil && k.Net > 0 && d.docker != nil {
			if err := d.docker.listen(d.ctx, s); err != nil { //nolint:contextcheck // it is there as long as the session is
				d.log.Warn("a session has no Docker", "session", k.ID, "error", err)
			}
		}
		if k.State != devapi.Stopped && k.Terminal.Block != "" {
			s.attach(ctx)
		}
	}
}

// attach follows the session's terminal and its agent.
func (s *session) attach(ctx context.Context) {
	ctx, stop := context.WithCancel(ctx)
	s.mu.Lock()
	if s.stop != nil {
		s.stop()
	}
	s.stop = stop
	before, over := s.followed, make(chan struct{})
	s.followed = over
	s.mu.Unlock()
	s.d.wg.Go(func() { s.watch(ctx) })
	s.d.wg.Go(func() {
		defer close(over)
		if before != nil {
			<-before // one follows an agent at a time, also after a resume
		}
		if s.bot != nil {
			s.bot.follow(ctx)
		}
	})
}

func (s *session) detach() {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.stop != nil {
		s.stop()
		s.stop = nil
	}
}

// dir is the session's own directory: its scratch, and what its programs are told.
func (d *Daemon) dir(id string) string { return filepath.Join(d.o.State, "sessions", id) }

var branchSafe = regexp.MustCompile(`[^a-z0-9]+`)

// slug is a branch's name from what the work is.
func slug(text string) string {
	words := strings.FieldsFunc(branchSafe.ReplaceAllString(strings.ToLower(titled(text)), " "), func(r rune) bool { return r == ' ' })
	name := strings.Join(words[:min(len(words), 6)], "-")
	return cmp.Or(name, "session")
}

func (d *Daemon) list(w http.ResponseWriter, _ *http.Request) error {
	out := []devapi.Session{}
	for _, s := range d.open() {
		out = append(out, s.shape())
	}
	return ok(w, out)
}

func (d *Daemon) one(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	return ok(w, s.shape())
}

func (d *Daemon) start(w http.ResponseWriter, r *http.Request) error {
	var a devapi.Start
	if err := body(r, &a); err != nil {
		return err
	}
	s, err := d.begin(r.Context(), a, r.Header.Get("X-Devbox-Schedule"))
	if err != nil {
		return err
	}
	return ok(w, map[string]string{"id": s.k.ID})
}

// begin makes a session: its place in the list at once, and its copy, its world and its agent
// behind that.
func (d *Daemon) begin(ctx context.Context, a devapi.Start, schedule string) (*session, error) {
	switch a.Agent {
	case devapi.Claude, devapi.Codex, devapi.OpenCode, devapi.Plain:
	default:
		return nil, wrong("There is no such agent.")
	}
	repo := ""
	if a.Repo != "" && a.Repo != "devbox" || a.Repo == "devbox" && isDir(filepath.Join(d.o.Code, "devbox")) {
		if repo = a.Repo; filepath.Base(repo) != repo || !isDir(filepath.Join(d.o.Code, repo)) {
			return nil, wrong(repo + " is not on devbox.")
		}
	}
	if _, err := d.rexNow(ctx); err != nil {
		return nil, err
	}
	k := kept{
		ID: newID(), Agent: a.Agent, First: a.Text, Title: cmp.Or(a.Title, titled(a.Text)), Named: a.Title != "", Place: cmp.Or(repo, "devbox"), Repo: repo,
		Started: d.now(), Model: a.Model, Effort: a.Effort, State: devapi.Working, Status: "Starting", Plan: a.Plan, Schedule: schedule,
	}
	if a.Agent == devapi.Plain {
		k.Repo, k.Title, k.State, k.Status = "", "~/code", devapi.Idle, "Idle"
		k.Dir, k.Place = d.o.Code, "devbox"
		if repo != "" {
			k.Dir, k.Place, k.Title = filepath.Join(d.o.Code, repo), repo, "~/code/"+repo
		}
	}
	if a.Artifact != "" {
		k.Artifacts, k.Artifact = []string{a.Artifact}, a.Artifact
	}
	s := d.newSession(k)
	first := message{id: "first", text: a.Text, images: d.uploaded(a.Images), plan: a.Plan, artifact: a.Artifact}
	if s.bot != nil {
		s.chat.put(devapi.Item{ID: first.id, K: "you", Text: a.Text, Images: a.Images})
	}
	d.add(s)
	s.keep(func(*kept) {})
	d.wg.Go(func() {
		if err := s.make(d.ctx, a.Branch, first); err != nil && d.ctx.Err() == nil {
			d.log.Warn("a session did not start", "session", k.ID, "error", err)
			s.failed("It did not start: " + err.Error())
		}
	})
	return s, nil
}

func isDir(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.IsDir()
}

// failed says why there is no agent, in the chat and on the card.
func (s *session) failed(text string) {
	if s.bot != nil {
		s.chat.put(devapi.Item{ID: "dead-" + newID()[:8], K: "dead", Agent: s.k.Agent, At: s.d.now(), Text: text})
	}
	s.keep(func(k *kept) {
		k.State, k.Status, k.Ended = devapi.Stopped, "Did not start", s.d.now()
	})
}

// make gives the session its copy and its world, and starts its program.
func (s *session) make(ctx context.Context, branch string, first message) error {
	if s.bot != nil {
		if err := s.copy(ctx, branch); err != nil {
			return err
		}
		if err := s.world(ctx); err != nil {
			return err
		}
	}
	if err := os.MkdirAll(filepath.Join(s.d.dir(s.k.ID), "tmp"), 0o700); err != nil {
		return err
	}
	return s.launch(ctx, first, false)
}

// launch starts the session's program in a terminal of Rex's.
func (s *session) launch(ctx context.Context, first message, resume bool) error {
	k := s.now()
	p := plan{Dir: k.Dir, Env: s.env(k), servers: s.d.servers(ctx)}
	if s.bot == nil {
		p.Args = s.argv
	}
	if s.bot != nil {
		if err := s.bot.start(ctx, &p, first, resume); err != nil {
			return err
		}
		if k.Net > 0 {
			p.Enter = s.d.o.World.Enter(k.Net, nil)
		}
	}
	data, err := json.Marshal(p)
	if err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(s.d.dir(k.ID), planFile), data, 0o600); err != nil {
		return err
	}
	c, err := s.d.rexNow(ctx)
	if err != nil {
		return err
	}
	if k.Terminal.Session != "" {
		// The old terminal's end is not this session's any more.
		s.keep(func(k *kept) { k.Terminal = rex.Terminal{} })
		_ = c.Destroy(ctx, k.Terminal.Session)
	}
	t, err := c.New(ctx, rex.Start{
		Label: "devrex-" + k.ID[:8], Command: []string{s.d.o.Self, "session", s.d.dir(k.ID)}, Dir: k.Dir, Cols: 120, Rows: 36, Stay: s.bot != nil,
	})
	if err != nil {
		return err
	}
	s.keep(func(k *kept) { k.Terminal, k.Ended = t, 0 })
	s.d.caughtUp(t.Block)
	s.attach(s.d.ctx) //nolint:contextcheck // it is followed as long as devrexd runs
	return nil
}

// env is what every program of a session finds.
func (s *session) env(k kept) map[string]string {
	if s.bot == nil {
		// A plain terminal is one of the user's own: its shell makes it a session of devbox's
		// (`devbox session env`), with its temporary files, its cleanup and the sleep's warning.
		env := maps.Clone(s.d.o.Env)
		if env == nil {
			env = map[string]string{}
		}
		env["DEVREXD_SOCKET"] = s.d.o.Socket
		return env
	}
	dir := s.d.dir(k.ID)
	tmp := filepath.Join(dir, "tmp")
	env := map[string]string{
		"DEVREX_SESSION": k.ID, "DEVREXD_SOCKET": s.d.o.Socket,
		"DEVBOX_SESSION": k.ID, "DEVBOX_SESSION_DIR": dir,
		"TMPDIR": tmp, "TMP": tmp, "TEMP": tmp, "PYTHONPYCACHEPREFIX": filepath.Join(dir, "pycache"),
		"COMPOSE_PROJECT_NAME": composeName(k),
	}
	if s.d.docker != nil {
		env["DOCKER_HOST"] = "unix://" + s.d.docker.socket(k.ID)
	}
	maps.Copy(env, s.d.o.Env)
	return env
}

func composeName(k kept) string {
	return strings.Trim(branchSafe.ReplaceAllString(strings.ToLower(cmp.Or(k.Repo, "work")), "-"), "-")
}

// alone waits for its turn in a repository, and gives what ends it: two sessions that begin at once
// would find the same name for their branch free.
func (d *Daemon) alone(repo string) func() {
	turn, _ := d.trees.LoadOrStore(repo, &sync.Mutex{})
	turn.(*sync.Mutex).Lock()
	return turn.(*sync.Mutex).Unlock
}

// copy gives the session its own worktree of its repository.
func (s *session) copy(ctx context.Context, branch string) error {
	k := s.now()
	place := filepath.Join(s.d.o.Work, k.ID[:8])
	if k.Repo == "" {
		if err := os.MkdirAll(place, 0o700); err != nil {
			return err
		}
		s.keep(func(k *kept) { k.Dir = place })
		return nil
	}
	repo, dir := filepath.Join(s.d.o.Code, k.Repo), filepath.Join(place, k.Repo)
	if err := os.MkdirAll(place, 0o700); err != nil {
		return err
	}
	defer s.d.alone(repo)()
	fresh := branch == ""
	if fresh {
		from, err := s.d.git(ctx, repo, "rev-parse", "--verify", "--quiet", "origin/HEAD")
		if err != nil {
			if from, err = s.d.git(ctx, repo, "rev-parse", "HEAD"); err != nil {
				return fmt.Errorf("%s has no commit to start from: %w", k.Repo, err)
			}
		}
		name := slug(k.Title)
		for i := 2; ; i++ {
			if _, err := s.d.git(ctx, repo, "rev-parse", "--verify", "--quiet", "refs/heads/"+name); err != nil {
				if _, err := s.d.git(ctx, repo, "rev-parse", "--verify", "--quiet", "refs/remotes/origin/"+name); err != nil {
					break
				}
			}
			name = fmt.Sprintf("%s-%d", slug(k.Title), i)
		}
		branch = name
		if _, err := s.d.git(ctx, repo, "worktree", "add", "--quiet", "--no-track", "-b", branch, dir, from); err != nil {
			return err
		}
	} else if err := s.d.onBranch(ctx, repo, dir, branch); err != nil {
		return err
	}
	base, err := s.d.git(ctx, dir, "rev-parse", "HEAD")
	if err != nil {
		return err
	}
	s.keep(func(k *kept) { k.Dir, k.Branch, k.Base, k.New = dir, branch, base, fresh })
	return nil
}

// onBranch makes a worktree on a branch that exists: here, on GitHub, or in another worktree,
// in which case git's own rule of one worktree for a branch is put aside, as two agents on one
// branch is what was asked for.
func (d *Daemon) onBranch(ctx context.Context, repo, dir, branch string) error {
	_, _ = d.git(ctx, repo, "fetch", "--quiet", "origin", branch)
	if _, err := d.git(ctx, repo, "rev-parse", "--verify", "--quiet", "refs/heads/"+branch); err != nil {
		if _, err := d.git(ctx, repo, "worktree", "add", "--quiet", "--track", "-b", branch, dir, "origin/"+branch); err != nil {
			return fmt.Errorf("there is no branch %s: %w", branch, err)
		}
		return nil
	}
	if _, err := d.git(ctx, repo, "worktree", "add", "--quiet", dir, branch); err == nil {
		return nil
	}
	_, err := d.git(ctx, repo, "worktree", "add", "--quiet", "--force", dir, branch)
	return err
}

// world gives the session a network of its own.
func (s *session) world(ctx context.Context) error {
	s.d.mu.Lock()
	used := map[int]bool{}
	for _, l := range s.d.leaving {
		used[l.net] = true // it is removed in a moment, whoever would have it by then
	}
	for _, o := range s.d.sessions {
		o.mu.Lock()
		used[o.k.Net] = true
		o.mu.Unlock()
	}
	n := 1
	for used[n] {
		n++
	}
	s.mu.Lock()
	if s.k.Net != 0 {
		n = s.k.Net // it was made before
	}
	s.k.Net = n // taken, before anybody else looks
	s.mu.Unlock()
	s.d.mu.Unlock()
	if err := s.d.o.World.Make(ctx, n); err != nil {
		return fmt.Errorf("its network could not be made: %w", err)
	}
	s.keep(func(*kept) {})
	if s.d.docker != nil {
		return s.d.docker.listen(s.d.ctx, s) //nolint:contextcheck // it is there as long as the session is
	}
	return nil
}

func (d *Daemon) rename(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	var a struct {
		Title string `json:"title"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	if a.Title = short(a.Title, 80); a.Title == "" {
		return wrong("A title needs a word.")
	}
	s.keep(func(k *kept) { k.Title, k.Named = a.Title, true })
	return ok(w, nil)
}

// named takes a title the agent made, while the user gave none.
func (s *session) named(title string) {
	if k := s.now(); k.Named && k.Title != "" || strings.TrimSpace(title) == "" {
		return
	}
	s.keep(func(k *kept) { k.Title, k.Named = short(title, 60), true })
}

func (d *Daemon) closingOf(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	return ok(w, s.loses(r.Context()))
}

// loses is what closing the session loses.
func (s *session) loses(ctx context.Context) devapi.Closing {
	k := s.now()
	out := devapi.Closing{Repo: k.Repo, Branch: k.Branch, Started: []string{}}
	if k.Repo != "" && isDir(k.Dir) {
		if text, err := s.d.git(ctx, k.Dir, "status", "--porcelain", "--untracked-files=all"); err == nil && text != "" {
			out.Files = len(strings.Split(text, "\n"))
		}
		// What no branch of GitHub's has.
		if text, err := s.d.git(ctx, k.Dir, "rev-list", "--count", "HEAD", "--not", "--remotes"); err == nil {
			_, _ = fmt.Sscan(text, &out.Commits)
		}
	}
	out.Started = append(out.Started, s.d.beside(k)...)
	s.chat.mu.Lock()
	if s.chat.head.Machine != nil {
		out.Started = append(out.Started, "a GitHub machine")
	}
	s.chat.mu.Unlock()
	return out
}

func (d *Daemon) end(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	d.close(d.ctx, s) //nolint:contextcheck // what was begun is finished, whoever asked is gone or not
	return ok(w, nil)
}

// close ends a session: it goes from the list at once, and everything it made goes with it.
func (d *Daemon) close(ctx context.Context, s *session) {
	s.mu.Lock()
	if s.closing {
		s.mu.Unlock()
		return
	}
	s.closing = true
	s.mu.Unlock()
	k := s.now()
	d.mu.Lock()
	delete(d.sessions, k.ID)
	d.order = slices.DeleteFunc(d.order, func(id string) bool { return id == k.ID })
	l := &leaving{id: k.ID, net: k.Net, gone: make(chan struct{})}
	d.leaving = append(d.leaving, l)
	d.mu.Unlock()
	k.Ended = d.now()
	d.card(ctx, s, k)
	data, _ := json.Marshal(k)
	if _, err := d.db.ExecContext(ctx, `UPDATE sessions SET ended = ?, body = ? WHERE id = ?`, k.Ended, string(data), k.ID); err != nil {
		d.log.Warn("a closed session was not written down", "session", k.ID, "error", err)
	}
	s.detach()
	if s.after != nil {
		s.after()
	}
	d.say("session", map[string]any{"id": k.ID, "gone": true})
	d.wrote()
	d.wg.Go(func() {
		d.letGo(ctx, k)
		d.clear(ctx, k)
		d.mu.Lock()
		d.leaving = slices.DeleteFunc(d.leaving, func(o *leaving) bool { return o == l })
		d.mu.Unlock()
		close(l.gone)
	})
}

// leaving is a closed session while what it made is taken away, which may take half a minute: its
// network is nobody's until then, and it can't begin again in the middle of it.
type leaving struct {
	id   string
	net  int
	gone chan struct{}
}

// left waits until nothing is being taken away of the session any more.
func (d *Daemon) left(ctx context.Context, id string) error {
	d.mu.Lock()
	its := slices.DeleteFunc(slices.Clone(d.leaving), func(l *leaving) bool { return l.id != id })
	d.mu.Unlock()
	for _, l := range its {
		select {
		case <-l.gone:
		case <-ctx.Done():
			return ctx.Err()
		}
	}
	return nil
}

// clear removes what a session made.
func (d *Daemon) clear(ctx context.Context, k kept) {
	ctx, done := context.WithTimeout(context.WithoutCancel(ctx), 2*time.Minute)
	defer done()
	note := func(what string, err error) {
		if err != nil {
			d.log.Warn("closing a session left something", "session", k.ID, "what", what, "error", err)
		}
	}
	if k.Terminal.Session != "" {
		if c, err := d.rexNow(ctx); err == nil {
			if err := c.Destroy(ctx, k.Terminal.Session); err != nil && !rex.Gone(err) {
				note("its terminal", err)
			}
		}
		d.endPrograms(ctx, k)
	}
	if k.Agent == devapi.Plain {
		note("its scratch", d.removeAll(ctx, k.ID))
		return
	}
	if d.docker != nil {
		note("its containers", d.docker.clear(ctx, k.ID))
	}
	if k.Net > 0 {
		note("its network", d.o.World.Drop(ctx, k.Net))
	}
	if k.Repo != "" {
		repo := filepath.Join(d.o.Code, k.Repo)
		end := d.alone(repo)
		if _, err := d.git(ctx, repo, "worktree", "remove", "--force", "--force", k.Dir); err != nil && isDir(k.Dir) {
			note("its copy", err)
		}
		_, _ = d.git(ctx, repo, "worktree", "prune")
		if k.New && k.Branch != "" {
			_, _ = d.git(ctx, repo, "branch", "-D", k.Branch)
		}
		end()
	}
	if place := filepath.Join(d.o.Work, k.ID[:8]); isDir(place) {
		note("its files", os.RemoveAll(place))
	}
	note("its scratch", d.removeAll(ctx, k.ID))
}

// removeAll removes a session's own directory; what a container wrote there as root goes
// through devbox-root.
func (d *Daemon) removeAll(ctx context.Context, id string) error {
	if err := os.RemoveAll(d.dir(id)); err == nil {
		return nil
	}
	_, err := d.run(ctx, "sudo", "-n", root, "session-remove", id)
	return err
}

// card writes what stays of a session for good, and its words for the search.
func (d *Daemon) card(ctx context.Context, s *session, k kept) {
	if s.bot == nil {
		return
	}
	last, _ := s.chat.last("say")
	s.chat.mu.Lock()
	files := len(s.chat.head.Files)
	s.chat.mu.Unlock()
	c := devapi.Ended{ID: k.ID, Agent: k.Agent, Title: k.Title, Summary: summary(last.Text, k.First), Ended: k.Ended, Took: k.Ended - k.Started, Files: files, Tokens: k.Tokens}
	data, _ := json.Marshal(c)
	_, err := d.db.ExecContext(ctx, `INSERT INTO cards (id, ended, body) VALUES (?1, ?2, ?3) ON CONFLICT (id) DO UPDATE SET ended = ?2, body = ?3`, k.ID, k.Ended, string(data))
	if err == nil {
		_, _ = d.db.ExecContext(ctx, `DELETE FROM words WHERE session = ?`, k.ID)
		_, err = d.db.ExecContext(ctx, `INSERT INTO words (session, text) VALUES (?, ?)`, k.ID, k.Title+"\n"+s.chat.words())
	}
	if err != nil {
		d.log.Warn("a session's card was not kept", "session", k.ID, "error", err)
	}
}

// summary is a session in a line or two: what its agent said last.
func summary(said, first string) string {
	text := squeeze(strings.NewReplacer("**", "", "`", "", "#", "").Replace(cmp.Or(said, first)))
	if len(text) <= 180 {
		return text
	}
	cut := text[:180]
	if i := strings.LastIndex(cut, ". "); i > 60 {
		return cut[:i+1]
	}
	return short(cut, 178)
}

func (d *Daemon) resume(w http.ResponseWriter, r *http.Request) error {
	id := r.PathValue("id")
	s, err := d.session(id)
	if err == nil {
		// Its agent's program ended: it goes on where it was.
		if s.bot == nil || s.now().State != devapi.Stopped {
			return refused("It is running.")
		}
		s.stands(devapi.Working, "Starting")
		if err := s.launch(r.Context(), message{}, true); err != nil {
			s.failed("It did not start again: " + err.Error())
			return err
		}
		return ok(w, map[string]string{"id": id})
	}
	// From the history: it gets a new copy of its branch.
	var data string
	err = d.db.QueryRowContext(r.Context(), `SELECT body FROM sessions WHERE id = ?`, id).Scan(&data)
	if errors.Is(err, sql.ErrNoRows) {
		return gone("Its transcript")
	}
	var k kept
	if err != nil || json.Unmarshal([]byte(data), &k) != nil {
		return cmp.Or(err, gone("Its transcript"))
	}
	branch := k.Branch
	k.State, k.Status, k.Ended, k.Net, k.Terminal, k.Started = devapi.Working, "Starting", 0, 0, rex.Terminal{}, d.now()
	s = d.newSession(k)
	d.add(s)
	if _, err := d.db.ExecContext(r.Context(), `UPDATE sessions SET ended = NULL WHERE id = ?`, id); err != nil {
		return err
	}
	_, _ = d.db.ExecContext(r.Context(), `DELETE FROM cards WHERE id = ?`, id)
	s.keep(func(*kept) {})
	d.wg.Go(func() {
		if err := s.again(d.ctx, branch); err != nil && d.ctx.Err() == nil {
			s.failed("It did not start again: " + err.Error())
		}
	})
	return ok(w, map[string]string{"id": id})
}

func (s *session) again(ctx context.Context, branch string) error {
	if err := s.d.left(ctx, s.k.ID); err != nil {
		return err
	}
	s.mu.Lock()
	over := s.closing
	s.mu.Unlock()
	if over {
		return nil
	}
	if s.k.Repo != "" {
		repo := filepath.Join(s.d.o.Code, s.k.Repo)
		_, _ = s.d.git(ctx, repo, "fetch", "--quiet", "origin")
		if _, err := s.d.git(ctx, repo, "rev-parse", "--verify", "--quiet", "refs/remotes/origin/"+branch); err != nil {
			branch = "" // it never reached GitHub, and went with the session
		}
	}
	if err := s.copy(ctx, branch); err != nil {
		return err
	}
	if err := s.world(ctx); err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Join(s.d.dir(s.k.ID), "tmp"), 0o700); err != nil {
		return err
	}
	return s.launch(ctx, message{}, true)
}

func (d *Daemon) forgetOld(ctx context.Context, before int64) error {
	rows, err := d.db.QueryContext(ctx, `SELECT id, body FROM sessions WHERE ended IS NOT NULL AND ended < ?`, before)
	if err != nil {
		return err
	}
	var old []kept
	for rows.Next() {
		var id, data string
		if err := rows.Scan(&id, &data); err != nil {
			_ = rows.Close()
			return err
		}
		k := kept{ID: id}
		_ = json.Unmarshal([]byte(data), &k)
		old = append(old, k)
	}
	if err := errors.Join(rows.Err(), rows.Close()); err != nil {
		return err
	}
	for _, k := range old {
		if k.Script != "" && strings.HasPrefix(k.Script, d.o.Home) {
			_ = os.RemoveAll(strings.TrimSuffix(k.Script, ".jsonl"))
			_ = os.Remove(k.Script)
		}
		_ = os.RemoveAll(filepath.Join(d.o.Data, "screens", k.ID))
		for _, q := range []string{`DELETE FROM sessions WHERE id = ?`, `DELETE FROM words WHERE session = ?`, `DELETE FROM screens WHERE session = ?`, `DELETE FROM spots WHERE session = ?`} {
			if _, err := d.db.ExecContext(ctx, q, k.ID); err != nil {
				return err
			}
		}
	}
	_, err = d.db.ExecContext(ctx, `DELETE FROM readings WHERE at < ?`, d.o.Now().Add(-30*24*time.Hour).UnixMilli())
	return err
}
