// Package vmcmd stands in for what the gateway runs in the VM over SSH: `rex server status`,
// and `devbox busy`, `wake` and `maintain`. Each prints what the shared fixtures in
// tests/fixtures/contracts say the real one prints, so the gateway is tested against the same
// output the Rust tests hold `devbox` to.
package vmcmd

import (
	"fmt"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"strings"

	"github.com/prabhask5/devbox/tests/fakes/sshd"
)

// Contracts is tests/fixtures/contracts in this checkout.
func Contracts() string {
	_, file, _, _ := runtime.Caller(0)
	return filepath.Join(filepath.Dir(file), "..", "..", "fixtures", "contracts")
}

// EditorPassword is code-server's password in the fake VM.
const EditorPassword = "FAKE-editor-password"

// Install makes s answer the gateway's commands: Rex's server answers, nothing keeps the VM
// busy, a wake's sync has nothing to do, and maintenance is not due. ran, when not nil, is
// told each command. A test replaces one with s.Program. code-server's configuration has
// EditorPassword.
func Install(s *sshd.Server, ran func(string)) error {
	idle, err := os.ReadFile(filepath.Join(Contracts(), "busy.idle.json"))
	if err != nil {
		return err
	}
	synced, err := os.ReadFile(filepath.Join(Contracts(), "wake.synced.jsonl"))
	if err != nil {
		return err
	}
	record := func(command string) {
		if ran != nil {
			ran(command)
		}
	}
	s.Program("sudo", func(args []string, _ io.Reader, _, stderr io.Writer) uint32 {
		record("sudo " + strings.Join(args, " "))
		if len(args) == 3 && args[0] == "-n" && args[1] == "/usr/local/sbin/devbox-set-clock" {
			return 0
		}
		_, _ = fmt.Fprintf(stderr, "sudo: a password is required\n")
		return 1
	})
	s.Program("rex", func(args []string, _ io.Reader, _, _ io.Writer) uint32 {
		record("rex " + strings.Join(args, " "))
		return 0
	})
	// The only file the gateway reads in the VM: how code-server wants to be logged in to.
	s.Program("sed", func(_ []string, _ io.Reader, stdout, _ io.Writer) uint32 {
		_, _ = fmt.Fprintf(stdout, "auth password\npassword %s\n", EditorPassword)
		return 0
	})
	s.Program(".local/bin/devbox", func(args []string, _ io.Reader, stdout, stderr io.Writer) uint32 {
		if args[0] == "nudge" {
			// As a devbox older than the poke answers: the gateway then asks no more until the
			// next wake. A test of the poke installs its own (see TestASleepAskedInTheVM…).
			_, _ = io.WriteString(stderr, "devbox: unknown command nudge\n")
			return 2
		}
		record("devbox " + strings.Join(args, " "))
		switch args[0] {
		case "busy":
			_, _ = stdout.Write(idle)
		case "wake":
			_, _ = stdout.Write(synced)
		case "maintain":
			_, _ = io.WriteString(stdout, `{"due":false,"last":0,"ran":false,"v":1}`+"\n")
		default:
			_, _ = fmt.Fprintf(stderr, "devbox: unknown command %s\n", args[0])
			return 2
		}
		return 0
	})
	return nil
}
