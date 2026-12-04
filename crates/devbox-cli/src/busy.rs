//! `devbox busy`: whether anything runs in the VM that should keep it awake. The gateway asks
//! every minute while the VM is up (ARCHITECTURE.md § Gateway, § In the VM).
//!
//! A terminal is busy when the program in its foreground is not a shell waiting for a command
//! and not one of the ignored programs (pagers, monitors). Agents count even while they wait for
//! an answer: a running agent keeps the VM awake. Every pseudo-terminal counts the same, Rex's,
//! an SSH session's or code-server's, and nothing here asks Rex. Also busy: a program of
//! `idle.always_busy` running anywhere, and a load above `idle.load` percent of the CPUs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devbox_core::config::DotfilesIdle;
use devbox_core::system::System;
use serde_json::{Value, json};

/// The version of `devbox busy --json`.
pub const VERSION: i64 = 1;

/// Why the VM is busy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    /// `terminal`, `process` or `load`.
    pub kind: &'static str,
    /// The terminal, like `pts/3`.
    pub tty: Option<String>,
    /// The process.
    pub pid: Option<u32>,
    /// The program's name, or the load for `load`.
    pub comm: String,
}

/// What `devbox busy` found.
#[derive(Clone, Debug, PartialEq)]
pub struct Busy {
    /// Whether anything keeps the VM awake.
    pub busy: bool,
    /// What does.
    pub reasons: Vec<Reason>,
    /// Seconds since the VM was last seen busy, by the VM's uptime: never the wall clock, which
    /// is behind after a restore.
    pub idle_secs: u64,
}

impl Busy {
    /// `devbox busy --json`.
    #[must_use]
    pub fn json(&self) -> Value {
        let reasons: Vec<Value> = self
            .reasons
            .iter()
            .map(|r| json!({"comm": r.comm, "kind": r.kind, "pid": r.pid, "tty": r.tty}))
            .collect();
        json!({"busy": self.busy, "idle_secs": self.idle_secs, "reasons": reasons, "v": VERSION})
    }

    /// `devbox busy`.
    #[must_use]
    pub fn human(&self) -> String {
        if !self.busy {
            return format!("idle for {}\n", duration(self.idle_secs));
        }
        let mut text = String::new();
        for reason in &self.reasons {
            let line = match (reason.kind, &reason.tty, reason.pid) {
                ("load", _, _) => format!("busy: {}\n", reason.comm),
                (_, Some(tty), Some(pid)) => {
                    format!("busy: {} on {tty} (pid {pid})\n", reason.comm)
                }
                (_, _, Some(pid)) => format!("busy: {} (pid {pid})\n", reason.comm),
                _ => format!("busy: {}\n", reason.comm),
            };
            text.push_str(&line);
        }
        text
    }
}

fn duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {}s", secs / 60, secs % 60),
        _ => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
    }
}

/// One process, from `/proc/<pid>/stat`.
struct Process {
    pid: u32,
    comm: String,
    pgrp: u32,
    tty_nr: u32,
    tpgid: i64,
}

fn parse_stat(text: &str) -> Option<Process> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let pid = text[..open].trim().parse().ok()?;
    let comm = text.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // state ppid pgrp session tty_nr tpgid
    Some(Process {
        pid,
        comm,
        pgrp: fields.get(2)?.parse().ok()?,
        tty_nr: fields.get(4)?.parse().ok()?,
        tpgid: fields.get(5)?.parse().ok()?,
    })
}

/// The name of a pseudo-terminal (`pts/3`), or `None` for another kind of terminal.
fn pts_name(tty_nr: u32) -> Option<String> {
    let major = (tty_nr >> 8) & 0xfff;
    let minor = (tty_nr & 0xff) | ((tty_nr >> 12) & 0xfff00);
    (136..=143).contains(&major).then(|| format!("pts/{}", (major - 136) * 256 + minor))
}

/// The processes of the machine; one that ends while it is read is left out.
fn processes(system: &dyn System, proc: &Path) -> Vec<Process> {
    let Ok(entries) = system.read_dir(proc) else { return Vec::new() };
    entries
        .iter()
        .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|name| system.read(&proc.join(name).join("stat")).ok())
        .filter_map(|data| parse_stat(&String::from_utf8_lossy(&data)))
        .collect()
}

fn first_number(system: &dyn System, path: &Path) -> Option<f64> {
    let text = String::from_utf8(system.read(path).ok()?).ok()?;
    text.split_whitespace().next()?.parse().ok()
}

fn cpus(system: &dyn System, proc: &Path) -> usize {
    let Ok(data) = system.read(&proc.join("cpuinfo")) else { return 1 };
    String::from_utf8_lossy(&data).lines().filter(|l| l.starts_with("processor")).count().max(1)
}

/// Where `devbox busy` looks and keeps what it saw.
#[derive(Clone, Debug)]
pub struct Options {
    /// `/proc`.
    pub proc: PathBuf,
    /// Where the last time the VM was busy is kept.
    pub state_dir: PathBuf,
    /// The rules.
    pub idle: DotfilesIdle,
}

/// Looks at the machine.
#[must_use]
pub fn check(system: &dyn System, options: &Options) -> Busy {
    let rules = &options.idle;
    let base = |comm: &str| comm.trim_start_matches('-').to_owned();
    let listed = |list: &[String], comm: &str| list.iter().any(|name| *name == base(comm));
    let all = processes(system, &options.proc);
    let mut reasons = Vec::new();

    // Every pseudo-terminal with a foreground process group: the program at its head.
    let mut terminals: BTreeMap<u32, (String, i64)> = BTreeMap::new();
    for process in &all {
        if process.tty_nr != 0
            && process.tpgid > 0
            && let Some(name) = pts_name(process.tty_nr)
        {
            terminals.entry(process.tty_nr).or_insert((name, process.tpgid));
        }
    }
    for (name, tpgid) in terminals.values() {
        let foreground = all
            .iter()
            .find(|p| i64::from(p.pid) == *tpgid)
            .or_else(|| all.iter().find(|p| i64::from(p.pgrp) == *tpgid));
        let Some(program) = foreground else { continue };
        if listed(&rules.shells, &program.comm) || listed(&rules.ignore, &program.comm) {
            continue;
        }
        reasons.push(Reason {
            kind: "terminal",
            tty: Some(name.clone()),
            pid: Some(program.pid),
            comm: base(&program.comm),
        });
    }
    for process in &all {
        if listed(&rules.always_busy, &process.comm) {
            reasons.push(Reason {
                kind: "process",
                tty: None,
                pid: Some(process.pid),
                comm: base(&process.comm),
            });
        }
    }
    if rules.load > 0
        && let Some(load) = first_number(system, &options.proc.join("loadavg"))
    {
        let cpus = cpus(system, &options.proc);
        #[allow(clippy::cast_precision_loss)]
        let percent = load * 100.0 / cpus as f64;
        #[allow(clippy::cast_precision_loss)]
        if percent > rules.load as f64 {
            reasons.push(Reason {
                kind: "load",
                tty: None,
                pid: None,
                comm: format!("load {load:.2} on {cpus} CPUs"),
            });
        }
    }

    let busy = !reasons.is_empty();
    let uptime = first_number(system, &options.proc.join("uptime")).unwrap_or(0.0).max(0.0);
    let state = options.state_dir.join("busy-since-boot");
    let idle_secs = if busy {
        let _ = system.create_dir_all(&options.state_dir, 0o755);
        let _ = system.write(&state, format!("{uptime:.0}\n").as_bytes(), 0o644);
        0
    } else {
        // Seen busy at that uptime; a later uptime that is smaller means the VM booted since.
        let last = first_number(system, &state).filter(|&last| last <= uptime).unwrap_or(0.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let idle = (uptime - last).max(0.0) as u64;
        idle
    };
    Busy { busy, reasons, idle_secs }
}
