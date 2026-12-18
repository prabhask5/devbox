//! `devbox sync` on one repository at a time, with real git: every state a checkout can be in
//! when its upstream has moved, and what must be true afterwards — updated with everything
//! local kept, or exactly as it was.

use devbox_sync::SyncStatus;
use devbox_tests::sandbox::Sandbox;

const CHANGED_LINE_TWO: &str = "one\nTWO upstream\nthree\nfour\nfive\n";

#[test]
fn a_clean_checkout_behind_its_upstream_is_fast_forwarded() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    for n in 1..=3 {
        s.push_upstream("app", "main", &format!("new-{n}.txt"), "new\n");
    }
    let result = s.sync_one("app");
    assert_eq!((result.status, result.detail.as_str()), (SyncStatus::Updated, "pulled 3 commits"));
    assert_eq!(s.git(&dir, &["rev-parse", "HEAD"]), s.git(&dir, &["rev-parse", "origin/main"]));
    assert!(dir.join("new-3.txt").exists());
    assert_eq!(s.git(&dir, &["status", "--porcelain"]), "");
    assert_eq!(s.git(&dir, &["for-each-ref", "refs/devbox-sync"]), "", "nothing was stashed");
}

#[test]
fn staged_unstaged_and_untracked_changes_survive_an_update() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");

    s.write(&dir, "staged.txt", "staged\n");
    s.git(&dir, &["add", "staged.txt"]);
    s.write(&dir, "README.md", "# app\nedited, not staged\n");
    s.write(&dir, "notes/untracked.txt", "untracked\n");
    s.write(&dir, ".gitignore", "*.log\n");
    s.write(&dir, "debug.log", "ignored\n");
    let before = s.snapshot(&dir);

    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Updated, "pulled 1 commit, kept your uncommitted changes")
    );
    assert_eq!(s.git(&dir, &["rev-parse", "HEAD"]), s.git(&dir, &["rev-parse", "origin/main"]));
    // What was staged is staged, what was not is not, what was untracked is untracked.
    assert_eq!(
        s.git(&dir, &["status", "--porcelain", "--untracked-files=all"]),
        " M README.md\nA  staged.txt\n?? .gitignore\n?? notes/untracked.txt"
    );
    let after = s.snapshot(&dir);
    for (path, content) in &before.files {
        assert_eq!(after.files.get(path), Some(content), "{path}");
    }
    assert!(after.files.contains_key("new.txt"));
    assert_eq!(after.stashes, "", "the stash was used up");
    // The safety ref still points at the stash commit that carried the changes.
    let backup = s.git(&dir, &["for-each-ref", "--format=%(refname)", "refs/devbox-sync"]);
    assert_eq!(backup, "refs/devbox-sync/backup-1790000000");
    assert_eq!(s.git(&dir, &["show", &format!("{backup}:staged.txt")]), "staged");
}

#[test]
fn uncommitted_changes_that_conflict_leave_the_checkout_exactly_as_it_was() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "src/lib.rs", CHANGED_LINE_TWO);
    s.push_upstream("app", "main", "other.txt", "x\n");

    s.write(&dir, "src/lib.rs", "one\nTWO mine\nthree\nfour\nfive\n");
    s.write(&dir, "staged.txt", "staged\n");
    s.git(&dir, &["add", "staged.txt"]);
    s.write(&dir, "untracked.txt", "untracked\n");
    s.write(&dir, ".git/info/exclude", "*.log\n");
    s.write(&dir, "debug.log", "ignored\n");
    let before = s.snapshot(&dir);

    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (
            SyncStatus::Conflict,
            "your uncommitted changes conflict with 2 new upstream commits; left exactly as it was"
        )
    );
    assert_eq!(s.snapshot(&dir), before);
}

#[test]
fn an_untracked_file_upstream_now_has_too_leaves_the_checkout_exactly_as_it_was() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "plan.md", "theirs\n");
    s.write(&dir, "plan.md", "mine\n");
    let before = s.snapshot(&dir);
    assert_eq!(s.sync_one("app").status, SyncStatus::Conflict);
    assert_eq!(s.snapshot(&dir), before);
}

#[test]
fn unpushed_commits_that_conflict_leave_the_checkout_exactly_as_it_was() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "src/lib.rs", CHANGED_LINE_TWO);
    s.push_upstream("app", "main", "a.txt", "a\n");
    s.push_upstream("app", "main", "b.txt", "b\n");

    s.write(&dir, "src/lib.rs", "one\nTWO mine\nthree\nfour\nfive\n");
    s.git(&dir, &["commit", "--quiet", "-am", "mine 1"]);
    s.write(&dir, "mine.txt", "mine\n");
    s.git(&dir, &["add", "."]);
    s.git(&dir, &["commit", "--quiet", "-m", "mine 2"]);
    // And changes on top that are not committed at all.
    s.write(&dir, "README.md", "# app\nedited\n");
    s.write(&dir, "untracked.txt", "untracked\n");
    let before = s.snapshot(&dir);

    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (
            SyncStatus::Conflict,
            "your 2 unpushed commits conflict with 3 upstream commits; left exactly as it was"
        )
    );
    assert_eq!(s.snapshot(&dir), before);
    assert!(!dir.join(".git/rebase-merge").exists(), "no rebase is left in progress");
}

#[test]
fn unpushed_commits_that_do_not_conflict_are_rebased() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "theirs.txt", "theirs\n");
    s.push_upstream("app", "main", "theirs-2.txt", "theirs\n");
    s.write(&dir, "mine.txt", "mine\n");
    s.git(&dir, &["add", "."]);
    s.git(&dir, &["commit", "--quiet", "-m", "mine"]);
    s.write(&dir, "README.md", "# app\nedited\n");

    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Updated, "pulled 2 commits, rebased 1 local, kept your uncommitted changes")
    );
    assert_eq!(
        s.git(&dir, &["log", "--format=%s", "-3"]),
        "mine\nupstream: theirs-2.txt\nupstream: theirs.txt"
    );
    assert_eq!(s.git(&dir, &["rev-list", "--count", "origin/main..HEAD"]), "1");
    assert_eq!(s.git(&dir, &["status", "--porcelain"]), " M README.md");

    // Nothing new upstream: the local commit is still there and said to be unpushed.
    let again = s.sync_one("app");
    assert_eq!(
        (again.status, again.detail.as_str()),
        (SyncStatus::Current, "up to date; 1 local commit not pushed")
    );
}

#[test]
fn an_up_to_date_checkout_is_left_alone_even_when_dirty() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.write(&dir, "README.md", "# app\nedited\n");
    s.write(&dir, "untracked.txt", "untracked\n");
    let before = s.snapshot(&dir);
    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Current, "up to date on main")
    );
    assert_eq!(s.snapshot(&dir), before);
    assert_eq!(s.git(&dir, &["for-each-ref", "refs/devbox-sync"]), "");
}

#[test]
fn a_detached_head_is_skipped() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");
    s.git(&dir, &["checkout", "--quiet", "--detach"]);
    let before = s.snapshot(&dir);
    let result = s.sync_one("app");
    assert_eq!((result.status, result.detail.as_str()), (SyncStatus::Skipped, "detached HEAD"));
    assert_eq!(s.snapshot(&dir), before);
}

#[test]
fn a_branch_without_an_upstream_is_skipped() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");
    s.git(&dir, &["checkout", "--quiet", "-b", "experiment"]);
    let before = s.snapshot(&dir);
    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        // main, which is not checked out, was moved forward on the way.
        (SyncStatus::Skipped, "branch experiment has no upstream")
    );
    assert_eq!(s.snapshot(&dir), before);
    assert_eq!(s.git(&dir, &["rev-parse", "main"]), s.git(&dir, &["rev-parse", "origin/main"]));
}

#[test]
fn a_branch_whose_upstream_was_deleted_is_skipped() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "feature", "feature.txt", "x\n");
    s.git(&dir, &["fetch", "--quiet"]);
    s.git(&dir, &["checkout", "--quiet", "feature"]);
    s.git(&s.remote("app"), &["branch", "-D", "feature"]);
    let before = s.snapshot(&dir);
    let result = s.sync_one("app");
    // Its work is in no other branch: it stays, with its commits.
    let said = "the branch feature is gone from GitHub and its work is not in the default branch: left on it, with its commits";
    assert_eq!((result.status, result.detail), (SyncStatus::Skipped, said.to_owned()));
    assert_eq!(s.snapshot(&dir), before);
}

/// A checkout whose branch was merged and deleted on GitHub goes back to the default branch, as a
/// change it says with its undo; the branch stays. On a real VM sync said for days what to type.
#[test]
fn a_branch_merged_and_deleted_on_github_goes_back_to_the_default_branch() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.git(&dir, &["checkout", "--quiet", "-b", "feature"]);
    s.write(&dir, "feature.txt", "x\n");
    s.git(&dir, &["add", "feature.txt"]);
    s.git(&dir, &["commit", "--quiet", "-m", "feature"]);
    s.git(&dir, &["push", "--quiet", "-u", "origin", "feature"]);
    // Merged on GitHub (a merge that keeps the commit), and the branch deleted.
    let remote = s.remote("app");
    s.git(&remote, &["update-ref", "refs/heads/main", "refs/heads/feature"]);
    s.git(&remote, &["branch", "-D", "feature"]);
    s.program("gh", "exit 1");
    let result = s.sync_one("app");
    let said = format!(
        "the branch feature is merged and gone from GitHub: switched to main. `git -C {} switch feature` goes back; the branch stays",
        dir.display()
    );
    assert_eq!((result.status, result.detail), (SyncStatus::Updated, said));
    assert_eq!(s.git(&dir, &["branch", "--show-current"]), "main");
    assert_eq!(s.git(&dir, &["branch", "--list", "feature"]), "  feature");
}

#[test]
fn a_repository_without_commits_is_skipped() {
    let s = Sandbox::new();
    let dir = s.repo("fresh");
    s.git(&s.code(), &["init", "--quiet", "fresh"]);
    s.write(&dir, "draft.txt", "draft\n");
    let result = s.sync_one("fresh");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Skipped, "branch main has no commits yet")
    );
    assert_eq!(std::fs::read_to_string(dir.join("draft.txt")).unwrap(), "draft\n");
}

#[test]
fn a_rebase_or_merge_in_progress_is_skipped() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "src/lib.rs", CHANGED_LINE_TWO);
    s.write(&dir, "src/lib.rs", "one\nTWO mine\nthree\nfour\nfive\n");
    s.git(&dir, &["commit", "--quiet", "-am", "mine"]);
    s.git(&dir, &["fetch", "--quiet"]);

    // The owner is in the middle of resolving a rebase by hand.
    assert!(!s.try_git(&dir, &["rebase", "origin/main"]).0);
    let before = s.snapshot(&dir);
    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Skipped, "a merge or rebase is in progress — finish it first")
    );
    assert_eq!(s.snapshot(&dir), before);
    assert!(dir.join(".git/rebase-merge").exists() || dir.join(".git/rebase-apply").exists());

    s.git(&dir, &["rebase", "--abort"]);
    assert!(!s.try_git(&dir, &["merge", "origin/main"]).0);
    let before = s.snapshot(&dir);
    assert_eq!(s.sync_one("app").status, SyncStatus::Skipped);
    assert_eq!(s.snapshot(&dir), before);
}

#[test]
fn a_repository_deleted_on_github_is_skipped_and_kept() {
    let s = Sandbox::new();
    let dir = s.repository("old");
    s.write(&dir, "README.md", "# old\nedited\n");
    // what GitHub answers for a repository that is gone, through a remote helper
    s.program("git-remote-gone", "echo 'ERROR: Repository not found.' >&2\nexit 128");
    s.git(&dir, &["remote", "set-url", "origin", "gone::github.com/me/old"]);
    let before = s.snapshot(&dir);

    let result = s.sync_one("old");
    assert_eq!(result.status, SyncStatus::Skipped, "{}", result.detail);
    assert!(result.detail.starts_with("not on GitHub any more"), "{}", result.detail);
    assert_eq!(s.snapshot(&dir), before);
}

#[test]
fn a_failed_fetch_is_an_error_and_nothing_is_touched() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");
    s.write(&dir, "README.md", "# app\nedited\n");
    s.git(&dir, &["remote", "set-url", "origin", &s.remote("nowhere").to_string_lossy()]);
    let before = s.snapshot(&dir);

    let result = s.sync_one("app");
    assert_eq!(result.status, SyncStatus::Error);
    assert!(result.detail.starts_with("fetch failed: "), "{}", result.detail);
    assert!(result.detail.contains("nowhere.git"), "{}", result.detail);
    assert!(!result.detail.contains('\n') && result.detail.len() < 220, "{}", result.detail);
    assert_eq!(s.snapshot(&dir), before);
}

#[test]
fn other_branches_that_are_only_behind_are_fast_forwarded() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    for branch in ["behind", "diverged", "ahead"] {
        s.push_upstream("app", branch, &format!("{branch}.txt"), "1\n");
    }
    s.git(&dir, &["fetch", "--quiet"]);
    for branch in ["behind", "diverged", "ahead"] {
        s.git(&dir, &["branch", "--quiet", "--track", branch, &format!("origin/{branch}")]);
    }
    s.git(&dir, &["branch", "--quiet", "local-only"]);
    // "ahead" and "diverged" get a local commit each; "behind" and "diverged" get one upstream.
    for branch in ["ahead", "diverged"] {
        s.git(&dir, &["checkout", "--quiet", branch]);
        s.write(&dir, "local.txt", "local\n");
        s.git(&dir, &["add", "."]);
        s.git(&dir, &["commit", "--quiet", "-m", "local"]);
    }
    s.git(&dir, &["checkout", "--quiet", "main"]);
    for branch in ["behind", "diverged"] {
        s.push_upstream("app", branch, &format!("{branch}.txt"), "2\n");
    }
    let tips = |branches: &[&str]| -> Vec<String> {
        branches.iter().map(|b| s.git(&dir, &["rev-parse", b])).collect()
    };
    let untouched_before = tips(&["diverged", "ahead", "local-only"]);

    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Current, "up to date on main (+1 other branch fast-forwarded)")
    );
    assert_eq!(tips(&["behind"]), tips(&["origin/behind"]));
    assert_eq!(tips(&["diverged", "ahead", "local-only"]), untouched_before);
    assert_eq!(s.git(&dir, &["symbolic-ref", "--short", "HEAD"]), "main");
}

#[test]
fn a_branch_checked_out_in_another_worktree_is_not_moved_under_it() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "feature", "feature.txt", "1\n");
    s.git(&dir, &["fetch", "--quiet"]);
    let worktree = s.home().join("feature-worktree");
    s.git(&dir, &["worktree", "add", "--quiet", &worktree.to_string_lossy(), "feature"]);
    s.push_upstream("app", "feature", "feature.txt", "2\n");
    let before = s.snapshot(&worktree);
    assert_eq!(s.sync_one("app").detail, "up to date on main");
    assert_eq!(s.snapshot(&worktree), before);
}

#[test]
fn safety_refs_are_kept_for_thirty_days() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    let head = s.git(&dir, &["rev-parse", "HEAD"]);
    let day = 86_400;
    let now = 1_790_000_000_u64;
    for made in [now - 31 * day, now - 29 * day] {
        s.git(&dir, &["update-ref", &format!("refs/devbox-sync/backup-{made}"), &head]);
    }
    s.sync();
    assert_eq!(
        s.git(&dir, &["for-each-ref", "--format=%(refname)", "refs/devbox-sync"]),
        format!("refs/devbox-sync/backup-{}", now - 29 * day)
    );
}

#[test]
fn an_older_stash_of_the_owner_is_left_in_place() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.write(&dir, "README.md", "# app\nan old idea\n");
    s.git(&dir, &["stash", "push", "--quiet", "-m", "old idea"]);
    let old = s.git(&dir, &["stash", "list", "--format=%H"]);

    // Once with an update that works, once with one that conflicts.
    s.push_upstream("app", "main", "new.txt", "new\n");
    s.write(&dir, "wip.txt", "wip\n");
    assert_eq!(s.sync_one("app").status, SyncStatus::Updated);
    assert_eq!(s.git(&dir, &["stash", "list", "--format=%H"]), old);

    s.push_upstream("app", "main", "wip.txt", "theirs\n");
    assert_eq!(s.sync_one("app").status, SyncStatus::Conflict);
    assert_eq!(s.git(&dir, &["stash", "list", "--format=%H"]), old);
    assert_eq!(std::fs::read_to_string(dir.join("wip.txt")).unwrap(), "wip\n");
}

#[test]
fn every_repository_gets_a_result_and_one_failing_does_not_stop_the_others() {
    let s = Sandbox::new();
    for name in ["alpha", "beta", "gamma"] {
        let _ = s.repository(name);
        s.push_upstream(name, "main", "new.txt", "new\n");
    }
    s.git(&s.repo("beta"), &["remote", "set-url", "origin", "/nowhere/beta.git"]);
    // Things in the code directory that are not repositories are not the sync's business.
    std::fs::create_dir_all(s.code().join("scratch")).unwrap();
    std::fs::create_dir_all(s.code().join(".hidden/.git")).unwrap();
    s.write(&s.code(), "a-file", "x");

    let results = s.sync();
    let summary: Vec<(&str, SyncStatus)> =
        results.iter().map(|result| (result.name.as_str(), result.status)).collect();
    assert_eq!(
        summary,
        [
            ("alpha", SyncStatus::Updated),
            ("beta", SyncStatus::Error),
            ("gamma", SyncStatus::Updated)
        ]
    );
}

#[test]
fn a_staged_deletion_with_an_untracked_file_in_its_place_is_put_back_exactly() {
    // `git stash apply` refuses this stash ("already exists, no checkout"), on any commit.
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");
    std::fs::remove_file(dir.join("src/lib.rs")).unwrap();
    s.git(&dir, &["add", "--all", "--", "src/lib.rs"]);
    s.write(&dir, "src/lib.rs", "written again, not tracked\n");
    s.write(&dir, "README.md", "# app\nedited\n");
    s.write(&dir, "staged.txt", "staged\n");
    s.git(&dir, &["add", "staged.txt"]);
    let before = s.snapshot(&dir);
    assert!(before.index.contains("staged.txt") && !before.index.contains("src/lib.rs"));

    let result = s.sync_one("app");
    assert!(
        matches!(result.status, SyncStatus::Conflict | SyncStatus::Skipped),
        "{}: {}",
        result.status,
        result.detail
    );
    assert!(result.detail.ends_with("; left exactly as it was"), "{}", result.detail);
    assert_eq!(s.snapshot(&dir), before);
    assert_eq!(
        s.git(&dir, &["status", "--porcelain", "--untracked-files=all"]),
        " M README.md\nD  src/lib.rs\nA  staged.txt\n?? src/lib.rs"
    );
    assert!(!dir.join(".git/devbox-sync-index").exists());
}

#[test]
fn a_state_git_stash_cannot_record_is_not_touched() {
    // A file added to the index and deleted from the working tree again: a stash brings the
    // file back. Nothing would be lost, but the checkout would not be what it was.
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");
    s.write(&dir, "draft.txt", "draft\n");
    s.git(&dir, &["add", "draft.txt"]);
    std::fs::remove_file(dir.join("draft.txt")).unwrap();
    s.write(&dir, "README.md", "# app\nedited\n");
    s.write(&dir, "untracked.txt", "untracked\n");
    let before = s.snapshot(&dir);
    assert_eq!(
        s.git(&dir, &["status", "--porcelain"]),
        " M README.md\nAD draft.txt\n?? untracked.txt"
    );

    let result = s.sync_one("app");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (
            SyncStatus::Skipped,
            "your uncommitted changes are in a state git stash cannot carry over (a file added and then deleted, for one); left exactly as it was"
        )
    );
    assert_eq!(s.snapshot(&dir), before);
    assert_eq!(
        s.git(&dir, &["status", "--porcelain"]),
        " M README.md\nAD draft.txt\n?? untracked.txt"
    );
    assert!(!dir.join(".git/devbox-sync-index").exists());

    // Once the state is one a stash can carry, the next sync updates.
    s.git(&dir, &["rm", "--quiet", "--cached", "draft.txt"]);
    assert_eq!(s.sync_one("app").status, SyncStatus::Updated);
}

/// Answers `answers` in turn to what `gone_branches` asks about `results`: every question it
/// asked, what it printed, and the changes it made.
fn gone_asked(
    s: &Sandbox,
    results: &[devbox_sync::RepoResult],
    answers: &[&str],
) -> (Vec<String>, String, Vec<devbox_core::talk::Change>) {
    use devbox_core::talk::Terminal as _;
    let asked = std::cell::RefCell::new(Vec::new());
    let next = std::cell::Cell::new(0);
    let answer = |question: &str, _: bool| {
        asked.borrow_mut().push(question.to_owned());
        let n = next.get();
        next.set(n + 1);
        Some(answers.get(n).copied().unwrap_or_default().to_owned())
    };
    let mut out = Vec::new();
    let terminal = devbox_core::talk::Answers::new(&answer);
    devbox_cli::gone_branches(&s.system, &s.code(), results, &terminal, &mut out);
    let changes = terminal.changes().since(0);
    (asked.into_inner(), String::from_utf8(out).unwrap(), changes)
}

/// The words of `text`, whatever its wrapping (paths in it are the sandbox's, of any length).
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A branch of `app` with a commit of its own, pushed, then deleted from GitHub.
fn gone_with_work(s: &Sandbox, dir: &std::path::Path, branch: &str) {
    s.git(dir, &["switch", "--quiet", "-c", branch, "main"]);
    s.write(dir, &format!("{branch}.txt"), "only here\n");
    s.git(dir, &["add", &format!("{branch}.txt")]);
    s.git(dir, &["commit", "--quiet", "-m", branch]);
    s.git(dir, &["push", "--quiet", "--set-upstream", "origin", branch]);
    s.git(dir, &["switch", "--quiet", "main"]);
    s.git(&s.remote("app"), &["branch", "-D", branch]);
}

/// 5AJ of QA pass 5: a branch GitHub squash-merged has commits that are on no remote, but its
/// changes are all on main. It is deleted with the merged ones, with no question, its tip in
/// the undo.
#[test]
fn a_squash_merged_branch_is_cleaned_with_the_merged_ones_without_a_question() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    gone_with_work(&s, &dir, "squashed");
    // GitHub's squash: one new commit on main with the branch's changes.
    s.push_upstream("app", "main", "squashed.txt", "only here\n");
    let tip = s.git(&dir, &["rev-parse", "squashed"]);
    let result = s.sync_one("app");

    let (asked, out, changes) = gone_asked(&s, std::slice::from_ref(&result), &[]);
    assert_eq!(asked, Vec::<String>::new(), "no question");
    assert_eq!(out, "  ✓ deleted squashed of app: merged already, GitHub had deleted it\n");
    assert_eq!(s.git(&dir, &["branch", "--list", "squashed"]).trim(), "");
    let undo = format!("`git -C {} branch squashed {}`", dir.display(), tip.trim());
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].undo.as_deref(), Some(undo.as_str()));
    assert_eq!(changes[0].after.as_deref(), Some("gone"));
}

/// 5AJ: a branch whose pull request GitHub merged at this very commit is merged, whatever its
/// commits say; one whose pull request was merged at an earlier commit has work of its own.
#[test]
fn a_branch_whose_pull_request_was_merged_is_merged() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    gone_with_work(&s, &dir, "reviewed");
    // main changed the same file since, so no merge of the branch is a no-op.
    s.push_upstream("app", "main", "reviewed.txt", "changed in review\n");
    let tip = s.git(&dir, &["rev-parse", "reviewed"]).trim().to_owned();
    let gh = s.home().parent().unwrap().join("bin/gh");
    let result = s.sync_one("app");

    std::fs::write(&gh, "#!/bin/sh\necho 0123456789abcdef0123456789abcdef01234567\n").unwrap();
    let (asked, _, _) = gone_asked(&s, std::slice::from_ref(&result), &["leave"]);
    assert_eq!(asked.len(), 1, "merged at another commit: asked about");
    assert!(words(&asked[0]).contains("app: reviewed, 1 commit only here"), "{}", asked[0]);

    std::fs::write(&gh, format!("#!/bin/sh\necho {tip}\n")).unwrap();
    let (asked, out, _) = gone_asked(&s, std::slice::from_ref(&result), &[]);
    assert_eq!(asked, Vec::<String>::new());
    assert_eq!(out, "  ✓ deleted reviewed of app: merged already, GitHub had deleted it\n");
}

/// 5AJ: what is left with work nowhere else is one question for the whole list, and deleting
/// them all is one typed word, `delete`.
#[test]
fn ten_unmerged_branches_are_one_question_and_one_typed_word() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    let branches: Vec<String> = (0..10).map(|n| format!("work-{n}")).collect();
    for branch in &branches {
        gone_with_work(&s, &dir, branch);
    }
    let result = s.sync_one("app");

    let (asked, out, changes) = gone_asked(&s, std::slice::from_ref(&result), &["delete"]);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let question = words(&asked[0]);
    assert!(
        question.contains("10 branches gone from GitHub, with work that is nowhere else"),
        "{question}"
    );
    assert!(
        question.contains("1. [x] ~/code/app: work-0, 1 commit only here, last on"),
        "{question}"
    );
    assert!(question.contains("10. [x] ~/code/app: work-9, 1 commit only here"), "{question}");
    assert!(question.contains("If empty: each marked [x] is kept in a bundle in"), "{question}");
    assert_eq!(s.git(&dir, &["branch", "--list", "work-*"]).trim(), "");
    assert_eq!(changes.len(), 10);
    assert!(changes.iter().all(|c| c.undo.as_deref() == Some("none: its commits are gone")));
    assert_eq!(out.lines().count(), 10, "{out}");
}

/// 5AJ: the default keeps the work, in bundles in the archive; numbers leave some out, and
/// exactly those stay as they are.
#[test]
fn leaving_two_out_keeps_exactly_those() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    for n in 0..5 {
        gone_with_work(&s, &dir, &format!("work-{n}"));
    }
    let result = s.sync_one("app");

    let (asked, out, changes) = gone_asked(&s, std::slice::from_ref(&result), &["-2 -5", ""]);
    assert_eq!(asked.len(), 2, "the list is shown again after the marks");
    assert!(words(&asked[1]).contains("2. [ ] ~/code/app: work-1"), "{}", asked[1]);
    assert!(words(&asked[1]).starts_with("3 branches gone from GitHub"), "{}", asked[1]);
    assert_eq!(s.git(&dir, &["branch", "--list", "work-*"]), "  work-1\n  work-4");
    assert_eq!(changes.len(), 3);
    let bundles = std::fs::read_dir(s.home().join("archive")).unwrap().count();
    assert_eq!(bundles, 3, "{out}");
    for change in &changes {
        let undo = change.undo.as_deref().unwrap();
        assert!(undo.starts_with(&format!("`git -C {} fetch ", dir.display())), "{undo}");
    }
    // The undo brings the branch back from its bundle.
    let undo = changes[0].undo.as_deref().unwrap().trim_matches('`').to_owned();
    let words: Vec<&str> = undo.split_whitespace().collect();
    s.git(&dir, &words[3..]);
    assert_eq!(s.git(&dir, &["branch", "--list", "work-0"]).trim(), "work-0");
}

/// FF of QA pass 3 and 4Y of QA pass 4: the checkout's own branch, gone from GitHub with work
/// of its own, is in the same list; when it goes, the checkout leaves it for the default
/// branch, or for `origin/main`, detached, when `main` is checked out in another worktree.
#[test]
fn the_checked_out_gone_branch_is_in_the_list_and_left_for_the_default() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "feature", "feature.txt", "x\n");
    s.git(&dir, &["fetch", "--quiet"]);
    s.git(&dir, &["checkout", "--quiet", "feature"]);
    let other = s.home().join("app-main");
    s.git(&dir, &["worktree", "add", "--quiet", &other.display().to_string(), "main"]);
    s.git(&s.remote("app"), &["branch", "-D", "feature"]);
    let result = s.sync_one("app");
    assert_eq!(devbox_sync::gone_branch(&result), Some("feature"), "{}", result.detail);
    let before = s.snapshot(&dir);

    // leave: nothing changes. A word that is none of the answers is said, and asked again.
    let (asked, out, _) = gone_asked(&s, std::slice::from_ref(&result), &["feat", "leave"]);
    assert_eq!(asked.len(), 2);
    assert!(
        words(&asked[0]).contains("1. [x] ~/code/app: feature, 1 commit only here"),
        "{}",
        asked[0]
    );
    assert!(words(&asked[0]).contains("(checked out: ~/code/app goes to main)"), "{}", asked[0]);
    assert!(out.starts_with("  `feat` is none of Enter, push, delete, leave or numbers"), "{out}");
    assert_eq!(s.snapshot(&dir), before);

    let (_, out, _) = gone_asked(&s, std::slice::from_ref(&result), &["delete"]);
    assert!(
        words(&out).starts_with(
            "✓ deleted feature of app, and app is on origin/main, detached: main is checked out in"
        ),
        "{out}"
    );
    assert_eq!(s.git(&dir, &["branch", "--list", "feature"]).trim(), "");
    assert_eq!(s.git(&dir, &["rev-parse", "HEAD"]), s.git(&dir, &["rev-parse", "origin/main"]));
    assert_eq!(s.git(&other, &["branch", "--show-current"]).trim(), "main");
}

/// Pushed back: the branch is on GitHub again, with the undo that deletes it there.
#[test]
fn gone_branches_can_be_pushed_back_together() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    gone_with_work(&s, &dir, "one");
    gone_with_work(&s, &dir, "two");
    let result = s.sync_one("app");
    let (_, out, changes) = gone_asked(&s, std::slice::from_ref(&result), &["push"]);
    assert_eq!(out, "  ✓ pushed one of app back to GitHub\n  ✓ pushed two of app back to GitHub\n");
    assert_eq!(s.git(&s.remote("app"), &["branch", "--list", "one", "two"]), "  one\n  two");
    assert_eq!(
        changes[0].undo.as_deref(),
        Some(format!("`git -C {} push origin --delete one`", dir.display()).as_str())
    );
}
