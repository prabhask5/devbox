//! A closed terminal's leftovers stop after a while (`[idle] leftovers`, 24 hours by default):
//! the programs still running in the cgroup of a Rex terminal that Rex no longer lists, and the
//! containers it started that still run (its `devbox.session` label), which run in Docker's cgroup
//! and not the terminal's. Then the session is over, and `devbox clean` removes what it made, its
//! containers included.
//!
//! Never stopped: an agent at work and everything in its terminal, and a program kept with
//! `devbox awake keep`. The gateway is told an hour before, in `devbox busy --json`, and tells
//! the phone; what was stopped is told it too, for its history.
//!
//! When a terminal closed is when `devbox clean` (every ten minutes) first found it lingering
//! (`Record::closed_at`), never a guess from the processes.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use devbox_core::sessions;
use devbox_core::system::System;
use devbox_core::zone::Zone;
use serde_json::{Value, json};

use crate::busy::{self, AgentState, Program};

/// What was stopped, for the gateway's history: kept a day.
const STOPPED_FILE: &str = "leftovers-stopped.json";
const STOPPED_KEPT_SECS: u64 = 24 * 3600;

/// A program of a closed terminal that stops at `stops_at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    /// The program's id, as `devbox awake` shows it.
    pub id: String,
    /// Its name.
    pub name: String,
    /// When its terminal was found closed, in Unix seconds.
    pub closed_at: u64,
    /// When it stops, in Unix seconds.
    pub stops_at: u64,
    /// The containers its terminal started that still run (labelled `devbox.session`), which go
    /// with it.
    pub containers: Vec<String>,
    /// Whether it is itself a container (its name is the id), left by a terminal where nothing
    /// else runs: `docker stop` stops it.
    pub container: bool,
}

impl Due {
    /// `qa-session (from a Rex terminal closed at 21:40 UTC) stops at tomorrow 21:40 UTC`, in the
    /// VM's zone, with the containers that go with it.
    #[must_use]
    pub fn line(&self, zone: &Zone, now: u64) -> String {
        let at = |secs: u64| {
            zone.near(i64::try_from(secs).unwrap_or(0), i64::try_from(now).unwrap_or(0))
        };
        format!(
            "{}{} (from a Rex terminal closed at {}) stops at {}",
            self.name,
            with_containers(&self.containers),
            at(self.closed_at),
            at(self.stops_at)
        )
    }

    /// What `clean` says once it stopped it (6b of QA pass 4: "stopped container … stops at …").
    #[must_use]
    pub fn stopped(&self, zone: &Zone, now: u64) -> String {
        format!(
            "{}{} stopped (from a Rex terminal closed at {})",
            self.name,
            with_containers(&self.containers),
            zone.near(i64::try_from(self.closed_at).unwrap_or(0), i64::try_from(now).unwrap_or(0))
        )
    }

    fn json(&self) -> Value {
        let mut value = json!({"id": self.id, "name": self.name, "closed_at": self.closed_at, "stops_at": self.stops_at});
        if !self.containers.is_empty() {
            value["containers"] = json!(self.containers);
        }
        value
    }
}

/// ` and its containers a, b`, or nothing.
fn with_containers(containers: &[String]) -> String {
    match containers {
        [] => String::new(),
        [one] => format!(" and its container {one}"),
        many => format!(" and its containers {}", many.join(", ")),
    }
}

/// The containers a terminal started that still run: those with its label (AA of QA pass 3: a
/// closed terminal's container was named nowhere).
fn containers_of(system: &dyn System, terminal: &str) -> Vec<String> {
    sessions::running_containers(system, terminal)
}

/// The programs of closed terminals that will be stopped, with when; empty when leftovers are
/// never stopped.
#[must_use]
pub fn due(
    system: &dyn System,
    home: &Path,
    found: &busy::Busy,
    after: Option<Duration>,
) -> Vec<Due> {
    let Some(after) = after else { return Vec::new() };
    let kept = &found.kept;
    let mut due = Vec::new();
    for (_, closed_at, programs, containers) in closed_terminals(system, home, found) {
        // An agent at work, and whatever runs beside it, stays.
        if programs.iter().any(|p| p.agent && p.state != Some(AgentState::Waiting)) {
            continue;
        }
        let stops_at = closed_at + after.as_secs();
        if programs.is_empty() {
            // Only its containers run: each is a leftover of its own.
            for name in containers.iter().filter(|name| !kept.contains(*name)) {
                due.push(Due {
                    id: name.clone(),
                    name: format!("container {name}"),
                    closed_at,
                    stops_at,
                    containers: Vec::new(),
                    container: true,
                });
            }
            continue;
        }
        for program in programs.into_iter().filter(|p| !p.kept) {
            due.push(Due {
                id: program.id.clone(),
                name: program.name.clone(),
                closed_at,
                stops_at,
                containers: containers.clone(),
                container: false,
            });
        }
    }
    due
}

/// The programs and running containers of each closed terminal that still runs something, with
/// when it closed. A program is its terminal's by its Rex cgroup, whatever terminal device it holds
/// now; a container by its label.
fn closed_terminals<'a>(
    system: &dyn System,
    home: &Path,
    found: &'a busy::Busy,
) -> Vec<(String, u64, Vec<&'a Program>, Vec<String>)> {
    let mut closed = Vec::new();
    for record in sessions::records(system, home) {
        let (Some(closed_at), None) = (record.closed_at, record.cleaned_at) else { continue };
        let terminal = format!("terminal-{}", record.id);
        let programs: Vec<&Program> =
            found.programs.iter().filter(|p| p.rex.as_deref() == Some(terminal.as_str())).collect();
        let containers = containers_of(system, &record.id);
        if !programs.is_empty() || !containers.is_empty() {
            closed.push((record.id.clone(), closed_at, programs, containers));
        }
    }
    closed
}

/// What of a closed terminal runs on and does not stop, each in a line with why: `node vite
/// (from a Rex terminal closed at 21:40 UTC) does not stop: claude works beside it`.
#[must_use]
pub fn staying(
    system: &dyn System,
    home: &Path,
    found: &busy::Busy,
    after: Option<Duration>,
) -> Vec<String> {
    let zone = Zone::load(system);
    let now = i64::try_from(crate::unix_now(system)).unwrap_or(0);
    let at = |secs: u64| zone.near(i64::try_from(secs).unwrap_or(0), now);
    let mut lines = Vec::new();
    let kept = &found.kept;
    for (_, closed_at, programs, containers) in closed_terminals(system, home, found) {
        if programs.is_empty() {
            for name in containers.iter().filter(|name| kept.contains(*name)) {
                lines.push(format!(
                    "container {name} (from a Rex terminal closed at {}) does not stop: you kept it (`devbox awake keep {name}`)",
                    at(closed_at)
                ));
            }
            if after.is_none() {
                for name in containers.iter().filter(|name| !kept.contains(*name)) {
                    lines.push(format!(
                        "container {name} (from a Rex terminal closed at {}) does not stop: the dotfiles' [idle] leftovers is 0: leftovers never stop",
                        at(closed_at)
                    ));
                }
            }
            continue;
        }
        let working = programs
            .iter()
            .find(|p| p.agent && p.state != Some(AgentState::Waiting))
            .map(|p| p.name.clone());
        for program in &programs {
            let why = if program.kept {
                format!("you kept it (`devbox awake keep {}`)", program.id)
            } else if after.is_none() {
                "the dotfiles' [idle] leftovers is 0: leftovers never stop".to_owned()
            } else if let Some(agent) = &working {
                if program.agent {
                    "it is an agent at work".to_owned()
                } else {
                    format!("{agent} works beside it")
                }
            } else {
                continue;
            };
            lines.push(format!(
                "{}{} (from a Rex terminal closed at {}) does not stop: {why}",
                program.name,
                with_containers(&containers),
                at(closed_at)
            ));
        }
    }
    lines
}

/// Stops what is due by `now`; returns what it stopped.
pub fn stop_due(
    system: &dyn System,
    options: &busy::Options,
    found: &busy::Busy,
    due: &[Due],
    now: u64,
) -> Vec<Due> {
    let mut stopped = Vec::new();
    for item in due.iter().filter(|d| d.stops_at <= now) {
        if item.container {
            // Stopped, not removed: `devbox clean` removes it with the rest of the terminal's
            // once nothing of it runs.
            let stop = devbox_core::system::Command::new("docker", ["stop", item.id.as_str()])
                .timeout(Duration::from_secs(60));
            if system.run(&stop).is_ok_and(|o| o.success()) {
                stopped.push(item.clone());
            }
            continue;
        }
        let Some(program) = found.programs.iter().find(|p| p.id == item.id) else { continue };
        if busy::stop(system, options, program).is_ok() {
            stopped.push(item.clone());
        }
    }
    if !stopped.is_empty() {
        let mut kept: Vec<Value> = recently_stopped(system, &options.state_dir, now);
        kept.extend(stopped.iter().map(|d| {
            let mut value = d.json();
            value["stopped_at"] = json!(now);
            value
        }));
        let _ = system.create_dir_all(&options.state_dir, 0o755);
        let _ = system.write(
            &options.state_dir.join(STOPPED_FILE),
            format!("{}\n", json!({"v": 1, "stopped": kept})).as_bytes(),
            0o644,
        );
    }
    stopped
}

/// What was stopped in the last day, for `devbox busy --json`.
#[must_use]
pub fn recently_stopped(system: &dyn System, state_dir: &Path, now: u64) -> Vec<Value> {
    system
        .read(&state_dir.join(STOPPED_FILE))
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .and_then(|file| file["stopped"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s["stopped_at"].as_u64().is_some_and(|at| at + STOPPED_KEPT_SECS > now))
        .collect()
}

/// What `devbox busy --json` says of leftovers: what stops and when (`leftovers`), and what was
/// stopped in the last day (`leftovers_stopped`); nothing when there is neither.
pub fn into_json(answer: &mut Value, due: &[Due], stopped: Vec<Value>) {
    if !due.is_empty() {
        answer["leftovers"] = Value::Array(due.iter().map(Due::json).collect());
    }
    if !stopped.is_empty() {
        answer["leftovers_stopped"] = Value::Array(stopped);
    }
}

/// The lines `devbox clean` and `devbox status` show in advance.
#[must_use]
pub fn human(system: &dyn System, due: &[Due]) -> String {
    let zone = Zone::load(system);
    let now = crate::unix_now(system);
    let mut text = String::new();
    for d in due {
        let _ = writeln!(text, "{}; `devbox awake keep {}` keeps it", d.line(&zone, now), d.id);
    }
    text
}
