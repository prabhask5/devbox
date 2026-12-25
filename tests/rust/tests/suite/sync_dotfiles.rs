//! What a sync does for the dotfiles that it does not do for other repositories: `~/dotfiles` is
//! devbox's copy of the dotfiles repository's default branch, which agents and shells read live.
//! After a sync it is exactly that branch as on GitHub, and nothing else; what was there and is
//! not on GitHub is kept first, in a backup ref and an archive, and said in one line. The
//! manifest's links are applied without `devbox up`.

use devbox_sync::SyncStatus;
use devbox_tests::sandbox::Sandbox;

/// A sandbox with `~/dotfiles` cloned from its upstream, on `main`.
fn with_dotfiles() -> (Sandbox, std::path::PathBuf) {
    let s = Sandbox::new();
    s.upstream("dotfiles");
    s.git(&s.home(), &["clone", "--quiet", &s.remote("dotfiles").to_string_lossy(), "dotfiles"]);
    let dotfiles = s.home().join("dotfiles");
    (s, dotfiles)
}

/// On `branch`, a commit of `file`, pushed as the branch of a pull request.
fn branch_with(s: &Sandbox, dotfiles: &std::path::Path, branch: &str, file: &str, content: &str) {
    s.git(dotfiles, &["switch", "--quiet", "-c", branch]);
    s.write(dotfiles, file, content);
    s.git(dotfiles, &["add", "."]);
    s.git(dotfiles, &["commit", "--quiet", "-m", &format!("{branch}: {file}")]);
    s.git(dotfiles, &["push", "--quiet", "-u", "origin", branch]);
}

/// The pull request merged on GitHub by squash (one new commit on main with the same content),
/// and its branch deleted there.
fn squash_merged(s: &Sandbox, branch: &str, file: &str, content: &str) {
    s.push_upstream("dotfiles", "main", file, content);
    s.git(&s.remote("dotfiles"), &["branch", "-D", branch]);
}

fn dotfiles_result(s: &Sandbox) -> devbox_sync::RepoResult {
    s.sync().into_iter().find(|r| r.name == "~/dotfiles").expect("a result for ~/dotfiles")
}

/// Where a sync in the sandbox keeps archives, and the one it makes (the sandbox's clock).
const ARCHIVE: &str = ".local/state/devbox/dotfiles-kept/1790000000.tar.gz";
const BACKUP: &str = "refs/devbox-sync/backup-1790000000";

/// The files in the archive the sync made, sorted; empty when it made none.
fn archived(s: &Sandbox) -> Vec<String> {
    let archive = s.home().join(ARCHIVE);
    if !archive.exists() {
        return Vec::new();
    }
    let out = std::process::Command::new("tar")
        .args(["-tzf", &archive.to_string_lossy()])
        .output()
        .expect("tar runs");
    let mut files: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| !line.ends_with('/'))
        .map(str::to_owned)
        .collect();
    files.sort();
    files
}

/// One file of the archive the sync made.
fn archived_file(s: &Sandbox, file: &str) -> String {
    let out = std::process::Command::new("tar")
        .args(["-xzOf", &s.home().join(ARCHIVE).to_string_lossy(), file])
        .output()
        .expect("tar runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// `~/dotfiles` is exactly the default branch as on GitHub: on `main`, at `origin/main`,
/// tracking it, with no other branch and no file git does not have.
fn assert_mirror(s: &Sandbox, dotfiles: &std::path::Path) {
    assert_eq!(s.git(dotfiles, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(
        s.git(dotfiles, &["rev-parse", "HEAD"]),
        s.git(&s.remote("dotfiles"), &["rev-parse", "main"])
    );
    assert_eq!(s.git(dotfiles, &["rev-parse", "--abbrev-ref", "main@{u}"]), "origin/main");
    assert_eq!(
        s.git(dotfiles, &["status", "--porcelain", "--ignored", "--untracked-files=all"]),
        ""
    );
    assert_eq!(
        s.git(dotfiles, &["for-each-ref", "--format=%(refname)", "refs/heads"]),
        "refs/heads/main"
    );
}

/// The lines `status` shows of what was kept.
fn kept_lines(s: &Sandbox) -> Vec<String> {
    let text =
        std::fs::read_to_string(s.home().join(".local/state/devbox").join(devbox_sync::KEPT))
            .unwrap_or_default();
    devbox_core::dotfiles::kept_lines(&text)
}

/// A session leaves `~/dotfiles` on `fix`, whose pull request is merged by squash and deleted,
/// and the context has committed itself there too. The sync makes it `main` as on
/// GitHub, and the commits of `fix` that GitHub does not have are under a backup ref.
#[test]
fn a_checkout_on_another_branch_becomes_the_default_branch_and_keeps_its_commits() {
    let (s, dotfiles) = with_dotfiles();
    branch_with(&s, &dotfiles, "fix", "bashrc", "alias ll='ls -l'\n");
    s.write(&dotfiles, "context/me.md", "# me\n");
    s.git(&dotfiles, &["add", "context"]);
    s.git(&dotfiles, &["commit", "--quiet", "-m", "context: auto-update"]);
    let fix = s.git(&dotfiles, &["rev-parse", "HEAD"]);
    squash_merged(&s, "fix", "bashrc", "alias ll='ls -l'\n");
    s.push_upstream("dotfiles", "main", "later.txt", "after the merge\n");

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Updated, "{}", result.detail);
    assert_eq!(
        result.detail,
        format!(
            "switched from fix to main as on GitHub; kept 2 local commits in {BACKUP} (`git -C ~/dotfiles log -p {BACKUP}`)"
        )
    );
    assert_mirror(&s, &dotfiles);
    assert_eq!(std::fs::read_to_string(dotfiles.join("later.txt")).unwrap(), "after the merge\n");
    // Every commit that was not on GitHub is in the backup.
    assert_eq!(s.git(&dotfiles, &["rev-parse", BACKUP]), fix);
    assert_eq!(kept_lines(&s).len(), 1);
    assert!(kept_lines(&s)[0].contains("kept 2 local commits in"), "{:?}", kept_lines(&s));
    assert_eq!(archived(&s), Vec::<String>::new());
    // The reset is a change in `devbox log`, from what it was to GitHub's default branch, with
    // where its commits are kept.
    let changes = devbox_core::kept::read(
        &devbox_core::system::Host::default(),
        &s.home().join(".local/state/devbox").join(devbox_core::kept::FILE),
    );
    let change = &changes.last().expect("a change is kept").change;
    assert_eq!(change.what, "~/dotfiles");
    assert_eq!(change.transition(), format!("fix at {} → main as on GitHub", &fix[..12]));
    assert_eq!(change.by, "devbox sync");
    assert!(change.copy.as_deref().is_some_and(|copy| copy.contains(BACKUP)), "{change:?}");
    assert!(change.undo.as_deref().is_some_and(|undo| undo.starts_with("none: ")), "{change:?}");
}

/// Commits on `main` that were never pushed go to the backup ref; the checkout is GitHub's.
#[test]
fn local_commits_are_kept_in_a_backup_ref() {
    let (s, dotfiles) = with_dotfiles();
    s.write(&dotfiles, "gitconfig", "[user]\n\tname = Dev\n");
    s.git(&dotfiles, &["add", "gitconfig"]);
    s.git(&dotfiles, &["commit", "--quiet", "-m", "not pushed"]);
    let mine = s.git(&dotfiles, &["rev-parse", "HEAD"]);
    s.push_upstream("dotfiles", "main", "later.txt", "x\n");

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Updated, "{}", result.detail);
    assert!(result.detail.starts_with("now exactly main as on GitHub; kept 1 local commit in"));
    assert_mirror(&s, &dotfiles);
    assert!(!dotfiles.join("gitconfig").exists());
    assert_eq!(s.git(&dotfiles, &["rev-parse", BACKUP]), mine);
}

/// Uncommitted changes, staged or not, and untracked files: the changes are a commit under the
/// backup ref, and the files, as they were, in the archive.
#[test]
fn uncommitted_and_untracked_files_are_kept_in_the_ref_and_the_archive() {
    let (s, dotfiles) = with_dotfiles();
    s.write(&dotfiles, "README.md", "changed, not staged\n");
    s.write(&dotfiles, "staged.txt", "staged\n");
    s.git(&dotfiles, &["add", "staged.txt"]);
    s.write(&dotfiles, "notes/todo.md", "untracked\n");

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Updated, "{}", result.detail);
    assert_eq!(
        result.detail,
        format!(
            "now exactly main as on GitHub; kept the uncommitted changes in {BACKUP} (`git -C ~/dotfiles log -p {BACKUP}`), and 3 files not on GitHub in ~/{ARCHIVE} (`tar -tzvf ~/{ARCHIVE}`)"
        )
    );
    assert_mirror(&s, &dotfiles);
    assert_eq!(archived(&s), ["README.md", "notes/todo.md", "staged.txt"]);
    assert_eq!(archived_file(&s, "README.md"), "changed, not staged\n");
    assert_eq!(archived_file(&s, "notes/todo.md"), "untracked\n");
    // The staged change is in the commit of the uncommitted changes.
    assert_eq!(s.git(&dotfiles, &["show", &format!("{BACKUP}^2:staged.txt")]), "staged");
    assert_eq!(s.git(&dotfiles, &["show", &format!("{BACKUP}:README.md")]), "changed, not staged");
    let lines = kept_lines(&s);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("~/dotfiles, "), "{lines:?}");
}

/// Ignored files that are not caches are kept too; caches next to them are not.
#[test]
fn ignored_files_are_kept_and_caches_beside_them_are_not() {
    let (s, dotfiles) = with_dotfiles();
    s.push_upstream("dotfiles", "main", ".gitignore", "*.local\n__pycache__/\n");
    s.git(&dotfiles, &["pull", "--quiet"]);
    s.write(&dotfiles, "secrets.local", "mine\n");
    s.write(&dotfiles, "hooks/__pycache__/check.cpython-312.pyc", "cache");

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Updated, "{}", result.detail);
    assert_mirror(&s, &dotfiles);
    assert_eq!(archived(&s), ["secrets.local"]);
}

/// `agents/` and `tests/` are removed from `main` (with the `.gitignore` that hid their
/// `__pycache__`), and stay as untracked folders holding only caches. They go, without a line,
/// and the sync says what it says for a checkout with nothing to do.
#[test]
fn folders_of_only_caches_go_without_a_line() {
    let (s, dotfiles) = with_dotfiles();
    for file in
        ["agents/__pycache__/rules.cpython-312.pyc", "tests/__pycache__/test_x.cpython-312.pyc"]
    {
        s.write(&dotfiles, file, "cache");
    }
    s.write(&dotfiles, "web/node_modules/.cache/x", "cache");
    let before_head = s.git(&dotfiles, &["rev-parse", "HEAD"]);

    let result = dotfiles_result(&s);
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Current, "up to date on main")
    );
    assert_mirror(&s, &dotfiles);
    assert!(!dotfiles.join("agents").exists() && !dotfiles.join("tests").exists());
    assert_eq!(s.git(&dotfiles, &["rev-parse", "HEAD"]), before_head);
    assert!(!s.home().join(".local/state/devbox/dotfiles-kept").exists());
    assert_eq!(kept_lines(&s), Vec::<String>::new());
}

/// A sync with nothing to do changes nothing, makes nothing, and says what any repository's says.
#[test]
fn a_sync_with_nothing_to_do_changes_nothing() {
    let (s, dotfiles) = with_dotfiles();
    let before = s.snapshot(&dotfiles);
    let refs = s.git(&dotfiles, &["for-each-ref"]);

    let result = dotfiles_result(&s);
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Current, "up to date on main")
    );
    assert_eq!(s.snapshot(&dotfiles), before);
    assert_eq!(s.git(&dotfiles, &["for-each-ref"]), refs);
    assert!(!s.home().join(".local/state/devbox/dotfiles-kept").exists());
    assert!(!s.home().join(".local/state/devbox").join(devbox_sync::KEPT).exists());

    // Behind, and nothing else: pulled, in the words of any repository.
    s.push_upstream("dotfiles", "main", "later.txt", "x\n");
    let result = dotfiles_result(&s);
    assert_eq!((result.status, result.detail.as_str()), (SyncStatus::Updated, "pulled 1 commit"));
    assert_mirror(&s, &dotfiles);
}

/// The unattended morning update's `devbox up` runs `devbox dotfiles pull` in the VM. A checkout
/// with a branch GitHub squash-merged, a backup ref of devbox's own older than 30 days, a file
/// that is not on GitHub and caches ends as the default branch, with one line, and the next sync
/// has nothing to do.
#[test]
fn a_checkout_with_a_merged_branch_an_expired_backup_and_caches_ends_as_main_at_the_morning_update()
{
    let (s, dotfiles) = with_dotfiles();
    branch_with(&s, &dotfiles, "fix", "bashrc", "alias ll='ls -l'\n");
    let fix = s.git(&dotfiles, &["rev-parse", "HEAD"]);
    squash_merged(&s, "fix", "bashrc", "alias ll='ls -l'\n");
    s.git(&dotfiles, &["fetch", "--quiet", "--prune"]);
    s.git(&dotfiles, &["switch", "--quiet", "main"]);
    s.git(&dotfiles, &["merge", "--quiet", "--ff-only", "origin/main"]);
    let old = "refs/devbox-sync/backup-1700000000";
    s.git(&dotfiles, &["update-ref", old, "HEAD"]);
    s.write(&dotfiles, "notes/summary.md", "# Summary\n");
    s.write(&dotfiles, "agents/__pycache__/x.pyc", "cache");

    let (code, out, err) = s.devbox(&["dotfiles", "pull"]);
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{out}{err}");
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(
        out.starts_with(
            "~/dotfiles updated: now exactly main as on GitHub; kept 1 file not on GitHub in "
        ),
        "{out}"
    );
    assert_mirror(&s, &dotfiles);
    // The branch GitHub squash-merged has nothing that is only here: it goes, unkept.
    let kept =
        s.try_git(&dotfiles, &["rev-parse", "--verify", "--quiet", &format!("{BACKUP}-fix")]);
    assert!(!kept.0, "{fix} is on main already");
    assert!(!s.try_git(&dotfiles, &["rev-parse", "--verify", "--quiet", old]).0, "expired");
    assert_eq!(archived(&s), ["notes/summary.md"]);

    let result = dotfiles_result(&s);
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Current, "up to date on main")
    );
}

/// A fetch that fails leaves the checkout exactly as it was: what GitHub has is not known.
#[test]
fn a_failed_fetch_leaves_it_as_it_is() {
    let (s, dotfiles) = with_dotfiles();
    s.write(&dotfiles, "notes.md", "mine\n");
    s.git(&dotfiles, &["remote", "set-url", "origin", &s.root().join("nowhere").to_string_lossy()]);
    let before = s.snapshot(&dotfiles);

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Error, "{}", result.detail);
    assert!(result.detail.ends_with("; left as it is"), "{}", result.detail);
    assert_eq!(s.snapshot(&dotfiles), before);
    assert_eq!(archived(&s), Vec::<String>::new());
}

/// A worktree whose pull request was merged by squash, with its branch tracking `origin/main`:
/// rebasing its commits onto main only conflicts, and it would say "conflict" for ever. It is
/// done, and the sync removes it, with no question.
#[test]
fn a_squash_merged_worktree_is_removed_not_a_conflict() {
    let s = Sandbox::new();
    let app = s.repository("app");
    let tree = s.repo("app-feature");
    s.git(
        &app,
        &["worktree", "add", "--quiet", "-b", "feature", &tree.to_string_lossy(), "origin/main"],
    );
    for (from, to) in [("one", "uno"), ("uno", "eins")] {
        let now = std::fs::read_to_string(tree.join("src/lib.rs")).unwrap();
        s.write(&tree, "src/lib.rs", now.replacen(from, to, 1));
        s.git(&tree, &["commit", "--quiet", "-am", &format!("{from} to {to}")]);
    }
    s.git(&tree, &["push", "--quiet", "origin", "feature"]);
    // Merged by squash on GitHub: main has the end result as one commit, and the branch is gone.
    s.push_upstream("app", "main", "src/lib.rs", "eins\ntwo\nthree\nfour\nfive\n");
    s.git(&s.remote("app"), &["branch", "-D", "feature"]);
    let head = s.git(&tree, &["rev-parse", "HEAD"]);
    s.program("gh", &format!("[ \"$1 $2\" = \"pr list\" ] && echo {head}"));
    let before = s.snapshot(&tree);

    // Without the merged pull request it is the conflict it is, left exactly as it was.
    s.program("gh", "exit 1");
    let result = s.sync_one("app-feature");
    assert_eq!(result.status, SyncStatus::Conflict, "{}", result.detail);
    assert_eq!(s.snapshot(&tree), before);

    // With it, its work is done and nothing in it is only there: the sync removes it and its
    // branch, and says how to put it back.
    s.program("gh", &format!("[ \"$1 $2\" = \"pr list\" ] && echo {head}"));
    let result = s.sync_one("app-feature");
    let said = format!(
        "merged on GitHub: removed this worktree and its branch feature. `git -C {} worktree add {} -b feature {head}` puts it back",
        app.display(),
        tree.display()
    );
    assert_eq!((result.status, result.detail.as_str()), (SyncStatus::Updated, said.as_str()));
    assert!(!tree.exists());
    assert_eq!(s.git(&app, &["branch", "--list", "feature"]), "");
}

/// A worktree that is on no branch, as the cleanup leaves one whose branch GitHub deleted while the
/// default branch is checked out elsewhere: a day later it is removed where the default branch has
/// its commit, and stays while anything in it is only there.
#[test]
fn a_worktree_left_on_no_branch_is_removed_a_day_later() {
    let s = Sandbox::new();
    let app = s.repository("app");
    s.git(&app, &["remote", "set-head", "origin", "--auto"]);
    let head = s.git(&app, &["rev-parse", "HEAD"]);
    let add = |name: &str| {
        let tree = s.repo(name);
        s.git(&app, &["worktree", "add", "--quiet", "--detach", &tree.to_string_lossy(), "main"]);
        tree
    };
    let age = |tree: &std::path::Path, hours: u64| {
        let own = s.git(tree, &["rev-parse", "--absolute-git-dir"]);
        let past = s.system.now - std::time::Duration::from_hours(hours);
        let file = std::fs::File::options().write(true).open(format!("{own}/HEAD")).unwrap();
        file.set_modified(past).unwrap();
    };
    let skipped = |name: &str| {
        let result = s.sync_one(name);
        assert_eq!((result.status, result.detail.as_str()), (SyncStatus::Skipped, "detached HEAD"));
        assert!(s.repo(name).exists());
    };

    // Just made, for a look at a commit.
    let left = add("app-left");
    age(&left, 23);
    skipped("app-left");

    // A commit of its own, and a file of its own.
    let work = add("app-work");
    s.write(&work, "new.txt", "new\n");
    age(&work, 25);
    skipped("app-work");
    s.git(&work, &["add", "."]);
    s.git(&work, &["commit", "--quiet", "-m", "new"]);
    age(&work, 25);
    skipped("app-work");

    // Left behind.
    age(&left, 25);
    s.push_upstream("app", "main", "more.txt", "more\n");
    let result = s.sync_one("app-left");
    let said = format!(
        "on no branch, and merged: removed this worktree. `git -C {} worktree add --detach {} {head}` puts it back",
        app.display(),
        left.display()
    );
    assert_eq!((result.status, result.detail.as_str()), (SyncStatus::Updated, said.as_str()));
    assert!(!left.exists() && app.exists());
}

/// A dotfiles change merged on GitHub takes effect at the next sync, without `devbox up`: the
/// shell's file, the gitconfig, the editor's settings and Rex's actions are linked. What only
/// `devbox up` can do (packages, the install script) is written down for `doctor` and `status`.
#[test]
fn a_merged_dotfiles_change_is_applied_by_sync_and_what_needs_the_server_is_said() {
    let (mut s, dotfiles) = with_dotfiles();
    s.program("dpkg-query", "echo 'htop installed'; exit 1");
    s.program("rex", "exit 0");
    let home = s.home();
    // What `devbox up` applied before: the install script as it ran, and a settings file of the
    // user's own in the editor's place.
    s.write(&dotfiles, "install.sh", "echo first\n");
    s.git(&dotfiles, &["add", "."]);
    s.git(&dotfiles, &["commit", "--quiet", "-m", "install"]);
    s.git(&dotfiles, &["push", "--quiet"]);
    s.git(&s.seed("dotfiles"), &["pull", "--quiet"]);
    let ran = devbox_core::sha256::hex(b"echo first\n");
    s.write(&home, ".local/state/devbox/dotfiles-install", format!("{ran}\n"));
    s.write(&home, ".local/share/code-server/User/settings.json", "{\"mine\": true}\n");
    s.set_env("GIT_CONFIG_GLOBAL", &home.join(".gitconfig").to_string_lossy());

    // The change, merged elsewhere.
    let manifest = "version = 1\n[vm]\npackages = [\"htop\", \"ripgrep\"]\ninstall = \"install.sh\"\n[shell]\nbashrc = \"bashrc\"\ngitconfig = \"gitconfig\"\n[code_server]\nsettings = \"code-server/settings.json\"\n[rex]\nactions = \"rex.lua\"\n";
    for (file, text) in [
        ("devbox.toml", manifest),
        ("bashrc", "alias ll='ls -l'\n"),
        ("gitconfig", "[alias]\n\tst = status\n"),
        ("code-server/settings.json", "{}\n"),
        ("rex.lua", "-- mine\n"),
        ("install.sh", "echo second\n"),
    ] {
        s.push_upstream("dotfiles", "main", file, text);
    }
    assert_eq!(dotfiles_result(&s).status, SyncStatus::Updated);

    assert!(
        std::fs::read_to_string(home.join(".bashrc"))
            .unwrap()
            .contains("[ -f ~/dotfiles/bashrc ] && . ~/dotfiles/bashrc\n")
    );
    let included = s.git(&home, &["config", "--global", "--get-all", "include.path"]);
    assert_eq!(included, dotfiles.join("gitconfig").to_string_lossy());
    let settings = home.join(".local/share/code-server/User/settings.json");
    assert_eq!(std::fs::read_link(&settings).unwrap(), dotfiles.join("code-server/settings.json"));
    let kept = home
        .join(".local/state/devbox/before-dotfiles/.local/share/code-server/User/settings.json");
    assert_eq!(
        std::fs::read_to_string(kept).unwrap(),
        "{\"mine\": true}\n",
        "the user's file is kept"
    );
    assert_eq!(
        std::fs::read_link(home.join(".config/rex/dotfiles.lua")).unwrap(),
        dotfiles.join("rex.lua")
    );
    assert_eq!(
        std::fs::read_to_string(home.join(".config/rex/init.lua")).unwrap(),
        "require(\"dotfiles\")\n"
    );
    assert_eq!(
        std::fs::read_to_string(home.join(devbox_core::dotfiles::WAITING)).unwrap(),
        "packages to install: ripgrep\ninstall.sh changed since devbox up last ran it\n"
    );

    // Again: nothing more is added, and once `up` applied it, nothing waits.
    let _ = s.sync();
    assert_eq!(
        std::fs::read_to_string(home.join(".bashrc")).unwrap().matches("dotfiles/bashrc").count(),
        2
    );
    assert_eq!(
        s.git(&home, &["config", "--global", "--get-all", "include.path"]).lines().count(),
        1
    );
    s.program("dpkg-query", "printf 'htop installed\\nripgrep installed\\n'");
    s.write(
        &home,
        ".local/state/devbox/dotfiles-install",
        devbox_core::sha256::hex(b"echo second\n"),
    );
    let _ = s.sync();
    assert!(!home.join(devbox_core::dotfiles::WAITING).exists());
}
