// Package rex is a Rex server for the tests: the part of its interface devrexd uses, as measured
// of Rex 1.0.1 (API revision 31), over real pseudo-terminals. The same tests run against Rex
// itself in tests/container.
package rex

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"
	"unsafe"

	"github.com/coder/websocket"
)

// Server is one.
type Server struct {
	Env []string // of every program it runs

	mu       sync.Mutex
	n        int
	sessions map[string]*block // each has one terminal
	clients  map[chan []byte]bool
	tickets  map[string]ticket
	active   map[ticket]bool
	http     *http.Server
}

type block struct {
	tty                sync.Mutex // its terminal may be asked, until it is shut
	shut               bool
	session, id, label string
	mu                 sync.Mutex
	pty                *os.File
	cmd                *exec.Cmd
	out                []byte // all it printed
	views              map[chan []byte]bool
	cols, rows         int
	exit               *int
	closed             bool
}

// Serve listens on a socket until the listener closes.
func Serve(socket string, env []string) (*Server, error) {
	if err := os.MkdirAll(filepath.Dir(socket), 0o700); err != nil {
		return nil, err
	}
	l, err := net.Listen("unix", socket)
	if err != nil {
		return nil, err
	}
	s := &Server{Env: env, sessions: map[string]*block{}, clients: map[chan []byte]bool{}, tickets: map[string]ticket{}, active: map[ticket]bool{}}
	mux := http.NewServeMux()
	mux.HandleFunc("/api/control", s.control)
	mux.HandleFunc("/api/data", s.data)
	s.http = &http.Server{Handler: mux, ReadHeaderTimeout: 5 * time.Second}
	go func() { _ = s.http.Serve(l) }()
	return s, nil
}

// Close ends it and everything in its terminals.
func (s *Server) Close() {
	_ = s.http.Close()
	s.mu.Lock()
	all := make([]*block, 0, len(s.sessions))
	for _, b := range s.sessions {
		all = append(all, b)
	}
	s.mu.Unlock()
	for _, b := range all {
		s.destroy(b)
	}
}

func (s *Server) id(kind string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.n++
	return fmt.Sprintf("%s:%08x-0000-4000-8000-%012x", kind, os.Getpid(), s.n)
}

// ticket is for one stream of a terminal's output, for the connection that asked for it.
type ticket struct {
	block *block
	of    chan []byte
}

func (s *Server) event(b *block, name string, payload any) {
	data, _ := json.Marshal(map[string]any{"type": "event", "seq": 1, "payload": map[string]any{
		"type": "session_event", "payload": map[string]any{"session_id": b.session, "event": map[string]any{
			"type": "block_event", "payload": map[string]any{"block_id": b.id, "creator": "com.superlogical.terminal", "name": name, "payload": payload},
		}},
	}})
	s.mu.Lock()
	defer s.mu.Unlock()
	for c := range s.clients {
		select {
		case c <- data:
		default:
		}
	}
}

type problem struct {
	Code    string `json:"code"`
	Message string `json:"message"`
	Status  int    `json:"status"`
}

func (s *Server) control(w http.ResponseWriter, r *http.Request) {
	ws, err := websocket.Accept(w, r, &websocket.AcceptOptions{Subprotocols: []string{"rex.control.v1"}})
	if err != nil {
		return
	}
	defer ws.CloseNow()
	ws.SetReadLimit(1 << 22)
	ctx, stop := context.WithCancel(r.Context())
	defer stop()
	if _, _, err := ws.Read(ctx); err != nil { // hello
		return
	}
	_ = ws.Write(ctx, websocket.MessageText, []byte(`{"type":"welcome","protocol":"rex.control.v1","api_revision":31,"api_server_revision":31}`))
	out := make(chan []byte, 256)
	s.mu.Lock()
	s.clients[out] = true
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		delete(s.clients, out)
		s.mu.Unlock()
	}()
	go func() {
		for {
			select {
			case data := <-out:
				if ws.Write(ctx, websocket.MessageText, data) != nil {
					stop()
					return
				}
			case <-ctx.Done():
				return
			}
		}
	}()
	for {
		_, data, err := ws.Read(ctx)
		if err != nil {
			return
		}
		var m struct {
			ID      string          `json:"id"`
			Method  string          `json:"method"`
			Payload json.RawMessage `json:"payload"`
		}
		if json.Unmarshal(data, &m) != nil {
			continue
		}
		got, bad := s.call(out, m.Method, m.Payload)
		answer := map[string]any{"type": "response", "id": m.ID, "seq": 0}
		if bad != nil {
			answer["error"] = bad
		} else {
			answer["payload"] = got
		}
		text, _ := json.Marshal(answer)
		out <- text
	}
}

func (s *Server) call(of chan []byte, method string, payload json.RawMessage) (any, *problem) {
	var a struct {
		Session string `json:"session_id"`
		Block   string `json:"block_id"`
		Label   string `json:"label"`
		Windows []struct {
			Layout struct {
				Block struct {
					Options options `json:"options"`
				} `json:"block"`
			} `json:"layout"`
		} `json:"initial_windows"`
		Args struct {
			Data    string `json:"data"`
			Columns int    `json:"columns"`
			Rows    int    `json:"rows"`
			Format  string `json:"format"`
		} `json:"args"`
	}
	_ = json.Unmarshal(payload, &a)
	empty := struct{}{}
	switch method {
	case "session.attach_all":
		return empty, nil
	case "session.create":
		b := &block{session: s.id("session"), id: s.id("block"), label: a.Label, views: map[chan []byte]bool{}, cols: 80, rows: 24}
		if err := s.run(b, a.Windows[0].Layout.Block.Options); err != nil {
			return nil, &problem{"internal", err.Error(), 500}
		}
		s.mu.Lock()
		s.sessions[b.session] = b
		s.mu.Unlock()
		return map[string]any{"session_id": b.session, "initial_windows": []any{map[string]any{"block_ids": []string{b.id}}}}, nil
	case "session.list":
		s.mu.Lock()
		defer s.mu.Unlock()
		all := []any{}
		for _, b := range s.sessions {
			all = append(all, map[string]string{"session_id": b.session, "label": b.label})
		}
		return map[string]any{"sessions": all}, nil
	}
	s.mu.Lock()
	b := s.sessions[a.Session]
	s.mu.Unlock()
	if b == nil {
		return nil, &problem{"session_not_found", "session " + a.Session + " not found", 404}
	}
	switch strings.TrimPrefix(method, "com.superlogical.terminal.") {
	case "session.attach":
	case "session.destroy":
		s.destroy(b)
	case "data.connect":
		var t [16]byte
		_, _ = rand.Read(t[:])
		s.mu.Lock()
		s.tickets[string(t[:])] = ticket{b, of}
		s.mu.Unlock()
		return map[string]any{"ticket": base64.RawURLEncoding.EncodeToString(t[:]), "expires_in_ms": 10000}, nil
	case "write":
		if b.exit != nil {
			return nil, &problem{"conflict", "the program ended", 409}
		}
		_, _ = b.pty.WriteString(a.Args.Data)
	case "resize":
		if b.size(a.Args.Columns, a.Args.Rows) {
			s.event(b, "size_changed", map[string]int{"columns": b.cols, "rows": b.rows})
		}
	case "size":
		return map[string]any{"columns": b.cols, "rows": b.rows, "desired": []any{}}, nil
	case "format":
		b.mu.Lock()
		defer b.mu.Unlock()
		text := string(b.out)
		if a.Args.Format == "text" {
			text = plain(text)
		}
		return map[string]any{"content": text, "eof": true}, nil
	case "process":
		child := map[string]any{"pid": b.cmd.Process.Pid, "name": comm(b.cmd.Process.Pid), "cwd": link(b.cmd.Process.Pid, "cwd")}
		front := child
		if pid := b.front(); pid > 0 && pid != b.cmd.Process.Pid {
			front = map[string]any{"pid": pid, "name": comm(pid), "cwd": link(pid, "cwd")}
		}
		out := map[string]any{"child": child, "foreground": front}
		if b.exit != nil {
			out = map[string]any{"last_exit": map[string]int{"exit_code": *b.exit}}
		}
		return out, nil
	default:
		return nil, &problem{"method_not_found", method, 404}
	}
	return empty, nil
}

func link(pid int, what string) string {
	to, _ := os.Readlink(fmt.Sprintf("/proc/%d/%s", pid, what))
	return to
}

type options struct {
	Command []string          `json:"command"`
	Dir     string            `json:"cwd"`
	Env     map[string]string `json:"env"`
	Size    *struct {
		Columns int `json:"columns"`
		Rows    int `json:"rows"`
	} `json:"size"`
	Exit *struct {
		Close *bool `json:"on_completion"`
	} `json:"exit"`
}

func (s *Server) run(b *block, o options) error {
	ptmx, err := os.OpenFile("/dev/ptmx", os.O_RDWR, 0)
	if err != nil {
		return err
	}
	var n, unlock int32
	if _, _, e := syscall.Syscall(syscall.SYS_IOCTL, ptmx.Fd(), syscall.TIOCGPTN, uintptr(unsafe.Pointer(&n))); e != 0 {
		return e
	}
	if _, _, e := syscall.Syscall(syscall.SYS_IOCTL, ptmx.Fd(), syscall.TIOCSPTLCK, uintptr(unsafe.Pointer(&unlock))); e != 0 {
		return e
	}
	tty, err := os.OpenFile(fmt.Sprintf("/dev/pts/%d", n), os.O_RDWR|syscall.O_NOCTTY, 0)
	if err != nil {
		return err
	}
	defer tty.Close()
	argv := o.Command
	if len(argv) == 0 {
		argv = []string{"/bin/bash"}
	}
	b.pty = ptmx
	if o.Size != nil {
		b.size(o.Size.Columns, o.Size.Rows)
	}
	b.cmd = exec.Command(argv[0], argv[1:]...)
	b.cmd.Dir = o.Dir
	b.cmd.Env = append(append([]string{}, s.Env...), "TERM=xterm-256color", "REX_BLOCK="+b.id)
	for k, v := range o.Env {
		b.cmd.Env = append(b.cmd.Env, k+"="+v)
	}
	b.cmd.Stdin, b.cmd.Stdout, b.cmd.Stderr = tty, tty, tty
	b.cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true, Setctty: true}
	if err := b.cmd.Start(); err != nil {
		return err
	}
	stays := o.Exit != nil && o.Exit.Close != nil && !*o.Exit.Close
	read := make(chan struct{})
	go func() {
		defer close(read)
		buf := make([]byte, 32<<10)
		for {
			n, err := ptmx.Read(buf)
			if n > 0 {
				b.mu.Lock()
				b.out = append(b.out, buf[:n]...)
				for v := range b.views {
					v <- bytes.Clone(buf[:n])
				}
				b.mu.Unlock()
			}
			if err != nil {
				return
			}
		}
	}()
	over := make(chan struct{})
	go func() {
		// Rex looks at what stands in front, and tells when it is another.
		for was := ""; ; {
			select {
			case <-over:
				return
			case <-time.After(50 * time.Millisecond):
			}
			pid := b.front()
			if now := fmt.Sprint(pid, comm(pid)); now != was {
				was = now
				s.event(b, "process_changed", map[string]any{})
			}
		}
	}()
	go func() {
		_ = b.cmd.Wait()
		close(over)
		select {
		case <-read:
		case <-time.After(200 * time.Millisecond): // something it left holds the terminal open
		}
		code := b.cmd.ProcessState.ExitCode()
		b.mu.Lock()
		b.exit = &code
		gone := b.closed
		b.mu.Unlock()
		if gone {
			return
		}
		s.event(b, "child_exited", map[string]int{"exit_code": code})
		if !stays {
			s.destroy(b)
		}
	}()
	return nil
}

// front is the program in front in the terminal.
func (b *block) front() int {
	b.tty.Lock()
	defer b.tty.Unlock()
	if b.shut {
		return 0
	}
	var pgrp int32
	if _, _, e := syscall.Syscall(syscall.SYS_IOCTL, b.pty.Fd(), syscall.TIOCGPGRP, uintptr(unsafe.Pointer(&pgrp))); e != 0 {
		return 0
	}
	return int(pgrp)
}

func (b *block) size(cols, rows int) bool {
	ws := [4]uint16{uint16(rows), uint16(cols)}
	_, _, _ = syscall.Syscall(syscall.SYS_IOCTL, b.pty.Fd(), syscall.TIOCSWINSZ, uintptr(unsafe.Pointer(&ws)))
	changed := b.cols != cols || b.rows != rows
	b.cols, b.rows = cols, rows
	return changed
}

func (s *Server) destroy(b *block) {
	b.mu.Lock()
	if b.closed {
		b.mu.Unlock()
		return
	}
	b.closed = true
	for v := range b.views {
		close(v)
	}
	b.views = map[chan []byte]bool{}
	b.mu.Unlock()
	s.mu.Lock()
	delete(s.sessions, b.session)
	s.mu.Unlock()
	_ = syscall.Kill(-b.cmd.Process.Pid, syscall.SIGHUP)
	_ = b.cmd.Process.Kill()
	b.tty.Lock()
	b.shut = true
	_ = b.pty.Close()
	b.tty.Unlock()
	s.event(b, "block_closed", map[string]string{"block_id": b.id})
}

func (s *Server) data(w http.ResponseWriter, r *http.Request) {
	ws, err := websocket.Accept(w, r, &websocket.AcceptOptions{Subprotocols: []string{"rex.data.terminal.v1"}})
	if err != nil {
		return
	}
	defer ws.CloseNow()
	ctx := r.Context()
	_, hello, err := ws.Read(ctx)
	if err != nil || len(hello) != 17 {
		return
	}
	s.mu.Lock()
	t := s.tickets[string(hello[1:])]
	b := t.block
	delete(s.tickets, string(hello[1:]))
	active := s.active[t]
	if !active {
		s.active[t] = true
	}
	s.mu.Unlock()
	if b == nil || active { // "data channel already active": one for a connection and a terminal
		_ = ws.Write(ctx, websocket.MessageBinary, []byte{0x82, 2})
		return
	}
	defer func() {
		s.mu.Lock()
		delete(s.active, t)
		s.mu.Unlock()
	}()
	const nonce = 4242
	hi := make([]byte, 32)
	hi[0] = 0x81
	binary.LittleEndian.PutUint64(hi[24:], nonce)
	_ = ws.Write(ctx, websocket.MessageBinary, hi)
	v := make(chan []byte, 1024)
	b.mu.Lock()
	over := b.closed
	if !over {
		b.views[v] = true
	}
	b.mu.Unlock()
	if over {
		_ = ws.Close(4000, "block closed")
		return
	}
	defer func() {
		b.mu.Lock()
		delete(b.views, v)
		b.mu.Unlock()
	}()
	// A snapshot only Rex's own emulator reads, and the size after it.
	_ = ws.Write(ctx, websocket.MessageBinary, fmt.Appendf(nil, "GHOSTTY-SNAPSHOT\x1b_rex1;%d;{\"type\":\"resize\",\"cols\":%d,\"rows\":%d}\x1b\\", nonce, b.cols, b.rows))
	ctx = ws.CloseRead(ctx)
	for {
		select {
		case data, open := <-v:
			if !open {
				_ = ws.Close(4000, "block closed")
				return
			}
			if ws.Write(ctx, websocket.MessageBinary, data) != nil {
				return
			}
		case <-ctx.Done():
			return
		}
	}
}

// plain is what stands on the terminal without its colours: enough for programs that print
// lines. A screen that is cleared begins anew.
func plain(s string) string {
	if i := strings.LastIndex(s, "\x1b[2J"); i >= 0 {
		s = s[i:]
	}
	var b strings.Builder
	for i := 0; i < len(s); i++ {
		if s[i] != 0x1b {
			if s[i] != '\r' {
				b.WriteByte(s[i])
			}
			continue
		}
		if i+1 >= len(s) {
			break
		}
		i++
		switch s[i] {
		case '[':
			for i++; i < len(s) && (s[i] < '@' || s[i] > '~'); i++ {
			}
		case ']', '_', 'P':
			for i++; i < len(s) && s[i] != 7 && (s[i] != 0x1b || i+1 < len(s) && s[i+1] != '\\'); i++ {
			}
			if i < len(s) && s[i] == 0x1b {
				i++
			}
		}
	}
	return b.String()
}

// comm is a program's name as the kernel has it: another once it runs another in its place.
func comm(pid int) string {
	name, _ := os.ReadFile(fmt.Sprintf("/proc/%d/comm", pid))
	return strings.TrimSpace(string(name))
}
