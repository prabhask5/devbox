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

/// The commands a help lists, in its order (clap's own `help` aside).
fn listed(system: &FakeSystem, args: &[&str]) -> Vec<String> {
    let (code, out, err) = on(system, args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let commands = out.split_once("\nCommands:\n").unwrap().1.split_once("\n\n").unwrap().0;
    commands
        .lines()
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| *name != "help")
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
    for help in [&["--help"][..], &["help"]] {
        assert_eq!(listed(&server, help), of_server);
        assert_eq!(listed(&neither, help), of_server);
        assert_eq!(listed(&vm, help), commands::DEVBOX_COMMANDS);
    }
    for (name, typed) in devbox_cli::every_command() {
        let placed = of_server.contains(&name.as_str())
            || commands::DEVBOX_COMMANDS.contains(&name.as_str());
        assert_eq!(placed, typed, "{name}: which of the two lists is it on?");
    }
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
                        "devbox: `devbox {name}` runs in the devbox, not on the server: `ssh devbox`, then type it there\n"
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
    for args in [&["bogus"][..], &[], &["password", "root"]] {
        let (code, out, err) = devbox(args);
        assert_eq!(code, ExitCode::from(2), "{args:?}");
        assert_eq!(out, "", "{args:?}");
        assert!(err.starts_with("error:") || err.contains("Usage: devbox"), "{args:?}: {err}");
    }
}
