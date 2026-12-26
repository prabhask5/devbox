package api

import (
	"bufio"
	"bytes"
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Pull requests and runs are the standards dashboard's. The gateway is one app of it, whatever
// number of phones there are: it pairs once, holds the key, passes on what the dashboard answers
// with its tags as they are, and follows its one stream of names. None of it needs devbox awake.

// The codes the pages about GitHub act on.
const (
	codeNotConnected = "not-connected" // there is no dashboard yet
	codeNotDashboard = "not-dashboard" // what answers at the address is something else
	codeSlow         = "slow"
)

const (
	pairFor     = 10 * time.Minute
	relayWait   = 20 * time.Second
	streamQuiet = 45 * time.Second // without a word: the line is dead
	relayMax    = 32 << 20
	outageAfter = 15 * time.Minute
)

type dashboard struct {
	a *API

	mu      sync.Mutex
	address string // https://ci.example.com; "" when none is connected
	token   string
	refused bool // the dashboard does not know the token any more
	lost    time.Time
	why     string
	pairing *pairing
	changed chan struct{} // closed when the address changed
}

// pairing is one that was begun: the six signs are shown before it is.
type pairing struct {
	secret, address, state string
	until                  time.Time
	stop                   context.CancelFunc
}

// Challenge is what a pairing shows of its secret.
func Challenge(secret string) string {
	sum := sha256.Sum256([]byte(secret))
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

func newDashboard(ctx context.Context, a *API) (*dashboard, error) {
	d := &dashboard{a: a, changed: make(chan struct{})}
	err := a.db.QueryRowContext(ctx, `SELECT address, token FROM dashboard`).Scan(&d.address, &d.token)
	if errors.Is(err, sql.ErrNoRows) {
		err = nil
	}
	return d, err
}

func (d *dashboard) now() (address, token string) {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.address, d.token
}

// become is another dashboard, or none.
func (d *dashboard) become(ctx context.Context, address, token string) error {
	if _, err := d.a.db.ExecContext(ctx, `DELETE FROM dashboard`); err != nil {
		return err
	}
	if address != "" {
		if _, err := d.a.db.ExecContext(ctx, `INSERT INTO dashboard (address, token, notice) VALUES (?, ?, -1)`, address, token); err != nil {
			return err
		}
	}
	d.mu.Lock()
	d.address, d.token, d.refused, d.lost, d.why = address, token, false, time.Time{}, ""
	close(d.changed)
	d.changed = make(chan struct{})
	d.mu.Unlock()
	d.a.Say("settings", nil)
	d.a.Say("pull", nil)
	d.a.Say("run", nil)
	return nil
}

func (d *dashboard) get(w http.ResponseWriter, _ *http.Request, _ *visitor) {
	address, _ := d.now()
	if address == "" {
		devapi.Write(w, http.StatusOK, struct{}{})
		return
	}
	devapi.Write(w, http.StatusOK, map[string]string{"address": strings.TrimPrefix(address, "https://")})
}

// drop ends the pairing at both ends.
func (d *dashboard) drop(w http.ResponseWriter, r *http.Request, _ *visitor) {
	if address, token := d.now(); address != "" {
		ctx, done := context.WithTimeout(r.Context(), 5*time.Second)
		defer done()
		if req, err := http.NewRequestWithContext(ctx, http.MethodDelete, address+devapi.Version+"/device", http.NoBody); err == nil {
			req.Header.Set("Authorization", "Bearer "+token)
			if resp, err := d.a.web.Do(req); err == nil {
				_ = resp.Body.Close()
			}
		}
	}
	if err := d.become(r.Context(), "", ""); err != nil {
		d.a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

// getPair is a pairing as it stands. Asked before there is one, it makes the secret whose signs
// the page shows beside the address.
func (d *dashboard) getPair(w http.ResponseWriter, _ *http.Request, _ *visitor) {
	d.mu.Lock()
	defer d.mu.Unlock()
	if p := d.pairing; p == nil || p.address == "" && d.a.now().After(p.until) {
		d.pairing = &pairing{secret: token(), state: "waits", until: d.a.now().Add(pairFor)}
	}
	p := d.pairing
	address := p.address
	if address == "" {
		address = d.address
	}
	devapi.Write(w, http.StatusOK, map[string]string{
		"address": strings.TrimPrefix(address, "https://"), "open": "", "signs": Challenge(p.secret)[:6], "state": p.state,
	})
}

// dashboardAt is the address somebody typed, as this server uses it.
func dashboardAt(typed string) (string, error) {
	typed = strings.TrimSpace(typed)
	if !strings.Contains(typed, "://") {
		typed = "https://" + typed
	}
	u, err := url.Parse(typed)
	if err != nil || u.Scheme != "https" || u.Hostname() == "" || u.User != nil {
		return "", &devapi.Problem{Code: devapi.CodeWrong, Text: "That is not an address. It looks like ci.example.com."}
	}
	return "https://" + u.Host, nil
}

// beginPair opens the dashboard's own page, where its owner says yes.
func (d *dashboard) beginPair(w http.ResponseWriter, r *http.Request, _ *visitor) {
	body, ok := read[struct {
		Address string `json:"address"`
	}](w, r)
	if !ok {
		return
	}
	address, err := dashboardAt(body.Address)
	if err != nil {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, err.Error())
		return
	}
	if err := d.instance(r.Context(), address); err != nil {
		devapi.Refuse(w, http.StatusConflict, codeNotDashboard, err.Error())
		return
	}
	d.mu.Lock()
	p := d.pairing
	if p == nil || p.address != "" || d.a.now().After(p.until) {
		if p != nil && p.stop != nil {
			p.stop()
		}
		p = &pairing{secret: token(), state: "waits"}
	}
	p.address, p.until = address, d.a.now().Add(pairFor)
	ctx, stop := context.WithTimeout(d.a.closing, pairFor)
	p.stop = stop
	d.pairing = p
	d.mu.Unlock()
	go d.waitForYes(ctx, p)
	q := url.Values{"name": {"DevRex"}, "challenge": {Challenge(p.secret)}}
	devapi.Write(w, http.StatusOK, map[string]string{"url": address + "/pair?" + q.Encode()})
}

// instance checks that a dashboard is there, and that nothing in front covers its API.
func (d *dashboard) instance(ctx context.Context, address string) error {
	host := strings.TrimPrefix(address, "https://")
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, address+devapi.Version+"/instance", http.NoBody)
	if err != nil {
		return err
	}
	client := *d.a.web
	client.CheckRedirect = func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }
	resp, err := client.Do(req)
	if err != nil {
		return &devapi.Problem{Code: codeNotDashboard, Text: "Nothing answers at " + host + "."}
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	var is struct {
		Name string `json:"name"`
	}
	data, _ := io.ReadAll(io.LimitReader(resp.Body, 64<<10))
	if resp.StatusCode != http.StatusOK || json.Unmarshal(data, &is) != nil || is.Name != "standards-dashboard" {
		return &devapi.Problem{Code: codeNotDashboard, Text: host + " answered with something else. A sign-in in front of it may be covering its API."}
	}
	return nil
}

func (d *dashboard) waitForYes(ctx context.Context, p *pairing) {
	defer p.stop()
	set := func(state string) {
		d.mu.Lock()
		p.state = state
		d.mu.Unlock()
	}
	for {
		var got struct {
			Token string `json:"token"`
			Code  string `json:"code"`
		}
		status, err := d.post(ctx, p.address+devapi.Version+"/pair", map[string]string{"verifier": p.secret}, &got)
		switch {
		case ctx.Err() != nil:
			set("no")
			return
		case err == nil && status == http.StatusOK && got.Token != "":
			if err := d.become(context.WithoutCancel(ctx), p.address, got.Token); err != nil {
				d.a.log.Error("the dashboard's key was not kept", "error", err)
				set("no")
				return
			}
			d.a.log.Info("the standards dashboard let this server in", "address", p.address)
			set("in")
			return
		case err == nil && got.Code != "not_yet" && got.Code != "wait" && status/100 == 4:
			set("no")
			return
		}
		select {
		case <-ctx.Done():
		case <-time.After(d.a.o.Timings.Push):
		}
	}
}

func (d *dashboard) post(ctx context.Context, to string, v, into any) (int, error) {
	data, err := json.Marshal(v)
	if err != nil {
		return 0, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, to, bytes.NewReader(data))
	if err != nil {
		return 0, err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := d.a.web.Do(req)
	if err != nil {
		return 0, err
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	data, err = io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return 0, err
	}
	_ = json.Unmarshal(data, into)
	return resp.StatusCode, nil
}

// relay passes a request on, and the answer back with its tag. What the dashboard refuses comes
// in the words this API uses.
func (d *dashboard) relay(w http.ResponseWriter, r *http.Request, _ *visitor) {
	address, token := d.now()
	d.mu.Lock()
	refused := d.refused
	d.mu.Unlock()
	switch {
	case address == "":
		devapi.Refuse(w, http.StatusConflict, codeNotConnected, "The standards dashboard is not connected yet.")
		return
	case refused:
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "The dashboard does not let this server in any more. Connect it again.")
		return
	}
	path := strings.TrimPrefix(r.URL.EscapedPath(), devapi.Version+"/")
	if path == "waits" {
		path = "home"
	}
	ctx, done := context.WithTimeout(r.Context(), relayWait)
	defer done()
	to := address + devapi.Version + "/" + path
	if r.URL.RawQuery != "" {
		to += "?" + r.URL.RawQuery
	}
	req, err := http.NewRequestWithContext(ctx, r.Method, to, http.MaxBytesReader(w, r.Body, bodyLimit))
	if err != nil {
		d.a.failed(w, r, err)
		return
	}
	req.Header.Set("Authorization", "Bearer "+token)
	for _, name := range []string{"Content-Type", "If-None-Match", "Accept"} {
		if v := r.Header.Get(name); v != "" {
			req.Header.Set(name, v)
		}
	}
	resp, err := d.a.web.Do(req)
	if err != nil {
		if r.Context().Err() != nil {
			return
		}
		if errors.Is(ctx.Err(), context.DeadlineExceeded) {
			devapi.Refuse(w, http.StatusGatewayTimeout, codeSlow, "The dashboard took too long.")
			return
		}
		devapi.Refuse(w, http.StatusBadGateway, devapi.CodeLine, "The standards dashboard does not answer.")
		return
	}
	defer resp.Body.Close() //nolint:errcheck // copied below
	if resp.StatusCode/100 >= 4 {
		d.refuse(w, resp, token)
		return
	}
	h := w.Header()
	for _, name := range []string{"Content-Type", "ETag", "Cache-Control"} {
		if v := resp.Header.Get(name); v != "" {
			h.Set(name, v)
		}
	}
	w.WriteHeader(resp.StatusCode)
	_, _ = io.Copy(w, io.LimitReader(resp.Body, relayMax))
}

func (d *dashboard) refuse(w http.ResponseWriter, resp *http.Response, token string) {
	var said struct {
		Error string `json:"error"`
		Code  string `json:"code"`
	}
	data, _ := io.ReadAll(io.LimitReader(resp.Body, 64<<10))
	_ = json.Unmarshal(data, &said)
	if said.Error == "" {
		said.Error = "The dashboard answered " + resp.Status + "."
	}
	code := devapi.CodeRefused
	switch said.Code {
	case "signed_out":
		d.out(token)
	case "not_there":
		code = devapi.CodeGone
	case "bad_request":
		code = devapi.CodeWrong
	case "github_down", "":
		code = devapi.CodeLine
	case "moved_on":
		code = "moved-on"
	default:
		// An act that is refused, with the dashboard's own sentence: nothing about the pairing.
		code = "no"
	}
	status := resp.StatusCode
	if status == http.StatusUnauthorized {
		status = http.StatusConflict // 401 is this API's own: the page would sign out
	}
	devapi.Refuse(w, status, code, said.Error)
}

// out notes that the dashboard does not know a token any more.
func (d *dashboard) out(token string) {
	d.mu.Lock()
	same := d.token == token && !d.refused
	if same {
		d.refused = true
	}
	d.mu.Unlock()
	if same {
		d.a.log.Warn("the standards dashboard does not let this server in any more")
		d.a.Say("pull", nil)
		d.a.Say("run", nil)
	}
}

// follow holds the one stream of names, whoever listens and when nobody does, so that a failure
// is a notification too.
func (d *dashboard) follow(ctx context.Context) {
	pause := d.a.o.Timings.Again
	for ctx.Err() == nil {
		address, key := d.now()
		d.mu.Lock()
		changed, refused := d.changed, d.refused
		d.mu.Unlock()
		var due <-chan time.Time
		if address != "" && !refused {
			sctx, stop := context.WithCancel(ctx)
			go func() {
				select {
				case <-changed:
					stop()
				case <-sctx.Done():
				}
			}()
			if d.stream(sctx, address, key) {
				pause = d.a.o.Timings.Again
			}
			stop()
			due = time.After(pause)
			pause = min(2*pause, max(d.a.o.Timings.Longest, 30*d.a.o.Timings.Again))
		}
		select {
		case <-ctx.Done():
		case <-changed:
			pause = d.a.o.Timings.Again
		case <-due:
		}
	}
}

func (d *dashboard) reached(err error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	if err == nil {
		d.lost, d.why = time.Time{}, ""
		return
	}
	d.why = err.Error()
	if d.lost.IsZero() {
		d.lost = d.a.now()
	}
}

// Trouble is what health says of the dashboard: nothing, or that it cannot be reached.
func (a *API) Trouble() []string {
	d := a.dashboard
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.address == "" || d.lost.IsZero() || a.now().Sub(d.lost) < outageAfter {
		return nil
	}
	return []string{"standards dashboard unreachable: " + d.why}
}

// stream follows the names until the connection ends, and says whether it was up at all.
func (d *dashboard) stream(ctx context.Context, address, key string) (up bool) {
	ctx, stop := context.WithCancel(ctx)
	defer stop()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, address+devapi.Version+"/events", http.NoBody)
	if err != nil {
		return false
	}
	req.Header.Set("Authorization", "Bearer "+key)
	req.Header.Set("Accept", "text/event-stream")
	quiet := time.AfterFunc(streamQuiet, stop)
	defer quiet.Stop()
	client := &http.Client{Transport: d.a.web.Transport}
	resp, err := client.Do(req)
	if err != nil {
		if ctx.Err() == nil {
			d.reached(err)
		}
		return false
	}
	defer resp.Body.Close() //nolint:errcheck // over either way
	if resp.StatusCode == http.StatusUnauthorized {
		d.out(key)
		return false
	}
	if resp.StatusCode != http.StatusOK || !strings.HasPrefix(resp.Header.Get("Content-Type"), "text/event-stream") {
		d.reached(fmt.Errorf("it answered %s", resp.Status))
		return false
	}
	d.reached(nil)
	// What changed while nobody listened is read again by every page.
	d.a.Say("pull", nil)
	d.a.Say("run", nil)
	d.notices(ctx, address, key)
	lines := bufio.NewScanner(resp.Body)
	for lines.Scan() {
		quiet.Reset(streamQuiet)
		if name, ok := strings.CutPrefix(lines.Text(), "data:"); ok {
			d.heard(ctx, address, key, strings.TrimSpace(name))
		}
	}
	if ctx.Err() == nil || lines.Err() != nil {
		d.reached(errors.New("its stream ended"))
	}
	return true
}

func (d *dashboard) heard(ctx context.Context, address, key, name string) {
	kind, id, _ := strings.Cut(name, ":")
	switch kind {
	case "pull", "run", "live":
		d.a.Say(kind, map[string]string{"id": id})
	case "repo":
		d.a.Say("run", nil)
	case "all", "github", "first":
		d.a.Say("pull", nil)
		d.a.Say("run", nil)
	case "notice":
		d.notices(ctx, address, key)
	}
}

// notices turns what the dashboard has to tell into notifications: what is red and is the user's to
// mend. What went well, and what is on Home already, rings nowhere.
func (d *dashboard) notices(ctx context.Context, address, key string) {
	var after int64
	if d.a.db.QueryRowContext(ctx, `SELECT notice FROM dashboard`).Scan(&after) != nil {
		return
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, address+devapi.Version+"/notices?after="+strconv.FormatInt(max(0, after), 10), http.NoBody)
	if err != nil {
		return
	}
	req.Header.Set("Authorization", "Bearer "+key)
	resp, err := d.a.web.Do(req)
	if err != nil {
		return
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	var got struct {
		Last    int64 `json:"last"`
		Notices []struct {
			Kind  string `json:"kind"`
			Mood  string `json:"mood"`
			What  string `json:"what"`
			Title string `json:"title"`
			Text  string `json:"text"`
			Repo  string `json:"repo"`
			Pull  int    `json:"pull"`
			Run   int64  `json:"run"`
		} `json:"notices"`
	}
	if resp.StatusCode != http.StatusOK || json.NewDecoder(io.LimitReader(resp.Body, 4<<20)).Decode(&got) != nil {
		return
	}
	d.a.Say("notice", nil)
	if _, err := d.a.db.ExecContext(ctx, `UPDATE dashboard SET notice = ?`, got.Last); err != nil || after < 0 {
		return // the first time: what was before is not news
	}
	for _, n := range got.Notices {
		if n.Mood != "bad" || n.What == "held" {
			continue
		}
		_, repo, _ := strings.Cut(n.Repo, "/")
		path := "/runs"
		switch {
		case n.Pull != 0:
			path = fmt.Sprintf("/pulls/%s/%d", repo, n.Pull)
		case n.Run != 0:
			path = fmt.Sprintf("/runs/%s/%d", repo, n.Run)
		}
		d.a.Notify(Notice{Kind: NoticeCI, Title: n.Title, Body: n.Text, Path: path, Tag: n.What + ":" + path})
	}
}
