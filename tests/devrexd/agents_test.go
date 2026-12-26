//go:build agents

package devrexd_test

import (
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/prabhask5/devbox/internal/devapi"
)

func each(t *testing.T, f func(t *testing.T, agent string)) {
	for _, agent := range []string{devapi.Claude, devapi.Codex, devapi.OpenCode} {
		t.Run(agent, func(t *testing.T) { f(t, agent) })
	}
}

func said(l look, k, text string) bool {
	return slices.ContainsFunc(l.Items, func(i devapi.Item) bool { return i.K == k && strings.Contains(i.Text, text) })
}

func step(l look, name, arg string) *devapi.Tool {
	for _, i := range l.Items {
		for _, t := range i.Tools {
			if t.Name == name && strings.Contains(t.Arg, arg) {
				return &t
			}
		}
	}
	return nil
}

func TestAnAgentWorks(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say I will look first\nrun echo from the shell\nwrite new.txt hello\nsay All of it is done"})
		s := h.stands(id, devapi.Idle)
		if s.Branch == "" || s.Branch == "main" || s.Repo != "app" {
			t.Errorf("its branch: %+v", s)
		}
		c := h.chat(id)
		if len(c.Items) == 0 || c.Items[0].K != "you" || c.Items[0].ID != "first" {
			t.Errorf("the first message is not the first:\n%s", c)
		}
		if !said(c, "say", "I will look first") || !said(c, "say", "All of it is done") {
			t.Errorf("its words:\n%s", c)
		}
		if run := step(c, "Run", "echo from the shell"); run == nil || run.Ms == nil || run.Failed || run.Out != "from the shell" {
			t.Errorf("the step: %+v\n%s", run, c)
		}
		h.until("the changed file", 10e9, func() bool {
			c = h.chat(id)
			return len(c.Files) == 1 && c.Files[0].Path == "new.txt" && c.Files[0].Fresh && c.Files[0].Added == 1
		})
		if len(c.Models) == 0 || c.Model == "" {
			t.Errorf("models: %+v, on %q", c.Models, c.Model)
		}
		// A second message, and a third while it works.
		h.must(http.MethodPost, "sessions/"+id+"/messages", map[string]any{"id": "m2", "text": "slow 100\nsay one two three four five six seven eight nine ten eleven twelve\nrun sleep 1\nsay the second is done"}, nil)
		h.stands(id, devapi.Working)
		h.must(http.MethodPost, "sessions/"+id+"/messages", map[string]any{"id": "m3", "text": "say the third is done"}, nil)
		h.until("both to be answered", 40e9, func() bool { c = h.chat(id); return said(c, "say", "the third is done") })
		h.stands(id, devapi.Idle)
		c = h.chat(id)
		for _, m := range []string{"m2", "m3"} {
			if !slices.ContainsFunc(c.Items, func(i devapi.Item) bool { return i.ID == m && i.K == "you" }) {
				t.Errorf("message %s is not there under its own id:\n%s", m, c)
			}
		}
		// Everything goes with it.
		var lost devapi.Closing
		h.must(http.MethodGet, "sessions/"+id+"/closing", nil, &lost)
		if lost.Files != 1 || lost.Commits != 0 {
			t.Errorf("closing would lose %+v", lost)
		}
		h.must(http.MethodDelete, "sessions/"+id, nil, nil)
		h.until("its copy to go", 20e9, func() bool {
			_, err := os.Stat(filepath.Join(h.home, "work", id[:8]))
			return os.IsNotExist(err)
		})
		var past []devapi.Ended
		h.must(http.MethodGet, "history", nil, &past)
		if len(past) != 1 || past[0].Summary != "the third is done" || past[0].Files != 1 {
			t.Errorf("its card: %+v", past)
		}
	})
}
