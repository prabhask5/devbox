//! The host commands as a person runs them (`devbox_core::commands`): `devbox` and every embedder
//! (`moi devbox`) run the same flow, and what differs comes in through `Front` and `UpExtras`.

use std::cell::RefCell;
use std::io::Write;
use std::process::ExitCode;
use std::rc::Rc;

use devbox_core::commands::{self, Front, NoExtras, Shown, UpExtras, UpFlags};
use devbox_core::fake::FakeSystem;
use devbox_core::setup::{self, DownOptions, SecretString, UpOptions, UpReport, Yes};
use devbox_core::system::Output;
use devbox_tests::hosts::{dokploy, stranger};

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

/// Someone who agrees to what is asked with [y/N] and takes what is proposed everywhere else.
#[allow(clippy::unnecessary_wraps)] // the shape `Front::ask` takes
fn agreeing(question: &str, _secret: bool) -> Option<String> {
    Some(if question.ends_with("[y/N] ") { "y" } else { "" }.to_owned())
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
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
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
    let ask = agreeing;
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };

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
    let ask = agreeing;
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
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
fn what_a_command_tells_the_user_to_run_is_typed_as_the_program_is() {
    let system = dokploy();
    // The user, the dotfiles and the size as proposed: Enter; no GitHub token: Enter; apply: y;
    // the test push did not arrive: n; no Rex key: Enter.
    let person = Person::answering(&["", "", "", "", "y", "n", ""]);
    let ask = |question: &str, secret: bool| person.ask(question, secret);
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let mut out = Vec::new();
    commands::up(&front, fresh(), &UpFlags::default(), &mut NoExtras, &mut out).unwrap();
    let said = String::from_utf8(out).unwrap();
    let asked = person.asked.borrow().join("\n");
    let flat = asked.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("and then `moi devbox up` again."), "{asked}");
    assert!(said.contains("Then `moi devbox ntfy test` sends another."), "{said}");
    // The questions went to the embedder, never to a terminal of devbox's own.
    assert!(!system.ran().iter().any(|command| command.program == "sh"
        && command.args.iter().any(|arg| arg.contains("/dev/tty"))));
}

/// The public path answers with Cloudflare Access's sign-in redirect, as a host behind Access does.
fn behind_access(system: &FakeSystem) {
    system.program("curl", |command| {
        let url = command.args.last()?;
        if url != "https://code.example.com/__devbox/health" {
            return None;
        }
        let asks_where = command.args.iter().any(|arg| arg == "%{redirect_url}");
        Some(Output {
            code: Some(0),
            stdout: if asks_where {
                b"https://team.cloudflareaccess.com/cdn-cgi/access/login/code.example.com".to_vec()
            } else {
                b"<html>sign in</html>".to_vec()
            },
            ..Output::default()
        })
    });
}

#[test]
fn a_public_path_that_does_not_answer_yet_still_lets_the_embedder_do_its_part() {
    let system = dokploy();
    behind_access(&system);
    let ask = agreeing;
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let mut embedder = Embedder::default();
    let mut out = Vec::new();
    let failed =
        commands::up(&front, fresh(), &UpFlags::default(), &mut embedder, &mut out).unwrap_err();
    let said = String::from_utf8(out).unwrap();
    // everything else is in place, and the record and monitor are made before the failure is said
    assert_eq!(embedder.applied, 1);
    assert!(
        said.contains("\nSet up, but the public path does not answer yet (below).\n"),
        "{said}"
    );
    assert!(said.ends_with("the embedder's part is done\n"), "{said}");
    assert!(failed.after_steps);
    assert!(
        failed.message.starts_with("devbox up stopped: https://code.example.com/__devbox/health is behind Cloudflare Access: its sign-in page answers, not the gateway.\nEverything is set up. In Cloudflare Zero Trust, add an Access application for code.example.com/__devbox/health with a Bypass policy"),
        "{}",
        failed.message
    );

    // `devbox doctor` says the same
    let (_, report, _) = devbox(&system, &["doctor"]);
    assert!(
        report.contains("https://code.example.com/__devbox/health is behind Cloudflare Access: its sign-in page answers"),
        "{report}"
    );
}

/// A terminal as its user sees it: what a command prints and what it asks, in order, with
/// each answer where it was typed. The answers come from a list.
#[derive(Clone, Default)]
struct Screen {
    shown: Rc<RefCell<Vec<u8>>>,
    answers: Rc<RefCell<Vec<&'static str>>>,
}

impl Write for Screen {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.shown.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Screen {
    fn answering(answers: &[&'static str]) -> Self {
        Self {
            shown: Rc::default(),
            answers: Rc::new(RefCell::new(answers.iter().rev().copied().collect())),
        }
    }

    /// Puts a question and types the next answer; a secret is not echoed.
    fn ask(&self, question: &str, secret: bool) -> Option<String> {
        let answer = self.answers.borrow_mut().pop()?;
        let typed = if secret { "" } else { answer };
        self.shown.borrow_mut().extend_from_slice(format!("{question}{typed}\n").as_bytes());
        Some(answer.to_owned())
    }

    /// What is on the screen, which is the golden file `name`; every answer was used.
    fn is(&self, name: &str) -> String {
        let actual = String::from_utf8(self.shown.borrow().clone()).unwrap();
        let path = format!("tests/fixtures/commands/{name}");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(devbox_tests::repo(&path), &actual).unwrap();
        }
        assert_eq!(actual, devbox_tests::read(&path), "{path}");
        assert!(self.answers.borrow().is_empty(), "not asked: {:?}", self.answers.borrow());
        actual
    }
}

fn up_on(system: &FakeSystem, screen: &Screen, options: UpOptions) -> commands::Done {
    let ask = |question: &str, secret: bool| screen.ask(question, secret);
    let front =
        Front { system, program: "devbox", terminal: &devbox_core::talk::Answers::new(&ask) };
    let mut out = screen.clone();
    commands::up(&front, options, &UpFlags::default(), &mut NoExtras, &mut out).unwrap()
}

/// ARCHITECTURE.md § Setup, questions: the first `up` at a terminal asks for each setting no
/// flag gave, one after the other and before the plan. An answer that does not work is asked
/// for again with the reason, and `back` returns to the question before.
#[test]
fn the_first_up_asks_for_every_setting_before_the_plan() {
    let system = dokploy();
    let before = system.files();
    let screen = Screen::answering(&[
        "nope",                        // the domain: not one
        "Example.com",                 // the domain
        "",                            // the user: the one who ran sudo
        "back",                        // at the dotfiles: the user again
        "root",                        // refused
        "dev",                         // the user
        "dotfiles",                    // not a URL
        "git@github.com:dev/dotfiles", // the dotfiles
        "2 4",                         // the size: no disk
        "2 4 40",                      // the size
        "",                            // no GitHub token
        "n",                           // the plan is not applied
    ]);
    let done = up_on(&system, &screen, UpOptions::default());
    assert_eq!(done, commands::Done { code: 0, changed: false });
    let said = screen.is("up-first-run.txt");
    // Every setting was asked before the plan, and the plan is made of the answers.
    let plan = said.split_once("\n 1. Preflight\n").unwrap().1;
    assert!(!plan.contains(" of 4 · "), "{plan}");
    for line in [
        "+ create devbox: images:ubuntu/26.04/cloud, 2 CPU, 4GiB memory, 40GiB disk,",
        "+ clone git@github.com:dev/dotfiles into ~/dotfiles",
        "+ write /etc/devbox/devbox.toml: code.example.com → devbox",
    ] {
        assert!(plan.contains(line), "{line}\n{plan}");
    }
    assert!(said.ends_with("Nothing was changed.\n"), "{said}");
    assert_eq!(system.files(), before);

    // A setting a flag gave is not asked for; the others keep their places.
    let screen = Screen::answering(&["", "", "", "", "n"]);
    up_on(&system, &screen, fresh());
    let said = String::from_utf8(screen.shown.borrow().clone()).unwrap();
    assert!(
        said.starts_with("\n1 of 3 · The user in the devbox\n") && !said.contains("The domain"),
        "{said}"
    );
}

/// On a host that is set up, `up` says what is set on one line and asks nothing about it: a flag
/// changes one. A question at every run, with nothing to change, would be noise.
#[test]
fn a_later_up_says_what_is_set_and_asks_only_for_what_is_missing() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let before = system.files();
    // Only the GitHub token, which is missing, is asked; there is nothing to apply.
    let screen = Screen::answering(&[""]);
    up_on(&system, &screen, UpOptions::default());
    let said = screen.is("up-later-run.txt");
    assert!(
        said.starts_with("Set: domain example.com · user dev · dotfiles none. `devbox up` with --domain, --user, --dotfiles changes one.\n"),
        "{said}"
    );
    assert_eq!(system.files(), before);

    // A flag changes one, and the plan shows it.
    let screen = Screen::answering(&["", "n"]);
    let options = UpOptions {
        dotfiles: Some("git@github.com:dev/dotfiles".to_owned()),
        ..UpOptions::default()
    };
    up_on(&system, &screen, options);
    let said = String::from_utf8(screen.shown.borrow().clone()).unwrap();
    assert!(said.contains("+ clone git@github.com:dev/dotfiles into ~/dotfiles"), "{said}");
    assert_eq!(system.files(), before);

    // --yes and --dry-run ask nothing at all.
    for flags in [
        UpFlags { yes: true, ..UpFlags::default() },
        UpFlags { dry_run: true, ..UpFlags::default() },
    ] {
        let person = Person::answering(&[]);
        let ask = |question: &str, secret: bool| person.ask(question, secret);
        let front = Front {
            system: &system,
            program: "devbox",
            terminal: &devbox_core::talk::Answers::new(&ask),
        };
        commands::up(&front, UpOptions::default(), &flags, &mut NoExtras, &mut Vec::new()).unwrap();
        assert!(person.asked.borrow().is_empty(), "{:?}", person.asked.borrow());
    }
}

/// An instance devbox did not make is asked about first, with what setting it aside means.
#[test]
fn an_instance_in_the_way_is_asked_about_before_anything_else() {
    let system = stranger();
    let screen = Screen::answering(&["y", "", "", "", "", "n"]);
    up_on(&system, &screen, fresh());
    let said = screen.is("up-set-aside.txt");
    assert!(
        said.starts_with(
            "\nAn instance named devbox is on this server, and devbox did not make it\n  Now:      "
        ),
        "{said}"
    );
    assert!(
        said.contains(
            "    - set aside devbox, which devbox did not make: shut down and renamed devbox-old"
        ),
        "{said}"
    );
    assert!(system.incus(|incus| incus.requests.iter().all(|request| request.starts_with("GET "))));
}

/// `down` as its user sees it: the list, the question about the VM (asked again when what was
/// typed is not its name), then the last question.
#[test]
fn down_shows_its_list_and_asks_about_the_vm_by_name() {
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let screen = Screen::answering(&["devbx", "", "y"]);
    let ask = |question: &str, secret: bool| screen.ask(question, secret);
    let front = Front {
        system: &system,
        program: "devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let mut out = screen.clone();
    let done = commands::down(&front, &DownOptions::default(), false, &mut out).unwrap();
    assert_eq!(done, commands::Done { code: 0, changed: true });
    screen.is("down.txt");
    assert!(system.incus(|incus| incus.instances.contains_key("devbox")));

    // An embedder that asked for itself passes the answer, and is asked nothing more with `yes`.
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let nobody = |_: &str, _: bool| -> Option<String> { panic!("nothing is asked") };
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&nobody),
    };
    let options = DownOptions { delete_vm: true, ..DownOptions::default() };
    commands::down(&front, &options, true, &mut Vec::new()).unwrap();
    assert!(system.incus(|incus| incus.instances.is_empty()));
}

/// Under an embedder, every command a command prints or fails with is the one its user types,
/// wherever in the library the text was made: `moi devbox pair` never prints `devbox pair`, from
/// the key list or from an error of `setup`.
#[test]
fn an_embedders_user_is_told_the_commands_as_they_type_them_in_what_is_printed_and_in_errors() {
    let system = dokploy();
    system.put("/etc/devbox/devbox.toml", devbox_tests::read("tests/fixtures/setup/devbox.toml"));
    system.prints("getent", "devbox-gateway:x:997:\n");
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&agreeing),
    };

    let mut out = Vec::new();
    commands::ssh_keys(&front, commands::Keys::List, false, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("`moi devbox pair` lets a phone or a computer in"), "{out}");
    assert!(!out.contains("`devbox "), "{out}");

    let mut out = Vec::new();
    let failed = commands::ssh_keys(
        &front,
        commands::Keys::Remove { which: "atlas-phone", from: None },
        false,
        &mut out,
    )
    .unwrap_err()
    .to_string();
    assert!(failed.contains("`moi devbox ssh keys` lists them"), "{failed}");
}

/// devbox's host commands are listed once, for devbox and every embedder: `devbox --help` gives
/// each the help `commands::HOST_COMMANDS` has, so that `moi devbox --help` can say the same.
#[test]
fn the_host_commands_an_embedder_lists_are_devboxs_own() {
    let system = dokploy();
    let (_, help, _) = devbox(&system, &["--help"]);
    for command in commands::HOST_COMMANDS {
        let line = help
            .lines()
            .find(|line| line.split_whitespace().next() == Some(command.name))
            .unwrap_or_else(|| panic!("{} is not in:\n{help}", command.name));
        assert_eq!(line.trim_start()[command.name.len()..].trim(), command.about, "{help}");
        // And its flags, which an embedder's parity test reads from here.
        let (_, own, _) = devbox(&system, &[command.name, "--help"]);
        let flags: Vec<&str> = own
            .lines()
            .filter_map(|line| {
                let line = line.trim_start();
                let line = line
                    .split_once(", ")
                    .filter(|(short, _)| short.len() == 2)
                    .map_or(line, |(_, rest)| rest);
                line.strip_prefix("--")?;
                line.split([' ', '=', '[', '<']).next()
            })
            .filter(|flag| !["--help", "--version"].contains(flag))
            .collect();
        assert_eq!(flags, command.flags, "{}: {own}", command.name);
    }
}

/// What devbox keeps on the host before it removes or replaces something (the release before the
/// one in use) is listed with its size, its date and the undo that needs it, and `archive clean`
/// removes it for good once `delete` is typed: a dry run removes nothing, `--older-than` only
/// what is older, every removal is a change whose undo says what stops working. Never an instance
/// it did not make, and no snapshot of the VM: devbox takes none.
#[test]
fn the_hosts_archive_is_listed_and_emptied_once_delete_is_typed() {
    use devbox_core::system::System as _;
    let system = dokploy();
    setup::up(&system, &fresh(), &mut Yes).unwrap();
    let releases = "/usr/local/lib/devbox/releases";
    system.put(&format!("{releases}/v1.1.0/devbox"), "FAKE");
    system.put(&format!("{releases}/v1.2.0/devbox"), "FAKE");
    let _ = system.remove_file(std::path::Path::new("/usr/local/lib/devbox/current"));
    system
        .symlink(
            std::path::Path::new("releases/v1.2.0"),
            std::path::Path::new("/usr/local/lib/devbox/current"),
        )
        .unwrap();
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        vm.snapshots.insert(
            "before-upgrade".to_owned(),
            ("2026-09-01T10:00:00Z".to_owned(), 3 * 1024 * 1024 * 1024),
        );
    });
    system.program("du", |c: &devbox_core::system::Command| {
        c.args.first().is_some_and(|a| a == "-sb").then(|| Output {
            code: Some(0),
            stdout: b"52428800	.
"
            .to_vec(),
            ..Output::default()
        })
    });
    system.program("stat", |_: &devbox_core::system::Command| {
        Some(Output { code: Some(0), stdout: b"1789000000\n".to_vec(), ..Output::default() })
    });
    system.prints("rm", "");

    let (code, out, err) = devbox(&system, &["archive"]);
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    for said in [
        "The archive holds 50 MiB in 1 thing:",
        "/usr/local/lib/devbox/releases/v1.1.0 (50 MiB, ",
        "needed by `devbox update --release v1.1.0` going back at once: without it, it downloads v1.1.0 again",
    ] {
        assert!(out.contains(said), "{said:?} is not in:\n{out}");
    }
    // The server's archive is not the VM's, which this command never looks at: it says so
    // wherever it answers, so that "nothing to remove" is not read as the VM's too.
    let not_the_vms = "This is the server's archive. The devbox's own (work a sync put aside) is not looked at here: in the devbox, `devbox archive` lists it.\n";
    assert!(out.ends_with(not_the_vms), "{out}");
    assert!(!out.contains("v1.2.0"), "the release in use is not archived: {out}");
    assert!(!out.contains("before-upgrade"), "no snapshot is in the archive: {out}");
    let (_, status, _) = devbox(&system, &["status"]);
    assert!(
        status.contains("  Archive     50 MiB in 1 thing (`devbox archive` lists it, `devbox archive clean` empties it)"),
        "{status}"
    );

    // A dry run, and one of what is older than a year: nothing goes.
    let (_, out, _) = devbox(&system, &["archive", "clean", "--dry-run"]);
    assert!(out.starts_with("Would remove from the archive, 50 MiB:\n"), "{out}");
    assert!(out.ends_with(&format!("Nothing removed: a dry run.\n{not_the_vms}")), "{out}");
    let (_, out, _) = devbox(&system, &["archive", "clean", "--older-than", "52w"]);
    assert_eq!(
        out,
        format!(
            "Nothing in the archive kept more than 52 weeks ago: nothing to remove.\n{not_the_vms}"
        )
    );
    let (code, _, err) = devbox(&system, &["archive", "clean", "--older-than", "soon"]);
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(
        err.contains("soon is not an age: a number of hours, days or weeks, as 12h, 30d or 2w"),
        "{err}"
    );
    let removed = |system: &FakeSystem| system.ran().iter().filter(|c| c.program == "rm").count();
    assert_eq!(removed(&system), 0);
    assert_eq!(system.incus(|incus| incus.instances["devbox"].snapshots.len()), 1);

    // Through moi: a word that is not delete is said and asked again; delete removes each.
    let person = Person::answering(&["remove", "delete"]);
    let ask = |question: &str, secret: bool| person.ask(question, secret);
    let terminal = devbox_core::talk::Answers::new(&ask);
    let front = Front { system: &system, program: "moi devbox", terminal: &terminal };
    let mut out = Vec::new();
    let asked = devbox_core::archive::Clean { older_than: None, dry_run: false };
    let done = commands::archive(&front, commands::Archive::Clean(asked), false, &mut out).unwrap();
    assert!(done.changed);
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("you typed remove, not delete: nothing is removed yet"), "{out}");
    assert!(out.contains("`moi devbox update --release v1.1.0`"), "{out}");
    assert!(out.ends_with("✓ removed 1 of 1 from the archive, freeing 50 MiB\n"), "{out}");
    assert!(person.asked.borrow()[0].contains("Type delete to remove them"));
    assert_eq!(removed(&system), 1);
    let left: Vec<String> =
        system.incus(|incus| incus.instances["devbox"].snapshots.keys().cloned().collect());
    assert_eq!(left, ["before-upgrade"], "archive clean deletes no snapshot");
    let changes = devbox_core::talk::Terminal::changes(&terminal).since(0);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(changes.iter().all(|change| {
        change
            .undo
            .as_deref()
            .is_some_and(|undo| undo.starts_with("none: removed for good; this no longer works: "))
    }));
}
