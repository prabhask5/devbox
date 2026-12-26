package devrexd

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/coder/websocket"
)

// Check is `devrexd check <codex|opencode> <program>`, which the maintenance asks before a new
// version of an agent takes the old one's place: whether it still answers what DevRex asks of it.
// It runs in a home of its own, signed in nowhere, and talks to no model.
func Check(agent, program string) int {
	home, err := os.MkdirTemp("", "agent-check")
	if err != nil {
		return complain(err)
	}
	defer os.RemoveAll(home) //nolint:errcheck // a temporary directory
	ctx, stop := context.WithTimeout(context.Background(), 90*time.Second)
	defer stop()
	switch agent {
	case "codex":
		err = checkCodex(ctx, home, program)
	case "opencode":
		err = checkOpenCode(ctx, home, program)
	default:
		err = errors.New("nothing is known of " + agent)
	}
	if err != nil {
		return complain(err)
	}
	return 0
}

// beside starts a server of an agent's for a check. still is over when it ended; end ends it.
func beside(ctx context.Context, home, program string, env []string, args ...string) (still context.Context, end func(), err error) {
	cmd := exec.CommandContext(ctx, program, args...) //nolint:gosec // the agent that is checked
	cmd.Dir = home
	cmd.Env = append(os.Environ(), "HOME="+home, "CODEX_HOME="+home, "XDG_CONFIG_HOME="+home, "XDG_DATA_HOME="+home, "XDG_STATE_HOME="+home, "XDG_CACHE_HOME="+home)
	cmd.Env = append(cmd.Env, env...)
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := cmd.Start(); err != nil {
		return nil, nil, err
	}
	still, over := context.WithCancel(ctx)
	go func() {
		_ = cmd.Wait()
		over()
	}()
	return still, func() {
		_ = syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
		<-still.Done()
	}, nil
}

func checkCodex(ctx context.Context, home, program string) error {
	socket := filepath.Join(home, "s")
	ctx, end, err := beside(ctx, home, program, nil, "app-server", "--listen", "unix://"+socket)
	if err != nil {
		return err
	}
	defer end()
	var ws *websocket.Conn
	for ws == nil {
		if ws, _, err = websocket.Dial(ctx, "ws://codex/", &websocket.DialOptions{HTTPClient: client(socket, 0)}); err != nil { //nolint:bodyclose // the library's
			if pause(ctx, 100*time.Millisecond) != nil {
				return errors.New("its app server does not answer")
			}
		}
	}
	defer ws.CloseNow() //nolint:errcheck // over either way
	ws.SetReadLimit(64 << 20)
	ask := func(id int, method string, params any) error {
		data, err := json.Marshal(map[string]any{"id": id, "method": method, "params": params})
		if err != nil {
			return err
		}
		if err := ws.Write(ctx, websocket.MessageText, data); err != nil {
			return err
		}
		for {
			_, data, err := ws.Read(ctx)
			if err != nil {
				return fmt.Errorf("no answer to %s", method)
			}
			var m struct {
				ID     *int            `json:"id"`
				Method string          `json:"method"`
				Result json.RawMessage `json:"result"`
				Error  *struct {
					Message string `json:"message"`
				} `json:"error"`
			}
			if json.Unmarshal(data, &m) != nil || m.Method != "" || m.ID == nil || *m.ID != id {
				continue
			}
			if m.Error != nil {
				return fmt.Errorf("%s: %s", method, m.Error.Message)
			}
			return nil
		}
	}
	for i, one := range []struct {
		method string
		params any
	}{
		{"initialize", map[string]any{"clientInfo": map[string]string{"name": "devrex", "title": "DevRex", "version": "check"}, "capabilities": map[string]any{"experimentalApi": true}}},
		{"model/list", struct{}{}},
		{"hooks/list", map[string]any{"cwds": []string{home}}},
		{"thread/loaded/list", struct{}{}},
		{"config/batchWrite", map[string]any{"edits": []any{}, "reloadUserConfig": true}},
	} {
		if err := ask(i+1, one.method, one.params); err != nil {
			return err
		}
	}
	return nil
}

func checkOpenCode(ctx context.Context, home, program string) error {
	l, err := net.Listen("tcp", "127.0.0.1:0") //nolint:noctx // for a moment
	if err != nil {
		return err
	}
	port := l.Addr().(*net.TCPAddr).Port //nolint:forcetypeassert // a TCP listener's
	_ = l.Close()
	secret := newID()
	ctx, end, err := beside(ctx, home, program, []string{"OPENCODE_SERVER_PASSWORD=" + secret, "OPENCODE_DISABLE_AUTOUPDATE=1"}, "serve", "--port", strconv.Itoa(port), "--hostname", "127.0.0.1")
	if err != nil {
		return err
	}
	defer end()
	get := func(path string) error {
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, "http://127.0.0.1:"+strconv.Itoa(port)+path, nil)
		if err != nil {
			return err
		}
		req.Header.Set("Authorization", "Basic "+base64.StdEncoding.EncodeToString([]byte("opencode:"+secret)))
		resp, err := direct.Do(req)
		if err != nil {
			return err
		}
		defer resp.Body.Close() //nolint:errcheck // read as far as it matters
		if resp.StatusCode != http.StatusOK {
			return errors.New(resp.Status)
		}
		if path == "/event" {
			_, err = io.ReadFull(resp.Body, make([]byte, 5)) // "data:"
			return err
		}
		if data, _ := io.ReadAll(io.LimitReader(resp.Body, 64<<20)); !json.Valid(data) {
			return errors.New("that is no JSON: " + short(strings.TrimSpace(string(data)), 60))
		}
		return nil
	}
	for get("/global/health") != nil {
		if pause(ctx, 100*time.Millisecond) != nil {
			return errors.New("its server does not answer")
		}
	}
	for _, path := range []string{"/config", "/config/providers", "/session", "/session/status", "/question", "/event"} {
		if err := get(path); err != nil {
			return fmt.Errorf("%s: %w", path, err)
		}
	}
	return nil
}
