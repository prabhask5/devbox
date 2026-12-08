//! `devbox up` and `devbox down` on a machine that exists only in memory: what is planned
//! (golden files in `tests/fixtures/setup/`, rewritten with `UPDATE_GOLDEN=1`), what is done to
//! Incus and to the host's files, that doing it twice changes nothing, and that `down` puts
//! everything back.

use std::collections::BTreeMap;
use std::process::ExitCode;

use devbox_core::fake::{FakeInstance, FakeSystem};
use devbox_core::system::{Output, System};
use devbox_tests::hosts::{VM_FINE, dokploy, host};
use serde_json::{Value, json};

/// The anonymized adoption host: a hand-built VM that is running, starts with the host and
/// takes daily snapshots, a Traefik route straight to it, and firewall rules for two ports.
fn adoption() -> FakeSystem {
    let system = dokploy();
    let fixture = |name: &str| devbox_tests::read(&format!("tests/fixtures/hosts/adoption/{name}"));
    system.put("/etc/dokploy/traefik/dynamic/devbox.yml", fixture("devbox.yml"));
    system.put("/etc/host-firewall/rules4.txt", fixture("rules4.txt"));
    system.incus(|incus| {
        let vm = FakeInstance::stopped()
            .running()
            .config("limits.cpu", "3")
            .config("limits.memory", "5GiB")
            .config("boot.autostart", "true")
            .config("snapshots.schedule", "@daily")
            .config("snapshots.expiry", "7d")
            .device(
                "eth0",
                &[
                    ("ipv4.address", "10.77.0.10"),
                    ("name", "eth0"),
                    ("network", "incusbr0"),
                    ("type", "nic"),
                ],
            )
            .device(
                "root",
                &[("path", "/"), ("pool", "default"), ("size", "60GiB"), ("type", "disk")],
            );
        incus.instances.insert("devbox".to_owned(), vm);
    });
    system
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
const ADOPT: [&str; 4] = ["--adopt", "--domain", "example.com", "--kuma-monitor"];

#[test]
fn the_plan_for_a_fresh_host_with_dokploy() {
    let out = plan(&dokploy(), "plan-fresh.txt", &["--domain", "example.com"]);
    assert!(out.contains(" 4. Incus instance\n    + create devbox: images:ubuntu/26.04/cloud, 3 CPU, 5GiB memory, 60GiB disk, 10.77.0.10 on incusbr0"), "{out}");
}

#[test]
fn the_plan_for_adopting_a_host_that_runs_a_vm_already() {
    let mut args = ADOPT.to_vec();
    args.extend(["Devbox", "--dotfiles", "git@github.com:dev/dotfiles"]);
    let out = plan(&adoption(), "plan-adoption.txt", &args);
    for line in [
        "    devbox is kept, with its disk and everything on it; it is shut down for the change and started again:",
        "    ~ migration.stateful: (unset) → true",
        "    ~ boot.autostart: true → false",
        "    ~ root disk size.state: (unset) → 6GiB (room for 5GiB of memory)",
        "    ~ replace /etc/dokploy/traefik/dynamic/devbox.yml: code.example.com → http://172.18.0.1:8080 (what is there is saved for `devbox down`)",
        "    + host-firewall: allow tcp 2222 from anywhere, tcp 172.18.0.1:8080 from 172.18.0.0/16 in /etc/host-firewall/rules4.txt, applied with `systemctl restart host-firewall`",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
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
    // ufw with the rule an earlier devbox had: it is replaced.
    ufw.program("ufw", |command| match command.args.first().map(String::as_str) {
        Some("status") => devbox_tests::hosts::printed("Status: active\n"),
        Some("show") => devbox_tests::hosts::printed("Added user rules (see 'ufw status' for running firewall):\nufw route allow from 172.16.0.0/12 to 10.77.0.10 port 22,8080 proto tcp comment 'devbox: proxies to VM'\nufw allow 22/tcp\n"),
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

    let host_firewall = dokploy();
    host_firewall.put(
        "/etc/host-firewall/rules4.txt",
        "*filter\n:DOCKER-USER - [0:0]\n-A DOCKER-USER -i incusbr0 -d 10.0.0.0/8 -j DROP\nCOMMIT\n",
    );
    plan(&host_firewall, "plan-firewall-host-firewall.txt", &["--domain", "example.com"]);

    let out = plan(
        &adoption(),
        "plan-firewall-none.txt",
        &["--adopt", "--domain", "example.com", "--firewall", "none"],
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
    assert!(
        ask(&nobody, &["up", "--domain", "example.com", "--dry-run"])
            .starts_with("which user in the VM? Pass --user <name>")
    );
    assert_eq!(
        ask(&adoption(), &["up", "--domain", "example.com", "--dry-run"]),
        "an instance named devbox exists already. Pass --adopt to use it — its disk and everything on it are kept, only its Incus settings for sleeping change — or --instance <other name> to create a new one.\n"
    );
    assert_eq!(
        ask(&dokploy(), &["up", "--domain", "example.com", "--adopt", "--dry-run"]),
        "there is no instance devbox to adopt. Without --adopt, devbox up creates it.\n"
    );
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
        "the storage pool default has 3 GiB free, and saving the VM's memory on sleep needs 6GiB. Free some space or grow the pool, then run devbox up again.\n"
    );
    // Without a terminal and without files there are no passwords, and nothing is started.
    let (code, _, err) = devbox(&dokploy(), &["up", "--domain", "example.com", "--yes"]);
    assert_eq!(
        (code, err.as_str()),
        (
            ExitCode::from(2),
            "devbox up needs a password to wake the VM with: this host has none stored. Pass --wake-password-file <file>, or run without --yes to be asked for it.\n"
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
    assert!(out.contains("\nDone.\n\nYour devbox\n\n  Editor   https://code.example.com\n  SSH      devbox.example.com\n  Repos    not cloned or synced: there is no GitHub token. Run devbox up on a terminal to give one\n\n  A computer   sudo devbox ssh connect      one block to paste there: then `ssh devbox`\n  The phone    sudo devbox ssh keys pair    a QR code to scan: Rex's key goes in by itself\n\nsent a test push to https://ntfy.sh\n\nPushes to your phone go through ntfy. In the ntfy app, subscribe to:\n\n  https://ntfy.sh/devbox-"), "{out}");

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
            ("migration.stateful", "true")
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
            ("/var/lib/devbox-install/agents/AGENTS.md", 0o644),
            ("/var/lib/devbox-install/bin/devbox", 0o755),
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
            ("/var/lib/devbox-install/units/devbox-context.service", 0o644),
            ("/var/lib/devbox-install/units/devbox-context.timer", 0o644),
        ]);
        let text = |path: &str| String::from_utf8(vm.files[&format!("/var/lib/devbox-install/{path}")].data.clone()).unwrap();
        assert_eq!(text("env"), "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS='claude codex opencode'\nRELEASE='v2.0.0'\nREPO='prabhask5/devbox'\n");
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
    assert_eq!((system.files(), instance(&system, "devbox")), (before.0, before.1));
    // And without any option at all: what was set up is what is kept.
    let (_, out, _) = devbox(&system, &["up", "--yes"]);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");

    // Down: devbox's files are gone, the VM stays unless asked.
    let (code, out, err) = devbox(&system, &["down", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert_eq!(
        out,
        "ran systemctl disable --now devbox-gateway.service devbox-update.timer\nran userdel devbox-gateway\nremoved /etc/devbox/secrets.toml\nremoved /etc/devbox/devbox.toml\nremoved /etc/devbox/gateway.toml\nremoved /etc/devbox/ntfy.toml\nremoved /etc/systemd/system/devbox-gateway.service\nremoved /etc/systemd/system/devbox-update.service\nremoved /etc/systemd/system/devbox-update.timer\nremoved /etc/dokploy/traefik/dynamic/devbox.yml\nran systemctl daemon-reload\ntook the gateway's SSH key out of devbox\nkept the instance devbox, which `devbox up` created (delete it with `devbox down --destroy`)\n"
    );
    let left: Vec<String> =
        system.files().into_keys().filter(|path| path.starts_with("/etc/")).collect();
    // The computers that may log in stay, so that a later `up` brings SSH back as it was.
    assert_eq!(left, ["/etc/devbox/authorized_keys", "/etc/dokploy/traefik/dynamic/dokploy.yml"]);
    assert_eq!(
        devbox(&system, &["down", "--yes"]).1,
        "nothing to undo: `devbox up` has not changed this host\n"
    );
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
    assert!(let_in, "the gateway's key is not in the VM");
}

#[test]
fn one_up_makes_the_gateways_keys_and_puts_them_to_use() {
    for (system, options) in [(dokploy(), vec![]), (adoption(), vec!["--adopt"])] {
        assert_eq!(system.text("/var/lib/devbox/gateway/ssh/upstream_ed25519_key"), None);
        let mut args = vec!["up"];
        args.extend(FRESH);
        args.extend(options);
        args.push("--yes");
        let (code, out, err) = devbox(&system, &args);
        assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
        assert_ssh_is_set_up(&system);
        let (_, out, _) = devbox(&system, &args);
        assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
    }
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
    assert!(out.contains("~ write the VM's SSH host key into /etc/devbox/gateway.toml"), "{out}");
    assert_ssh_is_set_up(&system);
    let (_, out, _) = devbox(&system, &args);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
}

#[test]
fn down_can_delete_the_vm_that_up_created() {
    let system = dokploy();
    let mut args = vec!["up"];
    args.extend(FRESH);
    args.push("--yes");
    assert_eq!(devbox(&system, &args).0, ExitCode::SUCCESS);
    let (_, out, _) = devbox(&system, &["down", "--destroy", "--yes"]);
    assert!(out.ends_with("deleted the instance devbox\n"), "{out}");
    assert!(system.incus(|incus| incus.instances.is_empty()));
}

#[test]
fn adopting_changes_only_what_sleeping_needs_and_down_puts_every_byte_back() {
    let system = adoption();
    let before_files = system.files();
    let before_instance = instance(&system, "devbox");
    let mut args = vec!["up"];
    args.extend(ADOPT);
    args.extend(["Devbox", "--wake-password-file", "/run/secrets/wake", "--yes"]);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");

    // Incus: what was there stays (limits, the address), three settings are what sleeping
    // needs, and the daily snapshots stop (ARCHITECTURE.md § Setup, snapshots).
    let (config, devices) = instance(&system, "devbox");
    assert_eq!(
        config,
        BTreeMap::from([
            ("boot.autostart".to_owned(), "false".to_owned()),
            ("limits.cpu".to_owned(), "3".to_owned()),
            ("limits.memory".to_owned(), "5GiB".to_owned()),
            ("migration.stateful".to_owned(), "true".to_owned()),
            ("snapshots.expiry".to_owned(), "7d".to_owned()),
            ("snapshots.schedule".to_owned(), String::new()),
        ])
    );
    assert_eq!(
        devices["root"],
        json!({"path": "/", "pool": "default", "size": "60GiB", "size.state": "6GiB", "type": "disk"})
    );
    assert_eq!(devices["eth0"], before_instance.1["eth0"]);
    // Its snapshots stopped while it ran; then, as it was running, it was shut down for the
    // change and is running again.
    let asked = system.incus(|incus| incus.requests.clone());
    let changes: Vec<&String> =
        asked.iter().filter(|request| request.starts_with("PUT ")).collect();
    assert_eq!(
        changes,
        [
            "PUT /1.0/instances/devbox",
            "PUT /1.0/instances/devbox/state",
            "PUT /1.0/instances/devbox",
            "PUT /1.0/instances/devbox/state"
        ]
    );
    assert!(
        !asked
            .iter()
            .any(|request| request.starts_with("POST /1.0/instances")
                && !request.contains("/devbox/")),
        "the instance was not recreated"
    );
    assert_eq!(system.incus(|incus| incus.instances["devbox"].status.clone()), "Running");

    // The host: the route goes to the gateway and keeps its TLS setting. The firewall lets in
    // the gateway's ports, first in INPUT; the rule an earlier devbox had for containers to
    // reach the VM is gone, and nothing else changes.
    let files = system.files();
    golden("adoption-devbox.yml", &files["/etc/dokploy/traefik/dynamic/devbox.yml"].1);
    golden("adoption-rules4.txt", &files["/etc/host-firewall/rules4.txt"].1);
    // What was replaced is saved, with a manifest that says what was there.
    let manifest: Value =
        serde_json::from_str(&files["/var/lib/devbox/backup/20260921T141320Z/manifest.json"].1)
            .unwrap();
    assert_eq!(manifest["instance"]["config"]["boot.autostart"], "true");
    assert_eq!(
        files["/var/lib/devbox/backup/20260921T141320Z/files/etc/dokploy/traefik/dynamic/devbox.yml"].1,
        before_files["/etc/dokploy/traefik/dynamic/devbox.yml"].1
    );

    // A second run changes nothing and saves nothing more.
    let (_, out, _) = devbox(&system, &args);
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
    assert_eq!(system.files().len(), files.len());

    // Down: every file the host had is byte for byte what it was, with its mode; what devbox
    // made is gone; Incus has its configuration back.
    let ran_before = system.ran().len();
    let (code, out, err) = devbox(&system, &["down", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("adoption-down.txt", &out);
    let after: BTreeMap<String, (u32, String)> = system
        .files()
        .into_iter()
        .filter(|(path, _)| {
            // What is kept on purpose: the gateway's state and the computers that may log in.
            !path.starts_with("/var/lib/devbox/backup/")
                && !path.starts_with("/var/lib/devbox/gateway/")
                && path != "/etc/devbox/authorized_keys"
        })
        .collect();
    let before: BTreeMap<String, (u32, String)> = before_files
        .clone()
        .into_iter()
        .filter(|(path, _)| !path.starts_with("/var/lib/devbox/gateway/"))
        .collect();
    assert_eq!(after, before);
    assert_eq!(instance(&system, "devbox"), before_instance);
    let ran: Vec<String> = system.ran()[ran_before..]
        .iter()
        .map(|command| format!("{} {}", command.program, command.args.join(" ")))
        .collect();
    assert!(ran.contains(&"systemctl restart host-firewall".to_owned()), "{ran:?}");
    assert_eq!(system.incus(|incus| incus.instances["devbox"].status.clone()), "Running");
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
    assert!(
        out.ends_with(
            " 2. Gateway user and keys\n 3. Secrets\n 4. Incus instance\n 5. Provision the VM\n"
        ),
        "{out}"
    );
    assert_eq!(
        err,
        "\ndevbox up stopped: installing into the VM failed (exit code 100). The end of what it printed:\n== packages\nE: Unable to locate package ripgrep\nFix what it complains about and run `devbox up` again; what is installed already is not installed twice.\n"
    );
    // What was done stays done and is saved for `down`; the next run starts where this one stopped.
    assert!(system.files().contains_key("/etc/devbox/secrets.toml"));
    let (_, plan, _) = devbox(&system, &["up", "--domain", "example.com", "--adopt", "--dry-run"]);
    assert!(plan.contains(" 3. Gateway user and keys\n    up to date: the user devbox-gateway\n 4. Secrets\n    up to date: /etc/devbox/secrets.toml\n 5. Incus instance\n    up to date: devbox (running, 5GiB memory, 10.77.0.10)\n 6. Provision the VM\n    + install as dev in devbox"), "{plan}");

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
        assert_eq!(as_user, ["if [ -d dotfiles/.git ]; then git -C dotfiles fetch --quiet && git -C dotfiles merge --quiet --ff-only '@{u}' >&2 || echo devbox-dotfiles-not-updated; else git clone --quiet 'git@github.com:dev/dotfiles' dotfiles; fi", "mkdir -p \"$HOME/.config/devbox\""]);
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
    let mut again = args.clone();
    again.push("--adopt");
    let (code, out, err) = devbox(&system, &again);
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
fn dotfiles_that_could_not_be_updated_are_applied_and_the_owner_is_told() {
    let system = set_up();
    system.incus(|incus| {
        incus.inside = Some(Box::new(|command: &[String]| {
            let script = command.get(2).map_or_default(String::as_str);
            if script.starts_with("id -u") {
                (0, "1000\n1000\n/home/dev\n".to_owned(), String::new())
            } else if script.contains("ssh_host_ed25519_key.pub") {
                (0, "ssh-ed25519 AAAAFAKEVMHOSTKEY root@devbox\n".to_owned(), String::new())
            } else if script.contains("dotfiles/.git") {
                let why = "fatal: Not possible to fast-forward,\n aborting.\n";
                (0, "devbox-dotfiles-not-updated\n".to_owned(), why.to_owned())
            } else {
                (0, String::new(), String::new())
            }
        }));
    });
    let args = ["up", "--dotfiles", "git@github.com:dev/dotfiles", "--yes"];
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::SUCCESS, "{out}{err}");
    let said = "the dotfiles in the VM could not be updated, so what was there is applied: fatal: Not possible to fast-forward, aborting.";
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
        "devbox status: this host is not set up: /etc/devbox/devbox.toml is missing or not valid. Run `devbox up --domain <your domain>`; `devbox doctor` says what is wrong with a file that is there.\n"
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
    assert!(out.contains("  VM          devbox: asleep, its memory saved, 10.77.0.10\n"), "{out}");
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
fn doctor_checks_every_part_and_says_how_to_fix_what_fails() {
    let system = set_up();
    let (code, out, err) = devbox(&system, &["doctor"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    golden("doctor-healthy.txt", &out);
    let (code, out, _) = devbox(&system, &["doctor", "--json"]);
    assert_eq!(code, ExitCode::SUCCESS);
    golden("doctor-healthy.json", &out);

    // Things go wrong: the VM starts with the host again, the SSH host has no DNS record,
    // the dotfiles have work that is not pushed, the context timer is off, and agents have
    // neither their sign-ins, an author nor Docker.
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.config.insert("boot.autostart".to_owned(), "true".to_owned());
        incus.inside = Some(Box::new(|_: &[String]| {
            let report = VM_FINE
                .replace("dotfiles=0 0", "dotfiles=2 1")
                .replace("dotfiles_behind=0", "dotfiles_behind=3")
                .replace("agent_rules=yes", "agent_rules=no")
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
            "dotfiles-current",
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
    assert!(out.contains("  · Inside the VM: services, agents, sync, context, dotfiles — the VM is asleep: open the editor to wake it, then run `devbox doctor` again\n"), "{out}");

    // Nothing set up at all: the two things to start with.
    let (code, out, _) = devbox(&dokploy(), &["doctor"]);
    assert_eq!(code, ExitCode::from(1));
    assert!(out.contains("  ✗ The host config is valid — /etc/devbox/devbox.toml is missing\n      fix: run `devbox up --domain <your domain>`\n"), "{out}");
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
        "The password that wakes the VM is changed. Every device that was signed in has to sign in again.\n"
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

/// ARCHITECTURE.md § Setup: a host that ran devbox v1, its gateway a Dokploy app. `up` stops while that
/// app runs, saying what to do; once it is gone, it converts what v1 left in place: v1's config
/// is read (keys v2 has no use for are dropped), the gateway's wake history is kept and becomes
/// the new gateway's, and the route goes to the new gateway.
#[test]
fn a_v1_host_is_converted_in_place_once_its_dokploy_gateway_is_gone() {
    let system = adoption();
    system
        .put("/etc/devbox/devbox.toml", devbox_tests::read("tests/fixtures/hosts/v1/devbox.toml"));
    let history = r#"[{"kind":"restore","at":1789990000000,"ms":9400}]"#;
    system.put("/var/lib/devbox/gateway/history.json", history);
    system.set_owner_of("/var/lib/devbox/gateway/history.json", (65532, 65532));
    let running = std::sync::Arc::new(std::sync::Mutex::new(true));
    let container = std::sync::Arc::clone(&running);
    system.program("docker", move |command| {
        // v1's check alone: `docker ps --filter name=^devbox-gateway$`.
        (command.args.get(1).map(String::as_str) == Some("--filter")).then(|| {
            let names = if *container.lock().unwrap() { "devbox-gateway\n" } else { "" };
            devbox_tests::hosts::printed(names)
        })?
    });
    let args = ["up", "--wake-password-file", "/run/secrets/wake", "--yes"];

    let before = system.files();
    let (code, out, err) = devbox(&system, &args);
    assert_eq!(code, ExitCode::from(devbox_cli::EXIT_FAILED), "{out}");
    assert!(
        err.contains("  ✗ devbox v1's gateway still runs (the Docker container devbox-gateway, a Dokploy app), and serves what this gateway takes over: delete that app in Dokploy"),
        "{err}"
    );
    assert_eq!(system.files(), before, "nothing changes while v1's gateway runs");

    *running.lock().unwrap() = false;
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let config = system.text("/etc/devbox/devbox.toml").unwrap();
    for gone in ["agents.example.com", "hub_port", "[deploy]", "devbox-gateway:8080"] {
        assert!(!config.contains(gone), "{gone} is still in:\n{config}");
    }
    assert!(config.contains("service_url = \"http://172.18.0.1:8080\"\n"), "{config}");
    assert_eq!(system.text("/var/lib/devbox/gateway/history.json").unwrap(), history);
    assert_eq!(system.owner("/var/lib/devbox/gateway/history.json"), Some((998, 997)));
    let route = system.text("/etc/dokploy/traefik/dynamic/devbox.yml").unwrap();
    assert!(route.contains("http://172.18.0.1:8080"), "{route}");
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
    let (code, line, _) = preflight(&on("dokploy"));
    assert_eq!(code, ExitCode::SUCCESS);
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
    // turn Traefik off does not count): the owner says which.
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
        "devbox up cannot start:\n  ✗ Traefik (the container proxy) is on more than one bridge network, each shared with as many of the containers it routes to: back (172.21.0.1), front (172.20.0.1). Pass --traefik-network <name> with the one the gateway should listen on.\n"
    );

    // Traefik on an overlay alone: the host has no address there.
    let (code, _, err) = preflight(&on("overlay-only"));
    assert_eq!(code, ExitCode::from(2));
    assert_eq!(
        err,
        "devbox up cannot start:\n  ✗ Traefik (the container dokploy-traefik) is on no bridge network (dokploy-network: overlay), and this host has an address only on a bridge network. Attach it to one: `docker network create devbox-traefik && docker network connect devbox-traefik dokploy-traefik`, then run devbox up again; or pass --traefik-network <name>, the bridge network your Traefik container is on.\n"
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
    for path in ["current/devbox", "current/devbox-gateway", "current"] {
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
    assert!(out.contains("devbox (v1.2.3, as on this host)"), "{out}");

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
    assert!(!out.contains("Repos    not cloned"), "{out}");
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
    assert!(out.contains("\n  Repos    not cloned or synced: there is no GitHub token. Run devbox up on a terminal to give one\n"), "{out}");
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
        assert!(question.is_some_and(|question| question.contains(why)), "{why}");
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

/// ARCHITECTURE.md § Setup, snapshots: before changing a VM that was there, `up` snapshots it.
/// The snapshot stays until a later `up` or `update` succeeds after the VM has woken, and stays
/// when that run fails.
#[test]
fn an_existing_vm_is_snapshotted_before_it_is_changed() {
    let system = adoption();
    let mut args = vec!["up"];
    args.extend(ADOPT);
    args.extend(["Devbox", "--wake-password-file", "/run/secrets/wake", "--yes"]);
    let (code, out, err) = devbox(&system, &args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let snapshot = "devbox-before-up-20260921-141320";
    let snapshots = |system: &FakeSystem| {
        system
            .incus(|incus| incus.instances["devbox"].snapshots.keys().cloned().collect::<Vec<_>>())
    };
    assert_eq!(snapshots(&system), [snapshot]);
    // Taken before anything else in Incus changed.
    let asked = system.incus(|incus| incus.requests.clone());
    let first_change = asked.iter().position(|request| !request.starts_with("GET ")).unwrap();
    assert_eq!(asked[first_change], "POST /1.0/instances/devbox/snapshots");

    // Not woken since: kept, and not taken again.
    let (_, out, _) = devbox(&system, &["up", "--dry-run"]);
    assert!(!out.contains("delete the snapshot"), "{out}");
    let (code, _, _) = devbox(&system, &["up", "--no-agents", "codex", "--yes"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(snapshots(&system), [snapshot]);

    // Woken since, and the next run fails: kept.
    let later = 1_790_000_000_000_i64 + 60_000;
    system.put(
        "/var/lib/devbox/gateway/history.json",
        format!(r#"[{{"kind":"restore","at":{later},"total":9400,"phases":{{}}}}]"#),
    );
    system.program("curl", |command| {
        command
            .args
            .last()
            .is_some_and(|url| url == "https://code.example.com/__devbox/health")
            .then(|| devbox_tests::hosts::failed(7, "curl: (7) Failed to connect\n"))
            .flatten()
    });
    let (code, out, _) = devbox(&system, &["up", "--dry-run"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(out.contains(&format!("    - delete the snapshot {snapshot}, taken before an earlier devbox up: the VM has woken since\n")), "{out}");
    let (code, _, _) = devbox(&system, &["up", "--yes"]);
    assert_eq!(code, ExitCode::from(devbox_cli::EXIT_FAILED));
    assert_eq!(snapshots(&system), [snapshot]);

    // It succeeds: the snapshot is deleted, and so is devbox's note of it.
    system.program("curl", |command| {
        command
            .args
            .last()
            .is_some_and(|url| url == "https://code.example.com/__devbox/health")
            .then(|| devbox_tests::hosts::printed(devbox_tests::hosts::HEALTH_OK))
            .flatten()
    });
    let (code, out, err) = devbox(&system, &["up", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(snapshots(&system), Vec::<String>::new());
    assert!(!system.files().contains_key("/var/lib/devbox/pre-up-snapshot.json"));

    // --no-snapshot takes none.
    let unsnapped = adoption();
    let mut args = vec!["up"];
    args.extend(ADOPT);
    args.extend(["Devbox", "--wake-password-file", "/run/secrets/wake", "--no-snapshot", "--yes"]);
    let (code, _, _) = devbox(&unsnapped, &args);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(snapshots(&unsnapped), Vec::<String>::new());
}

/// ARCHITECTURE.md § Setup, snapshots: an adopted VM's scheduled snapshots stop once the plan
/// is agreed to; those there are kept, with the command that deletes them.
#[test]
fn an_adopted_vms_snapshot_schedule_stops_when_agreed_to() {
    let scheduled = || {
        let system = adoption();
        system.incus(|incus| {
            let vm = incus.instances.get_mut("devbox").unwrap();
            for (name, day) in [("snap0", 19), ("snap1", 20)] {
                vm.snapshots.insert(name.to_owned(), (format!("2026-09-{day}T00:00:00Z"), 3 << 29));
            }
        });
        system
    };
    let schedule = |system: &FakeSystem| {
        system.incus(|incus| incus.instances["devbox"].config["snapshots.schedule"].clone())
    };
    let mut args = vec!["up"];
    args.extend(ADOPT);
    args.extend(["Devbox", "--wake-password-file", "/run/secrets/wake"]);

    // Declined: nothing changes.
    let declined = scheduled();
    terminal(&declined, &[("Apply?", "n")]);
    let (code, out, _) = devbox(&declined, &args);
    assert_eq!(code, ExitCode::SUCCESS);
    for line in [
        "    ~ stop the schedule @daily; 2 existing scheduled snapshots (3.0 GiB) kept\n",
        "      to free their space: for s in snap0 snap1; do incus snapshot delete devbox \"$s\"; done\n",
        "Nothing was changed.\n",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    assert_eq!(schedule(&declined), "@daily");

    // Agreed to: the schedule stops, and the snapshots that are there stay.
    let agreed = scheduled();
    let mut yes = args.clone();
    yes.push("--yes");
    let (code, out, err) = devbox(&agreed, &yes);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert_eq!(schedule(&agreed), "");
    let names = agreed
        .incus(|incus| incus.instances["devbox"].snapshots.keys().cloned().collect::<Vec<_>>());
    assert_eq!(names, ["devbox-before-up-20260921-141320", "snap0", "snap1"]);
    // doctor says what there is.
    let (_, out, _) = devbox(&agreed, &["doctor"]);
    assert!(out.contains("  ✓ Its snapshots — 3 (3.0 GiB), none scheduled\n"), "{out}");
    // down puts the schedule back.
    assert_eq!(devbox(&agreed, &["down", "--yes"]).0, ExitCode::SUCCESS);
    assert_eq!(schedule(&agreed), "@daily");

    // --keep-snapshot-schedule leaves it alone.
    let kept = scheduled();
    let mut keep = yes.clone();
    keep.push("--keep-snapshot-schedule");
    let (code, out, _) = devbox(&kept, &keep);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(!out.contains("stop the schedule"), "{out}");
    assert_eq!(schedule(&kept), "@daily");
}
