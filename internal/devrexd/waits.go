package devrexd

import (
	"cmp"
	"context"
	"net"
	"net/http"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// A command that needs a machine of GitHub's waits for one. When there is none after a while, its
// user is asked whether to go on waiting, to run it on devbox, or to skip it; nothing heavy runs on
// devbox without that word. The command (machinecli.go) does the asking of GitHub, over and over, and
// holds a request here for as long; here is the time, the question and its answer, which outlive a
// command that its agent cut off and started again (ARCHITECTURE.md § DevRex, devrexd).

const (
	// patience is how long a command waits before its user is asked.
	patience = 10 * time.Minute
	// Where the user said that a session may use devbox, GitHub is tried for this part of it first: a
	// machine that is free takes about two minutes to be ready.
	triedFor = 0.3
	// The page says that a command waits after this part of it: a machine that is there takes a moment.
	shownAfter = 1. / 120
	// comeBack is how long a wait goes on without its command, which its agent may start again.
	comeBack = 0.2
)

// What became of a wait.
const (
	waitHere = "here" // on devbox, as the user said
	waitOwn  = "own"  // on the user's own Mac, which was connected meanwhile
	waitSkip = "skip" // not at all
)

// The answers, word for word: they are what the buttons say.
const (
	sayWait = "Keep waiting"
	sayHere = "Run it on devbox"
	saySkip = "Skip it, let CI run it"
	sayMac  = "I'll connect my Mac"
)

// waitsFor is what a command tells of itself.
type waitsFor struct {
	On     string `json:"on"` // github or mac
	Shell  string `json:"shell"`
	Forced bool   `json:"forced,omitempty"` // the agent named the place: devbox is no answer
}

type waitEnd struct {
	Do  string `json:"do"`
	Say string `json:"say"`
}

type wait struct {
	waitsFor

	since int64
	by    int   // commands that hold it now
	left  int64 // when the last one left
	step  string
	kept  bool   // the user said to go on waiting
	never string // why no waiting helps
	end   *waitEnd
	over  chan struct{} // closed with its end
}

// here says whether the user can send it to devbox.
func (w *wait) here() bool { return w.On == onGitHub && !w.Forced }

type waits struct {
	mu sync.Mutex
	of map[string]*wait // by session and place
}

func (d *Daemon) part(of float64) int64 {
	return int64(float64(cmp.Or(d.o.Patience, patience).Milliseconds()) * of)
}

// waitOf is a session's wait that is not over, for the page.
func (d *Daemon) waitOf(session string) *wait {
	d.waits.mu.Lock()
	defer d.waits.mu.Unlock()
	for _, on := range []string{onGitHub, onMac} {
		if w := d.waits.of[session+" "+on]; w != nil && w.end == nil {
			is := *w
			return &is
		}
	}
	return nil
}

// waitFor holds a command's request until its wait has an end. A command that got its machine, or
// was stopped, lets go of it.
func (d *Daemon) waitFor(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	var v waitsFor
	if err := body(r, &v); err != nil {
		return err
	}
	if s.bot == nil || v.On != onGitHub && v.On != onMac {
		return refused("Only an agent's command waits for a machine.")
	}
	key := s.now().ID + " " + v.On
	d.waits.mu.Lock()
	one := d.waits.of[key]
	if one == nil || one.end != nil || one.Shell != v.Shell {
		if one != nil && one.end == nil {
			one.end = &waitEnd{Do: waitSkip} // the agent went on to something else
			close(one.over)
		}
		one = &wait{waitsFor: v, since: d.now(), over: make(chan struct{})}
		if t, ok := s.chat.running(); ok && (strings.Contains(t.Arg, v.Shell) || needsMachine.MatchString(t.Arg)) {
			one.step = t.ID
		}
		d.waits.of[key] = one
		d.wg.Go(func() { d.follow(s, key, one) })
	}
	one.by++
	d.waits.mu.Unlock()
	d.lookAfter(s)
	defer func() {
		d.waits.mu.Lock()
		one.by--
		one.left = d.now()
		d.waits.mu.Unlock()
	}()
	select {
	case <-one.over:
		return ok(w, one.end)
	case <-r.Context().Done():
		return nil
	}
}

// waitSays is told how a wait goes: why there is no machine, that no waiting helps, or that there is
// one.
func (d *Daemon) waitSays(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	var v struct {
		On    string `json:"on"`
		Never string `json:"never"`
		There bool   `json:"there"`
	}
	if err := body(r, &v); err != nil {
		return err
	}
	d.waits.mu.Lock()
	if one := d.waits.of[s.now().ID+" "+v.On]; one != nil && one.end == nil {
		one.never = v.Never
		if v.There {
			one.end = &waitEnd{}
			close(one.over)
		}
	}
	d.waits.mu.Unlock()
	d.lookAfter(s)
	return ok(w, nil)
}

// runHereNow is the step's own button: the user does not wait any longer.
func (d *Daemon) runHereNow(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	d.waits.mu.Lock()
	one := d.waits.of[s.now().ID+" "+onGitHub]
	d.waits.mu.Unlock()
	if one == nil || !one.here() || !d.ends(one, waitHere, "") {
		return refused("Nothing waits for a machine any more.")
	}
	s.mayUseDevbox()
	return ok(w, nil)
}

// ends gives a wait its end, once.
func (d *Daemon) ends(w *wait, do, say string) bool {
	d.waits.mu.Lock()
	defer d.waits.mu.Unlock()
	if w.end != nil {
		return false
	}
	w.end = &waitEnd{Do: do, Say: say}
	close(w.over)
	return true
}

// mayUseDevbox keeps the user's yes, for the rest of the session.
func (s *session) mayUseDevbox() {
	if s.now().Here {
		return
	}
	s.keep(func(k *kept) { k.Here = true })
	s.chat.put(devapi.Item{ID: "here-" + newID()[:8], K: "note", Icon: "clock", Text: "This session's heavy work now runs on devbox when GitHub has no machine free"})
}

// needsMachine are the commands that ask for a machine under another name than what then waits.
var needsMachine = regexp.MustCompile(`(?:^|[\s;&|(])(?:qa|mac|devbox\s+machine|\S*android\.sh)\s`)

// follow watches a wait to its end.
func (d *Daemon) follow(s *session, key string, w *wait) {
	var (
		answered chan [][]string
		ask      *devapi.Ask
		idle     bool // the session had nothing else to do when it was asked
	)
	defer func() {
		_ = d.ends(w, waitSkip, "") // the daemon ends, or the session is closed
		if ask != nil {
			d.asks.drop(ask.ID)
			s.putAway(ask, idle)
		}
		d.waits.mu.Lock()
		if d.waits.of[key] == w {
			delete(d.waits.of, key)
		}
		d.waits.mu.Unlock()
		d.lookAfter(s)
	}()
	tick := time.NewTicker(5 * d.o.Quick)
	defer tick.Stop()
	for macs := 0; ; macs++ {
		select {
		case <-d.ctx.Done():
			return
		case <-w.over:
			return
		case answers := <-answered:
			said := ""
			if len(answers) > 0 {
				said = strings.Join(answers[0], ", ")
			}
			s.chat.put(devapi.Item{ID: "said-" + ask.ID, K: "you", Text: said})
			d.waits.mu.Lock()
			never := w.never != ""
			d.waits.mu.Unlock()
			s.putAway(ask, idle)
			ask, answered = nil, nil
			switch said {
			case sayHere:
				s.mayUseDevbox()
				_ = d.ends(w, waitHere, "")
				return
			case saySkip:
				if never {
					s.keep(func(k *kept) { k.Skips = true })
				}
				_ = d.ends(w, waitSkip, "your user says to skip it")
				return
			}
			d.waits.mu.Lock()
			w.kept = true
			d.waits.mu.Unlock()
			d.lookAfter(s)
		case <-tick.C:
		}
		now := d.now()
		d.waits.mu.Lock()
		gone := w.by == 0 && now-w.left > d.part(comeBack)
		never := w.never
		d.waits.mu.Unlock()
		if s.over() || gone {
			return
		}
		if w.On == onMac && macs%20 == 0 && d.hasMac() {
			_ = d.ends(w, waitOwn, "")
			return
		}
		if ask != nil {
			s.stillAsks(ask, &idle)
			continue
		}
		k, waited := s.now(), now-w.since
		switch {
		case never != "" && (k.Skips || w.Forced && w.On == onGitHub):
			_ = d.ends(w, waitSkip, never)
			return
		case never != "" && k.Here && w.here(), k.Here && w.here() && waited >= d.part(triedFor) && !d.comes(k.ID, w, waited):
			_ = d.ends(w, waitHere, "")
			return
		case w.kept, never == "" && (waited < d.part(1) || k.Here && w.here() || d.comes(k.ID, w, waited)), s.asked() != nil:
			continue
		}
		ask = &devapi.Ask{ID: "wait-" + newID(), At: now, Questions: []devapi.Question{w.question(never, waited)}}
		answered = d.asks.add(ask.ID)
		idle = k.State != devapi.Working
		s.chat.put(devapi.Item{ID: "ask-" + ask.ID, K: "ask", Ask: ask})
		s.asks(ask)
	}
}

// comes reports whether GitHub gave the machine already and it only gets ready: that is no moment to
// give it up, unless it takes for ever.
func (d *Daemon) comes(session string, w *wait, waited int64) bool {
	d.machines.mu.Lock()
	defer d.machines.mu.Unlock()
	return d.machines.is[session+" "+w.On] == "preparing" && waited < d.part(2)
}

func (w *wait) question(never string, waited int64) devapi.Question {
	what := short(w.Shell, 80)
	var text string
	says := []string{sayWait}
	switch {
	case never != "":
		text = never + ", so " + what + " can't run there."
		says = nil
	case w.On == onMac:
		text = "No GitHub Mac is free yet. " + what + " has waited " + span(time.Duration(waited)*time.Millisecond) + "."
	default:
		text = "No GitHub machine is free yet. " + what + " has waited " + span(time.Duration(waited)*time.Millisecond) + "."
	}
	if w.here() {
		says = append(says, sayHere)
	}
	says = append(says, saySkip)
	if w.On == onMac {
		says = append(says, sayMac)
	}
	q := devapi.Question{Text: text}
	for _, one := range says {
		q.Options = append(q.Options, devapi.Option{Label: one})
	}
	return q
}

// stillAsks keeps the session waiting on its user when its agent's turn ended meanwhile, without
// telling anybody again.
func (s *session) stillAsks(a *devapi.Ask, idle *bool) {
	if now := s.asked(); now != nil && now.ID != a.ID {
		return // its agent asks as well: that comes first
	}
	s.mu.Lock()
	s.ask = a
	state := s.k.State
	s.mu.Unlock()
	if state == devapi.Idle {
		*idle = true
		s.stands(devapi.Asking, "Waiting on you")
	}
}

// putAway takes a question of devbox's own off the page, and has the session do what it did.
func (s *session) putAway(a *devapi.Ask, idle bool) {
	s.chat.drop("ask-" + a.ID)
	if now := s.asked(); now == nil || now.ID != a.ID {
		return
	}
	s.asks(nil)
	if s.now().State != devapi.Asking {
		return
	}
	if idle {
		s.stands(devapi.Idle, "Finished")
	} else {
		s.works()
	}
}

// hasMac reports whether the user's own Mac is connected.
func (d *Daemon) hasMac() bool {
	ctx, done := context.WithTimeout(d.ctx, time.Second)
	defer done()
	c, err := (&net.Dialer{}).DialContext(ctx, "tcp", "127.0.0.1:"+cmp.Or(d.o.Mac, macPort))
	if err != nil {
		return false
	}
	_ = c.Close()
	return true
}
