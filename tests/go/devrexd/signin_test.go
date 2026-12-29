package devrexd_test

import (
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

func (h *harness) agent(kind string) devapi.Agent {
	h.t.Helper()
	var all []devapi.Agent
	h.must(http.MethodGet, "agents", nil, &all)
	i := slices.IndexFunc(all, func(a devapi.Agent) bool { return a.Kind == kind })
	return all[i]
}

// Every agent's models are known before its first session, by their versions.
func TestTheModelsOfEveryAgentAreKnownBeforeASession(t *testing.T) {
	h := start(t)
	if real {
		// What they offer is theirs to say, but not that it has a name, a version and how hard it thinks.
		for _, kind := range []string{devapi.Claude, devapi.Codex} {
			var got []devapi.Model
			h.until("the models of "+kind, time.Minute, func() bool { got = h.agent(kind).Models; return len(got) > 0 })
			t.Logf("%s: %+v", kind, got)
			if !slices.ContainsFunc(got, func(m devapi.Model) bool { return len(m.Efforts) > 1 }) || !slices.ContainsFunc(got, func(m devapi.Model) bool { return m.Default }) {
				t.Errorf("%s: %+v", kind, got)
			}
			for _, m := range got {
				if m.ID == "" || !strings.ContainsAny(m.Name, "0123456789") {
					t.Errorf("%s: %+v", kind, m)
				}
			}
		}
		return
	}
	want := map[string][]devapi.Model{
		devapi.Claude: {
			{ID: "opus", Name: "Opus 5.6", About: "For complex work and everyday tasks", Efforts: []string{"Low", "Medium", "High", "Extra high", "Max"}, Default: true},
			{ID: "sonnet", Name: "Sonnet 5.6", About: "Most efficient for simpler tasks", Efforts: []string{"Low", "Medium", "High", "Extra high", "Max"}},
			{ID: "haiku", Name: "Haiku 5.5", About: "Fastest for quick answers", Efforts: []string{}},
		},
		devapi.Codex: {{ID: "gpt-6.3-astra", Name: "GPT-6.3-Astra", About: "Our strongest model", Efforts: []string{"Low", "Medium", "Extra high"}, Effort: "Medium", Default: true}},
		devapi.OpenCode: {
			{ID: "acme/big-2", Name: "Big 2", About: "Acme", Efforts: []string{"High", "Max"}, Default: true},
			{ID: "acme/small-1", Name: "Small 1", About: "Acme", Efforts: []string{}},
		},
	}
	for kind, models := range want {
		var got []devapi.Model
		h.until("the models of "+kind, 20*time.Second, func() bool { got = h.agent(kind).Models; return len(got) > 0 })
		if len(got) != len(models) {
			t.Fatalf("%s: %+v", kind, got)
		}
		for i, m := range models {
			g := got[i]
			if g.ID != m.ID || g.Name != m.Name || g.About != m.About || g.Effort != m.Effort || g.Default != m.Default || !slices.Equal(g.Efforts, m.Efforts) {
				t.Errorf("%s: %+v, not %+v", kind, g, m)
			}
		}
	}
}

func (h *harness) signs(kind, step string) devapi.SigningIn {
	h.t.Helper()
	var is devapi.SigningIn
	h.until(kind+" to be at "+step, 20*time.Second, func() bool {
		h.must(http.MethodGet, "agents/"+kind+"/in", nil, &is)
		return is.Step == step
	})
	return is
}

func (h *harness) says(kind, text string) {
	h.t.Helper()
	h.must(http.MethodPut, "agents/"+kind+"/in", map[string]string{"text": text}, nil)
}

// A Claude Code that is asked for its models writes ~/.claude.json too, as it was when it began: what
// a new session needs there must not be lost, or it asks for the colours of its terminal first.
func TestAQuestionForModelsTakesNothingFromASession(t *testing.T) {
	if real {
		t.Skip("only a stand-in is slow when it is asked to be")
	}
	h := start(t)
	h.until("the first answers", 10*time.Second, func() bool { return len(h.agent(devapi.Claude).Models) > 0 })
	h.close()
	h.write("slow-offers", "")
	h.write(".claude.json", "{}")
	h.o.Now = func() time.Time { return time.Now().Add(13 * time.Hour) } // it is asked again
	h.open()
	h.until("the question", 10*time.Second, func() bool {
		data, _ := os.ReadFile(filepath.Join(h.home, "slow-offers"))
		return string(data) == "asked"
	})
	h.stands(h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "say hi"}), devapi.Idle)
	time.Sleep(800 * time.Millisecond)
	if data, _ := os.ReadFile(filepath.Join(h.home, ".claude.json")); !strings.Contains(string(data), "hasCompletedOnboarding") {
		t.Fatalf("~/.claude.json: %s", data)
	}
}

func TestSigningInToAnAgentNeedsNoTerminal(t *testing.T) {
	if real {
		t.Skip("nobody is there to sign in")
	}
	h := start(t)
	begin := func(kind string) { h.must(http.MethodPost, "agents/"+kind+"/in", nil, nil) }

	// Claude Code: a page, whose code is brought back.
	h.write("signed-out", "")
	if h.agent(devapi.Claude).SignedIn {
		t.Fatal("it is signed in already")
	}
	begin(devapi.Claude)
	if is := h.signs(devapi.Claude, devapi.SignChoose); len(is.Options) != 2 || is.Options[0].Label != "Claude subscription" {
		t.Fatalf("%+v", is)
	}
	h.says(devapi.Claude, "--claudeai")
	if is := h.signs(devapi.Claude, devapi.SignPage); is.URL != "https://claude.example.com/oauth/authorize?code=true&FAKE" || !is.Takes {
		t.Fatalf("%+v", is)
	}
	h.says(devapi.Claude, "wrong")
	if is := h.signs(devapi.Claude, devapi.SignFailed); is.Text != "That code wasn't accepted. Sign in again to get a new code." {
		t.Fatalf("%+v", is)
	}
	begin(devapi.Claude)
	h.signs(devapi.Claude, devapi.SignChoose)
	h.says(devapi.Claude, "--claudeai")
	h.signs(devapi.Claude, devapi.SignPage)
	h.says(devapi.Claude, "FAKE\n#code") // a phone breaks a long line
	h.signs(devapi.Claude, devapi.SignDone)
	if a := h.agent(devapi.Claude); !a.SignedIn || a.Plan != "Max plan" {
		t.Fatalf("%+v", a)
	}

	// Codex: a code to type on a page, or a key.
	begin(devapi.Codex)
	h.signs(devapi.Codex, devapi.SignChoose)
	h.says(devapi.Codex, "key")
	if is := h.signs(devapi.Codex, devapi.SignType); !is.Secret {
		t.Fatalf("%+v", is)
	}
	h.says(devapi.Codex, "sk-WRONG")
	if is := h.signs(devapi.Codex, devapi.SignFailed); is.Text != "That key is not one of OpenAI's" {
		t.Fatalf("%+v", is)
	}
	begin(devapi.Codex)
	h.signs(devapi.Codex, devapi.SignChoose)
	h.says(devapi.Codex, "chatgpt")
	if is := h.signs(devapi.Codex, devapi.SignPage); is.URL != "https://auth.example.com/codex/device" || is.Code != "ABCD-12345" || is.Takes {
		t.Fatalf("%+v", is)
	}
	h.write("typed-the-code", "")
	h.signs(devapi.Codex, devapi.SignDone)
	if !h.agent(devapi.Codex).SignedIn {
		t.Fatal("Codex is not signed in")
	}

	// OpenCode: whose models, how, and what that provider wants to know.
	begin(devapi.OpenCode)
	is := h.signs(devapi.OpenCode, devapi.SignChoose)
	if names := []string{is.Options[0].Label, is.Options[1].Label, is.Options[2].Label, is.Options[3].Label}; !slices.Equal(names, []string{"Anthropic", "GitHub Copilot", "Acme", "Zeta"}) || is.Options[2].Note != "Signed in" {
		t.Fatalf("%+v", is.Options)
	}
	h.says(devapi.OpenCode, "acme")
	h.until("how", 10*time.Second, func() bool { is = h.signs(devapi.OpenCode, devapi.SignChoose); return is.Label == "How?" })
	if len(is.Options) != 2 || is.Options[0].Label != "Acme" { // a sign-in that needs a browser on devbox itself is none
		t.Fatalf("%+v", is.Options)
	}
	h.says(devapi.OpenCode, is.Options[0].Value)
	if is = h.signs(devapi.OpenCode, devapi.SignPage); !is.Takes || is.URL != "https://acme.example.com/oauth" {
		t.Fatalf("%+v", is)
	}
	h.says(devapi.OpenCode, "good")
	h.signs(devapi.OpenCode, devapi.SignDone)
	begin(devapi.OpenCode)
	h.signs(devapi.OpenCode, devapi.SignChoose)
	h.says(devapi.OpenCode, "github-copilot")
	h.until("which GitHub", 10*time.Second, func() bool { return h.signs(devapi.OpenCode, devapi.SignChoose).Label == "Which GitHub?" })
	h.says(devapi.OpenCode, "github.com")
	h.until("its page or its end", 10*time.Second, func() bool {
		h.must(http.MethodGet, "agents/oc/in", nil, &is)
		return is.Step == devapi.SignPage && is.Code == "WXYZ-9876" && is.URL == "https://github.com/login/device" || is.Step == devapi.SignDone
	})
	h.signs(devapi.OpenCode, devapi.SignDone)
	if !h.agent(devapi.OpenCode).SignedIn {
		t.Fatal("OpenCode is not signed in")
	}

	// Called off, there is none.
	begin(devapi.OpenCode)
	h.must(http.MethodDelete, "agents/oc/in", nil, nil)
	if h.call(http.MethodGet, "agents/oc/in", nil, nil) == nil {
		t.Fatal("a sign-in that was called off goes on")
	}
}
