//! What a sync does for the dotfiles that it does not do for other repositories: `~/dotfiles` is
//! read live by agents and shells, so a checkout left on a branch that is gone from GitHub is
//! moved back to the default branch when that loses nothing, and the manifest's links are applied
//! without `devbox up`.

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

/// The day the owner hit: a session left `~/dotfiles` on `fix`, whose pull request was merged by
/// squash and deleted. The context committed itself there too. The sync switches to `main`, says
/// so, keeps `fix`, and the files are main's.
#[test]
fn a_dotfiles_checkout_on_a_merged_and_deleted_branch_goes_back_to_main() {
    let (s, dotfiles) = with_dotfiles();
    branch_with(&s, &dotfiles, "fix", "bashrc", "alias ll='ls -l'\n");
    s.write(&dotfiles, "context/me.md", "# me\n");
    s.git(&dotfiles, &["add", "context"]);
    s.git(&dotfiles, &["commit", "--quiet", "-m", "context: auto-update"]);
    squash_merged(&s, "fix", "bashrc", "alias ll='ls -l'\n");
    s.push_upstream("dotfiles", "main", "later.txt", "after the merge\n");

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Updated, "{}", result.detail);
    assert!(
        result.detail.starts_with("switched from fix, which is gone from GitHub and whose work is on main, to main (fix is kept); pulled"),
        "{}",
        result.detail
    );
    assert_eq!(s.git(&dotfiles, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(
        s.git(&dotfiles, &["rev-parse", "HEAD"]),
        s.git(&dotfiles, &["rev-parse", "origin/main"])
    );
    assert_eq!(std::fs::read_to_string(dotfiles.join("later.txt")).unwrap(), "after the merge\n");
    // The branch is kept: nothing of it is lost.
    assert!(s.try_git(&dotfiles, &["rev-parse", "--verify", "--quiet", "refs/heads/fix"]).0);
}

/// Work on the gone branch that is not on main (here a commit never merged) keeps the checkout
/// where it is, exactly as it was, and the words say what is in the way and what to type.
#[test]
fn a_gone_branch_with_work_that_is_nowhere_else_stays_and_says_what_to_do() {
    let (s, dotfiles) = with_dotfiles();
    branch_with(&s, &dotfiles, "fix", "bashrc", "alias ll='ls -l'\n");
    squash_merged(&s, "fix", "bashrc", "alias ll='ls -l'\n");
    s.write(&dotfiles, "gitconfig", "[user]\n\tname = Dev\n");
    s.git(&dotfiles, &["add", "gitconfig"]);
    s.git(&dotfiles, &["commit", "--quiet", "-m", "not pushed"]);
    let before = s.snapshot(&dotfiles);

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Skipped);
    assert_eq!(
        result.detail,
        "~/dotfiles is on the branch fix, which is gone from GitHub (its pull request was merged, or the branch deleted), and it has work that is not on main, so it stays on fix. In the VM: `git -C ~/dotfiles log origin/main..fix` shows it; push it to a new branch with `git -C ~/dotfiles push -u origin fix` and open a pull request, or, if it is not wanted, `git -C ~/dotfiles switch main`"
    );
    assert_eq!(s.snapshot(&dotfiles), before);
}

/// Uncommitted changes are the owner's to place: the checkout stays, and the words say how to
/// carry them over.
#[test]
fn a_gone_branch_with_uncommitted_changes_stays() {
    let (s, dotfiles) = with_dotfiles();
    branch_with(&s, &dotfiles, "fix", "bashrc", "alias ll='ls -l'\n");
    squash_merged(&s, "fix", "bashrc", "alias ll='ls -l'\n");
    s.write(&dotfiles, "bashrc", "alias ll='ls -la'\n");
    let before = s.snapshot(&dotfiles);

    let result = dotfiles_result(&s);
    assert_eq!(result.status, SyncStatus::Skipped);
    assert_eq!(
        result.detail,
        "~/dotfiles is on the branch fix, which is gone from GitHub (its pull request was merged, or the branch deleted), and it has changes that are not committed, so it stays on fix. In the VM: `git -C ~/dotfiles status` lists them; `git -C ~/dotfiles stash` puts them away, the next `devbox sync` moves it to main, and `git -C ~/dotfiles stash pop` brings them back there"
    );
    assert_eq!(s.snapshot(&dotfiles), before);
}

/// `devbox dotfiles pull`, which `devbox up` runs in the VM, does the same alone.
#[test]
fn devbox_dotfiles_pull_moves_off_a_gone_branch_too() {
    let (s, dotfiles) = with_dotfiles();
    branch_with(&s, &dotfiles, "fix", "bashrc", "alias ll='ls -l'\n");
    squash_merged(&s, "fix", "bashrc", "alias ll='ls -l'\n");
    let (code, out, err) = s.devbox(&["dotfiles", "pull"]);
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{out}{err}");
    assert!(out.starts_with("~/dotfiles updated: switched from fix"), "{out}");
    assert_eq!(s.git(&dotfiles, &["symbolic-ref", "--short", "HEAD"]), "main");
}

/// A worktree whose pull request was merged by squash, with its branch tracking `origin/main`:
/// rebasing its commits onto main only conflicts, and the owner saw "conflict" for days. It is
/// done, and the sync says so in the words of `devbox clean --worktrees`, which removes it.
#[test]
fn a_squash_merged_worktree_is_ready_to_go_not_a_conflict() {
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

    let result = s.sync_one("app-feature");
    assert_eq!(
        (result.status, result.detail.as_str()),
        (SyncStatus::Skipped, "merged on GitHub, ready to go: `devbox clean --worktrees`")
    );
    assert_eq!(s.snapshot(&tree), before);

    // Without the merged pull request it is the conflict it is, left exactly as it was.
    s.program("gh", "exit 1");
    let result = s.sync_one("app-feature");
    assert_eq!(result.status, SyncStatus::Conflict, "{}", result.detail);
    assert_eq!(s.snapshot(&tree), before);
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
    // owner's own in the editor's place.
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
        "the owner's file is kept"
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
