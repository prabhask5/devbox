package devrexd

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

func errorsOf(errs ...error) error { return errors.Join(errs...) }

// askers are the agents that asked with `devbox ask`, and wait.
type askers struct {
	mu      sync.Mutex
	waiting map[string]chan [][]string
}

func (a *askers) add(id string) chan [][]string {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.waiting == nil {
		a.waiting = map[string]chan [][]string{}
	}
	ch := make(chan [][]string, 1)
	a.waiting[id] = ch
	return ch
}

func (a *askers) drop(id string) {
	a.mu.Lock()
	defer a.mu.Unlock()
	delete(a.waiting, id)
}

func (a *askers) answer(id string, answers [][]string) bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	ch := a.waiting[id]
	if ch == nil {
		return false
	}
	delete(a.waiting, id)
	ch <- answers
	return true
}

// askFor is `devbox ask`: a question card, for an agent whose own tool for it is not there. It
// answers once the user did.
func (d *Daemon) askFor(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	if s.bot == nil {
		return refused("Only an agent asks.")
	}
	var a struct {
		Questions []devapi.Question `json:"questions"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	if len(a.Questions) == 0 {
		return wrong("There is no question.")
	}
	for i := range a.Questions {
		if a.Questions[i].Options == nil {
			a.Questions[i].Options = []devapi.Option{}
		}
	}
	ask := &devapi.Ask{ID: newID(), At: d.now(), Questions: a.Questions}
	ch := d.asks.add(ask.ID)
	defer d.asks.drop(ask.ID)
	s.chat.put(devapi.Item{ID: "ask-" + ask.ID, K: "ask", Ask: ask})
	s.asks(ask)
	select {
	case answers := <-ch:
		s.chat.drop("ask-" + ask.ID)
		var own []string
		for _, one := range answers {
			own = append(own, strings.Join(one, ", "))
		}
		s.chat.put(devapi.Item{ID: "said-" + ask.ID, K: "you", Text: strings.Join(own, "\n")})
		return ok(w, map[string]any{"answers": answers})
	case <-r.Context().Done():
		// The agent went on without it, or was stopped.
		s.chat.drop("ask-" + ask.ID)
		if now := s.asked(); now != nil && now.ID == ask.ID {
			s.answered(nil)
		}
		return nil
	}
}

// Schedules are the gateway's: what an agent wants of them is asked of it, over the events, and
// comes back here.

type passed struct {
	mu sync.Mutex
	m  map[string]chan json.RawMessage
}

// viaGateway asks the gateway for something only it has: a schedule, a machine.
func (d *Daemon) viaGateway(ctx context.Context, what string, v any) (json.RawMessage, error) {
	id := newID()
	ch := make(chan json.RawMessage, 1)
	d.passed.mu.Lock()
	if d.passed.m == nil {
		d.passed.m = map[string]chan json.RawMessage{}
	}
	d.passed.m[id] = ch
	d.passed.mu.Unlock()
	defer func() {
		d.passed.mu.Lock()
		delete(d.passed.m, id)
		d.passed.mu.Unlock()
	}()
	d.say("ask-gateway", map[string]any{"id": id, "what": what, "v": v})
	select {
	case got := <-ch:
		var p devapi.Problem
		if json.Unmarshal(got, &p) == nil && p.Code != "" {
			return nil, problem{http.StatusConflict, p.Code, p.Text}
		}
		return got, nil
	case <-ctx.Done():
		return nil, ctx.Err()
	case <-time.After(30 * time.Second):
		return nil, problem{http.StatusBadGateway, devapi.CodeLine, "The server did not answer."}
	}
}

// fromGateway is its answer.
func (d *Daemon) fromGateway(w http.ResponseWriter, r *http.Request) error {
	var v json.RawMessage
	if err := body(r, &v); err != nil {
		return err
	}
	d.passed.mu.Lock()
	ch := d.passed.m[r.PathValue("id")]
	d.passed.mu.Unlock()
	if ch != nil {
		select {
		case ch <- v:
		default:
		}
	}
	return ok(w, nil)
}

// scheduleBy is `devbox schedule`.
func (d *Daemon) scheduleBy(w http.ResponseWriter, r *http.Request) error {
	v := map[string]any{}
	if err := body(r, &v); err != nil {
		return err
	}
	// The agent and the repository of whoever asks, unless it says others.
	id, _ := v["session"].(string)
	if s, err := d.session(id); err == nil && s.bot != nil {
		k := s.now()
		if v["agent"] == nil || v["agent"] == "" {
			v["agent"] = k.Agent
		}
		if v["repo"] == nil || v["repo"] == "" {
			v["repo"] = k.Repo
		}
	}
	got, err := d.viaGateway(r.Context(), "schedule-"+r.PathValue("do"), v)
	if err != nil {
		return err
	}
	return ok(w, got)
}
