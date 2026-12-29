package gateway_test

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func (h *harness) linkKey() string { return filepath.Join(h.stateDir, "ssh", "upstream_ed25519_key") }

func TestTheGatewaysKeyIsMadeOnTheFirstStartAndKept(t *testing.T) {
	h := start(t)
	before := map[string]string{}
	for name, mode := range map[string]os.FileMode{h.linkKey(): 0o600, h.linkKey() + ".pub": 0o644} {
		info, err := os.Stat(name)
		if err != nil || info.Mode().Perm() != mode {
			t.Errorf("%s: %v, %v", name, info, err)
		}
		data, _ := os.ReadFile(name)
		before[name] = string(data)
	}
	if dir, _ := os.Stat(filepath.Dir(h.linkKey())); dir.Mode().Perm() != 0o700 {
		t.Errorf("the directory: %v", dir.Mode())
	}
	if !strings.HasPrefix(before[h.linkKey()], "-----BEGIN OPENSSH "+"PRIVATE KEY-----") || !strings.HasSuffix(before[h.linkKey()+".pub"], " devbox-gateway\n") {
		t.Errorf("the key: %q", before[h.linkKey()+".pub"])
	}
	// A gateway that starts again is the same client to the VM, and a private key that became
	// readable is made private again.
	h.shutdown()
	if err := os.Chmod(h.linkKey(), 0o644); err != nil {
		t.Fatal(err)
	}
	h.run(sysClock(), testTimings())
	for name, was := range before {
		if data, _ := os.ReadFile(name); string(data) != was {
			t.Errorf("%s changed over a restart", name)
		}
	}
	eventually(t, "the private key to be private again", func() bool {
		info, err := os.Stat(h.linkKey())
		return err == nil && info.Mode().Perm() == 0o600
	})
}

func TestAVMThatRefusesTheGatewayOrChangedItsKeyIsAHealthProblem(t *testing.T) {
	h := start(t)
	h.awake()
	says := func(want ...string) {
		t.Helper()
		eventually(t, "health to say "+strings.Join(want, ", "), func() bool {
			var link []string
			for _, problem := range h.health().Problems {
				if strings.Contains(problem, "SSH") {
					link = append(link, problem)
				}
			}
			return strings.Join(link, ";") == strings.Join(want, ";")
		})
	}
	says()

	// The VM no longer has the gateway's key.
	upstream, _ := os.ReadFile(h.linkKey() + ".pub")
	h.vm.sshd.Forget()
	says("the VM rejected the gateway's SSH key")
	eventually(t, "the log to say what to do", func() bool {
		return strings.Contains(h.logs.String(), "the devbox rejected the gateway's SSH key; run `devbox up` on the server")
	})
	// Put back: the next command works and the problem is gone.
	h.vm.sshd.Authorize(string(upstream))
	says()

	// The VM answers with another host key than the one `devbox up` recorded: nothing runs there.
	h.vm.sshd.NewHostKey()
	says("the VM's SSH host key changed")
	ran := len(h.vm.Commands())
	never(t, "a command in a devbox whose host key is not the recorded one", func() bool { return len(h.vm.Commands()) > ran })
}
