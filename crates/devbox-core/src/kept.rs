//! Where devbox keeps every change it made ([`talk::Change`]), so that `devbox log` shows them
//! again and an embedder reads them: one JSON line each ([`talk::Kept`]: when, then the change),
//! in `/var/lib/devbox/changes.jsonl` on the host and `~/.local/state/devbox/changes.jsonl` in
//! the VM. Only appended to.
//!
//! An update of devbox is a change like the others, of [`RELEASE`], from one release to the
//! next, and [`updates`] finds them: moi's daily job takes its snapshot and records after one,
//! and its `lately` list says "devbox updated from vX to vY".
//!
//! Spec: ARCHITECTURE.md § The terminal (Changes) and docs/embedding.md.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::system::System;
use crate::talk::{Change, Kept};

/// The file's name, in the state directory.
pub const FILE: &str = "changes.jsonl";

/// What an update of devbox changes: [`Change::what`] of the change an update records.
pub const RELEASE: &str = "devbox's release";

/// The before of the first release a host gets.
const NOT_INSTALLED: &str = "not installed";

/// The file on the host.
#[must_use]
pub fn file(paths: &crate::setup::Paths) -> PathBuf {
    paths.state.join(FILE)
}

/// Appends `changes`, made now, to `file`.
///
/// # Errors
///
/// When the file cannot be written.
pub fn keep(system: &dyn System, file: &Path, changes: &[Change]) -> std::io::Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    let secs = system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX));
    let time = crate::time::rfc3339(secs);
    let mut lines = String::new();
    for change in changes {
        let mut change = change.clone();
        // Every entry names what made it (5AI of QA pass 5: one said no command before
        // "changed"): a change kept outside a `Record` gets the command that runs.
        if change.by.trim().is_empty() {
            change.by = crate::talk::running_by().unwrap_or_else(|| "devbox".to_owned());
        }
        let kept = Kept { time: time.clone(), change };
        if let Ok(line) = serde_json::to_string(&kept) {
            lines.push_str(&line);
            lines.push('\n');
        }
    }
    if let Some(dir) = file.parent() {
        system.create_dir_all(dir, 0o755)?;
    }
    system.append(file, lines.as_bytes(), 0o644)
}

/// Every change kept in `file`, oldest first; a line that cannot be read is left out.
#[must_use]
pub fn read(system: &dyn System, file: &Path) -> Vec<Kept> {
    let Ok(data) = system.read(file) else { return Vec::new() };
    String::from_utf8_lossy(&data)
        .lines()
        .filter_map(|line| serde_json::from_str::<Kept>(line).ok())
        .collect()
}

/// One update of devbox, as [`updates`] finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// When, RFC 3339 in UTC.
    pub time: String,
    /// The release before; empty when none was installed.
    pub from: String,
    /// The release now.
    pub to: String,
    /// The command that made it: `devbox update`, or an embedder's.
    pub by: String,
}

/// The updates of devbox among `kept`, oldest first.
#[must_use]
pub fn updates(kept: &[Kept]) -> Vec<Update> {
    kept.iter()
        .filter(|kept| kept.change.what == RELEASE)
        .filter_map(|kept| {
            Some(Update {
                time: kept.time.clone(),
                from: kept
                    .change
                    .before
                    .clone()
                    .filter(|from| from != NOT_INSTALLED)
                    .unwrap_or_default(),
                to: kept.change.after.clone()?,
                by: kept.change.by.clone(),
            })
        })
        .collect()
}

/// The change an update from `from` to `to` records.
#[must_use]
pub fn update(from: Option<&str>, to: &str, why: &str, program: &str) -> Change {
    let from = from.filter(|from| !from.is_empty());
    let change = Change::new(crate::talk::Place::Server, RELEASE, why)
        .before(from.unwrap_or(NOT_INSTALLED))
        .after(to);
    match from {
        Some(from) => change.undo(format!("`{program} update --release {from}`")),
        None => change,
    }
}

/// Where a release's notes are: what changed in it.
#[must_use]
pub fn notes(tag: &str) -> String {
    format!("https://github.com/{}/releases/tag/{tag}", crate::setup::update::REPOSITORY)
}

/// The changes in `kept` as `devbox log` shows them, newest first, as `moi log` does (5AI of QA
/// pass 5): when (in `zone`, with its name; the file keeps UTC), who and what, then before →
/// after and why. An entry kept without who made it says so rather than nothing. `word`, when given, keeps only those that say
/// it (case ignored). `now` is Unix seconds, for "today" and "yesterday".
#[must_use]
pub fn render(kept: &[Kept], word: Option<&str>, zone: &crate::zone::Zone, now: i64) -> String {
    let word = word.map(str::to_lowercase);
    let mut out = String::new();
    for kept in kept.iter().rev() {
        let change = &kept.change;
        let by = if change.by.trim().is_empty() {
            "a command it did not name"
        } else {
            change.by.as_str()
        };
        if word.as_ref().is_some_and(|word| !change.line().to_lowercase().contains(word.as_str())) {
            continue;
        }
        // An update says so in its own words, with where its notes are (G of QA pass 3).
        if let Some(to) = change.after.as_deref().filter(|_| change.what == RELEASE) {
            let from = change
                .before
                .as_deref()
                .filter(|from| *from != NOT_INSTALLED)
                .map_or_else(String::new, |from| format!(" from {from}"));
            let _ = write!(
                out,
                "{} devbox updated{from} to {to}, by {} ({})\n  what is new: {}\n  because {}\n",
                zone.localize(&kept.time, now),
                by,
                change.place.title(),
                notes(to),
                change.why
            );
        } else {
            let _ = write!(
                out,
                "{} {} changed {} ({})\n  {}\n  because {}\n",
                zone.localize(&kept.time, now),
                by,
                change.what,
                change.place.title(),
                change.transition(),
                change.why
            );
        }
        if let Some(undo) = &change.undo {
            let _ = writeln!(out, "  undo: {undo}");
        }
    }
    if out.is_empty() {
        out.push_str(if word.is_some() {
            "No change kept says that.\n"
        } else {
            "No change is kept yet: each command that changes something keeps what it changed here.\n"
        });
    }
    out
}
