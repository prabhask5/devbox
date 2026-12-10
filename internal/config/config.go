// Package config parses the host's TOML files the gateway reads: its config, the host
// secrets and the ntfy settings. Parsing checks the whole file and reports every problem at once.
//
// The Rust side (devbox-core) writes and reads the same files. Both parsers are held to the
// golden files in tests/fixtures/config, so they agree on every message and resolved value.
package config

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"sort"
	"strings"
	"time"

	"github.com/BurntSushi/toml"

	"github.com/prabhask5/devbox/internal/secret"
)

// The versions of the files this build reads.
const (
	GatewayVersion     = 1
	HostSecretsVersion = 1
	NtfyVersion        = 1
)

// Gateway is /etc/devbox/gateway.toml: written by `devbox up`, read by the gateway.
type Gateway struct {
	Version  int     `json:"version"`
	Instance string  `json:"instance"` // the Incus instance
	User     string  `json:"user"`     // the owner's user in the VM, whom SSH logs in as
	VM       VM      `json:"vm"`
	HTTP     HTTP    `json:"http"`
	SSH      SSH     `json:"ssh"`
	Sleep    Sleep   `json:"sleep"`
	Wake     Wake    `json:"wake"`
	Ntfy     Notify  `json:"ntfy"`
	Monitor  Monitor `json:"monitor"`
	// HostShell lets the SSH user `host` into the host itself; absent, the host shell is off.
	HostShell *HostShell `json:"host_shell,omitempty"`
}

// HostShell is how the gateway reaches the host's own sshd for the SSH user `host`: as the
// owner's user on the host, with a key of the gateway's own that only that user lets in.
type HostShell struct {
	User       string `json:"user"`         // the owner's user on the host
	Address    string `json:"address"`      // the host's sshd, 127.0.0.1:22
	SSHHostKey string `json:"ssh_host_key"` // recorded by `devbox up`; the only key accepted
}

// Monitor is where the gateway reports the VM's maintenance: an Uptime Kuma push monitor, the
// one `devbox update` reports to.
type Monitor struct {
	UpdatesURL *string `json:"updates_url,omitempty"`
}

// VM is how the gateway reaches the VM.
type VM struct {
	Address    netip.Addr `json:"address"` // fixed address on the Incus bridge
	CodePort   int        `json:"code_port"`
	SSHPort    int        `json:"ssh_port"`
	SSHHostKey *string    `json:"ssh_host_key,omitempty"` // recorded by `devbox up`; the only key accepted
	// Devbox is the host release's devbox command (…/releases/<tag>/devbox) that the VM runs. An
	// update that came while the VM slept left it out; the gateway brings it in at the next wake.
	Devbox *string `json:"devbox,omitempty"`
}

// HTTP is the gateway's HTTP listener, which Traefik reaches and the internet does not.
type HTTP struct {
	Listen string  `json:"listen"`
	Host   *string `json:"host,omitempty"` // the editor's public host name, shown in an SSH terminal during a wake
}

// SSH is the gateway's SSH listener, which faces the internet.
type SSH struct {
	Listen      string `json:"listen"`       // "" turns SSH off
	WakeTimeout string `json:"wake_timeout"` // how long a connection waits for a wake
}

// SleepMode is how the VM is put to sleep.
type SleepMode string

// The sleep modes: memory saved, a clean shutdown, or never.
const (
	SleepStateful SleepMode = "stateful"
	SleepShutdown SleepMode = "shutdown"
	SleepOff      SleepMode = "off"
)

// Sleep is when the VM is put to sleep.
type Sleep struct {
	Idle                string    `json:"idle"`
	MinUp               string    `json:"min_up"`
	Mode                SleepMode `json:"mode"`
	ActivityBytesPerMin int       `json:"activity_bytes_per_min"`
}

// Wake is how a wake goes.
type Wake struct {
	SyncWait string `json:"sync_wait"` // how long a wake waits for the repo sync before going on without it
}

// NotifyWakes says which wakes are announced on the owner's phone.
type NotifyWakes string

// Which wakes are announced: those the Rex app starts, every one, or none.
const (
	NotifyRex NotifyWakes = "rex"
	NotifyAll NotifyWakes = "all"
	NotifyOff NotifyWakes = "off"
)

// Notify is what the gateway pushes through ntfy.
type Notify struct {
	Wake NotifyWakes `json:"wake"`
}

// HostSecrets is /etc/devbox/secrets.toml (mode 0600).
type HostSecrets struct {
	Version          int           `json:"version"`
	WakePasswordHash secret.Secret `json:"wake_password_hash"` // argon2id PHC string
	CookieSecret     secret.Secret `json:"cookie_secret"`      // signs wake cookies
}

// Ntfy is /etc/devbox/ntfy.toml (mode 0600): where pushes to the owner's phone go. On a public
// server the topic is the secret.
type Ntfy struct {
	Version int            `json:"version"`
	URL     string         `json:"url"`
	Topic   secret.Secret  `json:"topic"`
	Token   *secret.Secret `json:"token,omitempty"`
}

// Error lists everything wrong with a file, one problem per line, each starting with the
// file's name and, where there is one, the key ("gateway.toml: vm.code_port: expected …").
type Error struct{ Problems []string }

func (e *Error) Error() string { return strings.Join(e.Problems, "\n") }

// GatewayFile parses the gateway's config. name is how messages refer to the file. Warnings
// are keys this version does not know and ignores.
func GatewayFile(name string, data []byte) (*Gateway, []string, error) {
	return parse[Gateway](name, data, gatewaySpec, GatewayVersion, nil)
}

// HostSecretsFile parses the host secrets.
func HostSecretsFile(name string, data []byte) (*HostSecrets, []string, error) {
	return parse[HostSecrets](name, data, secretsSpec, HostSecretsVersion, nil)
}

// NtfyFile parses the ntfy settings.
func NtfyFile(name string, data []byte) (*Ntfy, []string, error) {
	return parse[Ntfy](name, data, ntfySpec, NtfyVersion, nil)
}

// Duration converts a duration that passed validation ("15m", "90s", "1h30m").
func Duration(value string) (time.Duration, error) { return time.ParseDuration(value) }

// parse runs the steps every file goes through. finish, when given, runs on the valid file
// with defaults applied: it fills in computed defaults and reports problems across keys.
func parse[T any](name string, data []byte, spec *field, version int64, finish func(map[string]any) []problem) (*T, []string, error) {
	fail := func(problems ...string) (*T, []string, error) {
		for i := range problems {
			problems[i] = name + ": " + problems[i]
		}
		return nil, nil, &Error{problems}
	}

	var file map[string]any
	if err := toml.Unmarshal(data, &file); err != nil {
		var syntax toml.ParseError
		if errors.As(err, &syntax) {
			return fail(fmt.Sprintf("line %d: %s", syntax.Position.Line, syntax.Message))
		}
		return fail(err.Error())
	}
	if dates := findDates(file, ""); len(dates) > 0 {
		sort.Strings(dates)
		for i := range dates {
			dates[i] += ": dates are not supported"
		}
		return fail(dates...)
	}
	if got, ok := file["version"].(int64); ok && got != version {
		fix := fmt.Sprintf("update the file to version %d", version)
		if got > version {
			fix = "update devbox"
		}
		return fail(fmt.Sprintf("version %d is not supported (this devbox reads version %d); %s", got, version, fix))
	}

	var problems []problem
	spec.validate(file, "", &problems)
	sort.SliceStable(problems, func(i, j int) bool { return problems[i].path < problems[j].path })
	if len(problems) == 0 {
		spec.applyDefaults(file)
		if finish != nil {
			problems = finish(file)
		}
	}
	if len(problems) > 0 {
		lines := make([]string, len(problems))
		for i, p := range problems {
			lines[i] = p.String()
		}
		return fail(lines...)
	}

	var unknown []string
	spec.unknown(file, "", &unknown)
	sort.Strings(unknown)
	warnings := make([]string, 0, len(unknown))
	for _, path := range unknown {
		warnings = append(warnings, fmt.Sprintf("%s: %s: unknown key, ignored", name, path))
	}
	encoded, err := json.Marshal(file)
	if err != nil {
		return nil, nil, fmt.Errorf("%s: %w", name, err)
	}
	var out T
	if err := json.Unmarshal(encoded, &out); err != nil {
		return nil, nil, fmt.Errorf("%s: %w", name, err)
	}
	return &out, warnings, nil
}

// findDates returns the paths of TOML date and time values, which no file uses.
func findDates(value any, path string) []string {
	var paths []string
	switch v := value.(type) {
	case map[string]any:
		for key, child := range v {
			paths = append(paths, findDates(child, join(path, key))...)
		}
	case []any:
		for i, child := range v {
			paths = append(paths, findDates(child, fmt.Sprintf("%s[%d]", path, i))...)
		}
	case string, bool, int64, float64:
	default:
		paths = append(paths, path)
	}
	return paths
}
