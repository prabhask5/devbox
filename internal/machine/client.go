package machine

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"golang.org/x/crypto/ssh"
)

// Client is devbox's side of a machine.
type Client struct {
	ssh *ssh.Client

	mu   sync.Mutex // one at a time brings the files into step
	sent map[string]Stamp
}

// Connect speaks to the machine at the other end of conn.
func Connect(conn net.Conn) (*Client, error) {
	// Its key is made for this connection, which the machine itself opened and proved who it is on.
	config := &ssh.ClientConfig{User: "devbox", HostKeyCallback: ssh.InsecureIgnoreHostKey(), Timeout: 20 * time.Second} //nolint:gosec // see above
	c, channels, requests, err := ssh.NewClientConn(conn, "machine", config)
	if err != nil {
		return nil, err
	}
	return &Client{ssh: ssh.NewClient(c, channels, requests), sent: map[string]Stamp{}}, nil
}

// Wait returns when the connection has ended.
func (c *Client) Wait() error { return c.ssh.Wait() }

// Bye lets the machine go.
func (c *Client) Bye() {
	_, _, _ = c.ssh.SendRequest("bye", true, nil)
	_ = c.ssh.Close()
}

// Alive asks for a sign of life.
func (c *Client) Alive() bool {
	_, _, err := c.ssh.SendRequest("keepalive@devbox", true, nil)
	return err == nil
}

// Dial reaches a port of the machine's own localhost.
func (c *Client) Dial(port int) (net.Conn, error) {
	return c.ssh.Dial("tcp", net.JoinHostPort("localhost", strconv.Itoa(port)))
}

// order does one thing there and returns how it ended.
func (c *Client) order(ctx context.Context, o Order, in io.Reader, out, bad io.Writer) (int, error) {
	line, err := json.Marshal(o)
	if err != nil {
		return 0, err
	}
	s, err := c.ssh.NewSession()
	if err != nil {
		return 0, err
	}
	defer s.Close() //nolint:errcheck // over either way
	stop := context.AfterFunc(ctx, func() { _ = s.Close() })
	defer stop()
	s.Stdin, s.Stdout, s.Stderr = in, out, bad
	err = s.Run(string(line))
	if ctx.Err() != nil {
		return 0, ctx.Err()
	}
	var exit *ssh.ExitError
	if errors.As(err, &exit) {
		return exit.ExitStatus(), nil
	}
	return 0, err
}

// ask is an order whose answer is JSON, or nothing.
func (c *Client) ask(ctx context.Context, o Order, in io.Reader, into any) error {
	var out, bad bytes.Buffer
	code, err := c.order(ctx, o, in, &out, &bad)
	if err != nil {
		return err
	}
	if code != 0 {
		return fmt.Errorf("the machine: %s", strings.TrimSpace(bad.String()))
	}
	if into == nil {
		return nil
	}
	return json.Unmarshal(out.Bytes(), into)
}

// Facts are what it is.
func (c *Client) Facts(ctx context.Context) (f Facts, err error) {
	return f, c.ask(ctx, Order{Do: "facts"}, nil, &f)
}

// Ports are the ones the session's programs listen on there.
func (c *Client) Ports(ctx context.Context) (ports []int, err error) {
	return ports, c.ask(ctx, Order{Do: "ports"}, nil, &ports)
}

// Send brings the machine's copy of a repository to where dir is: its commit, and every file git has
// or would add, as it is now. After the first time only what changed goes over.
func (c *Client) Send(ctx context.Context, dir string) error {
	c.mu.Lock()
	defer c.mu.Unlock()
	if err := c.commit(ctx, dir); err != nil {
		return err
	}
	now, err := Files(ctx, dir)
	if err != nil {
		return err
	}
	var names, gone []string
	for name, stamp := range now {
		if c.sent[name] != stamp {
			names = append(names, name)
		}
	}
	if len(c.sent) == 0 {
		// The first time: what the machine checked out and is not here any more goes.
		there := map[string]Stamp{}
		if err := c.ask(ctx, Order{Do: "list"}, nil, &there); err != nil {
			return err
		}
		c.sent = there
	}
	for name := range c.sent {
		if _, is := now[name]; !is {
			gone = append(gone, name)
		}
	}
	slices.Sort(names)
	if len(names)+len(gone) > 0 {
		r, w := io.Pipe()
		go func() { _ = w.CloseWithError(pack(w, dir, names)) }()
		err := c.ask(ctx, Order{Do: "put", Remove: gone}, r, nil)
		_ = r.Close()
		if err != nil {
			return err
		}
	}
	c.sent = now
	return nil
}

func (c *Client) commit(ctx context.Context, dir string) error {
	git := func(args ...string) (string, error) {
		cmd := exec.CommandContext(ctx, "git", args...) //nolint:gosec // git, with each argument by itself
		cmd.Dir = dir
		out, err := cmd.Output()
		return strings.TrimSpace(string(out)), err
	}
	head, err := git("rev-parse", "HEAD")
	if err != nil {
		return errors.New("the repository has no commit yet")
	}
	branch, err := git("symbolic-ref", "--short", "HEAD")
	if err != nil {
		branch = "detached"
	}
	var has bool
	if err := c.ask(ctx, Order{Do: "has", Commit: head}, nil, &has); err != nil {
		return err
	}
	o := Order{Do: "commit", Commit: head, Branch: branch}
	if has {
		return c.ask(ctx, o, strings.NewReader(""), nil)
	}
	cmd := exec.CommandContext(ctx, "git", "bundle", "create", "--quiet", "-", "HEAD", "--not", "--remotes=origin")
	cmd.Dir = dir
	out, err := cmd.StdoutPipe()
	if err != nil {
		return err
	}
	if err := cmd.Start(); err != nil {
		return err
	}
	return errors.Join(c.ask(ctx, o, out, nil), cmd.Wait())
}

// Run runs a command there, in the same directory of the repository.
func (c *Client) Run(ctx context.Context, dir, shell string, env map[string]string, out, bad io.Writer) (int, error) {
	return c.order(ctx, Order{Do: "run", Dir: dir, Shell: shell, Env: env}, nil, out, bad)
}

// Fetch brings back what a command changed or made there, of what git has or would add. A file that
// changed here as well meanwhile stays as it is here, and is named in kept.
func (c *Client) Fetch(ctx context.Context, dir string) (came, kept []string, err error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	there := map[string]Stamp{}
	if err := c.ask(ctx, Order{Do: "list"}, nil, &there); err != nil {
		return nil, nil, err
	}
	same := func(name string) bool {
		path := filepath.Join(dir, name)
		info, err := os.Lstat(path)
		was, had := c.sent[name]
		return err != nil && !had || err == nil && had && stampOf(path, info) == was
	}
	var names []string
	for name, stamp := range there {
		if was, had := c.sent[name]; had && was == stamp {
			continue
		}
		if same(name) {
			names = append(names, name)
		} else {
			kept = append(kept, name)
		}
	}
	slices.Sort(names)
	slices.Sort(kept)
	if len(names) > 0 {
		r, w := io.Pipe()
		var code int
		go func() {
			var bad bytes.Buffer
			var err error
			code, err = c.order(ctx, Order{Do: "get", Names: names}, nil, w, &bad)
			if err == nil && code != 0 {
				err = errors.New(strings.TrimSpace(bad.String()))
			}
			_ = w.CloseWithError(err)
		}()
		came, err = unpack(r, dir, same)
		_, _ = io.Copy(io.Discard, r)
		_ = r.Close()
		if err != nil {
			return came, kept, err
		}
	}
	for _, name := range came {
		path := filepath.Join(dir, name)
		if info, err := os.Lstat(path); err == nil {
			c.sent[name] = stampOf(path, info)
		}
	}
	for name := range c.sent {
		if _, is := there[name]; !is && same(name) {
			if os.Remove(filepath.Join(dir, name)) == nil {
				came = append(came, name)
			}
			delete(c.sent, name)
		}
	}
	return came, kept, nil
}
