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
    /// A path to mark as the user's.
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
        let _ = writeln!(stdout, "{path} is yours: cleanup never lists it or takes it away");
        return ExitCode::SUCCESS;
    }
    if asked.worktrees {
        return worktrees(system, &home, asked, stdout);
    }
    let clean_options = options(system, manifest, asked.dry_run, asked.auto, asked.tight);
    let mut report = sessions::clean(system, &clean_options);
    // What nobody is asked about: drift no open terminal could be
    // using goes at every run, and a run someone asked for deletes the branches GitHub deleted
    // as a sync does. A dry run says what would go.
    let sync_options = devbox_sync::Options::from_env(system);
    let mut cleaned = crate::cleanup::Cleaned::default();
    let mut said = crate::cleanup::drift(
        system,
        &clean_options,
        &report,
        &sync_options.state_dir,
        &mut cleaned,
    );
    if !report.off && !asked.auto {
        if asked.dry_run {
            said.extend(crate::gone::would(system, &sync_options));
        } else {
            let _lock = crate::wake::SyncLock::take(system, &sync_options.state_dir);
            crate::gone::clean(system, &sync_options, &mut cleaned);
        }
    }
    if asked.dry_run {
        said.extend(cleaned.waits);
    } else {
        // What went is no drift any more, in this report and in the one kept for `status`.
        let gone = cleaned.drift_gone();
        if !gone.is_empty() {
            report.drift.items.retain(|item| {
                !gone.contains(&format!("outside cleanup: {} {}", item.kind, item.name))
            });
            report.drift.grown = report.drift.items.iter().map(|item| item.grown).sum();
            let file = home.join(".local/state/devbox/clean.json");
            if let Some(mut kept) = sessions::last_report(system, &home) {
                kept["drift"] = serde_json::to_value(&report.drift).unwrap_or_default();
                let _ = system.write(&file, (kept.to_string() + "\n").as_bytes(), 0o644);
            }
        }
        said = cleaned.finish(system, &sync_options.state_dir, "clean");
    }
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
        for line in staying.iter().chain(&said) {
            let _ = writeln!(text, "{line}");
        }
        let _ = write!(
            stdout,
            "{}",
            if text.is_empty() { "nothing to clean\n".to_owned() } else { text }
        );
        if asked.dry_run {
            for tree in sessions::ready_worktrees(system, &home.join("code")) {
                let _ = writeln!(
                    stdout,
                    "worktree {} ({}, {}): ready to go at the next sync, or now with devbox clean --worktrees",
                    tree.path,
                    tree.why,
                    devbox_core::pool::gib(tree.bytes)
                );
            }
        }
    }
    if report.problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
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

/// `devbox clean --worktrees`: the worktrees whose work is done are removed, as a sync removes
/// them, with no question; one a program works in stays.
fn worktrees(system: &dyn System, home: &Path, asked: &Asked, stdout: &mut dyn Write) -> ExitCode {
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
                if tree.branch.is_empty() { "on no branch" } else { &tree.branch },
                tree.why,
                devbox_core::pool::gib(tree.bytes)
            );
        }
    }
    if asked.dry_run || asked.json {
        return ExitCode::SUCCESS;
    }
    let (ready, busy): (Vec<_>, Vec<_>) =
        ready.into_iter().partition(|tree| !sessions::in_use(system, Path::new(&tree.path)));
    for tree in &busy {
        let _ = writeln!(stdout, "kept {}: a program works in it", tree.path);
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

/// `devbox session env`, from `~/.bashrc`: a Rex terminal's variables, and for every shell the
/// hook with which it draws the gateway's notices itself (`crate::notice`).
pub fn env(system: &dyn System, stdout: &mut dyn Write) -> ExitCode {
    let cwd = system.env("PWD").unwrap_or_default();
    let home = home(system);
    let _ = write!(stdout, "{}", sessions::env_lines(system, &home, &cwd));
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    let _ = write!(stdout, "{}", crate::notice::hook(&state_dir, &home.join(".local/bin/devbox")));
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
