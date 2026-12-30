package devrexd_test

import (
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/tests/fakes/model"
)

func each(t *testing.T, f func(t *testing.T, agent string)) {
	t.Helper()
	agents := []string{devapi.Claude}
	if real {
		agents = append(agents, devapi.Codex, devapi.OpenCode)
	}
	for _, agent := range agents {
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
		h.until("its models", 20e9, func() bool { c = h.chat(id); return len(c.Models) > 0 && c.Model != "" })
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

func (h *harness) send(id, message, text string) {
	h.t.Helper()
	h.must(http.MethodPost, "sessions/"+id+"/messages", map[string]any{"id": message, "text": text}, nil)
}

func TestAnAgentAsks(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "ask Which colour? | Red | Blue\nsay It is decided"})
		s := h.stands(id, devapi.Asking)
		if s.Ask == nil || len(s.Ask.Questions) != 1 || s.Ask.Questions[0].Text != "Which colour?" || len(s.Ask.Questions[0].Options) != 2 || s.Ask.Questions[0].Options[1].Label != "Blue" {
			t.Fatalf("it asks %+v", s.Ask)
		}
		h.must(http.MethodPost, "sessions/"+id+"/answer", map[string]any{"ask": s.Ask.ID, "answers": [][]string{{"Blue"}}}, nil)
		h.stands(id, devapi.Idle)
		if c := h.chat(id); !said(c, "you", "Blue") || !said(c, "say", "It is decided") || slices.ContainsFunc(c.Items, func(i devapi.Item) bool { return i.K == "ask" }) {
			t.Errorf("after the answer:\n%s", c)
		}
		// Several at once, with more than one answer and with words of one's own.
		h.send(id, "m2", "ask Which colour? | Red | Blue ;; many Which sizes? | Small | Mid | Large\nsay Both are decided")
		s = h.stands(id, devapi.Asking)
		if len(s.Ask.Questions) != 2 {
			t.Fatalf("it asks %+v", s.Ask)
		}
		sizes := []string{"Small", "Large"}
		h.must(http.MethodPost, "sessions/"+id+"/answer", map[string]any{"ask": s.Ask.ID, "answers": [][]string{{"Green, please"}, sizes}}, nil)
		h.stands(id, devapi.Idle)
		if c := h.chat(id); !said(c, "you", "Green, please\n"+strings.Join(sizes, ", ")) || !said(c, "say", "Both are decided") {
			t.Errorf("after the answers:\n%s\n%s", c, h.screen(id))
		}
	})
}

// Claude Code writes a question down once it was answered, or before: both reach the page, once.
func TestAQuestionIsNotWaitedForInTheTranscript(t *testing.T) {
	if real {
		t.Skip("the real one does either")
	}
	for _, first := range []string{"", "before\n"} {
		h := start(t)
		id := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: first + "say Looking\nask Which colour? | Red | Blue\nsay It is decided"})
		h.stands(id, devapi.Asking)
		// Whoever starts devrexd again meanwhile finds the question where it was.
		h.stop()
		<-h.done
		h.open()
		h.until("the question to be there again", 30e9, func() bool { s := h.session(id); return s.State == devapi.Asking && s.Ask != nil })
		s := h.session(id)
		asked := 0
		for _, i := range h.chat(id).Items {
			if i.K == "ask" {
				asked++
			}
		}
		if asked != 1 || s.Ask.Questions[0].Text != "Which colour?" {
			t.Fatalf("it asks %d times: %+v", asked, s.Ask)
		}
		h.must(http.MethodPost, "sessions/"+id+"/answer", map[string]any{"ask": s.Ask.ID, "answers": [][]string{{"Blue"}}}, nil)
		h.stands(id, devapi.Idle)
		if c := h.chat(id); !said(c, "you", "Blue") || !said(c, "say", "It is decided") || slices.ContainsFunc(c.Items, func(i devapi.Item) bool { return i.K == "ask" }) {
			t.Errorf("after the answer:\n%s", c)
		}
	}
}

// Codex may ask in a message (request_user_input_async), and takes the next one for the answer. It
// waits for its user from then on, also when it goes on meanwhile or its turn is over.
func TestCodexAsksInAMessage(t *testing.T) {
	if real {
		t.Skip("which way the real one asks is its own to choose")
	}
	h := start(t)
	id := h.begin(devapi.Start{Agent: devapi.Codex, Repo: "app", Text: "asks Which colour? | Red | Blue\nworks"})
	s := h.stands(id, devapi.Asking)
	if s.Ask == nil || len(s.Ask.Questions) != 1 || s.Ask.Questions[0].Text != "Which colour?" || len(s.Ask.Questions[0].Options) != 2 {
		t.Fatalf("it asks %+v", s.Ask)
	}
	time.Sleep(1200 * time.Millisecond) // its turn is over
	h.stop()
	<-h.done
	h.open()
	h.until("the question to be there again", 30e9, func() bool { s := h.session(id); return s.State == devapi.Asking && s.Ask != nil })
	if c := h.chat(id); said(c, "say", "Which colour?") {
		t.Errorf("the question is said twice:\n%s", c)
	}
	h.must(http.MethodPost, "sessions/"+id+"/answer", map[string]any{"ask": s.Ask.ID, "answers": [][]string{{"Blue"}}}, nil)
	h.until("the answer to arrive", 30e9, func() bool { return said(h.chat(id), "say", "You said Blue") })
	h.stands(id, devapi.Idle)
	none := func(c look) bool {
		return !slices.ContainsFunc(c.Items, func(i devapi.Item) bool { return i.K == "ask" })
	}
	if c := h.chat(id); !said(c, "you", "Blue") || !none(c) {
		t.Errorf("after the answer:\n%s", c)
	}
	// Two at once are answered in one message that says which is which.
	h.send(id, "m2", "asks Which size? | Small | Large ;; Which day? | Today | Later")
	s = h.stands(id, devapi.Asking)
	h.must(http.MethodPost, "sessions/"+id+"/answer", map[string]any{"ask": s.Ask.ID, "answers": [][]string{{"Large"}, {"on Friday"}}}, nil)
	h.until("both answers to arrive", 30e9, func() bool {
		return said(h.chat(id), "say", "You said Which size? Large\nWhich day? on Friday")
	})
	// And whoever writes something else has answered too.
	h.stands(id, devapi.Idle)
	h.send(id, "m3", "asks Which way? | Left | Right")
	h.stands(id, devapi.Asking)
	h.send(id, "m4", "neither")
	h.until("the message to arrive", 30e9, func() bool { return said(h.chat(id), "say", "You said neither") })
	h.stands(id, devapi.Idle)
	if c := h.chat(id); !none(c) {
		t.Errorf("a question is left:\n%s", c)
	}
}

func TestAnAgentIsStopped(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "run sleep 60\nsay never"})
		h.until("the step", 60e9, func() bool { return step(h.chat(id), "Run", "sleep 60") != nil })
		if s := h.session(id); s.State != devapi.Working || !strings.HasPrefix(s.Status, "Running sleep") {
			t.Errorf("while it runs: %s, %s", s.State, s.Status)
		}
		h.must(http.MethodPost, "sessions/"+id+"/stop", nil, nil)
		h.stands(id, devapi.Asking)
		c := h.chat(id)
		if t1 := step(c, "Run", "sleep 60"); t1 == nil || !t1.Stopped && !t1.Failed || !said(c, "note", "You stopped it after") {
			t.Errorf("after the stop: %+v\n%s", t1, c)
		}
		h.send(id, "m2", "say Going on")
		h.stands(id, devapi.Idle)
		if c := h.chat(id); !said(c, "say", "Going on") {
			t.Errorf("it did not go on:\n%s", c)
		}
	})
}

func TestTheModelFails(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say hello"})
		h.stands(id, devapi.Idle)
		h.send(id, "m2", "fail")
		s := h.stands(id, devapi.Failed)
		if s.Ask == nil || !s.Ask.Stopped {
			t.Errorf("Home is not told: %+v", s.Ask)
		}
		if c := h.chat(id); !said(c, "note", "the model failed") {
			t.Errorf("the chat does not say why:\n%s", c)
		}
		h.send(id, "m3", "say It works again")
		h.stands(id, devapi.Idle)
	})
}

func TestAnAgentStartsOthers(t *testing.T) {
	if !real {
		t.Skip("only the real agents start others")
	}
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "task run echo from below\nsay The other one is on it"})
		var sub devapi.Sub
		h.until("the subagent to end", 60e9, func() bool {
			for _, i := range h.chat(id).Items {
				if len(i.Subs) > 0 {
					sub = i.Subs[0]
				}
			}
			return sub.Ended != 0
		})
		var items []devapi.Item
		h.must(http.MethodGet, "sessions/"+id+"/subagents/"+sub.ID, nil, &items)
		if step(look{devapi.Chat{Items: items}}, "Run", "echo from below") == nil {
			t.Errorf("what it did: %+v, of %+v", items, sub)
		}
		h.stands(id, devapi.Idle)
	})
}

// The agent's own program ends, however: the session says so, and goes on from there.
func TestAnAgentThatDiedIsResumed(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say Remember the blue door"})
		h.stands(id, devapi.Idle)
		if out := command(t, h.home, "pkill", "-KILL", "-f", map[string]string{devapi.Claude: map[bool]string{true: "claude --dangerously", false: "fake-claude --dangerously"}[real], devapi.Codex: "codex --remote", devapi.OpenCode: "opencode attach"}[agent]); out != "" {
			t.Log(out)
		}
		s := h.stands(id, devapi.Stopped)
		if s.Ended == 0 || !slices.ContainsFunc(h.chat(id).Items, func(i devapi.Item) bool { return i.K == "dead" }) {
			t.Errorf("it does not say that it ended: %+v\n%s", s, h.chat(id))
		}
		if err := h.call(http.MethodPost, "sessions/"+id+"/messages", map[string]any{"id": "m", "text": "say no"}, nil); err == nil {
			t.Error("a stopped agent took a message")
		}
		h.must(http.MethodPost, "sessions/"+id+"/resume", nil, nil)
		h.stands(id, devapi.Idle)
		h.send(id, "m2", "say The door again")
		h.until("the answer", 40e9, func() bool { return said(h.chat(id), "say", "The door again") })
		if c := h.chat(id); !said(c, "say", "Remember the blue door") {
			t.Errorf("it forgot what came before:\n%s", c)
		}
	})
}

// Claude Code's words come from a hook and again in its transcript, and either can be behind the other.
func TestClaudesWordsAreThereOnce(t *testing.T) {
	if real {
		t.Skip("only the stand-in is behind when it is told to")
	}
	for _, behind := range []string{"late", "early"} {
		t.Run(behind, func(t *testing.T) {
			h := start(t)
			id := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "say It begins"})
			h.stands(id, devapi.Idle)
			h.send(id, "m2", behind+"\nsay One and two\nrun echo one\nrun echo two\nsay Two and three\nwrite a.txt x\nsay Three and four")
			h.until("the last words", 40e9, func() bool { return said(h.chat(id), "say", "Three and four") })
			h.stands(id, devapi.Idle)
			var got []string
			for _, it := range h.chat(id).Items {
				switch it.K {
				case "tools":
					got = append(got, fmt.Sprint(len(it.Tools)))
				case "say":
					got = append(got, it.Text)
				}
			}
			if want := []string{"It begins", "One and two", "2", "Two and three", "1", "Three and four"}; !slices.Equal(got, want) {
				t.Errorf("the chat: %q, want %q", got, want)
			}
		})
	}
}

// devrexd ends and starts again, as at an update: every session is as it was.
func TestDevrexdStartsAgain(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say Before\nrun echo one\nsay Still before"})
		h.stands(id, devapi.Idle)
		was := h.chat(id)
		h.stop()
		<-h.done
		h.open()
		h.until("the chat to be back", 30e9, func() bool { return said(h.chat(id), "say", "Still before") })
		if c := h.chat(id); len(c.Items) != len(was.Items) {
			t.Errorf("before:\n%s\nafter:\n%s", was, c)
		}
		h.send(id, "m2", "say After")
		h.until("the answer", 40e9, func() bool { return said(h.chat(id), "say", "After") })
		h.stands(id, devapi.Idle)
	})
}

func TestTheModelChanges(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		if agent == devapi.OpenCode {
			t.Skip("the test's opencode has one model")
		}
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say hello"})
		h.stands(id, devapi.Idle)
		h.until("its models", 20e9, func() bool { return len(h.chat(id).Models) > 1 })
		to := h.chat(id).Models[1]
		h.must(http.MethodPost, "sessions/"+id+"/model", map[string]any{"model": to.Name, "effort": "Low"}, nil)
		h.send(id, "m2", "say hello again")
		h.until("the answer", 40e9, func() bool { return said(h.chat(id), "say", "hello again") })
		last := ""
		for _, r := range h.model.Seen() {
			if m, _ := r.Body["model"].(string); m != "" {
				last = m
			}
		}
		if real && !strings.Contains(last, to.ID) {
			t.Errorf("the model was asked for as %q, not %q\n%s", last, to.ID, h.screen(id))
		}
		if c := h.chat(id); c.Model != to.Name || c.Effort != "Low" {
			t.Errorf("the chat says %s, %s", c.Model, c.Effort)
		}
	})
}

// A skill of an agent kit, linked where devbox links it, is one that every agent knows of in a session.
func TestASkillReachesEveryAgent(t *testing.T) {
	if !real {
		t.Skip("only the real agents look for skills")
	}
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		h.write("kit/agents/skills/tea-brewing/SKILL.md", "---\nname: tea-brewing\ndescription: How to brew tea.\n---\n\n# Tea\n")
		for _, dir := range []string{".claude/skills", ".agents/skills"} {
			if err := os.MkdirAll(filepath.Join(h.home, dir), 0o700); err != nil {
				t.Fatal(err)
			}
			if err := os.Symlink(filepath.Join(h.home, "kit/agents/skills/tea-brewing"), filepath.Join(h.home, dir, "tea-brewing")); err != nil {
				t.Fatal(err)
			}
		}
		h.stands(h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say hi"}), devapi.Idle)
		if !slices.ContainsFunc(h.model.Seen(), func(r model.Request) bool {
			data, _ := json.Marshal(r.Body)
			return strings.Contains(string(data), "tea-brewing")
		}) {
			t.Error("its model was not told of the skill")
		}
	})
}

// What the user's configuration registers runs with nobody asked: Codex would wait for a yes in
// its own terminal.
func TestTheUsersHooksRun(t *testing.T) {
	if !real {
		t.Skip("only the real agents run hooks")
	}
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		hooks := `{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"echo ran >>'` + h.home + `/ran'","timeout":10}]}]}}`
		h.write(".claude/settings.json", hooks)
		h.write(".codex/hooks.json", hooks)
		h.write(".config/opencode/plugins/devbox.js", "export const One = async ({ $, directory }) => ({ \"experimental.chat.system.transform\": async (_, output) => { await $`echo ${directory} >> "+h.home+"/ran`.quiet(); output.system.push(\"x\"); } });\n")
		h.stands(h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say hi"}), devapi.Idle)
		if ran, err := os.ReadFile(filepath.Join(h.home, "ran")); err != nil || len(ran) == 0 {
			t.Errorf("the hook did not run: %v", err)
		}
		if agent == devapi.Codex {
			if config, _ := os.ReadFile(filepath.Join(h.home, ".codex/config.toml")); !strings.Contains(string(config), "trusted_hash") {
				t.Errorf("Codex's configuration:\n%s", config)
			}
		}
	})
}

// What the maintenance asks of a new version before it takes the old one's place.
func TestAnAgentIsCheckedBeforeItIsUsed(t *testing.T) {
	self, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	if out, err := exec.CommandContext(t.Context(), self, "check", "codex", "/bin/false").CombinedOutput(); err == nil || !strings.Contains(string(out), "does not answer") {
		t.Errorf("a program that ends at once: %v %s", err, out)
	}
	if !real {
		return
	}
	for _, agent := range []string{"codex", "opencode"} {
		if out, err := exec.CommandContext(t.Context(), self, "check", agent, agent).CombinedOutput(); err != nil {
			t.Errorf("%s: %v %s", agent, err, out)
		}
	}
}
