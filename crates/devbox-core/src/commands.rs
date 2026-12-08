//! The host commands as a person runs them: `up`, `down`, `update`, `status`, `doctor`, `ntfy`,
//! `ssh` and `password`, with their questions, their live progress on the terminal ([`crate::ui`])
//! and the text they print. `devbox` runs them, and so does every program that embeds devbox
//! (`moi devbox …`): one copy of each flow, so both say and show the same.
//!
//! What differs between programs comes in through [`Front`] (the machine, how the command is
//! typed, and how a question is put) and, for `up`, [`UpExtras`]: an embedder's own steps around
//! devbox's plan (moi keeps the SSH host's DNS record and its "Devbox updates" monitor there).
//!
//! Spec: ARCHITECTURE.md § Setup (The commands, shared).

use std::fmt;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use crate::ask::{self, Answer, Question};
use crate::render;
use crate::setup::Settings;
use crate::setup::phone::NtfyOptions;
use crate::setup::ssh::SshOptions;
use crate::setup::update::{UpdateOptions, UpdateOutcome};
use crate::setup::{
    self, Confirm, DownOptions, PasswordKind, PasswordOptions, Paths, Plan, SecretString,
    StatusOptions, UpOptions, UpReport, Yes,
};
use crate::system::System;
use crate::ui::{self, Tone};

/// Who a command talks to: the machine, the way its commands are typed, and the person.
pub struct Front<'a> {
    /// The host the command runs on.
    pub system: &'a dyn System,
    /// The command as the owner types it, in what a command tells them to run: `devbox`, or
    /// `moi devbox`.
    pub program: &'a str,
    /// Puts a question to the owner (`secret`: without echo) and returns the answer; `None` when
    /// nobody is there to answer. It pauses the live region ([`ui::Ui::pause`]) while it asks.
    pub ask: &'a dyn Fn(&str, bool) -> Option<String>,
}

impl fmt::Debug for Front<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Front").field("program", &self.program).finish_non_exhaustive()
    }
}

impl Front<'_> {
    fn agreed(&self, question: &str) -> bool {
        matches!((self.ask)(question, false).unwrap_or_default().trim(), "y" | "Y" | "yes")
    }

    /// A secret from a file (its first line), or asked for twice when `may_ask`.
    fn secret(
        &self,
        file: Option<&PathBuf>,
        what: &str,
        may_ask: bool,
    ) -> Result<Option<SecretString>, String> {
        if let Some(file) = file {
            let text =
                self.system.read(file).map_err(|err| format!("{}: {err}", file.display()))?;
            let line = String::from_utf8_lossy(&text).lines().next().unwrap_or_default().to_owned();
            if line.is_empty() {
                return Err(format!("{} is empty", file.display()));
            }
            return Ok(Some(SecretString::new(line)));
        }
        if !may_ask {
            return Ok(None);
        }
        let first =
            (self.ask)(&format!("{what} (not shown as you type): "), true).ok_or_else(|| {
                format!("{what} is needed and there is no terminal to ask on: pass it in a file")
            })?;
        if first.is_empty() {
            return Err(format!("{what} must not be empty"));
        }
        if (self.ask)(&format!("{what}, again: "), true).as_deref() != Some(first.as_str()) {
            return Err("the two do not match".to_owned());
        }
        Ok(Some(SecretString::new(first)))
    }
}

/// Asks on the controlling terminal (`/dev/tty`) through `system`, without echo for a secret:
/// how `devbox` itself puts its questions. `None` without a terminal.
#[must_use]
pub fn ask_on_terminal(system: &dyn System, question: &str, secret: bool) -> Option<String> {
    let script = if secret {
        "printf '%s' \"$1\" >/dev/tty; stty -echo </dev/tty; IFS= read -r answer </dev/tty; stty echo </dev/tty; printf '\\n' >/dev/tty; printf '%s' \"$answer\""
    } else {
        "printf '%s' \"$1\" >/dev/tty; IFS= read -r answer </dev/tty; printf '%s' \"$answer\""
    };
    let command = crate::system::Command::new("sh", ["-c", script, "sh", question]);
    let output = ui::current().pause(|| system.run(&command)).ok()?;
    output.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// How a command ended, when it did not fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    /// The exit code: 0, or [`EXIT_UNHEALTHY`] for an unhealthy `doctor` or an `update` that went
    /// back to the release before.
    pub code: u8,
    /// Whether the command changed something on the host (an embedder's records follow it).
    pub changed: bool,
}

impl Done {
    const NOTHING: Self = Self { code: 0, changed: false };
    const CHANGED: Self = Self { code: 0, changed: true };
}

/// Exit code of a command that worked and found a problem: an unhealthy `doctor`, a rolled back
/// `update`.
pub const EXIT_UNHEALTHY: u8 = 1;

/// Why a command stopped: the whole message, as it is printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// The message, starting with the command (`devbox up stopped: …`).
    pub message: String,
    /// Steps were printed before it stopped: a blank line sets the message apart from them.
    pub after_steps: bool,
}

impl Failed {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), after_steps: false }
    }

    fn of(command: &str, why: impl fmt::Display) -> Self {
        Self::new(format!("devbox {command}: {why}"))
    }
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failed {}

/// A report for people, coloured on a terminal ([`ui::Ui::highlight`]); the same text otherwise.
#[must_use]
pub fn human(report: &impl render::Report) -> String {
    ui::current().highlight(&render::human(report))
}

/// A report as `--json` asked: JSON, or [`human`].
#[must_use]
pub fn shown(report: &impl render::Report, json: bool) -> String {
    if json { render::json(report) } else { human(report) }
}

/// What a step of `devbox up` does, in plain words, and about how long it takes. The times are
/// what a small server takes; the bar says "taking longer than usual" past them.
#[must_use]
pub fn step_story(title: &str) -> (&'static str, u64) {
    match title {
        "Preflight" => ("Checking that this host has what devbox needs", 3),
        "Release" => ("Downloading devbox's release and installing it on this host", 30),
        "Gateway user and keys" => ("Making the gateway's own user and its SSH keys", 3),
        "Secrets" => ("Storing the wake password and tokens, readable by root only", 2),
        "Incus instance" => (
            "Creating or adjusting the VM in Incus; a new VM downloads its Ubuntu image first, which takes a few minutes",
            90,
        ),
        "Provision the VM" => (
            "Installing tools, Docker, Rex, code-server, the agents and devbox inside the VM: the longest step, mostly downloads",
            420,
        ),
        "Dotfiles" => ("Cloning your dotfiles into the VM and running their installer", 60),
        "Host config" => ("Writing devbox's configuration on this host", 2),
        "Gateway" => {
            ("Installing and starting the gateway service, then checking that it answers", 15)
        }
        "Routing" => ("Pointing Traefik at the gateway for the editor's address", 3),
        "Firewall" => ("Opening the gateway's SSH port, and nothing else", 3),
        "From the internet" => ("Checking that the devbox can be reached from outside", 10),
        "Monitors" => ("Setting up the Uptime Kuma monitors", 5),
        "Verify" => ("Checking end to end that the editor and SSH answer", 20),
        _ => ("", 10),
    }
}

// ------------------------------------------------------------------------------------------ up

/// What `up` takes besides devbox's [`UpOptions`]: where secrets come from, and how far to go.
#[derive(Debug, Clone, Default)]
pub struct UpFlags {
    /// `--wake-password-file`.
    pub wake_password_file: Option<PathBuf>,
    /// `--ntfy-token-file`.
    pub ntfy_token_file: Option<PathBuf>,
    /// `--dry-run`: the plan, nothing changed.
    pub dry_run: bool,
    /// `--yes`: the plan is agreed to; nothing is asked (and no password is made up).
    pub yes: bool,
}

/// The plan as an embedder shows it ([`UpExtras::plan`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    /// The plan's text, plain (it is coloured afterwards).
    pub text: String,
    /// Changes of the embedder's own, besides devbox's.
    pub changes: usize,
    /// A reason not to apply: shown with the plan, and `up` stops before asking.
    pub stop: Option<String>,
}

/// An embedder's own work around `up`. Every method has a default that does nothing, which is
/// what `devbox up` uses ([`NoExtras`]).
pub trait UpExtras {
    /// Fills in options before the plan (`agreed` false) and once more after the owner agreed
    /// to it (`agreed` true), when something may be created for it.
    fn prepare(&mut self, options: &mut UpOptions, agreed: bool, out: &mut dyn Write) {
        let _ = (options, agreed, out);
    }

    /// The plan as it is shown, from devbox's text (`text`, plain): the embedder may change the
    /// text, add changes of its own, or give a reason not to apply.
    ///
    /// # Errors
    ///
    /// A message that stops `up` before anything is shown.
    fn plan(&mut self, planned: &UpReport, text: String) -> Result<Shown, String> {
        let _ = planned;
        Ok(Shown { text, ..Shown::default() })
    }

    /// After devbox's plan was applied: the embedder's own changes. Whether it changed something.
    ///
    /// # Errors
    ///
    /// Why the embedder's part failed; devbox's part stays applied.
    fn applied(&mut self, report: &UpReport, out: &mut dyn Write) -> Result<bool, String> {
        let _ = (report, out);
        Ok(false)
    }
}

/// [`UpExtras`] that adds nothing: `devbox up`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoExtras;

impl UpExtras for NoExtras {}

/// What is asked when there is no GitHub token, or (`shortcoming`) one that is not enough.
fn github_token_question(program: &str, shortcoming: Option<&str>) -> String {
    let (why, without) = match shortcoming {
        None => (
            "There is no GitHub token on this host, so the VM would not clone or sync your repositories,\nand agents could not open pull requests.".to_owned(),
            "go on without",
        ),
        Some(why) => (
            format!("The GitHub token on this host is not enough for agents to push and open pull requests:\n{why}."),
            "keep the one there is",
        ),
    };
    format!(
        "\
{why}
Make one at {}
with the scopes repo, workflow (to push changes to GitHub Actions) and read:org (which gh needs);
or run `gh auth login --scopes workflow` and then {program} up again.
It is kept in /etc/devbox/github-token (mode 0600).
GitHub token (not shown; Enter to {without}): ",
        crate::github::NEW_TOKEN
    )
}

/// The question about the GitHub token, when there is something to ask.
fn github_token_needed(system: &dyn System, program: &str) -> Option<String> {
    match crate::github::token(system) {
        None => Some(github_token_question(program, None)),
        Some(token) => crate::github::shortcoming(system, &token)
            .map(|why| github_token_question(program, Some(&why))),
    }
}

/// The answer to "apply this plan?" when it was given before `up` was called, and the steps
/// printed as they are applied: plain lines, or on a terminal one live task per step with what
/// it does and about how long it takes.
struct Applying<'a> {
    out: &'a mut dyn Write,
    /// The owner agreed that the instance that is not devbox's is set aside.
    set_aside: bool,
    started: bool,
    /// The number of the last step, for `[3/13]`.
    steps: usize,
    task: Option<ui::Task>,
}

impl Applying<'_> {
    /// Ends the step on the screen: done, or where `up` stopped.
    fn end(&mut self, failed: bool) {
        if let Some(task) = self.task.take() {
            task.end(!failed, "stopped here");
        }
    }
}

impl Confirm for Applying<'_> {
    fn confirm(&mut self, _: &Plan) -> bool {
        true
    }

    fn set_aside(&mut self, _: &str, _: &str) -> bool {
        self.set_aside
    }

    fn progress(&mut self, step: &str) {
        let ui = ui::current();
        if !self.started {
            let _ = writeln!(self.out);
            self.started = true;
        }
        if !ui.live() {
            let _ = writeln!(self.out, "{step}");
            let _ = self.out.flush();
            return;
        }
        // A step starts as " 3. Title"; anything else is a note from inside the step.
        let numbered = step
            .trim_start()
            .split_once(". ")
            .and_then(|(number, title)| Some((number.parse::<usize>().ok()?, title)));
        match numbered {
            Some((number, title)) => {
                self.end(false);
                let (explain, secs) = step_story(title);
                let task = ui
                    .task(title)
                    .step(number, self.steps.max(number))
                    .explain(explain)
                    .expect(Duration::from_secs(secs));
                self.task = Some(task);
            }
            None => match &self.task {
                Some(task) => task.note(Tone::Info, step.trim()),
                None => ui.note(Tone::Info, step.trim()),
            },
        }
    }
}

/// `up`: the plan, a question, and its application; on a first `up`, the phone's test push and
/// the Rex app's key.
///
/// # Errors
///
/// Why it stopped, as it is printed.
pub fn up(
    front: &Front<'_>,
    mut options: UpOptions,
    flags: &UpFlags,
    extras: &mut dyn UpExtras,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let system = front.system;
    options.dry_run = true;
    // A file given wins over what the options already hold.
    let wake = front
        .secret(flags.wake_password_file.as_ref(), "the wake password", false)
        .map_err(|why| Failed::of("up", why))?;
    options.wake_password = wake.or(options.wake_password);
    let token = front
        .secret(flags.ntfy_token_file.as_ref(), "the ntfy token", false)
        .map_err(|why| Failed::of("up", why))?;
    options.ntfy_token = token.or(options.ntfy_token);
    // What only the owner can say is asked for; `--yes` and a dry run ask nothing.
    if !flags.yes && !flags.dry_run {
        choose(front, &mut options);
    }
    extras.prepare(&mut options, false, out);
    let first = !system.exists(&options.paths.ntfy());
    // First the plan, which asks for nothing and changes nothing.
    let looking = ui::current().task("Looking at this host").explain(
        "Reading Incus, Traefik, the firewall and GitHub's releases to work out what to change; nothing is changed yet",
    );
    let planned = setup::up(system, &options, &mut Yes);
    looking.end(planned.is_ok(), "");
    let mut planned = planned.map_err(|error| Failed::new(error.to_string()))?;
    // Without a GitHub token the VM syncs no repositories, and with a weak one agents cannot open
    // every pull request: one is asked for, and the plan made again with it.
    if !flags.dry_run
        && !flags.yes
        && let Some(question) = github_token_needed(system, front.program)
        && let Some(token) = (front.ask)(&question, true)
            .map(|token| token.trim().to_owned())
            .filter(|token| !token.is_empty())
    {
        options.new_github_token = Some(SecretString::new(token));
        planned = setup::up(system, &options, &mut Yes)
            .map_err(|error| Failed::new(error.to_string()))?;
    }
    let shown = extras.plan(&planned, render::human(&planned)).map_err(Failed::new)?;
    let _ = write!(out, "{}", ui::current().highlight(&shown.text));
    if flags.dry_run {
        return Ok(Done::NOTHING);
    }
    if let Some(why) = shown.stop {
        return Err(Failed::of("up", format!("{why}\nNothing was changed.")));
    }
    // The one question about an instance that has devbox's name and is not devbox's. `--yes`
    // does not answer it: a running machine of the owner's is stopped.
    let mut set_aside = false;
    if let Some(kept) = &planned.plan.set_aside {
        let name = &planned.plan.desired.instance;
        let question = format!(
            "An instance named {name} exists, and devbox did not create it. Stop it, keep it as {kept} and create a new {name}? [y/N] "
        );
        set_aside = !flags.yes && front.agreed(&question);
        if !set_aside {
            return Err(Failed::of(
                "up",
                format!(
                    "the instance {name} is not devbox's, and stays as it is. Run {} up on a terminal and agree, or pass --instance <other name>.
Nothing was changed.",
                    front.program
                ),
            ));
        }
    }
    let needs_wake = planned.plan.needs_wake_password;
    let changes = planned.changes > 0 || needs_wake || shown.changes > 0;
    if changes && !flags.yes && !front.agreed("Apply? [y/N] ") {
        let _ = writeln!(out, "Nothing was changed.");
        return Ok(Done::NOTHING);
    }
    // `--yes` agrees to the plan; it never makes up a password.
    if needs_wake {
        let wake = front
            .secret(None, "The password that wakes the VM", !flags.yes)
            .map_err(|why| Failed::of("up", why))?;
        options.wake_password = options.wake_password.or(wake);
    }
    extras.prepare(&mut options, true, out);
    options.dry_run = false;
    let steps = planned.plan.steps.iter().map(|step| usize::from(step.number)).max().unwrap_or(0);
    let mut applying = Applying { out, set_aside, started: false, steps, task: None };
    let applied = setup::up(system, &options, &mut applying);
    applying.end(applied.as_ref().map_or(true, |report| report.unverified.is_some()));
    let started = applying.started;
    let report = match applied {
        Ok(report) => report,
        Err(error) if started => {
            return Err(Failed {
                message: format!("devbox up stopped: {error}"),
                after_steps: true,
            });
        }
        Err(error) => return Err(Failed::new(error.to_string())),
    };
    let _ = write!(out, "{}", ui::current().highlight(&render::outcome(&report)));
    // everything is in place even when the public path does not answer yet: the embedder's part
    // (a DNS record, a monitor) is done first, then the failure is reported
    let theirs = extras.applied(&report, out).map_err(|why| Failed::of("up", why))?;
    if let Some(why) = &report.unverified {
        return Err(Failed { message: format!("devbox up stopped: {why}"), after_steps: true });
    }
    if first && report.outcome == setup::Outcome::Applied {
        welcome(front, &options.paths, flags.yes, out);
    }
    Ok(Done { code: 0, changed: report.changes > 0 || theirs })
}

/// The settings only the owner can choose, asked for where no option gives them: on a host that
/// is not set up, each in turn; on one that is, shown in a line, and changed by naming one.
/// Without a terminal nothing is asked and `up` goes on with what it has.
fn choose(front: &Front<'_>, options: &mut UpOptions) {
    let now = setup::settings(front.system, &options.paths);
    let all = ["domain", "user", "dotfiles", "size"];
    let given = [
        options.domain.is_some(),
        options.user.is_some(),
        options.dotfiles.is_some(),
        options.cpu.is_some() || options.memory.is_some() || options.disk.is_some(),
    ];
    if !now.set_up {
        // A first run: every question in order, and `back` to the one before.
        let asked: Vec<usize> = (0..all.len()).filter(|index| !given[*index]).collect();
        let mut at = 0;
        while at < asked.len() {
            let step = Some((at + 1, asked.len()));
            match choose_one(front, options, &with_answers(&now, options), asked[at], step, at > 0)
            {
                Answer::Nobody => return,
                Answer::Back => at -= 1,
                _ => at += 1,
            }
        }
        return;
    }
    if given.iter().any(|given| *given) {
        return;
    }
    // A later run: one line of what is set, and the name of what to change.
    loop {
        let now = with_answers(&now, options);
        let text = format!(
            "\ndevbox on this server: domain {} · user {} · dotfiles {}\n  To change one, type its name (domain, user, dotfiles). Enter goes on.\n  > ",
            now.domain.as_deref().unwrap_or("not set"),
            now.user.as_deref().unwrap_or("not set"),
            now.dotfiles.as_deref().unwrap_or("none"),
        );
        let Some(which) = ask::choose(front.ask, &text, &all[..3]) else { return };
        if choose_one(front, options, &now, which, None, false) == Answer::Nobody {
            return;
        }
    }
}

/// What is set, with what was answered so far in its place.
fn with_answers(now: &Settings, options: &UpOptions) -> Settings {
    Settings {
        domain: options.domain.clone().or(now.domain.clone()),
        user: options.user.clone().or(now.user.clone()),
        dotfiles: options.dotfiles.clone().or(now.dotfiles.clone()),
        size: (
            options.cpu.map_or(now.size.0, u64::from),
            options.memory.clone().unwrap_or(now.size.1.clone()),
            options.disk.clone().unwrap_or(now.size.2.clone()),
        ),
        ..now.clone()
    }
}

/// One of the settings: asked, tried, and put into `options` when it was given.
fn choose_one(
    front: &Front<'_>,
    options: &mut UpOptions,
    now: &Settings,
    which: usize,
    step: Option<(usize, usize)>,
    back: bool,
) -> Answer {
    let size = format!("{} {} {}", now.size.0, now.size.1, now.size.2);
    let question = match which {
        0 => Question {
            title: "Domain",
            about: "A domain of yours. The editor will be at code.<domain> and SSH at devbox.<domain>:\nboth names need a DNS record that points at this server.",
            current: now.domain.as_deref(),
            ..Question::default()
        },
        1 => Question {
            title: "User in the VM",
            about: "The Linux user your repositories and agent sessions live under in the VM.\nIt is created there; it does not have to exist on this server.",
            current: now.user.as_deref(),
            ..Question::default()
        },
        2 => Question {
            title: "Dotfiles",
            about: "The git URL of your dotfiles repository (https://github.com/you/dotfiles), which brings\nyour shell, editor and agent setup into the VM. A private one is cloned with the token for GitHub that a later question asks for.",
            current: now.dotfiles.as_deref(),
            skipped: Some("the VM gets a plain shell, and you can give them on a later run"),
            ..Question::default()
        },
        _ => Question {
            title: "Size of the VM",
            about: "vCPUs, memory and disk of the new VM, as three words: 4 8GiB 100GiB.\nMemory is only used while the VM is awake; the disk grows as it fills.",
            current: Some(&size),
            ..Question::default()
        },
    };
    let question = Question { step, back, ..question };
    let system = front.system;
    let answer = question.ask(front.ask, &mut |value| match which {
        0 => domain_name(value),
        1 => user_name(value),
        2 => dotfiles_url(system, value),
        _ => vm_size(value).map(|_| value.to_owned()),
    });
    if let Answer::Given(value) = &answer {
        match which {
            0 => options.domain = Some(value.clone()),
            1 => options.user = Some(value.clone()),
            2 => options.dotfiles = Some(value.clone()),
            _ => {
                if let Ok((cpu, memory, disk)) = vm_size(value) {
                    (options.cpu, options.memory, options.disk) =
                        (Some(cpu), Some(memory), Some(disk));
                }
            }
        }
    }
    answer
}

/// A domain as it is typed, lower case; or what is wrong with it.
fn domain_name(value: &str) -> Result<String, String> {
    let name = value.trim_end_matches('.').to_ascii_lowercase();
    let label = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    if name.contains('.') && name.split('.').all(label) {
        Ok(name)
    } else {
        Err(format!(
            "\"{value}\" is not a domain name. It looks like example.com, without https:// and without a path."
        ))
    }
}

/// A Linux user name; or what is wrong with it.
fn user_name(value: &str) -> Result<String, String> {
    let mut chars = value.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    if first
        && value.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        Ok(value.to_owned())
    } else {
        Err(format!(
            "\"{value}\" cannot be a Linux user name: lower-case letters, digits, - and _, starting with a letter."
        ))
    }
}

/// A git URL that answers, where this host has git to ask with; or what is wrong with it.
fn dotfiles_url(system: &dyn System, value: &str) -> Result<String, String> {
    let known = ["https://", "ssh://", "git@", "git://"];
    if !known.iter().any(|start| value.starts_with(start)) {
        return Err(format!(
            "\"{value}\" is not a git URL. It starts with https:// or git@, like https://github.com/you/dotfiles."
        ));
    }
    let mut command = crate::system::Command::new("git", ["ls-remote", "--heads", value]);
    command.timeout = Some(std::time::Duration::from_secs(20));
    command.env.push(("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned()));
    match system.run(&command) {
        // A private repository answers only with the token the VM gets: not a reason to refuse it.
        Ok(output)
            if !output.success()
                && String::from_utf8_lossy(&output.stderr).contains("not found") =>
        {
            Err(format!(
                "no repository answers at {value}. If it is private, that is fine: type it again to keep it."
            ))
        }
        _ => Ok(value.to_owned()),
    }
}

/// `4 8GiB 100GiB` as vCPUs, memory and disk; or what is wrong with it.
fn vm_size(value: &str) -> Result<(u32, String, String), String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let size =
        |word: &str| crate::setup::files::gib(word).filter(|gib| *gib > 0).map(|_| word.to_owned());
    match words.as_slice() {
        [cpu, memory, disk] => {
            match (cpu.parse::<u32>().ok().filter(|cpu| *cpu > 0), size(memory), size(disk)) {
                (Some(cpu), Some(memory), Some(disk)) => Ok((cpu, memory, disk)),
                (None, _, _) => Err(format!("\"{cpu}\" is not a number of vCPUs.")),
                _ => Err("memory and disk are sizes in whole GiB or MiB, like 8GiB.".to_owned()),
            }
        }
        _ => Err("three words are needed: vCPUs, memory and disk, like 4 8GiB 100GiB.".to_owned()),
    }
}

/// The end of a first `up`: the phone subscribes to the pushes, a test push checks it, and the
/// Rex app's key is let in.
fn welcome(front: &Front<'_>, paths: &Paths, yes: bool, out: &mut dyn Write) {
    let program = front.program;
    let options = NtfyOptions { paths: paths.clone() };
    let sending = ui::current().task("Sending a test push to your phone");
    let sent = setup::phone::test(front.system, &options);
    drop(sending);
    match sent {
        Ok(report) => {
            let _ = write!(out, "\n{}", human(&report));
        }
        Err(error) => {
            let _ = writeln!(out, "\nThe test push was not sent: {error}");
            return;
        }
    }
    if yes {
        return;
    }
    let got = (front.ask)("Did your phone get the test push? [Y/n] ", false);
    if got.as_deref().is_some_and(|answer| matches!(answer.trim(), "n" | "N" | "no")) {
        let _ = writeln!(
            out,
            "Check that the ntfy app is subscribed to the address above (on that server), and that notifications are allowed for it in the phone's settings. Then `{program} ntfy test` sends another."
        );
    }
    let key = (front.ask)(
        "\nThe Rex app's public key, to let it in (in Rex: the host's settings, Copy Public Key), or Enter to skip: ",
        false,
    );
    if let Some(key) = key.map(|key| key.trim().to_owned()).filter(|key| !key.is_empty()) {
        let ssh = SshOptions { paths: paths.clone() };
        let said = match setup::ssh::add_key(front.system, &ssh, &key, Some("rex")) {
            Ok(change) => human(&change),
            Err(error) => format!("{error}\nLet it in later with `{program} ssh keys add`.\n"),
        };
        let _ = write!(out, "{said}");
    }
}

// -------------------------------------------------------------------------- down and update

/// `down`: what `up` made on the host is removed (after a question, unless `yes` or a dry run).
/// With `destroy` the VM is deleted too, once its name was typed: `yes` does not answer that.
///
/// # Errors
///
/// Why it stopped, as it is printed.
pub fn down(
    front: &Front<'_>,
    options: &DownOptions,
    yes: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let question = "Remove what `devbox up` made on this host (the gateway, routing, the firewall rule, config)? [y/N] ";
    if !yes && !options.dry_run && !front.agreed(question) {
        let _ = writeln!(out, "Nothing was changed.");
        return Ok(Done::NOTHING);
    }
    let mut options = options.clone();
    if options.destroy
        && !options.dry_run
        && let Some(name) = setup::instance_name(front.system, &options.paths)
    {
        let question = format!(
            "--destroy deletes the VM {name} with everything on it. Type its name to delete it: "
        );
        if (front.ask)(&question, false).is_none_or(|typed| typed.trim() != name) {
            let _ = writeln!(out, "The name was not typed: the VM {name} is kept.");
            options.destroy = false;
        }
    }
    let options = &options;
    let task = ui::current()
        .task(if options.dry_run { "Working out what to remove" } else { "Removing what devbox up made" })
        .explain("The gateway and its units, the route, the firewall rule and devbox's config are removed")
        .expect(Duration::from_secs(if options.destroy { 30 } else { 10 }));
    let undone = setup::down(front.system, options);
    task.end(undone.is_ok(), "stopped");
    let report = undone.map_err(|error| Failed::new(format!("devbox down stopped: {error}")))?;
    let _ = write!(out, "{}", human(&report));
    Ok(Done { code: 0, changed: !options.dry_run })
}

/// `update`: the newest release (or `options.release`), checked, installed and set up by its own
/// `up`, the one before put back if that fails. Without `yes`, what would change is shown and
/// asked about first.
///
/// # Errors
///
/// Why it stopped, as it is printed.
pub fn update(
    front: &Front<'_>,
    options: &UpdateOptions,
    (yes, json): (bool, bool),
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let system = front.system;
    if !yes && !options.dry_run {
        let plan = UpdateOptions { dry_run: true, ..options.clone() };
        let checking = ui::current()
            .task("Checking for a new release")
            .explain("Asking GitHub for devbox's releases");
        let checked = setup::update::update(system, &plan);
        drop(checking);
        let report = checked.map_err(|error| Failed::of("update", error))?;
        if report.outcome == UpdateOutcome::UpToDate {
            let _ = write!(out, "{}", shown(&report, json));
            return Ok(Done::NOTHING);
        }
        let _ = write!(
            out,
            "{}",
            human(&report)
                .replace("Nothing was changed: run it without --dry-run to update.\n", "")
        );
        if !front.agreed("Update devbox? [y/N] ") {
            let _ = writeln!(out, "Nothing was changed.");
            return Ok(Done::NOTHING);
        }
    }
    let task = ui::current()
        .task(if options.dry_run { "Checking for a new release" } else { "Updating devbox" })
        .explain("Download, check, install, restart the gateway and set up again; any failure goes back to the release before")
        .expect(Duration::from_secs(if options.dry_run { 3 } else { 60 }));
    let updated = setup::update::update(system, options);
    match &updated {
        Ok(report) if report.ok() => task.done(None),
        Ok(_) => task.fail("went back to the release before"),
        Err(_) => task.fail("stopped"),
    }
    let report = updated.map_err(|error| Failed::of("update", error))?;
    let _ = write!(out, "{}", shown(&report, json));
    let changed = matches!(report.outcome, UpdateOutcome::Updated | UpdateOutcome::RolledBack);
    Ok(Done { code: if report.ok() { 0 } else { EXIT_UNHEALTHY }, changed })
}

// ------------------------------------------------------------------- looking and letting in

fn paths(front: &Front<'_>) -> Paths {
    Paths::from_env(front.system)
}

/// `status`: how devbox stands on this host.
///
/// # Errors
///
/// Why it could not be told, as it is printed.
pub fn status(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    let options = StatusOptions { paths: paths(front) };
    let report = setup::status(front.system, &options).map_err(|e| Failed::of("status", e))?;
    let _ = write!(out, "{}", shown(&report, json));
    Ok(Done::NOTHING)
}

/// `doctor`: every check, with what to do about a failed one ([`EXIT_UNHEALTHY`] then).
///
/// # Errors
///
/// None today; the signature matches the other commands.
pub fn doctor(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    let report = setup::doctor(front.system, &StatusOptions { paths: paths(front) });
    let _ = write!(out, "{}", shown(&report, json));
    Ok(Done { code: if report.ok() { 0 } else { EXIT_UNHEALTHY }, changed: false })
}

/// What `ntfy` is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ntfy {
    /// How to subscribe.
    Show,
    /// A test push.
    Test,
    /// A new topic.
    Rotate,
}

/// `ntfy show|test|rotate`: where pushes to the owner's phone go.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn ntfy(
    front: &Front<'_>,
    what: Ntfy,
    json: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let options = NtfyOptions { paths: paths(front) };
    let report = match what {
        Ntfy::Show => setup::phone::show(front.system, &options),
        Ntfy::Test => {
            let _sending = ui::current().task("Sending a test push");
            setup::phone::test(front.system, &options)
        }
        Ntfy::Rotate => setup::phone::rotate(front.system, &options),
    }
    .map_err(|e| Failed::of("ntfy", e))?;
    let _ = write!(out, "{}", shown(&report, json));
    Ok(Done { code: 0, changed: what == Ntfy::Rotate })
}

/// What `ssh keys` is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys<'a> {
    /// The keys let in.
    List,
    /// A public key line, a file that holds one, or `-` for standard input; and the computer's
    /// name.
    Add {
        /// The key, its file, or `-`.
        key: &'a str,
        /// The name it is let in under.
        name: Option<&'a str>,
    },
    /// A name or a fingerprint.
    Remove(&'a str),
    /// The phone, by a one-time link: the name its key gets.
    Pair(&'a str),
}

/// `ssh keys [add|remove|pair]`: the computers that may log in to the VM through the gateway's
/// SSH server. `pair` shows the link at once, then waits for the phone.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn ssh_keys(
    front: &Front<'_>,
    keys: Keys<'_>,
    json: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    use setup::ssh;
    let options = SshOptions { paths: paths(front) };
    let system = front.system;
    let failed = |error: setup::SetupError| Failed::of("ssh", error);
    let (text, changed) = match keys {
        Keys::List => (shown(&ssh::keys(system, &options).map_err(failed)?, json), false),
        Keys::Add { key, name } => {
            (shown(&ssh::add_key(system, &options, key, name).map_err(failed)?, json), true)
        }
        Keys::Remove(which) => {
            (shown(&ssh::remove_key(system, &options, which).map_err(failed)?, json), true)
        }
        Keys::Pair(name) => {
            let link = ssh::pair(system, &options, name).map_err(failed)?;
            let _ = write!(out, "{}", shown(&link, json));
            let _ = out.flush();
            let waiting = ui::current()
                .task("Waiting for the phone")
                .explain("Scan the code or open the link on the phone; this ends by itself once Rex's key arrives");
            let paired = ssh::pair_wait(system, &options, &link);
            waiting.end(paired.is_ok(), "no key came");
            (shown(&paired.map_err(failed)?, json), true)
        }
    };
    let _ = write!(out, "{text}");
    Ok(Done { code: 0, changed })
}

/// `ssh connect`: the block to paste on a computer. It changes nothing here.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn ssh_connect(
    front: &Front<'_>,
    (name, port): (&str, u16),
    json: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let options = SshOptions { paths: paths(front) };
    let report = setup::ssh::connect(front.system, &options, Some(name), Some(port))
        .map_err(|e| Failed::of("ssh", e))?;
    let _ = write!(out, "{}", shown(&report, json));
    Ok(Done::NOTHING)
}

/// `ssh status`.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn ssh_status(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    let options = SshOptions { paths: paths(front) };
    let report = setup::ssh::status(front.system, &options).map_err(|e| Failed::of("ssh", e))?;
    let _ = write!(out, "{}", shown(&report, json));
    Ok(Done::NOTHING)
}

/// `password <kind>`: a new password, from a file or asked for twice.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn password(
    front: &Front<'_>,
    kind: PasswordKind,
    file: Option<&PathBuf>,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let what = match kind {
        PasswordKind::Wake => "The new password that wakes the VM",
    };
    let new = front
        .secret(file, what, true)
        .map_err(|why| Failed::of("password", why))?
        .unwrap_or_else(|| SecretString::new(""));
    let options = PasswordOptions { paths: paths(front), kind, new };
    let report = setup::password(front.system, &options).map_err(|e| Failed::of("password", e))?;
    let _ = write!(out, "{}", human(&report));
    Ok(Done::CHANGED)
}
