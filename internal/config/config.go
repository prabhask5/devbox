// Package config parses the host's TOML files the gateway reads: the host config and the host
// secrets. Parsing checks the whole file and reports every problem at once.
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
	HostConfigVersion  = 1
	HostSecretsVersion = 1
)

// HostConfig is /etc/devbox/devbox.toml: written by `devbox up`, read by the CLI and the gateway.
type HostConfig struct {
	Version   int           `json:"version"`
	Instance  string        `json:"instance"` // the Incus instance
	Domain    string        `json:"domain"`
	Hosts     HostNames     `json:"hosts"`
	VM        VM            `json:"vm"`
	Sleep     Sleep         `json:"sleep"`
	Gateway   GatewayConfig `json:"gateway"`
	Routing   Routing       `json:"routing"`
	Firewall  Firewall      `json:"firewall"`
	Provision Provision     `json:"provision"`
}

// HostNames are the public host names. Absent ones default from the domain.
type HostNames struct {
	Code *string `json:"code,omitempty"` // default code.<domain>
	SSH  *string `json:"ssh,omitempty"`  // default devbox.<domain>
}

// VM is how the gateway reaches the VM.
type VM struct {
	Address    netip.Addr `json:"address"` // fixed address on the Incus bridge
	CodePort   int        `json:"code_port"`
	SSHPort    int        `json:"ssh_port"`
	SSHHostKey *string    `json:"ssh_host_key,omitempty"` // recorded by `devbox up`; the only key accepted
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

// GatewayConfig holds the gateway's listeners and timing.
type GatewayConfig struct {
	Listen    string `json:"listen"`
	SSHListen string `json:"ssh_listen"` // "" turns SSH off
	SyncWait  string `json:"sync_wait"`
}

// Routing is how public traffic reaches the gateway.
type Routing struct {
	Provider   string `json:"provider"` // traefik-file or none
	File       string `json:"file"`
	Entrypoint string `json:"entrypoint"`
	ServiceURL string `json:"service_url"`
}

// Firewall names what puts the firewall rules in force; absent, `devbox up` finds out.
type Firewall struct {
	Manager *string `json:"manager,omitempty"`
}

// Provision is how `devbox up` built the VM.
type Provision struct {
	User     *string  `json:"user,omitempty"`
	CPU      int      `json:"cpu"`
	Memory   string   `json:"memory"`
	Disk     string   `json:"disk"`
	Image    string   `json:"image"`
	Agents   []string `json:"agents"`
	Dotfiles *string  `json:"dotfiles,omitempty"`
}

// HostSecrets is /etc/devbox/secrets.toml (mode 0600).
type HostSecrets struct {
	Version          int           `json:"version"`
	WakePasswordHash secret.Secret `json:"wake_password_hash"` // argon2id PHC string
	CookieSecret     secret.Secret `json:"cookie_secret"`      // signs wake cookies
}

// Error lists everything wrong with a file, one problem per line, each starting with the
// file's name and, where there is one, the key ("devbox.toml: vm.code_port: expected …").
type Error struct{ Problems []string }

func (e *Error) Error() string { return strings.Join(e.Problems, "\n") }

// Host parses the host config. name is how messages refer to the file. Warnings are keys this
// version does not know and ignores.
func Host(name string, data []byte) (*HostConfig, []string, error) {
	return parse[HostConfig](name, data, hostSpec, HostConfigVersion, func(file map[string]any) []problem {
		hosts, _ := file["hosts"].(map[string]any)
		domain, _ := file["domain"].(string)
		for key, label := range map[string]string{"code": "code", "ssh": "devbox"} {
			if _, set := hosts[key]; !set {
				hosts[key] = label + "." + domain
			}
		}
		if hosts["ssh"] == hosts["code"] {
			return []problem{{"hosts.ssh", "must differ from hosts.code"}}
		}
		return nil
	})
}

// HostSecretsFile parses the host secrets.
func HostSecretsFile(name string, data []byte) (*HostSecrets, []string, error) {
	return parse[HostSecrets](name, data, secretsSpec, HostSecretsVersion, nil)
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
