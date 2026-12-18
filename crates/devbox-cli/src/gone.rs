//! After a sync at a terminal: branches GitHub deleted, with what becomes of each.
//!
//! The checkout's own branch is asked about as it was (FF of QA pass 3): pushed back, kept in a
//! bundle, deleted once its name is typed, or left. QA pass 4 (4Y) found the delete did nothing
//! after the name was typed: the default branch was checked out in another worktree, git
//! refused to switch to it, and one `&&` said only "stays as it is". Now each step says what
//! failed; a default branch checked out elsewhere is left for `origin/<default>`, detached; a
//! word that is not the branch's name is said and asked again; and the other local branches
//! GitHub deleted, which no sync asked about, are asked about once.
//!
//! QA pass 5 (5AJ, the owner: "hated having to type the branch name every single time"): a
//! branch GitHub squash- or rebase-merged has commits that are on no remote, so it counted as
//! work only here, and 26 were asked about one by one, each name typed. Now a branch is merged
//! when its commits are on the default branch, when its changes all are (merging it into
//! `origin/<default>` changes nothing), or when GitHub merged its pull request at this very
//! commit: those go with no question, each with its tip in the undo. What is left, across every
//! repository, is one list and one answer: kept in bundles in the archive (Enter, the default
//! keeps the work), pushed back, or deleted with the one typed word `delete`; numbers leave some
//! out.

use std::io::Write;
use std::path::{Path, PathBuf};

use devbox_core::system::{Command as Run, Output, System};
use devbox_core::talk::{self, Change, Place, Question, Terminal};

/// A repository in the code directory, and what git says in it.
struct Repo<'a> {
    system: &'a dyn System,
    dir: PathBuf,
    dir_text: String,
    name: String,
    default: String,
    archive: PathBuf,
}

impl Repo<'_> {
    /// Runs git in the repository: its output, or what it said when it failed.
    fn git(&self, args: &[&str]) -> Result<Output, String> {
        let mut all = vec!["-C", self.dir_text.as_str()];
        all.extend_from_slice(args);
        let output = self.system.run(&Run::new("git", all)).map_err(|error| error.to_string())?;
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

    /// When `branch`'s last commit was made, Unix seconds.
    fn last(&self, branch: &str) -> Option<i64> {
        self.text(&["log", "-1", "--format=%ct", branch]).and_then(|text| text.parse().ok())
    }

    /// Commits of `branch` that `origin/<default>` does not have, by their changes: a commit
    /// merged by a rebase counts as there.
    fn only_here(&self, branch: &str) -> u64 {
        let upstream = format!("origin/{}", self.default);
        self.text(&["cherry", &upstream, branch])
            .map_or(0, |text| text.lines().filter(|line| line.starts_with('+')).count() as u64)
    }

    /// Leaves `branch` for the default branch: `<default>`, or `origin/<default>` detached when
    /// `<default>` is checked out in another worktree, which git refuses to check out twice.
    /// What it is on then, or why it could not.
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
}

fn commits(n: u64) -> String {
    if n == 1 { "1 commit".to_owned() } else { format!("{n} commits") }
}

/// Asks for `branch`'s name (or a repository's), typed, as the last word before a delete:
/// `true` once it is typed; a word that is not it is said and asked again, three times at most,
/// and Enter or no answer keeps it.
pub(crate) fn typed(
    terminal: &dyn Terminal,
    question: &Question,
    branch: &str,
    out: &mut dyn Write,
) -> bool {
    for _ in 0..3 {
        match talk::ask_line(terminal, question) {
            Some(word) if word == branch => return true,
            Some(word) if !word.trim().is_empty() => {
                let _ = writeln!(out, "  you typed {word}, not {branch}: nothing is deleted yet");
            }
            _ => return false,
        }
    }
    false
}

/// A local branch GitHub deleted.
struct Gone<'r> {
    repo: &'r Repo<'r>,
    branch: String,
    sha: String,
    /// The checkout is on it, and leaves it for the default branch.
    checked_out: bool,
}

impl Gone<'_> {
    fn what(&self) -> String {
        format!("~/code/{}: the branch {}", self.repo.name, self.branch)
    }

    /// Leaves the branch for the default branch when the checkout is on it: what it is on then
    /// (`; app on main`), or why it could not.
    fn leave(&self) -> Result<String, String> {
        if !self.checked_out {
            return Ok(String::new());
        }
        self.repo.leave_for_default().map(|on| format!("; {} on {on}", self.repo.name))
    }

    fn delete(&self) -> Result<String, String> {
        let on = self.leave()?;
        self.repo.git(&["branch", "--quiet", "-D", &self.branch]).map(|_| on)
    }
}

/// See the module. Public for its test, as [`crate::archive_gone`].
#[doc(hidden)]
pub fn gone_branches(
    system: &dyn System,
    code_dir: &Path,
    results: &[devbox_sync::RepoResult],
    terminal: &dyn Terminal,
    out: &mut dyn Write,
) {
    let mut repos = Vec::new();
    let mut current = Vec::new();
    for result in results {
        let name = result.name.trim_start_matches("~/").to_owned();
        let dir = code_dir.join(&name);
        if !system.exists(&dir.join(".git")) {
            continue;
        }
        let dir_text = dir.display().to_string();
        let mut repo = Repo {
            system,
            dir,
            dir_text,
            name,
            default: String::new(),
            archive: crate::home(system).join("archive"),
        };
        let Some(default) =
            repo.text(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
        else {
            continue;
        };
        default.trim_start_matches("origin/").clone_into(&mut repo.default);
        repos.push(repo);
        current.push(devbox_sync::gone_branch(result).map(str::to_owned));
    }
    let mut all = Vec::new();
    for (repo, current) in repos.iter().zip(&current) {
        all.extend(gone_of(repo, current.as_deref()));
    }
    let (merged, own): (Vec<Gone<'_>>, Vec<Gone<'_>>) =
        all.into_iter().partition(|gone| gone.repo.merged(&gone.branch, &gone.sha));
    delete_merged(&merged, terminal, out);
    if !own.is_empty() {
        ask_together(&own, terminal, out);
    }
}

/// The local branches of `repo` GitHub deleted: the one the checkout is on (`current`), then
/// those no worktree has.
fn gone_of<'r>(repo: &'r Repo<'r>, current: Option<&str>) -> Vec<Gone<'r>> {
    let Some(listed) = repo.text(&[
        "for-each-ref",
        "--format=%(refname:short)\t%(upstream:track)\t%(worktreepath)\t%(objectname)",
        "refs/heads",
    ]) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for line in listed.lines() {
        let mut parts = line.split('\t');
        let (Some(branch), Some(track), Some(worktree), Some(sha)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let checked_out = Some(branch) == current;
        if checked_out || (track == "[gone]" && worktree.is_empty()) {
            found.push(Gone { repo, branch: branch.to_owned(), sha: sha.to_owned(), checked_out });
        }
    }
    found.sort_by_key(|gone| !gone.checked_out);
    found
}

/// Merged branches go with no question: each a change with its tip in the undo.
fn delete_merged(merged: &[Gone<'_>], terminal: &dyn Terminal, out: &mut dyn Write) {
    let mut deleted: Vec<(String, String)> = Vec::new();
    for gone in merged {
        let (repo, branch, sha) = (gone.repo, &gone.branch, &gone.sha);
        match gone.delete() {
            Ok(on) => {
                talk::changed(
                    terminal,
                    Change::new(
                        Place::Devbox,
                        gone.what(),
                        format!(
                            "GitHub had deleted it, and its work is on {} already",
                            repo.default
                        ),
                    )
                    .before(format!("{branch}, at {}", &sha[..sha.len().min(12)]))
                    .after(format!("gone{on}"))
                    .undo(format!("`git -C {} branch {branch} {sha}`", repo.dir_text)),
                );
                let on = on.replace(&format!("; {} on ", repo.name), " (now on ");
                let on = if on.is_empty() { on } else { format!("{on})") };
                deleted.push((repo.name.clone(), format!("{branch}{on}")));
            }
            Err(why) => {
                let _ = writeln!(out, "  ✗ can't delete {branch} of {}: {why}", repo.name);
            }
        }
    }
    let mut names: Vec<&str> = deleted.iter().map(|(name, _)| name.as_str()).collect();
    names.dedup();
    for name in names {
        let of: Vec<&str> =
            deleted.iter().filter(|(n, _)| n == name).map(|(_, b)| b.as_str()).collect();
        let _ = writeln!(
            out,
            "  ✓ deleted {} of {name}: merged already, GitHub had deleted {}",
            of.join(", "),
            if of.len() == 1 { "it" } else { "them" }
        );
    }
}

/// What becomes of every branch with work nowhere else: one list, one answer.
#[allow(clippy::too_many_lines)] // one question, its marks and its three answers
fn ask_together(own: &[Gone<'_>], terminal: &dyn Terminal, out: &mut dyn Write) {
    let system = own[0].repo.system;
    let zone = devbox_core::zone::Zone::load(system);
    let now = i64::try_from(crate::unix_now(system)).unwrap_or(i64::MAX);
    let mut marks: Vec<bool> = vec![true; own.len()];
    let listed = |marks: &[bool]| -> String {
        own.iter()
            .zip(marks)
            .enumerate()
            .map(|(n, (gone, marked))| {
                let ahead = gone.repo.only_here(&gone.branch);
                let last = gone
                    .repo
                    .last(&gone.branch)
                    .map_or_else(String::new, |at| format!(", last on {}", zone.near(at, now)));
                let checkout = if gone.checked_out {
                    format!(
                        " (checked out: ~/code/{} goes to {})",
                        gone.repo.name, gone.repo.default
                    )
                } else {
                    String::new()
                };
                format!(
                    "{}. [{}] ~/code/{}: {}, {} only here{last}{checkout}",
                    n + 1,
                    if *marked { "x" } else { " " },
                    gone.repo.name,
                    gone.branch,
                    commits(ahead)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let archive = own[0].repo.archive.display().to_string();
    let answer = loop {
        let n = marks.iter().filter(|m| **m).count();
        let question = Question::text(
            format!(
                "{n} branch{} gone from GitHub, with work that is nowhere else",
                if n == 1 { "" } else { "es" }
            ),
            "Enter to keep them in bundles, push, delete, leave, or numbers to leave out (-2 -5):",
            format!("each marked [x] is kept in a bundle in {archive} and deleted here; the work stays in the bundle."),
        )
        .now(format!(
            "these are deleted from GitHub, and their commits are on no branch there:\n{}",
            listed(&marks)
        ))
        .yes("push: each marked goes back to GitHub. delete: each marked is deleted for good, once you type delete. leave: they stay as they are, and the next sync asks again. Numbers mark and unmark (+2 -5), and the list is shown again.")
        .undo("kept in a bundle: each one's change in `devbox log` has the command that brings it back from its bundle; pushed: each one's change there has the command that deletes it from GitHub again; deleted: none: their commits are gone.");
        let Some(answer) = talk::ask_line(terminal, &question) else { return };
        match answer.trim().to_lowercase().as_str() {
            "" | "bundle" | "b" => break Answer::Bundle,
            "push" | "p" => break Answer::Push,
            "delete" => break Answer::Delete,
            "leave" | "l" | "n" | "no" => {
                let _ = writeln!(out, "  every branch listed stays as it is");
                return;
            }
            other => match marked(other, &marks) {
                Some(new) => marks = new,
                None => {
                    let _ = writeln!(
                        out,
                        "  `{other}` is none of Enter, push, delete, leave or numbers (such as -2 +5): nothing was changed"
                    );
                }
            },
        }
    };
    let chosen: Vec<&Gone<'_>> =
        own.iter().zip(&marks).filter(|(_, marked)| **marked).map(|(gone, _)| gone).collect();
    if chosen.is_empty() {
        let _ = writeln!(out, "  none is marked: every branch listed stays as it is");
        return;
    }
    for gone in chosen {
        match answer {
            Answer::Bundle => bundle(gone, terminal, out),
            Answer::Push => push(gone, terminal, out),
            Answer::Delete => delete_own(gone, terminal, out),
        }
    }
}

#[derive(Clone, Copy)]
enum Answer {
    Bundle,
    Push,
    Delete,
}

/// The marks after `answer` (`-2 +5`, `2`, `3-4`): a bare number toggles it. `None` when it is
/// not numbers of the list.
fn marked(answer: &str, marks: &[bool]) -> Option<Vec<bool>> {
    let mut new = marks.to_vec();
    for word in answer.split([' ', ',']).filter(|w| !w.is_empty()) {
        let (sign, rest) = match word.as_bytes()[0] {
            b'-' => (Some(false), &word[1..]),
            b'+' => (Some(true), &word[1..]),
            _ => (None, word),
        };
        let (from, to) = if let Some((a, b)) = rest.split_once('-') {
            (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)
        } else {
            let n = rest.parse::<usize>().ok()?;
            (n, n)
        };
        if from == 0 || to < from || to > marks.len() {
            return None;
        }
        for n in from..=to {
            new[n - 1] = sign.unwrap_or(!new[n - 1]);
        }
    }
    Some(new)
}

fn change(gone: &Gone<'_>, why: &str, after: &str, undo: &str) -> Change {
    let ahead = gone.repo.only_here(&gone.branch);
    Change::new(Place::Devbox, gone.what(), why)
        .before(format!("{}, {} only here", gone.branch, commits(ahead)))
        .after(after)
        .undo(undo)
}

fn bundle(gone: &Gone<'_>, terminal: &dyn Terminal, out: &mut dyn Write) {
    let (repo, branch) = (gone.repo, &gone.branch);
    let name = &repo.name;
    let stamp = crate::unix_now(repo.system);
    let file = format!("{name}-{}-{stamp}.bundle", branch.replace('/', "-"));
    let bundle = repo.archive.join(file);
    let bundle_text = bundle.display().to_string();
    if let Err(why) = repo.system.create_dir_all(&repo.archive, 0o755) {
        let _ = writeln!(
            out,
            "  ✗ can't make {}: {why}; {branch} of {name} stays as it is",
            repo.archive.display()
        );
        return;
    }
    if let Err(why) = repo.git(&["bundle", "create", &bundle_text, branch]) {
        let _ = writeln!(
            out,
            "  ✗ can't keep {branch} of {name} in a bundle: {why}; it stays as it is"
        );
        return;
    }
    match gone.delete() {
        Ok(on) => {
            talk::changed(
                terminal,
                change(
                    gone,
                    "GitHub had deleted it, and you chose to keep its work in a bundle",
                    &format!("in {bundle_text}; deleted here{on}"),
                    &format!("`git -C {} fetch {bundle_text} {branch}:{branch}`", repo.dir_text),
                ),
            );
            let _ = writeln!(
                out,
                "  ✓ kept {branch} of {name} in {bundle_text}{}",
                on.replace(&format!("; {name} on "), &format!(", and {name} is on "))
            );
        }
        Err(why) => {
            let _ = writeln!(
                out,
                "  ✗ kept {branch} of {name} in {bundle_text}, but can't delete it here: {why}"
            );
        }
    }
}

fn push(gone: &Gone<'_>, terminal: &dyn Terminal, out: &mut dyn Write) {
    let (repo, branch) = (gone.repo, &gone.branch);
    if let Err(why) = repo.git(&["push", "--quiet", "--set-upstream", "origin", branch]) {
        let _ = writeln!(out, "  ✗ can't push {branch} of {}: {why}; it stays as it is", repo.name);
        return;
    }
    talk::changed(
        terminal,
        change(
            gone,
            "GitHub had deleted it, and you chose to push it back",
            &format!("{branch} on GitHub again"),
            &format!("`git -C {} push origin --delete {branch}`", repo.dir_text),
        ),
    );
    let _ = writeln!(out, "  ✓ pushed {branch} of {} back to GitHub", repo.name);
}

fn delete_own(gone: &Gone<'_>, terminal: &dyn Terminal, out: &mut dyn Write) {
    let (repo, branch) = (gone.repo, &gone.branch);
    match gone.delete() {
        Ok(on) => {
            talk::changed(
                terminal,
                change(
                    gone,
                    "GitHub had deleted it, and you chose to delete it and typed delete",
                    &format!("gone{on}"),
                    "none: its commits are gone",
                ),
            );
            let _ = writeln!(
                out,
                "  ✓ deleted {branch} of {}{}",
                repo.name,
                on.replace(&format!("; {} on ", repo.name), &format!(", and {} is on ", repo.name))
            );
        }
        Err(why) => {
            let _ = writeln!(
                out,
                "  ✗ can't delete {branch} of {}: {why}; it stays as it is",
                repo.name
            );
        }
    }
}
