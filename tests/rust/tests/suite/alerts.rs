//! `devbox alerts`: from Rex's events to pushes, and the pushes themselves (ntfy through curl,
//! with every secret on standard input). The events are in the envelopes Rex documents
//! (`tests/fixtures/rex/events.jsonl`); the fields of a program status are the Program Status
//! Protocol's, which have not been compared with the real app (ARCHITECTURE.md § Limits).

use std::io::{BufRead, Cursor};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devbox_cli::alerts::{Rules, Watcher, follow};
use devbox_core::config::NtfySettings;
use devbox_core::fake::FakeSystem;
use devbox_core::ntfy::{self, Message, Priority};
use devbox_core::secret::Secret;
use devbox_core::system::{Command, Output};

fn rules() -> Rules {
    Rules {
        min_work: Duration::from_secs(60),
        cooldown: Duration::from_secs(120),
        home: "/home/dev".to_owned(),
    }
}

fn events() -> Vec<String> {
    devbox_tests::read("tests/fixtures/rex/events.jsonl").lines().map(str::to_owned).collect()
}

/// Feeds the fixture's lines, `seconds[i]` after the start for line `i`.
fn feed(watcher: &mut Watcher, lines: &[String], seconds: &[u64]) -> Vec<Message> {
    lines
        .iter()
        .zip(seconds)
        .flat_map(|(line, &at)| watcher.feed(line, Duration::from_secs(at)))
        .collect()
}

#[test]
fn a_blocked_agent_a_long_task_that_ends_and_a_notification_are_pushed() {
    let mut watcher = Watcher::new(rules());
    // created, joined, pwd, working at 0s, blocked at 30s, working at 40s, done at 400s, notify, exit
    let pushed = feed(&mut watcher, &events(), &[0, 0, 0, 0, 30, 40, 400, 401, 402]);
    let shown: Vec<(String, String, Priority)> =
        pushed.iter().map(|m| (m.title.clone(), m.body.clone(), m.priority)).collect();
    assert_eq!(
        shown,
        [
            (
                "Claude Code needs you".to_owned(),
                "Run cargo test?\napi · ~/code/api".to_owned(),
                Priority::High
            ),
            (
                "Claude Code finished".to_owned(),
                "Refactored 12 handlers\napi · ~/code/api".to_owned(),
                Priority::Default
            ),
            (
                "Build finished".to_owned(),
                "make: done\napi · ~/code/api".to_owned(),
                Priority::Default
            ),
        ]
    );
    assert_eq!(pushed[0].tags, ["raising_hand"]);
    assert_eq!(pushed[0].click, None, "Rex has no link to a session");
}

#[test]
fn a_quick_task_ends_without_a_push() {
    let mut watcher = Watcher::new(rules());
    let lines = events();
    // working at 0s, done at 20s: under alerts.min_work.
    let pushed =
        feed(&mut watcher, &[lines[0].clone(), lines[3].clone(), lines[6].clone()], &[0, 0, 20]);
    assert!(pushed.is_empty(), "{pushed:?}");
}

#[test]
fn the_same_record_is_not_pushed_again_within_the_cooldown() {
    let mut watcher = Watcher::new(rules());
    let lines = events();
    let blocked = &lines[4];
    let working = &lines[5];
    let sequence = [blocked, working, blocked, working, blocked];
    let pushed: Vec<Message> = sequence
        .iter()
        .zip([0, 10, 20, 200, 210])
        .flat_map(|(line, at)| watcher.feed(line, Duration::from_secs(at)))
        .collect();
    assert_eq!(pushed.len(), 2, "at 0s, and at 210s once the cooldown is over");
    // The same state reported twice is one change.
    let mut watcher = Watcher::new(rules());
    let twice: Vec<Message> =
        [blocked, blocked].iter().flat_map(|l| watcher.feed(l, Duration::ZERO)).collect();
    assert_eq!(twice.len(), 1);
}

#[test]
fn statuses_read_in_any_form_a_program_reports_them() {
    let mut watcher = Watcher::new(rules());
    let status = |record: &str| {
        format!(
            r#"{{"type":"session_event","payload":{{"session_id":"session:01ABCDEFGH","event":{{"type":"block_event","payload":{{"block_id":"b2","name":"terminal.program_status_changed","payload":{{"id":"x","record":{record}}}}}}}}}}}"#
        )
    };
    // Decoded text, no app, no label known for the session: its id, shortened.
    let pushed = watcher.feed(
        &status(r#"{"state":"blocked","kind":"question","msg":"Which branch?"}"#),
        Duration::ZERO,
    );
    assert_eq!(pushed.len(), 1);
    assert_eq!(pushed[0].title, "A program needs you");
    assert_eq!(pushed[0].body, "Which branch?\n01ABCDEF");
    // No message: the kind says what it wants. A cleared record starts over.
    let mut watcher = Watcher::new(rules());
    assert_eq!(
        watcher.feed(&status("null"), Duration::ZERO),
        [] as [devbox_core::ntfy::Message; 0]
    );
    let pushed =
        watcher.feed(&status(r#"{"state":"blocked","kind":"auth","app":"codex"}"#), Duration::ZERO);
    assert_eq!(
        (pushed[0].title.as_str(), pushed[0].body.as_str()),
        ("Codex needs you", "needs you to sign in\n01ABCDEF")
    );
    // Lines that are not events, or events of no interest, are passed over.
    for line in ["", "not json", "{}", r#"{"type":"session_destroyed","payload":{}}"#] {
        assert!(watcher.feed(line, Duration::ZERO).is_empty(), "{line}");
    }
}

fn settings() -> NtfySettings {
    NtfySettings {
        version: 1,
        url: "https://ntfy.example.com/".to_owned(),
        topic: Secret::new("devbox-FAKEtopicFAKEtopic12"),
        token: Some(Secret::new("FAKE-ntfy-token")),
    }
}

/// A machine whose curl keeps what it was given and answers with `code`.
fn curl(code: i32) -> (FakeSystem, Arc<Mutex<Vec<Command>>>) {
    let system = FakeSystem::new();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&calls);
    system.program("curl", move |c: &Command| {
        kept.lock().unwrap().push(c.clone());
        Some(Output {
            code: Some(code),
            stderr: b"curl: (22) The requested URL returned error: 403\n".to_vec(),
            ..Output::default()
        })
    });
    (system, calls)
}

#[test]
fn a_push_is_one_curl_with_everything_secret_on_its_input() {
    let (system, calls) = curl(0);
    let mut message = Message::new("Waking devbox", "Ready in ~10 s");
    message.tags = vec!["hourglass".to_owned()];
    message.sequence_id = Some("wake-1790000000".to_owned());
    ntfy::publish(&system, &settings(), &message).unwrap();
    ntfy::clear(&system, &settings(), "wake-1790000000").unwrap();
    let calls = calls.lock().unwrap();
    for call in calls.iter() {
        assert_eq!(
            call.args,
            ["--silent", "--show-error", "--fail", "--max-time", "15", "--config", "-"]
        );
    }
    let config = |i: usize| String::from_utf8(calls[i].stdin.clone().unwrap()).unwrap();
    assert_eq!(
        config(0),
        "url = \"https://ntfy.example.com/devbox-FAKEtopicFAKEtopic12\"\nrequest = \"POST\"\nheader = \"Authorization: Bearer FAKE-ntfy-token\"\nheader = \"Title: Waking devbox\"\nheader = \"Priority: 3\"\nheader = \"Tags: hourglass\"\nheader = \"X-Sequence-ID: wake-1790000000\"\ndata-binary = \"Ready in ~10 s\"\n"
    );
    assert_eq!(
        config(1),
        "url = \"https://ntfy.example.com/devbox-FAKEtopicFAKEtopic12/wake-1790000000/clear\"\nrequest = \"PUT\"\nheader = \"Authorization: Bearer FAKE-ntfy-token\"\n"
    );
}

#[test]
fn what_a_program_wrote_cannot_break_out_of_the_request() {
    let (system, calls) = curl(0);
    let message =
        Message::new("Café \"done\"\nheader = \"X: y\"", "line one\nquote \" and back\\slash");
    ntfy::publish(&system, &settings(), &message).unwrap();
    let config = String::from_utf8(calls.lock().unwrap()[0].stdin.clone().unwrap()).unwrap();
    // The title is one line, encoded because it is not ASCII; the body's line ends are escapes.
    assert!(config.contains("header = \"Title: =?UTF-8?B?"), "{config}");
    assert_eq!(config.lines().filter(|l| l.starts_with("header = \"X:")).count(), 0, "{config}");
    assert!(
        config.ends_with("data-binary = \"line one\\nquote \\\" and back\\\\slash\"\n"),
        "{config}"
    );
}

#[test]
fn a_refused_push_says_why() {
    let (system, _) = curl(22);
    let error = ntfy::publish(&system, &settings(), &Message::new("t", "b")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "ntfy did not take the push: curl: (22) The requested URL returned error: 403"
    );
}

/// A notice of a terminal with no session to name it by, as Rex sends one.
fn notice(title: &str, body: &str) -> String {
    serde_json::json!({"type": "session_event", "payload": {"event": {"type": "block_event", "payload": {
        "name": "desktop_notification", "payload": {"title": title, "body": body}}}}})
    .to_string()
}

/// Every push devbox builds has a title and a text: a blank one reached the phone with only its
/// time (2026-12-12), from a notice whose title was only spaces and whose session had no name.
#[test]
fn every_push_has_a_title_and_a_text_even_from_an_empty_notice() {
    let mut watcher = Watcher::new(rules());
    let mut pushed = Vec::new();
    for (title, body) in [("", ""), ("   ", "\n"), ("Build finished", ""), ("", "make: done")] {
        pushed.extend(watcher.feed(&notice(title, body), Duration::from_secs(0)));
    }
    // a session named by spaces, and an agent's states without a message
    let named = r#"{"type":"session_created","payload":{"session":{"session_id":"session:01FAKEblank","label":"  "}}}"#;
    pushed.extend(watcher.feed(named, Duration::from_secs(1)));
    for (state, at) in [("working", 2), ("blocked", 3), ("working", 4), ("done", 400)] {
        let line = serde_json::json!({"type": "session_event", "payload": {"session_id": "session:01FAKEblank", "event": {
            "type": "block_event", "payload": {"block_id": "block:01FAKEblank", "name": "program_status_changed",
            "payload": {"id": "", "record": {"state": state, "app": "", "msg": "  "}}}}}})
        .to_string();
        pushed.extend(watcher.feed(&line, Duration::from_secs(at)));
    }
    assert_eq!(pushed.len(), 6, "{pushed:?}");
    for message in &pushed {
        assert!(
            !message.title.trim().is_empty() && !message.body.trim().is_empty(),
            "a blank push: {message:?}"
        );
    }
    assert_eq!(
        (pushed[0].title.as_str(), pushed[0].body.as_str()),
        ("Notification", "from a terminal of the VM")
    );
}

/// The sender refuses a push without a title or a text, sends nothing, and says who built it.
#[test]
fn a_blank_push_is_refused_and_nothing_is_sent() {
    let (system, calls) = curl(0);
    for (title, body) in [("", "Ready in ~10 s"), ("devbox is ready", ""), (" ", "\n")] {
        let error = ntfy::publish(&system, &settings(), &Message::new(title, body)).unwrap_err();
        let said = error.to_string();
        assert!(
            said.starts_with(
                "refused a push without a title or a text, from tests/rust/tests/suite/alerts.rs:"
            ),
            "{said}"
        );
    }
    assert!(calls.lock().unwrap().is_empty(), "nothing goes to ntfy");
}

#[test]
fn following_pushes_as_events_come_and_opens_them_again_when_they_end() {
    let (system, calls) = curl(0);
    let mut watcher = Watcher::new(rules());
    let mut opened = 0;
    let all = events().join("\n") + "\n";
    let mut open = || -> std::io::Result<Box<dyn BufRead>> {
        opened += 1;
        match opened {
            1 => Ok(Box::new(Cursor::new(all.clone()))),
            2 => Err(std::io::Error::other("rex: the server is not running")),
            _ => Ok(Box::new(Cursor::new(String::new()))),
        }
    };
    let opens = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&opens);
    let stop = move || {
        let mut n = counted.lock().unwrap();
        *n += 1;
        *n > 14
    };
    let mut logged = Vec::new();
    follow(&system, &settings(), &mut watcher, &mut open, &stop, &mut |line: &str| {
        logged.push(line.to_owned());
    });
    assert!(opened >= 3, "opened again after the end and after a failure: {opened}");
    // On the fake machine time passes only when it sleeps, so no task lasted min_work: the
    // blocked agent and the terminal's notification are pushed.
    let titles: Vec<String> = calls
        .lock()
        .unwrap()
        .iter()
        .map(|c| String::from_utf8(c.stdin.clone().unwrap()).unwrap())
        .filter_map(|config| {
            config.lines().find(|l| l.starts_with("header = \"Title: ")).map(str::to_owned)
        })
        .collect();
    assert_eq!(
        titles,
        ["header = \"Title: Claude Code needs you\"", "header = \"Title: Build finished\""]
    );
    assert!(
        logged.contains(&"couldn't follow rex's events: rex: the server is not running".to_owned()),
        "{logged:?}"
    );
}

#[test]
fn the_test_push_uses_the_vms_settings() {
    let (system, calls) = curl(0);
    system.set_env("HOME", "/home/dev");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "alerts", "test"], &mut out, &mut err);
    assert_eq!(code, ExitCode::from(2));
    assert!(
        String::from_utf8(err).unwrap().contains("/home/dev/.config/devbox/ntfy.toml"),
        "says where it looked"
    );
    system.put(
        "/home/dev/.config/devbox/ntfy.toml",
        "version = 1\ntopic = \"devbox-FAKEtopicFAKEtopic12\"\n",
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "alerts", "test"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    assert_eq!(String::from_utf8(out).unwrap(), "sent a test push to https://ntfy.sh\n");
    let config = String::from_utf8(calls.lock().unwrap()[0].stdin.clone().unwrap()).unwrap();
    assert!(
        config.starts_with("url = \"https://ntfy.sh/devbox-FAKEtopicFAKEtopic12\"\n"),
        "{config}"
    );
}
