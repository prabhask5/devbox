//! `devbox awake`: what keeps the VM awake, program by program, and the ways to end one or to
//! hear no more about it. The gateway's page (`/__devbox/awake`) and the Rex action use it too
//! (ARCHITECTURE.md § In the VM).

use std::fmt::Write as _;
use std::io::Write;
use std::process::ExitCode;

use devbox_core::system::System;

use crate::EXIT_FAILED;
use crate::busy::{self, Busy, Options, Program, duration};

/// What to do about the programs that run.
#[derive(clap::Subcommand, Clone, Debug)]
pub enum Action {
    /// End a program and everything it started
    Stop {
        /// The programs, by the ids `devbox awake` shows
        #[arg(value_name = "ID", required_unless_present = "leftovers")]
        ids: Vec<String>,
        /// Every program in a terminal without an agent
        #[arg(long, conflicts_with = "ids")]
        leftovers: bool,
    },
    /// Get no alerts about a program; it still keeps the VM awake
    Keep {
        /// The program, by the id `devbox awake` shows
        #[arg(value_name = "ID")]
        id: String,
        /// Get alerts about it again
        #[arg(long)]
        undo: bool,
    },
}

fn memory(kb: u64) -> String {
    let mb = kb / 1024;
    if mb >= 1024 {
        format!("{}.{} GB", mb / 1024, mb % 1024 * 10 / 1024)
    } else {
        format!("{mb} MB")
    }
}

fn notes(program: &Program) -> String {
    let mut notes = Vec::new();
    match program.quiet_secs {
        Some(quiet) if quiet >= 15 * 60 => notes.push(format!("quiet for {}", duration(quiet))),
        _ if program.agent => notes.push("agent".to_owned()),
        _ => {}
    }
    if program.beside_agent {
        notes.push("an agent may be using it".to_owned());
    }
    if program.kept {
        notes.push("kept".to_owned());
    }
    notes.join(", ")
}

fn line(program: &Program) -> String {
    let mut line =
        format!("{} · {} · {}", program.name, duration(program.age_secs), memory(program.rss_kb));
    let notes = notes(program);
    if !notes.is_empty() {
        let _ = write!(line, " · {notes}");
    }
    line
}

fn human(found: &Busy) -> String {
    if found.programs.is_empty() {
        return match found.reasons.first() {
            Some(reason) => format!("Nothing to stop; busy with {}\n", reason.comm),
            None => format!("Nothing keeps the VM awake: {}", found.human()),
        };
    }
    let mut out = String::new();
    let mut terminals: Vec<&str> = found.programs.iter().map(|p| p.terminal.as_str()).collect();
    terminals.dedup();
    for terminal in terminals {
        let _ = writeln!(out, "{}", if terminal.is_empty() { "elsewhere" } else { terminal });
        for program in found.programs.iter().filter(|p| p.terminal == terminal) {
            let _ = writeln!(out, "  {:<16} {}", program.id, line(program));
            if !program.dir.is_empty() {
                let _ = writeln!(out, "  {:<16} {}", "", program.dir);
            }
        }
    }
    out.push_str(
        "\nEnd one: devbox awake stop <id>. All but agents: devbox awake stop --leftovers\n",
    );
    out
}

/// One line for each program, for Rex's picker: the id, a tab, and what people read.
fn picker(found: &Busy) -> String {
    found.programs.iter().fold(String::new(), |mut out, program| {
        let _ = writeln!(out, "{}\t{} · {}", program.id, line(program), program.dir);
        out
    })
}

/// `devbox awake`.
pub fn run(
    system: &dyn System,
    options: &Options,
    action: Option<&Action>,
    lines: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let found = match busy::check(system, options) {
        Ok(found) => found,
        Err(error) => {
            let _ = writeln!(stderr, "devbox: can't tell what runs: {error}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    match action {
        None => {
            let text = if lines { picker(&found) } else { human(&found) };
            let _ = write!(stdout, "{text}");
            ExitCode::SUCCESS
        }
        Some(Action::Keep { id, undo }) => match busy::keep(system, options, id, !undo) {
            Ok(true) => {
                let what = if *undo {
                    "Alerts about it are on again"
                } else {
                    "No alerts about it; it still keeps the VM awake"
                };
                let _ = writeln!(stdout, "{what}");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                let _ = writeln!(stdout, "{id} has ended already");
                ExitCode::SUCCESS
            }
            Err(error) => {
                let _ = writeln!(stderr, "devbox: {error}");
                ExitCode::from(EXIT_FAILED)
            }
        },
        Some(Action::Stop { ids, leftovers }) => {
            for id in ids.iter().filter(|id| !found.programs.iter().any(|p| p.id == **id)) {
                let _ = writeln!(stdout, "{id} has ended already");
            }
            let mut code = ExitCode::SUCCESS;
            let mut stopped = 0;
            let meant = |p: &&Program| if *leftovers { p.leftover() } else { ids.contains(&p.id) };
            for program in found.programs.iter().filter(meant) {
                match busy::stop(system, options, program) {
                    Ok(true) => {
                        stopped += 1;
                        let _ = writeln!(stdout, "stopped {}", program.name);
                    }
                    Ok(false) => {
                        let _ = writeln!(stderr, "devbox: {} did not end", program.name);
                        code = ExitCode::from(1);
                    }
                    Err(error) => {
                        let _ = writeln!(stderr, "devbox: {}: {error}", program.name);
                        code = ExitCode::from(EXIT_FAILED);
                    }
                }
            }
            if *leftovers && stopped == 0 && code == ExitCode::SUCCESS {
                let _ = writeln!(stdout, "nothing to stop");
            }
            code
        }
    }
}
