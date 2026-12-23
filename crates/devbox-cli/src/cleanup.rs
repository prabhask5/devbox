//! Cleanup in the VM that asks nothing: the VM is ephemeral, and cleaning it up is never the
//! user's chore.
//!
//! What goes by itself: branches GitHub deleted (`crate::gone`), a repository GitHub no longer
//! has (to `~/archive`), drift no open terminal could be using (global installs, crontab lines,
//! stopped containers, volumes no session made), and what the archive held for 14 days. Each is
//! a change in `devbox log`, and its undo is one command, `devbox undo <number>`: before a thing
//! is taken away, what brings it back is written down ([`Taken`]) under that number. A run says
//! one line ("cleaned up: …; `devbox log clean` lists them"), which `status` shows; what could
//! not be cleaned is a health problem (`cleanup failed: …`), and nothing else pushes.
//!
//! Safety: uncommitted work is stashed, never deleted; commits that are nowhere
//! else go into a bundle first; a program that runs is never stopped, and what it works in is
//! left for a later run; nothing is found by its name or its age, only by what git, GitHub,
//! Docker and the lists say of it.
//!
//! Spec: ARCHITECTURE.md § Sessions (Cleanup that asks nothing).

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use devbox_core::sessions;
use devbox_core::system::{Command as Run, Output, System};
use devbox_core::talk::{Change, Place};
use serde_json::{Value, json};

/// What a run's own line changes, in `devbox log`: [`Change::what`] of that line.
pub const CLEANUP: &str = "devbox's cleanup";

/// The words every change of a cleanup begins its reason with, so that `devbox log clean`
/// lists them.
pub(crate) const WHY: &str = "devbox's cleanup";

/// One thing a cleanup took away, with what brings it back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Taken {
    /// A branch GitHub deleted: from its bundle, or from its commit when that is on the default
    /// branch. `stash` is the commit of the uncommitted changes the checkout had.
    Branch {
        dir: String,
        branch: String,
        sha: String,
        bundle: Option<String>,
        checked_out: bool,
        stash: Option<String>,
    },
    /// A repository GitHub no longer has, moved to the archive.
    Repo { from: String, to: String },
    /// A package installed with `npm install --global`.
    Npm { package: String, version: String, prefix: Option<String> },
    /// A package installed with `pip install --user`.
    Pip { package: String, version: String, python: String },
    /// A program installed with `cargo install`: `git` is its repository and commit, when it
    /// did not come from the registry.
    Cargo { package: String, version: String, git: Option<(String, String)> },
    /// A line of the crontab.
    Crontab { line: String },
    /// A container that did not run, with the image it was made from.
    Container { name: String, image: String },
    /// A volume no container used.
    Volume { name: String },
}

impl Taken {
    fn json(&self) -> Value {
        match self {
            Self::Branch { dir, branch, sha, bundle, checked_out, stash } => json!({
                "kind": "branch", "dir": dir, "branch": branch, "sha": sha, "bundle": bundle,
                "checked_out": checked_out, "stash": stash,
            }),
            Self::Repo { from, to } => json!({"kind": "repository", "from": from, "to": to}),
            Self::Npm { package, version, prefix } => {
                json!({"kind": "npm", "package": package, "version": version, "prefix": prefix})
            }
            Self::Pip { package, version, python } => {
                json!({"kind": "pip", "package": package, "version": version, "python": python})
            }
            Self::Cargo { package, version, git } => json!({
                "kind": "cargo", "package": package, "version": version,
                "git": git.as_ref().map(|(url, _)| url), "rev": git.as_ref().map(|(_, rev)| rev),
            }),
            Self::Crontab { line } => json!({"kind": "crontab", "line": line}),
            Self::Container { name, image } => {
                json!({"kind": "container", "name": name, "image": image})
            }
            Self::Volume { name } => json!({"kind": "volume", "name": name}),
        }
    }

    fn parse(value: &Value) -> Option<Self> {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Some(match value["kind"].as_str()? {
            "branch" => Self::Branch {
                dir: text("dir")?,
                branch: text("branch")?,
                sha: text("sha")?,
                bundle: text("bundle"),
                checked_out: value["checked_out"].as_bool().unwrap_or(false),
                stash: text("stash"),
            },
            "repository" => Self::Repo { from: text("from")?, to: text("to")? },
            "npm" => Self::Npm {
                package: text("package")?,
                version: text("version")?,
                prefix: text("prefix"),
            },
            "pip" => Self::Pip {
                package: text("package")?,
                version: text("version")?,
                python: text("python")?,
            },
            "cargo" => Self::Cargo {
                package: text("package")?,
                version: text("version")?,
                git: text("git").zip(text("rev")),
            },
            "crontab" => Self::Crontab { line: text("line")? },
            "container" => Self::Container { name: text("name")?, image: text("image")? },
            "volume" => Self::Volume { name: text("name")? },
            _ => return None,
        })
    }
}

fn undo_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("undo")
}

fn now(system: &dyn System) -> u64 {
    crate::unix_now(system)
}

/// Writes down what brings `taken` back, before it is taken away, and returns its number: the
/// next one after every number there is. `keep` is what the user keeps once it is back (as
/// `devbox clean --keep` writes it), so that the next cleanup does not take it away again.
pub(crate) fn record(
    system: &dyn System,
    state_dir: &Path,
    what: &str,
    taken: &Taken,
    keep: Option<&str>,
) -> Result<String, String> {
    let dir = undo_dir(state_dir);
    system.create_dir_all(&dir, 0o755).map_err(|error| format!("{}: {error}", dir.display()))?;
    let last = system
        .read_dir(&dir)
        .unwrap_or_default()
        .iter()
        .filter_map(|name| name.strip_suffix(".json")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let code = (last + 1).to_string();
    let value = json!({
        "v": 1, "code": code, "at": now(system), "what": what, "taken": taken.json(),
        "keep": keep,
    });
    let file = dir.join(format!("{code}.json"));
    system
        .write(&file, (value.to_string() + "\n").as_bytes(), 0o600)
        .map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(code)
}

/// Writes `taken` under a number again, when more of it is known (the stash a checkout's
/// uncommitted changes went into).
pub(crate) fn amend(system: &dyn System, state_dir: &Path, code: &str, taken: &Taken) {
    let file = undo_dir(state_dir).join(format!("{code}.json"));
    let Some(mut value) =
        system.read(&file).ok().and_then(|data| serde_json::from_slice::<Value>(&data).ok())
    else {
        return;
    };
    value["taken"] = taken.json();
    let _ = system.write(&file, (value.to_string() + "\n").as_bytes(), 0o600);
}

/// Takes back a number whose thing was not taken away after all.
pub(crate) fn forget(system: &dyn System, state_dir: &Path, code: &str) {
    let _ = system.remove_file(&undo_dir(state_dir).join(format!("{code}.json")));
}

/// What one run cleaned: its changes, how many of what, what stays for now and what failed.
#[derive(Default)]
pub struct Cleaned {
    changes: Vec<Change>,
    counts: Vec<(&'static str, &'static str, usize)>,
    /// What stays for now, with why: said, and no problem.
    pub waits: Vec<String>,
    /// What could not be cleaned, with why.
    pub failed: Vec<String>,
}

impl Cleaned {
    /// One more thing went: `one` and `many` name its kind ("branch GitHub had deleted").
    pub(crate) fn took(&mut self, one: &'static str, many: &'static str, change: Change) {
        self.changes.push(change);
        match self.counts.iter_mut().find(|(name, _, _)| *name == one) {
            Some((_, _, n)) => *n += 1,
            None => self.counts.push((one, many, 1)),
        }
    }

    /// What of the drift went, each as its change names it (`drift: npm -g …`).
    pub(crate) fn drift_gone(&self) -> Vec<String> {
        self.changes
            .iter()
            .filter(|change| change.what.starts_with("outside cleanup: "))
            .map(|change| change.what.clone())
            .collect()
    }

    /// One more thing went that needs no number of its own (what the archive let go).
    pub(crate) fn also(&mut self, one: &'static str, many: &'static str, changes: Vec<Change>) {
        for change in changes {
            self.took(one, many, change);
        }
    }

    /// "4 branches GitHub had deleted, 1 repository GitHub no longer has"; `None` when nothing
    /// went.
    fn summary(&self) -> Option<String> {
        let parts: Vec<String> = self
            .counts
            .iter()
            .map(|(one, many, n)| format!("{n} {}", if *n == 1 { one } else { many }))
            .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    /// The end of a run of `kind` (`sync`, `clean`, `maintain`): the changes are kept for
    /// `devbox log` with the run's own line, what failed is kept as a health problem until a
    /// run of that kind works, and what there is to say is returned, a line each.
    pub fn finish(self, system: &dyn System, state_dir: &Path, kind: &str) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(summary) = self.summary() {
            let line = format!("cleaned up: {summary}");
            let mut changes = self.changes;
            changes.push(
                Change::new(
                    Place::Devbox,
                    CLEANUP,
                    "what GitHub deleted, what no open terminal could be using and what the archive held for 14 days goes by itself",
                )
                .before(format!("{} to clean up", changes.len()))
                .after(line.clone())
                .undo("each has its own: `devbox log clean` lists them"),
            );
            let _ =
                devbox_core::kept::keep(system, &state_dir.join(devbox_core::kept::FILE), &changes);
            lines.push(format!("{line}; `devbox log clean` lists them"));
        }
        lines.extend(self.waits);
        lines.extend(self.failed.iter().map(|failed| format!("✗ {failed}")));
        let home = crate::home(system);
        let file = sessions::cleanup_failed_path(&home);
        let mut kept: Value = system
            .read(&file)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        let was = kept.clone();
        match self.failed.first() {
            Some(first) => kept[kind] = json!(first),
            None => {
                if let Some(runs) = kept.as_object_mut() {
                    runs.remove(kind);
                }
            }
        }
        if kept != was {
            if kept.as_object().is_some_and(serde_json::Map::is_empty) {
                let _ = system.remove_file(&file);
            } else {
                let _ = system.write(&file, (kept.to_string() + "\n").as_bytes(), 0o644);
            }
        }
        lines
    }
}

/// The last run's own line, for `status`: when (Unix seconds) and what ("cleaned up: …").
#[must_use]
pub fn last(system: &dyn System, state_dir: &Path) -> Option<(String, String)> {
    devbox_core::kept::read(system, &state_dir.join(devbox_core::kept::FILE))
        .into_iter()
        .rev()
        .find(|kept| kept.change.what == CLEANUP)
        .and_then(|kept| Some((kept.time, kept.change.after?)))
}

/// What the user keeps on purpose: `[clean] keep` and `devbox clean --keep`.
fn keeps(system: &dyn System, home: &Path, path: &Path) -> bool {
    let manifest = crate::manifest(system, &mut std::io::sink());
    let home_text = home.display().to_string();
    let mut kept: Vec<String> =
        manifest.clean.keep.iter().map(|keep| keep.replacen('~', &home_text, 1)).collect();
    if let Ok(data) = system.read(&home.join(".config/devbox/keep")) {
        kept.extend(String::from_utf8_lossy(&data).lines().map(|line| line.trim().to_owned()));
    }
    kept.iter().any(|keep| !keep.is_empty() && path.starts_with(keep))
}

/// Marks `path` as the user's, as `devbox clean --keep` does: the cleanup leaves it alone.
pub(crate) fn keep(system: &dyn System, home: &Path, path: &str) {
    if keeps(system, home, Path::new(path)) {
        return;
    }
    let _ = system.create_dir_all(&home.join(".config/devbox"), 0o755);
    let _ = system.append(&home.join(".config/devbox/keep"), format!("{path}\n").as_bytes(), 0o644);
}

/// `path` as people read it: `~/code/app`.
pub(crate) fn tilde(home: &Path, path: &Path) -> String {
    path.strip_prefix(home)
        .map_or_else(|_| path.display().to_string(), |rest| format!("~/{}", rest.display()))
}

fn ran(system: &dyn System, program: &str, args: &[&str], secs: u64) -> Result<Output, String> {
    let output = system
        .run(&Run::new(program, args.iter().copied()).timeout(Duration::from_secs(secs)))
        .map_err(|error| format!("{program}{NOT_RUN}{error}"))?;
    if output.success() {
        return Ok(output);
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let said = said.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("it failed");
    Err(format!("{program} {}: {said}", args.first().copied().unwrap_or_default()))
}

/// How a spawn that found no program reads in what [`ran`] returns.
const NOT_RUN: &str = " could not be run: ";

/// `cargo` and `npm` where a VM has them, which the cleanup's timer does not have on its `PATH`:
/// rustup's cargo, the npm of the Node whose packages these are, mise's; else by name.
fn tool(system: &dyn System, home: &Path, program: &str, prefix: Option<&str>) -> String {
    let places: Vec<PathBuf> = match program {
        "cargo" => vec![home.join(".cargo/bin/cargo")],
        "npm" => prefix
            .map(|prefix| Path::new(prefix).join("bin/npm"))
            .into_iter()
            .chain([home.join(".local/share/mise/shims/npm")])
            .collect(),
        _ => Vec::new(),
    };
    places
        .into_iter()
        .find(|place| system.exists(place))
        .map_or_else(|| program.to_owned(), |place| place.display().to_string())
}

/// After a sync of everything: each repository GitHub no longer has moves, whole, to
/// `~/archive/<name>`, with nobody asked. One a program works in stays until a sync after that
/// stops; one the user put back (`devbox undo`, `devbox sync --restore`) or keeps stays.
pub fn repositories(
    system: &dyn System,
    options: &devbox_sync::Options,
    results: &[devbox_sync::RepoResult],
    cleaned: &mut Cleaned,
) {
    let archive = options.home.join(devbox_core::archive::HOME_ARCHIVE);
    for gone in results.iter().filter(|result| result.detail == devbox_sync::GONE) {
        let name = gone.name.trim_start_matches("~/");
        let (from, to) = (options.code_dir.join(name), archive.join(name));
        if !system.exists(&from) || keeps(system, &options.home, &from) {
            continue;
        }
        let shown = tilde(&options.home, &from);
        if system.exists(&to) {
            cleaned.waits.push(format!(
                "{shown} is not on GitHub any more and stays: {} is there already",
                tilde(&options.home, &to)
            ));
            continue;
        }
        if sessions::in_use(system, &from) {
            cleaned.waits.push(format!(
                "{shown} is not on GitHub any more and stays for now: a program works in it; it moves to the archive at a sync after that stops"
            ));
            continue;
        }
        let (from_text, to_text) = (from.display().to_string(), to.display().to_string());
        let taken = Taken::Repo { from: from_text.clone(), to: to_text.clone() };
        let code = match record(system, &options.state_dir, &shown, &taken, Some(&from_text)) {
            Ok(code) => code,
            Err(why) => {
                cleaned.failed.push(format!("{shown} was not archived: {why}"));
                continue;
            }
        };
        let moved = system
            .create_dir_all(&archive, 0o755)
            .map_err(|error| error.to_string())
            .and_then(|()| ran(system, "mv", &[&from_text, &to_text], 600));
        match moved {
            Ok(_) => cleaned.took(
                "repository GitHub no longer has",
                "repositories GitHub no longer has",
                Change::new(
                    Place::Devbox,
                    shown,
                    format!("{WHY}: GitHub no longer has it, and the archive keeps it whole"),
                )
                .before(format!("{from_text}, not on GitHub"))
                .after(to_text)
                .undo(format!("`devbox undo {code}`")),
            ),
            Err(why) => {
                forget(system, &options.state_dir, &code);
                cleaned.failed.push(format!("{shown} was not archived: {why}"));
            }
        }
    }
}

/// Whether a terminal is open, or something a closed one started still runs: `None` when
/// neither the records nor Rex can say, which is never "none is".
fn terminal_open(system: &dyn System, options: &sessions::CleanOptions) -> Option<bool> {
    let mut terminals = sessions::Terminals::new(system, &options.cgroup_root);
    let records = sessions::records(system, &options.home);
    if records.iter().any(|record| !matches!(terminals.state(record), sessions::State::Over)) {
        return Some(true);
    }
    terminals.open().map(|open| !open.is_empty())
}

/// The kinds of drift a cleanup takes away; a path that grew and a user unit stay.
const GOES: [&str; 6] =
    ["npm -g", "pip --user", "cargo install", "crontab", "docker container", "docker volume"];

/// After `devbox clean` measured drift: what of it no open terminal could be using goes, each
/// written down first with what brings it back. With a terminal open, or when nobody can say
/// whether one is, it all stays and is listed as before. On a dry run, what would go is said.
pub fn drift(
    system: &dyn System,
    options: &sessions::CleanOptions,
    report: &sessions::CleanReport,
    state_dir: &Path,
    cleaned: &mut Cleaned,
) -> Vec<String> {
    let mut would = Vec::new();
    let items: Vec<&sessions::DriftItem> =
        report.drift.items.iter().filter(|item| GOES.contains(&item.kind.as_str())).collect();
    if report.off || items.is_empty() {
        return would;
    }
    match terminal_open(system, options) {
        Some(false) => {}
        Some(true) => return would,
        None => {
            cleaned.waits.push(
                "what is outside cleanup stays for now: Rex did not say which terminals are open"
                    .to_owned(),
            );
            return would;
        }
    }
    for item in items {
        let what = format!("outside cleanup: {} {}", item.kind, item.name);
        let Some(found) = find(system, &options.home, item) else { continue };
        let (taken, before) = match found {
            Ok(found) => found,
            Err(why) => {
                cleaned.failed.push(format!("{what} was not removed: {why}"));
                continue;
            }
        };
        if options.dry_run {
            would.push(format!(
                "would remove {what} ({before}): no terminal is open that could be using it"
            ));
            continue;
        }
        let code = match record(system, state_dir, &what, &taken, Some(&item.name)) {
            Ok(code) => code,
            Err(why) => {
                cleaned.failed.push(format!("{what} was not removed: {why}"));
                continue;
            }
        };
        // An uninstall that says it worked and left the files there did not work.
        let removed = remove(system, &options.home, &taken).and_then(|()| {
            let path = Path::new(&item.name);
            if path.is_absolute() && system.exists(path) {
                Err("it is still there after the uninstall".to_owned())
            } else {
                Ok(())
            }
        });
        match removed {
            Ok(()) => {
                let (one, many) = match taken {
                    Taken::Crontab { .. } => ("crontab line", "crontab lines"),
                    Taken::Container { .. } => {
                        ("container no session made", "containers no session made")
                    }
                    Taken::Volume { .. } => ("volume no session made", "volumes no session made"),
                    _ => ("global install", "global installs"),
                };
                cleaned.took(
                    one,
                    many,
                    Change::new(
                        Place::Devbox,
                        what,
                        format!(
                            "{WHY}: no terminal's own places hold it, and no terminal is open that could be using it"
                        ),
                    )
                    .before(before)
                    .after(after(&taken))
                    .undo(format!("`devbox undo {code}`")),
                );
            }
            // What removes it is not on this machine, or not where this run looks: it stays
            // listed as drift, and that is no failed cleanup.
            Err(why) if why.contains(NOT_RUN) => {
                forget(system, state_dir, &code);
                cleaned.waits.push(format!("{what} stays: {why}"));
            }
            Err(why) => {
                forget(system, state_dir, &code);
                cleaned.failed.push(format!(
                    "{what} was not removed: {why}; `devbox clean --keep '{}'` keeps it instead",
                    item.name.replace('\'', r"'\''")
                ));
            }
        }
    }
    would
}

fn after(taken: &Taken) -> &'static str {
    match taken {
        Taken::Volume { .. } => "removed, with what it held",
        Taken::Container { .. } => "removed, with what it had written inside itself",
        _ => "removed",
    }
}

/// What brings a drift item back, and how it is now; `None` for one a cleanup leaves alone
/// (devbox's own agents, a container that runs, what cannot be named again).
#[allow(clippy::too_many_lines)] // one kind of drift per arm, each with what brings it back
fn find(
    system: &dyn System,
    home: &Path,
    item: &sessions::DriftItem,
) -> Option<Result<(Taken, String), String>> {
    let path = Path::new(&item.name);
    match item.kind.as_str() {
        "npm -g" => {
            let root = path.ancestors().find(|dir| dir.ends_with("node_modules"))?;
            let package = path.strip_prefix(root).ok()?.display().to_string();
            // What devbox installs for every agent is devbox's, and never drift to take away.
            if crate::maintain::npm_agents().iter().any(|agent| agent.package == package) {
                return None;
            }
            let version = system
                .read(&path.join("package.json"))
                .ok()
                .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                .and_then(|package| package["version"].as_str().map(str::to_owned))?;
            let prefix = root
                .ends_with("lib/node_modules")
                .then(|| root.parent().and_then(Path::parent))
                .flatten()
                .map(|prefix| prefix.display().to_string());
            let before = format!("installed, {version}");
            Some(Ok((Taken::Npm { package, version, prefix }, before)))
        }
        "pip --user" => {
            let site = path.parent()?;
            let entry = path.file_name()?.to_str()?;
            let python = site.parent()?.file_name()?.to_str()?.to_owned();
            let info = system.read_dir(site).unwrap_or_default().into_iter().find(|name| {
                name.ends_with(".dist-info")
                    && system.read(&site.join(name).join("RECORD")).is_ok_and(|record| {
                        String::from_utf8_lossy(&record).lines().any(|line| {
                            line.starts_with(&format!("{entry}/"))
                                || line.starts_with(&format!("{entry},"))
                        })
                    })
            })?;
            let (package, version) = info.strip_suffix(".dist-info")?.rsplit_once('-')?;
            let before = format!("installed, {version}");
            Some(Ok((
                Taken::Pip { package: package.to_owned(), version: version.to_owned(), python },
                before,
            )))
        }
        "cargo install" => {
            let mut words = item.name.split(' ');
            let (package, version, source) = (words.next()?, words.next()?, words.next()?);
            let source = source.trim_matches(['(', ')']);
            let git = if source.starts_with("registry+") {
                None
            } else {
                // A path on this machine cannot be named again once it changes: it stays.
                let (url, rev) = source.strip_prefix("git+")?.split_once('#')?;
                let url = url.split('?').next().unwrap_or(url);
                Some((url.to_owned(), rev.to_owned()))
            };
            let before = format!("installed, {version}");
            Some(Ok((
                Taken::Cargo { package: package.to_owned(), version: version.to_owned(), git },
                before,
            )))
        }
        "crontab" => {
            Some(Ok((Taken::Crontab { line: item.name.clone() }, "in the crontab".to_owned())))
        }
        "docker container" => {
            let said = match ran(
                system,
                "docker",
                &["inspect", "--format", "{{.State.Running}}\t{{.Config.Image}}", &item.name],
                30,
            ) {
                Ok(output) => output.text(),
                Err(why) => return Some(Err(why)),
            };
            let (running, image) = said.trim().split_once('\t')?;
            // A program that runs is never stopped: a container that runs is one.
            if running != "false" {
                return None;
            }
            let before = format!("not running, made from {image}");
            Some(Ok((
                Taken::Container { name: item.name.clone(), image: image.to_owned() },
                before,
            )))
        }
        "docker volume" => {
            // One a container still has, running or not, is that container's.
            let used = ran(
                system,
                "docker",
                &["ps", "-a", "--quiet", "--filter", &format!("volume={}", item.name)],
                30,
            )
            .map(|output| !output.text().trim().is_empty());
            match used {
                Ok(false) => Some(Ok((
                    Taken::Volume { name: item.name.clone() },
                    "there, used by no container".to_owned(),
                ))),
                Ok(true) => None,
                Err(why) => Some(Err(why)),
            }
        }
        _ => {
            let _ = home;
            None
        }
    }
}

/// The crontab's lines, as `crontab -l` prints them; none when there is no crontab.
fn crontab(system: &dyn System) -> Vec<String> {
    ran(system, "crontab", &["-l"], 10)
        .map_or_else(|_| Vec::new(), |output| output.text().lines().map(str::to_owned).collect())
}

fn write_crontab(system: &dyn System, lines: &[String]) -> Result<(), String> {
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let mut command = Run::new("crontab", ["-"]).timeout(Duration::from_secs(10));
    command.stdin = Some(text.into_bytes());
    let output = system.run(&command).map_err(|error| error.to_string())?;
    if output.success() {
        Ok(())
    } else {
        Err(format!("crontab: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }
}

/// pip on a Python the system manages refuses to change even the user's own packages without
/// `--break-system-packages` (pip 25.1.1, measured), and a pip before 23.0.1 does not know the
/// option: with it first, then without.
fn pip(system: &dyn System, python: &str, args: &[&str]) -> Result<(), String> {
    let mut with: Vec<&str> = vec!["-m", "pip"];
    with.extend_from_slice(args);
    let mut flagged = with.clone();
    flagged.push("--break-system-packages");
    ran(system, python, &flagged, 600).or_else(|_| ran(system, python, &with, 600)).map(|_| ())
}

fn remove(system: &dyn System, home: &Path, taken: &Taken) -> Result<(), String> {
    match taken {
        Taken::Npm { package, prefix, .. } => {
            let mut args = vec!["uninstall", "--global", "--silent"];
            if let Some(prefix) = prefix {
                args.extend(["--prefix", prefix.as_str()]);
            }
            args.push(package);
            ran(system, &tool(system, home, "npm", prefix.as_deref()), &args, 300).map(|_| ())
        }
        Taken::Pip { package, python, .. } => pip(system, python, &["uninstall", "--yes", package]),
        Taken::Cargo { package, .. } => {
            ran(system, &tool(system, home, "cargo", None), &["uninstall", package], 120)
                .map(|_| ())
        }
        Taken::Crontab { line } => {
            let mut lines = crontab(system);
            let Some(at) = lines.iter().position(|there| there.trim() == line.trim()) else {
                return Err("the line is not in the crontab any more".to_owned());
            };
            lines.remove(at);
            write_crontab(system, &lines)
        }
        Taken::Container { name, .. } => ran(system, "docker", &["rm", name], 60).map(|_| ()),
        Taken::Volume { name } => ran(system, "docker", &["volume", "rm", name], 60).map(|_| ()),
        Taken::Branch { .. } | Taken::Repo { .. } => Ok(()),
    }
}

/// Brings back what `taken` says, and returns what there is to say of it.
fn bring_back(system: &dyn System, home: &Path, taken: &Taken) -> Result<String, String> {
    match taken {
        Taken::Branch { .. } => crate::gone::bring_back(system, home, taken),
        Taken::Repo { from, to } => {
            let (shown, kept) = (tilde(home, Path::new(from)), tilde(home, Path::new(to)));
            if system.exists(Path::new(from)) {
                return Err(format!("{shown} is there already: nothing was moved"));
            }
            if !system.exists(Path::new(to)) {
                return Err(format!(
                    "{kept} is not there any more: the archive keeps what it holds for 14 days, and nothing brings it back after"
                ));
            }
            ran(system, "mv", &[to, from], 600)?;
            Ok(format!("{shown} is back, and sync leaves it where it is from now on"))
        }
        Taken::Npm { package, version, prefix } => {
            let named = format!("{package}@{version}");
            let mut args = vec!["install", "--global", "--silent", "--no-fund", "--no-audit"];
            if let Some(prefix) = prefix {
                args.extend(["--prefix", prefix.as_str()]);
            }
            args.push(&named);
            ran(system, &tool(system, home, "npm", prefix.as_deref()), &args, 900)?;
            Ok(format!("{named} is installed again, and the cleanup leaves it from now on"))
        }
        Taken::Pip { package, version, python } => {
            let named = format!("{package}=={version}");
            pip(system, python, &["install", "--user", "--quiet", &named])?;
            Ok(format!("{named} is installed again, and the cleanup leaves it from now on"))
        }
        Taken::Cargo { package, version, git } => {
            let cargo = tool(system, home, "cargo", None);
            match git {
                Some((url, rev)) => {
                    ran(system, &cargo, &["install", "--git", url, "--rev", rev, package], 3600)?;
                }
                None => {
                    ran(system, &cargo, &["install", package, "--version", version], 3600)?;
                }
            }
            Ok(format!(
                "{package} {version} is installed again, and the cleanup leaves it from now on"
            ))
        }
        Taken::Crontab { line } => {
            let mut lines = crontab(system);
            if lines.iter().any(|there| there.trim() == line.trim()) {
                return Err("the line is in the crontab already".to_owned());
            }
            lines.push(line.clone());
            write_crontab(system, &lines)?;
            Ok("the line is in the crontab again, and the cleanup leaves it from now on".to_owned())
        }
        Taken::Container { name, image } => {
            ran(system, "docker", &["create", "--name", name, image], 600)?;
            Ok(format!(
                "a container {name} is made from {image} again, as new: what the old one had written inside itself is gone. The cleanup leaves it from now on"
            ))
        }
        Taken::Volume { name } => {
            ran(system, "docker", &["volume", "create", name], 60)?;
            Ok(format!(
                "a volume {name} is there again, empty: what the old one held is gone. The cleanup leaves it from now on"
            ))
        }
    }
}

/// `devbox undo <number>`: brings back what a cleanup took away, from what was written down
/// under that number before it went. Without a number, the numbers there are.
pub fn undo(
    system: &dyn System,
    code: Option<&str>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let options = devbox_sync::Options::from_env(system);
    let dir = undo_dir(&options.state_dir);
    let read = |code: &str| -> Option<Value> {
        serde_json::from_slice(&system.read(&dir.join(format!("{code}.json"))).ok()?).ok()
    };
    let zone = devbox_core::zone::Zone::load(system);
    let wall = i64::try_from(now(system)).unwrap_or(0);
    let at = |value: &Value, key: &str| {
        value[key].as_u64().map(|at| zone.near(i64::try_from(at).unwrap_or(0), wall))
    };
    let Some(code) = code else {
        let mut codes: Vec<u64> = system
            .read_dir(&dir)
            .unwrap_or_default()
            .iter()
            .filter_map(|name| name.strip_suffix(".json")?.parse().ok())
            .collect();
        codes.sort_unstable();
        let mut text = String::new();
        for code in codes.iter().rev() {
            let Some(value) = read(&code.to_string()) else { continue };
            let state = at(&value, "undone")
                .map_or_else(String::new, |when| format!(" (brought back {when})"));
            let _ = writeln!(
                text,
                "{code:>4}  {}  {}{state}",
                at(&value, "at").unwrap_or_default(),
                value["what"].as_str().unwrap_or_default()
            );
        }
        let _ = if text.is_empty() {
            writeln!(stdout, "The cleanup has taken nothing away: there is nothing to bring back.")
        } else {
            write!(
                stdout,
                "What the cleanup took away, newest first; `devbox undo` with a number brings that one back:\n{text}"
            )
        };
        return ExitCode::SUCCESS;
    };
    let code = code.trim().trim_start_matches('#');
    let known = code.bytes().all(|byte| byte.is_ascii_digit()) && !code.is_empty();
    let Some(mut value) = known.then(|| read(code)).flatten() else {
        let _ = writeln!(
            stderr,
            "devbox undo: the cleanup wrote nothing down under {code}: `devbox undo` lists the numbers there are, and `devbox log clean` each change with its own"
        );
        return ExitCode::from(crate::EXIT_FAILED);
    };
    let what = value["what"].as_str().unwrap_or_default().to_owned();
    if let Some(when) = at(&value, "undone") {
        let _ = writeln!(stdout, "{what} was brought back {when} already: nothing was changed");
        return ExitCode::SUCCESS;
    }
    let Some(taken) = Taken::parse(&value["taken"]) else {
        let _ = writeln!(stderr, "devbox undo: what is written down under {code} cannot be read");
        return ExitCode::from(crate::EXIT_FAILED);
    };
    match bring_back(system, &options.home, &taken) {
        Ok(said) => {
            if let Some(kept) = value["keep"].as_str() {
                keep(system, &options.home, kept);
            }
            value["undone"] = json!(now(system));
            let _ = system.write(
                &dir.join(format!("{code}.json")),
                (value.to_string() + "\n").as_bytes(),
                0o600,
            );
            let change = Change::new(
                Place::Devbox,
                what,
                format!("you brought it back with `devbox undo {code}`"),
            )
            .before("taken away by devbox's cleanup")
            .after(said.clone())
            .undo("none needed: it is as it was before the cleanup");
            let _ = devbox_core::kept::keep(
                system,
                &options.state_dir.join(devbox_core::kept::FILE),
                &[change],
            );
            let _ = writeln!(stdout, "✓ {said}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            let _ = writeln!(stderr, "devbox undo: {what} was not brought back: {why}");
            ExitCode::from(crate::EXIT_FAILED)
        }
    }
}
