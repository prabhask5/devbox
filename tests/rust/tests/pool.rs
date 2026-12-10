//! The storage pool under the VM (`devbox_core::pool`): the measure, which the gateway makes
//! too (the cases in `tests/fixtures/pool` are run by both), what `devbox status` and
//! `devbox doctor` say of it, and that `devbox up` takes no snapshot, and changes nothing, when
//! the pool has no room for one.

use std::collections::BTreeMap;
use std::process::ExitCode;

use devbox_core::fake::{FakeInstance, FakeSystem};
use devbox_core::pool::{self, Cap, Input};
use devbox_tests::hosts::{dokploy, failed, hand_made, printed};
use serde_json::{Value, json};

const GIB: u64 = 1 << 30;
const FRESH: [&str; 4] = ["--domain", "example.com", "--wake-password-file", "/run/secrets/wake"];

fn devbox(system: &FakeSystem, args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(
        system,
        std::iter::once("devbox").chain(args.iter().copied()),
        &mut out,
        &mut err,
    );
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn up(system: &FakeSystem, flags: &[&'static str]) -> (ExitCode, String, String) {
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.extend(flags);
    devbox(system, &args)
}

/// A host that `devbox up` set up, with a pool of 100 GiB of which `free` are free.
fn set_up(free: u64) -> FakeSystem {
    let system = dokploy();
    let (code, out, err) = up(&system, &["--yes"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    system.incus(|incus| incus.pool_bytes = (100 * GIB, free));
    system
}

/// What `devbox status` prints after "Storage".
fn storage(system: &FakeSystem) -> String {
    let (code, out, err) = devbox(system, &["status"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let from = out.find("  Storage     ").expect("a storage line");
    let to = out.find("  Gateway     ").unwrap();
    out[from + 14..to].to_owned()
}

fn status_pool(system: &FakeSystem) -> Value {
    let (_, out, _) = devbox(system, &["status", "--json"]);
    serde_json::from_str::<Value>(&out).unwrap()["pool"].clone()
}

fn doctor_check(system: &FakeSystem) -> Option<Value> {
    let (_, out, _) = devbox(system, &["doctor", "--json"]);
    let report: Value = serde_json::from_str(&out).unwrap();
    report["checks"].as_array().unwrap().iter().find(|check| check["id"] == "pool-space").cloned()
}

const BTRFS: &str = "/sys/fs/btrfs/d8a6a173-5fa8-4127-b876-d8db43a93c92";

/// btrfs as it was measured (ARCHITECTURE.md § Outside programs): no metadata left, nothing
/// unallocated, and 45% of the pool free by the count Incus passes on.
fn btrfs_out_of_metadata(system: &FakeSystem) {
    system.incus(|incus| {
        "btrfs".clone_into(&mut incus.pool_driver);
        incus.pool_bytes = (2_147_483_648, 2_147_483_648 - 1_165_688_832);
    });
    system.put(
        "/proc/self/mountinfo",
        "22 1 8:2 / / rw,relatime - ext4 /dev/sda2 rw\n99 22 0:55 / /var/lib/incus/storage-pools/default rw,relatime - btrfs /dev/loop0 rw,ssd,subvolid=5,subvol=/\n",
    );
    system.put("/sys/fs/btrfs/features/free_space_tree", "0\n");
    system.put("/sys/fs/btrfs/11111111-2222-3333-4444-555555555555/devices/sdb1/size", "1\n");
    for (file, value) in [
        ("label", "default"),
        ("devices/loop0/size", "4194304"),
        ("allocation/global_rsv_size", "5767168"),
        ("allocation/data/total_bytes", "1906573312"),
        ("allocation/data/bytes_used", "956301312"),
        ("allocation/data/disk_total", "1906573312"),
        ("allocation/metadata/total_bytes", "111542272"),
        ("allocation/metadata/bytes_used", "101793792"),
        ("allocation/metadata/disk_total", "223084544"),
        ("allocation/system/disk_total", "16777216"),
    ] {
        system.put(&format!("{BTRFS}/{file}"), format!("{value}\n"));
    }
}

#[test]
fn the_measure_agrees_with_the_gateways_on_every_case() {
    let fixture: Value =
        serde_json::from_str(&devbox_tests::read("tests/fixtures/pool/cases.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 20, "only {} cases", cases.len());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let input: Input = serde_json::from_value(case["input"].clone()).unwrap();
        let need = case["input"]["need"].as_u64().unwrap();
        let was_low = case["input"]["was_low"].as_bool().unwrap();
        let expect = &case["expect"];
        let space = pool::measure(&input);
        let cap = match space.cap {
            None => "",
            Some(Cap::Metadata) => "metadata",
            Some(Cap::File) => "file",
        };
        assert_eq!(space.free, expect["free"].as_u64().unwrap(), "{name}: free");
        assert_eq!(serde_json::to_value(space.known).unwrap(), expect["known"], "{name}: known");
        assert_eq!(cap, expect["cap"].as_str().unwrap(), "{name}: cap");
        assert_eq!(space.low(need, was_low), expect["low"], "{name}: low");
        assert_eq!(space.fits(need), expect["fits"], "{name}: fits");
    }
}

#[test]
fn sizes_are_read_as_incus_writes_them() {
    for (text, bytes) in [
        ("8GiB", Some(8 * GIB)),
        ("4096MiB", Some(4 * GIB)),
        ("2GB", Some(2_000_000_000)),
        ("1073741824", Some(GIB)),
        (" 512 MiB ", Some(512 << 20)),
        ("1TiB", Some(1 << 40)),
        ("", None),
        ("50%", None),
        ("GiB", None),
        ("8 gigs", None),
        ("-1GiB", None),
        ("99999999999999999999GiB", None),
        ("99999999999TiB", None),
    ] {
        assert_eq!(pool::bytes(text), bytes, "{text:?}");
    }
    assert_eq!(pool::gib(0), "0.0 GiB");
    assert_eq!(pool::gib(15 * GIB), "15.0 GiB");
    assert_eq!(pool::gib(3 * GIB + GIB / 4), "3.3 GiB");
    assert_eq!(pool::gib(u64::MAX), "17179869184.0 GiB");
}

#[test]
fn status_shows_used_and_total_and_doctor_says_nothing_of_a_pool_with_room() {
    let system = set_up(60 * GIB);
    assert_eq!(storage(&system), "40.0 GiB used of 100.0 GiB, 60.0 GiB free (pool default, zfs)\n");
    assert_eq!(
        status_pool(&system),
        json!({
            "name": "default", "driver": "zfs", "known": "yes", "totalBytes": 100 * GIB,
            "usedBytes": 40 * GIB, "freeBytes": 60 * GIB, "cap": null, "low": false,
            "sleepBytes": 5 * GIB, "sleepFits": true, "error": null,
        })
    );
    assert_eq!(doctor_check(&system), None, "a pool with room adds no check");
    // Exactly at the limit (5 GiB of memory and 10 GiB for a day of building) is not yet low.
    system.incus(|incus| incus.pool_bytes = (100 * GIB, 15 * GIB));
    assert_eq!(status_pool(&system)["low"], false);
    assert_eq!(doctor_check(&system), None);
}

#[test]
fn a_nearly_full_pool_fails_doctor_with_what_uses_it_and_how_it_is_enlarged() {
    let system = set_up(15 * GIB - 1);
    system.incus(|incus| {
        incus.pool_source = Some("/var/lib/incus/disks/default.img".to_owned());
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.disk_used = Some(39 * GIB);
        for (name, size) in
            [("before-upgrade", 6 * GIB), ("snap0", GIB), ("snap1", 2 * GIB), ("tiny", 1 << 20)]
        {
            vm.snapshots.insert(name.to_owned(), ("2026-09-01T00:00:00Z".to_owned(), size));
        }
        incus.instances.insert("scratch".to_owned(), FakeInstance::stopped().disk_used(12 * GIB));
        let elsewhere = FakeInstance::stopped()
            .device("root", &[("path", "/"), ("pool", "other"), ("type", "disk")])
            .disk_used(50 * GIB);
        incus.instances.insert("elsewhere".to_owned(), elsewhere);
    });
    // The disk under the pool's file has room for the file to grow.
    system.put("/var/lib/incus/disks/default.img", "");
    system.program("stat", |command| match command.args.first().map(String::as_str) {
        Some("--file-system") => printed("4096 52428800\n"),
        _ => printed("107374182400 83886080 512\n"),
    });
    assert_eq!(
        storage(&system),
        "85.0 GiB used of 100.0 GiB, 15.0 GiB free (pool default, zfs)\n              ✗ nearly full: `devbox doctor` says what helps\n"
    );
    let check = doctor_check(&system).expect("the check");
    assert_eq!(check["result"], "fail");
    assert_eq!(
        check["detail"],
        "85.0 GiB used of 100.0 GiB, 15.0 GiB free (pool default, zfs); nearly full: the VM's next sleep saves 5.0 GiB of memory and a day of building may write 10.0 GiB"
    );
    assert_eq!(
        check["fix"],
        "the largest snapshots of devbox: before-upgrade 6.0 GiB, snap1 2.0 GiB, snap0 1.0 GiB; on the server, `incus snapshot delete devbox before-upgrade` deletes the largest (devbox needs none of them)\n\
         the largest instances in the pool: devbox 39.0 GiB, scratch 12.0 GiB\n\
         to enlarge it: the pool is the file /var/lib/incus/disks/default.img, and on the server `incus storage set default size=120GiB` grows it, if the disk that file is on has the room"
    );
    let (code, out, _) = devbox(&system, &["doctor"]);
    assert_eq!(code, ExitCode::from(1), "{out}");
    assert!(out.contains("  ✗ The storage pool has room — 85.0 GiB used of 100.0 GiB"), "{out}");
    assert!(
        out.contains(
            "\n           the largest instances in the pool: devbox 39.0 GiB, scratch 12.0 GiB\n"
        ),
        "{out}"
    );

    // Full: the memory does not fit, and both say that the VM stays awake for it.
    system.incus(|incus| incus.pool_bytes = (100 * GIB, 5 * GIB - 1));
    assert!(
        storage(&system).ends_with("✗ the VM is not put to sleep: its memory (5.0 GiB) does not fit. `devbox doctor` says what helps\n")
    );
    let check = doctor_check(&system).unwrap();
    let detail = check["detail"].as_str().unwrap();
    assert!(
        detail.ends_with("\nthe VM is not put to sleep while its memory does not fit"),
        "{check}"
    );
    assert_eq!(status_pool(&system)["sleepFits"], false);
    // Asleep with its memory saved, the room is taken already.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        "Stopped".clone_into(&mut vm.status);
        vm.stateful = true;
    });
    let pool = status_pool(&system);
    assert_eq!(pool["sleepBytes"], 0);
    assert_eq!(pool["sleepFits"], true);
    assert_eq!(pool["low"], true);
}

#[test]
fn what_is_not_known_is_called_unknown() {
    // Incus cannot say how full the pool is.
    let system = set_up(GIB);
    system.incus(|incus| {
        "lvm".clone_into(&mut incus.pool_driver);
        incus.pool_silent = true;
    });
    let unknown = "unknown (pool default, lvm): Incus does not say how full it is";
    assert_eq!(storage(&system), format!("{unknown}\n"));
    let pool = status_pool(&system);
    assert_eq!(pool["known"], "no");
    assert_eq!(pool["low"], false);
    assert_eq!(pool["sleepFits"], true);
    let check = doctor_check(&system).unwrap();
    assert_eq!(check["result"], "skipped");
    assert_eq!(check["detail"], unknown);

    // btrfs whose own count cannot be read: Incus's free blocks are the most there can be.
    let system = set_up(60 * GIB);
    system.incus(|incus| "btrfs".clone_into(&mut incus.pool_driver));
    assert_eq!(
        storage(&system),
        "40.0 GiB used of 100.0 GiB, at most 60.0 GiB free (pool default, btrfs); how much of that btrfs can still write is unknown\n"
    );
    let check = doctor_check(&system).unwrap();
    assert_eq!(check["result"], "ok");
    assert!(
        check["detail"].as_str().unwrap().contains("its own count could not be read"),
        "{check}"
    );

    // No instance: no pool to name.
    system.incus(|incus| incus.instances.clear());
    assert_eq!(storage(&system), "unknown: Incus did not say which pool the VM is in\n");
    assert_eq!(status_pool(&system), Value::Null);
}

#[test]
fn btrfs_is_measured_by_its_own_count() {
    let system = set_up(GIB);
    btrfs_out_of_metadata(&system);
    assert_eq!(
        storage(&system),
        "1.1 GiB used of 2.0 GiB, 0.0 GiB free: btrfs has no room left for metadata (pool default, btrfs)\n              ✗ the VM is not put to sleep: its memory (5.0 GiB) does not fit. `devbox doctor` says what helps\n"
    );
    let pool = status_pool(&system);
    assert_eq!(pool["known"], "yes");
    assert_eq!(pool["cap"], "metadata");
    assert_eq!(pool["freeBytes"], 0);
    let fix = doctor_check(&system).unwrap()["fix"].as_str().unwrap().to_owned();
    assert!(
        fix.contains("btrfs has room in its data chunks and none for metadata: on the server, `btrfs balance start -dusage=50 /var/lib/incus/storage-pools/default` gives unused chunks back"),
        "{fix}"
    );
    assert!(
        fix.ends_with("to enlarge it, with a new disk in the server (`lsblk` lists the disks; say it is /dev/sdb): `btrfs device add /dev/sdb /var/lib/incus/storage-pools/default`; or, after enlarging the pool's partition, `btrfs filesystem resize max /var/lib/incus/storage-pools/default`"),
        "{fix}"
    );

    // With room for metadata again, the same pool is what its data chunks and what is
    // unallocated can take.
    system.put(&format!("{BTRFS}/allocation/metadata/total_bytes"), "1073741824\n");
    system.put(&format!("{BTRFS}/allocation/metadata/disk_total"), "2147483648\n");
    let pool = status_pool(&system);
    assert_eq!(pool["cap"], Value::Null);
    assert_eq!(pool["freeBytes"], 1_906_573_312_u64 - 956_301_312);
}

#[test]
fn a_pool_in_a_file_is_no_roomier_than_the_disk_under_it() {
    let system = set_up(60 * GIB);
    system.incus(|incus| incus.pool_source = Some("/var/lib/incus/disks/default.img".to_owned()));
    // A sparse file of 100 GiB with 40 GiB written, on a disk with 3 GiB left.
    system.put("/var/lib/incus/disks/default.img", "");
    system.program("stat", |command| {
        let args: Vec<&str> = command.args.iter().map(String::as_str).collect();
        match args.as_slice() {
            ["--file-system", "--format", "%S %f", "/var/lib/incus/disks"] => {
                printed("4096 786432\n")
            }
            ["--format", "%s %b %B", "/var/lib/incus/disks/default.img"] => {
                printed("107374182400 83886080 512\n")
            }
            _ => None,
        }
    });
    assert_eq!(
        storage(&system),
        "40.0 GiB used of 100.0 GiB, 3.0 GiB free: the disk under the pool's file has no more (pool default, zfs)\n              ✗ the VM is not put to sleep: its memory (5.0 GiB) does not fit. `devbox doctor` says what helps\n"
    );
    let fix = doctor_check(&system).unwrap()["fix"].as_str().unwrap().to_owned();
    assert!(
        fix.ends_with("the pool is the file /var/lib/incus/disks/default.img, and the disk that file is on is what is full: make room on the host's disk"),
        "{fix}"
    );
    // Without `stat`, nothing is known of the disk under it, and nothing is made up.
    system.program("stat", |_| failed(1, "stat: cannot statx\n"));
    assert_eq!(storage(&system), "40.0 GiB used of 100.0 GiB, 60.0 GiB free (pool default, zfs)\n");
}

/// A VM that is there and that `up` would change: an instance of devbox's, made by hand.
fn about_to_change() -> FakeSystem {
    let system = dokploy();
    system.incus(|incus| {
        incus.instances.insert("devbox".to_owned(), hand_made().config("user.devbox", "true"));
    });
    system
}

fn untouched(system: &FakeSystem, before: &BTreeMap<String, (u32, String)>) {
    assert_eq!(&system.files(), before, "files changed");
    let asked = system.incus(|incus| incus.requests.clone());
    let changes: Vec<&String> =
        asked.iter().filter(|request| !request.starts_with("GET ")).collect();
    assert!(changes.is_empty(), "Incus was changed: {changes:?}");
    assert_eq!(system.incus(|incus| incus.instances["devbox"].snapshots.len()), 0);
}

/// ARCHITECTURE.md § Setup, snapshots: without room for the snapshot, `up` says so and stops
/// before it changes anything, also with nobody there (`--yes`, and `--yes --keep-asleep` as
/// the daily update runs it).
#[test]
fn up_takes_no_snapshot_without_room_and_changes_nothing() {
    for flags in [&["--yes"][..], &["--yes", "--keep-asleep"], &["--dry-run"]] {
        let system = about_to_change();
        // 5 GiB of memory to save and 10 GiB for what is rewritten: one byte short.
        system.incus(|incus| incus.pool_bytes = (100 * GIB, 15 * GIB - 1));
        let before = system.files();
        let (code, out, err) = up(&system, flags);
        assert_eq!(code, ExitCode::from(devbox_cli::EXIT_FAILED), "{flags:?}: {out}{err}");
        assert_eq!(
            err,
            "the storage pool has no room for the snapshot devbox up takes of devbox before it changes it: 85.0 GiB used of 100.0 GiB, 15.0 GiB free (pool default, zfs). Nothing was changed. The snapshot is the way back, so devbox up does not go on without it; while it is there, everything the VM rewrites is kept twice, and a pool that fills up stops every write in the VM. `devbox doctor` shows what uses the pool and how it is enlarged; then run devbox up again.\n",
            "{flags:?}"
        );
        untouched(&system, &before);
        let asked = system
            .ran()
            .iter()
            .any(|command| command.args.iter().any(|arg| arg.contains("/dev/tty")));
        assert!(!asked, "{flags:?}: something was asked");
    }

    // At the limit there is room, and the snapshot is the first change.
    let system = about_to_change();
    system.incus(|incus| incus.pool_bytes = (100 * GIB, 15 * GIB));
    let (code, out, err) = up(&system, &["--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let asked = system.incus(|incus| incus.requests.clone());
    let first = asked.iter().find(|request| !request.starts_with("GET ")).unwrap();
    assert_eq!(first, "POST /1.0/instances/devbox/snapshots");
}

#[test]
fn a_snapshot_in_a_dir_pool_needs_room_for_the_whole_disk() {
    // 60 GiB of disk and 5 GiB of memory: 64 GiB do not hold the copy.
    let system = about_to_change();
    system.incus(|incus| {
        "dir".clone_into(&mut incus.pool_driver);
        incus.pool_bytes = (200 * GIB, 64 * GIB);
    });
    let before = system.files();
    let (code, _, err) = up(&system, &["--yes"]);
    assert_eq!(code, ExitCode::from(devbox_cli::EXIT_FAILED));
    assert!(err.contains("in a dir pool it is a whole copy of the VM's disk (60.0 GiB)"), "{err}");
    untouched(&system, &before);
    system.incus(|incus| incus.pool_bytes = (200 * GIB, 65 * GIB));
    assert_eq!(up(&system, &["--yes"]).0, ExitCode::SUCCESS);
}

/// What is not known does not stop `up`: the snapshot is taken as it always was.
#[test]
fn a_pool_that_cannot_be_measured_does_not_stop_up() {
    let system = about_to_change();
    system.incus(|incus| {
        incus.pool_bytes = (100 * GIB, 0);
        incus.pool_silent = true;
    });
    let (code, out, err) = up(&system, &["--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(system.incus(|incus| incus.instances["devbox"].snapshots.len()), 1);
}

/// btrfs that is out of metadata stops `up` although Incus counts 45% of the pool as free.
#[test]
fn up_goes_by_btrfs_own_count() {
    let system = about_to_change();
    btrfs_out_of_metadata(&system);
    // The same state on a pool of 200 GiB: every byte is in a chunk, the data chunks are half
    // empty, and the metadata chunks are full but for btrfs's own reserve.
    system.incus(|incus| incus.pool_bytes = (200 * GIB, 100 * GIB));
    let data = 192 * GIB - (32 << 20);
    for (file, value) in [
        ("data/total_bytes", data),
        ("data/bytes_used", 95 * GIB),
        ("data/disk_total", data),
        ("metadata/total_bytes", 4 * GIB),
        ("metadata/bytes_used", 4 * GIB - (100 << 20)),
        ("metadata/disk_total", 8 * GIB),
        ("system/disk_total", 32 << 20),
        ("global_rsv_size", 512 << 20),
    ] {
        system.put(&format!("{BTRFS}/allocation/{file}"), format!("{value}\n"));
    }
    let before = system.files();
    let (code, _, err) = up(&system, &["--yes"]);
    assert_eq!(code, ExitCode::from(devbox_cli::EXIT_FAILED));
    assert!(
        err.contains("100.0 GiB used of 200.0 GiB, 0.0 GiB free: btrfs has no room left for metadata (pool default, btrfs)"),
        "{err}"
    );
    untouched(&system, &before);
}
