// Package model is a model that does what its user's message says, for running the real agents
// without an account: Claude Code (Anthropic's Messages), Codex (OpenAI's Responses) and opencode
// (OpenAI's Chat Completions) all talk to it.
//
// The last message a person wrote is a script, one step on a line:
//
//	say <words>            it writes them, a word at a time
//	run <command>          it runs a command with the agent's own shell tool
//	ask <question> | <answer> | <answer>…   it asks with the agent's own question tool; ";;" and
//	                       another question ask both, and "many" before one lets several be chosen
//	write <path> <text>    it writes a file
//	edit <path> <old> <new>
//	todo <text>, <text>…   it keeps a list
//	task <what>            it starts a subagent, which gets "what" as its message
//	slow <milliseconds>    before each word from here on
//	fail                   the model fails
//	limit                  the plan's limit is reached
//
// One step of the script is one answer: each tool's result brings the next. Anything that is no
// script is answered with "ok".
package model

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"sync"
	"time"
)

// Model is the server. Seen has every request's body, for looking at what an agent sends.
type Model struct {
	*httptest.Server
	mu   sync.Mutex
	seen []Request
	n    int
}

// Request is one call of an agent.
type Request struct {
	Path string
	Body map[string]any
}

// Serve starts one on a free port of this computer.
func Serve() *Model {
	m := &Model{}
	m.Server = httptest.NewServer(m)
	return m
}

// Seen are the requests so far.
func (m *Model) Seen() []Request {
	m.mu.Lock()
	defer m.mu.Unlock()
	return append([]Request(nil), m.seen...)
}

func (m *Model) id(front string) string {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.n++
	return front + strconv.Itoa(m.n)
}

type step struct{ do, with string }

var steps = map[string]bool{
	"say": true, "run": true, "ask": true, "write": true, "edit": true, "todo": true, "task": true, "slow": true, "fail": true, "limit": true,
}

func script(text string) []step {
	var out []step
	for line := range strings.Lines(text) {
		do, with, _ := strings.Cut(strings.TrimSpace(line), " ")
		if steps[do] {
			out = append(out, step{do, with})
		}
	}
	return out
}

// next is what the model does now: the script of the last message, as many steps in as tools have
// answered since.
func next(user string, answered int) (now step, slow time.Duration) {
	all := script(user)
	var real []step
	for _, s := range all {
		if s.do == "slow" {
			ms, _ := strconv.Atoi(s.with)
			slow = time.Duration(ms) * time.Millisecond
			continue
		}
		real = append(real, s)
	}
	// Words and the tool after them are one answer each here: an agent goes on only after a tool.
	i := 0
	for n := 0; i < len(real); i++ {
		if real[i].do == "say" {
			continue
		}
		if n == answered {
			break
		}
		n++
	}
	// The words right before the tool come with it.
	if i > 0 && i <= len(real) && real[i-1].do == "say" {
		said := real[i-1].with
		if i < len(real) {
			return step{real[i].do, real[i].with + "\x00" + said}, slow
		}
		return step{"say", said}, slow
	}
	if i < len(real) {
		return real[i], slow
	}
	return step{"say", "ok"}, slow
}

func words(text string) []string {
	var out []string
	for _, w := range strings.SplitAfter(text, " ") {
		if w != "" {
			out = append(out, w)
		}
	}
	return out
}

func (m *Model) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	data, _ := io.ReadAll(r.Body)
	body := map[string]any{}
	_ = json.Unmarshal(data, &body)
	m.mu.Lock()
	m.seen = append(m.seen, Request{r.Method + " " + r.URL.Path, body})
	m.mu.Unlock()
	switch {
	case strings.HasSuffix(r.URL.Path, "/count_tokens"):
		answer(w, map[string]int{"input_tokens": 100})
	case strings.HasSuffix(r.URL.Path, "/messages"):
		m.messages(w, r, body)
	case strings.HasSuffix(r.URL.Path, "/responses") && r.Method == http.MethodPost:
		m.responses(w, r, body)
	case strings.HasSuffix(r.URL.Path, "/chat/completions"):
		m.completions(w, r, body)
	case strings.HasSuffix(r.URL.Path, "/models"):
		answer(w, map[string]any{"data": []any{map[string]any{"id": "fake", "object": "model"}}, "object": "list"})
	default:
		http.NotFound(w, r)
	}
}

func answer(w http.ResponseWriter, v any) {
	w.Header().Set("Content-Type", "application/json")
	_ = json.NewEncoder(w).Encode(v)
}

type events struct {
	w http.ResponseWriter
}

func stream(w http.ResponseWriter) events {
	w.Header().Set("Content-Type", "text/event-stream")
	w.WriteHeader(http.StatusOK)
	return events{w}
}

func (e events) send(name string, v any) {
	data, _ := json.Marshal(v)
	if name != "" {
		_, _ = fmt.Fprintf(e.w, "event: %s\n", name)
	}
	_, _ = fmt.Fprintf(e.w, "data: %s\n\n", data)
	e.w.(http.Flusher).Flush()
}

func list(v any) []any            { l, _ := v.([]any); return l }
func object(v any) map[string]any { o, _ := v.(map[string]any); return o }
func str(v any) string            { s, _ := v.(string); return s }

// has says whether an agent offered a tool.
func has(body map[string]any, name string) bool {
	for _, t := range list(body["tools"]) {
		o := object(t)
		if str(o["name"]) == name || str(object(o["function"])["name"]) == name {
			return true
		}
	}
	return false
}

// tool is a step as a call of one of the agent's own tools.
func tool(body map[string]any, s step) (name string, args map[string]any) {
	with, _, _ := strings.Cut(s.with, "\x00")
	pick := func(names ...string) string {
		for _, n := range names {
			if has(body, n) {
				return n
			}
		}
		if body["input"] != nil {
			return names[len(names)-1] // Codex, which offers some only once they are looked for
		}
		return names[0]
	}
	switch s.do {
	case "run":
		name = pick("Bash", "bash", "exec_command", "shell_command", "shell")
		switch name {
		case "exec_command":
			return name, map[string]any{"cmd": with}
		case "shell":
			return name, map[string]any{"command": []string{"bash", "-lc", with}}
		}
		return name, map[string]any{"command": with, "description": "Run it"}
	case "write":
		path, text, _ := strings.Cut(with, " ")
		switch name = pick("Write", "write", "exec_command", "shell_command"); name {
		case "Write":
			return name, map[string]any{"file_path": path, "content": text + "\n"}
		case "write":
			return name, map[string]any{"filePath": path, "content": text + "\n"}
		}
		return tool(body, step{"run", "printf '%s\\n' '" + text + "' > " + path})
	case "edit":
		f := strings.SplitN(with, " ", 3)
		switch name = pick("Edit", "edit"); name {
		case "Edit":
			return name, map[string]any{"file_path": f[0], "old_string": f[1], "new_string": f[2]}
		default:
			return name, map[string]any{"filePath": f[0], "oldString": f[1], "newString": f[2]}
		}
	case "todo":
		var todos []any
		for i, t := range strings.Split(with, ", ") {
			state := "pending"
			if i == 0 {
				state = "in_progress"
			}
			todos = append(todos, map[string]any{"content": t, "activeForm": t, "status": state, "priority": "medium", "step": t})
		}
		if name = pick("TodoWrite", "todowrite", "update_plan"); name == "update_plan" {
			return name, map[string]any{"plan": todos}
		}
		return name, map[string]any{"todos": todos}
	case "task":
		name = pick("Agent", "Task", "task", "spawn_agent")
		if name == "spawn_agent" {
			return name, map[string]any{"message": with}
		}
		return name, map[string]any{"description": "A small task", "prompt": with, "subagent_type": map[bool]string{true: "general", false: "general-purpose"}[name == "task"]}
	case "ask":
		if body["input"] != nil {
			// Codex's own question tool is not there in every mode: devbox has one for all.
			line := "devbox ask"
			for i, one := range strings.Split(with, " ;; ") {
				one, many := strings.CutPrefix(one, "many ")
				if i > 0 {
					line += " --and"
				}
				for _, part := range strings.Split(one, " | ") {
					line += " '" + part + "'"
				}
				if many {
					line += " --many"
				}
			}
			return tool(body, step{"run", line})
		}
		name = pick("AskUserQuestion", "question")
		var questions []any
		for i, one := range strings.Split(with, " ;; ") {
			one, many := strings.CutPrefix(one, "many ")
			parts := strings.Split(one, " | ")
			var options []any
			for _, o := range parts[1:] {
				options = append(options, map[string]any{"label": o, "description": "About " + o})
			}
			q := map[string]any{"question": parts[0], "header": "Choice " + strconv.Itoa(i+1), "options": options}
			switch name {
			case "AskUserQuestion":
				q["multiSelect"] = many
			default:
				q["multiple"] = many
			}
			questions = append(questions, q)
		}
		return name, map[string]any{"questions": questions}
	}
	return "", nil
}

// found are the tools of a search's answer, which may be in groups.
func found(v any, group string) []any {
	var out []any
	for _, t := range list(v) {
		o := object(t)
		if inner := list(o["tools"]); len(inner) > 0 {
			out = append(out, found(inner, str(o["name"]))...)
			continue
		}
		if group != "" {
			o["of"] = group
		}
		out = append(out, o)
	}
	return out
}

func before(s step) string {
	_, said, _ := strings.Cut(s.with, "\x00")
	return said
}

func asked(text string) bool { return len(script(text)) > 0 }

// messages is Anthropic's API.
func (m *Model) messages(w http.ResponseWriter, r *http.Request, body map[string]any) {
	user, answered := "", 0
	for _, x := range list(body["messages"]) {
		msg := object(x)
		if str(msg["role"]) != "user" {
			continue
		}
		if s := str(msg["content"]); s != "" {
			user, answered = s, 0
			continue
		}
		done := false // the script was found: opencode says behind it that it read the picture
		for _, c := range list(msg["content"]) {
			o := object(c)
			switch str(o["type"]) {
			case "text":
				if t := str(o["text"]); asked(t) || !done && !strings.HasPrefix(t, "<system-reminder>") && !strings.HasPrefix(t, "[Request interrupted") {
					user, answered, done = t, 0, asked(t)
				}
			case "tool_result":
				answered++
			}
		}
	}
	now, slow := next(user, answered)
	if now.do == "fail" || now.do == "limit" {
		w.Header().Set("Content-Type", "application/json")
		code, kind, text := http.StatusBadRequest, "invalid_request_error", "the model failed"
		if now.do == "limit" {
			code, kind, text = http.StatusTooManyRequests, "rate_limit_error", "This request would exceed your account's rate limit."
			w.Header().Set("anthropic-ratelimit-unified-status", "rejected")
			w.Header().Set("anthropic-ratelimit-unified-representative-claim", "five_hour")
			w.Header().Set("anthropic-ratelimit-unified-reset", strconv.FormatInt(time.Now().Add(time.Hour).Unix(), 10))
			w.Header().Set("x-should-retry", "false")
		}
		w.WriteHeader(code)
		_ = json.NewEncoder(w).Encode(map[string]any{"type": "error", "error": map[string]string{"type": kind, "message": text}})
		return
	}
	if on, _ := body["stream"].(bool); !on {
		answer(w, map[string]any{"id": m.id("msg_"), "type": "message", "role": "assistant", "model": body["model"], "content": []any{map[string]string{"type": "text", "text": "ok"}}, "stop_reason": "end_turn", "usage": map[string]int{"input_tokens": 10, "output_tokens": 1}})
		return
	}
	e := stream(w)
	e.send("message_start", map[string]any{"type": "message_start", "message": map[string]any{"id": m.id("msg_"), "type": "message", "role": "assistant", "model": body["model"], "content": []any{}, "stop_reason": nil, "usage": map[string]int{"input_tokens": 100, "output_tokens": 1}}})
	index := 0
	say := func(text string) {
		e.send("content_block_start", map[string]any{"type": "content_block_start", "index": index, "content_block": map[string]string{"type": "text", "text": ""}})
		for _, word := range words(text) {
			if !pause(r, slow) {
				return
			}
			e.send("content_block_delta", map[string]any{"type": "content_block_delta", "index": index, "delta": map[string]string{"type": "text_delta", "text": word}})
		}
		e.send("content_block_stop", map[string]any{"type": "content_block_stop", "index": index})
		index++
	}
	stop := "end_turn"
	if now.do == "say" {
		say(now.with)
	} else {
		if said := before(now); said != "" {
			say(said)
		}
		name, args := tool(body, now)
		data, _ := json.Marshal(args)
		e.send("content_block_start", map[string]any{"type": "content_block_start", "index": index, "content_block": map[string]any{"type": "tool_use", "id": m.id("toolu_"), "name": name, "input": map[string]any{}}})
		e.send("content_block_delta", map[string]any{"type": "content_block_delta", "index": index, "delta": map[string]string{"type": "input_json_delta", "partial_json": string(data)}})
		e.send("content_block_stop", map[string]any{"type": "content_block_stop", "index": index})
		stop = "tool_use"
	}
	e.send("message_delta", map[string]any{"type": "message_delta", "delta": map[string]any{"stop_reason": stop}, "usage": map[string]int{"output_tokens": 10}})
	e.send("message_stop", map[string]string{"type": "message_stop"})
}

func pause(r *http.Request, d time.Duration) bool {
	if d == 0 {
		return r.Context().Err() == nil
	}
	select {
	case <-r.Context().Done():
		return false
	case <-time.After(d):
		return true
	}
}

// responses is OpenAI's newer API, which Codex speaks.
func (m *Model) responses(w http.ResponseWriter, r *http.Request, body map[string]any) {
	user, answered := str(body["input"]), 0
	searched := false
	for _, x := range list(body["input"]) {
		item := object(x)
		switch kind := str(item["type"]); {
		case kind == "tool_search_output":
			// Tools that were not offered at first, and were looked for.
			searched = true
			body["tools"] = append(list(body["tools"]), found(item["tools"], "")...)
		case strings.HasSuffix(kind, "_output"):
			answered++
		case str(item["role"]) == "user":
			for _, c := range list(item["content"]) {
				if t := str(object(c)["text"]); t != "" && (asked(t) || !strings.HasPrefix(t, "<")) {
					user, answered = t, 0
				}
			}
		}
	}
	now, slow := next(user, answered)
	if now.do == "fail" || now.do == "limit" {
		code := http.StatusBadRequest
		problem := map[string]any{"type": "invalid_request_error", "message": "the model failed"}
		if now.do == "limit" {
			code = http.StatusTooManyRequests
			problem = map[string]any{"type": "usage_limit_reached", "message": "The usage limit has been reached", "plan_type": "plus", "resets_at": time.Now().Add(time.Hour).Unix()}
		}
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(code)
		_ = json.NewEncoder(w).Encode(map[string]any{"error": problem})
		return
	}
	e := stream(w)
	id := m.id("resp_")
	e.send("response.created", map[string]any{"type": "response.created", "response": map[string]any{"id": id}})
	say := func(text string) {
		item := m.id("msg_")
		message := func(text string) map[string]any {
			return map[string]any{"type": "message", "id": item, "role": "assistant", "content": []any{map[string]string{"type": "output_text", "text": text}}}
		}
		e.send("response.output_item.added", map[string]any{"type": "response.output_item.added", "item": message("")})
		for _, word := range words(text) {
			if !pause(r, slow) {
				return
			}
			e.send("response.output_text.delta", map[string]any{"type": "response.output_text.delta", "item_id": item, "delta": word})
		}
		e.send("response.output_item.done", map[string]any{"type": "response.output_item.done", "item": message(text)})
	}
	if now.do == "say" {
		say(now.with)
	} else {
		if said := before(now); said != "" {
			say(said)
		}
		name, args := tool(body, now)
		if !has(body, name) && !searched {
			e.send("response.output_item.done", map[string]any{"type": "response.output_item.done", "item": map[string]any{"type": "tool_search_call", "id": m.id("ts_"), "call_id": m.id("call_"), "execution": "client", "arguments": map[string]any{"query": strings.ReplaceAll(name, "_", " "), "limit": 20}}})
		} else {
			data, _ := json.Marshal(args)
			call := map[string]any{"type": "function_call", "id": m.id("fc_"), "call_id": m.id("call_"), "name": name, "arguments": string(data)}
			for _, t := range list(body["tools"]) {
				if o := object(t); str(o["name"]) == name && str(o["of"]) != "" {
					call["namespace"] = o["of"]
				}
			}
			e.send("response.output_item.done", map[string]any{"type": "response.output_item.done", "item": call})
		}
	}
	e.send("response.completed", map[string]any{"type": "response.completed", "response": map[string]any{"id": id, "usage": map[string]any{"input_tokens": 100, "input_tokens_details": nil, "output_tokens": 10, "output_tokens_details": nil, "total_tokens": 110}}})
}

// completions is OpenAI's older API, which opencode speaks to any provider.
func (m *Model) completions(w http.ResponseWriter, r *http.Request, body map[string]any) {
	user, answered := "", 0
	for _, x := range list(body["messages"]) {
		msg := object(x)
		switch str(msg["role"]) {
		case "tool":
			answered++
		case "user":
			text := str(msg["content"])
			for _, c := range list(msg["content"]) {
				if t := str(object(c)["text"]); asked(t) || text == "" {
					text = t
				}
			}
			user, answered = text, 0
		}
	}
	now, slow := next(user, answered)
	if now.do == "fail" || now.do == "limit" {
		code := http.StatusBadRequest
		if now.do == "limit" {
			code = http.StatusTooManyRequests
			w.Header().Set("Retry-After", "3600")
		}
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(code)
		_ = json.NewEncoder(w).Encode(map[string]any{"error": map[string]string{"message": "the model failed", "type": "invalid_request_error"}})
		return
	}
	if on, _ := body["stream"].(bool); !on {
		answer(w, map[string]any{"id": m.id("c"), "object": "chat.completion", "choices": []any{map[string]any{"index": 0, "finish_reason": "stop", "message": map[string]string{"role": "assistant", "content": "ok"}}}, "usage": map[string]int{"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}})
		return
	}
	e, id := stream(w), m.id("c")
	send := func(delta map[string]any, stop any) {
		e.send("", map[string]any{"id": id, "object": "chat.completion.chunk", "created": 1, "model": "fake", "choices": []any{map[string]any{"index": 0, "delta": delta, "finish_reason": stop}}})
	}
	say := func(text string) {
		for _, word := range words(text) {
			if !pause(r, slow) {
				return
			}
			send(map[string]any{"role": "assistant", "content": word}, nil)
		}
	}
	if now.do == "say" {
		say(now.with)
		send(map[string]any{}, "stop")
	} else {
		if said := before(now); said != "" {
			say(said)
		}
		name, args := tool(body, now)
		data, _ := json.Marshal(args)
		send(map[string]any{"tool_calls": []any{map[string]any{"index": 0, "id": m.id("call_"), "type": "function", "function": map[string]string{"name": name, "arguments": string(data)}}}}, nil)
		send(map[string]any{}, "tool_calls")
	}
	_, _ = io.WriteString(w, "data: [DONE]\n\n")
}
