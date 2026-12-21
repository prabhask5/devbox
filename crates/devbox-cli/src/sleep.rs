//! `devbox sleep` in the VM: the request is written where `devbox busy --json` hands it to the
//! gateway (`sleep_request`), and the gateway is poked ([`crate::nudge`]), so that it asks
//! `devbox busy` at once and answers within seconds; the answer is printed. A gateway older than
//! the poke reads the request at its next look, within 15 seconds. What would be frozen is listed
//! and asked about first, as on the host (`devbox_core::commands::sleep`).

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

/// How long `devbox sleep` follows a sleep that began at most: its maintenance and the save take
/// minutes, and the VM freezes long before this.
const FOLLOW_MAX: std::time::Duration = std::time::Duration::from_mins(30);

/// How long `devbox sleep` waits for the gateway's answer.
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Where the last sleep asked for in the VM was asked from: `<the request's at, ms>\t<pts/N>`.
const ASKED_FILE: &str = "sleep-asked";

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
    terminal: &dyn devbox_core::talk::Terminal,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    // A sleep is under way already: nothing is asked and no second request is made (6S of QA
    // pass 6). During the save the gateway asks the VM nothing, so a request then would not even
    // be read before the VM freezes.
    if let Some(sleep) = crate::under_way(system, &options.state_dir) {
        return join(system, &options.state_dir, &sleep, stdout);
    }
    let found = match busy::check(system, options) {
        Ok(found) => found,
        Err(error) => {
            let _ = writeln!(stderr, "devbox: can't tell what runs: {error}");
            return ExitCode::from(crate::EXIT_FAILED);
        }
    };
    // Said first: what becomes of the terminal it was typed in.
    let _ =
        writeln!(stdout, "This terminal closes when the memory is saved; reconnect to wake it.");
    let mut listed = String::new();
    for program in &found.programs {
        if let (Some(busy::AgentState::Waiting), false) = (program.state, program.keeps_awake) {
            let line =
                program.agent_line(now, &devbox_core::zone::Zone::load(system)).unwrap_or_default();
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
        if !yes && !devbox_core::commands::sleep_anyway(terminal, &listed) {
            let _ = writeln!(stdout, "Not now: nothing was changed.");
            return ExitCode::from(NOT_ASLEEP);
        }
        if yes {
            // `--yes` answers the question; what it would have said is still said (6O of QA
            // pass 6, 7.8: the host's `sleep --yes` froze Claude mid-turn and named nothing).
            for stopper in &stoppers {
                let _ = writeln!(
                    stdout,
                    "  {stopper}: it is frozen with the VM and goes on after the wake"
                );
            }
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
    // Where it was asked from, for a `devbox sleep` typed elsewhere while this one goes on.
    let from = busy::my_terminal(system, &options.proc).unwrap_or_default();
    let _ = system.write(
        &options.state_dir.join(ASKED_FILE),
        format!("{at}\t{from}\n").as_bytes(),
        0o644,
    );
    crate::nudge::poke(system, &options.state_dir);
    follow(system, &options.state_dir, at, stdout)
}

/// The terminal the sleep that began at `began` (Unix seconds) was asked from, when it was
/// asked in the VM: the last request made here, if it was made in the five minutes a request
/// holds before the sleep began, or since.
fn asked_from(system: &dyn System, state_dir: &Path, began: i64) -> Option<String> {
    let kept = system.read(&state_dir.join(ASKED_FILE)).ok()?;
    let kept = String::from_utf8_lossy(&kept).trim().to_owned();
    let (at, from) = kept.split_once('\t')?;
    let at = at.parse::<i64>().ok()? / 1000;
    (at >= began - FRESH_MS / 1000 && !from.is_empty()).then(|| from.to_owned())
}

/// `devbox sleep` while a sleep is under way: says which, and follows it until the VM freezes,
/// or until the sleep ends without one (called off, or the save failed).
fn join(
    system: &dyn System,
    state_dir: &Path,
    sleep: &crate::UnderWay,
    stdout: &mut dyn Write,
) -> ExitCode {
    let zone = devbox_core::zone::Zone::load(system);
    let from = asked_from(system, state_dir, sleep.began)
        .map_or_else(String::new, |from| format!(" (asked from {from})"));
    let _ = writeln!(
        stdout,
        "A sleep is under way since {}{from}: {}.",
        zone.clock(sleep.began),
        sleep.says
    );
    let mut step = sleep.step.clone();
    let mut task = Some(devbox_core::ui::current().task("Going to sleep").explain(
        "The gateway runs the maintenance when it is due, looks at what runs, then saves the VM's memory",
    ));
    if let Some(task) = &task {
        task.say(&sleep.says);
    }
    if step == "saving" {
        saving_begins(&mut task, stdout);
    }
    let look = std::time::Duration::from_millis(200);
    let mut last_look = system.now();
    let mut followed = std::time::Duration::ZERO;
    loop {
        system.sleep(look);
        followed += look;
        let now = system.now();
        let gap = now.duration_since(last_look).unwrap_or_default();
        last_look = now;
        // Back from the freeze: the clock, set again at the wake, moved on by the time asleep.
        if gap > look + std::time::Duration::from_secs(30) {
            if let Some(task) = task.take() {
                task.done(Some("asleep, and awake again"));
            }
            let _ = writeln!(
                stdout,
                "Awake again: it slept for {}.",
                devbox_core::ui::duration(gap.saturating_sub(look))
            );
            return ExitCode::SUCCESS;
        }
        let Some(now) = crate::under_way(system, state_dir).filter(|_| followed < FOLLOW_MAX)
        else {
            if let Some(task) = task.take() {
                task.fail("not asleep");
            }
            let _ = writeln!(
                stdout,
                "The sleep ended and the devbox is awake: `devbox status --why` says what kept it awake."
            );
            return ExitCode::from(NOT_ASLEEP);
        };
        if now.step != step {
            let _ = writeln!(stdout, "Now: {}.", now.says);
            if now.step == "saving" {
                saving_begins(&mut task, stdout);
            }
            step.clone_from(&now.step);
        }
        if let Some(task) = &task {
            task.say(&now.says);
        }
    }
}

/// What `devbox sleep` says as the memory begins to be saved, wherever it follows the sleep from:
/// what becomes of this terminal, in the one sentence every place has. It is its last word: the
/// connection drops when the save is done, at a moment nothing in the VM sees coming, so the
/// live line ends here, with a line of its own, and whatever the terminal's program prints when
/// the connection closes is not glued onto a line still being drawn (7C of QA pass 7).
fn saving_begins(task: &mut Option<devbox_core::ui::Task>, stdout: &mut dyn Write) {
    let _ = writeln!(
        stdout,
        "Asleep once its memory is saved: this terminal closes then; reconnect to wake it."
    );
    drop(task.take());
    devbox_core::ui::current().note(devbox_core::ui::Tone::Good, "asleep: reconnect to wake it");
}

/// Follows the gateway's answers to the request made at `at` until the VM freezes: what it said,
/// then each step with its time, as `moi devbox sleep` shows on the host (4AE of QA pass 4: it
/// waited in silence, and the owner took it for hung). Once the memory is being saved, it says
/// that this terminal closes when the save is done ([`saving_begins`]). The request is removed
/// once answered: it is for this time awake, never the next.
fn follow(system: &dyn System, state_dir: &Path, at: i64, stdout: &mut dyn Write) -> ExitCode {
    let began = system.monotonic();
    let mut said = String::new();
    let mut seen: Option<(crate::nudge::Answer, std::time::Duration)> = None;
    let mut task: Option<devbox_core::ui::Task> = None;
    // Back from the freeze: between two looks 200 ms apart, the clock (set again by the gateway
    // at the wake) moved on by the time the VM slept.
    let mut last_look = system.now();
    let mut saving = false;
    let mut followed = std::time::Duration::ZERO;
    loop {
        if let Some(answer) = crate::nudge::answer_of(system, state_dir, at) {
            let _ = system.remove_file(&state_dir.join(REQUEST_FILE));
            if !answer.began {
                if let Some(task) = task.take() {
                    task.fail("not asleep");
                }
                let _ = writeln!(stdout, "{}", answer.text);
                return ExitCode::from(NOT_ASLEEP);
            }
            if answer.text != said {
                let _ = writeln!(stdout, "{}", answer.text);
                if answer.step.as_deref() == Some("saving") {
                    saving_begins(&mut task, stdout);
                    saving = true;
                }
                said.clone_from(&answer.text);
                seen = Some((answer, system.monotonic()));
            }
        }
        match &seen {
            // The live line ended when the save began: its last line is said.
            Some(_) if saving => {}
            Some((answer, read_at)) => {
                let task = task.get_or_insert_with(|| {
                    devbox_core::ui::current()
                        .task("Going to sleep")
                        .explain("The gateway looks at what runs, runs the maintenance when it is due, then saves the VM's memory")
                });
                let ms = answer.step_ms
                    + u64::try_from(system.monotonic().saturating_sub(*read_at).as_millis())
                        .unwrap_or(0);
                task.say(&step_line(answer.step.as_deref(), ms, answer.expect_ms));
            }
            None if system.monotonic().saturating_sub(began) >= ANSWER_WAIT => {
                // No answer, and a sleep is under way: the gateway asks the VM nothing while
                // it saves the memory. This request is not for the next time awake.
                if let Some(sleep) = crate::under_way(system, state_dir) {
                    let _ = system.remove_file(&state_dir.join(REQUEST_FILE));
                    return join(system, state_dir, &sleep, stdout);
                }
                break;
            }
            None => {}
        }
        if seen.is_some() && followed >= FOLLOW_MAX {
            if let Some(task) = task.take() {
                task.fail("the gateway has said nothing more");
            }
            let _ = writeln!(
                stdout,
                "The gateway has said nothing more for {} min: `devbox status` on the server says how it stands.",
                FOLLOW_MAX.as_secs() / 60
            );
            return ExitCode::from(crate::EXIT_FAILED);
        }
        let look = std::time::Duration::from_millis(200);
        system.sleep(look);
        let now = system.now();
        let gap = now.duration_since(last_look).unwrap_or_default();
        last_look = now;
        if saving && gap > look + std::time::Duration::from_secs(30) {
            if let Some(task) = task.take() {
                task.done(Some("asleep, and awake again"));
            }
            let _ = writeln!(
                stdout,
                "Awake again: it slept for {}.",
                devbox_core::ui::duration(gap.saturating_sub(look))
            );
            return ExitCode::SUCCESS;
        }
        if seen.is_some() {
            followed += look;
        }
    }
    let _ = writeln!(
        stdout,
        "Asked the gateway, which has not answered in {} s: it reads the request when it next asks the VM what runs, within 15 seconds, and the sleep begins then.",
        ANSWER_WAIT.as_secs()
    );
    ExitCode::SUCCESS
}

/// A sleep's step as the live line says it, as everywhere else.
fn step_line(step: Option<&str>, ms: u64, expect: Option<u64>) -> String {
    devbox_core::setup::sleep::step_says(step.unwrap_or("looking"), ms, expect)
}
