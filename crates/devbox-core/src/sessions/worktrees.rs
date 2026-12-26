//! Worktrees whose work is done: their branch merged or gone, or none at all (a detached HEAD) for
//! a day at a commit the default branch has, and nothing in them that is not
//! somewhere else. They are listed with their size; `devbox clean --worktrees` removes them after
//! one question, and a sync removes one it meets once no program works in it. Never one with
//! unsaved work.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use super::clean::{du, run_text};
use crate::system::System;

/// A worktree that can go.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Worktree {
    /// Its directory.
    pub path: String,
    /// The repository it belongs to.
    pub repo: String,
    /// Its branch; empty for one that is on none.
    pub branch: String,
    /// Why its work is done: `merged`, or `merged on GitHub` for a pull request merged by squash.
    pub why: String,
    /// Bytes it takes, build output included.
    pub bytes: u64,
}

fn git(system: &dyn System, dir: &Path, args: &[&str]) -> Option<String> {
    let dir = dir.to_string_lossy().into_owned();
    let mut all = vec!["-C", dir.as_str()];
    all.extend(args);
    run_text(system, "git", &all, 60)
}

/// How long a worktree is on no branch before its work counts as done: one that was just made for a
/// look at a commit looks the same as one that was left behind.
const LEFT_DETACHED: Duration = Duration::from_secs(24 * 60 * 60);

/// What git says of one linked worktree.
struct Linked {
    path: PathBuf,
    /// Empty for one that is on no branch.
    branch: String,
}

fn linked(system: &dyn System, repo: &Path) -> Vec<Linked> {
    let Some(text) = git(system, repo, &["worktree", "list", "--porcelain"]) else {
        return Vec::new();
    };
    // DevRex's sessions work in copies of their own, `~/work/<session>/`: devrexd makes and removes
    // them, and one that was just made is not one whose work is done.
    let devrex = repo.parent().and_then(Path::parent).map(|home| home.join("work"));
    let mut found = Vec::new();
    // The first block is the main checkout; it never goes.
    for block in text.split("\n\n").skip(1) {
        let mut path = None;
        let mut branch = None;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p));
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                branch = Some(b.to_owned());
            } else if line == "detached" {
                branch = Some(String::new());
            } else if line == "locked"
                || line.starts_with("locked ")
                || line.starts_with("prunable")
            {
                path = None;
                break;
            }
        }
        if let (Some(path), Some(branch)) = (path, branch)
            && !devrex.as_ref().is_some_and(|devrex| path.starts_with(devrex))
        {
            found.push(Linked { path, branch });
        }
    }
    found
}

/// Why the work of a worktree is done, or `None` while anything in it is only there: changes,
/// untracked files, a stash of its branch, a commit no remote has unless a merged pull request
/// ends at it. One that is on no branch must have been so for [`LEFT_DETACHED`].
fn done(system: &dyn System, repo: &Path, tree: &Linked) -> Option<String> {
    let status = git(system, &tree.path, &["status", "--porcelain", "--untracked-files=all"])?;
    if !status.trim().is_empty() {
        return None;
    }
    let stashes = git(system, repo, &["stash", "list", "--format=%gs"])?;
    let named = if tree.branch.is_empty() { "(no branch)" } else { tree.branch.as_str() };
    if stashes.lines().any(|s| {
        s.starts_with(&format!("WIP on {named}:")) || s.starts_with(&format!("On {named}:"))
    }) {
        return None;
    }
    if tree.branch.is_empty() && !left(system, &tree.path) {
        return None;
    }
    let head = git(system, &tree.path, &["rev-parse", "HEAD"])?.trim().to_owned();
    let default = git(system, repo, &["rev-parse", "--abbrev-ref", "origin/HEAD"])
        .map(|d| d.trim().to_owned());
    if let Some(default) = &default
        && git(system, repo, &["merge-base", "--is-ancestor", head.as_str(), default.as_str()])
            .is_some()
    {
        return Some("merged".to_owned());
    }
    if tree.branch.is_empty() {
        return None; // a pull request is found by its branch
    }
    // A pull request merged by squash leaves the branch's commits on no remote once its branch is
    // deleted: GitHub knows the commit the merged pull request ended at.
    let merged = system
        .run(
            &crate::system::Command::new(
                "gh",
                [
                    "pr",
                    "list",
                    "--state",
                    "merged",
                    "--head",
                    tree.branch.as_str(),
                    "--json",
                    "headRefOid",
                    "--jq",
                    ".[].headRefOid",
                ],
            )
            .in_dir(&tree.path)
            .timeout(Duration::from_secs(30)),
        )
        .ok()
        .filter(crate::system::Output::success)
        .is_some_and(|out| out.text().lines().any(|h| h.trim() == head));
    merged.then(|| "merged on GitHub".to_owned())
}

/// Whether the HEAD of the worktree at `dir` was last moved more than [`LEFT_DETACHED`] ago.
fn left(system: &dyn System, dir: &Path) -> bool {
    git(system, dir, &["rev-parse", "--absolute-git-dir"])
        .and_then(|own| system.metadata(&Path::new(own.trim()).join("HEAD")).ok())
        .and_then(|head| system.now().duration_since(head.mtime).ok())
        .is_some_and(|age| age >= LEFT_DETACHED)
}

/// Why the work of the linked worktree at `dir` is done, as `devbox clean --worktrees` decides it
/// (its branch merged, or a pull request merged by squash, and nothing in it that is only there);
/// `None` for a main checkout and for a worktree with work of its own. A sync asks it of a
/// worktree it would otherwise report as a conflict, or as on no branch.
#[must_use]
pub fn worktree_done(system: &dyn System, dir: &Path) -> Option<String> {
    // A linked worktree's `.git` is a file that says where its repository is.
    let dot_git = dir.join(".git");
    if !system.exists(&dot_git) || crate::system::is_dir(system, &dot_git) {
        return None;
    }
    let common = git(system, dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let repo = Path::new(common.trim()).parent()?.to_path_buf();
    let branch =
        git(system, dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default();
    done(system, &repo, &Linked { path: dir.to_path_buf(), branch: branch.trim().to_owned() })
}

/// Why the work of `branch`, checked out in `dir` of the repository `repo`, is done: merged, or
/// its pull request merged by squash, and nothing in `dir` that is only there. A sync asks it of
/// a main checkout whose branch GitHub deleted.
#[must_use]
pub fn branch_done(system: &dyn System, repo: &Path, dir: &Path, branch: &str) -> Option<String> {
    done(system, repo, &Linked { path: dir.to_path_buf(), branch: branch.to_owned() })
}

/// Whether a program works in `dir`: a process whose working directory is in it.
#[must_use]
pub fn in_use(system: &dyn System, dir: &Path) -> bool {
    system.read_dir(Path::new("/proc")).unwrap_or_default().iter().any(|pid| {
        pid.bytes().all(|byte| byte.is_ascii_digit())
            && system
                .read_link(&Path::new("/proc").join(pid).join("cwd"))
                .is_ok_and(|cwd| cwd.starts_with(dir))
    })
}

/// The worktrees under `code` (each repository's linked worktrees) whose work is done.
#[must_use]
pub fn ready_worktrees(system: &dyn System, code: &Path) -> Vec<Worktree> {
    let mut found = Vec::new();
    for name in system.read_dir(code).unwrap_or_default() {
        let repo = code.join(&name);
        // Only main checkouts list their worktrees; a linked one has a `.git` file.
        if !crate::system::is_dir(system, &repo.join(".git")) {
            continue;
        }
        for tree in linked(system, &repo) {
            if let Some(why) = done(system, &repo, &tree) {
                found.push(Worktree {
                    path: tree.path.display().to_string(),
                    repo: repo.display().to_string(),
                    branch: tree.branch.clone(),
                    why,
                    bytes: du(system, &tree.path),
                });
            }
        }
    }
    found
}

/// Removes worktrees that are ready, each checked again just before: `git worktree remove`
/// (which refuses changes and untracked files itself), then its branch, where it is on one. Returns what went, and
/// what did not with why.
pub fn remove_worktrees(system: &dyn System, ready: &[Worktree]) -> (Vec<String>, Vec<String>) {
    let mut gone = Vec::new();
    let mut kept = Vec::new();
    for tree in ready {
        let repo = PathBuf::from(&tree.repo);
        let linked = Linked { path: PathBuf::from(&tree.path), branch: tree.branch.clone() };
        if done(system, &repo, &linked).is_none() {
            kept.push(format!("{}: it has work now that is nowhere else", tree.path));
            continue;
        }
        let path = tree.path.as_str();
        if git(system, &repo, &["worktree", "remove", path]).is_none() {
            kept.push(format!("{}: git worktree remove refused", tree.path));
            continue;
        }
        if !tree.branch.is_empty() {
            let _ = git(system, &repo, &["branch", "-D", tree.branch.as_str()]);
        }
        gone.push(tree.path.clone());
    }
    (gone, kept)
}
