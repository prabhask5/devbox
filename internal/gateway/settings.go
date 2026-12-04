package gateway

import (
	"errors"
	"fmt"
	"io/fs"
	"net"
	"net/url"
	"path/filepath"
	"strconv"
	"time"

	"github.com/prabhask5/devbox/internal/config"
	"github.com/prabhask5/devbox/internal/sys"
)

// Names of the files in the config directory.
const (
	gatewayFile     = "gateway.toml"
	hostSecretsFile = "secrets.toml"
	ntfyFile        = "ntfy.toml" // optional: without it nothing is pushed
)

// Health strings for a gateway without a usable config.
const (
	problemNotConfigured = "not configured"
	problemConfigInvalid = "config invalid: "
)

// settings is one valid load of the gateway's config, the host secrets and the ntfy settings,
// with what the gateway derives from them. It is immutable; a reload swaps the whole value.
type settings struct {
	host    *config.Gateway
	secrets *config.HostSecrets
	ntfy    *config.Ntfy // nil: no pushes

	idle, minUp, syncWait, wakeTimeout time.Duration
	code                               *url.URL // where the VM serves code-server
	ssh                                string   // host:port of sshd in the VM
}

// loaded is the outcome of reading the config directory: settings to run with, a problem for
// /__devbox/health, or both when a reload failed and the previous settings stay in force.
type loaded struct {
	settings *settings
	problem  string
	stamp    string // identifies the files' contents on disk, to notice changes
}

// stampOf describes the two files well enough to notice a change: size and modification time,
// or that a file is missing.
func stampOf(fsys sys.FS, dir string) string {
	stamp := ""
	for _, name := range []string{gatewayFile, hostSecretsFile, ntfyFile} {
		info, err := fsys.Stat(filepath.Join(dir, name))
		if err != nil {
			stamp += name + ":missing;"
			continue
		}
		stamp += fmt.Sprintf("%s:%d:%d:%o;", name, info.Size(), info.ModTime().UnixNano(), info.Mode().Perm())
	}
	return stamp
}

// loadSettings reads and validates the files. It returns either settings or the problem to
// report.
func loadSettings(fsys sys.FS, dir string) (*settings, string) {
	hostData, err := fsys.ReadFile(filepath.Join(dir, gatewayFile))
	if errors.Is(err, fs.ErrNotExist) {
		return nil, problemNotConfigured
	} else if err != nil {
		return nil, problemConfigInvalid + gatewayFile + ": " + err.Error()
	}
	host, _, err := config.GatewayFile(gatewayFile, hostData)
	if err != nil {
		return nil, problemConfigInvalid + summarize(err)
	}

	secretsData, problem := readPrivate(fsys, dir, hostSecretsFile)
	if secretsData == nil {
		return nil, problemConfigInvalid + hostSecretsFile + ": " + cmpOr(problem, "missing")
	}
	secrets, _, err := config.HostSecretsFile(hostSecretsFile, secretsData)
	if err != nil {
		return nil, problemConfigInvalid + summarize(err)
	}

	s := &settings{host: host, secrets: secrets}
	if ntfyData, problem := readPrivate(fsys, dir, ntfyFile); problem != "" {
		return nil, problemConfigInvalid + ntfyFile + ": " + problem
	} else if ntfyData != nil {
		if s.ntfy, _, err = config.NtfyFile(ntfyFile, ntfyData); err != nil {
			return nil, problemConfigInvalid + summarize(err)
		}
	}
	// The formats were validated, so these conversions cannot fail.
	s.idle, _ = config.Duration(host.Sleep.Idle)
	s.minUp, _ = config.Duration(host.Sleep.MinUp)
	s.syncWait, _ = config.Duration(host.Wake.SyncWait)
	s.wakeTimeout, _ = config.Duration(host.SSH.WakeTimeout)
	s.code = &url.URL{Scheme: "http", Host: net.JoinHostPort(host.VM.Address.String(), strconv.Itoa(host.VM.CodePort))}
	s.ssh = net.JoinHostPort(host.VM.Address.String(), strconv.Itoa(host.VM.SSHPort))
	return s, ""
}

// readPrivate reads a file only its owner may read. It returns nil and no problem when the
// file does not exist.
func readPrivate(fsys sys.FS, dir, name string) ([]byte, string) {
	path := filepath.Join(dir, name)
	info, err := fsys.Stat(path)
	if errors.Is(err, fs.ErrNotExist) {
		return nil, ""
	} else if err != nil {
		return nil, err.Error()
	}
	if mode := info.Mode().Perm(); mode&0o077 != 0 {
		return nil, fmt.Sprintf("readable by group or others (mode %04o); run chmod 600", mode)
	}
	data, err := fsys.ReadFile(path)
	if err != nil {
		return nil, err.Error()
	}
	return data, ""
}

func cmpOr(a, b string) string {
	if a != "" {
		return a
	}
	return b
}

// summarize shortens a config error to its first problem and a count of the rest.
func summarize(err error) string {
	var invalid *config.Error
	if !errors.As(err, &invalid) || len(invalid.Problems) == 0 {
		return err.Error()
	}
	if rest := len(invalid.Problems) - 1; rest > 0 {
		return fmt.Sprintf("%s (and %d more)", invalid.Problems[0], rest)
	}
	return invalid.Problems[0]
}
