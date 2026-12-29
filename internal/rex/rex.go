// Package rex is devrexd's side of the Rex server: the one thing in devbox that keeps terminals
// alive, and the only program that talks to it. The protocol is Rex's own, public in its
// binary (`rex api`): one control connection of JSON messages, and a data connection for each
// terminal's output. What was measured of it is in ARCHITECTURE.md § Outside programs.
package rex

import (
	"context"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"
)

// Tested is the API revision this client was written for and is tested with.
const Tested = 31

const (
	control  = "rex.control.v1"
	stream   = "rex.data.terminal.v1"
	terminal = "com.superlogical.terminal."
	shell    = terminal + "shell"
	mebibyte = 1 << 20
)

// Error is a call Rex refused.
type Error struct {
	Code    string `json:"code"`
	Message string `json:"message"`
	Status  int    `json:"status"`
}

func (e *Error) Error() string { return "rex: " + e.Message + " (" + e.Code + ")" }

// Gone reports whether an error says that what was named is not there.
func Gone(err error) bool {
	var e *Error
	return errors.As(err, &e) && e.Status == http.StatusNotFound
}

// ErrMismatch is a Rex that speaks no revision this client does.
var ErrMismatch = errors.New("rex speaks another version of its interface")

// Event is something that happened in a session.
type Event struct {
	Session string
	Block   string // empty for the session's own events
	Name    string
	Payload json.RawMessage
}

// Client is one control connection. It ends when the connection does; its owner dials again.
type Client struct {
	socket string
	ws     *websocket.Conn
	on     func(Event)
	ctx    context.Context //nolint:containedctx // the connection's own life
	cancel context.CancelFunc

	// Revision is what the server speaks at most.
	Revision int

	mu    sync.Mutex
	next  int
	calls map[string]chan answer
	err   error
}

type answer struct {
	payload json.RawMessage
	err     error
}

func dialer(socket string) *http.Client {
	return &http.Client{Transport: &http.Transport{
		DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			var d net.Dialer
			return d.DialContext(ctx, "unix", socket)
		},
		DisableKeepAlives: true,
	}}
}

func dial(ctx context.Context, socket, path, protocol string) (*websocket.Conn, error) {
	c, resp, err := websocket.Dial(ctx, "ws://rex"+path, &websocket.DialOptions{
		HTTPClient: dialer(socket), Subprotocols: []string{protocol},
	})
	if resp != nil && resp.Body != nil {
		_ = resp.Body.Close()
	}
	if err != nil {
		return nil, fmt.Errorf("rex: %w", err)
	}
	return c, nil
}

// Dial connects to the Rex server at socket, and hears every session's events from then on. Without
// on it hears none: a connection for one terminal, since Rex gives each connection a terminal's
// output once.
func Dial(ctx context.Context, socket, version string, on func(Event)) (*Client, error) {
	ws, err := dial(ctx, socket, "/api/control", control)
	if err != nil {
		return nil, err
	}
	ws.SetReadLimit(4 * mebibyte)
	c := &Client{socket: socket, ws: ws, on: on, calls: map[string]chan answer{}}
	c.ctx, c.cancel = context.WithCancel(context.WithoutCancel(ctx))
	hello, _ := json.Marshal(map[string]any{
		"type": "hello", "api_revision": Tested, "api_min_revision": Tested,
		"client": map[string]string{"kind": "app", "platform": "linux", "name": "devrexd", "version": version},
	})
	if err := ws.Write(ctx, websocket.MessageText, hello); err != nil {
		c.Close()
		return nil, fmt.Errorf("rex: %w", err)
	}
	var welcome struct {
		Type     string `json:"type"`
		Protocol string `json:"protocol"`
		Server   int    `json:"api_server_revision"`
	}
	_, data, err := ws.Read(ctx)
	if err != nil {
		c.Close()
		if websocket.CloseStatus(err) == websocket.StatusPolicyViolation {
			return nil, fmt.Errorf("%w: %w", ErrMismatch, err)
		}
		return nil, fmt.Errorf("rex: %w", err)
	}
	if json.Unmarshal(data, &welcome) != nil || welcome.Type != "welcome" || welcome.Protocol != control {
		c.Close()
		return nil, ErrMismatch
	}
	c.Revision = welcome.Server
	go c.read()
	if on == nil {
		c.on = func(Event) {}
		return c, nil
	}
	if err := c.call(ctx, "session.attach_all", map[string]string{"event_scope": "all"}, nil); err != nil {
		c.Close()
		return nil, err
	}
	return c, nil
}

// Done is closed when the connection has ended.
func (c *Client) Done() <-chan struct{} { return c.ctx.Done() }

// Close ends the connection. Terminals go on.
func (c *Client) Close() {
	c.cancel()
	_ = c.ws.CloseNow()
}

func (c *Client) read() {
	defer c.Close()
	var err error
	for {
		var data []byte
		if _, data, err = c.ws.Read(c.ctx); err != nil {
			break
		}
		var m struct {
			Type    string          `json:"type"`
			ID      string          `json:"id"`
			Payload json.RawMessage `json:"payload"`
			Error   *Error          `json:"error"`
		}
		if json.Unmarshal(data, &m) != nil {
			continue
		}
		switch m.Type {
		case "response":
			c.mu.Lock()
			ch := c.calls[m.ID]
			delete(c.calls, m.ID)
			c.mu.Unlock()
			if ch == nil {
				continue
			}
			a := answer{payload: m.Payload}
			if m.Error != nil {
				a.err = m.Error
			}
			ch <- a
		case "event":
			c.event(m.Payload)
		}
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	c.err = fmt.Errorf("rex: the connection ended: %w", err)
	for id, ch := range c.calls {
		ch <- answer{err: c.err}
		delete(c.calls, id)
	}
}

type typed struct {
	Type    string          `json:"type"`
	Payload json.RawMessage `json:"payload"`
}

func (c *Client) event(data json.RawMessage) {
	var e typed
	if json.Unmarshal(data, &e) != nil || c.on == nil {
		return
	}
	if e.Type != "session_event" {
		var of struct {
			Session   string `json:"session_id"`
			InSession struct {
				ID string `json:"session_id"`
			} `json:"session"`
		}
		_ = json.Unmarshal(e.Payload, &of)
		if of.Session == "" {
			of.Session = of.InSession.ID
		}
		c.on(Event{Session: of.Session, Name: e.Type, Payload: e.Payload})
		return
	}
	var in struct {
		Session string `json:"session_id"`
		Event   typed  `json:"event"`
	}
	if json.Unmarshal(e.Payload, &in) != nil {
		return
	}
	var block struct {
		ID      string          `json:"block_id"`
		Name    string          `json:"name"`
		Type    string          `json:"type"`
		Payload json.RawMessage `json:"payload"`
	}
	_ = json.Unmarshal(in.Event.Payload, &block)
	out := Event{Session: in.Session, Block: block.ID, Name: in.Event.Type, Payload: in.Event.Payload}
	if in.Event.Type == "block_event" {
		if out.Name = block.Name; out.Name == "" {
			out.Name = block.Type
		}
		out.Payload = block.Payload
	}
	c.on(out)
}

// call asks for a method and waits for its answer.
func (c *Client) call(ctx context.Context, method string, args, into any) error {
	ch := make(chan answer, 1)
	c.mu.Lock()
	if c.err != nil {
		c.mu.Unlock()
		return c.err
	}
	c.next++
	id := strconv.Itoa(c.next)
	c.calls[id] = ch
	c.mu.Unlock()
	m := map[string]any{"type": "request", "id": id, "method": method}
	if args != nil {
		m["payload"] = args
	}
	data, err := json.Marshal(m)
	if err != nil {
		return err
	}
	if err := c.ws.Write(ctx, websocket.MessageText, data); err != nil {
		c.Close()
		return fmt.Errorf("rex: %w", err)
	}
	select {
	case a := <-ch:
		if a.err != nil || into == nil {
			return a.err
		}
		return json.Unmarshal(a.payload, into)
	case <-ctx.Done():
		c.mu.Lock()
		delete(c.calls, id)
		c.mu.Unlock()
		return ctx.Err()
	}
}

// Terminal names one terminal: a session of Rex's with one block, or a block of one.
type Terminal struct {
	Session string `json:"session"`
	Block   string `json:"block"`
}

// UUID is the part of a block's id that also names its cgroup and REX_BLOCK.
func (t Terminal) UUID() string {
	const front = "block:"
	if len(t.Block) > len(front) && t.Block[:len(front)] == front {
		return t.Block[len(front):]
	}
	return t.Block
}

// Start is a terminal to make.
type Start struct {
	Label   string
	Command []string // empty for the user's shell
	Dir     string
	Env     map[string]string
	Cols    int
	Rows    int
	Stay    bool // it stays when its program ends, with its last screen
}

// New makes a session with one terminal in it.
func (c *Client) New(ctx context.Context, s Start) (Terminal, error) {
	options := map[string]any{"cwd": s.Dir}
	if len(s.Command) > 0 {
		options["command"], options["shell"] = s.Command, "none"
	}
	if len(s.Env) > 0 {
		options["env"] = s.Env
	}
	if s.Cols > 0 && s.Rows > 0 {
		options["size"] = map[string]int{"columns": s.Cols, "rows": s.Rows}
	}
	if s.Stay {
		options["exit"] = map[string]bool{"on_completion": false}
	}
	var made struct {
		Session string `json:"session_id"`
		Windows []struct {
			Blocks []string `json:"block_ids"`
		} `json:"initial_windows"`
	}
	err := c.call(ctx, "session.create", map[string]any{
		"label": s.Label,
		"initial_windows": []any{map[string]any{"layout": map[string]any{
			"block": map[string]any{"flavor": shell, "options": options},
		}}},
	}, &made)
	if err != nil {
		return Terminal{}, err
	}
	if len(made.Windows) == 0 || len(made.Windows[0].Blocks) == 0 {
		return Terminal{}, errors.New("rex: it made a session without a terminal")
	}
	return Terminal{Session: made.Session, Block: made.Windows[0].Blocks[0]}, nil
}

// Listed is a session of Rex's as it lists them.
type Listed struct {
	ID    string `json:"session_id"`
	Label string `json:"label"`
}

// Sessions are all of the server's.
func (c *Client) Sessions(ctx context.Context) ([]Listed, error) {
	var out struct {
		Sessions []Listed `json:"sessions"`
	}
	err := c.call(ctx, "session.list", nil, &out)
	return out.Sessions, err
}

// Blocks are the terminals of one session, by their ids.
func (c *Client) Blocks(ctx context.Context, session string) ([]string, error) {
	var out struct {
		Blocks []struct {
			ID string `json:"block_id"`
		} `json:"blocks"`
	}
	err := c.with(ctx, session, func() error {
		return c.call(ctx, "session.list_blocks", map[string]string{"session_id": session}, &out)
	})
	ids := make([]string, 0, len(out.Blocks))
	for _, b := range out.Blocks {
		ids = append(ids, b.ID)
	}
	return ids, err
}

// Destroy ends a session and every program in its terminals.
func (c *Client) Destroy(ctx context.Context, session string) error {
	return c.call(ctx, "session.destroy", map[string]string{"session_id": session}, nil)
}

func (c *Client) with(_ context.Context, _ string, f func() error) error { return f() }

func (c *Client) block(ctx context.Context, t Terminal, method string, args, into any) error {
	if args == nil {
		args = struct{}{}
	}
	return c.call(ctx, terminal+method, map[string]any{"session_id": t.Session, "block_id": t.Block, "args": args}, into)
}

// Write types into a terminal.
func (c *Client) Write(ctx context.Context, t Terminal, text string) error {
	return c.block(ctx, t, "write", map[string]string{"data": text}, nil)
}

// Resize gives a terminal the size of whoever types in it now.
func (c *Client) Resize(ctx context.Context, t Terminal, cols, rows int) error {
	return c.block(ctx, t, "resize", map[string]int{"columns": cols, "rows": rows}, nil)
}

// Size is what a terminal has now.
func (c *Client) Size(ctx context.Context, t Terminal) (cols, rows int, err error) {
	var s struct {
		Columns int `json:"columns"`
		Rows    int `json:"rows"`
	}
	err = c.block(ctx, t, "size", nil, &s)
	return s.Columns, s.Rows, err
}

// Text is a terminal's screen and its scrollback without colours.
func (c *Client) Text(ctx context.Context, t Terminal) (string, error) {
	return c.format(ctx, t, map[string]any{"format": "text", "trim": true, "unwrap": true})
}

// Redraw is what draws a terminal's screen and scrollback again in an empty one.
func (c *Client) Redraw(ctx context.Context, t Terminal) (string, error) {
	return c.format(ctx, t, map[string]any{
		"format": "vt", "extra_cursor": true, "extra_style": true, "extra_modes": true, "extra_charsets": true,
		"extra_scrolling_region": true, "extra_hyperlink": true, "extra_kitty_keyboard": true, "extra_keyboard": true,
	})
}

func (c *Client) format(ctx context.Context, t Terminal, args map[string]any) (string, error) {
	args["max_bytes"] = mebibyte * 9 / 10
	var out struct {
		Content string `json:"content"`
		ID      int64  `json:"id"`
	}
	if err := c.block(ctx, t, "format", args, &out); err != nil {
		return "", err
	}
	text := out.Content
	for id := out.ID; id != 0; {
		var more struct {
			Data    string `json:"data"`
			Content string `json:"content"`
			EOF     bool   `json:"eof"`
		}
		if err := c.block(ctx, t, "blob_read", map[string]any{"id": id, "offset": len(text), "max_bytes": mebibyte * 9 / 10}, &more); err != nil {
			return "", err
		}
		if more.Content == "" {
			more.Content = more.Data
		}
		text += more.Content
		if more.EOF || more.Content == "" {
			break
		}
	}
	return text, nil
}

// Program is what runs in a terminal.
type Program struct {
	Name string `json:"name"`
	PID  int    `json:"pid"`
	Dir  string `json:"cwd"`
}

// Front is the terminal's own program and the one in front, and how the first one ended.
func (c *Client) Front(ctx context.Context, t Terminal) (child, front *Program, exit *int, err error) {
	var p struct {
		Child      *Program `json:"child"`
		Foreground *Program `json:"foreground"`
		LastExit   *struct {
			Code int `json:"exit_code"`
		} `json:"last_exit"`
	}
	err = c.block(ctx, t, "process", nil, &p)
	if p.LastExit != nil {
		exit = &p.LastExit.Code
	}
	for _, one := range []*Program{p.Child, p.Foreground} {
		if one != nil {
			one.Name = strings.TrimSuffix(one.Name, ".exe") // opencode's npm package names its Linux program so
		}
	}
	return p.Child, p.Foreground, exit, err
}

// Stream is a terminal's output as it comes.
type Stream struct {
	ws *websocket.Conn
	in *Filter
}

// Attach makes the connection one of a session's, which its terminal's output needs.
func (c *Client) Attach(ctx context.Context, t Terminal) error {
	return c.call(ctx, "session.attach", map[string]string{"session_id": t.Session}, nil)
}

// Open follows a terminal's output from now, once for a connection.
func (c *Client) Open(ctx context.Context, t Terminal) (*Stream, error) {
	if err := c.Attach(ctx, t); err != nil {
		return nil, err
	}
	var got struct {
		Ticket string `json:"ticket"`
	}
	err := c.call(ctx, "data.connect", map[string]string{
		"session_id": t.Session, "block_id": t.Block, "data_ref_id": "terminal", "subprotocol": stream,
	}, &got)
	if err != nil {
		return nil, err
	}
	ticket, err := base64.RawURLEncoding.DecodeString(got.Ticket)
	if err != nil || len(ticket) != 16 {
		return nil, errors.New("rex: its ticket is not one")
	}
	ws, err := dial(ctx, c.socket, "/api/data", stream)
	if err != nil {
		return nil, err
	}
	ws.SetReadLimit(4 * mebibyte)
	if err := ws.Write(ctx, websocket.MessageBinary, append([]byte{1}, ticket...)); err != nil {
		_ = ws.CloseNow()
		return nil, fmt.Errorf("rex: %w", err)
	}
	_, hi, err := ws.Read(ctx)
	if err != nil {
		_ = ws.CloseNow()
		return nil, fmt.Errorf("rex: %w", err)
	}
	if len(hi) != 32 || hi[0] != 0x81 {
		_ = ws.CloseNow()
		return nil, fmt.Errorf("rex: it refused the terminal's output (%x)", hi[:min(2, len(hi))])
	}
	return &Stream{ws: ws, in: NewFilter(binary.LittleEndian.Uint64(hi[24:]))}, nil
}

// Read is the next output, and what Rex says about the terminal between it.
func (s *Stream) Read(ctx context.Context) ([]byte, []Note, error) {
	_, data, err := s.ws.Read(ctx)
	if err != nil {
		return nil, nil, err
	}
	out, notes := s.in.Feed(data)
	return out, notes, nil
}

// Close ends the stream; the terminal goes on.
func (s *Stream) Close() { _ = s.ws.Close(websocket.StatusNormalClosure, "") }

// Stopped is how long a call may take before whoever asked is told that Rex does not answer.
const Stopped = 10 * time.Second
