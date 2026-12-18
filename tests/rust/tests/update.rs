//! `devbox update` (ARCHITECTURE.md § Automatic updates): the newest release, checked against its SHA256SUMS,
//! installed beside the one in use, set up by its own `devbox up`, and the one before put back
//! when that fails. Every run reports to the "Devbox updates" monitor.

use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use devbox_core::fake::FakeSystem;
use devbox_core::setup::update::{self, UpdateOptions, UpdateOutcome};
use devbox_core::setup::{self, UpOptions, Yes};
use devbox_core::system::{Output, System};
use devbox_tests::hosts::{dokploy, failed, printed, publish, v2_12_0};

const RELEASES: &str = "https://github.com/prabhask5/devbox/releases/download";
const KUMA: &str = "https://status.example.com/api/push/FAKEpushTOKEN?status=up&msg=OK&ping=";

/// A host set up with release v2.0.0, an older one still there, and v2.1.0 the newest on GitHub.
/// `setup` is how the new release's `devbox up` goes.
fn host(setup: fn(&str) -> Option<Output>) -> (FakeSystem, Arc<Mutex<Vec<String>>>) {
    let system = dokploy();
    let options = UpOptions {
        domain: Some("example.com".to_owned()),
        wake_password: Some(devbox_core::setup::SecretString::new("FAKE-wake-password")),
        kuma_updates_url: Some(KUMA.to_owned()),
        ..UpOptions::default()
    };
    setup::up(&system, &options, &mut Yes).unwrap();
    system.put("/usr/local/lib/devbox/releases/v1.9.0/devbox", "FAKE devbox v1.9.0\n");
    system.prints("uname", "x86_64\n");
    system.prints("rm", "");
    system.program("curl", |command| {
        let url = command.args.last()?;
        url.contains("/releases?").then(|| {
            printed(r#"[{"tag_name": "ssh-v0.2.0"}, {"tag_name": "v2.2.0-rc.1", "prerelease": true}, {"tag_name": "v2.1.0"}, {"tag_name": "v2.0.0"}]"#)
        })?
    });
    let pushed = Arc::new(Mutex::new(Vec::new()));
    let kuma = Arc::clone(&pushed);
    system.program("curl", move |command| {
        let url = command.args.last()?;
        url.starts_with("https://status.example.com/").then(|| {
            kuma.lock().unwrap().push(url.clone());
            printed("{\"ok\":true}")
        })?
    });
    // The devbox up of whichever release is current.
    system.program("/usr/local/lib/devbox/current/devbox", move |command| {
        assert_eq!(command.args, ["up", "--yes", "--keep-asleep"]);
        setup("")
    });
    (system, pushed)
}

fn current(system: &FakeSystem) -> String {
    system.read_link(Path::new("/usr/local/lib/devbox/current")).unwrap().display().to_string()
}

fn ran(system: &FakeSystem, program: &str) -> Vec<Vec<String>> {
    system
        .ran()
        .into_iter()
        .filter(|command| command.program == program)
        .map(|command| command.args)
        .collect()
}

fn options() -> UpdateOptions {
    UpdateOptions::default()
}

#[test]
fn the_newest_release_is_checked_installed_beside_the_old_one_and_set_up() {
    let (system, kuma) = host(|_| printed("Everything is set up.\n"));
    publish(&system, "v2.1.0", false);

    let report = update::update(&system, &options()).unwrap();
    assert_eq!(report.outcome, UpdateOutcome::Updated, "{:?}", report.done);
    assert_eq!((report.from.as_deref(), report.to.as_str()), (Some("v2.0.0"), "v2.1.0"));
    for program in ["devbox", "devbox-gateway"] {
        let path = format!("/usr/local/lib/devbox/releases/v2.1.0/{program}");
        assert_eq!(system.text(&path).unwrap(), format!("FAKE {program} v2.1.0\n"));
        assert_eq!(system.files()[&path].0, 0o755);
    }
    assert_eq!(current(&system), "releases/v2.1.0");
    assert_eq!(ran(&system, "/usr/local/lib/devbox/current/devbox").len(), 1);
    // The one before is kept to go back to; older ones go.
    assert_eq!(ran(&system, "rm"), [["-rf", "/usr/local/lib/devbox/releases/v1.9.0"]]);
    assert_eq!(
        devbox_core::render::human(&report),
        "downloaded devbox v2.1.0 (amd64); it matches its SHA256SUMS\n\
         its build attestations were not checked: that takes gh, installed and signed in\n\
         installed it in /usr/local/lib/devbox/releases/v2.1.0\n\
         /usr/local/lib/devbox/releases/v2.1.0 is now current\n\
         devbox up ran with v2.1.0, and the gateway is healthy\n\
         removed /usr/local/lib/devbox/releases/v1.9.0, an older release\n\
         devbox updated from v2.0.0 to v2.1.0.\n"
    );
    assert_eq!(
        *kuma.lock().unwrap(),
        [
            "https://status.example.com/api/push/FAKEpushTOKEN?status=up&msg=devbox%20updated%20from%20v2.0.0%20to%20v2.1.0"
        ]
    );
    let last = update::last(&system, &setup::Paths::default()).unwrap();
    assert_eq!((last["ok"].as_bool(), last["release"].as_str()), (Some(true), Some("v2.1.0")));
    let status = devbox_core::render::human(
        &setup::status(&system, &setup::StatusOptions::default()).unwrap(),
    );
    assert!(
        status.contains(
            "\n  Release     v2.1.0; last update 14:13 UTC: devbox updated from v2.0.0 to v2.1.0\n"
        ),
        "{status}"
    );

    // The next day: nothing newer. Nothing is downloaded, and the monitor hears it is fine.
    let downloads = |system: &FakeSystem| {
        ran(system, "curl")
            .iter()
            .filter(|args| args.last().is_some_and(|url| url.starts_with(RELEASES)))
            .count()
    };
    let before = downloads(&system);
    let report = update::update(&system, &options()).unwrap();
    assert_eq!(report.outcome, UpdateOutcome::UpToDate);
    assert_eq!(downloads(&system), before);
    assert_eq!(
        kuma.lock().unwrap().last().unwrap(),
        "https://status.example.com/api/push/FAKEpushTOKEN?status=up&msg=devbox%20v2.1.0%20is%20the%20newest"
    );
}

/// The gateway's status, one answer after another, each for as long as it is asked; the last stays.
fn gateway_says(system: &FakeSystem, answers: &[(usize, &'static str)]) {
    let answers: Vec<&'static str> =
        answers.iter().flat_map(|(times, answer)| std::iter::repeat_n(*answer, *times)).collect();
    let asked = Mutex::new(0);
    system.program("curl", move |command| {
        if !command.args.last()?.ends_with("/__devbox/status") {
            return None;
        }
        let mut asked = asked.lock().unwrap();
        let answer = answers[(*asked).min(answers.len() - 1)];
        *asked += 1;
        if answer.is_empty() { failed(7, "connection refused") } else { printed(answer) }
    });
}

const AT_WORK: &str = r#"{"phase":"idle","idle":{"idleMs":0,"limitMs":900000,"vmBusy":["claude on pts/3"],"vmIdleMs":0}}"#;
const SILENT: &str =
    r#"{"phase":"idle","idle":{"checkFailedMs":60000,"idleMs":0,"limitMs":900000}}"#;
const JUST_ENDED: &str =
    r#"{"phase":"idle","idle":{"idleMs":60000,"limitMs":900000,"vmIdleMs":60000}}"#;
const MAINTAINING: &str =
    r#"{"phase":"maintaining","idle":{"idleMs":900000,"limitMs":900000,"vmIdleMs":900000}}"#;
const QUIET: &str =
    r#"{"phase":"idle","idle":{"idleMs":300000,"limitMs":900000,"vmIdleMs":300000}}"#;

#[test]
fn the_timers_update_waits_until_nothing_runs_in_the_vm() {
    let (system, kuma) = host(|_| printed("Everything is set up.\n"));
    publish(&system, "v2.1.0", false);
    system.set_env("DEVBOX_UPDATE_WAIT", "1");
    // Busy for two hours, then nobody answers, then it ended a moment ago, then the sleep begins
    // and is called off.
    gateway_says(
        &system,
        &[(120, AT_WORK), (5, ""), (5, SILENT), (4, JUST_ENDED), (2, MAINTAINING), (1, QUIET)],
    );
    let began = system.monotonic();
    let report = update::update(&system, &options()).unwrap();
    assert_eq!(report.outcome, UpdateOutcome::Updated, "{:?}", report.done);
    let waited = system.monotonic().saturating_sub(began).as_secs() / 60;
    assert_eq!(waited, 135, "looks every minute, and goes on at the first quiet one");
    assert_eq!(current(&system), "releases/v2.1.0");
    // The monitor hears at once, so a long wait is not a missing report.
    let told: Vec<String> = kuma
        .lock()
        .unwrap()
        .iter()
        .map(|url| url.split("msg=").nth(1).unwrap().to_owned())
        .collect();
    assert_eq!(
        told,
        [
            "devbox%20v2.1.0%20waits%20until%20nothing%20runs%20in%20the%20VM%3B%20v2.0.0%20is%20in%20use",
            "devbox%20updated%20from%20v2.0.0%20to%20v2.1.0"
        ]
    );
}

#[test]
fn what_begins_during_the_download_is_waited_for_too() {
    let (system, _) = host(|_| printed("Everything is set up.\n"));
    publish(&system, "v2.1.0", false);
    system.set_env("DEVBOX_UPDATE_WAIT", "1");
    gateway_says(&system, &[(1, QUIET), (30, AT_WORK), (1, QUIET)]);
    let began = system.monotonic();
    let report = update::update(&system, &options()).unwrap();
    assert_eq!(report.outcome, UpdateOutcome::Updated);
    assert!(system.monotonic().saturating_sub(began).as_secs() >= 29 * 60);
    assert_eq!(ran(&system, "/usr/local/lib/devbox/current/devbox").len(), 1);
}

#[test]
fn a_vm_at_work_all_day_is_left_alone_and_the_next_run_tries_again() {
    let (system, _) = host(|_| panic!("devbox up ran under an agent"));
    publish(&system, "v2.1.0", false);
    system.set_env("DEVBOX_UPDATE_WAIT", "1");
    gateway_says(&system, &[(1, AT_WORK)]);
    let began = system.monotonic();
    let report = update::update(&system, &options()).unwrap();
    assert_eq!((report.outcome, report.ok()), (UpdateOutcome::Waiting, true));
    assert_eq!(system.monotonic().saturating_sub(began).as_secs(), 20 * 3600);
    assert_eq!(current(&system), "releases/v2.0.0");
    assert_eq!(
        devbox_core::render::human(&report),
        "not now: running: claude on pts/3\ndevbox v2.1.0 waits until nothing runs in the VM; v2.0.0 is in use.\n"
    );
    let last = update::last(&system, &setup::Paths::default()).unwrap();
    assert_eq!((last["ok"].as_bool(), last["release"].as_str()), (Some(true), Some("v2.0.0")));
}

#[test]
fn a_sleeping_vm_and_a_person_who_asks_are_not_waited_for() {
    for person in [false, true] {
        let (system, _) = host(|_| printed("Everything is set up.\n"));
        publish(&system, "v2.1.0", false);
        gateway_says(&system, &[(1, AT_WORK)]);
        if !person {
            system.set_env("DEVBOX_UPDATE_WAIT", "1");
            system.incus(|incus| {
                incus.instances.get_mut("devbox").unwrap().status = "Stopped".to_owned();
            });
        }
        let began = system.monotonic();
        let report = update::update(&system, &options()).unwrap();
        assert_eq!(report.outcome, UpdateOutcome::Updated);
        assert_eq!(system.monotonic(), began);
    }
}

#[test]
fn a_download_that_is_not_what_was_released_changes_nothing() {
    let (system, kuma) = host(|_| printed(""));
    publish(&system, "v2.1.0", true);
    let error = update::update(&system, &options()).unwrap_err().to_string();
    assert!(
        error.starts_with(
            "devbox-gateway-linux-amd64 of v2.1.0 does not match its checksum (expected "
        ),
        "{error}"
    );
    assert!(error.ends_with(". Nothing was changed."), "{error}");
    assert_eq!(current(&system), "releases/v2.0.0");
    assert_eq!(ran(&system, "/usr/local/lib/devbox/current/devbox"), Vec::<Vec<String>>::new());
    let pushed = kuma.lock().unwrap().last().unwrap().clone();
    assert!(pushed.starts_with("https://status.example.com/api/push/FAKEpushTOKEN?status=down&msg=devbox-gateway-linux-amd64%20of%20v2.1.0%20does%20not%20match"), "{pushed}");
    assert_eq!(update::last(&system, &setup::Paths::default()).unwrap()["ok"], false);
}

#[test]
fn a_release_whose_setup_fails_is_taken_back() {
    // The new release's `up` fails; the old one's, run after it is current again, works.
    let (system, kuma) = host(|_| None);
    let attempts = Arc::new(Mutex::new(0));
    let count = Arc::clone(&attempts);
    system.program("/usr/local/lib/devbox/current/devbox", move |_| {
        let mut count = count.lock().unwrap();
        *count += 1;
        if *count == 1 {
            failed(1, "devbox up stopped: the gateway answers at http://172.18.0.1:8080/__devbox/health and reports: no VM")
        } else {
            printed("Everything is already up to date.\n")
        }
    });
    publish(&system, "v2.1.0", false);

    let report = update::update(&system, &options()).unwrap();
    assert_eq!(report.outcome, UpdateOutcome::RolledBack, "{:?}", report.done);
    assert!(!report.ok());
    assert_eq!(current(&system), "releases/v2.0.0");
    assert_eq!(*attempts.lock().unwrap(), 2);
    assert!(
        ran(&system, "systemctl")
            .contains(&vec!["restart".to_owned(), "devbox-gateway.service".to_owned()])
    );
    assert!(
        ran(&system, "rm")
            .contains(&vec!["-rf".to_owned(), "/usr/local/lib/devbox/releases/v2.1.0".to_owned()])
    );
    assert!(report.done.iter().any(|line| line.contains("reports: no VM")), "{:?}", report.done);
    assert_eq!(
        kuma.lock().unwrap().last().unwrap(),
        "https://status.example.com/api/push/FAKEpushTOKEN?status=down&msg=devbox%20v2.1.0%20failed%20its%20setup%3B%20back%20on%20v2.0.0"
    );
    let last = update::last(&system, &setup::Paths::default()).unwrap();
    assert_eq!((last["ok"].as_bool(), last["release"].as_str()), (Some(false), Some("v2.0.0")));
}

#[test]
fn with_gh_signed_in_the_build_attestations_are_verified() {
    let (system, _) = host(|_| printed(""));
    publish(&system, "v2.1.0", false);
    let verified = Arc::new(Mutex::new(true));
    let answer = Arc::clone(&verified);
    system.program("gh", move |command| match command.args.first().map(String::as_str) {
        Some("auth") => printed("Logged in to github.com\n"),
        Some("attestation") if *answer.lock().unwrap() => printed("Verification succeeded!\n"),
        Some("attestation") => failed(1, "no attestations found"),
        _ => None,
    });
    let report = update::update(&system, &options()).unwrap();
    assert!(
        report.done.contains(&"its build attestations verify (gh attestation verify)".to_owned())
    );
    let checks: Vec<Vec<String>> =
        ran(&system, "gh").into_iter().filter(|args| args[0] == "attestation").collect();
    assert_eq!(
        checks,
        [
            [
                "attestation",
                "verify",
                "/usr/local/lib/devbox/releases/v2.1.0/devbox",
                "--repo",
                "prabhask5/devbox"
            ],
            [
                "attestation",
                "verify",
                "/usr/local/lib/devbox/releases/v2.1.0/devbox-gateway",
                "--repo",
                "prabhask5/devbox"
            ]
        ]
    );

    // A build that was not attested here is not installed.
    *verified.lock().unwrap() = false;
    publish(&system, "v2.2.0", false);
    let error =
        update::update(&system, &UpdateOptions { release: Some("v2.2.0".to_owned()), ..options() })
            .unwrap_err();
    assert_eq!(
        error.to_string(),
        "devbox-linux-amd64 of v2.2.0 has no build attestation from prabhask5/devbox that gh can verify. Nothing was changed."
    );
    assert_eq!(current(&system), "releases/v2.1.0");
}

#[test]
fn the_command_asks_first_and_says_how_it_went() {
    let (system, _) = host(|_| printed(""));
    publish(&system, "v2.1.0", false);
    let devbox = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = devbox_cli::run_on(
            &system,
            std::iter::once("devbox").chain(args.iter().copied()),
            &mut out,
            &mut err,
        );
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let (code, out, _) = devbox(&["update", "--dry-run"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(
        out,
        "download devbox v2.1.0, check it against its SHA256SUMS, and install it in /usr/local/lib/devbox/releases/v2.1.0\n\
         make it current, and set it up with its own `devbox up`; if that fails, go back to v2.0.0\n\
         Nothing was changed: run it without --dry-run to update.\n"
    );
    assert_eq!(current(&system), "releases/v2.0.0");
    // Not at a terminal, and not told --yes: nothing is done.
    let (code, out, _) = devbox(&["update"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.ends_with("Nothing was changed.\n"), "{out}");
    assert_eq!(current(&system), "releases/v2.0.0");

    let (code, out, err) = devbox(&["update", "--yes", "--json"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (report["outcome"].as_str(), report["to"].as_str()),
        (Some("updated"), Some("v2.1.0"))
    );
    assert_eq!(current(&system), "releases/v2.1.0");

    // The update is kept where moi reads it, which says "devbox updated from v2.0.0 to v2.1.0".
    let kept = devbox_core::kept::read(&system, Path::new("/var/lib/devbox/changes.jsonl"));
    let updates = devbox_core::kept::updates(&kept);
    assert_eq!(updates.len(), 1, "{kept:?}");
    assert_eq!(
        (updates[0].from.as_str(), updates[0].to.as_str(), updates[0].by.as_str()),
        ("v2.0.0", "v2.1.0", "devbox update")
    );
    assert_eq!(updates[0].time, "2026-09-21T14:13:20Z");
    let (_, log, _) = devbox(&["log", "release"]);
    assert!(
        log.contains(" devbox updated from v2.0.0 to v2.1.0, by devbox update (This server)\n  what is new: https://github.com/prabhask5/devbox/releases/tag/v2.1.0\n  because you asked for it with `devbox update`\n  undo: `devbox update --release v2.0.0`\n"),
        "{log}"
    );
}

/// What the daily update runs once this release is installed on a host that v2.12.0 set up,
/// where that release had taken over a VM it did not create: `devbox up --yes --keep-asleep`,
/// with nobody there. Nothing is asked; the VM is neither set aside nor changed; the old
/// release's `backup/` directory and what moi 0.3.10 and v2.12.0 read stay as they are, so that
/// the release before can be put back.
#[test]
fn the_unattended_up_after_an_update_leaves_a_v2_12_0_host_as_that_release_reads_it() {
    let up = |system: &FakeSystem| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = devbox_cli::run_on(
            system,
            ["devbox", "up", "--yes", "--keep-asleep"],
            &mut out,
            &mut err,
        );
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let vm = |system: &FakeSystem| {
        system.incus(|incus| {
            let vm = &incus.instances["devbox"];
            (vm.config.clone(), vm.devices.clone(), vm.snapshots.clone())
        })
    };
    let unasked = |system: &FakeSystem| {
        assert!(
            !system
                .ran()
                .iter()
                .any(|command| command.args.iter().any(|arg| arg.contains("/dev/tty"))),
            "something was asked"
        );
    };

    // As the update leaves it: a newer release is the current one, and its `up` runs.
    let system = v2_12_0();
    let (files, instance) = (system.files(), vm(&system));
    system
        .symlink(Path::new("releases/v2.13.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    let (code, out, err) = up(&system);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    unasked(&system);
    // The VM: not renamed, not recreated, no setting changed and no snapshot taken; the one
    // v2.12.0 took is deleted, with its note, since devbox takes none any more (5K of QA pass
    // 5). (It was woken for the install, as after every release that changes what is installed
    // in it; the gateway puts it to sleep again.)
    let (config, devices, _) = instance.clone();
    assert_eq!(vm(&system), (config, devices, std::collections::BTreeMap::new()));
    assert!(!system.files().contains_key("/var/lib/devbox/pre-up-snapshot.json"));
    assert_eq!(system.incus(|incus| incus.instances.len()), 1);
    let after = system.files();
    for (path, was) in &files {
        if path == "/var/lib/devbox/pre-up-snapshot.json" {
            continue;
        }
        let Some(now) = after.get(path) else { panic!("{path} is gone") };
        // What the old release wrote and this one no longer does, and what moi reads.
        let kept = path.starts_with("/var/lib/devbox/backup/")
            || path.starts_with("/var/lib/devbox/gateway/")
            || path.starts_with("/etc/moi/")
            || [
                "/etc/devbox/secrets.toml",
                "/etc/devbox/ntfy.toml",
                "/etc/devbox/authorized_keys",
                "/etc/dokploy/traefik/dynamic/devbox.yml",
            ]
            .contains(&path.as_str());
        if kept {
            assert_eq!(now, was, "{path}");
        }
    }
    // The configs: the keys v2.12.0 wrote, and no other; only the release's path in the VM moved,
    // and the sleep's times, which were the old defaults that every `up` wrote down: the new
    // ones take their place (5 minutes idle, 10 awake after a wake). The wake push's `[ntfy]`
    // table is taken out (4AC of QA pass 4): v2.12.0's gateway reads a file without it, as its
    // default.
    let lines = |text: &str| -> Vec<String> {
        text.replace("[ntfy]\nwake = \"rex\"\n\n", "")
            .lines()
            .filter(|line| !line.starts_with("devbox = "))
            .map(|line| match line {
                "idle = \"15m\"" => "idle = \"5m\"".to_owned(),
                "min_up = \"5m\"" => "min_up = \"10m\"".to_owned(),
                other => other.to_owned(),
            })
            .collect()
    };
    for config in ["/etc/devbox/devbox.toml", "/etc/devbox/gateway.toml"] {
        assert_eq!(lines(&after[config].1), lines(&files[config].1), "{config}");
        assert!(after[config].1.contains("\nidle = \"5m\"\nmin_up = \"10m\"\n"), "{config}");
    }
    let record: serde_json::Value =
        serde_json::from_str(&after["/var/lib/devbox/provisioned.json"].1).unwrap();
    let was: serde_json::Value =
        serde_json::from_str(&files["/var/lib/devbox/provisioned.json"].1).unwrap();
    let keys =
        |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&record), keys(&was), "the record has the fields v2.12.0 reads, and no other");

    // And `down` of this release finds everything, and leaves the `backup/` directory alone.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "down", "--yes"], &mut out, &mut err);
    assert_eq!((code, String::from_utf8(err).unwrap().as_str()), (ExitCode::SUCCESS, ""));
    for (path, was) in files.iter().filter(|(path, _)| path.starts_with("/var/lib/devbox/backup/"))
    {
        assert_eq!(system.files().get(path), Some(was), "{path}");
    }
}

/// The same unattended run on the owner's server, whose VM has a Beszel agent the owner set up
/// by hand, on the port devbox's would take, and whose `devbox.toml` has no metrics setting:
/// the metrics agent is not mentioned, nothing in the VM is asked about it, and the files know
/// nothing of it. When moi then gives its hub's key, the other agent is named and left alone,
/// and that `up` and the unattended ones after it still succeed.
#[test]
fn the_unattended_up_leaves_an_agent_the_owner_installed_alone() {
    use devbox_tests::hosts::{Agent, HUB_KEY, agent};
    let up = |system: &FakeSystem, args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let all = ["devbox", "up", "--yes"].iter().chain(args).copied();
        let code = devbox_cli::run_on(system, all, &mut out, &mut err);
        let out = String::from_utf8(out).unwrap();
        assert_eq!(
            (code, String::from_utf8(err).unwrap().as_str()),
            (ExitCode::SUCCESS, ""),
            "{out}"
        );
        out
    };
    let system = v2_12_0();
    let hand_made =
        Agent { taken: Some("beszel-agent.service beszel-agent 812"), ..Agent::default() };
    let vm = agent(&system, hand_made);
    system
        .symlink(Path::new("releases/v2.15.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    let out = up(&system, &["--keep-asleep"]);
    assert!(!out.contains("etrics") && !out.contains("eszel"), "{out}");
    assert_eq!(vm.lock().unwrap().calls, Vec::<String>::new(), "the VM was asked about an agent");
    for (path, (_, text)) in system.files() {
        assert!(!text.contains("metrics"), "{path}");
    }
    // The run after it has nothing to do, and does not wake the VM.
    system.incus(|incus| {
        "Stopped".clone_into(&mut incus.instances.get_mut("devbox").unwrap().status);
    });
    let out = up(&system, &["--keep-asleep"]);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
    assert_eq!(system.incus(|incus| incus.instances["devbox"].status.clone()), "Stopped");

    // moi's `up` with the hub's key.
    let out = up(&system, &["--metrics-key", HUB_KEY]);
    assert!(out.contains("    metrics: no agent was installed: port 45876 in the VM is taken by beszel-agent.service (beszel-agent, pid 812), which devbox did not install: `devbox doctor --fix` asks whether to stop and disable it."), "{out}");
    // Nobody is there to answer: what would be asked is said, and nothing of it is stopped.
    assert!(out.contains("metrics: not installed. With nobody to answer, nothing of it was changed; `devbox doctor --fix` at a terminal asks this:"), "{out}");
    assert_eq!(vm.lock().unwrap().freed, None);
    assert!(out.contains("\nDone.\n"), "{out}");
    let seen = vm.lock().unwrap().clone();
    assert_eq!((seen.calls, seen.key), (vec!["on".to_owned()], None));
    // And the mornings after: nothing is asked, the sleeping VM is not woken to look again.
    system.incus(|incus| {
        "Stopped".clone_into(&mut incus.instances.get_mut("devbox").unwrap().status);
    });
    let out = up(&system, &["--keep-asleep"]);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
    assert_eq!(system.incus(|incus| incus.instances["devbox"].status.clone()), "Stopped");
    assert_eq!(vm.lock().unwrap().calls.len(), 1);
    assert!(!system.ran().iter().any(|c| c.args.iter().any(|arg| arg.contains("/dev/tty"))));
}
