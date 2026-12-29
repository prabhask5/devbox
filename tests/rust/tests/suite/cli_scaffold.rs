//! The `devbox` command line itself: help, version, usage errors.

use std::process::ExitCode;

use devbox_core::commands;
use devbox_core::fake::FakeSystem;
use devbox_core::setup::Paths;
use devbox_core::{kept, talk};

fn devbox(args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code =
        devbox_cli::run(std::iter::once("devbox").chain(args.iter().copied()), &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// The commands a help lists, in its order.
fn listed(system: &FakeSystem, args: &[&str]) -> Vec<String> {
    let (code, out, err) = on(system, args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let commands = out.split_once("\nCommands:\n").unwrap().1.split_once("\n\n").unwrap().0;
    commands
        .lines()
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

fn on(system: &FakeSystem, args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = std::iter::once("devbox").chain(args.iter().copied());
    let code = devbox_cli::run_on(system, args, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// A server devbox is set up on, the devbox, and a machine that is neither.
fn places() -> (FakeSystem, FakeSystem, FakeSystem) {
    let server = FakeSystem::new();
    server.put("/etc/devbox/devbox.toml", devbox_tests::read("tests/fixtures/setup/devbox.toml"));
    let vm = FakeSystem::new();
    vm.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
    vm.set_env("HOME", "/home/dev");
    (server, vm, FakeSystem::new())
}

/// The help lists every command that runs where it is asked, and none that does not: the
/// server's on a server (also before the first `devbox up`), the devbox's in the devbox. Every
/// command a person types is on one of the two lists, or on both.
#[test]
fn the_help_lists_every_command_that_runs_here_and_no_other() {
    let (server, vm, neither) = places();
    let of_server: Vec<&str> = commands::HOST_COMMANDS.iter().map(|command| command.name).collect();
    for help in ["--help", "-h"] {
        assert_eq!(listed(&server, &[help]), of_server);
        assert_eq!(listed(&neither, &[help]), of_server);
        assert_eq!(listed(&vm, &[help]), commands::DEVBOX_COMMANDS);
    }
    for (name, typed) in devbox_cli::every_command() {
        let placed = of_server.contains(&name.as_str())
            || commands::DEVBOX_COMMANDS.contains(&name.as_str());
        assert_eq!(placed, typed, "{name}: which of the two lists is it on?");
    }
}

/// Every command at any depth, as it is typed after `devbox`, with what its help says.
fn every_help(system: &FakeSystem) -> Vec<(Vec<String>, String)> {
    let mut all = Vec::new();
    let mut open: Vec<Vec<String>> =
        devbox_cli::every_command().into_iter().map(|(name, _)| vec![name]).collect();
    while let Some(path) = open.pop() {
        let words: Vec<&str> = path.iter().map(String::as_str).chain(["--help"]).collect();
        let (code, out, err) = on(system, &words);
        assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{path:?}");
        if out.contains("\nCommands:\n") {
            open.extend(listed(system, &words).into_iter().map(|sub| [&path[..], &[sub]].concat()));
        }
        all.push((path, out));
    }
    all
}

/// `--help` is the one way to ask, for every command at any depth: also before the command. The
/// word `help` is no command, and is refused with the line that works, wherever a name could not
/// stand; a name may be `help`.
#[test]
fn help_is_asked_for_with_the_flag_alone() {
    let (server, _, _) = places();
    let every = every_help(&server);
    assert!(every.iter().any(|(path, _)| path.join(" ") == "archive clean"), "nothing nested");
    for (path, help) in &every {
        let words: Vec<&str> = path.iter().map(String::as_str).collect();
        let typed = format!("devbox {}", path.join(" "));
        assert!(help.contains(&format!("Usage: {typed}")), "{typed}: {help}");
        assert!(!help.contains("\n  help "), "{typed} lists a help command: {help}");

        let (code, first, _) = on(&server, &[&["--help"], &words[..]].concat());
        assert_eq!((code, &first), (ExitCode::SUCCESS, help), "devbox --help {}", path.join(" "));

        let refused = format!("error: there is no `help` command: type `{typed} --help`\n");
        let (code, out, err) = on(&server, &[&["help"], &words[..]].concat());
        assert_eq!((code, out.as_str(), &err), (ExitCode::from(2), "", &refused));
        if !help.contains("\nArguments:\n") {
            let (code, out, err) = on(&server, &[&words[..], &["help"]].concat());
            assert_eq!((code, out.as_str(), &err), (ExitCode::from(2), "", &refused));
        }
    }
    let says = |args: &[&str]| on(&server, args).2;
    assert_eq!(says(&["help"]), "error: there is no `help` command: type `devbox --help`\n");
    // One of two words, and `help` is neither.
    assert!(says(&["passcode", "help"]).contains("type `devbox passcode --help`"));
    // A name: no change holds the word, which is an answer and not a refusal.
    assert_eq!(on(&server, &["log", "help"]).0, ExitCode::SUCCESS);
    // A command that is not there is said to be missing, with the flag before it too.
    assert!(says(&["--help", "statsu"]).contains("unrecognized subcommand 'statsu'"));
}

/// A command typed in the other place is told where it runs, whatever its arguments, and nothing
/// of it is done; its own help still answers there. What devbox calls itself, and a machine that
/// is neither, are refused nothing.
#[test]
fn a_command_typed_in_the_other_place_says_where_it_runs() {
    let (server, vm, neither) = places();
    for (name, typed) in devbox_cli::every_command() {
        let runs_on_server = commands::host_command(&name).is_some();
        let runs_in_devbox = commands::DEVBOX_COMMANDS.contains(&name.as_str());
        if !typed {
            continue;
        }
        if !runs_on_server {
            let before = server.files();
            let (code, out, err) = on(&server, &[&name]);
            // One with a subcommand to name is a usage error first, as everywhere.
            if err.starts_with("devbox:") {
                assert_eq!((code, out.as_str()), (ExitCode::from(2), ""), "{name}");
                assert_eq!(
                    err,
                    format!(
                        "devbox: `devbox {name}` runs in the devbox, not on the server: open a terminal in DevRex and type it there\n"
                    )
                );
            } else {
                assert!(err.contains(&format!("Usage: devbox {name}")), "{name}: {err}");
            }
            assert_eq!(server.files(), before, "{name}");
            assert!(server.ran().is_empty(), "{name}");
        }
        if !runs_in_devbox {
            let (code, out, err) = on(&vm, &[&name]);
            if err.starts_with("devbox:") {
                assert_eq!((code, out.as_str()), (ExitCode::from(2), ""), "{name}");
                assert_eq!(
                    err,
                    format!(
                        "devbox: `devbox {name}` runs on the server, not in the devbox: type it there\n"
                    )
                );
            } else {
                assert!(err.contains(&format!("Usage: devbox {name}")), "{name}: {err}");
            }
        }
        for system in [&server, &vm] {
            let (code, out, _) = on(system, &[&name, "--help"]);
            assert_eq!(code, ExitCode::SUCCESS, "{name}");
            assert!(out.contains(&format!("Usage: devbox {name}")), "{name}: {out}");
        }
    }
    let (_, _, err) = on(&neither, &["sync", "--list"]);
    assert!(!err.contains("runs in the devbox"), "{err}");
    let (_, _, err) = on(&server, &["nudge"]);
    assert!(!err.contains("runs in the devbox"), "{err}");
}

/// `devbox log` runs in both places, each with its own changes; an embedder's own are among the
/// server's, in the order they were made.
#[test]
fn log_shows_the_changes_of_where_it_runs() {
    let (server, vm, _) = places();
    let change = |what: &str| talk::Change::new(talk::Place::Server, what, "you asked");
    kept::keep(&server, &kept::file(&Paths::default()), &[change("the server's")]).unwrap();
    let state = std::path::Path::new("/home/dev/.local/state/devbox").join(kept::FILE);
    kept::keep(&vm, &state, &[change("the VM's")]).unwrap();
    for (system, says, other) in
        [(&server, "the server's", "the VM's"), (&vm, "the VM's", "the server's")]
    {
        let (code, out, err) = on(system, &["log"]);
        assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
        assert!(out.contains(says) && !out.contains(other), "{out}");
    }

    let agreeing = |_: &str, _: bool| None;
    let front = commands::Front {
        system: &server,
        program: "moi devbox",
        terminal: &talk::Answers::new(&agreeing),
    };
    let more =
        vec![talk::Kept { time: "2020-01-01T00:00:00Z".to_owned(), change: change("moi's own") }];
    let mut out = Vec::new();
    commands::log(&front, more, (None, true), &mut out).unwrap();
    let all: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let what: Vec<&str> =
        all.as_array().unwrap().iter().filter_map(|c| c["what"].as_str()).collect();
    assert_eq!(what, ["moi's own", "the server's"]);
}

#[test]
fn version_prints_on_stdout() {
    let (code, out, err) = devbox(&["--version"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(out, format!("devbox {}\n", env!("CARGO_PKG_VERSION")));
    assert_eq!(err, "");
}

#[test]
fn unknown_commands_are_usage_errors_on_stderr() {
    for args in [&["bogus"][..], &[], &["passcode", "root"]] {
        let (code, out, err) = devbox(args);
        assert_eq!(code, ExitCode::from(2), "{args:?}");
        assert_eq!(out, "", "{args:?}");
        assert!(err.starts_with("error:") || err.contains("Usage: devbox"), "{args:?}: {err}");
    }
}
