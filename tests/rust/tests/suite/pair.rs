//! `devbox pair`: one command lets a device in, everywhere it should go; `devbox ssh keys` says
//! where each key may go and `remove` asks which lists to take it from; `devbox ssh unban` lifts
//! the gateway's ban of an address. The gateway is stood in for: what it writes appears while the
//! command waits ([`FakeSystem::meanwhile`]), and `devbox-gateway probe-key` answers as the
//! contract fixtures do.

use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::fake::FakeSystem;
use devbox_core::setup::pair::{self, Entry, Reach};
use devbox_core::setup::ssh::KeyList;
use devbox_core::system::System;
use devbox_tests::hosts::{dokploy, printed};
use devbox_tests::sandbox::TempDir;

const GATEWAY: &str = "/usr/local/lib/devbox/current/devbox-gateway";
const PHONE_KEY: &str = "ssh-ed25519 AAAAphoneFAKEFAKE";
const HOST_SHELL: &str = "\n[host_shell]\naddress = \"127.0.0.1:22\"\nssh_host_key = \"ssh-ed25519 AAAAFAKESSHDKEY\"\nuser = \"dev\"\n";

/// A host that `devbox up` set up, with the host shell on when `host_shell`.
fn set_up(host_shell: bool) -> FakeSystem {
    let system = dokploy();
    system.set_now(UNIX_EPOCH + Duration::from_secs(1_790_000_000));
    let mut config = devbox_tests::read("tests/fixtures/setup/devbox.toml");
    if host_shell {
        config.push_str(HOST_SHELL);
    }
    system.put("/etc/devbox/devbox.toml", config);
    system.put("/etc/hostname", "homeserver\n");
    system.put(
        "/var/lib/devbox/gateway/ssh/host_ed25519_key.pub",
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY devbox-gateway host key\n",
    );
    system.prints("getent", "devbox-gateway:x:997:\n");
    system.prints("qrencode", "█▀▀▀█ FAKE QR\n");
    system
}

/// The gateway, as far as pairing goes: the device sends `key` once the link is open, the
/// gateway lets in the users in `accepts`, and the device logs in once its key is let in.
fn gateway(
    system: &FakeSystem,
    key: &'static str,
    accepts: &'static [&'static str],
) -> Arc<Mutex<Vec<String>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    system.program(GATEWAY, move |command| {
        let after = |flag: &str| command.args.iter().skip_while(|arg| *arg != flag).nth(1).cloned();
        let user = after("--user")?;
        seen.lock().unwrap().push(format!("{user} {}", after("--key")?));
        let fixture = if accepts.contains(&user.as_str()) {
            "probe.accepted.json"
        } else {
            "probe.refused.json"
        };
        let answer = devbox_tests::read(&format!("tests/fixtures/contracts/{fixture}"))
            .replace("\"user\":\"host\"", &format!("\"user\":\"{user}\""))
            .replace("\"user\":\"dev\"", &format!("\"user\":\"{user}\""));
        printed(&answer)
    });
    system.meanwhile(move |system| {
        // The page posts the key once pair.json is there (the gateway writes what it brought).
        if let Some(request) = system.text("/etc/devbox/pair.json")
            && system.text("/var/lib/devbox/gateway/pair-received.json").is_none()
        {
            let request: serde_json::Value = serde_json::from_str(&request).unwrap();
            let received = serde_json::json!({"v": 1, "tokenSha256": request["tokenSha256"], "key": key, "fingerprint": "SHA256:phoneFAKEFAKE", "at": 0});
            system.put("/var/lib/devbox/gateway/pair-received.json", format!("{received}\n"));
        }
        // Then the device logs in, a minute after its key is in.
        let lists = [system.text("/etc/devbox/authorized_keys"), system.text("/etc/devbox/host_authorized_keys")];
        let now = system.now().duration_since(UNIX_EPOCH).unwrap().as_millis();
        if lists.iter().flatten().any(|list| list.contains(key)) && system.text("/var/lib/devbox/gateway/ssh/keys-used.json").is_none() {
            let at = now + 60_000;
            system.put(
                "/var/lib/devbox/gateway/ssh/keys-used.json",
                format!("{{\"v\":1,\"keys\":[{{\"fingerprint\":\"SHA256:phoneFAKEFAKE\",\"at\":{at}}}]}}\n"),
            );
        }
    });
    asked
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

/// Pairing "both": the key lands in both lists in one step, each entry is tested through the
/// gateway as the user Rex logs in as, and the first login is waited for.
#[test]
fn pairing_both_lets_the_key_into_both_lists_and_tests_each_entry() {
    let system = set_up(true);
    let asked = gateway(&system, PHONE_KEY, &["dev", "host"]);
    let (code, out, err) =
        devbox(&system, &["pair", "--to", "both", "--device", "phone", "--name", "phone"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");

    assert!(
        system
            .text("/etc/devbox/authorized_keys")
            .unwrap()
            .contains("ssh-ed25519 AAAAphoneFAKEFAKE phone paired 2026-09-21\n")
    );
    assert!(
        system
            .text("/etc/devbox/host_authorized_keys")
            .unwrap()
            .contains("ssh-ed25519 AAAAphoneFAKEFAKE phone paired 2026-09-21\n")
    );
    assert_eq!(*asked.lock().unwrap(), [format!("dev {PHONE_KEY}"), format!("host {PHONE_KEY}")]);
    for said in [
        "Rex's \"Pair via QR Code\": that one is for Rex's own servers.\n",
        "  2. In Rex, copy your key: Settings → Keys → the key → Copy Public Key.\n  3. Paste it on the page and send.\n",
        "Let in: phone (ED25519 SHA256:phoneFAKEFAKE), to the devbox (dev@), this server (host@).",
        "✓ Rex can reach: the devbox (dev@), this server (host@)\n",
        "  the devbox    ssh://dev@devbox.example.com:22\n",
        "  this server   ssh://host@devbox.example.com:22\n",
        "✓ phone logged in at 14:14 UTC. It is paired.\n",
    ] {
        assert!(out.contains(said), "{said:?} is not in:\n{out}");
    }
    // What the page shows once the key is in: both entries, as the gateway's contract has them.
    assert!(system.text("/etc/devbox/pair.json").is_none(), "the link is spent");

    // `devbox ssh keys` lists it once, with where it may go.
    let (_, keys, _) = devbox(&system, &["ssh", "keys"]);
    assert!(keys.contains("REACHES"), "{keys}");
    let line = keys.lines().find(|line| line.starts_with("phone")).unwrap();
    assert!(line.contains(" both "), "{line}");
    let (_, json, _) = devbox(&system, &["ssh", "keys", "--json"]);
    let listed: serde_json::Value = serde_json::from_str(&json).unwrap();
    let phone =
        listed["keys"].as_array().unwrap().iter().find(|key| key["name"] == "phone").unwrap();
    assert_eq!(phone["reaches"], serde_json::json!(["devbox", "server"]));
}

/// A key the gateway does not let in where it should is said so, with the command that says why.
#[test]
fn an_entry_the_gateway_refuses_is_said_so() {
    let system = set_up(true);
    gateway(&system, PHONE_KEY, &["dev"]);
    let (code, out, _) = devbox(&system, &["pair", "--to", "both", "--device", "phone"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(out.contains("✓ Rex can reach: the devbox (dev@)\n"), "{out}");
    assert!(out.contains("✗ The gateway does not let this key reach this server (host@): `devbox doctor` says why\n"), "{out}");

    // `doctor` asks the gateway about each key, for each entry it may use, and says which fail.
    let asked = gateway(&system, PHONE_KEY, &["dev"]);
    let (_, json, _) = devbox(&system, &["doctor", "--json"]);
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    let check = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| {
            check["title"] == "The key phone may reach the devbox (dev@), this server (host@)"
        })
        .unwrap_or_else(|| panic!("no check of the phone's key in:\n{json}"));
    assert_eq!(check["result"], "fail", "{check}");
    assert_eq!(check["detail"], "the gateway does not let it reach this server (host@)", "{check}");
    assert!(asked.lock().unwrap().contains(&format!("host {PHONE_KEY}")));
}

/// Without anyone to ask, and with the host shell off: the devbox only, from a phone. `ssh keys
/// pair` is another name for it.
#[test]
fn nobody_to_ask_pairs_a_phone_with_the_devbox() {
    let system = set_up(false);
    gateway(&system, PHONE_KEY, &["dev"]);
    let (code, out, _) = devbox(&system, &["ssh", "keys", "pair"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(system.text("/etc/devbox/authorized_keys").unwrap().contains(PHONE_KEY));
    assert!(system.text("/etc/devbox/host_authorized_keys").is_none());
    let request = system.ran().iter().any(|command| command.program == GATEWAY);
    assert!(request, "the entry was not tested");
    assert!(out.contains("✓ Rex can reach: the devbox (dev@)\n"), "{out}");
}

/// The questions say what each answer means, the server by its name and the user it logs in as.
#[test]
fn the_questions_say_what_each_answer_reaches() {
    let system = set_up(true);
    gateway(&system, PHONE_KEY, &["dev", "host"]);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let put = {
        let asked = Arc::clone(&asked);
        move |question: &str, _: bool| {
            asked.lock().unwrap().push(question.to_owned());
            Some(String::new())
        }
    };
    let front = devbox_core::commands::Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&put),
    };
    let mut out = Vec::new();
    devbox_core::commands::pair(
        &front,
        &devbox_core::commands::PairAsk::default(),
        &mut devbox_core::commands::NoExtras,
        false,
        &mut out,
    )
    .unwrap();
    let asked = asked.lock().unwrap().join("");
    assert!(asked.contains("What should this device reach?"), "{asked}");
    assert!(
        asked.contains(
            "  1. Devbox    dev@ in the devbox, where your code and agents are\n  2. Server    a shell on homeserver itself, as dev\n  3. Both      the two (Enter)\nNumber or name [3] "
        ),
        "{asked}"
    );
    assert!(
        asked.contains(
            "Which device?\n  1. Phone       a phone or tablet: its camera opens a link (Enter)\n  2. Computer    Rex on a Mac, Terminal or VS Code, which pastes one block\nNumber or name [1] "
        ),
        "{asked}"
    );
    assert!(!asked.contains("If yes") && !asked.contains("If no"), "{asked}");
    // Enter took the defaults: both, from a phone.
    assert!(system.text("/etc/devbox/host_authorized_keys").unwrap().contains(PHONE_KEY));
}

/// A key in both lists: `remove` asks which to take it from, and without a terminal takes it from
/// both; `--from` says.
#[test]
fn removing_a_key_in_both_lists_asks_where_from() {
    let system = set_up(true);
    for list in ["/etc/devbox/authorized_keys", "/etc/devbox/host_authorized_keys"] {
        system.put(list, "ssh-ed25519 AAAAphoneFAKEFAKE phone paired 2026-09-21\n");
    }
    let (code, out, _) = devbox(&system, &["ssh", "keys", "remove", "phone", "--from", "server"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(
        out.starts_with(
            "Removed phone (ED25519 SHA256:phoneFAKEFAKE) from this server. Connections that came in with it are closed within two seconds.\n\nWhat changed in this run (1 change):\n  This server\n    - SSH key phone (SHA256:phoneFAKEFAKE): let in, reaching server → taken\n"
        ),
        "{out}"
    );
    assert!(system.text("/etc/devbox/authorized_keys").unwrap().contains(PHONE_KEY));
    assert!(!system.text("/etc/devbox/host_authorized_keys").unwrap().contains(PHONE_KEY));

    system.put(
        "/etc/devbox/host_authorized_keys",
        "ssh-ed25519 AAAAphoneFAKEFAKE phone paired 2026-09-21\n",
    );
    let (code, out, _) = devbox(&system, &["ssh", "keys", "remove", "phone"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(out.contains("from the devbox and this server"), "{out}");
    let asked = system.ran().iter().any(|command| {
        command.args.iter().any(|arg| {
            arg.contains(
                "  1. Devbox    it reaches only this server\n  2. Server    it reaches only the devbox\n  3. Both      it reaches neither (Enter)\nNumber or name [3] ",
            )
        })
    });
    assert!(asked, "nobody was asked");
}

/// `devbox ssh unban` writes the request the gateway reads, and says the ban is lifted once the
/// gateway no longer lists it; `status` and `doctor` show a ban, and say when it is the house's.
#[test]
fn a_ban_is_shown_and_lifted() {
    let system = set_up(false);
    let lifted = Arc::new(Mutex::new(false));
    let status = |banned: bool| {
        let bans = if banned {
            r#"[{"address":"203.0.113.7","until":1790000580000,"after":"5 logins that failed: not a key of the server's own shell","house":true}]"#
        } else {
            "[]"
        };
        format!(
            r#"{{"v":1,"version":"3f9c2d1","phase":"idle","vm":"running","ssh":{{"banned":{},"bannedAddresses":{bans},"bans":1,"failures":5}}}}"#,
            u8::from(banned)
        )
    };
    {
        let lifted = Arc::clone(&lifted);
        system.program("curl", move |command| {
            let url = command.args.last().map_or("", String::as_str);
            url.ends_with("/__devbox/status")
                .then(|| printed(&status(!*lifted.lock().unwrap())))
                .flatten()
        });
    }
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(out.contains("banned: 203.0.113.7 until 14:23 UTC, after 5 logins that failed: not a key of the server's own shell (the house's own address: every device at home is shut out) — `devbox ssh unban 203.0.113.7` lifts it"), "{out}");

    {
        let lifted = Arc::clone(&lifted);
        system.meanwhile(move |system| {
            if system.text("/etc/devbox/ssh-unban.json").is_some() {
                *lifted.lock().unwrap() = true;
            }
        });
    }
    let (code, out, err) = devbox(&system, &["ssh", "unban", "203.0.113.7"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.starts_with("Lifted the ban on 203.0.113.7 until 14:23 UTC"), "{out}");
    let request: serde_json::Value =
        serde_json::from_str(&system.text("/etc/devbox/ssh-unban.json").unwrap()).unwrap();
    let contract: serde_json::Value =
        serde_json::from_str(&devbox_tests::read("tests/fixtures/contracts/ssh-unban.json"))
            .unwrap();
    let keys = |value: &serde_json::Value| {
        value["unban"][0].as_object().unwrap().keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(keys(&request), keys(&contract));
    assert_eq!(request["unban"][0]["address"], "203.0.113.7");
    assert_eq!(
        system.owner("/etc/devbox/ssh-unban.json"),
        Some((0, 997)),
        "root's, readable by the gateway"
    );

    let (code, _, err) = devbox(&system, &["ssh", "unban", "not-an-address"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("not-an-address is not an IP address"), "{err}");
}

/// A stranger's ban (a scanner on the internet) is the guard working: `status` counts it, says none
/// of them was ever yours and lists no command for it, and `doctor` says it is fine. A ban of an
/// address that could be yours is listed with the command that lifts it, and is a warning.
#[test]
fn a_strangers_ban_is_counted_and_fine_and_one_that_could_be_yours_is_a_warning() {
    let system = set_up(false);
    let yours = Arc::new(Mutex::new(false));
    {
        let yours = Arc::clone(&yours);
        system.program("curl", move |command| {
            let url = command.args.last().map_or("", String::as_str);
            let mine = *yours.lock().unwrap();
            let status = format!(
                r#"{{"v":1,"version":"3f9c2d1","phase":"idle","vm":"running","ssh":{{"banned":1,"bannedAddresses":[{{"address":"198.51.100.4","until":1790000580000,"after":"5 connections that offered no key","house":false,"yours":{mine}}}],"bans":12,"failures":60,"yoursBans":{}}}}}"#,
                u8::from(mine)
            );
            url.ends_with("/__devbox/status").then(|| printed(&status)).flatten()
        });
    }
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(
        out.contains(
            "(60 failed logins, 12 addresses banned in 24 h, none of them ever yours; 1 banned now)"
        ),
        "{out}"
    );
    assert!(!out.contains("198.51.100.4"), "a stranger is not listed: {out}");
    let (_, out, _) = devbox(&system, &["doctor"]);
    let line = out
        .lines()
        .find(|l| l.contains("No address of yours is banned"))
        .unwrap_or_default()
        .to_owned();
    assert!(
        line.contains("1 address is banned, never one of yours: a scanner on the internet")
            && !line.contains('⚠'),
        "{out}"
    );

    *yours.lock().unwrap() = true;
    let (_, out, _) = devbox(&system, &["status"]);
    assert!(
        out.contains("12 addresses banned in 24 h, 1 of them maybe yours; 1 banned now"),
        "{out}"
    );
    assert!(out.contains("banned: 198.51.100.4 until 14:23 UTC, after 5 connections that offered no key — `devbox ssh unban 198.51.100.4` lifts it"), "{out}");
    let (_, out, _) = devbox(&system, &["doctor"]);
    assert!(out.contains("banned: 198.51.100.4 until 14:23 UTC"), "{out}");
}

/// What `devbox up` writes for the gateway's SSH server has the shape of the contract; under a
/// program that embeds devbox, with the command its user types.
#[test]
fn the_ssh_host_file_matches_its_contract() {
    let config: serde_json::Value = serde_json::json!({"hosts": {"ssh": "devbox.example.com"}});
    for (command, fixture) in [
        (None, "ssh-host.json"),
        (Some("devbox"), "ssh-host.json"),
        (Some("moi devbox"), "ssh-host.embedded.json"),
    ] {
        let written: serde_json::Value =
            serde_json::from_str(&devbox_core::setup::files::ssh_host(&config, command)).unwrap();
        let contract: serde_json::Value = serde_json::from_str(&devbox_tests::read(&format!(
            "tests/fixtures/contracts/{fixture}"
        )))
        .unwrap();
        assert_eq!(written, contract, "{fixture}");
    }
}

/// The block a computer pastes, run by the real `sh` in a temporary home: with a key in the
/// agent it sends that key over the link, writes a `Host` for each entry with the key pinned and
/// the gateway's host key, logs in once with each, and says what to type into Rex. Pasted again,
/// the config has the block once.
#[test]
fn the_computer_block_sends_the_agents_key_and_writes_both_hosts() {
    let (home, bin) = (TempDir::new(), TempDir::new());
    let log = bin.path().join("log");
    let fake = |name: &str, body: &str| {
        let path = bin.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        Command::new("chmod").arg("755").arg(&path).status().unwrap();
    };
    fake("ssh-add", "echo 'ssh-rsa AAAArsaFAKE old'; echo 'ssh-ed25519 AAAAagentFAKE me@mac'");
    // It answers as the gateway does, with the status line the block asks curl for.
    fake(
        "curl",
        &format!(
            "for a; do printf '%s\\n' \"$a\"; done >> {}; printf '%s\\n' '{{\"ok\":true}}' '200 '",
            log.display()
        ),
    );
    fake("ssh", &format!("echo \"ssh $*\" >> {}", log.display()));
    fake("ssh-keygen", "exit 1");
    let place = pair::Place {
        host: "devbox.example.com".to_owned(),
        vm_user: "dev".to_owned(),
        host_user: "dev".to_owned(),
        host_shell: true,
        server: "homeserver".to_owned(),
    };
    let entries: Vec<Entry> = pair::entries(&place, Reach::Both);
    assert_eq!(
        entries.iter().map(|entry| entry.list).collect::<Vec<_>>(),
        [KeyList::Vm, KeyList::Host]
    );
    let block = pair::computer_block(
        "https://code.example.com/__devbox/pair/FAKEtoken",
        &entries,
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY",
    );
    let paste = || {
        let output = Command::new("sh")
            .args(["-c", &block])
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()))
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let (ok, said, err) = paste();
    assert!(ok, "{said}{err}");
    assert!(said.contains("Sent this computer's key: ssh-ed25519 AAAAagentFAKE\n"), "{said}");
    assert!(
        said.contains("  the devbox: ssh://dev@devbox.example.com:22   (or: ssh devbox)"),
        "{said}"
    );
    assert!(
        said.contains("  this server: ssh://host@devbox.example.com:22   (or: ssh devbox-host)"),
        "{said}"
    );
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("{\"key\":\"ssh-ed25519 AAAAagentFAKE\"}\nhttps://code.example.com/__devbox/pair/FAKEtoken\n"), "{logged}");
    assert!(
        logged.contains(
            "ssh -tt -o BatchMode=yes devbox true\nssh -tt -o BatchMode=yes devbox-host true\n"
        ),
        "{logged}"
    );
    let ssh = home.path().join(".ssh");
    assert_eq!(
        std::fs::read_to_string(ssh.join("devbox_agent_key.pub")).unwrap(),
        "ssh-ed25519 AAAAagentFAKE me@mac\n"
    );
    assert_eq!(
        std::fs::read_to_string(ssh.join("known_hosts_devbox")).unwrap(),
        "devbox.example.com ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY\n"
    );
    let config = std::fs::read_to_string(ssh.join("config")).unwrap();
    assert!(config.contains(&format!("Host devbox-host\n  HostName devbox.example.com\n  Port 22\n  User host\n  IdentityFile {}/devbox_agent_key.pub\n  IdentitiesOnly yes\n", ssh.display())), "{config}");

    // The real ssh reads what it wrote.
    let read =
        Command::new("ssh").args(["-G", "-F"]).arg(ssh.join("config")).arg("devbox-host").output();
    if let Ok(read) = read {
        let settings = String::from_utf8_lossy(&read.stdout);
        assert!(
            settings.contains("user host\n") && settings.contains("hostname devbox.example.com\n"),
            "{settings}"
        );
    }

    let (ok, _, _) = paste();
    assert!(ok);
    let again = std::fs::read_to_string(ssh.join("config")).unwrap();
    assert_eq!(again.matches("# >>> devbox pair").count(), 1, "{again}");
}

/// A computer without a key in its agent and without one on disk gets one made.
#[test]
fn the_computer_block_makes_a_key_when_there_is_none() {
    let (home, bin) = (TempDir::new(), TempDir::new());
    let fake = |name: &str, body: &str| {
        let path = bin.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        Command::new("chmod").arg("755").arg(&path).status().unwrap();
    };
    fake("ssh-add", "echo 'The agent has no identities.'; exit 1");
    fake("curl", "printf '%s\\n' '{\"ok\":true}' '200 '");
    fake("ssh", "exit 0");
    fake(
        "ssh-keygen",
        "f=; while [ $# -gt 0 ]; do [ \"$1\" = -f ] && f=$2; shift; done; echo private > \"$f\"; echo 'ssh-ed25519 AAAAmadeFAKE me@mac' > \"$f.pub\"",
    );
    let place = pair::Place {
        host: "devbox.example.com".to_owned(),
        vm_user: "dev".to_owned(),
        host_user: String::new(),
        host_shell: false,
        server: "homeserver".to_owned(),
    };
    let block = pair::computer_block(
        "https://code.example.com/__devbox/pair/FAKEtoken",
        &pair::entries(&place, Reach::Devbox),
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY",
    );
    let output = Command::new("sh")
        .args(["-c", &block])
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()))
        .output()
        .unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{said}{}", String::from_utf8_lossy(&output.stderr));
    assert!(said.contains("Sent this computer's key: ssh-ed25519 AAAAmadeFAKE\n"), "{said}");
    let config = std::fs::read_to_string(home.path().join(".ssh/config")).unwrap();
    assert!(config.contains("IdentityFile ") && config.contains("/.ssh/id_ed25519\n"), "{config}");
    assert!(!config.contains("Host devbox-host"), "{config}");
}

/// Pairing again a device whose key is let in already, under the same name and reaching the same,
/// changes nothing and says so: no change is recorded, so no undo is offered that would take
/// away a key that was there before.
#[test]
fn pairing_again_what_is_paired_already_changes_nothing_and_records_no_change() {
    let system = set_up(true);
    let list = "ssh-ed25519 AAAAphoneFAKEFAKE phone paired 2026-09-01\n";
    system.put("/etc/devbox/authorized_keys", list);
    gateway(&system, PHONE_KEY, &["dev"]);
    let (code, out, err) = devbox(&system, &["pair", "--to", "devbox", "--device", "phone"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("This phone's key is already let in as phone (ED25519 SHA256:phoneFAKEFAKE), reaching the devbox (dev@): nothing changed."),
        "{out}"
    );
    assert!(!out.contains("What changed in this run") && !out.contains("ssh keys remove"), "{out}");
    assert_eq!(system.text("/etc/devbox/authorized_keys").unwrap(), list);
}

/// Pairing a device whose key is let in already keeps the key's name, and only changes where it
/// reaches: pairing the phone for this server does not rename its key from the name the user gave
/// it to pair's default, and the host shell's list calls it by that same name.
#[test]
fn pairing_a_key_that_is_let_in_already_keeps_its_name_and_adds_where_it_reaches() {
    let system = set_up(true);
    system.put(
        "/etc/devbox/authorized_keys",
        "ssh-ed25519 AAAAphoneFAKEFAKE atlas-phone paired 2026-09-01\n",
    );
    gateway(&system, PHONE_KEY, &["dev", "host"]);
    let (code, out, err) = devbox(&system, &["pair", "--to", "server", "--device", "phone"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("This phone's key is already let in as atlas-phone (ED25519 SHA256:phoneFAKEFAKE), to the devbox; now to this server (host@)."),
        "{out}"
    );
    assert_eq!(
        system.text("/etc/devbox/authorized_keys").unwrap(),
        "ssh-ed25519 AAAAphoneFAKEFAKE atlas-phone paired 2026-09-01\n",
        "the devbox's list is not touched"
    );
    assert!(
        system
            .text("/etc/devbox/host_authorized_keys")
            .unwrap()
            .contains("ssh-ed25519 AAAAphoneFAKEFAKE atlas-phone paired 2026-09-21\n"),
        "one key, one name"
    );

    // A name the person gives renames it, and says so.
    system.remove_file(std::path::Path::new("/var/lib/devbox/gateway/ssh/keys-used.json")).unwrap();
    let (code, out, _) =
        devbox(&system, &["pair", "--to", "devbox", "--device", "phone", "--name", "atlas-ipad"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert!(
        out.contains("Let in: atlas-ipad (ED25519 SHA256:phoneFAKEFAKE), to the devbox (dev@); it was named atlas-phone."),
        "{out}"
    );
    // The change is a rename, and its undo names the key as it was: it never takes away the
    // key, which would cut the phone off.
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let renamed = &kept.last().unwrap().change;
    assert_eq!(renamed.what, "SSH key SHA256:phoneFAKEFAKE renamed", "{renamed:?}");
    assert_eq!(renamed.transition(), "atlas-phone → atlas-ipad", "{renamed:?}");
    assert_eq!(
        renamed.undo.as_deref(),
        Some("`devbox ssh keys add 'ssh-ed25519 AAAAphoneFAKEFAKE' --name 'atlas-phone'`"),
        "{renamed:?}"
    );
}

/// doctor asks the gateway only about the public key, which does not show that a login works: a
/// Mac whose agent lost the key cannot log in. It says what it asked; and when the gateway saw
/// the device offer the key and never sign with it since its last login, it fails, saying the
/// agent has no key for this.
#[test]
fn doctor_says_only_what_it_asked_and_names_a_key_never_signed_with() {
    let system = set_up(true);
    gateway(&system, PHONE_KEY, &["dev", "host"]);
    let (code, out, _) = devbox(&system, &["pair", "--to", "both", "--device", "phone"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    let check_of = |system: &FakeSystem| {
        let (_, json, _) = devbox(system, &["doctor", "--json"]);
        let report: serde_json::Value = serde_json::from_str(&json).unwrap();
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| {
                check["title"] == "The key phone may reach the devbox (dev@), this server (host@)"
            })
            .cloned()
            .unwrap_or_else(|| panic!("no check of the phone's key in:\n{json}"))
    };
    let check = check_of(&system);
    assert_eq!(check["result"], "ok", "{check}");
    assert_eq!(
        check["detail"],
        "the gateway takes this key and lets it reach where it should; a login needs its private half, which only the device holds, and was not tried",
        "{check}"
    );
    assert!(!check.to_string().contains("a login through the gateway works"), "{check}");

    // the gateway saw the phone offer it from elsewhere and never sign
    let (_, keys, _) = devbox(&system, &["ssh", "keys", "--json"]);
    let keys: serde_json::Value = serde_json::from_str(&keys).unwrap();
    let phone = keys["keys"].as_array().unwrap().iter().find(|key| key["name"] == "phone").unwrap();
    let fingerprint = phone["fingerprint"].as_str().unwrap().to_owned();
    let status = serde_json::json!({"v": 1, "version": "1.2.0", "phase": "idle", "vm": "running", "state": "awake",
        "ssh": {"banned": 0, "bannedAddresses": [], "bans": 0, "yoursBans": 0, "failures": 0,
            "unsigned": [{"name": "phone", "fingerprint": fingerprint, "from": "198.51.100.7", "at": 4_000_000_000_000_i64}]}});
    system.program("curl", move |command| {
        let url = command.args.last().map_or("", String::as_str);
        url.contains("/__devbox/status")
            .then(|| devbox_tests::hosts::printed(&status.to_string()))?
    });
    let check = check_of(&system);
    assert_eq!(check["result"], "fail", "{check}");
    assert!(
        check["detail"].as_str().unwrap().starts_with(
            "the gateway takes this key, but the key phone was offered from 198.51.100.7 at "
        ) && check["detail"]
            .as_str()
            .unwrap()
            .contains("and never signed with: the device's agent has no private half for it"),
        "{check}"
    );
    // `ssh status` names it for programs too.
    let (_, json, _) = devbox(&system, &["ssh", "status", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["unsigned"][0]["name"], "phone", "{json}");
    assert_eq!(json["unsigned"][0]["from"], "198.51.100.7", "{json}");
    assert_eq!(json["unsigned"][0]["fingerprint"], fingerprint.as_str(), "{json}");
    let (_, status, _) = devbox(&system, &["ssh", "status"]);
    assert!(
        status.contains("  Not signed   the key phone was offered from 198.51.100.7 at "),
        "{status}"
    );
}

/// A fake computer for the block: a home, and stand-ins for what it calls, which log their
/// arguments. `mac` makes `uname` say Darwin, and the block's `/usr/bin/ssh-add` (Apple's own,
/// which the block names by path) is pointed at the stand-in.
struct Computer {
    home: TempDir,
    bin: TempDir,
    mac: bool,
}

impl Computer {
    fn new(mac: bool, agent: &str) -> Self {
        let computer = Self { home: TempDir::new(), bin: TempDir::new(), mac };
        let log = computer.log_path();
        computer.fake(
            "ssh-add",
            &format!(
                "echo \"ssh-add $*\" >> {}; [ \"$1\" = -L ] && printf '%s\\n' '{agent}'; exit 0",
                log.display()
            ),
        );
        // It answers as the gateway does, with the status line the block asks curl for.
        computer.fake("curl", "printf '%s\\n' '{\"ok\":true}' '200 '");
        computer.fake("ssh", "exit 0");
        computer.fake("ssh-keygen", "exit 1");
        computer.fake("launchctl", &format!("echo \"launchctl $*\" >> {}", log.display()));
        computer.fake("uname", if mac { "echo Darwin" } else { "echo Linux" });
        std::fs::create_dir_all(computer.ssh()).unwrap();
        computer
    }

    fn fake(&self, name: &str, body: &str) {
        let path = self.bin.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        Command::new("chmod").arg("755").arg(&path).status().unwrap();
    }

    fn ssh(&self) -> std::path::PathBuf {
        self.home.path().join(".ssh")
    }

    fn log_path(&self) -> std::path::PathBuf {
        self.bin.path().join("log")
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.log_path()).unwrap_or_default()
    }

    /// Runs `block` as pasted: what it said, and whether it ended well.
    fn paste(&self, block: &str) -> (bool, String) {
        let mut block = block
            .replace("/usr/bin/ssh-add", &self.bin.path().join("ssh-add").display().to_string());
        if self.mac {
            block = block.replace(" </dev/tty", "");
        }
        let output = Command::new("sh")
            .args(["-c", &block])
            .env_clear()
            .env("HOME", self.home.path())
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.path().display()))
            .output()
            .unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        (output.status.success(), said)
    }
}

fn devbox_only_block() -> String {
    let place = pair::Place {
        host: "devbox.example.com".to_owned(),
        vm_user: "dev".to_owned(),
        host_user: String::new(),
        host_shell: false,
        server: "homeserver".to_owned(),
    };
    pair::computer_block(
        "https://code.example.com/__devbox/pair/FAKEtoken",
        &pair::entries(&place, Reach::Devbox),
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY",
    )
}

/// macOS's agent forgets keys at a restart, and an `IdentityFile` that is only the public half
/// of an agent's key is then refused, for Rex and `ssh devbox` alike. A key in the agent whose
/// private file is in ~/.ssh is used by its file; on a Mac the Host entries get the Keychain
/// lines, the key goes into the Keychain with Apple's /usr/bin/ssh-add, and a login item puts it
/// back in the agent after every restart.
#[test]
fn a_macs_key_in_the_agent_with_its_file_is_used_by_its_file_and_kept_in_the_keychain() {
    let computer = Computer::new(true, "ssh-ed25519 AAAAmacFAKE me@mac");
    std::fs::write(computer.ssh().join("id_ed25519"), "FAKE private\n").unwrap();
    std::fs::write(computer.ssh().join("id_ed25519.pub"), "ssh-ed25519 AAAAmacFAKE me@mac\n")
        .unwrap();
    let block = devbox_only_block();
    assert!(
        block.contains("/usr/bin/ssh-add --apple-use-keychain \\\"$id\\\"")
            || block.contains("/usr/bin/ssh-add --apple-use-keychain \"$id\""),
        "Apple's own ssh-add, by path:\n{block}"
    );
    let (ok, said) = computer.paste(&block);
    assert!(ok, "{said}");
    let id = computer.ssh().join("id_ed25519");
    let config = std::fs::read_to_string(computer.ssh().join("config")).unwrap();
    assert!(
        config.contains(&format!(
            "  IdentityFile {}\n  IdentitiesOnly yes\n  AddKeysToAgent yes\n  UseKeychain yes\n",
            id.display()
        )),
        "{config}"
    );
    assert!(!computer.ssh().join("devbox_agent_key.pub").exists(), "a public-only copy was made");
    let log = computer.log();
    assert!(log.contains(&format!("ssh-add --apple-use-keychain {}\n", id.display())), "{log}");
    let plist = std::fs::read_to_string(
        computer.home.path().join("Library/LaunchAgents/io.devbox.ssh-add.plist"),
    )
    .unwrap();
    assert!(
        block.contains("<string>/usr/bin/ssh-add</string><string>--apple-load-keychain</string>"),
        "{block}"
    );
    assert!(
        plist.contains("ssh-add</string><string>--apple-load-keychain</string>")
            && plist.contains("<key>RunAtLoad</key><true/>"),
        "{plist}"
    );
    assert!(log.contains("launchctl bootstrap gui/"), "{log}");
    assert!(
        said.contains("The key is in the Keychain, and put back in the agent at every login"),
        "{said}"
    );
}

impl Computer {
    /// Makes this computer's `ssh -G` the real OpenSSH of this machine, reading the computer's
    /// own `~/.ssh/config` (ssh takes the home from the password database, never from `HOME`,
    /// so the file is named). Stock OpenSSH has no `UseKeychain`, as Homebrew's has none.
    fn with_the_real_ssh(&self) {
        self.fake(
            "ssh",
            "case \" $* \" in *' -G '*) exec /usr/bin/ssh -F \"$HOME/.ssh/config\" \"$@\" ;; esac; exit 0",
        );
    }

    /// What the real ssh says of `host` with this computer's config: its error, if it has one.
    fn real_ssh_reads(&self, host: &str) -> Result<String, String> {
        let read = Command::new("/usr/bin/ssh")
            .args(["-G", "-F"])
            .arg(self.ssh().join("config"))
            .arg(host)
            .output()
            .unwrap();
        if read.status.success() {
            Ok(String::from_utf8_lossy(&read.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&read.stderr).into_owned())
        }
    }
}

fn both_block() -> String {
    let place = pair::Place {
        host: "devbox.example.com".to_owned(),
        vm_user: "dev".to_owned(),
        host_user: "dev".to_owned(),
        host_shell: true,
        server: "homeserver".to_owned(),
    };
    pair::computer_block(
        "https://code.example.com/__devbox/pair/FAKEtoken",
        &pair::entries(&place, Reach::Both),
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY",
    )
}

/// `ssh` as the gateway answers for a sleeping devbox (`tests/go/gateway/openssh_test.go` holds
/// the gateway to it with the real client): a login without a terminal is let in and held
/// without a byte, for as long as the devbox sleeps; one with a terminal is told that it
/// sleeps, and waits for a key; the server's own shell answers at once.
const ASLEEP_SSH: &str = r#"case " $* " in *" -G "*) exit 0 ;; esac
echo "ssh $*" >> "$(dirname "$0")/log"
case " $* " in
  *" devbox-host "*) exit 0 ;;
  *" -tt "*) printf 'devbox is asleep. Press Enter to wake it, or close this.\r\n'; exec sleep 600 ;;
  *) exec sleep 600 ;;
esac"#;

/// Pastes `block` on `computer` and gives it `limit` to end: whether it ended well and what
/// it said, or nothing when it still ran (everything it started is stopped then).
fn pasted_within(computer: &Computer, block: &str, limit: Duration) -> Option<(bool, String)> {
    use std::os::unix::process::CommandExt;
    let said = computer.bin.path().join("said");
    let mut child = Command::new("sh")
        .args(["-c", block])
        .env_clear()
        .env("HOME", computer.home.path())
        .env("PATH", format!("{}:/usr/bin:/bin", computer.bin.path().display()))
        .stdin(std::process::Stdio::null())
        .stdout(std::fs::File::create(&said).unwrap())
        .stderr(std::fs::File::options().append(true).open(&said).unwrap())
        .process_group(0)
        .spawn()
        .unwrap();
    let began = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if began.elapsed() > limit {
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // What it left waiting, a login among it.
    let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).status();
    let _ = child.wait();
    status.map(|status| (status.success(), std::fs::read_to_string(&said).unwrap()))
}

/// Pasted while the devbox sleeps, the block still ends. A login without a terminal (`ssh -o
/// BatchMode=yes devbox true`) is let in by the gateway and held without a byte until the
/// devbox wakes for another reason, ssh's keep-alives answered all the while, so a block that
/// tested its login that way would never end. The block ends in seconds: the gateway's word to
/// a terminal that the devbox sleeps says that the key was let in, the server's own shell is
/// tested as well, and no login is waited for longer than its limit.
#[test]
fn the_computer_block_ends_at_once_when_the_devbox_sleeps() {
    let computer = Computer::new(false, "ssh-ed25519 AAAAagentFAKE me@laptop");
    computer.fake("ssh", ASLEEP_SSH);
    let began = std::time::Instant::now();
    let (ok, said) = pasted_within(&computer, &both_block(), Duration::from_secs(40))
        .expect("the block still waits for a login to the sleeping devbox");
    assert!(ok, "{said}");
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}: {said}", began.elapsed());
    assert!(
        said.contains(
            "Done. The devbox is asleep: `ssh devbox` wakes it.\nIn Rex on this computer (SSH agent: System), add a host for each line, pasted as its Server Address (a host Rex has already needs nothing):\n  the devbox: ssh://dev@devbox.example.com:22"
        ),
        "{said}"
    );
    assert!(!said.contains("does not log in"), "{said}");
    // Each entry was logged in with, once: the devbox's on a terminal, and the server's.
    let logins: Vec<String> =
        computer.log().lines().filter(|line| line.ends_with(" true")).map(str::to_owned).collect();
    assert_eq!(
        logins,
        ["ssh -tt -o BatchMode=yes devbox true", "ssh -tt -o BatchMode=yes devbox-host true"]
    );
}

/// `devbox ssh connect`'s block tests its login the same way.
#[test]
fn the_connect_block_ends_at_once_when_the_devbox_sleeps() {
    let computer = Computer::new(false, "");
    computer.fake("ssh", ASLEEP_SSH);
    let connect = devbox_core::setup::ssh::connect_block(
        "devbox",
        "devbox.example.com",
        22,
        "dev",
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY",
    );
    let (ok, said) = pasted_within(&computer, &connect, Duration::from_secs(40))
        .expect("the block still waits for a login to the sleeping devbox");
    assert!(ok, "{said}");
    assert_eq!(said, "ok. The devbox is asleep: `ssh devbox` wakes it.\n");
}

/// An OpenSSH without `UseKeychain` (Homebrew's on a Mac) must still read the file for every
/// host. `IgnoreUnknown UseKeychain` inside each `Host` entry would break it for every host but
/// `devbox` ("Bad configuration option: usekeychain"): ssh takes `IgnoreUnknown` only from an
/// entry that matches the host, while an option it does not know is an error in every entry.
/// So the line is the file's first, outside any `Host`, in marked lines of its own; the real
/// ssh of this machine, which has no `UseKeychain` either, reads the file for both entries and
/// for a host none of them matches. The undo takes the marked lines away and nothing of the
/// user's.
#[test]
fn the_real_ssh_reads_a_macs_config_for_every_host() {
    let computer = Computer::new(true, "ssh-ed25519 AAAAmacFAKE me@mac");
    computer.with_the_real_ssh();
    std::fs::write(computer.ssh().join("id_ed25519"), "FAKE private\n").unwrap();
    std::fs::write(computer.ssh().join("id_ed25519.pub"), "ssh-ed25519 AAAAmacFAKE me@mac\n")
        .unwrap();
    let theirs = "Host other\n  User someone\n";
    std::fs::write(computer.ssh().join("config"), theirs).unwrap();
    let (ok, said) = computer.paste(&both_block());
    assert!(ok, "{said}");
    let config = std::fs::read_to_string(computer.ssh().join("config")).unwrap();
    assert!(config.contains("  UseKeychain yes\n"), "a Mac's entries keep the Keychain:\n{config}");
    for host in ["devbox", "devbox-host", "example.invalid", "other"] {
        let read = computer.real_ssh_reads(host);
        assert!(read.is_ok(), "ssh {host}: {}\n{config}", read.unwrap_err());
    }
    assert!(computer.real_ssh_reads("devbox-host").unwrap().contains("user host\n"));
    assert!(computer.real_ssh_reads("other").unwrap().contains("user someone\n"));
    assert!(
        config.starts_with("# >>> devbox keychain\nIgnoreUnknown UseKeychain\n# <<< devbox keychain\n# >>> devbox pair\nHost devbox\n"),
        "{config}"
    );
    assert!(!config.contains("  IgnoreUnknown"), "{config}");

    // Pasted again, the lines are there once; `ssh connect`'s block on top leaves it readable.
    assert!(computer.paste(&both_block()).0);
    let again = std::fs::read_to_string(computer.ssh().join("config")).unwrap();
    assert_eq!(again, config);
    let connect = devbox_core::setup::ssh::connect_block(
        "box",
        "devbox.example.com",
        22,
        "dev",
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY",
    );
    computer.paste(&connect);
    for host in ["box", "devbox", "devbox-host", "example.invalid"] {
        let read = computer.real_ssh_reads(host);
        assert!(read.is_ok(), "after ssh connect, ssh {host}: {}", read.unwrap_err());
    }
    computer.paste(&devbox_core::setup::ssh::connect_undo_block("box"));

    let (ok, said) = computer.paste(&pair::computer_undo_block());
    assert!(ok, "{said}");
    assert_eq!(std::fs::read_to_string(computer.ssh().join("config")).unwrap(), theirs);
}

/// After writing, the block asks the computer's own ssh whether it reads the file, for its
/// entries and for a host none matches; when it does not, the file is put back byte for byte,
/// the block says what ssh said, and stops. Here the user's own `IgnoreUnknown` further down
/// loses to devbox's first line (ssh keeps the first), so their `Frobnicate` is an error.
#[test]
fn a_config_ssh_cannot_read_with_devboxs_lines_is_put_back_and_the_block_stops() {
    let computer = Computer::new(true, "ssh-ed25519 AAAAmacFAKE me@mac");
    computer.with_the_real_ssh();
    std::fs::write(computer.ssh().join("id_ed25519"), "FAKE private\n").unwrap();
    std::fs::write(computer.ssh().join("id_ed25519.pub"), "ssh-ed25519 AAAAmacFAKE me@mac\n")
        .unwrap();
    let theirs = "IgnoreUnknown Frobnicate\nFrobnicate yes\nHost other\n  User someone\n";
    std::fs::write(computer.ssh().join("config"), theirs).unwrap();
    assert!(computer.real_ssh_reads("other").is_ok());
    let (ok, said) = computer.paste(&both_block());
    assert!(!ok, "{said}");
    assert_eq!(std::fs::read_to_string(computer.ssh().join("config")).unwrap(), theirs);
    assert!(said.contains("ssh does not read ~/.ssh/config with devbox's entries in it, so the file was put back as it was"), "{said}");
    assert!(said.contains("Bad configuration option: frobnicate"), "{said}");
    assert!(!said.contains("Done."), "{said}");
    assert!(!computer.ssh().join("config.devbox-was").exists());
    assert!(computer.real_ssh_reads("other").is_ok());
}

/// A front for the pair link on this machine's loopback, which the real curl asks: it answers
/// every request with `answer` (a whole HTTP response) and keeps what was asked.
fn front(answer: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/__devbox/pair/FAKEtoken", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(300)));
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            while !String::from_utf8_lossy(&request).contains("\"}") {
                match stream.read(&mut buffer) {
                    Ok(n) if n > 0 => request.extend_from_slice(&buffer[..n]),
                    _ => break,
                }
            }
            kept.lock().unwrap().push(String::from_utf8_lossy(&request).into_owned());
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    (url, asked)
}

fn block_for(url: &str) -> String {
    let place = pair::Place {
        host: "devbox.example.com".to_owned(),
        vm_user: "dev".to_owned(),
        host_user: String::new(),
        host_shell: false,
        server: "homeserver".to_owned(),
    };
    pair::computer_block(
        url,
        &pair::entries(&place, Reach::Devbox),
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY",
    )
}

/// With Cloudflare Access in front of the editor's host, the block's request gets Access's
/// `302` to its sign-in page, which is no failure to `curl -f`: a block that went by curl's
/// status would say the key was sent, and the server would wait for a key that never comes.
/// The block reads the answer with the real curl: only the gateway's own answer is
/// "sent"; anything else is named, with what to do, and the block stops before it writes.
#[test]
fn a_sign_in_page_that_answers_for_the_devbox_is_said_and_the_block_stops() {
    let computer = Computer::new(false, "ssh-ed25519 AAAAonlyFAKE me@desk");
    computer.fake("curl", "exec /usr/bin/curl \"$@\"");
    let (url, asked) = front(
        "HTTP/1.1 302 Found\r\nLocation: https://team.cloudflareaccess.com/cdn-cgi/access/login/code.example.com?kid=FAKE\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    let (ok, said) = computer.paste(&block_for(&url));
    assert!(asked.lock().unwrap()[0].contains("{\"key\":\"ssh-ed25519 AAAAonlyFAKE\"}"));
    assert!(!ok, "{said}");
    assert!(!said.contains("Sent this computer's key"), "{said}");
    assert!(
        said.contains("The key did not reach the devbox: a sign-in or a redirect answered in its place (HTTP 302, to https://team.cloudflareaccess.com/cdn-cgi/access/login/code.example.com)."),
        "{said}"
    );
    assert!(said.contains("the path __devbox/pair") && said.contains("Bypass"), "{said}");
    assert_eq!(std::fs::read_to_string(computer.ssh().join("config")).unwrap(), "");
    assert!(!computer.ssh().join("known_hosts_devbox").exists());

    // The gateway's own refusal is said in its words.
    let (url, _) = front(
        "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":\"This link is not valid any more. Run devbox pair again.\"}\n",
    );
    let (ok, said) = computer.paste(&block_for(&url));
    assert!(!ok, "{said}");
    assert!(
        said.contains("The key did not reach the devbox: it said: This link is not valid any more. Run devbox pair again."),
        "{said}"
    );
    assert!(!said.contains("Bypass"), "{said}");

    // A page that is not the gateway's answer, whatever its status.
    let (url, _) = front(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<html>Sign in</html>\n",
    );
    let (ok, said) = computer.paste(&block_for(&url));
    assert!(!ok, "{said}");
    assert!(
        said.contains("The key did not reach the devbox: HTTP 200 answered, and not with the devbox's own answer."),
        "{said}"
    );

    // The gateway's own answer, as `servePair` writes it.
    let (url, _) = front(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"entries\":[],\"fingerprint\":\"SHA256:FAKE\",\"name\":\"computer\",\"ok\":true}\n",
    );
    let (ok, said) = computer.paste(&block_for(&url));
    assert!(ok, "{said}");
    assert!(said.contains("Sent this computer's key: ssh-ed25519 AAAAonlyFAKE\n"), "{said}");
    assert!(computer.ssh().join("known_hosts_devbox").exists());
}

/// A key that lives only in the agent (1Password, Secretive, a hardware key) keeps the
/// public-only file, the block says the computer logs in only while the agent holds it, and
/// `AddKeysToAgent` never points at that file (ssh fails: "error in libcrypto").
#[test]
fn a_key_only_in_the_agent_keeps_its_public_half_and_says_so() {
    let computer = Computer::new(true, "ssh-ed25519 AAAAonlyFAKE secretive");
    let (ok, said) = computer.paste(&devbox_only_block());
    assert!(ok, "{said}");
    let copy = computer.ssh().join("devbox_agent_key.pub");
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "ssh-ed25519 AAAAonlyFAKE secretive\n");
    let config = std::fs::read_to_string(computer.ssh().join("config")).unwrap();
    assert!(
        config.contains(&format!(
            "  IdentityFile {}\n  IdentitiesOnly yes\n  UserKnownHostsFile",
            copy.display()
        )),
        "{config}"
    );
    assert!(!config.contains("AddKeysToAgent") && !config.contains("UseKeychain"), "{config}");
    assert!(said.contains("This computer logs in only while its SSH agent holds the key: its private half is not in ~/.ssh."), "{said}");
    assert!(!computer.log().contains("--apple-use-keychain"), "{}", computer.log());
    assert!(!computer.home.path().join("Library/LaunchAgents/io.devbox.ssh-add.plist").exists());
}

/// The undo block takes each change away: the Host entries, the pinned key, the login item
/// and the key's place in the Keychain; and a public-only copy, where one was made.
#[test]
fn the_undo_block_takes_each_change_of_the_computer_block_away() {
    let computer = Computer::new(true, "ssh-ed25519 AAAAmacFAKE me@mac");
    std::fs::write(computer.ssh().join("id_ed25519"), "FAKE private\n").unwrap();
    std::fs::write(computer.ssh().join("id_ed25519.pub"), "ssh-ed25519 AAAAmacFAKE me@mac\n")
        .unwrap();
    std::fs::write(computer.ssh().join("config"), "Host other\n  User someone\n").unwrap();
    let (ok, said) = computer.paste(&devbox_only_block());
    assert!(ok, "{said}");
    let (ok, said) = computer.paste(&pair::computer_undo_block());
    assert!(ok, "{said}");
    assert_eq!(
        std::fs::read_to_string(computer.ssh().join("config")).unwrap(),
        "Host other\n  User someone\n"
    );
    assert!(!computer.ssh().join("known_hosts_devbox").exists());
    assert!(!computer.home.path().join("Library/LaunchAgents/io.devbox.ssh-add.plist").exists());
    assert!(!computer.ssh().join("devbox_keychain_key").exists());
    let log = computer.log();
    assert!(log.contains("launchctl bootout gui/"), "{log}");
    assert!(
        log.contains(&format!(
            "ssh-add -d --apple-use-keychain {}\n",
            computer.ssh().join("id_ed25519").display()
        )),
        "{log}"
    );
    for line in [
        "took the devbox Host entries out of ~/.ssh/config",
        "deleted ~/.ssh/known_hosts_devbox",
        "deleted the login item",
        "out of the Keychain",
        "devbox pair is undone on this computer",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
    assert!(
        std::fs::read_to_string(computer.ssh().join("id_ed25519")).is_ok(),
        "the user's key stays"
    );
    // an agent-only key's copy goes too
    let computer = Computer::new(false, "ssh-ed25519 AAAAonlyFAKE 1password");
    assert!(computer.paste(&devbox_only_block()).0);
    let (ok, said) = computer.paste(&pair::computer_undo_block());
    assert!(ok && said.contains("deleted ~/.ssh/devbox_agent_key.pub"), "{said}");
    assert!(!computer.ssh().join("devbox_agent_key.pub").exists());
}
