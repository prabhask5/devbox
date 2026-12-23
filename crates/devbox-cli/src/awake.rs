//! `devbox awake`: what keeps the VM awake, program by program, and the ways to end one or to
//! hear no more about it. The gateway's page (`/__devbox/awake`) and the Rex action use it too
//! (ARCHITECTURE.md § In the devbox).

use std::fmt::Write as _;
use std::io::Write;
use std::process::ExitCode;

use devbox_core::system::System;
use devbox_core::zone::Zone;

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
    /// Get no alerts about a program; it still keeps the devbox awake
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

fn notes(program: &Program, now: u64, zone: &Zone) -> String {
    let mut notes = Vec::new();
    match program.agent_line(now, zone) {
        Some(line) => notes.push(format!("agent {line}")),
        None if program.agent => notes.push("agent".to_owned()),
        None => {}
    }
    if !program.started.is_empty() {
        let names: Vec<&str> = program.started.iter().map(|(_, name)| name.as_str()).collect();
        notes.push(format!("{} still runs", names.join(" and ")));
    }
    if !program.keeps_awake {
        notes.push("does not keep the devbox awake".to_owned());
    }
    if program.beside_agent {
        notes.push("an agent may be using it".to_owned());
    }
    if program.kept {
        notes.push("kept".to_owned());
    }
    notes.join(", ")
}

fn line(program: &Program, now: u64, zone: &Zone) -> String {
    let mut line =
        format!("{} · {} · {}", program.name, duration(program.age_secs), memory(program.rss_kb));
    let notes = notes(program, now, zone);
    if !notes.is_empty() {
        let _ = write!(line, " · {notes}");
    }
    line
}

fn human(found: &Busy, now: u64, zone: &Zone, idle: &str) -> String {
    if found.programs.is_empty() {
        return match found.reasons.first() {
            Some(reason) => format!("Nothing to stop; busy with {}\n", reason.comm),
            None => format!("Nothing keeps the devbox awake: {idle}"),
        };
    }
    let mut out = String::new();
    let mut terminals: Vec<&str> = found.programs.iter().map(|p| p.terminal.as_str()).collect();
    terminals.dedup();
    for terminal in terminals {
        let _ = writeln!(out, "{}", if terminal.is_empty() { "elsewhere" } else { terminal });
        for program in found.programs.iter().filter(|p| p.terminal == terminal) {
            let _ = writeln!(out, "  {:<16} {}", program.id, line(program, now, zone));
            if !program.dir.is_empty() {
                let _ = writeln!(out, "  {:<16} {}", "", program.dir);
            }
        }
    }
    // The first program's own id: no placeholder for the user to fill in.
    let first = found.programs.first().map_or("", |program| program.id.as_str());
    let _ = writeln!(
        out,
        "\nEnd one: `devbox awake stop` with its id, as in `devbox awake stop {first}`. All but agents: `devbox awake stop --leftovers`"
    );
    out
}

/// One line for each program, for Rex's picker: the id, a tab, and what people read.
fn picker(found: &Busy, now: u64, zone: &Zone) -> String {
    found.programs.iter().fold(String::new(), |mut out, program| {
        let _ = writeln!(out, "{}\t{} · {}", program.id, line(program, now, zone), program.dir);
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
            let now = system
                .now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            let idle = crate::idle_sentence(system, &options.state_dir, &found);
            let zone = Zone::load(system);
            let mut text =
                if lines { picker(&found, now, &zone) } else { human(&found, now, &zone, &idle) };
            // A closed terminal's leftovers, with when they stop and how to keep them.
            if !lines {
                let home = std::path::Path::new(&options.home);
                let after = options.idle.leftovers_for();
                let due = crate::leftovers::due(system, home, &found, after);
                let staying = crate::leftovers::staying(system, home, &found, after);
                if !due.is_empty() || !staying.is_empty() {
                    text.push_str("\nLeft by closed terminals:\n");
                    for line in crate::leftovers::human(system, &due)
                        .lines()
                        .map(str::to_owned)
                        .chain(staying)
                    {
                        let _ = writeln!(text, "  {line}");
                    }
                }
            }
            let _ = write!(stdout, "{text}");
            ExitCode::SUCCESS
        }
        Some(Action::Keep { id, undo }) => match busy::keep(system, options, id, !undo) {
            Ok(true) => {
                crate::nudge::poke(system, &options.state_dir);
                let what = if *undo {
                    "Alerts about it are on again"
                } else {
                    "No alerts about it; it still keeps the devbox awake"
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
            if stopped > 0 {
                crate::nudge::poke(system, &options.state_dir);
            }
            code
        }
    }
}
