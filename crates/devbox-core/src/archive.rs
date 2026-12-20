//! What devbox keeps before it removes or replaces something, and how the owner empties it.
//!
//! devbox never deletes work without asking: a repository GitHub no longer has goes to
//! `~/archive`, a branch GitHub deleted to a bundle there, what `~/dotfiles` had that GitHub
//! did not to `dotfiles-kept/`; on the host, the release before is kept to go back to (devbox
//! takes no snapshots of the VM: QA pass 5, 5K). That grows. `devbox archive` lists it, each
//! with its date, its size and the undo that needs it; `devbox archive clean` removes it for
//! good, once the word `delete` is typed, and says every undo that stops working (4N of QA pass
//! 4, the owner's decision of 2026-12-15). `moi devbox archive` runs the host's.
//!
//! Only what devbox made is here: an instance set aside by `up` is someone else's, and is never
//! listed or removed.

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use crate::system::{Command, System};
use crate::talk::{self, Change, Place, Question, Terminal};
use crate::zone::Zone;

/// The part of the VM's home that holds what sync set aside.
pub const HOME_ARCHIVE: &str = "archive";

/// One thing the archive holds.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Entry {
    /// What it is, as people read it: "a repository GitHub no longer has".
    pub what: String,
    /// Where it is.
    pub name: String,
    /// When it was kept, in Unix seconds; `None` when it cannot be told.
    pub at: Option<i64>,
    /// Its size in bytes; `None` when it cannot be measured.
    pub bytes: Option<u64>,
    /// The undo that needs it, which stops working once it is removed.
    pub needed_by: String,
    #[serde(skip)]
    gone: Gone,
}

/// How an entry is removed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Gone {
    Path(PathBuf),
}

/// What `devbox archive clean` was asked.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clean {
    /// Only what was kept longer ago than this many seconds; what has no date stays.
    pub older_than: Option<u64>,
    /// Show what would go, and remove nothing.
    pub dry_run: bool,
}

/// `30d`, `12h`, `2w` as seconds; `None` for anything else.
#[must_use]
pub fn age(text: &str) -> Option<u64> {
    let text = text.trim();
    let (number, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit())?);
    let n: u64 = number.parse().ok()?;
    let unit = match unit {
        "h" => 3600,
        "d" => 86_400,
        "w" => 7 * 86_400,
        _ => return None,
    };
    n.checked_mul(unit)
}

/// What the VM's archive holds: `~/archive` and the dotfiles' archives.
#[must_use]
pub fn in_vm(system: &dyn System, home: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    let archive = home.join(HOME_ARCHIVE);
    for name in sorted(system, &archive) {
        let path = archive.join(&name);
        let shown = path.display().to_string();
        let entry = if let Some(stem) = name.strip_suffix(".bundle") {
            Entry {
                what: "a branch GitHub deleted, kept in a bundle".to_owned(),
                at: stamped(stem.rsplit('-').next()).or_else(|| modified(system, &path)),
                bytes: size(system, &path),
                needed_by: "bringing the branch back: `devbox undo` with the number its change has in `devbox log clean`".to_owned(),
                name: shown,
                gone: Gone::Path(path),
            }
        } else {
            Entry {
                what: "a repository GitHub no longer has".to_owned(),
                at: modified(system, &path),
                bytes: size(system, &path),
                needed_by: format!(
                    "putting it back: `devbox undo` with the number its change has in `devbox log clean`, or `devbox sync --restore {name}`"
                ),
                name: shown,
                gone: Gone::Path(path),
            }
        };
        entries.push(entry);
    }
    let kept = home.join(".local/state/devbox").join("dotfiles-kept");
    for name in sorted(system, &kept) {
        let path = kept.join(&name);
        let shown = path.display().to_string();
        entries.push(Entry {
            what: "files ~/dotfiles had that GitHub did not".to_owned(),
            at: stamped(name.split('.').next()).or_else(|| modified(system, &path)),
            bytes: size(system, &path),
            needed_by: format!("bringing them back: `tar -xzf {shown} -C ~/dotfiles`"),
            name: shown,
            gone: Gone::Path(path),
        });
    }
    entries
}

/// The Unix time a name was given when it was kept (`<repo>-<branch>-<seconds>.bundle`,
/// `<seconds>.tar.gz`); `None` for a name without one, which then goes by the file's own date.
fn stamped(part: Option<&str>) -> Option<i64> {
    // 2001-09-09: a number before it is not a time devbox wrote.
    part.and_then(|stamp| stamp.parse::<i64>().ok()).filter(|&stamp| stamp >= 1_000_000_000)
}

/// What the host's archive holds: the releases before the one in use. devbox takes no snapshots
/// of the VM (QA pass 5, 5K), and the next `up` deletes those an earlier one took, so none is
/// listed here. `program` is how devbox is typed: `devbox`, or `moi devbox`.
#[must_use]
pub fn on_host(system: &dyn System, paths: &crate::setup::Paths, program: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let releases = paths.lib.join("releases");
    let current = system
        .read_link(&paths.current())
        .ok()
        .and_then(|link| link.file_name().map(|name| name.to_string_lossy().into_owned()));
    for tag in sorted(system, &releases) {
        if Some(&tag) == current.as_ref() || !tag.starts_with('v') {
            continue;
        }
        let path = releases.join(&tag);
        entries.push(Entry {
            what: "a release before the one in use, kept to go back to".to_owned(),
            at: modified(system, &path),
            bytes: size(system, &path),
            needed_by: format!(
                "`{program} update --release {tag}` going back at once: without it, it downloads {tag} again"
            ),
            name: path.display().to_string(),
            gone: Gone::Path(path),
        });
    }
    entries
}

/// The bytes all of `entries` hold, as far as they could be measured.
#[must_use]
pub fn total(entries: &[Entry]) -> u64 {
    entries.iter().filter_map(|entry| entry.bytes).sum()
}

/// A size as people read it: KiB, MiB or GiB.
#[must_use]
pub fn size_words(bytes: u64) -> String {
    const KIB: u64 = 1024;
    match bytes {
        b if b >= KIB * KIB * KIB => crate::pool::gib(b),
        b if b >= KIB * KIB => format!("{} MiB", (b + KIB * KIB / 2) / (KIB * KIB)),
        b => format!("{} KiB", b.div_ceil(KIB)),
    }
}

/// The line `status` shows, or `None` when the archive is empty.
#[must_use]
pub fn status_line(entries: &[Entry], program: &str) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let n = entries.len();
    Some(format!(
        "{} in {n} {} (`{program} archive` lists {}, `{program} archive clean` empties it)",
        size_words(total(entries)),
        if n == 1 { "thing" } else { "things" },
        if n == 1 { "it" } else { "them" },
    ))
}

/// `devbox archive`: what it holds, grouped by what each is, with its date, size and the undo
/// that needs it.
#[must_use]
pub fn list(entries: &[Entry], zone: &Zone, now: i64, program: &str) -> String {
    if entries.is_empty() {
        return "The archive is empty.\n".to_owned();
    }
    let mut text = format!(
        "The archive holds {} in {} {}:\n",
        size_words(total(entries)),
        entries.len(),
        if entries.len() == 1 { "thing" } else { "things" }
    );
    let mut groups: Vec<&str> = entries.iter().map(|entry| entry.what.as_str()).collect();
    groups.dedup();
    for group in groups {
        let _ = writeln!(text, "\n{}:", capitalized(group));
        for entry in entries.iter().filter(|entry| entry.what == group) {
            let _ = writeln!(text, "  {}", line(entry, zone, now));
            let _ = writeln!(text, "    needed by {}", entry.needed_by);
        }
    }
    let _ = write!(
        text,
        "\n`{program} archive clean` removes it for good, once you type delete; `--older-than 30d` only what is older, `--dry-run` only shows what would go.\n"
    );
    text
}

/// The archive as `--json` shows it.
#[must_use]
pub fn json(entries: &[Entry]) -> Value {
    json!({"total_bytes": total(entries), "entries": entries})
}

/// `devbox archive clean`: what would go, the space it frees and every undo that stops
/// working; then, once `delete` is typed, each is removed for good and kept as a change. A
/// dry run stops after the list. Returns whether anything was removed.
pub fn clean(
    system: &dyn System,
    entries: &[Entry],
    asked: Clean,
    (place, program): (Place, &str),
    terminal: &dyn Terminal,
    out: &mut dyn Write,
) -> bool {
    let zone = Zone::load(system);
    let now = crate::time::now_secs(system);
    let limit = asked.older_than.map(|age| now - i64::try_from(age).unwrap_or(i64::MAX / 2));
    let chosen: Vec<&Entry> = entries
        .iter()
        .filter(|entry| limit.is_none_or(|limit| entry.at.is_some_and(|at| at <= limit)))
        .collect();
    let older = asked
        .older_than
        .map(|age| format!(" kept more than {} ago", age_words(age)))
        .unwrap_or_default();
    if chosen.is_empty() {
        let _ = writeln!(out, "Nothing in the archive{older}: nothing to remove.");
        return false;
    }
    let freed: u64 = chosen.iter().filter_map(|entry| entry.bytes).sum();
    let _ = writeln!(
        out,
        "{} the archive{older}, {}:",
        if asked.dry_run { "Would remove from" } else { "To remove from" },
        size_words(freed)
    );
    for entry in &chosen {
        let _ = writeln!(out, "  {}: {}", line(entry, &zone, now), entry.what);
        let _ = writeln!(out, "    stops working: {}", entry.needed_by);
    }
    let undated = entries.iter().filter(|entry| limit.is_some() && entry.at.is_none()).count();
    if undated > 0 {
        let _ = writeln!(out, "  ({undated} with no date to tell stays.)");
    }
    if asked.dry_run {
        let _ = writeln!(out, "Nothing removed: a dry run.");
        return false;
    }
    let n = chosen.len();
    let question = Question::text(
        "Remove from the archive for good",
        "Type delete to remove them",
        "nothing is removed.",
    )
    .now(if n == 1 {
        format!("the archive holds this one, {}, listed above.", size_words(freed))
    } else {
        format!("the archive holds these {n}, {}, listed above.", size_words(freed))
    })
    .yes("delete typed: each is removed for good, and the undos above stop working.")
    .undo("none: what is removed cannot come back.");
    if !typed_delete(terminal, &question, out) {
        let _ = writeln!(out, "Nothing removed.");
        return false;
    }
    let mut removed = 0;
    let mut gone_bytes = 0;
    for entry in chosen {
        match remove(system, entry) {
            Ok(()) => {
                removed += 1;
                gone_bytes += entry.bytes.unwrap_or(0);
                let size = entry.bytes.map_or_else(|| "its size not known".to_owned(), size_words);
                talk::changed(
                    terminal,
                    Change::new(
                        place,
                        format!("the archive: {}", entry.name),
                        format!("you asked `{program} archive clean` and typed delete"),
                    )
                    .before(format!("kept, {size}: {}", entry.what))
                    .after("removed for good")
                    .undo(format!(
                        "none: removed for good; this no longer works: {}",
                        entry.needed_by
                    )),
                );
            }
            Err(why) => {
                let _ = writeln!(out, "  ✗ couldn't remove {}: {why}; it stays", entry.name);
            }
        }
    }
    let _ = writeln!(
        out,
        "✓ removed {removed} of {n} from the archive, freeing {}",
        size_words(gone_bytes)
    );
    removed > 0
}

/// How long the VM's archive keeps what it holds before the maintenance removes it by itself
/// (the owner's decision, 6N of QA pass 6).
pub const KEPT_FOR: u64 = 14 * 86_400;

/// What the archive kept longer ago than `age` seconds is removed for good, with nobody asked:
/// each removal a change, and what could not be removed with why. What has no date to tell
/// stays, as with `archive clean --older-than`.
#[must_use]
pub fn expire(
    system: &dyn System,
    entries: &[Entry],
    age: u64,
    place: Place,
) -> (Vec<Change>, Vec<String>) {
    let limit = crate::time::now_secs(system) - i64::try_from(age).unwrap_or(i64::MAX / 2);
    let (mut changes, mut failed) = (Vec::new(), Vec::new());
    for entry in entries.iter().filter(|entry| entry.at.is_some_and(|at| at <= limit)) {
        match remove(system, entry) {
            Ok(()) => {
                let size = entry.bytes.map_or_else(|| "its size not known".to_owned(), size_words);
                changes.push(
                    Change::new(
                        place,
                        format!("the archive: {}", entry.name),
                        format!(
                            "devbox's cleanup: the archive keeps what it holds for {}",
                            age_words(age)
                        ),
                    )
                    .before(format!("kept, {size}: {}", entry.what))
                    .after("removed for good")
                    .undo(format!(
                        "none: removed for good; this no longer works: {}",
                        entry.needed_by
                    )),
                );
            }
            Err(why) => {
                failed.push(format!("couldn't remove {} from the archive: {why}", entry.name));
            }
        }
    }
    (changes, failed)
}

/// Asks for `delete`, typed: a word that is not it is said and asked again, three times at most;
/// Enter or no answer keeps everything.
fn typed_delete(terminal: &dyn Terminal, question: &Question, out: &mut dyn Write) -> bool {
    for _ in 0..3 {
        match talk::ask_line(terminal, question) {
            Some(word) if word.trim() == "delete" => return true,
            Some(word) if !word.trim().is_empty() => {
                let _ = writeln!(
                    out,
                    "  you typed {}, not delete: nothing is removed yet",
                    word.trim()
                );
            }
            _ => return false,
        }
    }
    false
}

fn remove(system: &dyn System, entry: &Entry) -> Result<(), String> {
    match &entry.gone {
        Gone::Path(path) => {
            let output = system
                .run(&Command::new("rm", ["-rf", "--", &path.display().to_string()]))
                .map_err(|error| error.to_string())?;
            if output.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
            }
        }
    }
}

fn line(entry: &Entry, zone: &Zone, now: i64) -> String {
    let size = entry.bytes.map_or_else(|| "size not known".to_owned(), size_words);
    let at = entry.at.map_or_else(|| "date not known".to_owned(), |at| zone.near(at, now));
    format!("{} ({size}, {at})", entry.name)
}

/// An age as people say it: "2 weeks", "30 days", "12 hours".
fn age_words(secs: u64) -> String {
    let (n, unit) = match secs {
        s if s % (7 * 86_400) == 0 => (s / (7 * 86_400), "week"),
        s if s % 86_400 == 0 => (s / 86_400, "day"),
        s => (s.div_ceil(3600), "hour"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn sorted(system: &dyn System, dir: &Path) -> Vec<String> {
    let mut names = system.read_dir(dir).unwrap_or_default();
    names.sort();
    names
}

/// Its size on disk, from `du`: a folder's with all in it.
fn size(system: &dyn System, path: &Path) -> Option<u64> {
    let output =
        system.run(&Command::new("du", ["-sb", "--", &path.display().to_string()])).ok()?;
    output.success().then(|| output.text().split_whitespace().next()?.parse().ok()).flatten()
}

/// When it was last changed, in Unix seconds, from `stat`.
fn modified(system: &dyn System, path: &Path) -> Option<i64> {
    let output =
        system.run(&Command::new("stat", ["-c", "%Y", "--", &path.display().to_string()])).ok()?;
    output.success().then(|| output.text().trim().parse().ok()).flatten()
}
