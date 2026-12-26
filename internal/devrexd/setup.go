package devrexd

import (
	"cmp"
	"context"
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Agents: who is signed in, and what models each has

type agentState struct {
	Kind     string         `json:"kind"`
	SignedIn bool           `json:"signedIn"`
	Plan     string         `json:"plan,omitempty"`
	Models   []devapi.Model `json:"models"`
}

// offered keeps the models an agent said it has, for the sheet that starts the next session.
func (d *Daemon) offered(kind string, models []devapi.Model) {
	var had []devapi.Model
	d.fact("models-"+kind, &had)
	if len(models) == 0 || slices.EqualFunc(had, models, func(a, b devapi.Model) bool { return a.ID == b.ID && a.Name == b.Name }) {
		return
	}
	if d.setFact("models-"+kind, models) == nil {
		d.say("agent", kind)
	}
}

func (d *Daemon) agents(w http.ResponseWriter, r *http.Request) error {
	out := []agentState{}
	for _, kind := range []string{devapi.Claude, devapi.Codex, devapi.OpenCode} {
		a := agentState{Kind: kind, Models: []devapi.Model{}}
		d.fact("models-"+kind, &a.Models)
		a.SignedIn, a.Plan = d.signedIn(r.Context(), kind)
		if kind == devapi.Claude {
			a.Models = claudeModels
		}
		out = append(out, a)
	}
	return ok(w, out)
}

// signedIn asks an agent itself.
func (d *Daemon) signedIn(ctx context.Context, kind string) (in bool, plan string) {
	ctx, done := context.WithTimeout(ctx, 10*time.Second)
	defer done()
	switch kind {
	case devapi.Claude:
		text, _ := d.run(ctx, "", "claude", "auth", "status")
		var v struct {
			In   bool   `json:"loggedIn"`
			Plan string `json:"subscriptionType"`
		}
		_ = json.Unmarshal([]byte(text), &v)
		if v.Plan != "" {
			plan = title(v.Plan) + " plan"
		}
		return v.In, plan
	case devapi.Codex:
		_, err := d.run(ctx, "", "codex", "login", "status")
		return err == nil, ""
	case devapi.OpenCode:
		data, err := os.ReadFile(filepath.Join(d.o.Home, ".local", "share", "opencode", "auth.json")) //nolint:gosec // opencode's own
		var v map[string]json.RawMessage
		return err == nil && json.Unmarshal(data, &v) == nil && len(v) > 0, ""
	}
	return false, ""
}

// signIn opens the agent's own sign-in in a terminal: its page's address and its code stand
// there, and what it wants typed goes there.
func (d *Daemon) signIn(w http.ResponseWriter, r *http.Request) error {
	argv := map[string][]string{
		devapi.Claude: {"claude", "auth", "login"}, devapi.Codex: {"codex", "login", "--device-auth"}, devapi.OpenCode: {"opencode", "auth", "login"},
	}[r.PathValue("kind")]
	if argv == nil {
		return gone("That agent")
	}
	s, err := d.program(r.Context(), "Sign in to "+agentName(r.PathValue("kind")), argv, func() { d.say("agent", r.PathValue("kind")) })
	if err != nil {
		return err
	}
	return ok(w, map[string]string{"session": s.k.ID})
}

// program is a terminal that runs one program and closes with it.
func (d *Daemon) program(ctx context.Context, title string, argv []string, after func()) (*session, error) {
	if _, err := d.rexNow(ctx); err != nil {
		return nil, err
	}
	k := kept{ID: newID(), Agent: devapi.Plain, Title: title, Named: true, Place: "devbox", Dir: d.o.Home, Started: d.now(), State: devapi.Working, Status: "Running " + argv[0]}
	s := d.newSession(k)
	s.argv, s.after = argv, after
	d.add(s)
	s.keep(func(*kept) {})
	if err := s.make(d.ctx, "", message{}); err != nil { //nolint:contextcheck // it runs on after the request
		d.close(d.ctx, s) //nolint:contextcheck // as above
		return nil, err
	}
	return s, nil
}

// Repositories

func (d *Daemon) repos(w http.ResponseWriter, _ *http.Request) error {
	type repo struct {
		Name  string `json:"name"`
		State string `json:"state"`
		Kept  bool   `json:"kept,omitempty"`
	}
	var last struct {
		At    int64 `json:"finished_at"`
		Repos []struct {
			Name   string `json:"name"`
			Status string `json:"status"`
			Detail string `json:"detail"`
		} `json:"repos"`
	}
	if data, err := os.ReadFile(filepath.Join(d.o.State, "last-sync.json")); err == nil {
		_ = json.Unmarshal(data, &last)
	}
	when := ""
	if last.At > 0 {
		when = ", " + ago(d.o.Now().Unix()-last.At)
	}
	said := map[string]repo{}
	for _, r := range last.Repos {
		one := repo{Name: r.Name, State: "Current" + when}
		switch r.Status {
		case "current", "up-to-date", "ok":
		case "updated", "cloned":
			one.State = title(cmp.Or(r.Detail, r.Status)) + when
		default:
			one.State, one.Kept = "Your changes were kept: "+cmp.Or(r.Detail, r.Status), true
		}
		said[r.Name] = one
	}
	out := []repo{}
	dirs, _ := os.ReadDir(d.o.Code)
	for _, e := range dirs {
		if strings.HasPrefix(e.Name(), ".") {
			continue
		}
		if _, err := os.Stat(filepath.Join(d.o.Code, e.Name(), ".git")); err != nil {
			continue
		}
		one, known := said[e.Name()]
		if !known {
			one = repo{Name: e.Name(), State: "Not synced yet"}
		}
		out = append(out, one)
	}
	slices.SortStableFunc(out, func(a, b repo) int { return btoi(b.Kept) - btoi(a.Kept) })
	answer := map[string]any{"repos": out, "docsRepo": nil}
	d.docs.mu.Lock()
	if d.docs.repo != "" {
		answer["docsRepo"] = map[string]any{"name": d.docs.repo, "waiting": d.docs.waiting}
	}
	d.docs.mu.Unlock()
	return ok(w, answer)
}

func (d *Daemon) sync(w http.ResponseWriter, r *http.Request) error {
	_, err := d.run(r.Context(), "", "devbox", "sync")
	d.say("repo", map[string]string{"id": "~"})
	if err != nil {
		return refused("The sync did not finish: " + err.Error())
	}
	return ok(w, nil)
}

// branches are a repository's, the last worked on first, for the sheet that starts a session.
func (d *Daemon) branches(w http.ResponseWriter, r *http.Request) error {
	name := r.PathValue("repo")
	dir := filepath.Join(d.o.Code, name)
	if filepath.Base(name) != name || !isDir(dir) {
		return gone("The repository")
	}
	text, err := d.git(r.Context(), dir, "for-each-ref", "--sort=-committerdate", "--format=%(refname)", "refs/heads", "refs/remotes/origin")
	if err != nil {
		return err
	}
	out, seen := []string{}, map[string]bool{"HEAD": true}
	for ref := range strings.SplitSeq(text, "\n") {
		b := strings.TrimPrefix(strings.TrimPrefix(ref, "refs/heads/"), "refs/remotes/origin/")
		if b != "" && !seen[b] {
			seen[b] = true
			out = append(out, b)
		}
	}
	return ok(w, out)
}
