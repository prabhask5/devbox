//! The host's own shell through the gateway (ARCHITECTURE.md § The gateway's SSH server, The
//! host shell): `devbox up --host-shell` lets the gateway's own key into the user's
//! `authorized_keys` in a block of devbox's, writes the keys that may use it apart from the VM's,
//! and installs Rex's server for the user; run again it changes nothing; `--no-host-shell` and
//! `down` leave `authorized_keys` as it was, byte for byte. The gateway's side is in
//! `tests/go/gateway/hostshell_test.go`.

use std::process::ExitCode;

use devbox_core::fake::FakeSystem;
use devbox_core::system::Output;
use devbox_tests::hosts::{dokploy, printed};
use serde_json::Value;

const FRESH: [&str; 6] =
    ["up", "--domain", "example.com", "--wake-password-file", "/run/secrets/wake", "--yes"];
const PHONE: &str = "ssh-ed25519 AAAAPHONEKEY rex@phone";
const OTHER: &str = "ssh-ed25519 AAAAOTHERKEY rex@mac";
const SSHD_KEY: &str = "ssh-ed25519 AAAAHOSTSSHDKEY";
const OWNERS: &str = "/home/dev/.ssh/authorized_keys";
const LIST: &str = "/etc/devbox/host_authorized_keys";
const KEY: &str = "/var/lib/devbox/gateway/ssh/host_shell_ed25519_key";
const GATEWAY_TOML: &str = "/etc/devbox/gateway.toml";
const REX_SOCKET: &str = "/home/dev/.config/systemd/user/sockets.target.wants/rex.socket";
/// The user's own keys, with no line ending at the end, which must stay so.
const BEFORE: &str =
    "ssh-ed25519 FAKEkeyFAKEkeyFAKEkey dev@laptop\n# a comment\nssh-ed25519 AAAAOTHER other";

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

fn ok(system: &FakeSystem, args: &[&str]) -> String {
    let (code, out, err) = devbox(system, args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    out
}

/// A host set up for devbox by the user `dev`, with OpenSSH's server and the user's own keys.
/// What the Rex script was asked to do is recorded; Rex is not there.
fn host() -> FakeSystem {
    let system = dokploy();
    system.put(OWNERS, BEFORE);
    system.set_owner_of(OWNERS, (1000, 1000));
    system.put("/etc/ssh/ssh_host_ed25519_key.pub", format!("{SSHD_KEY} root@server\n"));
    system.program("getent", |command| match command.args.as_slice() {
        [passwd, user] if passwd == "passwd" && user == "dev" => {
            printed("dev:x:1000:1000:Dev:/home/dev:/bin/bash\n")
        }
        [passwd, _] if passwd == "passwd" => Some(Output { code: Some(2), ..Output::default() }),
        _ => None,
    });
    // The Rex script (`sh -c <script> sh on|off <user>`).
    system.program("sh", |command| {
        let script = command.args.get(1).map_or_default(String::as_str);
        script.contains("rex server install").then(|| printed("")).flatten()
    });
    ok(&system, &FRESH);
    system
}

/// What `rex server install` leaves, as the Rex script's `on` did.
fn rex_is_installed(system: &FakeSystem) {
    system.put("/usr/bin/rex", "FAKE rex");
    system
        .symlink(
            std::path::Path::new("/usr/lib/systemd/user/rex.socket"),
            std::path::Path::new(REX_SOCKET),
        )
        .unwrap();
}

/// The verbs the Rex script was run with, and for whom.
fn rex_calls(system: &FakeSystem) -> Vec<String> {
    system
        .ran()
        .iter()
        .filter(|command| {
            command.program == "sh"
                && command.args.get(1).is_some_and(|script| script.contains("rex server install"))
        })
        .map(|command| command.args[3..].join(" "))
        .collect()
}

use devbox_core::system::System as _;

#[test]
fn host_shell_lets_the_gateway_in_writes_its_own_keys_and_twice_changes_nothing() {
    let system = host();
    let before = system.files();
    let out = ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    assert!(out.contains("Server's own shell"), "{out}");
    // The end of `up` says what to paste into the Rex app, for the VM and for the server itself.
    assert!(
        out.contains("\n  In the Rex app, add a host for each line: paste it as the Server Address. A host Rex has already needs nothing.\n    The devbox          ssh://dev@devbox.example.com:22\n    The server itself   ssh://host@devbox.example.com:22\n"),
        "{out}"
    );
    let status = ok(&system, &["ssh", "status"]);
    assert!(
        status.contains("    The server itself   ssh://host@devbox.example.com:22\n"),
        "{status}"
    );
    assert!(
        out.contains("+ install Rex for dev, from Rex's apt repository as the devbox gets it"),
        "{out}"
    );

    // The gateway knows where the host is and which host key to accept.
    let gateway = system.text(GATEWAY_TOML).unwrap();
    assert!(
        gateway.contains(&format!("\n[host_shell]\naddress = \"127.0.0.1:22\"\nssh_host_key = \"{SSHD_KEY}\"\nuser = \"dev\"\n")),
        "{gateway}"
    );
    let parsed = devbox_core::config::gateway("gateway.toml", &gateway).unwrap();
    assert_eq!(parsed.value.host_shell.unwrap().user, "dev");
    assert!(system.text("/etc/devbox/devbox.toml").unwrap().contains(&format!("\n[host_shell]\naddress = \"127.0.0.1:22\"\nssh_host_key = \"{SSHD_KEY}\"\nuser = \"dev\"\n")));

    // The keys that may reach the host are a list of their own: the phone's, and none of the VM's.
    let list = system.text(LIST).unwrap();
    assert!(list.starts_with("ssh-ed25519 AAAAPHONEKEY rex@phone paired "), "{list}");
    assert_eq!(list.lines().count(), 1, "{list}");
    assert!(
        !system.text("/etc/devbox/authorized_keys").unwrap_or_default().contains("AAAAPHONEKEY")
    );
    assert_eq!(system.metadata(std::path::Path::new(LIST)).unwrap().mode, 0o640);

    // The user's authorized_keys: devbox's block at the top, everything else as it was.
    let owners = system.text(OWNERS).unwrap();
    let gateway_key = system.text(&format!("{KEY}.pub")).unwrap();
    let gateway_key: Vec<&str> = gateway_key.split_whitespace().take(2).collect();
    let block = format!(
        "# >>> devbox host shell: the gateway's key; `devbox up --no-host-shell` takes it out\nfrom=\"127.0.0.1,::1\",no-port-forwarding,no-agent-forwarding,no-X11-forwarding {} devbox-gateway host shell\n# <<< devbox host shell\n",
        gateway_key.join(" ")
    );
    assert_eq!(owners, format!("{block}{BEFORE}"));
    assert_eq!(system.owner(OWNERS), Some((1000, 1000)));
    assert!(before.contains_key(OWNERS));
    assert_eq!(rex_calls(&system), ["on dev"]);

    // Again, with Rex in place as the script left it: nothing to change, nothing run.
    rex_is_installed(&system);
    let files = system.files();
    let ran = system.ran().len();
    let again = ok(&system, &["up", "--yes"]);
    assert_eq!(system.files(), files, "{again}");
    assert!(again.contains("up to date: Rex's server runs for dev"), "{again}");
    assert!(
        again.contains("up to date: /home/dev/.ssh/authorized_keys lets the gateway in"),
        "{again}"
    );
    assert_eq!(rex_calls(&system).len(), 1);
    assert!(system.ran()[ran..].iter().all(|command| command.program != "useradd"));
    // And with the flag again too.
    ok(&system, &["up", "--yes", "--host-shell"]);
    assert_eq!(system.files(), files);
}

#[test]
fn no_host_shell_leaves_authorized_keys_as_it_was_byte_for_byte_and_keeps_rex() {
    let system = host();
    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    rex_is_installed(&system);
    let out = ok(&system, &["up", "--yes", "--no-host-shell"]);
    assert_eq!(system.text(OWNERS).as_deref(), Some(BEFORE), "{out}");
    assert!(!system.text(GATEWAY_TOML).unwrap().contains("host_shell"));
    assert!(!system.text("/etc/devbox/devbox.toml").unwrap().contains("host_shell"));
    assert!(system.text(KEY).is_none() && system.text(&format!("{KEY}.pub")).is_none(), "{out}");
    assert!(out.contains("Rex's server stays for dev on this server"), "{out}");
    assert_eq!(rex_calls(&system), ["on dev"]);
    // The list stays, as the VM's does: turned on again, it needs no key given.
    assert!(system.text(LIST).unwrap().contains("AAAAPHONEKEY"));
    ok(&system, &["up", "--yes", "--host-shell"]);
    assert!(system.text(OWNERS).unwrap().starts_with("# >>> devbox host shell"));

    // A user who had no authorized_keys has none again.
    let system = host();
    system.remove_file(std::path::Path::new(OWNERS)).unwrap();
    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    assert_eq!(system.owner(OWNERS), Some((1000, 1000)));
    assert_eq!(system.metadata(std::path::Path::new(OWNERS)).unwrap().mode, 0o600);
    ok(&system, &["up", "--yes", "--no-host-shell"]);
    assert_eq!(system.text(OWNERS), None);
}

#[test]
fn down_takes_the_gateways_key_out_and_keeps_rex_and_the_list() {
    let system = host();
    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    rex_is_installed(&system);
    let out = ok(&system, &["down", "--yes"]);
    assert_eq!(system.text(OWNERS).as_deref(), Some(BEFORE), "{out}");
    assert!(system.text(KEY).is_none(), "{out}");
    assert!(out.contains("took the gateway's key out of /home/dev/.ssh/authorized_keys"), "{out}");
    assert!(out.contains("Rex's server for dev on this server, with their sessions"), "{out}");
    assert!(
        out.contains(
            "/etc/devbox/host_authorized_keys: the keys that may reach the server's own shell"
        ),
        "{out}"
    );
    assert_eq!(rex_calls(&system), ["on dev"]);
}

#[test]
fn the_host_shell_needs_a_key_of_its_own_and_takes_no_fingerprint() {
    let system = host();
    let (code, out, err) = devbox(&system, &["up", "--yes", "--host-shell"]);
    assert_ne!(code, ExitCode::SUCCESS, "{out}");
    assert!(
        err.contains("the server's own shell needs a key that may use it: in the Rex app, add a host with the Server Address ssh://host@devbox.example.com:22, and copy its public key; then run `devbox up --host-shell` on a terminal and paste it when asked, or pass it with --host-shell-key"),
        "{err}"
    );
    assert!(!system.text(GATEWAY_TOML).unwrap().contains("host_shell"));

    let (code, _, err) =
        devbox(&system, &["up", "--yes", "--host-shell", "--host-shell-key", "SHA256:PHONEKEY"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("--host-shell-key: that is a key's fingerprint, not the key"), "{err}");

    let (code, _, err) = devbox(&system, &["up", "--yes", "--host-shell-key", PHONE]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("pass --host-shell with it"), "{err}");

    let (code, _, err) = devbox(
        &system,
        &["up", "--yes", "--host-shell", "--host-shell-key", PHONE, "--host-user", "root"],
    );
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("never as root"), "{err}");
    assert_eq!(system.text(OWNERS).as_deref(), Some(BEFORE));
}

#[test]
fn ssh_keys_host_manages_the_hosts_list_apart_from_the_vms() {
    let system = host();
    let vm_keys = system.text("/etc/devbox/authorized_keys");
    let added = ok(&system, &["ssh", "keys", "--host", "add", PHONE, "--name", "phone"]);
    assert!(added.contains("Added phone") && added.contains("host@devbox.example.com"), "{added}");
    assert_eq!(system.text("/etc/devbox/authorized_keys"), vm_keys);
    let listed = ok(&system, &["ssh", "keys", "--host"]);
    assert!(listed.contains("phone") && listed.contains("SHA256:PHONEKEY"), "{listed}");
    // `ssh keys` lists every key, with where each may go: this one, the server only.
    let all = ok(&system, &["ssh", "keys"]);
    let line =
        all.lines().find(|line| line.contains("PHONEKEY")).unwrap_or_else(|| panic!("{all}"));
    assert!(line.contains(" server "), "{line}");
    let (code, _, err) = devbox(&system, &["ssh", "keys", "--host", "pair"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(err.contains("`devbox up --host-shell` turns it on"), "{err}");
    ok(&system, &["ssh", "keys", "--host", "remove", "phone"]);
    assert!(
        ok(&system, &["ssh", "keys", "--host"]).contains("No key may reach this server as host@")
    );
    // Both are changes in `devbox log`, each undone by one whole command on the host's list.
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let undos: Vec<&str> =
        kept.iter().rev().take(2).filter_map(|kept| kept.change.undo.as_deref()).collect();
    assert!(undos[0].starts_with("`devbox ssh keys --host add '"), "{undos:?}");
    assert!(undos[0].ends_with("' --name 'phone'`"), "{undos:?}");
    assert_eq!(undos[1], "`devbox ssh keys --host remove SHA256:PHONEKEY`");
}

#[test]
fn status_and_doctor_show_the_host_shell_only_while_it_is_on() {
    let system = host();
    let off = ok(&system, &["status", "--json"]);
    assert!(!off.contains("hostShell"), "{off}");
    let doctor: Value =
        serde_json::from_str(&ok_or_unhealthy(&system, &["doctor", "--json"])).unwrap();
    assert!(!doctor.to_string().contains("host-shell"));

    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    let status = ok(&system, &["status"]);
    assert!(
        status.contains("  Server      its own shell is on: ssh host@devbox.example.com, as dev on this server; keys: rex@phone (SHA256:PHONEKEY)\n"),
        "{status}"
    );
    let json: Value = serde_json::from_str(&ok(&system, &["status", "--json"])).unwrap();
    assert_eq!(json["hostShell"]["on"], true);
    assert_eq!(json["hostShell"]["keys"][0]["fingerprint"], "SHA256:PHONEKEY");

    // The host's sshd answers with the key that was recorded; Rex is not installed yet.
    system.program("ssh-keyscan", |command| {
        (command.args.last().map(String::as_str) == Some("127.0.0.1"))
            .then(|| printed(&format!("127.0.0.1 {SSHD_KEY}\n")))
            .flatten()
    });
    let doctor: Value =
        serde_json::from_str(&ok_or_unhealthy(&system, &["doctor", "--json"])).unwrap();
    let result = |id: &str| {
        doctor["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["id"] == id)
            .map(|check| check["result"].clone())
    };
    assert_eq!(result("host-shell-sshd"), Some("ok".into()), "{doctor:#}");
    assert_eq!(result("host-shell-key"), Some("ok".into()));
    assert_eq!(result("host-shell-rex"), Some("fail".into()));
    assert_eq!(result("host-shell-keys"), Some("ok".into()));
    rex_is_installed(&system);
    let doctor: Value =
        serde_json::from_str(&ok_or_unhealthy(&system, &["doctor", "--json"])).unwrap();
    let rex = doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "host-shell-rex")
        .unwrap();
    assert_eq!(rex["result"], "ok");
}

/// What `devbox doctor` printed, whether every other check of the fake host passed or not.
fn ok_or_unhealthy(system: &FakeSystem, args: &[&str]) -> String {
    devbox(system, args).1
}

/// Answers what is asked: the host shell's key (a fingerprint first, which is refused, then the
/// key), yes to every [y/N], Enter to everything else. What was asked is kept.
#[allow(clippy::unnecessary_wraps)] // the shape `talk::Answers` takes
fn person(asked: &std::cell::RefCell<Vec<String>>, question: &str) -> Option<String> {
    asked.borrow_mut().push(question.to_owned());
    let tries = asked.borrow().iter().filter(|q| q.contains("public key")).count();
    Some(if question.contains("public key") && tries == 1 {
        "SHA256:PHONEKEY".to_owned()
    } else if question.contains("public key") {
        PHONE.to_owned()
    } else if question.ends_with("[y/N] ") {
        "y".to_owned()
    } else {
        String::new()
    })
}

#[test]
fn at_a_terminal_up_asks_for_the_key_and_down_asks_about_rex() {
    use devbox_core::commands::{self, Front, NoExtras, UpFlags};
    use devbox_core::setup::{DownOptions, UpOptions};
    let system = host();
    let asked = std::cell::RefCell::new(Vec::new());
    let ask = |question: &str, _: bool| person(&asked, question);
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let options = UpOptions { host_shell: Some(true), ..UpOptions::default() };
    commands::up(&front, options, &UpFlags::default(), &mut NoExtras, &mut Vec::new()).unwrap();
    let questions = asked.borrow().join("");
    let flat = questions.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("That one does not work: that is a key's fingerprint, not the key"),
        "{questions}"
    );
    assert!(system.text(LIST).unwrap().contains("AAAAPHONEKEY"));
    assert!(system.text(OWNERS).unwrap().starts_with("# >>> devbox host shell"));

    // down asks whether Rex's server goes too: yes, here.
    rex_is_installed(&system);
    asked.borrow_mut().clear();
    let mut out = Vec::new();
    commands::down(&front, &DownOptions::default(), false, &mut out).unwrap();
    let questions = asked.borrow().join("");
    assert!(
        questions.contains("Rex's server for dev runs on this server\n")
            && questions.contains("Also stop Rex's server? [y/N] "),
        "{questions}"
    );
    assert_eq!(rex_calls(&system), ["on dev", "off dev"]);
    assert!(
        String::from_utf8(out).unwrap().contains("Stopped Rex's server for dev on this server")
    );
    assert_eq!(system.text(OWNERS).as_deref(), Some(BEFORE));
}

#[test]
fn no_host_shell_at_a_terminal_asks_about_rex_and_keeps_it_on_enter() {
    use devbox_core::commands::{self, Front, NoExtras, UpFlags};
    use devbox_core::setup::UpOptions;
    let system = host();
    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    rex_is_installed(&system);
    let asked = std::cell::RefCell::new(Vec::new());
    let ask = |question: &str, _: bool| {
        asked.borrow_mut().push(question.to_owned());
        // Enter at Rex's question, yes to applying the plan.
        Some(if question.ends_with("Apply? [y/N] ") { "y" } else { "" }.to_owned())
    };
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let options = UpOptions { host_shell: Some(false), ..UpOptions::default() };
    commands::up(&front, options, &UpFlags::default(), &mut NoExtras, &mut Vec::new()).unwrap();
    assert!(asked.borrow().iter().any(|q| q.contains("Rex's server for dev runs on this server")));
    assert_eq!(rex_calls(&system), ["on dev"]);
    assert_eq!(system.text(OWNERS).as_deref(), Some(BEFORE));
}

/// `up`'s "Apply?" is a question like every other, with its Now: how many
/// changes are planned and what they are about.
#[test]
fn ups_apply_question_says_now_what_is_planned() {
    use devbox_core::commands::{self, Front, NoExtras, UpFlags};
    use devbox_core::setup::UpOptions;
    let system = host();
    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    let asked = std::cell::RefCell::new(Vec::new());
    let ask = |question: &str, _: bool| {
        asked.borrow_mut().push(question.to_owned());
        Some("n".to_owned())
    };
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let options = UpOptions { idle: Some("20m".to_owned()), ..UpOptions::default() };
    commands::up(&front, options, &UpFlags::default(), &mut NoExtras, &mut Vec::new()).unwrap();
    let asked = asked.borrow();
    let apply = asked.iter().find(|q| q.ends_with("Apply? [y/N] ")).expect("asked to apply");
    let words = apply.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("Now: 5 changes are planned, listed above ("), "{apply}");
    assert!(words.contains("replace /etc/devbox/devbox.toml; and 2 more)."), "{apply}");
}

/// Adding a key to the server's list names the key that was added, as that list names it, and
/// says whether the server's own shell is on.
#[test]
fn a_key_added_to_the_servers_list_is_named_as_added_and_the_shells_state_is_said() {
    let system = host();
    ok(&system, &["ssh", "keys", "add", PHONE, "--name", "one"]);
    // The shell is off: the key reaches the server once it is on.
    let off = ok(&system, &["ssh", "keys", "--host", "add", PHONE, "--name", "two"]);
    assert!(
        off.starts_with("Added two (ED25519 SHA256:PHONEKEY), which the devbox's list names one. It can reach this server as host@devbox.example.com once the server's own shell is on (`devbox up --host-shell`)\n"),
        "{off}"
    );
    // The shell is on: it reaches the server now.
    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    let on = ok(&system, &["ssh", "keys", "--host", "add", OTHER, "--name", "three"]);
    assert!(
        on.starts_with("Added three (ED25519 SHA256:OTHERKEY). It can reach this server as host@devbox.example.com now: the server's own shell is on\n"),
        "{on}"
    );
}

proptest::proptest! {
    /// Whatever the user's authorized_keys holds (any lines, any line endings, with or without
    /// one at the end), devbox's block in and out again leaves it byte for byte; put in twice,
    /// there is one block.
    #[test]
    fn the_block_in_and_out_leaves_authorized_keys_byte_for_byte(text in "([ -~]{0,40}(\n|\r\n)?){0,6}") {
        use devbox_core::setup::host_shell::{with_block, without_block};
        proptest::prop_assume!(!text.contains("devbox host shell"));
        let key = "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY";
        let added = with_block(&text, key);
        proptest::prop_assert_eq!(without_block(&added), text.clone());
        proptest::prop_assert_eq!(with_block(&added, key), added.clone());
        proptest::prop_assert_eq!(without_block(&with_block(&added, "ssh-ed25519 AAAAOTHER")), text);
    }
}

/// A key goes by one name everywhere, the devbox's: never `iphone-rex` in `ssh keys` and its own
/// comment, `rex@iPhone`, in `status`'s host shell line. The listing says the server's own name
/// for it beside that one when they differ, since that is the name the server's list has.
#[test]
fn a_key_has_one_name_in_every_list_and_line() {
    let system = host();
    ok(&system, &["up", "--yes", "--host-shell", "--host-shell-key", PHONE]);
    ok(&system, &["ssh", "keys", "add", PHONE, "--name", "iphone-rex"]);
    let status = ok(&system, &["status"]);
    assert!(status.contains("keys: iphone-rex (SHA256:PHONEKEY)"), "{status}");
    let all = ok(&system, &["ssh", "keys"]);
    assert!(all.contains("\niphone-rex (rex@phone in the server's list)  "), "{all}");
    let host = ok(&system, &["ssh", "keys", "--host"]);
    assert!(host.contains("\niphone-rex (rex@phone in the server's list)  "), "{host}");
}
