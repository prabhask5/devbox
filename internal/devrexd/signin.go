package devrexd

import (
	"cmp"
	"context"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Signing in to an agent: the agent's own sign-in, run out of sight, and what it wants of its user
// asked on DevRex's page. A page to open, a code to type there or to bring back, a choice, a key:
// each is a step of devapi.SigningIn. Nothing that is typed is kept or logged; it goes to the agent.

// signingFor is how long a sign-in waits for its user.
const signingFor = 15 * time.Minute

type signing struct {
	d       *Daemon
	kind    string
	stop    context.CancelFunc
	answers chan string

	mu sync.Mutex
	is devapi.SigningIn
}

// shows says which step it is at.
func (s *signing) shows(is devapi.SigningIn) {
	s.mu.Lock()
	s.is = is
	s.mu.Unlock()
	s.d.say("agent", s.kind)
}

func (s *signing) now() devapi.SigningIn {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.is
}

// asks shows a step, and waits for what its user says to it.
func (s *signing) asks(ctx context.Context, is devapi.SigningIn) (string, error) {
	s.shows(is)
	select {
	case text := <-s.answers:
		s.shows(devapi.SigningIn{Step: devapi.SignChecks})
		return text, nil
	case <-ctx.Done():
		return "", errSignedLate
	}
}

func (s *signing) chooses(ctx context.Context, label string, options ...devapi.Choice) (string, error) {
	return s.asks(ctx, devapi.SigningIn{Step: devapi.SignChoose, Label: label, Options: options})
}

func (s *signing) key(ctx context.Context, label, placeholder string) (string, error) {
	return s.asks(ctx, devapi.SigningIn{Step: devapi.SignType, Label: label, Placeholder: placeholder, Secret: true})
}

var errSignedLate = refused("It waited too long. Begin again.")

func (d *Daemon) signingOf(r *http.Request) *signing {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.signs[r.PathValue("kind")]
}

func (d *Daemon) signingIn(w http.ResponseWriter, r *http.Request) error {
	s := d.signingOf(r)
	if s == nil {
		return gone("That sign-in")
	}
	return ok(w, s.now())
}

// signIn begins one, in place of any that is under way.
func (d *Daemon) signIn(w http.ResponseWriter, r *http.Request) error {
	kind := r.PathValue("kind")
	run := map[string]func(context.Context, *signing) error{devapi.Claude: d.signClaude, devapi.Codex: d.signCodex, devapi.OpenCode: d.signOpenCode}[kind]
	if run == nil {
		return gone("That agent")
	}
	ctx, stop := context.WithTimeout(d.ctx, signingFor)
	s := &signing{d: d, kind: kind, stop: stop, answers: make(chan string), is: devapi.SigningIn{Step: devapi.SignStarts}}
	d.mu.Lock()
	if was := d.signs[kind]; was != nil {
		was.stop()
	}
	if d.signs == nil {
		d.signs = map[string]*signing{}
	}
	d.signs[kind] = s
	d.mu.Unlock()
	d.wg.Go(func() { //nolint:contextcheck // it goes on after the request
		defer stop()
		err := run(ctx, s)
		d.mu.Lock()
		current := d.signs[kind] == s
		d.mu.Unlock()
		switch {
		case !current:
		case err != nil:
			s.shows(devapi.SigningIn{Step: devapi.SignFailed, Text: sentenced(err)})
		default:
			s.shows(devapi.SigningIn{Step: devapi.SignDone})
			_ = d.askModelsOf(d.ctx, kind)
		}
	})
	return ok(w, s.now())
}

func sentenced(err error) string {
	text := strings.TrimSpace(err.Error())
	if text == "" {
		return "It did not work. Try again."
	}
	return title(text[:1]) + text[1:]
}

func (d *Daemon) signAnswer(w http.ResponseWriter, r *http.Request) error {
	s := d.signingOf(r)
	if s == nil {
		return gone("That sign-in")
	}
	var a struct {
		Text string `json:"text"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	if strings.ContainsAny(a.Text, "\r\n") {
		a.Text = strings.Join(strings.Fields(a.Text), "")
	}
	select {
	case s.answers <- strings.TrimSpace(a.Text):
		return ok(w, nil)
	case <-r.Context().Done():
		return r.Context().Err()
	case <-time.After(2 * time.Second):
		return refused("It does not wait for anything now.")
	}
}

func (d *Daemon) signCancel(w http.ResponseWriter, r *http.Request) error {
	kind := r.PathValue("kind")
	d.mu.Lock()
	s := d.signs[kind]
	delete(d.signs, kind)
	d.mu.Unlock()
	if s != nil {
		s.stop()
		d.say("agent", kind)
	}
	return ok(w, nil)
}

var (
	pageOf    = regexp.MustCompile(`https://\S+`)
	typedCode = regexp.MustCompile(`\b[A-Z0-9]{4,}-[A-Z0-9]{4,}\b`)
	takesCode = "Paste code here"
)

// signClaude is `claude auth login`: it prints the page's address and reads the code the page gives.
func (d *Daemon) signClaude(ctx context.Context, s *signing) error {
	way, err := s.chooses(ctx, "How do you pay for Claude?",
		devapi.Choice{Value: "--claudeai", Label: "Claude subscription", Note: "Pro, Max, Team or Enterprise"},
		devapi.Choice{Value: "--console", Label: "Anthropic Console", Note: "By use, with an API account"})
	if err != nil {
		return err
	}
	if way != "--console" {
		way = "--claudeai"
	}
	t, err := d.o.Run.Talk(ctx, Command{Dir: d.o.Home, Args: []string{"claude", "auth", "login", way}, Env: []string{"BROWSER=true"}})
	if err != nil {
		return err
	}
	defer t.End() //nolint:errcheck // asked for below, where it counts
	stands := make(chan string, 1)
	said := make(chan string, 1)
	go func() {
		var all strings.Builder
		piece := make([]byte, 4<<10)
		sent := false
		for {
			n, err := t.Out.Read(piece)
			all.Write(piece[:n])
			if !sent && strings.Contains(all.String(), takesCode) {
				sent = true
				stands <- pageOf.FindString(all.String())
			}
			if err != nil {
				said <- all.String()
				return
			}
		}
	}()
	select {
	case page := <-stands:
		if page == "" {
			return refused("Claude Code did not say which page to open.")
		}
		code, err := s.asks(ctx, devapi.SigningIn{Step: devapi.SignPage, URL: page, Takes: true})
		if err != nil {
			return err
		}
		if _, err := io.WriteString(t.In, code+"\n"); err != nil {
			return err
		}
	case text := <-said:
		return refused(cmp.Or(lastLines(text, 1), "Claude Code ended at once."))
	case <-ctx.Done():
		return errSignedLate
	}
	select {
	case text := <-said:
		if in, _ := d.signedIn(ctx, devapi.Claude); in {
			return nil
		}
		_, after, _ := strings.Cut(text, takesCode)
		_, after, _ = strings.Cut(after, "> ")
		return refused(cmp.Or(strings.TrimPrefix(lastLines(after, 1), "Couldn't log in: "), "Claude Code did not take the code."))
	case <-ctx.Done():
		return errSignedLate
	}
}

// signCodex speaks with Codex' own server: with an account of ChatGPT it gives a code to type on a
// page, else it takes a key.
func (d *Daemon) signCodex(ctx context.Context, s *signing) error {
	way, err := s.chooses(ctx, "How do you pay for Codex?",
		devapi.Choice{Value: "chatgpt", Label: "ChatGPT account", Note: "Plus, Pro, Business or Enterprise"},
		devapi.Choice{Value: "key", Label: "API key", Note: "By use, with an OpenAI account"})
	if err != nil {
		return err
	}
	key := ""
	if way == "key" {
		if key, err = s.key(ctx, "Your OpenAI API key", "sk-…"); err != nil {
			return err
		}
	}
	c, err := d.codexServer(ctx)
	if err != nil {
		return err
	}
	defer c.End() //nolint:errcheck // it is not needed any more
	if way == "key" {
		return c.ask("account/login/start", map[string]string{"type": "apiKey", "apiKey": key}, nil)
	}
	var began struct {
		Page string `json:"verificationUrl"`
		Code string `json:"userCode"`
	}
	if err := c.ask("account/login/start", map[string]string{"type": "chatgptDeviceCode"}, &began); err != nil {
		return err
	}
	s.shows(devapi.SigningIn{Step: devapi.SignPage, URL: began.Page, Code: began.Code})
	for {
		m, err := c.next()
		if err != nil {
			return cmp.Or(late(ctx), err)
		}
		if m.Method != "account/login/completed" {
			continue
		}
		var how struct {
			Success bool   `json:"success"`
			Error   string `json:"error"`
		}
		if !decode(string(m.Params), &how) || !how.Success {
			return refused(cmp.Or(how.Error, "OpenAI did not let Codex in."))
		}
		return nil
	}
}

func late(ctx context.Context) error {
	if ctx.Err() != nil {
		return errSignedLate
	}
	return nil
}

// first are the providers most people have, before the other three hundred.
var first = []string{"opencode", "anthropic", "openai", "github-copilot", "google", "openrouter", "xai", "deepseek", "groq", "mistral"}

type openCodeWay struct {
	Type    string `json:"type"` // oauth or api
	Label   string `json:"label"`
	Prompts []struct {
		Type        string `json:"type"` // text or select
		Key         string `json:"key"`
		Message     string `json:"message"`
		Placeholder string `json:"placeholder"`
		Options     []struct {
			Label string `json:"label"`
			Value string `json:"value"`
			Hint  string `json:"hint"`
		} `json:"options"`
		When *struct {
			Key   string `json:"key"`
			Op    string `json:"op"`
			Value string `json:"value"`
		} `json:"when"`
	} `json:"prompts"`
	at int
}

// signOpenCode asks a server of OpenCode's own which providers there are and how each lets one in.
func (d *Daemon) signOpenCode(ctx context.Context, s *signing) error {
	o, err := d.openCodeServer(ctx)
	if err != nil {
		return err
	}
	defer o.End() //nolint:errcheck // it is not needed any more
	var all struct {
		All []struct {
			ID   string `json:"id"`
			Name string `json:"name"`
		} `json:"all"`
		Connected []string `json:"connected"`
	}
	if err := o.ask(ctx, http.MethodGet, "/provider", nil, &all); err != nil {
		return err
	}
	ways := map[string][]openCodeWay{}
	if err := o.ask(ctx, http.MethodGet, "/provider/auth", nil, &ways); err != nil {
		return err
	}
	providers := make([]devapi.Choice, 0, len(all.All))
	for _, p := range all.All {
		note := ""
		if slices.Contains(all.Connected, p.ID) {
			note = "Signed in"
		}
		providers = append(providers, devapi.Choice{Value: p.ID, Label: p.Name, Note: note})
	}
	rank := func(id string) int {
		if i := slices.Index(first, id); i >= 0 {
			return i
		}
		return len(first)
	}
	slices.SortFunc(providers, func(a, b devapi.Choice) int {
		return cmp.Or(rank(a.Value)-rank(b.Value), strings.Compare(strings.ToLower(a.Label), strings.ToLower(b.Label)))
	})
	id, err := s.chooses(ctx, "Whose models?", providers...)
	if err != nil {
		return err
	}
	way, err := s.openCodeWay(ctx, ways[id])
	if err != nil {
		return err
	}
	inputs, err := s.openCodeInputs(ctx, way)
	if err != nil {
		return err
	}
	at := "/provider/" + url.PathEscape(id) + "/oauth/"
	if way.Type != "oauth" {
		key, err := s.key(ctx, way.Label, "")
		if err != nil {
			return err
		}
		auth := map[string]any{"type": "api", "key": key}
		if len(inputs) > 0 {
			auth["metadata"] = inputs
		}
		return o.ask(ctx, http.MethodPut, "/auth/"+url.PathEscape(id), auth, nil)
	}
	var began struct {
		URL    string `json:"url"`
		Method string `json:"method"` // auto or code
		Text   string `json:"instructions"`
	}
	if err := o.ask(ctx, http.MethodPost, at+"authorize", map[string]any{"method": way.at, "inputs": inputs}, &began); err != nil {
		return err
	}
	step := devapi.SigningIn{Step: devapi.SignPage, URL: began.URL, Code: typedCode.FindString(began.Text), Text: began.Text}
	back := map[string]any{"method": way.at}
	if began.Method == "code" {
		step.Takes = true
		if back["code"], err = s.asks(ctx, step); err != nil {
			return err
		}
	} else {
		s.shows(step)
	}
	if err := o.waits(ctx, at+"callback", back); err != nil {
		return cmp.Or(late(ctx), err)
	}
	return nil
}

// openCodeWay is how the provider lets one in. A way that comes back to a browser on this very
// machine is none for somebody who is elsewhere.
func (s *signing) openCodeWay(ctx context.Context, ways []openCodeWay) (openCodeWay, error) {
	for i := range ways {
		ways[i].at = i
	}
	ways = slices.DeleteFunc(ways, func(w openCodeWay) bool {
		return w.Type == "oauth" && strings.Contains(strings.ToLower(w.Label), "browser)")
	})
	switch len(ways) {
	case 0:
		return openCodeWay{Type: "api", Label: "Its API key"}, nil
	case 1:
		return ways[0], nil
	}
	options := make([]devapi.Choice, len(ways))
	for i, w := range ways {
		options[i] = devapi.Choice{Value: itoa(i), Label: strings.TrimSpace(strings.TrimSuffix(w.Label, "(headless)"))}
	}
	chosen, err := s.chooses(ctx, "How?", options...)
	if err != nil {
		return openCodeWay{}, err
	}
	i := slices.IndexFunc(options, func(c devapi.Choice) bool { return c.Value == chosen })
	return ways[max(0, i)], nil
}

// openCodeInputs asks what else a provider wants to know.
func (s *signing) openCodeInputs(ctx context.Context, way openCodeWay) (map[string]string, error) {
	inputs := map[string]string{}
	for _, p := range way.Prompts {
		if w := p.When; w != nil && (inputs[w.Key] == w.Value) != (w.Op == "eq") {
			continue
		}
		step := devapi.SigningIn{Step: devapi.SignType, Label: p.Message, Placeholder: p.Placeholder}
		if p.Type == "select" {
			step.Step = devapi.SignChoose
			for _, o := range p.Options {
				step.Options = append(step.Options, devapi.Choice{Value: o.Value, Label: o.Label, Note: o.Hint})
			}
		}
		text, err := s.asks(ctx, step)
		if err != nil {
			return nil, err
		}
		inputs[p.Key] = text
	}
	return inputs, nil
}
