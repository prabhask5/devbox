//! The host commands as a person runs them: `up`, `down`, `passcode`, `update`, `status`, `doctor`
//! and `ssh`, with their questions, their live progress on the terminal ([`crate::ui`])
//! and the text they print. `devbox` runs them, and so does every program that embeds devbox
//! (`moi devbox …`): one copy of each flow, so both say and show the same.
//!
//! What differs between programs comes in through [`Front`] (the machine, how the command is
//! typed, and how a question is put) and, for `up`, [`UpExtras`]: an embedder's own steps around
//! devbox's plan (moi keeps the SSH host's DNS record and its "Devbox updates" monitor there).
//!
//! Spec: ARCHITECTURE.md § Setup (The commands, shared).

use std::fmt;
use std::fmt::Write as _;
use std::io::Write;
use std::time::Duration;

use crate::setup::passcode::{self, LinkState};
use crate::setup::ssh::SshOptions;
use crate::setup::update::{UpdateOptions, UpdateOutcome};
use crate::setup::{
    self, Confirm, DownOptions, Paths, Plan, SecretString, StatusOptions, UpOptions, UpReport, Yes,
};
use crate::system::System;
use crate::ui::{self, Tone};
use crate::{ask, render, talk};

/// Who a command talks to: the machine, the way its commands are typed, and the person.
pub struct Front<'a> {
    /// The host the command runs on.
    pub system: &'a dyn System,
    /// The command as the user types it, in what a command tells them to run: `devbox`, or
    /// `moi devbox`.
    pub program: &'a str,
    /// Whoever answers the questions ([`talk::Question`]) and keeps the changes ([`talk::Change`])
    /// of the command: devbox's own terminal, which pauses the live region ([`ui::Ui::pause`])
    /// while it asks, or the embedder's (moi's host).
    pub terminal: &'a dyn talk::Terminal,
}

impl fmt::Debug for Front<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Front").field("program", &self.program).finish_non_exhaustive()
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

impl Failed {
    /// The message with each command in backquotes as the user types it ([`render::retyped`]).
    #[must_use]
    pub fn retyped(self, program: &str) -> Self {
        Self { message: render::retyped(&self.message, program), ..self }
    }
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failed {}

/// Runs a command with what it writes and what it fails with as the user types it: under an
/// embedder, `` `devbox passcode` `` is `` `moi devbox passcode` ``, wherever deep in the library the text
/// was made (an error of `setup`, a banner, a step). Line by line, so a live command shows what it
/// says as it says it.
fn typed<T>(
    front: &Front<'_>,
    out: &mut dyn Write,
    command: impl FnOnce(&mut dyn Write) -> Result<T, Failed>,
) -> Result<T, Failed> {
    if front.program == "devbox" {
        return command(out);
    }
    let mut typed = Typed { out, program: front.program, line: Vec::new() };
    let result = command(&mut typed);
    let _ = typed.flush();
    result.map_err(|failed| failed.retyped(front.program))
}

/// Text for a live line (a task's `say`, `fail`, `note`) that was made elsewhere: the live
/// region is not written through [`typed`]'s writer, so what it is given is retyped here
/// (under an embedder a refused sleep's live line would otherwise name `devbox status --why`).
#[must_use]
pub fn live(front: &Front<'_>, text: &str) -> String {
    render::retyped(text, front.program)
}

/// A writer that retypes each line it is given ([`typed`]).
struct Typed<'a> {
    out: &'a mut dyn Write,
    program: &'a str,
    line: Vec<u8>,
}

impl Typed<'_> {
    fn pass(&mut self, upto: usize) -> std::io::Result<()> {
        let line: Vec<u8> = self.line.drain(..upto).collect();
        let text = String::from_utf8_lossy(&line);
        self.out.write_all(render::retyped(&text, self.program).as_bytes())
    }
}

impl Write for Typed<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.line.extend_from_slice(bytes);
        if let Some(end) = self.line.iter().rposition(|byte| *byte == b'\n') {
            self.pass(end + 1)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.pass(self.line.len())?;
        self.out.flush()
    }
}

/// One of devbox's host commands, as an embedder lists it under its own name (`moi devbox …`):
/// the same help and the same live title as `devbox` gives it, from here alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostCommand {
    /// Its name: `up`, `ssh`.
    pub name: &'static str,
    /// Its help, one line.
    pub about: &'static str,
    /// What it shows while it runs, and why it takes a while ([`ui::Ui::command`]); `None` for a
    /// command that is quick or keeps the terminal for itself (it asks, or waits on a task of its own).
    pub activity: Option<(&'static str, Option<&'static str>)>,
    /// The flags its help lists, long names, in its help's order (`--help` and `--version` aside):
    /// what an embedder's parity test holds its own against.
    pub flags: &'static [&'static str],
}

/// The commands that run on the server, in the order devbox's help lists them there: all of them,
/// and nothing that only runs in the devbox ([`DEVBOX_COMMANDS`]). `devbox`'s own help and live
/// titles are these (`tests/rust/tests/suite/commands.rs` holds it, and that every command is on
/// one of the two lists or on both); an embedder lists and shows the same.
pub const HOST_COMMANDS: &[HostCommand] = &[
    HostCommand {
        name: "up",
        about: "Set up or rebuild everything on this server",
        activity: Some(("Setting up devbox", None)),
        flags: &[
            "--domain",
            "--dev-host",
            "--code-host",
            "--ssh-host",
            "--instance",
            "--cpu",
            "--memory",
            "--disk",
            "--now",
            "--image",
            "--user",
            "--dotfiles",
            "--idle",
            "--no-agents",
            "--routing",
            "--traefik-file",
            "--firewall",
            "--kuma-monitor",
            "--kuma-updates-url",
            "--traefik-network",
            "--github-token-from",
            "--ssh-keys",
            "--binaries",
            "--release",
            "--no-install",
            "--metrics-key",
            "--no-metrics",
            "--cleanup",
            "--ssh-port",
            "--http-port",
            "--dry-run",
            "--yes",
        ],
    },
    HostCommand {
        name: "down",
        about: "Remove what `devbox up` set up on this server; the devbox's VM stays unless you ask for it to go",
        activity: Some(("Taking devbox down", None)),
        flags: &["--dry-run", "--yes"],
    },
    HostCommand {
        name: "update",
        about: "Install the newest release of devbox, set it up, and go back if that fails",
        activity: Some(("Updating devbox", None)),
        flags: &["--release", "--dry-run", "--yes", "--json"],
    },
    HostCommand {
        name: "status",
        about: "Show the devbox, gateway, routing and health on one screen",
        activity: Some((
            "Asking the gateway and Incus how things are",
            Some("Reading the devbox's state, the gateway's health and the release"),
        )),
        flags: &["--json", "--why", "--all"],
    },
    HostCommand {
        name: "sleep",
        about: "Put the devbox to sleep now, its memory saved; it wakes from DevRex or a terminal",
        activity: None,
        flags: &["--yes", "--if-idle"],
    },
    HostCommand {
        name: "doctor",
        about: "Run every check and print the fix for each failure",
        activity: Some((
            "Checking everything devbox depends on",
            Some(
                "Incus, the devbox's VM, the gateway, routing, the firewall and the SSH port, one by one",
            ),
        )),
        flags: &["--json", "--fix"],
    },
    HostCommand {
        name: "passcode",
        about: "Give the link where you choose the passcode of DevRex, first or forgotten; once, for 10 minutes",
        activity: None,
        flags: &["--json"],
    },
    HostCommand {
        name: "ssh",
        about: "The computers that may `ssh devbox`, and how SSH stands",
        activity: None,
        flags: &[],
    },
    HostCommand {
        name: "archive",
        about: "What devbox kept before it removed or replaced something, and emptying it",
        activity: None,
        flags: &["--json"],
    },
    HostCommand {
        name: "log",
        about: "Show every change devbox made here, with what made it and why",
        activity: None,
        flags: &["--json"],
    },
];

/// The commands that run in the devbox, in the order its help lists them there. The ones on both
/// lists (`status`, `sleep`, `archive`, `log`) run in both places, each about where it runs.
pub const DEVBOX_COMMANDS: &[&str] = &[
    "status", "sleep", "archive", "log", "sync", "busy", "awake", "wake", "maintain", "clean",
    "undo", "artifact", "ask", "show", "schedule", "machine", "dotfiles", "context",
];

/// The host command of that name ([`HOST_COMMANDS`]).
#[must_use]
pub fn host_command(name: &str) -> Option<&'static HostCommand> {
    HOST_COMMANDS.iter().find(|command| command.name == name)
}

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
pub(crate) fn step_story(title: &str) -> (&'static str, u64) {
    match title {
        "Preflight" => ("Checking that this server has what devbox needs", 3),
        "Release" => ("Downloading devbox's release and installing it on this server", 30),
        "Gateway user and keys" => ("Making the gateway's own user and its SSH keys", 3),
        "Incus instance" => (
            "Creating or adjusting the devbox's VM in Incus; a new one downloads its Ubuntu image first, which takes a few minutes",
            90,
        ),
        "Provision the devbox" => (
            "Installing tools, Docker, Rex, code-server, the agents and devbox inside the devbox: the longest step, mostly downloads",
            420,
        ),
        "Dotfiles" => ("Cloning your dotfiles into the devbox and running their installer", 60),
        "Server config" => ("Writing devbox's configuration on this server", 2),
        "Gateway" => {
            ("Installing and starting the gateway service, then checking that it answers", 15)
        }
        "Routing" => ("Pointing Traefik at the gateway for DevRex's address and the editor's", 3),
        "Firewall" => ("Opening the gateway's SSH port, and nothing else", 3),
        "From the internet" => ("Checking that the devbox can be reached from outside", 10),
        "Devbox 1" => ("Taking away what devbox 1 left and nothing uses", 2),
        "Monitors" => ("Setting up the Uptime Kuma monitors", 5),
        "Verify" => ("Checking end to end that DevRex answers", 20),
        _ => ("", 10),
    }
}

// ------------------------------------------------------------------------------------------ up

/// What `up` takes besides devbox's [`UpOptions`]: how far to go.
#[derive(Debug, Clone, Default)]
pub struct UpFlags {
    /// `--dry-run`: the plan, nothing changed.
    pub dry_run: bool,
    /// `--yes`: the plan is agreed to; nothing is asked.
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
    /// Fills in options before the plan (`agreed` false) and once more after the user agreed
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
fn github_token_question(program: &str, shortcoming: Option<&str>) -> talk::Question {
    let (now, without) = match shortcoming {
        None => (
            "there is no GitHub token on this server, so the devbox would not clone or sync your repositories, and agents could not open pull requests.".to_owned(),
            "devbox goes on without one: the devbox clones and syncs nothing.",
        ),
        Some(why) => (
            format!("the GitHub token on this server is not enough for agents to push and open pull requests: {why}."),
            "the one there is stays.",
        ),
    };
    let steps = talk::Steps::new(
        "At GitHub: make a token for devbox",
        "devbox asks GitHub what the token may do before it keeps it.",
        format!("devbox says what it lacks; or run `gh auth login --scopes workflow` and then `{program} up` again."),
    )
    .at("Open this page, which fills in the scopes:", crate::github::NEW_TOKEN)
    .step("Keep the scopes repo, workflow (to push changes to GitHub Actions) and read:org (which gh needs), then click Generate token and copy it.");
    talk::Question::secret("A GitHub token for the devbox", "GitHub token:", without)
        .after_steps(steps)
        .now(now)
        .yes("it is kept in /etc/devbox/github-token (mode 0600), and the devbox clones and syncs your repositories with it.")
}

/// The question about the GitHub token, when there is something to ask.
fn github_token_needed(system: &dyn System, program: &str) -> Option<talk::Question> {
    match crate::github::token(system) {
        None => Some(github_token_question(program, None)),
        Some(token) => crate::github::shortcoming(system, &token)
            .map(|why| github_token_question(program, Some(&why))),
    }
}

/// A domain name as `devbox.toml` takes it.
fn check_domain(given: &str) -> Result<String, String> {
    let domain = given.to_ascii_lowercase();
    let minimal = format!("version = 1\ndomain = \"{domain}\"\n[vm]\naddress = \"10.0.0.10\"\n");
    match crate::config::host("devbox.toml", &minimal) {
        Ok(_) if domain.contains('.') => Ok(domain),
        _ => Err(format!("{given} is not a domain name, such as example.com")),
    }
}

/// A user name as Linux takes it.
fn check_user(given: &str) -> Result<String, String> {
    let first = given.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let rest =
        given.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-".contains(c));
    if given == "root" {
        Err("root cannot be the user: your repositories and agents need a user of their own"
            .to_owned())
    } else if first && rest && given.len() <= 32 {
        Ok(given.to_owned())
    } else {
        Err(format!(
            "{given} is not a user name: lower-case letters, digits, - and _, starting with a letter"
        ))
    }
}

/// A git URL that `git clone` in the VM can take.
fn check_dotfiles(given: &str) -> Result<String, String> {
    let plain = !given.chars().any(|c| c.is_whitespace() || "'\"\\".contains(c));
    let ssh = given.split_once('@').is_some_and(|(_, rest)| rest.contains(':'));
    if plain && (given.contains("://") || ssh) {
        Ok(given.to_owned())
    } else {
        Err(format!(
            "{given} is not a git URL, such as git@github.com:you/dotfiles or https://github.com/you/dotfiles"
        ))
    }
}

/// The size of a new VM, as `3 5GiB 60GiB`: vCPUs, memory, disk. A bare number is GiB.
fn check_size(given: &str) -> Result<String, String> {
    let wrong = || {
        format!(
            "{given} is not a size: give vCPUs, memory and disk, such as 3 5GiB 60GiB, or 3 5GiB auto"
        )
    };
    let parts: Vec<&str> = given.split([' ', ',']).filter(|part| !part.is_empty()).collect();
    let [cpu, memory, disk] = parts.as_slice() else { return Err(wrong()) };
    let cpu = cpu.parse::<u32>().ok().filter(|cpu| *cpu > 0).ok_or_else(wrong)?;
    let gib = |size: &str| {
        if size.bytes().all(|byte| byte.is_ascii_digit()) {
            format!("{size}GiB")
        } else {
            size.to_owned()
        }
    };
    let (memory, disk) = (gib(memory), gib(disk));
    if setup::files::state_size(&memory).is_none()
        || disk != "auto" && setup::files::gib(&disk).is_none()
    {
        return Err(wrong());
    }
    Ok(format!("{cpu} {memory} {disk}"))
}

/// The line a later `up` says in place of asking again: what is set, and the flags that change it.
fn say_set(program: &str, asked: &[ask::Question], out: &mut dyn Write) {
    let set: Vec<&ask::Question> = asked.iter().filter(|q| q.name != "size").collect();
    if set.is_empty() {
        return;
    }
    let values: Vec<String> =
        set.iter().map(|q| format!("{} {}", q.name, q.value.unwrap_or("none"))).collect();
    let flags: Vec<String> = set.iter().map(|q| format!("--{}", q.name)).collect();
    let _ = writeln!(
        out,
        "Set: {}. `{program} up` with {} changes one.",
        values.join(" · "),
        flags.join(", ")
    );
}

/// Asks whether an instance devbox did not make may be set aside; anything but yes stops `up`.
fn set_aside(front: &Front<'_>, name: &str, aside: &str, refusal: &str) -> Result<(), Failed> {
    let now_said = format!("{name} is someone else's: devbox does not change it without asking");
    let yes_said = format!(
        "it is shut down and renamed {aside}, and devbox creates its own {name}; nothing in it is deleted"
    );
    let undo_said = format!("`incus start {aside}` starts it again");
    let question = talk::Question::yes_no(
        format!("An instance named {name} is on this server, and devbox did not make it"),
        format!("Set {name} aside?"),
        "nothing changes, and up stops.",
    )
    .now(now_said + ".")
    .yes(yes_said + ".")
    .undo(undo_said + ".");
    if talk::ask_yes_no(front.terminal, &question, false) == Some(true) {
        Ok(())
    } else {
        Err(Failed::new(refusal.to_owned()))
    }
}

/// Asks whether a devbox that is there gets its new size now or at its next sleep.
fn resize_now(front: &Front<'_>, (from, to): &(String, String)) -> bool {
    // Its default is the one that ends nothing now.
    let question = talk::Question::yes_no(
        format!("Another size for the devbox: {to}"),
        "Restart it now for that?",
        "the devbox gets it at its next sleep, which then shuts it down instead of saving its memory.",
    )
    .now(format!("it has {from}. A new size needs a shutdown: memory that was saved cannot be restored into another size."))
    .yes("it is shut down once the plan is agreed to, gets the new size and starts again; its terminals and agents end.")
    .undo(format!("`{} up` with the size it had; a disk stays as large as it became.", front.program));
    talk::ask_yes_no(front.terminal, &question, false) == Some(true)
}

/// What `up` asks before it plans, at a terminal, where no flag says it: whether to set aside
/// an instance devbox did not make, then the domain, the user in the VM, the dotfiles and the
/// size of a new VM. On a first `up` one question after the other; later only what is missing (the
/// size, when the VM is), after one line that says what is set and the flag that changes each. The
/// answers go into `options`, so the plan shows them.
fn settle(front: &Front<'_>, options: &mut UpOptions, out: &mut dyn Write) -> Result<(), Failed> {
    // A host that is not ready is told so by the plan, with everything at once.
    let Ok(found) = setup::found(front.system, options) else { return Ok(()) };
    if let Some(stranger) = &found.stranger {
        set_aside(front, &stranger.name, &stranger.aside, &stranger.refusal())?;
        options.set_aside = true;
    }
    options.now |= found.resize.as_ref().is_some_and(|size| resize_now(front, size));
    let size = found.new_vm.as_ref().map(|(cpu, memory, disk)| format!("{cpu} {memory} {disk}"));
    let program = front.program;
    let dotfiles_off = format!(
        "the devbox gets no shell, editor or agent setup of yours. `{program} up --dotfiles` followed by your dotfiles repository's clone URL (GitHub's Code button shows it) adds it later."
    );
    let all = [
        (
            options.domain.is_none(),
            ask::Question {
                name: "domain",
                title: "The domain",
                what: "With the domain example.com, DevRex is at dev.example.com, the editor at code.example.com and SSH at devbox.example.com.",
                found: "a domain of yours whose DNS you can change, such as example.com.",
                value: found.domain.as_deref(),
                skipped: None,
                secret: false,
                check: &check_domain,
            },
        ),
        (
            options.user.is_none(),
            ask::Question {
                name: "user",
                title: "The user in the devbox",
                what: "Your repositories, your shell and your agents' sessions belong to this user.",
                found: "the name you log in with on this server is the usual choice; a new devbox gets the user made.",
                value: found.user.as_deref(),
                skipped: None,
                secret: false,
                check: &check_user,
            },
        ),
        (
            options.dotfiles.is_none(),
            ask::Question {
                name: "dotfiles",
                title: "Your dotfiles repository",
                what: "A git repository with your shell, editor and agent setup, cloned into the devbox and applied.",
                found: "its clone URL on GitHub, such as git@github.com:you/dotfiles.",
                value: found.dotfiles.as_deref(),
                skipped: Some(&dotfiles_off),
                secret: false,
                check: &check_dotfiles,
            },
        ),
        (
            size.is_some()
                && options.cpu.is_none()
                && options.memory.is_none()
                && options.disk.is_none(),
            ask::Question {
                name: "size",
                title: "The size of the devbox's VM",
                what: "vCPUs, memory and disk, in that order. The memory is taken from this server while the devbox is awake, and each sleep writes it to the disk; the disk is taken only as it fills. `auto` for the disk is one with which this server's is 85% full when the devbox's is.",
                found: "`nproc`, `free -h` and `df -h` show what this server has. A later `up` with --cpu, --memory or --disk changes it.",
                value: size.as_deref(),
                skipped: None,
                secret: false,
                check: &check_size,
            },
        ),
    ];
    let asked: Vec<ask::Question> =
        all.iter().filter(|(ask, _)| *ask).map(|(_, question)| *question).collect();
    let asked: Vec<ask::Question> = if found.first {
        asked
    } else {
        // What is set is said, not asked again: a flag changes it.
        say_set(program, &asked, out);
        asked.into_iter().filter(|question| question.name == "size").collect()
    };
    if asked.is_empty() {
        return Ok(());
    }
    let Some(answers) = ask::each(front.terminal, &asked) else { return Ok(()) };
    // On a later run only what was changed is passed on: naming the dotfiles applies them again.
    for (question, answer) in asked.iter().zip(answers) {
        let Some(answer) =
            answer.filter(|answer| found.first || Some(answer.as_str()) != question.value)
        else {
            continue;
        };
        match question.name {
            "domain" => options.domain = Some(answer),
            "user" => options.user = Some(answer),
            "dotfiles" => options.dotfiles = Some(answer),
            _ => {
                let mut parts = answer.split(' ').map(str::to_owned);
                options.cpu = parts.next().and_then(|cpu| cpu.parse().ok());
                options.memory = parts.next();
                options.disk = parts.next();
            }
        }
    }
    Ok(())
}

/// The answer to "apply this plan?" when it was given before `up` was called, and the steps
/// printed as they are applied: plain lines, or on a terminal one live task per step with what
/// it does and about how long it takes.
struct Applying<'a> {
    out: &'a mut dyn Write,
    started: bool,
    /// The number of the last step, for `[3/13]`.
    steps: usize,
    task: Option<ui::Task>,
    /// Where each change is told, shown and kept.
    terminal: &'a dyn talk::Terminal,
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

    fn changed(&mut self, change: talk::Change) {
        talk::changed(self.terminal, change);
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

/// What "Apply?" says is there now: how many changes are planned and what they are about.
fn planned_now(plan: &setup::Plan, total: usize) -> String {
    let names = plan.change_names();
    let listed = match names.len() {
        0 => String::new(),
        n if n <= 4 => format!(" ({})", names.join("; ")),
        n => format!(" ({}; and {} more)", names[..3].join("; "), n - 3),
    };
    match total {
        0 => "nothing is planned to change.".to_owned(),
        1 => format!("1 change is planned, listed above{listed}."),
        n => format!("{n} changes are planned, listed above{listed}."),
    }
}

/// "Undo:" of the question that asks to apply a plan: a first setup is undone as a whole, a
/// later run by each change's own way back.
fn planned_undo(plan: &setup::Plan, program: &str) -> String {
    let undos = plan.undos(program);
    if plan.first {
        format!("`{program} down` takes away what devbox added; nothing of yours goes")
    } else if undos.is_empty() {
        "none of these changes has a command that takes it back; each says why as it is made"
            .to_owned()
    } else {
        format!("each change says its own as it is made: {}", undos.join("; "))
    }
}

/// `up`: its questions, the plan, "Apply?", and the plan's application; at its end, while nobody
/// can sign in to DevRex, the link for its passcode. With `--yes`, `--dry-run` or nobody at a terminal,
/// nothing is asked.
///
/// # Errors
///
/// Why it stopped, as it is printed.
pub fn up(
    front: &Front<'_>,
    options: UpOptions,
    flags: &UpFlags,
    extras: &mut dyn UpExtras,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    typed(front, out, |out| up_here(front, options, flags, extras, out))
}

fn up_here(
    front: &Front<'_>,
    mut options: UpOptions,
    flags: &UpFlags,
    extras: &mut dyn UpExtras,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    if front.program != "devbox" {
        options.command = Some(front.program.to_owned());
    }
    let system = front.system;
    options.dry_run = true;
    extras.prepare(&mut options, false, out);
    // Everything is asked before the plan, so that the plan shows the answers.
    if !flags.dry_run && !flags.yes {
        settle(front, &mut options, out)?;
        // Without a GitHub token the VM syncs no repositories, and with a weak one agents cannot
        // open every pull request: one is asked for.
        if let Some(question) = github_token_needed(system, front.program)
            && let Some(token) =
                talk::ask_line(front.terminal, &question).filter(|token| !token.is_empty())
        {
            options.new_github_token = Some(SecretString::new(token));
        }
    }
    // Then the plan, which changes nothing.
    let looking = ui::current().task("Looking at this server").explain(
        "Reading Incus, Traefik, the firewall and GitHub's releases to work out what to change; nothing is changed yet",
    );
    let planned = setup::up(system, &options, &mut Yes);
    looking.end(planned.is_ok(), "");
    let planned = planned.map_err(|error| Failed::new(error.to_string()))?;
    // devbox's owner gets the router as numbered steps; an embedder gets the plan's lines, which
    // it reads (moi puts its own step in place of the router's line).
    let text = if front.program == "devbox" {
        render::up_steps(&planned)
    } else {
        render::human(&planned)
    };
    let shown = extras.plan(&planned, text).map_err(Failed::new)?;
    let _ = write!(out, "{}", ui::current().highlight(&shown.text));
    if flags.dry_run {
        return Ok(Done::NOTHING);
    }
    if let Some(why) = shown.stop {
        return Err(Failed::of("up", format!("{why}\nNothing was changed.")));
    }
    let changes = planned.changes > 0 || shown.changes > 0;
    let undo_said = planned_undo(&planned.plan, front.program);
    let apply = talk::Question::yes_no("The plan above", "Apply?", "nothing changes.")
        .now(planned_now(&planned.plan, planned.changes + shown.changes))
        .yes("each change in it is made, shown as it is done, and summed up at the end.")
        .undo(undo_said + ".");
    if changes && !flags.yes && talk::ask_yes_no(front.terminal, &apply, false) != Some(true) {
        let _ = writeln!(out, "Nothing was changed.");
        return Ok(Done::NOTHING);
    }
    extras.prepare(&mut options, true, out);
    options.dry_run = false;
    let steps = planned.plan.steps.iter().map(|step| usize::from(step.number)).max().unwrap_or(0);
    let mut applying =
        Applying { out, started: false, steps, task: None, terminal: front.terminal };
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
    let _ = write!(
        out,
        "{}",
        ui::current().highlight(&render::retyped(&render::outcome(&report), front.program))
    );
    // everything is in place even when the public path does not answer yet: the embedder's part
    // (a DNS record, a monitor) is done first, then the failure is reported
    let theirs = extras.applied(&report, out).map_err(|why| Failed::of("up", why))?;
    let freed = metrics_port(front, &options.paths, flags.yes, out);
    if let Some(why) = &report.unverified {
        return Err(Failed { message: format!("devbox up stopped: {why}"), after_steps: true });
    }
    // Asked only when something was set up: an `up` with nothing to do stays quick.
    if report.outcome == setup::Outcome::Applied
        && passcode::made(system, &options.paths) == Some(false)
    {
        first_passcode(front, flags.yes, out)?;
    }
    Ok(Done { code: 0, changed: report.changes > 0 || theirs || freed })
}

/// Something else on the metrics agent's port in the VM, which kept `up` from installing it:
/// at a terminal, the user is asked whether devbox stops it (and the timer that updates it) and
/// installs its agent; with `--yes` or nobody to answer, what would be asked is said, with the
/// command that asks it. True when something changed.
fn metrics_port(front: &Front<'_>, paths: &setup::Paths, yes: bool, out: &mut dyn Write) -> bool {
    let Some(taken) = setup::metrics_blocked(front.system, paths) else { return false };
    let mut question = setup::metrics_question(&taken);
    question.no = retyped_text(&question.no, front.program);
    let answer = if yes { None } else { talk::ask_yes_no(front.terminal, &question, false) };
    match answer {
        Some(true) => {
            let freeing = ui::current().task("Freeing the metrics agent's port in the devbox");
            let freed = setup::metrics_free(front.system, paths, &taken);
            freeing.end(freed.is_ok(), "failed");
            match freed {
                Ok(still) => {
                    for change in setup::metrics_freed(&taken) {
                        talk::changed(front.terminal, change);
                    }
                    if still.is_none() {
                        talk::changed(
                            front.terminal,
                            talk::Change::new(
                                talk::Place::Devbox,
                                format!(
                                    "metrics: Beszel's agent {} as devbox-metrics.service, on port {}",
                                    crate::metrics::VERSION,
                                    crate::metrics::PORT
                                ),
                                "its port is free now, and the server's config gives the hub's key",
                            )
                            .before("not installed: the port was taken")
                            .after("installed, running")
                            .undo(format!("`{} up --no-metrics`", front.program)),
                        );
                    }
                    let _ = match still {
                        None => writeln!(
                            out,
                            "  ✓ metrics: Beszel's agent {} runs in the devbox on port {}",
                            crate::metrics::VERSION,
                            crate::metrics::PORT
                        ),
                        Some(why) => writeln!(out, "  {why}"),
                    };
                    true
                }
                Err(why) => {
                    let _ = writeln!(out, "  ✗ metrics: {why}");
                    false
                }
            }
        }
        Some(false) => {
            let _ = writeln!(
                out,
                "metrics: not installed; the port stays as it is. `devbox doctor` says so, and `devbox doctor --fix` asks again."
            );
            false
        }
        None => {
            // Said, not asked: `--yes` never answers a question about another program's.
            let _ = writeln!(
                out,
                "metrics: not installed. With nobody to answer, nothing of it was changed; `devbox doctor --fix` at a terminal asks this:{}{}",
                question.body(talk::width()),
                question.prompt_line(talk::hint(false))
            );
            false
        }
    }
}

/// The end of an `up` on a server where nobody can sign in to DevRex yet: the link where
/// the passcode is chosen, waited for; with `--yes`, or nobody at a terminal, the command that gives it.
fn first_passcode(front: &Front<'_>, yes: bool, out: &mut dyn Write) -> Result<(), Failed> {
    if yes || !front.terminal.at_terminal() {
        let _ = writeln!(
            out,
            "\nNobody can sign in to DevRex yet: `devbox passcode` on this server gives the link where you choose your passcode."
        );
        return Ok(());
    }
    let _ = writeln!(out);
    if passcode_waited(front, out)? {
        let _ = writeln!(out, "Your devbox is ready.");
    }
    Ok(())
}

// ------------------------------------------------------------------------------------ passcode

/// `passcode`: a link where the passcode of DevRex is chosen, once, for 10 minutes: the first time,
/// and when it is forgotten. At a terminal it comes with a code for the phone's camera, and the
/// command ends once the passcode is chosen; anywhere else only the link is printed.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn passcode(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    typed(front, out, |out| {
        if json || !front.terminal.at_terminal() {
            let link = passcode::link(front.system, &paths(front))
                .map_err(|error| Failed::of("passcode", error))?;
            let _ = write!(out, "{}", shown(&link, json));
            return Ok(Done::CHANGED);
        }
        let made = passcode_waited(front, out)?;
        Ok(Done { code: if made { 0 } else { EXIT_UNHEALTHY }, changed: made })
    })
}

/// Its name before; an embedder may still use it.
pub use self::passcode as passkey;

/// How often the gateway is asked what became of the link, and for how long it may say that it
/// knows of none: it reads the file `passcode` writes every two seconds.
const ASK_EVERY: Duration = Duration::from_secs(2);
const TAKEN_WITHIN: u32 = 5;

/// Gives a link and waits until a passcode was chosen with it, or it holds no longer; which.
fn passcode_waited(front: &Front<'_>, out: &mut dyn Write) -> Result<bool, Failed> {
    let (system, paths) = (front.system, paths(front));
    let link = passcode::link(system, &paths).map_err(|error| Failed::of("passcode", error))?;
    let steps = talk::Steps::new(
        "On your phone or your computer: choose your passcode",
        "It opens DevRex and the editor from then on, on every device. Face ID or Touch ID can do it too: the page offers that next.",
        "the page says why; `devbox passcode` gives another link.",
    )
    .at(
        "Open this link, or point the phone's camera at the code below. It works once, for 10 minutes.",
        link.url.clone(),
    )
    .step("Choose six digits or more, then type them once more.");
    let _ =
        write!(out, "{}\n{}\n", steps.render(talk::width()).trim_start_matches('\n'), link.code());
    let _ = out.flush();
    let waiting = ui::current().task("Waiting for the passcode").explain(
        "This ends by itself once it is chosen; Ctrl-C ends it now, and the link still holds",
    );
    let mut unknown = 0;
    let made = loop {
        system.sleep(ASK_EVERY);
        match passcode::state(system, &paths, &link) {
            LinkState::Used => break true,
            LinkState::Open => waiting.say("the link is open on a device"),
            LinkState::New => {}
            // Not taken yet, or the gateway is not there to say.
            LinkState::Gone | LinkState::Unknown => unknown += 1,
        }
        if setup::now(system).saturating_mul(1000) >= link.until {
            break false;
        }
        if unknown > TAKEN_WITHIN {
            waiting.end(false, "the gateway does not know the link");
            return Err(Failed::of(
                "passcode",
                "the gateway does not take the link: `devbox doctor` says what is wrong with it.",
            ));
        }
    };
    waiting.end(made, "nobody used the link");
    if made {
        talk::changed(
            front.terminal,
            talk::Change::new(
                talk::Place::Server,
                "the passcode of DevRex",
                format!("you chose it with the link of `{} passcode`", front.program),
            )
            .before("none, or the one before")
            .after("chosen")
            .undo("none here: DevRex, Settings, Passcode changes it"),
        );
    } else {
        let _ = writeln!(out, "Nobody used the link. `devbox passcode` gives another.");
    }
    Ok(made)
}

// -------------------------------------------------------------------------- down and update

/// `down`: what `up` made on the host is removed. On a terminal the list is shown first, then
/// the user is asked whether the VM goes too (by typing its name) and whether to go on. With
/// `yes` nothing is asked and the VM is kept, unless `options.delete_vm` says otherwise; a dry
/// run shows the list and asks nothing.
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
    typed(front, out, |out| down_here(front, options, yes, out))
}

fn down_here(
    front: &Front<'_>,
    options: &DownOptions,
    yes: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let failed = |error: setup::SetupError| Failed::new(format!("devbox down stopped: {error}"));
    let mut options = options.clone();
    if options.dry_run || !yes {
        let listing = ui::current().task("Working out what to remove");
        let listed = setup::down(front.system, &DownOptions { dry_run: true, ..options.clone() });
        listing.end(listed.is_ok(), "stopped");
        let listed = listed.map_err(failed)?;
        let _ = write!(out, "{}", human(&listed));
        if options.dry_run || listed.done.is_empty() {
            return Ok(Done::NOTHING);
        }
        let mut also = String::new();
        if let Some(name) = listed.vm.as_deref().filter(|_| !options.delete_vm) {
            let question = talk::Question::text(
                format!("The devbox's VM {name}, with everything on it"),
                format!("Type {name} to delete it:"),
                "it is kept, stopped, with everything on it.",
            )
            .now("your repositories, your agents' sessions and whatever else is in it are in it, and nowhere else unless pushed.")
            .yes("the devbox's VM and its snapshots are deleted, for good.")
            .undo("none: once deleted, the devbox's VM cannot be brought back.");
            let mut asked = question.clone();
            // Asked again when what was typed is neither: a few times, then the VM is kept.
            for _ in 0..3 {
                match talk::ask_line(front.terminal, &asked).unwrap_or_default().as_str() {
                    "" => break,
                    typed if typed == name => {
                        options.delete_vm = true;
                        break;
                    }
                    typed => {
                        asked = question.clone().now(format!("{typed} is not its name."));
                    }
                }
            }
            also = if options.delete_vm {
                format!(", and deletes the devbox's VM {name}")
            } else {
                format!(", and keeps the devbox's VM {name}")
            };
        }
        let yes_said = format!("devbox removes it{also}");
        let undo_said = format!("`{} up` sets it up again", front.program);
        let down =
            talk::Question::yes_no("Taking devbox down", "Take devbox down?", "nothing changes.")
                .now("what is listed above is devbox's on this server.")
                .yes(yes_said + ".")
                .undo(undo_said + ".");
        if talk::ask_yes_no(front.terminal, &down, false) != Some(true) {
            let _ = writeln!(out, "Nothing was changed.");
            return Ok(Done::NOTHING);
        }
    }
    let task = ui::current()
        .task("Taking devbox down")
        .explain("Stopping the gateway, then removing its units, the route, the firewall rule and the config `up` wrote")
        .expect(Duration::from_secs(if options.delete_vm { 30 } else { 10 }));
    let removed = setup::down(front.system, &options);
    task.end(removed.is_ok(), "stopped");
    let report = removed.map_err(failed)?;
    let _ = write!(out, "{}", human(&report));
    down_changes(front, &report.done);
    Ok(Done { code: 0, changed: !report.done.is_empty() })
}

/// The changes `down` made, from the lines that say what it took away.
fn down_changes(front: &Front<'_>, done: &[String]) {
    let undo = format!("`{} up`", front.program);
    for line in done.iter().filter(|line| !line.starts_with("left to you")) {
        let place = if line.contains("the devbox's VM") {
            talk::Place::Devbox
        } else {
            talk::Place::Server
        };
        // what the line names, as it was and is now
        let (what, before, after) = if let Some(what) = line.strip_prefix("stopped ") {
            (what.to_owned(), "running", Some("stopped"))
        } else if let Some((what, from)) =
            line.strip_prefix("took ").and_then(|rest| rest.split_once(" out of "))
        {
            (format!("{what} in {from}"), "there", None)
        } else {
            let what = line.strip_prefix("removed ").or_else(|| line.strip_prefix("deleted "));
            (what.unwrap_or(line).to_owned(), "there", None)
        };
        let mut change = talk::Change::new(place, what, "you took devbox down")
            .before(before)
            .undo(undo.clone());
        if let Some(after) = after {
            change = change.after(after);
        }
        talk::changed(front.terminal, change);
    }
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
    update_with(front, options, (yes, json), &mut NoExtras, out)
}

/// An embedder's own work around `update`: what a new release needs of it before that release sets
/// itself up. Every method has a default that does nothing ([`NoExtras`]).
pub trait UpdateExtras {
    /// What it does before the update, as a clause for the question that asks for it and for a dry run
    /// ("your program routes dev.example.com"); `None`: nothing.
    fn before_said(&mut self, planned: &setup::update::UpdateReport) -> Option<String> {
        let _ = planned;
        None
    }

    /// Does it, once the update is agreed to.
    ///
    /// # Errors
    ///
    /// Why it failed: the update is not made then.
    fn before(
        &mut self,
        planned: &setup::update::UpdateReport,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let _ = (planned, out);
        Ok(())
    }

    /// After the new release is in use, and before the first passcode is waited for.
    fn after(&mut self, updated: &setup::update::UpdateReport, out: &mut dyn Write) {
        let _ = (updated, out);
    }
}

impl UpdateExtras for NoExtras {}

/// [`update`], with an embedder's own work before it.
///
/// # Errors
///
/// Why it stopped, as it is printed.
pub fn update_with(
    front: &Front<'_>,
    options: &UpdateOptions,
    (yes, json): (bool, bool),
    extras: &mut dyn UpdateExtras,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    typed(front, out, |out| update_here(front, options, (yes, json), extras, out))
}

fn update_here(
    front: &Front<'_>,
    options: &UpdateOptions,
    (yes, json): (bool, bool),
    extras: &mut dyn UpdateExtras,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let system = front.system;
    // Looked at first where somebody is asked, or an embedder may have work to do before it.
    if !options.dry_run && (!yes || front.program != "devbox") {
        let plan = UpdateOptions { dry_run: true, ..options.clone() };
        let checking = ui::current()
            .task("Checking for a new release")
            .explain("Asking GitHub for devbox's releases");
        let checked = setup::update::update(system, &plan);
        drop(checking);
        match checked {
            Ok(report) if report.outcome == UpdateOutcome::Planned => {
                if !yes && !agreed_to(front, &report, extras, out) {
                    let _ = writeln!(out, "Nothing was changed.");
                    return Ok(Done::NOTHING);
                }
                extras.before(&report, out).map_err(|why| Failed::of("update", why))?;
            }
            Ok(report) if !yes => {
                let _ = write!(out, "{}", shown(&report, json));
                return Ok(Done::NOTHING);
            }
            // With --yes the update itself says it, to the monitor too.
            Err(error) if !yes => return Err(Failed::of("update", error)),
            _ => {}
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
    if report.outcome == UpdateOutcome::Updated {
        // The timer's service sets what only it sets.
        let why = if front.system.env("DEVBOX_UPDATE_WAIT").is_some() {
            "devbox's daily update found a newer release".to_owned()
        } else {
            format!("you asked for it with `{} update`", front.program)
        };
        talk::changed(
            front.terminal,
            crate::kept::update(report.from.as_deref(), &report.to, &why, front.program),
        );
    }
    let _ = write!(out, "{}", shown(&report, json));
    if options.dry_run
        && !json
        && report.outcome == UpdateOutcome::Planned
        && let Some(does) = extras.before_said(&report)
    {
        let _ = writeln!(out, "Before that, {does}.");
    }
    let paths = &options.paths;
    if report.outcome == UpdateOutcome::Updated {
        extras.after(&report, out);
    }
    if report.outcome == UpdateOutcome::Updated
        && !json
        && passcode::devrex(system, paths).is_some()
        && passcode::made(system, paths) == Some(false)
    {
        first_passcode(front, yes, out)?;
    }
    let changed = matches!(report.outcome, UpdateOutcome::Updated | UpdateOutcome::RolledBack);
    Ok(Done { code: if report.ok() { 0 } else { EXIT_UNHEALTHY }, changed })
}

/// Shows what the update does and asks for it.
fn agreed_to(
    front: &Front<'_>,
    report: &setup::update::UpdateReport,
    extras: &mut dyn UpdateExtras,
    out: &mut dyn Write,
) -> bool {
    let _ = write!(
        out,
        "{}",
        human(report).replace("Nothing was changed: run it without --dry-run to update.\n", "")
    );
    let first =
        extras.before_said(report).map(|does| format!("first, {does}. Then ")).unwrap_or_default();
    let from = report.from.clone().unwrap_or_default();
    let now_said = if from.is_empty() {
        "no release of devbox is installed.".to_owned()
    } else {
        format!("{from} is installed.")
    };
    let mut update = talk::Question::yes_no(
        format!("devbox {}", report.to),
        "Update devbox?",
        "nothing changes.",
    )
    .now(now_said)
    .yes(format!(
        "{first}{} is installed and set up; if that fails, the one before comes back.",
        report.to
    ));
    if !from.is_empty() {
        update = update.undo(format!("`{} update --release {from}` goes back.", front.program));
    }
    talk::ask_yes_no(front.terminal, &update, false) == Some(true)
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
    typed(front, out, |out| status_here(front, json, out))
}

fn status_here(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    let options = StatusOptions { paths: paths(front) };
    let report = setup::status(front.system, &options).map_err(|e| Failed::of("status", e))?;
    let mut text = shown(&report, json);
    // What the archive holds, once it holds something.
    if !json {
        let entries = crate::archive::on_host(front.system, &options.paths, front.program);
        if let Some(line) = crate::archive::status_line(&entries, front.program) {
            let _ = writeln!(text, "  Archive     {line}");
        }
    }
    let _ = write!(out, "{text}");
    Ok(Done::NOTHING)
}

/// What `archive` on the server ends with: its "nothing to remove" is never the VM's too, asleep
/// or awake.
const ARCHIVE_NOT_THE_VMS: &str = "This is the server's archive. The devbox's own (work a sync put aside) is not looked at here: in the devbox, `devbox archive` lists it.";

/// What `archive` was asked: the list, or to empty it.
#[derive(Clone, Copy, Debug)]
pub enum Archive {
    /// What it holds.
    List,
    /// Remove what it holds, once `delete` is typed.
    Clean(crate::archive::Clean),
}

/// `archive`: what devbox keeps on this host before it removes or replaces something (the
/// releases before the one in use), or `archive clean`.
///
/// # Errors
///
/// None today; the signature matches the other commands.
pub fn archive(
    front: &Front<'_>,
    what: Archive,
    json: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    typed(front, out, |out| {
        let entries = crate::archive::on_host(front.system, &paths(front), front.program);
        match what {
            Archive::List if json => {
                let _ = writeln!(out, "{:#}", crate::archive::json(&entries));
                Ok(Done::NOTHING)
            }
            Archive::List => {
                let zone = crate::zone::Zone::load(front.system);
                let now = crate::time::now_secs(front.system);
                let _ =
                    write!(out, "{}", crate::archive::list(&entries, &zone, now, front.program));
                let _ = writeln!(out, "{ARCHIVE_NOT_THE_VMS}");
                Ok(Done::NOTHING)
            }
            Archive::Clean(asked) => {
                let removed = crate::archive::clean(
                    front.system,
                    &entries,
                    asked,
                    (talk::Place::Server, front.program),
                    front.terminal,
                    out,
                );
                if !removed {
                    let _ = writeln!(out, "{ARCHIVE_NOT_THE_VMS}");
                }
                Ok(if removed { Done::CHANGED } else { Done::NOTHING })
            }
        }
    })
}

/// `log`: every change kept on this server ([`crate::kept`]), with what made it and why, newest
/// first; only the ones that say `word`, when one is given. `more` are the changes an embedder
/// keeps itself for the devbox commands it runs; devbox passes none.
///
/// # Errors
///
/// None today; the signature matches the other commands.
pub fn log(
    front: &Front<'_>,
    more: Vec<talk::Kept>,
    (word, json): (Option<&str>, bool),
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    typed(front, out, |out| {
        let mut changes = crate::kept::read(front.system, &crate::kept::file(&paths(front)));
        changes.extend(more);
        // RFC 3339 in UTC: the order of the text is the order in time.
        changes.sort_by(|one, other| one.time.cmp(&other.time));
        let _ = if json {
            writeln!(out, "{}", serde_json::to_string_pretty(&changes).unwrap_or_default())
        } else {
            let zone = crate::zone::Zone::load(front.system);
            let now = crate::time::now_secs(front.system);
            write!(out, "{}", crate::kept::render(&changes, word, &zone, now))
        };
        Ok(Done::NOTHING)
    })
}

/// `status --why`: what the gateway decided about sleep and waking in the last day, with the
/// reason for each.
///
/// # Errors
///
/// None today; the signature matches the other commands.
pub fn status_why(
    front: &Front<'_>,
    json: bool,
    all: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    typed(front, out, |out| status_why_here(front, json, all, out))
}

#[allow(clippy::unnecessary_wraps)] // the shape `typed` takes
fn status_why_here(
    front: &Front<'_>,
    json: bool,
    all: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let why = setup::sleep::why(front.system, &paths(front));
    let text = if json {
        format!("{why:#}\n")
    } else {
        let zone = crate::zone::Zone::load(front.system);
        ui::current().highlight(&setup::sleep::render_why(&why, &zone, all))
    };
    let _ = write!(out, "{text}");
    Ok(Done::NOTHING)
}

/// What `sleep` was asked: `yes` sleeps whatever runs without a question, `if_idle` only when
/// nothing would stop an idle sleep.
#[derive(Clone, Copy, Debug, Default)]
pub struct SleepAsked {
    /// Do not ask: sleep whatever runs.
    pub yes: bool,
    /// Sleep only when nothing would stop an idle sleep.
    pub if_idle: bool,
}

/// Exit code of `sleep` when the VM did not go to sleep: the user answered no, `--if-idle`
/// found something, or the gateway refused or called it off.
pub const EXIT_NOT_ASLEEP: u8 = 1;

/// `sleep`: puts the VM to sleep now, through the gateway, which runs the maintenance when it is
/// due, saves the memory and records the stop as the user's. What would be frozen (agents at
/// work, programs in Rex terminals) is listed first, and asked about.
///
/// # Errors
///
/// When the host is not set up, or the gateway cannot be asked.
pub fn sleep(front: &Front<'_>, asked: SleepAsked, out: &mut dyn Write) -> Result<Done, Failed> {
    typed(front, out, |out| sleep_here(front, asked, out))
}

fn sleep_here(front: &Front<'_>, asked: SleepAsked, out: &mut dyn Write) -> Result<Done, Failed> {
    let paths = paths(front);
    let found = setup::sleep::look(front.system, &paths).map_err(|e| Failed::of("sleep", e))?;
    let say = |out: &mut dyn Write, text: &str| {
        let _ = write!(out, "{}", ui::current().highlight(text));
    };
    if !found.running {
        let text = match &found.asleep {
            Some((at, by)) if *at > 0 => format!(
                "The devbox is asleep already, since {}{}.\n",
                crate::zone::Zone::load(front.system)
                    .near(*at, setup::sleep::now_secs(front.system)),
                if by == "you" { ", put to sleep by you" } else { "" }
            ),
            _ => "The devbox is not running: there is nothing to put to sleep.\n".to_owned(),
        };
        say(out, &text);
        return Ok(Done::NOTHING);
    }
    if let Some(why) = &found.cannot {
        say(
            out,
            &format!(
                "✗ The devbox cannot sleep now: {why}. Nothing was changed; `{} status` shows the pool.\n",
                front.program
            ),
        );
        return Ok(Done { code: EXIT_NOT_ASLEEP, changed: false });
    }
    let mut listed = String::new();
    for waiting in &found.waiting {
        let _ = writeln!(listed, "  {waiting}: it does not stop a sleep");
    }
    if !found.stoppers.is_empty() {
        for stopper in &found.stoppers {
            let _ = writeln!(listed, "  {stopper}");
        }
        if asked.if_idle {
            say(
                out,
                &format!(
                    "Not asleep: this keeps the devbox awake, and --if-idle sleeps only when nothing does.\n{listed}"
                ),
            );
            return Ok(Done { code: EXIT_NOT_ASLEEP, changed: false });
        }
        if !asked.yes && !front.terminal.at_terminal() {
            // Nobody is there to say yes: refused at once, never waited on.
            say(
                out,
                &format!(
                    "Not asleep: {} keeps the devbox awake, and without a terminal nobody can say to sleep anyway (`--yes` does). Nothing was changed.\n",
                    found.stoppers.join(", ")
                ),
            );
            return Ok(Done { code: EXIT_NOT_ASLEEP, changed: false });
        }
        if asked.yes {
            // `--yes` answers the question; what the question would have said is still said:
            // what is frozen mid-turn, and that it goes on.
            let mut frozen = String::new();
            for stopper in &found.stoppers {
                let _ = if found.working.iter().any(|agent| stopper.starts_with(agent.as_str())) {
                    writeln!(
                        frozen,
                        "  {stopper}, at work: its turn waits and goes on after the wake"
                    )
                } else {
                    writeln!(
                        frozen,
                        "  {stopper}: it is frozen with the devbox and goes on after the wake"
                    )
                };
            }
            for waiting in &found.waiting {
                let _ = writeln!(frozen, "  {waiting}: it does not stop a sleep");
            }
            say(out, &frozen);
        }
        if !asked.yes && !sleep_anyway(front.terminal, &listed) {
            // Why, as the question said it: without a terminal nobody saw the question (7.5).
            say(
                out,
                &format!(
                    "Not now: {} keeps the devbox awake. Nothing was changed.\n",
                    found.stoppers.join(", ")
                ),
            );
            return Ok(Done { code: EXIT_NOT_ASLEEP, changed: false });
        }
    } else if !listed.is_empty() {
        say(out, &listed);
    }
    // What runs was looked at a moment ago, from here. Without a terminal and without `--yes`
    // nobody said to sleep whatever runs: the gateway is asked to sleep only if nothing does, and
    // refuses at once by name when something began.
    let if_idle = asked.if_idle || (!asked.yes && !front.terminal.at_terminal());
    let at = setup::sleep::ask(front.system, &paths, if_idle, &requester(front.program))
        .map_err(|e| Failed::of("sleep", e))?;
    said(front, &paths, at, found.memory, out)
}

/// Waits for the gateway's answer to the sleep asked at `at`, and says it.
fn said(
    front: &Front<'_>,
    paths: &Paths,
    at: i64,
    memory: u64,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let say = |out: &mut dyn Write, text: &str| {
        let _ = write!(out, "{}", ui::current().highlight(text));
    };
    let (task, answer) = wait_for_sleep(front, paths, at, memory);
    let answer = match answer {
        Ok(answer) => Some(answer),
        Err(Unanswered::NotTaken) => {
            task.fail("the gateway did not take the request");
            return Err(Failed::of(
                "sleep",
                format!(
                    "the gateway did not take the request in {} s, and the devbox was not put to sleep. {}: `{} status --why` says what the gateway did",
                    setup::sleep::TAKEN_WITHIN_SECS,
                    versions(front, paths),
                    front.program
                ),
            ));
        }
        Err(Unanswered::Silent) => {
            task.fail("the gateway stopped answering");
            return Err(Failed::of(
                "sleep",
                format!(
                    "the gateway took the request, then did not answer for {} s: `{} status` says how it stands",
                    setup::sleep::SILENT_WITHIN_SECS,
                    front.program
                ),
            ));
        }
        Err(Unanswered::TooLong) => None,
    };
    match answer {
        Some(setup::sleep::Answer::Unknown(state)) => {
            task.fail("an answer this command does not read");
            Err(Failed::of(
                "sleep",
                format!(
                    "the gateway answered {state:?}, which this command does not read: {}",
                    versions(front, paths)
                ),
            ))
        }
        Some(setup::sleep::Answer::Asleep) => {
            task.done(None);
            let when = setup::sleep::asleep_at(front.system, paths)
                .filter(|stop| *stop * 1000 >= at)
                .unwrap_or_else(|| setup::sleep::now_secs(front.system));
            say(
                out,
                &format!(
                    "✓ asleep at {}; it wakes from DevRex or a terminal, never by itself\n",
                    crate::zone::Zone::load(front.system).clock(when)
                ),
            );
            Ok(Done::CHANGED)
        }
        Some(setup::sleep::Answer::Not(why)) => {
            task.fail(&live(front, &why));
            say(out, &format!("✗ The devbox did not go to sleep: {why}.\n"));
            Ok(Done { code: EXIT_NOT_ASLEEP, changed: false })
        }
        _ => {
            task.fail("the gateway has not said");
            Err(Failed::of(
                "sleep",
                format!(
                    "waited {}m for the gateway to say the devbox is asleep, or for Incus to say it stopped, and neither did: `{} status` says how it stands",
                    setup::sleep::ANSWER_WAIT_SECS / 60,
                    front.program
                ),
            ))
        }
    }
}

/// Who asks for a sleep, as the gateway names it: "moi (devbox-core 1.0.0)".
fn requester(program: &str) -> String {
    let word = program.split_whitespace().next().unwrap_or(program);
    format!("{word} (devbox-core {})", crate::CORE_VERSION)
}

/// Both versions, for a request the gateway did not take or an answer not read: "the gateway is
/// devbox 1.4.0, this moi carries devbox 1.0.0: update moi".
fn versions(front: &Front<'_>, paths: &Paths) -> String {
    let word = front.program.split_whitespace().next().unwrap_or(front.program);
    let gateway = setup::sleep::gateway_version(front.system, paths).map_or_else(
        || "the gateway does not say its version".to_owned(),
        |v| format!("the gateway is devbox {v}"),
    );
    format!(
        "{gateway}, this {word} carries devbox {}: update {word}, or the gateway with `{} update`",
        crate::CORE_VERSION,
        front.program
    )
}

/// Why a sleep asked for has no answer.
enum Unanswered {
    /// The gateway did not take the request within [`setup::sleep::TAKEN_WITHIN_SECS`].
    NotTaken,
    /// It took it, then did not answer for [`setup::sleep::SILENT_WITHIN_SECS`].
    Silent,
    /// It said it was sleeping for longer than [`setup::sleep::ANSWER_WAIT_SECS`].
    TooLong,
}

/// Waits for the gateway's answer to the sleep asked at `at`, or for the VM to be asleep: the
/// gateway must take it within seconds and then never fall silent for long, and the whole sleep
/// may take at most [`setup::sleep::ANSWER_WAIT_SECS`]. What a save has written is not known from
/// outside (the pool's free space is not it), so the line shows the time only.
fn wait_for_sleep(
    front: &Front<'_>,
    paths: &Paths,
    at: i64,
    memory: u64,
) -> (ui::Task, Result<setup::sleep::Answer, Unanswered>) {
    let why = if memory > 0 {
        format!(
            "The gateway looks at what runs, runs the maintenance when it is due, then saves the devbox's memory (up to {}) to disk",
            crate::pool::gib(memory)
        )
    } else {
        "The gateway looks at what runs, runs the maintenance when it is due, then stops the devbox"
            .to_owned()
    };
    let task = ui::current().task("Putting the devbox to sleep").explain(&live(front, &why));
    let mut said = String::new();
    let mut taken = false;
    let mut silent = 0;
    for second in 1..=setup::sleep::ANSWER_WAIT_SECS {
        front.system.sleep(Duration::from_secs(1));
        match setup::sleep::answer(front.system, paths, at) {
            // The live line says only what the gateway says it does now.
            Some(setup::sleep::Answer::Sleeping(step)) => {
                (taken, silent) = (true, 0);
                if let Some(step) = step.filter(|step| *step != said) {
                    task.say(&live(front, &step));
                    said = step;
                }
            }
            Some(done) => return (task, Ok(done)),
            None if !taken && second >= setup::sleep::TAKEN_WITHIN_SECS => {
                return (task, Err(Unanswered::NotTaken));
            }
            None if taken => {
                silent += 1;
                if silent >= setup::sleep::SILENT_WITHIN_SECS {
                    return (task, Err(Unanswered::Silent));
                }
            }
            None => {}
        }
    }
    (task, Err(Unanswered::TooLong))
}

/// Asks whether to sleep although what is `listed` runs: "not now" unless the user says to,
/// and when nobody is there to answer. `devbox sleep` in the VM asks it too.
#[must_use]
pub fn sleep_anyway(terminal: &dyn talk::Terminal, listed: &str) -> bool {
    let choice = talk::Choice::new(
        "This runs in the devbox and keeps it awake",
        [
            ("Sleep anyway", "they are frozen with the devbox and carry on when it wakes"),
            ("Not now", "it stays awake, and nothing changes"),
        ],
        1,
    )
    .now(listed.trim_end().replace("\n  ", "; ").trim_start().to_owned());
    ui::current().pause(|| talk::ask_choice(terminal, &choice)) == Some(0)
}

/// The checks of a doctor's report that failed or warn and that devbox can fix itself.
fn fixable(report: &setup::DoctorReport) -> Vec<serde_json::Value> {
    report.0["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| matches!(c["result"].as_str(), Some("fail" | "warn")) && c["run"].is_object())
        .cloned()
        .collect()
}

/// `doctor`: every check, with what to do about a failed one ([`EXIT_UNHEALTHY`] then), and how
/// many of them `doctor --fix` would fix.
///
/// # Errors
///
/// None today; the signature matches the other commands.
pub fn doctor(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    typed(front, out, |out| doctor_here(front, json, out))
}

#[allow(clippy::unnecessary_wraps)] // the shape `typed` takes
fn doctor_here(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    Ok(checked(front, (json, false), &mut NoExtras, out))
}

/// `doctor --fix`: every check, then devbox fixes what it can: at once what loses nothing and
/// needs no decision, and the rest after a question each (`devbox up` shows its plan and asks
/// itself); then it checks again and shows that.
///
/// # Errors
///
/// None today; the signature matches the other commands.
pub fn doctor_fix(front: &Front<'_>, out: &mut dyn Write) -> Result<Done, Failed> {
    doctor_fix_with(front, &mut NoExtras, out)
}

/// `doctor --fix` for an embedder: the `up` it runs for a fix is the embedder's, with its
/// [`UpExtras`] (moi's routing, DNS and records), the same `up` its own command runs; every line
/// it prints is that one's.
///
/// # Errors
///
/// None today; the signature matches the other commands.
pub fn doctor_fix_with(
    front: &Front<'_>,
    extras: &mut dyn UpExtras,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    typed(front, out, |out| doctor_fix_with_here(front, extras, out))
}

#[allow(clippy::unnecessary_wraps)] // the shape `typed` takes
fn doctor_fix_with_here(
    front: &Front<'_>,
    extras: &mut dyn UpExtras,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    Ok(checked(front, (false, true), extras, out))
}
/// A doctor's report with its fixes in the words of the command the user types (`moi devbox
/// up` under moi); what `--fix` runs (`run.command`) stays devbox's own.
fn retyped_text(text: &str, program: &str) -> String {
    render::retyped(text, program)
}

fn retyped(report: &setup::DoctorReport, program: &str) -> setup::DoctorReport {
    let mut value = report.0.clone();
    if program != "devbox"
        && let Some(checks) = value["checks"].as_array_mut()
    {
        for check in checks {
            if let Some(fix) = check["fix"].as_str() {
                check["fix"] = serde_json::json!(retyped_text(fix, program));
            }
        }
    }
    setup::DoctorReport(value)
}

fn checked(
    front: &Front<'_>,
    (json, fix): (bool, bool),
    extras: &mut dyn UpExtras,
    out: &mut dyn Write,
) -> Done {
    let options = StatusOptions { paths: paths(front) };
    let report = setup::doctor(front.system, &options);
    let _ = write!(out, "{}", shown(&retyped(&report, front.program), json));
    let can = fixable(&report);
    let program = front.program;
    if !fix {
        if !json && !can.is_empty() {
            let these = if can.len() == 1 {
                "1 of these".to_owned()
            } else {
                format!("{} of these", can.len())
            };
            let _ = writeln!(
                out,
                "`{program} doctor --fix` would fix {these}: it does what loses nothing at once, and asks before the rest."
            );
        }
        return Done { code: if report.ok() { 0 } else { EXIT_UNHEALTHY }, changed: false };
    }
    if can.is_empty() {
        let _ = writeln!(
            out,
            "\nNothing here is for devbox to fix by itself: each fix above says what to do."
        );
        return Done { code: if report.ok() { 0 } else { EXIT_UNHEALTHY }, changed: false };
    }
    let (changed, executed) = fix_them(front, &options, &can, extras, out);
    let _ = writeln!(out, "\nChecking again:");
    let after = setup::doctor(front.system, &options);
    let _ = write!(out, "{}", human(&retyped(&after, program)));
    // A fix that ran and did not fix is said, never left for the user to notice.
    for before in can.iter().filter(|c| executed.iter().any(|e| c["run"]["command"] == e.as_str()))
    {
        let still = after.0["checks"].as_array().into_iter().flatten().find(|check| {
            check["id"] == before["id"] && matches!(check["result"].as_str(), Some("fail" | "warn"))
        });
        if let Some(still) = still {
            let command = before["run"]["command"].as_str().unwrap_or_default();
            let _ = writeln!(
                out,
                "✗ {} still fails after `{program}{}`: {}",
                still["title"].as_str().unwrap_or_default(),
                command.strip_prefix("devbox").unwrap_or(command),
                still["detail"].as_str().unwrap_or_default()
            );
        }
    }
    Done { code: if after.ok() { 0 } else { EXIT_UNHEALTHY }, changed }
}

/// Runs the fixes of `can`: at once those that lose nothing, after a question each the others,
/// and `devbox up` last, through its own flow. Whether anything changed, and the commands that
/// ran.
/// Asks whether to run a fix that needs a decision: the check, what it found, what the fix does.
fn ask_to_fix(front: &Front<'_>, check: &serde_json::Value, command: &str, place: &str) -> bool {
    let fix = retyped_text(check["fix"].as_str().unwrap_or_default(), front.program);
    let detail = check["detail"].as_str().unwrap_or_default().replace('\n', " ");
    let yes_said = format!("`{command}` runs {place}: {fix}");
    let question = talk::Question::yes_no(
        check["title"].as_str().unwrap_or_default(),
        "Run it now?",
        "nothing changes, and the check still fails.",
    )
    .now(detail)
    .yes(yes_said);
    talk::ask_yes_no(front.terminal, &question, false) == Some(true)
}

fn fix_them(
    front: &Front<'_>,
    options: &StatusOptions,
    can: &[serde_json::Value],
    extras: &mut dyn UpExtras,
    out: &mut dyn Write,
) -> (bool, Vec<String>) {
    let mut executed: Vec<String> = Vec::new();
    // A command as the user types it: `moi devbox …` under moi.
    let typed = |command: &str| match command.strip_prefix("devbox ") {
        Some(rest) => format!("{} {rest}", front.program),
        None => command.to_owned(),
    };
    let program = front.program;
    let mut changed = false;
    let mut ran: Vec<String> = Vec::new();
    let place = |check: &serde_json::Value| match check["run"]["where"].as_str() {
        Some("server") => "on the server",
        _ => "in the devbox",
    };
    let run = |check: &serde_json::Value, out: &mut dyn Write| -> bool {
        let command = typed(check["run"]["command"].as_str().unwrap_or_default());
        let title = check["title"].as_str().unwrap_or_default();
        let task = ui::current().task(&format!("{title}: {command}"));
        let result = setup::run_fix(front.system, options, check);
        task.end(result.is_ok(), "failed");
        let _ = match &result {
            Ok(said) if said.is_empty() => writeln!(out, "  ✓ {} `{command}`", place(check)),
            Ok(said) => writeln!(out, "  ✓ {} `{command}`: {said}", place(check)),
            Err(why) => writeln!(out, "  ✗ {} `{command}` failed: {why}", place(check)),
        };
        result.is_ok()
    };
    let is_up = |check: &serde_json::Value| {
        check["run"]["command"]
            .as_str()
            .is_some_and(|c| c == "devbox up" || c.starts_with("devbox up "))
    };
    let safe: Vec<&serde_json::Value> =
        can.iter().filter(|c| c["run"]["safe"] == true && !is_up(c)).collect();
    if !safe.is_empty() {
        let _ = writeln!(out, "\nFixing what loses nothing:");
        for check in safe {
            let command = check["run"]["command"].as_str().unwrap_or_default().to_owned();
            if ran.contains(&command) {
                continue;
            }
            changed |= run(check, out);
            executed.push(command.clone());
            ran.push(command);
        }
    }
    for check in can.iter().filter(|c| c["run"]["safe"] != true && !is_up(c)) {
        let command = check["run"]["command"].as_str().unwrap_or_default().to_owned();
        if ran.contains(&command) {
            continue;
        }
        ran.push(command.clone());
        if ask_to_fix(front, check, &typed(&command), place(check)) {
            changed |= run(check, out);
            executed.push(command);
        }
    }
    for check in can.iter().filter(|c| is_up(c)) {
        let command = check["run"]["command"].as_str().unwrap_or_default().to_owned();
        if ran.contains(&command) {
            continue;
        }
        ran.push(command.clone());
        let _ = writeln!(
            out,
            "\n{}: on the server, `{program}{}` fixes it; it shows what it would change and asks first.",
            check["title"].as_str().unwrap_or_default(),
            command.trim_start_matches("devbox")
        );
        let mut up_options =
            setup::UpOptions { paths: options.paths.clone(), ..setup::UpOptions::default() };
        let mut words = command.split_whitespace().skip(2);
        while let Some(word) = words.next() {
            match word {
                "--dotfiles" => up_options.dotfiles = words.next().map(str::to_owned),
                "--idle" => up_options.idle = words.next().map(str::to_owned),
                "--disk" => up_options.disk = words.next().map(str::to_owned),
                "--routing" if words.next() == Some("none") => {
                    up_options.routing = Some(setup::Routing::None);
                }
                _ => {}
            }
        }
        // `up` ran when it changed something or failed: a plan the user refused did not.
        match up(front, up_options, &UpFlags::default(), extras, out) {
            Ok(done) => {
                changed |= done.changed;
                if done.changed {
                    executed.push(command);
                }
            }
            Err(failed) => {
                let _ = writeln!(out, "{failed}");
                executed.push(command);
            }
        }
    }
    (changed, executed)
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
}

/// The change a key's report says: let in, renamed, or taken away.
fn key_changes(front: &Front<'_>, report: &setup::ssh::SshKeyChange, why: &str) {
    let program = front.program;
    for key in &report.keys {
        let what = format!("SSH key {} ({})", key.name, key.fingerprint);
        let again = |name: &str| {
            let quoted = setup::quoted;
            format!("`{program} ssh keys add {} --name {}`", quoted(&key.key), quoted(name))
        };
        let change = match report.change.as_str() {
            "added" => talk::Change::new(talk::Place::Server, what, why)
                .before("not let in")
                .after("let in")
                .undo(format!("`{program} ssh keys remove {}`", key.fingerprint)),
            // Its undo names it again as it was, with the same key.
            "renamed" => {
                let was = report.was.as_deref().unwrap_or("key");
                talk::Change::new(
                    talk::Place::Server,
                    format!("SSH key {} renamed", key.fingerprint),
                    why,
                )
                .before(was)
                .after(key.name.as_str())
                .undo(again(was))
            }
            "there" => continue,
            // The public key is kept with the change, so that its undo lets exactly it in again.
            _ => talk::Change::new(talk::Place::Server, what, why)
                .before("let in")
                .after("taken away")
                .undo(again(&key.name)),
        };
        talk::changed(front.terminal, change);
    }
}

/// `ssh keys [add|remove]`: the computers that may log in through the gateway's SSH server, let in
/// here or in DevRex's settings.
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
    typed(front, out, |out| {
        use setup::ssh;
        let options = SshOptions { paths: paths(front) };
        let system = front.system;
        let failed = |error: setup::SetupError| Failed::of("ssh", error);
        let why = |verb: &str, name: &str| {
            format!("you {verb} it with `{} ssh keys {name}`", front.program)
        };
        let change = match keys {
            Keys::List => {
                let report = ssh::keys(system, &options).map_err(failed)?;
                let _ = write!(out, "{}", shown(&report, json));
                return Ok(Done::NOTHING);
            }
            Keys::Add { key, name } => {
                let change = ssh::add_key(system, &options, key, name).map_err(failed)?;
                key_changes(front, &change, &why("added", "add"));
                change
            }
            Keys::Remove(which) => {
                let change = ssh::remove_key(system, &options, which).map_err(failed)?;
                key_changes(front, &change, &why("removed", "remove"));
                change
            }
        };
        let _ = write!(out, "{}", shown(&change, json));
        Ok(Done::CHANGED)
    })
}

/// `ssh unban <address>`: lifts the gateway's SSH ban of an address.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn ssh_unban(
    front: &Front<'_>,
    address: &str,
    json: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    typed(front, out, |out| ssh_unban_here(front, address, json, out))
}

fn ssh_unban_here(
    front: &Front<'_>,
    address: &str,
    json: bool,
    out: &mut dyn Write,
) -> Result<Done, Failed> {
    let options = SshOptions { paths: paths(front) };
    let lifting = ui::current()
        .task("Lifting the ban")
        .explain("The gateway reads the request within two seconds; then it is asked whether the ban is gone");
    let report = setup::ssh::unban(front.system, &options, address);
    lifting.end(report.as_ref().is_ok_and(|report| report.lifted), "");
    let report = report.map_err(|e| Failed::of("ssh", e))?;
    if report.was.is_some() {
        talk::changed(
            front.terminal,
            talk::Change::new(
                talk::Place::Server,
                format!("the gateway's ban of {address}"),
                format!("you lifted it with `{} ssh unban`", front.program),
            )
            .before("banned")
            .after("let try again")
            .undo("none needed: the gateway bans it again if it misbehaves again"),
        );
    }
    let text = if json {
        render::json(&report)
    } else {
        ui::current().highlight(&setup::ssh::render_unban(&report, front.program))
    };
    let _ = write!(out, "{text}");
    Ok(Done { code: 0, changed: report.was.is_some() })
}

/// `ssh status`.
///
/// # Errors
///
/// Why it failed, as it is printed.
pub fn ssh_status(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    typed(front, out, |out| ssh_status_here(front, json, out))
}

fn ssh_status_here(front: &Front<'_>, json: bool, out: &mut dyn Write) -> Result<Done, Failed> {
    let options = SshOptions { paths: paths(front) };
    let report = setup::ssh::status(front.system, &options).map_err(|e| Failed::of("ssh", e))?;
    let _ = write!(out, "{}", shown(&report, json));
    Ok(Done::NOTHING)
}
