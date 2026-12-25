//! Another size for a devbox that is there (`devbox up --cpu --memory --disk`): when it is given,
//! what it is held to, how the storage pool grows with it, and that a disk is never made smaller.
//! The gateway's part, at the next sleep, is `tests/go/gateway/resize_test.go`.

use std::path::Path;
use std::process::ExitCode;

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

/// A devbox of 3 CPUs, 5 GiB and 60 GiB that runs, on a server with 6 CPUs, 16 GiB of memory (9 of
/// it available) and a pool of `pool` GiB with 20 GiB in it, 18 of them the devbox's.
fn server(pool: u64) -> FakeSystem {
    let system = dokploy();
    let up =
        ["up", "--domain", "example.com", "--wake-password-file", "/run/secrets/wake", "--yes"];
    let (code, out, err) = devbox(&system, &up);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    system.put("/sys/devices/system/cpu/online", "0-5\n");
    system.put(
        "/proc/meminfo",
        "MemTotal:       16777216 kB\nMemFree:         1000000 kB\nMemAvailable:    9437184 kB\n",
    );
    system.incus(|incus| {
        incus.pool_bytes = (pool * GIB, (pool - 20) * GIB);
        let vm = incus.instances.get_mut("devbox").unwrap();
        "Running".clone_into(&mut vm.status);
        vm.disk_used = Some(18 * GIB);
    });
    system
}

/// Makes the pool a file on a disk of `total` GiB with `free` GiB free; 30 GiB of the file are
/// written out.
fn in_a_file(system: &FakeSystem, total: u64, free: u64) {
    system.put("/var/lib/incus/disks/default.img", "");
    system.incus(|incus| {
        "btrfs".clone_into(&mut incus.pool_driver);
        incus.pool_source = Some("/var/lib/incus/disks/default.img".to_owned());
    });
    system.program("stat", move |command: &Command| {
        let blocks = |gib: u64| gib * GIB / 4096;
        match command.args.iter().find(|arg| arg.starts_with('%')).map(String::as_str) {
            Some("%s %b %B") => printed(&format!("{} {} 512\n", 100 * GIB, 30 * GIB / 512)),
            Some("%S %f") => printed(&format!("4096 {}\n", blocks(free))),
            Some("%S %b") => printed(&format!("4096 {}\n", blocks(total))),
            _ => None,
        }
    });
}

/// CPUs, memory, the disk and `size.state` of the devbox, and whether it runs.
fn size(system: &FakeSystem) -> (String, String, String, String, String) {
    system.incus(|incus| {
        let vm = &incus.instances["devbox"];
        let root = &vm.devices["root"];
        let config = |key: &str| vm.config[key].clone();
        (
            config("limits.cpu"),
            config("limits.memory"),
            root["size"].clone(),
            root["size.state"].clone(),
            vm.status.clone(),
        )
    })
}

fn is(
    cpu: &str,
    memory: &str,
    disk: &str,
    state: &str,
    status: &str,
) -> (String, String, String, String, String) {
    (cpu.to_owned(), memory.to_owned(), disk.to_owned(), state.to_owned(), status.to_owned())
}

fn asked_for(system: &FakeSystem) -> Option<Value> {
    serde_json::from_str(&system.text("/etc/devbox/resize.json")?).ok()
}

/// Without a word on when, a devbox that is there gets its new size at its next sleep: nothing of
/// it changes now, and the gateway finds the whole size, the root disk's device included.
#[test]
fn a_new_size_waits_for_the_next_sleep() {
    let system = server(200);
    let before = size(&system);
    let (code, out, err) =
        devbox(&system, &["up", "--cpu", "4", "--memory", "8GiB", "--disk", "100GiB", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains("    ~ the devbox's size: 3 CPUs, 5GiB of memory, 60GiB of disk → 4 CPUs, 8GiB of memory, 100GiB of disk; at its next sleep, which shuts it down instead of saving its memory: its terminals and agents end then\n    each sleep then writes up to 8GiB of memory to the disk\n"), "{out}");
    assert_eq!(size(&system), before);
    let ask = asked_for(&system).unwrap();
    assert_eq!(ask["said"], "4 CPUs, 8GiB of memory, 100GiB of disk");
    assert_eq!(ask["v"], 1);
    assert_eq!(
        ask["size"],
        json!({"cpu": "4", "memory": "8GiB", "root_name": "root",
            "root": {"path": "/", "pool": "default", "size": "100GiB", "size.state": "9GiB", "type": "disk"}})
    );
    assert_eq!(system.metadata(Path::new("/etc/devbox/resize.json")).unwrap().mode & 0o777, 0o640);
    assert!(system.text("/etc/devbox/devbox.toml").unwrap().contains("memory = \"8GiB\""));

    // The change is one with its undo; what it was is asked for again with it.
    let (_, log, _) = devbox(&system, &["log"]);
    let log = log.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        log.contains("undo: `devbox up --cpu 3 --memory 5GiB`; the disk stays as large as it is"),
        "{log}"
    );
    assert!(
        log.contains("changed the devbox's size (The devbox) 3 CPUs, 5GiB of memory, 60GiB of disk → 4 CPUs, 8GiB of memory, 100GiB of disk, from its next sleep on"),
        "each size once: {log}"
    );

    // `status` says what waits, and the nightly `up` leaves it as it is.
    let (_, status, _) = devbox(&system, &["status"]);
    assert!(
        status.contains(
            "its next sleep shuts it down for a new size: 4 CPUs, 8GiB of memory, 100GiB of disk"
        ),
        "{status}"
    );
    let (code, out, _) = devbox(&system, &["up", "--yes", "--keep-asleep"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert_eq!(asked_for(&system).unwrap(), ask);

    // One more thing asked for joins what waits; the size it has takes everything back.
    let (_, out, _) = devbox(&system, &["up", "--cpu", "6", "--yes"]);
    assert!(out.contains("→ 6 CPUs, 8GiB of memory, 100GiB of disk; at its next sleep"), "{out}");
    let (_, out, err) =
        devbox(&system, &["up", "--cpu", "3", "--memory", "5GiB", "--disk", "60GiB", "--yes"]);
    assert!(out.contains("    - the size asked for at the devbox's next sleep: it stays as it is, 3 CPUs, 5GiB of memory, 60GiB of disk\n"), "{out}{err}");
    assert_eq!(asked_for(&system), None);
    let (_, log, _) = devbox(&system, &["log"]);
    let log = log.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        log.contains("waiting for its next sleep → taken back")
            && log.contains("because you asked for the size it has"),
        "{log}"
    );

    // Once the gateway has dealt with it, nothing waits any more.
    let (code, out, _) = devbox(&system, &["up", "--cpu", "4", "--yes"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    let asked = asked_for(&system).unwrap()["asked"].clone();
    system.put("/var/lib/devbox/gateway/resized.json", json!({"v": 1, "asked": asked}).to_string());
    let (_, status, _) = devbox(&system, &["status"]);
    assert!(!status.contains("its next sleep shuts it down"), "{status}");
}

/// `--now` restarts a devbox that runs, wakes and shuts down one that sleeps, whose memory would
/// be lost otherwise, and starts nothing that was off.
#[test]
fn now_gives_the_size_at_once_and_loses_no_saved_memory() {
    let args = ["up", "--cpu", "4", "--memory", "8GiB", "--now", "--yes"];
    let system = server(200);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains(
            "; it is shut down for that and started again: its terminals and agents end\n"
        ),
        "{out}"
    );
    assert_eq!(size(&system), is("4", "8GiB", "60GiB", "9GiB", "Running"));
    assert_eq!(asked_for(&system), None);

    let system = server(200);
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        "Stopped".clone_into(&mut vm.status);
        vm.stateful = true;
    });
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains("; it is woken and shut down for that: its terminals and agents end, and its next wake boots it\n"), "{out}");
    assert_eq!(size(&system).1, "8GiB");
    assert!(
        !system.incus(|incus| incus.instances["devbox"].lost_memory),
        "its memory was thrown away"
    );

    // Off, with nothing saved: at once, whatever was said of when.
    let system = server(200);
    system.incus(|incus| {
        "Stopped".clone_into(&mut incus.instances.get_mut("devbox").unwrap().status);
    });
    let (code, out, _) = devbox(&system, &["up", "--cpu", "4", "--yes"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(out.contains("; its next wake boots it with that\n"), "{out}");
    assert_eq!(size(&system).0, "4");
}

/// A devbox that never sleeps has no next sleep: it is said, with the flag that does it.
#[test]
fn a_devbox_that_never_sleeps_needs_now() {
    let system = server(200);
    let config = system.text("/etc/devbox/devbox.toml").unwrap();
    system.put("/etc/devbox/devbox.toml", config.replace("mode = \"stateful\"", "mode = \"off\""));
    let (code, _, err) = devbox(&system, &["up", "--cpu", "4", "--yes"]);
    assert_eq!(code, ExitCode::from(2));
    assert!(err.contains("the devbox never sleeps") && err.contains("add --now"), "{err}");
    assert_eq!(devbox(&system, &["up", "--cpu", "4", "--now", "--yes"]).0, ExitCode::SUCCESS);
    assert_eq!(size(&system).0, "4");
}

/// At a terminal it is asked when, and Enter ends nothing now.
#[test]
fn at_a_terminal_it_asks_whether_to_restart_now() {
    for (answer, now) in [("", false), ("y", true)] {
        let system = server(200);
        system.program("sh", move |command: &Command| {
            let question = command.args.last()?;
            command.args.get(1)?.contains("/dev/tty").then(|| {
                let said = if question.contains("Restart it now for that?") { answer } else { "y" };
                printed(said).unwrap()
            })
        });
        let (code, out, err) = devbox(&system, &["up", "--cpu", "4"]);
        assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
        assert_eq!((size(&system).0 == "4", asked_for(&system).is_some()), (now, !now), "{out}");
    }
}

/// What the server cannot give, or what would lose something, is refused before anything changes,
/// with what fits.
#[test]
fn a_size_the_server_has_no_room_for_is_refused_with_what_fits() {
    for (args, why) in [
        (
            &["--disk", "40GiB"][..],
            "--disk 40GiB: the devbox's disk is 60GiB already, and a disk is never made smaller. Leave --disk out, or give a larger one.",
        ),
        (&["--cpu", "8"], "--cpu 8: this server has 6."),
        (&["--cpu", "0"], "--cpu 0: a devbox needs one at least."),
        // 9 GiB available and the devbox's 5, less 1 for the server.
        (
            &["--memory", "14GiB"],
            "--memory 14GiB: this server has 16.0 GiB in all, and its own programs leave 13GiB for the devbox. Give at most that.",
        ),
        (&["--memory", "lots"], "--memory lots is not a size devbox understands"),
        (&["--disk", "big"], "--disk big: give the size in whole GiB, like 100GiB, or auto."),
        (
            &["--disk", "500GiB"],
            "--disk 500GiB with 5GiB of memory does not fit into the storage pool default (200.0 GiB).",
        ),
    ] {
        let system = server(200);
        let before = system.files();
        let mut all = vec!["up"];
        all.extend(args);
        all.push("--yes");
        let (code, out, err) = devbox(&system, &all);
        assert_eq!(code, ExitCode::from(2), "{args:?}: {out}");
        assert!(err.contains(why), "{args:?}: {err}");
        assert_eq!(system.files(), before, "{args:?}");
    }
    // Memory the devbox has already is its own: 13 GiB fits while it runs, and not while it sleeps.
    let system = server(200);
    assert_eq!(devbox(&system, &["up", "--memory", "13GiB", "--yes"]).0, ExitCode::SUCCESS);
    let system = server(200);
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        "Stopped".clone_into(&mut vm.status);
        vm.stateful = true;
    });
    assert!(devbox(&system, &["up", "--memory", "13GiB", "--yes"]).2.contains("leave 8GiB"));
}

/// A pool that is a file grows with the disk, in the plan and with its own change; what is in it,
/// the disk with a tenth more, the saved memory and a day of building fit then.
#[test]
fn the_pools_file_grows_when_the_disk_does_not_fit() {
    let system = server(100);
    in_a_file(&system, 500, 400);
    let (code, out, err) = devbox(&system, &["up", "--disk", "150GiB", "--now", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    // 2 GiB of others, 165 for the disk, 6 for the memory, 10 to build: 183, by steps of 5.
    assert!(out.contains("    ~ the storage pool default: 100.0 GiB → 185GiB, so that the devbox's disk can fill; its file takes room on the server's disk only as it does\n"), "{out}");
    assert_eq!(system.incus(|incus| incus.pool_bytes.0), 185 * GIB);
    // On btrfs twice the disk is reserved.
    assert_eq!(size(&system), is("3", "5GiB", "150GiB", "300GiB", "Running"));

    // The disk under the file has no room for that much: what fits is said.
    let system = server(100);
    in_a_file(&system, 250, 150);
    let (_, _, err) = devbox(&system, &["up", "--disk", "150GiB", "--yes"]);
    // 95% of 250 less the 70 beside the file and the 18 that are no disk: 149.5, less a tenth.
    assert!(err.contains("--disk 150GiB with 5GiB of memory would fill the server's disk. At most 135GiB fits; --disk auto gives 110GiB, which leaves the server's disk 85% full when the devbox's is."), "{err}");

    // Incus refuses to grow it: `up` stops there, and the devbox stays as it was.
    let system = server(100);
    in_a_file(&system, 500, 400);
    system.incus(|incus| incus.failures.insert("grow".to_owned(), "Cannot resize".to_owned()));
    let (code, _, err) = devbox(&system, &["up", "--disk", "150GiB", "--now", "--yes"]);
    assert_eq!(code, ExitCode::from(2));
    assert!(err.contains("Cannot resize"), "{err}");
    assert_eq!(size(&system).2, "60GiB");
}

/// `--disk auto` works the size out: the server's disk is 85% full when the devbox's is. It is
/// written down as the size it is, and asked again it changes nothing.
#[test]
fn auto_is_the_disk_with_which_the_servers_is_85_percent_full() {
    let system = server(100);
    in_a_file(&system, 500, 400);
    let args = ["up", "--disk", "auto", "--now", "--yes"];
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    // 425 less 70 beside the file: 355, less 18, less a tenth: 305 by steps of 5.
    assert_eq!(size(&system).2, "305GiB", "{out}");
    assert!(system.text("/etc/devbox/devbox.toml").unwrap().contains("disk = \"305GiB\""));
    let (code, out, _) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.contains("Everything is already up to date."), "{out}");

    // A server that is fuller than that already keeps the size it has.
    let system = server(100);
    in_a_file(&system, 200, 10);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    assert_eq!(size(&system).2, "60GiB");

    // A new devbox gets it too, with a pool to match.
    let system = dokploy();
    system.incus(|incus| incus.pool_bytes = (30 * GIB, 29 * GIB));
    in_a_file(&system, 500, 460);
    let up = [
        "up",
        "--domain",
        "example.com",
        "--wake-password-file",
        "/run/secrets/wake",
        "--disk",
        "auto",
        "--yes",
    ];
    let (code, out, err) = devbox(&system, &up);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    assert_eq!(size(&system).2, "360GiB", "{out}");
    assert!(system.incus(|incus| incus.pool_bytes.0) > 400 * GIB, "{out}");
}

/// A devbox's disk past 85% is a line of `doctor`'s with the size that would do.
#[test]
fn doctor_names_a_size_for_a_disk_that_is_nearly_full() {
    let system = server(200);
    system.program("curl", |command: &Command| {
        let address = command.args.last()?;
        address.ends_with("/__devbox/status").then(|| {
            printed(&json!({"v": 1, "vmDisk": {"total": 60 * GIB, "free": 6 * GIB}}).to_string())
                .unwrap()
        })
    });
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(
        out.contains(
            "✗ The devbox's disk has room — 54.0 GiB used of 60.0 GiB (90%), 6.0 GiB free"
        ),
        "{out}"
    );
    assert!(out.contains("on the server: `devbox up --disk 90GiB` makes it larger"), "{out}");
}
