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
	gatewayFile = "gateway.toml"
)

// Health strings for a gateway without a usable config.
const (
	problemNotConfigured = "not configured"
	problemConfigInvalid = "config invalid: "
)

// settings is one valid load of the gateway's config, with what the gateway derives from it. It is
// immutable; a reload swaps the whole value.
type settings struct {
	host *config.Gateway

	idle, minUp, syncWait, wakeTimeout time.Duration
	code                               *url.URL // where the VM serves code-server
	ssh                                string   // host:port of sshd in the VM
}

// loaded is the outcome of reading the config directory: settings to run with, a problem for
// /__devbox/health, or both when a reload failed and the previous settings stay in force.
type loaded struct {
	settings *settings
	problem  string
	stamp    string // identifies the file's contents on disk, to notice changes
}

// stampOf describes the file well enough to notice a change: size, modification time and mode, or
// that it is missing.
func stampOf(fsys sys.FS, dir string) string {
	info, err := fsys.Stat(filepath.Join(dir, gatewayFile))
	if err != nil {
		return "missing"
	}
	return fmt.Sprintf("%d:%d:%o", info.Size(), info.ModTime().UnixNano(), info.Mode().Perm())
}

// loadSettings reads and validates the file. It returns either settings or the problem to report.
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

	s := &settings{host: host}
	// The formats were validated, so these conversions cannot fail.
	s.idle, _ = config.Duration(host.Sleep.Idle)
	s.minUp, _ = config.Duration(host.Sleep.MinUp)
	s.syncWait, _ = config.Duration(host.Wake.SyncWait)
	s.wakeTimeout, _ = config.Duration(host.SSH.WakeTimeout)
	s.code = &url.URL{Scheme: "http", Host: net.JoinHostPort(host.VM.Address.String(), strconv.Itoa(host.VM.CodePort))}
	s.ssh = net.JoinHostPort(host.VM.Address.String(), strconv.Itoa(host.VM.SSHPort))
	return s, ""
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
