//! `~/dotfiles` as a mirror of the dotfiles repository's default branch on GitHub.
//!
//! The owner changes the dotfiles on GitHub, through pull requests, and devbox reads them live
//! from `~/dotfiles`; nothing else is meant to be there. So after a sync the checkout is exactly
//! the default branch: checked out, at the commit GitHub has, with no other branch, no local
//! commit and no file git does not have. What was there and is not on GitHub is kept first:
//! commits (and the uncommitted changes, as a commit of `git stash create`) under
//! `refs/devbox-sync/backup-<time>`, files in a dated archive in devbox's state directory. Both
//! are kept 30 days and named in one line, in the sync's result, its log and `status`. Caches
//! (`__pycache__`, `.pyc`, `node_modules/.cache`) are not worth keeping: they go without a word.

use std::path::{Path, PathBuf};
use std::time::Duration;

use devbox_core::system::{Command, System};
use devbox_core::time::rfc3339;

use crate::git::Git;
use crate::text::{count, one_line};
use crate::{RepoResult, SyncStatus};

/// How long what was kept is kept.
const KEEP_SECONDS: i64 = 30 * 86400;
const BACKUP_PREFIX: &str = "refs/devbox-sync/backup-";

/// Where the archives of files are, in the state directory.
pub const ARCHIVES: &str = "dotfiles-kept";

fn result(name: &str, status: SyncStatus, detail: impl Into<String>) -> RepoResult {
    RepoResult { name: name.to_owned(), status, detail: detail.into() }
}

/// Held while `~/dotfiles` is changed: by a sync while it makes it the default branch, and by
/// `devbox context --commit` while it writes the context into it and commits it. Each waits for
/// the other, at most ten minutes; a holder that no longer runs holds nothing.
pub struct DotfilesLock<'a> {
    system: &'a dyn System,
    path: PathBuf,
}

impl DotfilesLock<'_> {
    /// Takes the lock in `state_dir`, after whoever holds it.
    #[must_use]
    pub fn take<'a>(system: &'a dyn System, state_dir: &Path) -> DotfilesLock<'a> {
        const LONGEST: Duration = Duration::from_secs(600);
        let path = state_dir.join("dotfiles.lock");
        let holder = || {
            let pid = system.read(&path).ok()?;
            let pid: u32 = String::from_utf8_lossy(&pid).trim().parse().ok()?;
            (pid != std::process::id() && system.exists(Path::new(&format!("/proc/{pid}"))))
                .then_some(pid)
        };
        let started = system.monotonic();
        while holder().is_some() && system.monotonic().saturating_sub(started) < LONGEST {
            system.sleep(Duration::from_millis(250));
        }
        let _ = system.create_dir_all(state_dir, 0o755);
        let _ = system.write(&path, format!("{}\n", std::process::id()).as_bytes(), 0o644);
        DotfilesLock { system, path }
    }
}

impl Drop for DotfilesLock<'_> {
    fn drop(&mut self) {
        let _ = self.system.remove_file(&self.path);
    }
}

/// Whether a path is a cache a program makes again by itself.
fn cache(path: &str) -> bool {
    let path = path.trim_end_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    parts.iter().any(|part| {
        matches!(*part, "__pycache__" | ".pytest_cache" | ".mypy_cache" | ".ruff_cache")
    }) || Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pyc"))
        || parts.windows(2).any(|pair| pair == ["node_modules", ".cache"])
}

/// NUL-separated paths from a git command, as they are (no trimming).
fn paths(git: Git, args: &[&str]) -> Option<Vec<String>> {
    let output = git.run(args).ok().filter(devbox_core::system::Output::success)?;
    Some(
        output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect(),
    )
}

/// The remote's default branch: `origin/HEAD`, asked of the remote when it is not set; else
/// `main` or `master` when the remote has one.
fn default_branch(git: Git) -> Option<String> {
    let head = || git.text(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]);
    if let Some(head) =
        head().or_else(|| git.ok(&["remote", "set-head", "origin", "--auto"]).then(head).flatten())
    {
        return head.strip_prefix("origin/").map(str::to_owned);
    }
    ["main", "master"].into_iter().map(str::to_owned).find(|name| {
        git.ok(&["rev-parse", "--quiet", "--verify", &format!("refs/remotes/origin/{name}")])
    })
}

/// Whether a merge, rebase, cherry-pick or revert was left half done.
fn in_progress(system: &dyn System, git_dir: &Path) -> bool {
    ["rebase-merge", "rebase-apply", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"]
        .iter()
        .any(|marker| system.exists(&git_dir.join(marker)))
}

/// Commits of `rev` that no remote branch has.
fn unpushed(git: Git, rev: &str) -> u64 {
    git.text(&["rev-list", "--count", rev, "--not", "--remotes"])
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Whether all of `rev`'s changes are in `remote` already: merging it there changes nothing,
/// which is what a squash or a rebase merge leaves.
fn merged_into(git: Git, rev: &str, remote: &str) -> bool {
    let tree = git.text(&["rev-parse", &format!("{remote}^{{tree}}")]);
    let merged = git
        .text(&["merge-tree", "--write-tree", remote, rev])
        .and_then(|text| text.lines().next().map(str::to_owned));
    tree.is_some() && tree == merged
}

/// What is in the checkout that the default branch on GitHub does not have.
struct Found {
    /// The branch checked out, `None` when HEAD is detached or unborn.
    branch: Option<String>,
    head: Option<String>,
    /// Files that are not the default branch's: changed, untracked, ignored. Not caches.
    files: Vec<String>,
    caches: bool,
    /// Tracked files changed or staged, or a half-done merge or rebase.
    uncommitted: bool,
    /// Local commits of HEAD that no remote branch has.
    commits: u64,
    /// Other local branches, with how many commits of each no remote branch has.
    others: Vec<(String, u64)>,
}

fn look(git: Git, busy: bool) -> Option<Found> {
    let branch = git.text(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
    let head = git.text(&["rev-parse", "--quiet", "--verify", "HEAD^{commit}"]);
    // Every file that is not tracked, ignored ones included, and every tracked one that differs
    // from HEAD and is still there.
    let mut all =
        paths(git, &["ls-files", "-z", "--others", "--directory", "--no-empty-directory"])?;
    if head.is_some() {
        all.extend(paths(
            git,
            &["diff", "-z", "--name-only", "--no-renames", "--diff-filter=d", "HEAD"],
        )?);
    }
    all.sort();
    all.dedup();
    let (caches, files): (Vec<String>, Vec<String>) = all.into_iter().partition(|p| cache(p));
    // `--directory` lists a folder of only ignored or untracked files as one entry: one whose
    // files are all caches is a cache.
    let (caches, files) = split_folders(git, caches, files);
    let uncommitted =
        busy || !git.text(&["status", "--porcelain", "--untracked-files=no"])?.is_empty();
    let commits = head.as_ref().map_or(0, |_| unpushed(git, "HEAD"));
    let others = git
        .text(&["for-each-ref", "--format=%(refname:short)", "refs/heads"])?
        .lines()
        .filter(|name| Some(*name) != branch.as_deref())
        .map(|name| (name.to_owned(), unpushed(git, &format!("refs/heads/{name}"))))
        .collect();
    Some(Found { branch, head, files, caches: !caches.is_empty(), uncommitted, commits, others })
}

/// Folders `ls-files --directory` named whole are looked into: the files of one that are all
/// caches make it a cache; otherwise it is kept whole.
fn split_folders(
    git: Git,
    mut caches: Vec<String>,
    files: Vec<String>,
) -> (Vec<String>, Vec<String>) {
    let mut kept = Vec::new();
    for path in files {
        if !path.ends_with('/') {
            kept.push(path);
            continue;
        }
        let inside = paths(git, &["ls-files", "-z", "--others", "--", &path]).unwrap_or_default();
        if !inside.is_empty() && inside.iter().all(|file| cache(file)) {
            caches.push(path);
        } else {
            kept.push(path);
        }
    }
    (caches, kept)
}

/// Removes what was kept that is older than 30 days: backup refs and archives.
fn expire(git: Git, state_dir: &Path, now: i64) {
    let listing =
        git.text(&["for-each-ref", "--format=%(refname)", "refs/devbox-sync"]).unwrap_or_default();
    for refname in listing.lines() {
        let made = refname
            .strip_prefix(BACKUP_PREFIX)
            .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect::<String>());
        if made
            .and_then(|made| made.parse::<i64>().ok())
            .is_some_and(|made| made + KEEP_SECONDS < now)
        {
            git.ok(&["update-ref", "-d", refname]);
        }
    }
    let dir = state_dir.join(ARCHIVES);
    for name in git.system.read_dir(&dir).unwrap_or_default() {
        let made = name.strip_suffix(".tar.gz").and_then(|stamp| stamp.parse::<i64>().ok());
        if made.is_some_and(|made| made + KEEP_SECONDS < now) {
            let _ = git.system.remove_file(&dir.join(name));
        }
    }
    let record = state_dir.join(KEPT);
    if let Ok(text) = git.system.read(&record) {
        let text = String::from_utf8_lossy(&text).into_owned();
        let fresh: String = text
            .lines()
            .filter(|line| {
                line.split_once('\t')
                    .and_then(|(at, _)| at.parse::<i64>().ok())
                    .is_some_and(|at| at + KEEP_SECONDS >= now)
            })
            .flat_map(|line| [line, "\n"])
            .collect();
        if fresh != text {
            let _ = if fresh.is_empty() {
                git.system.remove_file(&record)
            } else {
                git.system.write(&record, fresh.as_bytes(), 0o644)
            };
        }
    }
}

/// What was kept from `~/dotfiles` in the last 30 days, in the state directory
/// ([`devbox_core::dotfiles::KEPT`]).
pub const KEPT: &str = "dotfiles-kept.txt";

/// Writes the files into a new archive; `Err` is why it could not.
fn archive(system: &dyn System, dir: &Path, files: &[String], to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        system.create_dir_all(parent, 0o700).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut list = Vec::new();
    for file in files {
        list.extend_from_slice(file.trim_end_matches('/').as_bytes());
        list.push(0);
    }
    let target = to.to_string_lossy();
    let tar = Command::new("tar", ["-czf", &*target, "--null", "-T", "-"])
        .in_dir(dir)
        .stdin(list)
        .timeout(Duration::from_secs(300));
    match system.run(&tar) {
        Ok(output) if output.success() => Ok(()),
        Ok(output) => {
            let _ = system.remove_file(to);
            Err(one_line(&output.error_text(), 200))
        }
        Err(error) => Err(format!("couldn't run tar: {error}")),
    }
}

/// Keeps what of `found` is not on GitHub: commits and uncommitted changes under backup refs,
/// files in an archive. The lines say where each is and the command that shows it; `Err` is why
/// something could not be kept.
fn keep(git: Git, found: &Found, (now, state_dir): (i64, &Path)) -> Result<Vec<String>, String> {
    let mut kept = Vec::new();
    let backup = format!("{BACKUP_PREFIX}{now}");
    let at = "git -C ~/dotfiles";
    if let Some(head) = &found.head {
        // A commit of the uncommitted changes, on top of HEAD: one ref keeps both.
        let message = format!("devbox kept these from ~/dotfiles, {}", rfc3339(now));
        let changes = found
            .uncommitted
            .then(|| git.text(&["stash", "create", &message]))
            .flatten()
            .filter(|commit| !commit.is_empty());
        if found.commits > 0 || changes.is_some() {
            let commit = changes.as_deref().unwrap_or(head);
            if !git.ok(&["update-ref", &backup, commit]) {
                return Err("couldn't keep its local commits".to_owned());
            }
            let what = match (found.commits, changes.is_some()) {
                (0, _) => "the uncommitted changes".to_owned(),
                (n, false) => count(n, "local commit"),
                (n, true) => format!("{} and the uncommitted changes", count(n, "local commit")),
            };
            kept.push(format!("{what} in {backup} (`{at} log -p {backup}`)"));
        }
    }
    for (other, commits) in found.others.iter().filter(|(_, commits)| *commits > 0) {
        let safe: String = other
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' })
            .collect();
        let refname = format!("{backup}-{safe}");
        if !git.ok(&["update-ref", &refname, &format!("refs/heads/{other}")]) {
            return Err(format!("couldn't keep the branch {other}"));
        }
        let commits = count(*commits, "commit");
        kept.push(format!("{commits} of the branch {other} in {refname} (`{at} log {refname}`)"));
    }
    if !found.files.is_empty() {
        let file = state_dir.join(ARCHIVES).join(format!("{now}.tar.gz"));
        archive(git.system, git.dir, &found.files, &file)
            .map_err(|why| format!("couldn't keep its files ({why})"))?;
        let shown = shown(git.system, &file);
        let files = count(found.files.iter().map(|path| files_in(git, path)).sum(), "file");
        kept.push(format!("{files} not on GitHub in {shown} (`tar -tzvf {shown}`)"));
    }
    Ok(kept)
}

/// Makes the checkout the default branch as on GitHub, and nothing else: what was half done is
/// abandoned, the branch is reset to `origin/<default>` and tracks it, every file git does not
/// have is removed, and the other local branches are deleted. Whether that worked.
fn become_default(git: Git, git_dir: &Path, default: &str, found: &Found) -> bool {
    for (marker, abort) in [
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
    ] {
        if git.system.exists(&git_dir.join(marker)) {
            git.ok(&[abort, "--abort"]);
        }
    }
    let remote = format!("refs/remotes/origin/{default}");
    let upstream = format!("origin/{default}");
    let became = git.ok(&["checkout", "--quiet", "--force", "-B", default, &remote])
        && git.ok(&["branch", "--quiet", "--set-upstream-to", &upstream, default])
        && git.ok(&["clean", "-ffdxq"]);
    // The branch that was checked out, and every other: what of them GitHub does not have is
    // under a backup ref by now.
    let branches = found.others.iter().map(|(other, _)| other).chain(found.branch.as_ref());
    for other in branches.filter(|other| *other != default) {
        git.ok(&["branch", "-D", "--quiet", other]);
    }
    became
}

/// Makes `~/dotfiles` exactly the default branch of its repository on GitHub, keeping first what
/// is not there (module docs). A fetch that failed leaves it as it is: what GitHub has is not
/// known then.
pub(crate) fn dotfiles(
    system: &dyn System,
    dir: &Path,
    name: &str,
    fetch_error: Option<&str>,
    (now, state_dir): (i64, &Path),
) -> RepoResult {
    let git = Git { system, dir };
    if let Some(error) = fetch_error {
        if crate::repo::gone(error) {
            let detail =
                "not on GitHub any more (deleted, or out of this key's reach): left as it is";
            return result(name, SyncStatus::Skipped, detail);
        }
        return result(name, SyncStatus::Error, format!("fetch failed: {error}; left as it is"));
    }
    expire(git, state_dir, now);
    let Some(git_dir) = git.text(&["rev-parse", "--absolute-git-dir"]).map(PathBuf::from) else {
        return result(name, SyncStatus::Error, "not a git repository");
    };
    let Some(default) = default_branch(git) else {
        return result(
            name,
            SyncStatus::Error,
            "GitHub names no default branch for it: left as it is",
        );
    };
    let remote = format!("refs/remotes/origin/{default}");
    let Some(target) =
        git.text(&["rev-parse", "--quiet", "--verify", &format!("{remote}^{{commit}}")])
    else {
        return result(
            name,
            SyncStatus::Error,
            format!("origin/{default} is not there: left as it is"),
        );
    };
    let busy = in_progress(system, &git_dir);
    let Some(mut found) = look(git, busy) else {
        return result(name, SyncStatus::Error, "couldn't read its state; left as it is");
    };
    // A branch GitHub squash- or rebase-merged has commits on no remote, but its work is on the
    // default branch: nothing of it is only here (5AJ of QA pass 5).
    for (other, commits) in &mut found.others {
        if *commits > 0 && merged_into(git, &format!("refs/heads/{other}"), &remote) {
            *commits = 0;
        }
    }
    let tracks = git.text(&["rev-parse", "--quiet", "--abbrev-ref", &format!("{default}@{{u}}")]);
    let on_default = found.branch.as_deref() == Some(default.as_str())
        && tracks.as_deref() == Some(format!("origin/{default}").as_str());

    // What a sync of any repository does when nothing is in the way: say it is current, or bring
    // in what is new, with the same words.
    let plain = on_default
        && found.files.is_empty()
        && !found.uncommitted
        && found.commits == 0
        && found.others.iter().all(|(_, n)| *n == 0);
    if plain {
        if found.caches {
            git.ok(&["clean", "-ffdxq"]);
        }
        for (other, _) in &found.others {
            git.ok(&["branch", "-D", "--quiet", other]);
        }
        let behind = git
            .text(&["rev-list", "--count", &format!("HEAD..{remote}")])
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(0);
        if found.head.as_deref() == Some(target.as_str()) {
            return result(name, SyncStatus::Current, format!("up to date on {default}"));
        }
        if git.ok(&["merge", "--ff-only", "--quiet", &remote]) {
            return result(
                name,
                SyncStatus::Updated,
                format!("pulled {}", count(behind, "commit")),
            );
        }
    }

    // Keep what is not on GitHub before anything changes; if that cannot be done, nothing does.
    let kept = match keep(git, &found, (now, state_dir)) {
        Ok(kept) => kept,
        Err(why) => return result(name, SyncStatus::Error, format!("{why}; left as it is")),
    };
    if !become_default(git, &git_dir, &default, &found) {
        let detail = format!(
            "couldn't make it {default} as on GitHub; what was not on GitHub is kept: {}",
            kept.join("; ")
        );
        return result(name, SyncStatus::Error, detail);
    }
    let mut said = vec![match &found.branch {
        Some(was) if *was != default => format!("switched from {was} to {default} as on GitHub"),
        None => format!("switched to {default} as on GitHub"),
        Some(_) => format!("now exactly {default} as on GitHub"),
    }];
    if !kept.is_empty() {
        let line = format!("kept {}", kept.join(", and "));
        let record = format!("{now}\t~/dotfiles, {}: {line}\n", rfc3339(now));
        let _ = system.append(&state_dir.join(KEPT), record.as_bytes(), 0o644);
        said.push(line);
    }
    // A change like any other, in `devbox log` (4Z of QA pass 4: only a record line said it).
    let change = reset_change(&found, &default, &kept);
    let _ = devbox_core::kept::keep(system, &state_dir.join(devbox_core::kept::FILE), &[change]);
    result(name, SyncStatus::Updated, said.join("; "))
}

/// The reset of `~/dotfiles` to `default` as a change: what it was, what it is, and where what
/// was only there is kept.
fn reset_change(found: &Found, default: &str, kept: &[String]) -> devbox_core::talk::Change {
    let was = match (&found.branch, &found.head) {
        (Some(branch), Some(head)) => format!("{branch} at {}", short(head)),
        (None, Some(head)) => format!("detached at {}", short(head)),
        (Some(branch), None) => branch.clone(),
        (None, None) => "no commit".to_owned(),
    };
    let mut change = devbox_core::talk::Change::new(
        devbox_core::talk::Place::Devbox,
        "~/dotfiles",
        "~/dotfiles is devbox's copy of your dotfiles' default branch, which the shell and the agents read",
    )
    .before(was)
    .after(format!("{default} as on GitHub"))
    .undo(if kept.is_empty() {
        "none: nothing in it was only there; change your dotfiles in their repository, and the next sync brings it".to_owned()
    } else {
        "none: what was only there is kept (above), to bring into your dotfiles' repository; the next sync makes it the default branch again".to_owned()
    });
    "devbox sync".clone_into(&mut change.by);
    if !kept.is_empty() {
        change = change.copy(kept.join("; "));
    }
    change
}

/// A commit as people read it: its first 12 characters.
fn short(head: &str) -> &str {
    head.get(..12).unwrap_or(head)
}

/// How many files a path the archive holds stands for: a folder's untracked and ignored files,
/// or one.
fn files_in(git: Git, path: &str) -> u64 {
    if !path.ends_with('/') {
        return 1;
    }
    let inside = paths(git, &["ls-files", "-z", "--others", "--", path]).unwrap_or_default();
    u64::try_from(inside.len()).unwrap_or(u64::MAX).max(1)
}

/// A path as the owner reads it: under `~` when it is in the home.
fn shown(system: &dyn System, path: &Path) -> String {
    let home = system.env("HOME").filter(|home| !home.is_empty());
    match home.and_then(|home| path.strip_prefix(&home).ok().map(Path::to_owned)) {
        Some(inside) => format!("~/{}", inside.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::cache;

    #[test]
    fn caches_are_what_programs_make_again() {
        for path in [
            "agents/__pycache__/",
            "tests/__pycache__/x.cpython-312.pyc",
            "a/b.pyc",
            "web/node_modules/.cache/x",
            ".pytest_cache/",
        ] {
            assert!(cache(path), "{path}");
        }
        for path in ["agents/", "notes.md", "node_modules/x", "context/me.md"] {
            assert!(!cache(path), "{path}");
        }
    }
}
