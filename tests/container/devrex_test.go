//go:build container

package container_test

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/tests/fakes/authenticator"
)

// giveRoot puts devbox-root and its line for sudo into a container, as install.sh does.
func giveRoot(t *testing.T, vm string) {
	t.Helper()
	docker(t, "cp", "../../crates/devbox-core/vm/root/devbox-root", vm+":/usr/local/sbin/devbox-root")
	docker(t, "exec", vm, "sh", "-c", `chown root:root /usr/local/sbin/devbox-root && chmod 755 /usr/local/sbin/devbox-root &&
ln -sf /bin/true /usr/local/sbin/devbox-set-clock && # the container's clock is this machine's
printf 'Defaults!/usr/local/sbin/devbox-root !use_pty, !pam_session, !pam_setcred\ndev ALL=(root) NOPASSWD: /usr/local/sbin/devbox-set-clock, /usr/local/sbin/devbox-root\n' >/etc/sudoers.d/devbox && chmod 440 /etc/sudoers.d/devbox`)
}

// Each session has a localhost of its own: two run the same server on the same port, neither sees
// the other's, the devbox reaches both, and what a session leaves running goes with its network.
func TestASessionsNetworkIsItsOwn(t *testing.T) {
	t.Parallel()
	buildVM(t)
	vm := randomName("devbox-net-")
	docker(t, "run", "-d", "--rm", "--privileged", "--name", vm, image, "sleep", "300")
	t.Cleanup(func() { _ = exec.Command("docker", "rm", "-f", vm).Run() })
	giveRoot(t, vm)
	sh := func(script string) string {
		t.Helper()
		return docker(t, "exec", "-u", "dev", "-e", "HOME=/home/dev", vm, "sh", "-c", script)
	}
	const root = "sudo -n /usr/local/sbin/devbox-root "
	sh(root + "session-net 5 && " + root + "session-net 5 && " + root + "session-net 70")
	serve := func(n, says string) {
		docker(t, "exec", "-d", "-u", "dev", vm, "sh", "-c", root+"session-enter "+n+" socat TCP-LISTEN:3000,fork,reuseaddr SYSTEM:'echo "+says+"'")
	}
	serve("5", "five")
	serve("70", "seventy")
	ask := func(from, address string) string {
		return sh(from + " sh -c 'for i in 1 2 3 4 5 6 7 8 9 10; do socat -T1 - TCP:" + address + ",connect-timeout=1 </dev/null 2>/dev/null && exit; sleep 0.1; done; echo nobody'")
	}
	for _, c := range [][3]string{
		{root + "session-enter 5", "127.0.0.1:3000", "five"},
		{root + "session-enter 70", "127.0.0.1:3000", "seventy"},
		{"", "10.201.0.22:3000", "five"},
		{"", "10.201.1.26:3000", "seventy"},
		{"", "127.0.0.1:3000", "nobody"},
		{root + "session-enter 5", "10.201.1.26:3000", "nobody"},
	} {
		if got := ask(c[0], c[1]); got != c[2] {
			t.Errorf("%s from %q: %q, not %q", c[1], c[0], got, c[2])
		}
	}
	// The program has the terminal and nothing of root's: no sudo stays above it, and a way out.
	got := sh(root + `session-enter 5 sh -c 'id -un; grep CapEff /proc/self/status; cat /proc/$PPID/comm; [ -d /sys/fs/cgroup ] && echo; ip route'`)
	if !strings.HasPrefix(got, "dev\nCapEff:\t0000000000000000\n") || strings.Contains(got, "sudo") || !strings.Contains(got, "default via 10.201.0.21") {
		t.Errorf("a program there: %s", got)
	}
	sh(root + "session-net-remove 5 && " + root + "session-net-remove 5")
	if left := sh("pgrep -af five || true; ip -o link show dvo5 2>&1 || true"); strings.Contains(left, "TCP-LISTEN") || !strings.Contains(left, "does not exist") {
		t.Errorf("after it: %s", left)
	}
	if got := ask(root+"session-enter 70", "127.0.0.1:3000"); got != "seventy" {
		t.Errorf("the other session: %q", got)
	}
}

const devOrigin = "https://dev.example.com"

// ask is a request of the page's, signed in with cookies.
func (e *env) ask(method, path string, cookies []*http.Cookie, v, into any) (int, []*http.Cookie) {
	e.t.Helper()
	var in io.Reader = http.NoBody
	if v != nil {
		data, _ := json.Marshal(v)
		in = bytes.NewReader(data)
	}
	req, _ := http.NewRequest(method, "http://"+e.httpAddr+"/api/v1/"+path, in)
	req.Host = "dev.example.com"
	req.Header.Set("Origin", devOrigin)
	req.Header.Set("User-Agent", "Mozilla/5.0 (Macintosh) Version/26.0 Safari/605.1.15")
	if v != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	for _, c := range cookies {
		req.AddCookie(c)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		e.t.Fatal(err)
	}
	defer resp.Body.Close()
	data, _ := io.ReadAll(resp.Body)
	if into != nil && resp.StatusCode/100 == 2 {
		if err := json.Unmarshal(data, into); err != nil {
			e.t.Fatalf("%s %s: %v: %s", method, path, err, data)
		}
	} else if resp.StatusCode/100 != 2 && into != nil {
		e.t.Fatalf("%s %s: %d %s", method, path, resp.StatusCode, data)
	}
	return resp.StatusCode, resp.Cookies()
}

// signIn makes the first passkey, from a link of `devbox passkey`.
func (e *env) signIn() []*http.Cookie {
	e.t.Helper()
	const key = "FAKE-link-key"
	sum := sha256.Sum256([]byte(key))
	link, _ := json.Marshal(gateway.PasskeyLink{V: 1, Hash: hex.EncodeToString(sum[:]), Until: time.Now().Add(10 * time.Minute).UnixMilli()})
	if err := os.WriteFile(filepath.Join(e.etc, "passkey.json"), link, 0o644); err != nil {
		e.t.Fatal(err)
	}
	waitFor(e.t, "the link", 20*time.Second, func() bool { return strings.Contains(e.logs.String(), "`devbox passkey` was taken") })
	code, holder := e.ask(http.MethodPost, "auth/link/"+key, nil, nil, nil)
	if code != http.StatusOK {
		e.t.Fatalf("the link: %d", code)
	}
	var asked struct{ Challenge string }
	e.ask(http.MethodGet, "auth/passkey", nil, nil, &asked)
	made := authenticator.New(authenticator.ES256, "example.com", devOrigin).Create(asked.Challenge)
	made["challenge"] = asked.Challenge
	code, in := e.ask(http.MethodPut, "auth/passkey", holder, made, nil)
	if code != http.StatusOK {
		e.t.Fatalf("no passkey: %d", code)
	}
	return in
}

// page is a terminal as a page has it.
type page struct {
	ws  *websocket.Conn
	mu  sync.Mutex
	out bytes.Buffer
}

func (e *env) page(id string, in []*http.Cookie) *page {
	e.t.Helper()
	header := http.Header{"Origin": {devOrigin}}
	for _, c := range in {
		header.Add("Cookie", c.Name+"="+c.Value)
	}
	ctx, stop := context.WithCancel(context.Background())
	e.t.Cleanup(stop)
	ws, _, err := websocket.Dial(ctx, "ws://"+e.httpAddr+"/api/v1/sessions/"+id+"/terminal?cols=100&rows=30", &websocket.DialOptions{HTTPHeader: header, Host: "dev.example.com"})
	if err != nil {
		e.t.Fatal(err)
	}
	ws.SetReadLimit(1 << 24)
	p := &page{ws: ws}
	go func() {
		for {
			kind, data, err := ws.Read(ctx)
			if err != nil {
				return
			}
			if kind == websocket.MessageBinary && len(data) > 0 {
				p.mu.Lock()
				if data[0] == 1 {
					p.out.Reset()
				}
				p.out.Write(data[1:])
				p.mu.Unlock()
			}
		}
	}()
	return p
}

func (p *page) shows(text string) bool {
	p.mu.Lock()
	defer p.mu.Unlock()
	return strings.Contains(p.out.String(), text)
}

// The whole way: a page signs in at the gateway, which puts devrexd into the devbox; two agents
// work on copies of one repository, each with its own localhost; a terminal answers; and all of it
// is there again after the devbox slept.
func TestDevRexFromThePageToTheTerminal(t *testing.T) {
	t.Parallel()
	dir := t.TempDir()
	build := func(name, from string) string {
		out := filepath.Join(dir, name)
		cmd := exec.Command("go", "build", "-o", out, from)
		cmd.Env = append(os.Environ(), "CGO_ENABLED=0")
		if text, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%v: %s", err, text)
		}
		return out
	}
	e := startFor(t, "", build("devbox-gateway", "../../cmd/devbox-gateway"))
	docker(t, "cp", build("claude", "../fakes/claude/program"), e.vm+":/usr/local/bin/claude")
	docker(t, "exec", "-u", "dev", "-e", "HOME=/home/dev", e.vm, "sh", "-ec", `
git config --global user.name dev; git config --global user.email dev@example.com
mkdir -p ~/code; git init -q --bare -b main ~/github.git; git init -q -b main ~/code/app; cd ~/code/app
echo "# app" >README.md; git add .; git commit -qm First; git remote add origin ~/github.git; git push -q -u origin main; git remote set-head origin main`)
	t.Cleanup(func() {
		if t.Failed() {
			out, _ := exec.Command("docker", "exec", e.vm, "sh", "-c", "tail -n 40 /tmp/devrexd.log; ps axf -o pid,user,args | cut -c1-160; curl -s --unix-socket /run/user/1000/devrexd.sock http://d/sessions").CombinedOutput()
			t.Logf("devrexd: %s", out)
		}
	})
	in := e.signIn()
	begin := func(s devapi.Start) string {
		t.Helper()
		var made struct{ ID string }
		waitFor(t, "devrexd", 60*time.Second, func() bool { code, _ := e.ask(http.MethodGet, "sessions", in, nil, nil); return code == http.StatusOK })
		e.ask(http.MethodPost, "sessions", in, s, &made)
		return made.ID
	}
	session := func(id string) devapi.Session {
		var s devapi.Session
		e.ask(http.MethodGet, "sessions/"+id, in, nil, &s)
		return s
	}
	server := func(says string) string {
		return "run (socat TCP-LISTEN:3000,fork,reuseaddr SYSTEM:'echo " + says + "' >/dev/null 2>&1 &) ; sleep 0.5; socat -T2 - TCP:127.0.0.1:3000 >said </dev/null; cat said\nsay done"
	}
	one := begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: server("one")})
	two := begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: server("two")})
	for id, says := range map[string]string{one: "one", two: "two"} {
		waitFor(t, "an agent to be done", 60*time.Second, func() bool { return session(id).State == devapi.Idle })
		if got := docker(t, "exec", e.vm, "cat", "/home/dev/work/"+id[:8]+"/app/said"); got != says {
			t.Errorf("on its localhost %s found %q", says, got)
		}
	}
	plain := begin(devapi.Start{Agent: devapi.Plain})
	waitFor(t, "its terminal", 20*time.Second, func() bool { return session(plain).Title != "" })
	p := e.page(plain, in)
	_ = p.ws.Write(context.Background(), websocket.MessageBinary, []byte("echo it-''works $((6*7))\r"))
	waitFor(t, "the terminal's answer", 20*time.Second, func() bool { return p.shows("it-works 42") })

	e.sleep()
	if code, _ := e.ask(http.MethodPost, "power/wake", in, nil, nil); code != http.StatusAccepted {
		t.Fatalf("the wake: %d", code)
	}
	waitFor(t, "the wake", 60*time.Second, func() bool { return e.status().Phase == gateway.PhaseIdle && e.status().VM == gateway.VMRunning })
	again := e.page(plain, in)
	waitFor(t, "what the terminal had", 20*time.Second, func() bool { return again.shows("it-works 42") })
	if s := session(one); s.State != devapi.Idle || s.Title == "" {
		t.Errorf("the agent's session after the sleep: %+v", s)
	}
}
