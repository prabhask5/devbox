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
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Agents: who is signed in, and what models each has

func (d *Daemon) agents(w http.ResponseWriter, r *http.Request) error {
	kinds := []string{devapi.Claude, devapi.Codex, devapi.OpenCode}
	out := make([]devapi.Agent, len(kinds))
	var all sync.WaitGroup
	for i, kind := range kinds {
		all.Go(func() {
			a := devapi.Agent{Kind: kind, Models: d.models(kind)}
			a.SignedIn, a.Plan = d.signedIn(r.Context(), kind)
			out[i] = a
		})
	}
	all.Wait()
	return ok(w, out)
}

// signedIn asks an agent itself.
func (d *Daemon) signedIn(ctx context.Context, kind string) (in bool, plan string) {
	ctx, done := context.WithTimeout(ctx, 10*time.Second)
	defer done()
	switch kind {
	case devapi.Claude:
		text, _ := d.run(ctx, "claude", "auth", "status")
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
		_, err := d.run(ctx, "codex", "login", "status")
		return err == nil, ""
	case devapi.OpenCode:
		data, err := os.ReadFile(filepath.Join(d.o.Home, ".local", "share", "opencode", "auth.json"))
		var v map[string]json.RawMessage
		return err == nil && json.Unmarshal(data, &v) == nil && len(v) > 0, ""
	}
	return false, ""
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
	answer := map[string]any{"repos": out, "artifactsRepo": nil}
	d.artifacts.mu.Lock()
	if d.artifacts.repo != "" {
		answer["artifactsRepo"] = map[string]any{"name": d.artifacts.repo, "waiting": d.artifacts.waiting}
	}
	d.artifacts.mu.Unlock()
	return ok(w, answer)
}

func (d *Daemon) sync(w http.ResponseWriter, r *http.Request) error {
	_, err := d.run(r.Context(), "devbox", "sync")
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
