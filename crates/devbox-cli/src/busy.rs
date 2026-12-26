//! `devbox busy`: whether anything runs in the VM that should keep it awake. The gateway asks
//! every minute while the VM is up (ARCHITECTURE.md § Gateway, § In the devbox).
//!
//! What counts is a **program**: something started from a terminal, with everything it started.
//!
//! - In a Rex terminal, every program counts, in front, in the background or detached. Rex keeps
//!   each terminal's processes in a cgroup of its own (`rex.service/terminal-<id>`), which a
//!   process cannot leave by starting a new session, so nothing gets away. Nothing here asks Rex.
//! - In any other pseudo-terminal (an SSH session's, code-server's), the program in front counts.
//! - A shell waiting for a command does not count, nor do the ignored programs (pagers,
//!   monitors), the helpers tools leave behind (`ssh-agent`), or a program stopped with ctrl-z.
//! - An agent (Claude Code, Codex, `OpenCode`) counts while it is at work, and not while it waits
//!   for its owner: a sleep saves the VM's memory, so it carries on after the wake where it was
//!   (`[idle] agents_waiting = "awake"` makes a waiting one count). What it started that does
//!   not talk to it through its pipes (a dev server, a watcher) counts as itself.
//!
//!   The agent says which itself where it can: devbox's hooks (Claude Code's and Codex's
//!   `UserPromptSubmit`, `PostToolUse`, `Stop`, Claude Code's `Notification`, `OpenCode`'s plugin)
//!   run `devbox session hook <agent> working|waiting`, which writes it down under the agent's
//!   process ([`say`]). After it says it waits, only what it runs through its pipes can make it
//!   at work again; a tool it began after that keeps it at work while it runs. An agent whose
//!   session-start hook ran and that has said nothing since has had no turn yet, and waits the
//!   same way ([`started`]): what its terminal prints by itself is not work. After it says it
//!   works, it is at work until it says it waits, whatever it prints or uses: a model thinking
//!   fires no hook, prints a spinner and uses no CPU. Only when nothing of it moves for
//!   [`LOST_STOP_SECS`] (no reads, writes, CPU or tools) is its `Stop` taken as lost: it waits,
//!   and the phone hears it once. Where it said nothing, it is judged by what it does: it
//!   writes ([`PRINTED_BYTES`] over at least two looks within [`PRINTED_WINDOW_SECS`]; a redraw
//!   now and then is not work: an idle Claude Code redraws its prompt every 9 to 30
//!   minutes), it uses the CPU ([`AGENT_CPU_PERCENT`]), or what it runs through its pipes (a
//!   tool, a test; its MCP servers) began or uses the CPU, or its model's stream comes in
//!   ([`READ_BYTES`] read between two looks). One that has done none of that for
//!   `sleep.idle` waits for its owner. Each agent carries `why`: the evidence, in words.
//!
//! Also busy: a program of `idle.always_busy` running anywhere, and a load above `idle.load`
//! percent of the CPUs. A machine that cannot be looked at is an error, never idle.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use devbox_core::config::DotfilesIdle;
use devbox_core::system::System;
use serde_json::{Value, json};

/// The version of `devbox busy --json`.
pub const VERSION: i64 = 1;

/// The agents, by the names of their commands.
const AGENTS: [&str; 3] = [
    devbox_core::agents::AGENTS[0].program,
    devbox_core::agents::AGENTS[1].program,
    devbox_core::agents::AGENTS[2].program,
];

/// Programs that run another program's file, whose name says more than theirs. Node names its
/// main thread, and so itself, `MainThread`.
const INTERPRETERS: [&str; 9] =
    ["node", "bun", "deno", "python", "python3", "ruby", "bash", "sh", "npm"];

/// devbox's own commands that look, ask or wait, and so are never what runs: `sleep` (which
/// waits for the VM to freeze), `status`, `awake`, `busy`, `nudge` (the gateway's wait), `session`
/// (an agent's hooks), `log`. Its commands that do work (`sync`, `maintain`, `clean`, `context`)
/// are programs like any other.
const OWN_COMMANDS: [&str; 7] = ["sleep", "status", "awake", "busy", "nudge", "session", "log"];

/// Small services that tools start in a terminal and leave running: they hold keys and wait.
const HELPERS: [&str; 6] =
    ["ssh-agent", "gpg-agent", "keyboxd", "scdaemon", "dirmngr", "git-credential-"];

/// How long an agent must have done nothing before it waits for its owner, when the gateway has
/// not said: `sleep.idle`'s default.
pub const SLEEP_IDLE_SECS: u64 = 5 * 60;

/// What an agent must write within [`PRINTED_WINDOW_SECS`], over at least two looks, to be at work
/// by its output alone: more than a redraw.
pub const PRINTED_BYTES: u64 = 2048;

/// The window [`PRINTED_BYTES`] is counted over.
pub const PRINTED_WINDOW_SECS: u64 = 120;

/// The share of one CPU an agent's own process must use between two looks to be at work by it. An
/// idle Claude Code at its prompt uses 0.7%.
pub const AGENT_CPU_PERCENT: u64 = 10;

/// What an agent must read between two looks (`rchar` of `/proc/<pid>/io`, its own and its
/// daemons') for that to be a sign of life: its model's stream comes in while it thinks, which
/// prints little and uses no CPU. For an agent without hooks it is work only when two looks in
/// a row read this much: an idle Codex 0.178 reads 1.1 to 1.7 KB a look, and 181 to 206 KB in
/// one look every few (a refresh), for ever.
pub const READ_BYTES: u64 = 4096;

/// How long an agent whose hooks said it works may show no sign of life (no reads, writes, CPU or
/// tools) before its `Stop` is taken as lost and it counts as waiting, with one push.
pub const LOST_STOP_SECS: u64 = 60 * 60;

/// The CPU what an agent runs through its pipes must use between two looks to be at work, in
/// ticks of 1/100 s: a second. An MCP server that waits uses less.
const TOOLS_CPU_TICKS: u64 = 100;

/// The kind of a program that is an agent's daemon left after the agent ended.
const AGENT_DAEMON: &str = "agent daemon";
/// Where the agents' hooks write what each says it does, by its process (`<pid>-<start>`), or,
/// for a daemon that runs the hooks of several sessions, by its process and the session
/// (`<pid>-<start>-<session>`).
const SAID_DIR: &str = "agents-said";

/// What devrexd says of its sessions, and of itself: DevRex's service in the VM, which follows its
/// agents by their own words and events (`internal/devrexd`, `wrote`). It is written whenever a
/// session begins or ends its turn.
pub const DEVREXD_FILE: &str = "devrexd.json";

/// The name of DevRex's program: the service, and the parent of what runs in each of its terminals.
const DEVREXD: &str = "devrexd";

/// What an agent is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// It draws, or what it runs uses the CPU.
    Working,
    /// It has done nothing for `sleep.idle`: it waits for its owner.
    Waiting,
}

impl AgentState {
    /// `working` or `waiting`, as `--json` says it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
        }
    }
}

/// Why the VM is busy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    /// `terminal`, `background` (started from a terminal, without one now), `process` or `load`.
    pub kind: &'static str,
    /// The terminal, like `pts/3`.
    pub tty: Option<String>,
    /// The process.
    pub pid: Option<u32>,
    /// The program's name, or the load for `load`.
    pub comm: String,
}

/// A program that keeps the VM awake: one process and everything it started.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // each is its own fact of `--json`
pub struct Program {
    /// Its first process and when that started, which no other program ever has.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// `terminal`, `background` or `process`, as in [`Reason`].
    pub kind: &'static str,
    /// Its first process.
    pub pid: u32,
    /// The terminal it has, like `pts/3`.
    pub tty: Option<String>,
    /// The terminal it was started from: the same for all of one terminal's programs.
    pub terminal: String,
    /// The Rex terminal it is in (`terminal-<id>`, its cgroup), whatever terminal it has now.
    pub rex: Option<String>,
    /// The directory it runs in, the home as `~`.
    pub dir: String,
    /// How long it has run, not counting sleeps of the VM.
    pub age_secs: u64,
    /// The memory of all its processes.
    pub rss_kb: u64,
    /// How many processes it is.
    pub processes: usize,
    /// Whether it is an agent, or has one in it.
    pub agent: bool,
    /// Whether an agent runs in the same terminal, which may be using it.
    pub beside_agent: bool,
    /// For an agent: how long it has shown nothing, as one that waits for its owner.
    pub quiet_secs: Option<u64>,
    /// Whether the user keeps it (`devbox awake keep`), and wants no alerts about it.
    pub kept: bool,
    /// Its processes, each with when it started.
    pub members: Vec<(u32, u64)>,
    /// For an agent: at work, or waiting for its owner.
    pub state: Option<AgentState>,
    /// For an agent at work: what it runs now, like `cargo test`.
    pub doing: Option<String>,
    /// For an agent: what it started that runs on by itself (a dev server, a watcher), by
    /// process and name.
    pub started: Vec<(u32, String)>,
    /// Whether it keeps the VM awake: everything but an agent waiting for its owner with nothing
    /// of its own running.
    pub keeps_awake: bool,
    /// For an agent: why it is at work or waits, in words: `its terminal printed 3 KB in the
    /// last 2m`, `Claude Code says it waits for you`.
    pub why: Option<String>,
}

impl Program {
    fn json(&self) -> Value {
        let mut value = json!({
            "age_secs": self.age_secs, "agent": self.agent, "beside_agent": self.beside_agent,
            "dir": self.dir, "id": self.id, "kept": self.kept, "keeps_awake": self.keeps_awake,
            "name": self.name, "pid": self.pid, "processes": self.processes,
            "quiet_secs": self.quiet_secs, "rss_kb": self.rss_kb, "terminal": self.terminal,
        });
        if let Some(state) = self.state {
            value["state"] = json!(state.word());
        }
        if let Some(doing) = &self.doing {
            value["doing"] = json!(doing);
        }
        if let Some(why) = &self.why {
            value["why"] = json!(why);
        }
        if !self.started.is_empty() {
            let names: Vec<&str> = self.started.iter().map(|(_, name)| name.as_str()).collect();
            value["started"] = json!(names);
        }
        value
    }

    /// What an agent is doing, as people read it: `at work: running cargo test`, `waiting for
    /// you since 15:41 EST`, in the VM's zone. `None` for what is not an agent. `now` is the wall
    /// clock in seconds.
    #[must_use]
    pub fn agent_line(&self, now: u64, zone: &devbox_core::zone::Zone) -> Option<String> {
        match self.state? {
            AgentState::Working => Some(match (&self.doing, &self.why) {
                (Some(doing), _) => format!("at work: running {doing}"),
                (None, Some(why)) => format!("at work ({why})"),
                (None, None) => "at work".to_owned(),
            }),
            AgentState::Waiting => {
                let since = now.saturating_sub(self.quiet_secs.unwrap_or(0));
                let at =
                    zone.near(i64::try_from(since).unwrap_or(0), i64::try_from(now).unwrap_or(0));
                Some(format!("waiting for you since {at}"))
            }
        }
    }

    /// Whether "stop everything except agents" means it.
    #[must_use]
    pub const fn leftover(&self) -> bool {
        !self.agent && !self.beside_agent
    }
}

/// What `devbox busy` found.
#[derive(Clone, Debug, PartialEq)]
pub struct Busy {
    /// Whether anything keeps the VM awake.
    pub busy: bool,
    /// What does.
    pub reasons: Vec<Reason>,
    /// The programs among the reasons, which can be stopped.
    pub programs: Vec<Program>,
    /// Seconds since the VM was last seen busy, by the VM's uptime: never the wall clock, which
    /// is behind after a restore.
    pub idle_secs: u64,
    /// What the user kept with `devbox awake keep`: programs' ids, and the names of a closed
    /// terminal's containers.
    pub kept: BTreeSet<String>,
}

impl Busy {
    /// `devbox busy --json`, without the user's alert settings.
    #[must_use]
    pub fn json(&self) -> Value {
        let reasons: Vec<Value> = self
            .reasons
            .iter()
            .map(|r| json!({"comm": r.comm, "kind": r.kind, "pid": r.pid, "tty": r.tty}))
            .collect();
        let programs: Vec<Value> = self.programs.iter().map(Program::json).collect();
        json!({
            "busy": self.busy, "idle_secs": self.idle_secs, "programs": programs,
            "reasons": reasons, "v": VERSION,
        })
    }

    /// `devbox busy`: what keeps the VM awake, then each agent and what it is doing. `now` is
    /// the wall clock in seconds.
    #[must_use]
    pub fn human_at(&self, now: u64, zone: &devbox_core::zone::Zone) -> String {
        let mut text = self.human();
        for program in &self.programs {
            let Some(line) = program.agent_line(now, zone) else { continue };
            let tty = program.tty.as_deref().unwrap_or(&program.terminal);
            let keeps =
                if program.keeps_awake { "" } else { "; it does not keep the devbox awake" };
            writeln_string(
                &mut text,
                &format!("agent: {} on {tty} (pid {}), {line}{keeps}", program.name, program.pid),
            );
        }
        text
    }

    /// `devbox busy`, without the agents.
    #[must_use]
    pub fn human(&self) -> String {
        if !self.busy {
            return format!("idle for {}\n", duration(self.idle_secs));
        }
        let mut text = String::new();
        for reason in &self.reasons {
            let line = match (reason.kind, &reason.tty, reason.pid) {
                ("load", _, _) => format!("busy: {}\n", reason.comm),
                ("background", _, Some(pid)) => {
                    format!("busy: {} in the background (pid {pid})\n", reason.comm)
                }
                (_, Some(tty), Some(pid)) => {
                    format!("busy: {} on {tty} (pid {pid})\n", reason.comm)
                }
                (_, _, Some(pid)) => format!("busy: {} (pid {pid})\n", reason.comm),
                _ => format!("busy: {}\n", reason.comm),
            };
            text.push_str(&line);
        }
        text
    }
}

fn writeln_string(text: &mut String, line: &str) {
    text.push_str(line);
    text.push('\n');
}

/// A time as people say it: `40s`, `12m 3s`, `2h 5m`.
#[must_use]
pub fn duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {}s", secs / 60, secs % 60),
        _ => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
    }
}

/// Bytes as people read them: `900 B`, `2.3 KB`, `1.2 MB`.
#[must_use]
pub fn kilobytes(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let at = bytes as f64;
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{:.1} KB", at / 1000.0),
        _ => format!("{:.1} MB", at / 1_000_000.0),
    }
}

/// An agent as people call it: `Claude Code` for `claude`.
fn agent_name(command: &str) -> &str {
    match command {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        other => other,
    }
}

fn said_file(options: &Options, pid: u32, start: u64) -> PathBuf {
    options.state_dir.join(SAID_DIR).join(format!("{pid}-{start}"))
}

/// `devbox session hook <agent> working|waiting`, from an agent's hook: writes down what the agent
/// this command was started from says it does, by its process. Returns whether it found the agent
/// among this command's parents.
///
/// # Errors
///
/// When the machine cannot be looked at, or what it says cannot be written.
pub fn say(
    system: &dyn System,
    options: &Options,
    state: AgentState,
    input: &[u8],
) -> io::Result<bool> {
    say_as(system, options, state, false, input)
}

/// `devbox session hook <agent> start`, from an agent's session-start hook: an agent that has
/// said nothing yet has had no turn, and waits for its owner (judged by what its terminal
/// prints, an agent just started, with nobody typing, would keep the VM awake with its idle
/// redraws until its first turn ended). Only where nothing was said of this
/// process before: the same hook runs when a session is compacted or cleared, in the middle of
/// a turn too, and what the agent said then holds. Returns whether it wrote that.
///
/// # Errors
///
/// When the machine cannot be looked at, or what it says cannot be written.
pub fn started(system: &dyn System, options: &Options, input: &[u8]) -> io::Result<bool> {
    say_as(system, options, AgentState::Waiting, true, input)
}

fn say_as(
    system: &dyn System,
    options: &Options,
    state: AgentState,
    fresh: bool,
    input: &[u8],
) -> io::Result<bool> {
    let hook = devbox_core::sessions::HookInput::parse(input);
    let machine = look(system, options)?;
    let mut at: Option<u32> = system
        .read_link(&options.proc.join("self"))
        .ok()
        .and_then(|link| link.to_str().and_then(|pid| pid.parse().ok()));
    // An agent runs its hooks through a shell or two.
    for _ in 0..8 {
        let Some(pid) = at else { break };
        let Some(process) = machine.all.get(&pid) else {
            // `look` leaves out what it cannot read; a parent is in `/proc/<pid>/stat` all the same.
            let stat = of_process(system, &options.proc.join(pid.to_string()).join("stat"))?;
            at = stat
                .and_then(|s| parse_stat(&String::from_utf8_lossy(&s)))
                .map(|p| p.ppid)
                .filter(|p| *p != pid);
            continue;
        };
        if machine.agent(process).is_some() {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let uptime = machine.uptime as u64;
            // A daemon runs the hooks of every session of its agent (Codex 0.178's
            // app-server): each session's word is its own, with where it runs.
            let session: String = hook
                .session_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .take(64)
                .collect();
            let mut path = said_file(options, process.pid, process.start);
            if machine.agent_daemon(process) && !session.is_empty() {
                path.as_mut_os_string().push(format!("-{session}"));
            }
            if fresh && system.exists(&path) {
                return Ok(false);
            }
            let mut what = json!({"state": state.word(), "uptime": uptime});
            if fresh {
                what["fresh"] = json!(true);
            }
            if !hook.cwd.is_empty() {
                what["cwd"] = json!(hook.cwd);
            }
            if !session.is_empty() {
                what["session"] = json!(session);
            }
            system.create_dir_all(&options.state_dir.join(SAID_DIR), 0o755)?;
            system.write(&path, what.to_string().as_bytes(), 0o644)?;
            return Ok(true);
        }
        at = Some(process.ppid).filter(|parent| *parent != pid);
    }
    Ok(false)
}

/// One process, from `/proc/<pid>/stat` and, for Rex's, `/proc/<pid>/cgroup`.
#[derive(Clone, Debug)]
struct Process {
    pid: u32,
    comm: String,
    state: char,
    ppid: u32,
    pgrp: u32,
    session: u32,
    tty_nr: u32,
    tpgid: i64,
    cpu_ticks: u64,
    start: u64,
    rss_pages: u64,
    /// The Rex terminal it belongs to (`terminal-<id>`).
    rex: Option<String>,
    /// Whether it runs under code-server's unit (`code-server@<user>.service`): the editor's.
    editor: bool,
}

fn parse_stat(text: &str) -> Option<Process> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let pid = text[..open].trim().parse().ok()?;
    let comm = text.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // state ppid pgrp session tty_nr tpgid flags minflt cminflt majflt cmajflt utime stime cutime
    // cstime priority nice num_threads itrealvalue starttime vsize rss
    let number = |at: usize| fields.get(at).and_then(|f| f.parse::<u64>().ok()).unwrap_or(0);
    Some(Process {
        pid,
        comm,
        state: fields.first()?.chars().next()?,
        ppid: fields.get(1)?.parse().ok()?,
        pgrp: fields.get(2)?.parse().ok()?,
        session: fields.get(3)?.parse().ok()?,
        tty_nr: fields.get(4)?.parse().ok()?,
        tpgid: fields.get(5)?.parse().ok()?,
        cpu_ticks: number(11) + number(12),
        start: number(19),
        rss_pages: number(21),
        rex: None,
        editor: false,
    })
}

/// The name of a pseudo-terminal (`pts/3`), or `None` for another kind of terminal.
fn pts_name(tty_nr: u32) -> Option<String> {
    let major = (tty_nr >> 8) & 0xfff;
    let minor = (tty_nr & 0xff) | ((tty_nr >> 12) & 0xfff00);
    (136..=143).contains(&major).then(|| format!("pts/{}", (major - 136) * 256 + minor))
}

/// The Rex terminal in a process's `/proc/<pid>/cgroup`.
fn rex_terminal(cgroup: &str) -> Option<String> {
    let after = cgroup.split("/rex.service/").nth(1)?;
    let name = after.split(['/', '\n']).next()?;
    name.starts_with("terminal-").then(|| name.to_owned())
}

/// Reads a file of `/proc/<pid>`: `None` when the process ended meanwhile, an error when the
/// machine would not say (out of memory, for one), which must not look like a process less.
fn of_process(system: &dyn System, path: &Path) -> io::Result<Option<Vec<u8>>> {
    const NO_SUCH_PROCESS: i32 = 3;
    match system.read(path) {
        Ok(data) => Ok(Some(data)),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                || error.raw_os_error() == Some(NO_SUCH_PROCESS) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The Rex terminals open in the VM (`terminal-<id>`), whatever runs in them, an idle shell too:
/// what a restart of Rex's server would end.
///
/// # Errors
///
/// When the machine would not say what runs.
pub fn open_terminals(system: &dyn System, proc: &Path) -> io::Result<BTreeSet<String>> {
    Ok(processes(system, proc)?.into_values().filter_map(|process| process.rex).collect())
}

/// Whose a pseudo-terminal (`pts/3`) is, by what runs on it: `rex` (a terminal of Rex's
/// server), `editor` (code-server's) or `terminal` (any other: `ssh devbox`, Mosh).
#[must_use]
pub fn terminal_of(system: &dyn System, proc: &Path, terminal: &str) -> &'static str {
    let on: Vec<Process> =
        processes(system, proc).map_or_else(|_| Vec::new(), |all| all.into_values().collect());
    let mut on = on.iter().filter(|p| pts_name(p.tty_nr).as_deref() == Some(terminal));
    match on.find(|p| p.rex.is_some() || p.editor) {
        Some(process) if process.rex.is_some() => "rex",
        Some(_) => "editor",
        None => "terminal",
    }
}

/// The pseudo-terminal this process is on (`pts/3`), when it is on one.
#[must_use]
pub fn my_terminal(system: &dyn System, proc: &Path) -> Option<String> {
    let stat = system.read(&proc.join("self/stat")).ok()?;
    pts_name(parse_stat(&String::from_utf8_lossy(&stat))?.tty_nr)
}

/// The terminals of code-server's editor that are open, each with the program in front of it:
/// what restarting code-server ends. Rex's terminals are not among them: it does not end those.
///
/// # Errors
///
/// When the processes cannot be read.
pub fn editor_terminals(system: &dyn System, proc: &Path) -> io::Result<BTreeMap<u32, String>> {
    let all = processes(system, proc)?;
    let mut terminals = BTreeMap::new();
    for process in all.values().filter(|p| p.editor && p.tty_nr != 0) {
        let front = all
            .values()
            .find(|p| p.session == process.session && i64::from(p.pgrp) == process.tpgid)
            .unwrap_or(process);
        terminals.entry(process.session).or_insert_with(|| base(&front.comm).to_owned());
    }
    Ok(terminals)
}

/// A shell that draws the gateway's notices (`crate::notice`), as the machine has it now.
pub(crate) struct Shell {
    /// When its process started, as `/proc/<pid>/stat` says it.
    pub start: u64,
    /// Whether it is in front of a pseudo-terminal: what is typed there goes to it.
    pub front: bool,
    /// Whether it runs under code-server: a terminal of the editor's.
    pub editor: bool,
}

/// The process `pid`, as a shell that draws notices would be asked. `None` when it is gone.
pub(crate) fn shell(system: &dyn System, proc: &Path, pid: u32) -> Option<Shell> {
    let dir = proc.join(pid.to_string());
    let stat = system.read(&dir.join("stat")).ok()?;
    let process = parse_stat(&String::from_utf8_lossy(&stat))?;
    if matches!(process.state, 'Z' | 'X') {
        return None;
    }
    let cgroup = system.read(&dir.join("cgroup")).unwrap_or_default();
    Some(Shell {
        start: process.start,
        front: pts_name(process.tty_nr).is_some() && i64::from(process.pgrp) == process.tpgid,
        editor: String::from_utf8_lossy(&cgroup).contains("/code-server@"),
    })
}

/// The pseudo-terminals (`pts/3`) with a shell in front that waits at its prompt: what is read
/// there is what a person typed, since a shell at its prompt asks its terminal nothing. Empty
/// when the machine cannot be looked at.
pub(crate) fn at_prompt(system: &dyn System, options: &Options) -> BTreeSet<String> {
    let Ok(machine) = look(system, options) else { return BTreeSet::new() };
    machine
        .all
        .values()
        .filter(|process| i64::from(process.pgrp) == process.tpgid && machine.prompt(process))
        .filter_map(|process| pts_name(process.tty_nr))
        .collect()
}

/// The processes of the machine by their id; one that ends while it is read is left out, and so
/// are those that ended and the kernel's own.
fn processes(system: &dyn System, proc: &Path) -> io::Result<BTreeMap<u32, Process>> {
    let mut all = BTreeMap::new();
    for name in system.read_dir(proc)? {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let dir = proc.join(&name);
        let Some(stat) = of_process(system, &dir.join("stat"))? else { continue };
        let Some(mut process) = parse_stat(&String::from_utf8_lossy(&stat)) else { continue };
        if matches!(process.state, 'Z' | 'X') || process.pgrp == 0 {
            continue;
        }
        if let Some(cgroup) = of_process(system, &dir.join("cgroup"))? {
            let cgroup = String::from_utf8_lossy(&cgroup);
            process.rex = rex_terminal(&cgroup);
            process.editor = cgroup.contains("/code-server@");
        }
        all.insert(process.pid, process);
    }
    if all.is_empty() {
        return Err(io::Error::other(format!("no processes in {}", proc.display())));
    }
    Ok(all)
}

fn base(comm: &str) -> &str {
    comm.trim_start_matches('-')
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn first_number(system: &dyn System, path: &Path) -> Option<f64> {
    let text = String::from_utf8(system.read(path).ok()?).ok()?;
    text.split_whitespace().next()?.parse().ok()
}

fn cpus(system: &dyn System, proc: &Path) -> usize {
    let Ok(data) = system.read(&proc.join("cpuinfo")) else { return 1 };
    String::from_utf8_lossy(&data).lines().filter(|l| l.starts_with("processor")).count().max(1)
}

/// Where `devbox busy` looks and keeps what it saw.
#[derive(Clone, Debug)]
pub struct Options {
    /// `/proc`.
    pub proc: PathBuf,
    /// Where the last time the VM was busy is kept.
    pub state_dir: PathBuf,
    /// The user's home, shown as `~`.
    pub home: String,
    /// The rules.
    pub idle: DotfilesIdle,
    /// How long an agent must have done nothing before it waits for its owner: the gateway's
    /// `sleep.idle`, which it passes with `--idle-secs`.
    pub sleep_idle_secs: u64,
}

/// The machine at one moment.
struct Machine<'a> {
    system: &'a dyn System,
    options: &'a Options,
    all: BTreeMap<u32, Process>,
    uptime: f64,
}

/// One program being put together: the processes nothing else of it started, and all of it.
struct Group {
    kind: &'static str,
    terminal: String,
    rex: Option<String>,
    roots: Vec<u32>,
    members: BTreeSet<u32>,
}

impl Machine<'_> {
    fn arguments(&self, pid: u32) -> Vec<String> {
        let path = self.options.proc.join(pid.to_string()).join("cmdline");
        let data = self.system.read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&data);
        text.split('\0').filter(|part| !part.is_empty()).map(str::to_owned).collect()
    }

    fn listed(list: &[String], comm: &str) -> bool {
        list.iter().any(|name| name == base(comm))
    }

    /// Whether `pid` is `ancestor` or was started by it.
    fn within(&self, pid: u32, ancestor: u32) -> bool {
        let mut at = pid;
        // As deep as there are processes at most, whatever the table says.
        for _ in 0..=self.all.len() {
            if at == ancestor {
                return true;
            }
            match self.all.get(&at) {
                Some(process) if process.ppid != at => at = process.ppid,
                _ => return false,
            }
        }
        false
    }

    /// Whether a process is a shell that only waits for commands: on a terminal, given none to
    /// run, and in front or with what is in front started from it. A loop put in the background
    /// is a shell too, and is neither.
    fn prompt(&self, process: &Process) -> bool {
        if process.tty_nr == 0 || !Self::listed(&self.options.idle.shells, &process.comm) {
            return false;
        }
        let in_front = u32::try_from(process.tpgid).unwrap_or(0);
        if process.pid != process.session
            && process.pgrp != in_front
            && !self.within(in_front, process.pid)
        {
            return false;
        }
        let mut arguments = self.arguments(process.pid).into_iter().skip(1);
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--rcfile" | "--init-file" | "-o" | "+o" | "-O" | "+O" => {
                    arguments.next();
                }
                long if long.starts_with("--") => {}
                // -c, also as in -lc: a command to run.
                short if short.starts_with('-') => {
                    if short.contains('c') {
                        return false;
                    }
                }
                _ => return false, // a script
            }
        }
        true
    }

    /// The agent a process is, if it is one.
    fn agent(&self, process: &Process) -> Option<&'static str> {
        let known = |name: &str| {
            let name = name.trim_end_matches(".mjs").trim_end_matches(".js");
            AGENTS.into_iter().find(|agent| *agent == name)
        };
        if let Some(agent) = known(base(&process.comm)) {
            return Some(agent);
        }
        let arguments = self.arguments(process.pid);
        let program = file_name(arguments.first()?);
        known(program).or_else(|| {
            INTERPRETERS.contains(&program).then(|| known(file_name(arguments.get(1)?))).flatten()
        })
    }

    /// What people call a process: `vite` run by Node is `node vite`.
    fn name(&self, process: &Process) -> String {
        let comm = base(&process.comm);
        if comm != "MainThread" && !INTERPRETERS.contains(&comm) {
            return comm.to_owned();
        }
        let arguments = self.arguments(process.pid);
        let program = arguments.first().map_or(comm, |first| file_name(first));
        match arguments.get(1).filter(|second| !second.starts_with('-')) {
            Some(second) => format!("{program} {}", file_name(second)),
            None => program.to_owned(),
        }
    }

    /// Everything the processes `roots` started, with them.
    fn tree(&self, roots: &[u32]) -> BTreeSet<u32> {
        self.all.keys().copied().filter(|pid| roots.iter().any(|r| self.within(*pid, *r))).collect()
    }

    /// The programs of every Rex terminal.
    fn in_rex(&self) -> Vec<Group> {
        let mut terminals: BTreeMap<&str, Vec<&Process>> = BTreeMap::new();
        for process in self.all.values() {
            if let Some(terminal) = &process.rex {
                terminals.entry(terminal).or_default().push(process);
            }
        }
        let mut groups = Vec::new();
        for (terminal, processes) in terminals {
            let working: BTreeMap<u32, &Process> = processes
                .iter()
                .filter(|process| !self.prompt(process) && process.comm != DEVREXD)
                .map(|process| (process.pid, *process))
                .collect();
            let name = processes
                .iter()
                .find_map(|process| pts_name(process.tty_nr))
                .unwrap_or_else(|| terminal.to_owned());
            // What a shell ran is one job, which may be a pipeline: one process group.
            let mut jobs: BTreeMap<u32, Group> = BTreeMap::new();
            for (pid, process) in &working {
                let mut root = *process;
                while let Some(parent) = working.get(&root.ppid) {
                    root = parent;
                }
                let group = jobs.entry(root.pgrp).or_insert_with(|| Group {
                    kind: "background",
                    terminal: name.clone(),
                    rex: Some(terminal.to_owned()),
                    roots: Vec::new(),
                    members: BTreeSet::new(),
                });
                group.members.insert(*pid);
                if root.pid == *pid {
                    group.roots.push(*pid);
                    if pts_name(process.tty_nr).is_some() {
                        group.kind = "terminal";
                    }
                }
            }
            groups.extend(self.fold_agent_daemons(jobs.into_values().collect()));
        }
        groups
    }

    /// Whether a process is an agent's own helper with no terminal: Codex 0.177's
    /// `codex app-server --managed-daemon` and its `pid-update-loop`, started from the terminal
    /// and so in its cgroup, but children of the user's service manager.
    fn agent_daemon(&self, process: &Process) -> bool {
        // Only a daemon an agent says it is by what it runs (Codex 0.177's `app-server`): an agent
        // whose terminal closed has no terminal either, and is still an agent at work.
        process.tty_nr == 0
            && self.agent(process).is_some()
            && self.arguments(process.pid).iter().any(|arg| arg == "app-server")
    }

    /// One entry per agent session: the jobs of a terminal that are an agent's daemons (and what
    /// they started) go under the agent on the terminal, as its helpers; with no agent on the
    /// terminal they are left out, since an agent's daemon never keeps the VM awake by itself.
    fn fold_agent_daemons(&self, jobs: Vec<Group>) -> Vec<Group> {
        let (daemons, mut kept): (Vec<Group>, Vec<Group>) = jobs.into_iter().partition(|group| {
            !group.roots.is_empty()
                && group
                    .roots
                    .iter()
                    .all(|pid| self.all.get(pid).is_some_and(|p| self.agent_daemon(p)))
        });
        let interface = kept.iter_mut().find(|group| {
            group
                .members
                .iter()
                .filter_map(|pid| self.all.get(pid))
                .any(|p| p.tty_nr != 0 && self.agent(p).is_some())
        });
        if let Some(interface) = interface {
            for daemon in daemons {
                interface.members.extend(daemon.members);
            }
        } else {
            // Left after its agent ended: shown, and stopped with a closed terminal's leftovers,
            // but it does not keep the VM awake.
            kept.extend(daemons.into_iter().map(|daemon| Group { kind: AGENT_DAEMON, ..daemon }));
        }
        kept
    }

    /// The program in front of every other pseudo-terminal.
    fn in_front(&self) -> Vec<Group> {
        let rex: BTreeSet<u32> =
            self.all.values().filter(|p| p.rex.is_some()).map(|p| p.tty_nr).collect();
        let mut terminals: BTreeMap<u32, (String, u32)> = BTreeMap::new();
        for process in self.all.values() {
            if process.tty_nr != 0
                && !rex.contains(&process.tty_nr)
                && let Some(name) = pts_name(process.tty_nr)
                && let Some(front) = u32::try_from(process.tpgid).ok().filter(|group| *group > 0)
            {
                terminals.entry(process.tty_nr).or_insert((name, front));
            }
        }
        let mut groups = Vec::new();
        for (terminal, front) in terminals.into_values() {
            let first = self
                .all
                .get(&front)
                .or_else(|| self.all.values().find(|process| process.pgrp == front));
            let Some(first) = first.filter(|first| !self.prompt(first)) else { continue };
            let roots = vec![first.pid];
            let mut members = self.tree(&roots);
            members.extend(self.all.values().filter(|p| p.pgrp == front).map(|p| p.pid));
            groups.push(Group { kind: "terminal", terminal, rex: None, roots, members });
        }
        groups
    }

    /// Whether a process is one of devbox's own commands that look, ask or wait
    /// ([`OWN_COMMANDS`]): never what runs, whoever asks (a second `devbox sleep`
    /// would otherwise take the first for a program that keeps the VM awake).
    fn own_command(&self, process: &Process) -> bool {
        base(&process.comm) == "devbox"
            && self
                .arguments(process.pid)
                .get(1)
                .is_some_and(|word| OWN_COMMANDS.contains(&word.as_str()))
    }

    /// Whether a program is one that does not count.
    fn ignored(&self, group: &Group, myself: Option<u32>) -> bool {
        let stopped = |pid: &u32| self.all.get(pid).is_none_or(|process| process.state == 'T');
        if group.members.iter().all(stopped) {
            return true;
        }
        group.roots.iter().all(|pid| {
            let Some(process) = self.all.get(pid) else { return true };
            myself == Some(*pid)
                || self.own_command(process)
                || Self::listed(&self.options.idle.ignore, &process.comm)
                || (process.tty_nr == 0
                    && HELPERS.iter().any(|helper| process.comm.starts_with(helper)))
        })
    }

    fn program(&self, group: &Group) -> Option<Program> {
        let members: Vec<&Process> = group.members.iter().filter_map(|p| self.all.get(p)).collect();
        // The head of the job when it is there still, and the oldest of it otherwise.
        let first = group
            .roots
            .iter()
            .filter_map(|pid| self.all.get(pid))
            .min_by_key(|process| (process.pid != process.pgrp, process.pid))?;
        let agent = members.iter().find_map(|process| self.agent(process));
        let dir = self
            .system
            .read_link(&self.options.proc.join(first.pid.to_string()).join("cwd"))
            .map_or_default(|path| self.shown(&path));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let uptime = self.uptime as u64;
        Some(Program {
            id: format!("{}-{}", first.pid, first.start),
            name: agent.map_or_else(|| self.name(first), str::to_owned),
            kind: group.kind,
            pid: first.pid,
            tty: pts_name(first.tty_nr),
            terminal: group.terminal.clone(),
            rex: group.rex.clone(),
            dir,
            // Ticks of 1/100 s, and pages of 4 KiB: the VM's kernel on both architectures.
            age_secs: uptime.saturating_sub(first.start / 100),
            rss_kb: members.iter().map(|process| process.rss_pages * 4).sum(),
            processes: members.len(),
            agent: agent.is_some(),
            beside_agent: false,
            quiet_secs: None,
            kept: false,
            members: members.iter().map(|process| (process.pid, process.start)).collect(),
            state: None,
            doing: None,
            started: Vec::new(),
            keeps_awake: true,
            why: None,
        })
    }

    fn shown(&self, path: &Path) -> String {
        let path = path.to_string_lossy();
        match path.strip_prefix(self.options.home.as_str()) {
            Some(rest)
                if !self.options.home.is_empty() && (rest.is_empty() || rest.starts_with('/')) =>
            {
                format!("~{rest}")
            }
            _ => path.into_owned(),
        }
    }

    /// The pipes and sockets a process holds, as `/proc/<pid>/fd` names them (`pipe:[123]`).
    fn channels(&self, pid: u32) -> BTreeSet<String> {
        let dir = self.options.proc.join(pid.to_string()).join("fd");
        let Ok(names) = self.system.read_dir(&dir) else { return BTreeSet::new() };
        names
            .iter()
            .filter_map(|name| self.system.read_link(&dir.join(name)).ok())
            .map(|target| target.to_string_lossy().into_owned())
            .filter(|target| target.starts_with("pipe:") || target.starts_with("socket:"))
            .collect()
    }

    /// The agent of a program and what of it talks to the agent and what runs by itself: the
    /// agent's own process (the first of the program that is one), what writes into the agent's
    /// pipes (its tools, commands and MCP servers, which are its work), and the first process of
    /// each thing it started that does not (a dev server, a watcher), which counts as itself.
    fn agent_parts(&self, program: &Program) -> Option<AgentParts> {
        let members: Vec<&Process> =
            program.members.iter().filter_map(|(pid, _)| self.all.get(pid)).collect();
        // The agent on the terminal, before any daemon of it without one.
        let agent = members
            .iter()
            .filter(|process| self.agent(process).is_some())
            .min_by_key(|process| (process.tty_nr == 0, process.start, process.pid))?;
        // Its daemons, and all they started, are the agent itself: not its tools, and not
        // something it started that runs on.
        let daemons: Vec<u32> = members
            .iter()
            .filter(|process| process.pid != agent.pid && self.agent_daemon(process))
            .map(|process| process.pid)
            .collect();
        let channels = self.channels(agent.pid);
        let talks = |pid: u32| {
            let output = self.options.proc.join(pid.to_string()).join("fd/1");
            self.system
                .read_link(&output)
                .is_ok_and(|target| channels.contains(target.to_string_lossy().as_ref()))
        };
        let mut piped = Vec::new();
        let mut on_its_own: Vec<u32> = Vec::new();
        for process in &members {
            if process.pid == agent.pid
                || self.agent(process).is_some()
                || daemons.iter().any(|daemon| self.within(process.pid, *daemon))
                || self.agent_internal(process)
            {
                continue;
            }
            if talks(process.pid) {
                piped.push(process.pid);
            } else if process.state != 'T' {
                on_its_own.push(process.pid);
            }
        }
        // Each thing it started once, by its first process: not what that one started.
        let started = on_its_own
            .iter()
            .copied()
            .filter(|pid| {
                self.all.get(pid).is_none_or(|process| !on_its_own.contains(&process.ppid))
            })
            .collect();
        Some(AgentParts { agent: agent.pid, daemons, piped, started })
    }

    /// Whether a process is the agent's own housekeeping, not work it was given: Claude Code's
    /// shell snapshot (`source …/shell-snapshots/…`), which would show in `--why` as "started by
    /// claude".
    fn agent_internal(&self, process: &Process) -> bool {
        self.arguments(process.pid).iter().any(|a| a.contains("/shell-snapshots/"))
    }

    /// The bytes a process has written, from `/proc/<pid>/io` (`wchar`): to its terminal, mostly.
    fn written(&self, pid: u32) -> Option<u64> {
        self.io(pid, "wchar:")
    }

    /// When, in the VM's local time, an uptime of `at` seconds was.
    fn since(&self, at: u64) -> String {
        let now = i64::try_from(crate::unix_now(self.system)).unwrap_or(0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ago = (self.uptime as u64).saturating_sub(at);
        let zone = devbox_core::zone::Zone::load(self.system);
        zone.near(now - i64::try_from(ago).unwrap_or(0), now)
    }

    /// One push when an agent that said it works is taken as waiting: its `Stop` was lost, or it
    /// hangs, and the VM may now sleep under it.
    fn lost_stop(&self, name: &str, program: &Program) {
        let Ok(settings) = crate::ntfy_settings(self.system) else { return };
        let message = devbox_core::ntfy::Message::new(
            format!("devbox: {name} looks stuck"),
            format!(
                "{name} in {} said it was working, but nothing of it has moved for an hour, so it no longer keeps the devbox awake. If it is still at work, look at its terminal.",
                program.dir
            ),
        );
        let _ = devbox_core::ntfy::publish(self.system, &settings, &message);
    }

    /// The bytes a process has read, from `/proc/<pid>/io` (`rchar`): its model's stream, its
    /// files, its terminal.
    fn read_bytes(&self, pid: u32) -> Option<u64> {
        self.io(pid, "rchar:")
    }

    fn io(&self, pid: u32, key: &str) -> Option<u64> {
        let path = self.options.proc.join(pid.to_string()).join("io");
        let text = String::from_utf8(self.system.read(&path).ok()?).ok()?;
        text.lines().find_map(|line| line.strip_prefix(key))?.trim().parse().ok()
    }

    /// What a file of the agents' hooks says: at work or waiting, at which uptime, and where.
    fn said_in(&self, path: &Path) -> Option<(Said, Option<String>)> {
        let value: Value = serde_json::from_slice(&self.system.read(path).ok()?).ok()?;
        let state = match value["state"].as_str()? {
            "working" => AgentState::Working,
            "waiting" => AgentState::Waiting,
            _ => return None,
        };
        let said = Said {
            state,
            at: value["uptime"].as_u64()?,
            fresh: value["fresh"].as_bool().unwrap_or(false),
        };
        Some((said, value["cwd"].as_str().map(str::to_owned)))
    }

    /// What the hooks last said of an agent, its own or its daemons', and whether its hooks speak
    /// at all. A daemon that is no terminal's (Codex 0.178's app-server serves every session,
    /// and was started before them) speaks for an agent of its kind when that
    /// agent is the only one on a terminal, or when the word came from where the agent runs.
    fn said(&self, agent: &Process, parts: &AgentParts) -> (Option<Said>, bool) {
        let kind = self.agent(agent);
        let dir = self.options.state_dir.join(SAID_DIR);
        let alone = self
            .all
            .values()
            .filter(|process| process.tty_nr != 0 && self.agent(process) == kind)
            .count()
            <= 1;
        let cwd = self
            .system
            .read_link(&self.options.proc.join(agent.pid.to_string()).join("cwd"))
            .ok()
            .map(|path| path.display().to_string());
        let mut hooked = false;
        let mut words = Vec::new();
        for name in self.system.read_dir(&dir).unwrap_or_default() {
            let mut parts_of = name.splitn(3, '-');
            let (Some(pid), Some(start)) = (parts_of.next(), parts_of.next()) else { continue };
            let session = parts_of.next();
            let Some(process) = pid.parse::<u32>().ok().and_then(|pid| self.all.get(&pid)) else {
                continue;
            };
            if process.start.to_string() != start {
                continue;
            }
            let own = process.pid == agent.pid;
            let daemon = parts.daemons.contains(&process.pid)
                || (self.agent_daemon(process) && self.agent(process) == kind);
            if !own && !daemon {
                continue;
            }
            let Some((word, said_cwd)) = self.said_in(&dir.join(&name)) else { continue };
            hooked = true;
            let ours = own
                || (parts.daemons.contains(&process.pid) && session.is_none())
                || alone
                || (said_cwd.is_some() && said_cwd == cwd);
            if ours {
                words.push(word);
            }
        }
        let now = self.uptime_secs();
        let said = words.into_iter().filter(|word| word.at <= now).max_by_key(|word| word.at);
        (said, hooked)
    }

    /// What devrexd says of its sessions' agents, by their terminal: nothing when it does not run,
    /// for then its last word may be old, and what an agent does decides.
    fn devrex(&self) -> BTreeMap<String, Value> {
        let path = self.options.state_dir.join(DEVREXD_FILE);
        let Some(said) = self
            .system
            .read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .filter(|said| {
                said["pid"]
                    .as_u64()
                    .and_then(|pid| u32::try_from(pid).ok())
                    .and_then(|pid| self.all.get(&pid))
                    .is_some_and(|process| process.comm == DEVREXD)
            })
        else {
            return BTreeMap::new();
        };
        said["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|word| {
                Some((format!("terminal-{}", word["terminal"].as_str()?), word.clone()))
            })
            .collect()
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn uptime_secs(&self) -> u64 {
        self.uptime as u64
    }

    /// Fills in, for each agent, whether it is at work or waits for its owner, how long it has
    /// been quiet and why: from what it says of itself, and from what it did since the last look,
    /// kept in `agents-seen.json`. Counted by the VM's uptime: the clock jumps when the VM wakes.
    #[allow(clippy::too_many_lines)] // one judgment, read top to bottom
    fn listen(&self, programs: &mut [Program]) {
        let path = self.options.state_dir.join("agents-seen.json");
        let before: serde_json::Map<String, Value> = self
            .system
            .read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let now = self.uptime as u64;
        let limit = self.options.sleep_idle_secs.max(1);
        let waiting_counts = self.options.idle.waiting_agents_keep_awake();
        let mut seen = serde_json::Map::new();
        let devrex = self.devrex();
        for program in programs.iter_mut().filter(|program| program.agent) {
            if let Some(word) = program.rex.as_ref().and_then(|terminal| devrex.get(terminal)) {
                self.as_devrex_says(program, word, waiting_counts);
                continue;
            }
            let Some(parts) = self.agent_parts(program) else { continue };
            let Some(agent) = self.all.get(&parts.agent) else { continue };
            let cpu = |pids: &mut dyn Iterator<Item = u32>| -> u64 {
                pids.filter_map(|pid| self.all.get(&pid)).map(|process| process.cpu_ticks).sum()
            };
            // What it printed is its terminal's output only when it has a terminal: a daemon's
            // writes go to its sockets (318 KB in 2m of an idle Codex 0.177).
            let wrote = (agent.tty_nr != 0).then(|| self.written(parts.agent)).flatten();
            let own = agent.cpu_ticks;
            let tools = cpu(&mut parts.piped.iter().copied());
            // What it and its daemons read: Codex 0.177's model stream goes to its daemon.
            let reads: Option<u64> = std::iter::once(parts.agent)
                .chain(parts.daemons.iter().copied())
                .filter_map(|pid| self.read_bytes(pid))
                .reduce(|a, b| a + b);
            let name = agent_name(&program.name);
            // What its hooks said, of the agent or of a daemon of it: Codex runs its hooks from
            // its daemon, so they name that process. The latest word wins.
            let (said, hooked) = self.said(agent, &parts);
            let was = before
                .get(&program.id)
                .filter(|was| was["at"].as_u64().is_some_and(|at| at <= now));
            let number = |key: &str| was.and_then(|was| was[key].as_u64());
            let mut printed: Vec<(u64, u64)> = was
                .and_then(|was| serde_json::from_value(was["printed"].clone()).ok())
                .unwrap_or_default();
            printed.retain(|(at, _)| now.saturating_sub(*at) < PRINTED_WINDOW_SECS);
            // What it does now, as evidence; and whether what it runs does something.
            let mut evidence: Option<String> = None;
            let mut tool_now = false;
            let mut reading = None;
            let mut read_now = None;
            if let Some(at) = number("at") {
                let span = (now - at).max(1);
                if let (Some(wrote), Some(before)) = (wrote, number("wrote"))
                    && wrote > before
                {
                    printed.push((now, wrote - before));
                }
                let known: Vec<u64> = was
                    .and_then(|was| serde_json::from_value(was["piped"].clone()).ok())
                    .unwrap_or_default();
                let begun = parts
                    .piped
                    .iter()
                    .filter_map(|pid| self.all.get(pid))
                    .filter(|process| {
                        !known.contains(&u64::from(process.pid)) && process.start / 100 >= at
                    })
                    .max_by_key(|process| (process.start, process.pid));
                let busiest = parts
                    .piped
                    .iter()
                    .filter_map(|pid| self.all.get(pid))
                    .max_by_key(|p| p.cpu_ticks);
                if let Some(tool) = begun {
                    tool_now = true;
                    evidence = Some(format!("a tool runs: {}", self.command(tool)));
                } else if tools.saturating_sub(number("tools").unwrap_or(tools)) >= TOOLS_CPU_TICKS
                    && let Some(tool) = busiest
                {
                    tool_now = true;
                    evidence = Some(format!("what it runs uses the CPU: {}", self.command(tool)));
                }
                // Ticks of 1/100 s: ticks a second are percent of one CPU.
                let percent = own.saturating_sub(number("cpu").unwrap_or(own)) / span;
                let total: u64 = printed.iter().map(|(_, bytes)| bytes).sum();
                if evidence.is_none() && printed.len() >= 2 && total >= PRINTED_BYTES {
                    evidence = Some(format!(
                        "its terminal printed {} in the last {}m",
                        kilobytes(total),
                        PRINTED_WINDOW_SECS / 60
                    ));
                } else if evidence.is_none() && percent >= AGENT_CPU_PERCENT {
                    evidence = Some(format!("it used {percent}% of a CPU"));
                }
                read_now =
                    reads.zip(number("reads")).map(|(reads, before)| reads.saturating_sub(before));
                reading = read_now.filter(|bytes| *bytes >= READ_BYTES);
                // Without hooks, its model's stream coming in is work, when two looks in a row
                // read it: an idle client's refresh is one. With hooks it is only a sign of life,
                // for a `Stop` that may have been lost.
                let streaming = number("read_last").is_some_and(|bytes| bytes >= READ_BYTES);
                if let (None, false, Some(bytes), true) = (&evidence, hooked, reading, streaming) {
                    evidence = Some(format!(
                        "it receives its model's stream: {} since the last look",
                        kilobytes(bytes)
                    ));
                }
            }
            let first = was.is_none();
            let active =
                if first || evidence.is_some() { now } else { number("active").unwrap_or(now) };
            let tool_at = if tool_now { Some(now) } else { number("tool") };
            let read_at = if reading.is_some() { Some(now) } else { number("read") };
            let why_was = was.and_then(|was| was["why"].as_str().map(str::to_owned));
            let why_now = evidence.clone().or(why_was);
            let mut lost = false;
            let fresh = said.is_some_and(|said| said.fresh);
            let (state, quiet, why) = match said.map(|said| (said.state, said.at)) {
                // It says it works: it is at work until its hooks say it waits, whatever it
                // prints or uses (a model thinking fires no hook, prints a spinner and uses no
                // CPU: judged by those, the VM would sleep under an agent mid-turn). Only when
                // nothing of it moved for an hour is its `Stop` taken as lost.
                Some((AgentState::Working, at)) => {
                    let life = [Some(at), Some(active), read_at, tool_at]
                        .into_iter()
                        .flatten()
                        .max()
                        .unwrap_or(at);
                    let quiet = now - life;
                    if quiet >= LOST_STOP_SECS {
                        lost = true;
                        (
                            AgentState::Waiting,
                            quiet,
                            Some(format!(
                                "{name} said it was working, but nothing of it has moved for {}: taken as waiting",
                                duration(quiet)
                            )),
                        )
                    } else {
                        (
                            AgentState::Working,
                            quiet,
                            Some(format!("{name} says it is working (since {})", self.since(at))),
                        )
                    }
                }
                // It says it waits: from then on only what it runs makes it at work: a tool it
                // began after that keeps it at work while the tool runs (a command the user
                // allowed), and what its tools do counts for `sleep.idle`. Not its output or CPU:
                // an idle Claude Code redraws its prompt.
                Some((AgentState::Waiting, at)) => {
                    let running = parts
                        .piped
                        .iter()
                        .filter_map(|pid| self.all.get(pid))
                        .filter(|process| process.start / 100 >= at)
                        .max_by_key(|process| (process.start, process.pid));
                    let latest = tool_at.filter(|tool| *tool >= at).map_or(at, |tool| tool.max(at));
                    let quiet = now - latest;
                    if let Some(tool) = running {
                        (
                            AgentState::Working,
                            0,
                            Some(format!(
                                "a tool it began after it waited runs: {}",
                                self.command(tool)
                            )),
                        )
                    } else if latest > at && quiet < limit {
                        (AgentState::Working, quiet, why_now.clone())
                    } else if fresh {
                        // Its session began and it was given nothing yet.
                        (AgentState::Waiting, quiet, Some(format!("{name} has had no turn yet")))
                    } else {
                        (AgentState::Waiting, quiet, Some(format!("{name} says it waits for you")))
                    }
                }
                // No word from its hooks: what it does decides.
                None => {
                    let quiet = now - active;
                    if quiet >= limit {
                        (
                            AgentState::Waiting,
                            quiet,
                            Some(format!("it has done nothing for {}", duration(quiet))),
                        )
                    } else if let Some(evidence) = &evidence {
                        (AgentState::Working, quiet, Some(evidence.clone()))
                    } else if first || (quiet == 0 && why_now.is_none()) {
                        (AgentState::Working, quiet, Some("just seen".to_owned()))
                    } else {
                        let why = why_now.clone().map_or_else(
                            || format!("last at work {} ago", duration(quiet)),
                            |why| format!("{why}, {} ago", duration(quiet)),
                        );
                        (AgentState::Working, quiet, Some(why))
                    }
                }
            };
            program.quiet_secs = Some(quiet);
            program.why = why;
            let mut entry = json!({
                "at": now, "active": active, "cpu": own, "tools": tools,
                "piped": parts.piped, "printed": printed,
            });
            if let Some(wrote) = wrote {
                entry["wrote"] = json!(wrote);
            }
            if let Some(tool) = tool_at {
                entry["tool"] = json!(tool);
            }
            if let Some(reads) = reads {
                entry["reads"] = json!(reads);
            }
            if let Some(read) = read_at {
                entry["read"] = json!(read);
            }
            if let Some(bytes) = read_now {
                entry["read_last"] = json!(bytes);
            }
            if lost {
                // One push for a lost `Stop`, the first time it is taken so.
                let said_at = was.and_then(|was| was["lost"].as_u64());
                entry["lost"] = json!(said_at.unwrap_or(now));
                if said_at.is_none() {
                    self.lost_stop(name, program);
                }
            }
            if let Some(why) =
                evidence.or_else(|| was.and_then(|was| was["why"].as_str().map(str::to_owned)))
            {
                entry["why"] = json!(why);
            }
            seen.insert(program.id.clone(), entry);
            if state == AgentState::Waiting {
                // While it waits, what it started that runs on is what keeps the VM awake.
                program.started = parts
                    .started
                    .iter()
                    .filter_map(|pid| {
                        self.all.get(pid).map(|process| (*pid, self.command(process)))
                    })
                    .collect();
                program.state = Some(AgentState::Waiting);
                program.keeps_awake = waiting_counts || !program.started.is_empty();
            } else {
                program.state = Some(AgentState::Working);
                // What it runs now: the newest of its tools that began since it last went quiet
                // for long, not an MCP server it has had all along.
                program.doing = parts
                    .piped
                    .iter()
                    .filter_map(|pid| self.all.get(pid))
                    .filter(|process| now.saturating_sub(process.start / 100) < limit)
                    .max_by_key(|process| (process.start, process.pid))
                    .map(|process| self.command(process));
            }
        }
        if (!seen.is_empty() || !before.is_empty())
            && let Ok(data) = serde_json::to_vec(&seen)
        {
            let _ = self.system.create_dir_all(&self.options.state_dir, 0o755);
            let _ = self.system.write(&path, &data, 0o644);
        }
        // What the hooks said of agents that are gone.
        let dir = self.options.state_dir.join(SAID_DIR);
        for name in self.system.read_dir(&dir).unwrap_or_default() {
            let mut parts = name.splitn(3, '-');
            let alive = parts.next().zip(parts.next()).is_some_and(|(pid, start)| {
                pid.parse::<u32>()
                    .ok()
                    .and_then(|pid| self.all.get(&pid))
                    .is_some_and(|p| p.start.to_string() == start)
            });
            if !alive {
                let _ = self.system.remove_file(&dir.join(&name));
            }
        }
        let _ = self.system.remove_file(&self.options.state_dir.join("agents-quiet.json"));
    }

    /// An agent of DevRex's: devrexd follows it, so its word is what it does. What it started that
    /// runs on by itself keeps the VM awake as anything else does.
    fn as_devrex_says(&self, program: &mut Program, word: &Value, waiting_counts: bool) {
        let since = word["uptime"].as_u64().unwrap_or(0).min(self.uptime_secs());
        program.quiet_secs = Some(self.uptime_secs() - since);
        if word["state"] == "working" {
            program.quiet_secs = Some(0);
            program.state = Some(AgentState::Working);
            program.why = Some(format!("DevRex says it is working (since {})", self.since(since)));
            return;
        }
        program.state = Some(AgentState::Waiting);
        program.why = Some("DevRex says it waits for you".to_owned());
        program.started = self
            .agent_parts(program)
            .map_or_default(|parts| parts.started)
            .into_iter()
            .filter_map(|pid| self.all.get(&pid).map(|process| (pid, self.command(process))))
            .collect();
        program.keeps_awake = waiting_counts || !program.started.is_empty();
    }

    /// A process's command as people typed it, short: `cargo test`, not `bash -c cargo test`.
    fn command(&self, process: &Process) -> String {
        let arguments = self.arguments(process.pid);
        let words: Vec<&str> =
            if let Some(at) = arguments.iter().position(|a| a == "-c" || a == "-lc") {
                arguments[at + 1..].iter().map(String::as_str).collect()
            } else {
                let mut words: Vec<&str> = arguments.iter().map(String::as_str).collect();
                if let Some(first) = words.first_mut() {
                    *first = file_name(first);
                }
                words
            };
        let text = words.join(" ");
        let text = if text.trim().is_empty() { self.name(process) } else { text };
        let short: String = text.chars().take(60).collect();
        if short.len() < text.len() { format!("{short}…") } else { short }
    }

    /// The processes that used the most CPU since the last look, each with its share of one CPU:
    /// what the load is. Kept in `cpu-seen.json` between looks, by the VM's uptime.
    fn heaviest(&self) -> Vec<(String, u64)> {
        let path = self.options.state_dir.join("cpu-seen.json");
        let before: (f64, HashMap<String, u64>) = self
            .system
            .read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let key = |process: &Process| format!("{}-{}", process.pid, process.start);
        let now: HashMap<String, u64> =
            self.all.values().map(|process| (key(process), process.cpu_ticks)).collect();
        if let Ok(data) = serde_json::to_vec(&(self.uptime, &now)) {
            let _ = self.system.create_dir_all(&self.options.state_dir, 0o755);
            let _ = self.system.write(&path, &data, 0o644);
        }
        let span = self.uptime - before.0;
        let mut used: Vec<(String, u64)> = self
            .all
            .values()
            .filter_map(|process| {
                let ticks = if span > 0.0 && span < 3600.0 {
                    // Since the last look; a process that began since counts from its start.
                    let was = before.1.get(&key(process)).copied().unwrap_or(0);
                    process.cpu_ticks.saturating_sub(was)
                } else {
                    0
                };
                #[allow(
                    clippy::cast_precision_loss,
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss
                )]
                let percent = (ticks as f64 / span.max(1.0)).round() as u64;
                (percent >= 5).then(|| (self.name(process), percent))
            })
            .collect();
        used.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        used.truncate(3);
        used
    }
}

/// What an agent's hooks last said: at work or waiting, at which uptime, and whether that was
/// its session starting, with no turn yet.
#[derive(Clone, Copy)]
struct Said {
    state: AgentState,
    at: u64,
    fresh: bool,
}

/// An agent's program, taken apart: see [`Machine::agent_parts`].
struct AgentParts {
    agent: u32,
    daemons: Vec<u32>,
    piped: Vec<u32>,
    started: Vec<u32>,
}

fn look<'a>(system: &'a dyn System, options: &'a Options) -> io::Result<Machine<'a>> {
    let all = processes(system, &options.proc)?;
    let uptime = first_number(system, &options.proc.join("uptime")).unwrap_or(0.0).max(0.0);
    Ok(Machine { system, options, all, uptime })
}

fn kept_file(options: &Options) -> PathBuf {
    options.state_dir.join("awake-kept.json")
}

/// The programs the user keeps.
fn kept(system: &dyn System, options: &Options) -> BTreeSet<String> {
    let data = system.read(&kept_file(options)).unwrap_or_default();
    serde_json::from_slice(&data).unwrap_or_default()
}

/// Says that the user wants no alerts about a program (`keep`), or wants them again. Programs
/// that ended are forgotten.
///
/// # Errors
///
/// When the machine cannot be looked at, or the choice cannot be written.
pub fn keep(system: &dyn System, options: &Options, id: &str, keep: bool) -> io::Result<bool> {
    let programs = check(system, options)?.programs;
    // A closed terminal's container is kept by its name.
    let containers = labelled_containers(system);
    let mut ids = kept(system, options);
    ids.retain(|id| programs.iter().any(|program| program.id == *id) || containers.contains(id));
    let there = programs.iter().any(|program| program.id == id) || containers.contains(id);
    if keep && there {
        ids.insert(id.to_owned());
    } else {
        ids.remove(id);
    }
    system.create_dir_all(&options.state_dir, 0o755)?;
    system.write(&kept_file(options), &serde_json::to_vec(&ids)?, 0o644)?;
    Ok(there)
}

/// The names of the running containers a terminal started (with a `devbox.session` label).
fn labelled_containers(system: &dyn System) -> BTreeSet<String> {
    let filter = format!("label={}", devbox_core::sessions::LABEL);
    system
        .run(&devbox_core::system::Command::new(
            "docker",
            ["ps", "--filter", filter.as_str(), "--format", "{{.Names}}"],
        ))
        .ok()
        .filter(devbox_core::system::Output::success)
        .map_or_else(BTreeSet::new, |o| {
            o.text().lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
        })
}

/// What devrexd has to say of itself: the docs that are not on GitHub, say.
#[must_use]
pub fn devrex_problems(system: &dyn System, state_dir: &Path) -> Vec<String> {
    let said: Value = system
        .read(&state_dir.join(DEVREXD_FILE))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    serde_json::from_value(said["problems"].clone()).unwrap_or_default()
}

/// Looks at the machine.
///
/// # Errors
///
/// When it cannot be looked at: whoever asks must not take that for idle.
pub fn check(system: &dyn System, options: &Options) -> io::Result<Busy> {
    let rules = &options.idle;
    let machine = look(system, options)?;
    // `devbox status` typed in a terminal is not what keeps the VM awake.
    let myself = system
        .read_link(&options.proc.join("self"))
        .ok()
        .and_then(|link| link.to_str().and_then(|pid| pid.parse().ok()));
    let mut groups = machine.in_rex();
    groups.extend(machine.in_front());
    groups.retain(|group| !machine.ignored(group, myself));
    for process in machine.all.values() {
        if Machine::listed(&rules.always_busy, &process.comm)
            && !groups.iter().any(|group| group.members.contains(&process.pid))
        {
            let roots = vec![process.pid];
            let members = machine.tree(&roots);
            groups.push(Group {
                kind: "process",
                terminal: String::new(),
                rex: None,
                roots,
                members,
            });
        }
    }
    let mut programs: Vec<Program> =
        groups.iter().filter_map(|group| machine.program(group)).collect();
    let with_agents: BTreeSet<String> =
        programs.iter().filter(|p| p.agent).map(|p| p.terminal.clone()).collect();
    let keep = kept(system, options);
    for program in &mut programs {
        program.beside_agent = !program.agent
            && !program.terminal.is_empty()
            && with_agents.contains(&program.terminal);
        program.kept = keep.contains(&program.id);
    }
    for program in programs.iter_mut().filter(|program| program.kind == AGENT_DAEMON) {
        program.agent = false;
        program.keeps_awake = false;
        program.why = Some(format!(
            "{}'s daemon, left after it ended: it does not keep the devbox awake",
            agent_name(&program.name)
        ));
    }
    machine.listen(&mut programs);

    let mut reasons: Vec<Reason> = Vec::new();
    for program in programs.iter().filter(|program| program.keeps_awake) {
        let waiting =
            program.state == Some(AgentState::Waiting) && !rules.waiting_agents_keep_awake();
        if waiting {
            // The agent waits: what it started keeps the VM awake, each as itself.
            for (pid, name) in &program.started {
                reasons.push(Reason {
                    kind: "background",
                    tty: None,
                    pid: Some(*pid),
                    comm: format!("{name} (started by {})", program.name),
                });
            }
            continue;
        }
        reasons.push(Reason {
            kind: program.kind,
            tty: program.tty.clone().filter(|_| program.kind == "terminal"),
            pid: Some(program.pid),
            comm: program.name.clone(),
        });
    }
    let heaviest = machine.heaviest();
    if rules.load > 0
        && let Some(load) = first_number(system, &options.proc.join("loadavg"))
    {
        let cpus = cpus(system, &options.proc);
        #[allow(clippy::cast_precision_loss)]
        let percent = load * 100.0 / cpus as f64;
        #[allow(clippy::cast_precision_loss)]
        if percent > rules.load as f64 {
            // What makes the load, by name: rust-analyzer indexing, a container, a sync.
            let mut comm = format!("load {load:.2} on {cpus} CPUs");
            if !heaviest.is_empty() {
                let named: Vec<String> =
                    heaviest.iter().map(|(name, percent)| format!("{name} {percent}%")).collect();
                comm = format!("{comm}: {}", named.join(", "));
            }
            reasons.push(Reason { kind: "load", tty: None, pid: None, comm });
        }
    }

    let busy = !reasons.is_empty();
    let uptime = machine.uptime;
    let state = options.state_dir.join("busy-since-boot");
    let idle_secs = if busy {
        let _ = system.create_dir_all(&options.state_dir, 0o755);
        let _ = system.write(&state, format!("{uptime:.0}\n").as_bytes(), 0o644);
        0
    } else {
        // Seen busy at that uptime; a later uptime that is smaller means the VM booted since.
        let last = first_number(system, &state).filter(|&last| last <= uptime).unwrap_or(0.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let idle = (uptime - last).max(0.0) as u64;
        idle
    };
    Ok(Busy { busy, reasons, programs, idle_secs, kept: keep })
}

/// How readily the kernel ends what an agent or a person started, when the VM is out of memory:
/// before the agents and Rex, which a user service leaves at 100.
const END_FIRST: i32 = 500;

/// Tells the kernel to end the agents last when the VM runs out of memory: everything else that
/// was started from a terminal is put before them, and what that starts inherits it. (Only root
/// may put a process behind others, and then all an agent starts would be, too.)
pub fn shield_agents(system: &dyn System, options: &Options, found: &Busy) {
    let Ok(machine) = look(system, options) else { return };
    for (pid, _) in found.programs.iter().flat_map(|program| &program.members) {
        let Some(process) = machine.all.get(pid) else { continue };
        let path = options.proc.join(pid.to_string()).join("oom_score_adj");
        let now = first_number(system, &path);
        if now.is_some_and(|now| now < f64::from(END_FIRST)) && machine.agent(process).is_none() {
            let _ = system.append(&path, END_FIRST.to_string().as_bytes(), 0o644);
        }
    }
}

/// Ends a program: asks all its processes to end, and ends those that have not after five
/// seconds. Returns whether none is left.
///
/// # Errors
///
/// When the machine cannot be looked at.
pub fn stop(system: &dyn System, options: &Options, program: &Program) -> io::Result<bool> {
    use std::time::Duration;
    let signal = |name: &str, pids: &BTreeSet<u32>| {
        let mut arguments = vec![format!("-{name}")];
        arguments.extend(pids.iter().map(u32::to_string));
        // One that ended meanwhile makes it fail, which is no news.
        let _ = system.run(&devbox_core::system::Command::new("kill", arguments));
    };
    let mut known: BTreeSet<(u32, u64)> = program.members.iter().copied().collect();
    // Those still there, by when they started too: an id is used again. What they started since
    // belongs to them.
    let mut left = || -> io::Result<BTreeSet<u32>> {
        let machine = look(system, options)?;
        let alive: Vec<u32> = known
            .iter()
            .filter(|(pid, start)| machine.all.get(pid).is_some_and(|p| p.start == *start))
            .map(|(pid, _)| *pid)
            .collect();
        let tree = machine.tree(&alive);
        known.extend(tree.iter().filter_map(|pid| machine.all.get(pid).map(|p| (*pid, p.start))));
        Ok(tree)
    };
    for (name, tries) in [("TERM", 25), ("KILL", 10)] {
        let pids = left()?;
        if pids.is_empty() {
            return Ok(true);
        }
        signal(name, &pids);
        signal("CONT", &pids); // one that is stopped takes no signal until it goes on
        for _ in 0..tries {
            system.sleep(Duration::from_millis(200));
            if left()?.is_empty() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
