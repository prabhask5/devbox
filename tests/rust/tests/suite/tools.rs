//! The declarative keys of the dotfiles' manifest (`devbox_core::tools`): `[vm] mise`, `[vm] rust`
//! and `[agents.claude.settings]`, run in a throwaway home with `curl`, `mise` and `rustup`
//! standing in for the real ones, so that nothing reaches the network. Each twice, the second
//! run changing nothing; and together with a dotfiles' `install.sh` from before these keys,
//! which does the same things, as the unattended morning update meets it.

use std::collections::BTreeMap;
use std::path::Path;

use devbox_core::agents::Applied;
use devbox_core::config::{DotfilesManifest, dotfiles_manifest};
use devbox_tests::sandbox::Sandbox;
use serde_json::{Value, json};

/// The installers `curl` hands out, and what `mise` and `rustup` do: each writes down how it was
/// called, so a test sees what ran.
fn sandbox() -> Sandbox {
    let mut s = Sandbox::new();
    s.only_tools(&[
        "git", "bash", "sh", "mkdir", "touch", "chmod", "cat", "cp", "ln", "mv", "rm", "jq", "df",
    ]);
    let calls = s.root().join("calls");
    let stubs = s.root().join("stubs");
    std::fs::create_dir_all(&stubs).unwrap();
    let log = |name: &str| format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n", calls.display());
    let mise = log("mise")
        + "if [ \"$1\" = use ]; then\n  mkdir -p \"$HOME/.local/share/mise/shims\" \"$HOME/.config/mise\"\n  for s in node npm go gofmt; do touch \"$HOME/.local/share/mise/shims/$s\"; done\n  echo '[tools]' > \"$HOME/.config/mise/config.toml\"\nfi\n";
    for (name, text) in [("mise", mise), ("rustup", log("rustup"))] {
        use std::os::unix::fs::PermissionsExt;
        let path = stubs.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Each installer, as `curl` hands it out: it puts its program where the real one does.
    let curl = format!(
        "echo \"curl $*\" >> '{calls}'\ncase \"$*\" in\n  *mise.run*) echo 'mkdir -p \"$HOME/.local/bin\" && cp {stubs}/mise \"$HOME/.local/bin/mise\"' ;;\n  *sh.rustup.rs*) echo 'mkdir -p \"$HOME/.cargo/bin\" && cp {stubs}/rustup \"$HOME/.cargo/bin/rustup\"' ;;\nesac",
        calls = calls.display(),
        stubs = stubs.display()
    );
    s.program("curl", &curl);
    std::fs::create_dir_all(s.home().join(".claude")).unwrap();
    s
}

fn manifest(text: &str) -> DotfilesManifest {
    dotfiles_manifest("devbox.toml", text).unwrap().value
}

fn apply(s: &Sandbox, manifest: &DotfilesManifest) -> Applied {
    let mut done = Applied::default();
    devbox_core::tools::apply(
        &s.system,
        &s.home(),
        &manifest.vm,
        &manifest.agents.claude,
        &mut done,
    );
    done
}

fn calls(s: &Sandbox) -> Vec<String> {
    std::fs::read_to_string(s.root().join("calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Every path of the home with what it is, for comparing two moments.
fn snapshot(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, all: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.file_type().is_symlink() {
                all.insert(rel, format!("-> {}", std::fs::read_link(&path).unwrap().display()));
            } else if meta.is_dir() {
                walk(root, &path, all);
            } else {
                all.insert(rel, std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    let mut all = BTreeMap::new();
    walk(dir, dir, &mut all);
    all
}

const KEYS: &str = "version = 1\n[vm]\nmise = [\"node@lts\", \"pnpm@latest\", \"go@latest\", \"uv@latest\"]\nrust = { targets = [\"wasm32-unknown-unknown\"] }\n[agents.claude.settings]\nremoteControlAtStartup = true\n";

#[test]
fn each_key_installs_once_and_a_second_run_changes_nothing() {
    let s = sandbox();
    let keys = manifest(KEYS);
    let first = apply(&s, &keys);
    assert!(first.notes.is_empty(), "{:?}", first.notes);
    let home = s.home();
    assert!(home.join(".local/bin/mise").exists() && home.join(".cargo/bin/rustup").exists());
    assert_eq!(
        calls(&s),
        [
            "curl -fsSL https://mise.run",
            "mise use -g node@lts pnpm@latest go@latest uv@latest",
            "curl -fsSL https://sh.rustup.rs",
            "rustup target add wasm32-unknown-unknown",
        ]
    );
    for shim in ["go", "gofmt", "node", "npm"] {
        assert_eq!(
            std::fs::read_link(home.join(".local/bin").join(shim)).unwrap(),
            home.join(".local/share/mise/shims").join(shim),
            "{shim} is found by every shell"
        );
    }
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(home.join(".claude/settings.json")).unwrap())
            .unwrap();
    assert_eq!(settings, json!({"remoteControlAtStartup": true}));

    let before = snapshot(&home);
    let second = apply(&s, &keys);
    assert!(
        second.changed.is_empty() && second.notes.is_empty(),
        "{:?} {:?}",
        second.changed,
        second.notes
    );
    assert_eq!(snapshot(&home), before);
    assert_eq!(calls(&s).len(), 4, "nothing ran again");

    // One more tool: only then does mise run again. Rust alone: rustup, no target.
    apply(&s, &manifest(&KEYS.replace("\"uv@latest\"", "\"uv@latest\", \"bun@latest\"")));
    assert_eq!(
        calls(&s).last().unwrap(),
        "mise use -g node@lts pnpm@latest go@latest uv@latest bun@latest"
    );
    let rust_alone = sandbox();
    apply(&rust_alone, &manifest("version = 1\n[vm]\nrust = {}\n"));
    apply(&rust_alone, &manifest("version = 1\n[vm]\nrust = {}\n"));
    assert_eq!(calls(&rust_alone), ["curl -fsSL https://sh.rustup.rs"]);
}

#[test]
fn claude_s_settings_keep_what_claude_code_or_the_owner_set() {
    let s = sandbox();
    let path = s.home().join(".claude/settings.json");
    let hooks = json!({"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "audit.sh"}]}]});
    let keys = manifest("version = 1\n[agents.claude.settings]\nremoteControlAtStartup = true\n");
    for (theirs, expected) in [
        (json!({"model": "opus"}), json!({"model": "opus", "remoteControlAtStartup": true})),
        (json!({"remoteControlAtStartup": false}), json!({"remoteControlAtStartup": false})),
        (json!({"hooks": hooks}), json!({"hooks": hooks, "remoteControlAtStartup": true})),
    ] {
        let s = sandbox();
        std::fs::write(s.home().join(".claude/settings.json"), theirs.to_string()).unwrap();
        apply(&s, &keys);
        apply(&s, &keys);
        let now: Value = serde_json::from_str(
            &std::fs::read_to_string(s.home().join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(now, expected, "{theirs}");
    }
    // The key leaves the manifest: devbox takes out what it put in, unless it was changed since.
    apply(&s, &keys);
    apply(&s, &manifest("version = 1\n"));
    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), "{}");
    apply(&s, &keys);
    std::fs::write(&path, json!({"remoteControlAtStartup": false}).to_string()).unwrap();
    apply(&s, &manifest("version = 1\n"));
    let now: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(now, json!({"remoteControlAtStartup": false}), "the owner's choice stays");
}

/// What the owner's `install.sh` did before the manifest had these keys, as it is in their
/// dotfiles until they slim down: the same tools and the same key, each step checking first.
const OLD_INSTALL: &str = r#"#!/usr/bin/env bash
set -euo pipefail
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
command -v mise >/dev/null || curl -fsSL https://mise.run | sh
mise use -g node@lts pnpm@latest go@latest uv@latest
mkdir -p "$HOME/.local/bin"
for tool in go gofmt; do ln -sfn "$HOME/.local/share/mise/shims/$tool" "$HOME/.local/bin/$tool"; done
command -v rustup >/dev/null || curl -fsSL https://sh.rustup.rs | sh -s -- -y --no-modify-path
rustup target add wasm32-unknown-unknown
settings="$HOME/.claude/settings.json"
mkdir -p "$HOME/.claude"
[ -s "$settings" ] || echo '{}' >"$settings"
if ! jq -e 'has("remoteControlAtStartup")' "$settings" >/dev/null; then
  jq '.remoteControlAtStartup = true' "$settings" >"$settings.new"
  mv "$settings.new" "$settings"
fi
"#;

#[test]
fn with_the_dotfiles_install_sh_doing_the_same_nothing_is_changed_twice() {
    for devbox_first in [true, false] {
        let s = sandbox();
        let script = s.root().join("install.sh");
        std::fs::write(&script, OLD_INSTALL).unwrap();
        let run_old = || {
            let ran = std::process::Command::new("bash")
                .arg(&script)
                .env("HOME", s.home())
                .env("PATH", s.root().join("bin"))
                .output()
                .unwrap();
            assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        };
        let keys = manifest(KEYS);
        // The morning update's order (devbox, then the script) and the other one.
        if devbox_first {
            apply(&s, &keys);
            run_old();
        } else {
            run_old();
            apply(&s, &keys);
        }
        let installers = calls(&s).iter().filter(|c| c.starts_with("curl")).count();
        assert_eq!(installers, 2, "each installer once: {:?}", calls(&s));
        let settled = snapshot(&s.home());
        // Both again, as every later update and `devbox up --dotfiles` do.
        apply(&s, &keys);
        run_old();
        apply(&s, &keys);
        assert_eq!(snapshot(&s.home()), settled, "devbox first: {devbox_first}");
        let settings: Value = serde_json::from_str(
            &std::fs::read_to_string(s.home().join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(settings, json!({"remoteControlAtStartup": true}));
        assert_eq!(
            std::fs::read_link(s.home().join(".local/bin/go")).unwrap(),
            s.home().join(".local/share/mise/shims/go")
        );
    }
}
