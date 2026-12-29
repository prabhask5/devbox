package devrexd

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// agent is one of the three as its session's chat talks to it.
type agent interface {
	// start says how its program starts, with a first message or going on from its transcript.
	start(ctx context.Context, p *plan, first message, resume bool) error
	// follow reads what it does into the chat until ctx ends.
	follow(ctx context.Context)
	send(ctx context.Context, m message) error
	answer(ctx context.Context, a devapi.Ask, answers [][]string) error
	interrupt(ctx context.Context) error
	model(ctx context.Context, model, effort string) error
	// subagent is what one it started did and said.
	subagent(ctx context.Context, id string) ([]devapi.Item, error)
	// hook hears one of its hooks, for an agent that has them.
	hook(ctx context.Context, data []byte)
}

// message is what the user says to an agent.
type message struct {
	id       string
	text     string
	images   []string // files on devbox
	plan     bool
	artifact string
}

// What devbox adds to a message for the agent, which no page shows.
var aside = regexp.MustCompile(`(?s)\n*<devbox>.*?</devbox>\s*`)

// words is the message as the agent gets it.
func (m message) words() string {
	text := m.text
	if m.artifact != "" {
		text += "\n\n<devbox>\nThis is about an artifact: read it first with `devbox artifact read " + m.artifact + "`.\n</devbox>"
	}
	if m.plan {
		text += "\n\n<devbox>\nMake a plan for this and nothing else yet: change no files. Write it as an artifact with `devbox artifact new --plan`, as the skill `artifacts` says, then stop and say in a sentence that it is ready.\n</devbox>"
	}
	return text
}

func plainly(text string) string { return strings.TrimSpace(aside.ReplaceAllString(text, "\n")) }

// comment is one of the comments of a message, as the agent reads it: where it stands, and on
// lines of their own what the user wrote.
func comment(b *strings.Builder, where, text string) {
	fmt.Fprintf(b, "- %s:\n  %s\n", where, strings.ReplaceAll(text, "\n", "\n  "))
}

const onScreens = "I commented on the pictures of the screens:"

var onArtifact = regexp.MustCompile(`^I commented on the (?:artifact|doc) ("(?:[^"\\]|\\.)*"):$`)

// commented has a message that is comments on an artifact or on pictures stand in the chat as what they
// are: the agent's own record of the session has only the text they went to it as.
func commented(it devapi.Item) devapi.Item {
	if it.K != "you" {
		return it
	}
	lines := strings.Split(it.Text, "\n")
	artifact := "your screens"
	if m := onArtifact.FindStringSubmatch(lines[0]); m != nil {
		artifact, _ = strconv.Unquote(m[1])
	} else if lines[0] != onScreens {
		return it
	}
	var texts []string
	for _, l := range lines[1:] {
		switch {
		case strings.HasPrefix(l, "- "):
			texts = append(texts, "")
		case len(texts) > 0:
			texts[len(texts)-1] += "\n" + strings.TrimPrefix(l, "  ")
		}
	}
	for i := range texts {
		texts[i] = strings.TrimSpace(texts[i])
	}
	return devapi.Item{ID: it.ID, K: "comments", Artifact: artifact, Texts: texts}
}

func (d *Daemon) say2(w http.ResponseWriter, r *http.Request, f func(s *session) error) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	if s.bot == nil {
		return refused("A terminal has no chat.")
	}
	if err := f(s); err != nil {
		return err
	}
	return ok(w, nil)
}

func (d *Daemon) sendTo(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		ID     string   `json:"id"`
		Text   string   `json:"text"`
		Images []string `json:"images"`
		Plan   bool     `json:"plan"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	return d.say2(w, r, func(s *session) error {
		if strings.TrimSpace(a.Text) == "" && len(a.Images) == 0 {
			return wrong("There is nothing in the message.")
		}
		if s.now().State == devapi.Stopped {
			return refused("Its agent stopped. Resume it first.")
		}
		if a.ID == "" {
			a.ID = newID()
		}
		return s.tells(r.Context(), message{id: a.ID, text: a.Text, images: d.uploaded(a.Images), plan: a.Plan}, a.Images)
	})
}

// tells gives the agent a message; the page showed it already. Sent twice, it arrives once.
func (s *session) tells(ctx context.Context, m message, shown []string) error {
	if _, there := s.chat.item(m.id); there {
		return nil
	}
	s.chat.sends(m.id, m.text)
	if len(shown) > 0 {
		s.mu.Lock()
		if s.pictures == nil {
			s.pictures = map[string][]string{}
		}
		s.pictures[m.id] = shown
		s.mu.Unlock()
	}
	was := s.now()
	if was.State != devapi.Working {
		s.asks(nil)
		s.stands(devapi.Working, "Thinking")
	}
	if err := s.bot.send(ctx, m); err != nil {
		s.stands(was.State, was.Status)
		return err
	}
	return nil
}

func (d *Daemon) answerTo(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		Ask     string     `json:"ask"`
		Answers [][]string `json:"answers"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	return d.say2(w, r, func(s *session) error {
		if strings.HasPrefix(a.Ask, "wait-") {
			d.asks.answer(a.Ask, a.Answers) // devbox's own question (waits.go), whatever its agent does meanwhile
			return nil
		}
		ask := s.asked()
		if ask == nil || ask.ID != a.Ask {
			return nil // it was answered already
		}
		if d.asks.answer(a.Ask, a.Answers) {
			s.answered(a.Answers)
			return nil
		}
		// Before it has the answer: it may be done with it the moment it has.
		s.answered(a.Answers)
		if err := s.bot.answer(r.Context(), *ask, a.Answers); err != nil {
			s.asks(ask)
			return err
		}
		return nil
	})
}

// answered puts the question away.
func (s *session) answered([][]string) {
	s.asks(nil)
	s.stands(devapi.Working, "Thinking")
}

func (d *Daemon) stopTurn(w http.ResponseWriter, r *http.Request) error {
	return d.say2(w, r, func(s *session) error { return s.bot.interrupt(r.Context()) })
}

func (d *Daemon) modelOf(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		Model  string `json:"model"`
		Effort string `json:"effort"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	return d.say2(w, r, func(s *session) error {
		if err := s.bot.model(r.Context(), a.Model, a.Effort); err != nil {
			return err
		}
		s.keep(func(k *kept) { k.Model, k.Effort = a.Model, a.Effort })
		s.chat.meta(map[string]any{"model": a.Model, "effort": a.Effort})
		return nil
	})
}

func (d *Daemon) subagentOf(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	if s.bot == nil {
		return gone("The subagent")
	}
	items, err := s.bot.subagent(r.Context(), r.PathValue("sub"))
	if err != nil {
		return err
	}
	if items == nil {
		items = []devapi.Item{}
	}
	return ok(w, items)
}

func (d *Daemon) hookOf(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	var data json.RawMessage
	if err := body(r, &data); err != nil {
		return err
	}
	if s.bot != nil {
		s.bot.hook(d.ctx, data) //nolint:contextcheck // what it begins goes on after the hook
	}
	return ok(w, nil)
}

// threadOf is what the session's agent calls its conversation, once there is one.
func (d *Daemon) threadOf(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	for {
		if k := s.now(); k.Thread != "" {
			_, _ = w.Write([]byte(k.Thread))
			return nil
		}
		if err := pause(r.Context(), d.o.Quick); err != nil {
			return err
		}
	}
}

func (d *Daemon) chatOf(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	s.chat.serve(w, r)
	return nil
}

// doing says what a step is, for a status: "Running tests".
func doing(t devapi.Tool) string {
	switch t.Name {
	case "Run":
		arg := strings.ToLower(t.Arg)
		switch {
		case testy.MatchString(arg):
			return "Running tests"
		case buildy.MatchString(arg):
			return "Building"
		}
		return "Running " + short(firstWord(t.Arg), 24)
	case "Edit", "Write":
		return "Editing " + short(filepath.Base(t.Arg), 28)
	case "Read":
		return "Reading " + short(filepath.Base(t.Arg), 28)
	case "Search", "Find":
		return "Searching the code"
	case "Look up", "Open":
		return "Looking something up"
	}
	return "Using " + short(t.Name, 28)
}

var (
	testy  = regexp.MustCompile(`\b(test|tests|vitest|jest|pytest|nextest|playwright|standards check|qa-web)\b`)
	buildy = regexp.MustCompile(`\b(build|compile|tsc|make|webpack|xcodebuild)\b`)
)

func firstWord(s string) string {
	for _, f := range strings.Fields(s) {
		if !strings.Contains(f, "=") && f != "sudo" && f != "cd" && f != "env" {
			return filepath.Base(f)
		}
	}
	return "a command"
}

// inside is a path as the session's pages show it: from its own copy.
func (s *session) inside(path string) string {
	k := s.now()
	if rest, ok := strings.CutPrefix(path, k.Dir+"/"); ok {
		return rest
	}
	return homely(s.d.o.Home, path)
}

// works sets the status from what runs now.
func (s *session) works() {
	if t, ok := s.chat.running(); ok {
		s.stands(devapi.Working, doing(t))
	} else {
		s.stands(devapi.Working, "Thinking")
	}
}

// rests is the end of a turn.
func (s *session) rests(ctx context.Context) {
	s.asks(nil)
	if s.now().State == devapi.Working {
		if last, ok := s.chat.last("say"); ok {
			s.needs(lastLine(last.Text))
		} else {
			s.needs("Finished")
		}
	}
	s.stands(devapi.Idle, "Finished")
	s.d.wg.Go(func() { s.counts(ctx) })
}

// needs is what a notification of the session says: its agent asks, finished or stopped.
func (s *session) needs(text string) {
	k := s.now()
	s.d.say("needs", map[string]string{"id": k.ID, "title": k.Title, "text": short(text, 200)})
}

// stoppedAt is the note under a turn the user stopped.
func (s *session) stoppedAt(id string) {
	s.mu.Lock()
	began := s.turn
	s.mu.Unlock()
	text := "You stopped it"
	if began > 0 {
		text += " after " + span(time.Duration(s.d.now()-began)*time.Millisecond)
	}
	s.chat.halt()
	s.chat.put(devapi.Item{ID: id, K: "note", Icon: "stop", Text: text})
	s.asks(nil)
	s.stands(devapi.Asking, "Waiting on you")
}

func span(d time.Duration) string {
	d = max(time.Second, d.Round(time.Second))
	switch s := int(d.Seconds()); {
	case s < 60:
		return plural(s, "s")
	case s < 3600:
		return plural(s/60, "min")
	default:
		return plural(s/3600, "h")
	}
}

func plural(n int, unit string) string { return strings.TrimSpace(itoa(n) + " " + unit) }
