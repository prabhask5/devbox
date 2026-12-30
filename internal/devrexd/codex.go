package devrexd

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
)

// codex is Codex: its own app server beside its real terminal, both of the session. The
// terminal and devrexd are two clients of that server, so that what one says the other shows.
type codex struct {
	s *session

	mu     sync.Mutex
	ws     *websocket.Conn
	up     chan struct{} // closed while the thread is followed
	next   int
	calls  map[int]chan codexAnswer
	thread string
	turn   string                     // the turn it is in
	began  string                     // the last turn that had anything in it
	asked  map[string]json.RawMessage // the server's own question for an ask, by the ask's id
	fields map[string][]string        // the questions' ids of an ask
	open   *devapi.Ask                // one it asked in a message: the next message answers it
	diff   map[string]bool
	subs   map[string]string // a subagent's thread, by what the chat calls it
	models []devapi.Model
}

type codexAnswer struct {
	result json.RawMessage
	err    error
}

func (c *codex) socket() string { return filepath.Join(c.s.d.dir(c.s.k.ID), "codex.sock") }

func (c *codex) start(_ context.Context, p *plan, first message, resume bool) error {
	k := c.s.now()
	options := []string{
		"-c", `approval_policy="never"`, "-c", `sandbox_mode="danger-full-access"`, "-c", "check_for_update_on_startup=false",
		"--enable", "default_mode_request_user_input", "-c", fmt.Sprintf(`projects.%q.trust_level="trusted"`, k.Dir),
	}
	if k.Model != "" {
		options = append(options, "-c", fmt.Sprintf("model=%q", modelID(c.s.d.models(devapi.Codex), k.Model)))
	}
	if k.Effort != "" {
		options = append(options, "-c", fmt.Sprintf("model_reasoning_effort=%q", effortWord(k.Effort)))
	}
	for name, argv := range p.servers {
		args, _ := json.Marshal(argv[1:])
		options = append(options, "-c", fmt.Sprintf("mcp_servers.%s.command=%q", name, argv[0]), "-c", fmt.Sprintf("mcp_servers.%s.args=%s", name, args),
			"-c", fmt.Sprintf(`mcp_servers.%s.env_vars=["DEVREXD_SOCKET","DEVREX_SESSION"]`, name))
	}
	at := "unix://" + c.socket()
	p.Beside = append([]string{"codex", "app-server", "--listen", at}, options...)
	p.Wait = c.socket()
	p.Args = []string{"codex", "--remote", at} // what it may do is its server's to say
	if resume && k.Thread != "" {
		p.Args = append(p.Args, "resume", k.Thread)
	} else {
		c.s.keep(func(k *kept) { k.Thread = "" })
		c.mu.Lock()
		c.thread = ""
		c.mu.Unlock()
		if first.text != "" || len(first.images) > 0 {
			c.s.mu.Lock()
			c.s.first = &first
			c.s.mu.Unlock()
		}
	}
	return nil
}

// follow stays connected to its app server for as long as there is one.
func (c *codex) follow(ctx context.Context) {
	k := c.s.now()
	c.s.chat.meta(map[string]any{"model": k.Model, "effort": k.Effort, "commands": c.s.d.commands(k)})
	for ctx.Err() == nil {
		if err := c.listen(ctx); err != nil && ctx.Err() == nil {
			c.s.d.log.Debug("codex: not connected", "session", k.ID, "error", err)
		}
		_ = pause(ctx, 2*c.s.d.o.Quick)
	}
}

func (c *codex) listen(ctx context.Context) error {
	ctx, stop := context.WithCancel(ctx)
	defer stop()
	dctx, done := context.WithTimeout(ctx, 5*time.Second)
	ws, resp, err := websocket.Dial(dctx, "ws://codex/", &websocket.DialOptions{HTTPClient: client(c.socket(), 0)})
	done()
	if resp != nil && resp.Body != nil {
		_ = resp.Body.Close()
	}
	if err != nil {
		return err
	}
	defer ws.CloseNow() //nolint:errcheck // over either way
	ws.SetReadLimit(64 << 20)
	c.mu.Lock()
	c.ws, c.calls, c.up = ws, map[int]chan codexAnswer{}, make(chan struct{})
	if c.asked == nil {
		c.asked, c.fields, c.subs, c.diff = map[string]json.RawMessage{}, map[string][]string{}, map[string]string{}, map[string]bool{}
	}
	c.mu.Unlock()
	defer func() {
		c.mu.Lock()
		defer c.mu.Unlock()
		c.ws = nil
		for id, ch := range c.calls {
			ch <- codexAnswer{err: errors.New("the server of Codex went away")}
			delete(c.calls, id)
		}
	}()
	failed := make(chan error, 1)
	go func() { failed <- c.read(ctx, ws) }()
	go func() {
		if err := c.enter(ctx); err != nil {
			stop()
		}
	}()
	select {
	case err := <-failed:
		return err
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (c *codex) read(ctx context.Context, ws *websocket.Conn) error {
	for {
		_, data, err := ws.Read(ctx)
		if err != nil {
			return err
		}
		var m struct {
			ID     json.RawMessage `json:"id"`
			Method string          `json:"method"`
			Params json.RawMessage `json:"params"`
			Result json.RawMessage `json:"result"`
			Error  *struct {
				Message string `json:"message"`
			} `json:"error"`
		}
		if json.Unmarshal(data, &m) != nil {
			continue
		}
		switch {
		case m.Method != "" && len(m.ID) > 0:
			c.request(m.ID, m.Method, m.Params)
		case m.Method != "":
			c.said(ctx, m.Method, m.Params)
		default:
			id, _ := strconv.Atoi(string(m.ID))
			c.mu.Lock()
			ch := c.calls[id]
			delete(c.calls, id)
			c.mu.Unlock()
			if ch != nil {
				a := codexAnswer{result: m.Result}
				if m.Error != nil {
					a.err = errors.New(m.Error.Message)
				}
				ch <- a
			}
		}
	}
}

func (c *codex) call(ctx context.Context, method string, params, into any) error {
	ctx, done := context.WithTimeout(ctx, 30*time.Second)
	defer done()
	ch := make(chan codexAnswer, 1)
	c.mu.Lock()
	if c.ws == nil {
		c.mu.Unlock()
		return problem{http.StatusBadGateway, devapi.CodeLine, "Codex is still starting. Try again in a moment."}
	}
	c.next++
	id, ws := c.next, c.ws
	c.calls[id] = ch
	c.mu.Unlock()
	data, err := json.Marshal(map[string]any{"id": id, "method": method, "params": params})
	if err != nil {
		return err
	}
	if err := ws.Write(ctx, websocket.MessageText, data); err != nil {
		return err
	}
	select {
	case a := <-ch:
		if a.err != nil || into == nil {
			return a.err
		}
		return json.Unmarshal(a.result, into)
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (c *codex) tell(ctx context.Context, v any) error {
	c.mu.Lock()
	ws := c.ws
	c.mu.Unlock()
	if ws == nil {
		return problem{http.StatusBadGateway, devapi.CodeLine, "Codex is still starting. Try again in a moment."}
	}
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	return ws.Write(ctx, websocket.MessageText, data)
}

// enter says who is there, finds the thread its terminal opened, and follows it.
func (c *codex) enter(ctx context.Context) error {
	err := c.call(ctx, "initialize", map[string]any{
		"clientInfo": map[string]string{"name": "devrex", "title": "DevRex", "version": c.s.d.o.Version}, "capabilities": map[string]any{"experimentalApi": true},
	}, nil)
	if err != nil {
		return err
	}
	if err := c.tell(ctx, map[string]string{"method": "initialized"}); err != nil {
		return err
	}
	c.trust(ctx)
	c.offers(ctx)
	thread := c.s.now().Thread
	for thread == "" {
		var loaded struct {
			Data []string `json:"data"`
		}
		if err := c.call(ctx, "thread/loaded/list", struct{}{}, &loaded); err != nil {
			return err
		}
		if len(loaded.Data) > 0 {
			thread = loaded.Data[0]
			break
		}
		if err := pause(ctx, c.s.d.o.Quick); err != nil {
			return err
		}
	}
	c.mu.Lock()
	c.thread = thread
	c.mu.Unlock()
	c.s.mu.Lock()
	first := c.s.first
	c.s.first = nil
	c.s.mu.Unlock()
	if first != nil {
		c.s.chat.sends(first.id, first.text)
		if err := c.turnStart(ctx, *first); err != nil {
			c.s.failed("Codex did not take the message: " + err.Error())
			return err
		}
	}
	// A thread is there to be followed once something was said in it.
	for {
		var got codexThread
		err := c.call(ctx, "thread/resume", map[string]string{"threadId": thread}, &got)
		if err == nil {
			c.s.keep(func(k *kept) { k.Thread, k.Script = thread, got.Thread.Path })
			c.whole(got)
			c.mu.Lock()
			close(c.up)
			c.mu.Unlock()
			return nil
		}
		if err := pause(ctx, 2*c.s.d.o.Quick); err != nil {
			return err
		}
	}
}

type codexThread struct {
	Model  string `json:"model"`
	Effort string `json:"reasoningEffort"`
	Thread struct {
		Path   string `json:"path"`
		Name   string `json:"name"`
		Status struct {
			Type string `json:"type"`
		} `json:"status"`
		Turns []struct {
			ID     string      `json:"id"`
			Status string      `json:"status"`
			Items  []codexItem `json:"items"`
			Error  *codexError `json:"error"`
		} `json:"turns"`
	} `json:"thread"`
}

type codexError struct {
	Message string          `json:"message"`
	Info    json.RawMessage `json:"codexErrorInfo"`
}

// trust has Codex run the hooks the user's own configuration registers: devbox's, their dotfiles'
// and the kits'. Codex runs a new one only once somebody said yes to it in its /hooks, a question
// nobody sees here. A repository's own hooks are left for the user to trust.
func (c *codex) trust(ctx context.Context) {
	var got struct {
		Data []struct {
			Hooks []struct {
				Key    string `json:"key"`
				Hash   string `json:"currentHash"`
				Source string `json:"source"`
				Trust  string `json:"trustStatus"`
			} `json:"hooks"`
		} `json:"data"`
	}
	if c.call(ctx, "hooks/list", map[string]any{"cwds": []string{c.s.now().Dir}}, &got) != nil {
		return
	}
	edits := []map[string]any{}
	for _, at := range got.Data {
		for _, h := range at.Hooks {
			if h.Source == "user" && h.Trust != "trusted" {
				edits = append(edits, map[string]any{"keyPath": fmt.Sprintf("hooks.state.%q.trusted_hash", h.Key), "value": h.Hash, "mergeStrategy": "upsert"})
			}
		}
	}
	if len(edits) == 0 {
		return
	}
	if err := c.call(ctx, "config/batchWrite", map[string]any{"edits": edits, "reloadUserConfig": true}, nil); err != nil {
		c.s.d.log.Warn("Codex runs its hooks only once they are trusted in its /hooks", "error", err)
	}
}

// offers asks what models there are.
func (c *codex) offers(ctx context.Context) {
	var got codexModelList
	if c.call(ctx, "model/list", struct{}{}, &got) != nil {
		return
	}
	models := got.models()
	if c.s.now().Model == "" {
		for _, m := range models {
			if m.Default {
				c.s.chat.meta(map[string]any{"model": m.Name, "effort": m.Effort})
			}
		}
	}
	c.mu.Lock()
	c.models = models
	c.mu.Unlock()
	c.s.chat.meta(map[string]any{"models": models})
	c.s.d.offered(devapi.Codex, models)
}

// whole is the conversation from its beginning, as the server has it.
func (c *codex) whole(t codexThread) {
	quiet := &session{d: c.s.d, k: c.s.now(), closing: true}
	quiet.chat = newChat(func() {})
	r := &codex{s: quiet, subs: c.subs, diff: map[string]bool{}}
	for _, turn := range t.Thread.Turns {
		for _, it := range turn.Items {
			r.item(it, true)
		}
		if turn.Status == "interrupted" && len(turn.Items) > 0 {
			r.closes()
			quiet.chat.halt()
			quiet.chat.put(devapi.Item{ID: "stop-" + turn.ID, K: "note", Icon: "stop", Text: "You stopped it"})
		}
	}
	items := quiet.chat.items
	for i := range items {
		if items[i].K == "you" {
			items[i].ID = c.s.chat.took(items[i].Text, items[i].ID)
			items[i].Images = c.s.shown(items[i].ID, items[i].Images)
		}
	}
	if len(items) > 0 {
		c.s.chat.again(items)
	}
	c.s.chat.meta(map[string]any{"todos": quiet.chat.head.Todos})
	if t.Model != "" {
		c.s.chat.meta(map[string]any{"model": c.modelName(t.Model)})
	}
	c.s.named(t.Thread.Name)
	r.mu.Lock()
	c.mu.Lock()
	c.open = r.open
	c.mu.Unlock()
	r.mu.Unlock()
	switch waits := c.waits(); {
	case t.Thread.Status.Type == "active":
		if len(t.Thread.Turns) > 0 {
			c.mu.Lock()
			c.turn = t.Thread.Turns[len(t.Thread.Turns)-1].ID
			c.mu.Unlock()
		}
		if !waits && c.s.asked() == nil {
			c.s.works()
		}
	case waits:
	case c.s.now().State == devapi.Working:
		c.s.rests(c.s.d.ctx)
	}
}

func (c *codex) modelName(id string) string {
	c.mu.Lock()
	defer c.mu.Unlock()
	for _, m := range c.models {
		if m.ID == id {
			return m.Name
		}
	}
	return id
}

type codexItem struct {
	Type    string          `json:"type"`
	ID      string          `json:"id"`
	Text    string          `json:"text"`
	Content json.RawMessage `json:"content"`
	Command string          `json:"command"`
	Out     string          `json:"aggregatedOutput"`
	Exit    *int            `json:"exitCode"`
	Status  string          `json:"status"`
	Ms      *int64          `json:"durationMs"`
	Began   int64           `json:"startedAtMs"`
	Ended   int64           `json:"completedAtMs"`
	Changes []struct {
		Path string `json:"path"`
		Diff string `json:"diff"`
		Kind struct {
			Type string `json:"type"`
		} `json:"kind"`
	} `json:"changes"`
	Server    string   `json:"server"`
	Tool      string   `json:"tool"`
	Query     string   `json:"query"`
	Prompt    string   `json:"prompt"`
	Path      string   `json:"path"`
	Receivers []string `json:"receiverThreadIds"`
	Thread    string   `json:"agentThreadId"`
	Kind      string   `json:"kind"`
	States    map[string]struct {
		Status  string `json:"status"`
		Message string `json:"message"`
	} `json:"agentsStates"`
	// A message that asks: Codex goes on, or ends its turn, and takes the user's next message for the
	// answer (request_user_input_async).
	Questions []struct {
		Title   string   `json:"title"`
		Options []string `json:"options"`
	} `json:"questions"`
}

var shellFront = regexp.MustCompile(`^(?:/usr)?(?:/bin/)?(?:ba|z)?sh -l?c (.*)$`)

// bare is a command without the shell Codex runs it through.
func bare(command string) string {
	m := shellFront.FindStringSubmatch(command)
	if m == nil {
		return command
	}
	arg := strings.TrimSpace(m[1])
	if len(arg) > 1 && (arg[0] == '\'' || arg[0] == '"') && arg[len(arg)-1] == arg[0] {
		quote := arg[0]
		arg = arg[1 : len(arg)-1]
		if quote == '\'' {
			arg = strings.ReplaceAll(arg, `'\''`, "'")
		} else {
			arg = strings.NewReplacer(`\"`, `"`, `\\`, `\`, `\$`, `$`, "\\`", "`").Replace(arg)
		}
	}
	return arg
}

func (c *codex) item(it codexItem, over bool) {
	switch it.Type {
	case "userMessage":
		text, images := c.input(it.Content)
		if text == "" && len(images) == 0 {
			return
		}
		c.closes()
		id := c.s.chat.took(text, it.ID)
		c.s.chat.put(devapi.Item{ID: id, K: "you", Text: text, Images: c.s.shown(id, images)})
	case "agentMessage":
		if len(it.Questions) > 0 {
			if over {
				c.opens(it)
			}
			return
		}
		if it.Text == "" && over {
			c.s.chat.drop(it.ID)
			return
		}
		c.s.chat.put(devapi.Item{ID: it.ID, K: "say", Text: it.Text, Streaming: !over})
	case "plan":
		c.s.chat.put(devapi.Item{ID: it.ID, K: "say", Text: it.Text, Streaming: !over})
	case "commandExecution":
		t := devapi.Tool{ID: it.ID, Name: "Run", Arg: short(bare(it.Command), 200)}
		if s, ok := artifactStep(t); ok {
			t = s
		}
		if over {
			t.Ms, t.Out = took(it), strings.TrimRight(it.Out, "\n")
			t.Failed = it.Exit != nil && *it.Exit != 0 || it.Status == "failed"
			where(&t)
		}
		c.s.chat.step(t)
	case "fileChange":
		for i, change := range it.Changes {
			t := devapi.Tool{ID: it.ID + "-" + strconv.Itoa(i), Name: map[bool]string{true: "Write", false: "Edit"}[change.Kind.Type == "add"], Arg: c.s.inside(change.Path)}
			if change.Kind.Type == "add" {
				t.Diff = lines("+", change.Diff)
			} else {
				t.Diff = unified(change.Diff)
			}
			if over {
				t.Ms, t.Failed = took(it), it.Status == "failed" || it.Status == "declined"
			}
			c.s.chat.step(t)
		}
	case "mcpToolCall":
		t := devapi.Tool{ID: it.ID, Name: title(it.Server), Arg: strings.ReplaceAll(it.Tool, "_", " ")}
		if over {
			t.Ms, t.Failed = took(it), it.Status == "failed"
		}
		c.s.chat.step(t)
	case "webSearch":
		t := devapi.Tool{ID: it.ID, Name: "Look up", Arg: short(it.Query, 200)}
		if over {
			t.Ms = took(it)
		}
		c.s.chat.step(t)
	case "imageView":
		zero := int64(0)
		c.s.chat.step(devapi.Tool{ID: it.ID, Name: "Read", Arg: c.s.inside(it.Path), Ms: &zero})
	case "collabAgentToolCall":
		c.collab(it, over)
	case "contextCompaction":
		c.s.chat.put(devapi.Item{ID: it.ID, K: "note", Icon: "clock", Text: "It shortened what it remembers"})
	}
}

func took(it codexItem) *int64 {
	ms := int64(0)
	switch {
	case it.Ms != nil:
		ms = *it.Ms
	case it.Ended > it.Began && it.Began > 0:
		ms = it.Ended - it.Began
	}
	return &ms
}

// collab is Codex's tool for agents of its own.
func (c *codex) collab(it codexItem, over bool) {
	if it.Tool != "spawnAgent" {
		// Waiting for one, or speaking to it: what they say then is in their states.
		for thread, state := range it.States {
			c.subIs(thread, state.Status, state.Message)
		}
		return
	}
	at := cmp.Or(it.Began, c.s.d.now())
	sub, ok := c.s.chat.subOf(it.ID)
	if !ok {
		sub = devapi.Sub{ID: it.ID, Title: cmp.Or(short(it.Prompt, 60), "A subagent"), Now: "Starting", Since: at}
	}
	if len(it.Receivers) > 0 {
		c.mu.Lock()
		c.subs[it.ID] = it.Receivers[0]
		c.mu.Unlock()
		sub.Now = "Working"
	}
	if over && it.Status == "failed" {
		sub.Now, sub.Ended = "It did not start", at
	}
	c.s.chat.sub(sub)
	for thread, state := range it.States {
		c.subIs(thread, state.Status, state.Message)
	}
}

func (c *codex) subIs(thread, status, text string) {
	c.mu.Lock()
	id := ""
	for k, v := range c.subs {
		if v == thread {
			id = k
		}
	}
	c.mu.Unlock()
	sub, ok := c.s.chat.subOf(id)
	if !ok || sub.Ended != 0 {
		return
	}
	switch status {
	case "completed", "idle", "shutdown", "errored", "notFound", "interrupted":
		sub.Ended, sub.Now = c.s.d.now(), cmp.Or(short(lastLine(text), 80), "Done")
	default:
		if text != "" {
			sub.Now = short(lastLine(text), 80)
		}
	}
	c.s.chat.sub(sub)
}

func unified(diff string) []devapi.DiffLine {
	var out []devapi.DiffLine
	for line := range strings.Lines(diff) {
		line = strings.TrimRight(line, "\r\n")
		switch {
		case strings.HasPrefix(line, "+++"), strings.HasPrefix(line, "---"), strings.HasPrefix(line, "diff "), strings.HasPrefix(line, "index "), strings.HasPrefix(line, "Index:"), strings.HasPrefix(line, "==="), strings.HasPrefix(line, `\`):
		case strings.HasPrefix(line, "@@"):
			if len(out) > 0 {
				out = append(out, devapi.DiffLine{"@", "…"})
			}
		case line == "":
			out = append(out, devapi.DiffLine{" ", ""})
		default:
			out = append(out, devapi.DiffLine{line[:1], line[1:]})
		}
	}
	return out
}

func (c *codex) input(content json.RawMessage) (text string, images []string) {
	var parts []struct {
		Type string `json:"type"`
		Text string `json:"text"`
		Path string `json:"path"`
	}
	_ = json.Unmarshal(content, &parts)
	for _, p := range parts {
		switch p.Type {
		case "text":
			text += p.Text
		case "localImage":
			if name, ok := strings.CutPrefix(p.Path, c.s.d.uploads()+"/"); ok {
				images = append(images, uploadURL(name))
			}
		}
	}
	return plainly(text), images
}

// said hears what happened on the server.
func (c *codex) said(ctx context.Context, method string, params json.RawMessage) {
	var p struct {
		Thread string    `json:"threadId"`
		Turn   string    `json:"turnId"`
		Item   codexItem `json:"item"`
		ItemID string    `json:"itemId"`
		Delta  string    `json:"delta"`
		Name   string    `json:"threadName"`
		Plan   []struct {
			Step   string `json:"step"`
			Status string `json:"status"`
		} `json:"plan"`
		Whole struct {
			ID     string      `json:"id"`
			Status string      `json:"status"`
			Error  *codexError `json:"error"`
		} `json:"turn"`
		Status struct {
			Type string `json:"type"`
		} `json:"status"`
		Usage struct {
			Total struct {
				Tokens int64 `json:"totalTokens"`
				Cached int64 `json:"cachedInputTokens"`
			} `json:"total"`
		} `json:"tokenUsage"`
		Settings struct {
			Model  string `json:"model"`
			Effort string `json:"effort"`
		} `json:"threadSettings"`
		Request json.RawMessage `json:"requestId"`
	}
	if json.Unmarshal(params, &p) != nil {
		return
	}
	c.mu.Lock()
	own := c.thread
	c.mu.Unlock()
	if p.Thread != own {
		if p.Thread != "" {
			c.child(method, p.Thread, p.Item)
		}
		return
	}
	switch method {
	case "turn/started":
		c.mu.Lock()
		c.turn = p.Whole.ID
		c.mu.Unlock()
		if !c.waits() {
			c.s.stands(devapi.Working, "Thinking")
		}
	case "item/started", "item/completed":
		c.mu.Lock()
		c.began = p.Turn
		c.mu.Unlock()
		c.item(p.Item, method == "item/completed")
		if !c.waits() && p.Item.Type != "userMessage" {
			c.s.works()
		}
		if method == "item/completed" {
			c.s.touched(map[string]string{"fileChange": "Edit", "commandExecution": "Bash"}[p.Item.Type])
		}
	case "item/agentMessage/delta", "item/plan/delta":
		c.s.chat.more(p.ItemID, p.Delta)
	case "turn/plan/updated":
		todos := []devapi.Todo{}
		for _, t := range p.Plan {
			todos = append(todos, devapi.Todo{Text: t.Step, State: todoState(t.Status)})
		}
		c.s.chat.meta(map[string]any{"todos": todos})
	case "thread/name/updated":
		c.s.named(p.Name)
	case "thread/tokenUsage/updated":
		c.s.mu.Lock()
		c.s.k.Tokens = p.Usage.Total.Tokens - p.Usage.Total.Cached
		c.s.mu.Unlock()
	case "thread/settings/updated":
		if p.Settings.Model != "" {
			name, effort := c.modelName(p.Settings.Model), title(p.Settings.Effort)
			c.s.keep(func(k *kept) { k.Model, k.Effort = name, effort })
			c.s.chat.meta(map[string]any{"model": name, "effort": effort})
		}
	case "serverRequest/resolved":
		// Answered in the terminal.
		c.mu.Lock()
		id := ""
		for ask, request := range c.asked {
			if string(request) == string(p.Request) {
				id = ask
			}
		}
		delete(c.asked, id)
		c.mu.Unlock()
		if id != "" {
			c.s.chat.drop("ask-" + id)
			if a := c.s.asked(); a != nil && a.ID == id {
				c.s.answered(nil)
			}
		}
	case "turn/completed":
		c.mu.Lock()
		if c.turn == p.Whole.ID {
			c.turn = ""
		}
		// Codex may give up a turn as it opens and begin it anew: nobody stopped the one, which has not
		// even the message, and the other goes on.
		empty, other := p.Whole.Status == "interrupted" && c.began != p.Whole.ID, c.turn != ""
		c.mu.Unlock()
		if empty {
			if !other {
				c.s.stands(devapi.Idle, "Finished")
			}
			return
		}
		switch p.Whole.Status {
		case "interrupted":
			c.closes()
			c.s.stoppedAt("stop-" + p.Whole.ID)
		case "failed":
			text, kind := "It failed", ""
			if p.Whole.Error != nil {
				text, kind = p.Whole.Error.Message, string(p.Whole.Error.Info)
			}
			if strings.Contains(kind, "usageLimit") {
				kind = "rate_limit"
				if at := c.resets(ctx); at > 0 {
					c.s.pauses(ctx, at)
					return
				}
			}
			c.s.fails(ctx, kind, text)
		default:
			if !c.waits() {
				c.s.rests(ctx)
			}
		}
	}
}

// resets is when the plan's limit ends.
func (c *codex) resets(ctx context.Context) int64 {
	type window struct {
		Used   float64 `json:"usedPercent"`
		Resets int64   `json:"resetsAt"`
	}
	var got struct {
		Limits struct {
			Primary   *window `json:"primary"`
			Secondary *window `json:"secondary"`
		} `json:"rateLimits"`
	}
	if c.call(ctx, "account/rateLimits/read", struct{}{}, &got) != nil {
		return 0
	}
	at := int64(0)
	for _, w := range []*window{got.Limits.Primary, got.Limits.Secondary} {
		if w != nil && w.Used >= 100 {
			at = max(at, w.Resets*1000)
		}
	}
	return at
}

// child hears a subagent's own thread.
func (c *codex) child(method, thread string, it codexItem) {
	switch {
	case method == "turn/completed":
		c.mu.Lock()
		c.mu.Unlock()
		c.subIs(thread, "completed", "")
	case method == "item/started" && it.Type == "commandExecution":
		c.subIs(thread, "running", doing(devapi.Tool{Name: "Run", Arg: bare(it.Command)}))
	case method == "item/completed" && it.Type == "agentMessage":
		c.subIs(thread, "running", it.Text)
	}
}

// opens is a question in a message.
func (c *codex) opens(it codexItem) {
	c.closes()
	ask := &devapi.Ask{ID: it.ID, At: cmp.Or(it.Ended, c.s.d.now())}
	for _, q := range it.Questions {
		n := devapi.Question{Text: q.Title, Options: []devapi.Option{}}
		for _, o := range q.Options {
			n.Options = append(n.Options, devapi.Option{Label: o})
		}
		ask.Questions = append(ask.Questions, n)
	}
	c.mu.Lock()
	c.open = ask
	c.mu.Unlock()
	c.s.chat.drop(it.ID)
	c.s.chat.put(devapi.Item{ID: "ask-" + ask.ID, K: "ask", Ask: ask})
}

// closes puts such a question away: the user said something, or it was stopped.
func (c *codex) closes() {
	c.mu.Lock()
	ask := c.open
	c.open = nil
	c.mu.Unlock()
	if ask != nil {
		c.s.chat.drop("ask-" + ask.ID)
	}
}

// waits says that its user is waited for, whatever it does meanwhile. False when nothing is asked.
func (c *codex) waits() bool {
	c.mu.Lock()
	ask := c.open
	c.mu.Unlock()
	if ask != nil && c.s.asked() != ask {
		c.s.asks(ask)
	}
	return ask != nil
}

// request is something the server wants of its user.
func (c *codex) request(id json.RawMessage, method string, params json.RawMessage) {
	if method != "item/tool/requestUserInput" {
		// Everything else is the terminal's to answer; nothing asks for permission.
		return
	}
	var p struct {
		Thread    string `json:"threadId"`
		ItemID    string `json:"itemId"`
		Questions []struct {
			ID       string `json:"id"`
			Question string `json:"question"`
			Many     bool   `json:"multiSelect"`
			Options  []struct {
				Label string `json:"label"`
				About string `json:"description"`
			} `json:"options"`
		} `json:"questions"`
	}
	if json.Unmarshal(params, &p) != nil || len(p.Questions) == 0 {
		return
	}
	ask := &devapi.Ask{ID: cmp.Or(p.ItemID, string(id)), At: c.s.d.now()}
	var fields []string
	for _, q := range p.Questions {
		n := devapi.Question{Text: q.Question, Many: q.Many, Options: []devapi.Option{}}
		for _, o := range q.Options {
			n.Options = append(n.Options, devapi.Option{Label: o.Label, Note: o.About})
		}
		ask.Questions = append(ask.Questions, n)
		fields = append(fields, q.ID)
	}
	c.mu.Lock()
	c.asked[ask.ID], c.fields[ask.ID] = id, fields
	c.mu.Unlock()
	c.s.chat.put(devapi.Item{ID: "ask-" + ask.ID, K: "ask", Ask: ask})
	c.s.asks(ask)
}

func (c *codex) answer(ctx context.Context, a devapi.Ask, answers [][]string) error {
	c.mu.Lock()
	id, fields := c.asked[a.ID], c.fields[a.ID]
	delete(c.asked, a.ID)
	open := c.open != nil && c.open.ID == a.ID
	c.mu.Unlock()
	if open {
		return c.replies(ctx, a, answers)
	}
	if id == nil {
		return nil
	}
	given := map[string]any{}
	var own []string
	for i, field := range fields {
		if i < len(answers) {
			given[field] = map[string]any{"answers": answers[i]}
			own = append(own, strings.Join(answers[i], ", "))
		}
	}
	if err := c.tell(ctx, map[string]any{"id": id, "result": map[string]any{"answers": given}}); err != nil {
		return err
	}
	c.s.chat.drop("ask-" + a.ID)
	c.s.chat.put(devapi.Item{ID: "said-" + a.ID, K: "you", Text: strings.Join(own, "\n")})
	return nil
}

// replies answers a question that was asked in a message, with a message.
func (c *codex) replies(ctx context.Context, a devapi.Ask, answers [][]string) error {
	var said []string
	for i, q := range a.Questions {
		if i < len(answers) && len(answers[i]) > 0 {
			one := strings.Join(answers[i], ", ")
			if len(a.Questions) > 1 {
				one = q.Text + " " + one
			}
			said = append(said, one)
		}
	}
	m := message{id: newID(), text: strings.Join(said, "\n")}
	c.closes()
	c.s.chat.sends(m.id, m.text)
	return c.turnStart(ctx, m)
}

func (c *codex) turnStart(ctx context.Context, m message) error {
	c.mu.Lock()
	thread, turn := c.thread, c.turn
	c.mu.Unlock()
	input := []any{}
	if text := m.words(); strings.TrimSpace(text) != "" {
		input = append(input, map[string]any{"type": "text", "text": strings.TrimSpace(text)})
	}
	for _, image := range m.images {
		input = append(input, map[string]any{"type": "localImage", "path": image})
	}
	if turn != "" {
		// While it works, a message is for its next step.
		if err := c.call(ctx, "turn/steer", map[string]any{"threadId": thread, "expectedTurnId": turn, "input": input}, nil); err == nil {
			return nil
		}
	}
	return c.call(ctx, "turn/start", map[string]any{"threadId": thread, "input": input}, nil)
}

func (c *codex) send(ctx context.Context, m message) error {
	c.mu.Lock()
	up := c.up
	c.mu.Unlock()
	if up == nil {
		return problem{http.StatusBadGateway, devapi.CodeLine, "Codex is still starting. Try again in a moment."}
	}
	if strings.HasPrefix(m.text, "/") {
		// Its own commands are its terminal's.
		return c.s.paste(ctx, strings.TrimSpace(m.text))
	}
	return c.turnStart(ctx, m)
}

func (c *codex) interrupt(ctx context.Context) error {
	c.mu.Lock()
	thread, turn := c.thread, c.turn
	c.mu.Unlock()
	if turn == "" {
		return nil
	}
	return c.call(ctx, "turn/interrupt", map[string]string{"threadId": thread, "turnId": turn}, nil)
}

func (c *codex) model(ctx context.Context, model, effort string) error {
	c.mu.Lock()
	thread := c.thread
	models := c.models
	c.mu.Unlock()
	params := map[string]any{"threadId": thread}
	if model != "" {
		params["model"] = modelID(models, model)
	}
	if effort != "" {
		params["effort"] = effortWord(effort)
	}
	return c.call(ctx, "thread/settings/update", params, nil)
}

func (c *codex) subagent(ctx context.Context, id string) ([]devapi.Item, error) {
	c.mu.Lock()
	thread := c.subs[id]
	c.mu.Unlock()
	if thread == "" {
		return nil, nil
	}
	var got codexThread
	if err := c.call(ctx, "thread/read", map[string]any{"threadId": thread, "includeTurns": true}, &got); err != nil {
		return nil, nil //nolint:nilerr // it has said nothing yet
	}
	quiet := &session{d: c.s.d, k: c.s.now(), closing: true}
	quiet.chat = newChat(func() {})
	r := &codex{s: quiet, subs: map[string]string{}, diff: map[string]bool{}}
	for _, turn := range got.Thread.Turns {
		for _, it := range turn.Items {
			r.item(it, true)
		}
	}
	return slices.Clone(quiet.chat.items), nil
}

func (c *codex) hook(context.Context, []byte) {}
