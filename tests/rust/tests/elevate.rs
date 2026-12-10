//! Running the host commands as root without typing `sudo`: when devbox starts itself again
//! through sudo, and when not (ARCHITECTURE.md § Setup, Running as root).

use std::ffi::OsString;
use std::path::Path;

use devbox_cli::elevate::{self, Decision};
use devbox_core::fake::FakeSystem;

const EXE: &str = "/usr/local/bin/devbox";

fn host(uid: u32, sudo: bool) -> FakeSystem {
    let system = FakeSystem::new();
    system.put("/proc/self/status", format!("Name:\tdevbox\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\n"));
    if sudo {
        system.put("/usr/bin/sudo", "#!/bin/sh\n");
    }
    system
}

fn decide(system: &FakeSystem, args: &[&str], env: &[&str]) -> Result<Decision, String> {
    let args: Vec<OsString> =
        std::iter::once("devbox").chain(args.iter().copied()).map(OsString::from).collect();
    let env: Vec<String> = env.iter().map(ToString::to_string).collect();
    elevate::decide(system, &args, Path::new(EXE), &env)
}

fn sudo(decision: Result<Decision, String>) -> devbox_core::system::Command {
    match decision {
        Ok(Decision::Sudo(command)) => command,
        other => panic!("expected sudo, got {other:?}"),
    }
}

#[test]
fn a_host_command_goes_through_sudo_with_the_same_arguments() {
    let command =
        sudo(decide(&host(1000, true), &["up", "--dry-run", "--domain", "example.com"], &["HOME"]));
    assert_eq!(command.program, "/usr/bin/sudo");
    assert_eq!(
        command.args,
        ["--preserve-env=DEVBOX_ELEVATED", "--", EXE, "up", "--dry-run", "--domain", "example.com"]
    );
    assert_eq!(command.env, [("DEVBOX_ELEVATED".to_owned(), "1".to_owned())]);
}

#[test]
fn every_host_command_needs_root() {
    let system = host(1000, true);
    for args in [
        &["up"][..],
        &["down", "--dry-run"],
        &["update", "--dry-run"],
        &["status"],
        &["doctor"],
        &["ssh", "keys"],
        &["ssh", "connect"],
        &["ntfy", "show"],
        &["password", "wake"],
    ] {
        assert!(matches!(decide(&system, args, &[]), Ok(Decision::Sudo(_))), "{args:?}");
    }
}

#[test]
fn devbox_s_variables_and_the_github_token_go_along_and_nothing_else() {
    let env = ["DEVBOX_ETC", "GITHUB_TOKEN", "GH_TOKEN", "AWS_SECRET_ACCESS_KEY", "EDITOR"];
    let command = sudo(decide(&host(1000, true), &["up"], &env));
    assert_eq!(command.args[0], "--preserve-env=DEVBOX_ELEVATED,DEVBOX_ETC,GH_TOKEN,GITHUB_TOKEN");
}

#[test]
fn the_terminal_s_settings_go_along_so_that_it_looks_the_same_as_root() {
    let env = ["NO_COLOR", "DEVBOX_PLAIN", "COLUMNS", "TERM", "LS_COLORS"];
    let command = sudo(decide(&host(1000, true), &["up"], &env));
    assert_eq!(
        command.args[0],
        "--preserve-env=COLUMNS,DEVBOX_ELEVATED,DEVBOX_PLAIN,NO_COLOR,TERM"
    );
}

#[test]
fn the_vm_s_commands_never_ask() {
    let system = host(1000, true);
    for args in
        [&["sync"][..], &["busy"], &["context", "--print"], &["alerts", "test"], &["maintain"]]
    {
        assert!(matches!(decide(&system, args, &[]), Ok(Decision::Run)), "{args:?}");
    }
    // in the VM, even `status` is the owner's
    system.put("/usr/local/sbin/devbox-root", "");
    assert!(matches!(decide(&system, &["status"], &[]), Ok(Decision::Run)));
}

#[test]
fn root_help_and_usage_errors_run_as_they_are() {
    assert!(matches!(decide(&host(0, true), &["up"], &[]), Ok(Decision::Run)));
    let user = host(1000, true);
    for args in [&["--help"][..], &["--version"], &["bogus"], &["up", "--help"]] {
        assert!(matches!(decide(&user, args, &[]), Ok(Decision::Run)), "{args:?}");
    }
}

#[test]
fn devbox_no_sudo_turns_it_off() {
    let system = host(1000, true);
    system.set_env("DEVBOX_NO_SUDO", "1");
    assert!(matches!(decide(&system, &["up"], &[]), Ok(Decision::Run)));
    system.set_env("DEVBOX_NO_SUDO", "0");
    assert!(matches!(decide(&system, &["up"], &[]), Ok(Decision::Sudo(_))));
}

#[test]
fn without_sudo_it_says_what_to_do() {
    let error = decide(&host(1000, false), &["up"], &[]).expect_err("an error");
    assert_eq!(error, "needs root: run it as root (there is no sudo on this machine)");
}

#[test]
fn sudo_that_does_not_make_root_is_not_tried_again() {
    let system = host(1000, true);
    system.set_env("DEVBOX_ELEVATED", "1");
    let error = decide(&system, &["up"], &[]).expect_err("an error");
    assert!(error.starts_with("needs root: sudo ran devbox, but not as root"), "{error}");
}

#[test]
fn through_sudo_the_width_is_still_the_terminal_s() {
    let command = sudo(decide(&host(1000, true), &["up"], &["NO_COLOR"]));
    let command = elevate::with_width(command, Some(38));
    assert_eq!(command.args[0], "--preserve-env=COLUMNS,DEVBOX_ELEVATED,NO_COLOR");
    assert!(command.env.contains(&("COLUMNS".to_owned(), "38".to_owned())), "{:?}", command.env);
    // A stale COLUMNS of the user's gives way to the width the terminal says now.
    let command = sudo(decide(&host(1000, true), &["up"], &["COLUMNS"]));
    let command = elevate::with_width(command, Some(38));
    assert_eq!(command.args[0], "--preserve-env=COLUMNS,DEVBOX_ELEVATED");
    assert_eq!(command.env.iter().filter(|(name, _)| name == "COLUMNS").count(), 1);
    // And the devbox sudo starts falls back on it when it cannot ask the terminal itself.
    let style = devbox_core::ui::Style::detect(
        "devbox",
        &|name| (name == "COLUMNS").then(|| "38".to_owned()),
        true,
        true,
        None,
    );
    assert_eq!(style.width, 38);
    // Without a terminal to ask, nothing is added.
    let plain = sudo(decide(&host(1000, true), &["up"], &[]));
    assert_eq!(elevate::with_width(plain, None).env.len(), 1);
}
