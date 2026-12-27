//go:build container

package container_test

import (
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// rexOfAComputer runs the real Rex client as Rex on a computer reaches a server: `ssh` to the
// host with a forward of the Rex server's socket, through the gateway.
func (e *env) rexOfAComputer(args ...string) (string, error) {
	full := append([]string{"exec", "-u", "dev", "-e", "HOME=/home/dev", e.client, "rex", "-S", "ssh://dev@devbox", "--autostart=false", "--timeout", "30s"}, args...)
	out, err := exec.Command("docker", full...).CombinedOutput()
	return string(out), err
}

// inClient starts a shell script in the client container, as the user, that runs until the
// container goes.
func (e *env) inClient(script string) {
	e.t.Helper()
	docker(e.t, "exec", "-d", "-u", "dev", "-e", "HOME=/home/dev", e.client, "sh", "-c", script)
}

// shell opens a Rex terminal with a shell at its prompt, sized as an app sizes it, and returns
// the session, the terminal and the size request an app repeats.
func (e *env) shell() (session, block, size string) {
	e.t.Helper()
	waitFor(e.t, "Rex through its forward", 30*time.Second, func() bool {
		_, err := e.rexOfAComputer("session", "ls")
		return err == nil
	})
	out, err := e.rexOfAComputer("new", "--json")
	if err != nil {
		e.t.Fatalf("rex new: %q, %v", out, err)
	}
	var made struct {
		Session string `json:"session_id"`
		Windows []struct {
			Blocks []string `json:"block_ids"`
		} `json:"initial_windows"`
	}
	if err := json.Unmarshal([]byte(out), &made); err != nil || len(made.Windows) != 1 || len(made.Windows[0].Blocks) != 1 {
		e.t.Fatalf("rex new: %q, %v", out, err)
	}
	session, block = made.Session, made.Windows[0].Blocks[0]
	size = fmt.Sprintf(`{"session_id":%q,"block_id":%q,"args":{"columns":100,"rows":30}}`, session, block)
	if out, err := e.rexOfAComputer("api", "call", "-s", session, "com.superlogical.terminal.resize", size); err != nil {
		e.t.Fatalf("the client's size: %q, %v", out, err)
	}
	waitFor(e.t, "the shell's prompt", 20*time.Second, func() bool {
		rows := e.shows(block)
		return rows[len(rows)-1] == "dev$"
	})
	return session, block, size
}

// decisions is what the gateway decided, from its journal.
func (e *env) decisions() string {
	var lines []string
	for _, line := range strings.Split(e.logs.String(), "\n") {
		if strings.Contains(line, "decision: ") || strings.Contains(line, "idle countdown restarted") {
			lines = append(lines, line)
		}
	}
	return strings.Join(lines, "\n")
}

// ARCHITECTURE.md § The gateway's SSH server, What counts as the user: Rex on a computer
// reaches the Rex server through a forward of its socket, and what the client asks there by
// itself (here: the size of its terminal, again and again, as an app does when something is
// drawn in one) is never the user working. Well over the threshold of a minute's traffic goes
// through, and the countdown does not restart.
func TestWhatTheRexClientOfAComputerSendsByItselfIsNotTheOwnerWorking(t *testing.T) {
	t.Parallel()
	e := start(t)
	e.devbox()
	e.rexClient()
	session, _, size := e.shell()

	// It is the forward that carries it: no `rex __internal dial-stdio` runs in the VM while a
	// client is connected.
	e.inClient(`exec rex -S ssh://dev@devbox --autostart=false events --all --json >/dev/null 2>&1`)
	waitFor(t, "the client's events connection", 20*time.Second, func() bool {
		out, _ := exec.Command("docker", "exec", e.vm, "sh", "-c", "grep -c 'control opened' /tmp/rex.log").Output()
		return strings.TrimSpace(string(out)) != "" && strings.TrimSpace(string(out)) != "0"
	})
	if out, _ := exec.Command("docker", "exec", e.vm, "pgrep", "-f", "dial-stdio").Output(); len(out) != 0 {
		t.Fatalf("the Rex client of a computer came through dial-stdio, not a forward of the socket: %s", out)
	}

	began := time.Now()
	for range 40 {
		if out, err := e.rexOfAComputer("api", "call", "-s", session, "com.superlogical.terminal.resize", size); err != nil {
			t.Fatalf("the client's size: %q, %v", out, err)
		}
	}
	// One whole minute of the gateway's, so that the bucket these bytes are in has closed.
	time.Sleep(time.Until(began.Add(65 * time.Second)))
	if got := e.decisions(); strings.Contains(got, "forwarded port") {
		t.Errorf("what the Rex client sent by itself restarted the countdown:\n%s", got)
	}
}

// The standing test of a sleep that holds: a devbox left alone goes to sleep by itself and
// stays asleep for five minutes, with everything a server does by itself still going on:
//
//   - Rex on a computer, left open with a terminal: its events connection, and its requests
//     every few seconds, over its forward of the Rex server's socket; asleep, its reconnects;
//   - the Rex app of a phone, the same over `rex __internal dial-stdio`;
//   - Beszel's hub through its relay: a question to the metrics agent's port in the VM every
//     minute, past the gateway;
//   - Uptime Kuma: the gateway's health and the editor's page, every 20 s;
//   - moi's daemon and the update timer: the gateway's status read, and its configuration
//     written again as it is, every minute.
//
// Then a key in a terminal still wakes it.
func TestADevboxLeftAloneSleepsAndStaysAsleepForFiveMinutes(t *testing.T) {
	t.Parallel()
	e := startWith(t, "[sleep]\nidle = \"1m\"\nmin_up = \"1m\"\n")
	e.devbox()
	e.rexClient()
	session, _, size := e.shell()
	docker(t, "exec", "-d", e.vm, "socat", "TCP-LISTEN:"+metricsPort+",fork,reuseaddr", `SYSTEM:printf "SSH-2.0-beszel_0.21.2\r\n"`)
	_, agentPort, _ := net.SplitHostPort(docker(t, "port", e.vm, metricsPort+"/tcp"))

	computer := "rex -S ssh://dev@devbox --autostart=false --timeout 20s"
	e.inClient(`while :; do ` + computer + ` events --all --json; sleep 2; done >/dev/null 2>&1`)
	e.inClient(`while :; do ` + computer + ` api call -s ` + session + ` com.superlogical.terminal.resize '` + size + `'; ` + computer + ` session ls; sleep 3; done >/dev/null 2>&1`)
	e.inClient(`while :; do rex -S unix:///tmp/rex/bridge.sock --autostart=false --timeout 20s session ls; sleep 10; done >/dev/null 2>&1`)

	stop := make(chan struct{})
	t.Cleanup(func() { close(stop) })
	every := func(d time.Duration, what func()) {
		go func() {
			ticker := time.NewTicker(d)
			defer ticker.Stop()
			for {
				what()
				select {
				case <-stop:
					return
				case <-ticker.C:
				}
			}
		}()
	}
	web := &http.Client{Timeout: 10 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	get := func(path string) {
		request, _ := http.NewRequest(http.MethodGet, "http://"+e.httpAddr+path, nil)
		request.Host = "code.example.com"
		if resp, err := web.Do(request); err == nil {
			_, _ = io.Copy(io.Discard, resp.Body)
			_ = resp.Body.Close()
		}
	}
	every(20*time.Second, func() { get("/__devbox/health"); get("/") })
	config := filepath.Join(e.etc, "gateway.toml")
	every(time.Minute, func() {
		get("/__devbox/status")
		if text, err := os.ReadFile(config); err == nil {
			_ = os.WriteFile(config, text, 0o644)
		}
		// The hub's question: the agent greets a connection before any key.
		if conn, err := net.DialTimeout("tcp", "127.0.0.1:"+agentPort, 5*time.Second); err == nil {
			_ = conn.SetDeadline(time.Now().Add(5 * time.Second))
			_, _ = conn.Read(make([]byte, 64))
			_ = conn.Close()
		}
	})

	asleep := func() bool {
		status, _ := e.incus.Instance("devbox")
		return status == "Stopped" && docker(t, "inspect", "-f", "{{.State.Paused}}", e.vm) == "true"
	}
	waitFor(t, "the devbox to go to sleep by itself:\n"+e.decisions(), 6*time.Minute, func() bool {
		return strings.Contains(e.logs.String(), "decision: asleep (memory saved): idle") && asleep()
	})
	for began := time.Now(); time.Since(began) < 5*time.Minute; time.Sleep(time.Second) {
		if !asleep() || strings.Contains(e.logs.String(), "it woke again") {
			t.Fatalf("the devbox did not stay asleep (%s after it slept):\n%s", time.Since(began).Round(time.Second), e.decisions())
		}
	}
	held := strings.Count(e.logs.String(), "tried to reconnect: it stays asleep until you wake it, in a terminal or DevRex")
	if held == 0 {
		t.Errorf("no reconnect of Rex was held while it slept:\n%s", e.decisions())
	}
	e.wakeFromTerminal()
	waitFor(t, "the devbox awake after a key in a terminal", 60*time.Second, func() bool {
		status, _ := e.incus.Instance("devbox")
		return status == "Running"
	})
}
