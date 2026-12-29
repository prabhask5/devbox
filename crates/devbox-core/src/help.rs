//! How a program is asked for its help: `--help` (or `-h`), after a command or before it, and no
//! `help` command. One way for devbox and whoever embeds it, so that `help` after a command that
//! takes a name is that name (ARCHITECTURE.md § Setup).

use std::ffi::OsString;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{ArgMatches, Command, Error};

/// What `command` makes of `args` (the program first). `program --help up` is `program up
/// --help`; `help` where only a command could stand is refused with the line that works.
///
/// # Errors
///
/// clap's: the help itself, and what is wrong with the line.
pub fn parse(command: &Command, args: Vec<OsString>) -> Result<ArgMatches, Error> {
    let command = command.clone().disable_help_subcommand(true);
    let error = match command.clone().try_get_matches_from(&args) {
        Ok(given) => return Ok(given),
        Err(error) => error,
    };
    if error.kind() == ErrorKind::DisplayHelp {
        // clap answers the flag where it stands: before a command, with the program's own help.
        return Err(match command.try_get_matches_from(behind(args)) {
            Err(e) if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::InvalidSubcommand) => {
                e
            }
            _ => error,
        });
    }
    if typed_help(&error) {
        let line = path(&command, &args);
        return Err(Error::raw(
            ErrorKind::InvalidSubcommand,
            format!("there is no `help` command: type `{line} --help`\n"),
        ));
    }
    Err(error)
}

/// The line with its first help flag last: what stands after `--` stays there.
fn behind(mut args: Vec<OsString>) -> Vec<OsString> {
    let end = args.iter().position(|arg| arg == "--").unwrap_or(args.len());
    if let Some(at) = args[..end].iter().position(|arg| arg == "--help" || arg == "-h") {
        let flag = args.remove(at);
        args.insert(end - 1, flag);
    }
    args
}

/// Whether the word clap did not take is `help`. One it did take (a name) is no error at all.
fn typed_help(error: &Error) -> bool {
    let is_help =
        |kind| matches!(error.get(kind), Some(ContextValue::String(word)) if word == "help");
    let of_an_option = || matches!(error.get(ContextKind::InvalidArg), Some(ContextValue::String(arg)) if arg.starts_with('-'));
    match error.kind() {
        ErrorKind::InvalidSubcommand => is_help(ContextKind::InvalidSubcommand),
        ErrorKind::UnknownArgument => is_help(ContextKind::InvalidArg),
        // One of a fixed set of words, which `help` is not.
        ErrorKind::InvalidValue => is_help(ContextKind::InvalidValue) && !of_an_option(),
        _ => false,
    }
}

/// The command the line names, as it is typed: "devbox archive clean".
fn path(command: &Command, args: &[OsString]) -> String {
    let mut typed = command.get_name().to_owned();
    let mut at = command;
    for word in args.iter().skip(1) {
        if let Some(next) = word.to_str().and_then(|word| at.find_subcommand(word)) {
            typed = format!("{typed} {}", next.get_name());
            at = next;
        }
    }
    typed
}
