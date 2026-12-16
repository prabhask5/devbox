//! After a sync at a terminal: branches GitHub deleted, with what becomes of each.
//!
//! The checkout's own branch is asked about as it was (FF of QA pass 3): pushed back, kept in a
//! bundle, deleted once its name is typed, or left. QA pass 4 (4Y) found the delete did nothing
//! after the name was typed: the default branch was checked out in another worktree, git
//! refused to switch to it, and one `&&` said only "stays as it is". Now each step says what
//! failed; a default branch checked out elsewhere is left for `origin/<default>`, detached; a
//! word that is not the branch's name is said and asked again; and the other local branches
//! GitHub deleted, which no sync asked about, are asked about once.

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

    /// This checkout's own top directory.
    fn top(&self) -> Option<String> {
        self.text(&["rev-parse", "--show-toplevel"])
    }

    fn text(&self, args: &[&str]) -> Option<String> {
        self.git(args).ok().map(|output| output.text().trim().to_owned())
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

/// See the module. Public for its test, as [`crate::archive_gone`].
#[doc(hidden)]
pub fn gone_branches(
    system: &dyn System,
    code_dir: &Path,
    results: &[devbox_sync::RepoResult],
    terminal: &dyn Terminal,
    out: &mut dyn Write,
) {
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
        let current = devbox_sync::gone_branch(result);
        if let Some(branch) = current {
            ask_about(&repo, branch, true, terminal, out);
        }
        others(&repo, current, terminal, out);
    }
}

/// One branch GitHub deleted, with `ahead` commits only here: pushed back, kept in a bundle,
/// deleted once its name is typed, or left. `checked_out` when the checkout is on it, which then
/// leaves it for the default branch.
#[allow(clippy::too_many_lines)] // one question and its four answers
fn ask_about(
    repo: &Repo<'_>,
    branch: &str,
    checked_out: bool,
    terminal: &dyn Terminal,
    out: &mut dyn Write,
) {
    let (name, default, dir_text) = (&repo.name, &repo.default, &repo.dir_text);
    let ahead = repo.only_here(branch);
    let stamp = crate::unix_now(repo.system);
    let bundle = repo.archive.join(format!("{name}-{branch}-{stamp}.bundle"));
    let bundle_text = bundle.display().to_string();
    let (then, now) = if checked_out {
        // Where the checkout goes, as `leave_for_default` will take it: the default branch, or
        // its upstream detached when another worktree has the default branch.
        let elsewhere = repo
            .text(&["for-each-ref", "--format=%(worktreepath)", &format!("refs/heads/{default}")])
            .filter(|path| !path.is_empty() && Some(path.as_str()) != repo.top().as_deref());
        let goes = elsewhere.map_or_else(
            || format!(" and {name} switches to {default}"),
            |path| format!(" and {name} goes to origin/{default}, detached ({default} is checked out in {path})"),
        );
        (goes, format!("{dir_text} is on {branch}, with"))
    } else {
        (String::new(), format!("{branch} of {dir_text} has"))
    };
    let question = Question::yes_no(
        format!("{name}: the branch {branch} is gone from GitHub"),
        format!("What becomes of {branch}?"),
        "it stays as it is, and the next sync asks again.",
    )
    .now(format!("{now} {} that {default} and GitHub do not have.", commits(ahead)))
    .yes(format!(
        "1: {branch} goes back to GitHub, and you are asked whether to open a pull request for it. 2: its commits are kept in {bundle_text}{}. 3: {branch} is deleted here, once you type its name{then}.",
        if checked_out { then.clone() } else { format!(", and {branch} is deleted here") }
    ))
    .undo(format!(
        "1: `git -C {dir_text} push origin --delete {branch}`. 2: `git -C {dir_text} fetch {bundle_text} {branch}:{branch}` brings it back. 3: none: its commits are gone."
    ));
    let options = ["Push it back", "Bundle it", "Delete it", "Leave it"];
    let before = format!("{branch}, {} only here", commits(ahead));
    let change = |why: &str, after: &str, undo: &str| {
        Change::new(Place::Devbox, format!("~/code/{name}: the branch {branch}"), why)
            .before(before.clone())
            .after(after)
            .undo(undo)
    };
    // Leaves the branch for the default branch when the checkout is on it: what it is on then.
    let leave = |out: &mut dyn Write| -> Option<String> {
        if !checked_out {
            return Some(String::new());
        }
        match repo.leave_for_default() {
            Ok(on) => Some(format!("; {name} on {on}")),
            Err(why) => {
                let _ = writeln!(out, "  ✗ {why}: {branch} of {name} stays as it is");
                None
            }
        }
    };
    match talk::ask_choice(terminal, &question, &options, 3) {
        Some(0) => {
            if let Err(why) = repo.git(&["push", "--quiet", "--set-upstream", "origin", branch]) {
                let _ =
                    writeln!(out, "  ✗ can't push {branch} of {name}: {why}; it stays as it is");
                return;
            }
            talk::changed(
                terminal,
                change(
                    "GitHub had deleted it, and you chose to push it back",
                    &format!("{branch} on GitHub again"),
                    &format!("`git -C {dir_text} push origin --delete {branch}`"),
                ),
            );
            let _ = writeln!(out, "  ✓ pushed {branch} of {name} back to GitHub");
            pull_request(repo, branch, terminal, out);
        }
        Some(1) => {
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
            let Some(on) = leave(out) else { return };
            if !checked_out && let Err(why) = repo.git(&["branch", "--quiet", "-D", branch]) {
                let _ = writeln!(
                    out,
                    "  ✗ kept {branch} of {name} in {bundle_text}, but can't delete it: {why}"
                );
                return;
            }
            let after = if checked_out {
                format!("in {bundle_text}{on}")
            } else {
                format!("in {bundle_text}; deleted here")
            };
            talk::changed(
                terminal,
                change(
                    "GitHub had deleted it, and you chose to keep it in a bundle",
                    &after,
                    &format!("`git -C {dir_text} fetch {bundle_text} {branch}:{branch}`"),
                ),
            );
            let _ = writeln!(
                out,
                "  ✓ kept {branch} of {name} in {bundle_text}{}",
                on.replace(&format!("; {name} on "), &format!(", and {name} is on "))
            );
        }
        Some(2) => {
            let sure = Question::text(
                format!("Delete {branch}"),
                format!("Type {branch} to delete it"),
                "nothing is deleted.",
            )
            .now(format!(
                "{branch} holds {} that {} nowhere else.",
                commits(ahead),
                if ahead == 1 { "is" } else { "are" }
            ))
            .yes(format!("{branch} typed: it is deleted{then}."))
            .undo("none: its commits are gone.");
            if !typed(terminal, &sure, branch, out) {
                let _ = writeln!(out, "  {branch} of {name} stays as it is");
                return;
            }
            let Some(on) = leave(out) else { return };
            if let Err(why) = repo.git(&["branch", "--quiet", "-D", branch]) {
                let _ = writeln!(out, "  ✗ can't delete {branch} of {name}: {why}; it stays{on}");
                return;
            }
            talk::changed(
                terminal,
                change(
                    "GitHub had deleted it, and you chose to delete it and typed its name",
                    &format!("gone{on}"),
                    "none: its commits are gone",
                ),
            );
            let _ = writeln!(
                out,
                "  ✓ deleted {branch} of {name}{}",
                on.replace(&format!("; {name} on "), &format!(", and {name} is on "))
            );
        }
        _ => {}
    }
}

/// After a branch was pushed back: a pull request for it, if wanted.
fn pull_request(repo: &Repo<'_>, branch: &str, terminal: &dyn Terminal, out: &mut dyn Write) {
    let default = &repo.default;
    let pr = Question::yes_no(
        format!("A pull request for {branch}"),
        format!("Open a pull request for {branch}?"),
        "the branch is on GitHub without one.",
    )
    .now(format!("{branch} is on GitHub, with no pull request."))
    .yes(format!("one opens from {branch} into {default}, titled from its commits."))
    .undo("closing it on GitHub, or `gh pr close` with its number.");
    if talk::ask_yes_no(terminal, &pr, false) != Some(true) {
        return;
    }
    let mut open = Run::new("gh", ["pr", "create", "--fill", "--head", branch, "--base", default]);
    open.cwd = Some(repo.dir.clone());
    match repo.system.run(&open).ok().filter(Output::success) {
        Some(output) => {
            let url = output.text().lines().last().unwrap_or_default().trim().to_owned();
            let _ = writeln!(out, "  ✓ opened {url}");
        }
        None => {
            let _ = writeln!(out, "  ✗ could not open a pull request for {branch}");
        }
    }
}

/// The other local branches GitHub deleted, which no checkout is on: asked about once. Those
/// whose commits are all on the default branch are deleted; each of the others is asked about
/// as the checkout's own. One that fails never stops the rest, and each is said.
fn others(repo: &Repo<'_>, current: Option<&str>, terminal: &dyn Terminal, out: &mut dyn Write) {
    let Some(listed) = repo.text(&[
        "for-each-ref",
        "--format=%(refname:short)\t%(upstream:track)\t%(worktreepath)\t%(objectname)",
        "refs/heads",
    ]) else {
        return;
    };
    let gone: Vec<(String, String)> = listed
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let (branch, track, worktree, sha) =
                (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            (track == "[gone]" && worktree.is_empty() && Some(branch) != current)
                .then(|| (branch.to_owned(), sha.to_owned()))
        })
        .collect();
    if gone.is_empty() {
        return;
    }
    let (name, default, dir_text) = (&repo.name, &repo.default, &repo.dir_text);
    let (merged, own): (Vec<_>, Vec<_>) =
        gone.iter().partition(|(branch, _)| repo.only_here(branch) == 0);
    let listed: Vec<String> = gone
        .iter()
        .map(|(branch, _)| match repo.only_here(branch) {
            0 => format!("{branch} (all on {default})"),
            n => format!("{branch} ({} only here)", commits(n)),
        })
        .collect();
    let n = gone.len();
    let question = Question::yes_no(
        format!(
            "{name}: {n} more branch{} gone from GitHub",
            if n == 1 { " is" } else { "es are" }
        ),
        "Clean them up?",
        "they stay as they are, and the next sync asks again.",
    )
    .now(format!("in {dir_text}: {}.", listed.join(", ")))
    .yes({
        let deleted = match merged.len() {
            0 => String::new(),
            1 => format!("the one whose commits are all on {default} is deleted"),
            n => format!("the {n} whose commits are all on {default} are deleted"),
        };
        let asked = match own.len() {
            0 => String::new(),
            1 => "the one with commits of its own is asked about".to_owned(),
            n => format!("each of the {n} with commits of their own is asked about, one by one"),
        };
        let both = [deleted, asked].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>();
        format!("{}.", both.join("; "))
    })
    .undo(if merged.is_empty() {
        "for what you then delete, what its question says.".to_owned()
    } else {
        let undos: Vec<String> = merged
            .iter()
            .map(|(branch, sha)| format!("`git -C {dir_text} branch {branch} {sha}`"))
            .collect();
        format!("{}, each also in `devbox log`.", undos.join(", "))
    });
    if talk::ask_yes_no(terminal, &question, false) != Some(true) {
        return;
    }
    let (mut deleted, mut failed) = (Vec::new(), Vec::new());
    for (branch, sha) in &merged {
        match repo.git(&["branch", "--quiet", "-D", branch]) {
            Ok(_) => {
                talk::changed(
                    terminal,
                    Change::new(
                        Place::Devbox,
                        format!("~/code/{name}: the branch {branch}"),
                        format!("GitHub had deleted it, its commits are all on {default}, and you chose to clean up"),
                    )
                    .before(format!("{branch}, at {}", &sha[..sha.len().min(12)]))
                    .after("gone")
                    .undo(format!("`git -C {dir_text} branch {branch} {sha}`")),
                );
                deleted.push(branch.as_str());
            }
            Err(why) => failed.push(format!("{branch} ({why})")),
        }
    }
    if !deleted.is_empty() {
        let _ = writeln!(out, "  ✓ deleted {} of {name}: on {default} already", deleted.join(", "));
    }
    if !failed.is_empty() {
        let _ = writeln!(out, "  ✗ could not delete {} of {name}", failed.join(", "));
    }
    for (branch, _) in &own {
        ask_about(repo, branch, false, terminal, out);
    }
}
