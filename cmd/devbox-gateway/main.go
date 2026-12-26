// Command devbox-gateway is the front door for the editor and SSH:
// it proxies to the VM, wakes it, shows the boot screen and puts it to sleep when idle.
package main

import (
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"runtime/debug"
	"syscall"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/config"
	"github.com/prabhask5/devbox/internal/devrexd"
	"github.com/prabhask5/devbox/internal/gateway"
	"github.com/prabhask5/devbox/internal/sys"
)

// exitUsage is the exit code for a command line the gateway does not understand.
const exitUsage = 2

// version is the commit the binary was built from, set at build time.
var version = "dev"

func main() {
	// In devbox the same program is devrexd, by the name of its file: what Rex starts in a terminal
	// is told another name ("-devrexd", as a login shell is).
	if filepath.Base(self()) == devrexd.Name {
		os.Exit(devrexd.Main(version, os.Args[1:]))
	}
	os.Exit(run(os.Args[1:]))
}

func run(args []string) int {
	if len(args) > 0 && args[0] == "probe-key" {
		return probeKey(args[1:], os.Stdout)
	}
	check := len(args) > 0 && args[0] == "healthcheck"
	if check {
		args = args[1:]
	}
	flags := flag.NewFlagSet("devbox-gateway", flag.ContinueOnError)
	configDir := flags.String("config-dir", "/etc/devbox", "directory holding gateway.toml, secrets.toml and ntfy.toml")
	stateDir := flags.String("state-dir", "/var/lib/devbox/gateway", "directory for wake history and other state")
	incusSocket := flags.String("incus-socket", "/var/lib/incus/unix.socket", "the Incus unix socket")
	listen := flags.String("listen", "", "HTTP listen address (default: http.listen from the config, or 127.0.0.1:8080)")
	sshListen := flags.String("ssh-listen", "", `SSH proxy listen address (default: ssh.listen from the config, or :2222); "off" turns it off`)
	flags.Usage = func() {
		fmt.Fprintln(flags.Output(), "usage: devbox-gateway [healthcheck] [flags]\n       devbox-gateway probe-key --user USER --key 'TYPE BASE64' [flags]\n\nWithout a command it serves; healthcheck asks a running gateway whether it answers;\nprobe-key asks its SSH server whether it would let a public key in as USER.")
		flags.PrintDefaults()
	}
	if err := flags.Parse(args); err != nil || flags.NArg() > 0 {
		if err == nil {
			flags.Usage()
		}
		return exitUsage
	}

	// The listen addresses are read once: changing them takes a restart of the service, which
	// `devbox up` does. Without a usable config the gateway still starts, on the defaults, and
	// says it is not set up.
	httpAddr, sshAddr := "127.0.0.1:8080", ":2222"
	if data, err := os.ReadFile(filepath.Join(*configDir, "gateway.toml")); err == nil {
		if host, _, err := config.GatewayFile("gateway.toml", data); err == nil {
			httpAddr, sshAddr = host.HTTP.Listen, host.SSH.Listen
		}
	}
	if *listen != "" {
		httpAddr = *listen
	}
	if *sshListen != "" {
		sshAddr = *sshListen
	}
	if check {
		return healthcheck(httpAddr)
	}
	log := slog.New(slog.NewTextHandler(os.Stderr, nil))

	options := gateway.Options{
		ConfigDir: *configDir, StateDir: *stateDir, IncusSocket: *incusSocket, Self: self(), Version: buildVersion(),
		FS: sys.OS(), Clock: sys.SystemClock(), Timings: gateway.DefaultTimings(), Log: log,
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	defer stop()
	var err error
	var listener net.ListenConfig
	// The gateway runs in a container and is reached over the Docker network: ":8080" is meant.
	if options.HTTP, err = listener.Listen(ctx, "tcp", httpAddr); err != nil {
		fmt.Fprintln(os.Stderr, "devbox-gateway:", err)
		return 1
	}
	if sshAddr != "" && sshAddr != "off" {
		if options.SSH, err = listener.Listen(ctx, "tcp", sshAddr); err != nil {
			fmt.Fprintln(os.Stderr, "devbox-gateway:", err)
			return 1
		}
	}

	log.Info("devbox-gateway started", "version", options.Version, "http", options.HTTP.Addr().String(), "ssh", sshAddr)
	if err := gateway.New(options).Run(ctx); err != nil {
		fmt.Fprintln(os.Stderr, "devbox-gateway:", err)
		return 1
	}
	log.Info("devbox-gateway stopped")
	return 0
}

// self is this program's file: in the VM it is devrexd.
func self() string {
	path, err := os.Executable()
	if err != nil {
		return ""
	}
	return path
}

// buildVersion is the commit the binary was built from: the version set at build time, else
// the revision Go recorded from the checkout it was built in.
func buildVersion() string {
	if version != "dev" {
		return version
	}
	if info, ok := debug.ReadBuildInfo(); ok {
		for _, setting := range info.Settings {
			if setting.Key == "vcs.revision" && len(setting.Value) >= 7 {
				return setting.Value[:7]
			}
		}
	}
	return version
}

// healthcheck is the container's health check: it succeeds when the gateway listening on addr
// answers its health endpoint at all. A gateway that reports problems (no config yet, the VM
// in trouble) is still a running gateway, and restarting it would not help.
func healthcheck(addr string) int {
	_, port, err := net.SplitHostPort(addr)
	if err != nil {
		fmt.Fprintln(os.Stderr, "devbox-gateway healthcheck:", err)
		return 1
	}
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, "http://"+net.JoinHostPort("127.0.0.1", port)+"/__devbox/health", nil)
	if err != nil {
		fmt.Fprintln(os.Stderr, "devbox-gateway healthcheck:", err)
		return 1
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		fmt.Fprintln(os.Stderr, "devbox-gateway healthcheck:", err)
		return 1
	}
	defer resp.Body.Close() //nolint:errcheck // the status line is all that matters
	var health struct {
		Status string `json:"status"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&health); err != nil || health.Status == "" {
		fmt.Fprintf(os.Stderr, "devbox-gateway healthcheck: unexpected answer (HTTP %d)\n", resp.StatusCode)
		return 1
	}
	fmt.Println(health.Status)
	return 0
}

// probeKey asks the gateway's SSH server on this host whether it would let a public key in as a
// user, the way a client asks before it signs, and prints a gateway.ProbeResult. It exits 0
// when the server answered, whatever it answered.
func probeKey(args []string, out io.Writer) int {
	flags := flag.NewFlagSet("devbox-gateway probe-key", flag.ContinueOnError)
	configDir := flags.String("config-dir", "/etc/devbox", "directory holding gateway.toml")
	stateDir := flags.String("state-dir", "/var/lib/devbox/gateway", "the gateway's state directory, with its SSH host key")
	user := flags.String("user", "", "the user to log in as")
	key := flags.String("key", "", "the public key, as a line of authorized_keys")
	address := flags.String("address", "", "where the SSH server listens (default: ssh.listen from the config, on this server)")
	if err := flags.Parse(args); err != nil || flags.NArg() > 0 || *user == "" || *key == "" {
		if err == nil {
			flags.Usage()
		}
		return exitUsage
	}
	result := gateway.ProbeResult{V: 1, User: *user}
	answer := func(code int) int {
		data, _ := json.Marshal(result) //nolint:errchkjson // strings and a bool
		_, _ = fmt.Fprintf(out, "%s\n", data)
		return code
	}
	public, _, _, _, err := ssh.ParseAuthorizedKey([]byte(*key))
	if err != nil {
		result.Error = "that is not a public key"
		return answer(1)
	}
	pinned, err := os.ReadFile(filepath.Join(*stateDir, "ssh", "host_ed25519_key.pub"))
	if err != nil {
		result.Error = "the gateway's SSH host key cannot be read: " + err.Error()
		return answer(1)
	}
	hostKey, _, _, _, err := ssh.ParseAuthorizedKey(pinned)
	if err != nil {
		result.Error = "the gateway's SSH host key is not a key"
		return answer(1)
	}
	target := *address
	if target == "" {
		target = ":2222"
		if data, err := os.ReadFile(filepath.Join(*configDir, "gateway.toml")); err == nil {
			if host, _, err := config.GatewayFile("gateway.toml", data); err == nil {
				target = host.SSH.Listen
			}
		}
		if target == "" {
			result.Error = "the gateway's SSH server is off"
			return answer(1)
		}
		if host, port, err := net.SplitHostPort(target); err == nil && (host == "" || host == "0.0.0.0" || host == "::") {
			target = net.JoinHostPort("127.0.0.1", port)
		}
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	result.Accepted, err = gateway.ProbeKey(ctx, target, hostKey, public, *user, 10*time.Second)
	if err != nil {
		result.Error = err.Error()
		return answer(1)
	}
	return answer(0)
}
