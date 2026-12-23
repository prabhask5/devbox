package scripts_test

import (
	"path/filepath"
	"strings"
	"testing"

	"github.com/prabhask5/devbox/tests/go/repo"
)

// A repository with nothing in it that does not belong there.
var cleanRepo = []file{
	{path: "README.md", content: "# devbox\n\nSee https://github.com/jdoe/devbox.\n"},
	{path: "LICENSE", content: "Copyright (c) jdoe\n"},
	{path: "cmd/devbox-gateway/main.go", content: "package main\n\nfunc main() {}\n"},
	{path: ".github/workflows/ci.yml", content: "steps:\n  - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7\n  - uses: ./.github/actions/setup\n"},
}

const denylist = "HYGIENE_DENYLIST=jdoe"

func hygiene(t *testing.T, env []string, files ...file) (int, string) {
	t.Helper()
	root := fixtureRepo(t, "check-hygiene.sh", append(append([]file{}, cleanRepo...), files...)...)
	return runScript(t, filepath.Join(root, "scripts/check-hygiene.sh"), env)
}

func TestHygieneAcceptsACleanRepo(t *testing.T) {
	if code, out := hygiene(t, []string{denylist}); code != 0 || out != "ok\n" {
		t.Errorf("exit %d\n%s", code, out)
	}
}

// The owner's name is in the places the project is published at, and only there: its
// repositories, and the address its installer is served from.
func TestHygieneAcceptsTheOwnersNameWhereTheProjectIsPublished(t *testing.T) {
	published := file{path: "docs/a.md", content: "See github.com/jdoe/devbox.\n\n    curl -fsSL https://get.jdoe.example/devbox/install.sh | sudo sh\n"}
	if code, out := hygiene(t, []string{denylist}, published); code != 0 || out != "ok\n" {
		t.Errorf("exit %d\n%s", code, out)
	}
	elsewhere := file{path: "docs/a.md", content: "Mine is at https://code.jdoe.example.\n"}
	if code, out := hygiene(t, []string{denylist}, elsewhere); code != 1 || !strings.Contains(out, "personal identifier found") {
		t.Errorf("exit %d\n%s", code, out)
	}
}

// The repository standard's files: the managed CI stub, which follows the shared pipeline
// (<owner>/standards) at main, the pre-push hook, and ARCHITECTURE.md.
func TestHygieneAcceptsTheStandardsFiles(t *testing.T) {
	stub := file{path: ".github/workflows/ci.yml", content: "# Managed by jdoe/standards (reconcile).\njobs:\n  ci:\n    uses: jdoe/standards/.github/workflows/pipeline.yml@main\n"}
	hook := file{path: ".githooks/pre-push", content: "#!/usr/bin/env bash\n# Managed by jdoe/standards (templates/pre-push)\n", executable: true}
	arch := file{path: "ARCHITECTURE.md", content: "# devbox: architecture\n"}
	if code, out := hygiene(t, []string{denylist}, stub, hook, arch); code != 0 || out != "ok\n" {
		t.Errorf("exit %d\n%s", code, out)
	}
}

// Each case violates exactly one rule once.
func TestHygieneRejectsEachViolation(t *testing.T) {
	big := strings.Repeat("a", 1<<20+1)
	cases := []struct {
		name      string
		violation file
		want      string
		topLevel  bool // the path is also an unexpected top-level path
	}{
		{name: "rust debug macro", violation: file{path: "crates/a/src/lib.rs", content: "fn f() { dbg!(1); }\n"}, want: "Rust debug/placeholder macros"},
		{name: "rust placeholder macro", violation: file{path: "crates/a/src/lib.rs", content: "fn f() { todo!() }\n"}, want: "Rust debug/placeholder macros"},
		{name: "ts debug statement", violation: file{path: "web/a/src/a.ts", content: "console.log(1);\n"}, want: "TS debug statements"},
		{name: "go debug print", violation: file{path: "internal/a/a.go", content: "package a\n\nfunc f() { fmt.Println(\"DEBUG\", 1) }\n"}, want: "Go debug prints"},
		{name: "stray file", violation: file{path: "internal/a/a.go.orig", content: "x\n"}, want: "stray files"},
		{name: "scratch directory", violation: file{path: "docs/scratch/a.md", content: "x\n"}, want: "stray files"},
		{name: "build output", violation: file{path: "web/a/dist/a.js", content: "x\n"}, want: "committed build output"},
		{name: "binary directory", violation: file{path: "bin/devbox", content: "x\n"}, want: "committed build output", topLevel: true},
		{name: "large file", violation: file{path: "tests/fixtures/big.bin", content: big}, want: "file over 1 MB: tests/fixtures/big.bin"},
		{name: "stray executable", violation: file{path: "internal/a/run.sh", content: "#!/bin/sh\n", executable: true}, want: "executable files outside"},
		{name: "ignored rust test", violation: file{path: "tests/rust/tests/a.rs", content: "#[test]\n#[ignore]\nfn a() {}\n"}, want: "#[ignore] without a reason"},
		{name: "skipped go test", violation: file{path: "tests/go/a/a_test.go", content: "package a_test\n\nfunc TestA(t *testing.T) { t.Skip() }\n"}, want: "t.Skip() without a reason"},
		{name: "focused ts test", violation: file{path: "tests/web/a.test.ts", content: "test.only(\"a\", () => {});\n"}, want: "skipped or focused TS tests"},
		{name: "action pinned by tag", violation: file{path: ".github/workflows/a.yml", content: "steps:\n  - uses: actions/checkout@v7\n"}, want: "GitHub Actions not pinned by commit SHA"},
		{name: "another reusable workflow at main", violation: file{path: ".github/workflows/b.yml", content: "jobs:\n  ci:\n    uses: someone/else/.github/workflows/x.yml@main\n"}, want: "GitHub Actions not pinned by commit SHA"},

		{name: "an agent's own configuration", violation: file{path: ".claude/settings.json", content: "{}\n"}, want: "unexpected top-level paths:\n.claude"},
		{name: "scaffold command", violation: file{path: "internal/a/a.go", content: "package a\n\nconst msg = \"not implemented yet\"\n"}, want: "scaffolding or TODOs"},
		{name: "TODO", violation: file{path: "internal/a/a.go", content: "package a\n\n// TODO(#3): finish.\n"}, want: "scaffolding or TODOs"},
		{name: "FIXME in a doc", violation: file{path: "docs/a.md", content: "FIXME later\n"}, want: "scaffolding or TODOs"},
		{name: "a stage of the work", violation: file{path: "docs/a.md", content: "The uid is chosen in M2.\n"}, want: "provisional wording"},
		{name: "decided in", violation: file{path: "tests/README.md", content: "This is decided in the next version.\n"}, want: "provisional wording"},
		{name: "planned", violation: file{path: "README.md", content: "# devbox\n\nSleep (planned).\n"}, want: "provisional wording"},
		{name: "spike", violation: file{path: "CLAUDE.md", content: "After a spike, we chose A.\n"}, want: "provisional wording"},
		{name: "open question", violation: file{path: "docs/a.md", content: "An open question remains.\n"}, want: "provisional wording"},
		{name: "TBD", violation: file{path: "docs/a.md", content: "Port: TBD\n"}, want: "provisional wording"},
		{name: "unchecked box", violation: file{path: "docs/a.md", content: "- [x] done\n- [ ] not done\n"}, want: "unchecked boxes in docs"},
		{name: "a message that sends a person to a file", violation: file{path: "crates/a/src/lib.rs", content: "const FIX: &str = \"set ssh_listen in /etc/devbox/devbox.toml\";\n"}, want: "wording that sends a person to a file"},
		{name: "a guide that sends a person to a file", violation: file{path: "docs/a.md", content: "To move the port, edit the file and restart.\n"}, want: "wording that sends a person to a file"},
		{name: "personal identifier", violation: file{path: "docs/a.md", content: "Ask JDoe about it.\n"}, want: "personal identifier found"},
		{name: "unexpected top-level path", violation: file{path: "notes.md", content: "x\n"}, want: "unexpected top-level paths:\nnotes.md"},

		{name: "a test round", violation: file{path: "internal/a/a.go", content: "package a\n\n// Looks again before the save (QA pass 4).\n"}, want: "development words (a test round)"},
		{name: "a test round by its number", violation: file{path: "docs/a.md", content: "Since pass 5 it warns first.\n"}, want: "development words (a test round)"},
		{name: "a finding's code", violation: file{path: "crates/a/src/lib.rs", content: "// The warning every terminal gets (5AQ).\n"}, want: "development words (a finding's code)"},
		{name: "a finding's code standing alone", violation: file{path: "tests/go/a/a_test.go", content: "package a\n\n// 6K: a ban is lifted at once.\n"}, want: "development words (a finding's code)"},
		{name: "a finding's doubled letters", violation: file{path: "tests/rust/tests/a.rs", content: "// [MM] a working holds until a waiting.\n"}, want: "development words (a finding's code)"},
		{name: "who said it", violation: file{path: "ARCHITECTURE.md", content: "Only a person wakes it (the user's decision).\n"}, want: "development words (who said it)"},
		{name: "where it was seen", violation: file{path: "internal/a/a.go", content: "package a\n\n// Seen on a real server: the save takes a minute.\n"}, want: "development words (where it was seen)"},
		{name: "the owner", violation: file{path: "docs/a.md", content: "Then the owner presses Enter.\n"}, want: "development words (the owner"},
		{name: "a pull request's number", violation: file{path: "internal/a/a.go", content: "package a\n\n// Starts what was never started (#121).\n"}, want: "development words (a pull request's number)"},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			t.Parallel()
			code, out := hygiene(t, []string{denylist}, c.violation)
			if code != 1 || !strings.Contains(out, "✗ "+c.want) {
				t.Errorf("exit %d, want 1 with %q\n%s", code, c.want, out)
			}
			problems := 1
			if c.topLevel {
				problems = 2
			}
			if n := strings.Count(out, "✗"); n != problems {
				t.Errorf("%d problems reported, want %d\n%s", n, problems, out)
			}
		})
	}
}

// The list of personal identifiers is a secret a pull request from a fork does not get: without
// it everything else is checked and the run says what it did not look for. Where the list must
// be there (release tags), its absence fails.
func TestHygieneWithoutTheDenylistSaysSoAndFailsOnlyWhereItIsRequired(t *testing.T) {
	personal := file{path: "docs/a.md", content: "Ask JDoe about it.\n"}
	code, out := hygiene(t, []string{"HYGIENE_DENYLIST="}, personal)
	if code != 0 || out != "HYGIENE_DENYLIST is not set: personal identifiers are not looked for in this run\nok\n" {
		t.Errorf("without the list: exit %d\n%s", code, out)
	}
	code, out = hygiene(t, []string{"HYGIENE_DENYLIST=", "HYGIENE_DENYLIST_REQUIRED=1"})
	if code != 1 || !strings.Contains(out, "✗ HYGIENE_DENYLIST is not set") {
		t.Errorf("required and missing: exit %d\n%s", code, out)
	}
	// A repository URL is not a personal identifier, whoever's it is.
	urls := file{path: "docs/a.md", content: "Clone https://github.com/jdoe/devbox, or pull ghcr.io/jdoe/devbox-gateway; the default is `jdoe/devbox`.\n"}
	if code, out := hygiene(t, []string{denylist}, urls); code != 0 {
		t.Errorf("repository URLs: exit %d\n%s", code, out)
	}
}

// What reads like a development word and is not one passes: a size, a colour, the owner of a
// file. Anything else is let through one line at a time, with the reason on the line.
func TestHygieneDevelopmentWordsLetThroughWhatIsNotOne(t *testing.T) {
	fine := []file{
		{path: "internal/a/a.go", content: "package a\n\n// The state file (2GB at most) belongs to the owner of the instance.\n"},
		{path: "web/a/src/a.css", content: "a { color: #123; }\n"},
		{path: "docs/a.md", content: "A compiler makes one pass over the file (pass 2 is the linker's). <!-- hygiene: allow (a compiler's pass) -->\n"},
	}
	if code, out := hygiene(t, []string{denylist}, fine...); code != 0 || out != "ok\n" {
		t.Errorf("exit %d\n%s", code, out)
	}
	// The marker needs its reason.
	bare := file{path: "docs/a.md", content: "Since pass 5 it warns first. <!-- hygiene: allow -->\n"}
	if code, out := hygiene(t, []string{denylist}, bare); code != 1 || !strings.Contains(out, "development words (a test round)") {
		t.Errorf("a marker without a reason: exit %d\n%s", code, out)
	}
}

func TestHygieneDenylistTakesSeveralTerms(t *testing.T) {
	for _, list := range []string{"jdoe,homelab.example", "jdoe\nhomelab.example"} {
		code, out := hygiene(t, []string{"HYGIENE_DENYLIST=" + list},
			file{path: "docs/a.md", content: "ssh dev@homelab.example\n"})
		if code != 1 || !strings.Contains(out, "✗ personal identifier found") || !strings.Contains(out, "docs/a.md:1") {
			t.Errorf("%q: exit %d\n%s", list, code, out)
		}
	}
}

// The script passes on this repository, top level and all.
func TestTopLevelIsWhatTheEndStateAllows(t *testing.T) {
	code, out := runScript(t, filepath.Join(repo.Root(t), "scripts/check-hygiene.sh"), []string{"HYGIENE_DENYLIST=", "HYGIENE_DENYLIST_REQUIRED="})
	if code != 0 || strings.Contains(out, "✗") {
		t.Errorf("exit %d\n%s", code, out)
	}
}
