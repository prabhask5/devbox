package devrexd

import (
	"bufio"
	"bytes"
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

// Every session has a Docker of its own to look at, though there is one Docker: a socket that
// passes everything on, puts the session's mark in front of each name it makes and takes it off
// again in what Docker answers, shows only the session's own containers, networks and volumes,
// and lets a port be published twice. A container publishes on a port of devbox's that is free,
// and the session's own localhost has the one it asked for (the relay, below).

const sessionLabel = "devbox.session"

type dockers struct {
	d        *Daemon
	upstream string
	dir      string // of the sockets
	self     string
	world    World
	log      *slog.Logger

	mu   sync.Mutex
	open map[string]*dockerOf
}

type dockerOf struct {
	d    *dockers
	id   string
	mark string // in front of every name
	net  int
	http *http.Server
	mu   sync.Mutex
	// ports a container of the session published, by the port on its localhost.
	ports map[string]string
	relay *relayed
}

func newDockers(d *Daemon) *dockers {
	return &dockers{d: d, upstream: d.o.Docker, dir: filepath.Join(d.o.Runtime, "devrex"), self: d.o.Self, world: d.o.World, log: d.log, open: map[string]*dockerOf{}}
}

func (x *dockers) socket(id string) string { return filepath.Join(x.dir, id[:8]+".sock") }

// listen opens a session's socket.
func (x *dockers) listen(ctx context.Context, s *session) error {
	k := s.now()
	x.mu.Lock()
	defer x.mu.Unlock()
	if x.open[k.ID] != nil {
		return nil
	}
	if err := os.MkdirAll(x.dir, 0o700); err != nil {
		return err
	}
	path := x.socket(k.ID)
	_ = os.Remove(path)
	l, err := net.Listen("unix", path) //nolint:noctx // for as long as the session
	if err != nil {
		return err
	}
	if err := os.Chmod(path, 0o600); err != nil {
		return err
	}
	one := &dockerOf{d: x, id: k.ID, mark: k.ID[:8] + "-", net: k.Net, ports: map[string]string{}}
	one.http = &http.Server{Handler: one, ReadHeaderTimeout: 10 * time.Second}
	x.open[k.ID] = one
	go func() { _ = one.http.Serve(l) }()
	go one.publish(ctx)
	return nil
}

func (x *dockers) call(ctx context.Context, method, path string, into any) error {
	ctx, done := context.WithTimeout(ctx, 30*time.Second)
	defer done()
	req, err := http.NewRequestWithContext(ctx, method, "http://docker"+path, http.NoBody)
	if err != nil {
		return err
	}
	resp, err := client(x.upstream, 30*time.Second).Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	if resp.StatusCode/100 != 2 && resp.StatusCode != http.StatusNotModified && resp.StatusCode != http.StatusNotFound {
		return fmt.Errorf("Docker answered %s", resp.Status) //nolint:staticcheck // its name
	}
	if into == nil {
		return nil
	}
	return json.NewDecoder(resp.Body).Decode(into)
}

func labelled(id string) string {
	data, _ := json.Marshal(map[string][]string{"label": {sessionLabel + "=" + id}})
	return url.QueryEscape(string(data))
}

type container struct {
	ID    string   `json:"Id"`
	Names []string `json:"Names"`
	State string   `json:"State"`
	Ports []struct {
		IP      string `json:"IP"`
		Private int    `json:"PrivatePort"`
		Public  int    `json:"PublicPort"`
		Type    string `json:"Type"`
	} `json:"Ports"`
	Labels map[string]string `json:"Labels"`
}

func (x *dockers) containers(ctx context.Context, id string, all bool) []container {
	if _, err := os.Stat(x.upstream); err != nil {
		return nil
	}
	var out []container
	_ = x.call(ctx, http.MethodGet, fmt.Sprintf("/containers/json?all=%v&filters=%s", all, labelled(id)), &out)
	return out
}

func (x *dockers) names(ctx context.Context, id string) []string {
	var out []string
	for _, c := range x.containers(ctx, id, false) {
		if len(c.Names) > 0 {
			out = append(out, "container "+strings.TrimPrefix(strings.TrimPrefix(c.Names[0], "/"), id[:8]+"-"))
		}
	}
	return out
}

// clear removes everything a session made in Docker, and its socket.
func (x *dockers) clear(ctx context.Context, id string) error {
	x.mu.Lock()
	one := x.open[id]
	delete(x.open, id)
	x.mu.Unlock()
	if one != nil {
		_ = one.http.Close()
		one.mu.Lock()
		if one.relay != nil {
			one.relay.end()
		}
		one.mu.Unlock()
	}
	_ = os.Remove(x.socket(id))
	if _, err := os.Stat(x.upstream); err != nil {
		return nil //nolint:nilerr // there is no Docker
	}
	var first error
	keep := func(err error) { first = cmp.Or(first, err) }
	for _, c := range x.containers(ctx, id, true) {
		keep(x.call(ctx, http.MethodDelete, "/containers/"+c.ID+"?force=true&v=true", nil))
	}
	var nets []struct {
		ID string `json:"Id"`
	}
	if x.call(ctx, http.MethodGet, "/networks?filters="+labelled(id), &nets) == nil {
		for _, n := range nets {
			keep(x.call(ctx, http.MethodDelete, "/networks/"+n.ID, nil))
		}
	}
	var vols struct {
		Volumes []struct{ Name string }
	}
	if x.call(ctx, http.MethodGet, "/volumes?filters="+labelled(id), &vols) == nil {
		for _, v := range vols.Volumes {
			keep(x.call(ctx, http.MethodDelete, "/volumes/"+url.PathEscape(v.Name)+"?force=true", nil))
		}
	}
	var images []struct {
		ID string `json:"Id"`
	}
	if x.call(ctx, http.MethodGet, "/images/json?filters="+labelled(id), &images) == nil {
		for _, i := range images {
			_ = x.call(ctx, http.MethodDelete, "/images/"+i.ID, nil) // one that something else uses stays
		}
	}
	return first
}

var (
	apiFront = regexp.MustCompile(`^/v[0-9.]+`)
	named    = regexp.MustCompile(`^/(containers|networks|volumes)/([^/]+)(/.*)?$`)
	hexID    = regexp.MustCompile(`^[0-9a-f]{12,64}$`)
	notNamed = []string{"json", "create", "prune"}
)

// ServeHTTP passes a request of the session on.
func (o *dockerOf) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	path := apiFront.ReplaceAllString(r.URL.Path, "")
	front := strings.TrimSuffix(r.URL.Path, path)
	q := r.URL.Query()
	var body []byte
	kind := ""
	if m := named.FindStringSubmatch(path); m != nil && !slices.Contains(notNamed, m[2]) {
		kind = m[1]
		path = "/" + m[1] + "/" + o.real(m[2]) + m[3]
	} else if m != nil {
		kind = m[1]
	}
	read := func() map[string]any {
		body, _ = io.ReadAll(io.LimitReader(r.Body, 32<<20))
		v := map[string]any{}
		_ = json.Unmarshal(body, &v)
		return v
	}
	set := func(v map[string]any) { body, _ = json.Marshal(v) }
	switch post := r.Method == http.MethodPost; {
	case post && path == "/containers/create":
		if n := q.Get("name"); n != "" {
			q.Set("name", o.mark+n)
		}
		v := read()
		o.create(v, r.URL.Query().Get("name"))
		set(v)
	case post && (path == "/networks/create" || path == "/volumes/create"):
		v := read()
		label(v, o.id)
		if n, _ := v["Name"].(string); n != "" {
			v["Name"] = o.mark + n
		}
		set(v)
	case post && kind == "networks" && (strings.HasSuffix(path, "/connect") || strings.HasSuffix(path, "/disconnect")):
		v := read()
		if n, _ := v["Container"].(string); n != "" {
			v["Container"] = o.real(n)
			if e, _ := v["EndpointConfig"].(map[string]any); strings.HasSuffix(path, "/connect") && !hexID.MatchString(n) {
				if e == nil {
					e = map[string]any{}
				}
				alias(e, n)
				v["EndpointConfig"] = e
			}
		}
		set(v)
	case post && strings.HasSuffix(path, "/rename") && kind == "containers":
		q.Set("name", o.mark+q.Get("name"))
	case post && path == "/build":
		labels := map[string]string{}
		_ = json.Unmarshal([]byte(q.Get("labels")), &labels)
		labels[sessionLabel] = o.id
		data, _ := json.Marshal(labels)
		q.Set("labels", string(data))
	case strings.HasSuffix(path, "/prune"), r.Method == http.MethodGet && (path == "/containers/json" || path == "/networks" || path == "/volumes" || path == "/events"):
		o.only(q, path)
	}
	o.pass(w, r, front+path, q, body)
}

// real is Docker's own name of what the session calls name.
func (o *dockerOf) real(name string) string {
	plain, err := url.PathUnescape(name)
	if err != nil || hexID.MatchString(plain) || strings.HasPrefix(plain, o.mark) || slices.Contains([]string{"bridge", "host", "none", "default"}, plain) {
		return name
	}
	return url.PathEscape(o.mark + plain)
}

// only lets a list or a cleanup see what is the session's.
func (o *dockerOf) only(q url.Values, path string) {
	f := map[string]any{}
	_ = json.Unmarshal([]byte(q.Get("filters")), &f)
	add := func(k, v string) {
		switch had := f[k].(type) {
		case []any:
			f[k] = append(had, v)
		case map[string]any:
			had[v] = true
		default:
			f[k] = []any{v}
		}
	}
	if path != "/networks" { // the bridge is everyone's: the others' are taken out of the answer
		add("label", sessionLabel+"="+o.id)
	}
	for _, k := range []string{"name", "volume", "network"} {
		switch had := f[k].(type) {
		case []any:
			for i, v := range had {
				if s, _ := v.(string); s != "" && !strings.HasPrefix(s, "^") {
					had[i] = o.mark + strings.TrimPrefix(s, "/")
				}
			}
		case map[string]any:
			now := map[string]any{}
			for s, v := range had {
				now[o.mark+strings.TrimPrefix(s, "/")] = v
			}
			f[k] = now
		}
	}
	data, _ := json.Marshal(f)
	q.Set("filters", string(data))
}

func label(v map[string]any, id string) {
	labels, _ := v["Labels"].(map[string]any)
	if labels == nil {
		labels = map[string]any{}
	}
	labels[sessionLabel] = id
	v["Labels"] = labels
}

func alias(endpoint map[string]any, name string) {
	have, _ := endpoint["Aliases"].([]any)
	if !slices.Contains(have, any(name)) {
		endpoint["Aliases"] = append(have, name)
	}
}

// create changes what makes a container: its label, what it names, and where it publishes.
func (o *dockerOf) create(v map[string]any, name string) {
	label(v, o.id)
	host, _ := v["HostConfig"].(map[string]any)
	if host == nil {
		host = map[string]any{}
		v["HostConfig"] = host
	}
	if mode, _ := host["NetworkMode"].(string); mode != "" {
		if rest, ok := strings.CutPrefix(mode, "container:"); ok {
			host["NetworkMode"] = "container:" + o.real(rest)
		} else {
			host["NetworkMode"] = o.real(mode)
		}
	}
	// Volumes by their name; a path is a path.
	if binds, _ := host["Binds"].([]any); binds != nil {
		for i, b := range binds {
			s, _ := b.(string)
			if from, rest, ok := strings.Cut(s, ":"); ok && from != "" && !strings.ContainsAny(from[:1], "/.~") {
				binds[i] = o.real(from) + ":" + rest
			}
		}
	}
	if mounts, _ := host["Mounts"].([]any); mounts != nil {
		for _, m := range mounts {
			if m, _ := m.(map[string]any); m["Type"] == "volume" {
				if s, _ := m["Source"].(string); s != "" {
					m["Source"] = o.real(s)
				}
			}
		}
	}
	for _, k := range []string{"VolumesFrom", "Links"} {
		if list, _ := host[k].([]any); list != nil {
			for i, l := range list {
				s, _ := l.(string)
				of, rest, ok := strings.Cut(s, ":")
				if s = o.real(of); ok {
					s += ":" + rest
				} else if k == "Links" {
					s += ":" + of
				}
				list[i] = s
			}
		}
	}
	if nets, _ := v["NetworkingConfig"].(map[string]any); nets != nil {
		if ends, _ := nets["EndpointsConfig"].(map[string]any); ends != nil {
			now := map[string]any{}
			for n, e := range ends {
				e, _ := e.(map[string]any)
				if e == nil {
					e = map[string]any{}
				}
				if name != "" && !slices.Contains([]string{"bridge", "default", "host", "none"}, n) {
					alias(e, name) // others on it find it by the name they know
				}
				now[o.real(n)] = e
			}
			nets["EndpointsConfig"] = now
		}
	}
	if mode, _ := host["NetworkMode"].(string); name != "" && strings.HasPrefix(mode, o.mark) {
		nets, _ := v["NetworkingConfig"].(map[string]any)
		if nets == nil {
			nets = map[string]any{}
			v["NetworkingConfig"] = nets
		}
		ends, _ := nets["EndpointsConfig"].(map[string]any)
		if ends == nil {
			ends = map[string]any{}
			nets["EndpointsConfig"] = ends
		}
		if ends[mode] == nil {
			e := map[string]any{}
			alias(e, name)
			ends[mode] = e
		}
	}
	// A published port goes to one of devbox's that is free, on this machine alone, and the
	// one it asked for is written on the container, for the relay and for `docker ps`.
	want := map[string]string{}
	if ports, _ := host["PortBindings"].(map[string]any); ports != nil {
		for inner, list := range ports {
			for _, b := range asList(list) {
				if b, _ := b.(map[string]any); b != nil {
					if p, _ := b["HostPort"].(string); p != "" && p != "0" {
						want[inner] = p
					}
					b["HostIp"], b["HostPort"] = "127.0.0.1", ""
				}
			}
		}
	}
	if len(want) > 0 {
		data, _ := json.Marshal(want)
		v["Labels"].(map[string]any)["devbox.ports"] = string(data) //nolint:forcetypeassert // made by label
	}
}

func asList(v any) []any { l, _ := v.([]any); return l }

// pass sends a request to Docker and its answer back, a connection that is taken over (attach,
// exec) both ways until one side ends it.
func (o *dockerOf) pass(w http.ResponseWriter, r *http.Request, path string, q url.Values, body []byte) {
	up, err := (&net.Dialer{}).DialContext(r.Context(), "unix", o.d.upstream)
	if err != nil {
		http.Error(w, `{"message":"Docker does not run on devbox"}`, http.StatusBadGateway)
		return
	}
	defer up.Close() //nolint:errcheck // over either way
	out := r.Clone(r.Context())
	out.URL = &url.URL{Scheme: "http", Host: "docker", Path: path, RawQuery: q.Encode()}
	if unescaped, err := url.PathUnescape(path); err == nil && unescaped != path {
		out.URL.Path, out.URL.RawPath = unescaped, path
	}
	out.RequestURI, out.Host = "", "docker"
	if body != nil {
		out.Body, out.ContentLength = io.NopCloser(bytes.NewReader(body)), int64(len(body))
		out.TransferEncoding = nil
		out.Header.Del("Content-Length")
	}
	upgrade := r.Header.Get("Upgrade") != "" || strings.HasSuffix(path, "/attach") || regexp.MustCompile(`^(/v[0-9.]+)?/exec/[^/]+/start$`).MatchString(path)
	if !upgrade {
		out.Header.Set("Connection", "close")
		out.Close = true
	}
	sent := make(chan error, 1)
	go func() { sent <- out.Write(up) }()
	in := bufio.NewReader(up)
	resp, err := http.ReadResponse(in, out)
	if err != nil {
		http.Error(w, `{"message":"Docker did not answer"}`, http.StatusBadGateway)
		return
	}
	defer resp.Body.Close() //nolint:errcheck // copied below
	if upgrade && (resp.StatusCode == http.StatusSwitchingProtocols || resp.StatusCode == http.StatusOK && resp.ContentLength < 0) {
		if <-sent != nil {
			return
		}
		o.both(w, resp, up, in)
		return
	}
	for k, v := range resp.Header {
		w.Header()[k] = v
	}
	w.Header().Del("Connection")
	if strings.HasPrefix(resp.Header.Get("Content-Type"), "application/json") && resp.ContentLength != 0 && !strings.HasSuffix(path, "/events") && !strings.HasSuffix(path, "/stats") && !strings.Contains(path, "/images/create") && !strings.HasSuffix(path, "/build") {
		data, _ := io.ReadAll(resp.Body)
		data = o.shown(path, data)
		w.Header().Set("Content-Length", strconv.Itoa(len(data)))
		w.WriteHeader(resp.StatusCode)
		_, _ = w.Write(data)
		if r.Method == http.MethodPost {
			go o.look(o.d.d.ctx)
		}
		return
	}
	w.WriteHeader(resp.StatusCode)
	flush := http.NewResponseController(w)
	buf := make([]byte, 32<<10)
	for {
		n, err := resp.Body.Read(buf)
		if n > 0 {
			if _, err := w.Write(buf[:n]); err != nil {
				return
			}
			_ = flush.Flush()
		}
		if err != nil {
			break
		}
	}
	if r.Method != http.MethodGet {
		go o.look(o.d.d.ctx)
	}
}

func (o *dockerOf) both(w http.ResponseWriter, resp *http.Response, up net.Conn, in *bufio.Reader) {
	down, rw, err := http.NewResponseController(w).Hijack()
	if err != nil {
		return
	}
	defer down.Close() //nolint:errcheck // over either way
	fmt.Fprintf(rw, "HTTP/1.1 %s\r\n", resp.Status)
	_ = resp.Header.Write(rw)
	_, _ = rw.WriteString("\r\n")
	if rw.Flush() != nil {
		return
	}
	go func() {
		_, _ = io.Copy(up, rw)
		if u, ok := up.(*net.UnixConn); ok {
			_ = u.CloseWrite()
		}
	}()
	_, _ = io.Copy(down, in)
}

// shown is an answer of Docker's as the session knows things: without its mark, and with the
// ports it asked for.
func (o *dockerOf) shown(path string, data []byte) []byte {
	if strings.HasSuffix(path, "/networks") {
		// The networks of other sessions are not there.
		var all []map[string]any
		if json.Unmarshal(data, &all) == nil {
			all = slices.DeleteFunc(all, func(n map[string]any) bool {
				labels, _ := n["Labels"].(map[string]any)
				of, _ := labels[sessionLabel].(string)
				return of != "" && of != o.id
			})
			data, _ = json.Marshal(all)
		}
	}
	if strings.HasSuffix(path, "/containers/json") || strings.HasSuffix(path, "/json") && strings.Contains(path, "/containers/") {
		data = o.portsShown(data)
	}
	return bytes.ReplaceAll(data, []byte(o.mark), nil)
}

func (o *dockerOf) portsShown(data []byte) []byte {
	want := func(labels map[string]any) map[string]string {
		m := map[string]string{}
		s, _ := labels["devbox.ports"].(string)
		_ = json.Unmarshal([]byte(s), &m)
		return m
	}
	var all []map[string]any
	if json.Unmarshal(data, &all) == nil {
		for _, c := range all {
			labels, _ := c["Labels"].(map[string]any)
			ports := want(labels)
			for _, p := range asList(c["Ports"]) {
				p, _ := p.(map[string]any)
				if asked := ports[fmt.Sprintf("%v/%v", p["PrivatePort"], p["Type"])]; asked != "" && p["PublicPort"] != nil {
					n, _ := strconv.Atoi(asked)
					p["PublicPort"] = n
				}
			}
		}
		if out, err := json.Marshal(all); err == nil {
			return out
		}
		return data
	}
	var one map[string]any
	if json.Unmarshal(data, &one) != nil {
		return data
	}
	config, _ := one["Config"].(map[string]any)
	labels, _ := config["Labels"].(map[string]any)
	ports := want(labels)
	if len(ports) == 0 {
		return data
	}
	settings, _ := one["NetworkSettings"].(map[string]any)
	host, _ := one["HostConfig"].(map[string]any)
	for _, at := range []any{settings["Ports"], host["PortBindings"]} {
		m, _ := at.(map[string]any)
		for inner, list := range m {
			for _, b := range asList(list) {
				if b, _ := b.(map[string]any); b != nil && ports[inner] != "" {
					b["HostPort"] = ports[inner]
				}
			}
		}
	}
	if out, err := json.Marshal(one); err == nil {
		return out
	}
	return data
}

// publish keeps the session's localhost with the ports its containers publish.
func (o *dockerOf) publish(ctx context.Context) {
	o.look(ctx)
	tick := time.NewTicker(5 * time.Second)
	defer tick.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
			o.d.mu.Lock()
			there := o.d.open[o.id] == o
			o.d.mu.Unlock()
			if !there {
				return
			}
			o.mu.Lock()
			any := len(o.ports) > 0
			o.mu.Unlock()
			if any {
				o.look(ctx)
			}
		}
	}
}

// look finds which ports are published now, and has the relay listen on them.
func (o *dockerOf) look(ctx context.Context) {
	now := map[string]string{}
	for _, c := range o.d.containers(ctx, o.id, false) {
		want := map[string]string{}
		_ = json.Unmarshal([]byte(c.Labels["devbox.ports"]), &want)
		for _, p := range c.Ports {
			if asked := want[fmt.Sprintf("%d/%s", p.Private, p.Type)]; asked != "" && p.Public > 0 && p.Type == "tcp" {
				now[asked] = fmt.Sprintf("127.0.0.1:%d", p.Public)
			}
		}
	}
	o.mu.Lock()
	defer o.mu.Unlock()
	o.ports = now
	if len(now) == 0 && o.relay == nil {
		return
	}
	if o.relay == nil {
		relay, err := startRelay(o.d.world, o.net, o.d.self, filepath.Join(o.d.dir, o.id[:8]+".ports"), o.d.log)
		if err != nil {
			o.d.log.Warn("a session's ports are not on its localhost", "session", o.id, "error", err)
			return
		}
		o.relay = relay
	}
	o.relay.set("docker", now)
}

// The relay runs in a session's network and listens on its localhost; each connection goes, over
// a socket that is a file and so in every network, to devrexd, which dials the rest.

type relayed struct {
	cmd    *exec.Cmd
	listen net.Listener
	log    *slog.Logger

	mu    sync.Mutex
	to    map[string]map[string]string // where each port goes, by who asked for it
	conns []net.Conn                   // the relay's own line: which ports there are
}

func startRelay(world World, n int, self, socket string, log *slog.Logger) (*relayed, error) {
	_ = os.Remove(socket)
	l, err := net.Listen("unix", socket) //nolint:noctx // for as long as the session
	if err != nil {
		return nil, err
	}
	if err := os.Chmod(socket, 0o600); err != nil {
		return nil, err
	}
	argv := world.Enter(n, []string{self, "relay", socket})
	r := &relayed{listen: l, log: log, to: map[string]map[string]string{}}
	r.cmd = exec.Command(argv[0], argv[1:]...) //nolint:gosec,noctx // devrexd itself, in the session's network
	r.cmd.SysProcAttr = &syscall.SysProcAttr{Pdeathsig: syscall.SIGTERM}
	if err := r.cmd.Start(); err != nil {
		_ = l.Close()
		return nil, err
	}
	go func() { _ = r.cmd.Wait() }()
	go r.serve()
	return r, nil
}

func (r *relayed) end() {
	_ = r.listen.Close()
	if r.cmd.Process != nil {
		_ = r.cmd.Process.Signal(syscall.SIGTERM)
	}
}

func (r *relayed) set(who string, ports map[string]string) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.to[who] = ports
	r.tell()
}

// tell gives the relay the ports to listen on. The caller holds mu.
func (r *relayed) tell() {
	var all []string
	for _, ports := range r.to {
		for p := range ports {
			all = append(all, p)
		}
	}
	slices.Sort(all)
	line := []byte(strings.Join(all, " ") + "\n")
	r.conns = slices.DeleteFunc(r.conns, func(c net.Conn) bool { _, err := c.Write(line); return err != nil })
}

func (r *relayed) serve() {
	for {
		c, err := r.listen.Accept()
		if err != nil {
			return
		}
		go func() {
			in := bufio.NewReader(c)
			line, err := in.ReadString('\n')
			if err != nil {
				_ = c.Close()
				return
			}
			line = strings.TrimSpace(line)
			r.mu.Lock()
			if line == "ports" {
				r.conns = append(r.conns, c)
				r.tell()
				r.mu.Unlock()
				return
			}
			to := ""
			for _, ports := range r.to {
				to = cmp.Or(to, ports[line])
			}
			r.mu.Unlock()
			if to == "" {
				_ = c.Close()
				return
			}
			network, address := "tcp", to
			if strings.HasPrefix(to, "/") {
				network = "unix"
			}
			far, err := (&net.Dialer{Timeout: 10 * time.Second}).DialContext(context.Background(), network, address)
			if err != nil {
				_ = c.Close()
				return
			}
			joined(c, in, far)
		}()
	}
}

// joined copies both ways until both ended.
func joined(near net.Conn, in io.Reader, far net.Conn) {
	done := make(chan struct{})
	half := func(c net.Conn) {
		if h, ok := c.(interface{ CloseWrite() error }); ok {
			_ = h.CloseWrite()
		}
	}
	go func() {
		_, _ = io.Copy(far, in)
		half(far)
		close(done)
	}()
	_, _ = io.Copy(near, far)
	half(near)
	<-done
	_ = near.Close()
	_ = far.Close()
}

// Relay is `devrexd relay <socket>`: the side in the session's network.
func Relay(socket string) int {
	line, err := net.Dial("unix", socket) //nolint:noctx // for as long as it runs
	if err != nil {
		return complain(err)
	}
	if _, err := io.WriteString(line, "ports\n"); err != nil {
		return complain(err)
	}
	open := map[string][]net.Listener{}
	in := bufio.NewScanner(line)
	for in.Scan() {
		want := map[string]bool{}
		for p := range strings.FieldsSeq(in.Text()) {
			want[p] = true
			if open[p] != nil {
				continue
			}
			for _, host := range []string{"127.0.0.1", "[::1]"} {
				l, err := net.Listen("tcp", host+":"+p) //nolint:noctx // as above
				if err != nil {
					continue // something of the session's has it
				}
				open[p] = append(open[p], l)
				go func() {
					for {
						c, err := l.Accept()
						if err != nil {
							return
						}
						go func() {
							up, err := net.Dial("unix", socket) //nolint:noctx // as above
							if err != nil {
								_ = c.Close()
								return
							}
							if _, err := io.WriteString(up, p+"\n"); err != nil {
								_ = c.Close()
								return
							}
							joined(c, c, up)
						}()
					}
				}()
			}
		}
		for p, ls := range open {
			if !want[p] {
				for _, l := range ls {
					_ = l.Close()
				}
				delete(open, p)
			}
		}
	}
	return 0
}
