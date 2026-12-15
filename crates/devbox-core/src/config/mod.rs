//! Parses devbox's TOML files: the host config and secrets, and the dotfiles manifest. Parsing
//! checks the whole file against its shape (`shape.rs`, written by hand) and reports every
//! problem at once. The gateway's own parser (Go) reads `gateway.toml`, the host secrets and the
//! ntfy settings the same way, and both are held to `tests/fixtures/config/`.

use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::secret::Secret;

mod shape;

use shape::{
    ABSPATH, BRANCH, DURATION, DURATION_OR_ZERO, Default as D, Field, HOSTNAME, IPV4, KIT_SOURCE,
    Kind, LISTEN, LISTEN_OPTIONAL, NAME, NONEMPTY, PHC, PORT, Problem, RELPATH, TOOL, TOPIC, URL,
};

/// The version of the host config, the host secrets and the dotfiles manifest this build reads.
pub const VERSION: i64 = 1;

/// A parsed file.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed<T> {
    /// The file with every default applied.
    pub value: T,
    /// Keys this version does not know and ignores.
    pub warnings: Vec<String>,
}

/// Why a file could not be used.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// Everything wrong with the file, one problem per line, each starting with the file's name
    /// and, where there is one, the key (`devbox.toml: vm.code_port: expected …`).
    #[error("{}", .0.join("\n"))]
    Invalid(Vec<String>),
    /// A file that passed its checks does not fit its type; a bug in devbox.
    #[error("{0}")]
    Internal(String),
}

/// Host configuration, `/etc/devbox/devbox.toml`: written and read by `devbox` on the host.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HostConfig {
    /// Version of this file's format.
    pub version: i64,
    /// Incus instance name.
    pub instance: String,
    /// Domain the devbox is served under.
    pub domain: String,
    /// Public hostnames.
    pub hosts: Hosts,
    /// How the gateway reaches the VM.
    pub vm: Vm,
    /// When the VM is put to sleep.
    pub sleep: Sleep,
    /// Gateway listeners and timing.
    pub gateway: Gateway,
    /// How public traffic reaches the gateway.
    pub routing: Routing,
    /// What puts the firewall rule for the VM in force.
    pub firewall: Firewall,
    /// How `devbox up` built the VM, so that it can build it again without asking.
    pub provision: Provision,
    /// Where devbox reports what it does by itself.
    pub monitor: Monitor,
    /// The metrics agent in the VM; absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<Metrics>,
    /// The host's own shell through the gateway, for the SSH user `host`; absent while it is
    /// off (`devbox up --host-shell`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_shell: Option<HostShell>,
}

/// The host's own shell through the gateway's SSH server (`devbox up --host-shell`): a client
/// that logs in as `host`, with a key of `/etc/devbox/host_authorized_keys`, is relayed to the
/// host's sshd as the owner's user there.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HostShell {
    /// The owner's user on the host.
    pub user: String,
    /// The host's sshd, `127.0.0.1:22`.
    pub address: String,
    /// The host's SSH host key, as one `ssh-ed25519 AAAA…` line, recorded by `devbox up`; the
    /// gateway accepts no other.
    pub ssh_host_key: String,
}

/// The metrics agent in the VM (Beszel's, `devbox-metrics.service`), set with
/// `devbox up --metrics-key`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Metrics {
    /// The hub's public key, which the agent lets in: `ssh-ed25519 <key>`, without a comment.
    pub key: String,
}

/// Where devbox reports what it does by itself.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    /// An Uptime Kuma push monitor's URL: every `devbox update` reports to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updates_url: Option<String>,
}

/// Public hostnames. Both are filled in when the file is read.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Hosts {
    /// Editor hostname. Default: `code.<domain>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// SSH hostname. Default: `devbox.<domain>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh: Option<String>,
}

/// How the gateway reaches the VM.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Vm {
    /// Static address of the VM on the Incus bridge.
    pub address: Ipv4Addr,
    /// code-server port.
    pub code_port: NonZeroU16,
    /// sshd port.
    pub ssh_port: NonZeroU16,
    /// The VM's SSH host key, as one `ssh-ed25519 AAAA…` line, recorded by `devbox up`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_host_key: Option<String>,
    /// The host release's devbox command (`…/releases/<tag>/devbox`) that the VM runs: what the
    /// gateway brings into a VM that slept through an update, at its next wake.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub devbox: Option<String>,
}

/// When the VM is put to sleep.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Sleep {
    /// Idle time after which the VM sleeps.
    pub idle: String,
    /// Minimum time the VM stays up after a wake.
    pub min_up: String,
    /// How it sleeps.
    pub mode: SleepMode,
    /// Client bytes per minute that count as activity.
    pub activity_bytes_per_min: u64,
}

/// How the VM sleeps.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SleepMode {
    /// Its memory is saved.
    Stateful,
    /// It stops cleanly.
    Shutdown,
    /// It never sleeps.
    Off,
}

/// Gateway listeners and timing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Gateway {
    /// HTTP listen address.
    pub listen: String,
    /// SSH listen address; empty turns SSH off.
    pub ssh_listen: String,
    /// How long a wake waits for the repo sync before going on without it.
    pub sync_wait: String,
}

/// How public traffic reaches the gateway.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Routing {
    /// What routes it.
    pub provider: RoutingProvider,
    /// The Traefik dynamic file devbox owns.
    pub file: String,
    /// Traefik entrypoint for the routes.
    pub entrypoint: String,
    /// URL Traefik uses to reach the gateway.
    pub service_url: String,
    /// The Docker network Traefik is on, whose gateway address the gateway listens on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
}

/// What routes public traffic to the gateway.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutingProvider {
    /// A Traefik dynamic file that `devbox up` writes.
    #[serde(rename = "traefik-file")]
    TraefikFile,
    /// The owner.
    #[serde(rename = "none")]
    None,
}

/// What puts the firewall rule for the VM in force.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Firewall {
    /// The manager `devbox up` uses; absent, it finds out which.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manager: Option<String>,
}

/// How `devbox up` built the VM.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Provision {
    /// The user in the VM; absent until `devbox up` has run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// vCPUs of the VM.
    pub cpu: i64,
    /// Memory of the VM, like `5GiB`.
    pub memory: String,
    /// Root disk of the VM, like `60GiB`.
    pub disk: String,
    /// Image the VM is created from, as `remote:alias`.
    pub image: String,
    /// Coding agents installed in the VM.
    pub agents: Vec<String>,
    /// The owner's dotfiles repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dotfiles: Option<String>,
    /// `false` when the owner switched the automatic session cleanup off; absent (on) otherwise,
    /// so that a release from before it reads the file without an unknown key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<bool>,
}

/// The gateway's config, `/etc/devbox/gateway.toml`: written by `devbox up`, read by the gateway
/// (Go), which parses it to the same values (`tests/fixtures/config/gateway.*`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GatewayConfig {
    /// Version of this file's format.
    pub version: i64,
    /// Incus instance name.
    pub instance: String,
    /// The owner's user in the VM, whom the gateway's SSH logs in as.
    pub user: String,
    /// How the gateway reaches the VM.
    pub vm: Vm,
    /// The HTTP listener, which Traefik reaches and the internet does not.
    pub http: GatewayHttp,
    /// The SSH listener, which faces the internet.
    pub ssh: GatewaySsh,
    /// When the VM is put to sleep.
    pub sleep: Sleep,
    /// How a wake goes.
    pub wake: GatewayWake,
    /// What the gateway pushes through ntfy.
    pub ntfy: GatewayNtfy,
    /// Where the gateway reports the VM's maintenance: the same push monitor as `devbox update`.
    pub monitor: Monitor,
    /// The host's own shell, for the SSH user `host`; absent while it is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_shell: Option<HostShell>,
}

/// The gateway's HTTP listener.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GatewayHttp {
    /// Listen address.
    pub listen: String,
    /// The editor's public host name, shown in an SSH terminal during a wake.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// The gateway's SSH listener.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GatewaySsh {
    /// Listen address; empty turns SSH off.
    pub listen: String,
    /// How long a connection waits for a wake.
    pub wake_timeout: String,
}

/// How a wake goes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GatewayWake {
    /// How long a wake waits for the repo sync before going on without it.
    pub sync_wait: String,
}

/// What the gateway pushes through ntfy.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GatewayNtfy {
    /// Which wakes are announced on the owner's phone.
    pub wake: NotifyWakes,
}

/// Which wakes are announced on the owner's phone.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NotifyWakes {
    /// Those the Rex app starts: the browser and `ssh` show the boot screen.
    Rex,
    /// Every wake.
    All,
    /// None.
    Off,
}

/// Host secrets, `/etc/devbox/secrets.toml` (mode 0600).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HostSecrets {
    /// Version of this file's format.
    pub version: i64,
    /// argon2id hash (PHC string) of the password that wakes the VM.
    pub wake_password_hash: Secret,
    /// Key that signs wake cookies.
    pub cookie_secret: Secret,
}

/// Where pushes to the owner's phone go: an ntfy server and topic. `/etc/devbox/ntfy.toml` on the
/// host, copied into the VM as `~/.config/devbox/ntfy.toml`; both mode 0600, because on a public
/// server the topic is the secret.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NtfySettings {
    /// Version of this file's format.
    pub version: i64,
    /// The server, like `https://ntfy.sh`.
    pub url: String,
    /// The topic.
    pub topic: Secret,
    /// An access token, for a server that wants one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<Secret>,
}

/// `devbox.toml` at the root of a dotfiles repository: what devbox installs from it. Paths are
/// relative to the repository root.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DotfilesManifest {
    /// Version of this file's format.
    pub version: i64,
    /// Additions to the VM.
    pub vm: DotfilesVm,
    /// Shell and git configuration.
    pub shell: DotfilesShell,
    /// Editor configuration.
    pub code_server: DotfilesCodeServer,
    /// Agent instructions.
    pub agents: DotfilesAgents,
    /// Generated developer context.
    pub context: DotfilesContext,
    /// Which repositories are cloned and synced.
    pub sync: DotfilesSync,
    /// What keeps the VM awake (`devbox busy`).
    pub idle: DotfilesIdle,
    /// Agent alerts to the phone (`devbox alerts`).
    pub alerts: DotfilesAlerts,
    /// Upgrades of the VM (`devbox maintain`).
    pub maintain: DotfilesMaintain,
    /// The Rex server's configuration.
    pub rex: DotfilesRex,
    /// Limits for what sessions share, and drift (`devbox clean`).
    pub clean: DotfilesClean,
    /// Agent kits (`[kits]`), in the order the file names them: later ones win where two differ.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kits: Vec<DotfilesKit>,
}

/// One agent kit of `[kits]`: a repository with an `agent-kit.toml` (`devbox_core::kits`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DotfilesKit {
    /// Its name in `[kits]`, also the name of its directory.
    pub name: String,
    /// Where it comes from: `github:<owner>/<repository>`, with `@<tag>` to pin it.
    pub source: String,
}

/// Additions to the VM.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesVm {
    /// apt packages on top of devbox's base set.
    pub packages: Vec<String>,
    /// Script run as the VM user after provisioning; must be idempotent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    /// Tools mise installs for the user, each `mise use -g <tool>` (`node@lts`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mise: Vec<String>,
    /// Rust through rustup for the user; `None` without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust: Option<DotfilesRust>,
}

/// `[vm] rust`: Rust through rustup, with these targets beside the host's.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DotfilesRust {
    /// Targets `rustup target add` installs, such as `wasm32-unknown-unknown`.
    #[serde(default)]
    pub targets: Vec<String>,
}

/// Shell and git configuration.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesShell {
    /// File sourced from `~/.bashrc`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bashrc: Option<String>,
    /// File included from `~/.gitconfig`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gitconfig: Option<String>,
}

/// Editor configuration.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesCodeServer {
    /// `settings.json` linked into code-server's User directory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
    /// `keybindings.json` linked into code-server's User directory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keybindings: Option<String>,
    /// File with one Open VSX extension id per line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<String>,
}

/// Agent instructions and skills.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesAgents {
    /// Instructions every agent reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// Directory whose folders are agent skills, linked to where agents look for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Option<String>,
    /// Parts of what devbox gives agents to leave out: the name of one of its skills, `qa`,
    /// `instructions` (the machine instructions) or `sessions` (its session hooks).
    #[serde(default)]
    pub skip: Vec<String>,
    /// The owner's own hooks, registered in each agent's settings next to devbox's.
    #[serde(default)]
    pub hooks: Vec<DotfilesHook>,
    /// Claude Code's own settings (`[agents.claude]`).
    #[serde(default, skip_serializing_if = "DotfilesClaude::is_empty")]
    pub claude: DotfilesClaude,
}

/// `[agents.claude]`: what devbox puts into Claude Code's settings.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesClaude {
    /// Keys merged into `~/.claude/settings.json`; one already set there to something else is
    /// kept.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub settings: Map<String, Value>,
}

impl DotfilesClaude {
    /// Whether it asks for nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty()
    }
}

/// One hook of the owner's (`[[agents.hooks]]`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DotfilesHook {
    /// The agent's event, such as `PreToolUse` or `SessionStart`.
    pub event: String,
    /// What the event must match (for `PreToolUse`, the tool), absent for everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    /// The program to run, in the dotfiles; it must be executable.
    pub run: String,
    /// Seconds the agent gives it.
    #[serde(default = "hook_timeout")]
    pub timeout: i64,
}

const fn hook_timeout() -> i64 {
    60
}

/// How much what sessions share may hold, and what counts as drift (`devbox clean`). A size
/// that is not given is worked out from the VM's disk.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesClean {
    /// Docker's images and build cache, in GiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docker_gib: Option<i64>,
    /// `~/.cargo/registry` and `~/.cargo/git`, in GiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cargo_gib: Option<i64>,
    /// `~/.cache`, in GiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_gib: Option<i64>,
    /// pnpm's store, in GiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnpm_gib: Option<i64>,
    /// npm's cache (`~/.npm`), in GiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npm_gib: Option<i64>,
    /// Build output in `~/code` (each repository's `target`, `node_modules`, `.next`, `dist`),
    /// in GiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds_gib: Option<i64>,
    /// The system journal, in MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal_mib: Option<i64>,
    /// Days a file in `/var/tmp` is kept after it was last used.
    pub var_tmp_days: i64,
    /// How much may grow outside cleanup and the limits before it is a health problem, in GiB.
    pub drift_gib: i64,
    /// Paths the owner keeps on purpose: never drift.
    pub keep: Vec<String>,
}

/// Generated developer context.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DotfilesContext {
    /// Directory of the dotfiles `devbox context` writes to. Absent: `context`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Write an AI summary.
    pub ai: bool,
    /// Commit the context directory after each run.
    pub commit: bool,
    /// The branch of the dotfiles the context is committed to; absent: the branch checked out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Which repositories are cloned and synced.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesSync {
    /// Whose repositories to clone. Absent: the authenticated GitHub user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Extra owners or organizations.
    pub include_orgs: Vec<String>,
    /// Globs on repository names to leave out.
    pub exclude: Vec<String>,
    /// Include archived repositories.
    pub archived: bool,
}

/// How long nothing may keep the VM awake before it sleeps, by default.
pub const SLEEP_IDLE: &str = "5m";
/// How long the VM stays awake after a wake at least, by default, unless the owner puts it to
/// sleep: so that it does not go up and down, each sleep writing its memory to the disk.
pub const SLEEP_MIN_UP: &str = "10m";

/// What keeps the VM awake: a terminal whose foreground program is not a shell and not ignored,
/// a program that is always busy, or the load.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DotfilesIdle {
    /// Programs that count as a shell waiting for a command.
    pub shells: Vec<String>,
    /// Programs in the foreground of a terminal that do not count as work.
    pub ignore: Vec<String>,
    /// Programs that keep the VM awake wherever they run, terminal or not.
    pub always_busy: Vec<String>,
    /// The one-minute load, in percent of the CPUs, above which the VM is busy. 0: never.
    pub load: i64,
    /// What an agent waiting for its owner does to the VM: `sleep` (it does not keep the VM
    /// awake: a sleep pauses it) or `awake` (it keeps the VM awake, as before 0.9.11).
    #[serde(default = "agents_waiting_default")]
    pub agents_waiting: String,
    /// How long what a closed Rex terminal left running may run on before it is stopped; `0`
    /// for never.
    #[serde(default = "leftovers_default")]
    pub leftovers: String,
}

fn agents_waiting_default() -> String {
    "sleep".to_owned()
}

fn leftovers_default() -> String {
    "24h".to_owned()
}

impl DotfilesIdle {
    /// Whether an agent waiting for its owner keeps the VM awake.
    #[must_use]
    pub fn waiting_agents_keep_awake(&self) -> bool {
        self.agents_waiting == "awake"
    }

    /// How long a closed terminal's leftovers run on; `None` for never.
    #[must_use]
    pub fn leftovers_for(&self) -> Option<Duration> {
        if self.leftovers == "0" {
            None
        } else {
            duration(&self.leftovers).filter(|d| !d.is_zero())
        }
    }
}

/// Agent alerts to the phone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DotfilesAlerts {
    /// How long a program must have worked for its end to be worth a push.
    pub min_work: String,
    /// The shortest time between two pushes about the same program.
    pub cooldown: String,
    /// How long programs without an agent at work may keep the VM awake before a push says so;
    /// `0s` for never.
    pub awake: String,
    /// The shortest time between two such pushes.
    pub awake_again: String,
}

/// Upgrades of the VM.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DotfilesMaintain {
    /// How often the VM is upgraded, at most.
    pub every: String,
    /// How long without an upgrade before `devbox status` says so.
    pub max_wait: String,
}

/// The Rex server's configuration.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DotfilesRex {
    /// Your own Lua for Rex (actions, key bindings), loaded after devbox's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<String>,
}

const fn string(format: &'static shape::Format) -> Kind {
    Kind::Str(Some(format))
}

const VERSION_FIELD: Field = Field::required("version", Kind::Int { min: None, max: None });

const HOST: Kind = Kind::Table(&[
    VERSION_FIELD,
    Field::or("instance", string(&NAME), D::Str("devbox")),
    Field::required("domain", string(&HOSTNAME)),
    Field::or(
        "hosts",
        Kind::Table(&[
            Field::optional("code", string(&HOSTNAME)),
            Field::optional("ssh", string(&HOSTNAME)),
        ]),
        D::Table,
    ),
    Field::required(
        "vm",
        Kind::Table(&[
            Field::required("address", string(&IPV4)),
            Field::or("code_port", PORT, D::Int(8080)),
            Field::or("ssh_port", PORT, D::Int(22)),
            Field::optional("ssh_host_key", string(&NONEMPTY)),
            Field::optional("devbox", string(&ABSPATH)),
        ]),
    ),
    Field::or(
        "sleep",
        Kind::Table(&[
            Field::or("idle", string(&DURATION), D::Str(SLEEP_IDLE)),
            Field::or("min_up", string(&DURATION), D::Str(SLEEP_MIN_UP)),
            Field::or("mode", Kind::Enum(&["stateful", "shutdown", "off"]), D::Str("stateful")),
            Field::or(
                "activity_bytes_per_min",
                Kind::Int { min: Some(0), max: None },
                D::Int(4096),
            ),
        ]),
        D::Table,
    ),
    Field::or(
        "gateway",
        Kind::Table(&[
            Field::or("listen", string(&LISTEN), D::Str("127.0.0.1:8080")),
            Field::or("ssh_listen", string(&LISTEN_OPTIONAL), D::Str(":2222")),
            Field::or("sync_wait", string(&DURATION), D::Str("90s")),
        ]),
        D::Table,
    ),
    Field::or(
        "routing",
        Kind::Table(&[
            Field::or("provider", Kind::Enum(&["traefik-file", "none"]), D::Str("traefik-file")),
            Field::or("file", string(&ABSPATH), D::Str("/etc/dokploy/traefik/dynamic/devbox.yml")),
            Field::or("entrypoint", string(&NONEMPTY), D::Str("websecure")),
            Field::or("service_url", string(&URL), D::Str("http://127.0.0.1:8080")),
            Field::optional("network", string(&NONEMPTY)),
        ]),
        D::Table,
    ),
    Field::or("firewall", Kind::Table(&[Field::optional("manager", string(&NONEMPTY))]), D::Table),
    Field::or(
        "provision",
        Kind::Table(&[
            Field::optional("user", string(&NONEMPTY)),
            Field::or("cpu", Kind::Int { min: None, max: None }, D::Int(3)),
            Field::or("memory", string(&NONEMPTY), D::Str("5GiB")),
            Field::or("disk", string(&NONEMPTY), D::Str("60GiB")),
            Field::or("image", string(&NONEMPTY), D::Str("images:ubuntu/26.04/cloud")),
            Field::or(
                "agents",
                Kind::List(&string(&NONEMPTY)),
                D::List(&["claude", "codex", "opencode"]),
            ),
            Field::optional("dotfiles", string(&NONEMPTY)),
            Field::optional("cleanup", Kind::Bool),
        ]),
        D::Table,
    ),
    Field::or("monitor", Kind::Table(&[Field::optional("updates_url", string(&URL))]), D::Table),
    Field::optional("metrics", Kind::Table(&[Field::required("key", string(&NONEMPTY))])),
    Field::optional("host_shell", HOST_SHELL),
]);

const HOST_SHELL: Kind = Kind::Table(&[
    Field::required("user", string(&NAME)),
    Field::or("address", string(&LISTEN), D::Str("127.0.0.1:22")),
    Field::required("ssh_host_key", string(&NONEMPTY)),
]);

const GATEWAY: Kind = Kind::Table(&[
    VERSION_FIELD,
    Field::or("instance", string(&NAME), D::Str("devbox")),
    Field::required("user", string(&NAME)),
    Field::required(
        "vm",
        Kind::Table(&[
            Field::required("address", string(&IPV4)),
            Field::or("code_port", PORT, D::Int(8080)),
            Field::or("ssh_port", PORT, D::Int(22)),
            Field::optional("ssh_host_key", string(&NONEMPTY)),
            Field::optional("devbox", string(&ABSPATH)),
        ]),
    ),
    Field::or(
        "http",
        Kind::Table(&[
            Field::or("listen", string(&LISTEN), D::Str("127.0.0.1:8080")),
            Field::optional("host", string(&HOSTNAME)),
        ]),
        D::Table,
    ),
    Field::or(
        "ssh",
        Kind::Table(&[
            Field::or("listen", string(&LISTEN_OPTIONAL), D::Str(":2222")),
            Field::or("wake_timeout", string(&DURATION), D::Str("180s")),
        ]),
        D::Table,
    ),
    Field::or(
        "sleep",
        Kind::Table(&[
            Field::or("idle", string(&DURATION), D::Str(SLEEP_IDLE)),
            Field::or("min_up", string(&DURATION), D::Str(SLEEP_MIN_UP)),
            Field::or("mode", Kind::Enum(&["stateful", "shutdown", "off"]), D::Str("stateful")),
            Field::or(
                "activity_bytes_per_min",
                Kind::Int { min: Some(0), max: None },
                D::Int(4096),
            ),
        ]),
        D::Table,
    ),
    Field::or(
        "wake",
        Kind::Table(&[Field::or("sync_wait", string(&DURATION), D::Str("90s"))]),
        D::Table,
    ),
    Field::or(
        "ntfy",
        Kind::Table(&[Field::or("wake", Kind::Enum(&["rex", "all", "off"]), D::Str("rex"))]),
        D::Table,
    ),
    Field::or("monitor", Kind::Table(&[Field::optional("updates_url", string(&URL))]), D::Table),
    Field::optional("host_shell", HOST_SHELL),
]);

const SECRETS: Kind = Kind::Table(&[
    VERSION_FIELD,
    Field::required("wake_password_hash", string(&PHC)),
    Field::required("cookie_secret", string(&NONEMPTY)),
]);

const NTFY: Kind = Kind::Table(&[
    VERSION_FIELD,
    Field::or("url", string(&URL), D::Str("https://ntfy.sh")),
    Field::required("topic", string(&TOPIC)),
    Field::optional("token", string(&NONEMPTY)),
]);

const DOTFILES: Kind = Kind::Table(&[
    VERSION_FIELD,
    Field::or(
        "vm",
        Kind::Table(&[
            Field::or("packages", Kind::List(&string(&NONEMPTY)), D::List(&[])),
            Field::optional("install", string(&RELPATH)),
            Field::optional("mise", Kind::List(&string(&TOOL))),
            Field::optional(
                "rust",
                Kind::Table(&[Field::or("targets", Kind::List(&string(&TOOL)), D::List(&[]))]),
            ),
        ]),
        D::Table,
    ),
    Field::or(
        "shell",
        Kind::Table(&[
            Field::optional("bashrc", string(&RELPATH)),
            Field::optional("gitconfig", string(&RELPATH)),
        ]),
        D::Table,
    ),
    Field::or(
        "code_server",
        Kind::Table(&[
            Field::optional("settings", string(&RELPATH)),
            Field::optional("keybindings", string(&RELPATH)),
            Field::optional("extensions", string(&RELPATH)),
        ]),
        D::Table,
    ),
    Field::or(
        "agents",
        Kind::Table(&[
            Field::optional("instructions", string(&RELPATH)),
            Field::optional("skills", string(&RELPATH)),
            Field::or("skip", Kind::List(&string(&NONEMPTY)), D::List(&[])),
            Field::or(
                "hooks",
                Kind::List(&Kind::Table(&[
                    Field::required("event", string(&NONEMPTY)),
                    Field::optional("matcher", string(&NONEMPTY)),
                    Field::required("run", string(&RELPATH)),
                    Field::optional("timeout", Kind::Int { min: Some(1), max: Some(600) }),
                ])),
                D::List(&[]),
            ),
            Field::optional("claude", Kind::Table(&[Field::optional("settings", Kind::AnyTable)])),
        ]),
        D::Table,
    ),
    Field::or(
        "context",
        Kind::Table(&[
            Field::optional("dir", string(&RELPATH)),
            Field::or("ai", Kind::Bool, D::Bool(true)),
            Field::or("commit", Kind::Bool, D::Bool(true)),
            Field::optional("branch", string(&BRANCH)),
        ]),
        D::Table,
    ),
    Field::or(
        "sync",
        Kind::Table(&[
            Field::optional("owner", string(&NONEMPTY)),
            Field::or("include_orgs", Kind::List(&string(&NONEMPTY)), D::List(&[])),
            Field::or("exclude", Kind::List(&string(&NONEMPTY)), D::List(&[])),
            Field::or("archived", Kind::Bool, D::Bool(false)),
        ]),
        D::Table,
    ),
    Field::or(
        "idle",
        Kind::Table(&[
            Field::or(
                "shells",
                Kind::List(&string(&NONEMPTY)),
                D::List(&["bash", "zsh", "fish", "sh", "dash"]),
            ),
            Field::or(
                "ignore",
                Kind::List(&string(&NONEMPTY)),
                D::List(&["less", "man", "more", "top", "htop", "btop", "watch"]),
            ),
            Field::or("always_busy", Kind::List(&string(&NONEMPTY)), D::List(&[])),
            Field::or("load", Kind::Int { min: Some(0), max: Some(10_000) }, D::Int(80)),
            Field::or("agents_waiting", Kind::Enum(&["sleep", "awake"]), D::Str("sleep")),
            Field::or("leftovers", string(&DURATION_OR_ZERO), D::Str("24h")),
        ]),
        D::Table,
    ),
    Field::or(
        "alerts",
        Kind::Table(&[
            Field::or("min_work", string(&DURATION), D::Str("60s")),
            Field::or("cooldown", string(&DURATION), D::Str("2m")),
            Field::or("awake", string(&DURATION), D::Str("2h")),
            Field::or("awake_again", string(&DURATION), D::Str("6h")),
        ]),
        D::Table,
    ),
    Field::or(
        "maintain",
        Kind::Table(&[
            Field::or("every", string(&DURATION), D::Str("24h")),
            Field::or("max_wait", string(&DURATION), D::Str("168h")),
        ]),
        D::Table,
    ),
    Field::or("rex", Kind::Table(&[Field::optional("actions", string(&RELPATH))]), D::Table),
    Field::optional("kits", Kind::Map { key: &NAME, value: &string(&KIT_SOURCE) }),
    Field::or(
        "clean",
        Kind::Table(&[
            Field::optional("docker_gib", Kind::Int { min: Some(1), max: Some(100_000) }),
            Field::optional("cargo_gib", Kind::Int { min: Some(1), max: Some(100_000) }),
            Field::optional("cache_gib", Kind::Int { min: Some(1), max: Some(100_000) }),
            Field::optional("pnpm_gib", Kind::Int { min: Some(1), max: Some(100_000) }),
            Field::optional("npm_gib", Kind::Int { min: Some(1), max: Some(100_000) }),
            Field::optional("builds_gib", Kind::Int { min: Some(1), max: Some(100_000) }),
            Field::optional("journal_mib", Kind::Int { min: Some(16), max: Some(100_000) }),
            Field::or("var_tmp_days", Kind::Int { min: Some(1), max: Some(3650) }, D::Int(7)),
            Field::or("drift_gib", Kind::Int { min: Some(1), max: Some(100_000) }, D::Int(2)),
            Field::or("keep", Kind::List(&string(&NONEMPTY)), D::List(&[])),
        ]),
        D::Table,
    ),
]);

/// Parses the host config, `/etc/devbox/devbox.toml`. `name` is how messages refer to the file.
///
/// # Errors
///
/// [`ConfigError::Invalid`] with every problem in the file.
pub fn host(name: &str, text: &str) -> Result<Parsed<HostConfig>, ConfigError> {
    parse(name, text, &HOST, |file| {
        let domain = file.get("domain").and_then(Value::as_str).unwrap_or_default().to_owned();
        // It ends up in a unit's environment in the VM: one checked key, and nothing around it.
        let key =
            file.get("metrics").and_then(|metrics| metrics.get("key")).and_then(Value::as_str);
        if let Some(key) = key
            && crate::metrics::public_key(key).as_deref() != Ok(key)
        {
            return vec![Problem {
                path: "metrics.key".to_owned(),
                message: "expected one ed25519 public key, as `ssh-ed25519 <key>` without a comment; set it with `devbox up --metrics-key`".to_owned(),
            }];
        }
        let Some(Value::Object(hosts)) = file.get_mut("hosts") else { return Vec::new() };
        for (app, label) in [("code", "code"), ("ssh", "devbox")] {
            hosts.entry(app).or_insert_with(|| Value::String(format!("{label}.{domain}")));
        }
        if hosts.get("ssh") == hosts.get("code") {
            return vec![Problem {
                path: "hosts.ssh".to_owned(),
                message: "must differ from hosts.code".to_owned(),
            }];
        }
        Vec::new()
    })
}

/// Parses the gateway's config, `/etc/devbox/gateway.toml`.
///
/// # Errors
///
/// [`ConfigError::Invalid`] with every problem in the file.
pub fn gateway(name: &str, text: &str) -> Result<Parsed<GatewayConfig>, ConfigError> {
    parse(name, text, &GATEWAY, |_| Vec::new())
}

/// Parses the host secrets, `/etc/devbox/secrets.toml`.
///
/// # Errors
///
/// [`ConfigError::Invalid`] with every problem in the file.
pub fn host_secrets(name: &str, text: &str) -> Result<Parsed<HostSecrets>, ConfigError> {
    parse(name, text, &SECRETS, |_| Vec::new())
}

/// Parses the ntfy settings, `ntfy.toml`.
///
/// # Errors
///
/// [`ConfigError::Invalid`] with every problem in the file.
pub fn ntfy(name: &str, text: &str) -> Result<Parsed<NtfySettings>, ConfigError> {
    parse(name, text, &NTFY, |_| Vec::new())
}

/// Parses `devbox.toml` from the root of a dotfiles repository.
///
/// # Errors
///
/// [`ConfigError::Invalid`] with every problem in the file.
pub fn dotfiles_manifest(name: &str, text: &str) -> Result<Parsed<DotfilesManifest>, ConfigError> {
    let order = kit_order(text);
    parse(name, text, &DOTFILES, |file| {
        // `[kits]` is a table, and its order matters (later kits win): it becomes a list in the
        // order of the file.
        if let Some(Value::Object(kits)) = file.remove("kits") {
            let mut kits: Vec<(String, Value)> = kits.into_iter().collect();
            kits.sort_by_key(|(kit, _)| order.iter().position(|o| o == kit).unwrap_or(usize::MAX));
            let list = kits
                .into_iter()
                .map(|(kit, source)| serde_json::json!({"name": kit, "source": source}))
                .collect();
            file.insert("kits".to_owned(), Value::Array(list));
        }
        Vec::new()
    })
}

/// The names of `[kits]` in the order the file has them; empty when it cannot tell.
fn kit_order(text: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Kits {
        #[serde(default)]
        kits: std::collections::BTreeMap<String, toml::Spanned<toml::Value>>,
    }
    let Ok(file) = toml::from_str::<Kits>(text) else { return Vec::new() };
    let mut kits: Vec<(usize, String)> =
        file.kits.into_iter().map(|(kit, at)| (at.span().start, kit)).collect();
    kits.sort();
    kits.into_iter().map(|(_, kit)| kit).collect()
}

/// Whether `value` has the named string format (`hostname`, `devbox-duration`, …); `None` for a
/// name no file uses. For the tests that hold both parsers to the same formats.
#[doc(hidden)]
#[must_use]
pub fn format_accepts(format: &str, value: &str) -> Option<bool> {
    shape::FORMATS.iter().find(|(name, _)| *name == format).map(|(_, f)| f.accepts(value))
}

/// The names of every string format the files use.
#[doc(hidden)]
#[must_use]
pub fn format_names() -> Vec<&'static str> {
    shape::FORMATS.iter().map(|(name, _)| *name).collect()
}

/// Converts a duration that passed validation (`15m`, `90s`, `1h30m`). `None` for anything else.
#[must_use]
pub fn duration(value: &str) -> Option<Duration> {
    let mut total = Duration::ZERO;
    let mut rest = value;
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let amount: u64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let (unit, after) = if let Some(after) = rest.strip_prefix("ms") {
            (Duration::from_millis(amount), after)
        } else if let Some(after) = rest.strip_prefix('s') {
            (Duration::from_secs(amount), after)
        } else if let Some(after) = rest.strip_prefix('m') {
            (Duration::from_secs(amount.checked_mul(60)?), after)
        } else {
            (Duration::from_secs(amount.checked_mul(3600)?), rest.strip_prefix('h')?)
        };
        total = total.checked_add(unit)?;
        rest = after;
    }
    Some(total)
}

/// The steps every file goes through. `finish` runs on the valid file with defaults applied: it
/// fills in computed defaults and reports problems across keys.
fn parse<T: DeserializeOwned>(
    name: &str,
    text: &str,
    kind: &Kind,
    finish: impl FnOnce(&mut Map<String, Value>) -> Vec<Problem>,
) -> Result<Parsed<T>, ConfigError> {
    let invalid = |problems: Vec<String>| {
        ConfigError::Invalid(problems.into_iter().map(|p| format!("{name}: {p}")).collect())
    };

    let table: toml::Table = text.parse().map_err(|err: toml::de::Error| {
        let line = err.span().map_or(1, |span| text[..span.start].matches('\n').count() + 1);
        invalid(vec![format!("line {line}: {}", err.message())])
    })?;
    let mut dates = Vec::new();
    let mut file = to_json(toml::Value::Table(table), "", &mut dates);
    if !dates.is_empty() {
        dates.sort();
        return Err(invalid(
            dates.into_iter().map(|path| format!("{path}: dates are not supported")).collect(),
        ));
    }

    if let Some(got) = file.get("version").and_then(Value::as_i64)
        && got != VERSION
    {
        let fix = if got > VERSION {
            "update devbox".to_owned()
        } else {
            format!("update the file to version {VERSION}")
        };
        return Err(invalid(vec![format!(
            "version {got} is not supported (this devbox reads version {VERSION}); {fix}"
        )]));
    }
    let mut problems = shape::check(kind, &file);
    if problems.is_empty()
        && let Value::Object(object) = &mut file
    {
        shape::defaults(kind, object);
        problems = finish(object);
    }
    if !problems.is_empty() {
        return Err(invalid(problems.iter().map(ToString::to_string).collect()));
    }

    let warnings = shape::unknown(kind, &file)
        .into_iter()
        .map(|path| format!("{name}: {path}: unknown key, ignored"))
        .collect();
    let value = serde_json::from_value(file)
        .map_err(|err| ConfigError::Internal(format!("{name}: {err}")))?;
    Ok(Parsed { value, warnings })
}

/// Converts TOML to JSON, collecting the paths of date and time values, which no file uses.
fn to_json(value: toml::Value, path: &str, dates: &mut Vec<String>) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::from(i),
        toml::Value::Float(f) => Value::from(f),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(_) => {
            dates.push(path.to_owned());
            Value::Null
        }
        toml::Value::Array(list) => Value::Array(
            list.into_iter()
                .enumerate()
                .map(|(i, child)| to_json(child, &format!("{path}[{i}]"), dates))
                .collect(),
        ),
        toml::Value::Table(table) => Value::Object(
            table
                .into_iter()
                .map(|(key, child)| {
                    let child_path =
                        if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                    let child = to_json(child, &child_path, dates);
                    (key, child)
                })
                .collect(),
        ),
    }
}
