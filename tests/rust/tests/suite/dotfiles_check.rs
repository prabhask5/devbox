//! `devbox dotfiles check` (`devbox_core::dotfiles::check`) against the example dotfiles of
//! `tests/fixtures/dotfiles`, copies of it broken one way at a time, an install script run twice
//! in a throwaway home, and kits fetched from bare repositories that play GitHub.

use std::path::{Path, PathBuf};

use devbox_core::dotfiles::{Check, Checked, check};
use devbox_core::system::Host;
use devbox_tests::sandbox::{Sandbox, TempDir};

/// A copy of the example dotfiles, to break.
fn example(into: &Path) -> PathBuf {
    let dir = into.join("dotfiles");
    let ran = std::process::Command::new("cp")
        .args([
            "-R",
            &devbox_tests::repo("tests/fixtures/dotfiles").to_string_lossy(),
            &dir.to_string_lossy(),
        ])
        .status()
        .unwrap();
    assert!(ran.success());
    dir
}

/// What breaks a copy of the example in one way.
type Breaker = Box<dyn Fn(&Path)>;

fn checked(dir: &Path, deep: bool, scratch: &Path) -> Checked {
    check(&Host::new(), &Check { dir, deep, kits: false, scratch: Some(scratch) })
}

fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn the_example_dotfiles_check_out() {
    let tmp = TempDir::new();
    let dir = example(tmp.path());
    let found = checked(&dir, false, tmp.path());
    assert!(found.problems.is_empty(), "{:#?}", found.problems);
    assert!(
        found.checked.iter().any(|c| c.contains("paths devbox.toml names are there")),
        "{:#?}",
        found.checked
    );
    // Without a manifest there is nothing to be wrong.
    std::fs::remove_file(dir.join("devbox.toml")).unwrap();
    assert_eq!(checked(&dir, false, tmp.path()).problems, Vec::<String>::new());
}

#[test]
fn broken_dotfiles_are_named_one_problem_at_a_time() {
    let token = format!("{}{}", "ghp_", "FAKE0".repeat(8));
    let key = format!("-----BEGIN {} PRIVATE KEY-----", "OPENSSH");
    let cases: Vec<(&str, Breaker, &str)> = vec![
        (
            "an unknown key",
            Box::new(|d| write(d, "devbox.toml", "version = 1\n[vm]\npackagez = [\"x\"]\n")),
            "vm.packagez: unknown key",
        ),
        (
            "a manifest that is not TOML",
            Box::new(|d| write(d, "devbox.toml", "version = 1\n[vm\n")),
            "devbox.toml: line 2",
        ),
        (
            "a bad value",
            Box::new(|d| {
                write(d, "devbox.toml", "version = 1\n[kits]\nstandards = \"someone/standards\"\n");
            }),
            "kits.standards: expected github:",
        ),
        (
            "a path that is not there",
            Box::new(|d| std::fs::remove_file(d.join("agents/AGENTS.md")).unwrap()),
            "agents.instructions = \"agents/AGENTS.md\" is not there",
        ),
        (
            "JSON that is not",
            Box::new(|d| write(d, "code-server/settings.json", "{\"a\": ,}\n")),
            "code-server/settings.json: not JSON",
        ),
        (
            "bash that is not",
            Box::new(|d| write(d, "bashrc", "if then fi\n")),
            "bashrc: bash cannot read it",
        ),
        (
            "a git config that is not",
            Box::new(|d| write(d, "gitconfig", "[core\n")),
            "gitconfig: git cannot read it",
        ),
        (
            "an extension id that is not",
            Box::new(|d| write(d, "code-server/extensions.txt", "not an id\n")),
            "is not an extension id",
        ),
        (
            "a skill named otherwise",
            Box::new(|d| write(d, "agents/skills/example/SKILL.md", "---\nname: other\n---\n")),
            "must name example, its folder",
        ),
        (
            "a token",
            Box::new(move |d| write(d, "bashrc", &format!("export GH_TOKEN={token}\n"))),
            "bashrc:1: looks like a GitHub token",
        ),
        (
            "a private key",
            Box::new(move |d| write(d, "agents/key", &format!("{key}\n"))),
            "agents/key:1: looks like a private key",
        ),
        (
            "a hook that is not executable",
            Box::new(|d| {
                write(d, "hook.py", "#!/usr/bin/env python3\n");
                let mut text = std::fs::read_to_string(d.join("devbox.toml")).unwrap();
                text.push_str("\n[[agents.hooks]]\nevent = \"PreToolUse\"\nrun = \"hook.py\"\n");
                write(d, "devbox.toml", &text);
            }),
            "agents.hooks[0].run = \"hook.py\" is not an executable file",
        ),
    ];
    for (what, break_it, expected) in cases {
        let tmp = TempDir::new();
        let dir = example(tmp.path());
        break_it(&dir);
        let found = checked(&dir, false, tmp.path());
        assert!(
            found.problems.iter().any(|p| p.contains(expected)),
            "{what}: {expected:?} not in {:#?}",
            found.problems
        );
    }
}

#[test]
fn code_server_settings_may_have_comments_as_code_server_reads_them() {
    let tmp = TempDir::new();
    let dir = example(tmp.path());
    write(
        &dir,
        "code-server/settings.json",
        "{\n  // a comment, \"quoted\"\n  \"a\": \"http://x\", /* more */\n  \"b\": [1, 2,],\n}\n",
    );
    assert_eq!(checked(&dir, false, tmp.path()).problems, Vec::<String>::new());
}

#[test]
fn deep_runs_the_install_script_twice_in_a_throwaway_home() {
    let tmp = TempDir::new();
    let dir = example(tmp.path());
    // The example's script adds a line on every run.
    let found = checked(&dir, true, tmp.path());
    assert!(
        found.problems.iter().any(|p| p.contains(
            "install.sh: a second run changed what the first left: .local/share/example/runs"
        )),
        "{:#?}",
        found.problems
    );
    write(
        &dir,
        "install.sh",
        "#!/usr/bin/env bash\nset -eu\nmkdir -p \"$HOME/.local/share/example\"\necho installed > \"$HOME/.local/share/example/runs\"\n",
    );
    let found = checked(&dir, true, tmp.path());
    assert!(found.problems.is_empty(), "{:#?}", found.problems);
    assert!(found.checked.iter().any(|c| c.contains("the second run changed nothing")));
    write(&dir, "install.sh", "#!/usr/bin/env bash\nexit 3\n");
    let found = checked(&dir, true, tmp.path());
    assert!(
        found.problems.iter().any(|p| p.contains("its first run in a throwaway home failed")),
        "{:#?}",
        found.problems
    );
    // Nothing is left in the scratch place, and nothing reached the real home.
    let left: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("devbox-check"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn every_kit_named_is_fetched_and_must_be_version_1() {
    let mut s = Sandbox::new();
    let github = format!("file://{}/", s.root().join("remotes").display());
    s.set_env("DEVBOX_GITHUB_GIT", &github);
    for (name, manifest) in [("good", "version = 1\n"), ("newer", "version = 2\n")] {
        let repo = format!("someone/{name}");
        s.upstream(&repo);
        s.push_upstream(&repo, "main", "agent-kit.toml", manifest);
    }
    let dir = s.root().join("dotfiles");
    write(
        &dir,
        "devbox.toml",
        "version = 1\n[kits]\ngood = \"github:someone/good\"\nnewer = \"github:someone/newer\"\nmissing = \"github:someone/missing\"\n",
    );
    let found =
        check(&s.system, &Check { dir: &dir, deep: false, kits: true, scratch: Some(s.root()) });
    assert!(
        found
            .checked
            .iter()
            .any(|c| c.starts_with("the kit good (github:someone/good) is version 1")),
        "{:#?}",
        found.checked
    );
    assert!(
        found.problems.iter().any(|p| p.starts_with("kits.newer:") && p.contains("version 2")),
        "{:#?}",
        found.problems
    );
    assert!(
        found
            .problems
            .iter()
            .any(|p| p.starts_with("kits.missing:") && p.contains("could not be fetched"))
    );
    assert_eq!(found.problems.len(), 2);
    assert!(
        !s.root()
            .read_dir()
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("devbox-check"))
    );
}

#[test]
fn its_exit_code_makes_it_a_pre_push_hook() {
    let tmp = TempDir::new();
    let dir = example(tmp.path());
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut all = vec!["devbox", "dotfiles", "check"];
        all.extend_from_slice(args);
        let code = devbox_cli::run_on(&Host::new(), all, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap())
    };
    let path = dir.to_string_lossy().into_owned();
    let (code, out) = run(&[&path, "--offline"]);
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{out}");
    assert!(out.ends_with("\nThe dotfiles check out.\n"), "{out}");
    std::fs::remove_file(dir.join("bashrc")).unwrap();
    let (code, out) = run(&[&path, "--offline", "--json"]);
    assert_eq!(code, std::process::ExitCode::from(1));
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["ok"], serde_json::json!(false));
    assert_eq!(
        value["problems"],
        serde_json::json!(["devbox.toml: shell.bashrc = \"bashrc\" is not there"])
    );
}
