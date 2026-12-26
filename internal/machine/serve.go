// Package machine is a computer that is not devbox and does its heavy work: a runner of GitHub's
// that one session has to itself. The runner calls devbox and proves which run it is; on that one
// connection it is an SSH server, which devrexd asks to take the session's files, run a command, say
// which ports are listened on, and reach one. Nothing on either side is opened.
package machine

import (
	"bufio"
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"syscall"
	"time"

	"golang.org/x/crypto/ssh"
)

// Order is what is asked for on a channel, as JSON in place of a command line.
type Order struct {
	Do     string            `json:"do"`
	Dir    string            `json:"dir,omitempty"`    // run: in the repository
	Shell  string            `json:"shell,omitempty"`  // run: what bash runs
	Env    map[string]string `json:"env,omitempty"`    // run
	Commit string            `json:"commit,omitempty"` // has, commit
	Branch string            `json:"branch,omitempty"` // commit
	Remove []string          `json:"remove,omitempty"` // put
	Names  []string          `json:"names,omitempty"`  // get
}

// Facts are what a machine is.
type Facts struct {
	System string `json:"system"` // Linux or macOS
	CPUs   int    `json:"cpus"`
	Memory int64  `json:"memory"`
}

// Server is a machine: it works in one repository.
type Server struct {
	Dir string
	Log *slog.Logger
	Env []string // for the commands
	// before are the ports that were listened on when it began, which are nothing of the session's.
	before map[int]bool
}

// Serve answers on one connection until it ends. over is true when devbox said that the machine is
// not needed any more.
func (s *Server) Serve(ctx context.Context, conn net.Conn) (over bool, err error) {
	if s.before == nil {
		s.before = map[int]bool{}
		for _, p := range listening(ctx) {
			s.before[p] = true
		}
	}
	_, key, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return false, err
	}
	signer, err := ssh.NewSignerFromKey(key)
	if err != nil {
		return false, err
	}
	// Who may ask is settled: the connection is the one this machine made itself, over TLS.
	config := &ssh.ServerConfig{NoClientAuth: true, ServerVersion: "SSH-2.0-devbox-machine"}
	config.AddHostKey(signer)
	client, channels, requests, err := ssh.NewServerConn(conn, config)
	if err != nil {
		return false, err
	}
	defer client.Close() //nolint:errcheck // over either way
	stop := context.AfterFunc(ctx, func() { _ = client.Close() })
	defer stop()
	bye := make(chan struct{}, 1)
	go func() {
		for r := range requests {
			if r.Type == "bye" {
				select {
				case bye <- struct{}{}:
				default:
				}
			}
			if r.WantReply {
				_ = r.Reply(r.Type == "bye" || r.Type == "keepalive@devbox", nil)
			}
		}
	}()
	for asked := range channels {
		switch asked.ChannelType() {
		case "session":
			go s.session(ctx, asked)
		case "direct-tcpip":
			go direct(asked)
		default:
			_ = asked.Reject(ssh.UnknownChannelType, "no such thing here")
		}
	}
	select {
	case <-bye:
		return true, nil
	default:
		return false, errors.New("the line ended")
	}
}

func direct(asked ssh.NewChannel) {
	var to struct {
		Host string
		Port uint32
		From string
		At   uint32
	}
	if ssh.Unmarshal(asked.ExtraData(), &to) != nil {
		_ = asked.Reject(ssh.ConnectionFailed, "not an address")
		return
	}
	near, err := (&net.Dialer{Timeout: 10 * time.Second}).Dial("tcp", net.JoinHostPort("localhost", strconv.Itoa(int(to.Port))))
	if err != nil {
		_ = asked.Reject(ssh.ConnectionFailed, err.Error())
		return
	}
	far, requests, err := asked.Accept()
	if err != nil {
		_ = near.Close()
		return
	}
	go ssh.DiscardRequests(requests)
	Splice(near, far)
}

// halfCloser is a connection that can say that it sends no more.
type halfCloser interface{ CloseWrite() error }

// Splice joins two connections until both have ended.
func Splice(a, b io.ReadWriteCloser) {
	one := func(to, from io.ReadWriteCloser, done chan<- struct{}) {
		_, _ = io.Copy(to, from)
		if h, ok := to.(halfCloser); ok {
			_ = h.CloseWrite()
		} else {
			_ = to.Close()
		}
		done <- struct{}{}
	}
	done := make(chan struct{}, 2)
	go one(a, b, done)
	go one(b, a, done)
	<-done
	<-done
	_ = a.Close()
	_ = b.Close()
}

func (s *Server) session(ctx context.Context, asked ssh.NewChannel) {
	channel, requests, err := asked.Accept()
	if err != nil {
		return
	}
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	orders := make(chan Order, 1)
	go func() {
		// A closed channel is somebody who does not wait any more: what it ran ends.
		defer cancel()
		for r := range requests {
			var line struct{ Command string }
			var order Order
			ok := r.Type == "exec" && ssh.Unmarshal(r.Payload, &line) == nil && json.Unmarshal([]byte(line.Command), &order) == nil
			if ok {
				select {
				case orders <- order:
				default:
					ok = false
				}
			}
			if r.WantReply {
				_ = r.Reply(ok, nil)
			}
		}
	}()
	defer channel.Close() //nolint:errcheck // over either way
	var order Order
	select {
	case order = <-orders:
	case <-ctx.Done():
		return
	}
	code, err := s.do(ctx, order, channel)
	if err != nil {
		_, _ = fmt.Fprintln(channel.Stderr(), err)
		code = max(code, 255)
	}
	_, _ = channel.SendRequest("exit-status", false, binary.BigEndian.AppendUint32(nil, uint32(code))) //nolint:gosec // 0 to 255
}

func (s *Server) do(ctx context.Context, o Order, c ssh.Channel) (code int, err error) {
	answer := func(v any) (int, error) { return 0, json.NewEncoder(c).Encode(v) }
	switch o.Do {
	case "facts":
		return answer(facts(ctx))
	case "ports":
		ports := []int{}
		for _, p := range listening(ctx) {
			if !s.before[p] {
				ports = append(ports, p)
			}
		}
		return answer(ports)
	case "has":
		err := s.git(ctx, nil, "cat-file", "-e", o.Commit+"^{commit}")
		return answer(err == nil)
	case "commit":
		return 0, s.commit(ctx, o, c)
	case "put":
		return 0, s.put(o, c)
	case "list":
		all, err := Files(ctx, s.Dir)
		if err != nil {
			return 0, err
		}
		return answer(all)
	case "get":
		return 0, pack(c, s.Dir, o.Names)
	case "run":
		return s.run(ctx, o, c)
	}
	return 0, errors.New("this machine does not know how to do that: " + o.Do)
}

func (s *Server) git(ctx context.Context, in io.Reader, args ...string) error {
	cmd := exec.CommandContext(ctx, "git", args...) //nolint:gosec // git, with each argument by itself
	cmd.Dir, cmd.Stdin = s.Dir, in
	out, err := cmd.CombinedOutput()
	if err != nil {
		return fmt.Errorf("git %s: %s", args[0], strings.TrimSpace(string(out)))
	}
	return nil
}

// commit makes the session's commit the one that is checked out; the files come after it. What the
// channel brings is a bundle of the commits that are not on GitHub, or nothing.
func (s *Server) commit(ctx context.Context, o Order, c io.Reader) error {
	in := bufio.NewReader(c)
	if _, err := in.Peek(1); err == nil {
		f, err := os.CreateTemp("", "bundle")
		if err != nil {
			return err
		}
		defer os.Remove(f.Name()) //nolint:errcheck // a temporary file of a machine that goes
		_, err = io.Copy(f, in)
		if err := errors.Join(err, f.Close()); err != nil {
			return err
		}
		if err := s.git(ctx, nil, "fetch", "--quiet", "--no-tags", f.Name(), "HEAD"); err != nil {
			return err
		}
	}
	for _, args := range [][]string{
		{"update-ref", "--no-deref", "refs/heads/" + o.Branch, o.Commit}, {"symbolic-ref", "HEAD", "refs/heads/" + o.Branch}, {"reset", "--quiet"},
	} {
		if err := s.git(ctx, nil, args...); err != nil {
			return err
		}
	}
	return nil
}

func (s *Server) put(o Order, c io.Reader) error {
	root, err := os.OpenRoot(s.Dir)
	if err != nil {
		return err
	}
	defer root.Close() //nolint:errcheck // nothing is pending on it
	for _, name := range o.Remove {
		_ = root.Remove(name)
	}
	_, err = unpack(c, s.Dir, nil)
	return err
}

func (s *Server) run(ctx context.Context, o Order, c ssh.Channel) (int, error) {
	dir := s.Dir
	if o.Dir != "" {
		if !filepath.IsLocal(o.Dir) {
			return 0, errors.New("that directory is not in the repository")
		}
		dir = filepath.Join(dir, o.Dir)
	}
	cmd := exec.Command("bash", "-c", o.Shell) //nolint:gosec,noctx // what this machine is for; its end is below
	cmd.Dir, cmd.Stdout, cmd.Stderr = dir, c, c.Stderr()
	cmd.Env = append(os.Environ(), s.Env...)
	for k, v := range o.Env {
		cmd.Env = append(cmd.Env, k+"="+v)
	}
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	cmd.WaitDelay = 2 * time.Second // a server it left running keeps its output open
	if err := cmd.Start(); err != nil {
		return 0, err
	}
	ended := make(chan struct{})
	defer close(ended)
	go func() {
		select {
		case <-ended:
			return
		case <-ctx.Done():
		}
		_ = syscall.Kill(-cmd.Process.Pid, syscall.SIGTERM)
		select {
		case <-ended:
		case <-time.After(5 * time.Second):
			_ = syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
		}
	}()
	err := cmd.Wait()
	var exit *exec.ExitError
	switch {
	case errors.As(err, &exit):
		if status, ok := exit.Sys().(syscall.WaitStatus); ok && status.Signaled() {
			return 128 + int(status.Signal()), nil
		}
		return exit.ExitCode(), nil
	case errors.Is(err, exec.ErrWaitDelay):
		return 0, nil
	}
	return 0, err
}

func facts(ctx context.Context) Facts {
	f := Facts{System: "Linux", CPUs: runtime.NumCPU()}
	if runtime.GOOS == "darwin" {
		f.System = "macOS"
		out, _ := exec.CommandContext(ctx, "sysctl", "-n", "hw.memsize").Output()
		f.Memory, _ = strconv.ParseInt(strings.TrimSpace(string(out)), 10, 64)
		return f
	}
	data, _ := os.ReadFile("/proc/meminfo")
	for line := range strings.Lines(string(data)) {
		if rest, ok := strings.CutPrefix(line, "MemTotal:"); ok {
			kb, _ := strconv.ParseInt(strings.TrimSpace(strings.TrimSuffix(strings.TrimSpace(rest), "kB")), 10, 64)
			f.Memory = kb << 10
		}
	}
	return f
}

// listening are the TCP ports something on this computer listens on, for anyone or for itself.
func listening(ctx context.Context) []int {
	var out []int
	if runtime.GOOS == "darwin" {
		text, _ := exec.CommandContext(ctx, "lsof", "-nP", "-iTCP", "-sTCP:LISTEN", "-Fn").Output()
		for line := range strings.Lines(string(text)) {
			if i := strings.LastIndexByte(line, ':'); i > 0 && line[0] == 'n' {
				if p, err := strconv.Atoi(strings.TrimSpace(line[i+1:])); err == nil {
					out = append(out, p)
				}
			}
		}
	} else {
		for _, file := range []string{"/proc/net/tcp", "/proc/net/tcp6"} {
			data, _ := os.ReadFile(file) //nolint:gosec // one of the two above
			for line := range strings.Lines(string(data)) {
				f := strings.Fields(line)
				if len(f) < 4 || f[3] != "0A" {
					continue
				}
				_, port, _ := strings.Cut(f[1], ":")
				if p, err := strconv.ParseInt(port, 16, 32); err == nil {
					out = append(out, int(p))
				}
			}
		}
	}
	slices.Sort(out)
	return slices.Compact(out)
}
