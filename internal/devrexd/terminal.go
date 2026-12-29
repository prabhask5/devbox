package devrexd

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/rex"
)

// scrollback is how many lines back a terminal opens with.
const scrollback = 10_000

// The two kinds of a terminal's messages to its page: the whole screen again, and what comes.
const (
	frameScreen byte = 1
	frameData   byte = 2
)

// terminal is a page's own connection to a session's terminal.
func (d *Daemon) terminal(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	t := s.now().Terminal
	for wait := 0; t.Block == ""; wait++ {
		if wait > 100 {
			return problem{http.StatusConflict, devapi.CodeLine, "Its terminal is still being made."}
		}
		if err := pause(r.Context(), d.o.Quick); err != nil {
			return err
		}
		t = s.now().Terminal
	}
	if _, err := d.rexNow(r.Context()); err != nil {
		return err
	}
	c, err := rex.Dial(r.Context(), d.o.Rex, d.o.Version, nil)
	if err != nil {
		return problem{http.StatusBadGateway, devapi.CodeLine, "Rex, which keeps the terminals, does not answer. It is tried again by itself."}
	}
	defer c.Close()
	if err := c.Attach(r.Context(), t); err != nil {
		return gone("Its terminal")
	}
	ws, err := accept(w, r)
	if err != nil {
		return nil //nolint:nilerr // it was answered
	}
	defer ws.CloseNow() //nolint:errcheck // over either way
	ctx, stop := context.WithCancel(r.Context())
	defer stop()
	size := [2]int{number(r, "cols", 80), number(r, "rows", 24)}
	resize := func() {
		if size[0] > 1 && size[1] > 1 {
			_ = c.Resize(ctx, t, size[0], size[1])
		}
	}
	resize()
	v := &screen{c: c, t: t, ws: ws, quiet: 200 * time.Millisecond}
	go func() {
		defer stop()
		if err := v.show(ctx); err != nil && ctx.Err() == nil {
			var closed websocket.CloseError
			if rex.Gone(err) || errors.As(err, &closed) && closed.Code == 4000 {
				_ = write(ctx, ws, []byte(`{"ended":true}`))
				_ = ws.Close(websocket.StatusNormalClosure, "")
				return
			}
			_ = ws.Close(websocket.StatusTryAgainLater, "again")
		}
	}()
	go func() {
		for {
			select {
			case <-ctx.Done():
				return
			case <-c.Done():
				stop()
				return
			case <-time.After(beats):
				if ping(ctx, ws) != nil {
					stop()
					return
				}
			}
		}
	}()
	var typed time.Time
	for {
		kind, data, err := ws.Read(ctx)
		if err != nil {
			return nil //nolint:nilerr // the page went
		}
		if kind == websocket.MessageText {
			var m struct {
				Size [2]int `json:"size"`
			}
			if json.Unmarshal(data, &m) == nil && m.Size[0] > 1 && m.Size[1] > 1 {
				size = m.Size
				resize()
			}
			continue
		}
		// Whoever types has the cursor, and the terminal has their size.
		s.mu.Lock()
		cols, rows := s.size[0], s.size[1]
		s.mu.Unlock()
		if [2]int{cols, rows} != size {
			resize()
		}
		if err := c.Write(ctx, t, string(data)); err != nil {
			return nil //nolint:nilerr // the terminal ended: its page was told
		}
		if now := d.o.Now(); now.Sub(typed) > 5*time.Second {
			typed = now
			d.say("typed", map[string]string{"text": "typing in " + strconv.Quote(s.now().Title)})
		}
	}
}

func number(r *http.Request, name string, or int) int {
	n, err := strconv.Atoi(r.URL.Query().Get(name))
	if err != nil || n < 1 || n > 1000 {
		return or
	}
	return n
}

// screen shows a terminal to one page.
//
// Rex gives its output from a moment on, and what is on it at another one, and nothing says
// which came first. So what is there is asked for until nothing came around it; of a terminal
// that never stops, the last answer is taken, and the screen is drawn once more when it rests.
type screen struct {
	c     *rex.Client
	t     rex.Terminal
	ws    *websocket.Conn
	quiet time.Duration
}

type piece struct {
	data  []byte
	notes []rex.Note
	err   error
}

func (v *screen) show(ctx context.Context) error {
	st, err := v.c.Open(ctx, v.t)
	if err != nil {
		return err
	}
	defer st.Close()
	in := make(chan piece, 256)
	go func() {
		for {
			data, notes, err := st.Read(ctx)
			select {
			case in <- piece{data, notes, err}:
			case <-ctx.Done():
				return
			}
			if err != nil {
				return
			}
		}
	}()
	owed, err := v.draw(ctx, in, 5)
	if err != nil {
		return err
	}
	rest := time.NewTimer(v.quiet)
	defer rest.Stop()
	var alternate bool
	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		case p := <-in:
			if p.err != nil {
				return p.err
			}
			if len(p.data) == 0 {
				continue
			}
			text := string(p.data)
			// A full-screen program that was in front when the page came left: what was under it
			// is not in the page, so it is drawn again.
			if strings.Contains(text, "\x1b[?1049h") {
				alternate = true
			}
			if strings.Contains(text, "\x1b[?1049l") && !alternate {
				owed = true
			}
			if !v.send(ctx, frameData, p.data) {
				return ctx.Err()
			}
			rest.Reset(v.quiet)
		case <-rest.C:
			if owed {
				if owed, err = v.draw(ctx, in, 1); err != nil {
					return err
				}
				rest.Reset(v.quiet)
			}
		}
	}
}

// draw gives the page the whole screen, and says whether something came around it, in which
// case it may be off by that.
func (v *screen) draw(ctx context.Context, in chan piece, tries int) (owed bool, err error) {
	for ; ; tries-- {
		text, err := v.c.Redraw(ctx, v.t)
		if err != nil {
			return false, err
		}
		came := false
		wait := time.NewTimer(15 * time.Millisecond)
	around:
		for {
			select {
			case p := <-in:
				if p.err != nil {
					wait.Stop()
					return false, p.err
				}
				came = came || len(p.data) > 0
			case <-wait.C:
				break around
			}
		}
		if came && tries > 1 {
			continue
		}
		if !v.send(ctx, frameScreen, []byte(tail(text, scrollback))) {
			return false, ctx.Err()
		}
		return came, nil
	}
}

func (v *screen) send(ctx context.Context, kind byte, data []byte) bool {
	ctx, done := context.WithTimeout(ctx, 20*time.Second)
	defer done()
	return v.ws.Write(ctx, websocket.MessageBinary, append([]byte{kind}, data...)) == nil
}

// tail keeps the last lines of a redrawn terminal, and the modes in front of the first.
func tail(text string, lines int) string {
	at := len(text)
	for range lines {
		i := strings.LastIndexByte(text[:at], '\n')
		if i < 0 {
			return text
		}
		at = i
	}
	modes := 0
	for modes < len(text) && text[modes] == 0x1b {
		end := strings.IndexFunc(text[modes+1:], func(r rune) bool { return r >= '@' && r <= '~' && r != '[' })
		if end < 0 {
			break
		}
		modes += end + 2
	}
	return text[:modes] + text[at+1:]
}

// watch follows a session's terminal for the list: how much comes, what stands on it, what runs
// in it, and whether its program ended.
func (s *session) watch(ctx context.Context) {
	k := s.now()
	if s.bot == nil {
		s.d.wg.Go(func() { s.peek(ctx, k.Terminal) })
	}
	tick := time.NewTicker(curveEach)
	defer tick.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
			s.chat.mu.Lock()
			came := s.chat.output
			s.chat.output = 0
			s.chat.mu.Unlock()
			s.mu.Lock()
			still := came == 0 && s.curve == [curveLong]int{}
			copy(s.curve[:], s.curve[1:])
			s.curve[curveLong-1] = came
			s.mu.Unlock()
			if !still {
				s.changed()
			}
		}
	}
}

// peek keeps a plain terminal's card: its last lines, and how much comes.
func (s *session) peek(ctx context.Context, t rex.Terminal) {
	c, err := s.d.rexNow(ctx)
	if err != nil {
		return
	}
	st, err := c.Open(ctx, t)
	if err != nil {
		if rex.Gone(err) {
			s.exited(0)
		}
		return
	}
	defer st.Close()
	came := make(chan int, 64)
	go func() {
		defer close(came)
		for {
			data, _, err := st.Read(ctx)
			if err != nil {
				return
			}
			select {
			case came <- len(data):
			default:
			}
		}
	}()
	due := time.NewTimer(0)
	defer due.Stop()
	for {
		select {
		case n, open := <-came:
			if !open {
				return
			}
			s.chat.mu.Lock()
			s.chat.output += n
			s.chat.mu.Unlock()
			due.Reset(max(5*s.d.o.Quick, 50*time.Millisecond))
		case <-due.C:
			if !s.glance(ctx, c, t) {
				due.Reset(max(5*s.d.o.Quick, 50*time.Millisecond))
			}
		}
	}
}

func (s *session) glance(ctx context.Context, c *rex.Client, t rex.Terminal) bool {
	text, err := c.Text(ctx, t)
	if err != nil {
		return true
	}
	var lines [][]devapi.Piece
	all := strings.Split(strings.TrimRight(text, " \n\r\t"), "\n")
	for _, line := range all[max(0, len(all)-3):] {
		if line = strings.TrimRight(line, " \r"); line != "" {
			lines = append(lines, []devapi.Piece{{short(line, 60)}})
		}
	}
	child, front, _, err := c.Front(ctx, t)
	if err != nil {
		return true
	}
	if child != nil && child.Name == Name {
		return false // its shell is about to take this program's place, which Rex does not tell of
	}
	state, status, name, title := devapi.Idle, "Idle", "bash", ""
	if child != nil {
		name = child.Name
	}
	if front != nil {
		title = homely(s.d.o.Home, front.Dir)
		if child != nil && front.PID != child.PID {
			state, status, name = devapi.Working, "Running "+front.Name, front.Name
		}
	}
	s.mu.Lock()
	s.preview, s.files = lines, name
	was := s.k.Title
	named := s.k.Named
	s.mu.Unlock()
	s.stands(state, status)
	if title != "" && !named && title != was {
		s.keep(func(k *kept) { k.Title = title })
	}
	s.changed()
	return true
}

func homely(home, dir string) string {
	if dir == home {
		return "~"
	}
	if rest, ok := strings.CutPrefix(dir, home+"/"); ok {
		return "~/" + rest
	}
	return dir
}

// rexSaid hears what Rex says of its terminals.
func (d *Daemon) rexSaid(e rex.Event) {
	if e.Block == "" {
		return
	}
	d.mu.Lock()
	var s *session
	for _, o := range d.sessions {
		if o.terminalIs(e.Block) {
			s = o
		}
	}
	if s == nil {
		// Of nobody's terminal, or of one Rex has made and not named yet.
		d.early = append(d.early[max(0, len(d.early)-earlyKept):], e)
	}
	d.mu.Unlock()
	if s == nil {
		return
	}
	switch e.Name {
	case "size_changed":
		var p struct {
			Columns int `json:"columns"`
			Rows    int `json:"rows"`
		}
		if json.Unmarshal(e.Payload, &p) == nil {
			s.mu.Lock()
			s.size = [2]int{p.Columns, p.Rows}
			s.mu.Unlock()
		}
	case "child_exited":
		var p struct {
			Code int `json:"exit_code"`
		}
		_ = json.Unmarshal(e.Payload, &p)
		go s.exited(p.Code)
	case "block_closed":
		go s.exited(0)
	case "process_changed":
		if s.bot == nil {
			go func() {
				if c, err := d.rexNow(d.ctx); err == nil {
					s.glance(d.ctx, c, s.now().Terminal)
				}
			}()
		}
	}
}

// earlyKept is how many of the last events of unknown terminals are kept.
const earlyKept = 200

// caughtUp gives a terminal that just became a session's what Rex said of it before that: its
// program may have ended already.
func (d *Daemon) caughtUp(block string) {
	d.mu.Lock()
	var its []rex.Event
	d.early = slices.DeleteFunc(d.early, func(e rex.Event) bool {
		if e.Block == block {
			its = append(its, e)
		}
		return e.Block == block
	})
	d.mu.Unlock()
	for _, e := range its {
		d.rexSaid(e)
	}
}

func (s *session) terminalIs(block string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.k.Terminal.Block == block
}

// exited is the end of a session's program. A plain terminal goes with its shell; an agent's
// session stays, to be resumed.
func (s *session) exited(code int) {
	s.mu.Lock()
	over := s.closing || s.k.State == devapi.Stopped
	s.mu.Unlock()
	if over {
		return
	}
	if s.bot == nil {
		s.d.close(s.d.ctx, s)
		return
	}
	s.detach()
	s.chat.halt()
	s.asks(nil)
	s.chat.put(devapi.Item{ID: "dead-" + newID()[:8], K: "dead", Agent: s.now().Agent, At: s.d.now(), Text: s.lastWords(code)})
	s.keep(func(k *kept) {
		k.State, k.Status, k.Ended = devapi.Stopped, "Stopped", s.d.now()
	})
	s.d.wrote()
}

// lastWords is the end of what stands on the terminal of a program that ended.
func (s *session) lastWords(code int) string {
	ctx, done := context.WithTimeout(s.d.ctx, 5*time.Second)
	defer done()
	said := "exit code " + strconv.Itoa(code)
	if c, err := s.d.rexNow(ctx); err == nil {
		if text, err := c.Text(ctx, s.now().Terminal); err == nil {
			return cmp.Or(lastLines(text, 12), said)
		}
	}
	return said
}

// write types into the session's terminal.
func (s *session) write(ctx context.Context, text string) error {
	c, err := s.d.rexNow(ctx)
	if err != nil {
		return err
	}
	return c.Write(ctx, s.now().Terminal, text)
}

// paste gives a program text as one piece, and presses Enter.
func (s *session) paste(ctx context.Context, text string) error {
	if err := s.write(ctx, "\x1b[200~"+strings.ReplaceAll(text, "\x1b", "")+"\x1b[201~"); err != nil {
		return err
	}
	select {
	case <-time.After(150 * time.Millisecond): // a program takes a paste in before the key after it
	case <-ctx.Done():
		return ctx.Err()
	}
	return s.write(ctx, "\r")
}

func (s *session) screenText(ctx context.Context) string {
	c, err := s.d.rexNow(ctx)
	if err != nil {
		return ""
	}
	text, _ := c.Text(ctx, s.now().Terminal)
	return lastLines(text, 60)
}

// wrote writes down for `devbox busy` what each session's agent says of itself: an agent's own
// word comes before any other evidence.
func (d *Daemon) wrote() {
	d.writing.Lock()
	defer d.writing.Unlock()
	type word struct {
		Terminal string `json:"terminal"`
		Agent    string `json:"agent"`
		State    string `json:"state"` // working or waiting
		Doing    string `json:"doing,omitempty"`
		Title    string `json:"title"`
		Uptime   int64  `json:"uptime"` // of the VM, in seconds, when that began: its clock jumps at a wake
	}
	up := d.uptime()
	words := []word{}
	for _, s := range d.open() {
		k := s.now()
		if s.bot == nil || k.Terminal.Block == "" {
			continue
		}
		w := word{Terminal: k.Terminal.UUID(), Agent: k.Agent, State: "waiting", Title: k.Title}
		if k.State == devapi.Working {
			w.State, w.Doing = "working", k.Status
		}
		w.Uptime = s.since(w.State, up)
		words = append(words, w)
	}
	data, _ := json.Marshal(map[string]any{"pid": os.Getpid(), "sessions": words, "problems": d.problems()})
	path := filepath.Join(d.o.State, "devrexd.json")
	if err := os.WriteFile(path+".new", data, 0o600); err == nil {
		_ = os.Rename(path+".new", path)
	}
}

// uptime is the devbox's, in seconds.
func (d *Daemon) uptime() int64 {
	data, _ := os.ReadFile(d.proc("uptime"))
	var up float64
	_, _ = fmt.Sscan(string(data), &up)
	return int64(up)
}

// since is the uptime at which the session began to do what it does.
func (s *session) since(word string, up int64) int64 {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.word != word || s.wordAt > up {
		s.word, s.wordAt = word, up
	}
	return s.wordAt
}

// problems are what health says of devrexd's own, word for word.
func (d *Daemon) problems() []string {
	all := d.artifacts.ill()
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.mismatch != 0 {
		all = append(all, fmt.Sprintf("Rex speaks another version: %d", d.mismatch))
	}
	return all
}
