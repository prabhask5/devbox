//! `devbox status` in the VM, as the Rex app's "Devbox status" action shows it: versions, the
//! last sync and maintenance, and what keeps the VM awake.

use std::process::ExitCode;

use devbox_core::fake::FakeSystem;
use devbox_core::system::{Command, Output};

const STATE: &str = "/home/dev/.local/state/devbox";

fn vm() -> FakeSystem {
    let system = FakeSystem::new();
    system.set_env("HOME", "/home/dev");
    // What makes it the VM: devbox's root helper, and no host config.
    system.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
    system.put("/proc/uptime", "120.00 200.00\n");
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
            "devbox {}, in the VM\n  rex           1.0.1 (the server answers)\n  code-server   4.104.1\n  last sync     never\n  maintenance   never\n  activity      idle for 2m 0s\n",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[test]
fn the_last_sync_and_maintenance_are_shown() {
    let system = vm();
    system.put(
        &format!("{STATE}/last-sync.json"),
        r#"{"finished_at":1790000000,"repos":[{"detail":"","name":"a","status":"current"},{"detail":"","name":"b","status":"conflict"}],"v":1}"#,
    );
    system.put(&format!("{STATE}/maintain.json"), r#"{"finished_at":1790003600,"ok":false,"v":1}"#);
    let out = status(&system);
    assert!(out.contains("  last sync     2026-09-21T14:13:20Z · 2 repos, 1 conflict\n"), "{out}");
    assert!(out.contains("  maintenance   2026-09-21T15:13:20Z · had problems\n"), "{out}");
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
        out.contains("  last sync     2026-09-21T15:13:20Z · failed: example: could not fetch (last success 2026-09-21T11:26:40Z)\n"),
        "{out}"
    );
    let (mut json, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "status", "--json"], &mut json, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["sync"]["error"], "example: could not fetch", "{json}");
    assert_eq!(json["sync"]["ok_at"], 1_789_990_000, "{json}");
}
