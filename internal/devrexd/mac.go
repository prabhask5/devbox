package devrexd

import (
	"cmp"
	"context"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
)

// macPort is where the bridge of the user's Mac leaves it (vm/mac/bridge): on devbox's own
// localhost, which a session, with one of its own, does not see.
const macPort = "2299"

// macLine is a session's way to the user's Mac: what `devrexd mac` says goes to the Mac's SSH server.
func (d *Daemon) macLine(w http.ResponseWriter, r *http.Request) error {
	port := cmp.Or(d.o.Mac, macPort)
	mac, err := (&net.Dialer{Timeout: 5 * time.Second}).DialContext(r.Context(), "tcp", "127.0.0.1:"+port)
	if err != nil {
		return problem{http.StatusConflict, devapi.CodeRefused, "No Mac is connected."} //nolint:nilerr // that is what it means
	}
	c, err := websocket.Accept(w, r, &websocket.AcceptOptions{CompressionMode: websocket.CompressionDisabled})
	if err != nil {
		_ = mac.Close()
		return nil //nolint:nilerr // it has answered
	}
	c.SetReadLimit(-1)
	line := websocket.NetConn(d.ctx, c, websocket.MessageBinary) //nolint:contextcheck // for as long as either end is there
	go func() {
		_, _ = io.Copy(mac, line)
		_ = mac.Close()
	}()
	_, _ = io.Copy(line, mac)
	_ = line.Close()
	return nil
}

// macCLI is `devrexd mac`, the ProxyCommand of the `mac` command in a session.
func macCLI() int {
	runtime := cmp.Or(os.Getenv("XDG_RUNTIME_DIR"), fmt.Sprintf("/run/user/%d", os.Getuid()))
	ctx := context.Background()
	c, _, err := websocket.Dial(ctx, "ws://devrexd/mac", &websocket.DialOptions{HTTPClient: client(socketOf(runtime), 0), CompressionMode: websocket.CompressionDisabled}) //nolint:bodyclose // the library's
	if err != nil {
		return 1
	}
	c.SetReadLimit(-1)
	line := websocket.NetConn(ctx, c, websocket.MessageBinary)
	go func() {
		_, _ = io.Copy(line, os.Stdin)
		// ssh is done with it: nothing more comes either way.
		_ = line.Close()
	}()
	_, _ = io.Copy(os.Stdout, line)
	return 0
}
