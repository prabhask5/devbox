package devrexd

import (
	"context"
	"encoding/json"
	"net/http"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
)

// The most of a step that a page is given: whoever wants more opens the terminal.
const (
	outMost  = 4000
	diffMost = 400
)

// chat is a session's conversation as its pages show it: the whole of it, and every change to
// whoever looks. An agent's own transcript is where it comes from; nothing in it is only here,
// but what was sent and the agent has not taken yet.
type chat struct {
	mu    sync.Mutex
	items []devapi.Item
	at    map[string]int    // an item's place, by its id
	of    map[string]string // the item a step is in, by the step's id
	head  devapi.Chat       // everything but the items
	views map[*view]bool
	moved func() // something changed: for the session's list
	hired func() // a step works on a machine of GitHub's; nil where nobody looks

	sent   []sent            // messages the agent's transcript does not have yet
	known  map[string]string // the page's ids of those it has, by its own
	output int               // how much came since it was asked last, for the list's little curve
}

// sent is a message on its way: its id is the page's, so that the page finds it again when the
// agent's transcript has it.
type sent struct{ id, text string }

type view struct {
	out  chan []byte
	gone chan struct{}
	once sync.Once
}

func (v *view) end() { v.once.Do(func() { close(v.gone) }) }

func newChat(moved func()) *chat {
	c := &chat{views: map[*view]bool{}, moved: moved, known: map[string]string{}}
	c.clear()
	c.head = devapi.Chat{Todos: []devapi.Todo{}, Files: []devapi.Changed{}, Models: []devapi.Model{}, Commands: []devapi.Command{}}
	return c
}

func (c *chat) clear() {
	c.items, c.at, c.of = nil, map[string]int{}, map[string]string{}
}

// said is one change, as the page reads it.
type said struct {
	Item *devapi.Item   `json:"item,omitempty"`
	More *more          `json:"more,omitempty"`
	Drop string         `json:"drop,omitempty"`
	Meta map[string]any `json:"meta,omitempty"`
}

type more struct {
	ID   string `json:"id"`
	Text string `json:"text"`
}

// tell gives everyone who looks a change. The caller holds mu.
func (c *chat) tell(v any) {
	if len(c.views) == 0 {
		return
	}
	data, err := json.Marshal(v)
	if err != nil {
		return
	}
	for w := range c.views {
		select {
		case w.out <- data:
		default:
			// It does not keep up: it comes back, and gets the whole of it.
			delete(c.views, w)
			w.end()
		}
	}
}

func (c *chat) whole() any {
	all := c.head
	if all.Items = c.items; all.Items == nil {
		all.Items = []devapi.Item{}
	}
	return map[string]any{"chat": all}
}

// put adds an item, or changes the one with its id.
func (c *chat) put(it devapi.Item) {
	c.mu.Lock()
	c.putHeld(it)
	c.mu.Unlock()
	c.moved()
}

func (c *chat) putHeld(it devapi.Item) {
	it = commented(it)
	if i, ok := c.at[it.ID]; ok {
		c.items[i] = it
	} else {
		c.at[it.ID] = len(c.items)
		c.items = append(c.items, it)
	}
	c.output += 40 + len(it.Text)
	c.tell(said{Item: &it})
}

// more adds words to something the agent is saying.
func (c *chat) more(id, text string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	i, ok := c.at[id]
	if !ok || text == "" {
		return
	}
	c.items[i].Text += text
	c.output += len(text)
	c.tell(said{More: &more{id, text}})
}

func (c *chat) drop(id string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	i, ok := c.at[id]
	if !ok {
		return
	}
	c.items = slices.Delete(c.items, i, i+1)
	delete(c.at, id)
	for j := i; j < len(c.items); j++ {
		c.at[c.items[j].ID] = j
	}
	c.tell(said{Drop: id})
}

func (c *chat) item(id string) (devapi.Item, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if i, ok := c.at[id]; ok {
		return c.items[i], true
	}
	return devapi.Item{}, false
}

// last is the newest item, for what a card says.
func (c *chat) last(k string) (devapi.Item, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	for i := len(c.items) - 1; i >= 0; i-- {
		if k == "" || c.items[i].K == k {
			return c.items[i], true
		}
	}
	return devapi.Item{}, false
}

// step adds a step, or changes the one with its id. Steps that follow each other are one item.
func (c *chat) step(t devapi.Tool) {
	if c.hired != nil && (t.Where != "" || there(t.Arg) != "") {
		defer c.hired()
	}
	if len(t.Out) > outMost {
		t.Out = "…" + strings.ToValidUTF8(t.Out[len(t.Out)-outMost:], "")
	}
	if len(t.Diff) > diffMost {
		t.Diff = append(t.Diff[:diffMost:diffMost], devapi.DiffLine{"@", "…"})
	}
	c.mu.Lock()
	if id, ok := c.of[t.ID]; ok {
		it := c.items[c.at[id]]
		it.Tools = slices.Clone(it.Tools)
		for i := range it.Tools {
			if it.Tools[i].ID == t.ID {
				it.Tools[i] = t
			}
		}
		c.putHeld(it)
	} else {
		var it devapi.Item
		if n := len(c.items); n > 0 && c.items[n-1].K == "tools" {
			it = c.items[n-1]
			it.Tools = append(slices.Clone(it.Tools), t)
		} else {
			it = devapi.Item{ID: "t-" + t.ID, K: "tools", Tools: []devapi.Tool{t}}
		}
		c.of[t.ID] = it.ID
		c.putHeld(it)
	}
	c.mu.Unlock()
	c.moved()
}

// tool is a step by its id.
func (c *chat) tool(id string) (devapi.Tool, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if of, ok := c.of[id]; ok {
		for _, t := range c.items[c.at[of]].Tools {
			if t.ID == id {
				return t, true
			}
		}
	}
	return devapi.Tool{}, false
}

// running is the newest step that has not ended.
func (c *chat) running() (devapi.Tool, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	for i := len(c.items) - 1; i >= 0; i-- {
		if c.items[i].K == "you" {
			break
		}
		for j := len(c.items[i].Tools) - 1; j >= 0; j-- {
			if t := c.items[i].Tools[j]; t.Ms == nil && !t.Failed && !t.Stopped && t.Said == "" {
				return t, true
			}
		}
	}
	return devapi.Tool{}, false
}

// halt says of every step that has not ended that it was stopped, and ends words in the middle.
func (c *chat) halt() {
	c.mu.Lock()
	for i := range c.items {
		it, change := c.items[i], false
		if it.Streaming {
			it.Streaming, change = false, true
		}
		for j, t := range it.Tools {
			if t.Ms == nil && !t.Failed && !t.Stopped && t.Said == "" {
				if !change {
					it.Tools = slices.Clone(it.Tools)
				}
				it.Tools[j].Stopped, change = true, true
			}
		}
		if change {
			c.putHeld(it)
		}
	}
	c.mu.Unlock()
	c.moved()
}

// sub adds an agent that the session's agent started, or changes it.
func (c *chat) sub(s devapi.Sub) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if id, ok := c.of["sub "+s.ID]; ok {
		it := c.items[c.at[id]]
		it.Subs = slices.Clone(it.Subs)
		for i := range it.Subs {
			if it.Subs[i].ID == s.ID {
				it.Subs[i] = s
			}
		}
		c.putHeld(it)
		return
	}
	var it devapi.Item
	if n := len(c.items); n > 0 && c.items[n-1].K == "subs" {
		it = c.items[n-1]
		it.Subs = append(slices.Clone(it.Subs), s)
	} else {
		it = devapi.Item{ID: "s-" + s.ID, K: "subs", Subs: []devapi.Sub{s}}
	}
	c.of["sub "+s.ID] = it.ID
	c.putHeld(it)
}

func (c *chat) subOf(id string) (devapi.Sub, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if of, ok := c.of["sub "+id]; ok {
		for _, s := range c.items[c.at[of]].Subs {
			if s.ID == id {
				return s, true
			}
		}
	}
	return devapi.Sub{}, false
}

// meta changes what stands beside the items, and says only that.
func (c *chat) meta(change map[string]any) {
	c.mu.Lock()
	defer c.mu.Unlock()
	was, _ := json.Marshal(c.head)
	for k, v := range change {
		switch v := v.(type) {
		case []devapi.Todo:
			c.head.Todos = v
		case []devapi.Changed:
			c.head.Files = v
		case []devapi.Model:
			c.head.Models = v
		case []devapi.Command:
			c.head.Commands = v
		case *devapi.ShotsNow:
			c.head.Shots = v
		case *devapi.Machine:
			c.head.Machine = v
		case string:
			if k == "model" {
				c.head.Model = v
			} else {
				c.head.Effort = v
			}
		}
	}
	if now, _ := json.Marshal(c.head); string(now) != string(was) {
		c.tell(said{Meta: change})
	}
}

// again starts the conversation from nothing: the agent cleared it, or its transcript is read
// from the beginning.
func (c *chat) again(items []devapi.Item) {
	c.mu.Lock()
	c.clear()
	for _, it := range items {
		it = commented(it)
		c.at[it.ID] = len(c.items)
		c.items = append(c.items, it)
		for _, t := range it.Tools {
			c.of[t.ID] = it.ID
		}
		for _, s := range it.Subs {
			c.of["sub "+s.ID] = it.ID
		}
	}
	c.tell(c.whole())
	c.mu.Unlock()
	c.moved()
}

// sends notes a message that goes to the agent now: its transcript has it under an id of its own, and
// it is still one message (took).
func (c *chat) sends(id, text string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.sent = append(c.sent, sent{id, squeeze(plainly(text))})
	if len(c.sent) > 50 {
		c.sent = c.sent[1:]
	}
}

// took is the page's id of a message the agent's transcript has now, or own when nobody sent it
// from a page.
func (c *chat) took(text, own string) string {
	c.mu.Lock()
	defer c.mu.Unlock()
	if id, ok := c.known[own]; ok {
		return id
	}
	text = squeeze(text)
	for i, s := range c.sent {
		if s.text == text {
			c.sent = slices.Delete(c.sent, i, i+1)
			c.known[own] = s.id
			return s.id
		}
	}
	return own
}

func squeeze(s string) string { return strings.Join(strings.Fields(s), " ") }

// words is all of it as text, for the search through ended sessions.
func (c *chat) words() string {
	c.mu.Lock()
	defer c.mu.Unlock()
	var b strings.Builder
	for _, it := range c.items {
		if it.Text != "" {
			b.WriteString(it.Text)
			b.WriteByte('\n')
		}
		for _, t := range it.Tools {
			b.WriteString(t.Name + " " + t.Arg + "\n")
		}
	}
	return b.String()
}

// serve is a page's own connection to it.
func (c *chat) serve(w http.ResponseWriter, r *http.Request) {
	ws, err := accept(w, r)
	if err != nil {
		return
	}
	defer ws.CloseNow() //nolint:errcheck // over either way
	v := &view{out: make(chan []byte, 512), gone: make(chan struct{})}
	c.mu.Lock()
	first, err := json.Marshal(c.whole())
	c.views[v] = true
	c.mu.Unlock()
	defer func() {
		c.mu.Lock()
		delete(c.views, v)
		c.mu.Unlock()
	}()
	if err != nil {
		return
	}
	ctx := ws.CloseRead(r.Context())
	if !write(ctx, ws, first) {
		return
	}
	beat := time.NewTicker(beats)
	defer beat.Stop()
	for {
		select {
		case data := <-v.out:
			if !write(ctx, ws, data) {
				return
			}
		case <-beat.C:
			if ping(ctx, ws) != nil {
				return
			}
		case <-v.gone:
			_ = ws.Close(websocket.StatusTryAgainLater, "again")
			return
		case <-ctx.Done():
			return
		}
	}
}

const beats = 15 * time.Second

func accept(w http.ResponseWriter, r *http.Request) (*websocket.Conn, error) {
	// Who may connect was decided by the gateway, and by who may open the socket.
	ws, err := websocket.Accept(w, r, &websocket.AcceptOptions{InsecureSkipVerify: true, CompressionMode: websocket.CompressionContextTakeover, CompressionThreshold: 512})
	if err == nil {
		ws.SetReadLimit(1 << 20)
	}
	return ws, err
}

func write(ctx context.Context, ws *websocket.Conn, data []byte) bool {
	ctx, done := context.WithTimeout(ctx, 20*time.Second)
	defer done()
	return ws.Write(ctx, websocket.MessageText, data) == nil
}

func ping(ctx context.Context, ws *websocket.Conn) error {
	ctx, done := context.WithTimeout(ctx, 20*time.Second)
	defer done()
	return ws.Ping(ctx)
}
