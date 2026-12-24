//! `devbox sleep` on the host, and `devbox status --why`: putting the VM to sleep now through the
//! gateway, which records the stop as the user's, and what the gateway decided about sleep and
//! waking in the last day.
//!
//! The request goes to the gateway as a file it reads every two seconds (`sleep-request.json`,
//! like `ssh-unban.json`), and the answer comes back in its `/__devbox/status` as `sleepAsked`.
//! The VM is never stopped here: only the gateway stops it, so that its maintenance, its records
//! and its wake work as for an idle sleep.

use std::fmt::Write as _;

use std::time::Duration;

use serde_json::{Value, json};

use super::inspect::{gateway_status, gateway_status_fresh, gateway_status_or_why};
use super::{Paths, SetupError, existing_config, fail};
use crate::incus::Incus;
use crate::system::System;

/// The file the gateway reads a sleep request from, in the config directory.
pub const REQUEST_FILE: &str = "sleep-request.json";

/// How long `devbox sleep` follows a sleep the gateway took: the maintenance before a sleep and
/// saving a large memory both take minutes.
pub(crate) const ANSWER_WAIT_SECS: u64 = 20 * 60;

/// How long the gateway has to take a request, in seconds: it reads the file every 2 s, and with
/// `--if-idle` asks the VM what runs first. Past this the request has no answer, and `devbox
/// sleep` says so instead of waiting for a refusal it cannot see.
pub const TAKEN_WITHIN_SECS: u64 = 15;

/// How long the gateway may stop answering while a sleep it took is under way.
pub(crate) const SILENT_WITHIN_SECS: u64 = 30;

/// The answers to a request this client reads; any other is from a gateway it does not know.
pub(crate) const STATES: [&str; 5] = ["waiting", "sleeping", "asleep", "refused", "called-off"];

/// The VM as `devbox sleep` finds it before asking for anything.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Whether the VM runs.
    pub running: bool,
    /// When it was put to sleep, and by whom ("you" or ""), when it is asleep.
    pub asleep: Option<(i64, String)>,
    /// What keeps it awake and would be frozen: agents at work, programs in Rex terminals.
    pub stoppers: Vec<String>,
    /// Agents waiting for the user: listed, and no reason not to sleep.
    pub waiting: Vec<String>,
    /// The agents at work, each as "claude on pts/1": which of the stoppers are mid-turn.
    pub working: Vec<String>,
    /// Why the VM cannot sleep at all (its memory does not fit in the pool), with free and
    /// needed space.
    pub cannot: Option<String>,
    /// How much memory a sleep writes, in bytes; 0 when it is not saved.
    pub memory: u64,
}

/// Looks at the VM, the pool and the gateway. Changes nothing.
///
/// # Errors
///
/// When the host is not set up, Incus cannot be asked, or the gateway does not answer.
pub fn look(system: &dyn System, paths: &Paths) -> Result<Found, SetupError> {
    let Some(config) = existing_config(system, paths) else {
        return fail(format!(
            "this server is not set up: {} is missing or not valid. On the server, `devbox up` sets it up.",
            paths.config().display()
        ));
    };
    let name = config["instance"].as_str().unwrap_or_default();
    let incus = Incus::new(system, &paths.incus_socket);
    let instance = match incus.instance(name) {
        Ok(Some(instance)) => instance,
        Ok(None) => {
            return fail(format!("the devbox's VM {name} is not there: `devbox up` makes it"));
        }
        Err(error) => return fail(format!("Incus could not be asked about the devbox: {error}")),
    };
    let saves = config["sleep"]["mode"] == json!("stateful");
    let pool = crate::pool::look(system, &incus, &instance, saves);
    let running = instance.status == "Running";
    // What runs now, not at the gateway's last check: right after a program ends or its terminal
    // closes, the last check still names it.
    let gateway = if running {
        gateway_status_fresh(system, &config)
    } else {
        gateway_status(system, &config)
    };
    if running && gateway.is_none() {
        let why = gateway_status_or_why(system, &config).err().unwrap_or_default();
        return fail(format!(
            "{why}. Only the gateway puts the devbox to sleep, and it says what runs: `devbox status` says how it is"
        ));
    }
    let last = gateway.as_ref().map_or(Value::Null, |g| g["lastStop"].clone());
    let asleep = (!running).then(|| {
        (
            last["at"].as_i64().unwrap_or_default() / 1000,
            last["by"].as_str().unwrap_or_default().to_owned(),
        )
    });
    let idle = gateway.as_ref().map_or(Value::Null, |g| g["idle"].clone());
    let (stoppers, waiting) = what_runs(&idle, &crate::zone::Zone::load(system));
    let working = idle["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|agent| agent["state"] == "working")
        .map(|agent| {
            format!(
                "{} on {}",
                agent["name"].as_str().unwrap_or("an agent"),
                agent["terminal"].as_str().unwrap_or("?")
            )
        })
        .collect();
    let cannot = (running && !pool.space.fits(pool.sleep)).then(|| {
        format!(
            "saving its memory needs {} and the storage pool {} has {} free",
            crate::pool::gib(pool.sleep),
            pool.name,
            crate::pool::gib(pool.space.free)
        )
    });
    Ok(Found { running, asleep, stoppers, waiting, working, cannot, memory: pool.sleep })
}

/// What keeps the VM awake (it would be frozen) and the agents that wait, from the gateway's
/// idle accounting.
fn what_runs(idle: &Value, zone: &crate::zone::Zone) -> (Vec<String>, Vec<String>) {
    let mut stoppers: Vec<String> = idle["vmBusy"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if idle["checkFailedMs"].as_u64().is_some_and(|ms| ms > 0) {
        stoppers.push("whatever runs in the devbox: it has not said lately".to_owned());
    }
    let waiting = idle["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|agent| agent["state"] == "waiting")
        .map(|agent| {
            let mut line = format!(
                "{} on {}, waiting for you",
                agent["name"].as_str().unwrap_or("an agent"),
                agent["terminal"].as_str().unwrap_or("?")
            );
            if let Some(since) = agent["waitingSince"].as_i64() {
                let _ = write!(line, " since {}", zone.clock(since / 1000));
            }
            line
        })
        .collect();
    (stoppers, waiting)
}

/// Asks the gateway for a sleep: `if_idle` only when nothing would stop an idle sleep; else
/// whatever runs, which the user was shown. Returns the request's time, Unix ms.
///
/// # Errors
///
/// When the request cannot be written.
pub fn ask(system: &dyn System, paths: &Paths, if_idle: bool, by: &str) -> Result<i64, SetupError> {
    let at = super::now(system).saturating_mul(1000);
    let request = json!({"v": 1, "at": at, "force": !if_idle, "if_idle": if_idle, "by": by});
    super::ssh::write_for_gateway(system, &paths.etc.join(REQUEST_FILE), &format!("{request}\n"))?;
    Ok(at)
}

/// What became of a request, as the gateway says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Still under way, and what it does now ("saving its memory, 40s of about 1m 30s"), when the
    /// gateway says.
    Sleeping(Option<String>),
    /// Asleep.
    Asleep,
    /// Not done, and why: refused (the pool, a wake under way) or called off.
    Not(String),
    /// An answer this client does not read: its state, from a gateway newer or older than it.
    Unknown(String),
}

/// The gateway's version, as its status says it ("1.4.0"), when it answers.
#[must_use]
pub fn gateway_version(system: &dyn System, paths: &Paths) -> Option<String> {
    let config = existing_config(system, paths)?;
    gateway_status(system, &config)?["version"].as_str().map(str::to_owned)
}

/// The gateway's answer to the request made at `at`; `None` while it has not read it, or does not
/// answer. Only this request's answer counts: the gateway's `sleepAsked` for it, or a stop the
/// gateway records as the user's since it was made. Another sleep (an idle one that began
/// meanwhile) is not this request's, and is never said as its "asleep".
#[must_use]
pub fn answer(system: &dyn System, paths: &Paths, at: i64) -> Option<Answer> {
    let config = existing_config(system, paths)?;
    let status = gateway_status(system, &config)?;
    let asked = &status["sleepAsked"];
    let ours = asked["at"].as_i64() == Some(at);
    if ours {
        // The public status (a request the gateway did not take for this host's) has no why.
        let why = asked["why"].as_str().map_or_else(
            || {
                "the gateway did not say why to this server: `devbox status --why` on the server says"
                    .to_owned()
            },
            str::to_owned,
        );
        match asked["state"].as_str() {
            Some("asleep") => return Some(Answer::Asleep),
            Some("refused" | "called-off") => return Some(Answer::Not(why)),
            Some(state) if !STATES.contains(&state) => {
                return Some(Answer::Unknown(state.to_owned()));
            }
            None => return Some(Answer::Unknown(asked["state"].to_string())),
            _ => {}
        }
    }
    let stop = &status["lastStop"];
    if status["state"] == "asleep"
        && stop["by"] == "you"
        && stop["at"].as_i64().is_some_and(|stop| stop >= at)
        && (ours || asked.is_null())
    {
        return Some(Answer::Asleep);
    }
    ours.then(|| Answer::Sleeping(step(&status)))
}

/// A sleep under way, in words, from the gateway's `sleeping`: "saving its memory, 40s of about
/// 1m 30s". `None` when none is.
#[must_use]
pub fn step(status: &Value) -> Option<String> {
    let sleeping = &status["sleeping"];
    let now = status["serverNow"].as_i64()?;
    let took = u64::try_from(now - sleeping["stepBegan"].as_i64().unwrap_or(now)).unwrap_or(0);
    Some(step_says(sleeping["step"].as_str()?, took, sleeping["expectMs"].as_u64()))
}

/// The sleep that is near or under way, as `status` and `--why` both say it:
/// the warning with its seconds left (`now` once it is due), or the step, the save with "this can't be stopped" and,
/// once one was asked for, the wake that follows it. `None` when neither is.
#[must_use]
pub fn going(status: &Value) -> Option<String> {
    let now = status["serverNow"].as_i64()?;
    if status["lifecycle"] == "warning" {
        let warning = &status["warning"];
        let left = (warning["sleepsAt"].as_i64()? - now).max(0) / 1000;
        let when = if left == 0 { "now".to_owned() } else { format!("in {left}s") };
        let reason = warning["reason"].as_str().unwrap_or("idle");
        return Some(format!(
            "warning: goes to sleep {when} ({reason}) unless you do something: a key in any terminal or the editor keeps it awake"
        ));
    }
    let says = format!("going to sleep now: {}", step(status)?);
    if status["sleeping"]["step"] != "saving" {
        // An idle sleep is called off by anything the user does, a key in any terminal
        // included; their own (`devbox sleep`) only by a wake, since they typed it.
        if status["sleeping"]["by"].as_str().is_some_and(|by| !by.is_empty()) {
            return Some(format!(
                "{says}; you asked for this sleep, so typing does not call it off: a new terminal or the page's Wake button does"
            ));
        }
        return Some(format!("{says}; anything you do calls it off"));
    }
    Some(match status["sleeping"]["wakesAfter"].as_str() {
        Some(why) => {
            format!("{says}; this can't be stopped: waking as soon as the save ends ({why})")
        }
        None => format!("{says}; this can't be stopped"),
    })
}

/// When the warning or a sleep before its save was last called off by activity, and by what, in
/// the last ten minutes: " (kept awake at 21:34 EST: typing in a terminal of the VM)".
#[must_use]
pub(crate) fn kept_awake(status: &Value, zone: &crate::zone::Zone) -> String {
    kept_awake_unless(status, zone, "")
}

/// `line` with what kept the VM awake after it. A cause the line names already is not said a
/// second time: only when.
pub(crate) fn with_kept_awake(line: &str, status: &Value, zone: &crate::zone::Zone) -> String {
    format!("{line}{}", kept_awake_unless(status, zone, line))
}

fn kept_awake_unless(status: &Value, zone: &crate::zone::Zone, said: &str) -> String {
    let kept = &status["keptAwake"];
    match (kept["at"].as_i64(), status["serverNow"].as_i64()) {
        (Some(at), Some(now)) if now - at <= 10 * 60_000 => {
            // What kept it awake, in the gateway's words: its `why`, or, from a status with
            // none (the public one names no device or program), what its text says after
            // "devbox was kept awake: ". With neither, no reason is said, never an empty one
            // ("(kept awake at 19:14 EST: )").
            let why = [kept["why"].as_str(), kept["text"].as_str()]
                .into_iter()
                .flatten()
                .map(|said| said.trim_start_matches("devbox was kept awake:").trim())
                .find(|why| !why.is_empty() && (said.is_empty() || !said.contains(why)))
                .map_or(String::new(), |why| format!(": {why}"));
            format!(" (kept awake at {}{why})", zone.clock(at / 1000))
        }
        _ => String::new(),
    }
}

/// A sleep's step as people read it, the same on the host, in the VM and in the gateway's answer:
/// "saving its memory, 40s of about 1m 30s"; past the estimate, "a few more seconds", never a
/// countdown below zero.
#[must_use]
pub fn step_says(step: &str, took_ms: u64, expect_ms: Option<u64>) -> String {
    let took = crate::ui::duration(Duration::from_millis(took_ms));
    match step {
        "maintenance" => format!("its maintenance first, {took} so far"),
        "saving" => match expect_ms {
            Some(ms) if took_ms > ms => format!("saving its memory, {took}: a few more seconds"),
            Some(ms) => format!(
                "saving its memory, {took} of about {}",
                crate::ui::duration(Duration::from_millis(ms))
            ),
            None => format!("saving its memory, {took} so far"),
        },
        _ => "a last look at what runs".to_owned(),
    }
}

/// When the VM went to sleep, by the gateway's record, Unix seconds; `None` when it does not say.
#[must_use]
pub(crate) fn asleep_at(system: &dyn System, paths: &Paths) -> Option<i64> {
    let config = existing_config(system, paths)?;
    let status = gateway_status(system, &config)?;
    status["lastStop"]["at"].as_i64().map(|ms| ms / 1000)
}

/// Seconds since the Unix epoch, by the host's clock.
#[must_use]
pub fn now_secs(system: &dyn System) -> i64 {
    super::now(system)
}

/// The gateway's decisions of the last day, oldest first, from its `decisions.json`.
fn decisions_of_a_day(system: &dyn System, paths: &Paths) -> Vec<Value> {
    let now = super::now(system).saturating_mul(1000);
    let file: Value = system
        .read(&paths.state.join("gateway/decisions.json"))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or(Value::Null);
    file.as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|d| {
            let last = d["until"].as_i64().or_else(|| d["at"].as_i64());
            last.is_some_and(|at| now - at < 24 * 3600 * 1000)
        })
        .collect()
}

/// What the gateway decided about sleep and waking in the last day, oldest first, from its
/// `decisions.json` (a list of `{"at", "kind", "text"}`, with `count` and `until` for a check that
/// found the same again; `tests/fixtures/contracts/decisions.json` holds the shape), and what keeps
/// the VM awake now, from the gateway: `{"v": 1, "now": "…", "decisions": […]}`.
#[must_use]
pub fn why(system: &dyn System, paths: &Paths) -> Value {
    let decisions = decisions_of_a_day(system, paths);
    let mut why = json!({"v": 1, "decisions": decisions});
    if let Some(config) = existing_config(system, paths) {
        let gateway = gateway_status(system, &config);
        let zone = crate::zone::Zone::load(system);
        why["now"] =
            json!(now_line(gateway.as_ref(), config["sleep"]["mode"] == json!("off"), &zone));
    }
    why
}

/// How many times the VM went to sleep in the last day, from the gateway's history.
#[must_use]
pub(crate) fn slept_in_a_day(system: &dyn System, paths: &Paths) -> u64 {
    let decisions = decisions_of_a_day(system, paths);
    decisions.iter().filter(|d| d["kind"] == "slept").count() as u64
}

/// What keeps the VM awake now, or that it sleeps, in a line: the same as `status`'s.
fn now_line(gateway: Option<&Value>, never: bool, zone: &crate::zone::Zone) -> String {
    let Some(gateway) = gateway else {
        return "the gateway does not answer: `devbox status` says how it is".to_owned();
    };
    let since = gateway["lastStop"]["at"]
        .as_i64()
        .map_or(String::new(), |at| format!(" since {}", zone.clock(at / 1000)));
    if let Some(going) = going(gateway) {
        return going;
    }
    let kept = kept_awake(gateway, zone);
    match gateway["state"].as_str().unwrap_or_default() {
        "asleep" => format!("asleep{since}, its memory saved"),
        "stopped" => format!("stopped{since}"),
        "waking" => "waking".to_owned(),
        _ => super::inspect::awake(&gateway["idle"], never, zone, gateway["serverNow"].as_i64())
            .map_or_else(
                || format!("awake{kept}"),
                |line| with_kept_awake(&format!("awake, {line}"), gateway, zone),
            ),
    }
}

/// The history as people read it: what keeps the VM awake now, then one line a decision, its time
/// local, with the zone.
#[must_use]
pub(crate) fn render_why(why: &Value, zone: &crate::zone::Zone, all: bool) -> String {
    let mut out = String::new();
    if let Some(now) = why["now"].as_str() {
        let _ = writeln!(out, "Now: {now}\n");
    }
    let mut decisions = why["decisions"].as_array().cloned().unwrap_or_default();
    if decisions.is_empty() {
        out.push_str("The gateway decided nothing about sleep or waking in the last 24 hours.\n");
        return out;
    }
    // Newest first, so that the top of it is today, also through `head`.
    decisions.reverse();
    let earlier = if all { 0 } else { decisions.len().saturating_sub(WHY_SHOWN) };
    decisions.truncate(decisions.len() - earlier);
    out.push_str("What the gateway decided about sleep and waking, newest first:\n");
    let now = time_now(why);
    for decision in decisions {
        let at = decision["at"].as_i64().unwrap_or_default() / 1000;
        let mut text = decision["text"].as_str().unwrap_or_default().to_owned();
        if let (Some(count), Some(until)) = (decision["count"].as_u64(), decision["until"].as_i64())
        {
            if decision["kind"] == "check" {
                let _ = write!(text, " — found {count} times, until {}", zone.clock(until / 1000));
            } else {
                // Made again since the last sleep, as a device that retries all day.
                let from = crate::time::hh_mm(zone.to_local(at));
                let _ = write!(text, " — {count} times, {from}–{}", zone.clock(until / 1000));
            }
        }
        let _ = writeln!(
            out,
            "  {}  {:<11} {text}",
            zone.near(at, now.unwrap_or(at)),
            kind_word(decision["kind"].as_str().unwrap_or("?")),
        );
    }
    if earlier > 0 {
        let _ = writeln!(
            out,
            "  … and {earlier} earlier in the last 24 hours: `devbox status --why --all` shows them"
        );
    }
    out
}

/// A decision's kind as the history prints it. The kinds are the gateway's own names, an
/// interface of `--json`; what a person reads is a plain word for each.
fn kind_word(kind: &str) -> &str {
    match kind {
        "check" => "looked",
        "called-off" => "called off",
        "kept-awake" => "kept awake",
        "held" => "waited",
        "frozen" => "paused",
        "maintain" => "maintenance",
        "resized" => "new size",
        "longer" => "sleeps later",
        "refused" => "no sleep",
        other => other,
    }
}

/// How many decisions `status --why` shows without `--all`.
const WHY_SHOWN: usize = 15;

/// The newest moment in a `why`, in Unix seconds: what "today" is for its times.
fn time_now(why: &Value) -> Option<i64> {
    why["decisions"]
        .as_array()?
        .iter()
        .filter_map(|d| d["until"].as_i64().or_else(|| d["at"].as_i64()))
        .max()
        .map(|ms| ms / 1000)
}

#[cfg(test)]
mod tests {
    use super::{json, what_runs};

    #[test]
    fn what_runs_tells_what_would_be_frozen_from_who_waits() {
        let idle = json!({
            "vmBusy": ["node vite (started by claude)"],
            "agents": [
                {"name": "claude", "terminal": "pts/2", "state": "waiting", "waitingSince": 1_790_000_460_000_i64, "keepsAwake": true},
                {"name": "codex", "terminal": "pts/4", "state": "working", "keepsAwake": true}
            ]
        });
        let (stoppers, waiting) = what_runs(&idle, &crate::zone::Zone::utc());
        assert_eq!(stoppers, ["node vite (started by claude)"]);
        assert_eq!(waiting, ["claude on pts/2, waiting for you since 14:21 UTC"]);
    }
}
