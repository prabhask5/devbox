//! The host commands as a person runs them (`devbox_core::commands`): `devbox` and every embedder
//! (`moi devbox`) run the same flow, and what differs comes in through `Front` and `UpExtras`.

use std::cell::RefCell;
use std::io::Write;
use std::process::ExitCode;

use devbox_core::commands::{self, Front, NoExtras, Shown, UpExtras, UpFlags};
use devbox_core::fake::FakeSystem;
use devbox_core::setup::{self, SecretString, UpOptions, UpReport, Yes};
use devbox_tests::hosts::dokploy;

fn fresh() -> UpOptions {
    UpOptions {
        domain: Some("example.com".to_owned()),
        wake_password: Some(SecretString::new("FAKE-wake-password")),
        ..UpOptions::default()
    }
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

/// A person who answers from a list, in order, and whose questions are kept.
struct Person {
    answers: RefCell<Vec<&'static str>>,
    asked: RefCell<Vec<String>>,
}

impl Person {
    fn answering(answers: &[&'static str]) -> Self {
        Self {
            answers: RefCell::new(answers.iter().rev().copied().collect()),
            asked: RefCell::default(),
        }
    }

    fn ask(&self, question: &str, _secret: bool) -> Option<String> {
        self.asked.borrow_mut().push(question.to_owned());
        self.answers.borrow_mut().pop().map(str::to_owned)
    }
}

/// An embedder's part around `up`, as moi's DNS record and monitor are: it records what it was
/// called with, and changes the plan as told.
#[derive(Default)]
struct Embedder {
    changes: usize,
    stop: Option<String>,
    prepared: Vec<bool>,
    applied: usize,
}

impl UpExtras for Embedder {
    fn prepare(&mut self, options: &mut UpOptions, agreed: bool, _: &mut dyn Write) {
        self.prepared.push(agreed);
        if agreed {
            options.kuma_updates_url = Some("https://status.example.com/api/push/FAKE".to_owned());
        }
    }

    fn plan(&mut self, _: &UpReport, text: String) -> Result<Shown, String> {
        Ok(Shown {
            text: format!("{text}    the embedder's own step\n"),
            changes: self.changes,
            stop: self.stop.clone(),
        })
    }

    fn applied(&mut self, _: &UpReport, out: &mut dyn Write) -> Result<bool, String> {
        self.applied += 1;
        let _ = writeln!(out, "the embedder's part is done");
        Ok(true)
    }
}

#[test]
fn devbox_up_is_the_shared_flow_with_nothing_added() {
    let system = dokploy();
    let person = Person::answering(&[]);
    let ask = |question: &str, secret: bool| person.ask(question, secret);
    let front = Front { system: &system, program: "devbox", ask: &ask };
    let flags = UpFlags { dry_run: true, ..UpFlags::default() };
    let mut out = Vec::new();
    // As `devbox up --dry-run --domain example.com` is given: no wake password yet.
    let options = UpOptions { wake_password: None, ..fresh() };
    let done = commands::up(&front, options, &flags, &mut NoExtras, &mut out).unwrap();
    assert_eq!(done, commands::Done { code: 0, changed: false });
    let cli = devbox(&system, &["up", "--dry-run", "--domain", "example.com"]).1;
    assert_eq!(String::from_utf8(out).unwrap(), cli);
    assert!(person.asked.borrow().is_empty(), "a dry run asks nothing");
}

#[test]
fn an_embedder_adds_to_the_plan_and_runs_its_part_after_devboxs() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let ask = |_: &str, _: bool| Some("y".to_owned());
    let front = Front { system: &system, program: "moi devbox", ask: &ask };

    // devbox has nothing to change; the embedder's one change is still asked about and applied.
    let mut embedder = Embedder { changes: 1, ..Embedder::default() };
    let mut out = Vec::new();
    let done =
        commands::up(&front, UpOptions::default(), &UpFlags::default(), &mut embedder, &mut out)
            .unwrap();
    let said = String::from_utf8(out).unwrap();
    assert!(said.contains("    the embedder's own step\n"), "{said}");
    assert!(said.ends_with("the embedder's part is done\n"), "{said}");
    assert_eq!((embedder.prepared, embedder.applied), (vec![false, true], 1));
    assert_eq!(done, commands::Done { code: 0, changed: true });
}

#[test]
fn an_embedders_reason_not_to_apply_is_shown_and_stops_up_before_anything_changes() {
    let system = dokploy();
    let before = system.files();
    let ask = |_: &str, _: bool| Some("y".to_owned());
    let front = Front { system: &system, program: "moi devbox", ask: &ask };
    let mut embedder =
        Embedder { stop: Some("no token for the DNS record".to_owned()), ..Embedder::default() };

    // A dry run shows the plan and is not stopped.
    let dry = UpFlags { dry_run: true, ..UpFlags::default() };
    assert!(commands::up(&front, fresh(), &dry, &mut embedder, &mut Vec::new()).is_ok());

    let failed = commands::up(&front, fresh(), &UpFlags::default(), &mut embedder, &mut Vec::new())
        .unwrap_err();
    assert_eq!(failed.message, "devbox up: no token for the DNS record\nNothing was changed.");
    assert_eq!(system.files(), before);
    assert_eq!(embedder.applied, 0);
}

#[test]
fn what_a_command_tells_the_owner_to_run_is_typed_as_the_program_is() {
    let system = dokploy();
    // No GitHub token: Enter; apply: y; the test push did not arrive: n; no Rex key: Enter.
    let person = Person::answering(&["", "y", "n", ""]);
    let ask = |question: &str, secret: bool| person.ask(question, secret);
    let front = Front { system: &system, program: "moi devbox", ask: &ask };
    let mut out = Vec::new();
    commands::up(&front, fresh(), &UpFlags::default(), &mut NoExtras, &mut out).unwrap();
    let said = String::from_utf8(out).unwrap();
    let asked = person.asked.borrow().join("\n");
    assert!(asked.contains("and then moi devbox up again."), "{asked}");
    assert!(said.contains("Then `moi devbox ntfy test` sends another."), "{said}");
    // The questions went to the embedder, never to a terminal of devbox's own.
    assert!(!system.ran().iter().any(|command| command.program == "sh"
        && command.args.iter().any(|arg| arg.contains("/dev/tty"))));
}
