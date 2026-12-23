//! `devbox wake`, which the gateway runs in the VM as it wakes: the clock, then the sync of the
//! wake or the results of the one already running. Its `--json` lines are held to
//! `tests/fixtures/contracts/`, which the gateway's tests read too.

use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devbox_core::fake::FakeSystem;
use devbox_core::system::Output;

const HOME: &str = "/home/dev";
const STATE: &str = "/home/dev/.local/state/devbox";

/// A VM whose clock says `vm_time` and that has nothing to sync.
fn vm(vm_time: u64) -> FakeSystem {
    let system = FakeSystem::new();
    system.set_env("HOME", HOME);
    system.set_now(UNIX_EPOCH + Duration::from_secs(vm_time));
    system.put(&format!("{HOME}/code/.keep"), "");
    system
}

fn wake(system: &FakeSystem, args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let all: Vec<&str> = ["devbox", "wake"].iter().chain(args).copied().collect();
    let code = devbox_cli::run_on(system, all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn sets_clock(system: &FakeSystem) -> Vec<String> {
    system.ran().iter().filter(|c| c.program == "sudo").map(|c| c.args.join(" ")).collect()
}

#[test]
fn a_clock_left_behind_by_a_restore_is_set_to_the_hosts_time() {
    let system = vm(1_790_000_000);
    system.program("sudo", |_| Some(Output { code: Some(0), ..Output::default() }));
    let (code, out, err) = wake(&system, &["--json", "--now", "1790000060"]);
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(out, devbox_tests::read("tests/fixtures/contracts/wake.synced.jsonl"));
    assert_eq!(sets_clock(&system), ["-n /usr/local/sbin/devbox-set-clock 1790000060"]);
}

#[test]
fn a_clock_that_is_right_is_left_alone() {
    let system = vm(1_790_000_000);
    let (code, out, _) = wake(&system, &["--now", "1790000001"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.starts_with("clock: right\nSyncing 0 repositories in /home/dev/code\n"), "{out}");
    assert_eq!(sets_clock(&system), [] as [std::string::String; 0]);
    // Without the host's time there is nothing to compare with.
    let (_, out, _) = wake(&system, &[]);
    assert!(out.starts_with("clock: not checked (no --now)\n"), "{out}");
}

#[test]
fn a_clock_that_cannot_be_set_is_reported_and_the_sync_still_runs() {
    let system = vm(1_790_000_000);
    system.program("sudo", |_| {
        Some(Output {
            code: Some(1),
            stderr: b"sudo: a password is required\n".to_vec(),
            ..Output::default()
        })
    });
    let (code, out, _) = wake(&system, &["--json", "--now", "1790000600"]);
    assert_eq!(code, ExitCode::SUCCESS);
    let first: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    assert_eq!(
        first,
        serde_json::json!({"drift_ms": 600_000, "error": "sudo: a password is required", "fixed": false, "type": "clock", "v": 1})
    );
    assert!(out.ends_with("\"type\":\"result\",\"v\":1}\n"), "{out}");
}

#[test]
fn a_sync_that_runs_already_is_waited_for_and_its_results_reported() {
    let system = vm(1_790_000_000);
    // Another sync holds the lock: the process runs.
    system.put(&format!("{STATE}/sync.lock"), "4321\n");
    system.put("/proc/4321/stat", "4321 (devbox) S 1 4321 4321 0 -1\n");
    system.put(
        &format!("{STATE}/last-sync.json"),
        r#"{"finished_at":1790000000,"repos":[{"detail":"2 new commits","name":"api","status":"updated"},{"detail":"your 1 unpushed commit conflicts with 2 upstream commits; left exactly as it was","name":"web","status":"conflict"}],"v":1}"#,
    );
    let started = SystemTime::now();
    let (code, out, _) = wake(&system, &["--json"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(
        started.elapsed().unwrap() < Duration::from_secs(5),
        "the fake clock moves, not the real one"
    );
    // It waited (until the sync could no longer be running) and then said what that sync did.
    let out = out.replace(r#""took_ms":900250"#, r#""took_ms":0"#);
    assert_eq!(out, devbox_tests::read("tests/fixtures/contracts/wake.joined.jsonl"));
    assert_eq!(
        system.text(&format!("{STATE}/sync.lock")).as_deref(),
        Some("4321\n"),
        "not its lock to take"
    );
}

#[test]
fn a_lock_left_by_a_sync_that_died_is_taken_over() {
    let system = vm(1_790_000_000);
    system.put(&format!("{STATE}/sync.lock"), "4321\n");
    let (code, out, _) = wake(&system, &["--json"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(!out.contains("joined"), "{out}");
    assert_eq!(system.text(&format!("{STATE}/sync.lock")), None, "released when done");
    let saved: serde_json::Value =
        serde_json::from_str(&system.text(&format!("{STATE}/last-sync.json")).unwrap()).unwrap();
    assert_eq!(saved["repos"], serde_json::json!([]));
    assert_eq!(saved["finished_at"], 1_790_000_000);
}

#[test]
fn devbox_sync_takes_the_same_lock_and_lists_the_repositories() {
    let system = vm(1_790_000_000);
    for repo in ["api", "web"] {
        system.put(&format!("{HOME}/code/{repo}/.git/HEAD"), "ref: refs/heads/main\n");
    }
    system.put(&format!("{HOME}/code/notes/readme"), "not a repository\n");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "sync", "--list"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(String::from_utf8(out).unwrap(), "api\nweb\n");
    let mut out = Vec::new();
    let code =
        devbox_cli::run_on(&system, ["devbox", "sync", "--list", "--json"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "{\"repos\":[{\"name\":\"api\",\"path\":\"/home/dev/code/api\"},{\"name\":\"web\",\"path\":\"/home/dev/code/web\"}],\"v\":1}\n"
    );
}
