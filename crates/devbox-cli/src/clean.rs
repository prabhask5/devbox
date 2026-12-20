//! In the VM: `devbox clean`, `devbox session`, `devbox agents` (ARCHITECTURE.md § Sessions).

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use devbox_core::config::DotfilesManifest;
use devbox_core::sessions::{self, CleanOptions};
use devbox_core::system::System;

/// What `devbox clean` was asked.
#[allow(clippy::struct_excessive_bools)]
pub struct Asked {
    /// Say what would go; remove nothing.
    pub dry_run: bool,
    /// The worktrees that are ready to go.
    pub worktrees: bool,
    /// Run by the timer: nothing when switched off.
    pub auto: bool,
    /// Space is tight: halve the limits.
    pub tight: bool,
    /// Print JSON.
    pub json: bool,
    /// A path to mark as the owner's.
    pub keep: Option<String>,
}

fn home(system: &dyn System) -> PathBuf {
    PathBuf::from(system.env("HOME").filter(|h| !h.is_empty()).unwrap_or_else(|| "/".to_owned()))
}

/// The user's id, from `/proc/self/status`.
fn uid(system: &dyn System) -> u32 {
    system
        .read(Path::new("/proc/self/status"))
        .ok()
        .and_then(|d| {
            let text = String::from_utf8_lossy(&d).into_owned();
            text.lines().find_map(|l| {
                l.strip_prefix("Uid:")
                    .and_then(|r| r.split_whitespace().next())
                    .and_then(|u| u.parse().ok())
            })
        })
        .unwrap_or(1000)
}

/// The options of a run, from the environment and the dotfiles.
#[must_use]
pub fn options(
    system: &dyn System,
    manifest: &DotfilesManifest,
    dry_run: bool,
    auto: bool,
    tight: bool,
) -> CleanOptions {
    CleanOptions {
        home: home(system),
        cgroup_root: system
            .env("DEVBOX_CGROUP_ROOT")
            .filter(|p| !p.is_empty())
            .map_or_else(|| PathBuf::from("/sys/fs/cgroup"), PathBuf::from),
        uid: uid(system),
        tmp: PathBuf::from("/tmp"),
        var_tmp: PathBuf::from("/var/tmp"),
        dry_run,
        auto,
        tight,
        settings: manifest.clean.clone(),
    }
}

/// `devbox clean`.
pub fn run(
    system: &dyn System,
    manifest: &DotfilesManifest,
    asked: &Asked,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let home = home(system);
    if let Some(path) = &asked.keep {
        let path = path.replacen('~', &home.display().to_string(), 1);
        let path = if Path::new(&path).is_absolute() {
            path
        } else {
            system
                .env("PWD")
                .map_or(path.clone(), |pwd| Path::new(&pwd).join(&path).display().to_string())
        };
        let _ = system.create_dir_all(&home.join(".config/devbox"), 0o755);
        if system
            .append(&home.join(".config/devbox/keep"), format!("{path}\n").as_bytes(), 0o644)
            .is_err()
        {
            let _ = writeln!(stderr, "devbox clean: ~/.config/devbox/keep could not be written");
            return ExitCode::from(crate::EXIT_FAILED);
        }
        let _ = writeln!(stdout, "{path} is yours: it is never drift");
        return ExitCode::SUCCESS;
    }
    if asked.worktrees {
        return worktrees(system, &home, asked, stdout, stderr);
    }
    let report =
        sessions::clean(system, &options(system, manifest, asked.dry_run, asked.auto, asked.tight));
    // A closed terminal's leftovers: what is due stops now, and what is not yet is shown.
    let (stopping, stopped, staying) = leftovers(system, manifest, &home, asked.dry_run);
    if !stopped.is_empty() {
        crate::nudge::poke(system, &devbox_sync::Options::from_env(system).state_dir);
    }
    if asked.json {
        let _ = writeln!(stdout, "{}", serde_json::to_string(&report).unwrap_or_default());
    } else {
        let mut text = report.human();
        for item in &stopped {
            let zone = devbox_core::zone::Zone::load(system);
            let _ = writeln!(text, "{}", item.stopped(&zone, crate::unix_now(system)));
        }
        text.push_str(&crate::leftovers::human(system, &stopping));
        for line in &staying {
            let _ = writeln!(text, "{line}");
        }
        let _ = write!(
            stdout,
            "{}",
            if text.is_empty() { "nothing to clean\n".to_owned() } else { text }
        );
        // At a terminal, what will stop can stop now (AA of QA pass 3).
        if !asked.dry_run && !asked.auto && std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            let owner = crate::terminal::Owner::new(system);
            offer_stop(system, manifest, &owner, stdout);
        }
        if asked.dry_run {
            for tree in sessions::ready_worktrees(system, &home.join("code")) {
                let _ = writeln!(
                    stdout,
                    "worktree {} ({}, {}): ready to go, devbox clean --worktrees",
                    tree.path,
                    tree.why,
                    devbox_core::pool::gib(tree.bytes)
                );
            }
        }
    }
    if report.problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

/// At a terminal: a closed terminal's leftovers that stop later are offered to stop now, after a
/// question. Public for its test: `devbox clean` asks only with a terminal on its standard input.
#[doc(hidden)]
pub fn offer_stop(
    system: &dyn System,
    manifest: &DotfilesManifest,
    terminal: &dyn devbox_core::talk::Terminal,
    out: &mut dyn Write,
) {
    use devbox_core::talk::{self, Question};
    let options = crate::busy_options(system, manifest.idle.clone());
    let Ok(found) = crate::busy::check(system, &options) else { return };
    let home = home(system);
    let due = crate::leftovers::due(system, &home, &found, manifest.idle.leftovers_for());
    if due.is_empty() {
        return;
    }
    let zone = devbox_core::zone::Zone::load(system);
    let now = crate::unix_now(system);
    let lines: Vec<String> = due.iter().map(|d| d.line(&zone, now)).collect();
    let ids: Vec<&str> = due.iter().map(|d| d.id.as_str()).collect();
    let question = Question::yes_no(
        "What a closed terminal left running",
        "Stop it now?",
        "each stops at its time, as said above.",
    )
    .now(lines.join("; ") + ".")
    .yes("each is stopped now, as it would be at its time, its containers with it at the next clean.")
    .undo(format!(
        "none for what stopped: start it again in a terminal. To keep one instead, `devbox awake keep {}`.",
        ids.join(" ")
    ));
    if talk::ask_yes_no(terminal, &question, false) != Some(true) {
        return;
    }
    let now_due: Vec<crate::leftovers::Due> =
        due.into_iter().map(|d| crate::leftovers::Due { stops_at: now, ..d }).collect();
    for item in crate::leftovers::stop_due(system, &options, &found, &now_due, now) {
        let _ = writeln!(out, "{}", item.stopped(&zone, now));
    }
}

/// Stops the leftovers of closed terminals that are due (not on a dry run); returns what is still
/// to stop and what was stopped.
/// A closed terminal's leftovers: what is due stops now (not on a dry run); returns what is due
/// later, what was stopped, and what does not stop with why.
fn leftovers(
    system: &dyn System,
    manifest: &DotfilesManifest,
    home: &Path,
    dry_run: bool,
) -> (Vec<crate::leftovers::Due>, Vec<crate::leftovers::Due>, Vec<String>) {
    let after = manifest.idle.leftovers_for();
    let options = crate::busy_options(system, manifest.idle.clone());
    let Ok(found) = crate::busy::check(system, &options) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let staying = crate::leftovers::staying(system, home, &found, after);
    let due = crate::leftovers::due(system, home, &found, after);
    let now = crate::unix_now(system);
    let stopped = if dry_run {
        Vec::new()
    } else {
        crate::leftovers::stop_due(system, &options, &found, &due, now)
    };
    let left = due.into_iter().filter(|d| !stopped.contains(d)).collect();
    (left, stopped, staying)
}

/// `devbox clean --worktrees`: the worktrees whose work is done, removed after one question.
fn worktrees(
    system: &dyn System,
    home: &Path,
    asked: &Asked,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let ready = sessions::ready_worktrees(system, &home.join("code"));
    if asked.json {
        let _ = writeln!(stdout, "{}", serde_json::json!({"worktrees": ready, "v": 1}));
    }
    if ready.is_empty() {
        if !asked.json {
            let _ = writeln!(stdout, "no worktree is ready to go");
        }
        return ExitCode::SUCCESS;
    }
    if !asked.json {
        for tree in &ready {
            let _ = writeln!(
                stdout,
                "{}  {} ({}), {}",
                tree.path,
                tree.branch,
                tree.why,
                devbox_core::pool::gib(tree.bytes)
            );
        }
    }
    if asked.dry_run || asked.json {
        return ExitCode::SUCCESS;
    }
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let _ = writeln!(
            stderr,
            "devbox clean --worktrees asks before it removes anything, and there is no terminal to ask on"
        );
        return ExitCode::from(crate::EXIT_FAILED);
    }
    let question = devbox_core::talk::Question::yes_no(
        format!("The {} worktrees above", ready.len()),
        "Remove them?",
        "nothing changes.",
    )
    .now("their work is merged: nothing in them is only there.")
    .yes("they are removed, with their branches.")
    .undo("their commits are on the default branch: `git worktree add` makes one again.");
    let owner = crate::terminal::Owner::new(system);
    if devbox_core::talk::ask_yes_no(&owner, &question, false) != Some(true) {
        let _ = writeln!(stdout, "nothing removed");
        return ExitCode::SUCCESS;
    }
    let (gone, kept) = sessions::remove_worktrees(system, &ready);
    for path in gone {
        let _ = writeln!(stdout, "removed {path}");
    }
    for why in &kept {
        let _ = writeln!(stdout, "kept {why}");
    }
    ExitCode::SUCCESS
}

/// `devbox session env`: the shell's variables, from `~/.bashrc`.
pub fn env(system: &dyn System, stdout: &mut dyn Write) -> ExitCode {
    let cwd = system.env("PWD").unwrap_or_default();
    let _ = write!(stdout, "{}", sessions::env_lines(system, &home(system), &cwd));
    ExitCode::SUCCESS
}

/// `devbox session hook <agent> start|end`, with the agent's JSON on standard input. It never
/// fails the agent: whatever goes wrong, it exits 0 and says nothing.
pub fn hook(system: &dyn System, agent: &str, end: bool, input: &[u8]) -> ExitCode {
    let _ = sessions::hook(system, &home(system), agent, end, &sessions::HookInput::parse(input));
    ExitCode::SUCCESS
}

/// `devbox agents`: the kits fetched, the manifest's tools and settings, and what devbox gives
/// every agent, brought up to date (`devbox_core::dotfiles::apply`).
pub fn agents(
    system: &dyn System,
    manifest: &DotfilesManifest,
    stdout: &mut dyn Write,
) -> ExitCode {
    let home = home(system);
    let dotfiles = system
        .env("DEVBOX_DOTFILES")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home.join("dotfiles"), PathBuf::from);
    let apply =
        devbox_core::dotfiles::Apply { home: &home, dotfiles: &dotfiles, manifest, fetch: true };
    let applied = devbox_core::dotfiles::apply(system, &apply);
    if !applied.agents.righted.is_empty() {
        let state_dir = devbox_sync::Options::from_env(system).state_dir;
        let _ = system.create_dir_all(&state_dir, 0o755);
        let _ = devbox_core::kept::keep(
            system,
            &state_dir.join(devbox_core::kept::FILE),
            &applied.agents.righted,
        );
    }
    for line in applied.agents.changed.iter().chain(&applied.agents.notes) {
        let _ = writeln!(stdout, "   {line}");
    }
    for kit in &applied.kits {
        let _ =
            writeln!(stdout, "   kit {}", devbox_core::kits::line(&devbox_core::kits::report(kit)));
    }
    if !applied.problems.is_empty() {
        let _ = writeln!(stdout, "   the dotfiles have problems (devbox dotfiles check):");
        for problem in &applied.problems {
            let _ = writeln!(stdout, "     ✗ {problem}");
        }
    }
    ExitCode::SUCCESS
}
