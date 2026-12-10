package config

import (
	"fmt"
	"net/netip"
	"strconv"
	"strings"
)

// problem is one thing wrong with a file. path locates it ("vm.code_port"); it is empty for
// the file itself.
type problem struct{ path, message string }

func (p problem) String() string {
	if p.path == "" {
		return p.message
	}
	return p.path + ": " + p.message
}

type kind int

const (
	table kind = iota
	text
	integer
	boolean
	list
)

// field describes one key of a file: its type, what values it takes, and its default. The
// descriptions of the files are at the end of this file.
type field struct {
	kind     kind
	format   *format           // text: what the string must look like
	enum     []string          // text: the values it takes
	min, max *int64            // integer: bounds
	def      any               // the default when the key is absent; nil for none
	required []string          // table: keys that must be present
	fields   map[string]*field // table: its keys
	items    *field            // list: each item
}

func join(path, key string) string {
	if path == "" {
		return key
	}
	return path + "." + key
}

func (f *field) validate(value any, path string, problems *[]problem) {
	fail := func(message string) { *problems = append(*problems, problem{path, message}) }
	switch f.kind {
	case table:
		object, ok := value.(map[string]any)
		if !ok {
			fail("expected a table")
			return
		}
		for _, key := range f.required {
			if _, present := object[key]; !present {
				*problems = append(*problems, problem{join(path, key), "required"})
			}
		}
		for key, child := range object {
			if spec, defined := f.fields[key]; defined {
				spec.validate(child, join(path, key), problems)
			}
		}
	case list:
		items, ok := value.([]any)
		if !ok {
			fail("expected a list")
			return
		}
		for i, child := range items {
			f.items.validate(child, fmt.Sprintf("%s[%d]", path, i), problems)
		}
	case text:
		s, ok := value.(string)
		if !ok {
			fail("expected a string")
			return
		}
		if f.enum != nil {
			for _, option := range f.enum {
				if option == s {
					return
				}
			}
			fail("expected one of: " + strings.Join(f.enum, ", "))
			return
		}
		if f.format != nil && !f.format.valid(s) {
			fail(f.format.message)
		}
	case integer:
		n, ok := value.(int64)
		if !ok {
			fail("expected an integer")
			return
		}
		switch {
		case f.min != nil && f.max != nil && (n < *f.min || n > *f.max):
			fail(fmt.Sprintf("expected an integer between %d and %d", *f.min, *f.max))
		case f.min != nil && n < *f.min:
			fail(fmt.Sprintf("expected an integer of at least %d", *f.min))
		case f.max != nil && n > *f.max:
			fail(fmt.Sprintf("expected an integer of at most %d", *f.max))
		}
	case boolean:
		if _, ok := value.(bool); !ok {
			fail("expected true or false")
		}
	}
}

// unknown appends the paths of keys the description does not define. Readers ignore them, so
// that a file written for a newer version still loads.
func (f *field) unknown(value any, path string, paths *[]string) {
	switch v := value.(type) {
	case map[string]any:
		for key, child := range v {
			if spec, defined := f.fields[key]; defined {
				spec.unknown(child, join(path, key), paths)
			} else if f.kind == table {
				*paths = append(*paths, join(path, key))
			}
		}
	case []any:
		if f.items != nil {
			for i, child := range v {
				f.items.unknown(child, fmt.Sprintf("%s[%d]", path, i), paths)
			}
		}
	}
}

// applyDefaults fills in, recursively, every absent key that has a default.
func (f *field) applyDefaults(value map[string]any) {
	for key, spec := range f.fields {
		if _, present := value[key]; !present && spec.def != nil {
			value[key] = clone(spec.def)
		}
		if child, ok := value[key].(map[string]any); ok {
			spec.applyDefaults(child)
		}
	}
}

func clone(value any) any {
	switch v := value.(type) {
	case map[string]any:
		out := make(map[string]any, len(v))
		for key, child := range v {
			out[key] = clone(child)
		}
		return out
	case []any:
		return append([]any{}, v...)
	}
	return value
}

type format struct {
	valid   func(string) bool
	message string
}

var (
	hostnameFormat       = &format{hostname, "expected a lowercase hostname like code.example.com"}
	ipv4Format           = &format{ipv4, "expected an IPv4 address like 10.0.0.2"}
	durationFormat       = &format{duration, "expected a duration like 15m or 90s"}
	listenFormat         = &format{listen, "expected a listen address like :8080"}
	listenOptionalFormat = &format{func(s string) bool { return s == "" || listen(s) }, "expected a listen address like :2222, or \"\" to turn it off"}
	nameFormat           = &format{name, "expected a name of lowercase letters, digits and dashes"}
	urlFormat            = &format{url, "expected an http:// or https:// URL"}
	phcFormat            = &format{func(s string) bool { return strings.HasPrefix(s, "$argon2id$") }, "expected an argon2id hash; set it with `devbox password`"}
	nonEmptyFormat       = &format{func(s string) bool { return s != "" }, "must not be empty"}
	topicFormat          = &format{topic, "expected an ntfy topic of letters, digits, dashes and underscores"}
	absPathFormat        = &format{func(s string) bool { return strings.HasPrefix(s, "/") }, "expected an absolute path"}
)

func all(s string, allowed func(byte) bool) bool {
	for i := range len(s) {
		if !allowed(s[i]) {
			return false
		}
	}
	return true
}

func lowerOrDigit(c byte) bool { return c >= 'a' && c <= 'z' || c >= '0' && c <= '9' }

func name(s string) bool {
	return s != "" && len(s) <= 63 && lowerOrDigit(s[0]) && lowerOrDigit(s[len(s)-1]) &&
		all(s, func(c byte) bool { return lowerOrDigit(c) || c == '-' })
}

func topic(s string) bool {
	return s != "" && len(s) <= 64 && all(s, func(c byte) bool {
		return lowerOrDigit(c) || c >= 'A' && c <= 'Z' || c == '-' || c == '_'
	})
}

func hostname(s string) bool {
	if s == "" || len(s) > 253 {
		return false
	}
	for label := range strings.SplitSeq(s, ".") {
		if !name(label) {
			return false
		}
	}
	return true
}

func ipv4(s string) bool {
	addr, err := netip.ParseAddr(s)
	return err == nil && addr.Is4()
}

func duration(s string) bool {
	if s == "" {
		return false
	}
	for s != "" {
		digits := 0
		for digits < len(s) && s[digits] >= '0' && s[digits] <= '9' {
			digits++
		}
		if digits == 0 || digits > 9 {
			return false
		}
		s = s[digits:]
		switch {
		case strings.HasPrefix(s, "ms"):
			s = s[2:]
		case strings.HasPrefix(s, "s"), strings.HasPrefix(s, "m"), strings.HasPrefix(s, "h"):
			s = s[1:]
		default:
			return false
		}
	}
	return true
}

func listen(s string) bool {
	i := strings.LastIndexByte(s, ':')
	if i < 0 {
		return false
	}
	host, port := s[:i], s[i+1:]
	n, err := strconv.Atoi(port)
	if err != nil || n < 1 || n > 65535 || !all(port, func(c byte) bool { return c >= '0' && c <= '9' }) {
		return false
	}
	return host == "" || hostname(host) || ipv4(host)
}

func url(s string) bool {
	rest, ok := strings.CutPrefix(s, "http://")
	if !ok {
		rest, ok = strings.CutPrefix(s, "https://")
	}
	return ok && rest != "" && all(rest, func(c byte) bool { return c > ' ' && c < 0x7f })
}

func bound(n int64) *int64 { return &n }

func port(def int64) *field {
	return &field{kind: integer, min: bound(1), max: bound(65535), def: def}
}

func str(f *format, def any) *field { return &field{kind: text, format: f, def: def} }

// gatewaySpec describes /etc/devbox/gateway.toml.
var gatewaySpec = &field{kind: table, required: []string{"version", "user", "vm"}, fields: map[string]*field{
	"version":  {kind: integer},
	"instance": str(nameFormat, "devbox"),
	"user":     str(nameFormat, nil),
	"vm": {kind: table, required: []string{"address"}, fields: map[string]*field{
		"address":      str(ipv4Format, nil),
		"code_port":    port(8080),
		"ssh_port":     port(22),
		"ssh_host_key": str(nonEmptyFormat, nil),
		"devbox":       str(absPathFormat, nil),
	}},
	"http": {kind: table, def: map[string]any{}, fields: map[string]*field{
		"listen": str(listenFormat, "127.0.0.1:8080"),
		"host":   str(hostnameFormat, nil),
	}},
	"ssh": {kind: table, def: map[string]any{}, fields: map[string]*field{
		"listen":       str(listenOptionalFormat, ":2222"),
		"wake_timeout": str(durationFormat, "180s"),
	}},
	"sleep": {kind: table, def: map[string]any{}, fields: map[string]*field{
		"idle":                   str(durationFormat, "15m"),
		"min_up":                 str(durationFormat, "5m"),
		"mode":                   {kind: text, enum: []string{"stateful", "shutdown", "off"}, def: "stateful"},
		"activity_bytes_per_min": {kind: integer, min: bound(0), def: int64(4096)},
	}},
	"wake": {kind: table, def: map[string]any{}, fields: map[string]*field{
		"sync_wait": str(durationFormat, "90s"),
	}},
	"ntfy": {kind: table, def: map[string]any{}, fields: map[string]*field{
		"wake": {kind: text, enum: []string{"rex", "all", "off"}, def: "rex"},
	}},
	"monitor": {kind: table, def: map[string]any{}, fields: map[string]*field{
		"updates_url": str(urlFormat, nil),
	}},
	"host_shell": {kind: table, required: []string{"user", "ssh_host_key"}, fields: map[string]*field{
		"user":         str(nameFormat, nil),
		"address":      str(listenFormat, "127.0.0.1:22"),
		"ssh_host_key": str(nonEmptyFormat, nil),
	}},
}}

// secretsSpec describes /etc/devbox/secrets.toml.
var secretsSpec = &field{kind: table, required: []string{"version", "wake_password_hash", "cookie_secret"}, fields: map[string]*field{
	"version":            {kind: integer},
	"wake_password_hash": str(phcFormat, nil),
	"cookie_secret":      str(nonEmptyFormat, nil),
}}

// ntfySpec describes /etc/devbox/ntfy.toml, and the copy in the VM.
var ntfySpec = &field{kind: table, required: []string{"version", "topic"}, fields: map[string]*field{
	"version": {kind: integer},
	"url":     str(urlFormat, "https://ntfy.sh"),
	"topic":   str(topicFormat, nil),
	"token":   str(nonEmptyFormat, nil),
}}
