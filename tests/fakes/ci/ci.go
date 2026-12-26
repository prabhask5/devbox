// Package ci is a standards dashboard with invented repositories: the answers a real one gives for
// its own demo (tests/fixtures/dashboard), behind the pairing it asks of a program, with the stream
// of names of what changed. A merge merges, a run that is started again runs.
package ci

import (
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"sync"
	"time"
)

const key = "FAKE-dashboard-key"

// Dashboard answers everything at its address.
type Dashboard struct {
	mu        sync.Mutex
	answers   map[string]json.RawMessage
	challenge string
	listeners map[chan string]bool
}

// New is one with these answers, by their paths under /api/v1/.
func New(answers []byte) (*Dashboard, error) {
	d := &Dashboard{listeners: map[chan string]bool{}}
	return d, json.Unmarshal(answers, &d.answers)
}

func (d *Dashboard) say(name string) {
	d.mu.Lock()
	defer d.mu.Unlock()
	for l := range d.listeners {
		select {
		case l <- name:
		default:
		}
	}
}

func answer(w http.ResponseWriter, r *http.Request, v any) {
	data, ok := v.(json.RawMessage)
	if !ok {
		data, _ = json.Marshal(v)
	}
	sum := sha256.Sum256(data)
	tag := fmt.Sprintf(`"%x"`, sum[:8])
	w.Header().Set("ETag", tag)
	w.Header().Set("Content-Type", "application/json")
	if r.Header.Get("If-None-Match") == tag {
		w.WriteHeader(http.StatusNotModified)
		return
	}
	_, _ = w.Write(data)
}

func refuse(w http.ResponseWriter, status int, code, text string) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(map[string]string{"error": text, "code": code})
}

func (d *Dashboard) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	path, api := strings.CutPrefix(r.URL.RequestURI(), "/api/v1/")
	switch {
	case r.URL.Path == "/pair":
		// Its own page, where whoever it belongs to says yes. Opening it is that here.
		d.mu.Lock()
		d.challenge = r.URL.Query().Get("challenge")
		d.mu.Unlock()
		_, _ = io.WriteString(w, "<!doctype html><title>Pair</title><h1>DevRex was let in</h1>")
		return
	case !api:
		http.NotFound(w, r)
		return
	case path == "instance":
		answer(w, r, map[string]any{"name": "standards-dashboard", "api": 1, "ready": true})
		return
	case path == "pair":
		var in struct{ Verifier string }
		_ = json.NewDecoder(r.Body).Decode(&in)
		sum := sha256.Sum256([]byte(in.Verifier))
		d.mu.Lock()
		is := d.challenge
		d.mu.Unlock()
		if is != base64.RawURLEncoding.EncodeToString(sum[:]) {
			refuse(w, http.StatusConflict, "not_yet", "Nobody has said yes yet.")
			return
		}
		answer(w, r, map[string]string{"token": key, "id": "a1", "name": "DevRex"})
		return
	case r.Header.Get("Authorization") != "Bearer "+key:
		refuse(w, http.StatusUnauthorized, "signed_out", "Pair again.")
		return
	case path == "events":
		d.stream(w, r)
		return
	case strings.HasPrefix(path, "notices"):
		answer(w, r, map[string]any{"last": 1, "notices": []any{}})
		return
	}
	if path == "home" {
		path = "waits"
	}
	d.mu.Lock()
	kept, ok := d.answers[path]
	d.mu.Unlock()
	switch {
	case r.Method == http.MethodPost:
		d.act(w, r, path)
	case ok:
		answer(w, r, kept)
	case strings.HasSuffix(path, "/live"):
		answer(w, r, []any{})
	case strings.HasSuffix(path, "/log"):
		answer(w, r, map[string]any{"cut": false, "text": "running 3 tests\ntest import::keeps_the_order ... FAILED\n"})
	case strings.HasPrefix(path, "pulls/past"):
		answer(w, r, map[string]any{"total": 0, "pulls": []any{}, "repos": []any{}})
	case strings.HasPrefix(path, "runs?"):
		answer(w, r, map[string]any{"total": 0, "runs": []any{}})
	default:
		refuse(w, http.StatusNotFound, "not_there", "It is not there.")
	}
}

func (d *Dashboard) stream(w http.ResponseWriter, r *http.Request) {
	names := make(chan string, 64)
	d.mu.Lock()
	d.listeners[names] = true
	d.mu.Unlock()
	defer func() {
		d.mu.Lock()
		delete(d.listeners, names)
		d.mu.Unlock()
	}()
	w.Header().Set("Content-Type", "text/event-stream")
	_, _ = io.WriteString(w, "data: build:1\n\n")
	_ = http.NewResponseController(w).Flush()
	beat := time.NewTicker(5 * time.Second)
	defer beat.Stop()
	for {
		name := "here"
		select {
		case <-r.Context().Done():
			return
		case name = <-names:
		case <-beat.C:
		}
		_, _ = io.WriteString(w, "data: "+name+"\n\n")
		_ = http.NewResponseController(w).Flush()
	}
}

// act does what a button of a pull request or a run does, to every answer that shows it.
func (d *Dashboard) act(w http.ResponseWriter, r *http.Request, path string) {
	part := strings.Split(path, "/")
	if len(part) != 5 {
		refuse(w, http.StatusNotFound, "not_there", "It is not there.")
		return
	}
	repo, number, what := part[1]+"/"+part[2], part[3], part[4]
	var in struct{ Commit string }
	_ = json.NewDecoder(r.Body).Decode(&in)
	var changed map[string]any
	now := time.Now().UTC().Format(time.RFC3339)
	change := func(m map[string]any) bool {
		if m["repo"] != repo || part[0] == "pulls" && fmt.Sprint(m["number"]) != number || part[0] == "runs" && fmt.Sprint(m["id"]) != number {
			return true
		}
		switch what {
		case "merge", "merge-anyway":
			if in.Commit != m["commit"] {
				return false
			}
			m["state"], m["ended"] = "merged", now
		case "close":
			m["state"], m["ended"] = "closed", now
		case "reopen":
			m["state"] = "open"
			delete(m, "ended")
		case "rerun", "rerun-failed":
			if part[0] == "runs" {
				m["state"], m["started"], m["attempt"], m["jobs"], m["failures"] = "queued", now, 2, []any{}, []any{}
				delete(m, "ended")
			}
		case "cancel":
			m["stopping"] = true
		}
		changed = m
		return true
	}
	d.mu.Lock()
	ok := true
	var walk func(v any)
	walk = func(v any) {
		switch v := v.(type) {
		case map[string]any:
			ok = change(v) && ok
			for _, inner := range v {
				walk(inner)
			}
		case []any:
			for _, inner := range v {
				walk(inner)
			}
		}
	}
	next := map[string]json.RawMessage{}
	for name, body := range d.answers {
		var v any
		dec := json.NewDecoder(strings.NewReader(string(body)))
		dec.UseNumber()
		_ = dec.Decode(&v)
		walk(v)
		if list, is := v.([]any); is && name == "pulls" {
			open := []any{}
			for _, p := range list {
				if m, _ := p.(map[string]any); m["state"] == "open" {
					open = append(open, p)
				}
			}
			v = open
		}
		if m, is := v.(map[string]any); is && name == "waits" {
			needs := []any{}
			list, _ := m["needs"].([]any)
			for _, n := range list {
				one, _ := n.(map[string]any)
				if p, _ := one["pull"].(map[string]any); p == nil || p["state"] == "open" {
					needs = append(needs, n)
				}
			}
			m["needs"] = needs
		}
		next[name], _ = json.Marshal(v)
	}
	if ok && changed != nil {
		d.answers = next
	}
	d.mu.Unlock()
	switch {
	case !ok:
		refuse(w, http.StatusConflict, "moved_on", "There is a newer commit.")
	case changed == nil:
		refuse(w, http.StatusNotFound, "not_there", "It is not there.")
	default:
		answer(w, r, changed)
		sep := map[string]string{"pulls": "#", "runs": "/"}[part[0]]
		d.say(strings.TrimSuffix(part[0], "s") + ":" + repo + sep + number)
	}
}
