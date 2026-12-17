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

/// FF of QA pass 3: a branch GitHub deleted with work that is nowhere else is asked about at a
/// terminal: pushed back, kept in a bundle, deleted once its name is typed, or left. Each choice
/// that changes something is a change with its undo.
#[test]
fn a_gone_branch_with_its_own_work_is_asked_about() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    s.push_upstream("app", "feature", "feature.txt", "x\n");
    s.git(&dir, &["fetch", "--quiet"]);
    s.git(&dir, &["checkout", "--quiet", "feature"]);
    s.git(&s.remote("app"), &["branch", "-D", "feature"]);
    let result = s.sync_one("app");
    assert_eq!(devbox_sync::gone_branch(&result), Some("feature"));
    let ask = |answers: &'static [&'static str]| {
        let asked = std::cell::RefCell::new(String::new());
        let next = std::cell::Cell::new(0);
        let answer = |question: &str, _: bool| {
            asked.borrow_mut().push_str(question);
            let n = next.get();
            next.set(n + 1);
            Some(answers.get(n).copied().unwrap_or_default().to_owned())
        };
        let mut out = Vec::new();
        devbox_cli::gone_branches(
            &s.system,
            &s.code(),
            std::slice::from_ref(&result),
            &devbox_core::talk::Answers::new(&answer),
            &mut out,
        );
        (asked.into_inner(), String::from_utf8(out).unwrap())
    };
    let before = s.snapshot(&dir);
    let (question, out) = ask(&[""]);
    assert!(question.contains("app: the branch feature is gone from GitHub\n"), "{question}");
    // The path before it is the sandbox's, of any length: the words are compared, not the wrapping.
    let words = question.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        words.contains("is on feature, with 1 commit that main and GitHub do not"),
        "{question}"
    );
    assert!(
        question.contains("  4. Leave it (Enter)\nWhat becomes of feature? [4] "),
        "{question}"
    );
    assert_eq!((out.as_str(), s.snapshot(&dir)), ("", before.clone()), "Enter leaves it");
    // A word that is not its name is said, and asked again (4Y of QA pass 4); Enter keeps it.
    let (_, out) = ask(&["3", "feat", ""]);
    assert_eq!(
        (out.as_str(), s.snapshot(&dir)),
        (
            "  you typed feat, not feature: nothing is deleted yet\n  feature of app stays as it is\n",
            before
        )
    );

    // Pushed back: the branch is on GitHub again; no pull request when it is not wanted.
    let (_, out) = ask(&["1", "n"]);
    assert_eq!(out, "  ✓ pushed feature of app back to GitHub\n");
    assert_eq!(s.git(&s.remote("app"), &["branch", "--list", "feature"]).trim(), "feature");

    // Kept in a bundle: the checkout is on main, and the bundle holds the branch.
    let (_, out) = ask(&["2"]);
    assert!(out.starts_with("  ✓ kept feature of app in "), "{out}");
    assert_eq!(s.git(&dir, &["branch", "--show-current"]).trim(), "main");
    let bundle =
        std::fs::read_dir(s.home().join("archive")).unwrap().next().unwrap().unwrap().path();
    assert!(
        s.git(&dir, &["bundle", "list-heads", &bundle.display().to_string()])
            .contains("refs/heads/feature")
    );
}

/// Answers `answers` in turn to what `gone_branches` asks about `result`: what it asked, and
/// what it printed.
fn gone_asked(
    s: &Sandbox,
    result: &devbox_sync::RepoResult,
    answers: &[&str],
) -> (String, String, Vec<devbox_core::talk::Change>) {
    use devbox_core::talk::Terminal as _;
    let asked = std::cell::RefCell::new(String::new());
    let next = std::cell::Cell::new(0);
    let answer = |question: &str, _: bool| {
        asked.borrow_mut().push_str(question);
        let n = next.get();
        next.set(n + 1);
        Some(answers.get(n).copied().unwrap_or_default().to_owned())
    };
    let mut out = Vec::new();
    let terminal = devbox_core::talk::Answers::new(&answer);
    devbox_cli::gone_branches(
        &s.system,
        &s.code(),
        std::slice::from_ref(result),
        &terminal,
        &mut out,
    );
    let changes = terminal.changes().since(0);
    (asked.into_inner(), String::from_utf8(out).unwrap(), changes)
}

/// 4Y of QA pass 4: the owner typed the branch's name and nothing was deleted, because `main`
/// was checked out in another worktree and git refused to switch to it. Now the checkout
/// leaves the branch for `origin/main`, detached, says so, and the branch is deleted.
#[test]
fn a_gone_branch_is_deleted_when_the_default_branch_is_checked_out_elsewhere() {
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

    let (question, out, _) = gone_asked(&s, &result, &["3", "feature"]);
    // The question says beforehand where the checkout goes.
    let words = question.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        words.contains("and app goes to origin/main, detached (main is checked out in "),
        "{question}"
    );
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        words.starts_with(
            "✓ deleted feature of app, and app is on origin/main, detached: main is checked out in"
        ),
        "{out}"
    );
    assert_eq!(s.git(&dir, &["branch", "--list", "feature"]).trim(), "");
    assert_eq!(s.git(&dir, &["rev-parse", "HEAD"]), s.git(&dir, &["rev-parse", "origin/main"]));
    // The other worktree is as it was.
    assert_eq!(s.git(&other, &["branch", "--show-current"]).trim(), "main");
}

/// 4Y of QA pass 4: the other local branches GitHub deleted, which no sync asked about, are
/// asked about once: those whose commits are all on the default branch are deleted, each with
/// its undo; one with work of its own is asked about as the checkout's own.
#[test]
fn the_other_gone_branches_are_asked_about_once() {
    let s = Sandbox::new();
    let dir = s.repository("app");
    for branch in ["merged", "own"] {
        s.git(&dir, &["switch", "--quiet", "-c", branch, "main"]);
        s.git(&dir, &["push", "--quiet", "--set-upstream", "origin", branch]);
    }
    s.write(&dir, "own.txt", "only here\n");
    s.git(&dir, &["add", "own.txt"]);
    s.git(&dir, &["commit", "--quiet", "-m", "only here"]);
    s.git(&dir, &["switch", "--quiet", "main"]);
    for branch in ["merged", "own"] {
        s.git(&s.remote("app"), &["branch", "-D", branch]);
    }
    let result = s.sync_one("app");
    assert_eq!(devbox_sync::gone_branch(&result), None, "{}", result.detail);
    let merged = s.git(&dir, &["rev-parse", "merged"]);

    // No: nothing changes.
    let (question, out, _) = gone_asked(&s, &result, &["n"]);
    assert!(question.contains("app: 2 more branches are gone from GitHub"), "{question}");
    let words = question.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("merged (all on main), own (1 commit only here)"), "{question}");
    assert!(
        words.contains("If yes: the one whose commits are all on main is deleted; the one with commits of its own is asked about."),
        "{question}"
    );
    // The undo is the whole command, the commit named (no placeholder).
    let undo = format!(
        "Undo: `git -C {} branch merged {}`, each also in `devbox log`.",
        dir.display(),
        merged.trim()
    );
    assert!(words.contains(&undo), "{question}");
    assert_eq!(out, "");
    assert_eq!(s.git(&dir, &["branch", "--list", "merged"]).trim(), "merged");

    // Yes: the merged one is deleted; the other is asked about, and left.
    let (question, out, changes) = gone_asked(&s, &result, &["y", "4"]);
    assert!(question.contains("app: the branch own is gone from GitHub"), "{question}");
    assert_eq!(out, "  ✓ deleted merged of app: on main already\n");
    assert_eq!(s.git(&dir, &["branch", "--list", "merged"]).trim(), "");
    assert_eq!(s.git(&dir, &["branch", "--list", "own"]).trim(), "own");
    assert_eq!(s.git(&dir, &["branch", "--show-current"]).trim(), "main");
    assert!(
        changes.iter().any(|change| change.undo.as_deref()
            == Some(format!("`git -C {} branch merged {merged}`", dir.display()).as_str())),
        "{changes:?}"
    );
}
