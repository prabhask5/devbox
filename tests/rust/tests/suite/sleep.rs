//! `devbox sleep` on the host and in the VM, and `devbox status --why`. On the host the gateway
//! is stood in for: it answers `/__devbox/status` with what runs, reads the request
//! (`sleep-request.json`) while the command waits ([`FakeSystem::meanwhile`]) and says what
//! became of it in `sleepAsked`. In the VM the request goes out in `devbox busy --json`.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::commands::{self, Front, SleepAsked};
use devbox_core::fake::FakeSystem;
use devbox_tests::hosts::{dokploy, hand_made, printed};
use serde_json::{Value, json};

const NOW: u64 = 1_790_000_000;

/// A host that `devbox up` set up, its VM awake.
fn set_up() -> FakeSystem {
    let system = dokploy();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    system.put("/etc/devbox/devbox.toml", devbox_tests::read("tests/fixtures/setup/devbox.toml"));
    system.prints("getent", "devbox-gateway:x:997:\n");
    system.incus(|incus| {
        incus.instances.insert("devbox".to_owned(), hand_made());
    });
    system
}

/// The gateway: `idle` is its idle accounting; a request it reads puts the VM to sleep, or is
/// answered with `refuse` when that is given. Returns the requests it read.
fn gateway(
    system: &FakeSystem,
    idle: Value,
    refuse: Option<&'static str>,
) -> Arc<Mutex<Vec<Value>>> {
    gateway_now(system, idle, None, refuse)
}

/// [`gateway`], whose idle accounting is `stale` at its last check and `fresh` when it is asked to
/// look again (`?fresh=1`), as right after a program ended.
fn gateway_now(
    system: &FakeSystem,
    stale: Value,
    fresh: Option<Value>,
    refuse: Option<&'static str>,
) -> Arc<Mutex<Vec<Value>>> {
    let read = Arc::new(Mutex::new(Vec::<Value>::new()));
    {
        let read = Arc::clone(&read);
        system.program("curl", move |command| {
            let url = command.args.last().map_or("", String::as_str);
            let idle = match (&fresh, url) {
                (Some(fresh), url) if url.ends_with("/__devbox/status?fresh=1") => fresh.clone(),
                (_, url) if url.ends_with("/__devbox/status") => stale.clone(),
                _ => return None,
            };
            let mut status = json!({"v": 1, "version": "3f9c2d1", "phase": "idle", "vm": "running", "state": "awake", "idle": idle});
            if let Some(request) = read.lock().unwrap().last() {
                status["sleepAsked"] = match refuse {
                    Some(why) => json!({"at": request["at"], "state": "refused", "why": why}),
                    None => json!({"at": request["at"], "state": "asleep"}),
                };
                if refuse.is_none() {
                    status["vm"] = json!("stopped");
                    status["state"] = json!("asleep");
                    status["lastStop"] = json!({"at": request["at"], "by": "you", "reason": "put to sleep by you", "mode": "stateful", "ms": 4000});
                }
            }
            printed(&status.to_string())
        });
    }
    {
        let read = Arc::clone(&read);
        system.meanwhile(move |system| {
            let Some(text) = system.text("/etc/devbox/sleep-request.json") else { return };
            let request: Value = serde_json::from_str(&text).unwrap();
            let mut read = read.lock().unwrap();
            if read.last() != Some(&request) {
                read.push(request);
                if refuse.is_none() {
                    system.incus(|incus| {
                        let vm = incus.instances.get_mut("devbox").unwrap();
                        vm.status = "Stopped".to_owned();
                        vm.stateful = true;
                    });
                }
            }
        });
    }
    read
}

fn idle_with(busy: &[&str], agents: &Value) -> Value {
    json!({"gatewayIdleMs": 60_000, "idleMs": 0, "limitMs": 900_000, "vmBusy": busy, "agents": agents})
}

fn sleep(system: &FakeSystem, asked: SleepAsked, answer: &'static str) -> (u8, String, String) {
    let questions = Arc::new(Mutex::new(String::new()));
    let put = {
        let questions = Arc::clone(&questions);
        move |question: &str, _: bool| {
            questions.lock().unwrap().push_str(question);
            Some(answer.to_owned())
        }
    };
    let front =
        Front { system, program: "devbox", terminal: &devbox_core::talk::Answers::new(&put) };
    let mut out = Vec::new();
    let done = commands::sleep(&front, asked, &mut out).unwrap();
    let asked = questions.lock().unwrap().clone();
    (done.code, String::from_utf8(out).unwrap(), asked)
}

/// An agent at work: it is listed and asked about, and "not now", the default, changes nothing.
#[test]
fn an_agent_at_work_is_asked_about_and_not_now_changes_nothing() {
    let system = set_up();
    let agents = json!([{"name": "claude", "terminal": "pts/3", "state": "working", "doing": "cargo test", "keepsAwake": true}]);
    let read = gateway(&system, idle_with(&["claude on pts/3"], &agents), None);
    let (code, out, asked) = sleep(&system, SleepAsked::default(), "");
    assert_eq!(code, commands::EXIT_NOT_ASLEEP, "{out}");
    assert!(asked.contains("  Now:      claude on pts/3\n"), "{asked}");
    assert!(
        asked.contains(
            "  1. Sleep anyway    they are frozen with the devbox and carry on when it wakes\n  2. Not now         it stays awake, and nothing changes (Enter)\nNumber or name [2] "
        ),
        "{asked}"
    );
    assert_eq!(out, "Not now: claude on pts/3 keeps the devbox awake. Nothing was changed.\n");
    assert!(read.lock().unwrap().is_empty());
    assert!(system.text("/etc/devbox/sleep-request.json").is_none());

    // Answered "sleep": asked for, and asleep.
    let (code, out, _) = sleep(&system, SleepAsked::default(), "sleep");
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        out,
        "✓ asleep at 14:13 UTC; it wakes when you open the editor or a terminal, never by itself\n"
    );
    let request = read.lock().unwrap()[0].clone();
    let contract: Value =
        serde_json::from_str(&devbox_tests::read("tests/fixtures/contracts/sleep-request.json"))
            .unwrap();
    let keys = |value: &Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&request), keys(&contract));
    assert_eq!(request["force"], true);
    assert_eq!(
        system.owner("/etc/devbox/sleep-request.json"),
        Some((0, 997)),
        "root's, readable by the gateway"
    );
}

/// `sleep --yes` during an agent's turn never prints only "asleep at …". `--yes` answers the
/// question, it does not take away what the question said: what is frozen mid-turn is named,
/// and that it goes on after the wake.
#[test]
fn sleep_with_yes_names_what_it_freezes_mid_turn() {
    let system = set_up();
    let agents = json!([{"name": "claude", "terminal": "pts/1", "state": "working", "doing": "cargo test", "keepsAwake": true}]);
    gateway(&system, idle_with(&["claude on pts/1", "sleep on pts/5"], &agents), None);
    let (code, out, asked) = sleep(&system, SleepAsked { yes: true, if_idle: false }, "");
    assert_eq!((code, asked.as_str()), (0, ""), "{out}");
    assert_eq!(
        out,
        "  claude on pts/1, at work: its turn waits and goes on after the wake\n  sleep on pts/5: it is frozen with the devbox and goes on after the wake\n✓ asleep at 14:13 UTC; it wakes when you open the editor or a terminal, never by itself\n"
    );
}

/// Agents that wait for their user are listed and do not stop a sleep: nothing is asked.
#[test]
fn only_waiting_agents_sleep_without_a_question() {
    let system = set_up();
    let at = i64::try_from(NOW - 600).unwrap() * 1000;
    let agents = json!([{"name": "claude", "terminal": "pts/2", "state": "waiting", "waitingSince": at, "keepsAwake": false}]);
    let read = gateway(&system, idle_with(&[], &agents), None);
    let (code, out, asked) = sleep(&system, SleepAsked::default(), "not now");
    assert_eq!((code, asked.as_str()), (0, ""), "{out}");
    assert_eq!(
        out,
        "  claude on pts/2, waiting for you since 14:03 UTC: it does not stop a sleep\n✓ asleep at 14:13 UTC; it wakes when you open the editor or a terminal, never by itself\n"
    );
    assert_eq!(read.lock().unwrap().len(), 1);

    // Asleep now: `status` says since when and that it was yours.
    let (_, status, _) = devbox(&system, &["status"]);
    assert!(
        status.contains(
            "  VM          asleep since 14:13 UTC, put to sleep by you, its memory saved"
        ),
        "{status}"
    );
}

/// Right after Ctrl-C on `sleep 900` and closing its terminal, the gateway's last check, up to
/// a minute old, still names `sleep on pts/0`: `sleep --if-idle` must not refuse on it. It acts
/// on what runs now.
#[test]
fn sleep_asks_what_runs_now_not_what_ran_at_the_last_check() {
    let system = set_up();
    let read = gateway_now(
        &system,
        idle_with(&["sleep on pts/0"], &json!([])),
        Some(idle_with(&[], &json!([]))),
        None,
    );
    let (code, out, asked) = sleep(&system, SleepAsked { if_idle: true, yes: false }, "");
    assert_eq!((code, asked.as_str()), (0, ""), "{out}");
    assert!(out.contains("✓ asleep at"), "{out}");
    assert_eq!(read.lock().unwrap().len(), 1);
    assert!(
        system.ran().iter().any(|c| c.args.last().is_some_and(|url| url.ends_with("?fresh=1")))
    );
}

/// The gateway's public status has no answer to the request, and an idle sleep that begins
/// minutes later is not the command's own ("asleep", exit 0). Only this request's answer counts:
/// a stop Incus reports, or one of the gateway's own that is not the user's, is not it.
#[test]
fn a_sleep_that_is_not_this_requests_is_never_taken_for_its_answer() {
    let system = set_up();
    system.program("curl", |command| {
        let url = command.args.last().map_or("", String::as_str);
        url.contains("/__devbox/status").then(|| {
            // The gateway went to sleep by itself, idle: its stop is not the user's.
            let status = json!({"v": 1, "phase": "idle", "vm": "stopped", "state": "asleep",
                "lastStop": {"at": (NOW + 600) * 1000, "reason": "idle 5m", "mode": "stateful", "ms": 4000},
                "sleepAsked": {"at": 1, "state": "asleep"}});
            printed(&status.to_string())
        })?
    });
    system.meanwhile(|system| {
        if system.text("/etc/devbox/sleep-request.json").is_some() {
            system.incus(|incus| {
                let vm = incus.instances.get_mut("devbox").unwrap();
                vm.status = "Stopped".to_owned();
                vm.stateful = true;
            });
        }
    });
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&|_: &str, _: bool| None),
    };
    let mut out = Vec::new();
    let result = commands::sleep(&front, SleepAsked { if_idle: false, yes: true }, &mut out);
    let out = String::from_utf8(out).unwrap();
    assert!(!out.contains("asleep at"), "another sleep was taken for this one: {out}");
    assert!(result.is_err(), "{out}");
}

/// The host never reads the gateway's public status, which is anyone's and leaves out what runs:
/// when the gateway on this host does not answer, the command says so, with its address.
#[test]
fn a_gateway_that_does_not_answer_on_this_host_is_said_with_its_address() {
    let system = set_up();
    system.program("curl", |command| {
        let url = command.args.last().map_or("", String::as_str);
        if url.starts_with("https://") && url.contains("/__devbox/status") {
            // The public status: it would say nothing runs.
            let status = json!({"v": 1, "phase": "idle", "vm": "running", "state": "awake", "idle": {"idleMs": 0}});
            return printed(&status.to_string());
        }
        url.contains("/__devbox/status").then(|| devbox_core::system::Output {
            code: Some(7),
            stderr: b"curl: (7) Failed to connect to 172.18.0.1 port 8080: Connection refused".to_vec(),
            ..devbox_core::system::Output::default()
        })
    });
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&|_: &str, _: bool| None),
    };
    let mut out = Vec::new();
    let error =
        commands::sleep(&front, SleepAsked { if_idle: true, yes: false }, &mut out).unwrap_err();
    let said = format!("{error}");
    assert!(said.contains("the gateway on this server does not answer at 172.18.0.1:8080: curl: (7) Failed to connect"), "{said}");
    assert!(system.text("/etc/devbox/sleep-request.json").is_none(), "asked for a sleep anyway");
}

/// `--if-idle` stops for a dev server, and asks nothing.
#[test]
fn if_idle_stops_for_a_dev_server() {
    let system = set_up();
    let read = gateway(&system, idle_with(&["node vite on pts/4"], &json!([])), None);
    let (code, out, asked) = sleep(&system, SleepAsked { if_idle: true, yes: false }, "sleep");
    assert_eq!((code, asked.as_str()), (commands::EXIT_NOT_ASLEEP, ""));
    assert_eq!(
        out,
        "Not asleep: this keeps the devbox awake, and --if-idle sleeps only when nothing does.\n  node vite on pts/4\n"
    );
    assert!(read.lock().unwrap().is_empty());

    // `--yes` sleeps it without asking.
    let (code, out, asked) = sleep(&system, SleepAsked { if_idle: false, yes: true }, "");
    assert_eq!((code, asked.as_str()), (0, ""), "{out}");
}

/// A VM whose memory does not fit in the pool: why, with free and needed space, and nothing
/// asked of the gateway. And the gateway's own refusal is said as it gives it.
#[test]
fn a_sleep_that_cannot_be_is_said_with_why_and_changes_nothing() {
    let system = set_up();
    system.incus(|incus| incus.pool_bytes = (100 << 30, 2 << 30));
    let read = gateway(&system, idle_with(&[], &json!([])), None);
    let (code, out, _) = sleep(&system, SleepAsked::default(), "");
    assert_eq!(code, commands::EXIT_NOT_ASLEEP);
    assert_eq!(
        out,
        "✗ The devbox cannot sleep now: saving its memory needs 5.0 GiB and the storage pool default has 2.0 GiB free. Nothing was changed; `devbox status` shows the pool.\n"
    );
    assert!(read.lock().unwrap().is_empty());

    let system = set_up();
    gateway(&system, idle_with(&[], &json!([])), Some("a wake is under way"));
    let (code, out, _) = sleep(&system, SleepAsked::default(), "");
    assert_eq!(code, commands::EXIT_NOT_ASLEEP);
    assert_eq!(out, "✗ The devbox did not go to sleep: a wake is under way.\n");
}

fn devbox(system: &FakeSystem, args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(
        system,
        std::iter::once("devbox").chain(args.iter().copied()),
        &mut out,
        &mut err,
    );
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// `status --why` begins with what keeps the VM awake now, then what the gateway decided in the
/// last day, newest first and in local time (so that `| head` shows the latest), read from the
/// file the gateway writes: its shape is the shared fixture, which the gateway's tests hold too.
/// (Reading another shape, `--why` would say the gateway had decided nothing in a day it had
/// decided all day.)
#[test]
fn status_why_says_what_keeps_the_vm_awake_now_and_the_days_decisions() {
    let system = set_up();
    let agents = json!([{"name": "claude", "terminal": "pts/0", "state": "working", "keepsAwake": true, "why": "its terminal printed 3.1 KB in the last 2m"}]);
    let _read = gateway(&system, idle_with(&["claude on pts/0"], &agents), None);
    // The fixture's decisions are of 1 790 000 000 to 1 790 000 915 s: the clock is just after.
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + 1000));
    system.put(
        "/var/lib/devbox/gateway/decisions.json",
        devbox_tests::read("tests/fixtures/contracts/decisions.json"),
    );
    let (code, out, err) = devbox(&system, &["status", "--why"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert_eq!(
        out,
        "Now: awake, running: claude on pts/0 (its terminal printed 3.1 KB in the last 2m); it sleeps 15m after that stops\n\n\
         What the gateway decided about sleep and waking, newest first:\n\
         \x20 14:28 UTC  sleep       idle for 5m0s: going to sleep\n\
         \x20 14:23 UTC  looked      nothing keeps the devbox awake\n\
         \x20 14:13 UTC  looked      keeps the devbox awake: claude on pts/0 (claude: its terminal printed 3.1 KB in the last 2m) — found 40 times, until 14:23 UTC\n\
         \x20 14:13 UTC  started     the gateway started and found the devbox awake\n"
    );
    let (_, json, _) = devbox(&system, &["status", "--why", "--json"]);
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["decisions"].as_array().unwrap().len(), 4);
    assert_eq!(json["decisions"][1]["count"], 40);
    assert!(json["now"].as_str().unwrap().starts_with("awake, running: claude on pts/0"));

    // A day later only what is younger than a day is left.
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + 700 + 24 * 3600));
    let (_, json, _) = devbox(&system, &["status", "--why", "--json"]);
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["decisions"].as_array().unwrap().len(), 1, "{json}");
}

/// Each sleep writes the VM's memory to the disk: `status` says how often it slept in the last day
/// and about how much that wrote, and warns past 100 GiB a day.
#[test]
fn status_counts_the_days_sleeps_and_what_they_wrote() {
    let system = set_up();
    let _read = gateway(&system, idle_with(&[], &json!([])), None);
    let slept: Vec<Value> = (0..30_u64)
        .map(|n| json!({"at": (NOW - 3000 - n * 600) * 1000, "kind": "slept", "text": "asleep (memory saved): idle 5m"}))
        .rev()
        .collect();
    system.put("/var/lib/devbox/gateway/decisions.json", serde_json::to_string(&slept).unwrap());
    let (_, out, _) = devbox(&system, &["status"]);
    let line = out.lines().find(|l| l.starts_with("  Sleeps ")).unwrap();
    assert!(line.contains("; 30 in the last day, about "), "{line}");
    assert!(line.ends_with("a longer `--idle` writes less"), "{line}");
    let (_, json, _) = devbox(&system, &["status", "--json"]);
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["sleeps"]["day"], 30);
    assert!(json["sleeps"]["bytesWritten"].as_u64().unwrap() > 100 << 30, "{json}");
}

/// Without `--all`, `status --why` shows the latest 15 decisions and says how many are earlier.
#[test]
fn status_why_shows_the_latest_and_all_of_them_with_all() {
    let system = set_up();
    let _read = gateway(&system, idle_with(&[], &json!([])), None);
    let decisions: Vec<Value> = (0..20_u64)
        .map(|n| json!({"at": (NOW + n * 60) * 1000, "kind": "check", "text": format!("look {n}")}))
        .collect();
    system.put("/var/lib/devbox/gateway/decisions.json", Value::from(decisions).to_string());
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + 1300));
    let (_, out, _) = devbox(&system, &["status", "--why"]);
    let looks: Vec<&str> = out.lines().filter(|l| l.contains("look ")).collect();
    assert_eq!(looks.len(), 15, "{out}");
    assert!(looks[0].ends_with("look 19") && looks[14].ends_with("look 5"), "{out}");
    assert!(
        out.ends_with(
            "  … and 5 earlier in the last 24 hours: `devbox status --why --all` shows them\n"
        ),
        "{out}"
    );
    let (_, all, _) = devbox(&system, &["status", "--why", "--all"]);
    assert_eq!(all.lines().filter(|l| l.contains("look ")).count(), 20, "{all}");
    assert!(!all.contains("earlier"), "{all}");
}

/// While a sleep is under way, `status` and `awake` say so, with its step and how long it has
/// taken, never a countdown that has run out ("sleeps in 0m" while the VM saves its memory).
/// Past the estimate it says a few more seconds.
#[test]
fn a_sleep_under_way_is_said_with_its_step_by_status_and_awake() {
    let system = set_up();
    let now = i64::try_from(NOW).unwrap() * 1000;
    let step = Arc::new(Mutex::new(
        json!({"step": "saving", "stepBegan": now - 40_000, "expectMs": 90_000}),
    ));
    {
        let step = Arc::clone(&step);
        system.program("curl", move |command| {
            let url = command.args.last().map_or("", String::as_str);
            if !url.ends_with("/__devbox/status") {
                return None;
            }
            let status = json!({"v": 1, "version": "3f9c2d1", "phase": "stopping", "vm": "running", "state": "stopping", "serverNow": now,
                "idle": {"limitMs": 300_000, "idleMs": 300_000, "sleepsAt": now, "vmBusy": []},
                "sleeping": *step.lock().unwrap()});
            printed(&status.to_string())
        });
    }
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let _ = devbox_cli::run_on(&system, args.iter().copied(), &mut out, &mut err);
        String::from_utf8(out).unwrap()
    };
    let status = run(&["devbox", "status"]);
    assert!(
        status.contains(
            "\n  Awake       going to sleep now: saving its memory, 40s of about 1m 30s; this can't be stopped\n"
        ),
        "{status}"
    );
    assert!(!status.contains("sleeps in"), "{status}");

    *step.lock().unwrap() =
        json!({"step": "saving", "stepBegan": now - 100_000, "expectMs": 90_000});
    let status = run(&["devbox", "status"]);
    assert!(
        status.contains(
            "going to sleep now: saving its memory, 1m 40s: a few more seconds; this can't be stopped\n"
        ),
        "{status}"
    );

    *step.lock().unwrap() = json!({"step": "maintenance", "stepBegan": now - 65_000});
    let status = run(&["devbox", "status"]);
    assert!(
        status.contains(
            "going to sleep now: its maintenance first, 1m 05s so far; anything you do calls it off\n"
        ),
        "{status}"
    );
}

/// The warning is a state that `status` and `status --why` say, with its seconds left; the save
/// says that it cannot be stopped and, once the user has asked for it, that the VM wakes as soon
/// as it ends; and a warning that was cancelled says what kept it awake, for ten minutes.
#[test]
fn the_warning_the_save_and_kept_awake_are_said_by_status_and_why() {
    let system = set_up();
    let now = i64::try_from(NOW).unwrap() * 1000;
    let said = Arc::new(Mutex::new(json!({})));
    {
        let said = Arc::clone(&said);
        system.program("curl", move |command| {
            let url = command.args.last().map_or("", String::as_str);
            if !url.ends_with("/__devbox/status") {
                return None;
            }
            let mut status = json!({"v": 1, "version": "3f9c2d1", "phase": "idle", "vm": "running", "state": "awake", "serverNow": now,
                "idle": {"limitMs": 300_000, "idleMs": 258_000, "sleepsAt": now + 42_000, "vmBusy": []}});
            for (key, value) in said.lock().unwrap().as_object().unwrap() {
                status[key] = value.clone();
            }
            printed(&status.to_string())
        });
    }
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let _ = devbox_cli::run_on(&system, args.iter().copied(), &mut out, &mut err);
        String::from_utf8(out).unwrap()
    };
    let both = |line: &str| {
        let status = run(&["devbox", "status"]);
        assert!(status.contains(&format!("\n  Awake       {line}\n")), "{line}\n{status}");
        let why = run(&["devbox", "status", "--why"]);
        let now = line
            .strip_prefix("sleeps")
            .map_or(line.to_owned(), |rest| format!("awake, sleeps{rest}"));
        assert!(why.starts_with(&format!("Now: {now}\n")), "{now}\n{why}");
    };

    *said.lock().unwrap() = json!({"lifecycle": "warning", "warning": {"began": now - 18_000, "sleepsAt": now + 42_000, "reason": "idle 5m",
        "text": "devbox goes to sleep in 60s (idle 5m): press any key to keep it awake"}});
    both(
        "warning: goes to sleep in 42s (idle 5m) unless you do something: a key in any terminal or the editor keeps it awake",
    );
    let json: Value = serde_json::from_str(&run(&["devbox", "status", "--json"])).unwrap();
    assert_eq!(json["gateway"]["lifecycle"], "warning", "{json}");
    let warning = said.lock().unwrap().clone();
    // Due, and the gateway's last look not begun yet: never "in 0s" for as long as that takes.
    for past in [0, 400, 13_000] {
        said.lock().unwrap()["warning"]["sleepsAt"] = json!(now - past);
        both(
            "warning: goes to sleep now (idle 5m) unless you do something: a key in any terminal or the editor keeps it awake",
        );
    }
    *said.lock().unwrap() = warning;
    assert_eq!(json["awake"]["goingToSleep"], false, "{json}");

    *said.lock().unwrap() = json!({"lifecycle": "saving", "phase": "stopping",
        "sleeping": {"step": "saving", "stepBegan": now - 40_000, "expectMs": 90_000, "wakesAfter": "the boot screen's button"}});
    both(
        "going to sleep now: saving its memory, 40s of about 1m 30s; this can't be stopped: waking as soon as the save ends (the boot screen's button)",
    );

    *said.lock().unwrap() = json!({"lifecycle": "last look", "phase": "stopping", "sleeping": {"step": "looking", "stepBegan": now - 1_000}});
    both("going to sleep now: a last look at what runs; anything you do calls it off");

    // The user's own sleep is not called off by typing: they typed `devbox sleep`.
    *said.lock().unwrap() = json!({"lifecycle": "maintenance", "phase": "maintaining",
        "sleeping": {"step": "maintenance", "by": "you", "stepBegan": now - 12_000}});
    both(
        "going to sleep now: its maintenance first, 12s so far; you asked for this sleep, so typing does not call it off: a new terminal or the page's Wake button does",
    );

    // Kept awake nine minutes ago is still said; eleven minutes ago is not.
    for (ago, shown) in [(9, true), (11, false)] {
        *said.lock().unwrap() = json!({"lifecycle": "counting down",
            "keptAwake": {"at": now - ago * 60_000, "why": "typing in a terminal of the devbox (laptop)", "text": "devbox was kept awake: typing in a terminal of the devbox (laptop)"}});
        let status = run(&["devbox", "status"]);
        let kept = status.contains("(kept awake at ")
            && status.contains(": typing in a terminal of the devbox (laptop))");
        assert_eq!(kept, shown, "{ago} min ago:\n{status}");
        let why = run(&["devbox", "status", "--why"]);
        assert_eq!(why.lines().next().unwrap().contains("(kept awake at "), shown, "{why}");
    }
}

/// The gateway's public status has an empty `why`, and a command given that one would say
/// "(kept awake at 19:14 EST: )", the reason empty, while the history has it. The
/// line never ends in ": )": it says what the gateway says kept it awake, in the gateway's own
/// words, the same in `status`, its `awake.text`, `status --why` and the history, for each kind.
#[test]
fn kept_awake_says_what_kept_it_awake_in_the_same_words_everywhere() {
    let system = set_up();
    let now = i64::try_from(NOW).unwrap() * 1000;
    let said = Arc::new(Mutex::new(json!(null)));
    {
        let said = Arc::clone(&said);
        system.program("curl", move |command| {
            let url = command.args.last().map_or("", String::as_str);
            if !url.ends_with("/__devbox/status") {
                return None;
            }
            printed(&json!({"v": 1, "version": "3f9c2d1", "phase": "idle", "vm": "running", "state": "awake", "serverNow": now,
                "lifecycle": "counting down", "keptAwake": said.lock().unwrap().clone(),
                "idle": {"limitMs": 300_000, "idleMs": 60_000, "sleepsAt": now + 240_000, "vmBusy": []}}).to_string())
        });
    }
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let _ = devbox_cli::run_on(&system, args.iter().copied(), &mut out, &mut err);
        String::from_utf8(out).unwrap()
    };
    let at = devbox_core::zone::Zone::load(&system).clock(i64::try_from(NOW).unwrap() - 60);
    // Each kind of kept-awake, as the gateway words it.
    for why in [
        "typing in a terminal of the devbox (laptop)",
        "typing in a Rex terminal (pts/3)",
        "typing in a terminal of the editor (pts/5)",
        "a key or a click on the editor page",
        "a terminal opened (laptop)",
        "in the devbox: claude on pts/1",
        "editor: GET /",
        "you came back: typing in a terminal of the devbox (laptop)",
    ] {
        *said.lock().unwrap() = json!({"at": now - 60_000, "why": why, "text": format!("devbox was kept awake: {why}")});
        system.put(
            "/var/lib/devbox/gateway/decisions.json",
            json!([{"at": now - 60_000, "kind": "kept-awake", "text": format!("kept awake: {why}")}]).to_string(),
        );
        let sleeps =
            devbox_core::zone::Zone::load(&system).clock(i64::try_from(NOW).unwrap() + 240);
        let kept = format!("(kept awake at {at}: {why})");
        let golden = format!(
            "nothing: it sleeps at {sleeps} (in 4m), unless you type, an agent works or a program runs {kept}"
        );
        let json: Value = serde_json::from_str(&run(&["devbox", "status", "--json"])).unwrap();
        assert_eq!(json["awake"]["text"], golden.as_str(), "{why}");
        let status = run(&["devbox", "status"]);
        assert!(status.lines().any(|line| line.trim_end().ends_with(&golden)), "{why}\n{status}");
        let history = run(&["devbox", "status", "--why"]);
        let first = history.lines().next().unwrap_or_default();
        assert!(first.starts_with("Now: ") && first.ends_with(&kept), "{why}\n{history}");
        assert!(history.contains(&format!("kept awake: {why}")), "the history: {history}");
    }
    // The public status has no `why` (it names a device or a program), only that it was kept
    // awake: that is said, and a status with neither says no reason at all. Never ": )".
    for (kept, ends) in [
        (
            json!({"at": now - 60_000, "why": "", "text": "devbox was kept awake: you came back"}),
            format!("(kept awake at {at}: you came back)"),
        ),
        (
            json!({"at": now - 60_000, "text": "devbox was kept awake: you came back"}),
            format!("(kept awake at {at}: you came back)"),
        ),
        (json!({"at": now - 60_000, "why": ""}), format!("(kept awake at {at})")),
    ] {
        *said.lock().unwrap() = kept.clone();
        let json: Value = serde_json::from_str(&run(&["devbox", "status", "--json"])).unwrap();
        let text = json["awake"]["text"].as_str().unwrap();
        assert!(text.ends_with(&ends), "{kept}: {text}");
        assert!(!run(&["devbox", "status"]).contains(": )"), "{kept}");
    }
}

/// Under moi, the live line of a refused sleep must not name `devbox status --why`: what
/// the live region is given is not written through the writer that retypes commands. Every text
/// a live line of `commands` is given, when it is made elsewhere, goes through `live`, which
/// retypes it; and the refusal names the embedder's command.
#[test]
fn every_live_line_of_a_host_command_names_the_command_as_typed() {
    let source = devbox_tests::read("crates/devbox-core/src/commands.rs");
    let given = [".fail(&", ".say(&", ".note(&", ".skip(&", ".explain(&", ".done(Some(&"];
    let bare: Vec<(usize, &str)> = source
        .lines()
        .enumerate()
        .filter(|(_, line)| given.iter().any(|call| line.contains(call)))
        .filter(|(_, line)| !line.contains("live(front, "))
        .map(|(n, line)| (n + 1, line.trim()))
        .collect();
    assert!(bare.is_empty(), "live lines given text that was not retyped: {bare:#?}");

    let system = set_up();
    gateway_says(&system, idle_with(&[], &json!([])), json!({"state": "refused"}));
    let put = |_: &str, _: bool| Some(String::new());
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&put),
    };
    let mut out = Vec::new();
    let done = commands::sleep(&front, SleepAsked { if_idle: true, yes: false }, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(done.code, commands::EXIT_NOT_ASLEEP, "{out}");
    assert!(out.contains("`moi devbox status --why`") && !out.contains("`devbox "), "{out}");
    assert_eq!(
        commands::live(
            &front,
            "the gateway did not say why to this server: `devbox status --why` on the server says"
        ),
        "the gateway did not say why to this server: `moi devbox status --why` on the server says"
    );

    // And a refusal the gateway gives this host its reason for is said with the reason.
    let system = set_up();
    gateway_says(
        &system,
        idle_with(&[], &json!([])),
        json!({"state": "refused", "why": "running: sleep on pts/5"}),
    );
    let (code, out, _) = sleep(&system, SleepAsked { if_idle: true, yes: false }, "");
    assert_eq!(code, commands::EXIT_NOT_ASLEEP, "{out}");
    assert!(out.contains("✗ The devbox did not go to sleep: running: sleep on pts/5.\n"), "{out}");
}

/// A terminal nobody is at: a pipe, or `</dev/null`.
struct Nobody;

impl devbox_core::talk::Terminal for Nobody {
    fn ask(&self, _: &str, _: Duration) -> std::io::Result<Option<String>> {
        Ok(None)
    }

    fn ask_secret(&self, _: &str, _: Duration) -> std::io::Result<Option<String>> {
        Ok(None)
    }
}

/// A gateway that answers each request it reads with `says` (its `sleepAsked`, the request's `at`
/// put in), or with nothing at all when `says` is null; `idle` is what it says runs. Returns the
/// requests it read.
fn gateway_says(system: &FakeSystem, idle: Value, says: Value) -> Arc<Mutex<Vec<Value>>> {
    let read = Arc::new(Mutex::new(Vec::<Value>::new()));
    {
        let read = Arc::clone(&read);
        system.program("curl", move |command| {
            let url = command.args.last().map_or("", String::as_str);
            if !url.contains("/__devbox/status") {
                return None;
            }
            let mut status = json!({"v": 1, "version": "1.2.0", "phase": "idle", "vm": "running", "state": "awake", "idle": idle});
            if let (Some(request), false) = (read.lock().unwrap().last(), says.is_null()) {
                let mut asked = says.clone();
                asked["at"] = request["at"].clone();
                status["sleepAsked"] = asked;
            }
            printed(&status.to_string())
        });
    }
    {
        let read = Arc::clone(&read);
        system.meanwhile(move |system| {
            let Some(text) = system.text("/etc/devbox/sleep-request.json") else { return };
            let request: Value = serde_json::from_str(&text).unwrap();
            let mut read = read.lock().unwrap();
            if read.last() != Some(&request) {
                read.push(request);
            }
        });
    }
    read
}

/// Seconds the command took on the fake clock.
fn took(system: &FakeSystem) -> u64 {
    use devbox_core::system::System as _;
    system.monotonic().as_secs() - NOW
}

/// `moi devbox sleep --if-idle` is given the gateway's public status. A status that left the
/// answer out would have the command wait minutes for a refusal the gateway had made: the public
/// status keeps the answer's state without its why, and the refusal is printed within the
/// deadline.
#[test]
fn a_refusal_for_if_idle_reaches_the_command_within_its_deadline() {
    let system = set_up();
    // what runs began after the gateway's last check: the look finds nothing, the gateway refuses
    gateway_says(&system, idle_with(&[], &json!([])), json!({"state": "refused"}));
    let started = took(&system);
    let (code, out, _) = sleep(&system, SleepAsked { if_idle: true, yes: false }, "");
    assert_eq!(code, commands::EXIT_NOT_ASLEEP, "{out}");
    assert!(out.contains("✗ The devbox did not go to sleep: the gateway did not say why to this server: `devbox status --why` on the server says."), "{out}");
    assert!(
        took(&system) - started <= devbox_core::setup::sleep::TAKEN_WITHIN_SECS,
        "took {}s",
        took(&system) - started
    );
}

/// An answer in a form the command does not read fails at once, naming both versions.
#[test]
fn an_answer_in_an_unknown_form_fails_at_once_with_both_versions() {
    let system = set_up();
    gateway_says(&system, idle_with(&[], &json!([])), json!({"state": "postponed"}));
    let front = Front { system: &system, program: "moi devbox", terminal: &Nobody };
    let mut out = Vec::new();
    let started = took(&system);
    let error =
        commands::sleep(&front, SleepAsked { if_idle: true, yes: false }, &mut out).unwrap_err();
    let error = format!("{error}");
    assert!(
        error.contains(&format!(
            "the gateway answered \"postponed\", which this command does not read: the gateway is devbox 1.2.0, this moi carries devbox {}: update moi",
            devbox_core::CORE_VERSION
        )),
        "{error}"
    );
    assert!(took(&system) - started <= 2, "not at once: {}s", took(&system) - started);
}

/// A gateway that never takes the request (another version's, or one that cannot read the file)
/// is said at the deadline, in seconds, with both versions.
#[test]
fn no_answer_at_all_fails_at_the_deadline() {
    let system = set_up();
    let read = gateway_says(&system, idle_with(&[], &json!([])), Value::Null);
    let front = Front { system: &system, program: "moi devbox", terminal: &Nobody };
    let mut out = Vec::new();
    let started = took(&system);
    let error =
        commands::sleep(&front, SleepAsked { if_idle: true, yes: false }, &mut out).unwrap_err();
    let error = format!("{error}");
    assert!(error.contains("the gateway did not take the request in 15 s, and the devbox was not put to sleep. the gateway is devbox 1.2.0"), "{error}");
    assert_eq!(took(&system) - started, devbox_core::setup::sleep::TAKEN_WITHIN_SECS);
    assert_eq!(read.lock().unwrap().len(), 1);
}

/// Without a terminal, a sleep that would need a yes is refused at once, saying why; and
/// one whose look found nothing is asked for only if nothing runs, so that what began since is
/// refused by the gateway, by name, never slept on.
#[test]
fn without_a_terminal_a_sleep_that_needs_a_yes_is_refused_at_once() {
    let system = set_up();
    let read = gateway_says(
        &system,
        idle_with(&["sleep on pts/0"], &json!([])),
        json!({"state": "asleep"}),
    );
    let front = Front { system: &system, program: "moi devbox", terminal: &Nobody };
    let mut out = Vec::new();
    let started = took(&system);
    let done = commands::sleep(&front, SleepAsked::default(), &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(done.code, commands::EXIT_NOT_ASLEEP, "{out}");
    assert!(out.contains("Not asleep: sleep on pts/0 keeps the devbox awake, and without a terminal nobody can say to sleep anyway (`--yes` does). Nothing was changed."), "{out}");
    assert!(read.lock().unwrap().is_empty(), "nothing is asked for");
    assert!(took(&system) - started <= 1);

    let system = set_up();
    let read = gateway_says(
        &system,
        idle_with(&[], &json!([])),
        json!({"state": "refused", "why": "running: sleep on pts/0"}),
    );
    let front = Front { system: &system, program: "moi devbox", terminal: &Nobody };
    let mut out = Vec::new();
    let done = commands::sleep(&front, SleepAsked::default(), &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(done.code, commands::EXIT_NOT_ASLEEP, "{out}");
    assert!(out.contains("✗ The devbox did not go to sleep: running: sleep on pts/0."), "{out}");
    let request = read.lock().unwrap()[0].clone();
    assert_eq!(
        (request["if_idle"].clone(), request["force"].clone()),
        (json!(true), json!(false)),
        "{request}"
    );
    assert_eq!(request["by"], json!(format!("moi (devbox-core {})", devbox_core::CORE_VERSION)));
}
