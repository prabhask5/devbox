//! `devbox up` and `devbox down` on a machine that exists only in memory: what is planned
//! (golden files in `tests/fixtures/setup/`, rewritten with `UPDATE_GOLDEN=1`), what is done to
//! Incus and to the host's files, that doing it twice changes nothing, and that `down` removes
//! what `up` made and nothing else.

use std::collections::BTreeMap;
use std::process::ExitCode;

use devbox_core::fake::{FakeInstance, FakeSystem};
use devbox_core::system::{Output, System};
use devbox_tests::hosts::{VM_FINE, dokploy, hand_made, host, stranger};
use serde_json::{Value, json};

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

fn golden(name: &str, actual: &str) {
    let path = format!("tests/fixtures/setup/{name}");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(devbox_tests::repo(&path), actual).unwrap();
    }
    assert_eq!(actual, devbox_tests::read(&path), "{path}");
}

/// The plan `devbox up <args> --dry-run` prints, which must leave the machine as it is.
fn plan(system: &FakeSystem, name: &str, args: &[&str]) -> String {
    let before =
        (system.files(), system.incus(|incus| incus.instances.keys().cloned().collect::<Vec<_>>()));
    let mut all = vec!["up"];
    all.extend(args);
    all.push("--dry-run");
    let (code, out, err) = devbox(system, &all);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    golden(name, &out);
    let after =
        (system.files(), system.incus(|incus| incus.instances.keys().cloned().collect::<Vec<_>>()));
    assert_eq!(before, after, "a dry run changed the machine");
    out
}

const FRESH: [&str; 4] = ["--domain", "example.com", "--wake-password-file", "/run/secrets/wake"];

#[test]
fn the_plan_for_a_fresh_host_with_dokploy() {
    let out = plan(&dokploy(), "plan-fresh.txt", &["--domain", "example.com"]);
    assert!(out.contains(" 4. Incus instance\n    + create devbox: images:ubuntu/26.04/cloud, 3 CPU, 5GiB memory, 60GiB disk, 10.77.0.10 on incusbr0"), "{out}");
}

#[test]
fn plans_for_other_ways_to_route_and_to_firewall() {
    // A Traefik that is not Dokploy's, with a certificate resolver on the editor's router.
    let traefik = host();
    traefik.put(
        "/etc/traefik/dynamic/apps.yml",
        "http:\n  routers:\n    code:\n      rule: Host(`code.example.com`)\n      entryPoints: [https]\n      service: code\n      tls:\n        certResolver: letsencrypt\n",
    );
    traefik.program("docker", |command| {
        (command.args.get(2).map(String::as_str) == Some("proxy"))
            .then(|| devbox_tests::hosts::printed("172.20.0.0/16 172.20.0.1\n"))
            .flatten()
    });
    let out = plan(
        &traefik,
        "plan-traefik.txt",
        &[
            "--domain",
            "example.com",
            "--traefik-file",
            "/etc/traefik/dynamic/devbox.yml",
            "--traefik-network",
            "proxy",
        ],
    );
    assert!(
        out.contains(
            "+ write /etc/traefik/dynamic/devbox.yml: code.example.com → http://172.20.0.1:8080"
        ),
        "{out}"
    );

    let out =
        plan(&host(), "plan-routing-none.txt", &["--domain", "example.com", "--routing", "none"]);
    assert!(
        out.contains("left to you: route https://code.example.com to http://127.0.0.1:8080"),
        "{out}"
    );

    let ufw = dokploy();
    // ufw with a rule of devbox's for a port the gateway no longer has: it is replaced.
    ufw.program("ufw", |command| match command.args.first().map(String::as_str) {
        Some("status") => devbox_tests::hosts::printed("Status: active\n"),
        Some("show") => devbox_tests::hosts::printed("Added user rules (see 'ufw status' for running firewall):\nufw allow 2022/tcp comment 'devbox: gateway'\nufw allow 22/tcp\n"),
        _ => None,
    });
    plan(&ufw, "plan-firewall-ufw.txt", &["--domain", "example.com"]);

    let nftables = dokploy();
    nftables.put("/etc/nftables.conf", "flush ruleset\n");
    nftables.prints("nft", "nftables v1.1.1\n");
    plan(&nftables, "plan-firewall-nftables.txt", &["--domain", "example.com"]);

    let moi = dokploy();
    moi.put("/etc/moi/moi.toml", "");
    moi.prints("moi", "moi 0.4.0\n");
    plan(&moi, "plan-firewall-moi.txt", &["--domain", "example.com"]);

    let out = plan(
        &dokploy(),
        "plan-firewall-none.txt",
        &["--domain", "example.com", "--firewall", "none"],
    );
    assert!(
        out.contains(
            "left to you: allow tcp 2222 from anywhere, tcp 172.18.0.1:8080 from 172.18.0.0/16"
        ),
        "{out}"
    );
}

#[test]
fn a_host_that_is_not_ready_is_told_everything_at_once() {
    let bare = FakeSystem::new();
    bare.prints("id", "1000\n");
    bare.incus(|incus| incus.version = None);
    let (code, out, err) = devbox(&bare, &["up", "--domain", "example.com", "--dry-run"]);
    assert_eq!((code, out.as_str()), (ExitCode::from(2), ""));
    golden("preflight-nothing-there.txt", &err);

    let old = dokploy();
    old.incus(|incus| incus.version = Some("5.21.2".to_owned()));
    let (_, _, err) = devbox(&old, &["up", "--domain", "example.com", "--dry-run"]);
    assert_eq!(
        err,
        "devbox up cannot start:\n  ✗ Incus 5.21.2 is too old: devbox needs Incus 6.0 or newer.\n"
    );
}

#[test]
fn what_is_missing_or_in_the_way_is_said_with_what_to_do() {
    let ask = |system: &FakeSystem, args: &[&str]| devbox(system, args).2;
    assert!(
        ask(&dokploy(), &["up", "--dry-run"])
            .starts_with("which domain? Pass --domain example.com")
    );
    let nobody = dokploy();
    nobody.set_env("SUDO_USER", "");
    assert!(ask(&nobody, &["up", "--domain", "example.com", "--dry-run"]).starts_with(
        "which user in the devbox? Run `devbox up` on a terminal and it asks, or pass --user"
    ));
    // A Traefik file where devbox writes its own, which devbox did not write, is not replaced.
    let routed = dokploy();
    routed.put(
        "/etc/dokploy/traefik/dynamic/devbox.yml",
        "http:\n  routers:\n    code:\n      rule: Host(`code.example.com`)\n",
    );
    assert_eq!(
        ask(&routed, &["up", "--domain", "example.com", "--dry-run"]),
        "/etc/dokploy/traefik/dynamic/devbox.yml is there, and devbox did not write it. Move it away (a router in it for code.example.com must go, or Traefik has two), or have devbox write its routes elsewhere with `devbox up --traefik-file /etc/dokploy/traefik/dynamic/devbox-gateway.yml`. Nothing was changed.\n"
    );
    // A port of the gateway's that something else has is said with the flag that moves it.
    let taken = dokploy();
    taken.program("ss", |_| {
        devbox_tests::hosts::printed(
            "LISTEN 0 128 0.0.0.0:2222 0.0.0.0:* users:((\"sshd\",pid=1,fd=3))\n",
        )
    });
    let (_, out, err) = devbox(&taken, &["up", "--domain", "example.com", "--dry-run"]);
    assert!(err.contains("give the gateway another port: `devbox up --ssh-port 2223`"), "{err}");
    let (code, out2, err) =
        devbox(&taken, &["up", "--domain", "example.com", "--ssh-port", "2022", "--dry-run"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}{out2}");
    assert!(out2.contains("tcp 2022 from anywhere"), "{out2}");
    assert!(
        ask(&dokploy(), &["up", "--domain", "not a domain", "--dry-run"])
            .contains("do not make a valid configuration")
    );
    assert!(
        ask(&dokploy(), &["up", "--domain", "example.com", "--no-agents", "gemini", "--dry-run"])
            .starts_with("--no-agents gemini")
    );
    assert!(
        ask(&dokploy(), &["up", "--domain", "example.com", "--memory", "plenty", "--dry-run"])
            .starts_with("--memory plenty is not a size")
    );
    let full = dokploy();
    full.incus(|incus| incus.pool_bytes = (100 << 30, 3 << 30));
    assert_eq!(
        ask(&full, &["up", "--domain", "example.com", "--dry-run"]),
        "the storage pool default has 3 GiB free, and saving the devbox's memory on sleep needs 6GiB. Free some space or grow the pool, then run devbox up again.\n"
    );
    // Without a terminal and without files there are no passwords, and nothing is started.
    let (code, _, err) = devbox(&dokploy(), &["up", "--domain", "example.com", "--yes"]);
    assert_eq!(
        (code, err.as_str()),
        (
            ExitCode::from(2),
            "devbox up needs a password to wake the devbox with: this server has none stored. Run `devbox up` without --yes on a terminal and it asks for one; or put one in a file only root can read and pass that file with --wake-password-file.\n"
        )
    );
    let empty = dokploy();
    empty.put("/run/secrets/wake", "\n");
    assert_eq!(
        ask(
            &empty,
            &[
                "up",
                "--domain",
                "example.com",
                "--wake-password-file",
                "/run/secrets/wake",
                "--yes"
            ]
        ),
        "devbox up: /run/secrets/wake is empty\n"
    );
}

/// Every change `up` makes is shown as it is made, summed up at the end of the run, and kept:
/// `devbox log` shows each again with what made it and why, and `--json` gives them to scripts
/// and to moi (`devbox_core::kept`).
#[test]
fn up_sums_up_what_it_changed_and_devbox_log_keeps_it() {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let summary = format!("\nWhat changed in this run ({} changes):\n  This server\n", kept.len());
    assert!(kept.len() > 10, "{kept:?}");
    assert!(out.contains(&summary), "{out}");
    assert!(
        out.ends_with(
            "Every change is kept: `devbox log` shows them again, with what made each.\n"
        ),
        "{out}"
    );
    assert!(out.contains("  The devbox\n    - create devbox: images:ubuntu/26.04/cloud,"), "{out}");
    assert!(kept.iter().all(|kept| kept.change.by == "devbox up"), "{kept:?}");
    let user = kept
        .iter()
        .find(|kept| kept.change.what.starts_with("create the system user devbox-gateway"))
        .unwrap();
    assert_eq!(user.change.transition(), "not there → made");
    assert_eq!(user.change.why, "the gateway runs as a user of its own, with its own keys");
    // Every change says before → after, why and its undo, never a placeholder.
    every_change_is_whole(&kept);

    let (code, log, _) = devbox(&system, &["log", "system user"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(
        log.contains(" devbox up changed create the system user devbox-gateway, which the gateway runs as (This server)\n  not there → made\n  because the gateway runs as a user of its own, with its own keys\n  undo: `devbox down`, which takes away what `devbox up` set up on this server, this with it\n"),
        "{log}"
    );
    assert!(!log.contains("create devbox:"), "only what says the word: {log}");
    let (_, json, _) = devbox(&system, &["log", "--json"]);
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json.as_array().map(Vec::len), Some(kept.len()));
    assert_eq!(json[0]["by"], "devbox up");

    // Nothing to change: nothing summed up, nothing more kept, no file rewritten.
    let (_, again, _) = devbox(&system, &args);
    assert!(!again.contains("What changed in this run"), "{again}");
    assert!(!again.contains("ssh-host.json:"), "{again}");
    assert_eq!(
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"))
            .len(),
        kept.len()
    );

    // A setting changed: the file's change names the setting, before and after.
    let mut changed = args.clone();
    changed.extend(["--idle", "20m"]);
    let (code, out, err) = devbox(&system, &changed);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let all =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let gateway = all[kept.len()..]
        .iter()
        .find(|kept| kept.change.what.starts_with("replace /etc/devbox/gateway.toml"))
        .unwrap_or_else(|| panic!("{out}"));
    assert_eq!(gateway.change.transition(), "sleep.idle = \"5m\" → sleep.idle = \"20m\"");
    every_change_is_whole(&all);
}

/// A run that changes one setting gives that setting's own undo: no change of it is undone by
/// taking the whole devbox down.
#[test]
fn a_change_to_one_setting_has_its_own_undo_and_never_down() {
    let path = std::path::Path::new("/var/lib/devbox/changes.jsonl");
    for setting in [
        &["--idle", "20m"][..],
        &["--ssh-port", "2200"],
        &["--cleanup", "off"],
        &["--metrics-key", devbox_tests::hosts::HUB_KEY],
        &["--ntfy-url", "https://ntfy.example.com", "--ntfy-topic", "FAKEtopic"],
        &["--no-agents", "codex"],
    ] {
        let system = dokploy();
        let mut args = vec!["up"];
        args.extend(FRESH);
        args.push("--yes");
        let (code, out, _) = devbox(&system, &args);
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
        let before = devbox_core::kept::read(&system, path).len();
        let config = system.text("/etc/devbox/devbox.toml");
        args.extend(setting);
        let (code, out, err) = devbox(&system, &args);
        assert_eq!(code, ExitCode::SUCCESS, "{setting:?}: {out}{err}");
        let kept = devbox_core::kept::read(&system, path);
        let made = &kept[before..];
        assert!(!made.is_empty(), "{setting:?} changed nothing: {out}");
        for kept in made {
            let undo = kept.change.undo.as_deref().unwrap_or_default();
            assert!(!undo.contains(" down`"), "{setting:?}: {:?}", kept.change);
        }
        every_change_is_whole(made);
        // The undo of the settings file's change is that one setting's, and running it puts
        // the file back as it was.
        let file = made
            .iter()
            .find(|kept| kept.change.what.starts_with("replace /etc/devbox/"))
            .unwrap_or_else(|| panic!("{setting:?}: {made:?}"));
        let undo = file.change.undo.clone().unwrap_or_default();
        let command = undo.strip_prefix("`devbox ").and_then(|rest| rest.split_once('`'));
        let Some((command, rest)) = command else { panic!("{setting:?}: {undo}") };
        if rest.is_empty() {
            let words = shell_words(command);
            let mut back: Vec<&str> = words.iter().map(String::as_str).collect();
            back.push("--yes");
            let (code, out, err) = devbox(&system, &back);
            assert_eq!(code, ExitCode::SUCCESS, "{undo}: {out}{err}");
            assert_eq!(system.text("/etc/devbox/devbox.toml"), config, "{setting:?}, after {undo}");
        }
    }
}

/// The question that asks to apply a plan names `down` as its undo only at a first setup; a
/// later run's names each change's own.
#[test]
fn the_plans_undo_is_down_only_at_a_first_setup() {
    use devbox_core::commands::{self, Front, NoExtras, UpFlags};
    use devbox_core::setup::UpOptions;
    let system = dokploy();
    let apply = |options: UpOptions| {
        let asked = std::cell::RefCell::new(Vec::new());
        let ask = |question: &str, _: bool| {
            asked.borrow_mut().push(question.to_owned());
            Some(if question.ends_with("Apply? [y/N] ") { "n" } else { "" }.to_owned())
        };
        let front = Front {
            system: &system,
            program: "devbox",
            terminal: &devbox_core::talk::Answers::new(&ask),
        };
        let _ = commands::up(&front, options, &UpFlags::default(), &mut NoExtras, &mut Vec::new());
        let asked = asked.borrow();
        let apply = asked.iter().find(|q| q.ends_with("Apply? [y/N] ")).expect("asked to apply");
        apply.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let domain = || UpOptions { domain: Some("example.com".to_owned()), ..UpOptions::default() };
    let first = apply(domain());
    assert!(
        first.contains("Undo: `devbox down` takes away what devbox added; nothing of yours goes."),
        "{first}"
    );
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, _) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    let later = apply(UpOptions { idle: Some("20m".to_owned()), ..domain() });
    assert!(
        later.contains("Undo: each change says its own as it is made: `devbox up --idle 5m`."),
        "{later}"
    );
    assert!(!later.contains("devbox down"), "{later}");
}

/// `devbox log` lists newest first, as `moi log` does, and every entry names
/// what made it: a change kept outside a run's record gets the command that runs.
#[test]
fn devbox_log_is_newest_first_and_names_what_made_each() {
    use devbox_core::talk::{Change, Place};
    let system = host();
    let file = std::path::Path::new("/var/lib/devbox/changes.jsonl");
    let start = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000);
    system.set_now(start);
    {
        let _by = devbox_core::talk::by("devbox sync");
        let older = Change::new(Place::Devbox, "the older thing", "a test")
            .before("a")
            .after("b")
            .undo("none: a test");
        devbox_core::kept::keep(&system, file, &[older]).unwrap();
    }
    system.set_now(start + std::time::Duration::from_secs(3600));
    let newer = Change::new(Place::Devbox, "the newer thing", "a test")
        .before("c")
        .after("d")
        .undo("none: a test");
    devbox_core::kept::keep(&system, file, &[newer]).unwrap();
    let (code, log, _) = devbox(&system, &["log"]);
    assert_eq!(code, ExitCode::SUCCESS);
    let newer = log.find("the newer thing").unwrap();
    let older = log.find("the older thing").unwrap();
    assert!(newer < older, "newest first:\n{log}");
    assert!(log.contains(" devbox sync changed the older thing"), "{log}");
    assert!(!log.contains("  changed "), "every entry names what made it:\n{log}");
    let kept = devbox_core::kept::read(&system, file);
    assert!(kept.iter().all(|kept| !kept.change.by.is_empty()), "{kept:?}");
}

/// Every kept change says what it was, what it is, why, and how to undo it, in its own words.
fn every_change_is_whole(kept: &[devbox_core::talk::Kept]) {
    for kept in kept {
        let change = &kept.change;
        let words = [change.before.as_deref(), change.after.as_deref(), Some(change.why.as_str())];
        for word in words.into_iter().flatten() {
            assert!(
                !["as it was", "changed", "done", ""].contains(&word)
                    && !word.contains("of the plan"),
                "a placeholder in {change:?}"
            );
        }
        assert!(change.before.is_some() || change.after.is_some(), "{change:?}");
        // Never a placeholder for what it was, and the undo is one whole command or "none"
        // and why.
        assert!(
            change
                .before
                .as_deref()
                .is_none_or(|before| !before.contains("left it before") && before != "not said"),
            "a placeholder in {change:?}"
        );
        let undo = change.undo.as_deref().unwrap_or_default();
        assert!(
            (undo.starts_with("`devbox ") && undo[1..].contains('`')) || undo.starts_with("none: "),
            "an undo that is not a whole command, or none and why: {change:?}"
        );
        undo_parses(undo);
        // No `<…>` for the user to fill in, in any part of it.
        for text in [
            Some(change.what.as_str()),
            change.before.as_deref(),
            change.after.as_deref(),
            Some(change.why.as_str()),
            change.undo.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            assert!(!has_placeholder(text), "a <placeholder> in {change:?}");
        }
    }
}

/// Whether `text` holds a `<…>` placeholder: `<` and a lowercase word, up to `>`.
fn has_placeholder(text: &str) -> bool {
    text.match_indices('<').any(|(at, _)| {
        let rest = &text[at + 1..];
        rest.split_once('>').is_some_and(|(inside, _)| {
            inside.starts_with(|c: char| c.is_ascii_lowercase())
                && inside
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || " _.-".contains(c))
        })
    })
}

/// An undo that is a devbox command is one devbox takes, as the shell gives it its words.
pub(crate) fn undo_parses(undo: &str) {
    let Some(command) =
        undo.strip_prefix('`').and_then(|rest| rest.split_once('`')).map(|(c, _)| c)
    else {
        return;
    };
    if !command.starts_with("devbox ") {
        return;
    }
    let words = shell_words(command);
    if let Err(why) = devbox_cli::parses(&words) {
        panic!("the undo {undo:?} is not a command devbox takes: {why}");
    }
}

/// The words a POSIX shell makes of `line`: split at spaces, with 'single quotes' and the
/// '\'' that `quoted` writes for a quote inside them.
fn shell_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if !quoted => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            ' ' if !quoted => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => word.push(c),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

fn instance(system: &FakeSystem, name: &str) -> (BTreeMap<String, String>, Value) {
    system.incus(|incus| {
        let instance = &incus.instances[name];
        (instance.config.clone(), json!(instance.devices))
    })
}

#[test]
#[allow(clippy::too_many_lines)] // one host, followed from nothing to set up to undone
fn a_fresh_host_is_set_up_and_a_second_run_changes_nothing() {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains("\nDone.\n\nYour devbox\n\n  Editor   https://code.example.com\n  SSH      devbox.example.com\n  Repositories    not cloned or synced: there is no GitHub token. `devbox up` on a terminal asks for one\n\n  A phone or a computer   `devbox pair`   a QR code for the phone's camera, or one block to paste: its key goes in by itself\n\n  In the Rex app, add a host for each line: paste it as the Server Address. A host Rex has already needs nothing.\n    The devbox          ssh://dev@devbox.example.com:22\n\nsent a test push to https://ntfy.sh\n\nPushes to your phone go through ntfy. In the ntfy app, subscribe to:\n\n  https://ntfy.sh/devbox-"), "{out}");

    // The instance, exactly as asked of Incus.
    let created = system.incus(|incus| incus.instances["devbox"].created_from.clone());
    assert_eq!(created["type"], "virtual-machine");
    assert_eq!(
        created["source"],
        json!({"type": "image", "mode": "pull", "protocol": "simplestreams", "server": "https://images.linuxcontainers.org", "alias": "ubuntu/26.04/cloud"})
    );
    let cloud_init = created["config"]["cloud-init.user-data"].as_str().unwrap();
    assert!(cloud_init.starts_with("#cloud-config\n") && cloud_init.contains("  - name: dev\n") && cloud_init.contains("    ssh_authorized_keys:\n      - ssh-ed25519 FAKEkeyFAKEkeyFAKEkey dev@laptop\npackage_update"), "{cloud_init}");
    let (config, devices) = instance(&system, "devbox");
    let settings: BTreeMap<&str, &str> = config
        .iter()
        .filter(|(key, _)| *key != "cloud-init.user-data")
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        settings,
        BTreeMap::from([
            ("boot.autostart", "false"),
            ("limits.cpu", "3"),
            ("limits.memory", "5GiB"),
            ("migration.stateful", "true"),
            // the mark that says devbox made it
            ("user.devbox", "true"),
        ])
    );
    assert_eq!(
        devices,
        json!({
            "eth0": {"ipv4.address": "10.77.0.10", "name": "eth0", "network": "incusbr0", "type": "nic"},
            "root": {"path": "/", "pool": "default", "size": "60GiB", "size.state": "6GiB", "type": "disk"},
        })
    );
    assert_eq!(system.incus(|incus| incus.instances["devbox"].status.clone()), "Running");

    // The host's files, with their modes.
    let files = system.files();
    let (mode, secrets) = &files["/etc/devbox/secrets.toml"];
    assert_eq!(*mode, 0o600);
    let parsed = devbox_core::config::host_secrets("secrets.toml", secrets).unwrap().value;
    assert!(
        devbox_core::password::verify(parsed.wake_password_hash.expose(), "FAKE-wake-password")
            .unwrap()
    );
    assert_eq!(parsed.cookie_secret.expose().len(), 64);
    // The gateway's, which reads only files of its own; and so are its keys and the ntfy settings.
    for path in [
        "/etc/devbox/secrets.toml",
        "/etc/devbox/ntfy.toml",
        "/var/lib/devbox/gateway/ssh/upstream_ed25519_key",
    ] {
        assert_eq!(system.owner(path), Some((998, 997)), "{path}");
    }
    let (mode, ntfy) = &files["/etc/devbox/ntfy.toml"];
    assert_eq!(*mode, 0o600);
    let topic = devbox_core::config::ntfy("ntfy.toml", ntfy).unwrap().value.topic;
    assert!(topic.expose().starts_with("devbox-") && topic.expose().len() == 29, "{ntfy}");
    // The gateway runs, and updates daily, as units of the host.
    for unit in ["devbox-gateway.service", "devbox-update.service", "devbox-update.timer"] {
        assert_eq!(files[&format!("/etc/systemd/system/{unit}")].0, 0o644, "{unit}");
    }
    let ran: Vec<String> = system
        .ran()
        .iter()
        .map(|command| format!("{} {}", command.program, command.args.join(" ")))
        .collect();
    for line in [
        "useradd --system --user-group --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin devbox-gateway",
        "systemctl daemon-reload",
        "systemctl enable --now devbox-gateway.service devbox-update.timer",
    ] {
        assert!(ran.contains(&line.to_owned()), "{line}\n{ran:#?}");
    }
    let (mode, config_text) = &files["/etc/devbox/devbox.toml"];
    assert_eq!(*mode, 0o644);
    golden("devbox.toml", config_text);
    // What the gateway reads: the same settings, in the file the gateway parses (Go, held to
    // the same fixtures as config::gateway), with the VM's host key recorded.
    let gateway_text = &files["/etc/devbox/gateway.toml"].1;
    golden("gateway.toml", gateway_text);
    let gateway = devbox_core::config::gateway("gateway.toml", gateway_text).unwrap();
    assert_eq!(gateway.warnings, [] as [String; 0]);
    assert_eq!(gateway.value.user, "dev");
    assert_eq!(gateway.value.http.host.as_deref(), Some("code.example.com"));
    assert!(gateway.value.vm.ssh_host_key.is_some());
    golden("traefik-devbox.yml", &files["/etc/dokploy/traefik/dynamic/devbox.yml"].1);

    // What went into the VM: the bundle, and the installer ran as root.
    system.incus(|incus| {
        let vm = &incus.instances["devbox"];
        let pushed: Vec<(&str, u32)> = vm.files.iter().map(|(path, file)| (path.as_str(), file.mode)).collect();
        assert_eq!(pushed, [
            ("/home/dev/.config/devbox/ntfy.toml", 0o600),
            ("/var/lib/devbox-install/agents.sh", 0o644),
            ("/var/lib/devbox-install/bin/devbox", 0o755),
            // Which release that file is, and its checksum: the installer takes it only with this.
            ("/var/lib/devbox-install/bin/devbox.release", 0o644),
            ("/var/lib/devbox-install/code-server/settings.json", 0o644),
            ("/var/lib/devbox-install/dotfiles.sh", 0o644),
            ("/var/lib/devbox-install/env", 0o600),
            ("/var/lib/devbox-install/install.sh", 0o644),
            ("/var/lib/devbox-install/mac/bridge", 0o644),
            ("/var/lib/devbox-install/mac/mac", 0o644),
            ("/var/lib/devbox-install/packages.txt", 0o644),
            ("/var/lib/devbox-install/rex/devbox.lua", 0o644),
            ("/var/lib/devbox-install/root/devbox-root", 0o644),
            ("/var/lib/devbox-install/units/devbox-alerts.service", 0o644),
            ("/var/lib/devbox-install/units/devbox-clean.service", 0o644),
            ("/var/lib/devbox-install/units/devbox-clean.timer", 0o644),
            ("/var/lib/devbox-install/units/devbox-context.service", 0o644),
            ("/var/lib/devbox-install/units/devbox-context.timer", 0o644),
            ("/var/lib/devbox-install/units/devbox-docker-proxy.service", 0o644),
            ("/var/lib/devbox-install/units/devbox-sync.service", 0o644),
            ("/var/lib/devbox-install/units/devbox-sync.timer", 0o644),
        ]);
        let text = |path: &str| String::from_utf8(vm.files[&format!("/var/lib/devbox-install/{path}")].data.clone()).unwrap();
        assert_eq!(text("env"), "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS='claude codex opencode'\nRELEASE='v1.1.0'\nREPO='prabhask5/devbox'\n");
        // Nothing is installed before the first boot has finished creating the user.
        let waited = vm.executed.iter().position(|(command, _)| command.last().is_some_and(|script| script.contains("cloud-init status --wait")));
        let looked_up = vm.executed.iter().position(|(command, _)| command.last().is_some_and(|script| script.starts_with("id -u 'dev'")));
        assert!(waited.is_some() && waited < looked_up, "{:?}", vm.executed);
        let installed = vm.executed.iter().position(|(command, user)| command == &["bash", "/var/lib/devbox-install/install.sh"] && user.is_none());
        assert!(installed.is_some(), "{:?}", vm.executed);
        // The VM's clock is the host's before anything is installed: apt refuses lists from the future.
        let clock = vm.executed.iter().position(|(command, user)| command.len() == 4 && command[..3] == ["date", "-u", "-s"] && command[3].starts_with('@') && user.is_none());
        assert!(clock.is_some() && clock < installed, "{:?}", vm.executed);
        // Then the VM lets the gateway's own key in, from the bridge and nowhere else.
        let trusted = vm.executed.iter().position(|(command, user)| command.get(2).is_some_and(|script| script.contains("authorized_keys")) && user.is_none()).unwrap();
        assert!(installed < Some(trusted), "{:?}", vm.executed);
        assert_eq!(vm.executed[trusted].0[4..], ["dev", "from=\"10.77.0.1\",no-X11-forwarding ssh-ed25519 AAAAFAKEGATEWAYUPSTREAMKEY devbox-gateway"]);
    });

    // The same command again: nothing to do, and nothing done.
    let before = (system.files(), instance(&system, "devbox"), system.ran().len());
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("plan-rerun.txt", &out);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
    assert_eq!((system.files(), instance(&system, "devbox")), (before.0.clone(), before.1));
    // And without any option at all: what was set up is what is kept.
    let (_, out, _) = devbox(&system, &["up", "--yes"]);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");

    // Down: what `up` made is gone; the VM stays, and so does what brings SSH back as it was.
    let (code, out, err) = devbox(&system, &["down", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("down.txt", &out);
    let left: Vec<String> = system
        .files()
        .into_keys()
        .filter(|path| path.starts_with("/etc/") || path.starts_with("/var/lib/devbox/"))
        .collect();
    assert_eq!(
        left,
        [
            "/etc/devbox/authorized_keys",
            "/etc/devbox/ntfy.toml",
            "/etc/devbox/secrets.toml",
            "/etc/dokploy/traefik/dynamic/dokploy.yml",
            "/etc/dokploy/traefik/traefik.yml",
            "/var/lib/devbox/changes.jsonl",
            "/var/lib/devbox/gateway/ssh/host_ed25519_key",
            "/var/lib/devbox/gateway/ssh/host_ed25519_key.pub",
            "/var/lib/devbox/gateway/ssh/upstream_ed25519_key",
            "/var/lib/devbox/gateway/ssh/upstream_ed25519_key.pub",
        ]
    );
    assert!(system.incus(|incus| incus.instances.contains_key("devbox")));
    assert_eq!(
        devbox(&system, &["down", "--yes"]).1,
        "nothing to remove: devbox is not set up on this server\n"
    );

    // Up again: the VM is devbox's still and is used as it is; the computers' keys, the
    // gateway's host key and the wake password are what they were.
    let created = |system: &FakeSystem| {
        system.incus(|incus| {
            incus.requests.iter().filter(|request| *request == "POST /1.0/instances").count()
        })
    };
    assert_eq!(created(&system), 1);
    let (code, out, err) = devbox(&system, &["up", "--domain", "example.com", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(created(&system), 1);
    for (path, was) in &before.0 {
        let kept = path.starts_with("/var/lib/devbox/gateway/ssh/")
            || ["/etc/devbox/authorized_keys", "/etc/devbox/secrets.toml", "/etc/devbox/ntfy.toml"]
                .contains(&path.as_str());
        if kept {
            assert_eq!(system.files().get(path), Some(was), "{path}");
        }
    }
}

/// SSH works after one `up`: the key it makes is in the VM, and both configs have the VM's host key.
fn assert_ssh_is_set_up(system: &FakeSystem) {
    for file in ["/etc/devbox/devbox.toml", "/etc/devbox/gateway.toml"] {
        let text = system.text(file).unwrap();
        assert_eq!(
            text.matches("\nssh_host_key = \"ssh-ed25519 AAAAFAKEVMHOSTKEY\"\n").count(),
            1,
            "{file}\n{text}"
        );
    }
    let let_in = system.incus(|incus| {
        incus.instances["devbox"].executed.iter().any(|(command, _)| {
            command.last().is_some_and(|line| line == "from=\"10.77.0.1\",no-X11-forwarding ssh-ed25519 AAAAFAKEGATEWAYUPSTREAMKEY devbox-gateway")
        })
    });
    assert!(let_in, "the gateway's key is not in the devbox");
}

#[test]
fn one_up_makes_the_gateways_keys_and_puts_them_to_use() {
    let system = dokploy();
    assert_eq!(system.text("/var/lib/devbox/gateway/ssh/upstream_ed25519_key"), None);
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_ssh_is_set_up(&system);
    let (_, out, _) = devbox(&system, &args);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
}

#[test]
fn one_up_finishes_ssh_where_an_earlier_one_left_it_half_done() {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    assert_eq!(devbox(&system, &args).0, ExitCode::SUCCESS);
    // As an earlier devbox left a host: the keys are made, the VM was not told, and neither
    // config has the VM's host key.
    for file in ["/etc/devbox/devbox.toml", "/etc/devbox/gateway.toml"] {
        let text = system.text(file).unwrap();
        let without: String =
            text.split_inclusive('\n').filter(|line| !line.starts_with("ssh_host_key")).collect();
        system.put(file, without);
    }
    let record = "/var/lib/devbox/provisioned.json";
    let mut remembered: Value = serde_json::from_str(&system.text(record).unwrap()).unwrap();
    remembered["ssh"] = json!({"seeded": true});
    system.put(record, remembered.to_string());
    system.incus(|incus| incus.instances.get_mut("devbox").unwrap().executed.clear());

    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("~ write the devbox's SSH host key into /etc/devbox/gateway.toml"),
        "{out}"
    );
    assert_ssh_is_set_up(&system);
    let (_, out, _) = devbox(&system, &args);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
}

/// A host that `up` has set up, by `devbox up … --yes`.
fn up_ran() -> FakeSystem {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    assert_eq!(devbox(&system, &args).0, ExitCode::SUCCESS);
    system
}

/// The questions put on the terminal so far that contain `key`.
fn asked(system: &FakeSystem, key: &str) -> usize {
    system
        .ran()
        .iter()
        .filter(|command| {
            command.args.iter().any(|arg| arg.contains("/dev/tty"))
                && command.args.last().is_some_and(|question| question.contains(key))
        })
        .count()
}

/// ARCHITECTURE.md § Setup, what `down` removes: the list is shown, then the VM is asked about
/// by name. Its name deletes it; Enter, `--yes` and no terminal keep it.
#[test]
fn down_deletes_the_vm_only_when_its_name_is_typed() {
    // A dry run shows the list and what stays, asks nothing and changes nothing.
    let system = up_ran();
    terminal(&system, &[("Type devbox to delete it", "devbox"), ("Take devbox down", "y")]);
    let before = (system.files(), instance(&system, "devbox"));
    let (code, out, err) = devbox(&system, &["down", "--dry-run"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("down-dry-run.txt", &out);
    assert_eq!((system.files(), instance(&system, "devbox")), before);
    assert_eq!(asked(&system, ""), 0);

    // Its name typed: it is deleted with the rest.
    let (code, out, err) = devbox(&system, &["down"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert!(out.starts_with("`devbox down` would:\n"), "{out}");
    assert!(
        out.contains("\nTaken down:\n")
            && out.contains("\n  deleted the devbox's VM devbox, with everything on it\n"),
        "{out}"
    );
    assert!(system.incus(|incus| incus.instances.is_empty()));
    assert_eq!(
        (
            asked(&system, "Type devbox to delete it: "),
            asked(&system, "  If yes:   devbox removes it, and deletes the devbox's VM devbox.\n")
        ),
        (1, 1)
    );

    // Enter: it is kept, and what is in it too.
    let kept = up_ran();
    terminal(&kept, &[("Take devbox down", "y")]);
    let (_, out, _) = devbox(&kept, &["down"]);
    assert!(
        out.contains("\nKept:\n")
            && out.contains(
                "  the devbox's VM devbox, with everything on it: a later `devbox up` uses it again\n"
            ),
        "{out}"
    );
    assert!(!out.contains("deleted"), "{out}");
    assert_eq!(
        asked(&kept, "  If yes:   devbox removes it, and keeps the devbox's VM devbox.\n"),
        1
    );
    assert_eq!(kept.incus(|incus| incus.instances["devbox"].status.clone()), "Running");

    // Something else typed: asked again with why, and after a few times it is kept.
    let wrong = up_ran();
    terminal(&wrong, &[("to delete it", "devbx"), ("Take devbox down", "y")]);
    let (code, _, _) = devbox(&wrong, &["down"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(
        (asked(&wrong, "to delete it"), asked(&wrong, "Now:      devbx is not its name.")),
        (3, 2)
    );
    assert!(wrong.incus(|incus| incus.instances.contains_key("devbox")));

    // The last question declined: nothing is changed, whatever was typed before.
    let declined = up_ran();
    terminal(&declined, &[("Type devbox to delete it", "devbox"), ("Take devbox down", "n")]);
    let before = declined.files();
    let (code, out, _) = devbox(&declined, &["down"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.ends_with("Nothing was changed.\n"), "{out}");
    assert_eq!(declined.files(), before);
    assert!(declined.incus(|incus| incus.instances.contains_key("devbox")));

    // No terminal: nothing is answered, so nothing is changed; with --yes the VM is kept.
    let alone = up_ran();
    let (_, out, _) = devbox(&alone, &["down"]);
    assert!(out.ends_with("Nothing was changed.\n"), "{out}");
    let (_, out, _) = devbox(&alone, &["down", "--yes"]);
    assert!(out.starts_with("Taken down:\n"), "{out}");
    assert!(alone.incus(|incus| incus.instances.contains_key("devbox")));
}

/// ARCHITECTURE.md § Setup: an instance with the name devbox wants, which devbox did not make,
/// is never changed without the user saying so on a terminal, and never deleted.
#[test]
fn an_instance_devbox_did_not_make_is_set_aside_only_when_the_user_says_so() {
    let refusal = "an instance named devbox is on this server, and devbox did not make it. On a terminal, `devbox up` asks whether to set it aside (stopped and renamed devbox-old, never deleted); or run `devbox up --instance devbox-vm` to create devbox's own beside it, under that name. Nothing was changed.\n";
    let mut args = vec!["up"];
    args.extend(FRESH);
    let untouched = |system: &FakeSystem| {
        let asked = system.incus(|incus| incus.requests.clone());
        assert!(asked.iter().all(|request| request.starts_with("GET ")), "{asked:?}");
        assert_eq!(system.files(), stranger().files());
    };

    // --yes does not answer it, a dry run does not, no terminal does not, and neither does "n".
    for (more, answers) in [
        (&["--yes"][..], None),
        (&["--dry-run"][..], None),
        (&[][..], None),
        (&[][..], Some(&[("Set devbox aside?", "n")][..])),
        (&["--yes"][..], Some(&[("Set devbox aside?", "y")][..])),
    ] {
        let system = stranger();
        if let Some(answers) = answers {
            terminal(&system, answers);
        }
        let mut all = args.clone();
        all.extend(more);
        let (code, out, err) = devbox(&system, &all);
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (ExitCode::from(2), "", refusal),
            "{more:?}"
        );
        untouched(&system);
        assert_eq!(asked(&system, "Set devbox aside?"), usize::from(more.is_empty()));
    }

    // Another name: devbox's own is created beside it, and it is as it was.
    let beside = stranger();
    let mut other = args.clone();
    other.extend(["--instance", "devbox2", "--yes"]);
    let (code, out, err) = devbox(&beside, &other);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(instance(&beside, "devbox"), instance(&stranger(), "devbox"));
    assert_eq!(beside.incus(|incus| incus.instances["devbox"].status.clone()), "Running");
    assert!(beside.incus(|incus| incus.instances.contains_key("devbox2")));

    // Agreed to on the terminal: it is shut down, gives up the address devbox wants, and is
    // renamed; devbox's own is created under the name.
    let system = stranger();
    terminal(&system, &[("Set devbox aside?", "y"), ("Apply?", "y")]);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains(" 4. Incus instance\n    - set aside devbox, which devbox did not make: shut down and renamed devbox-old, and its fixed address 10.77.0.10 given up. Nothing in it is deleted\n    + create devbox: images:ubuntu/26.04/cloud, 3 CPU, 5GiB memory, 60GiB disk, 10.77.0.10 on incusbr0"), "{out}");
    let (config, devices) = instance(&system, "devbox-old");
    let (was, mut had) = instance(&stranger(), "devbox");
    had["eth0"].as_object_mut().unwrap().remove("ipv4.address");
    assert_eq!((config, devices), (was, had), "only the address is taken from it");
    assert_eq!(system.incus(|incus| incus.instances["devbox-old"].status.clone()), "Stopped");
    assert_eq!(system.incus(|incus| incus.instances["devbox-old"].snapshots.len()), 0);
    let (config, devices) = instance(&system, "devbox");
    assert_eq!(config["user.devbox"], "true");
    assert_eq!(devices["eth0"]["ipv4.address"], "10.77.0.10");
    assert!(
        !system.incus(|incus| incus.requests.iter().any(|request| request.starts_with("DELETE ")))
    );
    // Again: both are there, and nothing is asked or changed.
    let (_, out, _) = devbox(&system, &["up", "--yes"]);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
    // Down, with the VM deleted: the one set aside is not devbox's, and stays.
    terminal(&system, &[("Type devbox to delete it", "devbox"), ("Take devbox down", "y")]);
    assert_eq!(devbox(&system, &["down"]).0, ExitCode::SUCCESS);
    assert_eq!(
        system.incus(|incus| incus.instances.keys().cloned().collect::<Vec<_>>()),
        ["devbox-old"]
    );

    // The name it would get is taken: up stops and says so, asking nothing.
    let twice = stranger();
    twice.incus(|incus| {
        incus.instances.insert("devbox-old".to_owned(), hand_made());
    });
    terminal(&twice, &[("Set devbox aside?", "y"), ("Apply?", "y")]);
    let (code, _, err) = devbox(&twice, &args);
    assert_eq!(code, ExitCode::from(2));
    assert_eq!(
        err,
        "an instance named devbox is on this server, and devbox did not make it; it cannot be set aside as devbox-old, because an instance of that name is there too. Rename one of them with `incus rename devbox-old devbox-old-1` (on the server, while it is stopped), or run `devbox up --instance devbox-vm` to create devbox's own beside them. Nothing was changed.\n"
    );
    assert_eq!(asked(&twice, "aside?"), 0);
}

/// A VM that is devbox's, however it was first made, keeps its disk and what is on it: it gets
/// only what sleeping needs, and `down` leaves those settings as they are.
#[test]
fn devboxs_own_vm_gets_only_what_sleeping_needs() {
    let system = dokploy();
    system.incus(|incus| {
        incus.instances.insert("devbox".to_owned(), hand_made().config("user.devbox", "true"));
    });
    let before = instance(&system, "devbox");
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    for line in [
        "    devbox is kept, with its disk and everything on it; it is shut down for the change and started again:",
        "    ~ migration.stateful: (unset) → true",
        "    ~ boot.autostart: true → false",
        "    ~ root disk size.state: (unset) → 6GiB (room for 5GiB of memory)",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    let (config, devices) = instance(&system, "devbox");
    assert_eq!(
        config,
        BTreeMap::from([
            ("boot.autostart".to_owned(), "false".to_owned()),
            ("limits.cpu".to_owned(), "3".to_owned()),
            ("limits.memory".to_owned(), "5GiB".to_owned()),
            ("migration.stateful".to_owned(), "true".to_owned()),
            ("user.devbox".to_owned(), "true".to_owned()),
        ])
    );
    assert_eq!(
        devices["root"],
        json!({"path": "/", "pool": "default", "size": "60GiB", "size.state": "6GiB", "type": "disk"})
    );
    assert_eq!(devices["eth0"], before.1["eth0"]);
    let asked = system.incus(|incus| incus.requests.clone());
    assert!(
        !asked.iter().any(|request| request == "POST /1.0/instances"),
        "the instance was not recreated"
    );
    assert_eq!(system.incus(|incus| incus.instances["devbox"].status.clone()), "Running");

    // Down adds nothing and puts nothing back.
    assert_eq!(devbox(&system, &["down", "--yes"]).0, ExitCode::SUCCESS);
    assert_eq!(instance(&system, "devbox").0, config);
}

/// On btrfs a VM's limit is its disk plus `size.state`, and rewritten blocks count twice: with room
/// for the memory only, a disk that is not full reaches it and turns read-only under the agents
/// at work.
#[test]
fn on_btrfs_twice_the_disk_is_reserved() {
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let reserved = |system: &FakeSystem| instance(system, "devbox").1["root"]["size.state"].clone();

    // A new VM. The pool need not have that much free: it is a limit, not space that is taken.
    let system = dokploy();
    system.incus(|incus| incus.pool_driver = "btrfs".to_owned());
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(reserved(&system), "120GiB");

    // One an earlier release made: doctor says so, and up raises it, also when the pool has far
    // less free than the limit, which takes no space.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.devices.get_mut("root").unwrap().insert("size.state".to_owned(), "6GiB".to_owned());
        incus.pool_bytes = (100 << 30, 3 << 30);
    });
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(out.contains("✗ There is room on disk for its memory — size.state = 6GiB for 5GiB of memory and a 60GiB disk on btrfs, which needs 120GiB"), "{out}");
    // With less free than the memory takes, the memory's room is not what stops up (it is
    // reserved already), and devbox takes no snapshot: up raises the limit,
    // which takes no space; `doctor` and the health say the pool is nearly full.
    let (code, out, err) = devbox(&system, &["up", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains("    ~ root disk size.state: 6GiB → 120GiB (twice the disk, which btrfs needs so that its writes do not fail)"), "{out}");
    assert_eq!(reserved(&system), "120GiB");

    // More than that is the user's choice, and stays.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.devices.get_mut("root").unwrap().insert("size.state".to_owned(), "200GiB".to_owned());
    });
    let (code, out, _) = devbox(&system, &["up", "--yes"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert_eq!(reserved(&system), "200GiB");
}

#[test]
fn a_step_that_fails_says_why_and_the_next_run_goes_on() {
    let system = dokploy();
    system.incus(|incus| {
        incus.inside = Some(Box::new(|command: &[String]| {
            let script = command.get(2).map_or_default(String::as_str);
            if script.starts_with("id -u") {
                (0, "1000\n1000\n/home/dev\n".to_owned(), String::new())
            } else if command.first().is_some_and(|program| program == "bash") {
                (
                    100,
                    "== packages\n".to_owned(),
                    "E: Unable to locate package ripgrep\n".to_owned(),
                )
            } else {
                (0, String::new(), String::new())
            }
        }));
    });
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::from(2));
    // What was done before the step that failed is said, summed up and kept all the same.
    assert!(
        out.contains(
            " 2. Gateway user and keys\n 3. Secrets\n 4. Incus instance\n 5. Provision the devbox\n\nWhat changed in this run ("
        ),
        "{out}"
    );
    assert!(out.contains("    - create the system user devbox-gateway"), "{out}");
    assert_eq!(
        err,
        "\ndevbox up stopped: installing into the devbox failed (exit code 100). The end of what it printed:\n== packages\nE: Unable to locate package ripgrep\nFix what it complains about and run `devbox up` again; what is installed already is not installed twice.\n"
    );
    // What was done stays done, and the VM that was created is devbox's: the next run, with
    // nothing said about it, starts where this one stopped.
    assert!(system.files().contains_key("/etc/devbox/secrets.toml"));
    assert!(!system.files().contains_key("/etc/devbox/devbox.toml"));
    let (_, plan, err) = devbox(&system, &["up", "--domain", "example.com", "--dry-run"]);
    assert!(plan.contains(" 2. Gateway user and keys\n    up to date: the user devbox-gateway\n 3. Secrets\n    up to date: /etc/devbox/secrets.toml\n 4. Incus instance\n    up to date: devbox (running, 5GiB memory, 10.77.0.10)\n 5. Provision the devbox\n    + install as dev in devbox"), "{plan}{err}");

    // The public path that does not answer is the last thing that can go wrong.
    let unreachable = dokploy();
    unreachable.program("curl", |command| {
        command
            .args
            .last()
            .is_some_and(|url| url == "https://code.example.com/__devbox/health")
            .then(|| Output {
                code: Some(6),
                stderr: b"curl: (6) Could not resolve host: code.example.com\n".to_vec(),
                ..Output::default()
            })
    });
    let (code, _, err) = devbox(&unreachable, &args);
    assert_eq!(code, ExitCode::from(2));
    assert!(err.starts_with("\ndevbox up stopped: https://code.example.com/__devbox/health does not answer (curl: (6) Could not resolve host: code.example.com).\nEverything is set up, but the public path"), "{err}");
}

#[test]
fn dotfiles_are_cloned_read_and_applied() {
    let system = dokploy();
    system.set_env("GITHUB_TOKEN", "FAKE-github-token");
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.extend([
        "--dotfiles",
        "git@github.com:dev/dotfiles",
        "--github-token-from",
        "env",
        "--no-agents",
        "codex,opencode",
        "--binaries",
        "/opt/build",
        "--yes",
    ]);
    system.put("/opt/build/devbox", "FAKE devbox binary");
    // What the VM's dotfiles checkout holds, once cloned.
    let manifest = "version = 1\n[vm]\npackages = [\"fd-find\", \"htop\"]\ninstall = \"install.sh\"\n[shell]\nbashrc = \"bashrc\"\n[code_server]\nsettings = \"code-server/settings.json\"\n[agents]\ninstructions = \"agents/AGENTS.md\"\nskills = \"agents/skills\"\n";
    system.incus(|incus| {
        incus.inside = Some(Box::new(|command: &[String]| {
            let script = command.get(2).map_or_default(String::as_str);
            if script.starts_with("id -u") {
                (0, "1000\n1000\n/home/dev\n".to_owned(), String::new())
            } else if script.contains("ssh_host_ed25519_key.pub") {
                (0, "ssh-ed25519 AAAAFAKEVMHOSTKEY root@devbox\n".to_owned(), String::new())
            } else {
                (0, String::new(), String::new())
            }
        }));
    });
    let (code, out, err) = devbox(&system, &{
        let mut dry = args.clone();
        dry.push("--dry-run");
        dry
    });
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("plan-dotfiles.txt", &out);

    // The clone is the fake VM's business; its result is a manifest in the checkout.
    system.incus(|incus| incus.instances.insert("staging".to_owned(), FakeInstance::stopped()));
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    system.incus(|incus| {
        let vm = &incus.instances["devbox"];
        let text = |path: &str| String::from_utf8(vm.files[path].data.clone()).unwrap();
        let env = text("/var/lib/devbox-install/env");
        assert!(env.starts_with("DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS='claude'\nRELEASE='local-"), "{env}");
        assert_eq!(text("/var/lib/devbox-install/bin/devbox"), "FAKE devbox binary");
        assert_eq!(vm.files["/var/lib/devbox-install/bin/devbox"].mode, 0o755);
        assert_eq!(text("/var/lib/devbox-install/github-token"), "FAKE-github-token");
        // Without a devbox.toml in the checkout, the defaults are applied.
        assert_eq!(text("/var/lib/devbox-install/dotfiles.env"), "PACKAGES=''\nINSTALL=''\nBASHRC=''\nGITCONFIG=''\nSETTINGS=''\nKEYBINDINGS=''\nEXTENSIONS=''\nINSTRUCTIONS=''\nSKILLS=''\nCONTEXT_DIR='context'\nREX_ACTIONS=''\n");
        // As the user: the clone, and the directory for the ntfy settings.
        let as_user: Vec<&str> = vm.executed.iter().filter(|(_, user)| *user == Some(1000)).map(|(command, _)| command[2].as_str()).collect();
        assert_eq!(as_user, ["if [ -d dotfiles/.git ]; then \"$HOME/.local/bin/devbox\" dotfiles pull >&2 || echo devbox-dotfiles-not-updated; else git clone --quiet 'git@github.com:dev/dotfiles' dotfiles; fi", "mkdir -p \"$HOME/.config/devbox\""]);
        let applied = vm.executed.iter().position(|(command, _)| command == &["bash", "/var/lib/devbox-install/dotfiles.sh"]);
        let cloned = vm.executed.iter().position(|(_, user)| *user == Some(1000));
        assert!(applied > cloned, "{:?}", vm.executed);
    });
    for secret in ["FAKE-github-token", "FAKE-wake-password"] {
        for command in system.ran() {
            assert!(
                !command.args.iter().any(|arg| arg.contains(secret)),
                "{secret} is on the command line of {}",
                command.program
            );
        }
        assert!(!out.contains(secret));
    }

    // With a manifest in the checkout, what it names is what is applied.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.files.insert(
            "/home/dev/dotfiles/devbox.toml".to_owned(),
            devbox_core::fake::PushedFile {
                data: manifest.as_bytes().to_vec(),
                mode: 0o644,
                owner: (1000, 1000),
            },
        );
    });
    system.put("/var/lib/devbox/provisioned.json", "{}");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    let env = system.incus(|incus| {
        String::from_utf8(
            incus.instances["devbox"].files["/var/lib/devbox-install/dotfiles.env"].data.clone(),
        )
        .unwrap()
    });
    assert_eq!(
        env,
        "PACKAGES='fd-find htop'\nINSTALL='install.sh'\nBASHRC='bashrc'\nGITCONFIG=''\nSETTINGS='code-server/settings.json'\nKEYBINDINGS=''\nEXTENSIONS=''\nINSTRUCTIONS='agents/AGENTS.md'\nSKILLS='agents/skills'\nCONTEXT_DIR='context'\nREX_ACTIONS=''\n"
    );
}

/// A checkout that cannot be updated is applied as it is, and that is said.
#[test]
fn dotfiles_that_could_not_be_updated_are_applied_and_the_user_is_told() {
    let system = set_up();
    system.incus(|incus| {
        incus.inside = Some(Box::new(|command: &[String]| {
            let script = command.get(2).map_or_default(String::as_str);
            if script.starts_with("id -u") {
                (0, "1000\n1000\n/home/dev\n".to_owned(), String::new())
            } else if script.contains("ssh_host_ed25519_key.pub") {
                (0, "ssh-ed25519 AAAAFAKEVMHOSTKEY root@devbox\n".to_owned(), String::new())
            } else if script.contains("dotfiles/.git") {
                let why = "~/dotfiles skipped: the dotfiles are on the branch fix,\n which is gone; in the devbox: `git -C ~/dotfiles status`";
                (0, "devbox-dotfiles-not-updated\n".to_owned(), why.to_owned())
            } else {
                (0, String::new(), String::new())
            }
        }));
    });
    let args = ["up", "--dotfiles", "git@github.com:dev/dotfiles", "--yes"];
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    // What `devbox dotfiles pull` said, without its prefix: it names what to do.
    let said = "the dotfiles in the devbox could not be updated, so what was there is applied: the dotfiles are on the branch fix, which is gone; in the devbox: `git -C ~/dotfiles status`";
    assert!(format!("{out}{err}").contains(said), "{out}{err}");
    system.incus(|incus| {
        let applied = ["bash", "/var/lib/devbox-install/dotfiles.sh"];
        assert!(incus.instances["devbox"].executed.iter().any(|(command, _)| command == &applied));
    });
}

/// Dotfiles that were applied are left alone, until they are named again or the VM gets something
/// new: here a new GitHub token, which reaches the VM. The unattended update never applies them.
#[test]
fn dotfiles_are_applied_again_when_named_or_when_the_vm_gets_something_new() {
    let system = dokploy();
    system.set_env("GITHUB_TOKEN", "FAKE-github-token");
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.extend(["--dotfiles", "git@github.com:dev/dotfiles", "--yes"]);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    let plan = |extra: &[&str]| {
        let mut args = vec!["up", "--dry-run"];
        args.extend(extra);
        let (code, out, err) = devbox(&system, &args);
        assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
        (out.contains("+ install as dev"), out.contains("+ clone git@github.com:dev/dotfiles"))
    };
    assert_eq!(plan(&[]), (false, false));
    assert_eq!(plan(&["--dotfiles", "git@github.com:dev/dotfiles"]), (false, true));
    system.set_env("GITHUB_TOKEN", "FAKE-another-token");
    assert_eq!(plan(&[]), (true, true));
    assert_eq!(plan(&["--keep-asleep"]), (true, false));
}

/// A fresh host after `devbox up`.
fn set_up() -> FakeSystem {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    system
}

#[test]
fn status_on_a_host_that_is_set_up() {
    let before = dokploy();
    let (code, out, err) = devbox(&before, &["status"]);
    assert_eq!((code, out.as_str()), (ExitCode::from(2), ""));
    assert_eq!(
        err,
        "devbox status: this server is not set up: /etc/devbox/devbox.toml is missing or not valid. On the server, `devbox up` sets it up, asking for the domain and the rest; `devbox doctor` says what is wrong with a file that is there.\n"
    );

    let system = set_up();
    let files = system.files();
    let (code, out, err) = devbox(&system, &["status"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("status.txt", &out);
    let (code, out, _) = devbox(&system, &["status", "--json"]);
    assert_eq!(code, ExitCode::SUCCESS);
    golden("status.json", &out);
    assert_eq!(system.files(), files, "looking changed something");

    // Asleep with its memory saved, and a gateway that reports a problem.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        "Stopped".clone_into(&mut vm.status);
        vm.stateful = true;
    });
    system.program("curl", |command| {
        command.args.last().is_some_and(|url| url.ends_with("/__devbox/health")).then(|| Output {
            code: Some(0),
            stdout: br#"{"v":1,"status":"problem","problems":["the last wake failed: incus: Failed to start device \"eth0\""],"vm":"stopped","phase":"idle","checkedAt":1}"#.to_vec(),
            ..Output::default()
        })
    });
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(
        out.contains("  VM          asleep since 11:26 UTC, its memory saved, 10.77.0.10\n"),
        "{out}"
    );
    assert!(out.contains("  Health      problem\n              ✗ the last wake failed: incus: Failed to start device \"eth0\"\n"), "{out}");

    // Behind Cloudflare Access, the public status is a sign-in page: the gateway is asked where
    // it listens on this host.
    system.program("curl", |command| {
        let url = command.args.last()?;
        url.starts_with("https://").then(|| Output {
            code: Some(0),
            stdout: b"<html>sign in</html>".to_vec(),
            ..Output::default()
        })
    });
    let (_, out, _) = devbox(&system, &["status", "--json"]);
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["gateway"]["version"], "3f9c2d1", "{out}");
    let asked: Vec<String> = system
        .ran()
        .iter()
        .filter(|c| c.program == "curl")
        .filter_map(|c| c.args.last().cloned())
        .filter(|url| url.ends_with("/__devbox/status"))
        .collect();
    assert_eq!(
        asked.last().map(String::as_str),
        Some("http://172.18.0.1:8080/__devbox/status"),
        "{asked:?}"
    );
}

#[test]
fn doctor_and_status_list_the_kits_and_a_kit_that_cannot_be_fetched_is_a_warning() {
    let kits = r#"{"kits":[{"name":"standards","source":"github:someone/standards","version":"0123456789ab","commit":"0123456789abcdef","problem":null,"added":{"instructions":true,"skills":["repo-standards"],"hooks":["python3 /home/dev/x.py"]},"summary":"instructions, 1 skill (repo-standards), 1 hook"},{"name":"other","source":"github:someone/other@v1","version":"v1","commit":"fedcba9876543210","problem":"it could not be fetched from https://github.com/someone/other.git: repository not found","added":{"instructions":false,"skills":[],"hooks":[]},"summary":"nothing"}]}"#;
    let system = set_up();
    let inside =
        |extra: String| move |_: &[String]| (0, format!("{VM_FINE}{extra}"), String::new());
    system.incus(|incus| incus.inside = Some(Box::new(inside(format!("kits={kits}\n")))));
    let (code, out, _) = devbox(&system, &["doctor"]);
    assert_eq!(code, ExitCode::SUCCESS, "a kit's warning fails nothing: {out}");
    assert!(out.contains("  ✓ The agent kit standards is fetched and loaded — standards 0123456789ab (github:someone/standards): instructions, 1 skill (repo-standards), 1 hook\n"), "{out}");
    assert!(out.contains("  ! The agent kit other is fetched and loaded — other v1 (github:someone/other@v1): nothing; it could not be fetched from https://github.com/someone/other.git: repository not found\n      fix: in the devbox: `devbox sync` fetches it again; until then its last good copy is used\n"), "{out}");
    assert!(out.ends_with("\nEverything checks out, with 1 warning.\n`devbox doctor --fix` would fix 1 of these: it does what loses nothing at once, and asks before the rest.\n"), "{out}");

    // A VM whose devbox says it is another release than the host's fails its
    // check, with the command that puts it right.
    system.incus(|incus| {
        incus.inside = Some(Box::new(move |_: &[String]| {
            (0, VM_FINE.replace("devbox=devbox 1.1.0", "devbox=devbox 1.0.0"), String::new())
        }));
    });
    let (code, out, _) = devbox(&system, &["doctor"]);
    assert_eq!(code, ExitCode::from(1), "{out}");
    assert!(out.contains("  ✗ The devbox runs the release of devbox this server runs — the devbox runs devbox 1.0.0, the server 1.1.0\n      fix: on the server: `devbox up` installs the server's release in the devbox; the gateway does the same when the devbox next wakes\n"), "{out}");

    // Problems in the dotfiles fail the check, with each one.
    let problems =
        "devbox.toml: vm.packagez: unknown key, ignored\u{1f}bashrc: bash cannot read it\u{1f}";
    system.incus(|incus| {
        incus.inside = Some(Box::new(inside(format!("dotfiles_check={problems}\n"))));
    });
    let (code, json, _) = devbox(&system, &["doctor", "--json"]);
    assert_eq!(code, ExitCode::from(1));
    let report: Value = serde_json::from_str(&json).unwrap();
    let check =
        report["checks"].as_array().unwrap().iter().find(|c| c["id"] == "dotfiles-check").unwrap();
    assert_eq!(check["result"], "fail");
    assert_eq!(
        check["detail"],
        "devbox.toml: vm.packagez: unknown key, ignored\nbashrc: bash cannot read it"
    );
    assert!(
        !report["checks"].as_array().unwrap().iter().any(|c| c["id"] == "kit"),
        "no kits, no check"
    );

    // status, from the VM's state file, only in a VM that has one.
    let (_, json, _) = devbox(&system, &["status", "--json"]);
    let report: Value = serde_json::from_str(&json).unwrap();
    assert!(report.get("kits").is_none(), "{json}");
    let user = report["vm"]["user"].as_str().unwrap().to_owned();
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.files.insert(
            format!("/home/{user}/.local/state/devbox/kits.json"),
            devbox_core::fake::PushedFile {
                data: kits.as_bytes().to_vec(),
                mode: 0o644,
                owner: (1000, 1000),
            },
        );
    });
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(out.contains("  Kits        standards 0123456789ab (github:someone/standards): instructions, 1 skill (repo-standards), 1 hook\n              other v1 (github:someone/other@v1): nothing; it could not be fetched"), "{out}");
}

#[test]
fn what_waits_for_up_and_hooks_that_run_nothing_are_said_with_the_command() {
    let system = set_up();
    let url = "git@github.com:dev/dotfiles.git";
    let config = system.text("/etc/devbox/devbox.toml").unwrap();
    let config = if config.contains("[provision]\n") {
        config.replace("[provision]\n", &format!("[provision]\ndotfiles = \"{url}\"\n"))
    } else {
        format!("{config}\n[provision]\ndotfiles = \"{url}\"\n")
    };
    system.put("/etc/devbox/devbox.toml", &config);
    let waiting = "packages to install: ripgrep, fd-find";
    let broken = "~/.claude/settings.json: the Stop hook ~/dotfiles/hooks/stop.sh runs /home/dev/dotfiles/hooks/stop.sh, which is not there";
    let kept = "~/dotfiles, 2026-09-21T13:20:00Z: kept 2 files not on GitHub in ~/.local/state/devbox/dotfiles-kept/1790000000.tar.gz (`tar -tzvf ~/.local/state/devbox/dotfiles-kept/1790000000.tar.gz`)";
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        // Three archives kept: the latest and a count, not all three in full.
        let kept_record =
            format!("1789000000\tolder one\n1789500000\tolder two\n1790000000\t{kept}");
        for (file, text) in [
            ("dotfiles-waiting", waiting),
            ("broken-hooks", broken),
            ("dotfiles-kept.txt", kept_record.as_str()),
        ] {
            vm.files.insert(
                format!("/home/dev/.local/state/devbox/{file}"),
                devbox_core::fake::PushedFile {
                    data: format!("{text}\n").into_bytes(),
                    mode: 0o644,
                    owner: (1000, 1000),
                },
            );
        }
        incus.inside = Some(Box::new(move |_: &[String]| {
            let report =
                format!("{VM_FINE}dotfiles_waiting={waiting}\u{1f}\nbroken_hooks={broken}\u{1f}\n");
            (0, report, String::new())
        }));
    });

    let (_, out, _) = devbox(&system, &["status"]);
    assert!(out.contains(&format!("  Dotfiles    {url}\n              ✗ waits for the server: {waiting}; `devbox up --dotfiles {url}` applies it\n              3 kept in the last 30 days; the latest: {}\n", kept.replace("2026-09-21T13:20:00Z", "13:20 UTC"))), "{out}");
    assert!(out.contains(&format!("  Hooks       ✗ {broken}\n              in the devbox, `devbox agents --remove-broken-hooks` takes them out")), "{out}");

    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(out.contains(&format!("  ! What the dotfiles ask for is applied — waits for devbox up on the server: {waiting}\n      fix: on the server: `devbox up --dotfiles {url}` applies them")), "{out}");
    assert!(out.contains(&format!("  ! Every agent hook runs a file that is there — {broken}\n      fix: in the devbox: `devbox agents --remove-broken-hooks` takes them out")), "{out}");
}

#[test]
fn doctor_checks_every_part_and_says_how_to_fix_what_fails() {
    let system = set_up();
    let (code, out, err) = devbox(&system, &["doctor"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    golden("doctor-healthy.txt", &out);
    let (code, out, _) = devbox(&system, &["doctor", "--json"]);
    assert_eq!(code, ExitCode::SUCCESS);
    golden("doctor-healthy.json", &out);

    // Things go wrong: the VM starts with the host again, the SSH host has no DNS record,
    // ~/dotfiles is on another branch with files and a commit GitHub does not have, the context timer is off, and agents have
    // neither their sign-ins, an author nor Docker.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.config.insert("boot.autostart".to_owned(), "true".to_owned());
        incus.inside = Some(Box::new(|_: &[String]| {
            let report = VM_FINE
                .replace(
                    "dotfiles_mirror=main main 0 0 0",
                    "dotfiles_mirror=main fix 1 3 2\ndotfiles_files=notes.txt\u{1f}bin/old tool\ndotfiles_editor=code-server/settings.json",
                )
                .replace("agent_rules=yes", "agent_rules=codex:context opencode:rules opencode:context ")
                .replace("login_claude=yes", "login_claude=no")
                .replace("github=yes", "github=no")
                .replace("git_author=yes", "git_author=no")
                .replace("docker=yes", "docker=no")
                .replace("browser=yes", "browser=no")
                .replace("context_timer=active", "context_timer=inactive");
            (0, report, String::new())
        }));
    });
    system.program("getent", |command| {
        let host = command.args.last().map_or_default(String::as_str);
        Some(Output {
            code: Some(if host.starts_with("devbox.") { 2 } else { 0 }),
            stdout: if host.starts_with("devbox.") {
                Vec::new()
            } else {
                b"203.0.113.7 x\n".to_vec()
            },
            ..Output::default()
        })
    });
    system.set_mode_of("/etc/devbox/secrets.toml", 0o644);
    let (code, out, _) = devbox(&system, &["doctor"]);
    assert_eq!(code, ExitCode::from(1));
    golden("doctor-problems.txt", &out);
    let (code, json, _) = devbox(&system, &["doctor", "--json"]);
    assert_eq!(code, ExitCode::from(1));
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["ok"], false);
    let failed: Vec<&str> = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|check| check["result"] == "fail")
        .map(|check| check["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        failed,
        [
            "secrets",
            "autostart",
            "dns-ssh",
            "dns-public",
            "context-timer",
            "login-claude",
            "github",
            "git-author",
            "docker",
            "browser",
            "dotfiles",
            "agent-rules"
        ]
    );

    // Asleep: what is inside the VM cannot be looked at, which is said, and is not a failure.
    let asleep = set_up();
    asleep.incus(|incus| {
        "Stopped".clone_into(&mut incus.instances.get_mut("devbox").unwrap().status);
    });
    let (code, out, _) = devbox(&asleep, &["doctor"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(out.contains("  · Inside the devbox: services, agents, sync, context, dotfiles — the devbox is asleep: open the editor to wake it, then run `devbox doctor` again\n"), "{out}");

    // Nothing set up at all: the two things to start with.
    let (code, out, _) = devbox(&dokploy(), &["doctor"]);
    assert_eq!(code, ExitCode::from(1));
    assert!(out.contains("  ✗ The server's config is valid — /etc/devbox/devbox.toml is missing\n      fix: on the server: `devbox up` sets this server up, asking for the domain and the rest\n"), "{out}");
}

#[test]
fn doctor_fix_runs_what_loses_nothing_and_asks_before_the_rest() {
    use devbox_core::commands::{self, Front};
    use std::sync::{Arc, Mutex};
    let system = set_up();
    // Three problems: a timer that is off (turning it on loses nothing), Docker that is down
    // (restarting it stops what runs, so it is asked about) and a VM that starts with the host
    // (`devbox up` fixes it, and asks itself).
    let ran = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&ran);
    system.incus(move |incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.config.insert("boot.autostart".to_owned(), "true".to_owned());
        incus.inside = Some(Box::new(move |command: &[String]| {
            seen.lock().unwrap().push(command.join(" "));
            let report = VM_FINE
                .replace("docker=yes", "docker=no")
                .replace("context_timer=active", "context_timer=inactive");
            (0, report, String::new())
        }));
    });
    let plain = devbox(&system, &["doctor"]).1;
    assert!(
        plain.ends_with("\n`devbox doctor --fix` would fix 3 of these: it does what loses nothing at once, and asks before the rest.\n"),
        "{plain}"
    );
    ran.lock().unwrap().clear();

    // Nobody says yes.
    let asked = std::cell::RefCell::new(Vec::<String>::new());
    let ask = |question: &str, _: bool| {
        asked.borrow_mut().push(question.to_owned());
        Some(String::new())
    };
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let mut out = Vec::new();
    commands::doctor_fix(&front, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    let ran = ran.lock().unwrap().join("\n");

    // The timer was turned on, as the user's account, without a question.
    assert!(out.contains("Fixing what loses nothing:\n  ✓ in the devbox `systemctl --user enable --now devbox-context.timer`"), "{out}");
    assert!(ran.contains("systemctl --user enable --now devbox-context.timer"), "{ran}");
    // Docker was asked about, and not restarted.
    let questions = asked.borrow().join("");
    assert!(
        questions.contains("  If yes:   `sudo systemctl restart docker` runs in the devbox: ")
            && questions.contains("\nRun it now? [y/N] "),
        "{questions}"
    );
    assert!(!ran.contains("restart docker"), "{ran}");
    // `devbox up` showed its plan and asked; nothing of the instance changed.
    assert!(
        out.contains(
            "on the server, `devbox up` fixes it; it shows what it would change and asks first."
        ),
        "{out}"
    );
    assert!(system.incus(|incus| incus.instances["devbox"].config["boot.autostart"] == "true"));
    assert!(out.contains("\nChecking again:\n"), "{out}");
}

/// An embedder's part of `up`, as moi's route and DNS record are: it adds a line to the plan and
/// counts that it ran.
struct Moi(usize);
impl devbox_core::commands::UpExtras for Moi {
    fn plan(
        &mut self,
        _: &devbox_core::setup::UpReport,
        text: String,
    ) -> Result<devbox_core::commands::Shown, String> {
        Ok(devbox_core::commands::Shown {
            text: format!("{text}    moi: the route and the DNS record are moi's\n"),
            ..devbox_core::commands::Shown::default()
        })
    }
    fn applied(
        &mut self,
        _: &devbox_core::setup::UpReport,
        _: &mut dyn std::io::Write,
    ) -> Result<bool, String> {
        self.0 += 1;
        Ok(false)
    }
}

/// An agent that went missing in the VM (an upgrade that failed partway):
/// `doctor` says so, `doctor --fix` runs `up`, whose plan puts back that agent and nothing
/// else, and the check passes after.
#[test]
fn an_agent_gone_from_the_vm_is_put_back_by_doctor_fix() {
    use devbox_core::commands::{self, Front};
    use std::sync::{Arc, Mutex};
    let system = set_up();
    let codex = Arc::new(Mutex::new(false));
    let ran = Arc::new(Mutex::new(Vec::<String>::new()));
    let (there, seen) = (Arc::clone(&codex), Arc::clone(&ran));
    system.incus(move |incus| {
        incus.inside = Some(Box::new(move |command: &[String]| {
            let script = command.get(2).map_or_default(String::as_str);
            seen.lock().unwrap().push(command.join(" "));
            let present = *there.lock().unwrap();
            if script.contains("# Puts back each agent") {
                *there.lock().unwrap() = true;
                return (0, String::new(), String::new());
            }
            if script.contains("echo \"there $a\"") {
                return (
                    0,
                    if present { String::new() } else { "missing codex\n".to_owned() },
                    String::new(),
                );
            }
            if script.contains("echo \"code_server=") && !present {
                return (0, VM_FINE.replace("agent_codex=yes", "agent_codex=no"), String::new());
            }
            devbox_tests::hosts::inside(command)
        }));
    });
    let (code, plain, _) = devbox(&system, &["doctor"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(
        plain.contains(
            "✗ codex runs — no\n      fix: on the server: `devbox up` puts it back, and only it\n"
        ),
        "{plain}"
    );

    let (_, planned, _) = devbox(&system, &["up", "--dry-run"]);
    assert!(
        planned.contains("    + agents: put back codex (missing in the devbox)\n"),
        "{planned}"
    );
    assert!(!planned.contains("up to date: installed as dev in devbox"), "{planned}");

    // A user who says yes to each yes-or-no question, and gives nothing else.
    let yes = |question: &str, _: bool| {
        Some(if question.contains("[y/N]") { "y" } else { "" }.to_owned())
    };
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&yes),
    };
    let mut out = Vec::new();
    // Under moi the `up` it runs is moi's, with moi's own steps: devbox's alone has a plan that
    // tells the user to make by hand the DNS record and the route moi keeps.
    let mut moi = Moi(0);
    commands::doctor_fix_with(&front, &mut moi, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("    moi: the route and the DNS record are moi's\n"), "{out}");
    assert_eq!(moi.0, 1, "moi's part of up ran");
    // Under moi, what it says to run is moi's.
    assert!(out.contains("fix: on the server: `moi devbox up` puts it back, and only it"), "{out}");
    assert!(out.contains("on the server, `moi devbox up` fixes it"), "{out}");
    let ran = ran.lock().unwrap().join("\n");
    assert!(ran.contains("agents.sh dev codex"), "only codex is put back:\n{out}");
    assert!(
        !ran.contains("bash /var/lib/devbox-install/install.sh"),
        "nothing else is installed again"
    );
    let again = out.split("\nChecking again:\n").nth(1).unwrap();
    assert!(again.contains("✓ codex runs — yes, codex-cli 0.174.0"), "{out}");
    assert!(!out.contains("still fails"), "{out}");
}

#[test]
fn the_wake_password_is_rotated_and_everybody_is_signed_out() {
    let system = set_up();
    system.put("/run/secrets/new", "FAKE-new-password\n");
    let secrets = |system: &FakeSystem| {
        devbox_core::config::host_secrets(
            "secrets.toml",
            &system.text("/etc/devbox/secrets.toml").unwrap(),
        )
        .unwrap()
        .value
    };
    let before = secrets(&system);
    let (code, out, err) =
        devbox(&system, &["password", "wake", "--password-file", "/run/secrets/new"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert_eq!(
        out,
        "The password that wakes the devbox is changed. Every device that was signed in has to sign in again.\n\n\
         What changed in this run (1 change):\n  This server\n    \
         - the wake password's hash in /etc/devbox/secrets.toml: the old password\n      \
         (not shown) → the new password (not shown); because you set a new one\n      \
         with `devbox password wake`; undo: `devbox password wake` sets\n      \
         another; the old one is not kept\n\
         Every change is kept: `devbox log` shows them again, with what made each.\n"
    );
    let after = secrets(&system);
    assert!(
        devbox_core::password::verify(after.wake_password_hash.expose(), "FAKE-new-password")
            .unwrap()
    );
    assert!(
        !devbox_core::password::verify(after.wake_password_hash.expose(), "FAKE-wake-password")
            .unwrap()
    );
    assert_ne!(
        after.cookie_secret.expose(),
        before.cookie_secret.expose(),
        "old cookies must stop working"
    );
    assert_eq!(system.files()["/etc/devbox/secrets.toml"].0, 0o600);
    // There is no other password.
    assert_eq!(devbox(&system, &["password", "app"]).0, ExitCode::from(2));
    assert_eq!(
        devbox(&dokploy(), &["password", "wake", "--password-file", "/run/secrets/wake"]).2,
        "devbox password: /etc/devbox/secrets.toml is missing: run `devbox up` first.\n"
    );
}

/// What `devbox doctor` sees of the way in from the internet: whether the SSH host's record is
/// this server's public address, and whether port 22 there is the gateway.
#[test]
fn doctor_checks_the_way_in_from_the_internet() {
    let outside = |dns: &'static str, keyscan: Option<&'static str>| {
        let system = dokploy();
        let (code, out, _) = devbox(
            &system,
            &[
                "up",
                "--domain",
                "example.com",
                "--wake-password-file",
                "/run/secrets/wake",
                "--yes",
            ],
        );
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
        system.program("getent", move |command| {
            (command.args.last().map(String::as_str) == Some("devbox.example.com"))
                .then(|| devbox_tests::hosts::printed(&format!("{dns} devbox.example.com\n")))?
        });
        system.program("ssh-keyscan", move |_| match keyscan {
            Some(answer) => devbox_tests::hosts::printed(answer),
            None => devbox_tests::hosts::failed(1, ""),
        });
        let (_, json, _) = devbox(&system, &["doctor", "--json"]);
        let report: Value = serde_json::from_str(&json).unwrap();
        let check = |id: &str| {
            let check = report["checks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|check| check["id"] == id)
                .unwrap()
                .clone();
            (
                check["result"].as_str().unwrap().to_owned(),
                check["detail"].as_str().unwrap().to_owned(),
            )
        };
        (check("dns-public"), check("ssh-public"))
    };
    let pair = |result: &str, detail: &str| (result.to_owned(), detail.to_owned());

    // The router forwards 22 to the host's own sshd instead of the gateway.
    let (dns, ssh) = outside("203.0.113.7", Some("203.0.113.7 ssh-ed25519 AAAAsomethingELSE\n"));
    assert_eq!(dns, pair("ok", "203.0.113.7"));
    assert_eq!(
        ssh,
        pair("fail", "203.0.113.7:22 answers with another host key than the gateway's")
    );

    // The record is stale (the address changed, and nothing updated it).
    let (dns, _) =
        outside("198.51.100.4", Some("203.0.113.7 ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY\n"));
    assert_eq!(
        dns,
        pair("fail", "it points at 198.51.100.4; this server's public address is 203.0.113.7")
    );

    // The local network's DNS answers with the LAN address, and the router does not let the
    // host reach its own public address: neither can be told from here, and neither fails.
    let (dns, ssh) = outside("192.168.1.20", None);
    assert_eq!(dns.0, "skipped");
    assert!(dns.1.contains("it is 192.168.1.20 here, from the local network's DNS; from the internet it must be 203.0.113.7"), "{}", dns.1);
    assert_eq!(ssh.0, "skipped");
    assert!(ssh.1.starts_with("203.0.113.7:22 does not answer from this server"), "{}", ssh.1);
}

/// The gateway answers health with `problems`, as JSON.
fn health_says(system: &FakeSystem, problems: &'static [&'static str]) {
    system.program("curl", move |command| {
        command.args.last().is_some_and(|url| url.ends_with("/__devbox/health")).then(|| {
            let body = serde_json::json!({"v": 1, "status": "problem", "problems": problems, "vm": "stopped", "phase": "idle", "checkedAt": 1});
            Output { code: Some(0), stdout: body.to_string().into_bytes(), ..Output::default() }
        })
    });
}

#[test]
fn what_the_vm_went_through_does_not_fail_the_setup_of_a_gateway_that_works() {
    // Problems of the VM's own: the gateway is set up and works. A nightly `devbox update`
    // must not take a good release back for a wake that failed an hour ago.
    let system = set_up();
    health_says(
        &system,
        &[
            "last wake failed: incus: Failed to start device \"eth0\"",
            "last maintenance put back code-server after a failed upgrade",
            "VM has not slept in 7 days, so its maintenance has not run",
        ],
    );
    let (code, out, err) = devbox(&system, &["up", "--idle", "20m", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains("the gateway works; it reports: last wake failed: incus: Failed to start device \"eth0\"; last maintenance put back code-server after a failed upgrade; VM has not slept in 7 days, so its maintenance has not run. `devbox doctor` checks each part.\n"), "{out}");

    // Problems of the gateway's: it is not set up right.
    for (problem, idle) in [
        ("config invalid: gateway.toml: vm.address: required", "25m"),
        ("Incus API unreachable", "26m"),
        ("the VM rejected the gateway's SSH key", "27m"),
    ] {
        let leaked: &'static str = Box::leak(problem.to_owned().into_boxed_str());
        health_says(&system, Box::leak(Box::new([leaked])));
        let (code, out, err) = devbox(&system, &["up", "--idle", idle, "--yes"]);
        assert_ne!(code, ExitCode::SUCCESS, "{problem}: {out}");
        assert!(format!("{out}{err}").contains(&format!("reports: {problem}.")), "{out}{err}");
    }
}

#[test]
fn the_updates_monitor_is_where_both_update_and_the_gateways_maintenance_report() {
    let system = set_up();
    assert!(!system.text("/etc/devbox/gateway.toml").unwrap().contains("[monitor]"));
    let url = "https://status.example.com/api/push/FAKEpushtoken?status=up&msg=OK&ping=";
    let (code, out, err) = devbox(&system, &["up", "--kuma-updates-url", url, "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains("updates report to your Uptime Kuma push monitor"), "{out}");
    let want = format!("\n[monitor]\nupdates_url = \"{url}\"\n");
    assert!(system.text("/etc/devbox/devbox.toml").unwrap().contains(&want));
    let gateway = system.text("/etc/devbox/gateway.toml").unwrap();
    assert!(gateway.contains(&want), "{gateway}");
    let parsed = devbox_core::config::gateway("gateway.toml", &gateway).unwrap();
    assert_eq!(parsed.value.monitor.updates_url.as_deref(), Some(url));
}

/// ARCHITECTURE.md § Setup: with no `--traefik-network` and none from an earlier run, `up` asks
/// Docker which network Traefik is on, and takes the bridge network there, where this host has
/// an address. Each host is one of `tests/fixtures/docker/`.
#[test]
fn traefiks_network_is_found_from_its_container() {
    let preflight = |system: &FakeSystem| {
        let (code, out, err) = devbox(system, &["up", "--domain", "example.com", "--dry-run"]);
        (code, out.lines().find(|line| line.contains("Traefik network")).map(str::to_owned), err)
    };
    let on = |docker: &str| {
        let system = dokploy();
        devbox_tests::hosts::docker(&system, docker);
        system
    };

    // Dokploy without Swarm: its network is a bridge.
    let (code, line, err) = preflight(&on("dokploy"));
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(
        line.as_deref(),
        Some(
            "    Traefik network: dokploy-network (bridge, 172.18.0.1; detected from dokploy-traefik)"
        )
    );

    // Dokploy under Swarm: dokploy-network is an overlay, and Traefik is on homelab too.
    let swarm = on("dokploy-swarm");
    let out = plan(&swarm, "plan-dokploy-swarm.txt", &["--domain", "example.com"]);
    for line in [
        "    Traefik network: homelab (bridge, 172.19.0.1; detected from dokploy-traefik)",
        "code.example.com → http://172.19.0.1:8080",
        "tcp 172.19.0.1:8080 from 172.19.0.0/16",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }

    // Two bridges, each shared with one container Traefik routes to (a container whose labels
    // turn Traefik off does not count): the user says which.
    let tie = host();
    tie.put("/etc/traefik/dynamic/apps.yml", "http: {}\n");
    devbox_tests::hosts::docker(&tie, "two-bridges");
    let traefik_args =
        ["up", "--domain", "example.com", "--traefik-file", "/etc/traefik/dynamic/devbox.yml"];
    let mut args = traefik_args.to_vec();
    args.push("--dry-run");
    let (code, _, err) = devbox(&tie, &args);
    assert_eq!(code, ExitCode::from(2));
    assert_eq!(
        err,
        "devbox up cannot start:\n  ✗ Traefik (the container proxy) is on more than one bridge network, each shared with as many of the containers it routes to: back (172.21.0.1), front (172.20.0.1). Pick the one the gateway should listen on: `devbox up --traefik-network back` or `devbox up --traefik-network front`.\n"
    );

    // Traefik on an overlay alone: the host has no address there.
    let (code, _, err) = preflight(&on("overlay-only"));
    assert_eq!(code, ExitCode::from(2));
    assert_eq!(
        err,
        "devbox up cannot start:\n  ✗ Traefik (the container dokploy-traefik) is on no bridge network (dokploy-network: overlay), and this server has an address only on a bridge network. Attach it to one: `docker network create devbox-traefik && docker network connect devbox-traefik dokploy-traefik`, then run devbox up again; or pass --traefik-network with the name of the bridge network your Traefik container is on.\n"
    );

    // A Traefik that is not Dokploy's, found by its image, on two bridges: the file provider
    // routes to a container on one of them.
    let own = host();
    own.put("/etc/traefik/dynamic/apps.yml", "http:\n  services:\n    wiki:\n      loadBalancer:\n        servers:\n          - url: \"http://wiki:3000\"\n");
    devbox_tests::hosts::docker(&own, "traefik");
    let (code, out, err) = devbox(&own, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("    Traefik network: apps (bridge, 172.21.0.1; detected from edge: 1 routed container(s) there, 0 on proxy)\n"),
        "{out}"
    );

    // Asked for, a network is used as it is, and kept for the next run.
    let mut args = traefik_args.to_vec();
    args.extend(["--traefik-network", "proxy", "--dry-run"]);
    let (_, out, _) = devbox(&own, &args);
    assert!(
        out.contains("    Traefik network: proxy (172.20.0.1; from --traefik-network)\n"),
        "{out}"
    );
}

/// A host where nothing of devbox is installed yet: no release, no gateway.
fn without_a_release() -> FakeSystem {
    let system = dokploy();
    for path in ["current/devbox", "current/devbox-gateway", "current/SHA256SUMS", "current"] {
        system.remove_file(std::path::Path::new(&format!("/usr/local/lib/devbox/{path}"))).unwrap();
    }
    system.prints("uname", "x86_64\n");
    system
}

/// ARCHITECTURE.md § Setup: on a host without devbox, `up` installs the newest final release
/// first, as install.sh does, and goes on with it.
#[test]
fn a_host_without_devbox_gets_the_newest_release_first() {
    let system = without_a_release();
    devbox_tests::hosts::publish(&system, "v1.2.3", false);
    let out = plan(&system, "plan-no-release.txt", &["--domain", "example.com"]);
    assert!(
        out.starts_with(" 1. Preflight\n") && out.contains("\n 2. Release\n    + install devbox v1.2.3: downloaded, checked against its SHA256SUMS"),
        "{out}"
    );
    assert!(out.contains("devbox (v1.2.3, as on this server)"), "{out}");

    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(
        system.read_link(std::path::Path::new("/usr/local/lib/devbox/current")).unwrap(),
        std::path::Path::new("releases/v1.2.3")
    );
    for program in ["devbox", "devbox-gateway"] {
        let path = format!("/usr/local/lib/devbox/releases/v1.2.3/{program}");
        assert_eq!(system.files()[&path], (0o755, format!("FAKE {program} v1.2.3\n")));
    }
    // The command the update timer runs, linked as install.sh links it.
    assert_eq!(
        system.read_link(std::path::Path::new("/usr/local/bin/devbox")).unwrap(),
        std::path::Path::new("/usr/local/lib/devbox/current/devbox")
    );
    // The VM runs the release that was just installed.
    let pushed = system.incus(|incus| {
        incus.instances["devbox"].files["/var/lib/devbox-install/bin/devbox"].data.clone()
    });
    assert_eq!(pushed, b"FAKE devbox v1.2.3\n");

    // --release names another, a pre-release say.
    let named = without_a_release();
    let (code, out, _) =
        devbox(&named, &["up", "--domain", "example.com", "--release", "v1.3.0-rc.1", "--dry-run"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.contains("    + install devbox v1.3.0-rc.1: "), "{out}");

    // --no-install: as before, a stop that says what to do.
    let (code, _, err) = devbox(
        &without_a_release(),
        &["up", "--domain", "example.com", "--no-install", "--dry-run"],
    );
    assert_eq!(code, ExitCode::from(2));
    assert!(err.contains("the gateway is not installed (/usr/local/lib/devbox/current/devbox-gateway is missing), and --no-install says not to install it"), "{err}");
}

/// A release that does not match its SHA256SUMS is refused, and nothing of it is left.
#[test]
fn a_release_that_does_not_match_its_checksums_leaves_nothing_behind() {
    let system = without_a_release();
    devbox_tests::hosts::publish(&system, "v1.2.3", true);
    let before = system.files();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, _, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::from(devbox_cli::EXIT_FAILED));
    assert!(
        err.contains("devbox-gateway-linux-amd64 of v1.2.3 does not match its checksum"),
        "{err}"
    );
    assert_eq!(system.files(), before, "nothing is written");
    assert!(system.read_link(std::path::Path::new("/usr/local/lib/devbox/current")).is_err());
    assert!(system.incus(|incus| incus.instances.is_empty()), "nothing after it is done");
}

/// The devbox the VM gets from the host is the release's own file: one that is not what the
/// `SHA256SUMS` beside it says, or that has none to be checked against, is not sent.
#[test]
fn a_host_release_that_is_not_what_its_checksums_say_is_not_sent_to_the_vm() {
    let sums = "/usr/local/lib/devbox/current/SHA256SUMS";
    let unchecked = "/usr/local/lib/devbox/current/devbox could not be checked: release v1.1.0 has no SHA256SUMS beside it that lists devbox-linux-amd64. Nothing was sent to the devbox. `devbox update --release v1.1.0` installs the release again.";
    let cases = [
        (
            "changed",
            "/usr/local/lib/devbox/current/devbox is not the devbox of release v1.1.0: its SHA256SUMS says ",
        ),
        ("unlisted", unchecked),
        ("none", unchecked),
    ];
    for (how, said) in cases {
        let system = dokploy();
        match how {
            "changed" => {
                system.put("/usr/local/lib/devbox/current/devbox", "FAKE devbox binary, changed");
            }
            "unlisted" => system.put(sums, "0000  devbox-gateway-linux-amd64\n"),
            _ => system.remove_file(std::path::Path::new(sums)).unwrap(),
        }
        let mut args = vec!["up"];
        args.extend(FRESH);
        args.push("--yes");
        let (code, _, err) = devbox(&system, &args);
        assert_eq!(code, ExitCode::from(devbox_cli::EXIT_FAILED));
        assert!(err.contains(said), "{err}");
        let pushed = system.incus(|incus| {
            incus.instances["devbox"].files.contains_key("/var/lib/devbox-install/bin/devbox")
        });
        assert!(!pushed, "the devbox was sent all the same");
    }
}

/// The terminal, as `devbox up` asks on it: each question answered by the first answer whose
/// key it contains, and a question nobody answers ends like an empty line.
fn terminal(system: &FakeSystem, answers: &'static [(&'static str, &'static str)]) {
    system.program("sh", move |command| {
        let script = command.args.get(1)?;
        if !script.contains("/dev/tty") {
            return None;
        }
        let question = command.args.last()?;
        let answer =
            answers.iter().find(|(key, _)| question.contains(key)).map_or("", |(_, answer)| answer);
        devbox_tests::hosts::printed(answer)
    });
}

/// ARCHITECTURE.md § Setup: without a GitHub token, `up` on a terminal asks for one, keeps it
/// in /etc/devbox/github-token and gives it to the VM; unanswered, it goes on without and says
/// so.
#[test]
fn without_a_github_token_up_asks_for_one() {
    let args = ["up", "--domain", "example.com", "--wake-password-file", "/run/secrets/wake"];
    let system = dokploy();
    terminal(&system, &[("GitHub token", "FAKEgithubTOKEN\n"), ("Apply?", "y")]);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("    + store the GitHub token you gave in /etc/devbox/github-token (mode 0600), and use it from now on\n"),
        "{out}"
    );
    assert!(!out.contains("Repositories    not cloned"), "{out}");
    assert_eq!(system.files()["/etc/devbox/github-token"], (0o600, "FAKEgithubTOKEN\n".to_owned()));
    let given = system.incus(|incus| {
        incus.instances["devbox"].files["/var/lib/devbox-install/github-token"].data.clone()
    });
    assert_eq!(given, b"FAKEgithubTOKEN");
    let asked = |system: &FakeSystem| {
        system
            .ran()
            .iter()
            .filter(|command| command.args.last().is_some_and(|q| q.contains("GitHub token")))
            .count()
    };
    assert_eq!(asked(&system), 1);
    // From then on it is found: not asked again, and the plan does not miss it.
    let (_, out, _) = devbox(&system, &["up", "--dry-run"]);
    assert!(!out.contains("no GitHub token"), "{out}");
    let (code, _, _) = devbox(&system, &args[..1]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(asked(&system), 1);

    // Not answered: up goes on without repository sync, and says so at the end.
    let skipped = dokploy();
    terminal(&skipped, &[("Apply?", "y")]);
    let (code, out, err) = devbox(&skipped, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(asked(&skipped), 1);
    assert!(!skipped.files().contains_key("/etc/devbox/github-token"));
    assert!(out.contains("\n  Repositories    not cloned or synced: there is no GitHub token. `devbox up` on a terminal asks for one\n"), "{out}");
}

/// A token that is not enough for pull requests is asked for again, with why; the new one is
/// stored and given to the VM. GitHub saying nothing about it is not a reason to ask.
#[test]
fn a_github_token_that_is_not_enough_is_asked_for_again() {
    let args = ["up", "--domain", "example.com", "--wake-password-file", "/run/secrets/wake"];
    let run = |answer: &'static str| {
        let system = dokploy();
        system.put("/etc/devbox/github-token", "FAKEoldTOKEN\n");
        system.program("curl", move |command| {
            (command.args.last()? == "https://api.github.com/user"
                && command.args.iter().any(|arg| arg == "--head"))
            .then(|| devbox_tests::hosts::printed(answer))?
        });
        terminal(&system, &[("GitHub token", "FAKEnewTOKEN\n"), ("Apply?", "y")]);
        let (code, out, err) = devbox(&system, &args);
        assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
        let question = system
            .ran()
            .iter()
            .filter_map(|command| command.args.last().cloned())
            .find(|question| question.contains("GitHub token"));
        assert!(
            system.ran().iter().all(|c| !c.args.iter().any(|arg| arg.contains("FAKEoldTOKEN")))
        );
        let given = system.incus(|incus| {
            incus.instances["devbox"].files["/var/lib/devbox-install/github-token"].data.clone()
        });
        (question, String::from_utf8(given).unwrap())
    };
    for (answer, why) in [
        ("HTTP/2 200 \r\nx-oauth-scopes: read:org, repo\r\n\r\n", "it lacks the scope workflow."),
        ("HTTP/2 200 \r\nX-OAuth-Scopes: \r\n\r\n", "it lacks the scope repo, workflow, read:org."),
        ("HTTP/2 401 \r\n\r\n", "GitHub does not accept it: it has expired or was revoked."),
    ] {
        let (question, given) = run(answer);
        let flat =
            question.map(|question| question.split_whitespace().collect::<Vec<_>>().join(" "));
        assert!(flat.is_some_and(|question| question.contains(why)), "{why}");
        assert_eq!(given, "FAKEnewTOKEN");
    }
    for fine in [
        "HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 200 \r\nx-oauth-scopes: admin:org, repo, workflow\r\n\r\n",
        "HTTP/2 200 \r\n\r\n",
        "HTTP/2 503 \r\n\r\n",
        "",
    ] {
        assert_eq!(run(fine), (None, "FAKEoldTOKEN".to_owned()), "{fine:?}");
    }
}

/// devbox takes no VM snapshots and deletes none. `up` changes a VM that is there without
/// taking one; a snapshot that is there is somebody else's, is left alone, and `doctor` says so.
#[test]
fn up_takes_no_snapshot_and_deletes_none() {
    let system = dokploy();
    system.incus(|incus| {
        incus.instances.insert(
            "devbox".to_owned(),
            hand_made().config("user.devbox", "true").snapshot(
                "before-upgrade",
                "2026-12-01T10:00:00Z",
                1 << 30,
            ),
        );
    });
    let snapshots = |system: &FakeSystem| {
        system
            .incus(|incus| incus.instances["devbox"].snapshots.keys().cloned().collect::<Vec<_>>())
    };
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(!out.contains("snapshot"), "{out}");
    assert_eq!(snapshots(&system), ["before-upgrade"]);
    let asked = system.incus(|incus| incus.requests.clone());
    assert!(!asked.iter().any(|r| r == "POST /1.0/instances/devbox/snapshots"), "{asked:?}");

    // doctor names the one that is there as somebody else's.
    let (_, doctor, _) = devbox(&system, &["doctor"]);
    assert!(
        doctor.contains("1 not devbox's (1.0 GiB): somebody else's, which devbox never deletes"),
        "{doctor}"
    );

    // A VM that `up` creates gets none either.
    let fresh = up_ran();
    assert_eq!(snapshots(&fresh), Vec::<String>::new());
}

/// Each change carries its own reason. The Verify and Monitors steps make no
/// change of their own, so no change says their reasons.
#[test]
fn no_change_gives_another_steps_reason() {
    let system = up_ran();
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    assert_ne!(kept.len(), 0);
    for kept in &kept {
        assert!(
            !["devbox checks it works from outside", "your monitors are told how devbox is"]
                .contains(&kept.change.why.as_str()),
            "{:?}",
            kept.change
        );
    }
}

/// Nothing devbox prints names a raw `incus snapshot` command.
#[test]
fn no_text_names_incus_snapshot() {
    for file in devbox_tests::files_under("crates") {
        if file.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(!text.contains("incus snapshot"), "{}", file.display());
        }
    }
}

#[test]
fn cleanup_switched_off_is_kept_by_the_unattended_update_until_it_is_switched_on() {
    let system = dokploy();
    let env = |system: &FakeSystem| {
        system.incus(|incus| {
            String::from_utf8(
                incus.instances["devbox"].files["/var/lib/devbox-install/env"].data.clone(),
            )
            .unwrap()
        })
    };
    let config = |system: &FakeSystem| system.text("/etc/devbox/devbox.toml").unwrap();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.extend(["--yes", "--cleanup", "off"]);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(env(&system).ends_with("\nCLEANUP=off\n"), "{}", env(&system));
    assert!(config(&system).contains("cleanup = false"), "{}", config(&system));
    // The daily update asks nothing and changes nothing of it.
    let (code, out, err) = devbox(&system, &["up", "--yes", "--keep-asleep"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(config(&system).contains("cleanup = false"));
    // On again: the key goes, so a host that never switched it off has a file without it.
    let (code, out, err) = devbox(&system, &["up", "--yes", "--cleanup", "on"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(!config(&system).contains("cleanup"), "{}", config(&system));
    assert!(!env(&system).contains("CLEANUP"), "{}", env(&system));
}

/// On a host whose route a program that embeds devbox keeps (moi), `status` and `doctor` say the
/// route is that program's, and name no routing file: `status` does not name a routing file
/// devbox wrote before, and `doctor` does not say routing is left to the user.
#[test]
fn under_an_embedder_status_and_doctor_say_the_route_is_its_own() {
    let system = set_up();
    let config = system.text("/etc/devbox/devbox.toml").unwrap();
    // moi's up: no routing of devbox's; the old file's path is still in the config.
    system.put(
        "/etc/devbox/devbox.toml",
        config.replace("provider = \"traefik-file\"", "provider = \"none\""),
    );
    system.put(
        "/etc/devbox/ssh-host.json",
        devbox_tests::read("tests/fixtures/contracts/ssh-host.embedded.json"),
    );
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(out.contains("\n  Routing     moi's route\n"), "{out}");
    assert!(!out.contains("devbox.yml"), "{out}");
    let (_, json, _) = devbox(&system, &["status", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["routing"], serde_json::json!({"provider": "none", "file": null, "by": "moi"}));
    // devbox's own routing file from before is still there, an extra route beside moi's: doctor
    // names it and how it goes.
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(
        out.contains(
            "the route is moi's; devbox's own /etc/dokploy/traefik/dynamic/devbox.yml routes it too"
        ),
        "{out}"
    );
    assert!(out.contains("`devbox up --routing none` takes devbox's /etc/dokploy/traefik/dynamic/devbox.yml out and leaves the route to moi"), "{out}");
    assert!(!out.contains("routing is left to you"), "{out}");

    // devbox's own up on that host, as the daily update runs it: the host stays moi's. Nothing
    // in its plan is left to the user for the route or the DNS record (the router is still the
    // user's own), and nothing changes in Traefik's dynamic folder or at Cloudflare (devbox has
    // no way to Cloudflare at all).
    let dynamic = std::path::Path::new("/etc/dokploy/traefik/dynamic");
    let folder = |system: &FakeSystem| -> Vec<(String, Option<String>)> {
        let names = devbox_core::system::System::read_dir(system, dynamic).unwrap_or_default();
        names
            .into_iter()
            .map(|name| {
                let text = system.text(&dynamic.join(&name).display().to_string());
                (name, text)
            })
            .collect()
    };
    let before = folder(&system);
    let ran_before = system.ran().len();
    let (code, out, err) = devbox(&system, &["up", "--yes", "--keep-asleep"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    assert!(out.contains("moi's route: https://code.example.com to "), "{out}");
    assert!(out.contains("routing by moi"), "{out}");
    assert!(
        out.contains("moi's: the DNS record of devbox.example.com, which `moi devbox up` sets and moi keeps current"),
        "{out}"
    );
    for line in out.lines().filter(|line| line.contains("left to you")) {
        let about = line.to_lowercase();
        assert!(
            !about.contains("route ")
                && !about.contains("routing")
                && !about.contains("dns")
                && !about.contains("record"),
            "left to the user under moi: {line}"
        );
    }
    assert_eq!(folder(&system), before, "Traefik's dynamic folder");
    let cloudflare: Vec<String> = system.ran()[ran_before..]
        .iter()
        .map(|c| format!("{} {}", c.program, c.args.join(" ")))
        .filter(|c| c.to_lowercase().contains("cloudflare"))
        .collect();
    assert!(cloudflare.is_empty(), "{cloudflare:?}");
    assert_eq!(
        system.text("/etc/devbox/ssh-host.json").unwrap(),
        devbox_tests::read("tests/fixtures/contracts/ssh-host.embedded.json")
    );

    // Asked for, the extra file goes, and the route is moi's alone.
    let (code, out, err) = devbox(&system, &["up", "--yes", "--keep-asleep", "--routing", "none"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    assert!(
        out.contains("- delete /etc/dokploy/traefik/dynamic/devbox.yml: devbox's own route"),
        "{out}"
    );
    assert!(system.text("/etc/dokploy/traefik/dynamic/devbox.yml").is_none());
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(out.contains("the route is moi's, which checks it"), "{out}");
}

/// What was seen working is not "left to you". Once a connection from the internet reached the
/// gateway, `up` says so with when, in place of the router's steps.
#[test]
fn the_router_is_not_left_to_you_once_it_is_seen_working() {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, _) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    devbox_tests::hosts::REACHED_FROM_OUTSIDE.with(|at| at.set(1_789_990_000_000));
    let (code, out, _) = devbox(&system, &args);
    devbox_tests::hosts::REACHED_FROM_OUTSIDE.with(|at| at.set(0));
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(out.contains("ok, seen at "), "{out}");
    assert!(out.contains(": a connection from the internet reached the gateway's SSH, so the router forwards port 22 to it\n"), "{out}");
    assert!(out.contains("ok: devbox.example.com leads here, as that connection shows\n"), "{out}");
    assert!(!out.contains("On your router"), "{out}");
    assert!(!out.contains("left to you: on your router"), "{out}");
}

/// When doctor finds the VM degraded it says by what: a failed unit is named, with the command
/// that shows why.
#[test]
fn doctor_names_a_failed_unit_in_the_vm() {
    let system = set_up();
    system.incus(|incus| {
        incus.inside = Some(Box::new(move |_: &[String]| {
            (
                0,
                format!("{VM_FINE}failed_units=getty@tty1.service \nfailed_user_units=\n"),
                String::new(),
            )
        }));
    });
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(
        out.contains("  ! No service in the devbox has failed — failed: getty@tty1.service\n      fix: in the devbox: `journalctl -u getty@tty1.service -n 30` shows why it failed"),
        "{out}"
    );
    // The VM devbox installs masks it: it has no screen to log in on. And clears its failed
    // state, which masking keeps, in the same script, which a VM set up
    // before runs again at its next `up`.
    let script = devbox_tests::read("crates/devbox-core/vm/install.sh");
    let masked = script.find("systemctl mask --now getty@tty1.service").expect("masked");
    let reset = script.find("systemctl reset-failed getty@tty1.service").expect("reset");
    assert!(masked < reset, "the failed state is cleared after the mask");
}

/// The VM's clock reads like the host's. `up` sets a new VM's time zone to the
/// host's, as a change with before and after, and a second run leaves it.
#[test]
fn the_vm_gets_the_hosts_time_zone_as_a_change() {
    let system = dokploy();
    system.put("/etc/timezone", "America/New_York\n");
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("+ set the new devbox's time zone to America/New_York, the server's"),
        "{out}"
    );
    system.incus(|incus| {
        let vm = &incus.instances["devbox"];
        assert!(
            vm.executed.iter().any(|(command, _)| command == &["timedatectl", "set-timezone", "America/New_York"]),
            "{:?}",
            vm.executed
        );
    });
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let zone = kept.iter().find(|kept| kept.change.what.contains("time zone")).unwrap();
    assert_eq!(zone.change.transition(), "not set: the devbox is new → America/New_York");
    every_change_is_whole(&kept);

    let (_, again, _) = devbox(&system, &args);
    assert!(!again.contains("time zone: "), "{again}");
    assert!(
        again.contains("up to date: the devbox's time zone is America/New_York, the server's"),
        "{again}"
    );
}

/// The before of the zone is read, never assumed. A VM that runs is asked its
/// zone when devbox has no record of one; a sleeping VM with no record is not checked, and `up`
/// does not wake it for it. With the record, `up` twice on a sleeping VM plans nothing and
/// leaves it asleep.
#[test]
fn up_reads_the_vms_zone_and_never_wakes_it_for_one_it_has() {
    let system = up_ran();
    system.put("/etc/timezone", "America/New_York\n");
    let record = "/var/lib/devbox/provisioned.json";
    let without_zone = |system: &FakeSystem| {
        let mut remembered: Value = serde_json::from_str(&system.text(record).unwrap()).unwrap();
        remembered.as_object_mut().unwrap().remove("timezone");
        system.put(record, serde_json::to_string(&remembered).unwrap());
    };
    without_zone(&system);
    // The VM runs and says it is in New York already: up to date, and recorded.
    system.incus(|incus| {
        incus.inside = Some(Box::new(|command: &[String]| {
            if command.first().is_some_and(|c| c == "timedatectl")
                && command.get(1).is_some_and(|c| c == "show")
            {
                (0, "America/New_York\n".to_owned(), String::new())
            } else {
                (0, String::new(), String::new())
            }
        }));
    });
    let (code, out, err) = devbox(&system, &["up", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("up to date: the devbox's time zone is America/New_York, the server's"),
        "{out}"
    );
    assert!(!out.contains("UTC"), "{out}");

    // Asleep with no record: not checked, and nothing wakes it.
    without_zone(&system);
    let asleep = |system: &FakeSystem| {
        system.incus(|incus| {
            let vm = incus.instances.get_mut("devbox").unwrap();
            vm.status = "Stopped".to_owned();
            vm.stateful = true;
        });
    };
    asleep(&system);
    let (code, out, err) = devbox(&system, &["up", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.contains("the devbox's time zone: not checked: the devbox is asleep"), "{out}");
    assert!(!out.contains("wakes it"), "{out}");
    assert_eq!(system.incus(|incus| incus.instances["devbox"].status.clone()), "Stopped");

    // With the record (the zone devbox set), twice: nothing planned, the VM stays asleep.
    let mut remembered: Value = serde_json::from_str(&system.text(record).unwrap()).unwrap();
    remembered["timezone"] = json!("America/New_York");
    system.put(record, serde_json::to_string(&remembered).unwrap());
    for _ in 0..2 {
        let (code, out, err) = devbox(&system, &["up", "--yes"]);
        assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
        assert!(!out.contains("~ the devbox's time zone"), "{out}");
        assert_eq!(
            system.incus(|incus| incus.instances["devbox"].status.clone()),
            "Stopped",
            "{out}"
        );
    }
}

/// `ntfy test` sends, and says only that: the topic, the secret on a public
/// server, is `ntfy`'s to show.
#[test]
fn ntfy_test_only_sends_and_says_so() {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let (code, out, _) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    let (code, out, err) = devbox(&system, &["ntfy", "test"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(
        out,
        "Sent a test push to https://ntfy.sh: your phone shows it in a moment. `devbox ntfy` shows the topic it subscribes to.\n"
    );
    assert!(!out.contains("devbox-"), "the topic: {out}");
}

/// A `devbox up` that is killed halfway (here at its last step, the check
/// through the public path) keeps in `devbox log` every change it made before: each is written
/// down as it happens, not at the end of the run.
#[test]
fn an_up_killed_halfway_keeps_what_it_changed_in_devbox_log() {
    let system = dokploy();
    system.program("curl", |c: &devbox_core::system::Command| {
        assert!(!c.args.iter().any(|a| a.ends_with("/__devbox/health")), "killed here");
        None
    });
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| devbox(&system, &args)));
    assert!(killed.is_err(), "the run was killed");
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    assert!(kept.len() > 10, "{kept:?}");
    assert!(
        kept.iter()
            .any(|kept| kept.change.what.starts_with("create the system user devbox-gateway")),
        "{kept:?}"
    );
    assert!(kept.iter().all(|kept| kept.change.by == "devbox up"), "{kept:?}");
}
