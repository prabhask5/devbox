//! The `devbox` command line. [`run`] is the whole program, so tests and embedders can drive it
//! with their own arguments and output streams.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write;
use std::process::ExitCode;

use std::path::PathBuf;

pub mod alerts;
pub mod busy;
pub mod elevate;
pub mod maintain;
pub mod ui;
pub mod wake;

use clap::{Args, Parser, Subcommand, ValueEnum};
use devbox_core::render;
use devbox_core::setup::{
    self, Confirm, DownOptions, PasswordOptions, Paths, Plan, Routing, SecretString, StatusOptions,
    UpOptions, Yes,
};
use devbox_core::system::{Host, System};
use devbox_sync::{Event, SyncStatus};
use serde_json::{Map, Value};
use std::time::Duration;
use ui::Tone;

/// The version this build says it is: the release it was built for (`DEVBOX_VERSION` at build
/// time, set by the release workflow), or the crate's own for a build from a checkout.
const VERSION: &str = match option_env!("DEVBOX_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// A personal development machine on your own server.
#[derive(Parser)]
#[command(name = "devbox", version = VERSION, propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Set up or rebuild everything on this host
    Up(Box<UpArgs>),
    /// Undo routing, firewall and config changes, restoring what was there
    Down {
        /// Also delete the VM, if `devbox up` created it
        #[arg(long)]
        destroy: bool,
        /// Show what would be undone and change nothing
        #[arg(long)]
        dry_run: bool,
        /// Do not ask before undoing
        #[arg(long)]
        yes: bool,
    },
    /// Install the newest release of devbox, set it up, and go back if that fails
    Update {
        /// Install this release (a tag such as v2.3.0) instead of the newest, or go back to it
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
    /// Show the VM, gateway, routing and health on one screen
    Status {
        /// Print it as JSON
        #[arg(long)]
        json: bool,
    },
    /// Run every check and print the fix for each failure
    Doctor {
        /// Print the checks as JSON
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
    /// Rotate the password that wakes the VM
    Password {
        /// Which password to rotate
        which: PasswordKind,
        /// A file with the new password, instead of being asked for it
        #[arg(long, value_name = "FILE")]
        password_file: Option<PathBuf>,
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
    },
    /// In the VM: whether anything runs that should keep it awake
    Busy {
        /// Print it as JSON
        #[arg(long)]
        json: bool,
    },
    /// In the VM, after it wakes: set the clock, then sync the repositories
    Wake {
        /// Print progress as one JSON object per line
        #[arg(long)]
        json: bool,
        /// The right time, in Unix seconds (the gateway sends the host's)
        #[arg(long, value_name = "UNIX SECONDS")]
        now: Option<u64>,
    },
    /// In the VM: upgrade packages, code-server and agents, if due
    Maintain {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
        /// Run even when the last maintenance was recent
        #[arg(long)]
        force: bool,
    },
    /// In the VM: push agent alerts to your phone (the devbox-alerts service runs this)
    Alerts {
        #[command(subcommand)]
        command: Option<AlertsCommand>,
    },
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
enum SshCommand {
    /// List the keys that are let in, add one or remove one
    Keys {
        #[command(subcommand)]
        action: Option<KeysAction>,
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
    /// The SSH host, the gateway's host key and whether the VM lets the gateway in
    Status {
        /// Print it as JSON
        #[arg(long)]
        json: bool,
    },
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
    /// Let the phone in: a QR code of a one-time link where it pastes its public key
    Pair {
        /// The name the key gets
        #[arg(long, default_value = "phone")]
        name: String,
    },
    /// Take a key away, by its name or its fingerprint
    Remove {
        /// The name or the fingerprint
        which: String,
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
    /// Use an instance that exists already; its disk and data are kept
    #[arg(long)]
    adopt: bool,
    /// vCPUs of a new VM [default: 3]
    #[arg(long)]
    cpu: Option<u32>,
    /// Memory of a new VM [default: 5GiB]
    #[arg(long)]
    memory: Option<String>,
    /// Disk of a new VM [default: 60GiB]
    #[arg(long)]
    disk: Option<String>,
    /// Image of a new VM [default: images:ubuntu/26.04/cloud]
    #[arg(long)]
    image: Option<String>,
    /// The user in the VM [default: the user who ran sudo]
    #[arg(long)]
    user: Option<String>,
    /// Your dotfiles repository, cloned into the VM and applied
    #[arg(long, value_name = "GIT URL")]
    dotfiles: Option<String>,
    /// Idle time before the VM sleeps [default: 15m]
    #[arg(long, value_name = "DURATION")]
    idle: Option<String>,
    /// Agents not to install (claude, codex, opencode)
    #[arg(long, value_name = "AGENTS", value_delimiter = ',')]
    no_agents: Vec<String>,
    /// How the hosts are routed to the gateway [default: traefik-file]
    #[arg(long)]
    routing: Option<RoutingKind>,
    /// The Traefik dynamic configuration file to write
    #[arg(long, value_name = "PATH")]
    traefik_file: Option<PathBuf>,
    /// What manages this host's firewall [default: found out; moi where moi is installed]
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
    /// Give the VM this host's GitHub token: from gh, or from the environment
    #[arg(long, value_name = "SOURCE")]
    github_token_from: Option<TokenSource>,
    /// SSH public keys for a new VM's user [default: the keys you log in with]
    #[arg(long, value_name = "FILE")]
    ssh_keys: Option<PathBuf>,
    /// A file with the password that wakes the VM
    #[arg(long, value_name = "FILE")]
    wake_password_file: Option<PathBuf>,
    /// A directory with devbox built for the VM, instead of a release
    #[arg(long, value_name = "DIR")]
    binaries: Option<PathBuf>,
    /// Leave a sleeping VM asleep when all it lacks is this host's new release; the gateway
    /// brings that in when it next wakes (what `devbox update` runs)
    #[arg(long, hide = true)]
    keep_asleep: bool,
    /// The release to install, on this host when it has none and in the VM [default: the newest final release]
    #[arg(long, value_name = "TAG")]
    release: Option<String>,
    /// Stop when devbox is not installed on this host, instead of installing a release
    #[arg(long)]
    no_install: bool,
    /// Do not snapshot an existing VM before changing it
    #[arg(long)]
    no_snapshot: bool,
    /// Leave an adopted VM's scheduled Incus snapshots as they are
    #[arg(long)]
    keep_snapshot_schedule: bool,
    /// Show what would change and change nothing
    #[arg(long)]
    dry_run: bool,
    /// Do not ask before applying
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
    /// An iptables-restore rules file applied by host-firewall.service
    HostFirewall,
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
    /// The password that wakes the VM
    Wake,
}

impl Command {
    /// The command as one activity on a terminal: what it is doing and why it takes a while,
    /// shown when it runs for more than a moment. `None` for a command that is quick, that
    /// keeps the terminal for itself, or whose output a program reads line by line.
    fn activity(&self) -> Option<(&'static str, Option<&'static str>)> {
        Some(match self {
            Self::Up(_) => ("Setting up devbox", None),
            Self::Down { .. } => ("Taking devbox down", None),
            Self::Update { .. } => ("Updating devbox", None),
            Self::Status { .. } => (
                "Asking the gateway and Incus how things are",
                Some("Reading the VM's state, the gateway's health and the release"),
            ),
            Self::Doctor { .. } => (
                "Checking everything devbox depends on",
                Some(
                    "Incus, the VM, the gateway, routing, the firewall and the SSH port, one by one",
                ),
            ),
            Self::Ntfy { .. } => ("Working on phone notifications", None),
            Self::Sync { list: false, .. } => ("Syncing repositories", None),
            Self::Context { print: false, .. } => ("Writing the context", None),
            Self::Wake { .. } => {
                ("Waking up", Some("Fixing the clock after sleep, then syncing your repositories"))
            }
            Self::Maintain { .. } => ("Maintaining the VM", None),
            // `ssh` reads keys from the terminal and has a task of its own where it waits.
            Self::Ssh { .. }
            | Self::Password { .. }
            | Self::Sync { .. }
            | Self::Context { .. }
            | Self::Busy { .. }
            | Self::Alerts { .. } => return None,
        })
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Up(_) => "up",
            Self::Down { .. } => "down",
            Self::Update { .. } => "update",
            Self::Status { .. } => "status",
            Self::Doctor { .. } => "doctor",
            Self::Ssh { .. } => "ssh",
            Self::Ntfy { .. } => "ntfy",
            Self::Password { .. } => "password",
            Self::Sync { .. } => "sync",
            Self::Context { .. } => "context",
            Self::Busy { .. } => "busy",
            Self::Wake { .. } => "wake",
            Self::Maintain { .. } => "maintain",
            Self::Alerts { .. } => "alerts",
        }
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
                let repos =
                    if *local == 1 { "1 repo".to_owned() } else { format!("{local} repos") };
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
    done: u64,
    total: u64,
}

impl SyncBar {
    fn new() -> Self {
        Self { task: None, done: 0, total: 0 }
    }

    fn see(&mut self, event: &Event) {
        match event {
            Event::Start { local, new } => {
                self.total = u64::try_from(local + new).unwrap_or(u64::MAX);
                let task = ui::current().task("Syncing repositories").explain(
                    "Fetching every repository and fast-forwarding the clean ones; local changes are never touched",
                );
                task.count(0, self.total);
                self.task = Some(task);
            }
            Event::Begin(name) => {
                if let Some(task) = &self.task {
                    task.say(&format!("fetching {name}"));
                }
            }
            Event::Repo(_) => {
                self.done += 1;
                if let Some(task) = &self.task {
                    task.count(self.done, self.total);
                }
            }
            Event::Done => {
                if let Some(task) = self.task.take() {
                    task.done(Some(&format!("{} of {}", self.done, self.total)));
                }
            }
        }
    }
}

/// Runs a sync while holding the lock, keeping its results for a `devbox wake` that waits.
fn locked_sync(
    system: &dyn System,
    options: &devbox_sync::Options,
    report: &mut dyn FnMut(&Event),
) -> Result<Vec<devbox_sync::RepoResult>, devbox_sync::Error> {
    let _lock = wake::SyncLock::take(system, &options.state_dir);
    let results = devbox_sync::sync(system, options, report)?;
    if options.only.is_none() {
        wake::save_results(system, &options.state_dir, &results);
    }
    Ok(results)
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
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(stderr, "devbox sync: {error}");
            ExitCode::from(EXIT_FAILED)
        }
    }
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

/// The owner's home, from `HOME`.
fn home(system: &dyn System) -> PathBuf {
    PathBuf::from(system.env("HOME").filter(|h| !h.is_empty()).unwrap_or_else(|| "/".to_owned()))
}

/// The dotfiles manifest's settings, or the defaults when there is none. A manifest that cannot
/// be read is said on `stderr` and the defaults are used: nothing in the VM stops for it.
fn manifest(system: &dyn System, stderr: &mut dyn Write) -> devbox_core::config::DotfilesManifest {
    let dir = system
        .env("DEVBOX_DOTFILES")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home(system).join("dotfiles"), PathBuf::from);
    let text =
        system.read(&dir.join("devbox.toml")).map(|b| String::from_utf8_lossy(&b).into_owned());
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

/// Whether this is the VM: the program that does devbox's work as root there is installed, and
/// the host's config is not.
fn in_vm(system: &dyn System) -> bool {
    system.exists(std::path::Path::new(maintain::ROOT))
        && !system.exists(&Paths::from_env(system).etc.join("devbox.toml"))
}

/// `devbox status` in the VM: versions, the last sync and maintenance, what keeps it awake.
fn vm_status(
    system: &dyn System,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    use devbox_core::time::rfc3339;
    let state_dir = devbox_sync::Options::from_env(system).state_dir;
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
    let found = busy::check(
        system,
        &busy::Options {
            proc: PathBuf::from("/proc"),
            state_dir: state_dir.clone(),
            idle: manifest(system, stderr).idle,
        },
    );
    let at = |secs: u64| rfc3339(i64::try_from(secs).unwrap_or(0));
    let count = |status: SyncStatus| results.iter().filter(|r| r.status == status).count();
    if json {
        let value = serde_json::json!({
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
        let _ = writeln!(stdout, "{value}");
        return ExitCode::SUCCESS;
    }
    let none = || "not installed".to_owned();
    let mut text = format!("devbox {VERSION}, in the VM\n");
    let rex = package("rex").map_or_else(none, |v| {
        format!(
            "{v} ({})",
            if rex_answers { "the server answers" } else { "the server does not answer" }
        )
    });
    let _ = writeln!(text, "  rex           {rex}");
    let _ = writeln!(text, "  code-server   {}", package("code-server").unwrap_or_else(none));
    let sync_line = match synced {
        None => "never".to_owned(),
        Some(secs) => {
            let mut line = format!("{} · {} repos", at(secs), results.len());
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
    let _ = writeln!(text, "  last sync     {sync_line}");
    let maintained = maintenance.as_ref().and_then(|m| {
        let finished = m.get("finished_at")?.as_u64()?;
        let ok = m.get("ok").and_then(Value::as_bool).unwrap_or(false);
        Some(format!("{} · {}", at(finished), if ok { "ok" } else { "had problems" }))
    });
    let _ = writeln!(text, "  maintenance   {}", maintained.unwrap_or_else(|| "never".to_owned()));
    let awake = if found.busy {
        found.human().lines().map(|l| l.trim_start_matches("busy: ")).collect::<Vec<_>>().join("; ")
    } else {
        found.human().trim_end().to_owned()
    };
    let _ = writeln!(text, "  activity      {awake}");
    let _ = write!(stdout, "{text}");
    ExitCode::SUCCESS
}

/// `/proc`, or `DEVBOX_PROC` (for measuring on a machine that is not a VM).
fn proc_dir(system: &dyn System) -> PathBuf {
    system
        .env("DEVBOX_PROC")
        .filter(|p| !p.is_empty())
        .map_or_else(|| PathBuf::from("/proc"), PathBuf::from)
}

/// `devbox busy`.
fn busy(
    system: &dyn System,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let options = busy::Options {
        proc: proc_dir(system),
        state_dir: devbox_sync::Options::from_env(system).state_dir,
        idle: manifest(system, stderr).idle,
    };
    let found = busy::check(system, &options);
    let _ = if json {
        writeln!(stdout, "{}", found.json())
    } else {
        write!(stdout, "{}", found.human())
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
        // A sync runs already (the timer, the owner, an earlier wake): its results are this one's.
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
        locked_sync(system, &options, &mut report).map(|_| ())
    };
    let took_ms =
        u64::try_from(system.monotonic().saturating_sub(started).as_millis()).unwrap_or(u64::MAX);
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
    let config = manifest(system, stderr).maintain;
    let options = maintain::Options {
        home: home(system),
        state_dir: devbox_sync::Options::from_env(system).state_dir,
        every: devbox_core::config::duration(&config.every)
            .unwrap_or(std::time::Duration::from_hours(24)),
        force,
    };
    let task = ui::current()
        .task("Maintaining the VM")
        .explain("Upgrading Rex, code-server, the OS packages and the agents; whatever breaks is put back")
        .expect(Duration::from_mins(3));
    let report = maintain::maintain(system, &options);
    task.end(report.ok, "something failed and was put back");
    let _ = if json {
        writeln!(stdout, "{}", report.json())
    } else {
        write!(stdout, "{}", ui::current().highlight(&report.human()))
    };
    if report.ok { ExitCode::SUCCESS } else { ExitCode::from(EXIT_MAINTENANCE_FAILED) }
}

/// The ntfy settings in the VM.
fn ntfy_settings(system: &dyn System) -> Result<devbox_core::config::NtfySettings, String> {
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
fn ask(system: &dyn System, question: &str, secret: bool) -> Option<String> {
    let script = if secret {
        "printf '%s' \"$1\" >/dev/tty; stty -echo </dev/tty; IFS= read -r answer </dev/tty; stty echo </dev/tty; printf '\\n' >/dev/tty; printf '%s' \"$answer\""
    } else {
        "printf '%s' \"$1\" >/dev/tty; IFS= read -r answer </dev/tty; printf '%s' \"$answer\""
    };
    let command = devbox_core::system::Command::new("sh", ["-c", script, "sh", question]);
    let output = ui::current().pause(|| system.run(&command)).ok()?;
    output.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What is asked when there is no GitHub token.
const GITHUB_TOKEN_QUESTION: &str = "\
There is no GitHub token on this host, so the VM would not clone or sync your repositories.
Make one at https://github.com/settings/tokens/new?scopes=repo,read:org&description=devbox
with the scopes repo, and read:org for repositories of organizations; or run `gh auth login`
and then devbox up again. It is kept in /etc/devbox/github-token (mode 0600).
GitHub token (not shown; Enter to go on without): ";

/// A password from a file (its first line), or asked for twice on the terminal.
fn password(
    system: &dyn System,
    file: Option<&PathBuf>,
    what: &str,
    may_ask: bool,
) -> Result<Option<SecretString>, String> {
    if let Some(file) = file {
        let text = system.read(file).map_err(|err| format!("{}: {err}", file.display()))?;
        let line = String::from_utf8_lossy(&text).lines().next().unwrap_or_default().to_owned();
        if line.is_empty() {
            return Err(format!("{} is empty", file.display()));
        }
        return Ok(Some(SecretString::new(line)));
    }
    if !may_ask {
        return Ok(None);
    }
    let first = ask(system, &format!("{what}: "), true).ok_or_else(|| {
        format!("{what} is needed and there is no terminal to ask on: pass it in a file")
    })?;
    if first.is_empty() {
        return Err(format!("{what} must not be empty"));
    }
    if ask(system, &format!("{what}, again: "), true).as_deref() != Some(first.as_str()) {
        return Err("the two do not match".to_owned());
    }
    Ok(Some(SecretString::new(first)))
}

fn agreed(system: &dyn System, question: &str) -> bool {
    matches!(ask(system, question, false).unwrap_or_default().trim(), "y" | "Y" | "yes")
}

/// The answer to "apply this plan?" when it was given before `up` was called, and the steps
/// printed as they are applied: plain lines, or on a terminal one live task per step with what
/// it does and about how long it takes.
struct Applying<'a> {
    stdout: &'a mut dyn Write,
    started: bool,
    /// The number of the last step, for `[3/13]`.
    steps: usize,
    task: Option<ui::Task>,
}

impl Applying<'_> {
    /// Ends the step on the screen: done, or where `up` stopped.
    fn end(&mut self, failed: Option<&str>) {
        if let Some(task) = self.task.take() {
            match failed {
                None => task.done(None),
                Some(why) => task.fail(why),
            }
        }
    }
}

impl Confirm for Applying<'_> {
    fn confirm(&mut self, _: &Plan) -> bool {
        true
    }

    fn progress(&mut self, step: &str) {
        let ui = ui::current();
        if !ui.live() {
            if !self.started {
                let _ = writeln!(self.stdout);
                self.started = true;
            }
            let _ = writeln!(self.stdout, "{step}");
            let _ = self.stdout.flush();
            return;
        }
        if !self.started {
            let _ = writeln!(self.stdout);
        }
        self.started = true;
        // A step starts as " 3. Title"; anything else is a note from inside the step.
        let numbered = step
            .trim_start()
            .split_once(". ")
            .and_then(|(number, title)| Some((number.parse::<usize>().ok()?, title)));
        match numbered {
            Some((number, title)) => {
                self.end(None);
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

fn up_options(system: &dyn System, args: &UpArgs) -> UpOptions {
    UpOptions {
        paths: Paths::from_env(system),
        domain: args.domain.clone(),
        code_host: args.code_host.clone(),
        ssh_host: args.ssh_host.clone(),
        instance: args.instance.clone(),
        adopt: args.adopt,
        cpu: args.cpu,
        memory: args.memory.clone(),
        disk: args.disk.clone(),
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
                FirewallKind::HostFirewall => "host-firewall",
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
        no_snapshot: args.no_snapshot,
        keep_snapshot_schedule: args.keep_snapshot_schedule,
        keep_asleep: args.keep_asleep,
        ssh_keys: args.ssh_keys.clone(),
        binaries: args.binaries.clone(),
        release: args.release.clone(),
        dry_run: true,
    }
}

/// `devbox up`: the plan, a question, and its application. The library does the work; here
/// the password is read or asked for, the question is put, and the report is printed.
fn up(
    system: &dyn System,
    args: &UpArgs,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let mut options = up_options(system, args);
    let mut failed = |message: &str| {
        let _ = writeln!(stderr, "{message}");
        ExitCode::from(EXIT_FAILED)
    };
    match password(system, args.wake_password_file.as_ref(), "the wake password", false) {
        Ok(wake) => options.wake_password = wake,
        Err(why) => return failed(&format!("devbox up: {why}")),
    }
    match password(system, args.ntfy_token_file.as_ref(), "the ntfy token", false) {
        Ok(token) => options.ntfy_token = token,
        Err(why) => return failed(&format!("devbox up: {why}")),
    }
    let first = !system.exists(&options.paths.ntfy());
    // First the plan, which asks for nothing and changes nothing.
    let looking = ui::current().task("Looking at this host").explain(
        "Reading Incus, Traefik, the firewall and GitHub's releases to work out what to change; nothing is changed yet",
    );
    let mut planned = match setup::up(system, &options, &mut Yes) {
        Ok(report) => report,
        Err(error) => {
            looking.fail("");
            return failed(&error.to_string());
        }
    };
    looking.done(None);
    // Without a GitHub token the VM syncs no repositories: one is asked for, and the plan made
    // again with it.
    if !args.dry_run
        && !args.yes
        && devbox_core::github::token(system).is_none()
        && let Some(token) = ask(system, GITHUB_TOKEN_QUESTION, true)
            .map(|token| token.trim().to_owned())
            .filter(|token| !token.is_empty())
    {
        options.new_github_token = Some(SecretString::new(token));
        planned = match setup::up(system, &options, &mut Yes) {
            Ok(report) => report,
            Err(error) => return failed(&error.to_string()),
        };
    }
    let _ = write!(stdout, "{}", human(&planned));
    if args.dry_run {
        return ExitCode::SUCCESS;
    }
    let needs_wake = planned.plan.needs_wake_password;
    let changes = planned.changes > 0 || needs_wake;
    if changes && !args.yes && !agreed(system, "Apply? [y/N] ") {
        let _ = writeln!(stdout, "Nothing was changed.");
        return ExitCode::SUCCESS;
    }
    if needs_wake {
        match password(system, None, "The password that wakes the VM", !args.yes) {
            Ok(wake) => options.wake_password = options.wake_password.or(wake),
            Err(why) => return failed(&format!("devbox up: {why}")),
        }
    }
    options.dry_run = false;
    let steps = planned.plan.steps.iter().map(|step| usize::from(step.number)).max().unwrap_or(0);
    let mut applying = Applying { stdout, started: false, steps, task: None };
    let applied = setup::up(system, &options, &mut applying);
    applying.end(applied.as_ref().err().map(|_| "stopped here"));
    let started = applying.started;
    match applied {
        Ok(report) => {
            let _ = write!(stdout, "{}", ui::current().highlight(&render::outcome(&report)));
            if first && report.outcome == setup::Outcome::Applied {
                welcome(system, &options.paths, args.yes, stdout);
            }
            ExitCode::SUCCESS
        }
        Err(error) if started => failed(&format!("\ndevbox up stopped: {error}")),
        Err(error) => failed(&error.to_string()),
    }
}

/// The end of a first `up`: the phone subscribes to the pushes, a test push checks it, and the
/// Rex app's key is let in.
fn welcome(system: &dyn System, paths: &Paths, yes: bool, stdout: &mut dyn Write) {
    let options = setup::phone::NtfyOptions { paths: paths.clone() };
    let sending = ui::current().task("Sending a test push to your phone");
    let sent = setup::phone::test(system, &options);
    drop(sending);
    match sent {
        Ok(report) => {
            let _ = write!(stdout, "\n{}", human(&report));
        }
        Err(error) => {
            let _ = writeln!(stdout, "\nThe test push was not sent: {error}");
            return;
        }
    }
    if yes {
        return;
    }
    let got = ask(system, "Did your phone get the test push? [Y/n] ", false);
    if got.as_deref().is_some_and(|answer| matches!(answer.trim(), "n" | "N" | "no")) {
        let _ = writeln!(
            stdout,
            "Check that the ntfy app is subscribed to the address above (on that server), and that notifications are allowed for it in the phone's settings. Then `devbox ntfy test` sends another."
        );
    }
    let key = ask(
        system,
        "\nThe Rex app's public key, to let it in (in Rex: the host's settings, Copy Public Key), or Enter to skip: ",
        false,
    );
    if let Some(key) = key.map(|key| key.trim().to_owned()).filter(|key| !key.is_empty()) {
        let ssh = setup::ssh::SshOptions { paths: paths.clone() };
        let said = match setup::ssh::add_key(system, &ssh, &key, Some("rex")) {
            Ok(change) => human(&change),
            Err(error) => format!("{error}\nLet it in later with `devbox ssh keys add`.\n"),
        };
        let _ = write!(stdout, "{said}");
    }
}

/// `devbox down`: everything `up` changed on the host, back as it was.
fn down(
    system: &dyn System,
    (destroy, dry_run, yes): (bool, bool, bool),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let question = "Undo what `devbox up` changed on this host (routing, firewall, config, Incus settings)? [y/N] ";
    if !yes && !dry_run && !agreed(system, question) {
        let _ = writeln!(stdout, "Nothing was changed.");
        return ExitCode::SUCCESS;
    }
    let options =
        DownOptions { paths: Paths::from_env(system), destroy, dry_run, firewall_manager: None };
    let task = ui::current()
        .task(if dry_run { "Working out what to undo" } else { "Undoing what devbox up changed" })
        .explain("Routing, firewall rules, config and Incus settings go back to what was saved before `up`")
        .expect(Duration::from_secs(if destroy { 30 } else { 10 }));
    let undone = setup::down(system, &options);
    task.end(undone.is_ok(), "stopped");
    match undone {
        Ok(report) => {
            let _ = write!(stdout, "{}", human(&report));
            ExitCode::SUCCESS
        }
        Err(error) => {
            let _ = writeln!(stderr, "devbox down stopped: {error}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

fn update(
    system: &dyn System,
    release: Option<String>,
    (dry_run, yes, json): (bool, bool, bool),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let options = setup::update::UpdateOptions { paths: Paths::from_env(system), release, dry_run };
    if !yes && !dry_run {
        let plan = setup::update::UpdateOptions { dry_run: true, ..options.clone() };
        let checking = ui::current()
            .task("Checking for a new release")
            .explain("Asking GitHub for devbox's releases");
        let checked = setup::update::update(system, &plan);
        drop(checking);
        match checked {
            Ok(report) if report.outcome == setup::update::UpdateOutcome::UpToDate => {
                let _ = write!(stdout, "{}", shown(&report, json));
                return ExitCode::SUCCESS;
            }
            Ok(report) => {
                let _ = write!(
                    stdout,
                    "{}",
                    human(&report)
                        .replace("Nothing was changed: run it without --dry-run to update.\n", "")
                );
            }
            Err(error) => {
                let _ = writeln!(stderr, "devbox update: {error}");
                return ExitCode::from(EXIT_FAILED);
            }
        }
        if !agreed(system, "Update devbox? [y/N] ") {
            let _ = writeln!(stdout, "Nothing was changed.");
            return ExitCode::SUCCESS;
        }
    }
    let task = ui::current()
        .task(if dry_run { "Checking for a new release" } else { "Updating devbox" })
        .explain("Download, check, install, restart the gateway and set up again; any failure goes back to the release before")
        .expect(Duration::from_secs(if dry_run { 3 } else { 60 }));
    let updated = setup::update::update(system, &options);
    match &updated {
        Ok(report) if report.ok() => task.done(None),
        Ok(_) => task.fail("went back to the release before"),
        Err(_) => task.fail("stopped"),
    }
    match updated {
        Ok(report) => {
            let _ = write!(stdout, "{}", shown(&report, json));
            if report.ok() { ExitCode::SUCCESS } else { ExitCode::from(EXIT_FAILED) }
        }
        Err(error) => {
            let _ = writeln!(stderr, "devbox update: {error}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// Exit code of `devbox doctor` when a check failed.
pub const EXIT_UNHEALTHY: u8 = 1;

fn shown(report: &impl render::Report, json: bool) -> String {
    if json { render::json(report) } else { human(report) }
}

/// A report for people, coloured on a terminal ([`ui::highlight`]); the same text otherwise.
fn human(report: &impl render::Report) -> String {
    ui::current().highlight(&render::human(report))
}

/// What a step of `devbox up` does, in plain words, and about how long it takes. The times
/// are what a small server takes; the bar says "taking longer than usual" past them.
fn step_story(title: &str) -> (&'static str, u64) {
    match title {
        "Preflight" => ("Checking that this host has what devbox needs", 3),
        "Release" => ("Downloading devbox's release and installing it on this host", 30),
        "Snapshots" => {
            ("Taking a snapshot of the VM first, so that it can be put back as it was", 20)
        }
        "Gateway user and keys" => ("Making the gateway's own user and its SSH keys", 3),
        "Secrets" => ("Storing the wake password and tokens, readable by root only", 2),
        "Incus instance" => (
            "Creating or adjusting the VM in Incus; a new VM downloads its Ubuntu image first, which takes a few minutes",
            90,
        ),
        "Provision the VM" => (
            "Installing Rex, code-server and devbox inside the VM: the longest step, mostly downloads",
            180,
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

/// `devbox ssh`: the keys let in, the block for a computer, pairing the phone.
fn ssh(
    system: &dyn System,
    paths: &Paths,
    command: &SshCommand,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<(String, u8), String> {
    use setup::ssh;
    let options = ssh::SshOptions { paths: paths.clone() };
    let failed = |error: setup::SetupError| error.to_string();
    match command {
        SshCommand::Keys { action: None, json } => {
            ssh::keys(system, &options).map(|report| (shown(&report, *json), 0)).map_err(failed)
        }
        SshCommand::Keys { action: Some(KeysAction::Add { key, name }), json } => {
            if key == "-" {
                let _ = writeln!(
                    stderr,
                    "Reading the public key from standard input: paste it, then Enter and Ctrl-D."
                );
            }
            ssh::add_key(system, &options, key, name.as_deref())
                .map(|report| (shown(&report, *json), 0))
                .map_err(failed)
        }
        SshCommand::Keys { action: Some(KeysAction::Pair { name }), json } => {
            let link = ssh::pair(system, &options, name).map_err(failed)?;
            let _ = write!(stdout, "{}", shown(&link, *json));
            let _ = stdout.flush();
            let waiting = ui::current()
                .task("Waiting for the phone")
                .explain("Scan the code or open the link on the phone; this ends by itself once Rex's key arrives");
            let paired = ssh::pair_wait(system, &options, &link);
            waiting.end(paired.is_ok(), "no key came");
            paired.map(|report| (shown(&report, *json), 0)).map_err(failed)
        }
        SshCommand::Keys { action: Some(KeysAction::Remove { which }), json } => {
            ssh::remove_key(system, &options, which)
                .map(|report| (shown(&report, *json), 0))
                .map_err(failed)
        }
        SshCommand::Connect { name, port, json } => {
            ssh::connect(system, &options, Some(name), Some(*port))
                .map(|report| (shown(&report, *json), 0))
                .map_err(failed)
        }
        SshCommand::Status { json } => {
            ssh::status(system, &options).map(|report| (shown(&report, *json), 0)).map_err(failed)
        }
    }
}

/// `devbox status`, `doctor`, `ssh` and `password`: looking at a host that is set up, and
/// changing what it lets in.
fn inspect(
    system: &dyn System,
    command: &Command,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let options = StatusOptions { paths: Paths::from_env(system) };
    let outcome: Result<(String, u8), String> = match command {
        Command::Status { json } => setup::status(system, &options)
            .map(|report| (shown(&report, *json), 0))
            .map_err(|error| error.to_string()),
        Command::Doctor { json } => {
            let report = setup::doctor(system, &options);
            Ok((shown(&report, *json), if report.ok() { 0 } else { EXIT_UNHEALTHY }))
        }
        Command::Ssh { command } => ssh(system, &options.paths, command, stdout, stderr),
        Command::Ntfy { command, json } => {
            let options = setup::phone::NtfyOptions { paths: options.paths.clone() };
            let done = match command {
                NtfyCommand::Show => setup::phone::show(system, &options),
                NtfyCommand::Test => {
                    let _sending = ui::current().task("Sending a test push");
                    setup::phone::test(system, &options)
                }
                NtfyCommand::Rotate => setup::phone::rotate(system, &options),
            };
            done.map(|report| (shown(&report, *json), 0)).map_err(|error| error.to_string())
        }
        Command::Password { which, password_file } => {
            let (kind, what) = match which {
                PasswordKind::Wake => {
                    (setup::PasswordKind::Wake, "The new password that wakes the VM")
                }
            };
            password(system, password_file.as_ref(), what, true).and_then(|new| {
                let options = PasswordOptions {
                    paths: options.paths.clone(),
                    kind,
                    new: new.unwrap_or_else(|| SecretString::new("")),
                };
                setup::password(system, &options)
                    .map(|report| (human(&report), 0))
                    .map_err(|error| error.to_string())
            })
        }
        _ => Ok((String::new(), 0)),
    };
    match outcome {
        Ok((text, code)) => {
            let _ = write!(stdout, "{text}");
            ExitCode::from(code)
        }
        Err(why) => {
            let _ = writeln!(stderr, "devbox {}: {why}", command.name());
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// `devbox context`: the facts about how the owner works, written where agents read them.
fn context(
    system: &dyn System,
    (commit, no_ai, print): (bool, bool, bool),
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    use devbox_context::Committed;
    let mut options = devbox_context::Options::from_env(system);
    (options.commit, options.ai, options.print) = (commit, !no_ai, print);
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
/// `stdout` and `stderr`. A host command typed without `sudo` starts devbox again through sudo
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
        None,
    );
    ui::install(ui::Ui::new(style, Box::new(std::io::stderr())));
    let terminal = ui::current();
    let (stdout, stderr) = (&mut terminal.out(stdout), &mut terminal.out(stderr));
    let host = Host::new();
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("devbox"));
    let env: Vec<String> =
        std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()).collect();
    match elevate::decide(&host, &args, &exe, &env) {
        Ok(elevate::Decision::Run) => run_on(&host, args, stdout, stderr),
        Ok(elevate::Decision::Sudo(command)) => match elevate::sudo(&command) {
            Ok(code) => ExitCode::from(code),
            Err(error) => {
                let _ = writeln!(stderr, "devbox: cannot start sudo: {error}");
                ExitCode::from(EXIT_FAILED)
            }
        },
        Err(message) => {
            let _ = writeln!(stderr, "devbox: {message}");
            ExitCode::from(EXIT_FAILED)
        }
    }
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
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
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
    let code = dispatch(system, cli, stdout, stderr);
    if let Some(activity) = activity {
        activity.finish(code == ExitCode::SUCCESS);
    }
    code
}

fn dispatch(
    system: &dyn System,
    cli: Cli,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    match cli.command {
        Command::Up(args) => up(system, &args, stdout, stderr),
        Command::Down { destroy, dry_run, yes } => {
            down(system, (destroy, dry_run, yes), stdout, stderr)
        }
        Command::Update { release, dry_run, yes, json } => {
            update(system, release, (dry_run, yes, json), stdout, stderr)
        }
        Command::Sync { list: true, json, .. } => list_repos(system, json, stdout, stderr),
        Command::Sync { json, repo, .. } => sync(system, json, repo, stdout, stderr),
        Command::Status { json } if in_vm(system) => vm_status(system, json, stdout, stderr),
        Command::Busy { json } => busy(system, json, stdout, stderr),
        Command::Wake { json, now } => wake(system, json, now, stdout, stderr),
        Command::Maintain { json, force } => maintain(system, json, force, stdout, stderr),
        Command::Alerts { command } => alerts(system, command.is_some(), stdout, stderr),
        Command::Context { commit, no_ai, print } => {
            context(system, (commit, no_ai, print), stdout, stderr)
        }
        other => inspect(system, &other, stdout, stderr),
    }
}
