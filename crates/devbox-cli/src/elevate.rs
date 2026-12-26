//! Running the host commands as root without typing `sudo` (ARCHITECTURE.md § Setup, Running as
//! root).
//!
//! A host command (`up`, `down`, `update`, `status`, `doctor`, `ssh`, `ntfy`, `password`) started by
//! another user is started again through `sudo` with the same arguments: sudo asks for the password,
//! and the command runs as if it had been typed after `sudo`. In the VM nothing is ever elevated: its
//! commands run as the user. devbox's own variables (`DEVBOX_*`) and the GitHub token
//! (`GITHUB_TOKEN`, `GH_TOKEN`) go along by name, and so do the terminal's settings
//! ([`devbox_core::ui::VARIABLES`]: `NO_COLOR`, `COLUMNS`, …); nothing else does.

use std::ffi::OsString;
use std::path::Path;

use clap::Parser;
use devbox_core::system::{Command as Run, System};

use crate::{Cli, Command, in_vm};

/// Where sudo is looked for, in order.
pub const SUDO: [&str; 2] = ["/usr/bin/sudo", "/bin/sudo"];

/// Set in the environment of the devbox that sudo starts, so that a sudo that does not make root
/// is not tried again in a loop.
pub const ELEVATED: &str = "DEVBOX_ELEVATED";

/// Turns elevation off when set to anything but `0`.
pub const OFF: &str = "DEVBOX_NO_SUDO";

/// What `devbox` does with its command line.
#[derive(Debug)]
pub enum Decision {
    /// Run the command in this process.
    Run,
    /// Run this instead (sudo, then devbox with the same arguments) and exit with its exit code.
    Sudo(Run),
}

/// Whether the command acts on the host as root: every host command, and none in the VM.
fn needs_root(system: &dyn System, command: &Command) -> bool {
    !in_vm(system)
        && matches!(
            command,
            Command::Up(_)
                | Command::Down { .. }
                | Command::Update { .. }
                | Command::Status { .. }
                | Command::Sleep { .. }
                | Command::Doctor { .. }
                | Command::Ssh { .. }
                | Command::Pair { .. }
                | Command::Ntfy { .. }
                | Command::Password { .. }
                | Command::Archive { .. }
        )
}

/// True when this process runs as root, from `/proc/self/status`.
fn is_root(system: &dyn System) -> bool {
    system
        .read(Path::new("/proc/self/status"))
        .ok()
        .and_then(|status| {
            String::from_utf8_lossy(&status).lines().find_map(|line| {
                line.strip_prefix("Uid:").map(|ids| ids.split_whitespace().nth(1) == Some("0"))
            })
        })
        .unwrap_or(false)
}

/// Whether and how to start again through sudo. `args` is the whole command line (the program
/// name first), `exe` this binary, `env` the names of the variables set in this process. A command
/// line that does not parse runs as it is, so that clap reports it.
///
/// # Errors
///
/// When the command needs root and cannot get it: there is no sudo, or sudo already ran devbox and
/// it still is not root. The message says what to do.
pub fn decide(
    system: &dyn System,
    args: &[OsString],
    exe: &Path,
    env: &[String],
) -> Result<Decision, String> {
    let Ok(cli) = Cli::try_parse_from(args) else { return Ok(Decision::Run) };
    let off = system.env(OFF).is_some_and(|v| !v.is_empty() && v != "0");
    if off || !needs_root(system, &cli.command) || is_root(system) {
        return Ok(Decision::Run);
    }
    if system.env(ELEVATED).is_some() {
        return Err("needs root: sudo ran devbox, but not as root; run it as root".into());
    }
    let Some(sudo) = SUDO.iter().find(|path| system.exists(Path::new(path))) else {
        return Err("needs root: run it as root (there is no sudo on this machine)".into());
    };
    let mut keep: Vec<&str> = env
        .iter()
        .map(String::as_str)
        .filter(|name| {
            name.starts_with("DEVBOX_")
                || matches!(*name, "GITHUB_TOKEN" | "GH_TOKEN")
                || devbox_core::ui::VARIABLES.contains(name)
        })
        .chain([ELEVATED])
        .collect();
    keep.sort_unstable();
    keep.dedup();
    let mut run_args =
        vec![format!("--preserve-env={}", keep.join(",")), "--".into(), exe.display().to_string()];
    run_args.extend(args.iter().skip(1).map(|a| a.to_string_lossy().into_owned()));
    Ok(Decision::Sudo(Run::new(sudo, run_args).env(ELEVATED, "1")))
}

/// `command` (sudo, from [`decide`]) with the terminal's width now, `width`, passed along as
/// `COLUMNS`: the devbox that sudo starts asks its own terminal at every redraw, and this is what
/// it falls back on when it cannot (a sudo that gives it no terminal), in place of 80.
#[must_use]
pub fn with_width(mut command: Run, width: Option<usize>) -> Run {
    let Some(width) = width else { return command };
    if let Some(first) = command.args.first_mut()
        && let Some(names) = first.strip_prefix("--preserve-env=")
    {
        let mut names: Vec<&str> = names.split(',').chain(["COLUMNS"]).collect();
        names.sort_unstable();
        names.dedup();
        *first = format!("--preserve-env={}", names.join(","));
    }
    command.env.retain(|(name, _)| name != "COLUMNS");
    command.env("COLUMNS", &width.to_string())
}

/// Becomes `command`, with this process's terminal and input: DevRex's own program answers its
/// commands. Returns only when it cannot be started, with why.
#[must_use]
pub fn instead(command: &Run) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    std::process::Command::new(&command.program).args(&command.args).exec()
}

/// Runs `command` attached to this terminal and returns its exit code. The one place, with
/// [`instead`], the CLI starts a process outside [`System`]: `System::run` captures output, and sudo needs the terminal
/// to ask for the password. Only [`crate::run`], the real machine's entry, gets here.
///
/// # Errors
///
/// When sudo cannot be started at all.
pub fn sudo(command: &Run) -> std::io::Result<u8> {
    use std::os::unix::process::ExitStatusExt;
    let status = std::process::Command::new(&command.program)
        .args(&command.args)
        .envs(command.env.iter().map(|(name, value)| (name, value)))
        .status()?;
    let code = status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1);
    Ok(u8::try_from(code).unwrap_or(1))
}
