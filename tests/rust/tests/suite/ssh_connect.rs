//! `devbox ssh connect`, `devbox ssh keys pair` and `devbox ssh keys add -`: setting up a
//! computer with one paste, and letting the phone in without moving its key by hand.
//!
//! The block `connect` prints is run by the real `sh` in a temporary home, with a stand-in for
//! `ssh`; the real `ssh -G` reads the configuration it wrote.

use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::fake::FakeSystem;
use devbox_core::setup::ssh::{self, SshOptions};
use devbox_core::system::System;
use devbox_tests::hosts::dokploy;
use devbox_tests::sandbox::TempDir;

/// A host that `devbox up` set up: its config, and the gateway's keys.
fn set_up() -> FakeSystem {
    let system = dokploy();
    system.set_now(UNIX_EPOCH + Duration::from_secs(1_790_000_000));
    system.put("/etc/devbox/devbox.toml", devbox_tests::read("tests/fixtures/setup/devbox.toml"));
    system.put(
        "/var/lib/devbox/gateway/ssh/host_ed25519_key.pub",
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY devbox-gateway host key\n",
    );
    // The group the gateway runs in, which may read what it is given.
    system.prints("getent", "devbox-gateway:x:997:\n");
    system.prints("qrencode", "█▀▀▀█ FAKE QR\n");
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

/// A computer: a home, and an `ssh` that answers as `answer` says (`ok`, or what it prints
/// when it fails).
struct Computer {
    home: TempDir,
    bin: TempDir,
}

impl Computer {
    fn new(answer: &str) -> Self {
        let (home, bin) = (TempDir::new(), TempDir::new());
        let fake = bin.path().join("ssh");
        let script = if answer == "ok" {
            "#!/bin/sh\nexit 0\n".to_owned()
        } else {
            format!("#!/bin/sh\necho '{answer}' >&2\nexit 255\n")
        };
        std::fs::write(&fake, script).unwrap();
        Command::new("chmod").arg("755").arg(&fake).status().unwrap();
        Self { home, bin }
    }

    /// Pastes the block into `sh`: its status, what it printed and what it said.
    fn paste(&self, block: &str) -> (bool, String, String) {
        let path = format!("{}:/usr/bin:/bin", self.bin.path().display());
        let output = Command::new("sh")
            .args(["-c", block])
            .env_clear()
            .env("HOME", self.home.path())
            .env("PATH", path)
            .output()
            .unwrap();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (output.status.success(), text(&output.stdout), text(&output.stderr))
    }

    fn file(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.home.path().join(".ssh").join(name)).ok()
    }

    /// What the real OpenSSH makes of the config for `host`, without connecting.
    fn resolved(&self, host: &str) -> String {
        let config = self.home.path().join(".ssh/config");
        let output =
            Command::new("ssh").arg("-G").arg("-F").arg(&config).arg(host).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    }
}

fn block(system: &FakeSystem, args: &[&str]) -> String {
    let mut all = vec!["ssh", "connect", "--json"];
    all.extend(args);
    let (code, out, err) = devbox(system, &all);
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    report["script"].as_str().unwrap().to_owned()
}

const OWN_CONFIG: &str = "# mine\nConnectionAttempts 7\nServerAliveCountMax 7\nSendEnv MINE\n\nHost build\n  HostName build.example.com\n  User dev\n";

#[test]
fn one_paste_sets_up_a_computer_and_pasting_again_changes_nothing() {
    let system = set_up();
    let (code, out, err) = devbox(&system, &["ssh", "connect"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    golden("ssh-connect.txt", &out);
    let (_, json, _) = devbox(&system, &["ssh", "connect", "--json"]);
    golden("ssh-connect.json", &json);

    let computer = Computer::new("ok");
    std::fs::create_dir_all(computer.home.path().join(".ssh")).unwrap();
    std::fs::write(computer.home.path().join(".ssh/config"), OWN_CONFIG).unwrap();
    let pasted = block(&system, &[]);
    assert_eq!(computer.paste(&pasted), (true, "ok\n".to_owned(), String::new()));
    assert_eq!(
        computer.file("known_hosts_devbox").unwrap(),
        "devbox.example.com ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY\n"
    );
    let config = computer.file("config").unwrap();
    assert_eq!(
        config,
        format!(
            "# >>> devbox devbox\nHost devbox\n  HostName devbox.example.com\n  Port 22\n  User dev\n  UserKnownHostsFile ~/.ssh/known_hosts_devbox\n  StrictHostKeyChecking yes\n  ConnectTimeout 15\n  ServerAliveInterval 15\n  ServerAliveCountMax 3\n  SendEnv COLORTERM\nMatch all\n# <<< devbox devbox\n{OWN_CONFIG}"
        )
    );
    assert_eq!(computer.file("config.before-devbox").unwrap(), OWN_CONFIG, "backed up first");

    // OpenSSH reads it as meant: devbox gets its block, and the lines that were at the top
    // still apply to every host.
    let devbox_host = computer.resolved("devbox");
    for line in [
        "hostname devbox.example.com\n",
        "port 22\n",
        "user dev\n",
        "stricthostkeychecking true\n",
        "connecttimeout 15\n",
        "serveraliveinterval 15\n",
        "serveralivecountmax 3\n",
        "sendenv COLORTERM\n",
        "sendenv MINE\n",
        "connectionattempts 7\n",
    ] {
        assert!(devbox_host.contains(line), "ssh -G devbox lacks {line:?}:\n{devbox_host}");
    }
    let build = computer.resolved("build");
    assert!(
        build.contains("hostname build.example.com\n") && build.contains("serveralivecountmax 7\n"),
        "{build}"
    );
    assert!(
        !build.contains("serveraliveinterval 15\n") && !build.contains("sendenv COLORTERM\n"),
        "devbox's block leaked to another host:\n{build}"
    );

    // Again: nothing changes, and the backup stays the file from before the first change.
    assert!(computer.paste(&pasted).0);
    assert_eq!(computer.file("config").unwrap(), config);
    assert!(computer.file("config.devbox-new").is_none());
    assert_eq!(computer.file("config.before-devbox").unwrap(), OWN_CONFIG);

    // The undo is a block to paste too, which takes out exactly what the first one added and
    // says so; pasted again, it changes nothing.
    let (_, json, _) = devbox(&system, &["ssh", "connect", "--json"]);
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    let undo = report["undo"].as_str().unwrap();
    let (ok, said, err) = computer.paste(undo);
    assert!(ok, "{err}");
    assert_eq!(
        said,
        "took the Host devbox block out of ~/.ssh/config\ndeleted ~/.ssh/known_hosts_devbox\nssh devbox is undone on this computer\n"
    );
    assert_eq!(computer.file("config").unwrap(), OWN_CONFIG, "the user's own lines stay");
    assert!(computer.file("known_hosts_devbox").is_none());
    assert_eq!(
        computer.paste(undo),
        (true, "ssh devbox is undone on this computer\n".to_owned(), String::new())
    );
    assert_eq!(computer.file("config").unwrap(), OWN_CONFIG);
}

#[test]
fn a_block_from_before_is_replaced_and_the_port_can_be_another() {
    let system = set_up();
    let computer = Computer::new("ok");
    assert!(computer.paste(&block(&system, &[])).0);
    // The router forwards 443 to the gateway.
    assert!(computer.paste(&block(&system, &["--port", "443"])).0);
    let config = computer.file("config").unwrap();
    assert_eq!(config.matches("# >>> devbox devbox\n").count(), 1, "{config}");
    assert!(config.contains("  Port 443\n") && !config.contains("  Port 22\n"), "{config}");
    assert_eq!(
        computer.file("known_hosts_devbox").unwrap(),
        "[devbox.example.com]:443 ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY\n"
    );
    // A config that was empty is not backed up, and neither is one with only devbox's blocks.
    assert!(computer.file("config.before-devbox").is_none());
    assert!(computer.resolved("devbox").contains("port 443\n"));

    // Another name is another block, next to the first.
    assert!(computer.paste(&block(&system, &["--name", "box"])).0);
    let config = computer.file("config").unwrap();
    assert!(
        config.starts_with("# >>> devbox box\nHost box\n")
            && config.contains("# >>> devbox devbox\n"),
        "{config}"
    );
    assert!(computer.file("known_hosts_box").is_some());

    // A name that cannot go into a configuration is refused.
    let (code, _, err) = devbox(&system, &["ssh", "connect", "--name", "a b"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("--name `a b` cannot go into an SSH configuration"), "{err}");
}

#[test]
fn a_computer_whose_key_is_not_let_in_is_told_what_to_do() {
    let system = set_up();
    let computer = Computer::new("dev@devbox.example.com: Permission denied (publickey).");
    // A computer with no key in its agent and none in a file, as a Mac after a restart, is told
    // of the agent, never to paste a file it does not have.
    let (ok, _, err) = computer.paste(&block(&system, &[]));
    assert!(!ok);
    assert!(err.contains("The agent has no key for this: put the key back in the agent"), "{err}");
    assert!(!err.contains("devbox ssh keys add"), "{err}");
    // One with a key of its own, which the gateway does not let in.
    std::fs::write(
        computer.home.path().join(".ssh/id_ed25519.pub"),
        "ssh-ed25519 AAAAFAKEFAKE dev@laptop\n",
    )
    .unwrap();
    let (ok, out, err) = computer.paste(&block(&system, &[]));
    assert!(!ok);
    assert_eq!(out, "");
    assert!(
        err.contains(
            "ssh devbox did not work: dev@devbox.example.com: Permission denied (publickey)."
        ),
        "{err}"
    );
    assert!(err.contains("on the server, run `devbox ssh keys add -` and paste"), "{err}");
    // The configuration is written all the same.
    assert!(computer.file("config").unwrap().contains("Host devbox\n"));

    // Before the gateway has made its host key there is nothing to pin.
    system.remove_file(Path::new("/var/lib/devbox/gateway/ssh/host_ed25519_key.pub")).unwrap();
    let (code, _, err) = devbox(&system, &["ssh", "connect"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("host_ed25519_key.pub is missing"), "{err}");
}

#[test]
fn a_key_is_added_from_standard_input() {
    let system = set_up();
    system.put("/dev/stdin", "ssh-ed25519 AAAAipadFAKEFAKE copied on the phone\n");
    let (code, out, err) = devbox(&system, &["ssh", "keys", "add", "-", "--name", "ipad"]);
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(
        err,
        "Reading the public key from standard input: paste it, then Enter and Ctrl-D.\n"
    );
    assert_eq!(
        out,
        "Added ipad (ED25519 SHA256:ipadFAKEFAKE). It can log in now: ssh devbox\n\n\
         What changed in this run (1 change):\n  This server\n    \
         - SSH key ipad (SHA256:ipadFAKEFAKE): not let in → let in, reaching\n      \
         devbox; because you added it with `devbox ssh keys add`; undo: `devbox\n      \
         ssh keys remove SHA256:ipadFAKEFAKE`\n\
         Every change is kept: `devbox log` shows them again, with what made each.\n"
    );
    assert!(
        system
            .text("/etc/devbox/authorized_keys")
            .unwrap()
            .contains("ssh-ed25519 AAAAipadFAKEFAKE ipad paired 2026-09-21\n")
    );

    system.put("/dev/stdin", "SHA256:ipadFAKEFAKE\n");
    let (code, _, err) = devbox(&system, &["ssh", "keys", "add", "-"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("that is a key's fingerprint, not the key"), "{err}");
}

#[test]
fn the_phone_is_let_in_through_a_link_that_works_once() {
    let system = set_up();
    let options = SshOptions::default();
    let link = ssh::pair(&system, &options, "phone").unwrap();
    let token = link.url.strip_prefix("https://code.example.com/__devbox/pair/").unwrap();
    assert_eq!(token.len(), 48);
    assert_eq!(link.qr.as_deref(), Some("█▀▀▀█ FAKE QR"));

    // What the gateway reads: the token's hash, never the token; the shape of the contract.
    let written = system.text("/etc/devbox/pair.json").unwrap();
    assert!(!written.contains(token));
    let request: serde_json::Value = serde_json::from_str(&written).unwrap();
    let contract: serde_json::Value =
        serde_json::from_str(&devbox_tests::read("tests/fixtures/contracts/pair.request.json"))
            .unwrap();
    let keys =
        |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&request), keys(&contract));
    let hash = devbox_core::sha256::hex(token.as_bytes());
    assert_eq!(request["tokenSha256"], hash.as_str());
    assert_eq!(request["name"], "phone");
    assert_eq!(request["expires"], 1_790_000_600_000_i64);
    assert_eq!(system.files()["/etc/devbox/pair.json"].0, 0o640);
    assert_eq!(
        system.owner("/etc/devbox/pair.json"),
        Some((0, 997)),
        "root's, readable by the gateway"
    );

    // The gateway wrote what the phone sent (the shape of the contract), for this link.
    let received = devbox_tests::read("tests/fixtures/contracts/pair.received.json")
        .replace("c9abc2db0e06a6d3231f703c00ff593d02cf167dfbc91928cc254d789cfdfdf8", &hash)
        .replace(
            "AAAAC3NzaC1lZDI1NTE5AAAAIHm1Vi6P5lT5QHixEuipi6eQH4U65pW+1+DjkQutBJZk",
            "AAAAphoneFAKEFAKE",
        );
    system.put("/var/lib/devbox/gateway/pair-received.json", &received);
    let change = ssh::pair_wait(&system, &options, &link).unwrap();
    assert_eq!((change.change.as_str(), change.keys[0].name.as_str()), ("added", "phone"));
    assert!(
        system
            .text("/etc/devbox/authorized_keys")
            .unwrap()
            .contains("ssh-ed25519 AAAAphoneFAKEFAKE phone paired 2026-09-21\n")
    );
    assert!(system.text("/etc/devbox/pair.json").is_none(), "the link is spent");
    assert!(system.text("/var/lib/devbox/gateway/pair-received.json").is_none());
}

#[test]
fn a_pairing_link_expires_and_ignores_what_another_link_brought() {
    let system = set_up();
    let options = SshOptions::default();
    let first = ssh::pair(&system, &options, "phone").unwrap();
    let second = ssh::pair(&system, &options, "phone").unwrap();
    assert_ne!(first.url, second.url, "a new link replaces the one before");
    // A key that came through the first link is not the second's.
    let old = devbox_core::sha256::hex(first.url.rsplit('/').next().unwrap().as_bytes());
    system.put(
        "/var/lib/devbox/gateway/pair-received.json",
        format!(r#"{{"v":1,"tokenSha256":"{old}","key":"ssh-ed25519 AAAAoldFAKE","fingerprint":"SHA256:oldFAKE","at":1}}"#),
    );
    let error = ssh::pair_wait(&system, &options, &second).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the pairing link expired before a key came: run `devbox pair` again."
    );
    assert!(
        !system.text("/etc/devbox/authorized_keys").unwrap_or_default().contains("AAAAoldFAKE")
    );
    assert!(system.text("/etc/devbox/pair.json").is_none());

    // The command shows the link and the code, then says the link expired.
    let (code, out, err) = devbox(&system, &["ssh", "keys", "pair", "--name", "Ada's iPhone"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(
        out.contains("  1. Open the phone's Camera app and point it at the code below")
            && out.contains("\n     https://code.example.com/__devbox/pair/")
            && out
                .replace(char::is_whitespace, "")
                .contains("devboxletsitinasAda'siPhone,oritkeepsitsnameifitisletinalready"),
        "{out}"
    );
    assert!(out.contains("█▀▀▀█ FAKE QR"), "{out}");
    assert_eq!(
        err,
        "devbox pair: the pairing link expired before a key came: run `devbox pair` again.\n"
    );
}
