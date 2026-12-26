package devrexd

import (
	"bufio"
	"bytes"
	"cmp"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Connections are the user's apps: MCP servers, the same for all three agents. devrexd signs in
// to each once and holds its keys, in a file only the user can read. An agent gets a program of
// devrexd's as the server (`devrexd mcp <id>`), so no agent ever has a key, and a sign-in is one
// for all of them.

type connection struct {
	ID      string `json:"id"`
	Name    string `json:"name"`
	Address string `json:"address"`
}

type connKey struct {
	Access  string `json:"access,omitempty"`
	Refresh string `json:"refresh,omitempty"`
	Until   int64  `json:"until,omitempty"`
	Client  string `json:"client,omitempty"`
	Secret  string `json:"secret,omitempty"`
	Token   string `json:"token,omitempty"` // where a new key is asked for
	Open    bool   `json:"open,omitempty"`  // it needs no key
}

type conns struct {
	mu    sync.Mutex
	began map[string]signIn // by the state its page comes back with
}

type signIn struct {
	id, verifier, redirect string
	key                    connKey
	at                     time.Time
}

func (d *Daemon) keysFile() string { return filepath.Join(d.o.Data, "connections.json") }

// keys are read and written under conns.mu.
func (d *Daemon) keys() map[string]connKey {
	out := map[string]connKey{}
	if data, err := os.ReadFile(d.keysFile()); err == nil {
		_ = json.Unmarshal(data, &out)
	}
	return out
}

func (d *Daemon) setKey(id string, k *connKey) error {
	all := d.keys()
	if k == nil {
		delete(all, id)
	} else {
		all[id] = *k
	}
	data, err := json.Marshal(all)
	if err != nil {
		return err
	}
	if err := os.WriteFile(d.keysFile()+".new", data, 0o600); err != nil {
		return err
	}
	return os.Rename(d.keysFile()+".new", d.keysFile())
}

func (d *Daemon) connected(ctx context.Context) ([]connection, error) {
	rows, err := d.db.QueryContext(ctx, `SELECT body FROM connections ORDER BY rowid`)
	if err != nil {
		return nil, err
	}
	defer rows.Close() //nolint:errcheck // read to its end
	var out []connection
	for rows.Next() {
		var data string
		var c connection
		if err := rows.Scan(&data); err != nil {
			return nil, err
		}
		if decode(data, &c) {
			out = append(out, c)
		}
	}
	return out, rows.Err()
}

func (d *Daemon) connections(w http.ResponseWriter, r *http.Request) error {
	type shown struct {
		ID      string `json:"id"`
		Name    string `json:"name"`
		State   string `json:"state"`
		BuiltIn string `json:"builtIn,omitempty"`
	}
	all, err := d.connected(r.Context())
	if err != nil {
		return err
	}
	out := []shown{{ID: "github", Name: "GitHub", State: "in", BuiltIn: "Built in, with your token"}}
	if _, err := d.run(r.Context(), "gh", "auth", "status"); err != nil {
		out[0].State = "out"
	}
	d.conns.mu.Lock()
	keys := d.keys()
	d.conns.mu.Unlock()
	for _, c := range all {
		one := shown{ID: c.ID, Name: c.Name, State: "out"}
		if k := keys[c.ID]; k.Open || k.Access != "" {
			one.State = "in"
		}
		out = append(out, one)
	}
	return ok(w, out)
}

var web = &http.Client{Timeout: 20 * time.Second}

// connect adds an MCP server by its address, and begins its sign-in when it wants one.
func (d *Daemon) connect(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		Address json.RawMessage `json:"address"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	var in struct {
		Address string `json:"address"`
		Name    string `json:"name"`
	}
	if json.Unmarshal(a.Address, &in.Address) != nil {
		_ = json.Unmarshal(a.Address, &in)
	}
	u, err := url.Parse(strings.TrimSpace(in.Address))
	if err != nil || u.Scheme != "https" && u.Hostname() != "127.0.0.1" || u.Host == "" {
		return wrong("An address starts with https://.")
	}
	c := connection{ID: newID()[:8], Name: cmp.Or(strings.TrimSpace(in.Name), nameOf(u.Hostname())), Address: u.String()}
	open, err := d.asksKey(r.Context(), c.Address)
	if err != nil {
		return refused("There is no MCP server at that address: " + err.Error())
	}
	data, _ := json.Marshal(c)
	if _, err := d.db.ExecContext(r.Context(), `INSERT INTO connections (id, body) VALUES (?, ?)`, c.ID, string(data)); err != nil {
		return err
	}
	d.say("connection", c.ID)
	if open {
		d.conns.mu.Lock()
		defer d.conns.mu.Unlock()
		if err := d.setKey(c.ID, &connKey{Open: true}); err != nil {
			return err
		}
		return ok(w, map[string]string{"id": c.ID})
	}
	page, err := d.signInPage(r, c)
	if err != nil {
		return ok(w, map[string]string{"id": c.ID}) //nolint:nilerr // it is in the list, with Sign in beside it
	}
	return ok(w, map[string]string{"id": c.ID, "url": page})
}

func nameOf(host string) string {
	parts := strings.Split(host, ".")
	for _, p := range parts[:max(1, len(parts)-1)] {
		if p != "mcp" && p != "api" && p != "www" {
			return title(p)
		}
	}
	return host
}

const mcpHello = `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"devrex","version":"1"}}}`

// asksKey says whether a server lets anyone in.
func (d *Daemon) asksKey(ctx context.Context, address string) (open bool, err error) {
	resp, err := mcpPost(ctx, address, "", "", []byte(mcpHello))
	if err != nil {
		return false, err
	}
	defer resp.Body.Close() //nolint:errcheck // only its status is read
	switch {
	case resp.StatusCode == http.StatusUnauthorized, resp.StatusCode == http.StatusForbidden:
		return false, nil
	case resp.StatusCode/100 == 2:
		return true, nil
	}
	return false, errors.New(resp.Status)
}

func mcpPost(ctx context.Context, address, key, session string, data []byte) (*http.Response, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, address, bytes.NewReader(data))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json, text/event-stream")
	if key != "" {
		req.Header.Set("Authorization", "Bearer "+key)
	}
	if session != "" {
		req.Header.Set("Mcp-Session-Id", session)
	}
	return (&http.Client{}).Do(req)
}

type authServer struct {
	Authorize string   `json:"authorization_endpoint"`
	Token     string   `json:"token_endpoint"`
	Register  string   `json:"registration_endpoint"`
	Scopes    []string `json:"scopes_supported"`
}

func getJSON(ctx context.Context, address string, into any) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, address, http.NoBody)
	if err != nil {
		return err
	}
	resp, err := web.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	if resp.StatusCode != http.StatusOK {
		return errors.New(resp.Status)
	}
	return json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(into)
}

var resourceMeta = regexp.MustCompile(`resource_metadata="([^"]+)"`)

// finds is where a server's sign-in is, as MCP says to look for it.
func finds(ctx context.Context, address string) (authServer, []string, error) {
	u, err := url.Parse(address)
	if err != nil {
		return authServer{}, nil, err
	}
	base := u.Scheme + "://" + u.Host
	places := []string{base + "/.well-known/oauth-protected-resource" + strings.TrimSuffix(u.Path, "/"), base + "/.well-known/oauth-protected-resource"}
	if resp, err := mcpPost(ctx, address, "", "", []byte(mcpHello)); err == nil {
		_ = resp.Body.Close()
		if m := resourceMeta.FindStringSubmatch(resp.Header.Get("WWW-Authenticate")); m != nil {
			places = append([]string{m[1]}, places...)
		}
	}
	issuer := base
	var scopes []string
	for _, p := range places {
		var v struct {
			Servers []string `json:"authorization_servers"`
			Scopes  []string `json:"scopes_supported"`
		}
		if getJSON(ctx, p, &v) == nil && len(v.Servers) > 0 {
			issuer, scopes = strings.TrimSuffix(v.Servers[0], "/"), v.Scopes
			break
		}
	}
	i, err := url.Parse(issuer)
	if err != nil {
		return authServer{}, nil, err
	}
	origin := i.Scheme + "://" + i.Host
	for _, p := range []string{origin + "/.well-known/oauth-authorization-server" + i.Path, origin + "/.well-known/openid-configuration" + i.Path, issuer + "/.well-known/openid-configuration"} {
		var s authServer
		if getJSON(ctx, p, &s) == nil && s.Authorize != "" && s.Token != "" {
			return s, scopes, nil
		}
	}
	return authServer{}, nil, errors.New("its sign-in page was not found")
}

func random() string {
	b := make([]byte, 32)
	_, _ = rand.Read(b)
	return base64.RawURLEncoding.EncodeToString(b)
}

// signInPage is the server's own page, which comes back to DevRex with a code.
func (d *Daemon) signInPage(r *http.Request, c connection) (string, error) {
	origin := r.Header.Get("X-Devbox-Origin")
	if origin == "" {
		return "", errors.New("DevRex's own address is not known")
	}
	s, scopes, err := finds(r.Context(), c.Address)
	if err != nil {
		return "", err
	}
	in := signIn{id: c.ID, verifier: random(), redirect: origin + devapi.Version + "/connections/back", at: d.o.Now()}
	d.conns.mu.Lock()
	in.key = d.keys()[c.ID]
	d.conns.mu.Unlock()
	in.key.Token = s.Token
	if in.key.Client == "" {
		if s.Register == "" {
			return "", errors.New("it takes only programs it knows")
		}
		data, _ := json.Marshal(map[string]any{
			"client_name": "DevRex", "redirect_uris": []string{in.redirect}, "grant_types": []string{"authorization_code", "refresh_token"},
			"response_types": []string{"code"}, "token_endpoint_auth_method": "none",
		})
		req, err := http.NewRequestWithContext(r.Context(), http.MethodPost, s.Register, bytes.NewReader(data))
		if err != nil {
			return "", err
		}
		req.Header.Set("Content-Type", "application/json")
		resp, err := web.Do(req)
		if err != nil {
			return "", err
		}
		defer resp.Body.Close() //nolint:errcheck // read below
		var made struct {
			ID     string `json:"client_id"`
			Secret string `json:"client_secret"`
		}
		if err := json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(&made); err != nil || made.ID == "" {
			return "", errors.New("it did not let DevRex register")
		}
		in.key.Client, in.key.Secret = made.ID, made.Secret
	}
	state := random()
	d.conns.mu.Lock()
	if d.conns.began == nil {
		d.conns.began = map[string]signIn{}
	}
	maps.DeleteFunc(d.conns.began, func(_ string, s signIn) bool { return d.o.Now().Sub(s.at) > 10*time.Minute })
	d.conns.began[state] = in
	d.conns.mu.Unlock()
	sum := sha256.Sum256([]byte(in.verifier))
	q := url.Values{
		"response_type": {"code"}, "client_id": {in.key.Client}, "redirect_uri": {in.redirect}, "state": {state},
		"code_challenge": {base64.RawURLEncoding.EncodeToString(sum[:])}, "code_challenge_method": {"S256"}, "resource": {c.Address},
	}
	if len(scopes) > 0 {
		q.Set("scope", strings.Join(scopes, " "))
	}
	page, err := url.Parse(s.Authorize)
	if err != nil {
		return "", err
	}
	old := page.Query()
	maps.Copy(old, q)
	page.RawQuery = old.Encode()
	return page.String(), nil
}

func (d *Daemon) connectionOf(ctx context.Context, id string) (connection, error) {
	all, err := d.connected(ctx)
	if err != nil {
		return connection{}, err
	}
	if i := slices.IndexFunc(all, func(c connection) bool { return c.ID == id }); i >= 0 {
		return all[i], nil
	}
	return connection{}, gone("The connection")
}

func (d *Daemon) connectIn(w http.ResponseWriter, r *http.Request) error {
	c, err := d.connectionOf(r.Context(), r.PathValue("id"))
	if err != nil {
		return err
	}
	page, err := d.signInPage(r, c)
	if err != nil {
		return refused(c.Name + " has no sign-in that DevRex can open: " + err.Error())
	}
	return ok(w, map[string]string{"url": page})
}

// connectBack is where a sign-in ends. A browser came to it, so whatever happened it goes on to the
// page of the connections, which says when one did not work.
func (d *Daemon) connectBack(w http.ResponseWriter, r *http.Request) error {
	q := r.URL.Query()
	d.conns.mu.Lock()
	in, known := d.conns.began[q.Get("state")]
	delete(d.conns.began, q.Get("state"))
	d.conns.mu.Unlock()
	goes := func(where string) error {
		http.Redirect(w, r, "/settings/connections"+where, http.StatusSeeOther)
		return nil
	}
	c, err := d.connectionOf(r.Context(), in.id)
	if !known || q.Get("code") == "" || err != nil {
		return goes("?refused")
	}
	key, err := exchange(r.Context(), in.key, url.Values{
		"grant_type": {"authorization_code"}, "code": {q.Get("code")}, "redirect_uri": {in.redirect}, "code_verifier": {in.verifier}, "resource": {c.Address},
	}, d.o.Now())
	if err != nil {
		d.log.Warn("a connection did not let DevRex in", "connection", c.Name, "error", err)
		return goes("?refused")
	}
	d.conns.mu.Lock()
	err = d.setKey(in.id, &key)
	d.conns.mu.Unlock()
	if err != nil {
		return err
	}
	d.say("connection", in.id)
	return goes("")
}

func exchange(ctx context.Context, k connKey, v url.Values, now time.Time) (connKey, error) {
	v.Set("client_id", k.Client)
	if k.Secret != "" {
		v.Set("client_secret", k.Secret)
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, k.Token, strings.NewReader(v.Encode()))
	if err != nil {
		return k, err
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	req.Header.Set("Accept", "application/json")
	resp, err := web.Do(req)
	if err != nil {
		return k, err
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	var got struct {
		Access  string `json:"access_token"`
		Refresh string `json:"refresh_token"`
		For     int64  `json:"expires_in"`
		Error   string `json:"error"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(&got); err != nil {
		return k, err
	}
	if got.Access == "" {
		return k, errors.New(cmp.Or(got.Error, resp.Status))
	}
	k.Access, k.Until = got.Access, 0
	k.Refresh = cmp.Or(got.Refresh, k.Refresh)
	if got.For > 0 {
		k.Until = now.Add(time.Duration(got.For) * time.Second).UnixMilli()
	}
	return k, nil
}

func (d *Daemon) disconnect(w http.ResponseWriter, r *http.Request) error {
	id := r.PathValue("id")
	if _, err := d.db.ExecContext(r.Context(), `DELETE FROM connections WHERE id = ?`, id); err != nil {
		return err
	}
	d.conns.mu.Lock()
	err := d.setKey(id, nil)
	d.conns.mu.Unlock()
	d.say("connection", id)
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// key is a connection's, new when it is about to end.
func (d *Daemon) key(ctx context.Context, id string, again bool) (connKey, error) {
	d.conns.mu.Lock()
	defer d.conns.mu.Unlock()
	k := d.keys()[id]
	if k.Open || k.Refresh == "" || !again && (k.Until == 0 || k.Until-d.now() > 60_000) {
		return k, nil
	}
	next, err := exchange(ctx, k, url.Values{"grant_type": {"refresh_token"}, "refresh_token": {k.Refresh}}, d.o.Now())
	if err != nil {
		return k, err
	}
	return next, d.setKey(id, &next)
}

// mcp passes one message of an agent to a connection, with its key.
func (d *Daemon) mcp(w http.ResponseWriter, r *http.Request) error {
	c, err := d.connectionOf(r.Context(), r.PathValue("id"))
	if err != nil {
		return err
	}
	data, err := io.ReadAll(io.LimitReader(r.Body, 32<<20))
	if err != nil {
		return err
	}
	for again := false; ; again = true {
		k, err := d.key(r.Context(), c.ID, again)
		if err != nil || !k.Open && k.Access == "" {
			return problem{http.StatusUnauthorized, devapi.CodeSignIn, c.Name + " needs its sign-in again: in DevRex, Settings, Connections."}
		}
		resp, err := mcpPost(r.Context(), c.Address, k.Access, r.Header.Get("Mcp-Session-Id"), data)
		if err != nil {
			return problem{http.StatusBadGateway, devapi.CodeLine, c.Name + " did not answer."}
		}
		if resp.StatusCode == http.StatusUnauthorized && !again {
			_ = resp.Body.Close()
			continue
		}
		defer resp.Body.Close() //nolint:errcheck // copied to its end
		for _, h := range []string{"Content-Type", "Mcp-Session-Id"} {
			if v := resp.Header.Get(h); v != "" {
				w.Header().Set(h, v)
			}
		}
		w.WriteHeader(resp.StatusCode)
		_ = http.NewResponseController(w).Flush()
		buf := make([]byte, 32<<10)
		for {
			n, err := resp.Body.Read(buf)
			if n > 0 {
				if _, err := w.Write(buf[:n]); err != nil {
					return nil //nolint:nilerr // the agent went
				}
				_ = http.NewResponseController(w).Flush()
			}
			if err != nil {
				return nil //nolint:nilerr // its end
			}
		}
	}
}

// servers are the connections as a session's agent is told of them.
func (d *Daemon) servers(ctx context.Context) map[string][]string {
	out := map[string][]string{}
	all, err := d.connected(ctx)
	if err != nil {
		return out
	}
	for _, c := range all {
		name := strings.Trim(branchSafe.ReplaceAllString(strings.ToLower(c.Name), "_"), "_")
		out[cmp.Or(name, "app_"+c.ID)] = []string{d.o.Self, "mcp", c.ID}
	}
	return out
}

// MCP is `devrexd mcp <id>`: a connection as an MCP server on standard input and output, which
// is how all three agents run one.
func MCP(id string) int {
	socket := os.Getenv("DEVREXD_SOCKET")
	if socket == "" {
		return complain(errors.New("it runs in a session of DevRex's only"))
	}
	c := client(socket, 0)
	var mu sync.Mutex // one message at a time goes out
	session := ""
	out := func(line []byte) {
		mu.Lock()
		defer mu.Unlock()
		_, _ = os.Stdout.Write(append(bytes.TrimSpace(line), '\n'))
	}
	in := bufio.NewReaderSize(os.Stdin, 1<<20)
	var wg sync.WaitGroup
	defer wg.Wait()
	for {
		line, err := in.ReadBytes('\n')
		if len(bytes.TrimSpace(line)) > 0 {
			var m struct {
				ID     json.RawMessage `json:"id"`
				Method string          `json:"method"`
			}
			_ = json.Unmarshal(line, &m)
			one := func() {
				if text := pass(c, id, &mu, &session, line, out); text != "" && len(m.ID) > 0 {
					data, _ := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": m.ID, "error": map[string]any{"code": -32000, "message": text}})
					out(data)
				}
			}
			if m.Method == "initialize" {
				one() // its answer names the session the rest is of
			} else {
				wg.Go(one)
			}
		}
		if err != nil {
			return 0
		}
	}
}

func pass(c *http.Client, id string, mu *sync.Mutex, session *string, line []byte, out func([]byte)) string {
	req, err := http.NewRequest(http.MethodPost, "http://devrexd/connections/"+id+"/mcp", bytes.NewReader(line)) //nolint:noctx // as long as the agent waits
	if err != nil {
		return err.Error()
	}
	mu.Lock()
	if *session != "" {
		req.Header.Set("Mcp-Session-Id", *session)
	}
	mu.Unlock()
	resp, err := c.Do(req)
	if err != nil {
		return "devrexd did not answer"
	}
	defer resp.Body.Close() //nolint:errcheck // read to its end
	if s := resp.Header.Get("Mcp-Session-Id"); s != "" {
		mu.Lock()
		*session = s
		mu.Unlock()
	}
	if resp.StatusCode/100 != 2 {
		var p devapi.Problem
		_ = json.NewDecoder(io.LimitReader(resp.Body, 1<<16)).Decode(&p)
		return cmp.Or(p.Text, fmt.Sprintf("the server answered %s", resp.Status))
	}
	if !strings.HasPrefix(resp.Header.Get("Content-Type"), "text/event-stream") {
		data, _ := io.ReadAll(resp.Body)
		if len(bytes.TrimSpace(data)) > 0 {
			out(bytes.ReplaceAll(data, []byte("\n"), nil))
		}
		return ""
	}
	events := bufio.NewReaderSize(resp.Body, 1<<20)
	var data []byte
	for {
		l, err := events.ReadBytes('\n')
		l = bytes.TrimRight(l, "\r\n")
		if rest, ok := bytes.CutPrefix(l, []byte("data:")); ok {
			data = append(data, bytes.TrimPrefix(rest, []byte(" "))...)
		} else if len(l) == 0 && len(data) > 0 {
			out(data)
			data = nil
		}
		if err != nil {
			if len(data) > 0 {
				out(data)
			}
			return ""
		}
	}
}
