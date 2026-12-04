package gateway

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"net"
	"sync/atomic"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/sys"
)

// FuzzSSHBeforeLogin gives the SSH server whatever a stranger on the internet might send before
// logging in (ARCHITECTURE.md § The gateway's SSH server): it must neither crash, hang nor let anything in.
// `scripts/fuzz.sh` runs it for longer, nightly.
func FuzzSSHBeforeLogin(f *testing.F) {
	dir := f.TempDir()
	timings := DefaultTimings()
	timings.SSHHandshake, timings.SSHAuthIdle = 200*time.Millisecond, 200*time.Millisecond
	g := New(Options{
		ConfigDir: dir, StateDir: dir, Version: "fuzz", FS: sys.OS(), Clock: sys.SystemClock(),
		Timings: timings, Log: slog.New(slog.DiscardHandler),
	})
	server, err := newSSHServer(g)
	if err != nil {
		f.Fatal(err)
	}
	g.sshd.Store(server)

	f.Add([]byte("SSH-2.0-OpenSSH_9.9\r\n"))
	f.Add([]byte("GET / HTTP/1.1\r\nHost: devbox.example.com\r\n\r\n"))
	f.Add([]byte("SSH-2.0-x\r\n\x00\x00\x00\x0c\x0a\x14" + string(make([]byte, 16))))
	f.Add([]byte("SSH-1.99-old\r\n"))
	f.Add([]byte{})

	var n atomic.Int64
	f.Fuzz(func(t *testing.T, input []byte) {
		client, conn := net.Pipe()
		done := make(chan struct{})
		go func() {
			defer close(done)
			// Every input from an address of its own: the limits per address are tested
			// elsewhere, and would turn most inputs away here.
			server.serve(context.Background(), conn, fmt.Sprintf("fuzz-%d", n.Add(1)))
		}()
		_ = client.SetDeadline(time.Now().Add(2 * time.Second))
		go func() { _, _ = io.Copy(io.Discard, client) }()
		_, _ = client.Write(input)
		_ = client.Close() // and nothing more: the server must end it (the deadlines have their own tests)
		select {
		case <-done:
		case <-time.After(2 * time.Second):
			t.Fatalf("the connection was kept past its deadlines, after %q", input)
		}
		server.mu.Lock()
		sessions := len(server.sessions)
		server.mu.Unlock()
		if sessions != 0 {
			t.Fatalf("%q logged in", input)
		}
	})
}
