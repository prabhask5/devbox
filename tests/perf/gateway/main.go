// Command gateway measures the gateway's performance budgets on
// loopback against a fake Incus and a fake VM, and appends the results to the file
// tests/perf/run.sh prints. Each result is the median of five runs.
package main

import (
	"bufio"
	"bytes"
	"compress/gzip"
	"context"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/internal/sys"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
	"github.com/prabhask5/devbox/tests/fakes/owner"
	"github.com/prabhask5/devbox/tests/fakes/sshd"
	"github.com/prabhask5/devbox/tests/fakes/vmcmd"
	"github.com/prabhask5/devbox/tests/fakes/wsecho"
)

const runs = 5

func main() {
	out := flag.String("out", "target/budgets/measured.toml", "file to append `metric = value` lines to")
	binary := flag.String("gateway", "", "path of a devbox-gateway binary, for the idle measurement")
	idleFor := flag.Duration("idle", time.Minute, "how long to watch the idle gateway")
	flag.Parse()
	if err := measure(*out, *binary, *idleFor); err != nil {
		fmt.Fprintln(os.Stderr, "perf:", err)
		os.Exit(1)
	}
}

func measure(out, binary string, idleFor time.Duration) error {
	env, err := newEnvironment()
	if err != nil {
		return err
	}
	defer env.close()
	results := map[string]float64{}

	// Added latency: the same requests through the gateway and straight to the upstream.
	var p50, p99, ws []float64
	for range runs {
		direct := latencies(env.upstream, env.cookie, 4000)
		proxied := latencies(env.gatewayAddr, env.cookie, 4000)
		p50 = append(p50, ms(percentile(proxied, 50)-percentile(direct, 50)))
		p99 = append(p99, ms(percentile(proxied, 99)-percentile(direct, 99)))
		directWS, err := echoLatencies(env.upstream, env.cookie, 2000)
		if err != nil {
			return err
		}
		proxiedWS, err := echoLatencies(env.gatewayAddr, env.cookie, 2000)
		if err != nil {
			return err
		}
		ws = append(ws, ms(percentile(proxiedWS, 99)-percentile(directWS, 99)))
	}
	results["gateway_proxy_p50_ms"] = max(0, median(p50))
	results["gateway_proxy_p99_ms"] = max(0, median(p99))
	results["gateway_ws_p99_ms"] = max(0, median(ws))

	var throughput []float64
	for range runs {
		throughput = append(throughput, requestsPerSecond(env.gatewayAddr, env.cookie, 64, 2*time.Second))
	}
	results["gateway_throughput_rps"] = median(throughput)

	var wake []float64
	for range runs {
		<-env.gateway.Sleep("perf", false)
		began := time.Now()
		<-env.gateway.RequestWake("perf", "the benchmark")
		wake = append(wake, ms(time.Since(began)))
	}
	results["wake_overhead_ms"] = median(wake)
	env.close()

	size, err := bootScreen("internal/site/app.gen")
	if err != nil {
		return err
	}
	results["boot_screen_kb_gzip"] = size

	if binary != "" {
		rss, cpu, err := idle(binary, idleFor)
		if err != nil {
			return err
		}
		results["gateway_idle_rss_mb"], results["gateway_idle_cpu_percent"] = rss, cpu
	}

	if err := os.MkdirAll(filepath.Dir(out), 0o755); err != nil {
		return err
	}
	file, err := os.OpenFile(out, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644)
	if err != nil {
		return err
	}
	defer file.Close()
	for _, metric := range slices.Sorted(func(yield func(string) bool) {
		for name := range results {
			if !yield(name) {
				return
			}
		}
	}) {
		line := fmt.Sprintf("%s = %s\n", metric, strconv.FormatFloat(results[metric], 'f', 3, 64))
		fmt.Print(line)
		if _, err := file.WriteString(line); err != nil {
			return err
		}
	}
	return file.Close()
}

// bootScreen is what a browser loads before the boot screen shows, in KiB as it travels: the page,
// its scripts and styles. Fonts come after it.
func bootScreen(dir string) (float64, error) {
	page, err := os.ReadFile(filepath.Join(dir, "index.html"))
	if err != nil {
		return 0, err
	}
	files := []string{"index.html"}
	for _, found := range regexp.MustCompile(`(?:src|href)="\./(assets/[^"]+)"`).FindAllStringSubmatch(string(page), -1) {
		files = append(files, found[1])
	}
	front, _ := filepath.Glob(filepath.Join(dir, "assets", "front-*.js"))
	if len(front) != 1 || len(files) < 3 {
		return 0, fmt.Errorf("the boot screen's files: %v %v", files, front)
	}
	total := 0
	for _, file := range append(files, "assets/"+filepath.Base(front[0])) {
		data, err := os.ReadFile(filepath.Join(dir, file))
		if err != nil {
			return 0, err
		}
		var compressed bytes.Buffer
		writer, _ := gzip.NewWriterLevel(&compressed, gzip.BestCompression)
		_, _ = writer.Write(data)
		_ = writer.Close()
		total += compressed.Len()
	}
	return float64(total) / 1024, nil
}

func ms(d time.Duration) float64 { return float64(d) / float64(time.Millisecond) }

func median(values []float64) float64 {
	sorted := slices.Sorted(slices.Values(values))
	return sorted[len(sorted)/2]
}

func percentile(sorted []time.Duration, p int) time.Duration {
	return sorted[min(len(sorted)-1, len(sorted)*p/100)]
}

// environment is a gateway in this process in front of a fake VM.
type environment struct {
	dir         string
	incus       *incusfake.Server
	vm          *http.Server
	vmSSH       *sshd.Server
	upstream    string // host:port of the fake VM
	gateway     *gateway.Gateway
	gatewayAddr string
	cookie      string // of somebody who is signed in at the editor's address
	devrexd     *http.Server
	stop        context.CancelFunc
	stopped     chan error
	closed      bool
}

// fakeVM answers as code-server: a health check, a login, a 1 KiB page and a WebSocket echo.
func fakeVM() http.Handler {
	page := []byte(strings.Repeat("x", 1024))
	mux := http.NewServeMux()
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) { _, _ = io.WriteString(w, "ok") })
	mux.HandleFunc("GET /page", func(w http.ResponseWriter, _ *http.Request) { _, _ = w.Write(page) })
	mux.HandleFunc("GET /ws", wsecho.ServeEcho)
	mux.HandleFunc("POST /login", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Set-Cookie", "code-server-session=FAKE-session")
		w.WriteHeader(http.StatusFound)
	})
	return mux
}

// get loads path as somebody signed in, and reads the answer to its end.
func get(client *http.Client, address, cookie string) (int, error) {
	req, err := http.NewRequestWithContext(context.Background(), http.MethodGet, address, http.NoBody)
	if err != nil {
		return 0, err
	}
	req.Host = "code.example.com"
	req.Header.Set("Cookie", "devbox_in="+cookie)
	resp, err := client.Do(req)
	if err != nil {
		return 0, err
	}
	_, _ = io.Copy(io.Discard, resp.Body)
	return resp.StatusCode, resp.Body.Close()
}

// writeConfig writes the gateway's files; vmSSH is the VM's sshd, or nil for none.
func writeConfig(dir, vmAddr string, vmSSH *sshd.Server) error {
	_, port, _ := net.SplitHostPort(vmAddr)
	config := fmt.Sprintf("version = 1\nuser = \"dev\"\n[vm]\naddress = \"127.0.0.1\"\ncode_port = %s\n[http]\nhost = \"code.example.com\"\n", port)
	if vmSSH != nil {
		_, sshPort, _ := net.SplitHostPort(vmSSH.Addr())
		config = strings.Replace(config, "[http]", fmt.Sprintf("ssh_port = %s\nssh_host_key = %q\n[http]", sshPort, vmSSH.HostKey()), 1)
	}
	if err := os.MkdirAll(filepath.Join(dir, "etc"), 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(dir, "etc", "gateway.toml"), []byte(config), 0o644); err != nil {
		return err
	}
	return os.WriteFile(filepath.Join(dir, "etc", "dev.json"), []byte(`{"v":1,"host":"dev.example.com","code":"code.example.com","party":"example.com"}`), 0o644)
}

func newEnvironment() (*environment, error) {
	dir, err := os.MkdirTemp("", "dbx-perf-")
	if err != nil {
		return nil, err
	}
	env := &environment{dir: dir}
	if env.incus, err = incusfake.Start(filepath.Join(dir, "incus.sock")); err != nil {
		return nil, err
	}
	env.incus.SetInstance("devbox", "Running", false)

	var listen net.ListenConfig
	vmListener, err := listen.Listen(context.Background(), "tcp", "127.0.0.1:0")
	if err != nil {
		return nil, err
	}
	env.upstream = vmListener.Addr().String()
	env.vm = &http.Server{Handler: fakeVM(), ReadHeaderTimeout: time.Minute}
	go env.vm.Serve(vmListener)
	// The VM's sshd, with what the gateway runs in it (`rex server status`, `devbox wake`), so
	// that a wake measures the gateway's own work on each phase.
	if env.vmSSH, err = sshd.New("dev", dir); err != nil {
		return nil, err
	}
	if err := vmcmd.Install(env.vmSSH, nil); err != nil {
		return nil, err
	}
	if err := env.vmSSH.AuthorizeGateway(filepath.Join(dir, "state", "ssh")); err != nil {
		return nil, err
	}
	if err := writeConfig(dir, env.upstream, env.vmSSH); err != nil {
		return nil, err
	}
	sshListener, err := listen.Listen(context.Background(), "tcp", "127.0.0.1:0")
	if err != nil {
		return nil, err
	}

	gatewayListener, err := listen.Listen(context.Background(), "tcp", "127.0.0.1:0")
	if err != nil {
		return nil, err
	}
	env.gatewayAddr = gatewayListener.Addr().String()
	// devrexd in the VM, as far as a wake waits for it.
	socket := filepath.Join(dir, "devrexd.sock")
	inside, err := listen.Listen(context.Background(), "unix", socket)
	if err != nil {
		return nil, err
	}
	env.devrexd = &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/ready" {
			http.NotFound(w, r)
		}
	}), ReadHeaderTimeout: time.Minute}
	go env.devrexd.Serve(inside)
	env.gateway = gateway.New(gateway.Options{
		Devrexd:   socket,
		ConfigDir: filepath.Join(dir, "etc"), StateDir: filepath.Join(dir, "state"), IncusSocket: env.incus.Socket(), Version: "perf",
		HTTP: gatewayListener, SSH: sshListener, FS: sys.OS(), Clock: sys.SystemClock(), Timings: gateway.DefaultTimings(),
		Log: slog.New(slog.DiscardHandler),
	})
	ctx, cancel := context.WithCancel(context.Background())
	env.stop, env.stopped = cancel, make(chan error, 1)
	go func() { env.stopped <- env.gateway.Run(ctx) }()

	in, err := owner.SignIn(filepath.Join(dir, "etc", "passcode.json"), "http://"+env.gatewayAddr)
	if err != nil {
		return nil, err
	}
	if env.cookie, err = owner.Editor("http://"+env.gatewayAddr, in); err != nil {
		return nil, err
	}

	// Wait until the gateway has seen the running VM and proxies.
	deadline := time.Now().Add(10 * time.Second)
	for time.Now().Before(deadline) {
		if code, err := get(http.DefaultClient, "http://"+env.gatewayAddr+"/page", env.cookie); err == nil && code == http.StatusOK {
			return env, nil
		}
		time.Sleep(20 * time.Millisecond)
	}
	env.close()
	return nil, fmt.Errorf("the gateway did not start proxying")
}

func (e *environment) close() {
	if e.closed {
		return
	}
	e.closed = true
	e.stop()
	<-e.stopped
	_ = e.vm.Close()
	_ = e.devrexd.Close()
	e.vmSSH.Close()
	e.incus.Close()
	_ = os.RemoveAll(e.dir)
}

// latencies times n sequential GETs over one connection and returns them sorted.
func latencies(addr, cookie string, n int) []time.Duration {
	client := &http.Client{Transport: &http.Transport{MaxIdleConnsPerHost: 1}}
	defer client.CloseIdleConnections()
	load := func() { _, _ = get(client, "http://"+addr+"/page", cookie) }
	for range 200 { // warm the connection and the caches
		load()
	}
	times := make([]time.Duration, n)
	for i := range times {
		began := time.Now()
		load()
		times[i] = time.Since(began)
	}
	slices.Sort(times)
	return times
}

// echoLatencies times n WebSocket echoes over one connection and returns them sorted.
func echoLatencies(addr, cookie string, n int) ([]time.Duration, error) {
	conn, err := (&net.Dialer{}).DialContext(context.Background(), "tcp", addr)
	if err != nil {
		return nil, err
	}
	defer conn.Close()
	if _, err := io.WriteString(conn, strings.TrimSuffix(wsecho.Handshake("code.example.com", "/ws"), "\r\n")+"Cookie: devbox_in="+cookie+"\r\n\r\n"); err != nil {
		return nil, err
	}
	reader := bufio.NewReader(conn)
	resp, err := http.ReadResponse(reader, nil)
	if err != nil {
		return nil, err
	}
	if resp.StatusCode != http.StatusSwitchingProtocols {
		return nil, fmt.Errorf("websocket upgrade: %s", resp.Status)
	}
	payload := []byte(strings.Repeat("k", 64))
	echo := func() error {
		if err := wsecho.WriteFrame(conn, wsecho.Text, payload, true); err != nil {
			return err
		}
		_, _, err := wsecho.ReadFrame(reader)
		return err
	}
	for range 200 {
		if err := echo(); err != nil {
			return nil, err
		}
	}
	times := make([]time.Duration, n)
	for i := range times {
		began := time.Now()
		if err := echo(); err != nil {
			return nil, err
		}
		times[i] = time.Since(began)
	}
	slices.Sort(times)
	return times, nil
}

// requestsPerSecond drives the gateway from several connections at once.
func requestsPerSecond(addr, cookie string, connections int, duration time.Duration) float64 {
	client := &http.Client{Transport: &http.Transport{MaxIdleConnsPerHost: connections}}
	defer client.CloseIdleConnections()
	var done atomic.Int64
	var workers sync.WaitGroup
	deadline := time.Now().Add(duration)
	began := time.Now()
	for range connections {
		workers.Add(1)
		go func() {
			defer workers.Done()
			for time.Now().Before(deadline) {
				if code, err := get(client, "http://"+addr+"/page", cookie); err == nil && code == http.StatusOK {
					done.Add(1)
				}
			}
		}()
	}
	workers.Wait()
	return float64(done.Load()) / time.Since(began).Seconds()
}

// idle runs the gateway binary against a fake Incus and a fake VM with nobody using it, and
// returns its resident memory in MiB and its CPU use in percent of one core.
func idle(binary string, watch time.Duration) (rssMiB, cpuPercent float64, err error) {
	dir, err := os.MkdirTemp("", "dbx-perf-")
	if err != nil {
		return 0, 0, err
	}
	defer os.RemoveAll(dir)
	incus, err := incusfake.Start(filepath.Join(dir, "incus.sock"))
	if err != nil {
		return 0, 0, err
	}
	defer incus.Close()
	incus.SetInstance("devbox", "Running", false)
	var listen net.ListenConfig
	vmListener, err := listen.Listen(context.Background(), "tcp", "127.0.0.1:0")
	if err != nil {
		return 0, 0, err
	}
	vm := &http.Server{Handler: fakeVM(), ReadHeaderTimeout: time.Minute}
	go vm.Serve(vmListener)
	defer vm.Close()
	if err := writeConfig(dir, vmListener.Addr().String(), nil); err != nil {
		return 0, 0, err
	}

	cmd := exec.CommandContext(context.Background(), binary, "--config-dir", filepath.Join(dir, "etc"), "--state-dir", filepath.Join(dir, "state"),
		"--incus-socket", incus.Socket(), "--listen", "127.0.0.1:0", "--ssh-listen", "off")
	if err := cmd.Start(); err != nil {
		return 0, 0, err
	}
	// What it is idle at, and not what it takes to start.
	time.Sleep(3 * time.Second)
	began, before := time.Now(), ticks(cmd.Process.Pid)
	time.Sleep(watch)
	after := ticks(cmd.Process.Pid)
	rss, err := exec.CommandContext(context.Background(), "ps", "-o", "rss=", "-p", strconv.Itoa(cmd.Process.Pid)).Output()
	if err != nil {
		_ = cmd.Process.Kill()
		return 0, 0, fmt.Errorf("ps: %w", err)
	}
	wall := time.Since(began)
	if err := cmd.Process.Signal(syscall.SIGTERM); err != nil {
		return 0, 0, err
	}
	if err := cmd.Wait(); err != nil {
		return 0, 0, fmt.Errorf("the gateway did not stop cleanly: %w", err)
	}
	kib, err := strconv.ParseFloat(strings.TrimSpace(string(rss)), 64)
	if err != nil {
		return 0, 0, fmt.Errorf("ps: %w", err)
	}
	return kib / 1024, 100 * (after - before).Seconds() / wall.Seconds(), nil
}

// ticks is the processor time a process has used, from /proc: on Linux a tick is 10 ms.
func ticks(pid int) time.Duration {
	data, err := os.ReadFile(fmt.Sprintf("/proc/%d/stat", pid))
	if err != nil {
		return 0
	}
	fields := strings.Fields(string(data[bytes.LastIndexByte(data, ')')+1:]))
	user, _ := strconv.Atoi(fields[11])
	system, _ := strconv.Atoi(fields[12])
	return time.Duration(user+system) * 10 * time.Millisecond
}
