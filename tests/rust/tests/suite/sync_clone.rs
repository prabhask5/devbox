//! `devbox sync` finds the owner's repositories on GitHub that are not on this machine and
//! clones them: through a fake GitHub API, from local bare repositories.

use std::process::ExitCode;

use devbox_sync::{Event, RepoResult, SyncStatus};
use devbox_tests::github::{FakeGitHub, TOKEN, repo};
use devbox_tests::sandbox::Sandbox;
use serde_json::{Value, json};

/// A repository on the fake GitHub whose URLs lead to a local bare repository.
fn hosted(s: &Sandbox, owner: &str, name: &str) -> Value {
    s.upstream(name);
    let url = s.remote(name).to_string_lossy().into_owned();
    repo(owner, name, &url, &url)
}

fn signed_in(s: &mut Sandbox, github: &FakeGitHub) {
    s.set_env("GITHUB_TOKEN", TOKEN);
    s.set_env("DEVBOX_GITHUB_API", &github.url);
}

fn summary(results: &[RepoResult]) -> Vec<(&str, SyncStatus)> {
    results.iter().map(|result| (result.name.as_str(), result.status)).collect()
}

#[test]
fn missing_repositories_are_cloned_and_existing_ones_synced() {
    let mut s = Sandbox::new();
    let _ = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");
    let mut attic = hosted(&s, "dev", "attic");
    attic["archived"] = json!(true);
    let github = FakeGitHub::start(
        "dev",
        vec![
            repo("dev", "app", "unused", "unused"),
            hosted(&s, "dev", "site"),
            attic,
            hosted(&s, "acme", "team-tool"),
        ],
    );
    signed_in(&mut s, &github);

    let (results, events) = s.sync_events(&s.options());
    assert_eq!(summary(&results), [("site", SyncStatus::Cloned), ("app", SyncStatus::Updated)]);
    assert_eq!(results[0].detail, "new on GitHub");
    let cloned = |name: &str, status: SyncStatus, detail: &str| {
        Event::Repo(RepoResult { name: name.to_owned(), status, detail: detail.to_owned() })
    };
    assert_eq!(
        events,
        [
            Event::Start { local: 1, new: 1 },
            Event::Begin("fetching".to_owned()),
            Event::Begin("site".to_owned()),
            cloned("site", SyncStatus::Cloned, "new on GitHub"),
            Event::Begin("app".to_owned()),
            cloned("app", SyncStatus::Updated, "pulled 1 commit"),
            Event::Done,
        ]
    );
    assert_eq!(s.git(&s.repo("site"), &["log", "--format=%s"]), "first");
    assert!(!s.repo("attic").exists(), "archived repositories are left out");
    assert!(!s.repo("team-tool").exists(), "repositories of others are left out");

    // One listing, asked the way the owner's own token allows, and nothing else.
    // What is left of the allowance first, which costs nothing, then the list.
    assert_eq!(
        github.targets(),
        ["/rate_limit", "/user/repos?affiliation=owner&per_page=100&page=1"]
    );
    assert_eq!(github.requests()[0].authorization, format!("Bearer {TOKEN}"));

    // The next sync has nothing to clone.
    assert_eq!(summary(&s.sync()), [("app", SyncStatus::Current), ("site", SyncStatus::Current)]);
}

#[test]
fn the_dotfiles_manifest_says_which_repositories_are_wanted() {
    let mut s = Sandbox::new();
    let mut attic = hosted(&s, "dev", "attic");
    attic["archived"] = json!(true);
    let github = FakeGitHub::start(
        "dev",
        vec![
            hosted(&s, "dev", "site"),
            hosted(&s, "dev", "old-blog"),
            hosted(&s, "dev", "Old-Notes"),
            attic,
            hosted(&s, "acme", "team-tool"),
            hosted(&s, "elsewhere", "not-mine"),
            repo("acme", "site", "/nowhere/duplicate.git", ""),
        ],
    );
    signed_in(&mut s, &github);
    s.write(
        &s.home(),
        "dotfiles/devbox.toml",
        "version = 1\n[sync]\ninclude_orgs = [\"Acme\"]\nexclude = [\"old-*\"]\narchived = true\n",
    );
    let results = s.sync();
    assert_eq!(
        summary(&results),
        [
            ("site", SyncStatus::Cloned),
            ("attic", SyncStatus::Cloned),
            ("team-tool", SyncStatus::Cloned)
        ]
    );
    // Who "the owner" is had to be asked, because the manifest does not say.
    assert_eq!(
        github.targets(),
        [
            "/rate_limit",
            "/user",
            "/user/repos?affiliation=owner,organization_member&per_page=100&page=1"
        ]
    );

    // With an owner named, nobody needs to be asked, and only that owner's repositories count.
    let mut other = Sandbox::new();
    let github = FakeGitHub::start(
        "dev",
        vec![hosted(&other, "dev", "site"), hosted(&other, "acme", "team-tool")],
    );
    signed_in(&mut other, &github);
    other.write(&other.home(), "dotfiles/devbox.toml", "version = 1\n[sync]\nowner = \"acme\"\n");
    assert_eq!(summary(&other.sync()), [("team-tool", SyncStatus::Cloned)]);
    assert_eq!(
        github.targets(),
        ["/rate_limit", "/user/repos?affiliation=owner,organization_member&per_page=100&page=1"]
    );
}

#[test]
fn every_page_of_the_listing_is_read() {
    let mut s = Sandbox::new();
    let mut repos: Vec<Value> =
        (0..230).map(|n| repo("dev", &format!("bulk-{n:03}"), "/nowhere", "")).collect();
    repos.push(hosted(&s, "dev", "last"));
    let github = FakeGitHub::start("dev", repos);
    signed_in(&mut s, &github);
    s.write(&s.home(), "dotfiles/devbox.toml", "version = 1\n[sync]\nexclude = [\"bulk-*\"]\n");
    assert_eq!(summary(&s.sync()), [("last", SyncStatus::Cloned)]);
    assert_eq!(github.targets().len(), 4, "the allowance and three pages");
    assert!(github.targets()[3].ends_with("&page=3"));
}

#[test]
fn a_clone_that_fails_over_ssh_is_tried_over_https_and_a_failed_one_is_reported() {
    let mut s = Sandbox::new();
    s.upstream("site");
    let good = s.remote("site").to_string_lossy().into_owned();
    let github = FakeGitHub::start(
        "dev",
        vec![
            repo("dev", "site", "/nowhere/site.git", &good),
            repo("dev", "broken", "/nowhere/broken.git", "/nowhere/either.git"),
            repo("dev", "ssh-only", "/nowhere/ssh-only.git", ""),
        ],
    );
    signed_in(&mut s, &github);
    let results = s.sync();
    assert_eq!(
        summary(&results),
        [
            ("site", SyncStatus::Cloned),
            ("broken", SyncStatus::Error),
            ("ssh-only", SyncStatus::Error)
        ]
    );
    assert!(results[1].detail.starts_with("clone failed: "), "{}", results[1].detail);
    assert!(results[1].detail.contains("/nowhere/either.git"), "{}", results[1].detail);
    assert!(results[2].detail.contains("/nowhere/ssh-only.git"), "{}", results[2].detail);
    assert!(!s.repo("broken").exists() && !s.repo("ssh-only").exists());
    // The token was not written into the clone.
    let config = std::fs::read_to_string(s.repo("site").join(".git/config")).unwrap();
    assert!(!config.contains("extraHeader") && !config.contains("Authorization"), "{config}");

    // The human output marks the failures.
    let (code, out, _) = s.devbox(&["sync"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.contains("  ✕ broken                         clone failed: "), "{out}");
}

#[test]
fn something_else_with_a_repositorys_name_is_never_replaced() {
    let mut s = Sandbox::new();
    let github =
        FakeGitHub::start("dev", vec![hosted(&s, "dev", "site"), hosted(&s, "dev", "Notes")]);
    signed_in(&mut s, &github);
    s.write(&s.code(), "site/draft.txt", "not a repository, but mine\n");
    s.write(&s.code(), "notes", "a file\n");
    assert_eq!(s.sync(), []);
    assert_eq!(
        std::fs::read_to_string(s.code().join("site/draft.txt")).unwrap(),
        "not a repository, but mine\n"
    );
    assert_eq!(std::fs::read_to_string(s.code().join("notes")).unwrap(), "a file\n");
}

#[test]
fn a_github_that_does_not_answer_is_reported_and_local_repositories_are_still_synced() {
    let mut s = Sandbox::new();
    let _ = s.repository("app");
    s.push_upstream("app", "main", "new.txt", "new\n");
    let github = FakeGitHub::start("dev", vec![hosted(&s, "dev", "site")]);

    // A token GitHub refuses.
    s.set_env("GITHUB_TOKEN", "FAKE-wrong");
    s.set_env("DEVBOX_GITHUB_API", &github.url);
    let results = s.sync();
    assert_eq!(summary(&results), [("github", SyncStatus::Error), ("app", SyncStatus::Updated)]);
    assert!(
        results[0].detail.starts_with("couldn't list your repositories: ")
            && results[0].detail.contains("401"),
        "{}",
        results[0].detail
    );
    assert!(!s.repo("site").exists());

    // Nothing listening at all.
    s.set_env("DEVBOX_GITHUB_API", "http://127.0.0.1:1");
    assert_eq!(summary(&s.sync()), [("github", SyncStatus::Error), ("app", SyncStatus::Current)]);
}

#[test]
fn a_manifest_that_is_not_valid_stops_cloning_but_not_syncing() {
    let mut s = Sandbox::new();
    let _ = s.repository("app");
    let github = FakeGitHub::start("dev", vec![hosted(&s, "dev", "site")]);
    signed_in(&mut s, &github);
    s.write(&s.home(), "dotfiles/devbox.toml", "version = 1\n[sync]\nexclude = \"old-*\"\n");
    let results = s.sync();
    assert_eq!(summary(&results), [("dotfiles", SyncStatus::Error), ("app", SyncStatus::Current)]);
    assert!(results[0].detail.contains("sync.exclude"), "{}", results[0].detail);
    assert!(results[0].detail.ends_with("; nothing was cloned"), "{}", results[0].detail);
    assert_eq!(github.targets(), [] as [&str; 0]);
}

#[test]
fn without_a_token_github_is_not_asked() {
    let mut s = Sandbox::new();
    let _ = s.repository("app");
    let github = FakeGitHub::start("dev", vec![hosted(&s, "dev", "site")]);
    s.set_env("DEVBOX_GITHUB_API", &github.url);
    assert_eq!(summary(&s.sync()), [("app", SyncStatus::Current)]);
    assert_eq!(github.targets(), [] as [&str; 0]);

    // `gh`, once signed in, is where the token comes from.
    s.gh_token(TOKEN);
    assert_eq!(summary(&s.sync()), [("site", SyncStatus::Cloned), ("app", SyncStatus::Current)]);
    assert_eq!(github.requests()[0].authorization, format!("Bearer {TOKEN}"));
}

#[test]
fn syncing_one_repository_touches_no_other_and_clones_nothing() {
    let mut s = Sandbox::new();
    for name in ["app", "docs"] {
        let _ = s.repository(name);
        s.push_upstream(name, "main", "new.txt", "new\n");
    }
    let github = FakeGitHub::start("dev", vec![hosted(&s, "dev", "site")]);
    signed_in(&mut s, &github);
    let docs_before = s.snapshot(&s.repo("docs"));

    let (code, out, err) = s.devbox(&["sync", "--repo", "app"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert_eq!(
        s.scrub(&out),
        "Syncing 1 repo in <sandbox>/home/code\n  ↓ app                            pulled 1 commit\n"
    );
    assert_eq!(s.snapshot(&s.repo("docs")), docs_before);
    assert_eq!(s.git(&s.repo("docs"), &["rev-list", "--count", "HEAD..origin/main"]), "0");
    assert_eq!(github.targets(), [] as [&str; 0]);

    let (code, out, err) = s.devbox(&["sync", "--repo", "nope"]);
    assert_eq!(code, ExitCode::from(2));
    assert_eq!(out, "");
    assert_eq!(s.scrub(&err), "devbox sync: no repository named nope in <sandbox>/home/code\n");
}

/// Agents and shells read `~/dotfiles` live, so a sync makes it the default branch as on GitHub,
/// with a file that was not there kept in an archive, and links the skills that came with it.
#[test]
fn the_dotfiles_are_synced_too_and_their_new_skills_linked() {
    let s = Sandbox::new();
    let _ = s.repository("app");
    s.upstream("dotfiles");
    let dotfiles = s.home().join("dotfiles");
    s.git(&s.home(), &["clone", "--quiet", &s.remote("dotfiles").to_string_lossy(), "dotfiles"]);
    let manifest = "version = 1\n[agents]\nskills = \"agents/skills\"\n";
    s.push_upstream("dotfiles", "main", "devbox.toml", manifest);
    s.push_upstream("dotfiles", "main", "agents/skills/one/SKILL.md", "one\n");
    s.push_upstream("dotfiles", "main", "agents/skills/two/SKILL.md", "two\n");
    s.write(&dotfiles, "bashrc", "not committed\n");
    s.write(&s.home(), ".claude/skills/two/SKILL.md", "the owner's own\n");

    assert_eq!(
        summary(&s.sync()),
        [("app", SyncStatus::Current), ("~/dotfiles", SyncStatus::Updated)]
    );
    assert!(!dotfiles.join("bashrc").exists());
    assert!(s.home().join(".local/state/devbox/dotfiles-kept/1790000000.tar.gz").exists());
    let skills = s.home().join(".claude/skills");
    assert_eq!(std::fs::read_link(skills.join("one")).unwrap(), dotfiles.join("agents/skills/one"));
    let theirs = std::fs::read_to_string(skills.join("two/SKILL.md")).unwrap();
    assert_eq!(theirs, "the owner's own\n");
    assert!(s.home().join(".agents/skills/two").is_symlink());

    // A skill that is gone from the dotfiles is gone for the agents; the others stay.
    let seed = s.seed("dotfiles");
    s.git(&seed, &["rm", "--quiet", "-r", "agents/skills/one"]);
    s.git(&seed, &["commit", "--quiet", "-m", "no more one"]);
    s.git(&seed, &["push", "--quiet", "origin", "main"]);
    let _ = s.sync();
    assert!(!skills.join("one").is_symlink() && skills.join("two/SKILL.md").exists());

    // One repository asked for is that one only.
    s.push_upstream("dotfiles", "main", "late.txt", "x\n");
    assert_eq!(s.devbox(&["sync", "--repo", "app"]).0, ExitCode::SUCCESS);
    assert!(!dotfiles.join("late.txt").exists());
}

/// GitHub's allowance used up (agents polling CI did it on the owner's VM): the list cannot be
/// had, and no repository is called gone for it; with little left, the list is not asked for;
/// with the allowance back, a repository GitHub does not list and will not give is gone.
#[test]
fn when_githubs_allowance_is_used_up_no_repository_is_called_gone() {
    let mut s = Sandbox::new();
    let _ = s.repository("app");
    let _ = s.repository("old");
    let app = s.remote("app").to_string_lossy().into_owned();
    let github = FakeGitHub::start("dev", vec![repo("dev", "app", &app, &app)]);
    signed_in(&mut s, &github);
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(s.repo("old"))
        .args(["remote", "set-url", "origin", &format!("{}/dev/old.git", github.url)])
        .status()
        .unwrap();
    assert!(status.success());

    github.set_remaining(0);
    let results = s.sync();
    let github_said = results.iter().find(|r| r.name == "github").unwrap();
    assert_eq!(github_said.status, SyncStatus::Skipped);
    assert_eq!(
        github_said.detail,
        "couldn't check: GitHub's API limit is used up until 21:05 UTC (0 of 5000 left)"
    );
    let old = results.iter().find(|r| r.name == "old").unwrap();
    assert_eq!(old.status, SyncStatus::Skipped, "{}", old.detail);
    assert!(old.detail.contains("whether it is still on GitHub is not known (couldn't check: GitHub's API limit is used up until 21:05 UTC"), "{}", old.detail);
    assert!(results.iter().all(|r| !r.detail.contains("not on GitHub any more")), "{results:?}");

    // Less than 200 left: the list is not asked for, which costs nothing.
    github.set_remaining(150);
    let before = github.targets().len();
    let results = s.sync();
    let github_said = results.iter().find(|r| r.name == "github").unwrap();
    assert_eq!(github_said.status, SyncStatus::Skipped);
    assert!(github_said.detail.starts_with("not looked at: GitHub's API allows 150 more requests until 21:05 UTC (150 of 5000 left)"), "{}", github_said.detail);
    let asked: Vec<String> = github.targets()[before..].to_vec();
    assert!(asked.iter().all(|t| t == "/rate_limit" || t.contains(".git/")), "{asked:?}");
    assert_eq!(github.remaining(), 150);

    // The allowance is back: GitHub lists app, not old, and will not give old: it is gone.
    github.set_remaining(5000);
    let old = s.sync().into_iter().find(|r| r.name == "old").unwrap();
    assert!(old.detail.starts_with("not on GitHub any more"), "{}", old.detail);
}

/// A listing that did not change since the last sync is asked for with its `ETag`, and GitHub's
/// 304 does not count against the allowance.
#[test]
fn an_unchanged_listing_costs_nothing() {
    let mut s = Sandbox::new();
    let _ = s.repository("app");
    let app = s.remote("app").to_string_lossy().into_owned();
    let github =
        FakeGitHub::start("dev", vec![repo("dev", "app", &app, &app), hosted(&s, "dev", "site")]);
    signed_in(&mut s, &github);
    let _ = s.sync();
    let spent = 5000 - github.remaining();
    assert!(spent >= 1, "the first listing is counted");
    let _ = s.sync();
    assert_eq!(5000 - github.remaining(), spent, "the second costs nothing");
    let last =
        github.requests().into_iter().rfind(|r| r.target.starts_with("/user/repos")).unwrap();
    assert!(last.if_none_match.starts_with('"'), "{last:?}");
    assert!(s.repo("site").exists());
}

/// The count the progress bar shows: every repository, `~/dotfiles` included, and nothing
/// else. What GitHub said of its list is a result, and counted it made "20 of 19".
#[test]
fn the_count_is_of_the_repositories_and_the_dotfiles_and_nothing_else() {
    let mut s = Sandbox::new();
    let _ = s.repository("app");
    s.upstream("dotfiles");
    s.git(&s.home(), &["clone", "--quiet", &s.remote("dotfiles").to_string_lossy(), "dotfiles"]);
    let github = FakeGitHub::start("dev", vec![hosted(&s, "dev", "site")]);
    signed_in(&mut s, &github);
    github.set_remaining(0);

    let (results, events) = s.sync_events(&s.options());
    let mut tally = devbox_sync::Tally::default();
    for event in &events {
        let _ = tally.see(event);
    }
    assert_eq!(summary(&results).len(), 3, "{results:?}");
    assert_eq!((tally.done, tally.total), (2, 2), "{events:?}");

    github.set_remaining(5000);
    let (_, events) = s.sync_events(&s.options());
    let mut tally = devbox_sync::Tally::default();
    for event in &events {
        let _ = tally.see(event);
    }
    assert_eq!((tally.done, tally.total), (3, 3), "app, ~/dotfiles and the new site: {events:?}");
}

/// After a sync at a terminal, a repository GitHub no longer has is asked about with its size (U of
/// QA pass 3): a new private repository, the archive, deleted once its name is typed, or left,
/// which is the default. Each says its undo, and what is done is kept as a change.
#[test]
fn a_repository_github_no_longer_has_is_asked_about_with_its_size() {
    let system = devbox_core::fake::FakeSystem::new();
    system.set_env("HOME", "/home/dev");
    system.put("/home/dev/code/old/.git/HEAD", "ref: refs/heads/main\n");
    system.prints("mv", "");
    system.prints("du", "3670016\t/home/dev/code/old\n");
    system.prints("gh", "");
    system.prints("rm", "");
    let gone = devbox_sync::RepoResult {
        name: "old".to_owned(),
        status: SyncStatus::Skipped,
        detail: devbox_sync::GONE.to_owned(),
    };
    let run = |answers: &'static [&'static str]| {
        let asked = std::cell::RefCell::new(String::new());
        let next = std::cell::Cell::new(0);
        let answer = |question: &str, _: bool| {
            asked.borrow_mut().push_str(question);
            let n = next.get();
            next.set(n + 1);
            Some(answers.get(n).copied().unwrap_or_default().to_owned())
        };
        let mut out = Vec::new();
        devbox_cli::archive_gone(
            &system,
            std::path::Path::new("/home/dev/code"),
            std::slice::from_ref(&gone),
            &devbox_core::talk::Answers::new(&answer),
            &mut out,
        );
        (asked.into_inner(), String::from_utf8(out).unwrap())
    };
    let ran = |program: &str| system.ran().into_iter().filter(|c| c.program == program).count();

    let (question, _) = run(&[""]);
    for line in [
        "old is not on GitHub any more\n",
        "  Now:      /home/dev/code/old (4 MiB) is the only copy.\n",
        "/home/dev/archive/old, where sync leaves it.",
        "`devbox sync --restore old` puts it back",
        "  4. Leave it (Enter)\nWhat becomes of old? [4] ",
    ] {
        assert!(question.contains(line), "{line:?} is not in:\n{question}");
    }
    assert_eq!((ran("mv"), ran("gh"), ran("rm")), (0, 0, 0), "Enter leaves it");

    // Delete needs its name typed: anything else deletes nothing, and is said; it is asked
    // again (4Y of QA pass 4), and Enter keeps it.
    let (_, out) = run(&["3", "ol", ""]);
    assert_eq!(
        (ran("rm"), out.as_str()),
        (0, "  you typed ol, not old: nothing is deleted yet\n  old stays where it is\n")
    );
    let (_, out) = run(&["3", "ol", "old"]);
    assert_eq!(ran("rm"), 1, "the second try deletes: {out}");
    let (_, out) = run(&["3", "old"]);
    assert_eq!((ran("rm"), out.as_str()), (2, "  ✓ deleted old\n"));

    let (_, out) = run(&["2"]);
    let mv = system.ran().into_iter().find(|command| command.program == "mv").unwrap();
    assert_eq!(mv.args, ["/home/dev/code/old", "/home/dev/archive/old"]);
    assert_eq!(out, "  ✓ moved old to /home/dev/archive/old\n");

    let (_, out) = run(&["1"]);
    let gh = system.ran().into_iter().find(|command| command.program == "gh").unwrap();
    assert_eq!(
        gh.args,
        ["repo", "create", "old", "--private", "--source", "/home/dev/code/old", "--push"]
    );
    assert_eq!(out, "  ✓ pushed old to a new private repository\n");
}

/// `devbox sync --restore NAME` puts an archived repository back, and is the archive's undo.
#[test]
fn an_archived_repository_is_put_back_by_its_name() {
    let system = devbox_core::fake::FakeSystem::new();
    system.set_env("HOME", "/home/dev");
    system.put("/home/dev/archive/old/.git/HEAD", "ref: refs/heads/main\n");
    system.prints("mv", "");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code =
        devbox_cli::run_on(&system, ["devbox", "sync", "--restore", "old"], &mut out, &mut err);
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    let mv = system.ran().into_iter().find(|command| command.program == "mv").unwrap();
    assert_eq!(mv.args, ["/home/dev/archive/old", "/home/dev/code/old"]);
    assert_eq!(String::from_utf8(out).unwrap(), "✓ old is back in /home/dev/code/old\n");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code =
        devbox_cli::run_on(&system, ["devbox", "sync", "--restore", "other"], &mut out, &mut err);
    assert_ne!(code, std::process::ExitCode::SUCCESS);
}
