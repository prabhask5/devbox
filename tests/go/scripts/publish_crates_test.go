package scripts_test

import (
	"os"
	"path/filepath"
	"testing"
)

// crates.io keeps a version for ever, so the script publishes only what is at the version it was
// asked for: the libraries at theirs, the command at the workspace's (which is the release's).
// cargo here is a script that says what it was asked to do.
func TestPublishCratesPublishesOnlyTheVersionItWasAskedFor(t *testing.T) {
	library := "[package]\nversion = \"0.2.0\"\n"
	root := fixtureRepo(t, "publish-crates.sh",
		file{path: "Cargo.toml", content: "[workspace]\n\n[workspace.package]\nversion = \"1.2.3\"\nedition = \"2024\"\n\n[workspace.dependencies]\ndevbox-core = { path = \"crates/devbox-core\", version = \"0.2.0\" }\n"},
		file{path: "crates/devbox-core/Cargo.toml", content: library},
		file{path: "crates/devbox-sync/Cargo.toml", content: library},
		file{path: "crates/devbox-context/Cargo.toml", content: library},
	)
	tools := t.TempDir()
	if err := os.WriteFile(filepath.Join(tools, "cargo"), []byte("#!/bin/sh\necho \"cargo $*\"\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	env := []string{"PATH=" + tools + string(os.PathListSeparator) + os.Getenv("PATH")}
	for _, c := range []struct {
		args []string
		code int
		want string
	}{
		{[]string{"--dry-run"}, 0, "cargo publish -p devbox-core -p devbox-sync -p devbox-context -p devbox-cli --dry-run --locked --quiet\n"},
		{[]string{"0.2.0"}, 0, "cargo publish -p devbox-core -p devbox-sync -p devbox-context --locked\n"},
		{[]string{"0.3.0"}, 1, "crates/devbox-core/Cargo.toml is not at version 0.3.0: set it, commit, and tag again\n"},
		{[]string{"--cli", "1.2.3"}, 0, "cargo publish -p devbox-cli --locked\n"},
		// Not the version of a dependency, which is also a line of that file.
		{[]string{"--cli", "0.2.0"}, 1, "Cargo.toml's workspace version is not 0.2.0: set it, commit, and tag again\n"},
		{[]string{"--cli", "1.2.4"}, 1, "Cargo.toml's workspace version is not 1.2.4: set it, commit, and tag again\n"},
	} {
		code, out := runScript(t, filepath.Join(root, "scripts/publish-crates.sh"), env, c.args...)
		if code != c.code || out != c.want {
			t.Errorf("%v: exit %d\n%s", c.args, code, out)
		}
	}
}
