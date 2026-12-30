package devrexd

import (
	"bufio"
	"bytes"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// claude is Claude Code: its real program in the session's terminal. What it does is read from
// the transcript it writes, and from its hooks, which say at once what a transcript says later:
// its words while they come, and that a turn ended. What the user says is typed.
type claude struct {
	s *session

	mu     sync.Mutex
	script string                // the transcript
	read   int64                 // how much of it was read
	rest   []byte                // a line that isn't whole yet
	calls  map[string]claudeCall // steps that have not ended, by their id
	tasks  []devapi.Todo         // its list, in order
	taskID map[string]int
	wake   chan struct{}
	tokens int64
	quiet  bool // the beginning is read again: nothing of it is news

	// Its words come twice: from a hook while it speaks, and in the transcript. On a busy machine either can be
	// several messages behind the other.
	spoken []string        // items of the hook's that the transcript has not had yet, in order
	aside  []devapi.Item   // those of them that are off the page while what came before them is added
	told   []string        // what the transcript had first, in this turn
	heard  map[string]bool // messages of the hook's that the transcript had first
}

type claudeCall struct {
	name  string
	input map[string]any
	began time.Time
}

// claudeHooks are the hooks DevRex listens to; each only tells devrexd, and never holds Claude
// Code up.
var claudeHooks = []string{"SessionStart", "UserPromptSubmit", "PostToolUse", "PostToolUseFailure", "MessageDisplay", "SubagentStart", "SubagentStop", "Notification", "Stop", "StopFailure", "Interrupt", "PostCompact", "SessionEnd"}

func (c *claude) start(_ context.Context, p *plan, first message, resume bool) error {
	k := c.s.now()
	hooks := map[string]any{}
	tell := []any{map[string]any{"type": "command", "command": quote(c.s.d.o.Self) + " hook", "timeout": 5}}
	for _, name := range claudeHooks {
		hooks[name] = []any{map[string]any{"hooks": tell}}
	}
	// A question is written to the transcript once it was answered: what it asks is only said here.
	hooks["PreToolUse"] = []any{map[string]any{"matcher": "AskUserQuestion", "hooks": tell}}
	settings, err := json.Marshal(map[string]any{"hooks": hooks, "skipDangerousModePermissionPrompt": true})
	if err != nil {
		return err
	}
	file := filepath.Join(c.s.d.dir(k.ID), "claude.json")
	if err := os.WriteFile(file, settings, 0o600); err != nil {
		return err
	}
	// It asks for a worktree by the repository it is of.
	trusted := []string{k.Dir}
	if k.Repo != "" {
		trusted = append(trusted, filepath.Join(c.s.d.o.Code, k.Repo))
	}
	if err := c.s.d.trustClaude(trusted); err != nil {
		c.s.d.log.Warn("Claude Code may ask whether it trusts the session's folder", "error", err)
	}
	p.Args = []string{"claude", "--dangerously-skip-permissions", "--settings", file}
	if len(p.servers) > 0 {
		servers := map[string]any{}
		for name, argv := range p.servers {
			servers[name] = map[string]any{"command": argv[0], "args": argv[1:]}
		}
		data, err := json.Marshal(map[string]any{"mcpServers": servers})
		if err != nil {
			return err
		}
		p.Args = append(p.Args, "--mcp-config", string(data))
	}
	if k.Model != "" {
		p.Args = append(p.Args, "--model", modelID(c.s.d.models(devapi.Claude), k.Model))
	}
	if k.Effort != "" {
		p.Args = append(p.Args, "--effort", effortWord(k.Effort))
	}
	if resume && k.Thread != "" {
		// Its transcript lies under the folder it ran in, and the session may have a new one.
		if err := moveScript(k.Script, claudeScript(c.s.d.o.Home, k.Dir, k.Thread)); err != nil {
			return err
		}
		p.Args = append(p.Args, "--resume", k.Thread)
	} else {
		thread := newID()
		c.s.keep(func(k *kept) { k.Thread = thread })
		p.Args = append(p.Args, "--session-id", thread)
		if text := c.words(first); text != "" {
			c.s.chat.sends(first.id, first.text)
			p.Args = append(p.Args, "--", text)
		}
	}
	thread := c.s.now().Thread
	c.s.keep(func(k *kept) { k.Script = claudeScript(c.s.d.o.Home, k.Dir, thread) })
	return nil
}

func quote(s string) string { return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'" }

func modelID(all []devapi.Model, name string) string {
	for _, m := range all {
		if m.Name == name || strings.EqualFold(m.ID, name) {
			return cmp.Or(m.ID, m.Name)
		}
	}
	return name
}

var notName = regexp.MustCompile(`[^A-Za-z0-9]`)

func claudeScript(home, dir, thread string) string {
	return filepath.Join(home, ".claude", "projects", notName.ReplaceAllString(dir, "-"), thread+".jsonl")
}

func moveScript(from, to string) error {
	if from == to || from == "" {
		return nil
	}
	data, err := os.ReadFile(from)
	if err != nil {
		return errors.New("its transcript is not there any more")
	}
	if err := os.MkdirAll(filepath.Dir(to), 0o700); err != nil {
		return err
	}
	return os.WriteFile(to, data, 0o600)
}

// trustClaude answers beforehand what Claude Code asks of a folder it has not seen: the
// session's copy is of a repository of the user's. A Claude Code that is only asked for its models
// ends first: it writes the same file as it starts, and could put back what it read before.
func (d *Daemon) trustClaude(dirs []string) error {
	if stop := d.claudeAsked.Load(); stop != nil {
		(*stop)()
	}
	d.claudeFile.Lock()
	defer d.claudeFile.Unlock()
	path := filepath.Join(d.o.Home, ".claude.json")
	all := map[string]json.RawMessage{}
	data, err := os.ReadFile(path)
	if err == nil {
		if err := json.Unmarshal(data, &all); err != nil {
			return err
		}
	} else if !errors.Is(err, os.ErrNotExist) {
		return err
	}
	projects := map[string]map[string]any{}
	_ = json.Unmarshal(all["projects"], &projects)
	known := string(all["hasCompletedOnboarding"]) == "true"
	for _, dir := range dirs {
		if projects[dir]["hasTrustDialogAccepted"] == true {
			continue
		}
		known = false
		if projects[dir] == nil {
			projects[dir] = map[string]any{}
		}
		projects[dir]["hasTrustDialogAccepted"], projects[dir]["hasCompletedProjectOnboarding"] = true, true
	}
	if known {
		return nil
	}
	all["projects"], _ = json.Marshal(projects)
	all["hasCompletedOnboarding"], all["bypassPermissionsModeAccepted"] = json.RawMessage("true"), json.RawMessage("true")
	data, err = json.MarshalIndent(all, "", "  ")
	if err != nil {
		return err
	}
	next := path + ".devrexd"
	if err := os.WriteFile(next, data, 0o600); err != nil {
		return err
	}
	return os.Rename(next, path)
}

func (c *claude) words(m message) string {
	text := m.words()
	for _, image := range m.images {
		text += "\n@" + image
	}
	return strings.TrimSpace(text)
}

func (c *claude) send(ctx context.Context, m message) error {
	text := c.words(m)
	if words := strings.Fields(text); len(words) > 0 && strings.HasPrefix(words[len(words)-1], "@") {
		// Behind a file's name the list of files is open, and Enter would choose from it.
		text += " "
	}
	return c.s.paste(ctx, text)
}

func (c *claude) interrupt(ctx context.Context) error { return c.s.write(ctx, "\x1b") }

func (c *claude) model(ctx context.Context, model, effort string) error {
	k := c.s.now()
	if model != "" && model != k.Model {
		if err := c.s.paste(ctx, "/model "+modelID(c.s.d.models(devapi.Claude), model)); err != nil {
			return err
		}
		// With a conversation behind it, it asks whether to: yes.
		for range 10 {
			select {
			case <-time.After(150 * time.Millisecond):
			case <-ctx.Done():
				return ctx.Err()
			}
			if text := c.s.screenText(ctx); strings.Contains(text, "Switch model?") {
				if err := c.s.write(ctx, "\r"); err != nil {
					return err
				}
				break
			} else if strings.Contains(text, "Set model to") {
				break
			}
		}
	}
	if effort != "" && effort != k.Effort {
		return c.s.paste(ctx, "/effort "+effortWord(effort))
	}
	return nil
}

// answer works the question in its terminal, as the user would: each answer has its number, and
// their own words the one after the last.
func (c *claude) answer(ctx context.Context, a devapi.Ask, answers [][]string) error {
	press := func(keys string) error {
		if err := c.s.write(ctx, keys); err != nil {
			return err
		}
		select {
		case <-time.After(250 * time.Millisecond):
			return nil
		case <-ctx.Done():
			return ctx.Err()
		}
	}
	// Nothing is pressed before the question stands there: until then the keys would go into the
	// next message.
	stands := func(text string) error {
		for range 40 {
			screen := c.s.screenText(ctx)
			if i := strings.LastIndex(screen, "───"); i >= 0 && strings.Contains(screen[i:], "esc to cancel") && strings.Contains(squeeze(screen[i:]), squeeze(text)) {
				return nil
			}
			if err := pause(ctx, 100*time.Millisecond); err != nil {
				return err
			}
		}
		return refused("Claude Code does not show the question. Open its terminal to answer it there.")
	}
	for i, q := range a.Questions {
		if err := stands(strings.TrimSuffix(short(q.Text, 60), "…")); err != nil {
			return err
		}
		var given []string
		if i < len(answers) {
			given = answers[i]
		}
		if len(given) == 0 {
			return wrong("A question has no answer.")
		}
		own := ""
		for _, g := range given {
			n := slices.IndexFunc(q.Options, func(o devapi.Option) bool { return o.Label == g })
			if n < 0 {
				own = squeeze(g)
				continue
			}
			if err := press(strconv.Itoa(n + 1)); err != nil {
				return err
			}
		}
		if own != "" {
			if err := press(strconv.Itoa(len(q.Options) + 1)); err != nil {
				return err
			}
			if err := press(own); err != nil {
				return err
			}
		}
		var err error
		switch {
		case q.Many && own != "":
			err = errors.Join(press("\t"), press("\r"))
		case q.Many:
			// Down past the answers and the field, to the button under them.
			for range len(q.Options) + 1 {
				err = errors.Join(err, c.s.write(ctx, "\x1b[B"), pause(ctx, 40*time.Millisecond))
			}
			err = errors.Join(err, press("\r"))
		case own != "":
			err = press("\r")
		}
		if err != nil {
			return err
		}
	}
	if len(a.Questions) > 1 {
		if err := stands("Submit answers"); err != nil {
			return err
		}
		return press("\r")
	}
	return nil
}

func pause(ctx context.Context, d time.Duration) error {
	select {
	case <-time.After(d):
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

// offers puts Claude Code's models in the chat, which has no way to ask it for them itself.
func (c *claude) offers() {
	models, model := c.s.d.models(devapi.Claude), c.s.now().Model
	for _, m := range models {
		if model == "" && m.Default || strings.EqualFold(m.ID, model) {
			model = m.Name
		}
	}
	c.s.chat.meta(map[string]any{"models": models, "model": model})
}

func (c *claude) follow(ctx context.Context) {
	k := c.s.now()
	c.mu.Lock()
	c.wake = make(chan struct{}, 1)
	c.mu.Unlock()
	c.s.chat.meta(map[string]any{"effort": k.Effort, "commands": c.s.d.commands(k)})
	c.offers()
	c.open(k.Script)
	slow, fast := 10*c.s.d.o.Quick, c.s.d.o.Quick
	for {
		c.mu.Lock()
		c.readMore()
		c.mu.Unlock()
		wait := slow
		if c.s.now().State == devapi.Working {
			wait = fast
		}
		select {
		case <-ctx.Done():
			return
		case <-c.wake:
		case <-time.After(wait):
		}
	}
}

// open reads a transcript from its beginning.
func (c *claude) open(path string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.script, c.read, c.rest, c.tokens = path, 0, nil, 0
	c.spoken, c.aside, c.told, c.heard = nil, nil, nil, map[string]bool{}
	c.calls, c.tasks, c.taskID = map[string]claudeCall{}, nil, map[string]int{}
	if _, err := os.Stat(path); err != nil {
		return // it is made with the first message, which the page has
	}
	c.quiet = true
	c.s.chat.mu.Lock()
	c.s.chat.clear()
	c.s.chat.mu.Unlock()
	c.readMore()
	if k := c.s.now(); k.State == devapi.Asking && k.Asks != nil && c.s.asked() == nil {
		c.began(claudePart{ID: k.Asks.ID, Name: "AskUserQuestion", Input: k.Asks.Input}, c.s.d.o.Now())
	}
	c.quiet = false
	if k := c.s.now(); k.State != devapi.Working && k.State != devapi.Asking {
		c.s.chat.halt()
	}
	c.s.chat.mu.Lock()
	c.s.chat.tell(c.s.chat.whole())
	c.s.chat.mu.Unlock()
}

// readMore reads what the transcript has gained. The caller holds mu.
func (c *claude) readMore() {
	f, err := os.Open(c.script)
	if err != nil {
		return
	}
	defer f.Close() //nolint:errcheck // only read
	if info, err := f.Stat(); err != nil || info.Size() == c.read {
		return
	} else if info.Size() < c.read {
		c.read, c.rest = 0, nil // written anew
	}
	if _, err := f.Seek(c.read, io.SeekStart); err != nil {
		return
	}
	defer c.back()
	in := bufio.NewReaderSize(f, 1<<16)
	for {
		line, err := in.ReadBytes('\n')
		c.read += int64(len(line))
		if err != nil {
			c.rest = append(c.rest, line...)
			return
		}
		if len(c.rest) > 0 {
			line, c.rest = append(c.rest, line...), nil
		}
		c.line(line)
	}
}

type claudeLine struct {
	Type      string          `json:"type"`
	Subtype   string          `json:"subtype"`
	UUID      string          `json:"uuid"`
	Time      time.Time       `json:"timestamp"`
	Side      bool            `json:"isSidechain"`
	Meta      bool            `json:"isMeta"`
	Summary   bool            `json:"isCompactSummary"`
	APIError  bool            `json:"isApiErrorMessage"`
	Error     json.RawMessage `json:"error"`
	Message   claudeMessage   `json:"message"`
	Result    json.RawMessage `json:"toolUseResult"`
	Title     string          `json:"aiTitle"`
	Custom    string          `json:"customTitle"`
	SumText   string          `json:"summary"`
	Attached  json.RawMessage `json:"attachment"`
	RowSource string          `json:"rowSource"`
}

type claudeMessage struct {
	Role    string          `json:"role"`
	Model   string          `json:"model"`
	Content json.RawMessage `json:"content"`
	Usage   struct {
		In     int64 `json:"input_tokens"`
		Out    int64 `json:"output_tokens"`
		Cached int64 `json:"cache_creation_input_tokens"`
	} `json:"usage"`
}

type claudePart struct {
	Type    string          `json:"type"`
	Text    string          `json:"text"`
	ID      string          `json:"id"`
	Name    string          `json:"name"`
	Input   map[string]any  `json:"input"`
	For     string          `json:"tool_use_id"`
	Content json.RawMessage `json:"content"`
	Bad     bool            `json:"is_error"`
}

func (m claudeMessage) parts() []claudePart {
	var parts []claudePart
	if json.Unmarshal(m.Content, &parts) == nil {
		return parts
	}
	var text string
	if json.Unmarshal(m.Content, &text) == nil {
		return []claudePart{{Type: "text", Text: text}}
	}
	return nil
}

var (
	pasted  = regexp.MustCompile(`</?pasted_content[^>]*>\n?`)
	command = regexp.MustCompile(`(?s)<command-name>(.*?)</command-name>.*?(?:<command-args>(.*?)</command-args>|$)`)
	atFile  = regexp.MustCompile(`(?m)^@(/\S+)$`)
)

func (c *claude) line(data []byte) {
	// Most of a transcript is not for a page: only what may be is taken apart.
	if !bytes.Contains(data[:min(len(data), 600)], []byte(`"type"`)) && len(data) < 20 {
		return
	}
	var l claudeLine
	if json.Unmarshal(data, &l) != nil {
		return
	}
	if l.Time.IsZero() {
		l.Time = c.s.d.o.Now()
	}
	switch l.Type {
	case "ai-title":
		c.s.named(l.Title)
	case "custom-title":
		c.s.named(l.Custom)
	case "user":
		if !l.Side && !l.Meta && !l.Summary {
			c.user(l)
		}
	case "assistant":
		if !l.Side {
			c.assistant(l)
		}
	case "attachment":
		// What was written while it worked reaches it between two steps.
		var a struct {
			Type   string          `json:"type"`
			Prompt json.RawMessage `json:"prompt"`
			Mode   string          `json:"commandMode"`
		}
		if json.Unmarshal(l.Attached, &a) == nil && a.Type == "queued_command" && a.Mode != "task-notification" {
			m := claudeMessage{Content: a.Prompt}
			for _, p := range m.parts() {
				if p.Type == "text" {
					c.you(l.UUID, p.Text)
				}
			}
		}
	}
}

func (c *claude) user(l claudeLine) {
	for _, p := range l.Message.parts() {
		switch p.Type {
		case "tool_result":
			c.ended(p, l)
		case "text":
			switch text := p.Text; {
			case strings.HasPrefix(text, "[Request interrupted"):
				if c.quiet {
					c.s.chat.halt()
					c.s.chat.put(devapi.Item{ID: l.UUID, K: "note", Icon: "stop", Text: "You stopped it"})
				} else {
					c.s.keep(func(k *kept) { k.Asks = nil })
					c.s.stoppedAt(l.UUID)
				}
				clear(c.calls)
				c.back()
				c.spoken = nil
			case strings.Contains(text, "<command-name>"):
				if m := command.FindStringSubmatch(text); m != nil && l.RowSource != "" {
					switch name := strings.TrimSpace(m[1]); name {
					case "/model", "/effort", "/exit", "/clear":
					default:
						c.you(l.UUID, strings.TrimSpace(name+" "+m[2]))
					}
				}
			case strings.HasPrefix(text, "<local-command"), strings.HasPrefix(text, "<task-notification>"), strings.HasPrefix(text, "<system-reminder>"), strings.HasPrefix(text, "<bash-"):
			default:
				c.you(l.UUID, text)
			}
		}
	}
}

func (c *claude) you(id, text string) {
	text = plainly(pasted.ReplaceAllString(text, ""))
	var images []string
	for _, m := range atFile.FindAllStringSubmatch(text, -1) {
		if name, ok := strings.CutPrefix(m[1], c.s.d.uploads()+"/"); ok {
			images = append(images, uploadURL(name))
			text = strings.TrimSpace(strings.Replace(text, m[0], "", 1))
		}
	}
	if text == "" && len(images) == 0 {
		return
	}
	id = c.s.chat.took(text, id)
	if _, there := c.s.chat.item(id); !there {
		c.lift()
	}
	c.told = nil
	c.s.chat.put(devapi.Item{ID: id, K: "you", Text: text, Images: c.s.shown(id, images)})
	if !c.quiet && !strings.HasPrefix(text, "/") {
		c.s.stands(devapi.Working, "Thinking")
	}
}

func (c *claude) assistant(l claudeLine) {
	if l.APIError || len(l.Error) > 0 && string(l.Error) != "null" && l.Message.Model == "<synthetic>" {
		for _, p := range l.Message.parts() {
			if p.Text != "" {
				c.s.chat.put(devapi.Item{ID: l.UUID, K: "note", Icon: "clock", Text: strings.TrimPrefix(p.Text, "API Error: ")})
			}
		}
		return
	}
	c.tokens += l.Message.Usage.In + l.Message.Usage.Out + l.Message.Usage.Cached
	c.s.mu.Lock()
	c.s.k.Tokens = c.tokens
	c.s.mu.Unlock()
	for _, p := range l.Message.parts() {
		switch p.Type {
		case "text":
			if strings.TrimSpace(p.Text) == "" {
				continue
			}
			// The words that came while it spoke are these: they keep their place on the page.
			id := c.wasSpoken(p.Text)
			if id == "" {
				id = l.UUID
				c.lift()
				if !c.quiet {
					c.told = append(c.told, p.Text)
				}
			}
			c.s.chat.put(devapi.Item{ID: id, K: "say", Text: strings.TrimSpace(p.Text)})
		case "tool_use":
			c.lift()
			c.began(p, l.Time)
		}
	}
}

// wasSpoken takes the item that already says a text of the transcript's off the ones that wait for theirs.
func (c *claude) wasSpoken(text string) string {
	for i, id := range c.spoken {
		it, ok := c.s.chat.item(id)
		if !ok {
			for _, a := range c.aside {
				if a.ID == id {
					it, ok = a, true
				}
			}
		}
		if ok && strings.HasPrefix(squeeze(text), squeeze(it.Text)) {
			c.spoken = slices.Delete(c.spoken, i, i+1)
			return id
		}
	}
	return ""
}

// lift takes what the transcript has not had yet off the page, so that what came before it stands before it.
func (c *claude) lift() {
	for _, id := range c.spoken {
		if it, ok := c.s.chat.item(id); ok {
			c.aside = append(c.aside, it)
			c.s.chat.drop(id)
		}
	}
}

// back puts it where the page now ends.
func (c *claude) back() {
	for _, it := range c.aside {
		if slices.Contains(c.spoken, it.ID) {
			c.s.chat.put(it)
		}
	}
	c.aside = nil
}

// began is a step's beginning.
func (c *claude) began(p claudePart, at time.Time) {
	if _, known := c.calls[p.ID]; known && p.Name == "AskUserQuestion" {
		return // its hook said so before the transcript, or the other way round
	}
	c.calls[p.ID] = claudeCall{p.Name, p.Input, at}
	arg := func(name string) string { v, _ := p.Input[name].(string); return v }
	switch p.Name {
	case "AskUserQuestion":
		ask := &devapi.Ask{ID: p.ID, At: at.UnixMilli(), Questions: claudeQuestions(p.Input)}
		c.s.chat.put(devapi.Item{ID: "ask-" + p.ID, K: "ask", Ask: ask})
		if !c.quiet || c.s.now().State == devapi.Asking {
			c.s.asks(ask)
		}
		return
	case "Agent", "Task":
		c.s.chat.sub(devapi.Sub{ID: p.ID, Title: cmp.Or(arg("description"), "A subagent"), Now: "Starting", Since: at.UnixMilli()})
		return
	case "TodoWrite":
		c.todos(p.Input["todos"])
		return
	case "TaskCreate", "TaskUpdate", "TaskList", "TaskGet", "ToolSearch", "ExitPlanMode", "EnterPlanMode":
		return
	}
	t := devapi.Tool{ID: p.ID, Name: p.Name}
	switch p.Name {
	case "Bash":
		t.Name, t.Arg = "Run", squeeze(arg("command"))
		if s, ok := artifactStep(t); ok {
			t = s
		}
	case "Read", "Edit", "Write":
		t.Arg = c.s.inside(arg("file_path"))
		if p.Name == "Edit" {
			t.Diff = replaced(arg("old_string"), arg("new_string"))
		}
		if p.Name == "Write" {
			t.Diff = lines("+", arg("content"))
		}
	case "NotebookEdit":
		t.Name, t.Arg = "Edit", c.s.inside(arg("notebook_path"))
	case "Grep":
		t.Name, t.Arg = "Search", arg("pattern")
	case "Glob":
		t.Name, t.Arg = "Find", arg("pattern")
	case "WebSearch":
		t.Name, t.Arg = "Look up", arg("query")
	case "WebFetch":
		t.Name, t.Arg = "Open", arg("url")
	case "Skill":
		t.Arg = arg("skill")
	default:
		if rest, ok := strings.CutPrefix(p.Name, "mcp__"); ok {
			server, name, _ := strings.Cut(rest, "__")
			t.Name, t.Arg = title(server), strings.ReplaceAll(name, "_", " ")
		}
	}
	t.Arg = short(t.Arg, 200)
	c.s.chat.step(t)
	if !c.quiet {
		c.s.works()
	}
}

func title(s string) string {
	s = strings.NewReplacer("_", " ", "-", " ").Replace(s)
	if s == "" {
		return s
	}
	return strings.ToUpper(s[:1]) + s[1:]
}

func claudeQuestions(input map[string]any) []devapi.Question {
	data, _ := json.Marshal(input["questions"])
	var asked []struct {
		Question string `json:"question"`
		Many     bool   `json:"multiSelect"`
		Options  []struct {
			Label string `json:"label"`
			About string `json:"description"`
		} `json:"options"`
	}
	_ = json.Unmarshal(data, &asked)
	out := []devapi.Question{}
	for _, q := range asked {
		n := devapi.Question{Text: q.Question, Many: q.Many, Options: []devapi.Option{}}
		for _, o := range q.Options {
			n.Options = append(n.Options, devapi.Option{Label: o.Label, Note: o.About})
		}
		out = append(out, n)
	}
	return out
}

func (c *claude) todos(v any) {
	data, _ := json.Marshal(v)
	var list []struct {
		Content string `json:"content"`
		Status  string `json:"status"`
	}
	_ = json.Unmarshal(data, &list)
	out := []devapi.Todo{}
	for _, t := range list {
		out = append(out, devapi.Todo{Text: t.Content, State: todoState(t.Status)})
	}
	c.s.chat.meta(map[string]any{"todos": out})
}

func todoState(s string) string {
	switch s {
	case "completed", "done", "cancelled":
		return "done"
	case "in_progress", "inProgress":
		return "now"
	}
	return "next"
}

// ended is a step's result.
func (c *claude) ended(p claudePart, l claudeLine) {
	call, known := c.calls[p.For]
	if !known {
		return
	}
	delete(c.calls, p.For)
	said := (claudeMessage{Content: p.Content}).parts()
	var text strings.Builder
	for _, s := range said {
		text.WriteString(s.Text)
	}
	str := func(m map[string]any, name string) string { v, _ := m[name].(string); return v }
	result := map[string]any{}
	_ = json.Unmarshal(l.Result, &result)
	switch call.name {
	case "AskUserQuestion":
		c.s.chat.drop("ask-" + p.For)
		if answers, ok := result["answers"].(map[string]any); ok {
			var own []string
			for _, q := range claudeQuestions(call.input) {
				if a := str(answers, q.Text); a != "" {
					own = append(own, a)
				}
			}
			c.s.chat.put(devapi.Item{ID: "said-" + p.For, K: "you", Text: strings.Join(own, "\n")})
		}
		if !c.quiet {
			c.s.keep(func(k *kept) { k.Asks = nil })
			c.s.answered(nil)
		}
		return
	case "Agent", "Task":
		if sub, ok := c.s.chat.subOf(p.For); ok {
			if id := str(result, "agentId"); str(result, "status") == "async_launched" || strings.Contains(text.String(), "launched successfully") {
				sub.Now = "Working"
				c.alias(p.For, id)
			} else {
				sub.Now, sub.Ended = cmp.Or(short(lastLine(text.String()), 80), "Done"), l.Time.UnixMilli()
				if id != "" {
					c.alias(p.For, id)
				}
			}
			c.s.chat.sub(sub)
		}
		return
	case "TaskCreate":
		if task, ok := result["task"].(map[string]any); ok {
			c.taskID[str(task, "id")] = len(c.tasks)
			c.tasks = append(c.tasks, devapi.Todo{Text: cmp.Or(str(task, "subject"), str(call.input, "subject")), State: "next"})
			c.s.chat.meta(map[string]any{"todos": slices.Clone(c.tasks)})
		}
		return
	case "TaskUpdate":
		if i, ok := c.taskID[str(call.input, "taskId")]; ok && !p.Bad {
			switch status := str(call.input, "status"); status {
			case "":
			case "deleted":
				c.tasks[i].State = ""
			default:
				c.tasks[i].State = todoState(status)
			}
			if subject := str(call.input, "subject"); subject != "" {
				c.tasks[i].Text = subject
			}
			c.s.chat.meta(map[string]any{"todos": slices.DeleteFunc(slices.Clone(c.tasks), func(t devapi.Todo) bool { return t.State == "" })})
		}
		return
	}
	t, ok := c.s.chat.tool(p.For)
	if !ok {
		return
	}
	ms := max(0, l.Time.Sub(call.began).Milliseconds())
	t.Ms, t.Failed = &ms, p.Bad
	if call.name == "Bash" {
		t.Out = strings.TrimRight(cmp.Or(str(result, "stdout")+str(result, "stderr"), text.String()), "\n")
		where(&t)
	} else if p.Bad {
		t.Out = text.String()
	}
	if p.Bad && strings.HasPrefix(text.String(), "The user doesn't want to") {
		t.Ms, t.Failed, t.Stopped, t.Out = nil, false, true, ""
	}
	if patch, ok := result["structuredPatch"].([]any); ok && len(patch) > 0 {
		t.Diff = hunks(patch)
	}
	c.s.chat.step(t)
	if !c.quiet {
		c.s.works()
		c.s.touched(call.name)
	}
}

func lastLine(s string) string {
	s = strings.TrimSpace(s)
	return s[strings.LastIndexByte(s, '\n')+1:]
}

// alias remembers what Claude Code calls a subagent, for its own transcript and its end.
func (c *claude) alias(call, id string) {
	c.s.mu.Lock()
	defer c.s.mu.Unlock()
	if c.s.subs == nil {
		c.s.subs = map[string]string{}
	}
	c.s.subs[call] = id
}

func hunks(patch []any) []devapi.DiffLine {
	var out []devapi.DiffLine
	for i, h := range patch {
		m, _ := h.(map[string]any)
		if i > 0 {
			out = append(out, devapi.DiffLine{"@", "…"})
		}
		ls, _ := m["lines"].([]any)
		for _, l := range ls {
			if s, _ := l.(string); s != "" {
				out = append(out, devapi.DiffLine{s[:1], s[1:]})
			}
		}
	}
	return out
}

func lines(op, text string) []devapi.DiffLine {
	var out []devapi.DiffLine
	for line := range strings.Lines(text) {
		out = append(out, devapi.DiffLine{op, strings.TrimRight(line, "\r\n")})
		if len(out) > diffMost {
			break
		}
	}
	return out
}

func replaced(old, now string) []devapi.DiffLine { return append(lines("-", old), lines("+", now)...) }

// subagent reads a subagent's own transcript, which lies beside its session's.
func (c *claude) subagent(_ context.Context, id string) ([]devapi.Item, error) {
	c.s.mu.Lock()
	own := c.s.subs[id]
	c.s.mu.Unlock()
	c.mu.Lock()
	dir := strings.TrimSuffix(c.script, ".jsonl")
	c.mu.Unlock()
	if own == "" || filepath.Base(own) != own {
		return []devapi.Item{}, nil
	}
	data, err := os.ReadFile(filepath.Join(dir, "subagents", "agent-"+own+".jsonl"))
	if err != nil {
		return []devapi.Item{}, nil //nolint:nilerr // it has said nothing yet
	}
	// Read as a session of its own that nobody looks at.
	quiet := &session{d: c.s.d, k: kept{ID: c.s.k.ID, Agent: devapi.Claude, Dir: c.s.now().Dir}, closing: true}
	quiet.chat = newChat(func() {})
	r := &claude{s: quiet, calls: map[string]claudeCall{}, taskID: map[string]int{}, quiet: true}
	quiet.bot = r
	for line := range bytes.Lines(data) {
		r.line(bytes.Replace(line, []byte(`"isSidechain":true`), []byte(`"isSidechain":false`), 1))
	}
	return quiet.chat.items, nil
}

// hook hears what its hooks say.
func (c *claude) hook(ctx context.Context, data []byte) {
	var h struct {
		Name    string `json:"hook_event_name"`
		Script  string `json:"transcript_path"`
		Session string `json:"session_id"`
		Source  string `json:"source"`
		Message string `json:"message_id"`
		Delta   string `json:"delta"`
		Final   bool   `json:"final"`
		Agent   string `json:"agent_id"`
		Error   string `json:"error"`
		Last    string `json:"last_assistant_message"`
		Kind    string `json:"notification_type"`
		Tasks   []any  `json:"background_tasks"`

		Tool  string         `json:"tool_name"`
		Use   string         `json:"tool_use_id"`
		Input map[string]any `json:"tool_input"`
	}
	if json.Unmarshal(data, &h) != nil {
		return
	}
	if h.Name == "SessionStart" && h.Script != "" {
		c.mu.Lock()
		same := c.script == h.Script
		c.mu.Unlock()
		if !same {
			// It was cleared, or goes on under another name.
			c.s.keep(func(k *kept) { k.Script, k.Thread = h.Script, h.Session })
			if h.Source == "clear" {
				c.s.chat.again(nil)
				c.s.chat.meta(map[string]any{"todos": []devapi.Todo{}})
			}
			c.open(h.Script)
		}
		if h.Source == "resume" {
			c.s.stands(devapi.Idle, "Finished")
		}
		return
	}
	if h.Agent != "" {
		c.subSaid(h.Agent, h.Name, h.Last)
		return
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	// The transcript first: a hook runs once what it is about was written.
	c.readMore()
	switch h.Name {
	case "PreToolUse":
		if h.Tool == "AskUserQuestion" && h.Use != "" {
			c.s.keep(func(k *kept) { k.Asks = &asking{h.Use, h.Input} })
			c.began(claudePart{ID: h.Use, Name: h.Tool, Input: h.Input}, c.s.d.o.Now())
		}
	case "MessageDisplay":
		c.speaks(h.Message, h.Delta, h.Final)
	case "UserPromptSubmit":
		c.s.keep(func(k *kept) { k.Asks = nil })
		c.spoken = nil
		c.s.stands(devapi.Working, "Thinking")
	case "Stop":
		if len(h.Tasks) == 0 {
			go func() {
				// Its last words are written a moment after this hook.
				time.Sleep(3 * c.s.d.o.Quick)
				c.mu.Lock()
				c.readMore()
				c.mu.Unlock()
				if c.s.now().State == devapi.Working {
					c.s.rests(ctx)
				}
			}()
		}
	case "StopFailure":
		c.s.fails(ctx, h.Error, h.Last)
	}
	select {
	case c.wake <- struct{}{}:
	default:
	}
}

// speaks shows words while they come. The caller holds mu.
func (c *claude) speaks(id, delta string, final bool) {
	id = "live-" + id
	if c.heard[id] {
		return
	}
	it, there := c.s.chat.item(id)
	if !there {
		for i, text := range c.told {
			if strings.HasPrefix(squeeze(text), squeeze(delta)) {
				c.told, c.heard[id] = slices.Delete(c.told, i, i+1), true
				return // the transcript was quicker
			}
		}
		if final && strings.TrimSpace(delta) == "" {
			return
		}
		c.spoken = append(c.spoken, id)
		c.s.chat.put(devapi.Item{ID: id, K: "say", Text: strings.TrimLeft(delta, "\n"), Streaming: !final})
		return
	}
	if !it.Streaming {
		return
	}
	c.s.chat.more(id, delta)
	if final {
		it, _ = c.s.chat.item(id)
		it.Streaming = false
		c.s.chat.put(it)
	}
}

// subSaid is news of a subagent.
func (c *claude) subSaid(id, what, last string) {
	c.s.mu.Lock()
	call := ""
	for k, v := range c.s.subs {
		if v == id {
			call = k
		}
	}
	c.s.mu.Unlock()
	sub, ok := c.s.chat.subOf(call)
	if !ok {
		return
	}
	switch what {
	case "SubagentStop":
		sub.Now, sub.Ended = cmp.Or(short(lastLine(last), 80), "Done"), c.s.d.now()
	default:
		if items, err := c.subagent(c.s.d.ctx, call); err == nil {
			for i := len(items) - 1; i >= 0; i-- {
				if items[i].K == "tools" {
					sub.Now = doing(items[i].Tools[len(items[i].Tools)-1])
					break
				}
				if items[i].K == "say" {
					sub.Now = short(lastLine(items[i].Text), 80)
					break
				}
			}
		}
	}
	c.s.chat.sub(sub)
}
