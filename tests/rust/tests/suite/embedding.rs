//! The contract an embedder (moi) relies on, docs/embedding.md: every command is a library
//! function that takes options, returns a report and asks nothing itself; the firewall goes
//! through a manager the embedder can replace; and a host whose config and secrets are there
//! is set up again without any input.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use devbox_core::fake::FakeSystem;
use devbox_core::firewall::{self, Change, Manager, Rule};
use devbox_core::render;
use devbox_core::setup::{
    self, Confirm, DownOptions, Outcome, PasswordKind, PasswordOptions, Plan, SecretString,
    StatusOptions, UpOptions, Yes,
};
use devbox_core::system::System;
use devbox_tests::hosts::dokploy;

/// Answers the question as told, and remembers that it was asked and what was applied.
struct Answer {
    agree: bool,
    asked: usize,
    steps: Vec<String>,
}

impl Answer {
    fn new(agree: bool) -> Self {
        Self { agree, asked: 0, steps: Vec::new() }
    }
}

impl Confirm for Answer {
    fn confirm(&mut self, plan: &Plan) -> bool {
        assert!(plan.changes() > 0, "nobody is asked about a plan that changes nothing");
        self.asked += 1;
        self.agree
    }

    fn progress(&mut self, step: &str) {
        self.steps.push(step.to_owned());
    }
}

/// The step of a plan with this title: steps are numbered by what the plan has.
fn titled<'a>(steps: &'a [setup::Step], title: &str) -> &'a setup::Step {
    steps.iter().find(|step| step.title == title).unwrap()
}

fn fresh() -> UpOptions {
    UpOptions {
        domain: Some("example.com".to_owned()),
        wake_password: Some(SecretString::new("FAKE-wake-password")),
        ..UpOptions::default()
    }
}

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

#[test]
fn up_is_a_function_that_asks_through_confirm_and_returns_a_report() {
    let system = dokploy();
    let before = system.files();

    // A dry run plans and asks nobody.
    let mut nobody = Answer::new(true);
    let dry = UpOptions { dry_run: true, ..fresh() };
    let report = setup::up(&system, &dry, &mut nobody).unwrap();
    assert_eq!((report.outcome, nobody.asked), (Outcome::Planned, 0));
    assert!(report.changes > 0);
    assert_eq!(system.files(), before);

    // Declined: nothing is changed.
    let mut no = Answer::new(false);
    let report = setup::up(&system, &fresh(), &mut no).unwrap();
    assert_eq!((report.outcome, no.asked, no.steps.len()), (Outcome::Declined, 1, 0));
    assert_eq!(system.files(), before);
    assert!(render::human(&report).ends_with("Nothing was changed.\n"));

    // Agreed: applied, each step told as it starts.
    let mut yes = Answer::new(true);
    let report = setup::up(&system, &fresh(), &mut yes).unwrap();
    assert_eq!((report.outcome, yes.asked), (Outcome::Applied, 1));
    assert_eq!(yes.steps.first().map(String::as_str), Some(" 2. Gateway user and keys"));
    assert_eq!(yes.steps.last().map(String::as_str), Some("13. Verify"));
    assert!(system.text("/etc/devbox/devbox.toml").is_some());
    assert_eq!(
        (report.code_host.as_str(), report.ssh_host.as_str()),
        ("code.example.com", "devbox.example.com")
    );
    let said = render::human(&report);
    assert!(said.contains("\nDone.\n\nYour devbox\n"), "{said}");

    // The report is data: passwords are not in it, in any form.
    let json = render::json(&report);
    assert!(json.contains("\"outcome\": \"applied\"") && !json.contains("FAKE-"), "{json}");

    // Again: nothing to change, nobody asked.
    let mut nobody = Answer::new(false);
    let report = setup::up(&system, &UpOptions::default(), &mut nobody).unwrap();
    assert_eq!((report.outcome, report.changes, nobody.asked), (Outcome::Unchanged, 0, 0));
}

#[test]
fn without_a_password_and_without_a_stored_hash_up_fails_and_says_what_it_needs() {
    let system = dokploy();
    let before = system.files();
    let options = UpOptions { wake_password: None, ..fresh() };
    let error = setup::up(&system, &options, &mut Yes).unwrap_err().to_string();
    assert!(error.starts_with("devbox up needs a password to wake the devbox with"), "{error}");
    assert_eq!(system.files(), before, "nothing is started without what it needs");
    // The library never asks: no terminal was touched.
    assert!(!system.ran().iter().any(|command| command.program == "sh"
        && command.args.iter().any(|arg| arg.contains("/dev/tty"))));
}

#[test]
fn a_host_with_config_and_secrets_is_rebuilt_without_any_input() {
    let system = dokploy();
    let first = UpOptions {
        cpu: Some(2),
        memory: Some("4GiB".to_owned()),
        no_agents: vec!["codex".to_owned()],
        dotfiles: Some("git@github.com:dev/dotfiles".to_owned()),
        ..fresh()
    };
    setup::up(&system, &first, &mut Yes).unwrap();
    let config = system.text("/etc/devbox/devbox.toml").unwrap();
    assert!(
        config.contains("[provision]\nagents = [\"claude\",\"opencode\"]\ncpu = 2\ndisk = \"60GiB\"\ndotfiles = \"git@github.com:dev/dotfiles\"\nimage = \"images:ubuntu/26.04/cloud\"\nmemory = \"4GiB\"\nuser = \"dev\"\n"),
        "{config}"
    );
    let secrets = system.text("/etc/devbox/secrets.toml").unwrap();
    assert!(secrets.contains("\nwake_password_hash = '$argon2id$"), "{secrets}");

    // The server is lost and restored from a backup: /etc/devbox is back, the VM and what
    // devbox remembered about it are not. Nobody is asked anything and nothing is passed.
    system.incus(|incus| incus.instances.clear());
    for path in system.files().into_keys().filter(|path| path.starts_with("/var/lib/devbox/")) {
        system.remove_file(std::path::Path::new(&path)).unwrap();
    }
    system.set_env("SUDO_USER", "");
    let report = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(report.outcome, Outcome::Applied);

    let created = system.incus(|incus| incus.instances["devbox"].created_from.clone());
    assert_eq!(created["config"]["limits.cpu"], "2");
    assert_eq!(created["config"]["limits.memory"], "4GiB");
    system.incus(|incus| {
        let vm = &incus.instances["devbox"];
        let text = |path: &str| {
            String::from_utf8(vm.files[&format!("/var/lib/devbox-install/{path}")].data.clone())
                .unwrap()
        };
        assert!(text("env").contains("DEVBOX_USER='dev'\n"), "{}", text("env"));
        assert!(text("env").contains("AGENTS='claude opencode'\n"), "{}", text("env"));
        assert!(vm.files.contains_key("/var/lib/devbox-install/dotfiles.env"));
    });
    assert_eq!(system.text("/etc/devbox/devbox.toml").unwrap(), config);
    assert_eq!(system.text("/etc/devbox/secrets.toml").unwrap(), secrets);
}

/// A firewall manager that stands in for an embedder's: it records what it is asked.
#[derive(Debug, Default)]
struct Recording {
    calls: Mutex<Vec<String>>,
    in_force: Mutex<Option<Rule>>,
}

impl Recording {
    fn said(&self, what: &str, rule: &Rule) {
        self.calls.lock().unwrap().push(format!("{what} {}", rule.what()));
    }
}

impl Manager for Recording {
    fn describe(&self) -> &'static str {
        "recording"
    }

    fn check(&self, _: &dyn System, rule: &Rule) -> Result<Change, firewall::Error> {
        let changed = self.in_force.lock().unwrap().as_ref() != Some(rule);
        Ok(Change { changed, summary: format!("the rule for {}", rule.what()) })
    }

    fn ensure(&self, system: &dyn System, rule: &Rule) -> Result<Change, firewall::Error> {
        self.said("ensure", rule);
        let change = self.check(system, rule)?;
        *self.in_force.lock().unwrap() = Some(rule.clone());
        Ok(change)
    }

    fn remove(&self, _: &dyn System, rule: &Rule) -> Result<Change, firewall::Error> {
        self.said("remove", rule);
        let changed = self.in_force.lock().unwrap().take().is_some();
        Ok(Change { changed, summary: "taken out of force".to_owned() })
    }
}

#[test]
fn the_embedders_firewall_manager_is_the_only_thing_that_touches_the_firewall() {
    // A host with moi installed on it, whose firewall devbox would otherwise ask moi about.
    let system = dokploy();
    let rules = "-A INPUT -i lo -j ACCEPT\n";
    system.put("/etc/moi/firewall/rules4.txt", rules);
    system.put("/etc/moi/moi.toml", "");
    let manager = Arc::new(Recording::default());
    let options = UpOptions { firewall_manager: Some(manager.clone()), ..fresh() };

    let report = setup::up(&system, &options, &mut Yes).unwrap();
    assert!(report.notices.is_empty(), "moi is the one running it: nothing to tell it");
    let step = titled(report.plan.steps.as_slice(), "Firewall");
    assert_eq!(
        step.lines,
        [
            "+ recording: the rule for tcp 2222 from anywhere, tcp 172.18.0.1:8080 from 172.18.0.0/16"
        ]
    );
    assert_eq!(
        *manager.calls.lock().unwrap(),
        ["ensure tcp 2222 from anywhere, tcp 172.18.0.1:8080 from 172.18.0.0/16"]
    );
    assert_eq!(system.text("/etc/moi/firewall/rules4.txt").unwrap(), rules);
    let touched = |program: &str| system.ran().iter().any(|command| command.program == program);
    assert!(!touched("moi") && !touched("ufw") && !touched("nft"));

    // Again: the manager says the rule is in force, and is asked for nothing.
    let report = setup::up(&system, &options, &mut Yes).unwrap();
    assert_eq!(report.outcome, Outcome::Unchanged);
    assert_eq!(
        titled(report.plan.steps.as_slice(), "Firewall").lines,
        [
            "up to date: recording: the rule for tcp 2222 from anywhere, tcp 172.18.0.1:8080 from 172.18.0.0/16"
        ]
    );
    assert_eq!(manager.calls.lock().unwrap().len(), 1);

    // Down: first what it would do, which does nothing; then the manager takes the rule back.
    let mut down = DownOptions {
        dry_run: true,
        firewall_manager: Some(manager.clone()),
        ..DownOptions::default()
    };
    let before = system.files();
    let planned = setup::down(&system, &down).unwrap();
    assert!(
        planned.dry_run && system.files() == before && manager.calls.lock().unwrap().len() == 1
    );
    assert!(
        planned.done.contains(&"recording: take the rule for tcp 2222 from anywhere, tcp 172.18.0.1:8080 from 172.18.0.0/16 out of force".to_owned())
            && planned.done.contains(&"remove /etc/devbox/devbox.toml".to_owned()),
        "{:?}",
        planned.done
    );
    assert!(
        render::human(&planned)
            .starts_with("`devbox down` would:\n  stop the gateway and the daily update\n")
    );
    // The VM is devbox's, and is kept unless the embedder passes the user's answer.
    assert_eq!(planned.vm.as_deref(), Some("devbox"));
    down.dry_run = false;
    let report = setup::down(&system, &down).unwrap();
    assert!(report.done.contains(&"recording: taken out of force".to_owned()), "{:?}", report.done);
    assert_eq!(
        manager.calls.lock().unwrap().last().unwrap(),
        "remove tcp 2222 from anywhere, tcp 172.18.0.1:8080 from 172.18.0.0/16"
    );
    assert_eq!(system.text("/etc/moi/firewall/rules4.txt").unwrap(), rules);
    assert!(!touched("moi") && system.text("/etc/devbox/devbox.toml").is_none());
    assert!(system.incus(|incus| incus.instances.contains_key("devbox")));
}

#[test]
fn on_a_host_that_moi_manages_devbox_says_so_once_and_asks_moi_for_the_rule() {
    let system = dokploy();
    system.put("/etc/moi/moi.toml", "[firewall]\nrules_v4 = \"/etc/moi/fw/v4.rules\"\n");
    let before = "-A INPUT -i lo -j ACCEPT\n-A DOCKER-USER -j DROP\n";
    system.put("/etc/moi/fw/v4.rules", before);
    let applied = Arc::new(Mutex::new(false));
    let in_sync = applied.clone();
    system.program("moi", move |command| {
        let args: Vec<&str> = command.args.iter().map(String::as_str).collect();
        match args.as_slice() {
            ["firewall", "apply"] => {
                *in_sync.lock().unwrap() = true;
                devbox_tests::hosts::printed("applied\n")
            }
            ["firewall", "status"] if *in_sync.lock().unwrap() => {
                devbox_tests::hosts::printed("v4: in sync\n")
            }
            ["firewall", "status"] => Some(devbox_core::system::Output {
                code: Some(1),
                ..devbox_core::system::Output::default()
            }),
            _ => None,
        }
    });
    let args =
        ["up", "--domain", "example.com", "--wake-password-file", "/run/secrets/wake", "--yes"];
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let notice =
        "moi manages this server; `moi devbox up` does the same and keeps moi's records current";
    assert!(out.starts_with(&format!("{notice}\n\n 1. Preflight\n")), "{out}");
    assert_eq!(out.matches(notice).count(), 1, "{out}");
    assert!(out.contains("firewall: moi\n"), "{out}");
    assert_eq!(
        system.text("/etc/moi/fw/v4.rules").unwrap(),
        "-A INPUT -p tcp -m tcp --dport 2222 -m comment --comment \"devbox: gateway\" -j ACCEPT\n-A INPUT -s 172.18.0.0/16 -d 172.18.0.1/32 -p tcp -m tcp --dport 8080 -m comment --comment \"devbox: gateway\" -j ACCEPT\n-A INPUT -i lo -j ACCEPT\n-A DOCKER-USER -j DROP\n"
    );
    assert!(*applied.lock().unwrap());

    // Again: the rule is in the file and moi says it is in force.
    let (_, out, _) = devbox(&system, &["up", "--yes"]);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");

    // Down takes devbox's rules out of moi's file, which is then what it was, and has moi apply it.
    let apply_runs = |system: &FakeSystem| {
        system.ran().iter().filter(|command| command.args == ["firewall", "apply"]).count()
    };
    let count = apply_runs(&system);
    let (code, out, _) = devbox(&system, &["down", "--yes"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(out.starts_with(&format!("{notice}\n\n")), "{out}");
    assert!(out.contains("\n  moi: devbox's rules taken out\n"), "{out}");
    assert_eq!(system.text("/etc/moi/fw/v4.rules").unwrap(), before);
    assert_eq!(apply_runs(&system), count + 1);
}

#[test]
fn what_the_cli_prints_is_what_the_renderers_return_byte_for_byte() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let options = StatusOptions::default();

    let status = setup::status(&system, &options).unwrap();
    assert_eq!(devbox(&system, &["status", "--json"]).1, render::json(&status));
    assert_eq!(devbox(&system, &["status"]).1, render::human(&status));
    assert_eq!(render::json(&status), devbox_tests::read("tests/fixtures/setup/status.json"));

    let doctor = setup::doctor(&system, &options);
    assert!(doctor.ok());
    assert_eq!(devbox(&system, &["doctor", "--json"]).1, render::json(&doctor));
    assert_eq!(devbox(&system, &["doctor"]).1, render::human(&doctor));
    assert_eq!(
        render::json(&doctor),
        devbox_tests::read("tests/fixtures/setup/doctor-healthy.json")
    );

    let dry = UpOptions { dry_run: true, ..UpOptions::default() };
    let plan = setup::up(&system, &dry, &mut Yes).unwrap();
    assert_eq!(devbox(&system, &["up", "--dry-run"]).1, render::up_steps(&plan));

    // Passwords are changed through the same kind of function.
    let options = PasswordOptions {
        paths: setup::Paths::default(),
        kind: PasswordKind::Wake,
        new: SecretString::new("FAKE-new-password"),
    };
    let before = system.text("/etc/devbox/secrets.toml").unwrap();
    let report = setup::password(&system, &options).unwrap();
    assert_eq!(render::json(&report), "{\n  \"v\": 1,\n  \"changed\": \"wake\"\n}\n");
    assert_ne!(system.text("/etc/devbox/secrets.toml").unwrap(), before);
    let empty = PasswordOptions { new: SecretString::new(""), ..options };
    assert_eq!(
        setup::password(&system, &empty).unwrap_err().to_string(),
        "the new password must not be empty."
    );
}

#[test]
fn the_firewall_manager_that_was_chosen_is_the_one_that_is_kept() {
    // A host where nftables would be found, set up with the firewall left alone.
    let system = dokploy();
    system.put("/etc/nftables.conf", "flush ruleset\n");
    system.prints("nft", "nftables v1.1.1\n");
    let options = UpOptions { firewall: Some("none".to_owned()), ..fresh() };
    setup::up(&system, &options, &mut Yes).unwrap();
    let config = system.text("/etc/devbox/devbox.toml").unwrap();
    assert!(config.contains("[firewall]\nmanager = \"none\"\n"), "{config}");

    // No option the next time: still left alone, and nothing changes.
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));
    assert!(system.text("/etc/nftables.d/devbox.nft").is_none());
    let doctor = render::human(&setup::doctor(&system, &StatusOptions::default()));
    assert!(
        doctor.contains(
            "· The firewall lets in the gateway's SSH port, and Traefik to the gateway — no firewall manager is used here"
        ),
        "{doctor}"
    );

    // Asked for: the manager changes, and is the one kept from then on.
    let nftables = UpOptions { firewall: Some("nftables".to_owned()), ..UpOptions::default() };
    assert_eq!(setup::up(&system, &nftables, &mut Yes).unwrap().outcome, Outcome::Applied);
    assert!(system.text("/etc/nftables.d/devbox.nft").is_some());
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));
}

#[test]
fn the_build_in_the_vm_is_kept_unless_another_is_asked_for() {
    let system = dokploy();
    system.put("/opt/build/devbox", "FAKE devbox binary");
    let local = UpOptions { binaries: Some("/opt/build".into()), ..fresh() };
    setup::up(&system, &local, &mut Yes).unwrap();
    let installed = |system: &FakeSystem| {
        system.incus(|incus| {
            let env = &incus.instances["devbox"].files["/var/lib/devbox-install/env"].data;
            let env = String::from_utf8(env.clone()).unwrap();
            env.lines().find(|line| line.starts_with("RELEASE=")).unwrap().to_owned()
        })
    };
    let first = installed(&system);
    assert!(first.starts_with("RELEASE='local-"), "{first}");

    // No build named: nothing is installed again, and GitHub is not asked for a release.
    let asked_github = |system: &FakeSystem| {
        system
            .ran()
            .iter()
            .any(|command| command.args.last().is_some_and(|url| url.contains("/releases?")))
    };
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));
    assert!(!asked_github(&system));

    // Something else changes (an agent less): what is installed stays the build it is.
    let fewer = UpOptions { no_agents: vec!["codex".to_owned()], ..UpOptions::default() };
    let report = setup::up(&system, &fewer, &mut Yes).unwrap();
    assert_eq!(report.outcome, Outcome::Applied);
    assert!(
        titled(report.plan.steps.as_slice(), "Provision the devbox").lines[0]
            .contains(", which is installed)"),
        "{:?}",
        titled(report.plan.steps.as_slice(), "Provision the devbox").lines
    );
    assert_eq!(installed(&system), first);
    assert!(!asked_github(&system));

    // A release asked for by name replaces it.
    let tagged = UpOptions { release: Some("v9.9.9".to_owned()), ..UpOptions::default() };
    assert_eq!(setup::up(&system, &tagged, &mut Yes).unwrap().outcome, Outcome::Applied);
    assert_eq!(installed(&system), "RELEASE='v9.9.9'");
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged);
}

#[test]
fn a_sleeping_vm_that_has_to_be_started_wakes_up_where_it_was() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    // It sleeps with its memory saved, and `up` has something to install into it.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        "Stopped".clone_into(&mut vm.status);
        vm.stateful = true;
    });
    let fewer = UpOptions { no_agents: vec!["opencode".to_owned()], ..UpOptions::default() };
    assert_eq!(setup::up(&system, &fewer, &mut Yes).unwrap().outcome, Outcome::Applied);
    system.incus(|incus| {
        let vm = &incus.instances["devbox"];
        assert_eq!(vm.status, "Running");
        assert!(!vm.lost_memory, "starting the devbox to provision it threw its saved memory away");
    });
}

fn golden(name: &str, actual: &str) {
    let path = format!("tests/fixtures/setup/{name}");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(devbox_tests::repo(&path), actual).unwrap();
    }
    assert_eq!(actual, devbox_tests::read(&path), "{path}");
}

#[test]
#[allow(clippy::too_many_lines)] // one list of keys, followed through every change to it
fn the_users_keys_are_let_in_once_and_keys_are_listed_added_and_removed() {
    let system = dokploy();
    system.set_now(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000));
    let keys = "/etc/devbox/authorized_keys";
    // The group the gateway runs in, which may read the file.
    system.prints("getent", "devbox-gateway:x:997:\n");
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    // The key the user logs in to the server with is the first one let in through the gateway,
    // under the name it has there: the list says whose it is, not which command let it in.
    assert_eq!(
        system.text(keys).unwrap(),
        "ssh-ed25519 FAKEkeyFAKEkeyFAKEkey dev@laptop paired 2026-09-21\n"
    );
    assert_eq!(system.files()[keys].0, 0o640);
    assert_eq!(system.owner(keys), Some((0, 997)), "root's, readable by the gateway");

    let ssh = |args: &[&str]| {
        let mut all = vec!["ssh"];
        all.extend(args);
        devbox(&system, &all)
    };
    // Paired from a laptop since (as the gateway writes it), and used.
    system.put(keys, "ssh-ed25519 AAAAlaptopFAKEFAKEFAKE Ada's MacBook Pro paired 2026-09-22\nssh-rsa AAAAserverFAKEFAKE build server paired 2026-09-23\n");
    system.set_owner_of(keys, (0, 997));
    system.put(
        "/var/lib/devbox/gateway/ssh/keys-used.json",
        r#"{"v": 1, "keys": [{"fingerprint": "SHA256:laptopFAKEFAKEFAKE", "at": 1790003600000}]}"#,
    );
    system.set_owner_of("/var/lib/devbox/gateway/ssh/keys-used.json", (998, 997));
    let (code, out, err) = ssh(&["keys"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("ssh-keys.txt", &out);
    let (_, json, _) = ssh(&["keys", "--json"]);
    golden("ssh-keys.json", &json);
    let options = setup::ssh::SshOptions::default();
    assert_eq!(json, render::json(&setup::ssh::keys(&system, &options).unwrap()));

    // Five weeks on, the laptop's key was not used: the table says so, with the whole command
    // that takes it away, and the key is still let in. No key goes by itself.
    system.set_now(
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000 + 36 * 86_400),
    );
    let (_, out, _) = ssh(&["keys"]);
    assert!(
        out.ends_with(
            "Not used for 5 weeks: Ada's MacBook Pro. A key stays let in until you take it away: `devbox ssh keys remove 'Ada'\\''s MacBook Pro'`\n"
        ),
        "{out}"
    );
    assert!(system.text(keys).unwrap().contains("AAAAlaptopFAKEFAKEFAKE"));
    system.set_now(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000));

    // Added without pairing: from a file, under the key's own comment; then renamed.
    system.put("/home/dev/desk.pub", "ssh-ed25519 AAAAdeskFAKEFAKE dev@desk\n");
    let (code, out, _) = ssh(&["keys", "add", "/home/dev/desk.pub"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(
        out.starts_with(
            "Added dev@desk (ED25519 SHA256:deskFAKEFAKE). It can log in now: ssh devbox\n\nWhat changed in this run (1 change):\n"
        ),
        "{out}"
    );
    let (_, out, _) = ssh(&["keys", "add", "ssh-ed25519 AAAAdeskFAKEFAKE", "--name", "desk"]);
    assert!(
        out.starts_with(
            "That key was there already; it is now named desk (SHA256:deskFAKEFAKE).\n\nWhat changed in this run (1 change):\n"
        ),
        "{out}"
    );
    assert!(
        system
            .text(keys)
            .unwrap()
            .ends_with("\nssh-ed25519 AAAAdeskFAKEFAKE desk paired 2026-09-21\n")
    );
    assert_eq!(system.owner(keys), Some((0, 997)));
    // The rename's undo is one whole command, naming it again as it was.
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let renamed = &kept.last().unwrap().change;
    assert_eq!(renamed.transition(), "dev@desk → desk");
    assert_eq!(
        renamed.undo.as_deref(),
        Some("`devbox ssh keys add 'ssh-ed25519 AAAAdeskFAKEFAKE' --name 'dev@desk'`")
    );

    // What is not a key that is accepted is said to be, and changes nothing.
    let before = system.text(keys).unwrap();
    for (key, why) in [
        ("ssh-rsa AAAASHORTFAKE old", "devbox ssh: an RSA key of 2048 bits is too short"),
        ("ssh-dss AAAAFAKE old", "devbox ssh: that is not a public key devbox accepts"),
        (
            "SHA256:deskFAKEFAKE",
            "devbox ssh: that is a key's fingerprint, not the key: give the public key itself",
        ),
        (
            "command=\"sh\" ssh-ed25519 AAAAFAKE x",
            "devbox ssh: that is not a public key devbox accepts",
        ),
        ("ssh-ed25519 not-a-key x", "devbox ssh: that is not a public key devbox accepts"),
    ] {
        let (code, out, err) = ssh(&["keys", "add", key]);
        assert!(
            code == ExitCode::from(2) && out.is_empty() && err.starts_with(why),
            "{key}: {err}"
        );
    }
    assert_eq!(system.text(keys).unwrap(), before);

    // Removed by name or by fingerprint.
    let (_, out, _) = ssh(&["keys", "remove", "Ada's MacBook Pro"]);
    assert!(
        out.starts_with(
            "Removed Ada's MacBook Pro (ED25519 SHA256:laptopFAKEFAKEFAKE). Connections that came in with it are closed within two seconds.\n\nWhat changed in this run (1 change):\n"
        ),
        "{out}"
    );
    // The key is kept with the change, and its undo lets exactly it in again.
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let removed = &kept.last().unwrap().change;
    assert_eq!(
        removed.undo.as_deref(),
        Some(
            r"`devbox ssh keys add 'ssh-ed25519 AAAAlaptopFAKEFAKEFAKE' --name 'Ada'\''s MacBook Pro'`"
        ),
        "{out}"
    );
    assert_eq!(removed.transition(), "let in, reaching devbox → taken away");
    let (code, _, _) =
        ssh(&["keys", "add", "ssh-ed25519 AAAAlaptopFAKEFAKEFAKE", "--name", "Ada's MacBook Pro"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(
        system.text(keys).unwrap().contains("ssh-ed25519 AAAAlaptopFAKEFAKEFAKE Ada's MacBook Pro")
    );
    let (code, _, _) = ssh(&["keys", "remove", "Ada's MacBook Pro"]);
    assert_eq!(code, ExitCode::SUCCESS);
    let (code, _, _) = ssh(&["keys", "remove", "SHA256:serverFAKEFAKE"]);
    assert_eq!(code, ExitCode::SUCCESS);
    let (code, _, err) = ssh(&["keys", "remove", "nobody"]);
    assert_eq!(
        (code, err.as_str()),
        (
            ExitCode::from(2),
            "devbox ssh: no key is named nobody or has that fingerprint: `devbox ssh keys` lists them.\n"
        )
    );
    assert_eq!(system.text(keys).unwrap(), "ssh-ed25519 AAAAdeskFAKEFAKE desk paired 2026-09-21\n");

    // A key that was removed is not brought back by the next `up`: the user's keys are let
    // in the first time only.
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));
    assert_eq!(system.text(keys).unwrap(), "ssh-ed25519 AAAAdeskFAKEFAKE desk paired 2026-09-21\n");

    let (code, out, err) = ssh(&["status"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("ssh-status.txt", &out);
    let (_, json, _) = ssh(&["status", "--json"]);
    golden("ssh-status.json", &json);

    // With no key let in, the list says how to add one.
    let (_, out, _) = ssh(&["keys", "remove", "desk"]);
    assert!(out.starts_with("Removed desk "), "{out}");
    let (_, out, _) = ssh(&["keys"]);
    assert_eq!(
        out,
        "No key is let in to devbox.example.com yet. On the server, `devbox pair` lets a phone or a computer in, with one question for each.\n"
    );
}

/// A key may be `iphone-rex` in the devbox's list and `rex@iPhone` in the server's. The lists
/// show one name for a key (the devbox's), and once its line there is gone the server's line is
/// `rex@iPhone` again, which the name asked for does not match: a removal by name from each list
/// in turn would fail on the second. The key is found once, by its fingerprint, and
/// taken from every list chosen whatever it is named there; each removal is a change as it
/// happens, with an undo that lets exactly that line in again; the list shows the other name.
#[test]
fn a_key_named_differently_in_each_list_is_removed_from_both_with_a_change_each() {
    let system = dokploy();
    system.set_now(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000));
    system.prints("getent", "devbox-gateway:x:997:\n");
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let (vm, host) = ("/etc/devbox/authorized_keys", "/etc/devbox/host_authorized_keys");
    let put = |system: &FakeSystem| {
        system.put(
            vm,
            "ssh-ed25519 AAAAphoneFAKEFAKE iphone-rex\nssh-ed25519 AAAAdeskFAKEFAKE desk\n",
        );
        system.put(host, "ssh-ed25519 AAAAphoneFAKEFAKE rex@iPhone\n");
        for list in [vm, host] {
            system.set_owner_of(list, (0, 997));
        }
    };
    put(&system);
    let ssh = |args: &[&str]| {
        let mut all = vec!["ssh"];
        all.extend(args);
        devbox(&system, &all)
    };
    // The list says what the key is named in the server's list, where that is another name.
    let (_, listed, _) = ssh(&["keys"]);
    assert!(listed.contains("iphone-rex (rex@iPhone in the server's list)"), "{listed}");
    let (_, json, _) = ssh(&["keys", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        json["keys"][0]["names"],
        serde_json::json!({"devbox": "iphone-rex", "server": "rex@iPhone"}),
        "{json}"
    );
    assert!(json["keys"][1].get("names").is_none(), "one name is no list of names: {json}");

    // Without a terminal the default is both.
    let (code, out, err) = ssh(&["keys", "remove", "iphone-rex"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(system.text(vm).unwrap(), "ssh-ed25519 AAAAdeskFAKEFAKE desk\n");
    assert_eq!(system.text(host).unwrap(), "", "the server's list still has it");
    assert!(out.starts_with("Removed iphone-rex (ED25519 SHA256:phoneFAKEFAKE) from the devbox and this server (rex@iPhone there). Connections that came in with it are closed within two seconds.\n"), "{out}");
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let removals: Vec<_> = kept
        .iter()
        .map(|kept| &kept.change)
        .filter(|change| change.what.contains("SHA256:phoneFAKEFAKE"))
        .collect();
    let said: Vec<(String, Option<&str>)> =
        removals.iter().map(|change| (change.transition(), change.undo.as_deref())).collect();
    assert_eq!(
        said,
        [
            (
                "let in, reaching devbox → taken away".to_owned(),
                Some("`devbox ssh keys add 'ssh-ed25519 AAAAphoneFAKEFAKE' --name 'iphone-rex'`")
            ),
            (
                "let in, reaching server → taken away".to_owned(),
                Some(
                    "`devbox ssh keys --host add 'ssh-ed25519 AAAAphoneFAKEFAKE' --name 'rex@iPhone'`"
                )
            ),
        ]
    );

    // By the name it has in the server's list, and from one list only.
    put(&system);
    let (code, out, _) = ssh(&["keys", "remove", "rex@iPhone", "--from", "server"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(system.text(vm).unwrap().contains("iphone-rex"));
    assert_eq!(system.text(host).unwrap(), "");

    // Each removal is told as it happens, before the next list is touched: one that fails
    // afterwards leaves the first a change that is kept.
    put(&system);
    let options = setup::ssh::SshOptions::default();
    let mut seen = Vec::new();
    let both = [setup::ssh::KeyList::Vm, setup::ssh::KeyList::Host];
    setup::ssh::remove_each(&system, &options, "iphone-rex", &both, &mut |change| {
        let key = &change.keys[0];
        seen.push((
            key.name.clone(),
            key.reaches.clone(),
            system.text(vm).unwrap().contains("AAAAphoneFAKEFAKE"),
            system.text(host).unwrap().contains("AAAAphoneFAKEFAKE"),
        ));
    })
    .unwrap();
    assert_eq!(
        seen,
        [
            ("iphone-rex".to_owned(), vec!["devbox".to_owned()], false, true),
            ("rex@iPhone".to_owned(), vec!["server".to_owned()], false, false),
        ]
    );
}

#[test]
fn down_takes_the_gateways_key_out_of_a_vm_that_stays_and_leaves_the_paired_computers() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let keys = system.text("/etc/devbox/authorized_keys").unwrap();
    let report = setup::down(&system, &DownOptions::default()).unwrap();
    assert!(
        report.done.contains(&"took the gateway's SSH key out of devbox".to_owned()),
        "{:?}",
        report.done
    );
    system.incus(|incus| {
        let last = incus.instances["devbox"].executed.last().unwrap();
        // The same script, with no key to put in: the gateway's line goes.
        assert!(
            last.0[2].contains("grep -v ' devbox-gateway$'") && last.0[4..] == ["dev", ""],
            "{last:?}"
        );
    });
    assert_eq!(system.text("/etc/devbox/authorized_keys").unwrap(), keys);
    assert!(system.text("/var/lib/devbox/gateway/ssh/host_ed25519_key.pub").is_some());
}

#[test]
fn the_release_for_a_new_vm_is_the_newest_devbox_release_whatever_else_was_released() {
    // The repository's releases, newest first: the SSH client's, a pre-release, two releases.
    // On a host where devbox was not installed from a release, the VM gets the newest one.
    let system = dokploy();
    let no_release = |system: &FakeSystem| {
        system.remove_file(std::path::Path::new("/usr/local/lib/devbox/current/devbox")).unwrap();
    };
    no_release(&system);
    let report = setup::up(&system, &fresh(), &mut Yes).unwrap();
    assert_eq!(report.outcome, Outcome::Applied, "{}", render::human(&report));
    system.incus(|incus| {
        let file = &incus.instances["devbox"].files["/var/lib/devbox-install/env"];
        let env = String::from_utf8_lossy(&file.data).into_owned();
        assert!(env.contains("RELEASE='v1.2.3'"), "{env}");
    });

    // A repository that has released only other things has no devbox to install, and says so.
    let system = dokploy();
    no_release(&system);
    system.program("curl", |command| {
        let url = command.args.last().map_or_default(String::as_str);
        url.contains("/releases?").then(|| devbox_core::system::Output {
            code: Some(0),
            stdout: br#"[{"tag_name": "ssh-v0.1.0"}, {"tag_name": "v1.0.0-rc.1", "prerelease": true}, {"tag_name": "v1.1.0", "draft": true}]"#.to_vec(),
            ..devbox_core::system::Output::default()
        })
    });
    let error = setup::up(&system, &fresh(), &mut Yes).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("example/devbox has no release of devbox yet. Name one with --release")
            || error.to_string().contains("has no release of devbox yet"),
        "{error}"
    );
}

/// The newest release is the one with the highest number, wherever GitHub lists it: numbers are
/// compared as numbers (1.10 is after 1.9), and drafts, pre-releases and what is not devbox's
/// never count, whatever their number.
#[test]
fn the_newest_release_is_the_highest_number_wherever_github_lists_it() {
    for (listed, newest) in [
        (r#"[{"tag_name": "v1.0.0"}, {"tag_name": "v1.7.0"}, {"tag_name": "v1.6.2"}]"#, "v1.7.0"),
        (
            r#"[{"tag_name": "v1.9.0"}, {"tag_name": "v1.9.10"}, {"tag_name": "v1.10.0"}]"#,
            "v1.10.0",
        ),
        (
            r#"[{"tag_name": "ssh-v9.0.0"}, {"tag_name": "v3.0.0", "draft": true}, {"tag_name": "v2.0.0-rc.1", "prerelease": true}, {"tag_name": "v2.0.0-rc.2"}, {"tag_name": "vnext"}, {"tag_name": "v1.2.0"}]"#,
            "v1.2.0",
        ),
    ] {
        let system = dokploy();
        system.remove_file(std::path::Path::new("/usr/local/lib/devbox/current/devbox")).unwrap();
        system.program("curl", move |command| {
            let url = command.args.last().map_or_default(String::as_str);
            url.contains("/releases?").then(|| devbox_core::system::Output {
                code: Some(0),
                stdout: listed.as_bytes().to_vec(),
                ..devbox_core::system::Output::default()
            })
        });
        let report = setup::up(&system, &fresh(), &mut Yes).unwrap();
        assert_eq!(report.outcome, Outcome::Applied, "{}", render::human(&report));
        system.incus(|incus| {
            let file = &incus.instances["devbox"].files["/var/lib/devbox-install/env"];
            let env = String::from_utf8_lossy(&file.data).into_owned();
            assert!(env.contains(&format!("RELEASE='{newest}'")), "{listed}\n{env}");
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)] // one host, followed through three releases
fn the_vm_runs_the_release_the_host_runs_and_gets_the_next_one_with_it() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let pushed = |system: &FakeSystem| {
        system.incus(|incus| {
            let files = &incus.instances["devbox"].files;
            let env =
                String::from_utf8_lossy(&files["/var/lib/devbox-install/env"].data).into_owned();
            let binary = String::from_utf8_lossy(&files["/var/lib/devbox-install/bin/devbox"].data)
                .into_owned();
            (env.lines().find(|line| line.starts_with("RELEASE=")).unwrap().to_owned(), binary)
        })
    };
    assert_eq!(pushed(&system), ("RELEASE='v1.1.0'".to_owned(), "FAKE devbox binary".to_owned()));
    let asked_github = system
        .ran()
        .iter()
        .any(|command| command.args.iter().any(|arg| arg.contains("/releases?")));
    assert!(!asked_github, "the devbox's copy of devbox comes from the server, not from GitHub");

    // Nothing changed on the host: nothing is installed again.
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));

    // `devbox update` installed the next release: the VM gets it too.
    system.put("/usr/local/lib/devbox/current/devbox", "FAKE devbox binary, next");
    devbox_tests::hosts::sums(&system);
    system
        .symlink(
            std::path::Path::new("releases/v1.2.0"),
            std::path::Path::new("/usr/local/lib/devbox/current"),
        )
        .unwrap();
    let next = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert!(
        titled(next.plan.steps.as_slice(), "Provision the devbox").lines[0]
            .contains("devbox (v1.2.0, as on this server)"),
        "{}",
        render::human(&next)
    );
    // The gateway behind the same unit is the new release's: it is restarted.
    assert!(
        titled(next.plan.steps.as_slice(), "Gateway")
            .lines
            .contains(&"~ restart the gateway: v1.2.0 is the release in use now".to_owned()),
        "{}",
        render::human(&next)
    );
    assert!(system.ran().iter().any(|command| command.program == "systemctl"
        && command.args == ["restart", "devbox-gateway.service"]));
    assert_eq!(
        pushed(&system),
        ("RELEASE='v1.2.0'".to_owned(), "FAKE devbox binary, next".to_owned())
    );
    let gateway = system.text("/etc/devbox/gateway.toml").unwrap();
    assert!(
        gateway.contains("devbox = \"/usr/local/lib/devbox/releases/v1.2.0/devbox\"\n"),
        "{gateway}"
    );

    // The next release comes while the VM sleeps, and `devbox update` asks `up` to leave it
    // asleep: the gateway is told to bring the release in at the next wake, and the VM is not
    // touched.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.status = "Stopped".to_owned();
        vm.stateful = true;
    });
    system.put("/usr/local/lib/devbox/current/devbox", "FAKE devbox binary, after that");
    devbox_tests::hosts::sums(&system);
    system
        .symlink(
            std::path::Path::new("releases/v1.3.0"),
            std::path::Path::new("/usr/local/lib/devbox/current"),
        )
        .unwrap();
    let asleep = UpOptions {
        keep_asleep: true,
        command: Some("moi devbox".to_owned()),
        ..UpOptions::default()
    };
    let mut kept = Keeps(Vec::new());
    let report = setup::up(&system, &asleep, &mut kept).unwrap();
    // The release line has its own before and after, and its undo is a whole command as the
    // embedder's user types it.
    let release = kept
        .0
        .iter()
        .find(|change| change.what.contains("from the gateway when it next wakes"))
        .unwrap_or_else(|| panic!("{:?}", kept.0));
    assert_eq!(release.transition(), "v1.2.0 → v1.3.0, when it next wakes");
    assert_eq!(release.undo.as_deref(), Some("`moi devbox update --release v1.2.0`"));
    for change in &kept.0 {
        let undo = change.undo.as_deref().unwrap_or_default();
        assert!(
            undo.starts_with("`moi devbox ") || undo.starts_with("none: "),
            "an undo that is not a whole command, or none and why: {change:?}"
        );
        assert!(!undo.contains("`devbox "), "{change:?}");
    }
    assert_eq!(
        titled(report.plan.steps.as_slice(), "Provision the devbox").lines,
        [
            "~ devbox sleeps: it gets devbox v1.3.0 from the gateway when it next wakes",
            "up to date: the devbox lets the gateway's SSH key in, from 10.77.0.1 only",
            "no GitHub token on this server: your repositories are not cloned or kept current. Run devbox up on a terminal to be asked for one, or sign in with `gh auth login`"
        ],
        "{}",
        render::human(&report)
    );
    system.incus(|incus| {
        let vm = &incus.instances["devbox"];
        assert_eq!((vm.status.as_str(), vm.stateful), ("Stopped", true), "the devbox was woken");
    });
    assert_eq!(
        pushed(&system),
        ("RELEASE='v1.2.0'".to_owned(), "FAKE devbox binary, next".to_owned())
    );
    let gateway = system.text("/etc/devbox/gateway.toml").unwrap();
    assert!(
        gateway.contains("devbox = \"/usr/local/lib/devbox/releases/v1.3.0/devbox\"\n"),
        "{gateway}"
    );
    let again = setup::up(&system, &asleep, &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));
}

/// A provision pushes no devbox when the VM has its release, so a `bin/devbox` left in the
/// bundle by a provision under another release would be what the installer finds, and that
/// release's devbox would go into the VM under this one's name.
/// Every provision empties the bundle first; and the devbox it does push has a marker beside it,
/// the release and the file's checksum, which is what the installer goes by
/// (`tests/rust/tests/suite/vm_bundle.rs`).
#[test]
fn a_provision_leaves_nothing_of_the_one_before_in_the_bundle() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let bundle = |system: &FakeSystem, path: &str| {
        system.incus(|incus| {
            incus.instances["devbox"]
                .files
                .get(&format!("/var/lib/devbox-install/{path}"))
                .map(|file| String::from_utf8_lossy(&file.data).into_owned())
        })
    };
    // The host's release went in, with what the installer checks it by.
    assert_eq!(bundle(&system, "bin/devbox").as_deref(), Some("FAKE devbox binary"));
    assert_eq!(
        bundle(&system, "bin/devbox.release"),
        Some(format!("v1.1.0 {}\n", devbox_core::sha256::hex(b"FAKE devbox binary")))
    );
    // Something an older release's provision left, which this one's installer still reads when
    // it is there.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        let file = vm.files["/var/lib/devbox-install/env"].clone();
        vm.files.insert("/var/lib/devbox-install/ntfy.toml".to_owned(), file);
    });

    // The VM has the host's release; one agent fewer installs again, and pushes no devbox.
    let fewer = UpOptions { no_agents: vec!["codex".to_owned()], ..UpOptions::default() };
    let report = setup::up(&system, &fewer, &mut Yes).unwrap();
    assert!(
        titled(report.plan.steps.as_slice(), "Provision the devbox").lines[0]
            .contains("devbox (v1.1.0, which is installed)"),
        "{}",
        render::human(&report)
    );
    assert_eq!(
        bundle(&system, "bin/devbox"),
        None,
        "the devbox of the provision before is still in the bundle"
    );
    assert_eq!(bundle(&system, "bin/devbox.release"), None);
    assert_eq!(
        bundle(&system, "ntfy.toml"),
        None,
        "a file of an earlier provision is still in the bundle"
    );
    assert!(bundle(&system, "install.sh").is_some() && bundle(&system, "env").is_some());
}

/// A VM may run another release's devbox under this one's name, and devbox's record cannot
/// tell: it only says what was installed. What the VM runs is read from it: `status` and
/// `doctor` say "the VM runs devbox X, the host Y" with the command that puts it right, and
/// that command, `up`, installs the host's release with the before it read.
#[test]
fn a_vm_that_runs_another_devbox_than_the_host_is_said_and_put_right_by_up() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    // The VM's devbox says it is another release than the one it is named.
    let says = |version: &'static str| {
        system.incus(move |incus| {
            incus.inside = Some(Box::new(move |command: &[String]| {
                let script = command.get(2).map_or("", String::as_str);
                if script.starts_with("id -u") {
                    return (0, "1000\n1000\n/home/dev\n".to_owned(), String::new());
                }
                let asked = script.contains("/.local/bin/devbox\" --version");
                (
                    0,
                    if asked { format!("devbox {version}\n") } else { String::new() },
                    String::new(),
                )
            }));
        });
    };
    says("1.0.0");
    let (_, status, _) = devbox(&system, &["status"]);
    assert!(
        status.contains("\n              ✗ the devbox runs devbox 1.0.0, the server 1.1.0: `devbox up` installs the server's in the devbox\n"),
        "{status}"
    );
    let (_, json, _) = devbox(&system, &["status", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["vm"]["devbox"], "1.0.0", "{json}");

    let mut kept = Keeps(Vec::new());
    let report = setup::up(&system, &UpOptions::default(), &mut kept).unwrap();
    let human = render::human(&report);
    assert!(
        titled(report.plan.steps.as_slice(), "Provision the devbox").lines[0]
            .contains("devbox (v1.1.0, as on this server)"),
        "{human}"
    );
    let install = kept
        .0
        .iter()
        .find(|change| change.what.starts_with("install as"))
        .unwrap_or_else(|| panic!("{:?}", kept.0));
    assert_eq!(
        install.transition(),
        "installed, with claude, codex, opencode; the devbox runs devbox 1.0.0 under the name v1.1.0 → installed again, with claude, codex, opencode and devbox v1.1.0"
    );
    let pushed = system.incus(|incus| {
        incus.instances["devbox"]
            .files
            .get("/var/lib/devbox-install/bin/devbox.release")
            .map(|file| String::from_utf8_lossy(&file.data).into_owned())
    });
    assert_eq!(
        pushed,
        Some(format!("v1.1.0 {}\n", devbox_core::sha256::hex(b"FAKE devbox binary")))
    );

    // A VM that says it runs the host's release is up to date, and nothing says otherwise.
    says("1.1.0");
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));
    let (_, status, _) = devbox(&system, &["status"]);
    assert!(!status.contains("the devbox runs devbox"), "{status}");
}

/// `up --cleanup off`, then `--cleanup on`, never installs the whole VM again or applies the
/// dotfiles again: the cleanup setting is no part of the install's fingerprint. Each setting
/// changes only what reads it: the cleanup's file in the VM. Its before is what devbox recorded
/// it wrote, and its undo is a whole command.
#[test]
fn switching_the_cleanup_writes_its_setting_in_the_vm_and_installs_nothing() {
    let system = dokploy();
    let first = UpOptions {
        dotfiles: Some("https://github.com/example/dotfiles".to_owned()),
        command: Some("moi devbox".to_owned()),
        ..fresh()
    };
    setup::up(&system, &first, &mut Yes).unwrap();
    let installs = |system: &FakeSystem| {
        system.incus(|incus| {
            let ran = &incus.instances["devbox"].executed;
            (
                ran.iter()
                    .filter(|(command, _)| command.iter().any(|word| word.ends_with("/install.sh")))
                    .count(),
                ran.iter()
                    .filter(|(command, _)| {
                        command.iter().any(|word| word.ends_with("/dotfiles.sh"))
                    })
                    .count(),
            )
        })
    };
    assert_eq!(installs(&system), (1, 1));

    for (flag, before, after, undo) in [
        (false, "on", "off", "`moi devbox up --cleanup on`"),
        (true, "off", "on", "`moi devbox up --cleanup off`"),
    ] {
        let options = UpOptions {
            cleanup: Some(flag),
            command: Some("moi devbox".to_owned()),
            ..UpOptions::default()
        };
        let mut kept = Keeps(Vec::new());
        let report = setup::up(&system, &options, &mut kept).unwrap();
        let human = render::human(&report);
        assert_eq!(installs(&system), (1, 1), "the devbox was installed again:\n{human}");
        let lines = &titled(report.plan.steps.as_slice(), "Provision the devbox").lines;
        assert!(
            lines.contains(&format!(
                "~ the cleanup after closed terminals in the devbox: {before} → {after}"
            )),
            "{human}"
        );
        assert!(!human.contains("+ install as") && !human.contains("+ clone "), "{human}");
        // The setting, where the VM's cleanup reads it.
        let wrote = system.incus(|incus| {
            incus.instances["devbox"]
                .executed
                .last()
                .map_or_else(String::new, |(command, _)| command.join(" "))
        });
        let written = system.incus(|incus| {
            incus.instances["devbox"]
                .executed
                .iter()
                .rev()
                .map(|(command, _)| command.join(" "))
                .find(|command| command.contains(".config/devbox/cleanup"))
        });
        let written = written
            .unwrap_or_else(|| panic!("nothing wrote the setting; the last command was {wrote}"));
        assert_eq!(written.contains("printf 'off"), !flag, "{written}");
        assert_eq!(written.contains("rm -f"), flag, "{written}");
        // Each change with what was there, read from devbox's record, and a whole undo.
        assert!(!kept.0.is_empty(), "{human}");
        for change in &kept.0 {
            assert_ne!(change.transition(), "not there → made", "{change:?}");
            let said = change.undo.as_deref().unwrap_or_default();
            assert_eq!(said, undo, "{change:?}");
        }
        let vm = kept
            .0
            .iter()
            .find(|change| change.what.contains("cleanup after closed terminals"))
            .unwrap_or_else(|| panic!("{:?}", kept.0));
        assert_eq!(vm.transition(), format!("{before} → {after}"));
        // And it is done: the same again changes nothing.
        let again = setup::up(&system, &options, &mut Yes).unwrap();
        assert_eq!(again.outcome, Outcome::Unchanged, "{}", render::human(&again));
        assert_eq!(installs(&system), (1, 1));
    }
}

/// The same for every other setting: no flag of `up` that is not about what is installed in the
/// VM installs it again. (`--metrics-key` and `--host-shell` have steps of their own, on the
/// host and for the agent only: `tests/rust/tests/suite/metrics.rs`, `host_shell.rs`.)
#[test]
fn a_setting_of_the_host_never_installs_the_vm_again() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let flags: [(&str, UpOptions); 4] = [
        ("--ssh-port", UpOptions { ssh_port: Some(2022), ..UpOptions::default() }),
        ("--http-port", UpOptions { http_port: Some(8099), ..UpOptions::default() }),
        ("--idle", UpOptions { idle: Some("45m".to_owned()), ..UpOptions::default() }),
        ("--cleanup", UpOptions { cleanup: Some(false), ..UpOptions::default() }),
    ];
    for (flag, options) in flags {
        let options = UpOptions { dry_run: true, ..options };
        let report = setup::up(&system, &options, &mut Yes)
            .unwrap_or_else(|error| panic!("{flag}: {error}"));
        let human = render::human(&report);
        assert!(!human.contains("+ install as") && !human.contains("+ clone "), "{flag}:\n{human}");
    }
}

/// Says yes, and keeps every change it is told of.
struct Keeps(Vec<devbox_core::talk::Change>);

impl devbox_core::setup::Confirm for Keeps {
    fn confirm(&mut self, _plan: &devbox_core::setup::Plan) -> bool {
        true
    }

    fn changed(&mut self, change: devbox_core::talk::Change) {
        self.0.push(change);
    }
}
