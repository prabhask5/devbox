package gateway

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"

	"golang.org/x/crypto/ssh"
)

// The files of the gateway's SSH server: its keys and what it knows of their use under ssh/ in
// its state directory, which only it writes; the keys it lets in in the config directory, which
// `devbox ssh keys` writes and the gateway only reads.
const (
	sshHostKeyFile     = "host_ed25519_key"
	sshUpstreamKeyFile = "upstream_ed25519_key"
	sshAuthorizedFile  = "authorized_keys"
	sshKeysUsedFile    = "keys-used.json"
	sshUnsignedFile    = "keys-unsigned.json"
	hostShellKeyFile   = "host_shell_ed25519_key" // made by `devbox up --host-shell`, never by the gateway
	hostAuthorizedFile = "host_authorized_keys"
)

// keysUsed is keys-used.json: when each key last logged in.
type keysUsed struct {
	V    int      `json:"v"`
	Keys []keyUse `json:"keys"`
}

type keyUse struct {
	Fingerprint string `json:"fingerprint"` // as `ssh-keygen -l` prints it
	At          int    `json:"at"`          // Unix ms
}

// keysUnsigned is keys-unsigned.json: the last time each key was accepted from a device that
// never signed with it, kept until a login with the key works (in memory only, a restart of
// the gateway would forget it while the device still could not log in).
type keysUnsigned struct {
	V    int        `json:"v"`
	Keys []Unsigned `json:"keys"`
}

// loadUnsigned reads keys-unsigned.json in dir; nothing when it is not there or cannot be read.
func loadUnsigned(dir string) map[string]Unsigned {
	unsigned := map[string]Unsigned{}
	data, err := os.ReadFile(filepath.Join(dir, sshUnsignedFile)) //nolint:gosec // the gateway's own state
	if err != nil {
		return unsigned
	}
	var recorded keysUnsigned
	if json.Unmarshal(data, &recorded) == nil {
		for _, u := range recorded.Keys {
			if u.Fingerprint != "" {
				unsigned[u.Fingerprint] = u
			}
		}
	}
	return unsigned
}

// saveUnsigned writes list (newest first) as keys-unsigned.json in dir.
func saveUnsigned(dir string, list []Unsigned) {
	data, err := json.MarshalIndent(keysUnsigned{V: 1, Keys: list}, "", "  ")
	if err != nil {
		return
	}
	path := filepath.Join(dir, sshUnsignedFile)
	if os.WriteFile(path+".new", append(data, '\n'), 0o600) == nil {
		_ = os.Rename(path+".new", path)
	}
}

// sshKeys is what the SSH server knows keys by: its own two, the ones it lets into the VM, and
// the ones it lets into the host's shell, a list of its own.
type sshKeys struct {
	dir       string     // ssh/ in the state directory
	host      ssh.Signer // what clients pin
	upstream  ssh.Signer // what the gateway logs in to the VM with
	*keyList             // authorized_keys: who may reach the VM
	hostShell *keyList   // host_authorized_keys: who may reach the host

	mu   sync.Mutex
	used map[string]int64 // fingerprint → last use, Unix ms
}

// keyList is one file of keys the SSH server lets in, read again whenever it changes.
type keyList struct {
	path string

	mu        sync.Mutex
	stamp     string            // size, time and mode of the file when it was last read
	allowedBy map[string]string // fingerprint → device name
}

func newKeyList(path string) *keyList { return &keyList{path: path, allowedBy: map[string]string{}} }

// loadSSHKeys reads the keys in dir, creating the two key pairs when they are missing, and
// lets in the keys of authorizedKeys, and those of hostAuthorized into the host's shell. The
// private keys never leave the directory.
func loadSSHKeys(dir, authorizedKeys, hostAuthorized string) (*sshKeys, error) {
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, err
	}
	keys := &sshKeys{dir: dir, keyList: newKeyList(authorizedKeys), hostShell: newKeyList(hostAuthorized), used: map[string]int64{}}
	var err error
	if keys.host, err = loadOrCreateKey(filepath.Join(dir, sshHostKeyFile), "devbox-gateway host key"); err != nil {
		return nil, err
	}
	if keys.upstream, err = loadOrCreateKey(filepath.Join(dir, sshUpstreamKeyFile), "devbox-gateway"); err != nil {
		return nil, err
	}
	if data, err := os.ReadFile(filepath.Join(dir, sshKeysUsedFile)); err == nil { //nolint:gosec // the gateway's own state
		var recorded keysUsed
		if json.Unmarshal(data, &recorded) == nil {
			for _, use := range recorded.Keys {
				keys.used[use.Fingerprint] = int64(use.At)
			}
		}
	}
	return keys, nil
}

// loadOrCreateKey reads an ed25519 private key in OpenSSH format, or makes one (0600) with
// its public half next to it (0644).
func loadOrCreateKey(path, comment string) (ssh.Signer, error) {
	data, err := os.ReadFile(path) //nolint:gosec // the gateway's own state
	if os.IsNotExist(err) {
		_, private, err := ed25519.GenerateKey(rand.Reader)
		if err != nil {
			return nil, err
		}
		block, err := ssh.MarshalPrivateKey(private, comment)
		if err != nil {
			return nil, err
		}
		data = pem.EncodeToMemory(block)
		if err := os.WriteFile(path, data, 0o600); err != nil {
			return nil, err
		}
	} else if err != nil {
		return nil, err
	}
	// A private key others can read is not private: it is made the gateway's alone again, and
	// a file that cannot be is not used.
	if info, err := os.Stat(path); err != nil {
		return nil, err
	} else if info.Mode().Perm()&0o077 != 0 {
		if err := os.Chmod(path, 0o600); err != nil {
			return nil, fmt.Errorf("%s is readable by others and cannot be made private: %w", path, err)
		}
	}
	signer, err := ssh.ParsePrivateKey(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	if signer.PublicKey().Type() != ssh.KeyAlgoED25519 {
		return nil, fmt.Errorf("%s is not an ed25519 key", path)
	}
	public := bytes.TrimSpace(ssh.MarshalAuthorizedKey(signer.PublicKey()))
	line := string(public) + " " + comment + "\n"
	if existing, err := os.ReadFile(path + ".pub"); err != nil || string(existing) != line { //nolint:gosec // as above
		if err := os.WriteFile(path+".pub", []byte(line), 0o644); err != nil { //nolint:gosec // a public key
			return nil, err
		}
	}
	return signer, nil
}

// reload reads the file again if it changed, and returns the warnings about lines it does not
// accept. changed is false when the file is as it was.
func (k *keyList) reload() (warnings []string, changed bool) {
	path := k.path
	file := filepath.Base(path)
	info, err := os.Stat(path)
	stamp := "missing"
	if err == nil {
		// What is in it, and not when it was written: two keys are as long as each other, and two
		// writes in one tick of the file system's clock have the same time.
		data, _ := os.ReadFile(path) //nolint:gosec // devbox's own config
		stamp = fmt.Sprintf("%x:%o:%d", sha256.Sum256(data), info.Mode().Perm(), ownerOf(info))
	}
	k.mu.Lock()
	defer k.mu.Unlock()
	if stamp == k.stamp {
		return nil, false
	}
	k.stamp = stamp
	authorized := map[string]string{}
	var data []byte
	switch {
	case err != nil:
		// No keys yet: nobody gets in. `devbox ssh keys add` makes it.
	case info.Mode().Perm()&0o022 != 0:
		// Whoever can write this file can let themselves in: nobody is let in from it.
		warnings = append(warnings, fmt.Sprintf("%s is writable by others (mode %04o): no key is accepted until it is chmod 640", path, info.Mode().Perm()))
	case ownerOf(info) != 0 && ownerOf(info) != os.Getuid():
		warnings = append(warnings, fmt.Sprintf("%s belongs to user %d, who could let anyone in: no key is accepted until it belongs to root", path, ownerOf(info)))
	default:
		data, _ = os.ReadFile(path) //nolint:gosec // devbox's own config
	}
	for number, line := range strings.Split(string(data), "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		key, comment, options, _, err := ssh.ParseAuthorizedKey([]byte(line))
		switch {
		case err != nil:
			warnings = append(warnings, fmt.Sprintf("%s line %d is not a public key: ignored", file, number+1))
		case !strongKey(key):
			warnings = append(warnings, fmt.Sprintf("%s line %d is a %s key, which is too weak or not supported: the key is refused", file, number+1, key.Type()))
		case len(options) > 0:
			// devbox does not interpret command=, from= and the like, and a key that is meant
			// to be restricted must not get in unrestricted.
			warnings = append(warnings, fmt.Sprintf("%s line %d has options, which devbox does not apply: the key is refused", file, number+1))
		default:
			name, _, _ := strings.Cut(comment, " paired ")
			authorized[ssh.FingerprintSHA256(key)] = name
		}
	}
	k.allowedBy = authorized
	return warnings, true
}

// allowed reports whether a key may log in.
func (k *keyList) allowed(key ssh.PublicKey) bool {
	k.mu.Lock()
	defer k.mu.Unlock()
	_, ok := k.allowedBy[ssh.FingerprintSHA256(key)]
	return ok
}

// name is the device name a key was paired under.
func (k *keyList) name(fingerprint string) string {
	k.mu.Lock()
	defer k.mu.Unlock()
	return k.allowedBy[fingerprint]
}

// allowedFingerprint is allowed for a key that is known by its fingerprint.
func (k *keyList) allowedFingerprint(fingerprint string) bool {
	k.mu.Lock()
	defer k.mu.Unlock()
	_, ok := k.allowedBy[fingerprint]
	return ok
}

// markUsed records that a key just logged in.
func (k *sshKeys) markUsed(fingerprint string, at time.Time) {
	k.mu.Lock()
	k.used[fingerprint] = at.UnixMilli()
	recorded := keysUsed{V: 1, Keys: []keyUse{}}
	for fingerprint, at := range k.used {
		recorded.Keys = append(recorded.Keys, keyUse{Fingerprint: fingerprint, At: int(at)})
	}
	k.mu.Unlock()
	sort.Slice(recorded.Keys, func(i, j int) bool { return recorded.Keys[i].Fingerprint < recorded.Keys[j].Fingerprint })
	data, err := json.MarshalIndent(recorded, "", "  ")
	if err != nil {
		return
	}
	path := filepath.Join(k.dir, sshKeysUsedFile)
	if os.WriteFile(path+".new", append(data, '\n'), 0o600) == nil {
		_ = os.Rename(path+".new", path)
	}
}

// strongKey reports whether a client key is of a kind the gateway accepts: ed25519, ECDSA on
// the NIST curves, or RSA of at least 3072 bits.
func strongKey(key ssh.PublicKey) bool {
	switch key.Type() {
	case ssh.KeyAlgoED25519, ssh.KeyAlgoECDSA256, ssh.KeyAlgoECDSA384, ssh.KeyAlgoECDSA521:
		return true
	case ssh.KeyAlgoRSA:
		parsed, ok := key.(ssh.CryptoPublicKey)
		if !ok {
			return false
		}
		public, ok := parsed.CryptoPublicKey().(*rsa.PublicKey)
		return ok && public.N.BitLen() >= 3072
	}
	return false
}
