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
use devbox_tests::hosts::{dokploy, failed, printed, publish, v1_0_0};

const RELEASES: &str = "https://github.com/prabhask5/devbox/releases/download";
const KUMA: &str = "https://status.example.com/api/push/FAKEpushTOKEN?status=up&msg=OK&ping=";

/// A host set up with release v1.1.0, an older one still there, and v1.2.0 the newest on GitHub.
/// `setup` is how the new release's `devbox up` goes.
fn host(setup: fn(&str) -> Option<Output>) -> (FakeSystem, Arc<Mutex<Vec<String>>>) {
    let system = dokploy();
    let options = UpOptions {
        domain: Some("example.com".to_owned()),
        kuma_updates_url: Some(KUMA.to_owned()),
        ..UpOptions::default()
    };
    setup::up(&system, &options, &mut Yes).unwrap();
    system.put("/usr/local/lib/devbox/releases/v1.0.0/devbox", "FAKE devbox v1.0.0\n");
    system.prints("uname", "x86_64\n");
    system.prints("rm", "");
    system.program("curl", |command| {
        let url = command.args.last()?;
        url.contains("/releases?").then(|| {
            printed(r#"[{"tag_name": "ssh-v0.2.0"}, {"tag_name": "v1.3.0-rc.1", "prerelease": true}, {"tag_name": "v1.2.0"}, {"tag_name": "v1.1.0"}]"#)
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
    publish(&system, "v1.2.0", false);

    let report = update::update(&system, &options()).unwrap();
    assert_eq!(report.outcome, UpdateOutcome::Updated, "{:?}", report.done);
    assert_eq!((report.from.as_deref(), report.to.as_str()), (Some("v1.1.0"), "v1.2.0"));
    for program in ["devbox", "devbox-gateway"] {
        let path = format!("/usr/local/lib/devbox/releases/v1.2.0/{program}");
        assert_eq!(system.text(&path).unwrap(), format!("FAKE {program} v1.2.0\n"));
        assert_eq!(system.files()[&path].0, 0o755);
    }
    assert_eq!(current(&system), "releases/v1.2.0");
    assert_eq!(ran(&system, "/usr/local/lib/devbox/current/devbox").len(), 1);
    // The one before is kept to go back to; older ones go.
    assert_eq!(ran(&system, "rm"), [["-rf", "/usr/local/lib/devbox/releases/v1.0.0"]]);
    assert_eq!(
        devbox_core::render::human(&report),
        "downloaded devbox v1.2.0 (amd64); it matches its SHA256SUMS\n\
         installed it in /usr/local/lib/devbox/releases/v1.2.0\n\
         /usr/local/lib/devbox/releases/v1.2.0 is now current\n\
         devbox up ran with v1.2.0, and the gateway is healthy\n\
         removed /usr/local/lib/devbox/releases/v1.0.0, an older release\n\
         devbox updated from v1.1.0 to v1.2.0.\n"
    );
    assert_eq!(
        *kuma.lock().unwrap(),
        [
            "https://status.example.com/api/push/FAKEpushTOKEN?status=up&msg=devbox%20updated%20from%20v1.1.0%20to%20v1.2.0"
        ]
    );
    let last = update::last(&system, &setup::Paths::default()).unwrap();
    assert_eq!((last["ok"].as_bool(), last["release"].as_str()), (Some(true), Some("v1.2.0")));
    let status = devbox_core::render::human(
        &setup::status(&system, &setup::StatusOptions::default()).unwrap(),
    );
    assert!(
        status.contains(
            "\n  Release     v1.2.0; last update 14:13 UTC: devbox updated from v1.1.0 to v1.2.0\n"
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
        "https://status.example.com/api/push/FAKEpushTOKEN?status=up&msg=devbox%20v1.2.0%20is%20the%20newest"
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
    publish(&system, "v1.2.0", false);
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
    assert_eq!(current(&system), "releases/v1.2.0");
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
            "devbox%20v1.2.0%20waits%20until%20nothing%20runs%20in%20the%20devbox%3B%20v1.1.0%20is%20in%20use",
            "devbox%20updated%20from%20v1.1.0%20to%20v1.2.0"
        ]
    );
}

#[test]
fn what_begins_during_the_download_is_waited_for_too() {
    let (system, _) = host(|_| printed("Everything is set up.\n"));
    publish(&system, "v1.2.0", false);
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
    publish(&system, "v1.2.0", false);
    system.set_env("DEVBOX_UPDATE_WAIT", "1");
    gateway_says(&system, &[(1, AT_WORK)]);
    let began = system.monotonic();
    let report = update::update(&system, &options()).unwrap();
    assert_eq!((report.outcome, report.ok()), (UpdateOutcome::Waiting, true));
    assert_eq!(system.monotonic().saturating_sub(began).as_secs(), 20 * 3600);
    assert_eq!(current(&system), "releases/v1.1.0");
    assert_eq!(
        devbox_core::render::human(&report),
        "not now: running: claude on pts/3\ndevbox v1.2.0 waits until nothing runs in the devbox; v1.1.0 is in use.\n"
    );
    let last = update::last(&system, &setup::Paths::default()).unwrap();
    assert_eq!((last["ok"].as_bool(), last["release"].as_str()), (Some(true), Some("v1.1.0")));
}

#[test]
fn a_sleeping_vm_and_a_person_who_asks_are_not_waited_for() {
    for person in [false, true] {
        let (system, _) = host(|_| printed("Everything is set up.\n"));
        publish(&system, "v1.2.0", false);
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
    publish(&system, "v1.2.0", true);
    let error = update::update(&system, &options()).unwrap_err().to_string();
    assert!(
        error.starts_with(
            "devbox-gateway-linux-amd64 of v1.2.0 does not match its checksum (expected "
        ),
        "{error}"
    );
    assert!(error.ends_with(". Nothing was changed."), "{error}");
    assert_eq!(current(&system), "releases/v1.1.0");
    assert_eq!(ran(&system, "/usr/local/lib/devbox/current/devbox"), Vec::<Vec<String>>::new());
    let pushed = kuma.lock().unwrap().last().unwrap().clone();
    assert!(pushed.starts_with("https://status.example.com/api/push/FAKEpushTOKEN?status=down&msg=devbox-gateway-linux-amd64%20of%20v1.2.0%20does%20not%20match"), "{pushed}");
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
    publish(&system, "v1.2.0", false);

    let report = update::update(&system, &options()).unwrap();
    assert_eq!(report.outcome, UpdateOutcome::RolledBack, "{:?}", report.done);
    assert!(!report.ok());
    assert_eq!(current(&system), "releases/v1.1.0");
    assert_eq!(*attempts.lock().unwrap(), 2);
    assert!(
        ran(&system, "systemctl")
            .contains(&vec!["restart".to_owned(), "devbox-gateway.service".to_owned()])
    );
    assert!(
        ran(&system, "rm")
            .contains(&vec!["-rf".to_owned(), "/usr/local/lib/devbox/releases/v1.2.0".to_owned()])
    );
    assert!(report.done.iter().any(|line| line.contains("reports: no VM")), "{:?}", report.done);
    assert_eq!(
        kuma.lock().unwrap().last().unwrap(),
        "https://status.example.com/api/push/FAKEpushTOKEN?status=down&msg=devbox%20v1.2.0%20failed%20its%20setup%3B%20back%20on%20v1.1.0"
    );
    let last = update::last(&system, &setup::Paths::default()).unwrap();
    assert_eq!((last["ok"].as_bool(), last["release"].as_str()), (Some(false), Some("v1.1.0")));
}

#[test]
fn with_gh_signed_in_the_build_attestations_are_verified() {
    let (system, _) = host(|_| printed(""));
    publish(&system, "v1.2.0", false);
    let verified = Arc::new(Mutex::new(true));
    let answer = Arc::clone(&verified);
    system.program("gh", move |command| match command.args.first().map(String::as_str) {
        Some("auth") => printed("Logged in to github.com\n"),
        // As gh does: who signed is the workflow that ran, not the repository that called it.
        Some("attestation")
            if *answer.lock().unwrap()
                && command.args.last().is_some_and(|signer| {
                    signer == "prabhask5/standards/.github/workflows/standards.yml"
                }) =>
        {
            printed("Verification succeeded!\n")
        }
        Some("attestation") => failed(1, "no attestations found"),
        _ => None,
    });
    let report = update::update(&system, &options()).unwrap();
    assert!(
        report.done.contains(&"its build attestations verify (gh attestation verify)".to_owned())
    );
    // Each program against who signs now, then against who signed before there were copies of standards.
    let asked = || -> Vec<String> {
        ran(&system, "gh")
            .into_iter()
            .filter(|args| args[0] == "attestation")
            .map(|args| args[2..].join(" "))
            .collect()
    };
    let expected = |program: &str, signer: &str| {
        format!(
            "/usr/local/lib/devbox/releases/v1.2.0/{program} --repo prabhask5/devbox --signer-workflow {signer}/.github/workflows/standards.yml"
        )
    };
    let (own, before) = ("prabhask5/my-standards", "prabhask5/standards");
    assert_eq!(
        asked(),
        [
            expected("devbox", own),
            expected("devbox", before),
            expected("devbox-gateway", own),
            expected("devbox-gateway", before)
        ]
    );

    // A build that was not attested here is not installed.
    *verified.lock().unwrap() = false;
    publish(&system, "v1.3.0", false);
    let error =
        update::update(&system, &UpdateOptions { release: Some("v1.3.0".to_owned()), ..options() })
            .unwrap_err();
    assert_eq!(
        error.to_string(),
        "devbox-linux-amd64 of v1.3.0 has no build attestation from prabhask5/devbox that gh can verify. Nothing was changed."
    );
    assert_eq!(current(&system), "releases/v1.2.0");
}

#[test]
fn the_command_asks_first_and_says_how_it_went() {
    let (system, _) = host(|_| printed(""));
    publish(&system, "v1.2.0", false);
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
        "download devbox v1.2.0, check it against its SHA256SUMS, and install it in /usr/local/lib/devbox/releases/v1.2.0\n\
         make it current, and set it up with its own `devbox up`; if that fails, go back to v1.1.0\n\
         Nothing was changed: run it without --dry-run to update.\n"
    );
    assert_eq!(current(&system), "releases/v1.1.0");
    // Not at a terminal, and not told --yes: nothing is done.
    let (code, out, _) = devbox(&["update"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.ends_with("Nothing was changed.\n"), "{out}");
    assert_eq!(current(&system), "releases/v1.1.0");

    let (code, out, err) = devbox(&["update", "--yes", "--json"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (report["outcome"].as_str(), report["to"].as_str()),
        (Some("updated"), Some("v1.2.0"))
    );
    assert_eq!(current(&system), "releases/v1.2.0");

    // The update is kept where moi reads it, which says "devbox updated from v1.1.0 to v1.2.0".
    let kept = devbox_core::kept::read(&system, Path::new("/var/lib/devbox/changes.jsonl"));
    let updates = devbox_core::kept::updates(&kept);
    assert_eq!(updates.len(), 1, "{kept:?}");
    assert_eq!(
        (updates[0].from.as_str(), updates[0].to.as_str(), updates[0].by.as_str()),
        ("v1.1.0", "v1.2.0", "devbox update")
    );
    assert_eq!(updates[0].time, "2026-09-21T14:13:20Z");
    let (_, log, _) = devbox(&["log", "release"]);
    assert!(
        log.contains(" devbox updated from v1.1.0 to v1.2.0, by devbox update (This server)\n  what is new: https://github.com/prabhask5/devbox/releases/tag/v1.2.0\n  because you asked for it with `devbox update`\n  undo: `devbox update --release v1.1.0`\n"),
        "{log}"
    );
}

/// What the daily update runs once a release is installed on a host that release v1.0.0 set
/// up: `devbox up --yes --keep-asleep`, with nobody there. Nothing is asked; the VM is neither
/// set aside nor changed; nothing of the host's is removed, and the files hold the keys v1.0.0
/// wrote and no other, so that the release before can be put back.
/// A config's lines, without the release's path in the VM and what only an SSH server read.
fn lines_but_ssh(text: &str) -> Vec<String> {
    let without =
        ["devbox = ", "ssh = ", "ssh_listen = ", "[ssh]", "wake_timeout = ", "listen = \":2222\""];
    text.lines()
        .filter(|line| !line.is_empty() && !without.iter().any(|key| line.starts_with(key)))
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_unattended_up_after_an_update_leaves_a_v1_0_0_host_as_that_release_reads_it() {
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
    let system = v1_0_0();
    let (files, instance) = (system.files(), vm(&system));
    system
        .symlink(Path::new("releases/v1.1.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    let (code, out, err) = up(&system);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    unasked(&system);
    // The VM: not renamed, not recreated, no setting changed and no snapshot taken. (It was
    // woken for the install, as after every release that changes what is installed in it; the
    // gateway puts it to sleep again.)
    assert_eq!(vm(&system), instance);
    assert_eq!(system.incus(|incus| incus.instances.len()), 1);
    let after = system.files();
    for (path, was) in &files {
        let Some(now) = after.get(path) else { panic!("{path} is gone") };
        // What `up` writes once, and what that release reads when it is put back.
        let kept = path.starts_with("/var/lib/devbox/gateway/")
            || [
                "/etc/devbox/authorized_keys",
                "/etc/devbox/ssh-host.json",
                // What that release reads when it is put back: its secrets, its pushes.
                "/etc/devbox/secrets.toml",
                "/etc/devbox/ntfy.toml",
            ]
            .contains(&path.as_str());
        if kept {
            assert_eq!(now, was, "{path}");
        }
    }
    // The port v1.0.0 let computers in on is closed, and moi's rules are otherwise as they were.
    let rules = "/etc/moi/firewall/rules4.txt";
    let without: String = files[rules]
        .1
        .split_inclusive('\n')
        .filter(|line| !line.contains("--dport 2222"))
        .collect();
    assert_ne!(without, files[rules].1);
    assert_eq!(after[rules].1, without);
    // The configs: the lines v1.0.0 wrote but those of its SSH server, and no other; only the
    // release's path in the VM moved.
    let lines = lines_but_ssh;
    for config in ["/etc/devbox/devbox.toml", "/etc/devbox/gateway.toml"] {
        assert_eq!(lines(&after[config].1), lines(&files[config].1), "{config}");
    }
    let record: serde_json::Value =
        serde_json::from_str(&after["/var/lib/devbox/provisioned.json"].1).unwrap();
    let was: serde_json::Value =
        serde_json::from_str(&files["/var/lib/devbox/provisioned.json"].1).unwrap();
    let keys =
        |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&record), keys(&was), "the record has the fields v1.0.0 reads, and no other");

    // And `down` of this release finds everything: what `up` made goes, the gateway's keys and
    // the VM stay, and moi's rules file loses devbox's rules and nothing else.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "down", "--yes"], &mut out, &mut err);
    assert_eq!((code, String::from_utf8(err).unwrap().as_str()), (ExitCode::SUCCESS, ""));
    let left = system.files();
    // What only its SSH server read goes with the rest.
    let ssh = |path: &str| path.contains("/ssh/") && !path.contains("upstream_ed25519_key");
    for (path, was) in files.iter().filter(|(path, _)| path.starts_with("/var/lib/devbox/gateway/"))
    {
        assert_eq!(left.get(path), (!ssh(path)).then_some(was), "{path}");
    }
    for gone in [
        "/etc/devbox/devbox.toml",
        "/etc/devbox/gateway.toml",
        "/etc/dokploy/traefik/dynamic/devbox.yml",
        "/etc/systemd/system/devbox-gateway.service",
        "/var/lib/devbox/provisioned.json",
    ] {
        assert!(!left.contains_key(gone), "{gone}");
    }
    assert_eq!(left["/etc/moi/firewall/rules4.txt"].1, "-A INPUT -i lo -j ACCEPT\n");
    assert_eq!(system.incus(|incus| incus.instances.len()), 1);
}

/// The same unattended run on a server whose VM has a Beszel agent the user set up
/// by hand, on the port devbox's would take, and whose `devbox.toml` has no metrics setting:
/// the metrics agent is not mentioned, nothing in the VM is asked about it, and the files know
/// nothing of it. When moi then gives its hub's key, the other agent is named and left alone,
/// and that `up` and the unattended ones after it still succeed.
#[test]
fn the_unattended_up_leaves_an_agent_the_user_installed_alone() {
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
    let system = v1_0_0();
    let hand_made =
        Agent { taken: Some("beszel-agent.service beszel-agent 812"), ..Agent::default() };
    let vm = agent(&system, hand_made);
    system
        .symlink(Path::new("releases/v1.1.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    let out = up(&system, &["--keep-asleep"]);
    assert!(!out.contains("etrics") && !out.contains("eszel"), "{out}");
    assert_eq!(
        vm.lock().unwrap().calls,
        Vec::<String>::new(),
        "the devbox was asked about an agent"
    );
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
    assert!(out.contains("    metrics: no agent was installed: port 45876 in the devbox is taken by beszel-agent.service (beszel-agent, pid 812), which devbox did not install: `devbox doctor --fix` asks whether to stop and disable it."), "{out}");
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

/// The night devbox 2 comes to a server of devbox 1: the first `up` leaves what devbox 1 needs to come
/// back where it is, and says so; the next one, of any later release, takes it away, and nothing
/// that was around it.
#[test]
fn what_devbox_1_used_stays_for_one_release_and_then_goes() {
    let up = |system: &FakeSystem| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args = ["devbox", "up", "--yes", "--keep-asleep"];
        let code = devbox_cli::run_on(system, args, &mut out, &mut err);
        let out = String::from_utf8(out).unwrap();
        assert_eq!(
            (code, String::from_utf8(err).unwrap().as_str()),
            (ExitCode::SUCCESS, ""),
            "{out}"
        );
        out
    };
    let release = |system: &FakeSystem, tag: &str| {
        system
            .symlink(&Path::new("releases").join(tag), Path::new("/usr/local/lib/devbox/current"))
            .unwrap();
    };
    let system = v1_0_0();
    // Its server's own shell was on.
    let shell = "\n[host_shell]\naddress = \"127.0.0.1:22\"\nssh_host_key = \"ssh-ed25519 AAAAFAKESSHD\"\nuser = \"dev\"\n";
    let config = system.text("/etc/devbox/devbox.toml").unwrap() + shell;
    system.put("/etc/devbox/devbox.toml", config);
    system.put("/etc/devbox/host_authorized_keys", "ssh-ed25519 AAAAphoneFAKE iphone\n");
    system.put("/var/lib/devbox/gateway/ssh/host_shell_ed25519_key", "FAKE key\n");
    let block = "# >>> devbox host shell: the gateway's key; `devbox up --no-host-shell` takes it out\nfrom=\"127.0.0.1\" ssh-ed25519 AAAAFAKE devbox-gateway host shell\n# <<< devbox host shell\n";
    let mine = "ssh-ed25519 FAKEkeyFAKEkeyFAKEkey dev@laptop\n";
    system.put("/home/dev/.ssh/authorized_keys", format!("{block}{mine}"));
    let was = [
        "/etc/devbox/secrets.toml",
        "/etc/devbox/ntfy.toml",
        "/etc/devbox/host_authorized_keys",
        "/var/lib/devbox/gateway/ssh/host_shell_ed25519_key",
        "/etc/devbox/authorized_keys",
        "/etc/devbox/ssh-host.json",
        "/etc/devbox/ssh-unban.json",
        "/var/lib/devbox/gateway/ssh/host_ed25519_key",
        "/var/lib/devbox/gateway/ssh/keys-used.json",
    ];
    // devbox 2 let computers in over SSH.
    for file in &was[4..] {
        system.put(file, "FAKE\n");
    }

    release(&system, "v3.0.0");
    let out = up(&system);
    assert!(out.contains("Earlier devbox\n    some of its files are not used any more"), "{out}");
    for file in was {
        assert!(system.text(file).is_some(), "{file} is gone, and the earlier devbox needs it");
    }
    assert!(system.text("/etc/devbox/devbox.toml").unwrap().ends_with(shell));
    assert!(!system.text("/etc/devbox/gateway.toml").unwrap().contains("host_shell"));
    assert_eq!(system.text("/home/dev/.ssh/authorized_keys").unwrap(), format!("{block}{mine}"));
    assert!(system.text("/etc/devbox/dev.json").unwrap().contains("\"host\":\"dev.example.com\""));

    release(&system, "v3.1.0");
    let out = up(&system);
    assert!(out.contains("- delete what the earlier devbox used and nothing reads now: "), "{out}");
    for file in was {
        assert!(system.text(file).is_none(), "{file} is there");
    }
    assert!(!system.text("/etc/devbox/devbox.toml").unwrap().contains("host_shell"));
    assert_eq!(system.text("/home/dev/.ssh/authorized_keys").unwrap(), mine);
    // Nothing of it is said again.
    let out = up(&system);
    assert!(!out.contains("arlier devbox"), "{out}");
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
}

/// DevRex has an address of its own, which a server of devbox 1 does not have yet: until it leads
/// here, `up` stops before it changes anything, so that the update goes back to devbox 1.
#[test]
fn a_server_of_devbox_1_is_left_alone_until_dev_leads_to_it() {
    let up = |system: &FakeSystem| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args = ["devbox", "up", "--yes", "--keep-asleep"];
        let code = devbox_cli::run_on(system, args, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap() + &String::from_utf8(err).unwrap())
    };
    // devbox writes the route itself: the name must resolve.
    let system = v1_0_0();
    system.program("getent", |command| {
        (command.args.last()? == "dev.example.com").then(|| failed(2, ""))?
    });
    let before = system.files();
    let (code, said) = up(&system);
    assert_eq!(code, ExitCode::from(2), "{said}");
    assert!(
        said.contains("DevRex gets an address of its own, dev.example.com, and that name does not resolve yet: at your DNS provider: an A record for dev.example.com with the address 203.0.113.7"),
        "{said}"
    );
    assert_eq!(system.files(), before);

    // The route is moi's: the address must answer as this gateway, or be behind Access.
    let moi = || {
        let system = v1_0_0();
        let config = system.text("/etc/devbox/devbox.toml").unwrap();
        system.put(
            "/etc/devbox/devbox.toml",
            config.replace("provider = \"traefik-file\"", "provider = \"none\""),
        );
        system.put(
            "/etc/devbox/ssh-host.json",
            "{\"command\":\"moi devbox\",\"host\":\"devbox.example.com\",\"v\":1}\n",
        );
        system
    };
    let system = moi();
    system.program("curl", |command| {
        command
            .args
            .last()?
            .starts_with("https://dev.example.com/")
            .then(|| printed("404 page not found\n"))?
    });
    let before = system.files();
    let (code, said) = up(&system);
    assert_eq!(code, ExitCode::from(2), "{said}");
    assert!(said.contains("moi does not route it to the gateway yet: with the newest moi, `moi devbox update` at a terminal adds the route. Nothing was changed."), "{said}");
    assert_eq!(system.files(), before);

    // moi makes the route itself once the plan is agreed to: nothing has to answer before.
    let options = setup::UpOptions { routes_follow: true, ..setup::UpOptions::default() };
    let report = setup::up(&system, &options, &mut setup::Yes).unwrap();
    assert_eq!(report.dev_host, "dev.example.com");
    assert!(system.text("/etc/devbox/dev.json").is_some());

    // It answers: devbox 2 is set up.
    let system = moi();
    let (code, said) = up(&system);
    assert_eq!(code, ExitCode::SUCCESS, "{said}");
    assert!(
        said.contains("moi's routes: https://dev.example.com and https://code.example.com to "),
        "{said}"
    );
}

/// An embedder can see that the server runs a devbox of an earlier major than its own.
#[test]
fn an_earlier_major_is_said_and_the_same_one_is_not() {
    let system = dokploy();
    let paths = setup::Paths::default();
    let installed = |tag: &str| {
        let (to, at) = (format!("releases/{tag}"), Path::new("/usr/local/lib/devbox/current"));
        system.symlink(Path::new(&to), at).unwrap();
        update::behind(&system, &paths)
    };
    assert_eq!(installed("v1.23.0").as_deref(), Some("v1.23.0"));
    assert_eq!(installed(&format!("v{}", devbox_core::CORE_VERSION)), None);
    assert_eq!(installed("v99.0.0"), None);
}

/// What an embedder does before an update: said in the question, done once it is agreed to and
/// before anything is installed; where it fails, nothing is.
#[test]
fn an_embedders_work_comes_before_the_update() {
    use devbox_core::commands::{Front, UpdateExtras, update_with};
    use devbox_core::setup::update::UpdateReport;
    use devbox_core::talk::Answers;

    struct Route(Vec<String>, Result<(), String>);
    impl UpdateExtras for Route {
        fn before_said(&mut self, planned: &UpdateReport) -> Option<String> {
            Some(format!("moi routes dev.example.com for {}", planned.to))
        }
        fn before(
            &mut self,
            planned: &UpdateReport,
            _: &mut dyn std::io::Write,
        ) -> Result<(), String> {
            self.0.push(planned.to.clone());
            self.1.clone()
        }
        fn after(&mut self, updated: &UpdateReport, _: &mut dyn std::io::Write) {
            self.0.push(format!("after {}", updated.to));
        }
    }
    let run = |answer: &'static str, yes: bool, result: Result<(), String>| {
        let (system, _) = host(|_| printed(""));
        publish(&system, "v1.2.0", false);
        let asked = std::cell::RefCell::new(String::new());
        let reply = |question: &str, _: bool| {
            asked.borrow_mut().push_str(question);
            Some(answer.to_owned())
        };
        let terminal = Answers::new(&reply);
        let front = Front { system: &system, program: "moi devbox", terminal: &terminal };
        let mut extras = Route(Vec::new(), result);
        let mut out = Vec::new();
        let done =
            update_with(&front, &UpdateOptions::default(), (yes, false), &mut extras, &mut out);
        (done.map_err(|why| why.message), extras.0, current(&system), asked.into_inner())
    };
    let (done, did, now, asked) = run("y", false, Ok(()));
    assert!(done.unwrap().changed);
    assert_eq!(
        (did, now.as_str()),
        (vec!["v1.2.0".to_owned(), "after v1.2.0".to_owned()], "releases/v1.2.0")
    );
    assert!(
        asked
            .replace('\n', " ")
            .contains("first, moi routes dev.example.com for v1.2.0. Then v1.2.0"),
        "{asked}"
    );
    // A dry run says it, and does nothing.
    let (system, _) = host(|_| printed(""));
    let terminal = Answers::new(&|_: &str, _: bool| None);
    let front = Front { system: &system, program: "moi devbox", terminal: &terminal };
    let mut extras = Route(Vec::new(), Ok(()));
    let mut out = Vec::new();
    let dry = UpdateOptions { dry_run: true, ..UpdateOptions::default() };
    update_with(&front, &dry, (false, false), &mut extras, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.ends_with("\nBefore that, moi routes dev.example.com for v1.2.0.\n"), "{out}");
    assert_eq!(extras.0, Vec::<String>::new());
    // A no: neither.
    let (done, did, now, _) = run("n", false, Ok(()));
    assert!(!done.unwrap().changed);
    assert_eq!((did.len(), now.as_str()), (0, "releases/v1.1.0"));
    // Agreed to beforehand, and it fails.
    let (done, did, now, asked) = run("", true, Err("Cloudflare said no".to_owned()));
    assert_eq!(done.unwrap_err(), "devbox update: Cloudflare said no");
    assert_eq!((did.len(), now.as_str(), asked.as_str()), (1, "releases/v1.1.0", ""));
}

/// An update at a terminal that brings DevRex ends as a first `up` does: with the link that makes
/// the passcode. At night the command is said.
#[test]
fn an_update_ends_with_the_passcode_while_nobody_can_sign_in() {
    use devbox_core::commands::{self, Front};
    use devbox_core::talk::Answers;
    use devbox_tests::hosts::{LINK, NOBODY_IN};

    let updated = |yes: bool| {
        let (system, _) = host(|_| printed(""));
        publish(&system, "v1.2.0", false);
        NOBODY_IN.set(true);
        LINK.set(vec!["new", "used"]);
        let agree = |_: &str, _: bool| Some("y".to_owned());
        let terminal = Answers::new(&agree);
        let front = Front { system: &system, program: "devbox", terminal: &terminal };
        let mut out = Vec::new();
        commands::update(&front, &UpdateOptions::default(), (yes, false), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    let out = updated(false);
    assert!(out.contains("https://dev.example.com/link/"), "{out}");
    assert!(out.ends_with("Your devbox is ready.\n"), "{out}");
    let out = updated(true);
    assert!(out.contains("Nobody can sign in to DevRex yet: `devbox passcode`"), "{out}");
}
