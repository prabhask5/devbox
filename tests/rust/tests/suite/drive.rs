//! What the devbox's sleeps cost the drive they are written to: `status`'s Drive and Sleeps lines,
//! `doctor`'s check, and the note `devbox update` makes each night. The longer idle time of a day
//! of many sleeps is the gateway's: `tests/go/gateway/writes_test.go`.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use devbox_core::fake::FakeSystem;
use devbox_core::system::{Command, System};
use devbox_tests::hosts::{dokploy, printed};
use serde_json::{Value, json};

const GIB: u64 = 1 << 30;

fn devbox(system: &FakeSystem, args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let all = std::iter::once("devbox").chain(args.iter().copied());
    let code = devbox_cli::run_on(system, all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn now(system: &FakeSystem) -> i64 {
    let since = system.now().duration_since(std::time::UNIX_EPOCH).unwrap();
    i64::try_from(since.as_secs()).unwrap()
}

/// What the drive says of itself: percent worn and terabytes written, after 8000 hours.
type Says = Arc<Mutex<(u64, f64)>>;

/// A devbox whose pool is a file on `/dev/nvme0n1p2`.
fn server(worn: u64, tera: f64) -> (FakeSystem, Says) {
    let system = dokploy();
    let up =
        ["up", "--domain", "example.com", "--wake-password-file", "/run/secrets/wake", "--yes"];
    assert_eq!(devbox(&system, &up).0, ExitCode::SUCCESS);
    system.incus(|incus| {
        incus.pool_source = Some("/var/lib/incus/disks/default.img".to_owned());
    });
    system.program("findmnt", |_: &Command| printed("/dev/nvme0n1p2[/@]\n"));
    system.program("lsblk", |command: &Command| {
        assert_eq!(command.args.last().map(String::as_str), Some("/dev/nvme0n1p2"));
        printed("nvme0n1p2 part\nnvme0n1 disk\n")
    });
    let says: Says = Arc::new(Mutex::new((worn, tera)));
    let of = Arc::clone(&says);
    system.program("smartctl", move |command: &Command| {
        assert!(command.args.iter().any(|arg| arg == "--nocheck=standby"), "a disk that sleeps is woken");
        let (worn, tera) = *of.lock().unwrap();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let units = (tera * 1e12 / 512_000.0) as u64;
        printed(
            &json!({
                "nvme_smart_health_information_log": {"percentage_used": worn, "data_units_written": units},
                "power_on_time": {"hours": 8000},
            })
            .to_string(),
        )
    });
    (system, says)
}

/// How worn the drive is, what was written to it, and how long it lasts at the rate of its life.
#[test]
fn status_says_how_worn_the_drive_is_and_how_long_it_lasts() {
    let (system, says) = server(6, 31.25);
    let (_, out, _) = devbox(&system, &["status"]);
    // 31.25 TB at 6.5% is 481 in all; 93.75 GB a day leaves 13 years.
    assert!(out.contains("\n  Drive       nvme0n1: 6% worn, 31.2 TB written; at this rate it lasts about 13 years more\n"), "{out}");
    let (_, out, _) = devbox(&system, &["status", "--json"]);
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["drive"]["wornPercent"], 6);
    assert_eq!(report["drive"]["yearsLeft"], 13.1);

    // Not worn by a whole percent: nothing to work it out from.
    *says.lock().unwrap() = (0, 0.4);
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(out.contains("\n  Drive       nvme0n1: 0% worn, 0.4 TB written\n"), "{out}");
}

/// Where nothing can be read, nothing is said.
#[test]
fn a_drive_that_says_nothing_has_no_line() {
    let (system, _) = server(6, 31.0);
    system.program("smartctl", |_: &Command| printed("{\"smartctl\": {\"exit_status\": 2}}"));
    assert!(!devbox(&system, &["status"]).1.contains("  Drive  "));
    // A zpool names no disk.
    let (system, _) = server(6, 31.0);
    system.incus(|incus| incus.pool_source = Some("tank".to_owned()));
    assert!(!devbox(&system, &["status"]).1.contains("  Drive  "));
    assert!(!devbox(&dokploy(), &["status"]).1.contains("  Drive  "));
}

/// `devbox update` notes each night what was written, and the rate is measured from a note of a
/// week ago: a server that writes more than it used to is told so.
#[test]
fn the_rate_is_what_was_written_since_a_note_of_a_week_ago() {
    let (system, says) = server(6, 31.25);
    let notes = |system: &FakeSystem| -> Vec<Value> {
        system
            .text("/var/lib/devbox/drive.json")
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|kept| kept["notes"].as_array().cloned())
            .unwrap_or_default()
    };
    let (_, out, _) = devbox(&system, &["update", "--yes"]);
    let kept = notes(&system);
    assert_eq!(kept.len(), 1, "{kept:?}\n{out}");
    assert_eq!((&kept[0]["name"], &kept[0]["worn"]), (&json!("nvme0n1"), &json!(6)));
    // Twice in a night is one note.
    let _ = devbox(&system, &["update", "--yes"]);
    assert_eq!(notes(&system).len(), 1);

    // Ten days later 5 TB more: 500 GB a day, and the drive lasts two and a half years.
    let ten_days_ago = json!({"v": 1, "notes": [{"at": now(&system) - 10 * 86_400, "name": "nvme0n1", "written": kept[0]["written"], "worn": 6}]});
    system.put("/var/lib/devbox/drive.json", ten_days_ago.to_string());
    *says.lock().unwrap() = (7, 36.25);
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(
        out.contains("nvme0n1: 7% worn, 36.2 TB written; at this rate it lasts about 2 years more"),
        "{out}"
    );

    // Within five years `doctor` says it, with the sleeps' part. None slept today here, so it is
    // not the idle time that helps.
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(out.contains("✗ The server's drive lasts — nvme0n1: 7% worn"), "{out}");
    assert!(out.contains("about 465.7 GiB is written to it a day, and the devbox's sleeps wrote about 0.0 GiB in the last day"), "{out}");
    assert!(out.contains("the devbox's sleeps are a small part of that"), "{out}");

    // Forty sleeps of 5 GiB in the last day are a large part of it.
    let slept: Vec<Value> = (0..40)
        .map(|n| json!({"at": (now(&system) - 600 * n) * 1000, "kind": "slept", "text": "asleep (memory saved): idle 5m"}))
        .collect();
    system.put("/var/lib/devbox/gateway/decisions.json", json!(slept).to_string());
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(out.contains("wrote about 200.0 GiB in the last day"), "{out}");
    assert!(
        out.contains("on the server: `devbox up --idle 10m` makes it sleep less often"),
        "{out}"
    );
}

/// What the gateway measured of the last save is what each is taken for, not the devbox's memory.
#[test]
fn the_sleeps_wrote_what_a_save_was_measured_to_write() {
    let (system, _) = server(6, 31.0);
    let slept: Vec<Value> = (0..21)
        .map(|n| json!({"at": (now(&system) - 600 * n) * 1000, "kind": "slept", "text": "asleep (memory saved): idle 5m"}))
        .collect();
    system.put("/var/lib/devbox/gateway/decisions.json", json!(slept).to_string());
    system.program("curl", |command: &Command| {
        command.args.last()?.ends_with("/__devbox/status").then(|| {
            printed(&json!({"v": 1, "lastStop": {"at": 1, "mode": "stateful", "ms": 1, "reason": "idle 5m", "wrote": 2 * GIB}}).to_string()).unwrap()
        })
    });
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(out.contains("; 21 in the last day, about 42.0 GiB written\n"), "{out}");
}

/// The Sleeps line says the longer idle time of a day whose sleeps wrote a lot.
#[test]
fn status_says_that_the_devbox_sleeps_later_today() {
    let (system, _) = server(6, 31.0);
    let slept: Vec<Value> = (0..21)
        .map(|n| json!({"at": (now(&system) - 600 * n) * 1000, "kind": "slept", "text": "asleep (memory saved): idle 5m"}))
        .collect();
    system.put("/var/lib/devbox/gateway/decisions.json", json!(slept).to_string());
    system.program("curl", |command: &Command| {
        command.args.last()?.ends_with("/__devbox/status").then(|| {
            printed(&json!({"v": 1, "sleepWrites": {"day": "2026-09-21", "bytes": 105 * GIB, "sleeps": 21, "longerIdleMs": 600_000}}).to_string()).unwrap()
        })
    });
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(out.contains("; 21 in the last day, about 105.0 GiB written; 105.0 GiB of it today, so until midnight it sleeps after 10m idle — ⚠ more than 100.0 GiB a day"), "{out}");
}
