//! The `devbox` command line. [`run`] is the whole program, so tests and embedders can drive it
//! with their own arguments and output streams.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write;
use std::process::ExitCode;

use std::path::PathBuf;

pub mod alerts;
pub mod awake;
pub mod busy;
pub mod clean;
pub mod cleanup;
pub mod docker_proxy;
pub mod elevate;
mod gone;
pub mod leftovers;
pub mod maintain;
pub mod notice;
pub mod nudge;
pub mod sleep;
pub mod terminal;
pub mod wake;

use clap::{Args, Parser, Subcommand, ValueEnum};
use devbox_core::commands::{self, Front, Keys};
use devbox_core::kept;
use devbox_core::setup::{self, DownOptions, Paths, Routing, SecretString, UpOptions, pair};
use devbox_core::system::{Host, System};
use devbox_core::ui;
use devbox_sync::{Event, SyncStatus};
use serde_json::{Map, Value};
use std::time::Duration;

/// The version this build says it is: the release it was built for (`DEVBOX_VERSION` at build
/// time, set by the release workflow), or the crate's own for a build from a checkout.
const VERSION: &str = match option_env!("DEVBOX_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// A personal development machine on your own server.
/// Whether `words` (the program first) is a command line devbox takes, with what is wrong when
/// it is not. For the tests that every undo devbox prints is one whole command.
///
/// # Errors
///
/// What the parser says is wrong.
#[doc(hidden)]
pub fn parses(words: &[String]) -> Result<(), String> {
    Cli::try_parse_from(words).map(|_| ()).map_err(|error| error.to_string())
}

/// Every command there is, and whether it is one a person types (the others are what devbox calls
/// itself, which no help lists). For the test that each has its place.
#[doc(hidden)]
#[must_use]
pub fn every_command() -> Vec<(String, bool)> {
    <Cli as clap::CommandFactory>::command()
        .get_subcommands()
        .map(|command| (command.get_name().to_owned(), !command.is_hide_set()))
        .collect()
}

#[derive(Parser)]
#[command(name = "devbox", version = VERSION, propagate_version = true, disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Set up or rebuild everything on this server
    Up(Box<UpArgs>),
    /// Remove what `devbox up` set up on this server; the devbox's VM stays unless you ask for it to go
    Down {
        /// Show what would be removed and change nothing
        #[arg(long)]
        dry_run: bool,
        /// Do not ask: remove it, and keep the devbox's VM
        #[arg(long)]
        yes: bool,
    },
    /// Install the newest release of devbox, set it up, and go back if that fails
    Update {
        /// Install this release (a tag such as v1.3.0) instead of the newest, or go back to it
        #[arg(long, value_name = "TAG")]
        release: Option<String>,
        /// Show what would be done and change nothing
        #[arg(long)]
        dry_run: bool,
        /// Do not ask before updating
        #[arg(long)]
        yes: bool,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Show the devbox, gateway, routing and health on one screen
    Status {
        /// Print it as JSON
        #[arg(long)]
        json: bool,
        /// Show instead what the gateway decided about sleep and waking in the last 24 hours,
        /// with the reason for each
        #[arg(long)]
        why: bool,
        /// With --why: every decision of the last 24 hours, not only the latest
        #[arg(long, requires = "why")]
        all: bool,
    },
    /// Put the devbox to sleep now, its memory saved; it wakes when you open the editor or a terminal
    Sleep {
        /// Do not ask when an agent is at work or a program runs: sleep anyway
        #[arg(long, conflicts_with = "if_idle")]
        yes: bool,
        /// Sleep only when nothing would stop an idle sleep
        #[arg(long)]
        if_idle: bool,
    },
    /// Run every check and print the fix for each failure
    Doctor {
        /// Print the checks as JSON
        #[arg(long)]
        json: bool,
        /// Then fix what devbox can: at once what loses nothing and needs no decision, and the
        /// rest after a question each; then check again
        #[arg(long, conflicts_with = "json")]
        fix: bool,
    },
    /// Let a phone or a computer in: to the devbox, to this server's shell, or both
    Pair {
        /// What the device may reach: devbox, server or both [asked]
        #[arg(long, value_name = "WHERE", value_parser = parse_reach)]
        to: Option<pair::Reach>,
        /// Which kind of device: phone (or tablet) or computer [asked]
        #[arg(long, value_parser = parse_device)]
        device: Option<pair::Device>,
        /// The name its key gets [default: phone or computer]
        #[arg(long)]
        name: Option<String>,
        /// Print the link and the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// The keys that may log in over SSH, and how SSH stands
    Ssh {
        #[command(subcommand)]
        command: SshCommand,
    },
    /// Where pushes to your phone go: how to subscribe, a test push, a new topic
    Ntfy {
        #[command(subcommand)]
        command: NtfyCommand,
        /// Print it as JSON
        #[arg(long, global = true)]
        json: bool,
    },
    /// What devbox kept before it removed or replaced something, and emptying it
    Archive {
        #[command(subcommand)]
        action: Option<ArchiveCommand>,
        /// Print it as JSON
        #[arg(long)]
        json: bool,
    },
    /// Rotate the password that wakes the devbox
    Password {
        /// Which password to rotate
        which: PasswordKind,
        /// A file with the new password, instead of being asked for it
        #[arg(long, value_name = "FILE")]
        password_file: Option<PathBuf>,
    },
    /// Show every change devbox made here, with what made it and why
    Log {
        /// Only the changes that say this word
        word: Option<String>,
        /// Print them as JSON
        #[arg(long)]
        json: bool,
    },
    /// Clone and update every repository without losing local work
    Sync {
        /// Print progress as one JSON object per line
        #[arg(long)]
        json: bool,
        /// Sync only this repository of the code directory, and clone nothing
        #[arg(long, value_name = "NAME")]
        repo: Option<String>,
        /// List the repositories of the code directory, one per line, and sync nothing
        #[arg(long, conflicts_with = "repo")]
        list: bool,
        /// Put a repository archived from the code directory (in ~/archive) back, and sync nothing
        #[arg(long, value_name = "NAME", conflicts_with_all = ["repo", "list"])]
        restore: Option<String>,
    },
    /// Whether anything runs that should keep it awake
    Busy {
        /// Print it as JSON
        #[arg(long)]
        json: bool,
        /// How long an agent must have done nothing to wait for you: the gateway's sleep.idle,
        /// which it passes, and which the devbox's other commands then use
        #[arg(long, value_name = "SECONDS", hide = true)]
        idle_secs: Option<u64>,
        /// When the gateway puts the devbox to sleep if nothing changes, in Unix seconds, which
        /// `devbox awake` and `status` in the devbox then say
        #[arg(long, value_name = "UNIX_SECONDS", hide = true)]
        sleeps_at: Option<i64>,
        /// The sleep under way, as the gateway sees it: `STEP:MS_SO_FAR[:MS_EXPECTED]`, which
        /// `devbox awake` and `status` in the devbox then say
        #[arg(long, value_name = "STEP:MS", hide = true)]
        sleeping: Option<String>,
    },
    /// What keeps it awake, and how to end it
    Awake {
        #[command(subcommand)]
        action: Option<awake::Action>,
        /// Print one line for each program, for a picker
        #[arg(long, hide = true)]
        lines: bool,
    },
    /// After the devbox wakes: set the clock, then sync the repositories
    Wake {
        /// Print progress as one JSON object per line
        #[arg(long)]
        json: bool,
        /// The right time, in Unix seconds (the gateway sends the server's)
        #[arg(long, value_name = "UNIX SECONDS")]
        now: Option<u64>,
    },
    /// Upgrade packages, code-server and agents, if due
    Maintain {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
        /// Run even when the last maintenance was recent
        #[arg(long)]
        force: bool,
    },
    /// Push agent alerts to your phone (the devbox-alerts service runs this)
    Alerts {
        #[command(subcommand)]
        command: Option<AlertsCommand>,
    },
    /// Remove what closed terminals left, hold shared caches to their limits, and
    /// show what grew outside them
    Clean {
        /// Show what would go and why, and remove nothing
        #[arg(long)]
        dry_run: bool,
        /// The worktrees whose branch is merged or gone and that hold nothing unsaved: list them
        /// and remove them, as a sync does
        #[arg(long)]
        worktrees: bool,
        /// Mark a path as yours: cleanup never lists it or takes it away
        #[arg(long, value_name = "PATH", conflicts_with_all = ["dry_run", "worktrees"])]
        keep: Option<String>,
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
        /// Run as the timer does: nothing when cleanup is switched off
        #[arg(long, hide = true)]
        auto: bool,
        /// Space is tight: halve every limit (the gateway, when the storage pool is nearly full)
        #[arg(long, hide = true)]
        tight: bool,
    },
    /// Bring back what the cleanup took away, by the number its change has in
    /// `devbox log clean`; without a number, list what there is
    Undo {
        /// The number
        number: Option<String>,
    },
    /// What DevRex's own program answers
    #[command(flatten)]
    DevRex(DevRexCommand),
    /// What a terminal's shell and its agents' hooks call
    #[command(hide = true)]
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// How the devbox reaches the gateway at once. The gateway keeps `--wait` waiting;
    /// what asks it for something pokes it
    #[command(hide = true)]
    Nudge {
        /// Wait this many seconds at most for a poke
        #[arg(long, value_name = "SECONDS")]
        wait: Option<u64>,
        /// The poke the gateway was told last: one since answers at once
        #[arg(long, value_name = "STAMP", requires = "wait")]
        after: Option<String>,
        /// Keep the gateway's answer to a sleep the devbox asked for, given on stdin
        #[arg(long, conflicts_with = "wait")]
        answer: bool,
        /// Have every shell of this user that waits at its prompt draw the gateway's notice,
        /// given on stdin: the sleep's warning, that it was kept awake, that its memory is being
        /// saved, that it is awake again
        #[arg(long, conflicts_with_all = ["wait", "answer"])]
        tell: bool,
        /// With --tell: the sleep's step at this moment, kept as `devbox busy --sleeping` keeps it
        #[arg(long, value_name = "STEP:MS[:EXPECT]", requires = "tell")]
        sleeping: Option<String>,
        /// With --tell: the notice is the warning of an idle sleep in this many seconds, counted
        /// down where it is drawn, during which a key in any terminal keeps the devbox awake
        #[arg(long, value_name = "SECONDS", requires = "tell")]
        warning: Option<u64>,
    },
    /// Fetch the kits, install the manifest's tools, and write the machine
    /// instructions, `qa`, the skills and the hooks for every agent
    #[command(hide = true)]
    Agents {
        /// Only take out of the agents' settings the hook entries whose program or script is
        /// gone, which agents fail on at every turn; nothing else is done
        #[arg(long)]
        remove_broken_hooks: bool,
    },
    /// Your dotfiles as devbox reads them
    Dotfiles {
        #[command(subcommand)]
        command: DotfilesCommand,
    },
    /// The Docker socket of each terminal (devbox-docker-proxy.service runs this)
    #[command(hide = true)]
    DockerProxy,
    /// Refresh the developer context for AI agents
    Context {
        /// Commit the context to the dotfiles repository and push it
        #[arg(long)]
        commit: bool,
        /// Do not have Claude Code write the summary
        #[arg(long)]
        no_ai: bool,
        /// Print the files instead of writing them
        #[arg(long)]
        print: bool,
    },
}

#[derive(Subcommand)]
enum DevRexCommand {
    /// Write and change the docs of DevRex
    Doc(Passed),
    /// Ask a question on DevRex, and print the answer
    Ask(Passed),
    /// Show pictures and recordings in this session on DevRex
    Show(Passed),
    /// List, add and remove what DevRex starts at a set time
    Schedule(Passed),
    /// Run a command where it fits: on devbox, or on a machine of GitHub's
    Machine(Passed),
    /// A connection of DevRex's, as an agent's MCP server
    #[command(hide = true)]
    Mcp(Passed),
}

/// What goes to devrexd's program as it was typed.
#[derive(clap::Args)]
struct Passed {
    /// What DevRex is asked: its own `--help` says it in a devbox that has DevRex
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    words: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Subcommand)]
enum SessionCommand {
    /// The variables of this terminal and the hook that draws the gateway's notices, for the
    /// shell to evaluate
    Env,
    /// Has the shell that calls it draw its prompt again: the terminal a row taller, and back
    Redraw {
        /// The shell's process
        shell: u32,
    },
    /// An agent's hook: its JSON on standard input
    Hook {
        /// The agent: claude, codex or opencode
        agent: String,
        /// start or end (its session), working or waiting (what it says it does)
        event: String,
    },
}

#[derive(Subcommand)]
enum AlertsCommand {
    /// Send a test push
    Test,
}

#[derive(Subcommand, Clone, Copy)]
enum NtfyCommand {
    /// How to subscribe your phone
    Show,
    /// Send a test push
    Test,
    /// Make a new topic, for when the old one got out
    Rotate,
}

#[derive(Subcommand)]
enum ArchiveCommand {
    /// Remove what it holds for good, once you type delete
    Clean {
        /// Only what was kept longer ago than this: 30d, 12h, 2w
        #[arg(long, value_name = "AGE", value_parser = older_than)]
        older_than: Option<u64>,
        /// Show what would go, and remove nothing
        #[arg(long)]
        dry_run: bool,
    },
}

/// `--older-than`'s value, in seconds.
fn older_than(text: &str) -> Result<u64, String> {
    devbox_core::archive::age(text).ok_or_else(|| {
        format!("{text} is not an age: a number of hours, days or weeks, as 12h, 30d or 2w")
    })
}

impl ArchiveCommand {
    fn asked(action: Option<&Self>) -> devbox_core::commands::Archive {
        match action {
            None => devbox_core::commands::Archive::List,
            Some(Self::Clean { older_than, dry_run }) => {
                devbox_core::commands::Archive::Clean(devbox_core::archive::Clean {
                    older_than: *older_than,
                    dry_run: *dry_run,
                })
            }
        }
    }
}

#[derive(Subcommand)]
enum SshCommand {
    /// List the keys that are let in, add one or remove one
    Keys {
        #[command(subcommand)]
        action: Option<KeysAction>,
        /// The keys that may reach this server's own shell as host@, a list apart from the devbox's
        #[arg(long, global = true)]
        host: bool,
        /// Print it as JSON
        #[arg(long)]
        json: bool,
    },
    /// Print one block to paste on a computer: it pins the gateway's host key and writes
    /// `Host <name>` into ~/.ssh/config
    Connect {
        /// The name the computer connects with: `ssh <name>`
        #[arg(long, default_value = "devbox")]
        name: String,
        /// The port the router forwards to the gateway's SSH port
        #[arg(long, default_value_t = 22)]
        port: u16,
        /// Print it as JSON
        #[arg(long)]
        json: bool,
    },
    /// The SSH host, the gateway's host key and whether the devbox lets the gateway in
    Status {
        /// Print it as JSON
        #[arg(long)]
        json: bool,
    },
    /// Lift the gateway's SSH ban of an address (`devbox status` lists the banned ones)
    Unban {
        /// The address, like 203.0.113.7
        address: String,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
}

fn parse_reach(given: &str) -> Result<pair::Reach, String> {
    pair::Reach::parse(given)
}

fn parse_device(given: &str) -> Result<pair::Device, String> {
    pair::Device::parse(given)
}

#[derive(Subcommand)]
enum KeysAction {
    /// Let a key in: a public key line, a file that holds one, or - to read it from standard input
    Add {
        /// The key, the file, or - for standard input
        #[arg(allow_hyphen_values = true)]
        key: String,
        /// The computer's name [default: the key's comment]
        #[arg(long)]
        name: Option<String>,
    },
    /// Let a device in: the same as `devbox pair`
    Pair {
        /// The name the key gets [default: phone or computer]
        #[arg(long)]
        name: Option<String>,
    },
    /// Take a key away, by its name or its fingerprint
    Remove {
        /// The name or the fingerprint
        which: String,
        /// Where to take it away from: devbox, server or both [asked when it is in both]
        #[arg(long, value_name = "WHERE", value_parser = parse_reach)]
        from: Option<pair::Reach>,
    },
}

#[allow(clippy::struct_excessive_bools)] // one for each switch of `devbox up`
#[derive(Args)]
struct UpArgs {
    /// The domain: the editor is at code.<domain>, SSH at devbox.<domain>
    #[arg(long)]
    domain: Option<String>,
    /// The editor's host, when it is not code.<domain>
    #[arg(long, value_name = "HOST")]
    code_host: Option<String>,
    /// The SSH host, when it is not devbox.<domain>
    #[arg(long, value_name = "HOST")]
    ssh_host: Option<String>,
    /// The Incus instance [default: devbox]
    #[arg(long, value_name = "NAME")]
    instance: Option<String>,
    /// The devbox's vCPUs, of a new one or the one that is there [default: 3]
    #[arg(long)]
    cpu: Option<u32>,
    /// The devbox's memory, of a new one or the one that is there [default: 5GiB]
    #[arg(long)]
    memory: Option<String>,
    /// The devbox's disk, of a new one or the one that is there: a size, never smaller than it is,
    /// or auto, with which this server's disk is 85% full when the devbox's is [default: 60GiB]
    #[arg(long)]
    disk: Option<String>,
    /// Restart the devbox now for another size, instead of giving it at its next sleep
    #[arg(long)]
    now: bool,
    /// Image of a new devbox's VM [default: images:ubuntu/26.04/cloud]
    #[arg(long)]
    image: Option<String>,
    /// The user in the devbox [default: the user who ran sudo]
    #[arg(long)]
    user: Option<String>,
    /// Your dotfiles repository, cloned into the devbox and applied
    #[arg(long, value_name = "GIT URL")]
    dotfiles: Option<String>,
    /// Idle time before the devbox sleeps [default: 5m]
    #[arg(long, value_name = "DURATION")]
    idle: Option<String>,
    /// Agents not to install (claude, codex, opencode; `none` installs all three again)
    #[arg(long, value_name = "AGENTS", value_delimiter = ',')]
    no_agents: Vec<String>,
    /// How the hosts are routed to the gateway [default: traefik-file]
    #[arg(long)]
    routing: Option<RoutingKind>,
    /// The Traefik dynamic configuration file to write
    #[arg(long, value_name = "PATH")]
    traefik_file: Option<PathBuf>,
    /// What manages this server's firewall [default: found out; moi where moi is installed]
    #[arg(long)]
    firewall: Option<FirewallKind>,
    /// The Uptime Kuma monitor to point at the health URL
    #[arg(long, value_name = "NAME")]
    kuma_monitor: Option<String>,
    /// An Uptime Kuma push monitor's URL, which every update reports to
    #[arg(long, value_name = "URL")]
    kuma_updates_url: Option<String>,
    /// The Docker network Traefik is on [default: the bridge network found on its container]
    #[arg(long, value_name = "NAME")]
    traefik_network: Option<String>,
    /// The ntfy server pushes to your phone go through [default: ntfy.sh]
    #[arg(long, value_name = "URL")]
    ntfy_url: Option<String>,
    /// The ntfy topic [default: a new unguessable one]
    #[arg(long, value_name = "TOPIC")]
    ntfy_topic: Option<String>,
    /// A file with an access token for the ntfy server, when it wants one
    #[arg(long, value_name = "FILE")]
    ntfy_token_file: Option<PathBuf>,
    /// Give the devbox this server's GitHub token: from gh, or from the environment
    #[arg(long, value_name = "SOURCE")]
    github_token_from: Option<TokenSource>,
    /// SSH public keys for a new devbox's user [default: the keys you log in with]
    #[arg(long, value_name = "FILE")]
    ssh_keys: Option<PathBuf>,
    /// A file with the password that wakes the devbox
    #[arg(long, value_name = "FILE")]
    wake_password_file: Option<PathBuf>,
    /// A directory with devbox built for the devbox, instead of a release
    #[arg(long, value_name = "DIR")]
    binaries: Option<PathBuf>,
    /// Leave a sleeping devbox asleep when all it lacks is this server's new release; the gateway
    /// brings that in when it next wakes (what `devbox update` runs)
    #[arg(long, hide = true)]
    keep_asleep: bool,
    /// The release to install, on this server when it has none and in the devbox [default: the newest final release]
    #[arg(long, value_name = "TAG")]
    release: Option<String>,
    /// Stop when devbox is not installed on this server, instead of installing a release
    #[arg(long)]
    no_install: bool,
    /// Install the metrics agent (Beszel's) in the devbox for a hub: the hub's public key, one
    /// `ssh-ed25519 …` line
    #[arg(long, value_name = "PUBLIC KEY", conflicts_with = "no_metrics")]
    metrics_key: Option<String>,
    /// Remove the metrics agent from the devbox
    #[arg(long)]
    no_metrics: bool,
    /// Let the Rex app and `ssh host@<SSH host>` into this server's own shell, through the
    /// gateway, as your user here [default: as it is; off at first]
    #[arg(long, conflicts_with = "no_host_shell")]
    host_shell: bool,
    /// Turn the server's own shell off: the gateway's key leaves your `authorized_keys`
    #[arg(long)]
    no_host_shell: bool,
    /// A public key that may reach this server's shell (repeat for more); a list apart from the
    /// devbox's keys
    #[arg(long, value_name = "PUBLIC KEY")]
    host_shell_key: Vec<String>,
    /// Your user on this server, whom the server's own shell logs in as [default: the user who ran sudo]
    #[arg(long, value_name = "NAME")]
    host_user: Option<String>,
    /// Remove what closed terminals in the devbox left, automatically [default: as it is; on for a new devbox]
    #[arg(long, value_name = "ON|OFF")]
    cleanup: Option<OnOff>,
    /// The port the gateway's SSH server listens on [default: 2222]
    #[arg(long, value_name = "PORT")]
    ssh_port: Option<u16>,
    /// The port the gateway's HTTP listener takes [default: 8080]
    #[arg(long, value_name = "PORT")]
    http_port: Option<u16>,
    /// Show what would change and change nothing
    #[arg(long)]
    dry_run: bool,
    /// Ask nothing: apply the plan with what the flags and the last run say
    #[arg(long)]
    yes: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum RoutingKind {
    /// Write a Traefik dynamic configuration file
    TraefikFile,
    /// Route the hosts yourself
    None,
}

#[derive(Clone, Copy, ValueEnum)]
enum FirewallKind {
    Ufw,
    Nftables,
    Moi,
    /// Leave the firewall alone and say what to allow
    None,
}

#[derive(Clone, Copy, ValueEnum)]
enum TokenSource {
    Gh,
    Env,
}

#[derive(Clone, Copy, ValueEnum)]
enum PasswordKind {
    /// The password that wakes the devbox
    Wake,
}

#[derive(Subcommand)]
enum DotfilesCommand {
    /// Check dotfiles: the manifest, the paths it names, the files' syntax, credentials, the
    /// kits; exits 1 when something is wrong, so it can be a pre-push hook
    Check {
        /// The dotfiles; the current directory when it has a devbox.toml, else ~/dotfiles
        dir: Option<PathBuf>,
        /// Also run the install script twice in a throwaway home (slow: it really installs)
        #[arg(long)]
        deep: bool,
        /// Do not fetch the kits to check them
        #[arg(long)]
        offline: bool,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Bring ~/dotfiles up to date alone, as a sync does; `devbox up` runs it before it applies
    /// them. Exits 1 when they could not be updated, and says why
    #[command(hide = true)]
    Pull,
}

impl Command {
    /// The command as it was typed, without its values: `devbox up`, `devbox ssh keys add`.
    fn typed(&self) -> String {
        let words = match self {
            Self::Up(_) => "up",
            Self::Down { .. } => "down",
            Self::Update { .. } => "update",
            Self::Sync { .. } => "sync",
            Self::Pair { .. } => "pair",
            Self::Password { .. } => "password",
            Self::Ntfy { command: NtfyCommand::Rotate, .. } => "ntfy rotate",
            Self::Ssh {
                command: SshCommand::Keys { action: Some(KeysAction::Add { .. }), .. },
            } => "ssh keys add",
            Self::Ssh {
                command: SshCommand::Keys { action: Some(KeysAction::Remove { .. }), .. },
            } => "ssh keys remove",
            Self::Ssh { command: SshCommand::Unban { .. } } => "ssh unban",
            Self::Doctor { fix: true, .. } => "doctor --fix",
            Self::Sleep { .. } => "sleep",
            Self::Archive { action: Some(ArchiveCommand::Clean { .. }), .. } => "archive clean",
            Self::Archive { .. } => "archive",
            _ => "",
        };
        if words.is_empty() { "devbox".to_owned() } else { format!("devbox {words}") }
    }

    /// The most this command takes from its standard input, for a command that is given its
    /// input there: an agent's hook its session, the gateway's commands what they say. This is
    /// the one list: [`run`] reads the input for these and for nothing else, and gives it on as
    /// `System::stdin`, which is the only place a command reads it from. `ssh keys add -` is not
    /// here: it reads a key a person pastes, from the terminal, as a file.
    fn input(&self) -> Option<u64> {
        match self {
            Self::Session { command: SessionCommand::Hook { .. } } => Some(1 << 20),
            Self::Nudge { answer: true, .. } | Self::Nudge { tell: true, .. } => Some(64 << 10),
            _ => None,
        }
    }

    /// The command as one activity on a terminal: what it is doing and why it takes a while,
    /// shown when it runs for more than a moment. `None` for a command that is quick, that
    /// keeps the terminal for itself, or whose output a program reads line by line.
    fn activity(&self) -> Option<(&'static str, Option<&'static str>)> {
        // The host commands' are the ones an embedder shows too.
        let host = |name: &str| commands::host_command(name).and_then(|command| command.activity);
        Some(match self {
            Self::Up(_) => return host("up"),
            Self::Down { .. } => return host("down"),
            Self::Update { .. } => return host("update"),
            Self::Status { .. } => return host("status"),
            Self::Doctor { .. } => return host("doctor"),
            Self::Ntfy { .. } => return host("ntfy"),
            Self::Sync { list: false, .. } => ("Syncing repositories", None),
            Self::Context { print: false, .. } => ("Writing the context", None),
            Self::Wake { .. } => {
                ("Waking up", Some("Fixing the clock after sleep, then syncing your repositories"))
            }
            Self::Maintain { .. } => ("Maintaining the devbox", None),
            Self::Dotfiles {
                command: DotfilesCommand::Check { json: false, offline, deep, .. },
            } if !offline || *deep => (
                "Checking the dotfiles",
                Some("Fetching each kit, and with --deep running the install script twice"),
            ),
            Self::Clean { json: false, keep: None, dry_run: true, .. } => (
                "Looking at what closed terminals left",
                Some("Measuring what sessions hold and what grew; a large directory takes a while"),
            ),
            Self::Clean { json: false, keep: None, .. } => (
                "Cleaning up after closed terminals",
                Some("Measuring what sessions hold and what grew; a large directory takes a while"),
            ),
            Self::Awake { action: Some(awake::Action::Stop { .. }), .. } => (
                "Stopping",
                Some("Asking the program to end, and ending it after five seconds if it has not"),
            ),
            // `ssh` reads keys from the terminal and has a task of its own where it waits; so does
            // `sleep`, after its question.
            Self::Ssh { .. }
            | Self::Sleep { .. }
            | Self::Archive { .. }
            | Self::Pair { .. }
            | Self::Password { .. }
            | Self::Sync { .. }
            | Self::Context { .. }
            | Self::Busy { .. }
            | Self::Clean { .. }
            | Self::Undo { .. }
            | Self::Log { .. }
            | Self::Session { .. }
            | Self::Nudge { .. }
            | Self::Agents { .. }
            | Self::Dotfiles { .. }
            | Self::DockerProxy
            | Self::DevRex(_)
            | Self::Awake { action: None | Some(awake::Action::Keep { .. }), .. }
            | Self::Alerts { .. } => return None,
        })
    }
}

/// Exit code of a command that could not do its work at all.
pub const EXIT_FAILED: u8 = 2;

/// The version of the lines `devbox sync --json` prints.
const SYNC_PROGRESS_VERSION: i64 = 1;

/// One line of `devbox sync --json`: `start` carries `total`; `begin` carries `name`; `repo`
/// carries `name`, `status` and `detail`; `done` ends the run. Keys in alphabetical order.
fn progress(event: &Event) -> Value {
    let mut line = Map::new();
    let kind = match event {
        Event::Start { local, new } => {
            line.insert("total".to_owned(), Value::from(local + new));
            "start"
        }
        Event::Begin(name) => {
            line.insert("name".to_owned(), Value::from(name.as_str()));
            "begin"
        }
        Event::Repo(result) => {
            line.insert("detail".to_owned(), Value::from(result.detail.as_str()));
            line.insert("name".to_owned(), Value::from(result.name.as_str()));
            line.insert("status".to_owned(), Value::from(result.status.as_str()));
            "repo"
        }
        Event::Done => "done",
    };
    line.insert("type".to_owned(), Value::from(kind));
    line.insert("v".to_owned(), Value::from(SYNC_PROGRESS_VERSION));
    Value::Object(line)
}

/// Prints one step of a sync: a JSON line, or a line for people.
fn print_event(event: &Event, json: bool, code_dir: &str, stdout: &mut dyn Write) {
    // Whoever reads the output may stop reading; the sync goes on and the log has it all.
    let _ = if json {
        match serde_json::to_string(&progress(event)) {
            Ok(line) => writeln!(stdout, "{line}"),
            Err(_) => Ok(()),
        }
    } else {
        match event {
            Event::Start { local, new } => {
                let repos = if *local == 1 {
                    "1 repository".to_owned()
                } else {
                    format!("{local} repositories")
                };
                let cloning = if *new > 0 { format!(", cloning {new}") } else { String::new() };
                writeln!(stdout, "Syncing {repos} in {code_dir}{cloning}")
            }
            Event::Repo(result) => {
                let icon = match result.status {
                    SyncStatus::Updated | SyncStatus::Cloned => '↓',
                    SyncStatus::Conflict => '⚠',
                    SyncStatus::Error => '✕',
                    SyncStatus::Current => '✓',
                    SyncStatus::Skipped => '·',
                };
                let line = format!("  {icon} {:<30} {}", result.name, result.detail);
                writeln!(stdout, "{}", ui::current().highlight(&line))
            }
            Event::Begin(_) | Event::Done => Ok(()),
        }
    };
    let _ = stdout.flush();
}

/// The live progress of a sync on a terminal: a bar over the repositories, the one being
/// synced, the time left at the rate so far. Nothing when the terminal shows nothing live.
struct SyncBar {
    task: Option<ui::Task>,
    tally: devbox_sync::Tally,
}

impl SyncBar {
    fn new() -> Self {
        Self { task: None, tally: devbox_sync::Tally::default() }
    }

    fn see(&mut self, event: &Event) {
        let counted = self.tally.see(event);
        let (done, total) = (as_u64(self.tally.done), as_u64(self.tally.total));
        match event {
            Event::Start { .. } => {
                let task = ui::current().task("Syncing repositories").explain(
                    "Fetching every repository and fast-forwarding the clean ones; local changes are never touched",
                );
                task.count(0, total);
                self.task = Some(task);
            }
            Event::Begin(name) => {
                if let Some(task) = &self.task {
                    task.say(&format!("fetching {name}"));
                }
            }
            Event::Repo(_) => {
                if let (true, Some(task)) = (counted, &self.task) {
                    task.count(done, total);
                }
            }
            Event::Done => {
                if let Some(task) = self.task.take() {
                    task.done(Some(&format!("{done} of {total}")));
                }
            }
        }
    }
}

fn as_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Runs a sync while holding the lock, keeping its results for a `devbox wake` that waits.
fn locked_sync(
    system: &dyn System,
    options: &devbox_sync::Options,
    report: &mut dyn FnMut(&Event),
) -> Result<(Vec<devbox_sync::RepoResult>, Vec<String>), devbox_sync::Error> {
    let _lock = wake::SyncLock::take(system, &options.state_dir);
    let results = match devbox_sync::sync(system, options, report) {
        Ok(results) => results,
        Err(error) => {
            if options.only.is_none() {
                wake::save_failure(system, &options.state_dir, &error.to_string());
            }
            return Err(error);
        }
    };
    let mut said = Vec::new();
    if options.only.is_none() {
        wake::save_results(system, &options.state_dir, &results);
        // What GitHub deleted goes by itself, with nobody asked, while the lock is held:
        // a repository it no longer has to the archive, and every branch it deleted.
        if !devbox_core::sessions::switched_off(system, &options.home) {
            let mut cleaned = cleanup::Cleaned::default();
            cleanup::repositories(system, options, &results, &mut cleaned);
            gone::clean(system, options, &mut cleaned);
            said = cleaned.finish(system, &options.state_dir, "sync");
        }
    }
    Ok((results, said))
}

/// `devbox sync`: every repository current, or exactly as it was. Repositories that could not
/// be synced are reported, not failures of the command.
fn sync(
    system: &dyn System,
    json: bool,
    repo: Option<String>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let mut options = devbox_sync::Options::from_env(system);
    options.only = repo;
    let code_dir = options.code_dir.display().to_string();
    let mut bar = SyncBar::new();
    let mut report = |event: &Event| {
        bar.see(event);
        print_event(event, json, &code_dir, stdout);
    };
    match locked_sync(system, &options, &mut report) {
        Ok((_, cleaned)) => {
            // The cleanup's one line, and what stays or failed: `--json` is the events alone.
            if !json {
                for line in cleaned {
                    let _ = writeln!(stdout, "{line}");
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            let _ = writeln!(stderr, "devbox sync: {error}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// `devbox sync --restore NAME`: a repository archived from the code directory goes back to it.
fn restore_repo(
    system: &dyn System,
    name: &str,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let options = devbox_sync::Options::from_env(system);
    let (from, to) = (home(system).join("archive").join(name), options.code_dir.join(name));
    if name.contains('/') || !system.exists(&from) {
        let _ =
            writeln!(stderr, "devbox sync: {} is not there: nothing to put back", from.display());
        return ExitCode::from(EXIT_FAILED);
    }
    if system.exists(&to) {
        let _ =
            writeln!(stderr, "devbox sync: {} is there already: nothing was moved", to.display());
        return ExitCode::from(EXIT_FAILED);
    }
    let (from_text, to_text) = (from.display().to_string(), to.display().to_string());
    let moved = system
        .run(&devbox_core::system::Command::new("mv", [from_text.as_str(), to_text.as_str()]))
        .is_ok_and(|output| output.success());
    if !moved {
        let _ = writeln!(stderr, "devbox sync: could not move {from_text} to {to_text}");
        return ExitCode::from(EXIT_FAILED);
    }
    let change = devbox_core::talk::Change::new(
        devbox_core::talk::Place::Devbox,
        format!("~/code/{name}"),
        format!("you put it back with `devbox sync --restore {name}`"),
    )
    .before(from_text)
    .after(to_text.clone())
    .undo("none needed: sync leaves it where it is from now on");
    // Kept, as `devbox clean --keep` writes it: the next sync would archive it again.
    cleanup::keep(system, &home(system), &to_text);
    let _ = kept::keep(system, &options.state_dir.join(kept::FILE), &[change]);
    let _ = writeln!(stdout, "✓ {name} is back in {to_text}");
    ExitCode::SUCCESS
}

/// `devbox sync --list`: the repositories of the code directory, for the Rex actions.
fn list_repos(
    system: &dyn System,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let options = devbox_sync::Options::from_env(system);
    let names = match system.read_dir(&options.code_dir) {
        Ok(names) => names,
        Err(error) => {
            let _ = writeln!(stderr, "devbox sync: {}: {error}", options.code_dir.display());
            return ExitCode::from(EXIT_FAILED);
        }
    };
    let repos: Vec<String> = names
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .filter(|name| system.exists(&options.code_dir.join(name).join(".git")))
        .collect();
    let _ = if json {
        let list: Vec<Value> = repos
            .iter()
            .map(|name| serde_json::json!({"name": name, "path": options.code_dir.join(name).display().to_string()}))
            .collect();
        writeln!(stdout, "{}", serde_json::json!({"repos": list, "v": SYNC_PROGRESS_VERSION}))
    } else {
        repos.iter().try_for_each(|name| writeln!(stdout, "{name}"))
    };
    ExitCode::SUCCESS
}

/// The user's home, from `HOME`.
fn home(system: &dyn System) -> PathBuf {
    PathBuf::from(system.env("HOME").filter(|h| !h.is_empty()).unwrap_or_else(|| "/".to_owned()))
}

/// The dotfiles' checkout: `~/dotfiles`, or where `DEVBOX_DOTFILES` says.
fn dotfiles_dir(system: &dyn System) -> PathBuf {
    system
        .env("DEVBOX_DOTFILES")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home(system).join("dotfiles"), PathBuf::from)
}

/// The dotfiles manifest's settings, or the defaults when there is none. A manifest that cannot
/// be read is said on `stderr` and the defaults are used: nothing in the devbox stops for it.
fn manifest(system: &dyn System, stderr: &mut dyn Write) -> devbox_core::config::DotfilesManifest {
    let text = system
        .read(&dotfiles_dir(system).join("devbox.toml"))
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let text = match text {
        Ok(text) => text,
        Err(_) => "version = 1\n".to_owned(),
    };
    match devbox_core::config::dotfiles_manifest("devbox.toml", &text) {
        Ok(parsed) => parsed.value,
        Err(error) => {
            let _ = writeln!(stderr, "devbox: {error}; using the defaults");
            #[allow(clippy::expect_used)]
            devbox_core::config::dotfiles_manifest("devbox.toml", "version = 1\n")
                .expect("the defaults are valid")
                .value
        }
    }
}

/// Whether this is the devbox: the program that does devbox's work as root there is installed, and
/// the server's config is not.
fn in_vm(system: &dyn System) -> bool {
    system.exists(std::path::Path::new(maintain::ROOT))
        && !system.exists(&Paths::from_env(system).etc.join("devbox.toml"))
}

/// Where this runs, which decides what the help lists and what is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Here {
    /// The devbox ([`in_vm`]).
    Devbox,
    /// A server devbox is set up on: its config is there.
    Server,
    /// Neither says so: a server before its first `devbox up`, or a computer with a checkout of
    /// the dotfiles. The help is the server's, and nothing is refused.
    Unknown,
}

impl Here {
    fn of(system: &dyn System) -> Self {
        if in_vm(system) {
            Self::Devbox
        } else if system.exists(&Paths::from_env(system).etc.join("devbox.toml")) {
            Self::Server
        } else {
            Self::Unknown
        }
    }

    /// Whether the help lists the command here: it runs here.
    fn lists(self, name: &str) -> bool {
        match self {
            Self::Devbox => commands::DEVBOX_COMMANDS.contains(&name),
            Self::Server | Self::Unknown => commands::host_command(name).is_some(),
        }
    }

    /// What to do instead when the command runs only in the other place; `None` when it runs
    /// here. What devbox calls itself (`devbox session`) is on neither list, and never refused.
    fn elsewhere(self, name: &str) -> Option<String> {
        if self.lists(name) {
            return None;
        }
        match self {
            Self::Devbox => commands::host_command(name).map(|_| {
                format!("`devbox {name}` runs on the server, not in the devbox: type it there")
            }),
            Self::Server => commands::DEVBOX_COMMANDS.contains(&name).then(|| {
                format!("`devbox {name}` runs in the devbox, not on the server: `ssh devbox`, then type it there")
            }),
            Self::Unknown => None,
        }
    }
}

/// The command line as its help says it `here`: every command that runs here, and no other. The
/// rest still parses, so that it can be told where it runs, and its own `--help` answers.
fn command_line(here: Here) -> clap::Command {
    let line = <Cli as clap::CommandFactory>::command().mut_subcommands(|command| {
        let hidden = command.is_hide_set() || !here.lists(command.get_name());
        let status = here == Here::Devbox && command.get_name() == "status";
        let command = command.hide(hidden);
        if status {
            command.about(
                "Show the devbox's versions, its last sync and maintenance, and what keeps it awake",
            )
        } else {
            command
        }
    });
    line.after_help(match here {
        Here::Devbox => {
            "These are the devbox's commands. `devbox --help` on the server lists the server's."
        }
        Here::Server | Here::Unknown => {
            "These are the server's commands. `devbox --help` in the devbox lists the devbox's."
        }
    })
}

/// `devbox archive` in the devbox: `~/archive` and the dotfiles' archives; `archive clean` empties
/// it once `delete` is typed, each removal a change in `devbox log`.
fn vm_archive(
    system: &dyn System,
    what: commands::Archive,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let entries = devbox_core::archive::in_vm(system, &home(system));
    match what {
        commands::Archive::List if json => {
            let _ = writeln!(stdout, "{:#}", devbox_core::archive::json(&entries));
        }
        commands::Archive::List => {
            let zone = devbox_core::zone::Zone::load(system);
            let now = devbox_core::time::now_secs(system);
            let _ =
                write!(stdout, "{}", devbox_core::archive::list(&entries, &zone, now, "devbox"));
        }
        commands::Archive::Clean(asked) => {
            let owner = terminal::Owner::new(system);
            devbox_core::archive::clean(
                system,
                &entries,
                asked,
                (devbox_core::talk::Place::Devbox, "devbox"),
                &owner,
                stdout,
            );
            let state_dir = devbox_sync::Options::from_env(system).state_dir;
            terminal::finish(&owner, &state_dir.join(kept::FILE), false, stdout, stderr);
        }
    }
    ExitCode::SUCCESS
}

/// `devbox status` in the devbox: versions, the last sync and maintenance, what keeps it awake.
#[allow(clippy::too_many_lines)] // one screen, line by line
fn vm_status(
    system: &dyn System,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    // Times are the VM's local time, with its zone (the host's, which `devbox up` gives it).
    let zone = devbox_core::zone::Zone::load(system);
    let package = |name: &str| {
        let command =
            devbox_core::system::Command::new("dpkg-query", ["-W", "-f=${Version}", name]);
        system
            .run(&command)
            .ok()
            .filter(devbox_core::system::Output::success)
            .map(|o| o.text().trim().to_owned())
    };
    let rex_answers = system
        .run(&devbox_core::system::Command::new("rex", ["server", "status"]))
        .is_ok_and(|o| o.success());
    let results = wake::last_results(system, &state_dir);
    let synced = wake::last_sync_at(system, &state_dir);
    let maintenance: Option<Value> = system
        .read(&state_dir.join("maintain.json"))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok());
    let manifested = manifest(system, stderr);
    let (idle, every) = (
        manifested.idle,
        devbox_core::config::duration(&manifested.maintain.every)
            .unwrap_or(std::time::Duration::from_hours(24)),
    );
    let found = match busy::check(system, &busy_options(system, idle.clone())) {
        Ok(found) => found,
        Err(error) => {
            let _ = writeln!(stderr, "devbox: can't tell what runs: {error}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    // A closed terminal's programs that stop at a time: shown before they do.
    let stopping = leftovers::due(system, &home(system), &found, idle.leftovers_for());
    let wall_now = system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let at = |secs: u64| zone.near(i64::try_from(secs).unwrap_or(0), wall_now);
    let count = |status: SyncStatus| results.iter().filter(|r| r.status == status).count();
    let (sync_tried, sync_ok_at, sync_error) = wake::last_outcome(system, &state_dir);
    let cleanup = devbox_core::sessions::last_report(system, &home(system));
    let ready = devbox_core::sessions::ready_worktrees(system, &home(system).join("code"));
    let dotfiles = dotfiles_state(system);
    // GitHub's allowance, as the last sync saw it, only while less than a tenth is left and
    // until it is whole again: agents polling CI use it up, and then a sync cannot look.
    let now = system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let low =
        devbox_sync::rate_limit(system, &state_dir).filter(|rate| rate.low() && rate.reset > now);
    if json {
        let mut value = serde_json::json!({
            "busy": found.json(),
            "maintain": maintenance,
            "sync": {
                "conflicts": count(SyncStatus::Conflict),
                "errors": count(SyncStatus::Error),
                "finished_at": synced,
                "repos": results.len(),
            },
            "v": 1,
            "versions": {
                "code-server": package("code-server"),
                "devbox": VERSION,
                "rex": package("rex"),
            },
            "rex_server": rex_answers,
        });
        if let Some((total, free)) = devbox_core::sessions::disk(system) {
            value["disk"] = serde_json::json!({"total": total, "free": free});
        }
        add_cleanup(&mut value, (sync_error.as_deref(), sync_ok_at), cleanup.as_ref(), &ready);
        leftovers::into_json(&mut value, &stopping, Vec::new());
        add_dotfiles(&mut value, &dotfiles);
        if let Some(rate) = low {
            value["github"] = serde_json::json!({"limit": rate.limit, "remaining": rate.remaining, "reset": rate.reset});
        }
        let _ = writeln!(stdout, "{value}");
        return ExitCode::SUCCESS;
    }
    let none = || "not installed".to_owned();
    let mut text = format!("devbox {VERSION}, in the devbox\n");
    let rex = package("rex").map_or_else(none, |v| {
        format!(
            "{v} ({})",
            if rex_answers { "the server answers" } else { "the server does not answer" }
        )
    });
    let _ = writeln!(text, "  rex           {rex}");
    let _ = writeln!(text, "  code-server   {}", package("code-server").unwrap_or_else(none));
    if let Some(line) =
        devbox_core::sessions::disk(system).map(|(t, f)| devbox_core::sessions::disk_line(t, f))
    {
        let _ = writeln!(text, "  disk          {line}");
    }
    let sync_line = match synced {
        None => "never".to_owned(),
        Some(secs) => {
            let mut line = format!("{} · {} repositories", at(secs), results.len());
            for (n, what) in
                [(count(SyncStatus::Conflict), "conflict"), (count(SyncStatus::Error), "error")]
            {
                if n > 0 {
                    let _ = write!(line, ", {n} {what}{}", if n == 1 { "" } else { "s" });
                }
            }
            line
        }
    };
    let sync_line = match (sync_error.as_deref(), sync_tried) {
        (Some(error), Some(tried)) => with_failure(at(tried), Some(error), sync_ok_at.map(at)),
        _ => sync_line,
    };
    let _ = writeln!(text, "  last sync     {sync_line}");
    if let Some(rate) = low {
        let _ = writeln!(text, "  GitHub API    {}", rate.sentence(&zone));
    }
    let maintained = maintenance.as_ref().and_then(|m| maintenance_line(m, every, &at));
    let _ = writeln!(text, "  maintenance   {}", maintained.unwrap_or_else(|| "never".to_owned()));
    let awake = if found.busy {
        found.human().lines().map(|l| l.trim_start_matches("busy: ")).collect::<Vec<_>>().join("; ")
    } else {
        format!("nothing keeps it awake: {}", idle_sentence(system, &state_dir, &found).trim_end())
    };
    let _ = writeln!(text, "  activity      {awake}");
    for line in leftovers::human(system, &stopping).lines() {
        let _ = writeln!(text, "  leftover      {line}");
    }
    for line in leftovers::staying(system, &home(system), &found, idle.leftovers_for()) {
        let _ = writeln!(text, "  leftover      {line}");
    }
    for line in cleanup_lines(cleanup.as_ref(), &ready, &zone, wall_now) {
        let _ = writeln!(text, "  {line}");
    }
    // The last cleanup that took something away, in its one line.
    if let Some((time, line)) = cleanup::last(system, &state_dir) {
        let _ = writeln!(
            text,
            "  cleanup       {}: {line}; `devbox log clean` lists them",
            zone.localize(&time, wall_now)
        );
    }
    text.push_str(&dotfiles_lines(&dotfiles, &zone, wall_now));
    let archive = devbox_core::archive::in_vm(system, &home(system));
    if let Some(line) = devbox_core::archive::status_line(&archive, "devbox") {
        let _ = writeln!(text, "  archive       {line}");
    }
    let _ = write!(stdout, "{text}");
    ExitCode::SUCCESS
}

/// `status`'s maintenance line: when it last ran, and what failed in it, by name, with when it is
/// tried again (the next maintenance is due `every` after the last; a sleep runs it when it is).
fn maintenance_line(m: &Value, every: Duration, at: &dyn Fn(u64) -> String) -> Option<String> {
    let finished = m.get("finished_at")?.as_u64()?;
    if m.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        return Some(format!("{} · ok", at(finished)));
    }
    let failed: Vec<String> = m["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| step["ok"] == Value::Bool(false))
        .map(|step| {
            format!(
                "{} failed: {}",
                step["name"].as_str().unwrap_or("a step"),
                step["detail"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let what = if failed.is_empty() { "a step failed".to_owned() } else { failed.join("; ") };
    Some(format!(
        "{} · {what}. Tried again from {}, at the next maintenance",
        at(finished),
        at(finished + every.as_secs())
    ))
}

/// What `status` in the devbox says of the dotfiles: the kits as the last apply left them, the
/// problems the last check found, and what a sync kept from `~/dotfiles` in the last 30 days.
struct DotfilesState {
    kits: Vec<Value>,
    problems: Vec<String>,
    kept: Vec<String>,
}

fn dotfiles_state(system: &dyn System) -> DotfilesState {
    let home = home(system);
    let read = |path: &str| {
        system.read(&home.join(path)).map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    let problems = read(devbox_core::dotfiles::CHECK_STATE)
        .map_or_else(|_| Vec::new(), |text| text.lines().map(str::to_owned).collect());
    let kept = read(devbox_core::dotfiles::KEPT)
        .map_or_else(|_| Vec::new(), |text| devbox_core::dotfiles::kept_lines(&text));
    DotfilesState { kits: devbox_core::kits::read_state(system, &home), problems, kept }
}

/// What `status --json` in the devbox has of the kits and the dotfiles: only with kits, problems or
/// something kept, so that a devbox without them prints none of these keys.
fn add_dotfiles(value: &mut Value, state: &DotfilesState) {
    if !state.kits.is_empty() {
        value["kits"] = Value::Array(state.kits.clone());
    }
    if !state.problems.is_empty() {
        value["dotfiles"]["problems"] = serde_json::json!(state.problems);
    }
    if !state.kept.is_empty() {
        value["dotfiles"]["kept"] = serde_json::json!(state.kept);
    }
}

/// The lines `status` has for the kits and the dotfiles, only for what there is.
fn dotfiles_lines(state: &DotfilesState, zone: &devbox_core::zone::Zone, now: i64) -> String {
    let (kits, problems) = (&state.kits, &state.problems);
    let mut text = String::new();
    for (i, kit) in kits.iter().enumerate() {
        let label = if i == 0 { "kits" } else { "" };
        let _ = writeln!(text, "  {label:<14}{}", devbox_core::kits::line(kit));
    }
    if let Some(first) = problems.first() {
        let more = match problems.len() {
            1 => String::new(),
            n => format!(" (and {} more)", n - 1),
        };
        let _ = writeln!(text, "  dotfiles      ✗ {first}{more}: devbox dotfiles check");
    }
    // The latest of what syncs kept, and how many there are: each is one more of the same.
    if let Some(line) = devbox_core::dotfiles::kept_summary(&state.kept, zone, now) {
        let label = if problems.is_empty() { "dotfiles" } else { "" };
        let _ = writeln!(text, "  {label:<14}{line}");
    }
    text
}

/// The last sync's line when it failed: when it was tried, why, and the last success.
fn with_failure(line: String, error: Option<&str>, last_ok: Option<String>) -> String {
    match error {
        None => line,
        Some(error) => format!(
            "{line} · failed: {} (last success {})",
            error.lines().next().unwrap_or_default(),
            last_ok.unwrap_or_else(|| "never".to_owned())
        ),
    }
}

/// What `status --json` in the devbox has of the sync's failure and the cleanup: only what there is,
/// so that a devbox without any of it prints none of these keys.
fn add_cleanup(
    value: &mut Value,
    sync: (Option<&str>, Option<u64>),
    cleanup: Option<&Value>,
    ready: &[devbox_core::sessions::Worktree],
) {
    if let Some(error) = sync.0 {
        value["sync"]["error"] = Value::from(error);
        value["sync"]["ok_at"] = serde_json::json!(sync.1);
    }
    if let Some(cleanup) = cleanup {
        value["cleanup"] = cleanup.clone();
    }
    if !ready.is_empty() {
        value["worktrees"] = serde_json::json!(ready);
    }
}

/// The lines `status` has for the cleanup in the devbox, only for what is worth saying.
fn cleanup_lines(
    report: Option<&Value>,
    ready: &[devbox_core::sessions::Worktree],
    zone: &devbox_core::zone::Zone,
    now: i64,
) -> Vec<String> {
    use devbox_core::pool::gib;
    let mut lines = Vec::new();
    if let Some(report) = report {
        let sessions = report["sessions"].as_array().cloned().unwrap_or_default();
        let open: Vec<&Value> = sessions.iter().filter(|s| s["state"] != "cleaned").collect();
        let holds: u64 = open.iter().filter_map(|s| s["holds"].as_u64()).sum();
        let freed = report["freed"].as_u64().unwrap_or(0);
        if holds > 0 || freed > 0 {
            let mut line = format!("sessions      {} open, taking {}", open.len(), gib(holds));
            if freed > 0 {
                let when =
                    zone.near(i64::try_from(report["at"].as_u64().unwrap_or(0)).unwrap_or(0), now);
                let _ = write!(line, "; freed {} at {when}", gib(freed));
            }
            lines.push(line);
        }
        for cap in report["caps"].as_array().into_iter().flatten() {
            let (Some(used), Some(limit)) = (cap["used"].as_u64(), cap["limit"].as_u64()) else {
                continue;
            };
            if cap["name"] != "var-tmp" && used > limit {
                let why = cap["skipped"]
                    .as_str()
                    .map_or_else(String::new, |w| format!(", not pruned: {w}"));
                lines.push(format!(
                    "limit         {} takes {} of {}{why}",
                    cap["name"].as_str().unwrap_or_default(),
                    gib(used),
                    gib(limit)
                ));
            }
        }
        let drift = report["drift"]["items"].as_array().map_or(0, Vec::len);
        if drift > 0 {
            lines.push(format!(
                "outside       {drift} {} grew by {} outside cleanup and its limits: `devbox clean --dry-run` lists them",
                if drift == 1 { "place" } else { "places" },
                gib(report["drift"]["grown"].as_u64().unwrap_or(0))
            ));
        }
        for problem in report["problems"].as_array().into_iter().flatten().filter_map(Value::as_str)
        {
            lines.push(format!("cleanup       {problem}"));
        }
    }
    if !ready.is_empty() {
        let bytes: u64 = ready.iter().map(|w| w.bytes).sum();
        lines.push(format!(
            "worktrees     {} ready to go, {}: devbox clean --worktrees",
            ready.len(),
            gib(bytes)
        ));
    }
    lines
}

/// `/proc`, or `DEVBOX_PROC` (for measuring on a machine that is not a devbox).
fn proc_dir(system: &dyn System) -> PathBuf {
    system
        .env("DEVBOX_PROC")
        .filter(|p| !p.is_empty())
        .map_or_else(|| PathBuf::from("/proc"), PathBuf::from)
}

fn busy_options(system: &dyn System, idle: devbox_core::config::DotfilesIdle) -> busy::Options {
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    // The gateway's sleep.idle, as it last passed it to `devbox busy`.
    let sleep_idle_secs = system
        .read(&state_dir.join(SLEEP_IDLE_FILE))
        .ok()
        .and_then(|data| String::from_utf8_lossy(&data).trim().parse().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(busy::SLEEP_IDLE_SECS);
    busy::Options {
        proc: proc_dir(system),
        state_dir,
        home: system.env("HOME").unwrap_or_default().trim_end_matches('/').to_owned(),
        idle,
        sleep_idle_secs,
    }
}

/// Where the devbox keeps when the gateway puts it to sleep if nothing changes (Unix seconds), as
/// `devbox busy --sleeps-at` last said; absent when the gateway did not say (sleep is off, or
/// something keeps the devbox awake).
const SLEEPS_AT_FILE: &str = "sleeps-at";

/// Keeps what the gateway said of when the devbox sleeps, for `awake` and `status` in the devbox.
fn keep_sleeps_at(system: &dyn System, state_dir: &std::path::Path, at: Option<i64>) {
    let path = state_dir.join(SLEEPS_AT_FILE);
    match at {
        Some(at) => {
            let _ = system.create_dir_all(state_dir, 0o755);
            let _ = system.write(&path, format!("{at}\n").as_bytes(), 0o644);
        }
        None => {
            let _ = system.remove_file(&path);
        }
    }
}

/// Where the devbox keeps the sleep under way, as `devbox busy --sleeping` last said it: when it was
/// said (Unix seconds), the step, its ms so far and the ms expected, tab-separated.
const SLEEPING_FILE: &str = "sleeping";

/// How long what the gateway said of a sleep under way holds: it asks again every few seconds,
/// and a devbox back from the sleep finds its clock well past this.
const SLEEPING_HOLDS: i64 = 60;

/// Keeps the sleep under way that the gateway said, or forgets it when it said none.
fn keep_sleeping(system: &dyn System, said: Option<&str>) {
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    let path = state_dir.join(SLEEPING_FILE);
    let parsed = said.and_then(|said| {
        let mut parts = said.split(':');
        let step = parts.next().filter(|step| !step.is_empty())?;
        let took: u64 = parts.next()?.parse().ok()?;
        let expect = parts.next().and_then(|ms| ms.parse::<u64>().ok()).unwrap_or(0);
        // How long the whole sleep has run; a gateway from before it said gives the step's.
        let whole = parts.next().and_then(|ms| ms.parse::<u64>().ok()).unwrap_or(took);
        Some(format!("{}\t{step}\t{took}\t{expect}\t{whole}\n", unix_now(system)))
    });
    match parsed {
        Some(line) => {
            let _ = system.create_dir_all(&state_dir, 0o755);
            let _ = system.write(&path, line.as_bytes(), 0o644);
        }
        None => {
            let _ = system.remove_file(&path);
        }
    }
}

/// At a look of the gateway's during a save, the shells that say how long it has left say it as
/// of now.
fn count_the_save(system: &dyn System) {
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    if let Some((took, Some(expect))) = saving_now(system, &state_dir) {
        let left = expect.saturating_sub(took) / 1000;
        notice::tick(system, &state_dir, &proc_dir(system), Some(left));
    }
}

/// While the gateway says the devbox's memory is being saved, an agent's turn waits in its hook
/// until the devbox is awake again, and then goes on: the save cannot be stopped,
/// and a turn cut by the freeze is a turn that breaks. The devbox frozen, the wait is frozen with
/// it; after the wake the first `devbox busy` takes the step away. Never longer than
/// `agents::SAVE_WAIT_SECS`.
pub fn wait_while_saving(system: &dyn System, state_dir: &std::path::Path, stderr: &mut dyn Write) {
    let Some((took, expect)) = saving_now(system, state_dir) else {
        return;
    };
    // The one estimate of a save, as the gateway says it on the terminals: how long it has left
    // by the last one's length.
    let left = expect.map_or(30, |expect| (expect.saturating_sub(took) / 1000).max(1));
    let _ = writeln!(
        stderr,
        "devbox is saving its memory, then sleeps (about {}): this turn waits until it's awake again",
        devbox_core::ui::duration(std::time::Duration::from_secs(left))
    );
    let began = system.monotonic();
    let most = std::time::Duration::from_secs(devbox_core::agents::SAVE_WAIT_SECS - 30);
    while saving_now(system, state_dir).is_some() && system.monotonic().saturating_sub(began) < most
    {
        system.sleep(std::time::Duration::from_secs(1));
    }
}

/// The save under way, as the gateway last said it: how long it has taken (ms) and how long the
/// last one took, when known. A step the gateway said half an hour ago is no save any more.
fn saving_now(system: &dyn System, state_dir: &std::path::Path) -> Option<(u64, Option<u64>)> {
    let text = system.read(&state_dir.join(SLEEPING_FILE)).ok()?;
    let text = String::from_utf8_lossy(&text);
    let mut parts = text.trim().split('\t');
    let said: i64 = parts.next()?.parse().ok()?;
    if parts.next()? != "saving" {
        return None;
    }
    let took: u64 = parts.next()?.parse().ok()?;
    let expect = parts.next().and_then(|ms| ms.parse::<u64>().ok()).filter(|ms| *ms > 0);
    let since = i64::try_from(unix_now(system)).unwrap_or(0) - said;
    let most = i64::try_from(devbox_core::agents::SAVE_WAIT_SECS).unwrap_or(i64::MAX);
    if !(0..=most).contains(&since) {
        return None;
    }
    Some((took + u64::try_from(since).unwrap_or(0) * 1000, expect))
}

/// A sleep under way, as the gateway last said it.
pub(crate) struct UnderWay {
    /// Its step in words, moved on by the time since: "saving its memory, 40s of about 1m 30s".
    pub says: String,
    /// The step: maintenance, looking or saving.
    pub step: String,
    /// When the sleep began, Unix seconds by the devbox's clock.
    pub began: i64,
}

/// The sleep under way: what the gateway said in the last minute, or, once the save began (after
/// which it says nothing more: the devbox freezes), for as long as an agent's hook waits for it.
pub(crate) fn under_way(system: &dyn System, state_dir: &std::path::Path) -> Option<UnderWay> {
    let text = system.read(&state_dir.join(SLEEPING_FILE)).ok()?;
    let text = String::from_utf8_lossy(&text);
    let mut parts = text.trim().split('\t');
    let said: i64 = parts.next()?.parse().ok()?;
    let step = parts.next()?.to_owned();
    let took: u64 = parts.next()?.parse().ok()?;
    let expect = parts.next().and_then(|ms| ms.parse::<u64>().ok()).filter(|ms| *ms > 0);
    let whole = parts.next().and_then(|ms| ms.parse::<u64>().ok()).unwrap_or(took);
    let since = i64::try_from(unix_now(system)).unwrap_or(0) - said;
    let holds = if step == "saving" {
        i64::try_from(devbox_core::agents::SAVE_WAIT_SECS).unwrap_or(i64::MAX)
    } else {
        SLEEPING_HOLDS
    };
    if !(0..=holds).contains(&since) {
        return None;
    }
    let took = took + u64::try_from(since).unwrap_or(0) * 1000;
    Some(UnderWay {
        says: devbox_core::setup::sleep::step_says(&step, took, expect),
        step,
        began: said - i64::try_from(whole / 1000).unwrap_or(0),
    })
}

/// The sleep under way in words: "saving its memory, 40s of about 1m 30s", moved on by the time
/// since the gateway said it.
fn sleeping_now(system: &dyn System, state_dir: &std::path::Path) -> Option<String> {
    under_way(system, state_dir).map(|sleep| sleep.says)
}

/// What the devbox says when nothing keeps it awake, the same in `awake` and `status`: that it is
/// going to sleep now, while it is; when it sleeps, as the gateway last said,
/// in local time; or, without that, how long it has been idle.
#[must_use]
pub fn idle_sentence(
    system: &dyn System,
    state_dir: &std::path::Path,
    found: &busy::Busy,
) -> String {
    if let Some(step) = sleeping_now(system, state_dir) {
        return format!("going to sleep now: {step}\n");
    }
    let now = i64::try_from(unix_now(system)).unwrap_or(0);
    let at = system
        .read(&state_dir.join(SLEEPS_AT_FILE))
        .ok()
        .and_then(|data| String::from_utf8_lossy(&data).trim().parse::<i64>().ok())
        .filter(|at| *at >= now);
    match at {
        Some(at) => {
            let minutes = u64::try_from(at - now).unwrap_or(0).div_ceil(60);
            let zone = devbox_core::zone::Zone::load(system);
            format!("{}\n", devbox_core::zone::sleeps_at(&zone, at, minutes))
        }
        None => found.human(),
    }
}

/// Where the devbox keeps the gateway's `sleep.idle`, in seconds, as `devbox busy --idle-secs`
/// last said it.
const SLEEP_IDLE_FILE: &str = "sleep-idle-secs";

/// `devbox busy`.
fn busy(
    system: &dyn System,
    (json, idle_secs, sleeps_at): (bool, Option<u64>, Option<i64>),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let manifest = manifest(system, stderr);
    let mut options = busy_options(system, manifest.idle.clone());
    if let Some(secs) = idle_secs.filter(|secs| *secs > 0) {
        options.sleep_idle_secs = secs;
        if system.read(&options.state_dir.join(SLEEP_IDLE_FILE)).ok()
            != Some(format!("{secs}\n").into_bytes())
        {
            let _ = system.create_dir_all(&options.state_dir, 0o755);
            let _ = system.write(
                &options.state_dir.join(SLEEP_IDLE_FILE),
                format!("{secs}\n").as_bytes(),
                0o644,
            );
        }
    }
    keep_sleeps_at(system, &options.state_dir, sleeps_at);
    let found = match busy::check(system, &options) {
        Ok(found) => found,
        Err(error) => {
            // Not an answer: the gateway must not take it for an idle VM.
            let _ = writeln!(stderr, "devbox: can't tell what runs: {error}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    busy::shield_agents(system, &options, &found);
    let _ = if json {
        let mut answer = found.json();
        let secs = |value: &str| devbox_core::config::duration(value).unwrap_or_default().as_secs();
        // The gateway sends the alerts; the user's dotfiles, which only the VM has, say when.
        answer["alerts"] = serde_json::json!({
            "after_secs": secs(&manifest.alerts.awake),
            "again_secs": secs(&manifest.alerts.awake_again),
        });
        // What the VM has to say about itself, for the gateway's health; absent when nothing.
        let mut problems = devbox_core::sessions::problems(system, &home(system));
        problems
            .extend(wake::sync_problem(system, &devbox_sync::Options::from_env(system).state_dir));
        problems.extend(busy::devrex_problems(system, &options.state_dir));
        // The VM's own disk: the gateway shows it in the host's `status`, and it is a problem
        // from 85%: build output can fill it to 100%, and something must say so before.
        if let Some((total, free)) = devbox_core::sessions::disk(system) {
            answer["disk"] = serde_json::json!({"total": total, "free": free});
            problems.extend(devbox_core::sessions::disk_problem_with(
                system,
                &home(system),
                total,
                free,
            ));
        }
        if !problems.is_empty() {
            answer["problems"] = serde_json::json!(problems);
        }
        // A closed terminal's leftovers: what stops when, for the push an hour before, and what
        // was stopped, for the gateway's history.
        let due = leftovers::due(system, &home(system), &found, manifest.idle.leftovers_for());
        let stopped = leftovers::recently_stopped(system, &options.state_dir, unix_now(system));
        leftovers::into_json(&mut answer, &due, stopped);
        // A key in a terminal since the gateway's warning: the gateway sees
        // no key of a Rex terminal itself, and the editor's only by its bytes in a minute.
        if let Some(typed) = nudge::typed(
            system,
            &options.state_dir,
            &home(system),
            &|| busy::at_prompt(system, &options),
            None,
        ) {
            let of = busy::terminal_of(system, &options.proc, &typed.terminal);
            answer["typed"] = serde_json::json!({"terminal": typed.terminal, "of": of});
        }
        // A sleep `devbox sleep` asked for here: the gateway reads it from this answer.
        let now_ms = i64::try_from(unix_now(system)).unwrap_or(0).saturating_mul(1000);
        if let Some(request) = sleep::request(system, &options.state_dir, now_ms) {
            answer["sleep_request"] = request;
        }
        writeln!(stdout, "{answer}")
    } else {
        write!(
            stdout,
            "{}",
            found.human_at(unix_now(system), &devbox_core::zone::Zone::load(system))
        )
    };
    ExitCode::SUCCESS
}

/// `devbox wake`: the clock, then the sync of the wake, or the results of the sync that runs.
fn wake(
    system: &dyn System,
    json: bool,
    now: Option<u64>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let started = system.monotonic();
    let clock = wake::fix_clock(system, now);
    let _ = if json {
        writeln!(stdout, "{}", clock.json())
    } else {
        write!(stdout, "{}", clock.human())
    };
    let options = devbox_sync::Options::from_env(system);
    let code_dir = options.code_dir.display().to_string();
    let outcome = if wake::SyncLock::holder(system, &options.state_dir).is_some() {
        // A sync runs already (the timer, the user, an earlier wake): its results are this one's.
        if json {
            let _ =
                writeln!(stdout, "{}", serde_json::json!({"type": "joined", "v": wake::VERSION}));
        } else {
            let _ = writeln!(stdout, "A sync is running; waiting for it");
        }
        let waiting = ui::current()
            .task("Waiting for the sync that is running")
            .explain("Another sync (the timer, or an earlier wake) holds the lock; its results are this one's");
        wake::SyncLock::wait(system, &options.state_dir);
        waiting.done(None);
        let results = wake::last_results(system, &options.state_dir);
        print_event(&Event::Start { local: results.len(), new: 0 }, json, &code_dir, stdout);
        for result in results {
            print_event(&Event::Repo(result), json, &code_dir, stdout);
        }
        print_event(&Event::Done, json, &code_dir, stdout);
        Ok(())
    } else {
        let mut bar = SyncBar::new();
        let mut report = |event: &Event| {
            bar.see(event);
            print_event(event, json, &code_dir, stdout);
        };
        locked_sync(system, &options, &mut report).map(|(_, cleaned)| {
            if !json {
                for line in cleaned {
                    let _ = writeln!(stdout, "{line}");
                }
            }
        })
    };
    let took_ms =
        u64::try_from(system.monotonic().saturating_sub(started).as_millis()).unwrap_or(u64::MAX);
    // A VM that slept past a terminal's end cleans up after it now; the sweeper runs on its own.
    let _ = system.run(
        &devbox_core::system::Command::new(
            "systemctl",
            ["--user", "start", "--no-block", "devbox-clean.service"],
        )
        .timeout(Duration::from_secs(5)),
    );
    let error = outcome.err().map(|error| error.to_string());
    if json {
        let mut line = serde_json::json!({"ok": error.is_none(), "took_ms": took_ms, "type": "result", "v": wake::VERSION});
        if let Some(error) = &error {
            line["error"] = Value::from(error.as_str());
        }
        let _ = writeln!(stdout, "{line}");
    }
    match error {
        None => ExitCode::SUCCESS,
        Some(error) => {
            let _ = writeln!(stderr, "devbox wake: {error}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// Exit code of `devbox maintain` when something failed (and what could be was put back).
pub const EXIT_MAINTENANCE_FAILED: u8 = 1;

/// `devbox maintain`.
fn maintain(
    system: &dyn System,
    json: bool,
    force: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let manifest = manifest(system, stderr);
    let config = manifest.maintain;
    let busy = busy_options(system, manifest.idle);
    let options = maintain::Options {
        home: home(system),
        state_dir: devbox_sync::Options::from_env(system).state_dir,
        every: devbox_core::config::duration(&config.every)
            .unwrap_or(std::time::Duration::from_hours(24)),
        force,
        held: restarts_held(system, &busy),
        held_editor: editor_held(system, &busy),
    };
    // At a terminal a restart that would end something is asked about; elsewhere (the gateway's
    // run before a sleep) it waits for a run with nothing to end.
    let terminal = !json && std::io::IsTerminal::is_terminal(&std::io::stdin());
    let owner = crate::terminal::Owner::new(system);
    let mut ask = |name: &str, version: &str| {
        terminal
            && devbox_core::talk::ask_yes_no(
                &owner,
                &restart_question(
                    name,
                    version,
                    if name == "rex" { &options.held } else { &options.held_editor }
                        .as_deref()
                        .unwrap_or_default(),
                ),
                false,
            ) == Some(true)
    };
    let task = ui::current()
        .task("Maintaining the devbox")
        .explain("Upgrading Rex, code-server, the OS packages and the agents; whatever breaks is put back")
        .expect(Duration::from_mins(3));
    let report = maintain::maintain(system, &options, &mut ask);
    task.end(report.ok, "something failed and was put back");
    let _ = if json {
        writeln!(stdout, "{}", report.json())
    } else {
        let zone = devbox_core::zone::Zone::load(system);
        write!(stdout, "{}", ui::current().highlight(&report.human(&zone, options.every)))
    };
    if report.ok { ExitCode::SUCCESS } else { ExitCode::from(EXIT_MAINTENANCE_FAILED) }
}

/// Why restarting Rex's server or code-server would end something now: the Rex terminals that
/// are open, or what is at work; `None` when nothing would be ended. What cannot be told holds
/// them too.
fn restarts_held(system: &dyn System, options: &busy::Options) -> Option<String> {
    match busy::open_terminals(system, &options.proc) {
        Ok(open) if !open.is_empty() => {
            let n = open.len();
            return Some(format!(
                "{n} Rex terminal{} {} open, which it would end",
                if n == 1 { "" } else { "s" },
                if n == 1 { "is" } else { "are" }
            ));
        }
        Ok(_) => {}
        Err(error) => return Some(format!("what runs cannot be told ({error})")),
    }
    match busy::check(system, options) {
        Ok(found) if found.busy => Some(format!(
            "{} at work",
            found.reasons.iter().map(|reason| reason.comm.as_str()).collect::<Vec<_>>().join(", ")
        )),
        Ok(_) => None,
        Err(error) => Some(format!("what runs cannot be told ({error})")),
    }
}

/// Why restarting code-server would end something now: the editor's own terminals that are
/// open, each named by what runs in it; `None` when none is open. What cannot be told holds it.
fn editor_held(system: &dyn System, options: &busy::Options) -> Option<String> {
    match busy::editor_terminals(system, &options.proc) {
        Ok(open) if open.is_empty() => None,
        Ok(open) => {
            let n = open.len();
            let running: Vec<&str> = open.values().map(String::as_str).collect();
            Some(format!(
                "{n} terminal{} of the editor {} open, which it would end ({})",
                if n == 1 { "" } else { "s" },
                if n == 1 { "is" } else { "are" },
                running.join(", ")
            ))
        }
        Err(error) => Some(format!("what runs cannot be told ({error})")),
    }
}

/// The question `devbox maintain` asks at a terminal before a restart that would end something.
fn restart_question(name: &str, version: &str, held: &str) -> devbox_core::talk::Question {
    let (what, ends) = if name == "rex" {
        (
            "Rex's server",
            "every Rex terminal ends, this one too, and the agents in them start again",
        )
    } else {
        ("code-server", "the editor reloads, and its terminals end")
    };
    devbox_core::talk::Question::yes_no(
        format!("{what} runs a version before {version}"),
        format!("Restart {what} now?"),
        "it starts at a later maintenance with no terminal open, before a sleep.",
    )
    .now(format!("{version} is installed; {held}."))
    .yes(format!("it restarts onto {version}: {ends}."))
    .undo("none: a restart cannot be taken back, and what ran in the terminals it ended is gone.")
}

/// The ntfy settings in the devbox.
pub(crate) fn ntfy_settings(
    system: &dyn System,
) -> Result<devbox_core::config::NtfySettings, String> {
    let path = system
        .env("DEVBOX_NTFY")
        .filter(|p| !p.is_empty())
        .map_or_else(|| home(system).join(".config/devbox/ntfy.toml"), PathBuf::from);
    let data = system
        .read(&path)
        .map_err(|error| format!("{}: {error}; `devbox up` writes it", path.display()))?;
    devbox_core::config::ntfy("ntfy.toml", &String::from_utf8_lossy(&data))
        .map(|parsed| parsed.value)
        .map_err(|error| error.to_string())
}

/// `devbox alerts`: follows Rex's events and pushes; `devbox alerts test`: one push.
fn alerts(
    system: &dyn System,
    test: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let settings = match ntfy_settings(system) {
        Ok(settings) => settings,
        Err(why) => {
            let _ = writeln!(stderr, "devbox alerts: {why}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    if test {
        let mut message = devbox_core::ntfy::Message::new(
            "devbox alerts work",
            "Agent alerts from your devbox will look like this.",
        );
        message.tags = vec!["tada".to_owned()];
        return match devbox_core::ntfy::publish(system, &settings, &message) {
            Ok(()) => {
                let _ = writeln!(stdout, "sent a test push to {}", settings.url);
                ExitCode::SUCCESS
            }
            Err(error) => {
                let _ = writeln!(stderr, "devbox alerts: {error}");
                ExitCode::from(EXIT_FAILED)
            }
        };
    }
    let home = home(system);
    let rules = alerts::Rules::from(&manifest(system, stderr).alerts, &home.display().to_string());
    let mut watcher = alerts::Watcher::new(rules);
    let mut open = || -> std::io::Result<Box<dyn std::io::BufRead>> {
        let child = std::process::Command::new("rex")
            .args(["events", "--all", "--json"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let out = child.stdout.ok_or_else(|| std::io::Error::other("no output"))?;
        Ok(Box::new(std::io::BufReader::new(out)))
    };
    let mut log = |line: &str| {
        let _ = writeln!(stderr, "devbox alerts: {line}");
        let _ = stderr.flush();
    };
    let _ = writeln!(stdout, "devbox alerts: following rex's events, pushing to {}", settings.url);
    alerts::follow(system, &settings, &mut watcher, &mut open, &|| false, &mut log);
    ExitCode::SUCCESS
}

/// Asks a question on the terminal and returns the line typed; `secret` hides what is typed.
/// The terminal is the one the command was started from, whatever its input and output are.
/// What the shared host commands ([`commands`]) need of `devbox`: this machine, and questions
/// put on its terminal.
fn front<'a>(system: &'a dyn System, terminal: &'a dyn devbox_core::talk::Terminal) -> Front<'a> {
    Front { system, program: "devbox", terminal }
}

/// Prints how a shared host command ended, and gives its exit code.
fn ended(done: Result<commands::Done, commands::Failed>, stderr: &mut dyn Write) -> ExitCode {
    match done {
        Ok(done) => ExitCode::from(done.code),
        Err(failed) => {
            let gap = if failed.after_steps { "\n" } else { "" };
            let _ = writeln!(stderr, "{gap}{failed}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

fn up_options(system: &dyn System, args: &UpArgs) -> UpOptions {
    UpOptions {
        paths: Paths::from_env(system),
        domain: args.domain.clone(),
        code_host: args.code_host.clone(),
        ssh_host: args.ssh_host.clone(),
        instance: args.instance.clone(),
        set_aside: false,
        cpu: args.cpu,
        memory: args.memory.clone(),
        disk: args.disk.clone(),
        now: args.now,
        image: args.image.clone(),
        user: args.user.clone(),
        dotfiles: args.dotfiles.clone(),
        idle: args.idle.clone(),
        no_agents: args.no_agents.clone(),
        routing: args.routing.map(|routing| match routing {
            RoutingKind::TraefikFile => Routing::TraefikFile,
            RoutingKind::None => Routing::None,
        }),
        traefik_file: args.traefik_file.clone(),
        firewall: args.firewall.map(|firewall| {
            match firewall {
                FirewallKind::Ufw => "ufw",
                FirewallKind::Nftables => "nftables",
                FirewallKind::Moi => "moi",
                FirewallKind::None => "none",
            }
            .to_owned()
        }),
        firewall_manager: None,
        wake_password: None,
        kuma_monitor: args.kuma_monitor.clone(),
        kuma_updates_url: args.kuma_updates_url.clone(),
        traefik_network: args.traefik_network.clone(),
        ntfy_url: args.ntfy_url.clone(),
        ntfy_topic: args.ntfy_topic.clone().map(SecretString::new),
        ntfy_token: None,
        github_token: args.github_token_from.is_some(),
        new_github_token: None,
        no_install: args.no_install,
        ssh_port: args.ssh_port,
        http_port: args.http_port,
        keep_asleep: args.keep_asleep,
        ssh_keys: args.ssh_keys.clone(),
        binaries: args.binaries.clone(),
        release: args.release.clone(),
        cleanup: args.cleanup.map(|c| c == OnOff::On),
        host_shell: match (args.host_shell, args.no_host_shell) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        },
        host_shell_keys: args.host_shell_key.clone(),
        host_user: args.host_user.clone(),
        remove_host_rex: false,
        metrics: match (&args.metrics_key, args.no_metrics) {
            (Some(key), _) => devbox_core::metrics::Setting::On(key.clone()),
            (None, true) => devbox_core::metrics::Setting::Off,
            (None, false) => devbox_core::metrics::Setting::Keep,
        },
        dry_run: true,
        command: None,
    }
}

/// `devbox up`: the flow is `devbox_core::commands::up`; here the flags become options.
fn up(
    system: &dyn System,
    args: &UpArgs,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let owner = terminal::Owner::keeping(system, kept::file(&Paths::from_env(system)));
    let flags = commands::UpFlags {
        wake_password_file: args.wake_password_file.clone(),
        ntfy_token_file: args.ntfy_token_file.clone(),
        dry_run: args.dry_run,
        yes: args.yes,
    };
    let done = commands::up(
        &front(system, &owner),
        up_options(system, args),
        &flags,
        &mut commands::NoExtras,
        stdout,
    );
    terminal::finish(&owner, &kept::file(&Paths::from_env(system)), false, stdout, stderr);
    ended(done, stderr)
}

/// `devbox log`: the changes kept on this server, or in this devbox.
fn log(
    system: &dyn System,
    word: Option<&str>,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let owner = terminal::Owner::new(system);
    let host = kept::file(&Paths::from_env(system));
    if !in_vm(system) && system.exists(&host) {
        return ended(
            commands::log(&front(system, &owner), Vec::new(), (word, json), stdout),
            stderr,
        );
    }
    let file = devbox_sync::Options::from_env(system).state_dir.join(kept::FILE);
    let changes = kept::read(system, &file);
    let _ = if json {
        writeln!(stdout, "{}", serde_json::to_string_pretty(&changes).unwrap_or_default())
    } else {
        let zone = devbox_core::zone::Zone::load(system);
        let now = i64::try_from(unix_now(system)).unwrap_or(0);
        write!(stdout, "{}", kept::render(&changes, word, &zone, now))
    };
    ExitCode::SUCCESS
}

/// `devbox down`: what `up` made on the server is removed.
fn down(
    system: &dyn System,
    (dry_run, yes): (bool, bool),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let owner = terminal::Owner::new(system);
    let options = DownOptions {
        paths: Paths::from_env(system),
        delete_vm: false,
        dry_run,
        firewall_manager: None,
    };
    let done = commands::down(&front(system, &owner), &options, yes, stdout);
    terminal::finish(&owner, &kept::file(&options.paths), false, stdout, stderr);
    ended(done, stderr)
}

fn update(
    system: &dyn System,
    release: Option<String>,
    (dry_run, yes, json): (bool, bool, bool),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let owner = terminal::Owner::keeping(system, kept::file(&Paths::from_env(system)));
    let options = setup::update::UpdateOptions { paths: Paths::from_env(system), release, dry_run };
    let done = commands::update(&front(system, &owner), &options, (yes, json), stdout);
    terminal::finish(&owner, &kept::file(&options.paths), json, stdout, stderr);
    match done {
        // `devbox update` exits 2 when it went back to the release before.
        Ok(done) if done.code != 0 => ExitCode::from(EXIT_FAILED),
        done => ended(done, stderr),
    }
}

/// Exit code of `devbox doctor` when a check failed.
pub const EXIT_UNHEALTHY: u8 = commands::EXIT_UNHEALTHY;

/// `devbox status`, `doctor`, `ssh`, `ntfy` and `password`: looking at a server that is set up,
/// and changing what it lets in.
fn inspect(
    system: &dyn System,
    command: &Command,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let owner = terminal::Owner::keeping(system, kept::file(&Paths::from_env(system)));
    let front = front(system, &owner);
    let done = match command {
        Command::Status { json, why: false, .. } => commands::status(&front, *json, stdout),
        Command::Status { json, why: true, all } => {
            commands::status_why(&front, *json, *all, stdout)
        }
        Command::Sleep { yes, if_idle } => {
            commands::sleep(&front, commands::SleepAsked { yes: *yes, if_idle: *if_idle }, stdout)
        }
        Command::Doctor { json, fix: false } => commands::doctor(&front, *json, stdout),
        Command::Doctor { fix: true, .. } => commands::doctor_fix(&front, stdout),
        Command::Ssh { command } => match command {
            SshCommand::Keys { action, host, json } => {
                let keys = match action {
                    None => Keys::List,
                    Some(KeysAction::Add { key, name }) => {
                        if key == "-" {
                            let _ = writeln!(
                                stderr,
                                "Reading the public key from standard input: paste it, then Enter and Ctrl-D."
                            );
                        }
                        Keys::Add { key, name: name.as_deref() }
                    }
                    Some(KeysAction::Pair { name }) => Keys::Pair(name.as_deref().unwrap_or("")),
                    Some(KeysAction::Remove { which, from }) => Keys::Remove { which, from: *from },
                };
                if *host {
                    commands::ssh_host_keys(&front, keys, *json, stdout)
                } else {
                    commands::ssh_keys(&front, keys, *json, stdout)
                }
            }
            SshCommand::Connect { name, port, json } => {
                commands::ssh_connect(&front, (name, *port), *json, stdout)
            }
            SshCommand::Status { json } => commands::ssh_status(&front, *json, stdout),
            SshCommand::Unban { address, json } => {
                commands::ssh_unban(&front, address, *json, stdout)
            }
        },
        Command::Pair { to, device, name, json } => {
            let asked = commands::PairAsk { to: *to, device: *device, name: name.as_deref() };
            commands::pair(&front, &asked, &mut commands::NoExtras, *json, stdout)
        }
        Command::Ntfy { command, json } => {
            let what = match command {
                NtfyCommand::Show => commands::Ntfy::Show,
                NtfyCommand::Test => commands::Ntfy::Test,
                NtfyCommand::Rotate => commands::Ntfy::Rotate,
            };
            commands::ntfy(&front, what, *json, stdout)
        }
        Command::Password { which, password_file } => {
            let kind = match which {
                PasswordKind::Wake => setup::PasswordKind::Wake,
            };
            commands::password(&front, kind, password_file.as_ref(), stdout)
        }
        Command::Archive { action, json } => {
            commands::archive(&front, ArchiveCommand::asked(action.as_ref()), *json, stdout)
        }
        _ => Ok(commands::Done { code: 0, changed: false }),
    };
    let json = matches!(
        command,
        Command::Status { json: true, .. }
            | Command::Doctor { json: true, .. }
            | Command::Pair { json: true, .. }
            | Command::Ntfy { json: true, .. }
            | Command::Archive { json: true, .. }
            | Command::Ssh {
                command: SshCommand::Keys { json: true, .. }
                    | SshCommand::Connect { json: true, .. }
                    | SshCommand::Status { json: true }
                    | SshCommand::Unban { json: true, .. }
            }
    );
    terminal::finish(&owner, &kept::file(&Paths::from_env(system)), json, stdout, stderr);
    ended(done, stderr)
}

/// `devbox dotfiles check`: 0 when the dotfiles check out, 1 when something is wrong.
fn dotfiles_check(
    system: &dyn System,
    dir: Option<PathBuf>,
    (deep, offline, json): (bool, bool, bool),
    stdout: &mut dyn Write,
) -> ExitCode {
    let dir = dir.unwrap_or_else(|| {
        let here = system.env("PWD").filter(|d| !d.is_empty()).map(PathBuf::from);
        match here {
            Some(here) if system.exists(&here.join("devbox.toml")) => here,
            _ => home(system).join("dotfiles"),
        }
    });
    let checked = devbox_core::dotfiles::check(
        system,
        &devbox_core::dotfiles::Check { dir: &dir, deep, kits: !offline, scratch: None },
    );
    if json {
        let value = serde_json::json!({
            "v": 1,
            "ok": checked.problems.is_empty(),
            "problems": checked.problems,
            "checked": checked.checked,
        });
        let _ = writeln!(stdout, "{value}");
    } else {
        let mut text = String::new();
        for line in &checked.checked {
            let _ = writeln!(text, "  ✓ {line}");
        }
        for line in &checked.problems {
            let _ = writeln!(text, "  ✗ {line}");
        }
        match checked.problems.len() {
            0 => text.push_str("\nThe dotfiles check out.\n"),
            1 => text.push_str("\n1 problem.\n"),
            n => {
                let _ = writeln!(text, "\n{n} problems.");
            }
        }
        let _ = write!(stdout, "{text}");
    }
    if checked.problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

/// `devbox context`: the facts about how the user works, written where agents read them.
fn context(
    system: &dyn System,
    (commit, no_ai, print): (bool, bool, bool),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    use devbox_context::Committed;
    let mut options = devbox_context::Options::from_env(system);
    (options.commit, options.ai, options.print) = (commit, !no_ai, print);
    // A sync makes `~/dotfiles` the default branch and nothing else: it waits while the context
    // may be written into it and committed, and this waits while a sync works on it.
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    let _lock = (commit && !print).then(|| devbox_sync::DotfilesLock::take(system, &state_dir));
    let task = ui::current()
        .task("Writing the context")
        .explain("Reading your repositories and, unless --no-ai, asking for a summary of how you work; that can take a minute")
        .expect(Duration::from_secs(if no_ai { 5 } else { 45 }));
    let ran = devbox_context::run(system, &options);
    task.end(ran.is_ok(), "stopped");
    let outcome = match ran {
        Ok(outcome) => outcome,
        Err(error) => {
            let _ = writeln!(stderr, "devbox context: {error}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    for warning in &outcome.warnings {
        let _ = writeln!(stderr, "devbox context: {warning}");
    }
    if let Some(files) = &outcome.printed {
        for (name, content) in files {
            let _ = write!(stdout, "\n===== {name}\n{content}");
        }
        return ExitCode::SUCCESS;
    }
    let dir = outcome.dir.display();
    let changed = outcome.changed || outcome.summarized;
    // Only in the devbox, whose agents' files devbox writes: never on another computer.
    if in_vm(system) {
        let home = home(system);
        let dotfiles = dotfiles_dir(system);
        devbox_core::dotfiles::instructions(system, &home, &dotfiles, &manifest(system, stderr));
    }
    let _ = match &outcome.committed {
        Committed::Pushed => writeln!(stdout, "context updated and pushed"),
        Committed::Kept(why) => writeln!(stdout, "context committed in {dir}, not pushed: {why}"),
        Committed::NotAsked | Committed::NoRepository | Committed::Unchanged if changed => {
            writeln!(stdout, "context written to {dir}")
        }
        Committed::NotAsked | Committed::NoRepository | Committed::Unchanged => {
            writeln!(stdout, "context unchanged")
        }
    };
    ExitCode::SUCCESS
}

/// Runs `devbox` with `args` (the first is the program name) on this machine, writing to
/// `stdout` and `stderr`. A server command typed without `sudo` starts devbox again through sudo
/// ([`elevate`]) and passes its exit code on.
pub fn run<I, T>(args: I, stdout: &mut dyn Write, stderr: &mut dyn Write) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    use std::io::IsTerminal;
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    let style = ui::Style::detect(
        "devbox",
        &|name| std::env::var(name).ok(),
        std::io::stdout().is_terminal(),
        std::io::stderr().is_terminal(),
        terminal_width(),
    );
    let live = ui::Ui::new(style, Box::new(std::io::stderr()));
    // Asked at every redraw: a window resized or a phone turned mid-run is drawn at its width.
    live.measure(terminal_width);
    ui::install(live);
    terminal::arrows(
        std::io::stdin().is_terminal()
            && std::io::stderr().is_terminal()
            && std::env::var("TERM").is_ok_and(|term| !term.is_empty() && term != "dumb"),
    );
    let terminal = ui::current();
    let (stdout, stderr) = (&mut terminal.out(stdout), &mut terminal.out(stderr));
    // What is given its input on standard input gets it through `System::stdin`: the one list
    // is `Command::input` (a command left out of it gets nothing: the gateway's notice for the
    // terminals would arrive empty, and no terminal would be told).
    let mut host = Host::new();
    if let Some(command) = devrexd(&host, &args) {
        let error = elevate::instead(&command);
        let _ = writeln!(stderr, "devbox: DevRex's program does not start: {error}");
        return ExitCode::from(EXIT_FAILED);
    }
    ON_THIS_MACHINE.store(true, std::sync::atomic::Ordering::Relaxed);
    let cli = Cli::try_parse_from(&args).ok();
    if let Some(Command::Session { command: SessionCommand::Redraw { shell } }) =
        cli.as_ref().map(|cli| &cli.command)
    {
        return notice::redraw(&devbox_sync::Options::from_env(&host).state_dir, *shell);
    }
    let limit = cli.and_then(|cli| cli.command.input());
    if let Some(limit) = limit.filter(|_| !std::io::stdin().is_terminal()) {
        use std::io::Read;
        let mut input = Vec::new();
        let _ = std::io::stdin().take(limit).read_to_end(&mut input);
        host = host.with_stdin(input);
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("devbox"));
    let env: Vec<String> =
        std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()).collect();
    match elevate::decide(&host, &args, &exe, &env) {
        Ok(elevate::Decision::Run) => run_on(&host, args, stdout, stderr),
        Ok(elevate::Decision::Sudo(command)) => {
            match elevate::sudo(&elevate::with_width(command, terminal_width())) {
                Ok(code) => ExitCode::from(code),
                Err(error) => {
                    let _ = writeln!(stderr, "devbox: cannot start sudo: {error}");
                    ExitCode::from(EXIT_FAILED)
                }
            }
        }
        Err(message) => {
            let _ = writeln!(stderr, "devbox: {message}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

fn no_devrex(stderr: &mut dyn Write) -> ExitCode {
    let _ = writeln!(stderr, "devbox: DevRex does not run in this devbox yet");
    ExitCode::from(EXIT_FAILED)
}

/// What devrexd's program answers, by the first word.
const DEVREXS: [&str; 6] = ["doc", "ask", "show", "schedule", "machine", "mcp"];

/// The command of DevRex's own program that answers `args` (the program name first), its help too,
/// where that program is: the gateway puts it in the VM. Decided before the command line is read,
/// since what follows the word is devrexd's to read.
fn devrexd(system: &dyn System, args: &[OsString]) -> Option<devbox_core::system::Command> {
    let words: Vec<String> =
        args.iter().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    let program = home(system).join(".local/lib/devbox/devrexd/devrexd");
    (words.first().is_some_and(|word| DEVREXS.contains(&word.as_str())) && system.exists(&program))
        .then(|| devbox_core::system::Command::new(&program.display().to_string(), words))
}

/// The columns of the terminal on stderr, asked of the terminal itself (`$COLUMNS` is not
/// exported by shells, so it is only what [`ui::Style::detect`] falls back on). `None` when
/// stderr is not a terminal or it says 0.
fn terminal_width() -> Option<usize> {
    rustix::termios::tcgetwinsize(std::io::stderr())
        .ok()
        .map(|size| usize::from(size.ws_col))
        .filter(|width| *width > 0)
}

/// Runs `devbox` with `args` (the first is the program name) on `system`, writing to `stdout`
/// and `stderr`.
pub fn run_on<I, T>(
    system: &dyn System,
    args: I,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let here = Here::of(system);
    let args = args.into_iter().map(Into::into).collect();
    let parsed = devbox_core::help::parse(&command_line(here), args).and_then(|given| {
        if let Some(why) = given.subcommand_name().and_then(|name| here.elsewhere(name)) {
            return Ok(Err(why));
        }
        <Cli as clap::FromArgMatches>::from_arg_matches(&given).map(Ok)
    });
    let cli = match parsed {
        Ok(Ok(cli)) => cli,
        Ok(Err(elsewhere)) => {
            let _ = writeln!(stderr, "devbox: {elsewhere}");
            return ExitCode::from(EXIT_FAILED);
        }
        Err(err) => {
            // Help and version are "errors" that belong on stdout and exit 0. A failed write has
            // nowhere to be reported, so it is ignored.
            let rendered = err.render();
            let _ = if err.use_stderr() {
                write!(stderr, "{rendered}")
            } else {
                write!(stdout, "{rendered}")
            };
            return ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(1));
        }
    };
    let activity =
        cli.command.activity().map(|(title, explain)| ui::current().command(title, explain));
    // The changes this command makes are its own, and `devbox log` shows them again.
    devbox_core::talk::log_with("devbox log");
    let _by = devbox_core::talk::by(cli.command.typed());
    let code = dispatch(system, cli, stdout, stderr);
    if let Some(activity) = activity {
        activity.finish(code == ExitCode::SUCCESS);
    }
    code
}

/// Whether this is the program on a real machine ([`run`]), and not a test's `System`: what
/// reaches past a `System` (the watch on the terminals, [`nudge::Watch`]) is only for it.
static ON_THIS_MACHINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The session of DevRex's a program runs in, for every program in it.
const DEVREX_SESSION: &str = "DEVREX_SESSION";

/// `devbox session hook <agent> <event>`: an agent's session starting or ending, or the agent
/// saying it works or waits. Quick and quiet: the agent waits for its hook.
fn session_hook(
    system: &dyn System,
    (agent, event): (&str, &str),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    // What the agent says of its session: its id and where it runs.
    let input = system.stdin();
    // In a session of DevRex's, devrexd follows the agent and clears up after it.
    let devrex = system.env(DEVREX_SESSION).is_some_and(|id| !id.is_empty());
    if devrex && event != "start" {
        return ExitCode::SUCCESS;
    }
    if event == "working" || event == "waiting" {
        let state =
            if event == "working" { busy::AgentState::Working } else { busy::AgentState::Waiting };
        let options = busy_options(system, manifest(system, &mut std::io::sink()).idle);
        if busy::say(system, &options, state, &input).unwrap_or(false) {
            nudge::poke(system, &options.state_dir);
        }
        if state == busy::AgentState::Working {
            wait_while_saving(system, &options.state_dir, stderr);
        }
        return ExitCode::SUCCESS;
    }
    if event == "start" {
        // An agent that has said nothing yet has had no turn: it waits for its owner.
        let options = busy_options(system, manifest(system, &mut std::io::sink()).idle);
        if !devrex && busy::started(system, &options, &input).unwrap_or(false) {
            nudge::poke(system, &options.state_dir);
        }
        // What a hook prints as a session starts is read by the agent (Claude Code and Codex).
        let asked: serde_json::Value = serde_json::from_slice(&input).unwrap_or_default();
        if let Some(cwd) = asked["cwd"].as_str()
            && let Some(told) = devbox_context::toolbox(
                system,
                &devbox_context::Options::from_env(system),
                std::path::Path::new(cwd),
            )
        {
            let _ = write!(stdout, "{told}");
        }
    }
    if devrex {
        return ExitCode::SUCCESS;
    }
    clean::hook(system, agent, event == "end", &input)
}

/// `devbox nudge --tell`: the gateway's notice, drawn by every shell at its prompt, after the
/// sleep's step it came with is kept, so that an agent's hook that asks next sees the save under
/// way.
fn tell(
    system: &dyn System,
    (sleeping, warning): (Option<&str>, Option<u64>),
    stdout: &mut dyn Write,
) -> ExitCode {
    if sleeping.is_some() {
        keep_sleeping(system, sleeping);
    }
    // A warning holds until the gateway says anything else: it was kept awake, or it is saving.
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    nudge::warned(system, &state_dir, warning);
    let counts = warning.map(notice::Counts::Warning).or_else(|| {
        let (took, expect) = saving_now(system, &state_dir).filter(|_| sleeping.is_some())?;
        Some(notice::Counts::Save((expect?.saturating_sub(took) / 1000).max(1)))
    });
    notice::tell(system, (&state_dir, &proc_dir(system)), &system.stdin(), counts, stdout)
}

/// `devbox nudge`: a poke, a wait for one (`--wait`), or the gateway's answer (`--answer`).
fn nudge_command(
    system: &dyn System,
    (wait, after, answer): (Option<u64>, Option<&str>, bool),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
    match (wait, answer) {
        (Some(seconds), _) => {
            let limit = std::time::Duration::from_secs(seconds);
            let options = busy_options(system, manifest(system, &mut std::io::sink()).idle);
            // The terminals themselves are watched on a real machine only (`run` says so).
            let mut watch = if ON_THIS_MACHINE.load(std::sync::atomic::Ordering::Relaxed) {
                nudge::Watch::real()
            } else {
                nudge::Watch::default()
            };
            nudge::wait(
                system,
                (&state_dir, &home(system), &proc_dir(system)),
                (&|| busy::at_prompt(system, &options), &mut watch),
                limit,
                after,
                stdout,
            )
        }
        (None, true) => nudge::answer(system, &state_dir, &system.stdin(), stderr),
        (None, false) => {
            nudge::poke(system, &state_dir);
            ExitCode::SUCCESS
        }
    }
}

/// `devbox session …`, which a shell and the agents' hooks run.
fn session(
    system: &dyn System,
    command: &SessionCommand,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    match command {
        // A shell in a session of DevRex's has everything from devrexd.
        SessionCommand::Env if system.env(DEVREX_SESSION).is_some_and(|id| !id.is_empty()) => {
            ExitCode::SUCCESS
        }
        SessionCommand::Env => clean::env(system, stdout),
        // The terminal it is typed on is not a `System`'s: `run` answers it on a real machine.
        SessionCommand::Redraw { .. } => ExitCode::SUCCESS,
        SessionCommand::Hook { agent, event } => {
            session_hook(system, (agent, event), stdout, stderr)
        }
    }
}

fn dispatch(
    system: &dyn System,
    cli: Cli,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    match cli.command {
        Command::Up(args) => up(system, &args, stdout, stderr),
        Command::Log { word, json } => log(system, word.as_deref(), json, stdout, stderr),
        Command::Down { dry_run, yes } => down(system, (dry_run, yes), stdout, stderr),
        Command::Update { release, dry_run, yes, json } => {
            update(system, release, (dry_run, yes, json), stdout, stderr)
        }
        Command::Sync { list: true, json, .. } => list_repos(system, json, stdout, stderr),
        Command::Sync { restore: Some(name), .. } => restore_repo(system, &name, stdout, stderr),
        Command::Sync { json, repo, .. } => sync(system, json, repo, stdout, stderr),
        Command::Status { json, .. } if in_vm(system) => vm_status(system, json, stdout, stderr),
        Command::Archive { action, json } if in_vm(system) => {
            vm_archive(system, ArchiveCommand::asked(action.as_ref()), json, stdout, stderr)
        }
        Command::Sleep { yes, if_idle } if in_vm(system) => {
            let options = busy_options(system, manifest(system, stderr).idle);
            let owner = terminal::Owner::new(system);
            let now = unix_now(system);
            sleep::run(system, &options, (yes, if_idle), now, &owner, stdout, stderr)
        }
        Command::Busy { json, idle_secs, sleeps_at, sleeping } => {
            keep_sleeping(system, sleeping.as_deref());
            count_the_save(system);
            busy(system, (json, idle_secs, sleeps_at), stdout, stderr)
        }
        Command::Awake { action, lines } => {
            let options = busy_options(system, manifest(system, stderr).idle);
            awake::run(system, &options, action.as_ref(), lines, stdout, stderr)
        }
        Command::Wake { json, now } => wake(system, json, now, stdout, stderr),
        Command::Maintain { json, force } => maintain(system, json, force, stdout, stderr),
        Command::Alerts { command } => alerts(system, command.is_some(), stdout, stderr),
        Command::Clean { dry_run, worktrees, keep, json, auto, tight } => {
            let manifest = manifest(system, stderr);
            let asked = clean::Asked { dry_run, worktrees, auto, tight, json, keep };
            clean::run(system, &manifest, &asked, stdout, stderr)
        }
        Command::Undo { number } => cleanup::undo(system, number.as_deref(), stdout, stderr),
        Command::Nudge { tell: true, sleeping, warning, .. } => {
            tell(system, (sleeping.as_deref(), warning), stdout)
        }
        Command::Nudge { wait, after, answer, .. } => {
            nudge_command(system, (wait, after.as_deref(), answer), stdout, stderr)
        }
        Command::Session { command } => session(system, &command, stdout, stderr),
        // On a machine with DevRex, `run` gave them on before this.
        Command::DevRex(_) => no_devrex(stderr),
        Command::Agents { remove_broken_hooks: true } => {
            let removed = devbox_core::agents::remove_broken_hooks(system, &home(system));
            if removed.is_empty() {
                let _ = writeln!(stdout, "No hook entry runs a file that is gone.");
            }
            for line in removed {
                let _ = writeln!(stdout, "{line}");
            }
            ExitCode::SUCCESS
        }
        Command::Agents { remove_broken_hooks: false } => {
            let manifest = manifest(system, stderr);
            clean::agents(system, &manifest, stdout)
        }
        Command::Dotfiles { command: DotfilesCommand::Check { dir, deep, offline, json } } => {
            dotfiles_check(system, dir, (deep, offline, json), stdout)
        }
        Command::Dotfiles { command: DotfilesCommand::Pull } => {
            let options = devbox_sync::Options::from_env(system);
            match devbox_sync::pull_dotfiles(system, &options) {
                None => {
                    let _ =
                        writeln!(stderr, "devbox dotfiles pull: there is no ~/dotfiles checkout");
                    ExitCode::from(EXIT_FAILED)
                }
                Some(done) => {
                    let _ = writeln!(stdout, "{} {}: {}", done.name, done.status, done.detail);
                    let fine = matches!(
                        done.status,
                        devbox_sync::SyncStatus::Current | devbox_sync::SyncStatus::Updated
                    );
                    if fine { ExitCode::SUCCESS } else { ExitCode::from(EXIT_FAILED) }
                }
            }
        }
        Command::DockerProxy => {
            let runtime =
                system.env("XDG_RUNTIME_DIR").unwrap_or_else(|| "/run/user/1000".to_owned());
            let paths =
                docker_proxy::Paths::from_env(&runtime, system.env("DEVBOX_DOCKER_UPSTREAM"));
            match docker_proxy::serve(&paths) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    let _ = writeln!(stderr, "devbox docker-proxy: {error}");
                    ExitCode::from(EXIT_FAILED)
                }
            }
        }
        Command::Context { commit, no_ai, print } => {
            context(system, (commit, no_ai, print), stdout, stderr)
        }
        other => inspect(system, &other, stdout, stderr),
    }
}

/// The wall clock in seconds.
fn unix_now(system: &dyn System) -> u64 {
    system.now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::Cli;

    fn title(args: &[&str]) -> Option<&'static str> {
        let cli = Cli::try_parse_from(std::iter::once("devbox").chain(args.iter().copied()));
        cli.ok().and_then(|cli| cli.command.activity()).map(|(title, _)| title)
    }

    /// Every command and flag whose help says it reads standard input, as clap defines them.
    fn said_to_read_stdin(command: &clap::Command, path: &str, found: &mut Vec<String>) {
        let reads = |help: Option<&clap::builder::StyledStr>| {
            help.map(ToString::to_string)
                .is_some_and(|help| help.contains("stdin") || help.contains("standard input"))
        };
        if reads(command.get_about()) {
            found.push(path.to_owned());
        }
        for arg in command.get_arguments() {
            if reads(arg.get_help()) {
                found.push(format!(
                    "{path} {}",
                    arg.get_long()
                        .map_or_else(|| arg.get_id().to_string(), |long| format!("--{long}"),)
                ));
            }
        }
        for sub in command.get_subcommands() {
            said_to_read_stdin(sub, format!("{path} {}", sub.get_name()).trim(), found);
        }
    }

    /// What reads its standard input is one list, `Command::input`, held to
    /// clap's definitions: a command or flag whose help says it reads standard input is given
    /// it by `run`, or is named here with why not.
    #[test]
    fn every_command_that_reads_standard_input_is_given_it() {
        use clap::CommandFactory;
        let mut said = Vec::new();
        said_to_read_stdin(&Cli::command(), "", &mut said);
        said.sort();
        // What clap says reads it, the words that run it, and whether `run` reads it for it.
        let known: [(&str, &[&str], bool); 5] = [
            ("nudge --answer", &["nudge", "--answer"], true),
            ("nudge --tell", &["nudge", "--tell"], true),
            ("session hook", &["session", "hook", "claude", "working"], true),
            // A key a person pastes: `setup::ssh::accepted` reads the terminal as a file.
            ("ssh keys add", &["ssh", "keys", "add", "-"], false),
            ("ssh keys add key", &["ssh", "keys", "add", "-"], false),
        ];
        assert_eq!(said, known.map(|(what, ..)| what.to_owned()), "what clap says reads stdin");
        for (what, words, given) in known {
            let cli = Cli::try_parse_from(std::iter::once("devbox").chain(words.iter().copied()));
            let input = cli.ok().and_then(|cli| cli.command.input());
            assert_eq!(input.is_some(), given, "{what}");
        }
        // And nothing that does not say so is given it.
        for words in [&["nudge"][..], &["nudge", "--wait", "1"], &["session", "env"], &["busy"]] {
            let cli = Cli::try_parse_from(std::iter::once("devbox").chain(words.iter().copied()));
            assert_eq!(cli.ok().and_then(|cli| cli.command.input()), None, "{words:?}");
        }
    }

    #[test]
    fn a_dry_run_of_clean_says_it_is_looking_not_cleaning() {
        assert_eq!(title(&["clean", "--dry-run"]), Some("Looking at what closed terminals left"));
        assert_eq!(title(&["clean"]), Some("Cleaning up after closed terminals"));
    }
}
