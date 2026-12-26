package gateway

import (
	"context"
	"fmt"
	"io"
	"mime"
	"net/http"
	"path"
	"runtime"
	"strings"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/config"
)

// Pushes to the user's phone through ntfy (ARCHITECTURE.md § Pushes). A wake is never pushed:
// the Rex app on a computer reconnects after every sleep, so every such push would be about
// that computer.

// push is one ntfy message.
type push struct {
	title    string
	body     string
	priority int // 3 default, 4 high
	tags     []string
	sequence string
	click    string // what a tap on it opens
	actions  string // ntfy's Actions header: buttons, e.g. "view, Wake, https://…, clear=true"
}

// ntfyRequest builds the request that publishes p, or clears its sequence id when clear is set.
func ntfyRequest(ctx context.Context, n *config.Ntfy, p push, clear bool) (*http.Request, error) {
	base := strings.TrimRight(n.URL, "/") + "/" + n.Topic.Expose()
	var req *http.Request
	var err error
	if clear {
		req, err = http.NewRequestWithContext(ctx, http.MethodPut, base+"/"+p.sequence+"/clear", http.NoBody)
	} else {
		req, err = http.NewRequestWithContext(ctx, http.MethodPost, base, strings.NewReader(p.body))
	}
	if err != nil {
		return nil, err
	}
	if n.Token != nil {
		req.Header.Set("Authorization", "Bearer "+n.Token.Expose())
	}
	if clear {
		return req, nil
	}
	req.Header.Set("Title", mime.BEncoding.Encode("UTF-8", p.title)) // unchanged when ASCII
	req.Header.Set("Priority", fmt.Sprint(p.priority))
	if len(p.tags) > 0 {
		req.Header.Set("Tags", strings.Join(p.tags, ","))
	}
	if p.sequence != "" {
		req.Header.Set("X-Sequence-ID", p.sequence)
	}
	if p.click != "" {
		req.Header.Set("Click", p.click)
	}
	if p.actions != "" {
		req.Header.Set("Actions", p.actions)
	}
	return req, nil
}

// devrexOn says whether DevRex is set up here: its notifications take ntfy's place.
func (g *Gateway) devrexOn() bool { return g.devHost.Load() != nil && g.api != nil }

// pushesTo says whether there is a phone that hears of devbox.
func (g *Gateway) pushesTo(s *settings) bool { return s.ntfy != nil || g.devrexOn() }

// pushing is one message to send: a push, or the clear of its sequence id.
type pushing struct {
	push
	clear bool
}

// sendPush publishes p in the background. A push that fails is logged; nothing waits for it.
func (g *Gateway) sendPush(n *config.Ntfy, p push) {
	g.sendPushes(n, pushing{push: p})
}

// sendPushes sends the messages one after another, in that order, in the background. One that
// fails is logged and the next goes anyway. A push without a title or a text is refused: it would
// reach the phone as a blank notice; the log names the code that tried.
func (g *Gateway) sendPushes(n *config.Ntfy, messages ...pushing) {
	kept := messages[:0]
	for _, m := range messages {
		if !m.clear && (strings.TrimSpace(m.title) == "" || strings.TrimSpace(m.body) == "") {
			g.log.Warn("ntfy: refused a push without a title or a text", "title", m.title, "from", pushedFrom())
			continue
		}
		kept = append(kept, m)
	}
	messages = kept
	if len(messages) == 0 {
		return
	}
	if g.devrexOn() {
		// Whoever sends holds the gateway's lock, and a notification may wait for the database.
		for _, m := range messages {
			if !m.clear {
				g.operations.Go(func() {
					g.api.Notify(api.Notice{Kind: api.NoticeSystem, Title: m.title, Body: strings.TrimSuffix(m.body, "\nTap to stop."), Path: "/devbox", Tag: m.title})
				})
			}
		}
		return
	}
	g.operations.Add(1)
	go func() {
		defer g.operations.Done()
		for _, m := range messages {
			g.deliver(n, m.push, m.clear)
		}
	}()
}

// pushedFrom is the function, file and line that asked for a push: the first caller that is not
// sendPush or sendPushes.
func pushedFrom() string {
	pc := make([]uintptr, 8)
	frames := runtime.CallersFrames(pc[:runtime.Callers(2, pc)])
	for {
		frame, more := frames.Next()
		name := path.Base(frame.Function)
		if !strings.HasSuffix(name, ".sendPush") && !strings.HasSuffix(name, ".sendPushes") {
			return fmt.Sprintf("%s (%s:%d)", name, path.Base(frame.File), frame.Line)
		}
		if !more {
			return "unknown"
		}
	}
}

func (g *Gateway) deliver(n *config.Ntfy, p push, clear bool) {
	ctx, cancel := context.WithTimeout(context.Background(), g.t.PushTimeout)
	defer cancel()
	what := "push"
	if clear {
		what = "clear"
	}
	req, err := ntfyRequest(ctx, n, p, clear)
	if err == nil {
		var resp *http.Response
		if resp, err = g.pushes.Do(req); err == nil {
			_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 64<<10))
			_ = resp.Body.Close()
			if resp.StatusCode/100 != 2 {
				err = fmt.Errorf("ntfy answered %s", resp.Status)
			}
		}
	}
	if err != nil {
		g.log.Warn("ntfy: "+what+" failed", "title", p.title, "sequence", p.sequence, "error", redactTopic(err.Error(), n))
		return
	}
	g.log.Info("ntfy: "+what+" sent", "title", p.title, "sequence", p.sequence)
}

// redactTopic keeps the topic, which is the secret on a public server, out of the log.
func redactTopic(message string, n *config.Ntfy) string {
	if topic := n.Topic.Expose(); topic != "" {
		message = strings.ReplaceAll(message, topic, "***")
	}
	return message
}
