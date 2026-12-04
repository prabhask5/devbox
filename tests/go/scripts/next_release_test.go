package scripts_test

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// ARCHITECTURE.md § Automatic updates: after v2.0.0, every merge to main that changes shipped code is released as
// the next v2.<n>.0; a merge of only tests or docs is not.
func TestTheNextReleaseIsTheNextNumberWhenShippedCodeChanged(t *testing.T) {
	root := fixtureRepo(t, "next-release.sh", file{path: "internal/gateway/gateway.go", content: "package gateway\n"}, file{path: "docs/a.md", content: "a\n"})
	git := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = root
		cmd.Env = append(os.Environ(), "GIT_AUTHOR_NAME=dev", "GIT_AUTHOR_EMAIL=dev@example.com", "GIT_COMMITTER_NAME=dev", "GIT_COMMITTER_EMAIL=dev@example.com")
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	change := func(path, content string) {
		t.Helper()
		if err := os.MkdirAll(filepath.Dir(filepath.Join(root, path)), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(root, path), []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "-A")
		git("commit", "-q", "-m", "change "+path)
	}
	next := func() (string, string) {
		t.Helper()
		cmd := exec.Command("bash", filepath.Join(root, "scripts/next-release.sh"))
		var stdout, stderr strings.Builder
		cmd.Stdout, cmd.Stderr = &stdout, &stderr
		if err := cmd.Run(); err != nil {
			t.Fatalf("%v\n%s", err, stderr.String())
		}
		return stdout.String(), stderr.String()
	}
	git("commit", "-q", "-m", "first")

	// Before v2.0.0 (and with only v1 tags and pre-releases): none.
	git("tag", "v1.0.0-rc.4")
	git("tag", "v2.0.0-rc.1")
	if out, why := next(); out != "" || !strings.Contains(why, "the first, v2.0.0, is tagged by hand") {
		t.Errorf("before v2.0.0: %q %q", out, why)
	}

	git("tag", "v2.0.0")
	if out, why := next(); out != "" || why != "nothing that ships changed since v2.0.0\n" {
		t.Errorf("at v2.0.0: %q %q", out, why)
	}
	change("docs/a.md", "b\n")
	change("tests/go/x_test.go", "package x\n")
	if out, _ := next(); out != "" {
		t.Errorf("after docs and tests: %q", out)
	}
	change("internal/gateway/gateway.go", "package gateway // changed\n")
	if out, _ := next(); out != "v2.1.0\n" {
		t.Errorf("after the gateway changed: %q", out)
	}

	// Numbers, not text: v2.10.0 comes after v2.9.0.
	git("tag", "v2.9.0")
	change("crates/devbox-cli/src/lib.rs", "// changed\n")
	if out, _ := next(); out != "v2.10.0\n" {
		t.Errorf("after v2.9.0: %q", out)
	}
	git("tag", "v2.10.0")
	change("Cargo.lock", "# changed\n")
	if out, _ := next(); out != "v2.11.0\n" {
		t.Errorf("after v2.10.0: %q", out)
	}
}
