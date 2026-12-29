//! `devbox passcode` and the end of a first `devbox up`: the one-time link where the passcode of
//! DevRex is chosen, whose key only the person who runs it sees.

use std::process::ExitCode;

use devbox_core::commands::{self, Front, NoExtras, UpFlags};
use devbox_core::fake::FakeSystem;
use devbox_core::setup::{self, UpOptions, Yes, passcode};
use devbox_core::talk::{Answers, Terminal};
use devbox_tests::hosts::{LINK, NOBODY_IN, dokploy};

fn devbox(system: &FakeSystem, args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let all = std::iter::once("devbox").chain(args.iter().copied());
    let code = devbox_cli::run_on(system, all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn fresh() -> UpOptions {
    UpOptions { domain: Some("example.com".to_owned()), ..UpOptions::default() }
}

fn set_up() -> FakeSystem {
    let system = dokploy();
    system.set_now(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_798_000_000));
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    system
}

/// Without a terminal only the link is printed, and the gateway is given a hash of its key and until
/// when it holds: the file the gateway's own tests read (`tests/fixtures/contracts/passcode.json`).
#[test]
fn the_link_is_printed_once_and_the_gateway_gets_a_hash_of_its_key() {
    let system = set_up();
    let (code, out, err) = devbox(&system, &["passcode"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let key = out.strip_prefix("https://dev.example.com/link/").unwrap().trim_end();
    assert_eq!(key.len(), 64);
    let file: serde_json::Value =
        serde_json::from_str(&system.text("/etc/devbox/passcode.json").unwrap()).unwrap();
    assert_eq!(
        file,
        serde_json::json!({"v": 1, "hash": devbox_core::sha256::hex(key.as_bytes()), "until": 1_798_000_600_000_i64})
    );
    let golden: serde_json::Value =
        serde_json::from_str(&devbox_tests::read("tests/fixtures/contracts/passcode.json"))
            .unwrap();
    let keys =
        |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!((keys(&file), &file["until"]), (keys(&golden), &golden["until"]));
    assert!(system.files().values().all(|(_, text)| !text.contains(key)), "it is in no file");

    let (_, json, _) = devbox(&system, &["passcode", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(json["url"].as_str().unwrap().starts_with("https://dev.example.com/link/"), "{json}");

    // A server that is not set up has nothing to sign in to.
    let (code, _, err) = devbox(&dokploy(), &["passcode"]);
    assert_eq!(code, ExitCode::from(2));
    assert!(err.starts_with("devbox passcode: this server is not set up."), "{err}");
}

/// At a terminal the link comes with a code for a phone's camera, and the command ends by itself.
#[test]
fn at_a_terminal_it_waits_until_the_passcode_is_chosen() {
    let system = set_up();
    let nobody = |_: &str, _: bool| None;
    let terminal = Answers::new(&nobody);
    let front = Front { system: &system, program: "moi devbox", terminal: &terminal };
    LINK.set(vec!["gone", "new", "new", "open", "used"]);
    let mut out = Vec::new();
    let done = commands::passcode(&front, false, &mut out).unwrap();
    assert_eq!(done, commands::Done { code: 0, changed: true });
    let out = String::from_utf8(out).unwrap();
    let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("https://dev.example.com/link/"), "{out}");
    assert!(flat.contains("It works once, for 10 minutes."), "{out}");
    assert!(out.contains("█▀▀▀▀▀█") || out.contains(" ▄▄▄▄▄ "), "a code for the camera: {out}");
    let changes = terminal.changes().since(0);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].what, "the passcode of DevRex");
    assert!(changes[0].why.contains("`moi devbox passcode`"), "{changes:?}");

    // Nobody opens it: it says so once it holds no longer, with the command that gives another.
    LINK.set(vec!["new"]);
    let mut out = Vec::new();
    let done = commands::passcode(&front, false, &mut out).unwrap();
    assert_eq!(done, commands::Done { code: 1, changed: false });
    let out = String::from_utf8(out).unwrap();
    assert!(out.ends_with("Nobody used the link. `moi devbox passcode` gives another.\n"), "{out}");

    // A gateway that does not take it is not waited for.
    LINK.set(vec!["gone"]);
    let failed = commands::passcode(&front, false, &mut Vec::new()).unwrap_err().to_string();
    assert!(failed.contains("`moi devbox doctor` says what is wrong with it"), "{failed}");
}

/// The end of an `up` on a server where nobody can sign in yet.
#[test]
fn a_first_up_ends_with_the_passcode() {
    NOBODY_IN.set(true);
    LINK.set(vec!["new", "used"]);
    let system = dokploy();
    let agree = |question: &str, _: bool| {
        Some(if question.ends_with("[y/N] ") { "y" } else { "" }.to_owned())
    };
    let terminal = Answers::new(&agree);
    let front = Front { system: &system, program: "devbox", terminal: &terminal };
    let mut out = Vec::new();
    commands::up(&front, fresh(), &UpFlags::default(), &mut NoExtras, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.ends_with("Your devbox is ready.\n"), "{out}");
    assert!(out.contains("https://dev.example.com/link/"), "{out}");

    // With nobody there, as at night after an update: the command, and nothing that waits.
    NOBODY_IN.set(true);
    let system = dokploy();
    let (code, out, err) = devbox(&system, &["up", "--domain", "example.com", "--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(
        out.contains("\nNobody can sign in to DevRex yet: `devbox passcode` on this server gives the link where you choose your passcode.\n"),
        "{out}"
    );
    assert!(system.text("/etc/devbox/passcode.json").is_none());
    // `status` and `doctor` say it too, until there is one.
    let (_, status, _) = devbox(&system, &["status"]);
    assert!(status.contains("✗ nobody can sign in yet: `devbox passcode`"), "{status}");
    let (code, doctor, _) = devbox(&system, &["doctor"]);
    assert_eq!(code, ExitCode::from(1));
    assert!(
        doctor.contains("  ✗ Somebody can sign in to DevRex — no passcode is chosen yet\n"),
        "{doctor}"
    );
}

/// Where DevRex is follows the domain, a name given for it, and what an embedder gives for the house.
#[test]
fn where_devrex_is_follows_what_up_is_told() {
    let system = set_up();
    let place = || passcode::devrex(&system, &setup::Paths::default()).unwrap();
    let home =
        vec![passcode::HomeAddress { host: "dev.home".to_owned(), code: "code.home".to_owned() }];
    let options = UpOptions {
        dev_host: Some("agents.example.com".to_owned()),
        home: Some(home.clone()),
        ..UpOptions::default()
    };
    setup::up(&system, &options, &mut Yes).unwrap();
    assert_eq!(
        (place().host.as_str(), place().party.as_str()),
        ("agents.example.com", "example.com")
    );
    // Kept by a later run that says nothing of it.
    setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!((place().host.as_str(), place().home), ("agents.example.com", home));
    // Another domain: its own names.
    let moved = UpOptions { domain: Some("example.org".to_owned()), ..UpOptions::default() };
    setup::up(&system, &moved, &mut Yes).unwrap();
    assert_eq!(
        (place().host.as_str(), place().code.as_str(), place().party.as_str()),
        ("dev.example.org", "code.example.org", "example.org")
    );
    let routes = system.text("/etc/dokploy/traefik/dynamic/devbox.yml").unwrap();
    assert!(
        routes.contains("Host(`dev.example.org`)") && routes.contains("Host(`code.example.org`)")
    );
    // The file as the gateway's tests read it.
    let golden = devbox_tests::read("tests/fixtures/contracts/dev.json");
    let parsed: passcode::DevRex = serde_json::from_str(&golden).unwrap();
    assert_eq!(serde_json::to_string(&parsed).unwrap() + "\n", golden);
}
