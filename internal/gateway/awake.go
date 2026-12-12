package gateway

import (
	"context"
	"fmt"
	"html"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/httpx"
)

// The page that shows what keeps the VM awake and stops it, which the phone's alert opens:
// GET shows it, its buttons POST a form back. Behind the wake cookie; without one the boot
// screen asks for the password and comes back here. No script, like the pairing page.
const (
	awakePath      = "/__devbox/awake"
	awakeBodyLimit = 4 << 10
	// Every program gets five seconds to end and two more to be ended.
	awakeStopTimeout = time.Minute
)

// programID is what `devbox busy` names a program. It goes into a command line in the VM, so
// nothing else gets there.
var programID = regexp.MustCompile(`^[0-9]{1,10}-[0-9]{1,20}$`)

func (g *Gateway) serveAwake(w http.ResponseWriter, r *http.Request, s *settings) {
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Referrer-Policy", "same-origin") // see servePair
	w.Header().Set("X-Frame-Options", "DENY")
	if r.Method != http.MethodGet && r.Method != http.MethodPost {
		w.Header().Set("Allow", "GET, POST")
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	if !g.authed(r, s) {
		g.serveBoot(w, r, bootData{NeedsAuth: s != nil, Unconfigured: s == nil, Next: awakePath}, http.StatusUnauthorized)
		return
	}
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action 'self'; frame-ancestors 'none'")
	answer := func(code int, page string) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(code)
		_, _ = io.WriteString(w, page)
	}
	if r.Method == http.MethodGet {
		answer(http.StatusOK, g.awakeNow(r.Context(), s, ""))
		return
	}
	if !httpx.SameOrigin(r) {
		answer(http.StatusForbidden, awakeFrame("devbox", `<p class="error">This form was sent from another site.</p>`))
		return
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, awakeBodyLimit))
	if err != nil {
		answer(http.StatusRequestEntityTooLarge, awakeFrame("devbox", `<p class="error">The request is too large.</p>`))
		return
	}
	form, _ := url.ParseQuery(string(body))
	action, id := form.Get("action"), form.Get("id")
	if action != "leftovers" && !programID.MatchString(id) {
		answer(http.StatusBadRequest, g.awakeNow(r.Context(), s, "That program is not one devbox knows."))
		return
	}
	command := ""
	switch action {
	case "leftovers":
		command = "stop --leftovers"
	case "keep":
		command = "keep " + id
	case "unkeep":
		command = "keep " + id + " --undo"
	case "stop":
		if form.Get("sure") != "yes" {
			// An agent, and what runs beside one, is asked about first.
			if report, err := g.askVM(r.Context()); err != nil {
				answer(http.StatusBadGateway, g.awakeNow(r.Context(), s, ""))
				return
			} else if program := report.program(id); program != nil && (program.Agent || program.BesideAgent) {
				answer(http.StatusOK, awakeSure(*program))
				return
			}
		}
		command = "stop " + id
	default:
		answer(http.StatusBadRequest, g.awakeNow(r.Context(), s, "That is nothing this page does."))
		return
	}
	// A VM that slept meanwhile is not woken for it: nothing runs in it.
	if v := g.view.Load(); v.running && v.phase == PhaseIdle {
		// Not the request's context: a phone put away does not leave a program half stopped.
		ctx, cancel := context.WithTimeout(context.WithoutCancel(r.Context()), awakeStopTimeout)
		defer cancel()
		g.log.Info("awake: the owner asked", "command", command)
		if err := g.runInVM(ctx, vmAwake+command, nil); err != nil {
			g.log.Warn("awake: it did not work", "command", command, "error", err)
			answer(http.StatusBadGateway, g.awakeNow(r.Context(), s, "That did not work: "+err.Error()))
			return
		}
		g.checkBusy(ctx)
		g.requestPoll()
	}
	http.Redirect(w, r, awakePath, http.StatusSeeOther)
}

// program finds a program by its id.
func (r *BusyReport) program(id string) *Program {
	for i := range r.Programs {
		if r.Programs[i].ID == id {
			return &r.Programs[i]
		}
	}
	return nil
}

// awakeNow is the page as things are now. problem, when not empty, is what went wrong before it.
func (g *Gateway) awakeNow(ctx context.Context, s *settings, problem string) string {
	var b strings.Builder
	if problem != "" {
		b.WriteString(`<p class="error">` + html.EscapeString(problem) + `</p>`)
	}
	g.mu.Lock()
	vm, phase, lastStop, now := g.vm, g.phase, g.lastStop, g.now()
	g.mu.Unlock()
	if vm != VMRunning || phase != PhaseIdle {
		b.WriteString(awakeNotUp(vm, phase, lastStop, now))
		b.WriteString(g.awakeWhy())
		return awakeFrame("devbox is not up", b.String())
	}
	report, err := g.askVM(ctx)
	if err != nil {
		b.WriteString(`<p class="error">The VM does not say what runs, so it stays awake: ` + html.EscapeString(err.Error()) + `</p>` + awakeAgain)
		b.WriteString(g.awakeWhy())
		return awakeFrame("devbox is awake", b.String())
	}
	if !report.Busy {
		lead := "Nothing is running. "
		if len(report.Programs) > 0 {
			lead = "Nothing keeps devbox awake. "
		}
		b.WriteString(`<p>` + lead + html.EscapeString(g.sleepsIn(s)) + `</p>`)
		// Agents waiting for their owner run on and keep nothing awake.
		for _, program := range report.Programs {
			b.WriteString(program.card())
		}
		b.WriteString(awakeAgain + g.awakeWhy())
		return awakeFrame("devbox is idle", b.String())
	}
	if len(report.Programs) == 0 {
		// Only the load, or a devbox in the VM that is older than this gateway.
		var reasons []string
		for _, reason := range report.Reasons {
			reasons = append(reasons, html.EscapeString(reason.String()))
		}
		b.WriteString(`<p>Busy with ` + strings.Join(reasons, ", ") + `.</p>` + awakeAgain)
		b.WriteString(g.awakeWhy())
		return awakeFrame("devbox is awake", b.String())
	}
	leftovers := 0
	terminal := "\x00"
	for _, program := range report.Programs {
		if !program.Agent && !program.BesideAgent {
			leftovers++
		}
		if program.Terminal != terminal {
			terminal = program.Terminal
			title := "Elsewhere"
			if terminal != "" {
				title = "Terminal " + strings.TrimPrefix(terminal, "pts/")
			}
			b.WriteString(`<h2>` + html.EscapeString(title) + `</h2>`)
		}
		b.WriteString(program.card())
	}
	if leftovers > 0 {
		b.WriteString(`<form method="post"><input type="hidden" name="action" value="leftovers"><button class="all">Stop everything except agents</button></form>` +
			`<p class="dim">What runs in a terminal with an agent is left alone too.</p>`)
	}
	b.WriteString(`<p class="dim">devbox sleeps ` + html.EscapeString(waited(s.idle)) + ` after the last of these ends.</p>` + awakeAgain)
	b.WriteString(g.awakeWhy())
	keeping := 0
	for _, program := range report.Programs {
		if program.keepsAwake() {
			keeping++
		}
	}
	title := "1 program keeps devbox awake"
	if keeping != 1 {
		title = fmt.Sprintf("%d programs keep devbox awake", keeping)
	}
	return awakeFrame(title, b.String())
}

const awakeAgain = `<p><a href="` + awakePath + `">Look again</a></p>`

// awakeNotUp says why there is nothing to show.
func awakeNotUp(vm VMState, phase Phase, lastStop *LastStop, now time.Time) string {
	switch {
	case phase == PhaseWaking:
		return `<p>devbox is waking up.</p>` + awakeAgain
	case phase != PhaseIdle:
		return `<p>Nothing is running, and devbox is going to sleep.</p>` + awakeAgain
	case vm == VMStopped && lastStop != nil:
		since := int64(now.Sub(time.UnixMilli(int64(lastStop.At))).Seconds())
		return `<p>devbox fell asleep ` + html.EscapeString(ago(max(0, since))) + ` ago (` + html.EscapeString(lastStop.Reason) + `).</p>`
	case vm == VMStopped:
		return `<p>devbox is asleep.</p>`
	}
	return `<p class="error">The VM is not running as it should.</p>` + awakeAgain
}

// sleepsIn says when an idle VM sleeps.
func (g *Gateway) sleepsIn(s *settings) string {
	if s.host.Sleep.Mode == "off" {
		return "Sleeping is turned off."
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	now := g.now()
	idle := min(g.vmBusy.idleFor(now), now.Sub(time.UnixMilli(g.lastActivity.Load())))
	left := max(s.idle-idle, s.minUp-now.Sub(g.upSince))
	if left <= 0 {
		return "devbox sleeps any moment now."
	}
	return "devbox sleeps in " + ago(int64(left.Round(time.Second).Seconds())) + " if it stays that way."
}

// card is one program on the page.
func (p Program) card() string {
	button := func(action, class, label string) string {
		return `<form method="post"><input type="hidden" name="action" value="` + action + `"><input type="hidden" name="id" value="` + html.EscapeString(p.ID) + `"><button class="` + class + `">` + label + `</button></form>`
	}
	facts := []string{ago(p.AgeSecs), memory(p.RSSKB)}
	if p.Dir != "" {
		facts = append([]string{p.Dir}, facts...)
	}
	note := ""
	switch {
	case p.Agent && p.State == "waiting":
		note = "Agent waiting for you for " + ago(max(0, ptrOr(p.QuietSecs)))
		if p.keepsAwake() {
			note += "; what it started keeps devbox awake: " + strings.Join(p.Started, ", ")
		} else {
			note += "; it does not keep devbox awake"
		}
	case p.Agent && p.State == "working" && p.Doing != "":
		note = "Agent at work: running " + p.Doing
	case p.Agent && p.QuietSecs != nil && *p.QuietSecs >= 60 && p.State == "":
		note = "Agent, quiet for " + ago(*p.QuietSecs)
	case p.Agent:
		note = "Agent at work"
	case p.BesideAgent:
		note = "An agent in this terminal may be using it"
	}
	if p.Kept {
		note = strings.TrimPrefix(note+". No alerts about it", ". ")
	}
	if note != "" {
		note = `<p class="note">` + html.EscapeString(note) + `</p>`
	}
	keep := button("keep", "quiet", "Keep")
	if p.Kept {
		keep = button("unkeep", "quiet", "Alert me again")
	}
	return `<section><h3>` + html.EscapeString(p.Name) + `</h3><p class="dim">` + html.EscapeString(strings.Join(facts, " · ")) + `</p>` + note +
		`<div class="row">` + button("stop", "stop", "Stop") + keep + `</div></section>`
}

// awakeSure asks before an agent, or what runs beside one, is stopped.
func awakeSure(p Program) string {
	why := "It is an agent: what it is doing ends with it."
	if !p.Agent {
		why = "An agent in the same terminal may be using it."
	}
	return awakeFrame("Stop "+p.Name+"?", `<p>`+html.EscapeString(why)+`</p><form method="post"><input type="hidden" name="action" value="stop"><input type="hidden" name="sure" value="yes"><input type="hidden" name="id" value="`+html.EscapeString(p.ID)+
		`"><button class="stop">Stop it</button></form><p><a href="`+awakePath+`">Leave it running</a></p>`)
}

func ptrOr(n *int64) int64 {
	if n == nil {
		return 0
	}
	return *n
}

// awakeWhy is what last restarted the countdown and what the gateway decided in the last day.
func (g *Gateway) awakeWhy() string {
	g.mu.Lock()
	cause, decisions := g.lastCause(), g.recentDecisions()
	g.mu.Unlock()
	var b strings.Builder
	if cause != nil {
		b.WriteString(`<p class="dim">The countdown restarted at ` + time.UnixMilli(int64(cause.At)).UTC().Format("15:04") + ` UTC: ` + html.EscapeString(cause.Detail) + `.</p>`)
	}
	if len(decisions) > 0 {
		b.WriteString(`<details><summary>Sleep and waking, the last 24 hours (UTC)</summary><ol class="dim">`)
		for i := len(decisions) - 1; i >= 0; i-- {
			d := decisions[i]
			b.WriteString(`<li>` + time.UnixMilli(int64(d.At)).UTC().Format("15:04") + ` ` + html.EscapeString(d.Text) + `</li>`)
		}
		b.WriteString(`</ol></details>`)
	}
	return b.String()
}

func memory(kb int64) string {
	if mb := kb / 1024; mb < 1024 {
		return fmt.Sprintf("%d MB", mb)
	}
	return fmt.Sprintf("%.1f GB", float64(kb)/1024/1024)
}

// awakeFrame is the page around body, in the colours of the boot screen and the pairing page.
func awakeFrame(title, body string) string {
	return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>` + html.EscapeString(title) + `</title>` + favicon + `<style>` +
		`body{font:16px/1.5 -apple-system,system-ui,sans-serif;margin:0;padding:24px;background:#0b0d10;color:#e6e8eb}main{max-width:32rem;margin:0 auto}` +
		`h1{font-size:1.25rem;margin:0 0 12px}h2{font-size:.875rem;font-weight:600;color:#9aa1a9;margin:24px 0 8px}h3{font:600 1rem ui-monospace,monospace;margin:0;overflow-wrap:anywhere}` +
		`section{padding:14px 16px;margin:0 0 10px;border:1px solid #2a2f36;border-radius:12px;background:#14171b}section p{margin:4px 0 0;overflow-wrap:anywhere}` +
		`.dim{color:#9aa1a9;font-size:.875rem}.note{color:#7cc4ff;font-size:.875rem}.error{color:#ff8a80}a{color:#7cc4ff}` +
		`.row{display:flex;gap:10px;margin-top:12px}.row form{flex:1}button{box-sizing:border-box;width:100%;min-height:44px;font:inherit;padding:8px 16px;border:0;border-radius:8px;background:#e6e8eb;color:#0b0d10}` +
		`button.quiet{background:#2a2f36;color:inherit}button.all{margin-top:14px}` +
		`</style></head><body><main><h1>` + html.EscapeString(title) + `</h1>` + body + `</main></body></html>` + "\n"
}
