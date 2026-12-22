//! Branches GitHub deleted: each goes by itself, at every sync of everything and in the
//! maintenance, in every repository of the code directory and in `~/dotfiles`.
//!
//! There is no question and no typed word: nothing of a branch is lost, and its undo is one
//! command.
//!
//! - A branch is merged when its commits are on the default branch, when its changes all are
//!   (merging it into `origin/<default>` changes nothing: a squash), or when GitHub merged its
//!   pull request at this very commit.
//! - Commits that are not on the default branch, merged or not, go into a bundle in the archive
//!   before the branch is deleted: a squash-merged branch's own commits are on no remote.
//! - The checkout's own branch is left for the default branch first (or for `origin/<default>`,
//!   detached, when the default is checked out in another worktree); uncommitted changes
//!   are stashed first, with a ref of devbox's on the stash as a sync's backup has.
//! - A checked-out branch with uncommitted changes or work of its own stays while a program
//!   works in the checkout, and goes at a run after that stops.
//! - Each deletion is a change whose undo is `devbox undo <number>` (`crate::cleanup`): from
//!   the bundle, or from its commit when that is on the default branch.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use devbox_core::system::{Command as Run, Output, System};
use devbox_core::talk::{Change, Place};

use crate::cleanup::{self, Cleaned, Taken};

/// A repository, and what git says in it.
struct Repo<'a> {
    system: &'a dyn System,
    dir: PathBuf,
    dir_text: String,
    /// Its directory's name, for a bundle's.
    name: String,
    /// As people read it: `~/code/app`.
    shown: String,
    default: String,
    archive: PathBuf,
}

/// Runs git in `dir`: its output, or what it said when it failed.
fn git(system: &dyn System, dir: &str, args: &[&str]) -> Result<Output, String> {
    let mut all = vec!["-C", dir];
    all.extend_from_slice(args);
    let output = system.run(&Run::new("git", all)).map_err(|error| error.to_string())?;
    if output.success() {
        return Ok(output);
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let said = said
        .lines()
        .map(|line| line.trim().trim_start_matches("fatal: ").trim_start_matches("error: "))
        .find(|line| !line.is_empty() && !line.starts_with("hint:"))
        .unwrap_or("git failed")
        .to_owned();
    Err(said)
}

impl Repo<'_> {
    fn git(&self, args: &[&str]) -> Result<Output, String> {
        git(self.system, &self.dir_text, args)
    }

    fn text(&self, args: &[&str]) -> Option<String> {
        self.git(args).ok().map(|output| output.text().trim().to_owned())
    }

    /// Whether `branch`'s work is on the default branch already: none of its commits is missing
    /// there by its changes, merging it into `origin/<default>` gives `origin/<default>`'s own
    /// tree (a squash merge), or GitHub merged its pull request at this very commit.
    fn merged(&self, branch: &str, sha: &str) -> bool {
        let upstream = format!("origin/{}", self.default);
        if self.only_here(branch) == 0 {
            return true;
        }
        let main_tree = self.text(&["rev-parse", &format!("{upstream}^{{tree}}")]);
        let merged_tree = self
            .text(&["merge-tree", "--write-tree", &upstream, branch])
            .and_then(|text| text.lines().next().map(str::to_owned));
        if main_tree.is_some() && main_tree == merged_tree {
            return true;
        }
        let mut asked = Run::new(
            "gh",
            [
                "pr",
                "list",
                "--state",
                "merged",
                "--head",
                branch,
                "--json",
                "headRefOid",
                "--jq",
                ".[].headRefOid",
            ],
        )
        .timeout(std::time::Duration::from_secs(20));
        asked.cwd = Some(self.dir.clone());
        self.system
            .run(&asked)
            .ok()
            .filter(Output::success)
            .is_some_and(|output| output.text().lines().any(|line| line.trim() == sha))
    }

    /// Commits of `branch` that `origin/<default>` does not have, by their changes: a commit
    /// merged by a rebase counts as there.
    fn only_here(&self, branch: &str) -> u64 {
        let upstream = format!("origin/{}", self.default);
        self.text(&["cherry", &upstream, branch])
            .map_or(0, |text| text.lines().filter(|line| line.starts_with('+')).count() as u64)
    }

    /// How many of the branch's commits the default branch on GitHub does not have, as commits:
    /// what a bundle of the branch holds.
    fn not_on_default(&self, branch: &str) -> u64 {
        let range = format!("origin/{}..refs/heads/{branch}", self.default);
        self.text(&["rev-list", "--count", &range]).and_then(|n| n.trim().parse().ok()).unwrap_or(0)
    }

    /// Leaves the branch it is on for the default branch: `<default>`, or `origin/<default>`
    /// detached when `<default>` is checked out in another worktree, which git refuses to check
    /// out twice. What it is on then, or why it could not.
    fn leave_for_default(&self) -> Result<String, String> {
        let default = &self.default;
        match self.git(&["switch", "--quiet", default]) {
            Ok(_) => Ok(default.clone()),
            Err(why)
                if why.contains("already used by worktree")
                    || why.contains("already checked out") =>
            {
                let elsewhere = why
                    .split_once(" at '")
                    .and_then(|(_, rest)| rest.split_once('\''))
                    .map_or_else(|| "another worktree".to_owned(), |(path, _)| path.to_owned());
                let upstream = format!("origin/{default}");
                self.git(&["switch", "--quiet", "--detach", &upstream])
                    .map(|_| {
                        format!("{upstream}, detached: {default} is checked out in {elsewhere}")
                    })
                    .map_err(|why| format!("can't switch to {upstream}: {why}"))
            }
            Err(why) => Err(format!("can't switch to {default}: {why}")),
        }
    }

    /// Whether the checkout has changes that are in no commit; a git that cannot say counts as
    /// one that has.
    fn dirty(&self) -> bool {
        self.text(&["status", "--porcelain", "--untracked-files=normal"])
            .is_none_or(|status| !status.is_empty())
    }
}

fn commits(n: u64) -> String {
    if n == 1 { "1 commit".to_owned() } else { format!("{n} commits") }
}

/// A local branch GitHub deleted.
struct Gone<'r> {
    repo: &'r Repo<'r>,
    branch: String,
    sha: String,
    /// The checkout is on it, and leaves it for the default branch.
    checked_out: bool,
}

/// The main checkouts a cleanup looks in: every repository of the code directory, then
/// `~/dotfiles`. A linked worktree's branch is its worktree's, which a sync removes when its
/// work is merged.
fn repos<'a>(system: &'a dyn System, options: &devbox_sync::Options) -> Vec<Repo<'a>> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut names = system.read_dir(&options.code_dir).unwrap_or_default();
    names.sort();
    dirs.extend(names.iter().map(|name| options.code_dir.join(name)));
    let dotfiles = system
        .env("DEVBOX_DOTFILES")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| options.home.join("dotfiles"), PathBuf::from);
    if !dirs.contains(&dotfiles) {
        dirs.push(dotfiles);
    }
    let mut found = Vec::new();
    for dir in dirs {
        if !devbox_core::system::is_dir(system, &dir.join(".git")) {
            continue;
        }
        let mut repo = Repo {
            system,
            dir_text: dir.display().to_string(),
            name: dir
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            shown: cleanup::tilde(&options.home, &dir),
            dir,
            default: String::new(),
            archive: options.home.join(devbox_core::archive::HOME_ARCHIVE),
        };
        let Some(default) =
            repo.text(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
        else {
            continue;
        };
        default.trim_start_matches("origin/").clone_into(&mut repo.default);
        found.push(repo);
    }
    found
}

/// The local branches of `repo` GitHub deleted (their upstream is gone): the one the checkout
/// is on, then those no worktree has. Never the default branch.
fn gone_of<'r>(repo: &'r Repo<'r>) -> Vec<Gone<'r>> {
    let Some(listed) = repo.text(&[
        "for-each-ref",
        // The name first and the commit last: what is between may be empty, and the ends are
        // trimmed with the output.
        "--format=%(refname:short)\t%(HEAD)\t%(upstream:track)\t%(worktreepath)\t%(objectname)",
        "refs/heads",
    ]) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for line in listed.lines() {
        let mut parts = line.split('\t');
        let (Some(branch), Some(head), Some(track), Some(worktree), Some(sha)) =
            (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let checked_out = head.trim() == "*";
        if track == "[gone]" && branch != repo.default && (checked_out || worktree.is_empty()) {
            found.push(Gone { repo, branch: branch.to_owned(), sha: sha.to_owned(), checked_out });
        }
    }
    found.sort_by_key(|gone| !gone.checked_out);
    found
}

/// See the module: every branch GitHub deleted goes, each a change of `cleaned`.
pub fn clean(system: &dyn System, options: &devbox_sync::Options, cleaned: &mut Cleaned) {
    let repos = repos(system, options);
    for repo in &repos {
        for gone in gone_of(repo) {
            take(&gone, &options.state_dir, cleaned);
        }
    }
}

/// What a run would delete, a line each, changing nothing: for `devbox clean --dry-run`.
pub fn would(system: &dyn System, options: &devbox_sync::Options) -> Vec<String> {
    let repos = repos(system, options);
    let mut lines = Vec::new();
    for repo in &repos {
        for gone in gone_of(repo) {
            lines.push(format!(
                "would delete the branch {} of {}: GitHub deleted it ({}){}",
                gone.branch,
                repo.shown,
                match repo.not_on_default(&gone.branch) {
                    0 => format!("its work is on {} already", repo.default),
                    n => format!(
                        "{} not on {} go into a bundle in the archive first",
                        commits(n),
                        repo.default
                    ),
                },
                if gone.checked_out { "; the checkout goes to the default branch" } else { "" }
            ));
        }
    }
    lines
}

#[allow(clippy::too_many_lines)] // one branch, from what it is to its change, step by step
fn take(gone: &Gone<'_>, state_dir: &Path, cleaned: &mut Cleaned) {
    let (repo, branch, sha) = (gone.repo, &gone.branch, &gone.sha);
    let system = repo.system;
    let upstream = format!("origin/{}", repo.default);
    let what = format!("{}: the branch {branch}", repo.shown);
    let on_default = repo.git(&["merge-base", "--is-ancestor", sha, &upstream]).is_ok();
    let merged = on_default || repo.merged(branch, sha);
    let ahead = if on_default { 0 } else { repo.only_here(branch) };
    let dirty = gone.checked_out && repo.dirty();
    if gone.checked_out && (dirty || !merged) && devbox_core::sessions::in_use(system, &repo.dir) {
        cleaned.waits.push(format!(
            "{branch} of {} is gone from GitHub and stays for now: it is checked out, and a program works there; it goes at a sync after that stops",
            repo.shown
        ));
        return;
    }
    let now = crate::unix_now(system);
    let stays = |cleaned: &mut Cleaned, why: String| {
        cleaned.failed.push(format!("{branch} of {} stays as it is: {why}", repo.shown));
    };

    // 1. Its commits that are not on the default branch, into a bundle.
    let mut bundle = None;
    if !on_default {
        let file =
            repo.archive.join(format!("{}-{}-{now}.bundle", repo.name, branch.replace('/', "-")));
        let file_text = file.display().to_string();
        let made = system
            .create_dir_all(&repo.archive, 0o755)
            .map_err(|error| format!("can't make {}: {error}", repo.archive.display()))
            .and_then(|()| {
                repo.git(&[
                    "bundle",
                    "create",
                    "--quiet",
                    &file_text,
                    &format!("{upstream}..refs/heads/{branch}"),
                ])
                .map_err(|why| format!("can't keep its commits in a bundle: {why}"))
            });
        if let Err(why) = made {
            let _ = system.remove_file(&file);
            return stays(cleaned, why);
        }
        bundle = Some(file_text);
    }
    let unbundle = |bundle: &Option<String>| {
        if let Some(file) = bundle {
            let _ = system.remove_file(Path::new(file));
        }
    };

    // 2. What brings it back is written down before anything of it changes.
    let mut taken = Taken::Branch {
        dir: repo.dir_text.clone(),
        branch: branch.clone(),
        sha: sha.clone(),
        bundle: bundle.clone(),
        checked_out: gone.checked_out,
        stash: None,
    };

    let code = match cleanup::record(system, state_dir, &what, &taken, None) {
        Ok(code) => code,
        Err(why) => {
            unbundle(&bundle);
            return stays(cleaned, format!("its undo could not be written down ({why})"));
        }
    };

    // 3. The checkout leaves it: its uncommitted changes into a stash first.
    let (mut stash, mut on) = (None, String::new());
    if gone.checked_out {
        if dirty {
            let before = repo.text(&["rev-parse", "--quiet", "--verify", "refs/stash"]);
            let message = format!("devbox cleanup: {branch}, which GitHub deleted");
            let pushed =
                repo.git(&["stash", "push", "--include-untracked", "--quiet", "-m", &message]);
            let after = repo.text(&["rev-parse", "--quiet", "--verify", "refs/stash"]);
            match (pushed, after) {
                (Ok(_), Some(commit)) if Some(&commit) != before.as_ref() && !repo.dirty() => {
                    let backup = format!("refs/devbox-sync/backup-{now}");
                    let _ = repo.git(&["update-ref", &backup, &commit]);
                    stash = Some((commit, backup));
                }
                (pushed, _) => {
                    cleanup::forget(system, state_dir, &code);
                    unbundle(&bundle);
                    return stays(
                        cleaned,
                        format!(
                            "its uncommitted changes could not be stashed ({})",
                            pushed.err().unwrap_or_else(|| {
                                "git stash left some of them where they are".to_owned()
                            })
                        ),
                    );
                }
            }
        }
        match repo.leave_for_default() {
            Ok(left_for) => on = left_for,
            Err(why) => {
                if stash.is_some() {
                    let _ = repo.git(&["stash", "pop", "--index", "--quiet"]);
                }
                cleanup::forget(system, state_dir, &code);
                unbundle(&bundle);
                return stays(cleaned, why);
            }
        }
    }
    if let (Taken::Branch { stash: kept, .. }, Some((commit, _))) = (&mut taken, &stash) {
        *kept = Some(commit.clone());
        cleanup::amend(system, state_dir, &code, &taken);
    }

    // 4. The branch goes.
    if let Err(why) = repo.git(&["branch", "--quiet", "-D", branch]) {
        cleanup::forget(system, state_dir, &code);
        unbundle(&bundle);
        return stays(cleaned, format!("can't delete it: {why}"));
    }
    let mut before = format!("{branch}, at {}", &sha[..sha.len().min(12)]);
    if ahead > 0 && !merged {
        let _ = write!(before, ", {} only here", commits(ahead));
    }
    if gone.checked_out {
        before.push_str(if dirty {
            ", checked out, with uncommitted changes"
        } else {
            ", checked out"
        });
    }
    let mut after = match &bundle {
        Some(file) => format!("its commits in {file}; deleted here"),
        None => "deleted here".to_owned(),
    };
    if gone.checked_out {
        let _ = write!(after, "; {} on {on}", repo.shown);
    }
    if let Some((_, backup)) = &stash {
        let _ = write!(after, "; the uncommitted changes in a stash ({backup})");
    }
    // "On main already" only of commits that are on it: what went into a bundle is said to be
    // there, however its work reached the default branch (a squash, a rebase, or not at all).
    let why = if bundle.is_some() {
        format!(
            "{}: GitHub had deleted it; {} not on {}, kept in the bundle",
            cleanup::WHY,
            commits(repo.not_on_default(branch).max(1)),
            repo.default
        )
    } else {
        format!(
            "{}: GitHub had deleted it, and its work is on {} already",
            cleanup::WHY,
            repo.default
        )
    };
    cleaned.took(
        "branch GitHub had deleted",
        "branches GitHub had deleted",
        Change::new(Place::Devbox, what, why)
            .before(before)
            .after(after)
            .undo(format!("`devbox undo {code}`")),
    );
}

/// `devbox undo` of a branch: back from its bundle, or from its commit; the checkout that was
/// on it goes back to it, with the changes it had, when it is clean and on its default branch.
pub(crate) fn bring_back(
    system: &dyn System,
    home: &Path,
    taken: &Taken,
) -> Result<String, String> {
    let Taken::Branch { dir, branch, sha, bundle, checked_out, stash } = taken else {
        return Err("that is not a branch".to_owned());
    };
    let shown = cleanup::tilde(home, Path::new(dir));
    if !system.exists(&Path::new(dir).join(".git")) {
        return Err(format!("{shown} is not there any more"));
    }
    let run = |args: &[&str]| git(system, dir, args);
    let head = format!("refs/heads/{branch}");
    if run(&["rev-parse", "--quiet", "--verify", &head]).is_ok() {
        return Err(format!("{shown} has a branch {branch} already: nothing was changed"));
    }
    let from_bundle = bundle
        .as_deref()
        .filter(|file| system.exists(Path::new(file)))
        .is_some_and(|file| run(&["fetch", "--quiet", file, &format!("{head}:{head}")]).is_ok());
    // Its commit is still in the repository until git prunes what no branch has: after a
    // bundle is gone from the archive, that is what is left to try.
    if !from_bundle && run(&["branch", "--quiet", branch, sha]).is_err() {
        return Err(match bundle {
            Some(file) => format!(
                "its commits were in {file}, which the archive kept for 14 days, and git has dropped them here since: nothing brings it back"
            ),
            None => format!("its commit {sha} is not in {shown} any more"),
        });
    }
    let mut said = format!(
        "the branch {branch} is back in {shown}, {}",
        if from_bundle { "from its bundle" } else { "at its commit" }
    );
    if !*checked_out {
        return Ok(said);
    }
    let current = run(&["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map_or_else(|_| "a commit, detached".to_owned(), |output| output.text().trim().to_owned());
    let clean = run(&["status", "--porcelain", "--untracked-files=normal"])
        .is_ok_and(|output| output.text().trim().is_empty());
    if !clean {
        let _ =
            write!(said, "; {shown} stays on {current}, which has uncommitted changes of its own");
        if stash.is_some() {
            said.push_str("; the changes the branch had are in the stash devbox made of them");
        }
        return Ok(said);
    }
    match run(&["switch", "--quiet", branch]) {
        Ok(_) => {
            let _ = write!(said, "; {shown} is on it again");
        }
        Err(why) => {
            let _ = write!(said, "; {shown} stays on {current} ({why})");
            return Ok(said);
        }
    }
    if let Some(commit) = stash {
        let applied = run(&["stash", "apply", "--index", "--quiet", commit])
            .or_else(|_| run(&["stash", "apply", "--quiet", commit]));
        said.push_str(match applied {
            Ok(_) => ", with the uncommitted changes it had",
            Err(_) => "; its uncommitted changes could not be put back, and are in the stash devbox made of them",
        });
    }
    Ok(said)
}
