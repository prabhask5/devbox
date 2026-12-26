package devrexd

import (
	"bufio"
	"bytes"
	"cmp"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"mime"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// openCode is opencode: its own server, and its real terminal, which is one client of it.
// devrexd is another: what the user says goes there, and its events are the chat.
type openCode struct {
	s *session

	mu     sync.Mutex
	thread string
	roles  map[string]string // who a message is of
	parts  map[string]string // the chat's item for a part of one
	subs   map[string]string // a subagent's session, by the step that started it
	asks   map[string]string // its own id for a question, by the ask's
	models []devapi.Model
	busy   bool
	up     bool
	owed   owed
}

// owed is the user's last message, until opencode takes it up. One that comes while a turn is just
// ending in an error is written down and never answered (1.19.6): its loop ends without another look.
type owed struct {
	id    string
	parts []json.RawMessage
	tries int
}

// plugging is one installation at a time.
var plugging sync.Mutex

// plugins installs what opencode loads its plugins with. It does so itself, the first time and
// after each new version, and nothing of it answers until that is done: opencode 1.19.6 took 60 to
// 100 seconds, its server and its terminal waiting for each other, where npm takes two.
func (c *openCode) plugins(ctx context.Context) {
	dir := filepath.Join(c.s.d.o.Home, ".config", "opencode")
	there := false
	for _, at := range []string{"plugins", "plugin"} {
		all, _ := filepath.Glob(filepath.Join(dir, at, "*.[jt]s"))
		there = there || len(all) > 0
	}
	program, err := exec.LookPath("opencode")
	if err != nil || !there {
		return
	}
	program, err = filepath.EvalSymlinks(program)
	if err != nil {
		return
	}
	version := func(file string) string {
		var about struct {
			Version string `json:"version"`
		}
		data, _ := os.ReadFile(file)
		_ = json.Unmarshal(data, &about)
		return about.Version
	}
	want := version(filepath.Join(filepath.Dir(filepath.Dir(program)), "package.json"))
	plugging.Lock()
	defer plugging.Unlock()
	if want == "" || version(filepath.Join(dir, "node_modules", "@opencode-ai", "plugin", "package.json")) == want {
		return
	}
	ctx, done := context.WithTimeout(ctx, 30*time.Second)
	defer done()
	_, err = c.s.d.o.Run.Run(ctx, Command{Dir: dir, Args: []string{"npm", "install", "--no-audit", "--no-fund", "--ignore-scripts", "--save-exact", "@opencode-ai/plugin@" + want}})
	if err != nil {
		c.s.d.log.Warn("opencode installs what its plugins need by itself, which takes a minute", "error", err)
	}
}

func (c *openCode) start(ctx context.Context, p *plan, first message, resume bool) error {
	c.plugins(ctx)
	k := c.s.now()
	port := 4096
	host := "0.0.0.0"
	if k.Net == 0 || c.s.d.o.World.Address(k.Net) == "127.0.0.1" {
		// No network of its own: a port nobody has.
		l, err := net.Listen("tcp", "127.0.0.1:0") //nolint:noctx // for a moment
		if err != nil {
			return err
		}
		port, host = l.Addr().(*net.TCPAddr).Port, "127.0.0.1" //nolint:forcetypeassert // a TCP listener's
		_ = l.Close()
	}
	secret := newID()
	c.s.keep(func(k *kept) { k.Port, k.Secret = port, secret })
	p.Env["OPENCODE_SERVER_PASSWORD"] = secret
	p.Env["OPENCODE_DISABLE_AUTOUPDATE"] = "1"
	servers := map[string]any{}
	for name, argv := range p.servers {
		servers[name] = map[string]any{"type": "local", "command": argv, "enabled": true}
	}
	config, err := json.Marshal(map[string]any{"permission": "allow", "autoupdate": false, "mcp": servers})
	if err != nil {
		return err
	}
	p.Env["OPENCODE_CONFIG_CONTENT"] = string(config)
	// Its server by itself and its terminal beside it: as one program, opencode 1.19.6 may never
	// answer again when it is asked while it starts.
	p.Beside = []string{"opencode", "serve", "--port", strconv.Itoa(port), "--hostname", host}
	p.Port = port
	p.Args = []string{"opencode", "attach", "http://127.0.0.1:" + strconv.Itoa(port), "--dir", k.Dir}
	p.Thread = "--session"
	c.mu.Lock()
	c.up = false
	c.mu.Unlock()
	if resume && k.Thread != "" {
		return nil
	}
	c.s.keep(func(k *kept) { k.Thread = "" })
	if first.text != "" || len(first.images) > 0 {
		c.s.mu.Lock()
		c.s.first = &first
		c.s.mu.Unlock()
	}
	return nil
}

func (c *openCode) request(ctx context.Context, method, path string, v any) (*http.Request, error) {
	k := c.s.now()
	var in io.Reader
	if v != nil {
		data, err := json.Marshal(v)
		if err != nil {
			return nil, err
		}
		in = bytes.NewReader(data)
	}
	req, err := http.NewRequestWithContext(ctx, method, fmt.Sprintf("http://%s:%d%s", c.s.d.o.World.Address(k.Net), k.Port, path), in)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Authorization", "Basic "+base64.StdEncoding.EncodeToString([]byte("opencode:"+k.Secret)))
	if v != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	return req, nil
}

// direct never goes through a proxy: opencode is on this machine.
var direct = &http.Client{Transport: &http.Transport{MaxIdleConnsPerHost: 2, IdleConnTimeout: 30 * time.Second, ResponseHeaderTimeout: 10 * time.Second}}

func (c *openCode) call(ctx context.Context, method, path string, v, into any) error {
	ctx, done := context.WithTimeout(ctx, 30*time.Second)
	defer done()
	req, err := c.request(ctx, method, path, v)
	if err != nil {
		return err
	}
	began := time.Now()
	resp, err := direct.Do(req)
	c.s.d.log.Debug("opencode was asked", "path", path, "took", time.Since(began), "error", err)
	if err != nil {
		return problem{http.StatusBadGateway, devapi.CodeLine, "opencode is still starting. Try again in a moment."}
	}
	defer resp.Body.Close() //nolint:errcheck // read to its end
	if resp.StatusCode/100 != 2 {
		text, _ := io.ReadAll(io.LimitReader(resp.Body, 400))
		return fmt.Errorf("opencode answered %s: %s", resp.Status, text)
	}
	if into == nil {
		_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 1<<20))
		return nil
	}
	return json.NewDecoder(resp.Body).Decode(into)
}

func (c *openCode) follow(ctx context.Context) {
	k := c.s.now()
	c.s.chat.meta(map[string]any{"model": k.Model, "effort": k.Effort, "commands": c.s.d.commands(k)})
	for ctx.Err() == nil {
		if err := c.listen(ctx); err != nil && ctx.Err() == nil {
			c.s.d.log.Debug("opencode: not connected", "session", k.ID, "error", err)
		}
		_ = pause(ctx, 2*c.s.d.o.Quick)
	}
}

func (c *openCode) listen(ctx context.Context) error {
	ctx, stop := context.WithCancel(ctx)
	defer stop()
	// Asked for its events while it starts, opencode 1.19.6 never answers that request: it says
	// that it is well first, and what stays without an answer is asked again.
	well, done := context.WithTimeout(ctx, 2*time.Second)
	err := c.call(well, http.MethodGet, "/global/health", nil, nil)
	done()
	if err != nil {
		return err
	}
	req, err := c.request(ctx, http.MethodGet, "/event", nil)
	if err != nil {
		return err
	}
	resp, err := direct.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close() //nolint:errcheck // over either way
	if resp.StatusCode != http.StatusOK {
		return errors.New(resp.Status)
	}
	in := bufio.NewReaderSize(resp.Body, 1<<16)
	events := make(chan []byte, 256)
	go func() {
		defer close(events)
		for {
			line, err := in.ReadBytes('\n')
			if data, ok := bytes.CutPrefix(line, []byte("data: ")); ok {
				select {
				case events <- bytes.TrimSpace(data):
				case <-ctx.Done():
					return
				}
			}
			if err != nil {
				return
			}
		}
	}()
	if err := c.enter(ctx); err != nil {
		return err
	}
	defer func() {
		c.mu.Lock()
		c.up = false
		c.mu.Unlock()
	}()
	for {
		// It beats every 10 s: silence is a line that ended without a word.
		select {
		case data, open := <-events:
			if !open {
				return errors.New("its events ended")
			}
			c.said(ctx, data)
		case <-time.After(45 * time.Second):
			return errors.New("its events stopped")
		case <-ctx.Done():
			return ctx.Err()
		}
	}
}

// enter opens the conversation, or finds it again, and says the first message.
func (c *openCode) enter(ctx context.Context) error {
	c.mu.Lock()
	c.roles, c.parts = map[string]string{}, map[string]string{}
	if c.subs == nil {
		c.subs, c.asks = map[string]string{}, map[string]string{}
	}
	c.mu.Unlock()
	c.offers(ctx)
	k := c.s.now()
	fresh := k.Thread == ""
	if fresh {
		var made struct {
			ID string `json:"id"`
		}
		if err := c.call(ctx, http.MethodPost, "/session", struct{}{}, &made); err != nil {
			return err
		}
		k.Thread = made.ID
		c.s.keep(func(k *kept) { k.Thread = made.ID })
	}
	c.mu.Lock()
	c.thread, c.up = k.Thread, true
	c.mu.Unlock()
	if !fresh {
		if err := c.whole(ctx); err != nil {
			return err
		}
	}
	c.s.mu.Lock()
	first := c.s.first
	c.s.first = nil
	c.s.mu.Unlock()
	if first != nil {
		c.s.chat.sends(first.id, first.text)
		return c.send(ctx, *first)
	}
	return nil
}

func (c *openCode) offers(ctx context.Context) {
	var got struct {
		Providers []struct {
			ID     string `json:"id"`
			Name   string `json:"name"`
			Models map[string]struct {
				Name     string                     `json:"name"`
				Variants map[string]json.RawMessage `json:"variants"`
			} `json:"models"`
		} `json:"providers"`
		Default map[string]string `json:"default"`
	}
	if c.call(ctx, http.MethodGet, "/config/providers", nil, &got) != nil {
		return
	}
	models := []devapi.Model{}
	for _, p := range got.Providers {
		for id, m := range p.Models {
			o := devapi.Model{ID: p.ID + "/" + id, Name: cmp.Or(m.Name, id), About: p.Name, Efforts: []string{}}
			for _, v := range []string{"minimal", "low", "medium", "high", "xhigh", "max"} {
				if _, ok := m.Variants[v]; ok {
					o.Efforts = append(o.Efforts, title(v))
				}
			}
			models = append(models, o)
		}
	}
	sortModels(models)
	c.mu.Lock()
	c.models = models
	c.mu.Unlock()
	c.s.chat.meta(map[string]any{"models": models})
	c.s.d.offered(devapi.OpenCode, models)
	if c.s.now().Model == "" {
		var config struct {
			Model string `json:"model"`
		}
		if c.call(ctx, http.MethodGet, "/config", nil, &config) == nil && config.Model != "" {
			for _, m := range models {
				if m.ID == config.Model {
					c.s.chat.meta(map[string]any{"model": m.Name})
				}
			}
		}
	}
}

type ocMessage struct {
	Info struct {
		ID     string `json:"id"`
		Role   string `json:"role"`
		Thread string `json:"sessionID"`
		Tokens struct {
			In  int64 `json:"input"`
			Out int64 `json:"output"`
		} `json:"tokens"`
		Error *struct {
			Name string `json:"name"`
			Data struct {
				Message string `json:"message"`
				Status  int    `json:"statusCode"`
			} `json:"data"`
		} `json:"error"`
	} `json:"info"`
	Parts []ocPart `json:"parts"`
}

type ocPart struct {
	ID        string `json:"id"`
	Message   string `json:"messageID"`
	Thread    string `json:"sessionID"`
	Type      string `json:"type"`
	Text      string `json:"text"`
	Synthetic bool   `json:"synthetic"`
	Tool      string `json:"tool"`
	Call      string `json:"callID"`
	URL       string `json:"url"`
	Time      struct {
		End int64 `json:"end"`
	} `json:"time"`
	State struct {
		Status string         `json:"status"`
		Input  map[string]any `json:"input"`
		Out    string         `json:"output"`
		Error  string         `json:"error"`
		Meta   struct {
			Diff   string `json:"diff"`
			Exit   *int   `json:"exit"`
			Out    string `json:"output"`
			Thread string `json:"sessionId"`
		} `json:"metadata"`
		Time struct {
			Start int64 `json:"start"`
			End   int64 `json:"end"`
		} `json:"time"`
	} `json:"state"`
}

// whole reads the conversation from its beginning.
func (c *openCode) whole(ctx context.Context) error {
	c.mu.Lock()
	thread := c.thread
	c.mu.Unlock()
	items, err := c.read(ctx, thread)
	if err != nil {
		return err
	}
	if from, ok := c.s.chat.item("from"); ok {
		items = append([]devapi.Item{from}, items...)
	}
	for i := range items {
		if items[i].K == "you" {
			items[i].Images = c.s.shown(items[i].ID, items[i].Images)
		}
	}
	c.s.chat.again(items)
	var todos []ocTodo
	if c.call(ctx, http.MethodGet, "/session/"+thread+"/todo", nil, &todos) == nil {
		c.todos(todos)
	}
	var status map[string]struct {
		Type string `json:"type"`
	}
	if c.call(ctx, http.MethodGet, "/session/status", nil, &status) == nil {
		if status[thread].Type == "busy" {
			if c.s.asked() == nil {
				c.s.works()
			}
		} else if st := c.s.now().State; st == devapi.Working || st == devapi.Asking {
			c.s.rests(c.s.d.ctx) //nolint:contextcheck // it counts what changed, however long this line lasts
		}
	}
	var asked []ocQuestion
	if c.call(ctx, http.MethodGet, "/question", nil, &asked) == nil {
		for _, q := range asked {
			c.question(q)
		}
	}
	return nil
}

func (c *openCode) read(ctx context.Context, thread string) ([]devapi.Item, error) {
	var all []ocMessage
	if err := c.call(ctx, http.MethodGet, "/session/"+thread+"/message", nil, &all); err != nil {
		return nil, err
	}
	quiet := &session{d: c.s.d, k: c.s.now(), closing: true}
	quiet.chat = newChat(func() {})
	r := &openCode{s: quiet, roles: map[string]string{}, parts: map[string]string{}, subs: c.subs, asks: map[string]string{}}
	for _, m := range all {
		r.roles[m.Info.ID] = m.Info.Role
		for _, p := range m.Parts {
			r.part(p, true)
		}
	}
	return quiet.chat.items, nil
}

type ocTodo struct {
	Content string `json:"content"`
	Status  string `json:"status"`
}

func (c *openCode) todos(list []ocTodo) {
	todos := []devapi.Todo{}
	for _, t := range list {
		todos = append(todos, devapi.Todo{Text: t.Content, State: todoState(t.Status)})
	}
	c.s.chat.meta(map[string]any{"todos": todos})
}

type ocQuestion struct {
	ID        string `json:"id"`
	Thread    string `json:"sessionID"`
	Questions []struct {
		Question string `json:"question"`
		Many     bool   `json:"multiple"`
		Options  []struct {
			Label string `json:"label"`
			About string `json:"description"`
		} `json:"options"`
	} `json:"questions"`
}

func (c *openCode) question(q ocQuestion) {
	c.mu.Lock()
	own := q.Thread == c.thread
	if own {
		c.asks[q.ID] = q.ID
	}
	c.mu.Unlock()
	if !own {
		return
	}
	ask := &devapi.Ask{ID: q.ID, At: c.s.d.now()}
	for _, one := range q.Questions {
		n := devapi.Question{Text: one.Question, Many: one.Many, Options: []devapi.Option{}}
		for _, o := range one.Options {
			n.Options = append(n.Options, devapi.Option{Label: o.Label, Note: o.About})
		}
		ask.Questions = append(ask.Questions, n)
	}
	c.s.chat.put(devapi.Item{ID: "ask-" + q.ID, K: "ask", Ask: ask})
	c.s.asks(ask)
}

func (c *openCode) part(p ocPart, over bool) {
	switch p.Type {
	case "text":
		if p.Synthetic {
			return
		}
		if c.roles[p.Message] == "user" {
			text := plainly(p.Text)
			if text == "" {
				return
			}
			id := c.s.chat.took(text, p.Message)
			c.parts[p.Message] = id
			it, had := c.s.chat.item(id)
			if !had {
				it = devapi.Item{ID: id, K: "you"}
			}
			it.Text, it.Images = text, c.s.shown(id, it.Images)
			c.s.chat.put(it)
			return
		}
		ended := over || p.Time.End > 0
		if strings.TrimSpace(p.Text) == "" && ended {
			c.s.chat.drop(p.ID)
			return
		}
		c.s.chat.put(devapi.Item{ID: p.ID, K: "say", Text: p.Text, Streaming: !ended})
	case "file":
		if c.roles[p.Message] == "user" {
			if name, ok := strings.CutPrefix(p.URL, "file://"+c.s.d.uploads()+"/"); ok {
				id := cmp.Or(c.parts[p.Message], p.Message)
				it, had := c.s.chat.item(id)
				if !had {
					it = devapi.Item{ID: id, K: "you"}
				}
				if len(it.Images) == 0 || had && !strings.Contains(strings.Join(it.Images, " "), name) {
					it.Images = append(it.Images[:len(it.Images):len(it.Images)], uploadURL(name))
					c.s.chat.put(it)
				}
			}
		}
	case "tool":
		c.tool(p)
	case "compaction":
		c.s.chat.put(devapi.Item{ID: p.ID, K: "note", Icon: "clock", Text: "It shortened what it remembers"})
	}
}

func (c *openCode) tool(p ocPart) {
	arg := func(name string) string { v, _ := p.State.Input[name].(string); return v }
	done := p.State.Status == "completed" || p.State.Status == "error"
	switch p.Tool {
	case "question":
		return
	case "todowrite", "todoread":
		data, _ := json.Marshal(p.State.Input["todos"])
		var todos []ocTodo
		if p.Tool == "todowrite" && json.Unmarshal(data, &todos) == nil && len(todos) > 0 {
			c.todos(todos)
		}
		return
	case "task":
		sub, ok := c.s.chat.subOf(p.ID)
		if !ok {
			sub = devapi.Sub{ID: p.ID, Title: cmp.Or(arg("description"), "A subagent"), Now: "Starting", Since: cmp.Or(p.State.Time.Start, c.s.d.now())}
		}
		if t := arg("description"); t != "" {
			sub.Title = t
		}
		if p.State.Meta.Thread != "" {
			c.subs[p.ID] = p.State.Meta.Thread
			if sub.Now == "Starting" {
				sub.Now = "Working"
			}
		}
		if done {
			sub.Ended, sub.Now = cmp.Or(p.State.Time.End, c.s.d.now()), cmp.Or(short(lastSaid(p.State.Out), 80), "Done")
		}
		c.s.chat.sub(sub)
		return
	}
	t := devapi.Tool{ID: p.ID, Name: title(p.Tool)}
	switch p.Tool {
	case "bash":
		t.Name, t.Arg = "Run", squeeze(arg("command"))
		if s, ok := docStep(t); ok {
			t = s
		}
	case "read", "edit", "write", "patch", "apply_patch":
		t.Arg = c.s.inside(arg("filePath"))
		if p.Tool == "edit" {
			t.Diff = replaced(arg("oldString"), arg("newString"))
		}
		if p.Tool == "write" {
			t.Diff = lines("+", arg("content"))
		}
		if strings.Contains(p.Tool, "patch") {
			t.Name, t.Arg = "Edit", "several files"
		}
	case "grep":
		t.Name, t.Arg = "Search", arg("pattern")
	case "glob":
		t.Name, t.Arg = "Find", arg("pattern")
	case "webfetch":
		t.Name, t.Arg = "Open", arg("url")
	case "websearch", "codesearch":
		t.Name, t.Arg = "Look up", arg("query")
	case "skill":
		t.Arg = arg("name")
	default:
		if server, name, ok := strings.Cut(p.Tool, "_"); ok {
			t.Name, t.Arg = title(server), strings.ReplaceAll(name, "_", " ")
		}
	}
	if t.Arg = short(t.Arg, 200); t.Arg == "" && !done {
		return // it is still being written
	}
	if done {
		ms := max(0, p.State.Time.End-p.State.Time.Start)
		t.Ms = &ms
		t.Failed = p.State.Status == "error" || p.State.Meta.Exit != nil && *p.State.Meta.Exit != 0
		if p.State.Error == "Tool execution aborted" || strings.Contains(p.State.Out, "User aborted the command") {
			t.Failed, t.Stopped, t.Ms = false, true, nil
		}
		if t.Stopped {
			c.s.chat.step(t)
			return
		}
		if p.Tool == "bash" {
			t.Out = strings.TrimRight(cmp.Or(p.State.Meta.Out, p.State.Out), "\n")
			where(&t)
		} else if t.Failed {
			t.Out = p.State.Error
		}
		if p.State.Meta.Diff != "" {
			t.Diff = unified(p.State.Meta.Diff)
		}
	}
	c.s.chat.step(t)
}

// lastSaid is the end of what a subagent answered, without opencode's own frame around it.
func lastSaid(out string) string {
	out = strings.TrimSpace(strings.NewReplacer("</task_result>", "", "</task>", "").Replace(out))
	return lastLine(out)
}

// said hears one of its events.
func (c *openCode) said(ctx context.Context, data []byte) {
	var e struct {
		Type string          `json:"type"`
		V    json.RawMessage `json:"properties"`
	}
	if json.Unmarshal(data, &e) != nil {
		return
	}
	var p struct {
		Thread string          `json:"sessionID"`
		Info   json.RawMessage `json:"info"`
		Part   ocPart          `json:"part"`
		PartID string          `json:"partID"`
		Field  string          `json:"field"`
		Delta  string          `json:"delta"`
		Status struct {
			Type    string `json:"type"`
			Message string `json:"message"`
			Next    int64  `json:"next"`
		} `json:"status"`
		Todos   []ocTodo   `json:"todos"`
		Request string     `json:"requestID"`
		Answers [][]string `json:"answers"`
		Error   *struct {
			Name string `json:"name"`
			Data struct {
				Message string `json:"message"`
				Status  int    `json:"statusCode"`
			} `json:"data"`
		} `json:"error"`
	}
	if json.Unmarshal(e.V, &p) != nil {
		return
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	if p.Thread != c.thread {
		c.child(p.Thread, e.Type, p.Part)
		return
	}
	switch e.Type {
	case "message.updated":
		var info struct {
			ID     string `json:"id"`
			Role   string `json:"role"`
			Tokens struct {
				In  int64 `json:"input"`
				Out int64 `json:"output"`
			} `json:"tokens"`
			Finish string `json:"finish"`
			To     string `json:"parentID"`
			Time   struct {
				Completed int64 `json:"completed"`
			} `json:"time"`
		}
		_ = json.Unmarshal(p.Info, &info)
		_, known := c.roles[info.ID]
		c.roles[info.ID] = info.Role
		if info.Role == "user" && !known {
			c.owed = owed{id: info.ID}
		} else if info.To == c.owed.id {
			c.owed = owed{}
		}
		if info.Time.Completed > 0 && info.Tokens.Out > 0 {
			c.s.mu.Lock()
			c.s.k.Tokens += info.Tokens.In + info.Tokens.Out
			c.s.mu.Unlock()
		}
	case "message.part.updated":
		if p.Part.Message == c.owed.id && c.owed.tries == 0 {
			var whole struct {
				Part json.RawMessage `json:"part"`
			}
			_ = json.Unmarshal(e.V, &whole)
			c.owed.parts = append(c.owed.parts, whole.Part)
		}
		c.part(p.Part, false)
		if p.Part.Type == "tool" {
			go c.works()
			if p.Part.State.Status == "completed" {
				c.s.touched(map[string]string{"bash": "Bash", "edit": "Edit", "write": "Write"}[p.Part.Tool])
			}
		}
	case "message.part.delta":
		if p.Field == "text" {
			c.s.chat.more(p.PartID, p.Delta)
		}
	case "message.part.removed":
		c.s.chat.drop(p.PartID)
	case "session.updated":
		var info struct {
			Title string `json:"title"`
		}
		_ = json.Unmarshal(p.Info, &info)
		if !strings.HasPrefix(info.Title, "New session") {
			c.s.named(info.Title)
		}
	case "todo.updated":
		c.todos(p.Todos)
	case "question.asked":
		var q ocQuestion
		if json.Unmarshal(e.V, &q) == nil {
			go c.question(q)
		}
	case "question.replied", "question.rejected":
		c.s.chat.drop("ask-" + p.Request)
		var own []string
		for _, a := range p.Answers {
			own = append(own, strings.Join(a, ", "))
		}
		if len(own) > 0 {
			c.s.chat.put(devapi.Item{ID: "said-" + p.Request, K: "you", Text: strings.Join(own, "\n")})
		}
		if a := c.s.asked(); a != nil && a.ID == p.Request {
			c.s.answered(nil)
		}
	case "session.status":
		switch p.Status.Type {
		case "busy":
			if !c.busy {
				c.busy = true
				c.s.stands(devapi.Working, "Thinking")
			}
		case "retry":
			// It waits by itself, and says until when.
			if p.Status.Next-c.s.d.now() > 60_000 {
				c.s.pauses(ctx, p.Status.Next)
			}
		}
	case "session.idle":
		// One that was stopped says so first, and its rest may come after the next message.
		was := c.busy
		c.busy = false
		if id := c.owed.id; id != "" {
			go c.remind(ctx, id)
		}
		if was && c.s.now().State == devapi.Working {
			c.s.rests(ctx)
		}
	case "session.error":
		c.busy = false
		if p.Error == nil {
			return
		}
		if p.Error.Name == "MessageAbortedError" {
			c.owed = owed{}
			c.s.stoppedAt("stop-" + newID()[:8])
			return
		}
		kind := p.Error.Name
		if p.Error.Data.Status == http.StatusTooManyRequests {
			kind = "rate_limit"
		}
		c.s.fails(ctx, kind, cmp.Or(p.Error.Data.Message, p.Error.Name))
	}
}

// remind gives opencode a message again that it rests without having taken up: the same one, by its
// own names, so that it is there once.
func (c *openCode) remind(ctx context.Context, id string) {
	if pause(ctx, 5*c.s.d.o.Quick) != nil {
		return
	}
	c.mu.Lock()
	o, thread := c.owed, c.thread
	due := o.id == id && !c.busy && o.tries < 3 && len(o.parts) > 0
	if due {
		c.owed.tries++
	}
	c.mu.Unlock()
	if !due {
		return
	}
	v := c.as(map[string]any{"messageID": id, "parts": o.parts})
	if err := c.call(ctx, http.MethodPost, "/session/"+thread+"/prompt_async", v, nil); err != nil {
		c.s.d.log.Warn("opencode did not take a message up", "session", c.s.k.ID, "error", err)
	}
}

func (c *openCode) works() {
	if st := c.s.now().State; st == devapi.Working {
		c.s.works()
	}
}

// child is news of a subagent's own session. The caller holds mu.
func (c *openCode) child(thread, kind string, p ocPart) {
	id := ""
	for k, v := range c.subs {
		if v == thread {
			id = k
		}
	}
	sub, ok := c.s.chat.subOf(id)
	if !ok || sub.Ended != 0 || kind != "message.part.updated" || p.Type != "tool" {
		return
	}
	quiet := &session{d: c.s.d, k: c.s.k, closing: true}
	quiet.chat = newChat(func() {})
	(&openCode{s: quiet, subs: map[string]string{}}).tool(p)
	if last, ok := quiet.chat.last("tools"); ok {
		sub.Now = doing(last.Tools[0])
		c.s.chat.sub(sub)
	}
}

func (c *openCode) send(ctx context.Context, m message) error {
	c.mu.Lock()
	thread, up := c.thread, c.up
	c.mu.Unlock()
	if !up {
		return problem{http.StatusBadGateway, devapi.CodeLine, "opencode is still starting. Try again in a moment."}
	}
	if name, ok := strings.CutPrefix(m.text, "/"); ok {
		name, args, _ := strings.Cut(strings.TrimSpace(name), " ")
		if name == "compact" {
			return c.s.paste(ctx, "/compact")
		}
		go func() {
			_ = c.call(c.s.d.ctx, http.MethodPost, "/session/"+thread+"/command", map[string]string{"command": name, "arguments": args}, nil) //nolint:contextcheck // as above
		}()
		return nil
	}
	return c.call(ctx, http.MethodPost, "/session/"+thread+"/prompt_async", c.as(map[string]any{"parts": c.input(m)}), nil)
}

// as adds the model and the effort the user chose to a message.
func (c *openCode) as(v map[string]any) map[string]any {
	k := c.s.now()
	if k.Model != "" {
		c.mu.Lock()
		id := modelID(c.models, k.Model)
		c.mu.Unlock()
		if provider, model, ok := strings.Cut(id, "/"); ok {
			v["model"] = map[string]string{"providerID": provider, "modelID": model}
		}
	}
	if k.Effort != "" {
		v["variant"] = strings.ToLower(k.Effort)
	}
	return v
}

func (c *openCode) input(m message) []any {
	parts := []any{}
	if text := strings.TrimSpace(m.words()); text != "" {
		parts = append(parts, map[string]string{"type": "text", "text": text})
	}
	for _, image := range m.images {
		parts = append(parts, map[string]string{"type": "file", "mime": cmp.Or(mime.TypeByExtension(filepath.Ext(image)), "application/octet-stream"), "filename": filepath.Base(image), "url": "file://" + image})
	}
	return parts
}

func (c *openCode) answer(ctx context.Context, a devapi.Ask, answers [][]string) error {
	return c.call(ctx, http.MethodPost, "/question/"+a.ID+"/reply", map[string]any{"answers": answers}, nil)
}

func (c *openCode) interrupt(ctx context.Context) error {
	c.mu.Lock()
	thread := c.thread
	c.mu.Unlock()
	return c.call(ctx, http.MethodPost, "/session/"+thread+"/abort", nil, nil)
}

// model is said with the next message.
func (c *openCode) model(context.Context, string, string) error { return nil }

func (c *openCode) subagent(ctx context.Context, id string) ([]devapi.Item, error) {
	c.mu.Lock()
	thread := c.subs[id]
	c.mu.Unlock()
	if thread == "" {
		return nil, nil
	}
	return c.read(ctx, thread)
}

func (c *openCode) hook(context.Context, []byte) {}
