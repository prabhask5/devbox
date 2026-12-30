//! Updating one repository: fast-forward or rebase onto its upstream with every local change
//! kept, or leave it exactly as it was.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use devbox_core::system::{Output, System};

use crate::git::Git;
use crate::text::{count, one_line};
use crate::{RepoResult, SyncStatus};
use devbox_core::time::rfc3339;

/// What a sync says of a repository GitHub no longer has: which case it is, as far as GitHub says,
/// and what becomes of the copy (its beginning never changes: monitors
/// match it).
pub const GONE: &str = "not on GitHub any more: deleted, or moved where this key cannot see it (GitHub's list of your repositories does not name it). The copy here is the only one: a sync of everything moves it, whole, to ~/archive, and `devbox undo` puts it back";

/// How long a safety ref to a stash is kept.
const BACKUP_SECONDS: i64 = 30 * 86400;
const BACKUP_PREFIX: &str = "refs/devbox-sync/backup-";

/// A local branch, as `git for-each-ref` describes it.
struct Branch {
    name: String,
    commit: String,
    upstream: String,
    ahead: u64,
    behind: u64,
    gone: bool,
    head: bool,
    checked_out: bool,
}

fn result(name: &str, status: SyncStatus, detail: impl Into<String>) -> RepoResult {
    RepoResult { name: name.to_owned(), status, detail: detail.into() }
}

/// `ahead 2, behind 3` as numbers.
fn track(text: &str) -> (u64, u64) {
    let number = |label: &str| {
        text.split(", ")
            .find_map(|part| part.strip_prefix(label))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(0)
    };
    (number("ahead "), number("behind "))
}

/// The local branches, and the safety refs that are older than they need to be.
fn refs(git: Git, now: i64) -> Option<(Vec<Branch>, Vec<String>)> {
    let format = "--format=%(HEAD)%00%(refname)%00%(objectname)%00%(upstream)%00%(upstream:track,nobracket)%00%(worktreepath)";
    let listing = git.text(&["for-each-ref", format, "refs/heads", "refs/devbox-sync"])?;
    let (mut branches, mut expired) = (Vec::new(), Vec::new());
    for line in listing.lines() {
        let fields: Vec<&str> = line.split('\0').collect();
        let [head, refname, commit, upstream, tracking, worktree] = fields[..] else { continue };
        if let Some(made) = refname.strip_prefix(BACKUP_PREFIX) {
            if made.parse::<i64>().is_ok_and(|made| made + BACKUP_SECONDS < now) {
                expired.push(refname.to_owned());
            }
        } else if let Some(name) = refname.strip_prefix("refs/heads/") {
            let (ahead, behind) = track(tracking);
            branches.push(Branch {
                name: name.to_owned(),
                commit: commit.to_owned(),
                upstream: upstream.to_owned(),
                ahead,
                behind,
                gone: tracking == "gone",
                head: head == "*",
                checked_out: !worktree.is_empty(),
            });
        }
    }
    Some((branches, expired))
}

/// Whether the repository is in the middle of something only its owner can finish.
fn busy(system: &dyn System, git_dir: &Path) -> bool {
    ["rebase-merge", "rebase-apply", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"]
        .iter()
        .any(|marker| system.exists(&git_dir.join(marker)))
}

/// Removes the stash entry that is `commit` from the stash list; other entries stay.
fn drop_stash(git: Git, commit: &str) {
    let Some(list) = git.text(&["stash", "list", "--format=%H"]) else { return };
    if let Some(index) = list.lines().position(|entry| entry == commit) {
        git.ok(&["stash", "drop", "--quiet", &format!("stash@{{{index}}}")]);
    }
}

/// The uncommitted state of a repository as two trees: what is staged, and every file of the
/// working tree that is not ignored, untracked ones included. Unlike a stash it records exactly
/// what is there — `git stash` forgets, for one, that a file added to the index was deleted from
/// the working tree again — so it is what the repository is put back from, and what a stash is
/// checked against before it is trusted to carry the changes onto new commits.
struct Saved {
    index: String,
    files: String,
    scratch: PathBuf,
}

/// Records the uncommitted state. Nothing in the repository changes: the working tree is read
/// through a copy of the index.
fn save(git: Git) -> Option<Saved> {
    let git_dir = PathBuf::from(git.text(&["rev-parse", "--absolute-git-dir"])?);
    let scratch = git_dir.join("devbox-sync-index");
    let index = git.text(&["write-tree"])?;
    let copy = git.system.read(&git_dir.join("index")).ok()?;
    git.system.remove_file(&scratch).ok()?;
    git.system.write(&scratch, &copy, 0o600).ok()?;
    let files = git
        .text_with_index(&scratch, &["add", "--all"])
        .and_then(|_| git.text_with_index(&scratch, &["write-tree"]));
    // Left behind, the scratch index would only be a stray file inside `.git`.
    let _ = git.system.remove_file(&scratch);
    Some(Saved { index, files: files?, scratch })
}

/// The files of a tree, one line each: mode, kind, object and path.
fn listing(git: Git, tree: &str) -> Option<BTreeSet<String>> {
    Some(git.text(&["ls-tree", "-r", tree])?.lines().map(str::to_owned).collect())
}

/// Whether a stash holds exactly the state that was saved: the same index, and the same files
/// between its tracked and its untracked part.
fn faithful(git: Git, stash: &str, saved: &Saved) -> bool {
    let staged = git.text(&["rev-parse", "--quiet", "--verify", &format!("{stash}^2^{{tree}}")]);
    let untracked = format!("{stash}^3");
    let has_untracked =
        git.ok(&["rev-parse", "--quiet", "--verify", &format!("{untracked}^{{commit}}")]);
    let (Some(expected), Some(mut held)) = (listing(git, &saved.files), listing(git, stash)) else {
        return false;
    };
    let mut entries = held.len();
    if has_untracked {
        let Some(more) = listing(git, &untracked) else { return false };
        entries += more.len();
        held.extend(more);
    }
    staged.as_deref() == Some(saved.index.as_str()) && held == expected && entries == expected.len()
}

/// Puts back what a stash holds on top of `base`: with the index as it was when that works,
/// else as plain changes. Whatever a failed attempt left behind is cleared before the next one;
/// that is safe because everything local, untracked files included, is in the stash.
fn apply_stash(git: Git, base: &str, stash: &str) -> bool {
    if git.ok(&["stash", "apply", "--index", "--quiet", stash]) {
        return true;
    }
    git.ok(&["reset", "--hard", "--quiet", base]);
    git.ok(&["clean", "-fdq"]);
    if git.ok(&["stash", "apply", "--quiet", stash]) {
        return true;
    }
    git.ok(&["reset", "--hard", "--quiet", base]);
    git.ok(&["clean", "-fdq"]);
    false
}

/// Puts the repository back exactly as it was before the update was tried: the commit, then the
/// working tree and the index from what was saved. `Err` when the uncommitted changes could not
/// be put back: they are then still in the stash.
fn restore(git: Git, before: &str, stash: Option<&Stash>) -> Result<(), ()> {
    git.ok(&["rebase", "--abort"]);
    git.ok(&["reset", "--hard", "--quiet", before]);
    // Untracked files are removed only when a stash holds every one of them: then all that is
    // left to remove is what a failed attempt created. Without a stash nothing is cleaned.
    let Some(Stash { commit, saved, .. }) = stash else { return Ok(()) };
    git.ok(&["clean", "-fdq"]);
    // The working tree is changed through an index of our own, so the real one can be set to
    // what was staged without git comparing it with the files.
    let scratch = &saved.scratch;
    let rebuilt = git.ok_with_index(scratch, &["read-tree", before])
        && git.ok_with_index(scratch, &["read-tree", "--reset", "-u", &saved.files])
        && git.ok(&["read-tree", &saved.index]);
    let _ = git.system.remove_file(scratch);
    git.ok(&["update-index", "--quiet", "--refresh"]);
    if rebuilt {
        drop_stash(git, commit);
        Ok(())
    } else {
        Err(())
    }
}

fn not_restored(name: &str, backup: &str) -> RepoResult {
    result(
        name,
        SyncStatus::Error,
        format!(
            "couldn't put your uncommitted changes back; they are safe in `git stash list` and in {backup}"
        ),
    )
}

/// A repository that is behind its upstream and may be updated.
struct Outdated {
    before: String,
    ahead: u64,
    behind: u64,
    /// What to add to the result about other branches.
    extra: String,
}

/// Looks at a repository and does what needs no care: expires old safety refs and moves other
/// branches forward. `Err` is the result for a repository that is not to be updated.
fn assess(
    git: Git,
    name: &str,
    fetch_error: Option<&str>,
    now: i64,
) -> Result<Outdated, RepoResult> {
    let mut git_dir = git.dir.join(".git");
    if git.system.read_dir(&git_dir).is_err() {
        // A worktree or a submodule: `.git` is a file that says where the real one is.
        match git.text(&["rev-parse", "--absolute-git-dir"]) {
            Some(path) => git_dir = path.into(),
            None => return Err(result(name, SyncStatus::Error, "not a git repository")),
        }
    }
    if busy(git.system, &git_dir) {
        let detail = "a merge or rebase is in progress — finish it first";
        return Err(result(name, SyncStatus::Skipped, detail));
    }
    if let Some(error) = fetch_error {
        if gone(error) {
            let detail = GONE;
            return Err(result(name, SyncStatus::Skipped, detail));
        }
        return Err(result(name, SyncStatus::Error, format!("fetch failed: {error}")));
    }
    let Some((branches, expired)) = refs(git, now) else {
        return Err(result(name, SyncStatus::Error, "couldn't read its branches"));
    };
    for backup in &expired {
        git.ok(&["update-ref", "-d", backup]);
    }

    // Other branches that are strictly behind their upstream move forward. No checkout is
    // involved, and the old value is given, so a branch that moved in the meantime stays.
    let mut others = 0;
    for branch in &branches {
        let behind_only = branch.ahead == 0 && branch.behind > 0 && !branch.upstream.is_empty();
        if !branch.head && !branch.checked_out && behind_only {
            let target = format!("refs/heads/{}", branch.name);
            if git.ok(&["update-ref", &target, &branch.upstream, &branch.commit]) {
                others += 1;
            }
        }
    }
    let extra = match others {
        0 => String::new(),
        1 => " (+1 other branch fast-forwarded)".to_owned(),
        n => format!(" (+{n} other branches fast-forwarded)"),
    };

    let skipped = |detail: String| Err(result(name, SyncStatus::Skipped, detail));
    let Some(current) = branches.iter().find(|branch| branch.head) else {
        return match git.text(&["symbolic-ref", "--quiet", "--short", "HEAD"]) {
            Some(unborn) => skipped(format!("branch {unborn} has no commits yet")),
            // A worktree left on no branch at a commit the default branch has is done as well.
            None => finished_worktree(git, name, "")
                .map_or_else(|| skipped("detached HEAD".to_owned()), Err),
        };
    };
    if current.upstream.is_empty() {
        return skipped(format!("branch {} has no upstream", current.name));
    }
    // A worktree whose pull request was merged has nothing left to bring in: it is removed, not
    // updated (rebasing a branch merged by squash only conflicts), once no program works in it.
    if (current.gone || current.ahead > 0 && current.behind > 0)
        && let Some(done) = finished_worktree(git, name, &current.name)
    {
        return Err(done);
    }
    if current.gone {
        return Err(gone_branch(git, name, current));
    }
    if current.behind == 0 {
        let detail = if current.ahead > 0 {
            format!("up to date; {} not pushed{extra}", count(current.ahead, "local commit"))
        } else {
            format!("up to date on {}{extra}", current.name)
        };
        return Err(result(name, SyncStatus::Current, detail));
    }
    Ok(Outdated {
        before: current.commit.clone(),
        ahead: current.ahead,
        behind: current.behind,
        extra,
    })
}

/// A linked worktree whose work is merged: removed with its branch, when no program works in it,
/// and how to put it back; `None` for a main checkout or a worktree with work of its own.
/// `branch` is empty for one that is on none.
fn finished_worktree(git: Git, name: &str, branch: &str) -> Option<RepoResult> {
    let why = devbox_core::sessions::worktree_done(git.system, git.dir)?;
    let path = git.dir.display().to_string();
    if devbox_core::sessions::in_use(git.system, git.dir) {
        return Some(result(
            name,
            SyncStatus::Skipped,
            format!("{why}; a program works in it, so it is removed at a sync after that stops"),
        ));
    }
    let common = git.text(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let repo = Path::new(common.trim()).parent()?.display().to_string();
    let head = git.text(&["rev-parse", "HEAD"])?;
    let head = head.trim();
    let tree = devbox_core::sessions::Worktree {
        path: path.clone(),
        repo: repo.clone(),
        branch: branch.to_owned(),
        why: why.clone(),
        bytes: 0,
    };
    let (gone, kept) = devbox_core::sessions::remove_worktrees(git.system, &[tree]);
    Some(if gone.is_empty() {
        result(name, SyncStatus::Skipped, format!("{why}, but it stays: {}", kept.join("; ")))
    } else if branch.is_empty() {
        result(
            name,
            SyncStatus::Updated,
            format!(
                "on no branch, and {why}: removed this worktree. `git -C {repo} worktree add --detach {path} {head}` puts it back"
            ),
        )
    } else {
        result(
            name,
            SyncStatus::Updated,
            format!(
                "{why}: removed this worktree and its branch {branch}. `git -C {repo} worktree add {path} -b {branch} {head}` puts it back"
            ),
        )
    })
}

/// A main checkout whose branch GitHub deleted: when its work is merged and nothing in it is only
/// here, it goes back to the default branch (the branch stays for the cleanup, which deletes it with an undo);
/// otherwise it is left as it is.
fn gone_branch(git: Git, name: &str, current: &Branch) -> RepoResult {
    let branch = &current.name;
    let left = || {
        result(
            name,
            SyncStatus::Skipped,
            format!("{}{branch}{}", crate::GONE_BRANCH_BEGINS, crate::GONE_BRANCH_ENDS),
        )
    };
    let Some(default) = default_branch(git) else { return left() };
    let Some(why) = devbox_core::sessions::branch_done(git.system, git.dir, git.dir, branch) else {
        return left();
    };
    if !git.ok(&["switch", "--quiet", &default]) {
        return left();
    }
    let behind = git
        .text(&["rev-list", "--count", "HEAD..@{u}"])
        .and_then(|n| n.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let pulled = if behind > 0 && git.ok(&["merge", "--ff-only", "--quiet", "@{u}"]) {
        format!(", and pulled {}", count(behind, "commit"))
    } else {
        String::new()
    };
    result(
        name,
        SyncStatus::Updated,
        format!(
            "the branch {branch} is {why} and gone from GitHub: switched to {default}{pulled}. `git -C {} switch {branch}` goes back while the branch is here: the cleanup after a sync of everything deletes it, and its `devbox undo` brings it back",
            git.dir.display()
        ),
    )
}

/// A stash of the uncommitted changes and the ref that keeps it alive.
struct Stash {
    commit: String,
    backup: String,
    saved: Saved,
}

/// Puts uncommitted changes, untracked files included, into a stash, and points a ref of our
/// own at that stash commit so it survives whatever happens to the stash list. `Ok(None)` when
/// there is nothing to stash.
fn stash_changes(git: Git, name: &str, now: i64) -> Result<Option<Stash>, RepoResult> {
    let clean = git
        .text(&["status", "--porcelain", "--untracked-files=normal"])
        .is_some_and(|status| status.is_empty());
    if clean {
        return Ok(None);
    }
    let untouched =
        || result(name, SyncStatus::Error, "couldn't stash local changes; left untouched");
    let Some(saved) = save(git) else { return Err(untouched()) };
    let stashed_before = git.text(&["rev-parse", "--quiet", "--verify", "refs/stash"]);
    let message = format!("devbox-sync {}", rfc3339(now));
    if !git.ok(&["stash", "push", "--include-untracked", "--quiet", "-m", &message]) {
        return Err(untouched());
    }
    // Changes git has nothing to stash for (inside a submodule, say) make no new entry.
    match git.text(&["rev-parse", "--quiet", "--verify", "refs/stash"]) {
        Some(commit) if Some(&commit) != stashed_before.as_ref() => {
            let backup = format!("{BACKUP_PREFIX}{now}");
            git.ok(&["update-ref", &backup, &commit]);
            Ok(Some(Stash { commit, backup, saved }))
        }
        _ => Ok(None),
    }
}

/// Brings one repository up to date with its upstream, or leaves it exactly as it was.
/// `fetch_error` is why fetching it failed, if it did.
pub(crate) fn update(
    system: &dyn System,
    dir: &Path,
    name: &str,
    fetch_error: Option<&str>,
    now: i64,
) -> RepoResult {
    let git = Git { system, dir };
    let Outdated { before, ahead, behind, extra } = match assess(git, name, fetch_error, now) {
        Ok(outdated) => outdated,
        Err(done) => return done,
    };
    let stash = match stash_changes(git, name, now) {
        Ok(stash) => stash,
        Err(done) => return done,
    };
    let stashed = stash.as_ref().map(|stash| stash.commit.as_str());
    // Back to how it was, and say why; or say where the changes are if even that failed.
    let put_back = |status: SyncStatus, why: String| match restore(git, &before, stash.as_ref()) {
        Ok(()) => result(name, status, format!("{why}; left exactly as it was")),
        Err(()) => not_restored(name, stash.as_ref().map_or("", |stash| stash.backup.as_str())),
    };
    let give_up = |why: String| put_back(SyncStatus::Conflict, why);
    // Only a stash that holds exactly what was there is trusted to carry it onto new commits.
    if let Some(stash) = &stash
        && !faithful(git, &stash.commit, &stash.saved)
    {
        let why = "your uncommitted changes are in a state git stash cannot carry over (a file added and then deleted, for one)";
        return put_back(SyncStatus::Skipped, why.to_owned());
    }

    if ahead == 0 {
        if !git.ok(&["merge", "--ff-only", "--quiet", "@{u}"]) {
            return give_up("couldn't fast-forward".to_owned());
        }
    } else if !git.ok(&["rebase", "--quiet", "@{u}"]) {
        return give_up(format!(
            "your {} {} with {}",
            count(ahead, "unpushed commit"),
            if ahead == 1 { "conflicts" } else { "conflict" },
            count(behind, "upstream commit")
        ));
    }
    if let Some(stashed) = stashed {
        let updated = git.text(&["rev-parse", "HEAD"]).unwrap_or_default();
        if !apply_stash(git, &updated, stashed) {
            return give_up(format!(
                "your uncommitted changes conflict with {}",
                count(behind, "new upstream commit")
            ));
        }
        drop_stash(git, stashed);
    }
    let mut detail = format!("pulled {}", count(behind, "commit"));
    if ahead > 0 {
        detail = format!("{detail}, rebased {ahead} local");
    }
    if stashed.is_some() {
        detail.push_str(", kept your uncommitted changes");
    }
    result(name, SyncStatus::Updated, detail + &extra)
}

/// The remote's default branch, as `origin/HEAD` names it; else `main` or `master` when the
/// remote has one.
fn default_branch(git: Git) -> Option<String> {
    if let Some(head) =
        git.text(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
    {
        return head.strip_prefix("origin/").map(str::to_owned);
    }
    ["main", "master"].into_iter().map(str::to_owned).find(|name| {
        git.ok(&["rev-parse", "--quiet", "--verify", &format!("refs/remotes/origin/{name}")])
    })
}

/// Whether a fetch failed because the remote repository does not exist: GitHub says "ERROR:
/// Repository not found." over SSH and "repository '…' not found" over HTTPS, for one that was
/// deleted and for one the key cannot see alike. The local copy is the user's work either way,
/// so it is not a sync failure: nothing is touched and nothing alerts.
pub(crate) fn gone(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("repository not found")
        || (error.contains("repository '") && error.contains("' not found"))
}

/// For each checkout, the index of the first checkout of the same repository (itself for most):
/// worktrees of one repository share its objects and refs, and are fetched once.
pub(crate) fn shared_repositories(
    system: &dyn System,
    targets: &[(String, PathBuf)],
) -> Vec<usize> {
    let mut seen: Vec<(String, usize)> = Vec::new();
    targets
        .iter()
        .enumerate()
        .map(|(index, (_, dir))| {
            let git = Git { system, dir };
            let Some(common) =
                git.text(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
            else {
                return index;
            };
            if let Some((_, first)) = seen.iter().find(|(known, _)| *known == common) {
                return *first;
            }
            seen.push((common, index));
            index
        })
        .collect()
}

/// How long a fetch may take.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(60);
/// How long a repository that was too big to fetch whole has only its own branches fetched, before
/// all of it is tried again.
const TOO_BIG_FOR: i64 = 24 * 60 * 60;
/// Kept in such a repository's git directory: when that was, in Unix seconds.
const TOO_BIG: &str = "devbox-too-big";

/// What came of fetching one repository.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fetched {
    /// Why it failed.
    pub error: Option<String>,
    /// Whether only the branches there are here were fetched, because all of them take too long.
    pub own: bool,
}

/// Fetches everything for one repository. One whose branches are too much for the limit (pictures,
/// recordings, builds) has the branches fetched that are here, and the default one: what the user
/// works on is current all the same, and nothing waits a minute for the rest at every sync.
pub(crate) fn fetch(system: &dyn System, dir: &Path, now: i64) -> Fetched {
    let git = Git { system, dir };
    let kept = git
        .text(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .map(|common| Path::new(&common).join(TOO_BIG));
    let too_big = kept
        .as_ref()
        .and_then(|kept| system.read(kept).ok())
        .and_then(|at| String::from_utf8_lossy(&at).trim().parse::<i64>().ok())
        .is_some_and(|at| (0..TOO_BIG_FOR).contains(&(now - at)));
    if too_big {
        return Fetched { error: fetch_own(git), own: true };
    }
    match git.run_within(LIMIT, &["fetch", "--all", "--prune", "--quiet"]) {
        Ok(output) if output.success() => {
            if let Some(kept) = kept.filter(|kept| system.exists(kept)) {
                let _ = system.remove_file(&kept);
            }
            Fetched::default()
        }
        Ok(output) if output.timed_out => match fetch_own(git) {
            None => {
                if let Some(kept) = kept {
                    let _ = system.write(&kept, format!("{now}\n").as_bytes(), 0o644);
                }
                Fetched { error: None, own: true }
            }
            Some(_) => Fetched {
                error: Some(format!("no answer within {} s", LIMIT.as_secs())),
                own: false,
            },
        },
        Ok(output) => Fetched { error: Some(one_line(&output.error_text(), 200)), own: false },
        Err(error) => Fetched { error: Some(format!("couldn't run git: {error}")), own: false },
    }
}

/// Fetches the default branch and those the branches here follow; `Some` is why it failed.
fn fetch_own(git: Git) -> Option<String> {
    const SHORT: std::time::Duration = std::time::Duration::from_secs(20);
    let failed = |output: std::io::Result<Output>| match output {
        Ok(output) if output.success() => None,
        Ok(output) if output.timed_out => Some("no answer in time".to_owned()),
        Ok(output) => Some(one_line(&output.error_text(), 200)),
        Err(error) => Some(format!("couldn't run git: {error}")),
    };
    let listed = git.run_within(SHORT, &["ls-remote", "--heads", "origin"]);
    let there = match listed {
        Ok(output) if output.success() => output.text(),
        other => return failed(other),
    };
    let there: Vec<&str> =
        there.lines().filter_map(|line| line.split("\trefs/heads/").nth(1)).collect();
    let followed =
        git.text(&["for-each-ref", "--format=%(upstream:short)", "refs/heads"]).unwrap_or_default();
    let mut own: Vec<String> = followed
        .lines()
        .filter_map(|upstream| upstream.strip_prefix("origin/"))
        .map(str::to_owned)
        .chain(default_branch(git))
        .collect();
    own.sort_unstable();
    own.dedup();
    let mut wanted = Vec::new();
    for branch in own {
        if there.contains(&branch.as_str()) {
            wanted.push(format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"));
        } else {
            // Gone from GitHub, as `--prune` would have it.
            git.ok(&["update-ref", "-d", &format!("refs/remotes/origin/{branch}")]);
        }
    }
    if wanted.is_empty() {
        return None;
    }
    let mut args = vec!["fetch", "--quiet", "--no-tags", "origin"];
    args.extend(wanted.iter().map(String::as_str));
    failed(git.run_within(LIMIT, &args))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_repository_github_no_longer_has_is_gone() {
        let ssh = "ERROR: Repository not found. fatal: Could not read from remote repository. Please make sure you have the correct access rights and the repository exists.";
        let https = "remote: Repository not found. fatal: repository 'https://github.com/me/old/' not found";
        assert!(super::gone(ssh));
        assert!(super::gone(https));
        assert!(!super::gone(
            "fatal: unable to access 'https://github.com/me/app/': Could not resolve host: github.com"
        ));
        assert!(!super::gone("no answer within 60 s"));
    }
}
