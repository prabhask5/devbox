//! `devbox status` in the VM, versions, whether DevRex runs, the last sync and maintenance, and what keeps the VM awake.

use std::process::ExitCode;
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::fake::FakeSystem;
use devbox_core::system::{Command, Output};

const STATE: &str = "/home/dev/.local/state/devbox";

fn vm() -> FakeSystem {
    let system = FakeSystem::new();
    system.set_env("HOME", "/home/dev");
    // What makes it the VM: devbox's root helper, and no host config.
    system.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
    system.put("/proc/uptime", "120.00 200.00\n");
    // The VM is in New York, as `devbox up` gives it the host's zone: every time is shown in
    // it, never in UTC.
    system.put("/etc/timezone", "America/New_York\n");
    let zone = std::fs::read(devbox_tests::repo("tests/fixtures/zone/New_York")).unwrap();
    system.put("/usr/share/zoneinfo/America/New_York", zone);
    system.put(
        "/proc/1/stat",
        "1 (systemd) S 0 1 1 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 1 1000 100\n",
    );
    system.program("dpkg-query", |c: &Command| {
        let version = match c.args[2].as_str() {
            "rex" => "1.0.1",
            "code-server" => "4.104.1",
            _ => return None,
        };
        Some(Output { code: Some(0), stdout: version.as_bytes().to_vec(), ..Output::default() })
    });
    system.program("systemctl", |c: &Command| {
        (c.args == ["--user", "is-active", "devrexd"]).then(|| Output {
            code: Some(0),
            stdout: b"active\n".to_vec(),
            ..Output::default()
        })
    });
    system.program("rex", |_| Some(Output { code: Some(0), ..Output::default() }));
    system
}

fn status(system: &FakeSystem) -> String {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(system, ["devbox", "status"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    String::from_utf8(out).unwrap()
}

#[test]
fn a_fresh_vm_says_what_it_has_and_that_nothing_ran_yet() {
    let out = status(&vm());
    assert_eq!(
        out,
        format!(
            "devbox {}, in the devbox\n  DevRex        runs\n  rex           1.0.1 (the server answers)\n  code-server   4.104.1\n  last sync     never\n  maintenance   never\n  activity      nothing keeps it awake: idle for 2m 0s\n",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[test]
fn a_devrexd_that_stopped_is_said_with_what_starts_it() {
    let system = vm();
    system.program("systemctl", |_| {
        Some(Output { code: Some(3), stdout: b"failed\n".to_vec(), ..Output::default() })
    });
    let out = status(&system);
    assert!(
        out.contains("\n  DevRex        does not run; `systemctl --user restart devrexd` starts it, and every session goes on\n"),
        "{out}"
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "status", "--json"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    let said: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(said["devrexd"], false);
}

#[test]
fn the_last_sync_and_maintenance_are_shown() {
    let system = vm();
    system.put(
        &format!("{STATE}/last-sync.json"),
        r#"{"finished_at":1790000000,"repos":[{"detail":"","name":"a","status":"current"},{"detail":"","name":"b","status":"conflict"}],"v":1}"#,
    );
    system.put(
        &format!("{STATE}/maintain.json"),
        r#"{"finished_at":1790003600,"ok":false,"steps":[{"name":"apt","ok":true,"detail":"3 upgraded"},{"name":"code-server","ok":false,"detail":"the new version did not answer: put back 4.104.1"}],"v":1}"#,
    );
    let out = status(&system);
    assert!(out.contains("  last sync     10:13 EDT · 2 repositories, 1 conflict\n"), "{out}");
    // What failed is named, with when it is tried again: "had problems" alone says neither.
    assert!(
        out.contains("  maintenance   11:13 EDT · code-server failed: the new version did not answer: put back 4.104.1. Tried again from tomorrow 11:13 EDT, at the next maintenance\n"),
        "{out}"
    );
}

#[test]
fn a_sync_that_failed_is_shown_with_the_last_one_that_succeeded() {
    let system = vm();
    system.put(
        &format!("{STATE}/last-sync.json"),
        r#"{"error":"example: could not fetch","finished_at":1790000000,"ok_at":1789990000,"repos":[{"detail":"","name":"a","status":"current"}],"tried_at":1790003600,"v":1}"#,
    );
    let out = status(&system);
    assert!(
        out.contains("  last sync     11:13 EDT · failed: example: could not fetch (last success 07:26 EDT)\n"),
        "{out}"
    );
    let (mut json, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "status", "--json"], &mut json, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["sync"]["error"], "example: could not fetch", "{json}");
    assert_eq!(json["sync"]["ok_at"], 1_789_990_000, "{json}");
}

#[test]
fn kits_and_problems_of_the_dotfiles_are_shown_only_when_there_are_some() {
    let system = vm();
    system.put(
        &format!("{STATE}/kits.json"),
        r#"{"kits":[{"name":"standards","source":"github:someone/standards","version":"0123456789ab","problem":null,"summary":"instructions, 1 skill (repo-standards), 1 hook"},{"name":"other","source":"github:someone/other@v1","version":null,"problem":"it has not been fetched yet","summary":"nothing"}]}"#,
    );
    system.put(
        &format!("{STATE}/dotfiles-check"),
        "bashrc: bash cannot read it\ngitconfig: git cannot read it\n",
    );
    let out = status(&system);
    assert!(
        out.ends_with("  kits          standards 0123456789ab (github:someone/standards): instructions, 1 skill (repo-standards), 1 hook\n                other not fetched (github:someone/other@v1): nothing; it has not been fetched yet\n  dotfiles      ✗ bashrc: bash cannot read it (and 1 more): devbox dotfiles check\n"),
        "{out}"
    );
    let (mut json, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "status", "--json"], &mut json, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["kits"][1]["problem"], "it has not been fetched yet");
    assert_eq!(json["dotfiles"]["problems"][1], "gitconfig: git cannot read it");
}

/// What a sync kept from `~/dotfiles` before making it the default branch again is named, with
/// the command that shows it, for the 30 days it is kept; without it nothing changes.
#[test]
fn what_a_sync_kept_from_the_dotfiles_is_named_with_its_command() {
    let system = vm();
    let before = status(&system);
    assert!(!before.contains("dotfiles"), "{before}");
    let line = "~/dotfiles, 2026-12-10T03:00:00Z: kept 1 local commit in refs/devbox-sync/backup-1790000000 (`git -C ~/dotfiles log -p refs/devbox-sync/backup-1790000000`)";
    system.put(&format!("{STATE}/dotfiles-kept.txt"), format!("1790000000\t{line}\n"));
    let out = status(&system);
    // The time the record keeps in UTC is shown local.
    let shown = line.replace("2026-12-10T03:00:00Z", "2026-12-09 22:00 EST");
    assert!(out.ends_with(&format!("  dotfiles      {shown}\n")), "{out}");
    // Several: the latest, and how many more, on one line; in full they would fill the screen.
    let latest = line.replace("1790000000", "1790086400").replace("2026-12-10", "2026-12-11");
    system.put(
        &format!("{STATE}/dotfiles-kept.txt"),
        format!("1790000000\t{line}\n1790000100\t{line}\n1790086400\t{latest}\n"),
    );
    let several = status(&system);
    assert!(
        several.ends_with(&format!(
            "  dotfiles      3 kept in the last 30 days; the latest: {}\n",
            latest.replace("2026-12-11T03:00:00Z", "2026-12-10 22:00 EST")
        )),
        "{several}"
    );
    let (mut json, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "status", "--json"], &mut json, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["dotfiles"]["kept"][0], line);
}

/// GitHub's allowance is shown only while less than a tenth of it is left and until it is whole
/// again: agents polling CI can use it up, and then a sync cannot look.
#[test]
fn githubs_allowance_is_shown_when_little_of_it_is_left() {
    let system = vm();
    let rate = |remaining: u64, reset: i64| {
        system.put(
            &format!("{STATE}/github-rate.json"),
            format!(r#"{{"limit":5000,"remaining":{remaining},"reset":{reset}}}"#),
        );
    };
    let now: i64 = 1_790_000_000;
    system.set_now(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000));
    let reset = now + 1800;

    rate(4000, reset);
    assert!(!status(&system).contains("GitHub"), "plenty left");
    rate(0, now - 60);
    assert!(!status(&system).contains("GitHub"), "whole again since");

    rate(0, reset);
    let out = status(&system);
    let line = "  GitHub API    GitHub's API limit is used up until 10:43 EDT (0 of 5000 left)\n";
    assert!(out.contains(line), "{out}");
    rate(320, reset);
    let out = status(&system);
    assert!(out.contains("(320 of 5000 left)\n"), "{out}");

    let (mut json, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "status", "--json"], &mut json, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["github"]["remaining"], 320, "{json}");
}

/// In the VM, `awake` and `status` say a sleep under way as the gateway said it with `devbox busy
/// --sleeping`, moved on by the time since, and stop saying it once that is a minute old: the VM
/// is back from the sleep, its clock well past.
#[test]
fn in_the_vm_a_sleep_under_way_is_said_until_it_is_over() {
    const NOW: u64 = 1_790_000_000;
    let system = vm();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let _ = devbox_cli::run_on(&system, args.iter().copied(), &mut out, &mut err);
        String::from_utf8(out).unwrap()
    };
    let _ = run(&["devbox", "busy", "--json", "--sleeping", "saving:40000:90000"]);
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + 10));
    let awake = run(&["devbox", "awake"]);
    assert!(
        awake.contains("going to sleep now: saving its memory, 50s of about 1m 30s"),
        "{awake}"
    );
    let status = run(&["devbox", "status"]);
    assert!(
        status.contains("going to sleep now: saving its memory, 50s of about 1m 30s"),
        "{status}"
    );

    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + 3600));
    let awake = run(&["devbox", "awake"]);
    assert!(!awake.contains("going to sleep"), "back from the sleep: {awake}");

    // A gateway that says no sleep is under way: forgotten at once.
    let _ = run(&["devbox", "busy", "--json", "--sleeping", "saving:1000"]);
    let _ = run(&["devbox", "busy", "--json"]);
    assert!(!run(&["devbox", "awake"]).contains("going to sleep"));
}

/// In the VM, `devbox archive` lists `~/archive` (a repository GitHub no longer has, a branch
/// kept in a bundle) and the dotfiles' archives, with each one's undo; status shows its size;
/// `archive clean --older-than` removes only what is older, once `delete` is typed, and each
/// removal is in `devbox log`.
#[test]
fn the_vms_archive_is_listed_and_emptied_once_delete_is_typed() {
    let system = vm();
    let home = "/home/dev";
    system.put(&format!("{home}/archive/old-app/.git/HEAD"), "ref: refs/heads/main\n");
    system.put(&format!("{home}/archive/feed-fix-1789000000.bundle"), "FAKE");
    system.put(&format!("{home}/.local/state/devbox/dotfiles-kept/1780000000.tar.gz"), "FAKE");
    system.program("du", |_: &Command| {
        Some(Output { code: Some(0), stdout: b"2097152\t.\n".to_vec(), ..Output::default() })
    });
    // The repository was archived on 2026-09-21; the clock says 2026-09-21 too.
    system.program("stat", |_: &Command| {
        Some(Output { code: Some(0), stdout: b"1790000000\n".to_vec(), ..Output::default() })
    });
    system.prints("rm", "");
    let answers = std::sync::Arc::new(std::sync::Mutex::new(vec!["delete"]));
    let left = std::sync::Arc::clone(&answers);
    system.program("sh", move |c: &Command| {
        c.args.iter().any(|a| a.contains("/dev/tty")).then(|| Output {
            code: Some(0),
            // Whether there is a terminal is asked without a question.
            stdout: (c.args.len() > 2)
                .then(|| left.lock().unwrap().pop())
                .flatten()
                .unwrap_or_default()
                .as_bytes()
                .to_vec(),
            ..Output::default()
        })
    });
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = devbox_cli::run_on(
            &system,
            std::iter::once("devbox").chain(args.iter().copied()),
            &mut out,
            &mut err,
        );
        assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
        String::from_utf8(out).unwrap()
    };

    let out = run(&["archive"]);
    for said in [
        "The archive holds 6 MiB in 3 things:",
        "A repository GitHub no longer has:\n  /home/dev/archive/old-app (2 MiB, ",
        "needed by putting it back: `devbox undo` with the number its change has in `devbox log clean`, or `devbox sync --restore old-app`",
        "A branch GitHub deleted, kept in a bundle:\n  /home/dev/archive/feed-fix-1789000000.bundle (2 MiB, ",
        "needed by bringing them back: `tar -xzf /home/dev/.local/state/devbox/dotfiles-kept/1780000000.tar.gz -C ~/dotfiles`",
    ] {
        assert!(out.contains(said), "{said:?} is not in:\n{out}");
    }
    assert!(!out.contains(" UTC"), "local times: {out}");
    assert!(
        status(&system).contains("  archive       6 MiB in 3 things (`devbox archive` lists them, `devbox archive clean` empties it)"),
        "{}",
        status(&system)
    );
    let json: serde_json::Value = serde_json::from_str(&run(&["archive", "--json"])).unwrap();
    assert_eq!(json["total_bytes"], 3 * 2_097_152);

    // Older than 30 days: the bundle (2026-09-10) and the dotfiles' archive (2026-05-28).
    let out = run(&["archive", "clean", "--older-than", "10d"]);
    assert!(
        out.starts_with("To remove from the archive kept more than 10 days ago, 4 MiB:\n"),
        "{out}"
    );
    assert!(out.contains("\n✓ removed 2 of 2 from the archive, freeing 4 MiB\n"), "{out}");
    let removed: Vec<String> = system
        .ran()
        .iter()
        .filter(|c| c.program == "rm")
        .map(|c| c.args.last().unwrap().clone())
        .collect();
    assert_eq!(
        removed,
        [
            "/home/dev/archive/feed-fix-1789000000.bundle",
            "/home/dev/.local/state/devbox/dotfiles-kept/1780000000.tar.gz"
        ]
    );
    let kept = devbox_core::kept::read(
        &system,
        std::path::Path::new("/home/dev/.local/state/devbox/changes.jsonl"),
    );
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!(kept[0].change.what, "the archive: /home/dev/archive/feed-fix-1789000000.bundle");
    assert_eq!(kept[0].change.by, "devbox archive clean");
}

/// A bundle or a dotfiles archive whose name has no time devbox wrote goes by the file's own
/// date, never by a number in its name read as a time in 1970.
#[test]
fn an_archive_name_without_a_time_goes_by_the_files_date() {
    let system = vm();
    system.put("/home/dev/archive/notes-feature-20261201-0912.bundle", "FAKE");
    system.put("/home/dev/.local/state/devbox/dotfiles-kept/fix-2210.tar.gz", "FAKE");
    system.program("du", |_: &Command| {
        Some(Output { code: Some(0), stdout: b"1024\t.\n".to_vec(), ..Output::default() })
    });
    system.program("stat", |_: &Command| {
        Some(Output { code: Some(0), stdout: b"1790000000\n".to_vec(), ..Output::default() })
    });
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "archive"], &mut out, &mut err);
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    assert!(!out.contains("1970") && !out.contains("date not known"), "{out}");
    // The clock is the files' own day: their time alone, in the zone.
    assert_eq!(out.matches("1 KiB, 10:13 EDT)").count(), 2, "{out}");
}
