//! What the dotfiles' manifest asks to have installed for the owner, without a script of their
//! own: tools through mise (`[vm] mise`), Rust through rustup (`[vm] rust`), and keys of Claude
//! Code's settings (`[agents.claude.settings]`) (ARCHITECTURE.md § Dotfiles).
//!
//! Each runs as the owner, in their home, and is idempotent: what was done is written down in
//! [`STATE`], and is done again only when the manifest asks for more or the tool is gone. So the
//! dotfiles' own `install.sh` may still do the same things (one from before the manifest had
//! these keys): both together change nothing twice. Nothing is uninstalled when a tool leaves
//! the manifest; a settings key devbox put in is taken out again, unless it was changed since.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::agents::Applied;
use crate::config::{DotfilesClaude, DotfilesVm};
use crate::system::{Command, System};

/// What devbox installed and set for the owner, so that it is not done again.
pub const STATE: &str = ".local/state/devbox/tools.json";
/// mise's installer, run as the owner: it puts `mise` into `~/.local/bin`.
pub const MISE_INSTALLER: &str = "https://mise.run";
/// rustup's installer, run as the owner without changing their shell's files.
pub const RUSTUP_INSTALLER: &str = "https://sh.rustup.rs";
/// Where mise keeps its shims, in the owner's home.
pub const MISE_SHIMS: &str = ".local/share/mise/shims";

/// Brings the tools and settings of the manifest up to date. Best effort: what fails is said in
/// `done.notes` and tried again the next time.
pub fn apply(
    system: &dyn System,
    home: &Path,
    vm: &DotfilesVm,
    claude: &DotfilesClaude,
    done: &mut Applied,
) {
    let path = home.join(STATE);
    let mut state: Value = system
        .read(&path)
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let before = state.clone();
    mise(system, home, &vm.mise, &mut state, done);
    rust(system, home, vm.rust.as_ref().map(|r| r.targets.as_slice()), &mut state, done);
    claude_settings(system, home, &claude.settings, &mut state, done);
    if state != before {
        let _ = system.create_dir_all(&home.join(".local/state/devbox"), 0o755);
        let _ = system.write(&path, (state.to_string() + "\n").as_bytes(), 0o644);
    }
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

/// Runs a program of the owner's; what it printed on failure, in one line.
fn run(system: &dyn System, program: &str, args: &[&str], limit: u64) -> Result<(), String> {
    let command = Command::new(program, args.iter().copied()).timeout(Duration::from_secs(limit));
    match system.run(&command) {
        Ok(out) if out.success() => Ok(()),
        Ok(out) => {
            let why = out.error_text();
            Err(why.lines().last().unwrap_or("it failed").to_owned())
        }
        Err(error) => Err(error.to_string()),
    }
}

/// The program at `own` (in the home) when it is there, else `name` when `PATH` has it.
fn program(system: &dyn System, own: &Path, name: &str) -> Option<String> {
    if system.exists(own) {
        return Some(own.to_string_lossy().into_owned());
    }
    let found = system.run(&Command::new("sh", ["-c", &format!("command -v {name}")])).ok()?;
    found.success().then(|| found.text()).filter(|p| !p.is_empty())
}

/// An installer read from `url` and run with `sh`, as their own documentation says.
fn install(system: &dyn System, url: &str, args: &str) -> Result<(), String> {
    let script = format!("set -o pipefail 2>/dev/null; curl -fsSL {url} | sh -s -- {args}");
    run(system, "bash", &["-c", &script], 600)
}

fn mise(system: &dyn System, home: &Path, tools: &[String], state: &mut Value, done: &mut Applied) {
    if tools.is_empty() {
        return;
    }
    let own = home.join(".local/bin/mise");
    let mise = match program(system, &own, "mise") {
        Some(mise) => mise,
        None => match install(system, MISE_INSTALLER, "") {
            Ok(()) if system.exists(&own) => {
                done.changed.push("installed mise".to_owned());
                own.to_string_lossy().into_owned()
            }
            Ok(()) => {
                done.notes.push(format!("mise's installer ran and {} is not there", own.display()));
                return;
            }
            Err(why) => {
                done.notes.push(format!("mise could not be installed: {why}"));
                return;
            }
        },
    };
    let had = strings(&state["mise"]);
    if tools.iter().any(|t| !had.contains(t)) {
        let mut args = vec!["use", "-g"];
        args.extend(tools.iter().map(String::as_str));
        match run(system, &mise, &args, 1800) {
            Ok(()) => {
                done.changed.push(format!("mise use -g {}", tools.join(" ")));
                state["mise"] = json!(tools);
            }
            Err(why) => {
                done.notes.push(format!("mise could not install {}: {why}", tools.join(" ")));
            }
        }
    }
    link_shims(system, home, done);
}

/// Every shim of mise in `~/.local/bin`, where devbox links commands into `/usr/local/bin` from,
/// so that a shell that is not a login shell finds them too. A name there already is left alone;
/// a link of this kind whose shim is gone goes.
fn link_shims(system: &dyn System, home: &Path, done: &mut Applied) {
    let shims = home.join(MISE_SHIMS);
    let bin = home.join(".local/bin");
    for name in system.read_dir(&bin).unwrap_or_default() {
        let link = bin.join(&name);
        if system.read_link(&link).is_ok_and(|t| t.parent() == Some(shims.as_path()))
            && system.metadata(&link).is_err()
        {
            let _ = system.remove_file(&link);
        }
    }
    let mut names = system.read_dir(&shims).unwrap_or_default();
    names.sort();
    let _ = system.create_dir_all(&bin, 0o755);
    for name in names {
        let link = bin.join(&name);
        if system.read_link(&link).is_err()
            && !system.exists(&link)
            && system.symlink(&shims.join(&name), &link).is_ok()
        {
            done.changed.push(format!("linked {}", link.display()));
        }
    }
}

fn rust(
    system: &dyn System,
    home: &Path,
    targets: Option<&[String]>,
    state: &mut Value,
    done: &mut Applied,
) {
    let Some(targets) = targets else { return };
    let own: PathBuf = home.join(".cargo/bin/rustup");
    let rustup = if let Some(rustup) = program(system, &own, "rustup") {
        rustup
    } else {
        match install(system, RUSTUP_INSTALLER, "-y --no-modify-path --profile minimal") {
            Ok(()) if system.exists(&own) => done.changed.push("installed Rust".to_owned()),
            Ok(()) => {
                done.notes
                    .push(format!("rustup's installer ran and {} is not there", own.display()));
                return;
            }
            Err(why) => {
                done.notes.push(format!("Rust could not be installed: {why}"));
                return;
            }
        }
        own.to_string_lossy().into_owned()
    };
    let had = strings(&state["rust"]["targets"]);
    if targets.iter().any(|t| !had.contains(t)) {
        let mut args = vec!["target", "add"];
        args.extend(targets.iter().map(String::as_str));
        match run(system, &rustup, &args, 600) {
            Ok(()) => {
                done.changed.push(format!("rustup target add {}", targets.join(" ")));
                state["rust"]["targets"] = json!(targets);
            }
            Err(why) => {
                done.notes.push(format!("rustup could not add {}: {why}", targets.join(" ")));
            }
        }
    } else if !state["rust"].is_object() {
        state["rust"] = json!({"targets": targets});
    }
}

/// Puts the keys of `wanted` into Claude Code's settings where they are not set; one set to
/// something else stays as it is, by Claude Code or by the owner. A key devbox put in and the
/// manifest no longer has is taken out, when it still has the value devbox gave it.
fn claude_settings(
    system: &dyn System,
    home: &Path,
    wanted: &Map<String, Value>,
    state: &mut Value,
    done: &mut Applied,
) {
    let set_before = state["claude_settings"].as_object().cloned().unwrap_or_default();
    if wanted.is_empty() && set_before.is_empty() {
        return;
    }
    let dir = home.join(".claude");
    let path = dir.join("settings.json");
    let original = system.read(&path).ok();
    let mut settings = Map::new();
    if let Some(data) = original.as_ref().filter(|d| !d.iter().all(u8::is_ascii_whitespace)) {
        if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(data) {
            settings = map;
        } else {
            done.notes.push(format!(
                "{} is not a JSON object: [agents.claude.settings] is not put into it",
                path.display()
            ));
            return;
        }
    }
    let mut set = Map::new();
    for (key, value) in &set_before {
        if !wanted.contains_key(key) && settings.get(key) == Some(value) {
            settings.remove(key);
        }
    }
    for (key, value) in wanted {
        match settings.get(key) {
            None => {
                settings.insert(key.clone(), value.clone());
                set.insert(key.clone(), value.clone());
            }
            // Still devbox's, or set by someone else: what is there stays.
            Some(now) if now == value && set_before.get(key) == Some(value) => {
                set.insert(key.clone(), value.clone());
            }
            Some(_) => {}
        }
    }
    let settings = Value::Object(settings);
    let unchanged = original
        .as_ref()
        .and_then(|d| serde_json::from_slice::<Value>(d).ok())
        .is_some_and(|now| now == settings)
        || (original.is_none() && settings == json!({}));
    if !unchanged {
        let _ = system.create_dir_all(&dir, 0o755);
        let text = serde_json::to_string_pretty(&settings).unwrap_or_default() + "\n";
        match system.write(&path, text.as_bytes(), 0o600) {
            Ok(()) => {
                done.changed.push(format!("put [agents.claude.settings] into {}", path.display()));
            }
            Err(error) => {
                done.notes.push(format!("{} could not be written: {error}", path.display()));
                return;
            }
        }
    }
    if set.is_empty() {
        if let Some(map) = state.as_object_mut() {
            map.remove("claude_settings");
        }
    } else {
        state["claude_settings"] = Value::Object(set);
    }
}
