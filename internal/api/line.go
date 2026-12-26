package api

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"strconv"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
)

// What a WebSocket is closed with when its device was removed: the app signs out.
const closeRemoved = websocket.StatusCode(4001)

// accept takes a WebSocket from a page of DevRex or of its editor.
func (a *API) accept(w http.ResponseWriter, r *http.Request) (*websocket.Conn, error) {
	p, _, _ := a.Place(httpx.RequestHost(r))
	from := []string{p.Host}
	if p.Code != "" {
		from = append(from, p.Code)
	}
	return websocket.Accept(w, r, &websocket.AcceptOptions{OriginPatterns: from, CompressionMode: websocket.CompressionDisabled})
}

// end closes a WebSocket for what ended it.
func end(ctx context.Context, c *websocket.Conn) {
	switch cause := context.Cause(ctx); {
	case errors.Is(cause, errRemoved):
		_ = c.Close(closeRemoved, "removed")
	case cause != nil:
		_ = c.Close(websocket.StatusGoingAway, "")
	default:
		_ = c.Close(websocket.StatusNormalClosure, "")
	}
}

// serveLive is the one line every page follows. It says "ready" with the last number once what
// was missed is out and the sources that are there are connected, "reset" when the client was
// away for too long, and "beat" every 15 seconds. It never wakes devbox, and holding it open
// never keeps devbox awake.
func (a *API) serveLive(w http.ResponseWriter, r *http.Request, v *visitor) {
	after, _ := strconv.ParseInt(r.URL.Query().Get("after"), 10, 64)
	c, err := a.accept(w, r)
	if err != nil {
		return
	}
	defer c.CloseNow() //nolint:errcheck // closed below when it can be
	ctx, let := a.hold(r.Context(), v.device)
	defer let()
	// The client says only what is open on its screen. A read that is cancelled ends the line
	// without a word, so it has a context of its own.
	left, over := context.WithCancel(context.WithoutCancel(ctx))
	go func() {
		defer over()
		a.follow(left, c)
	}()

	send := func(e devapi.Event) error {
		data, err := json.Marshal(e)
		if err != nil {
			return err
		}
		// Not cut by what ends the line, which says so itself.
		wctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), writeWait)
		defer cancel()
		return c.Write(wctx, websocket.MessageText, data)
	}
	line, last, known := a.hub.Follow(after)
	defer line.Close()
	if after != 0 && !known && send(devapi.Event{N: last, Kind: "reset"}) != nil {
		return
	}
	a.box.connected(ctx)
	said := last
	for more := true; more; {
		select {
		case e, ok := <-line.C:
			if !ok || send(e) != nil {
				return
			}
			said = e.N
		default:
			more = false
		}
	}
	if send(devapi.Event{N: max(said, last), Kind: "ready"}) != nil {
		return
	}
	beat := time.NewTicker(a.o.Timings.Beat)
	defer beat.Stop()
	for {
		select {
		case e, ok := <-line.C:
			if !ok {
				_ = c.Close(websocket.StatusPolicyViolation, "too slow")
				return
			}
			if send(e) != nil {
				return
			}
			said = e.N
		case <-beat.C:
			if send(devapi.Event{N: max(said, last), Kind: "beat"}) != nil {
				return
			}
		case <-left.Done():
			return
		case <-ctx.Done():
			end(ctx, c)
			return
		}
	}
}

// follow hears what is open on a page's screen: a path while somebody looks at it, "" while it is in
// the background. No notification is sent about that.
func (a *API) follow(ctx context.Context, c *websocket.Conn) {
	c.SetReadLimit(4 << 10)
	defer func() {
		a.mu.Lock()
		delete(a.looks, c)
		a.mu.Unlock()
	}()
	for {
		_, data, err := c.Read(ctx)
		if err != nil {
			return
		}
		var m struct {
			Look *string `json:"look"`
		}
		if json.Unmarshal(data, &m) == nil && m.Look != nil {
			a.mu.Lock()
			a.looks[c] = *m.Look
			a.mu.Unlock()
		}
	}
}

// shown says whether a page that shows path is in front of somebody. Home shows every question.
func (a *API) shown(n Notice) bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	for _, look := range a.looks {
		if look != "" && (look == n.Path || look == "/" && n.Kind == NoticeNeeds) {
			return true
		}
	}
	return false
}
