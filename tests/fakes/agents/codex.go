package agents

import (
	"context"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"os"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"
)

var ctx = context.Background()

// codexServer is `codex app-server --listen unix://…` with one thread, as Codex 0.180.0 answers devrexd.
// A message is a script: "asks Which? | A | B" asks in a message (request_user_input_async, whose
// question has only a title and its options) and ends the turn; "works" goes on for a while after it.
// Any other message is answered with itself.
type codexServer struct {
	mu    sync.Mutex
	turns []map[string]any
	conns []*websocket.Conn
	n     int
}

func (c *codexServer) say(v any) {
	data, _ := json.Marshal(v)
	c.mu.Lock()
	defer c.mu.Unlock()
	for _, ws := range c.conns {
		_ = ws.Write(ctx, websocket.MessageText, data)
	}
}

func (c *codexServer) turn(text string) {
	c.mu.Lock()
	c.n++
	id := fmt.Sprintf("turn-%d", c.n)
	turn := map[string]any{"id": id, "status": "inProgress", "items": []any{}}
	c.turns = append(c.turns, turn)
	c.mu.Unlock()
	c.say(map[string]any{"method": "turn/started", "params": map[string]any{"threadId": "thread", "turn": map[string]any{"id": id}}})
	item := func(v map[string]any) {
		c.mu.Lock()
		c.n++
		v["id"] = fmt.Sprintf("item-%d", c.n)
		turn["items"] = append(slices.Clone(turn["items"].([]any)), v)
		c.mu.Unlock()
		for _, m := range []string{"item/started", "item/completed"} {
			c.say(map[string]any{"method": m, "params": map[string]any{"threadId": "thread", "turnId": id, "item": v}})
		}
	}
	item(map[string]any{"type": "userMessage", "content": []any{map[string]any{"type": "text", "text": text}}})
	asks, works := strings.CutSuffix(text, "\nworks")
	if with, ok := strings.CutPrefix(asks, "asks "); ok {
		var questions []any
		var said []string
		for _, one := range strings.Split(with, " ;; ") {
			parts := strings.Split(one, " | ")
			questions = append(questions, map[string]any{"title": parts[0], "options": parts[1:]})
			said = append(said, strings.Join(parts, "\n- "))
		}
		item(map[string]any{"type": "agentMessage", "text": strings.Join(said, "\n"), "phase": "final_answer", "delivery": "async", "questions": questions})
	} else {
		item(map[string]any{"type": "agentMessage", "text": "You said " + text})
	}
	if works {
		item(map[string]any{"type": "commandExecution", "command": "echo meanwhile", "aggregatedOutput": "meanwhile\n", "exitCode": 0, "status": "completed"})
		time.Sleep(700 * time.Millisecond)
	}
	c.mu.Lock()
	turn["status"] = "completed"
	c.mu.Unlock()
	c.say(map[string]any{"method": "turn/completed", "params": map[string]any{"threadId": "thread", "turn": map[string]any{"id": id, "status": "completed"}}})
}

func (c *codexServer) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	ws, err := websocket.Accept(w, r, nil)
	if err != nil {
		return
	}
	defer ws.CloseNow() //nolint:errcheck // over either way
	c.mu.Lock()
	c.conns = append(c.conns, ws)
	c.mu.Unlock()
	defer func() {
		c.mu.Lock()
		defer c.mu.Unlock()
		c.conns = slices.DeleteFunc(c.conns, func(o *websocket.Conn) bool { return o == ws })
	}()
	for {
		_, data, err := ws.Read(ctx)
		if err != nil {
			return
		}
		var m struct {
			ID     int    `json:"id"`
			Method string `json:"method"`
			Params struct {
				Input []struct {
					Text string `json:"text"`
				} `json:"input"`
			} `json:"params"`
		}
		if json.Unmarshal(data, &m) != nil || m.ID == 0 {
			continue
		}
		var result any = map[string]any{}
		switch m.Method {
		case "thread/loaded/list":
			result = map[string]any{"data": []string{"thread"}}
		case "thread/resume":
			c.mu.Lock()
			status := "idle"
			if n := len(c.turns); n > 0 && c.turns[n-1]["status"] == "inProgress" {
				status = "active"
			}
			raw, _ := json.Marshal(map[string]any{"thread": map[string]any{"path": "", "status": map[string]string{"type": status}, "turns": c.turns}})
			c.mu.Unlock()
			result = json.RawMessage(raw)
		case "turn/start", "turn/steer":
			if len(m.Params.Input) > 0 {
				go c.turn(m.Params.Input[0].Text)
			}
		}
		c.say(map[string]any{"id": m.ID, "result": result})
	}
}

// codexSession is what a session runs: the server at its socket, and the terminal that is its other client.
func codexSession(args []string) int {
	if i := slices.Index(args, "--listen"); i >= 0 && i+1 < len(args) {
		at := strings.TrimPrefix(args[i+1], "unix://")
		_ = os.Remove(at)
		l, err := net.Listen("unix", at) //nolint:noctx // for as long as it runs
		if err != nil {
			return 1
		}
		_ = (&http.Server{Handler: &codexServer{}, ReadHeaderTimeout: time.Minute}).Serve(l)
		return 0
	}
	fmt.Println("Codex")
	select {}
}
