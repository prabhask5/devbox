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
/// change it says with its undo; the branch stays. Sync does it, and never says what to type.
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
        "the branch feature is merged and gone from GitHub: switched to main. `git -C {} switch feature` goes back while the branch is here: the cleanup after a sync of everything deletes it, and its `devbox undo` brings it back",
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

    // The user is in the middle of resolving a rebase by hand.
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
fn an_older_stash_of_the_user_is_left_in_place() {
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

/// The changes the cleanup kept for `devbox log`, without the run's own line.
fn cleaned(s: &Sandbox) -> Vec<devbox_core::talk::Change> {
    let file = s.options().state_dir.join(devbox_core::kept::FILE);
    devbox_core::kept::read(&s.system, &file)
        .into_iter()
        .map(|kept| kept.change)
        .filter(|change| change.what != "devbox's cleanup")
        .collect()
}

/// The number in a change's undo, `devbox undo <number>`.
fn number(change: &devbox_core::talk::Change) -> String {
    let undo = change.undo.as_deref().unwrap_or_default();
    let number = undo
        .trim_matches('`')
        .strip_prefix("devbox undo ")
        .unwrap_or_else(|| panic!("the undo of {} is not one devbox command: {undo}", change.what));
    assert!(number.bytes().all(|byte| byte.is_ascii_digit()), "{undo}");
    number.to_owned()
}

/// The VM is ephemeral, and cleaning it up is never the user's chore: branches GitHub deleted
/// are never asked about, and no undo is a raw `git -C …` or "none: its commits are gone". Four
/// branches GitHub deleted (merged, squash-merged, with commits that are nowhere else, and
/// checked out) are all gone after one `devbox sync` with nobody there to ask, each a change
/// whose undo is `devbox undo <number>`, and each comes back with it, at the commit it had.
#[test]
#[allow(clippy::too_many_lines)] // one repository, from the four branches to each one's undo
fn four_branches_github_deleted_go_at_one_sync_with_no_question_and_each_comes_back_with_undo() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    // Merged by its commit: main on GitHub is fast-forwarded to it.
    gone_with_work(&s, &dir, "merged");
    let seed = s.seed("app");
    s.git(&seed, &["pull", "--quiet", "origin", "main"]);
    s.git(&seed, &["fetch", "--quiet", &dir.to_string_lossy(), "merged"]);
    s.git(&seed, &["merge", "--quiet", "--ff-only", "FETCH_HEAD"]);
    s.git(&seed, &["push", "--quiet", "origin", "main"]);
    // Squash-merged: one new commit on main with its changes.
    gone_with_work(&s, &dir, "squashed");
    s.push_upstream("app", "main", "squashed.txt", "only here\n");
    // Work that is nowhere else: its pushed commit, and one never pushed.
    gone_with_work(&s, &dir, "unpushed");
    s.git(&dir, &["switch", "--quiet", "unpushed"]);
    s.write(&dir, "more.txt", "never pushed\n");
    s.git(&dir, &["add", "more.txt"]);
    s.git(&dir, &["commit", "--quiet", "-m", "more"]);
    // The one the checkout is on.
    gone_with_work(&s, &dir, "current");
    s.git(&dir, &["switch", "--quiet", "current"]);
    let branches = ["merged", "squashed", "unpushed", "current"];
    let tips: Vec<String> =
        branches.iter().map(|branch| s.git(&dir, &["rev-parse", branch])).collect();

    let (code, out, err) = s.devbox(&["sync"]);
    assert_eq!((code, err.as_str()), (std::process::ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.ends_with("cleaned up: 4 branches GitHub had deleted; `devbox log clean` lists them\n"),
        "{out}"
    );
    assert_eq!(s.git(&dir, &["branch", "--format=%(refname:short)"]), "main");
    assert_eq!(s.git(&dir, &["status", "--porcelain"]), "");
    assert_eq!(s.git(&dir, &["rev-parse", "HEAD"]), s.git(&dir, &["rev-parse", "origin/main"]));
    // What is on main already needs no bundle; what is not is in one first.
    let mut bundles: Vec<String> = std::fs::read_dir(s.home().join("archive"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    bundles.sort();
    assert_eq!(
        bundles,
        [
            "app-current-1790000000.bundle",
            "app-squashed-1790000000.bundle",
            "app-unpushed-1790000000.bundle"
        ]
    );

    let changes = cleaned(&s);
    assert_eq!(changes.len(), 4, "{changes:#?}");
    for change in &changes {
        assert!(
            change.why.starts_with("devbox's cleanup: GitHub had deleted it"),
            "{}",
            change.why
        );
    }
    let of = |branch: &str| {
        changes
            .iter()
            .find(|change| change.what == format!("~/code/app: the branch {branch}"))
            .unwrap_or_else(|| panic!("no change for {branch}: {changes:#?}"))
    };
    assert_eq!(of("merged").after.as_deref(), Some("deleted here"));
    // Only a branch whose commits are on main is said to be there already; one that went into a
    // bundle says so, however its work got to main.
    assert!(of("merged").why.ends_with("and its work is on main already"), "{}", of("merged").why);
    assert!(
        of("squashed").why.ends_with(" not on main, kept in the bundle"),
        "{}",
        of("squashed").why
    );
    assert!(
        of("unpushed").before.as_deref().unwrap().ends_with(", 2 commits only here"),
        "{:?}",
        of("unpushed").before
    );
    assert!(
        of("current").after.as_deref().unwrap().ends_with("; ~/code/app on main"),
        "{:?}",
        of("current").after
    );
    let (_, log, _) = s.devbox(&["log", "clean"]);
    for change in &changes {
        assert!(log.contains(&format!("undo: `devbox undo {}`", number(change))), "{log}");
    }
    let (_, status, _) = s.devbox(&["undo"]);
    assert!(status.contains("~/code/app: the branch squashed"), "{status}");

    // Each comes back with its one command, at the commit it had; the checkout's own with the
    // checkout on it again.
    for (branch, tip) in branches.iter().zip(&tips) {
        let (code, out, err) = s.devbox(&["undo", &number(of(branch))]);
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{branch}: {out}{err}");
        assert_eq!(&s.git(&dir, &["rev-parse", branch]), tip, "{branch}: {out}");
    }
    assert_eq!(s.git(&dir, &["branch", "--show-current"]), "current");
    // Brought back, a branch is the user's: the next sync leaves all four.
    let (_, out, _) = s.devbox(&["sync"]);
    assert!(!out.contains("cleaned up"), "{out}");
    for branch in branches {
        assert_eq!(
            s.git(&dir, &["branch", "--list", branch]).trim_start_matches(['*', ' ']),
            branch
        );
    }
    // A second undo says it is done, and a number that was never given says so.
    let (code, out, _) = s.devbox(&["undo", &number(of("merged"))]);
    assert_eq!(code, std::process::ExitCode::SUCCESS);
    assert!(out.contains("was brought back") && out.contains("already"), "{out}");
    let (code, _, err) = s.devbox(&["undo", "99"]);
    assert_ne!(code, std::process::ExitCode::SUCCESS);
    assert!(err.starts_with("devbox undo: the cleanup wrote nothing down under 99"), "{err}");

    // Nothing in the VM's cleanup asks: neither module has a question in it.
    for source in ["crates/devbox-cli/src/gone.rs", "crates/devbox-cli/src/cleanup.rs"] {
        let text = devbox_tests::read(source);
        for asking in ["Question::", "Choice::", "ask_line", "ask_yes_no", "ask_choice"] {
            assert!(!text.contains(asking), "{source} asks ({asking})");
        }
    }
}

/// A checked-out branch GitHub deleted that has uncommitted changes is kept whole: the
/// changes go into a stash with devbox's ref on it, as a sync's backup does, the checkout goes
/// to main, and `devbox undo` puts the checkout back on the branch with the changes as they were.
#[test]
fn a_checked_out_gone_branch_with_uncommitted_changes_is_stashed_and_comes_back_whole() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    gone_with_work(&s, &dir, "wip");
    s.git(&dir, &["switch", "--quiet", "wip"]);
    s.write(&dir, "staged.txt", "staged\n");
    s.git(&dir, &["add", "staged.txt"]);
    s.write(&dir, "README.md", "# app\nedited, not staged\n");
    s.write(&dir, "untracked.txt", "untracked\n");
    let status = s.git(&dir, &["status", "--porcelain", "--untracked-files=all"]);
    let before = s.snapshot(&dir);

    let (_, out, err) = s.devbox(&["sync"]);
    assert!(out.contains("cleaned up: 1 branch GitHub had deleted"), "{out}{err}");
    assert_eq!(s.git(&dir, &["branch", "--show-current"]), "main");
    assert_eq!(s.git(&dir, &["status", "--porcelain"]), "", "main is clean");
    let changes = cleaned(&s);
    let after = changes[0].after.as_deref().unwrap();
    assert!(
        after.ends_with("; ~/code/app on main; the uncommitted changes in a stash (refs/devbox-sync/backup-1790000000)"),
        "{after}"
    );
    assert_eq!(s.git(&dir, &["show", "refs/devbox-sync/backup-1790000000:staged.txt"]), "staged");

    let (code, out, err) = s.devbox(&["undo", &number(&changes[0])]);
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{out}{err}");
    assert!(out.contains("is on it again, with the uncommitted changes it had"), "{out}");
    assert_eq!(s.git(&dir, &["branch", "--show-current"]), "wip");
    assert_eq!(s.git(&dir, &["status", "--porcelain", "--untracked-files=all"]), status);
    let now = s.snapshot(&dir);
    assert_eq!((now.head, now.files, now.untracked), (before.head, before.files, before.untracked));
}

/// A checked-out branch GitHub deleted, with work of its own, stays while a program works in the
/// checkout (an agent mid-turn would commit onto main), is said, and goes at the sync after
/// that stops.
#[test]
fn a_checked_out_gone_branch_stays_while_a_program_works_in_the_checkout() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    gone_with_work(&s, &dir, "busy");
    s.git(&dir, &["switch", "--quiet", "busy"]);
    let process = s.root().join("rootfs/proc/4242");
    std::fs::create_dir_all(&process).unwrap();
    std::os::unix::fs::symlink(dir.join("src"), process.join("cwd")).unwrap();

    let (_, out, _) = s.devbox(&["sync"]);
    assert!(
        out.contains("busy of ~/code/app is gone from GitHub and stays for now: it is checked out, and a program works there; it goes at a sync after that stops"),
        "{out}"
    );
    assert_eq!(s.git(&dir, &["branch", "--show-current"]), "busy");
    assert_eq!(cleaned(&s).len(), 0, "{:?}", cleaned(&s));

    std::fs::remove_file(process.join("cwd")).unwrap();
    let (_, out, _) = s.devbox(&["sync"]);
    assert!(out.contains("cleaned up: 1 branch GitHub had deleted"), "{out}");
    assert_eq!(s.git(&dir, &["branch", "--show-current"]), "main");
}

/// A branch whose pull request GitHub merged at this very commit is merged,
/// whatever its commits say; one whose pull request was merged at an earlier commit has work of
/// its own. Either way it goes, its commits in a bundle first, and the change says which it was.
#[test]
fn a_branch_whose_pull_request_was_merged_is_merged() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    gone_with_work(&s, &dir, "reviewed");
    gone_with_work(&s, &dir, "amended");
    // main changed the same files since, so no merge of either branch is a no-op.
    s.push_upstream("app", "main", "reviewed.txt", "changed in review\n");
    s.push_upstream("app", "main", "amended.txt", "changed in review\n");
    let tip = s.git(&dir, &["rev-parse", "reviewed"]).trim().to_owned();
    let gh = s.home().parent().unwrap().join("bin/gh");
    std::fs::write(&gh, format!("#!/bin/sh\necho {tip}\n")).unwrap();

    let (_, out, _) = s.devbox(&["sync"]);
    assert!(out.contains("cleaned up: 2 branches GitHub had deleted"), "{out}");
    let changes = cleaned(&s);
    let why = |branch: &str| {
        changes
            .iter()
            .find(|change| change.what.ends_with(&format!("the branch {branch}")))
            .map(|change| change.why.clone())
            .unwrap()
    };
    assert!(
        why("reviewed").ends_with("commit not on main, kept in the bundle")
            || why("reviewed").ends_with("commits not on main, kept in the bundle"),
        "{}",
        why("reviewed")
    );
    assert_eq!(
        why("amended"),
        "devbox's cleanup: GitHub had deleted it; 1 commit not on main, kept in the bundle"
    );
}

/// The checkout's own branch, gone from GitHub, is left for
/// the default branch, or for `origin/main`, detached, when `main` is checked out in another
/// worktree, which git refuses to check out twice.
#[test]
fn the_checked_out_gone_branch_is_left_for_the_default_even_when_a_worktree_has_it() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "feature", "feature.txt", "x\n");
    s.git(&dir, &["fetch", "--quiet"]);
    s.git(&dir, &["checkout", "--quiet", "feature"]);
    let other = s.home().join("app-main");
    s.git(&dir, &["worktree", "add", "--quiet", &other.display().to_string(), "main"]);
    s.git(&s.remote("app"), &["branch", "-D", "feature"]);

    let (_, out, _) = s.devbox(&["sync"]);
    assert!(out.contains("cleaned up: 1 branch GitHub had deleted"), "{out}");
    let changes = cleaned(&s);
    let after = changes[0].after.as_deref().unwrap();
    assert!(
        after.contains("; ~/code/app on origin/main, detached: main is checked out in "),
        "{after}"
    );
    assert_eq!(s.git(&dir, &["branch", "--list", "feature"]).trim(), "");
    assert_eq!(s.git(&dir, &["rev-parse", "HEAD"]), s.git(&dir, &["rev-parse", "origin/main"]));
    assert_eq!(s.git(&other, &["branch", "--show-current"]).trim(), "main");
}
