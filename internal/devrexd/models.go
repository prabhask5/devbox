package devrexd

import (
	"bufio"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// What models an agent has, with their versions, only the agent itself knows, and it says so without
// a session and without a sign-in. They are asked when devrexd starts, after a sign-in, and twice a
// day; what they said is kept.

const (
	modelsFresh = 12 * time.Hour
	askAgain    = 5 * time.Second
)

// models are an agent's, as it said last.
func (d *Daemon) models(kind string) []devapi.Model {
	is := []devapi.Model{}
	d.fact("models-"+kind, &is)
	return is
}

// offered keeps the models an agent said it has.
func (d *Daemon) offered(kind string, models []devapi.Model) {
	same := slices.EqualFunc(d.models(kind), models, func(a, b devapi.Model) bool {
		return a.ID == b.ID && a.Name == b.Name && a.About == b.About && a.Effort == b.Effort && a.Default == b.Default && slices.Equal(a.Efforts, b.Efforts)
	})
	if len(models) == 0 || same {
		return
	}
	if d.setFact("models-"+kind, models) != nil {
		return
	}
	d.say("agent", kind)
	for _, s := range d.open() {
		if c, ok := s.bot.(*claude); ok && kind == devapi.Claude {
			c.offers()
		}
	}
}

// askModels has every agent say what it has, one after the other, when that was long ago.
func (d *Daemon) askModels(ctx context.Context) {
	for {
		again := time.Hour
		for _, kind := range []string{devapi.Claude, devapi.Codex, devapi.OpenCode} {
			var at int64
			d.fact("models-at-"+kind, &at)
			if d.now()-at < modelsFresh.Milliseconds() && len(d.models(kind)) > 0 {
				continue
			}
			if errors.Is(d.askModelsOf(ctx, kind), context.Canceled) {
				again = askAgain // a session began, which goes before the question
			}
		}
		if pause(ctx, again) != nil {
			return
		}
	}
}

func (d *Daemon) askModelsOf(ctx context.Context, kind string) error {
	ctx, done := context.WithTimeout(ctx, time.Minute)
	defer done()
	d.asking.Lock() // each is a program of some hundred megabytes: one at a time
	defer d.asking.Unlock()
	models, err := map[string]func(context.Context) ([]devapi.Model, error){
		devapi.Claude: d.claudeModels, devapi.Codex: d.codexModels, devapi.OpenCode: d.openCodeModels,
	}[kind](ctx)
	if err != nil {
		if ctx.Err() == nil {
			d.log.Info("an agent did not say which models it has", "agent", agentName(kind), "error", err)
		}
		return err
	}
	d.offered(kind, models)
	return d.setFact("models-at-"+kind, d.now())
}

// readUntil reads what a program prints until found says that it is what was waited for.
func readUntil(ctx context.Context, t *Talk, found func(line []byte) (bool, error)) error {
	stop := context.AfterFunc(ctx, func() { _ = t.Out.Close() })
	defer stop()
	in := bufio.NewReaderSize(t.Out, 1<<16)
	for {
		line, err := in.ReadBytes('\n')
		if yes, ferr := found(line); yes || ferr != nil {
			return ferr
		}
		if err != nil {
			return cmp.Or(ctx.Err(), errors.New("it ended without an answer"))
		}
	}
}

// claudeModels asks Claude Code as its own SDK does: it answers before it reaches any model.
func (d *Daemon) claudeModels(ctx context.Context) ([]devapi.Model, error) {
	d.claudeFile.Lock()
	defer d.claudeFile.Unlock()
	ctx, stop := context.WithCancel(ctx)
	defer stop()
	d.claudeAsked.Store(&stop)
	defer d.claudeAsked.Store(nil)
	t, err := d.o.Run.Talk(ctx, Command{Dir: d.o.Home, Args: []string{"claude", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"}})
	if err != nil {
		return nil, err
	}
	defer t.End() //nolint:errcheck // it is not needed any more
	if _, err := fmt.Fprintln(t.In, `{"type":"control_request","request_id":"1","request":{"subtype":"initialize","hooks":{}}}`); err != nil {
		return nil, err
	}
	var got struct {
		Type     string `json:"type"`
		Response struct {
			Response struct {
				Models []struct {
					Value    string   `json:"value"`
					Resolved string   `json:"resolvedModel"`
					Name     string   `json:"displayName"`
					About    string   `json:"description"`
					Efforts  []string `json:"supportedEffortLevels"`
				} `json:"models"`
			} `json:"response"`
		} `json:"response"`
	}
	err = readUntil(ctx, t, func(line []byte) (bool, error) {
		return json.Unmarshal(line, &got) == nil && got.Type == "control_response", nil
	})
	if err != nil {
		return nil, err
	}
	usual, models := "", []devapi.Model{}
	for _, m := range got.Response.Response.Models {
		if m.Value == "default" {
			usual = m.Resolved
			continue
		}
		// "Opus 5.6 · For complex work and everyday tasks · $4/$20 per Mtok"
		one := devapi.Model{ID: m.Value, Name: m.Name, About: m.About, Efforts: efforts(m.Efforts), Default: m.Resolved == usual && usual != ""}
		if version, about, ok := strings.Cut(m.About, " · "); ok && strings.HasPrefix(version, m.Name) {
			one.Name = version
			one.About, _, _ = strings.Cut(about, " · ")
		}
		models = append(models, one)
	}
	return models, nil
}

func efforts(words []string) []string {
	out := make([]string, len(words))
	for i, w := range words {
		out[i] = effortName(w)
	}
	return out
}

// effortName is an agent's word for how hard it thinks, as a person reads it; effortWord is the way back.
func effortName(word string) string {
	if word == "xhigh" {
		return "Extra high"
	}
	return title(word)
}

func effortWord(name string) string {
	if name == "Extra high" {
		return "xhigh"
	}
	return strings.ToLower(name)
}

// codexTalk is the app server of Codex, spoken with over its input and output.
type codexTalk struct {
	*Talk
	in *bufio.Reader
	n  int
}

type codexSaid struct {
	ID     json.RawMessage `json:"id"`
	Method string          `json:"method"`
	Params json.RawMessage `json:"params"`
	Result json.RawMessage `json:"result"`
	Error  *struct {
		Message string `json:"message"`
	} `json:"error"`
}

func (d *Daemon) codexServer(ctx context.Context) (*codexTalk, error) {
	t, err := d.o.Run.Talk(ctx, Command{Dir: d.o.Home, Args: []string{"codex", "app-server"}})
	if err != nil {
		return nil, err
	}
	c := &codexTalk{Talk: t, in: bufio.NewReaderSize(t.Out, 1<<16)}
	err = c.ask("initialize", map[string]any{"clientInfo": map[string]string{"name": "devrex", "title": "DevRex", "version": d.o.Version}}, nil)
	if err == nil {
		_, err = fmt.Fprintln(t.In, `{"method":"initialized"}`)
	}
	if err != nil {
		_ = t.End()
		return nil, err
	}
	return c, nil
}

// next is the next thing it says.
func (c *codexTalk) next() (codexSaid, error) {
	for {
		line, err := c.in.ReadBytes('\n')
		var m codexSaid
		if json.Unmarshal(line, &m) == nil && (m.Method != "" || len(m.ID) > 0) {
			return m, nil
		}
		if err != nil {
			return m, errors.New("codex ended without an answer")
		}
	}
}

func (c *codexTalk) ask(method string, params, into any) error {
	c.n++
	data, err := json.Marshal(map[string]any{"id": c.n, "method": method, "params": params})
	if err != nil {
		return err
	}
	if _, err := c.In.Write(append(data, '\n')); err != nil {
		return err
	}
	for {
		m, err := c.next()
		switch {
		case err != nil:
			return err
		case m.Method != "" || string(m.ID) != strconv.Itoa(c.n):
			continue
		case m.Error != nil:
			return errors.New(m.Error.Message)
		case into == nil:
			return nil
		}
		return json.Unmarshal(m.Result, into)
	}
}

func (d *Daemon) codexModels(ctx context.Context) ([]devapi.Model, error) {
	c, err := d.codexServer(ctx)
	if err != nil {
		return nil, err
	}
	defer c.End() //nolint:errcheck // it is not needed any more
	var got codexModelList
	if err := c.ask("model/list", struct{}{}, &got); err != nil {
		return nil, err
	}
	return got.models(), nil
}

type codexModelList struct {
	Data []struct {
		Model   string `json:"model"`
		Name    string `json:"displayName"`
		About   string `json:"description"`
		Hidden  bool   `json:"hidden"`
		Default bool   `json:"isDefault"`
		Efforts []struct {
			Name string `json:"reasoningEffort"`
		} `json:"supportedReasoningEfforts"`
		Effort string `json:"defaultReasoningEffort"`
	} `json:"data"`
}

func (l codexModelList) models() []devapi.Model {
	models := []devapi.Model{}
	for _, m := range l.Data {
		if m.Hidden {
			continue
		}
		o := devapi.Model{ID: m.Model, Name: cmp.Or(m.Name, m.Model), About: strings.TrimSuffix(m.About, "."), Efforts: []string{}, Effort: effortName(m.Effort), Default: m.Default}
		for _, e := range m.Efforts {
			o.Efforts = append(o.Efforts, effortName(e.Name))
		}
		models = append(models, o)
	}
	return models
}

// openCodeServer is a server of OpenCode's by itself, for as long as it is needed.
type openCodeServer struct {
	*Talk
	base, secret string
}

func (d *Daemon) openCodeServer(ctx context.Context) (*openCodeServer, error) {
	l, err := net.Listen("tcp", "127.0.0.1:0") //nolint:noctx // for a moment: a port nobody has
	if err != nil {
		return nil, err
	}
	at := l.Addr().String()
	_ = l.Close()
	_, port, _ := net.SplitHostPort(at)
	s := &openCodeServer{base: "http://" + at, secret: newID()}
	s.Talk, err = d.o.Run.Talk(ctx, Command{
		Dir: d.o.Home, Args: []string{"opencode", "serve", "--port", port, "--hostname", "127.0.0.1"},
		Env: []string{"OPENCODE_SERVER_PASSWORD=" + s.secret, "OPENCODE_DISABLE_AUTOUPDATE=1"},
	})
	if err != nil {
		return nil, err
	}
	go func() { _, _ = io.Copy(io.Discard, s.Out) }()
	for {
		well, done := context.WithTimeout(ctx, 2*time.Second)
		err := s.ask(well, http.MethodGet, "/global/health", nil, nil)
		done()
		if err == nil {
			return s, nil
		}
		if pause(ctx, 4*d.o.Quick) != nil {
			_ = s.End()
			return nil, errors.New("OpenCode did not start")
		}
	}
}

func (s *openCodeServer) ask(ctx context.Context, method, path string, v, into any) error {
	return s.with(ctx, direct, method, path, v, into)
}

// waits asks for what is answered only once its user did something elsewhere.
func (s *openCodeServer) waits(ctx context.Context, path string, v any) error {
	return s.with(ctx, &http.Client{Transport: &http.Transport{DisableKeepAlives: true}}, http.MethodPost, path, v, nil)
}

func (s *openCodeServer) with(ctx context.Context, by *http.Client, method, path string, v, into any) error {
	req, err := openCodeRequest(ctx, s.base, s.secret, method, path, v)
	if err != nil {
		return err
	}
	resp, err := by.Do(req)
	if err != nil {
		return err
	}
	return openCodeAnswer(resp, into)
}

func (d *Daemon) openCodeModels(ctx context.Context) ([]devapi.Model, error) {
	s, err := d.openCodeServer(ctx)
	if err != nil {
		return nil, err
	}
	defer s.End() //nolint:errcheck // it is not needed any more
	var got openCodeModelList
	if err := s.ask(ctx, http.MethodGet, "/config/providers", nil, &got); err != nil {
		return nil, err
	}
	var config struct {
		Model string `json:"model"`
	}
	_ = s.ask(ctx, http.MethodGet, "/config", nil, &config)
	return got.models(config.Model), nil
}

type openCodeModelList struct {
	Providers []struct {
		ID     string `json:"id"`
		Name   string `json:"name"`
		Models map[string]struct {
			Name     string                     `json:"name"`
			Variants map[string]json.RawMessage `json:"variants"`
		} `json:"models"`
	} `json:"providers"`
}

// models are all of them; usual is the one its own settings name.
func (l openCodeModelList) models(usual string) []devapi.Model {
	models := []devapi.Model{}
	for _, p := range l.Providers {
		for id, m := range p.Models {
			o := devapi.Model{ID: p.ID + "/" + id, Name: cmp.Or(m.Name, id), About: p.Name, Efforts: []string{}}
			o.Default = o.ID == usual
			for _, v := range []string{"minimal", "low", "medium", "high", "xhigh", "max"} {
				if _, ok := m.Variants[v]; ok {
					o.Efforts = append(o.Efforts, effortName(v))
				}
			}
			models = append(models, o)
		}
	}
	slices.SortFunc(models, func(a, b devapi.Model) int {
		return cmp.Or(btoi(b.Default)-btoi(a.Default), strings.Compare(a.About, b.About), strings.Compare(a.Name, b.Name))
	})
	return models
}
