//! Setting a host up for devbox, and undoing it: `devbox up` and `devbox down`.
//!
//! `up` is a plan — what is there, what will change — and then its application, step by step.
//! The plan holds the very actions that are applied, so what is shown is what is done. `down`
//! removes what `up` makes, and puts nothing back.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::Value;

use crate::firewall::{self, Manager, Rule};
use crate::incus::{Devices, Incus};
use crate::system::{Command, System};
use crate::talk;
use crate::{config, password};

mod down;
mod drive;
pub mod files;
pub mod host;
pub mod host_shell;
mod inspect;
pub mod pair;
pub mod phone;
mod resize;
mod rotate;
pub mod sleep;
pub mod ssh;
mod steps;
mod traefik;
pub mod update;
mod vm;

pub use vm::Taken;
/// A value as one word of a shell command, for an undo the user pastes.
pub(crate) use vm::quoted;
pub(crate) use vm::{metrics_freed, metrics_question};

pub use down::{DownOptions, DownReport, down};
pub(crate) use inspect::run_fix;
pub use inspect::{DoctorReport, StatusOptions, StatusReport, doctor, status};
pub(crate) use inspect::{render_doctor, render_status};
pub use rotate::{PasswordKind, PasswordOptions, PasswordReport, password};

/// A password on its way to being hashed: never printed, logged or serialized.
pub type SecretString = crate::secret::Secret;

/// Where devbox keeps its files on the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// The config directory, `/etc/devbox`.
    pub etc: PathBuf,
    /// The state directory, `/var/lib/devbox`.
    pub state: PathBuf,
    /// Where Incus listens.
    pub incus_socket: PathBuf,
    /// Where releases of devbox are installed, `/usr/local/lib/devbox`: `releases/<tag>/`, and
    /// `current`, a link to the one in use.
    pub lib: PathBuf,
    /// Where systemd units are installed, `/etc/systemd/system`.
    pub units: PathBuf,
}

impl Default for Paths {
    fn default() -> Self {
        Self {
            etc: PathBuf::from("/etc/devbox"),
            state: PathBuf::from("/var/lib/devbox"),
            incus_socket: PathBuf::from(crate::incus::SOCKET),
            lib: PathBuf::from("/usr/local/lib/devbox"),
            units: PathBuf::from("/etc/systemd/system"),
        }
    }
}

impl Paths {
    /// The usual places; `DEVBOX_CONFIG_DIR`, `DEVBOX_HOST_STATE_DIR`, `DEVBOX_INCUS_SOCKET`,
    /// `DEVBOX_LIB_DIR` and `DEVBOX_UNIT_DIR` override them.
    #[must_use]
    pub fn from_env(system: &dyn System) -> Self {
        let set = |name: &str, usual: &str| {
            PathBuf::from(
                system
                    .env(name)
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| usual.to_owned()),
            )
        };
        Self {
            etc: set("DEVBOX_CONFIG_DIR", "/etc/devbox"),
            state: set("DEVBOX_HOST_STATE_DIR", "/var/lib/devbox"),
            incus_socket: set("DEVBOX_INCUS_SOCKET", crate::incus::SOCKET),
            lib: set("DEVBOX_LIB_DIR", "/usr/local/lib/devbox"),
            units: set("DEVBOX_UNIT_DIR", "/etc/systemd/system"),
        }
    }

    /// The host config.
    #[must_use]
    pub fn config(&self) -> PathBuf {
        self.etc.join("devbox.toml")
    }

    /// The size asked for at the devbox's next sleep: written by `devbox up`, read by the gateway.
    #[must_use]
    pub(crate) fn resize(&self) -> PathBuf {
        self.etc.join("resize.json")
    }

    /// How much was written to the server's drive, night by night: written by `devbox update`.
    #[must_use]
    pub(crate) fn drive(&self) -> PathBuf {
        self.state.join("drive.json")
    }

    /// What became of the last size asked for: written by the gateway.
    #[must_use]
    pub(crate) fn resized(&self) -> PathBuf {
        self.state.join("gateway/resized.json")
    }

    /// The gateway's config.
    #[must_use]
    pub(crate) fn gateway_config(&self) -> PathBuf {
        self.etc.join("gateway.toml")
    }

    /// The host secrets.
    #[must_use]
    pub fn secrets(&self) -> PathBuf {
        self.etc.join("secrets.toml")
    }

    /// Where the gateway keeps its own SSH keys and when each of yours was last used.
    #[must_use]
    pub fn gateway_ssh(&self) -> PathBuf {
        self.state.join("gateway/ssh")
    }

    /// The keys the gateway's SSH server lets in: written by `devbox ssh keys`, read by the
    /// gateway.
    #[must_use]
    pub fn authorized_keys(&self) -> PathBuf {
        self.etc.join("authorized_keys")
    }

    /// A pairing link that is open: the SHA-256 of its token, the name and when it expires.
    /// Written by `devbox ssh keys pair`, read by the gateway.
    #[must_use]
    pub fn pair(&self) -> PathBuf {
        self.etc.join("pair.json")
    }

    /// The SSH host's public name, for the gateway's SSH server: in what a refused client is
    /// told, and resolved to the house's own address, which is never banned. Written by `devbox up`.
    #[must_use]
    pub(crate) fn ssh_host_file(&self) -> PathBuf {
        self.etc.join("ssh-host.json")
    }

    /// The addresses whose SSH ban is lifted: written by `devbox ssh unban`, read by the gateway.
    #[must_use]
    pub fn ssh_unban(&self) -> PathBuf {
        self.etc.join("ssh-unban.json")
    }

    /// The key a pairing link brought: written by the gateway, read by `devbox ssh keys pair`.
    #[must_use]
    pub(crate) fn pair_received(&self) -> PathBuf {
        self.state.join("gateway/pair-received.json")
    }

    /// The ntfy settings: where pushes to the user's phone go.
    #[must_use]
    pub fn ntfy(&self) -> PathBuf {
        self.etc.join("ntfy.toml")
    }

    /// The GitHub token `devbox up` asked for, when neither the environment nor `gh` had one.
    #[must_use]
    pub fn github_token(&self) -> PathBuf {
        self.etc.join("github-token")
    }

    /// The release in use: a link to `releases/<tag>`.
    #[must_use]
    pub fn current(&self) -> PathBuf {
        self.lib.join("current")
    }

    /// What `up` remembers about the VM it provisioned.
    #[must_use]
    pub fn provisioned(&self) -> PathBuf {
        self.state.join("provisioned.json")
    }
}

/// How the public hosts reach the gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routing {
    /// A Traefik dynamic configuration file.
    TraefikFile,
    /// Not devbox's business: say what to route.
    None,
}

/// What `devbox up` was asked for. `None` is "as it is, or the default".
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // one for each switch of `devbox up`
pub struct UpOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
    /// The domain the hosts are under; needed the first time.
    pub domain: Option<String>,
    /// The editor's host, when it is not `code.<domain>`.
    pub code_host: Option<String>,
    /// The SSH host, when it is not `devbox.<domain>`.
    pub ssh_host: Option<String>,
    /// The Incus instance.
    pub instance: Option<String>,
    /// Set aside an instance with that name which devbox did not make (stopped and renamed
    /// `<name>-old`, never deleted): what the user answered when asked. Without it, `up` stops
    /// at such an instance.
    pub set_aside: bool,
    /// vCPUs, of a new instance or for the one that is there.
    pub cpu: Option<u32>,
    /// Memory, of a new instance or for the one that is there.
    pub memory: Option<String>,
    /// The root disk, of a new instance or for the one that is there: a size, or `auto`.
    pub disk: Option<String>,
    /// Shut the devbox down now for another size, instead of at its next sleep.
    pub now: bool,
    /// Image of a new instance, as `remote:alias`.
    pub image: Option<String>,
    /// The user in the VM.
    pub user: Option<String>,
    /// The user's dotfiles repository.
    pub dotfiles: Option<String>,
    /// Idle time before the VM sleeps.
    pub idle: Option<String>,
    /// Agents not to install.
    pub no_agents: Vec<String>,
    /// How the hosts are routed.
    pub routing: Option<Routing>,
    /// The Traefik dynamic file to write.
    pub traefik_file: Option<PathBuf>,
    /// The built-in firewall manager to use (`ufw`, `nftables`, `moi`, `none`); `None` finds
    /// out which.
    pub firewall: Option<String>,
    /// The embedder's own firewall manager, used instead of a built-in one.
    pub firewall_manager: Option<Arc<dyn Manager>>,
    /// The password that wakes the VM. `None` keeps the hash that is stored; with none stored,
    /// `up` fails and says that it needs one.
    pub wake_password: Option<SecretString>,
    /// The Uptime Kuma monitor to point at the health URL.
    pub kuma_monitor: Option<String>,
    /// An Uptime Kuma push monitor's URL, which every `devbox update` reports to.
    pub kuma_updates_url: Option<String>,
    /// The Docker network Traefik is on; found from Traefik's container.
    pub traefik_network: Option<String>,
    /// The ntfy server pushes go to; `https://ntfy.sh` the first time.
    pub ntfy_url: Option<String>,
    /// The ntfy topic; an unguessable one is made the first time.
    pub ntfy_topic: Option<SecretString>,
    /// An access token for the ntfy server, when it wants one.
    pub ntfy_token: Option<SecretString>,
    /// Give the VM the host's GitHub token (`gh` or the environment), and fail without one.
    /// Without this, a token that is found is given anyway, and its absence is said.
    pub github_token: bool,
    /// A GitHub token to store in `/etc/devbox/github-token` (mode 0600) and use from then on:
    /// what the user answered when asked, because no token was found.
    pub new_github_token: Option<SecretString>,
    /// Do not install a release when the gateway is not installed: stop and say so instead.
    pub no_install: bool,
    /// The port the gateway's SSH server listens on, when it is not 2222.
    pub ssh_port: Option<u16>,
    /// The port the gateway's HTTP listener takes, when it is not 8080.
    pub http_port: Option<u16>,
    /// Leave a VM that sleeps asleep when all it lacks is the host's new release: the gateway
    /// brings that in at its next wake. `devbox update` asks for this.
    pub keep_asleep: bool,
    /// A file of SSH public keys for a new VM's user; else the invoking user's `authorized_keys`.
    pub ssh_keys: Option<PathBuf>,
    /// A directory with `devbox` built for the VM, instead of a release.
    pub binaries: Option<PathBuf>,
    /// The release to install, instead of the newest final one: on the host when it has none,
    /// and in the VM.
    pub release: Option<String>,
    /// The metrics agent in the VM: as it is (the default, so an unattended `up` keeps what is
    /// there), installed for a hub's public key, or removed.
    pub metrics: crate::metrics::Setting,
    /// The automatic cleanup after closed terminals in the VM: `None` as it is (the default, so an
    /// unattended `up` keeps what was chosen), `Some(false)` off, `Some(true)` on.
    pub cleanup: Option<bool>,
    /// The host's own shell through the gateway, for the SSH user `host`: `None` as it is (the
    /// default, so an unattended `up` keeps what was chosen), `Some(true)` on, `Some(false)` off.
    pub host_shell: Option<bool>,
    /// Public keys to let reach the host's shell, besides those that may already; never the
    /// VM's keys, which are a list of their own.
    pub host_shell_keys: Vec<String>,
    /// The user's account on the host, which the host shell logs in as; else the one it was, else
    /// the user who ran `sudo`.
    pub host_user: Option<String>,
    /// When the host shell is turned off, also stop the user's Rex server on the host (what the
    /// user answered when asked; kept otherwise).
    pub remove_host_rex: bool,
    /// Only plan: nothing is changed, and nobody is asked anything.
    pub dry_run: bool,
    /// How the user types devbox's commands, when a program embeds it (`moi devbox`): what the
    /// gateway tells a person names it. `commands::up` sets it from its `Front`.
    pub command: Option<String>,
}

/// Whoever is asked before a plan is applied. The library never prompts: the `devbox` binary
/// asks on the terminal, an embedder answers as it sees fit.
pub trait Confirm {
    /// Whether to apply `plan`.
    fn confirm(&mut self, plan: &Plan) -> bool;

    /// Told each step as it starts being applied.
    fn progress(&mut self, _step: &str) {}

    /// Told each change as it is made ([`talk::Change`]): what the plan's line said, where, and
    /// why. The caller shows it, sums it up at the end and keeps it.
    fn changed(&mut self, _change: talk::Change) {}
}

/// Whether `action` changes something (checking that everything works does not).
pub(crate) fn counts(action: &Action) -> bool {
    !matches!(
        action,
        Action::Verify(_) | Action::Health(_) | Action::GatewayRelease(_) | Action::RecordZone(_)
    )
}

/// The change an action of `step` made, from the plan's line that said it: `+` made something,
/// `~` changed it, `-` took it away.
fn change_of(step: &Step, action: &Action, said: &str, program: &str, first: bool) -> talk::Change {
    let place = match action {
        Action::VmNtfy(_)
        | Action::VmZone(_)
        | Action::Cleanup { .. }
        | Action::Trust { .. }
        | Action::SetAside { .. }
        | Action::Create(_)
        | Action::Configure { .. }
        | Action::Resize(_)
        | Action::Provision(_)
        | Action::Agents(_)
        | Action::Dotfiles(_)
        | Action::Metrics(_) => talk::Place::Devbox,
        _ => talk::Place::Server,
    };
    let (sign, what) = said
        .split_once(' ')
        .filter(|(sign, _)| ["+", "~", "-"].contains(sign))
        .unwrap_or(("+", said));
    let what = what.trim();
    let why = step.why_of(said).unwrap_or_else(|| step_why(step.title));
    let change = talk::Change::new(place, what, why.clone());
    // What it was and is: the step's own words when it has them, else from the line, which says
    // `<thing>: <before> → <after>` when something changed in place.
    let (before, after) = match step.detail_of(said) {
        Some((before, after)) => (before, after),
        None => match sign {
            "-" => ("there".to_owned(), "gone".to_owned()),
            // A line without its own before is a bug: the test of every change catches it.
            "~" => arrow(what).unwrap_or_else(|| ("not said".to_owned(), what.to_owned())),
            // What it made is the line itself; the after says it is there now, as "gone"
            // says a removal, rather than say the line twice.
            _ => ("not there".to_owned(), "made".to_owned()),
        },
    };
    // Each word once: a line that says its own before → after keeps only the thing, and
    // what a line made is "made" when the line already says it. (An after may say more than the
    // line's: when it comes to be.)
    let transition = format!("{before} → {}", after.split(", from ").next().unwrap_or_default());
    let change = match what.find(transition.as_str()).map(|at| &what[..at]) {
        Some(thing) if !thing.trim().is_empty() => {
            let thing = thing.trim_end().trim_end_matches([';', ':', ',']).trim_end();
            talk::Change::new(place, thing, why)
        }
        _ => change,
    };
    let after = if before == "not there" && after != "made" && what.contains(after.as_str()) {
        "made".to_owned()
    } else {
        after
    };
    // A change with no before of its own in a step that rewrote a settings file goes back
    // with the flags that set that file's old values again.
    let settings = step.detail.iter().find(|(line, _, _)| line.starts_with("~ replace "));
    let undo = undo_of(
        (step.title, sign),
        action,
        (&before, &after),
        settings.map(|(_, before, _)| before.as_str()),
        program,
        first,
    );
    change.before(before).after(after).undo(undo)
}

/// How to undo a change of `up`'s: one whole command as the user types it (`moi devbox …` when
/// a program embeds devbox), or "none" and why: never a bare `devbox`, and never anything that is
/// not a command. A change says its own way back, the flag that sets the old value again; only
/// what a first setup made is undone by `down`, which takes all of it away.
fn undo_of(
    (title, sign): (&str, &str),
    action: &Action,
    (before, after): (&str, &str),
    settings: Option<&str>,
    program: &str,
    first: bool,
) -> String {
    let up = |flags: &str| format!("`{program} up {flags}`");
    if let Action::Resize(resize) = action {
        return resize.undo(program);
    }
    match (sign, title) {
        _ if matches!(action, Action::GrowPool { .. }) => {
            "none: a storage pool's file is never made smaller".to_owned()
        }
        // The cleanup setting, in the devbox and in the server's config: the flag that set it,
        // with what it was.
        ("~", _) if matches!(action, Action::Cleanup { .. }) => up(&format!("--cleanup {before}")),
        ("~", "Server config") if before == "provision.cleanup not set" => up("--cleanup on"),
        ("~", "Server config") if before == "provision.cleanup = false" => up("--cleanup off"),
        ("~", _) if matches!(action, Action::VmZone(_)) => format!(
            "none: the devbox follows the server's zone; it changes with the server's at the next `{program} up`"
        ),
        // A release, on the server or brought into the devbox: the command that installs the one
        // before.
        _ if matches!(action, Action::Release(_)) && before.starts_with('v') => {
            format!("`{program} update --release {before}`")
        }
        (_, "Release") => "none: the devbox gets the release this server has".to_owned(),
        // A settings file: the flags that set what it had.
        ("~", _) if matches!(action, Action::Write { .. }) => flags_back(before, program)
            .unwrap_or_else(|| {
                "none: no setting of yours changed; the file follows from the others".to_owned()
            }),
        // What the devbox has installed: the agents it had.
        (_, "Provision the devbox") if matches!(action, Action::Provision(_)) && !first => {
            let had = |text: &str| -> Vec<&str> {
                crate::agents::programs().into_iter().filter(|agent| text.contains(agent)).collect()
            };
            if had(before) == had(after) {
                "none: the devbox has what the server's settings say, installed again".to_owned()
            } else {
                up(&agents_flag(&had(before)))
            }
        }
        ("~", "Provision the devbox") => "none: the devbox gets the release this server has".to_owned(),
        ("~", "Incus instance") => {
            "none: the devbox's VM needs these settings to sleep and to be reached at one address"
                .to_owned()
        }
        ("~", "Gateway") => {
            "none: the gateway's unit and the files it owns are what it runs with".to_owned()
        }
        ("-", "Server's own shell") => up("--host-shell"),
        ("-", "Metrics") => {
            "none: the metrics agent comes back when a hub's key is given again".to_owned()
        }
        ("-", "Routing") => "none: nothing used the route".to_owned(),
        ("-", "Incus instance") => {
            "none: nothing in it was deleted; it is kept under its new name".to_owned()
        }
        ("-", _) => format!("`{program} up` makes it again when its settings ask for it"),
        ("~", _) => "none: it is what this run's settings say".to_owned(),
        // What a first setup made goes with everything else it made.
        _ if first => format!(
            "`{program} down`, which takes away what `{program} up` set up on this server, this with it"
        ),
        // Made by a later run: the flag that turns it off again, or the settings it follows.
        _ => match action {
            Action::Metrics(Some(_)) => up("--no-metrics"),
            Action::HostKeys(_) | Action::HostAuthorize(_) | Action::HostRex { on: true, .. } => {
                up("--no-host-shell")
            }
            _ if title == "Server's own shell" => up("--no-host-shell"),
            _ => settings.and_then(|before| flags_back(before, program)).unwrap_or_else(|| {
                format!(
                    "none: devbox needs it for what is set up; `{program} up` keeps it as its settings say"
                )
            }),
        },
    }
}

/// `--no-agents` for a devbox that had these agents: the others, or `none` when it had all.
fn agents_flag(had: &[&str]) -> String {
    let left_out: Vec<&str> =
        crate::agents::programs().into_iter().filter(|agent| !had.contains(agent)).collect();
    if left_out.is_empty() {
        "--no-agents none".to_owned()
    } else {
        format!("--no-agents {}", left_out.join(","))
    }
}

/// The command that sets a settings file's old values again, from what [`steps::differences`]
/// said they were (`sleep.idle = "5m", metrics.key not set`): `up` with the flag of each. A
/// value that is not shown is named by its flag after the command. `None` when no changed
/// setting has a flag (it follows from others).
fn flags_back(before: &str, program: &str) -> Option<String> {
    let (mut flags, mut hidden): (Vec<String>, Vec<&str>) = (Vec::new(), Vec::new());
    let mut add = |flag: String| {
        if !flags.contains(&flag) {
            flags.push(flag);
        }
    };
    for part in before.split(", ") {
        if let Some(key) = part.strip_suffix(" (not shown)") {
            match key {
                "url" => hidden.push("--ntfy-url"),
                "monitor.updates_url" => hidden.push("--kuma-updates-url"),
                _ => {}
            }
            continue;
        }
        if let Some(key) = part.strip_suffix(" not set") {
            match key {
                "metrics.key" => add("--no-metrics".to_owned()),
                "host_shell.user" | "host_shell.host_key" => add("--no-host-shell".to_owned()),
                _ => {}
            }
            continue;
        }
        let Some((key, value)) = part.split_once(" = ") else { continue };
        let text = value.trim_matches('"');
        let port = text.rsplit_once(':').map_or(text, |(_, port)| port);
        let flag = match key {
            "domain" => format!("--domain {}", word(text)),
            "instance" => format!("--instance {}", word(text)),
            "hosts.code" => format!("--code-host {}", word(text)),
            "hosts.ssh" => format!("--ssh-host {}", word(text)),
            "sleep.idle" => format!("--idle {}", word(text)),
            "gateway.ssh_listen" | "ssh.listen" => format!("--ssh-port {port}"),
            "gateway.listen" | "http.listen" => format!("--http-port {port}"),
            "provision.cpu" => format!("--cpu {text}"),
            "provision.memory" => format!("--memory {}", word(text)),
            // Not provision.disk: a disk is never made smaller, so nothing puts its old size back.
            "provision.dotfiles" => format!("--dotfiles {}", word(text)),
            "provision.agents" => {
                let had: Vec<&str> = crate::agents::programs()
                    .into_iter()
                    .filter(|agent| value.contains(&format!("\"{agent}\"")))
                    .collect();
                agents_flag(&had)
            }
            "routing.provider" => format!("--routing {text}"),
            "routing.file" => format!("--traefik-file {}", word(text)),
            "routing.network" => format!("--traefik-network {}", word(text)),
            "firewall.manager" if ["ufw", "nftables", "moi", "none"].contains(&text) => {
                format!("--firewall {text}")
            }
            "metrics.key" => format!("--metrics-key {}", word(text)),
            "host_shell.user" => format!("--host-shell --host-user {}", word(text)),
            "topic" => format!("--ntfy-topic {}", word(text)),
            _ => continue,
        };
        add(flag);
    }
    if flags.is_empty() && hidden.is_empty() {
        return None;
    }
    let also = match hidden.as_slice() {
        [] => String::new(),
        named => format!(
            ", with {} and the value it had, which is not shown here",
            named.iter().map(|flag| format!("`{flag}`")).collect::<Vec<_>>().join(" and ")
        ),
    };
    let flags = if flags.is_empty() { String::new() } else { format!(" {}", flags.join(" ")) };
    Some(format!("`{program} up{flags}`{also}"))
}

/// `value` as one word of a command: as it is when a shell takes it as one, else quoted.
fn word(value: &str) -> String {
    let plain = !value.is_empty()
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "._-/:@,+=".contains(c));
    if plain { value.to_owned() } else { quoted(value) }
}

/// `<thing>: <before> → <after> (<why>)` in a plan's line: the before and the after.
fn arrow(line: &str) -> Option<(String, String)> {
    let (left, right) = line.split_once(" → ")?;
    let before = left.rsplit_once(": ").map_or(left, |(_, before)| before);
    let after = right.split_once(" (").map_or(right, |(after, _)| after);
    let after = after.split_once("; ").map_or(after, |(after, _)| after);
    Some((before.trim().to_owned(), after.trim().to_owned()))
}

/// Why `up` makes the changes of a step, in the user's words.
fn step_why(title: &str) -> String {
    match title {
        "Gateway user and keys" => "the gateway runs as a user of its own, with its own keys",
        "Secrets" => "the wake password and the gateway's cookies need them",
        "Incus instance" => "this instance is the devbox's VM, set up as `devbox up` was asked",
        "Provision the devbox" => "the devbox gets the programs it needs",
        "Dotfiles" => "your dotfiles bring your shell, editor and agent setup",
        "Server config" => "the gateway and the next `devbox up` read these settings",
        "Gateway" => "the gateway is how the editor, SSH and wakes reach the devbox",
        "Routing" => "your domain's editor address leads to the gateway",
        "Firewall" => "the gateway's ports must be reachable and nothing else",
        "Server's own shell" => "you asked for the server's own shell through the gateway, or not",
        "Release" => "the devbox runs the release of devbox the server has",
        "Monitors" => "your monitors are told how devbox is",
        "Verify" => "devbox checks it works from outside",
        other => return format!("`devbox up` sets up {}", other.to_lowercase()),
    }
    .to_owned()
}

/// Applies every plan without asking.
#[derive(Clone, Copy, Debug, Default)]
pub struct Yes;

impl Confirm for Yes {
    fn confirm(&mut self, _: &Plan) -> bool {
        true
    }
}

/// Why setting up could not go on: what is wrong and what to do about it.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SetupError(pub String);

impl From<firewall::Error> for SetupError {
    fn from(error: firewall::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<crate::incus::Error> for SetupError {
    fn from(error: crate::incus::Error) -> Self {
        Self(error.to_string())
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, SetupError> {
    Err(SetupError(message.into()))
}

/// One thing `up` does to the machine.
#[derive(Clone, Debug)]
pub(crate) enum Action {
    /// Write a file; with `gateway`, owned by the gateway's user, which reads only files of its
    /// own.
    Write { path: PathBuf, content: Vec<u8>, mode: u32, gateway: bool },
    /// Make files that are there the gateway's user's (a directory with everything in it).
    Own(Vec<PathBuf>),
    /// Make an ed25519 key with `ssh-keygen`, in OpenSSH's format, which the gateway reads.
    Keygen { path: PathBuf, comment: String },
    /// Run a command.
    Run(Vec<String>),
    /// Put the ntfy settings into the VM, for `devbox alerts`.
    VmNtfy(Vec<u8>),
    /// Ask the gateway on this host whether it is healthy, once it has started.
    Health(String),
    /// Let the gateway's SSH key (read when this is done: an earlier step may have made it) into
    /// the VM, from the bridge only, and read the VM's host key.
    Trust { from: String },
    /// Let the user's own keys in through the gateway's SSH server, once.
    Seed(Vec<String>),
    /// Have the firewall manager put the rule in force.
    Firewall(Rule),
    /// Set aside an instance devbox did not make: stopped, its fixed address freed when it is
    /// the one devbox wants (`free`: the device that holds it), and renamed `to`.
    SetAside { to: String, free: Option<String> },
    /// Create the instance.
    Create(Value),
    /// Set the instance's own configuration and devices.
    Configure { config: BTreeMap<String, String>, devices: Devices },
    /// Give the instance another size, now or at its next sleep.
    Resize(Box<resize::Resize>),
    /// Make the storage pool's file this many GiB large.
    GrowPool { pool: String, gib: u64 },
    /// Install everything into the VM.
    Provision(Box<vm::Provision>),
    /// Put back the agents that do not run in the VM, and nothing else.
    Agents(Vec<String>),
    /// Record that the VM has (or gets at its next wake) the host's release, without waking it.
    Release(String),
    /// Record the release the gateway was (re)started with.
    GatewayRelease(String),
    /// Clone and apply the dotfiles in the VM.
    Dotfiles(String),
    /// Set the VM's time zone to this one, the host's.
    VmZone(String),
    /// Record the VM's time zone, read from it, which is the host's already: not a change.
    RecordZone(String),
    /// Writes the cleanup setting where the VM's cleanup reads it, and records the install's
    /// stamp with it: nothing else is installed.
    Cleanup { on: bool, stamp: String },
    /// Install the metrics agent in the VM for this key (`Some`), or remove it (`None`).
    Metrics(Option<String>),
    /// Write the keys that may reach the host's shell, readable by the gateway's group.
    HostKeys(String),
    /// Put devbox's block with the gateway's key into this host user's `authorized_keys`.
    HostAuthorize(String),
    /// Take devbox's block out of this host user's `authorized_keys`.
    HostUnauthorize(String),
    /// Install Rex and start the user's Rex server on the host (`on`), or stop it.
    HostRex { user: String, on: bool },
    /// Delete files of devbox's own.
    Remove(Vec<PathBuf>),
    /// Ask the gateway, through the public host, whether everything works.
    Verify(String),
    /// Install a release on the host, which has none.
    InstallRelease(String),
}

/// A step of the plan.
#[derive(Clone, Debug, Serialize)]
pub struct Step {
    /// Its number, from 1.
    pub number: u8,
    /// What it is about.
    pub title: &'static str,
    /// What it found and what it will change, one line each.
    pub lines: Vec<String>,
    #[serde(skip)]
    pub(crate) actions: Vec<Action>,
    /// The line that says each action, in the same order: what the change it makes is called.
    #[serde(skip)]
    pub(crate) said: Vec<String>,
    /// What the user does elsewhere for this step, as numbered steps: shown in place of its
    /// lines that say the same ([`crate::render::up_steps`]).
    #[serde(skip)]
    pub(crate) owner: Option<crate::talk::Steps>,
    /// Before and after of the change a line said, when the step knows them better than the line.
    #[serde(skip)]
    pub(crate) detail: Vec<(String, String, String)>,
    /// Why the change a line said is made, when it is not the step's own reason.
    #[serde(skip)]
    pub(crate) reasons: Vec<(String, String)>,
}

impl Step {
    fn new(number: u8, title: &'static str) -> Self {
        Self {
            number,
            title,
            lines: Vec::new(),
            actions: Vec::new(),
            said: Vec::new(),
            owner: None,
            detail: Vec::new(),
            reasons: Vec::new(),
        }
    }

    /// Why the change of the action just added is made, in its own words.
    fn because(&mut self, why: impl Into<String>) {
        if let Some(said) = self.said.last() {
            self.reasons.push((said.clone(), why.into()));
        }
    }

    /// The reason given to the change `said` names, when it has one of its own.
    pub(crate) fn why_of(&self, said: &str) -> Option<String> {
        self.reasons.iter().find(|(line, _)| line == said).map(|(_, why)| why.clone())
    }

    /// An action whose change has a known before and after.
    fn act_from(
        &mut self,
        line: impl Into<String>,
        action: Action,
        before: impl Into<String>,
        after: impl Into<String>,
    ) {
        let line = line.into();
        self.detail.push((line.clone(), before.into(), after.into()));
        self.act(line, action);
    }

    fn detail_of(&self, said: &str) -> Option<(String, String)> {
        self.detail
            .iter()
            .find(|(line, _, _)| line == said)
            .map(|(_, before, after)| (before.clone(), after.clone()))
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }

    fn act(&mut self, line: impl Into<String>, action: Action) {
        let line = line.into();
        self.said.push(line.clone());
        self.lines.push(line);
        self.actions.push(action);
    }

    /// An action whose line is already said, or that has none of its own: `said` names its
    /// change.
    fn also(&mut self, said: impl Into<String>, action: Action) {
        self.said.push(said.into());
        self.actions.push(action);
    }
}

/// What a host is to be like, worked out from the options and from what is there.
#[derive(Clone, Debug)]
pub(crate) struct Desired {
    pub instance: String,
    pub code_host: String,
    pub ssh_host: String,
    pub address: String,
    /// The ports of code-server and sshd in the VM.
    pub ports: [u16; 2],
    pub user: String,
    /// The host config, resolved, as JSON.
    pub config: Value,
    /// What manages the firewall.
    pub firewall: Arc<dyn Manager>,
    /// What the firewall must let in.
    pub rule: Rule,
}

/// The plan of an `up`.
#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// Whether applying needs the wake password, which was not given.
    pub needs_wake_password: bool,
    #[serde(skip)]
    pub(crate) desired: Desired,
    /// Whether the VM has a GitHub token to clone and sync the user's repositories with.
    #[serde(skip)]
    pub(crate) repo_sync: bool,
    /// Whether this is the first setup: the host had no valid `devbox.toml` when it was planned.
    #[serde(skip)]
    pub(crate) first: bool,
}

impl Plan {
    /// What each change of the plan is about, in the order it is made: its line's first words,
    /// for "Now:" of the question that asks to apply it.
    #[must_use]
    pub(crate) fn change_names(&self) -> Vec<String> {
        self.steps
            .iter()
            .flat_map(|step| step.actions.iter().zip(step.said.iter()))
            .filter(|(action, _)| counts(action))
            .map(|(_, said)| {
                let said = said.trim_start_matches(['+', '~', '-', ' ']);
                let said = said.split_once(": ").map_or(said, |(what, _)| what);
                let said = said.split_once(", which ").map_or(said, |(what, _)| what);
                said.split_once(" (").map_or(said, |(what, _)| what).to_owned()
            })
            .collect()
    }

    /// The way back of each change of the plan, once each, in the order the changes are made:
    /// the commands only, for "Undo:" of the question that asks to apply it.
    #[must_use]
    pub(crate) fn undos(&self, program: &str) -> Vec<String> {
        let mut undos: Vec<String> = Vec::new();
        for step in &self.steps {
            for (action, said) in step.actions.iter().zip(step.said.iter()) {
                if !counts(action) {
                    continue;
                }
                let change = change_of(step, action, said, program, self.first);
                let Some(undo) = change.undo.filter(|undo| undo.starts_with('`')) else {
                    continue;
                };
                if !undos.contains(&undo) {
                    undos.push(undo);
                }
            }
        }
        undos
    }

    /// How many things the plan changes. Checking that everything works is not a change.
    #[must_use]
    pub fn changes(&self) -> usize {
        self.steps
            .iter()
            .map(|step| step.actions.iter().filter(|action| counts(action)).count())
            .sum()
    }
}

/// What became of an `up`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// A dry run: this is the plan, nothing was changed.
    Planned,
    /// There was nothing to change.
    Unchanged,
    /// The plan was not agreed to; nothing was changed.
    Declined,
    /// The plan was applied.
    Applied,
}

/// What `up` found, planned and did.
#[derive(Clone, Debug, Serialize)]
pub struct UpReport {
    /// The version of this report's shape.
    pub v: u32,
    /// What the user should know before anything else, one line each.
    pub notices: Vec<String>,
    /// The plan.
    pub plan: Plan,
    /// How many things the plan changes.
    pub changes: usize,
    /// What became of it.
    pub outcome: Outcome,
    /// The editor's host.
    pub code_host: String,
    /// The SSH host.
    pub ssh_host: String,
    /// Why the last step, the check through the public path, failed: everything before it is
    /// done, so an embedder still does its own part before reporting this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unverified: Option<String>,
}

/// The key in an instance's own configuration that says devbox made it, or kept it at a `down`.
/// Keys under `user.` are the user's to use, and Incus changes them without a restart.
pub(crate) const MARK: &str = "user.devbox";

/// What is said on a host that moi manages.
pub(crate) const MOI_NOTICE: &str =
    "moi manages this server; `moi devbox up` does the same and keeps moi's records current";

/// The notices for a command that changes the host.
pub(crate) fn notices(system: &dyn System, embedded: bool) -> Vec<String> {
    if !embedded && firewall::moi_installed(system) {
        vec![MOI_NOTICE.to_owned()]
    } else {
        Vec::new()
    }
}

/// What a plan is made from.
pub(crate) struct Context<'a> {
    pub system: &'a dyn System,
    pub paths: &'a Paths,
    pub options: &'a UpOptions,
    pub incus: Incus<'a>,
}

pub(crate) fn read(system: &dyn System, path: &Path) -> Option<String> {
    system.read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn run(system: &dyn System, program: &str, args: &[&str]) -> Option<String> {
    let output = system.run(&Command::new(program, args.iter().copied())).ok()?;
    output.success().then(|| output.text())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// A new secret: 32 bytes nobody can guess, as hex.
pub(crate) fn secret(system: &dyn System) -> Result<String, SetupError> {
    match system.random_bytes(32) {
        Ok(bytes) => Ok(hex(&bytes)),
        Err(err) => fail(format!("no randomness for a secret: {err}")),
    }
}

/// Works out what `up` has to do. Nothing on the machine changes.
///
/// # Errors
///
/// When the host is not ready (the message says what to do), or the options do not make a
/// valid configuration.
pub fn plan(system: &dyn System, options: &UpOptions) -> Result<Plan, SetupError> {
    let context = Context {
        system,
        paths: &options.paths,
        options,
        incus: Incus::new(system, &options.paths.incus_socket),
    };
    steps::plan(&context)
}

/// What is set and what is there on a host, for the questions `up` asks before it plans.
pub(crate) fn found(system: &dyn System, options: &UpOptions) -> Result<steps::Found, SetupError> {
    steps::found(&Context {
        system,
        paths: &options.paths,
        options,
        incus: Incus::new(system, &options.paths.incus_socket),
    })
}

/// `devbox up`: plans, asks `confirm`, and applies. With `dry_run` it only plans. On a host
/// whose config and secrets are there already it needs no password and, with [`Yes`], no
/// answer from anybody.
///
/// # Errors
///
/// When the host is not ready, a password is needed and none was given, or a step fails; the
/// steps before it stay done, and running `up` again goes on from there.
pub fn up(
    system: &dyn System,
    options: &UpOptions,
    confirm: &mut dyn Confirm,
) -> Result<UpReport, SetupError> {
    let plan = plan(system, options)?;
    let notices = notices(system, options.firewall_manager.is_some());
    let mut report = UpReport {
        v: 1,
        notices,
        changes: plan.changes(),
        outcome: Outcome::Planned,
        code_host: plan.desired.code_host.clone(),
        ssh_host: plan.desired.ssh_host.clone(),
        unverified: None,
        plan,
    };
    if options.dry_run {
        return Ok(report);
    }
    if report.plan.needs_wake_password {
        return fail(
            "devbox up needs a password to wake the devbox with: this server has none stored. Run `devbox up` without --yes on a terminal and it asks for one; or put one in a file only root can read and pass that file with --wake-password-file.",
        );
    }
    if report.changes == 0 {
        report.outcome = Outcome::Unchanged;
        return Ok(report);
    }
    if !confirm.confirm(&report.plan) {
        report.outcome = Outcome::Declined;
        return Ok(report);
    }
    let confirm = std::cell::RefCell::new(confirm);
    report.unverified = apply(
        system,
        &options.paths,
        &report.plan,
        &mut |step| confirm.borrow_mut().progress(step),
        &mut |change| confirm.borrow_mut().changed(change),
        options.command.as_deref().unwrap_or("devbox"),
    )?;
    report.outcome = Outcome::Applied;
    Ok(report)
}

/// A file the plan writes, the gateway's own when `gateway`.
fn write_planned(
    system: &dyn System,
    paths: &Paths,
    path: &Path,
    content: &[u8],
    (mode, gateway): (u32, bool),
) -> Result<(), SetupError> {
    // The VM's SSH host key is known once the VM has been asked for it, which is after the plan
    // was made: the configs that are written have it.
    let content = if path == paths.config() || path == paths.gateway_config() {
        vm::with_host_key(system, paths, content)
    } else {
        content.to_vec()
    };
    write(system, path, &content, mode)?;
    if gateway { own(system, &[path.to_path_buf()]) } else { Ok(()) }
}

/// Does what the plan says, step by step, telling `progress` each step as it starts.
#[allow(clippy::too_many_lines)] // the steps in their order, each a few lines
fn apply(
    system: &dyn System,
    paths: &Paths,
    plan: &Plan,
    progress: &mut dyn FnMut(&str),
    changed: &mut dyn FnMut(talk::Change),
    program: &str,
) -> Result<Option<String>, SetupError> {
    let mut unverified = None;
    let incus = Incus::new(system, &paths.incus_socket);
    let instance = plan.desired.instance.as_str();
    for step in &plan.steps {
        if step.actions.is_empty() {
            continue;
        }
        progress(&format!("{:>2}. {}", step.number, step.title));
        for (n, action) in step.actions.iter().enumerate() {
            let done = match action {
                Action::Write { path, content, mode, gateway } => {
                    write_planned(system, paths, path, content, (*mode, *gateway))
                }
                Action::Own(paths) => own(system, paths),
                Action::Keygen { path, comment } => keygen(system, path, comment),
                Action::Run(command) => run_checked(system, command),
                Action::VmZone(name) => vm::zone(system, paths, &incus, instance, name),
                Action::RecordZone(name) => vm::record_zone(system, paths, name),
                Action::Cleanup { on, stamp } => vm::cleanup(
                    system,
                    paths,
                    &incus,
                    (&plan.desired.instance, &plan.desired.user),
                    (*on, stamp),
                ),
                Action::VmNtfy(content) => vm::ntfy(
                    system,
                    paths,
                    &incus,
                    (&plan.desired.instance, &plan.desired.user),
                    content,
                ),
                Action::Health(url) => verify(system, url).map(|note| note.map_or((), |note| progress(&note))).map_err(|error| {
                    SetupError(format!(
                        "the gateway was started, and does not answer as it should at {url}: {error}\nSee what it says with `journalctl -u devbox-gateway`, then run devbox up again."
                    ))
                }),
                Action::Trust { from } => vm::trust(system, paths, &incus, &plan.desired, from),
                Action::Seed(lines) => vm::seed(system, paths, lines),
                Action::Firewall(rule) => plan
                    .desired
                    .firewall
                    .ensure(system, rule)
                    .map(|_| ())
                    .map_err(SetupError::from),
                Action::SetAside { to, free } => set_aside(&incus, instance, to, free.as_deref()),
                Action::Create(definition) => incus.create(definition).map_err(SetupError::from),
                Action::Configure { config, devices } => {
                    configure(&incus, instance, config, devices)
                }
                Action::Resize(resize) => resize.apply(system, paths, &incus, instance),
                Action::GrowPool { pool, gib } => {
                    incus.grow_pool(pool, *gib).map_err(SetupError::from)
                }
                Action::Provision(provision) => {
                    vm::provision(system, paths, &incus, &plan.desired, provision)
                }
                Action::Agents(agents) => {
                    vm::put_back_agents(system, &incus, &plan.desired, agents)
                }
                Action::Release(tag) => vm::record_release(system, paths, tag),
                Action::GatewayRelease(tag) => vm::record_gateway_release(system, paths, tag),
                Action::Dotfiles(url) => vm::dotfiles(system, paths, &incus, &plan.desired, url)
                    .map(|note| note.iter().for_each(|note| progress(note))),
                // what keeps it from being installed (a taken port, no download) is said, and
                // does not stop the rest
                Action::Metrics(Some(key)) => {
                    vm::metrics_on(system, paths, &incus, &plan.desired.instance, key)
                        .map(|note| note.iter().for_each(|note| progress(&format!("    {note}"))))
                }
                Action::Metrics(None) => vm::metrics_off(system, paths, &incus, &plan.desired),
                Action::HostKeys(text) => {
                    ssh::write_for_gateway(system, &paths.host_authorized_keys(), text)
                }
                Action::HostAuthorize(user) => host_shell::authorize(system, paths, user),
                Action::HostUnauthorize(user) => host_shell::unauthorize(system, user),
                Action::HostRex { user, on } => host_shell::rex(system, user, *on),
                Action::Remove(files) => files
                    .iter()
                    .filter(|path| system.exists(path))
                    .try_for_each(|path| {
                        system
                            .remove_file(path)
                            .map_err(|err| SetupError(format!("{}: {err}", path.display())))
                    }),
                // when it fails, what came before is in place all the same: `up` reports it
                // after the embedder's part
                Action::Verify(url) => {
                    match verify(system, url) {
                        Ok(note) => note.iter().for_each(|note| progress(note)),
                        Err(error) => unverified = Some(error.to_string()),
                    }
                    Ok(())
                }
                Action::InstallRelease(tag) => update::install(system, paths, tag).map(|_| ()),
            };
            done?;
            if counts(action) && !metrics_blocked_now(system, paths, action) {
                changed(change_of(
                    step,
                    action,
                    step.said.get(n).map_or(step.title, String::as_str),
                    program,
                    plan.first,
                ));
            }
            // nothing after a failed check runs
            if unverified.is_some() {
                return Ok(unverified);
            }
        }
    }
    Ok(unverified)
}

/// A port something else has kept the agent from being installed, and nothing of it was made:
/// no change to keep.
fn metrics_blocked_now(system: &dyn System, paths: &Paths, action: &Action) -> bool {
    matches!(action, Action::Metrics(Some(_)))
        && vm::remembered(system, paths)["metrics"]["state"] == "blocked"
}

fn write(system: &dyn System, path: &Path, content: &[u8], mode: u32) -> Result<(), SetupError> {
    system
        .write(path, content, mode)
        .map_err(|err| SetupError(format!("{}: {err}", path.display())))
}

/// The user and group ids of the gateway's user, when it exists.
pub(crate) fn gateway_ids(system: &dyn System) -> Option<(u32, u32)> {
    let id = |flag: &str| run(system, "id", &[flag, host::GATEWAY_USER])?.trim().parse().ok();
    Some((id("-u")?, id("-g")?))
}

/// Makes files the gateway's user's; a directory with everything in it.
fn own(system: &dyn System, paths: &[PathBuf]) -> Result<(), SetupError> {
    let Some((uid, gid)) = gateway_ids(system) else {
        return fail(format!("there is no user {}: run devbox up again", host::GATEWAY_USER));
    };
    let mut todo: Vec<PathBuf> = paths.to_vec();
    while let Some(path) = todo.pop() {
        if !system.exists(&path) {
            continue;
        }
        system
            .set_owner(&path, uid, gid)
            .map_err(|err| SetupError(format!("{}: {err}", path.display())))?;
        if crate::system::is_dir(system, &path) {
            todo.extend(
                system.read_dir(&path).unwrap_or_default().iter().map(|name| path.join(name)),
            );
        }
    }
    Ok(())
}

/// Makes an ed25519 key pair with `ssh-keygen`, in a directory only its owner may enter.
fn keygen(system: &dyn System, path: &Path, comment: &str) -> Result<(), SetupError> {
    if let Some(dir) = path.parent() {
        system
            .create_dir_all(dir, 0o700)
            .map_err(|err| SetupError(format!("{}: {err}", dir.display())))?;
    }
    let name = path.to_string_lossy();
    run_checked(
        system,
        &["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", comment, "-f", &name]
            .map(str::to_owned),
    )?;
    // The gateway reads only keys of its own, in a directory of its own in its state directory,
    // both of which may have been made just now.
    let state = path.parent().and_then(Path::parent).unwrap_or(path).to_owned();
    if gateway_ids(system).is_some() { own(system, &[state]) } else { Ok(()) }
}

/// Runs a command, and fails with what it said when it fails.
fn run_checked(system: &dyn System, words: &[String]) -> Result<(), SetupError> {
    let line = words.join(" ");
    let Some((program, args)) = words.split_first() else { return Ok(()) };
    match system.run(&crate::system::Command::new(program, args.iter().cloned())) {
        Ok(output) if output.success() => Ok(()),
        Ok(output) => fail(format!("`{line}` failed: {}", output.error_text())),
        Err(err) => fail(format!("`{line}` could not be run: {err}")),
    }
}

/// Traefik's Docker network: its IPv4 subnet and the host's address on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Network {
    pub name: String,
    pub subnet: String,
    pub gateway: String,
}

/// Asks Docker for a network's IPv4 subnet and gateway address.
pub(crate) fn docker_network(system: &dyn System, name: &str) -> Option<Network> {
    let format = "{{range .IPAM.Config}}{{.Subnet}} {{.Gateway}}{{\"\\n\"}}{{end}}";
    let out = run(system, "docker", &["network", "inspect", name, "--format", format])?;
    out.lines().find_map(|line| {
        let (subnet, gateway) = line.trim().split_once(' ')?;
        let ipv4 = |text: &str| text.split('/').next()?.parse::<std::net::Ipv4Addr>().ok();
        ipv4(subnet)?;
        ipv4(gateway)?;
        Some(Network {
            name: name.to_owned(),
            subnet: subnet.to_owned(),
            gateway: gateway.to_owned(),
        })
    })
}

/// What the firewall must let in for the gateway of `config`: its SSH port from anywhere, and
/// its HTTP port from Traefik's network when it listens on that network's address.
pub(crate) fn firewall_rule(config: &Value, network: Option<&Network>) -> Rule {
    let port =
        |listen: &str| listen.rsplit_once(':').and_then(|(_, port)| port.parse::<u16>().ok());
    let mut allow = Vec::new();
    if let Some(ssh) = config["gateway"]["ssh_listen"].as_str().and_then(port) {
        allow.push(firewall::Allow::anywhere(ssh));
    }
    if let (Some(network), Some(listen)) = (network, config["gateway"]["listen"].as_str())
        && let Some((address, _)) = listen.rsplit_once(':')
        && address == network.gateway
        && let Some(http) = port(listen)
    {
        allow.push(firewall::Allow {
            source: Some(network.subnet.clone()),
            address: Some(address.to_owned()),
            port: http,
        });
    }
    Rule::new(allow)
}

/// Sets the instance's configuration. A running VM is shut down for it and started again:
/// what changes (saving memory on stop, the size reserved for it) is read when it starts.
fn configure(
    incus: &Incus,
    name: &str,
    config: &BTreeMap<String, String>,
    devices: &Devices,
) -> Result<(), SetupError> {
    let Some(current) = incus.instance(name)? else {
        return fail(format!("there is no instance {name}"));
    };
    let running = current.status == "Running";
    if running {
        incus.change_state(name, "stop", false, std::time::Duration::from_secs(180))?;
    }
    incus.configure(name, config, devices)?;
    if running {
        incus.change_state(name, "start", false, std::time::Duration::from_secs(300))?;
    }
    Ok(())
}

/// Sets aside an instance devbox did not make, so that devbox can create its own under that
/// name: shut down, the fixed address devbox wants taken off the device `free`, and renamed.
/// Its disk, its snapshots and everything else of it stay as they are.
fn set_aside(incus: &Incus, name: &str, to: &str, free: Option<&str>) -> Result<(), SetupError> {
    let Some(current) = incus.instance(name)? else {
        return fail(format!("there is no instance {name}"));
    };
    if current.status == "Running" {
        incus.change_state(name, "stop", false, std::time::Duration::from_secs(180))?;
    }
    if let Some(device) = free {
        let mut devices = current.devices.clone();
        if let Some(own) = devices.get_mut(device) {
            own.remove("ipv4.address");
        }
        incus.configure(name, &current.config, &devices)?;
    }
    incus.rename(name, to)?;
    Ok(())
}

/// Asks the gateway through the public host — the path a browser takes — how things are. The
/// gateway and the router take a moment to pick up what was just written for them, so an
/// answer that is not "ok" is asked for again for up to a minute and a half.
/// What the gateway's health says about the VM rather than about the gateway: what a wake, a
/// sleep or a maintenance went through, or how long the VM has run. They do not mean that
/// setting the gateway up failed. Health's strings are an interface, so these stay the same.
const VM_PROBLEMS: [&str; 9] = [
    "last wake failed",
    "VM clock not set after its wake",
    "last sleep failed",
    "last maintenance",
    "the devbox's new size was not set",
    "VM has not slept",
    "VM is up but code-server",
    "VM stayed awake",
    "VM is in state",
];

/// Whether the gateway answers at `url` and is set up right. Problems of the VM's own do not
/// fail it; they come back as a note to show.
fn verify(system: &dyn System, url: &str) -> Result<Option<String>, SetupError> {
    let mut outcome = verify_once(system, url);
    for _ in 0..30 {
        if outcome.is_ok() {
            break;
        }
        system.sleep(std::time::Duration::from_secs(3));
        outcome = verify_once(system, url);
    }
    outcome
}

fn verify_once(system: &dyn System, url: &str) -> Result<Option<String>, SetupError> {
    let curl = Command::new("curl", ["--silent", "--show-error", "--max-time", "20", url])
        .timeout(std::time::Duration::from_secs(30));
    let unreachable = |why: String| {
        fail(format!(
            "{url} does not answer ({why}).\nEverything is set up, but the public path to the gateway does not work yet: check that DNS for the editor's address points at this server and that Traefik reaches the gateway. Then run `devbox doctor`."
        ))
    };
    let output = match system.run(&curl) {
        Ok(output) if output.success() => output,
        Ok(output) => return unreachable(output.error_text()),
        Err(err) => return unreachable(err.to_string()),
    };
    let health: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    match health["status"].as_str() {
        Some("ok") => Ok(None),
        Some(_) => {
            let problems: Vec<&str> = health["problems"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let of_the_vm = |problem: &&str| VM_PROBLEMS.iter().any(|vm| problem.starts_with(vm));
            if !problems.is_empty() && problems.iter().all(of_the_vm) {
                return Ok(Some(format!(
                    "    the gateway works; it reports: {}. `devbox doctor` checks each part.",
                    problems.join("; ")
                )));
            }
            let problems: Vec<&str> = problems.into_iter().filter(|p| !of_the_vm(p)).collect();
            fail(format!(
                "the gateway answers at {url} and reports: {}.\n`devbox doctor` checks each part.",
                problems.join("; ")
            ))
        }
        None if behind_access(system, url) => fail(format!(
            "{url} is behind Cloudflare Access: its sign-in page answers, not the gateway.\nEverything is set up. In Cloudflare Zero Trust, add an Access application for {}/__devbox/health with a Bypass policy (Everyone), so this check and uptime monitors reach the gateway; the editor stays behind Access. Then run `devbox doctor`.",
            host_of(url)
        )),
        None => unreachable("the answer is not the gateway's".to_owned()),
    }
}

/// Whether `url` answers with Cloudflare Access's sign-in redirect: Access in front of the host
/// lets nothing unauthenticated through, the gateway's health included.
pub(crate) fn behind_access(system: &dyn System, url: &str) -> bool {
    let curl = Command::new(
        "curl",
        [
            "--silent",
            "--max-time",
            "15",
            "--output",
            "/dev/null",
            "--write-out",
            "%{redirect_url}",
            url,
        ],
    )
    .timeout(std::time::Duration::from_secs(20));
    system.run(&curl).is_ok_and(|output| {
        let to = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
        to.contains(".cloudflareaccess.com/") || to.contains("/cdn-cgi/access/")
    })
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

/// The host config that is there, resolved, as JSON; `None` when there is none or it is not valid.
pub(crate) fn existing_config(system: &dyn System, paths: &Paths) -> Option<Value> {
    let text = read(system, &paths.config())?;
    let parsed = config::host("devbox.toml", &text).ok()?;
    serde_json::to_value(parsed.value).ok()
}

/// The host secrets that are there; `None` when there are none or they are not valid.
pub(crate) fn existing_secrets(system: &dyn System, paths: &Paths) -> Option<Value> {
    let text = read(system, &paths.secrets())?;
    config::host_secrets("secrets.toml", &text).ok()?;
    let table: toml::Table = text.parse().ok()?;
    serde_json::to_value(table).ok()
}

/// The secrets file: the wake password's hash and the secret cookies are signed with.
pub(crate) fn secrets_file(
    system: &dyn System,
    wake_password: &SecretString,
    cookie_secret: &str,
) -> Result<String, SetupError> {
    let hash = password::hash(system, wake_password.expose())
        .map_err(|err| SetupError(format!("the wake password could not be hashed: {err}")))?;
    Ok(format!(
        "# Written by `devbox up`. Rotate the password with `devbox password`.\nversion = 1\nwake_password_hash = '{hash}'\ncookie_secret = \"{cookie_secret}\"\n"
    ))
}

/// The user in the VM: what the config's `[provision]` says, else what `up` remembers.
pub(crate) fn vm_user(config: &Value, record: &Value) -> Option<String> {
    config["provision"]["user"].as_str().or(record["user"].as_str()).map(str::to_owned)
}

/// The machine's time, in seconds since 1970.
pub(crate) fn now(system: &dyn System) -> i64 {
    system
        .now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0))
}

/// What has the metrics agent's port in the VM, when that kept the last `up` from installing the
/// agent; `None` otherwise.
#[must_use]
pub(crate) fn metrics_blocked(system: &dyn System, paths: &Paths) -> Option<Taken> {
    let record = vm::remembered(system, paths);
    if record["metrics"]["state"] != "blocked" {
        return None;
    }
    record["metrics"]["taken"].as_str().and_then(Taken::parse)
}

/// Stops what has the metrics agent's port, once that was agreed to, then installs the agent:
/// what kept it from being installed, as `up` says it, or `None` once it is.
///
/// # Errors
///
/// When it could not be stopped, or the VM could not be asked.
pub(crate) fn metrics_free(
    system: &dyn System,
    paths: &Paths,
    taken: &Taken,
) -> Result<Option<String>, SetupError> {
    let Some(config) = existing_config(system, paths) else { return not_set_up_yet(paths) };
    let instance = config["instance"].as_str().unwrap_or("devbox").to_owned();
    let Some(key) = config["metrics"]["key"].as_str().map(str::to_owned) else {
        return Ok(Some("metrics: no hub's key is set".to_owned()));
    };
    let incus = Incus::new(system, &paths.incus_socket);
    vm::metrics_free(&incus, &instance, taken)?;
    vm::metrics_on(system, paths, &incus, &instance, &key)
}

fn not_set_up_yet<T>(paths: &Paths) -> Result<T, SetupError> {
    fail(format!("{} is not there: this server is not set up", paths.config().display()))
}
