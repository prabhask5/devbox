//! `devbox sleep` in the VM: the gateway is asked through `devbox busy --json`, which it reads
//! every minute (`sleep_request`), since nothing in the VM can reach it otherwise. What would be
//! frozen is listed and asked about first, as on the host (`devbox_core::commands::sleep`).

use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use devbox_core::system::System;
use serde_json::{Value, json};

use crate::busy;

/// The request, in the VM's state directory, until the gateway has read it.
pub const REQUEST_FILE: &str = "sleep-request.json";

/// A request older than this was meant for another moment: the gateway drops it too.
const FRESH_MS: i64 = 5 * 60 * 1000;

/// Exit code when the VM is not put to sleep: not now, or `--if-idle` found something.
const NOT_ASLEEP: u8 = 1;

/// The request to hand to the gateway in `devbox busy --json`, while it is fresh.
#[must_use]
pub fn request(system: &dyn System, state_dir: &Path, now_ms: i64) -> Option<Value> {
    let data = system.read(&state_dir.join(REQUEST_FILE)).ok()?;
    let request: Value = serde_json::from_slice(&data).ok()?;
    let at = request["at"].as_i64()?;
    (now_ms - at < FRESH_MS && at <= now_ms + 60_000).then_some(request)
}

/// `devbox sleep` in the VM.
#[allow(clippy::fn_params_excessive_bools)]
pub fn run(
    system: &dyn System,
    options: &busy::Options,
    (yes, if_idle): (bool, bool),
    now: u64,
    put: devbox_core::ask::Put,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let found = match busy::check(system, options) {
        Ok(found) => found,
        Err(error) => {
            let _ = writeln!(stderr, "devbox: can't tell what runs: {error}");
            return ExitCode::from(crate::EXIT_FAILED);
        }
    };
    // Said first: whoever typed it in a Rex terminal is frozen with the rest.
    let _ = writeln!(stdout, "This terminal freezes too; Rex reconnects after the wake.");
    let mut listed = String::new();
    for program in &found.programs {
        if let (Some(busy::AgentState::Waiting), false) = (program.state, program.keeps_awake) {
            let line = program.agent_line(now).unwrap_or_default();
            let _ = writeln!(
                listed,
                "  {} on {}, {line}: it does not stop a sleep",
                program.name, program.terminal
            );
        }
    }
    let stoppers: Vec<String> = found
        .reasons
        .iter()
        .map(|reason| match &reason.tty {
            Some(tty) => format!("{} on {tty}", reason.comm),
            None => reason.comm.clone(),
        })
        .collect();
    if stoppers.is_empty() {
        let _ = write!(stdout, "{listed}");
    } else {
        for stopper in &stoppers {
            let _ = writeln!(listed, "  {stopper}");
        }
        if if_idle {
            let _ = write!(
                stdout,
                "Not asleep: this keeps the VM awake, and --if-idle sleeps only when nothing does.\n{listed}"
            );
            return ExitCode::from(NOT_ASLEEP);
        }
        if !yes && !devbox_core::commands::sleep_anyway(put, &listed) {
            let _ = writeln!(stdout, "Not now: nothing was changed.");
            return ExitCode::from(NOT_ASLEEP);
        }
    }
    let at = i64::try_from(now).unwrap_or(0).saturating_mul(1000);
    let request = json!({"v": 1, "at": at, "force": !if_idle, "if_idle": if_idle});
    let _ = system.create_dir_all(&options.state_dir, 0o755);
    if let Err(error) = system.write(
        &options.state_dir.join(REQUEST_FILE),
        format!("{request}\n").as_bytes(),
        0o644,
    ) {
        let _ = writeln!(stderr, "devbox: the request could not be written: {error}");
        return ExitCode::from(crate::EXIT_FAILED);
    }
    let _ = writeln!(
        stdout,
        "Asked the gateway: it asks the VM what runs every 15 seconds, and the sleep begins then."
    );
    ExitCode::SUCCESS
}
