//! Drift: what grew where a session can leave things, and was neither cleaned up nor under a
//! limit. It is listed with its path and size, and a health problem past a threshold. Nothing
//! here removes it: `devbox clean` and the maintenance take away the global installs, crontab
//! lines, stopped containers and volumes of the lists once no terminal is open that could be
//! using them (`devbox_cli::cleanup`); a path that grew and a user unit stay.
//! The user marks one as theirs with `devbox clean --keep <path>`.
//!
//! Measuring stays cheap: the lists (crontab, user units, global installs, Docker) every run, the
//! sizes only when the disk's use grew by more than [`RESCAN`] since they were last measured, or a
//! day has passed, or something drifted before; and then the home directory's top levels, one
//! level deeper where a known place is inside.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::clean::{CleanOptions, CleanReport, du, entries, run_text};
use crate::system::System;

/// Growth of the disk's use that makes the sizes worth measuring again.
const RESCAN: u64 = 256 << 20;
/// Growth of one path that counts as drift.
const NOTICED: u64 = 64 << 20;
/// What a Node install ships with itself in its `lib/node_modules`: Node's, not a global install.
const WITH_NODE: [&str; 2] = ["npm", "corepack"];

/// One thing that grew.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriftItem {
    /// `path`, `crontab`, `user unit`, `npm -g`, `pip --user`, `cargo install`, `docker container`,
    /// `docker volume`.
    pub kind: String,
    /// The path, the line, the unit, the package or the name.
    pub name: String,
    /// How much it grew since it was first measured, in bytes (0 when it has no size).
    pub grown: u64,
    /// What inside it is largest, for a directory.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub largest: String,
}

/// What drifted.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Drift {
    /// What grew.
    pub items: Vec<DriftItem>,
    /// All of it, in bytes.
    pub grown: u64,
    /// Past this it is a health problem, in bytes.
    pub threshold: u64,
    /// Free bytes on the VM's disk.
    pub disk_free: Option<u64>,
    /// Whether the sizes were measured in this run, or only the lists.
    pub sizes_measured: bool,
}

impl Drift {
    /// The lines for people; nothing when nothing drifted.
    #[must_use]
    pub fn human(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            let size = if item.grown > 0 {
                format!(" (+{})", crate::pool::gib(item.grown))
            } else {
                String::new()
            };
            let inside = if item.largest.is_empty() {
                String::new()
            } else {
                format!(", most of it in {}", item.largest)
            };
            let _ = writeln!(out, "outside cleanup: {} {}{size}{inside}", item.kind, item.name);
        }
        if let Some(first) = self.items.first() {
            let _ = writeln!(
                out,
                "a global install, a crontab line, a container that does not run or a volume no session made goes at the next cleanup with no terminal open, written down first (`devbox undo` lists what can be brought back); a path or a unit stays. To keep one: `devbox clean --keep {}`",
                crate::setup::quoted(&first.name)
            );
        }
        out
    }
}

/// What the last measure found: the baseline that growth is counted from.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Baseline {
    used: u64,
    measured_at: u64,
    sizes: BTreeMap<String, u64>,
    lists: BTreeMap<String, Vec<String>>,
    items: Vec<DriftItem>,
}

fn baseline_path(home: &Path) -> PathBuf {
    home.join(".local/state/devbox/drift.json")
}

/// Where `dotfiles.sh` says that it is installing the user's setup (`running`), and that it
/// has (`done`): what its install script installs is the user's, and never drift.
fn accept_path(home: &Path) -> PathBuf {
    home.join(".local/state/devbox/drift-accept")
}

/// How long a `running` is believed: longer than `up` lets the script run.
const INSTALL_HOLDS: u64 = 2 * 3600;

/// While the dotfiles are being installed, and once after: everything in the lists that was not
/// drift already is the baseline's. Without this the cleanup would take away what the user's
/// own install script had just installed, since no session made it.
fn accept_the_install(
    system: &dyn System,
    options: &CleanOptions,
    base: &mut Baseline,
    lists_now: &BTreeMap<String, Vec<String>>,
    now: u64,
) {
    let path = accept_path(&options.home);
    let Ok(data) = system.read(&path) else { return };
    let running = String::from_utf8_lossy(&data).trim() == "running"
        && system.metadata(&path).is_ok_and(|file| {
            file.mtime
                .duration_since(std::time::UNIX_EPOCH)
                .is_ok_and(|at| at.as_secs() + INSTALL_HOLDS > now)
        });
    for (kind, names) in lists_now {
        let known = |name: &String| base.items.iter().any(|i| &i.kind == kind && &i.name == name);
        let accepted: Vec<String> = names.iter().filter(|name| !known(name)).cloned().collect();
        base.lists.insert(kind.clone(), accepted);
    }
    if !running && !options.dry_run {
        let _ = system.remove_file(&path);
    }
}

/// The paths the user keeps on purpose: `[clean] keep` and `devbox clean --keep`.
pub(super) fn kept(system: &dyn System, options: &CleanOptions) -> Vec<String> {
    let home = options.home.display().to_string();
    let mut kept: Vec<String> =
        options.settings.keep.iter().map(|k| k.replacen('~', &home, 1)).collect();
    if let Ok(data) = system.read(&options.home.join(".config/devbox/keep")) {
        kept.extend(
            String::from_utf8_lossy(&data)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned),
        );
    }
    kept
}

/// Places with an owner already: cleaned with their session, under a limit, kept with their
/// worktree, or devbox's and the agents' own.
fn known(options: &CleanOptions, system: &dyn System) -> Vec<PathBuf> {
    let h = &options.home;
    let mut known: Vec<PathBuf> = [
        "code",
        "dotfiles",
        ".cache",
        ".cargo/registry",
        ".cargo/git",
        ".cargo/bin",
        ".npm",
        ".rustup",
        ".local/state/devbox",
        ".local/state/qa",
        ".local/share/devbox",
        ".local/lib/devbox",
        ".local/share/pnpm",
        ".local/share/mise",
        ".claude",
        ".codex",
        // What devbox installs for the agents and the editor, and what they keep of their own.
        ".local/share/claude",
        ".local/bin/claude",
        ".local/share/opencode",
        ".config/opencode",
        ".opencode",
        ".local/share/code-server",
        ".config/code-server",
        ".config/rex",
        ".local/lib/node_modules",
    ]
    .iter()
    .map(|p| h.join(p))
    .collect();
    if let Some(store) = run_text(system, "pnpm", &["store", "path"], 20) {
        known.push(PathBuf::from(store.trim()));
    }
    known
}

/// The sizes of the home's top levels, one level deeper where a known place is inside, and `/tmp`.
fn sizes(system: &dyn System, options: &CleanOptions, skip: &[PathBuf]) -> BTreeMap<String, u64> {
    let mut found = BTreeMap::new();
    let mut pending: Vec<(PathBuf, usize)> = vec![(options.home.clone(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        for name in system.read_dir(&dir).unwrap_or_default() {
            let path = dir.join(&name);
            if skip.contains(&path) {
                continue;
            }
            if depth < 3
                && skip.iter().any(|k| k.starts_with(&path))
                && crate::system::is_dir(system, &path)
            {
                pending.push((path, depth + 1));
                continue;
            }
            found.insert(path.display().to_string(), du(system, &path));
        }
    }
    found.insert(options.tmp.display().to_string(), du(system, &options.tmp));
    found
}

/// The lists: crontab lines, user units that are not devbox's, global installs, and Docker's
/// containers and volumes that no session made.
fn lists(system: &dyn System, home: &Path) -> BTreeMap<String, Vec<String>> {
    let mut found = BTreeMap::new();
    let lines = |text: Option<String>| -> Vec<String> {
        let mut l: Vec<String> = text
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_owned)
            .collect();
        l.sort();
        l
    };
    found.insert("crontab".to_owned(), lines(run_text(system, "crontab", &["-l"], 10)));
    let units: Vec<String> = system
        .read_dir(&home.join(".config/systemd/user"))
        .unwrap_or_default()
        .into_iter()
        .filter(|n| {
            let kind = Path::new(n).extension().and_then(|e| e.to_str()).unwrap_or_default();
            !n.starts_with("devbox-") && ["service", "timer", "socket", "path"].contains(&kind)
        })
        .collect();
    found.insert("user unit".to_owned(), units);
    let npm_root = run_text(system, "npm", &["root", "-g"], 20).map(|t| PathBuf::from(t.trim()));
    let mut npm = Vec::new();
    for root in npm_root.into_iter().chain([home.join(".local/lib/node_modules")]) {
        // `<prefix>/lib/node_modules` beside `<prefix>/bin/node` is a Node install's own (mise's,
        // say), whose npm and corepack came with it.
        let node_install = root.ends_with("lib/node_modules")
            && root
                .parent()
                .and_then(Path::parent)
                .is_some_and(|prefix| system.exists(&prefix.join("bin/node")));
        for name in system.read_dir(&root).unwrap_or_default() {
            if node_install && WITH_NODE.contains(&name.as_str()) {
                continue;
            }
            if name.starts_with('@') {
                npm.extend(
                    system
                        .read_dir(&root.join(&name))
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|n| !n.starts_with('.'))
                        .map(|n| root.join(&name).join(n).display().to_string()),
                );
            } else if !name.starts_with('.') {
                npm.push(root.join(name).display().to_string());
            }
        }
    }
    npm.sort();
    npm.dedup();
    found.insert("npm -g".to_owned(), npm);
    let mut pip = Vec::new();
    let lib = home.join(".local/lib");
    for python in
        system.read_dir(&lib).unwrap_or_default().into_iter().filter(|n| n.starts_with("python"))
    {
        let site = lib.join(&python).join("site-packages");
        pip.extend(
            system
                .read_dir(&site)
                .unwrap_or_default()
                .into_iter()
                .filter(|n| !n.ends_with(".dist-info") && !n.starts_with('_'))
                .map(|n| site.join(n).display().to_string()),
        );
    }
    found.insert("pip --user".to_owned(), pip);
    let cargo: Vec<String> = system
        .read(&home.join(".cargo/.crates2.json"))
        .ok()
        .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
        .and_then(|v| v["installs"].as_object().map(|m| m.keys().cloned().collect()))
        .unwrap_or_default();
    found.insert("cargo install".to_owned(), cargo);
    let unlabelled = |args: &[&str]| -> Vec<String> {
        lines(run_text(system, "docker", args, 30))
            .into_iter()
            .filter_map(|l| {
                let (name, label) = l.split_once('\t').unwrap_or((l.as_str(), ""));
                label.trim().is_empty().then(|| name.to_owned())
            })
            .collect()
    };
    found.insert(
        "docker container".to_owned(),
        unlabelled(&["ps", "-a", "--format", "{{.Names}}\t{{.Label \"devbox.session\"}}"]),
    );
    found.insert(
        "docker volume".to_owned(),
        unlabelled(&["volume", "ls", "--format", "{{.Name}}\t{{.Label \"devbox.session\"}}"]),
    );
    found
}

/// What the lists hold now that they did not at the baseline, and the user does not keep.
fn new_in_lists(
    system: &dyn System,
    before: &BTreeMap<String, Vec<String>>,
    now: &BTreeMap<String, Vec<String>>,
    kept: &dyn Fn(&str) -> bool,
) -> Vec<DriftItem> {
    let mut items = Vec::new();
    for (kind, names) in now {
        let before = before.get(kind).cloned().unwrap_or_default();
        for name in names.iter().filter(|n| !before.contains(n) && !kept(n)) {
            let sized = kind == "npm -g" || kind == "pip --user";
            let grown = if sized { du(system, Path::new(name)) } else { 0 };
            // An install too small to show as more than 0.0 GiB is not worth the user's look.
            if sized && crate::pool::gib(grown) == crate::pool::gib(0) {
                continue;
            }
            items.push(DriftItem {
                kind: kind.clone(),
                name: name.clone(),
                grown,
                largest: String::new(),
            });
        }
    }
    items
}

/// Measures drift, keeping the baseline in `~/.local/state/devbox/drift.json` (not in a dry run).
pub(super) fn measure(system: &dyn System, options: &CleanOptions, report: &CleanReport) -> Drift {
    let path = baseline_path(&options.home);
    let old: Option<Baseline> =
        system.read(&path).ok().and_then(|d| serde_json::from_slice(&d).ok());
    let disk = crate::agents::disk_of(system, &options.home);
    let used = disk.map_or(0, |(total, free)| total.saturating_sub(free));
    let now = report.at;
    let keep = kept(system, options);
    let kept_item = |name: &str| keep.iter().any(|k| name == k || Path::new(name).starts_with(k));
    let mut drift = Drift {
        threshold: u64::try_from(options.settings.drift_gib).unwrap_or(2) << 30,
        disk_free: disk.map(|(_, free)| free),
        ..Drift::default()
    };
    let lists_now = lists(system, &options.home);
    let Some(mut base) = old else {
        // The first measure is the baseline: nothing has drifted from it yet.
        if !options.dry_run {
            let mut skip = known(options, system);
            skip.extend(keep.iter().map(PathBuf::from));
            let base = Baseline {
                used,
                measured_at: now,
                sizes: sizes(system, options, &skip),
                lists: lists_now,
                items: Vec::new(),
            };
            write(system, &path, &base);
        }
        drift.sizes_measured = true;
        return drift;
    };
    accept_the_install(system, options, &mut base, &lists_now, now);
    let mut items = new_in_lists(system, &base.lists, &lists_now, &kept_item);
    // Something that went is no longer drift, so the list now is the next baseline's, for what
    // was there before; what is new stays new until it goes or is kept.
    for (kind, names) in lists_now {
        let before = base.lists.entry(kind).or_default();
        before.retain(|n| names.contains(n));
    }
    // Sizes are measured again after a session's cleanup, when the disk grew, once a day, and
    // while something has drifted; otherwise the lists alone are cheap.
    let rescan = used > base.used + RESCAN
        || report.sessions.iter().any(|s| s.state == "cleaned")
        || now >= base.measured_at + 24 * 3600
        || base.items.iter().any(|i| i.kind == "path");
    if rescan {
        let mut skip = known(options, system);
        skip.extend(keep.iter().map(PathBuf::from));
        let now_sizes = sizes(system, options, &skip);
        for (name, size) in &now_sizes {
            let before = base.sizes.get(name).copied().unwrap_or(0);
            if size.saturating_sub(before) >= NOTICED && !kept_item(name) {
                let largest = if crate::system::is_dir(system, Path::new(name)) {
                    let (_, mut inside) = entries(system, Path::new(name), 1);
                    inside.sort_by_key(|(_, bytes, _)| std::cmp::Reverse(*bytes));
                    inside
                        .first()
                        .map(|(p, b, _)| format!("{} ({})", p.display(), crate::pool::gib(*b)))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                items.push(DriftItem {
                    kind: "path".into(),
                    name: name.clone(),
                    grown: size - before,
                    largest,
                });
            }
        }
        // A path that shrank lowers its baseline; one that grew keeps it, so slow growth adds up.
        // A new one started from nothing: with its size as the baseline it would be named once and
        // forgotten at the next look.
        for (name, size) in now_sizes {
            let entry = base.sizes.entry(name).or_insert(0);
            *entry = (*entry).min(size);
        }
        base.sizes.retain(|name, _| system.exists(Path::new(name)));
        base.used = used;
        base.measured_at = now;
        drift.sizes_measured = true;
    } else {
        items
            .extend(base.items.iter().filter(|i| i.kind == "path" && !kept_item(&i.name)).cloned());
    }
    // A directory that holds a global install is named by the install, not twice.
    let installed: Vec<String> =
        items.iter().filter(|i| i.kind != "path").map(|i| i.name.clone()).collect();
    items.retain(|i| {
        i.kind != "path" || !installed.iter().any(|n| Path::new(n).starts_with(&i.name))
    });
    drift.grown = items.iter().map(|i| i.grown).sum();
    drift.items = items;
    base.items.clone_from(&drift.items);
    if !options.dry_run {
        write(system, &path, &base);
    }
    drift
}

fn write(system: &dyn System, path: &Path, base: &Baseline) {
    if let Some(parent) = path.parent() {
        let _ = system.create_dir_all(parent, 0o755);
    }
    let _ = system.write(
        path,
        (serde_json::to_string(base).unwrap_or_default() + "\n").as_bytes(),
        0o600,
    );
}
