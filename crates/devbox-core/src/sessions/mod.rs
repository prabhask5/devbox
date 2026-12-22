//! Sessions that leave nothing behind (ARCHITECTURE.md § Sessions).
//!
//! A session is a Rex terminal: Rex keeps each terminal's processes in a cgroup of its own,
//! `rex.service/terminal-<uuid>`, detached ones included, so it covers every agent and plain
//! shells alike. devbox writes a record when a terminal's shell starts (`devbox session env`,
//! from `~/.bashrc`), gives the terminal a directory of its own for scratch and temporary files
//! and a Docker socket that marks what is made through it, and writes down the agents that run in
//! it (their session hooks). Once the session is over, what it made goes; what it did not make is
//! never removed, and what nobody made a record of is only reported.
//!
//! *Over* is: Rex no longer lists the terminal **and** its cgroup holds no process. Rex leaves a
//! detached process running in the cgroup after the terminal closed (measured), so the terminal
//! being gone is not enough; a cgroup that is empty while the terminal is open is a terminal whose
//! command ended, which the user may still be reading. A Rex that cannot be asked means not over.

mod clean;
mod drift;
mod worktrees;

pub use clean::{
    Cap, CleanOptions, CleanReport, Removed, SessionOutcome, build_outputs, clean,
    cleanup_failed_path, disk, disk_line, disk_problem, disk_problem_with, last_report,
    percent_used, problems, running_containers, switched_off,
};
pub(crate) use drift::Drift;
pub use drift::DriftItem;
pub use worktrees::{
    Worktree, branch_done, in_use, ready_worktrees, remove_worktrees, worktree_done,
};

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::system::{Command, System};

/// Where the records and the session directories are, under the user's home.
pub const STATE: &str = ".local/state/devbox/sessions";
/// The label devbox's Docker socket puts on what is made through it.
pub const LABEL: &str = "devbox.session";
/// How long an ended session's agent records (transcripts) are kept, so that it can be resumed.
pub const RECORDS_KEPT_SECS: u64 = 7 * 24 * 3600;

/// One agent session inside a terminal, from its hooks.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AgentRecord {
    /// `claude` or `codex`.
    pub agent: String,
    /// The agent's own session id.
    pub id: String,
    /// The directory it started in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    /// When its start hook ran, in Unix seconds.
    pub started_at: u64,
    /// When its end hook ran, if it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
}

/// What devbox knows of one terminal.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// The terminal's id: the uuid of its Rex block and its cgroup.
    pub id: String,
    /// Its cgroup, as `/proc/<pid>/cgroup` names it.
    pub cgroup: String,
    /// When its first shell started, in Unix seconds.
    pub started_at: u64,
    /// The checkout it started in, if any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checkout: String,
    /// The agents that ran in it.
    #[serde(default)]
    pub agents: Vec<AgentRecord>,
    /// When devbox first found its terminal closed with something still running from it
    /// (lingering), in Unix seconds: what its leftovers' time is counted from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<u64>,
    /// When devbox found it over, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_at: Option<u64>,
    /// When what it made was removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleaned_at: Option<u64>,
    /// Bytes that went with it.
    #[serde(default)]
    pub freed: u64,
}

/// The state directory of sessions.
#[must_use]
pub fn state_dir(home: &Path) -> PathBuf {
    home.join(STATE)
}

/// A terminal's own directory (`$DEVBOX_SESSION_DIR`).
#[must_use]
pub(crate) fn session_dir(home: &Path, id: &str) -> PathBuf {
    state_dir(home).join(id)
}

/// The Rex terminal a process is in, from the text of its `/proc/<pid>/cgroup`: its uuid and its
/// cgroup's path.
#[must_use]
pub fn terminal_of(cgroup_file: &str) -> Option<(String, String)> {
    let path = cgroup_file.lines().find_map(|line| line.strip_prefix("0::"))?.trim();
    let (_, last) = path.rsplit_once('/')?;
    let id = last.strip_prefix("terminal-")?;
    if !path.contains("/rex.service/") || !valid_id(id) {
        return None;
    }
    Some((id.to_owned(), path.to_owned()))
}

/// A uuid as Rex writes one: hexadecimal digits and dashes, 36 characters.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// Reads the record of terminal `id`.
#[must_use]
pub fn read_record(system: &dyn System, home: &Path, id: &str) -> Option<Record> {
    let data = system.read(&state_dir(home).join(format!("{id}.json"))).ok()?;
    serde_json::from_slice(&data).ok()
}

/// Writes a record: to a new file, then moved over the old one by `write`.
///
/// # Errors
///
/// When it cannot be written.
pub(crate) fn write_record(
    system: &dyn System,
    home: &Path,
    record: &Record,
) -> std::io::Result<()> {
    let dir = state_dir(home);
    system.create_dir_all(&dir, 0o700)?;
    let text = serde_json::to_string(record).unwrap_or_default() + "\n";
    system.write(&dir.join(format!("{}.json", record.id)), text.as_bytes(), 0o600)
}

/// Every record, sorted by id.
#[must_use]
pub fn records(system: &dyn System, home: &Path) -> Vec<Record> {
    let dir = state_dir(home);
    let mut found: Vec<Record> = system
        .read_dir(&dir)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|name| name.strip_suffix(".json").map(str::to_owned))
        .filter_map(|id| read_record(system, home, &id))
        .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

fn now_secs(system: &dyn System) -> u64 {
    system.now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The variables a terminal's shell gets (`devbox session env`), each with why:
///
/// - `DEVBOX_SESSION`, `DEVBOX_SESSION_DIR`: which terminal this is, and its own directory.
/// - `TMPDIR`, `TMP`, `TEMP`: where programs put temporary files; inside the session's directory,
///   on disk (the VM's `/tmp` is in memory) and gone with it. Claude Code keeps its own temporary
///   files (`claude-<uid>/`, the scratchpad, task output) under `TMPDIR` too.
/// - `PYTHONPYCACHEPREFIX`: Python's compiled files, which otherwise land beside every script.
/// - `DOCKER_HOST`: devbox's Docker socket for this terminal, when it answers.
///
/// `XDG_RUNTIME_DIR` is left as it is: `systemctl --user`, the user's D-Bus and every socket the
/// user's services offer are found through it.
#[must_use]
pub fn variables(home: &Path, id: &str, docker: Option<&Path>) -> Vec<(String, String)> {
    let dir = session_dir(home, id);
    let tmp = dir.join("tmp");
    let mut vars = vec![
        ("DEVBOX_SESSION".to_owned(), id.to_owned()),
        ("DEVBOX_SESSION_DIR".to_owned(), dir.display().to_string()),
        ("TMPDIR".to_owned(), tmp.display().to_string()),
        ("TMP".to_owned(), tmp.display().to_string()),
        ("TEMP".to_owned(), tmp.display().to_string()),
        ("PYTHONPYCACHEPREFIX".to_owned(), dir.join("pycache").display().to_string()),
    ];
    if let Some(socket) = docker {
        vars.push(("DOCKER_HOST".to_owned(), format!("unix://{}", socket.display())));
    }
    vars
}

/// Quotes a value for `sh`.
#[must_use]
pub fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The cgroup file of the calling process: `/proc/self/cgroup`, or `DEVBOX_PROC`'s.
fn own_cgroup(system: &dyn System) -> Option<String> {
    let proc =
        system.env("DEVBOX_PROC").filter(|p| !p.is_empty()).unwrap_or_else(|| "/proc".to_owned());
    let data = system.read(&Path::new(&proc).join("self/cgroup")).ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// The checkout a directory is in, if any.
fn checkout_of(system: &dyn System, dir: &str) -> String {
    if dir.is_empty() {
        return String::new();
    }
    system
        .run(
            &Command::new("git", ["-C", dir, "rev-parse", "--show-toplevel"])
                .timeout(std::time::Duration::from_secs(2)),
        )
        .ok()
        .filter(crate::system::Output::success)
        .map(|o| o.text().trim().to_owned())
        .unwrap_or_default()
}

/// Makes sure terminal `id` has a record and a directory, and returns them. Outside a Rex
/// terminal, `None`: nothing is recorded.
pub fn start(system: &dyn System, home: &Path, cwd: &str) -> Option<Record> {
    let (id, cgroup) = terminal_of(&own_cgroup(system)?)?;
    let record = if let Some(record) = read_record(system, home, &id) {
        record
    } else {
        {
            let record = Record {
                id: id.clone(),
                cgroup,
                started_at: now_secs(system),
                checkout: checkout_of(system, cwd),
                agents: Vec::new(),
                closed_at: None,
                over_at: None,
                cleaned_at: None,
                freed: 0,
            };
            write_record(system, home, &record).ok()?;
            record
        }
    };
    let dir = session_dir(home, &id);
    for sub in ["tmp", "pycache"] {
        let _ = system.create_dir_all(&dir.join(sub), 0o700);
    }
    Some(record)
}

/// Asks devbox's Docker socket service for this terminal's socket. `None` when it does not answer:
/// the terminal then talks to Docker directly, and what it makes is not marked.
#[must_use]
pub(crate) fn docker_socket(system: &dyn System, id: &str) -> Option<PathBuf> {
    use std::io::{BufRead, BufReader, Write};
    let runtime = system.env("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    let control = Path::new(&runtime).join("devbox/docker-proxy.sock");
    let mut conn = system.connect_unix(&control).ok()?;
    conn.set_timeout(Some(std::time::Duration::from_secs(2))).ok()?;
    writeln!(conn, "listen {id}").ok()?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).ok()?;
    line.trim().strip_prefix("ok ").map(PathBuf::from)
}

/// `devbox session env`: the lines a shell evaluates. Empty outside a Rex terminal.
#[must_use]
pub fn env_lines(system: &dyn System, home: &Path, cwd: &str) -> String {
    let Some(record) = start(system, home, cwd) else { return String::new() };
    let docker = docker_socket(system, &record.id);
    exports(&variables(home, &record.id, docker.as_deref()))
}

/// `export` lines for `sh`.
fn exports(vars: &[(String, String)]) -> String {
    let mut out = String::new();
    for (name, value) in vars {
        out.push_str("export ");
        out.push_str(name);
        out.push('=');
        out.push_str(&sh_quote(value));
        out.push('\n');
    }
    out
}

/// What an agent's session hook said, from its JSON on standard input.
#[derive(Debug, Default)]
pub struct HookInput {
    /// The agent's session id.
    pub session_id: String,
    /// Where it runs.
    pub cwd: String,
}

impl HookInput {
    /// Reads the fields devbox uses; what else is there is not looked at.
    #[must_use]
    pub fn parse(json: &[u8]) -> Self {
        let value: Value = serde_json::from_slice(json).unwrap_or(Value::Null);
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        Self { session_id: text("session_id"), cwd: text("cwd") }
    }
}

/// `devbox session hook <agent> start|end`: writes the agent's session down under its terminal,
/// and on its start gives an agent whose shells did not read `~/.bashrc` the terminal's
/// variables through `CLAUDE_ENV_FILE`. Quick and quiet: an agent waits for it (Claude Code gives
/// every end hook together 1.5 s). Returns whether it wrote anything.
pub fn hook(system: &dyn System, home: &Path, agent: &str, ended: bool, input: &HookInput) -> bool {
    let Some(mut record) = start(system, home, &input.cwd) else { return false };
    if input.session_id.is_empty()
        || !input.session_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return false;
    }
    let now = now_secs(system);
    match record.agents.iter_mut().find(|a| a.agent == agent && a.id == input.session_id) {
        Some(found) if ended => found.ended_at = Some(now),
        Some(found) => found.ended_at = None,
        None => record.agents.push(AgentRecord {
            agent: agent.to_owned(),
            id: input.session_id.clone(),
            cwd: input.cwd.clone(),
            started_at: now,
            ended_at: ended.then_some(now),
        }),
    }
    if write_record(system, home, &record).is_err() {
        return false;
    }
    if !ended {
        if let Some(file) = system.env("CLAUDE_ENV_FILE").filter(|f| !f.is_empty())
            && system.env("DEVBOX_SESSION").as_deref() != Some(record.id.as_str())
        {
            let lines =
                exports(&variables(home, &record.id, docker_socket(system, &record.id).as_deref()));
            let _ = system.append(Path::new(&file), lines.as_bytes(), 0o600);
        }
        let checkout = checkout_of(system, &input.cwd);
        if !checkout.is_empty()
            && let Some(common) = system
                .run(&Command::new(
                    "git",
                    ["-C", checkout.as_str(), "rev-parse", "--git-common-dir"],
                ))
                .ok()
                .filter(crate::system::Output::success)
        {
            let common = common.text().trim().to_owned();
            let common = if Path::new(&common).is_absolute() {
                PathBuf::from(common)
            } else {
                Path::new(&checkout).join(common)
            };
            let _ =
                crate::agents::exclude_in(system, &common, &mut crate::agents::Applied::default());
        }
    }
    // The sweeper measures at a session's start and cleans after an end; it runs outside the
    // agent, so the hook does not wait for it.
    let _ = system.run(
        &Command::new("systemctl", ["--user", "start", "--no-block", "devbox-clean.service"])
            .timeout(std::time::Duration::from_secs(2)),
    );
    true
}

/// Whether a terminal is over, still open, or cannot be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Its terminal is open.
    Open,
    /// Its terminal is gone, and something started from it still runs.
    Lingering,
    /// Its terminal is gone and nothing of it runs.
    Over,
    /// Rex could not be asked.
    Unknown,
}

/// What Rex said of its terminals.
enum Rex {
    NotAsked,
    Unanswered,
    Open(Vec<String>),
}

/// What the terminals look like now: the cgroups under `cgroup_root`, and Rex's list of terminals,
/// asked for once and only when a cgroup is empty.
pub struct Terminals<'a> {
    system: &'a dyn System,
    cgroup_root: PathBuf,
    rex: Rex,
}

impl<'a> Terminals<'a> {
    /// Looks at the cgroups under `cgroup_root` (`/sys/fs/cgroup`).
    #[must_use]
    pub fn new(system: &'a dyn System, cgroup_root: &Path) -> Self {
        Self { system, cgroup_root: cgroup_root.to_owned(), rex: Rex::NotAsked }
    }

    /// Whether the cgroup has a process in it. A cgroup that is gone has none.
    #[must_use]
    pub fn populated(&self, cgroup: &str) -> bool {
        let file = self.cgroup_root.join(cgroup.trim_start_matches('/')).join("cgroup.events");
        self.system.read(&file).is_ok_and(|data| {
            String::from_utf8_lossy(&data).lines().any(|l| l.trim() == "populated 1")
        })
    }

    /// The ids of the terminals Rex has open; `None` when it cannot be asked.
    pub fn open(&mut self) -> Option<&Vec<String>> {
        if matches!(self.rex, Rex::NotAsked) {
            let listed = self
                .system
                .run(
                    &Command::new("rex", ["block", "ls", "--json"])
                        .timeout(std::time::Duration::from_secs(10)),
                )
                .ok()
                .filter(crate::system::Output::success)
                .and_then(|o| serde_json::from_str::<Value>(&o.text()).ok())
                .and_then(|v| {
                    v["blocks"].as_array().map(|blocks| {
                        blocks
                            .iter()
                            .filter_map(|b| b["block_id"].as_str())
                            .map(|b| b.trim_start_matches("block:").to_owned())
                            .collect()
                    })
                });
            self.rex = listed.map_or(Rex::Unanswered, Rex::Open);
        }
        match &self.rex {
            Rex::Open(ids) => Some(ids),
            _ => None,
        }
    }

    /// The state of one terminal.
    pub fn state(&mut self, record: &Record) -> State {
        let populated = self.populated(&record.cgroup);
        match self.open() {
            None => {
                if populated {
                    State::Open
                } else {
                    State::Unknown
                }
            }
            Some(open) if open.contains(&record.id) => State::Open,
            Some(_) if populated => State::Lingering,
            Some(_) => State::Over,
        }
    }
}
