//! A repository that takes long: the others don't wait for it, and one that is too big to fetch whole
//! has the branches fetched that are here.

use std::time::{Duration, Instant};

use devbox_sync::{Event, Step, SyncStatus};
use devbox_tests::sandbox::Sandbox;

/// A `git` that is slow at what `slow` says (a shell pattern for its directory and arguments), and
/// writes down every fetch.
fn slow_git(s: &Sandbox, slow: &str, seconds: u32) {
    let git = std::env::split_paths(&std::env::var("PATH").unwrap())
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
        .unwrap();
    s.program(
        "git",
        &format!(
            "case \"$(basename \"$PWD\") $*\" in\n*fetch*|*ls-remote*) echo \"$(basename \"$PWD\") $*\" >> '{log}' ;;\nesac\ncase \"$(basename \"$PWD\") $*\" in\n{slow}) sleep {seconds} ;;\nesac\nexec '{git}' \"$@\"",
            log = s.root().join("fetches").display(),
            git = git.display(),
        ),
    );
}

fn fetches(s: &Sandbox) -> Vec<String> {
    let log = s.root().join("fetches");
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    text.lines().map(str::to_owned).collect()
}

#[test]
fn no_repository_waits_for_a_slow_one() {
    let mut s = Sandbox::new();
    for name in ["a-slow", "one", "three", "two"] {
        s.repository(name);
        s.push_upstream(name, "main", "new.txt", "new\n");
    }
    slow_git(&s, "'a-slow fetch'*", 3);
    s.system.at_once = 3;
    let began = Instant::now();
    let (mut names, mut seen) = (Vec::new(), Vec::new());
    let results = devbox_sync::sync_steps(&s.system, &s.options(), &mut |step| match step {
        Step::Names(all) => names.clone_from(all),
        Step::Event(Event::Begin(name)) => seen.push((format!("{name} begins"), began.elapsed())),
        Step::Event(Event::Repo(done)) => {
            assert_eq!((done.status, done.commits()), (SyncStatus::Updated, 1), "{done:?}");
            seen.push((done.name.clone(), began.elapsed()));
        }
        _ => {}
    })
    .unwrap();

    // Each is said to begin when it does, and is done when it is: the slow one last of all.
    assert_eq!(names, ["a-slow", "one", "three", "two"]);
    assert_eq!(seen.last().unwrap().0, "a-slow");
    assert!(
        seen.iter()
            .filter(|(what, _)| !what.starts_with("a-slow"))
            .all(|(_, at)| { *at < Duration::from_secs(3) }),
        "{seen:?}"
    );
    for name in &names {
        let place = |what: &str| seen.iter().position(|(at, _)| at == what).unwrap();
        assert!(place(&format!("{name} begins")) < place(name), "{seen:?}");
    }
    // What is returned has them in their order all the same.
    let order: Vec<&str> = results.iter().map(|result| result.name.as_str()).collect();
    assert_eq!(order, ["a-slow", "one", "three", "two"]);
}

#[test]
fn one_too_big_to_fetch_whole_has_its_own_branches_kept_current() {
    let mut s = Sandbox::new();
    let dir = s.repository("pictures");
    for branch in ["work", "gone"] {
        s.git(&dir, &["checkout", "--quiet", "-b", branch]);
        s.git(&dir, &["push", "--quiet", "-u", "origin", branch]);
    }
    s.git(&dir, &["checkout", "--quiet", "work"]);
    let bare = s.remote("pictures");
    s.git(&bare, &["branch", "somebody-elses", "main"]);
    s.git(&bare, &["branch", "-D", "gone"]);
    s.push_upstream("pictures", "main", "new.txt", "new\n");
    s.push_upstream("pictures", "work", "more.txt", "more\n");
    slow_git(&s, "*'fetch --all'*", 20);
    s.system.longest = Some(Duration::from_millis(1500));

    let began = Instant::now();
    let done = s.sync_one("pictures");
    assert!(began.elapsed() < Duration::from_secs(12), "{:?}", began.elapsed());
    assert_eq!(done.status, SyncStatus::Updated, "{done:?}");
    assert!(done.detail.starts_with("pulled "), "{done:?}");
    assert!(done.detail.ends_with("only the branches you have here are kept current"), "{done:?}");
    assert!(dir.join("more.txt").exists());
    let there =
        s.git(&dir, &["for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin"]);
    let there: Vec<&str> = there.lines().filter(|name| *name != "HEAD").collect();
    assert_eq!(there, ["main", "work"], "the default branch too, and what GitHub deleted is gone");
    assert_eq!(
        s.git(&dir, &["log", "-1", "--format=%s", "origin/main"]),
        s.git(&bare, &["log", "-1", "--format=%s", "main"])
    );
    assert!(fetches(&s).iter().any(|fetch| fetch.contains("--all")));

    // The next syncs don't try all of it again for a day: that would be a minute each time.
    s.system.now += Duration::from_hours(23);
    assert_eq!(s.sync_one("pictures").status, SyncStatus::Current);
    assert!(!fetches(&s).iter().any(|fetch| fetch.contains("--all")));

    // A day later it does, and with an answer in time everything is as with any other.
    s.system.now += Duration::from_hours(2);
    slow_git(&s, "never", 0);
    s.system.longest = None;
    let done = s.sync_one("pictures");
    assert!(!done.detail.contains("too big"), "{done:?}");
    assert!(s.git(&dir, &["branch", "-r"]).contains("somebody-elses"));
    s.system.now += Duration::from_mins(1);
    fetches(&s);
    s.sync();
    assert!(fetches(&s).iter().any(|fetch| fetch.contains("--all")));
}

#[test]
fn one_that_does_not_answer_at_all_says_so() {
    let mut s = Sandbox::new();
    s.repository("silent");
    slow_git(&s, "*fetch*|*ls-remote*", 20);
    s.system.longest = Some(Duration::from_millis(400));
    let done = s.sync_one("silent");
    assert_eq!(done.status, SyncStatus::Error, "{done:?}");
    assert!(done.detail.contains("no answer within 60 s"), "{done:?}");
}
