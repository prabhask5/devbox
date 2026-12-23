package scripts_test

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// ARCHITECTURE.md § Automatic updates: after v1.0.0, every merge to main that changes shipped code is released as
// the next v1.<n>.0; a merge of only tests or docs is not. The major is the workspace's.
func TestTheNextReleaseIsTheNextNumberWhenShippedCodeChanged(t *testing.T) {
	workspace := func(version string) string {
		return "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"" + version + "\"\nedition = \"2024\"\n\n[workspace.dependencies]\ndevbox-core = { path = \"crates/devbox-core\", version = \"9.9.9\" }\n"
	}
	root := fixtureRepo(t, "next-release.sh",
		file{path: "internal/gateway/gateway.go", content: "package gateway\n"},
		file{path: "docs/a.md", content: "a\n"},
		file{path: "Cargo.toml", content: workspace("1.0.0")})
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

	// Before v1.0.0, with only pre-releases and another major's releases: none.
	git("tag", "v1.0.0-rc.4")
	git("tag", "v2.7.0")
	git("tag", "v0.9.0")
	if out, why := next(); out != "" || !strings.Contains(why, "the first, v1.0.0, is tagged by hand") {
		t.Errorf("before v1.0.0: %q %q", out, why)
	}

	git("tag", "v1.0.0")
	if out, why := next(); out != "" || why != "nothing that ships changed since v1.0.0\n" {
		t.Errorf("at v1.0.0: %q %q", out, why)
	}
	change("docs/a.md", "b\n")
	change("tests/go/x_test.go", "package x\n")
	if out, _ := next(); out != "" {
		t.Errorf("after docs and tests: %q", out)
	}
	change("internal/gateway/gateway.go", "package gateway // changed\n")
	if out, _ := next(); out != "v1.1.0\n" {
		t.Errorf("after the gateway changed: %q", out)
	}

	// Numbers, not text: v1.10.0 comes after v1.9.0.
	git("tag", "v1.9.0")
	change("crates/devbox-cli/src/lib.rs", "// changed\n")
	if out, _ := next(); out != "v1.10.0\n" {
		t.Errorf("after v1.9.0: %q", out)
	}
	git("tag", "v1.10.0")
	change("Cargo.lock", "# changed\n")
	if out, _ := next(); out != "v1.11.0\n" {
		t.Errorf("after v1.10.0: %q", out)
	}

	// A patch made by hand is a release like any: the next automatic one is the next minor.
	git("tag", "v1.11.2")
	change("install.sh", "# changed\n")
	if out, _ := next(); out != "v1.12.0\n" {
		t.Errorf("after v1.11.2: %q", out)
	}

	// The next major begins by hand, as the first did, and then counts by itself.
	change("Cargo.toml", workspace("3.0.0"))
	if out, why := next(); out != "" || !strings.Contains(why, "the first, v3.0.0, is tagged by hand") {
		t.Errorf("at the next major: %q %q", out, why)
	}
	git("tag", "v3.0.0")
	change("internal/gateway/gateway.go", "package gateway // changed again\n")
	if out, _ := next(); out != "v3.1.0\n" {
		t.Errorf("after v3.0.0: %q", out)
	}
}
