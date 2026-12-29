//go:build container

package container_test

import (
	"io"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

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

// The standing test of a sleep that holds: a devbox left alone goes to sleep by itself and
// stays asleep for five minutes, with everything a server does by itself still going on:
//
//   - a terminal of Rex's, open with a shell at its prompt;
//   - Beszel's hub through its relay: a question to the metrics agent's port in the VM every
//     minute, past the gateway;
//   - Uptime Kuma: the gateway's health and the editor's page, every 20 s;
//   - moi's daemon and the update timer: the gateway's status read, and its configuration
//     written again as it is, every minute.
//
// Then a press still wakes it.
func TestADevboxLeftAloneSleepsAndStaysAsleepForFiveMinutes(t *testing.T) {
	t.Parallel()
	e := startWith(t, "[sleep]\nidle = \"1m\"\nmin_up = \"1m\"\n")
	e.devbox()
	if out, err := e.rex("new"); err != nil {
		t.Fatalf("rex new: %q, %v", out, err)
	}
	docker(t, "exec", "-d", e.vm, "socat", "TCP-LISTEN:"+metricsPort+",fork,reuseaddr", `SYSTEM:printf "SSH-2.0-beszel_0.21.2\r\n"`)
	_, agentPort, _ := net.SplitHostPort(docker(t, "port", e.vm, metricsPort+"/tcp"))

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
	e.wake()
	if status, _ := e.incus.Instance("devbox"); status != "Running" {
		t.Errorf("after a press Incus says %s", status)
	}
}
