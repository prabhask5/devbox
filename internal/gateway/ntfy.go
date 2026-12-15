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
	"time"

	"github.com/prabhask5/devbox/internal/config"
)

// Pushes to the owner's phone through ntfy (ARCHITECTURE.md § Gateway). The Rex app cannot show the boot
// screen, so a wake it starts is announced: "Waking devbox / Ready in ~N s"; once Rex answers,
// ntfy's clear for it, then "devbox is ready", so that the owner who put the phone down knows.
// The ready push has a sequence id of its own: on ntfy for iOS a second message with the same
// id adds a notification instead of replacing the first, so the waking one is cleared instead.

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
// reach the phone as a blank notice (seen 2026-12-12); the log names the code that tried.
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

// announceWake is called when a client that cannot see the boot screen is waiting for the
// wake: the Rex app, whose first SSH channel runs a command without a terminal. It sends the
// wake's one notification, unless the settings say not to or it was sent already.
func (g *Gateway) announceWake(fromApp bool) {
	g.mu.Lock()
	defer g.mu.Unlock()
	s := g.settings()
	if s == nil || s.ntfy == nil {
		return
	}
	switch s.host.Ntfy.Wake {
	case config.NotifyOff:
		return
	case config.NotifyRex:
		if !fromApp {
			return
		}
	}
	if g.wakeDone == nil {
		return // no wake running or waiting
	}
	w := g.wake
	if w == nil || g.phase != PhaseWaking || w.done || w.err != "" || !w.known {
		// The wake waits for a stop or maintenance and has not begun, or Incus has not said yet
		// whether the VM is restored or booted, and so how long it takes.
		g.announceNext = true
		return
	}
	g.announceLocked(s, w)
}

// announceLocked sends the wake's notification. The caller holds mu.
func (g *Gateway) announceLocked(s *settings, w *wakeRun) {
	if s.ntfy == nil || w.announced || w.finished(StepRex) {
		return
	}
	w.announced = true
	left := time.Duration(0)
	for _, id := range phaseOrder {
		if id == StepCode || id == StepSync {
			break // the Rex app waits for Rex, not for code-server or the sync
		}
		if w.finished(id) {
			continue
		}
		expected := time.Duration(phaseEstimate(w.eta.Phases, id)) * time.Millisecond
		if timing := w.phases[id]; timing != nil {
			// One that takes longer than expected takes nothing from those after it.
			expected = max(0, expected-g.now().Sub(time.UnixMilli(int64(timing.Start))))
		}
		left += expected
	}
	seconds := max(1, int((left+time.Second/2)/time.Second))
	g.sendPush(s.ntfy, push{
		title: "Waking devbox", body: fmt.Sprintf("Ready in ~%d s", seconds),
		priority: 3, tags: []string{"hourglass"}, sequence: "devbox-wake-" + w.id,
	})
}

// phaseEstimate is the expected duration of one phase, in ms.
func phaseEstimate(p PhaseDurations, id WakePhaseID) int {
	switch id {
	case StepStart:
		return p.Start
	case StepRex:
		return p.Rex
	case StepCode:
		return p.Code
	case StepSync:
		return p.Sync
	}
	return 0
}

// wakeAnnounced takes back the wake's notification once Rex answers and says the devbox is
// ready, or says why when the wake failed before that. A failure after Rex answered is not
// the Rex app's: it works.
func (g *Gateway) wakeAnnounced(w *wakeRun, failure string) {
	g.mu.Lock()
	s, announced, cleared := g.settings(), w.announced, w.cleared
	took := g.now().Sub(w.requestedAt)
	if announced && failure == "" {
		w.cleared = true
	}
	g.mu.Unlock()
	if !announced || cleared || s == nil || s.ntfy == nil {
		return
	}
	sequence := "devbox-wake-" + w.id
	if failure == "" {
		seconds := max(1, int((took+time.Second/2)/time.Second))
		g.sendPushes(s.ntfy, pushing{push{sequence: sequence}, true}, pushing{push{
			title: "devbox is ready", body: fmt.Sprintf("Woke in %d s", seconds),
			priority: 3, tags: []string{"white_check_mark"}, sequence: "devbox-ready-" + w.id,
		}, false})
		return
	}
	g.sendPush(s.ntfy, push{
		title: "devbox didn't wake", body: failure, priority: 4, tags: []string{"warning"}, sequence: sequence,
	})
}
