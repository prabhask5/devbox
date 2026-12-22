//! `devbox clean`: what an ended session made goes, its agent records after seven days, and what
//! sessions share is held under a size limit, oldest first (ARCHITECTURE.md § Sessions).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use super::{
    LABEL, RECORDS_KEPT_SECS, Record, State, Terminals, records, session_dir, state_dir,
    write_record,
};
use crate::config::DotfilesClean;
use crate::system::{Command, System};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
/// Programs that, while they run, keep the shared caches from being pruned: they may be reading
/// or writing them.
const BUILDERS: &[&str] = &[
    "cargo",
    "rustc",
    "cc1",
    "cc1plus",
    "ld",
    "lld",
    "mold",
    "go",
    "npm",
    "pnpm",
    "yarn",
    "npx",
    "pip",
    "pip3",
    "uv",
    "make",
    "cmake",
    "ninja",
    "gradle",
    "mvn",
    "docker-buildx",
    "buildkitd",
];
/// Entries of `~/.cache` that are never pruned: devbox's own, and the browsers `playwright-cli`
/// needs (a pruned browser is a broken `playwright-cli` until it is installed again).
const CACHE_KEPT: &[&str] = &["devbox", "ms-playwright"];

/// How `devbox clean` runs.
pub struct CleanOptions {
    /// The user's home.
    pub home: PathBuf,
    /// Where cgroups are: `/sys/fs/cgroup`.
    pub cgroup_root: PathBuf,
    /// The user's user id (Claude Code's temporary directory is `claude-<uid>`).
    pub uid: u32,
    /// The system's temporary directory: `/tmp`.
    pub tmp: PathBuf,
    /// The system's temporary directory that outlives a reboot: `/var/tmp`.
    pub var_tmp: PathBuf,
    /// Say what would go, and remove nothing.
    pub dry_run: bool,
    /// Run by the timer or a wake: does nothing when the user switched cleanup off.
    pub auto: bool,
    /// Space is tight: the limits are halved.
    pub tight: bool,
    /// The dotfiles' `[clean]`.
    pub settings: DotfilesClean,
}

/// One thing that went, or would go.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Removed {
    /// What kind of thing: `directory`, `container`, `network`, `volume`, `image`, `qa`,
    /// `agent temp`, `agent record`.
    pub what: String,
    /// Its path or name.
    pub name: String,
    /// Its size, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

/// What became of one terminal's session in this run.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SessionOutcome {
    /// The terminal's id.
    pub id: String,
    /// `open`, `lingering`, `over`, `unknown`, or `cleaned`.
    pub state: String,
    /// The checkout it started in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub checkout: String,
    /// Bytes its own directory holds now.
    pub holds: u64,
    /// What went (or, in a dry run, would go).
    pub removed: Vec<Removed>,
    /// What stays, and why.
    pub kept: Vec<String>,
}

/// One limit on what sessions share.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Cap {
    /// `docker`, `cargo`, `cache`, `pnpm`, `npm`, `journal`, `var-tmp`, `claude`.
    pub name: String,
    /// Where it is.
    pub path: String,
    /// Bytes it holds; `None` when that could not be measured.
    pub used: Option<u64>,
    /// Its limit in bytes (for `var-tmp`, in days).
    pub limit: u64,
    /// Bytes pruned in this run.
    pub pruned: u64,
    /// Why it was not pruned, when it was over its limit and was not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    /// What went, by name, when the limit is over things the user knows by name (a
    /// repository's build output).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Removed>,
}

/// What one `devbox clean` did, kept in `~/.local/state/devbox/clean.json` for `status`, `busy`
/// and the next run.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CleanReport {
    /// When it ran, in Unix seconds.
    pub at: u64,
    /// Whether it removed nothing on purpose.
    pub dry_run: bool,
    /// Whether the user switched cleanup off (and the timer did nothing).
    pub off: bool,
    /// Every terminal with a record.
    pub sessions: Vec<SessionOutcome>,
    /// Agent records past their seven days.
    pub records: Vec<Removed>,
    /// The limits.
    pub caps: Vec<Cap>,
    /// What grew outside cleanup and the limits.
    pub drift: super::Drift,
    /// Bytes freed in this run.
    pub freed: u64,
    /// What failed. A skipped item is not here.
    pub problems: Vec<String>,
    /// npm's staging directories, left by a global install that stopped partway, removed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub npm_leftovers: Vec<Removed>,
}

impl CleanReport {
    /// Whether there is anything for a person to see: plain `status` stays as it was without.
    #[must_use]
    pub fn worth_saying(&self) -> bool {
        self.freed > 0
            || !self.npm_leftovers.is_empty()
            || !self.problems.is_empty()
            || !self.drift.items.is_empty()
            || self.sessions.iter().any(|s| s.state != "cleaned" && s.holds > 0)
            || self.caps.iter().any(|c| c.used.is_some_and(|u| c.name != "var-tmp" && u > c.limit))
    }

    /// The report for people.
    #[must_use]
    pub fn human(&self) -> String {
        use std::fmt::Write;
        let gib = crate::pool::gib;
        let mut out = String::new();
        if self.off {
            out.push_str("cleanup is switched off (devbox up --cleanup on)\n");
        }
        let verb = if self.dry_run { "would remove" } else { "removed" };
        for session in &self.sessions {
            let short = &session.id[..8.min(session.id.len())];
            let place = if session.checkout.is_empty() {
                String::new()
            } else {
                format!(" in {}", session.checkout)
            };
            match session.state.as_str() {
                "open" => {
                    let _ = writeln!(
                        out,
                        "terminal {short}{place}: open, takes {}",
                        gib(session.holds)
                    );
                }
                "lingering" => {
                    let _ = writeln!(
                        out,
                        "terminal {short}{place}: closed, with something it started still running; takes {}",
                        gib(session.holds)
                    );
                }
                "unknown" => {
                    let _ = writeln!(
                        out,
                        "terminal {short}{place}: Rex cannot be asked whether it is open; nothing removed"
                    );
                }
                _ => {}
            }
            for removed in &session.removed {
                let size = removed.bytes.map(|b| format!(" ({})", gib(b))).unwrap_or_default();
                let _ = writeln!(
                    out,
                    "terminal {short}: {verb} {} {}{size}",
                    removed.what, removed.name
                );
            }
            for kept in &session.kept {
                let _ = writeln!(out, "terminal {short}: kept {kept}");
            }
        }
        for removed in self.records.iter().chain(&self.npm_leftovers) {
            let _ = writeln!(out, "{verb} {} {}", removed.what, removed.name);
        }
        for cap in &self.caps {
            let limit =
                if cap.name == "var-tmp" { format!("{} days", cap.limit) } else { gib(cap.limit) };
            let used = cap.used.map_or_else(|| "unknown".to_owned(), gib);
            let mut line = format!("limit {:<8} {used} of {limit}  {}", cap.name, cap.path);
            if cap.pruned > 0 {
                let _ = write!(
                    line,
                    ", {} {}",
                    if self.dry_run { "would prune" } else { "pruned" },
                    gib(cap.pruned)
                );
            }
            if let Some(why) = &cap.skipped {
                let _ = write!(line, ", not pruned: {why}");
            }
            let _ = writeln!(out, "{line}");
            for item in &cap.items {
                let size = item.bytes.map(|b| format!(" ({})", gib(b))).unwrap_or_default();
                let _ = writeln!(
                    out,
                    "  {} {}{size}: the next build makes it again",
                    if self.dry_run { "would remove" } else { "removed" },
                    item.name
                );
            }
        }
        out.push_str(&self.drift.human());
        for problem in &self.problems {
            let _ = writeln!(out, "problem: {problem}");
        }
        if self.freed > 0 {
            let _ = writeln!(
                out,
                "{} {}",
                if self.dry_run { "would free" } else { "freed" },
                gib(self.freed)
            );
        }
        out
    }
}

pub(super) fn run_text(
    system: &dyn System,
    program: &str,
    args: &[&str],
    seconds: u64,
) -> Option<String> {
    system
        .run(&Command::new(program, args.iter().copied()).timeout(Duration::from_secs(seconds)))
        .ok()
        .filter(crate::system::Output::success)
        .map(|o| o.text())
}

/// Bytes a path takes on disk, without crossing into another file system; 0 when it is not there.
pub(super) fn du(system: &dyn System, path: &Path) -> u64 {
    if !system.exists(path) {
        return 0;
    }
    let path = path.to_string_lossy().into_owned();
    // A directory with something the user may not read still gives a total: du says so and fails.
    system
        .run(&Command::new("du", ["-sxB1", "--", path.as_str()]).timeout(Duration::from_secs(300)))
        .ok()
        .and_then(|o| o.text().split_whitespace().next().and_then(|n| n.parse().ok()))
        .unwrap_or(0)
}

/// The entries `depth` levels below `root`, with their size and the newest time of anything in
/// them (one `du` for all of them), and the size of `root`.
pub(super) fn entries(
    system: &dyn System,
    root: &Path,
    depth: usize,
) -> (u64, Vec<(PathBuf, u64, u64)>) {
    if !system.exists(root) {
        return (0, Vec::new());
    }
    let root_text = root.to_string_lossy().into_owned();
    let depth_text = depth.to_string();
    let Ok(out) = system.run(
        &Command::new(
            "du",
            [
                "-axB1",
                "--time",
                "--time-style=+%s",
                "-d",
                depth_text.as_str(),
                "--",
                root_text.as_str(),
            ],
        )
        .timeout(Duration::from_secs(300)),
    ) else {
        return (0, Vec::new());
    };
    let mut total = 0;
    let mut found = Vec::new();
    for line in out.text().lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(size), Some(time), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(size), Ok(time)) = (size.parse::<u64>(), time.parse::<u64>()) else { continue };
        let path = PathBuf::from(path);
        let below = path.strip_prefix(root).map_or(usize::MAX, |rest| rest.components().count());
        if below == 0 {
            total = size;
        } else if below == depth {
            found.push((path, size, time));
        }
    }
    (total, found)
}

/// npm's staging directories in the agents' prefix: `.<name>-XXXXXXXX`, at the top of
/// `lib/node_modules` or in a scope (`@openai/.codex-TQiprg2w`). npm makes one for each package
/// it installs and renames it into place; one that is left is from an install that stopped
/// partway, and is never a package.
#[must_use]
pub fn npm_leftovers(system: &dyn System, modules: &Path) -> Vec<PathBuf> {
    let leftover = |name: &str| {
        name.strip_prefix('.').and_then(|rest| rest.rsplit_once('-')).is_some_and(|(name, tag)| {
            !name.is_empty() && tag.len() == 8 && tag.bytes().all(|b| b.is_ascii_alphanumeric())
        })
    };
    let mut found = Vec::new();
    for name in system.read_dir(modules).unwrap_or_default() {
        if leftover(&name) {
            found.push(modules.join(&name));
        } else if name.starts_with('@') {
            let scope = modules.join(&name);
            found.extend(
                system
                    .read_dir(&scope)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|n| leftover(n))
                    .map(|n| scope.join(n)),
            );
        }
    }
    found
}

/// Removes npm's leftovers in `~/.local/lib/node_modules`, unless an installer runs now (it may
/// be making one) or this is a dry run, which lists them.
fn remove_npm_leftovers(system: &dyn System, options: &CleanOptions) -> Vec<Removed> {
    let found = npm_leftovers(system, &options.home.join(".local/lib/node_modules"));
    if found.is_empty() || builder_running(system).is_some() {
        return Vec::new();
    }
    found
        .into_iter()
        .filter(|path| options.dry_run || remove(system, path))
        .map(|path| Removed {
            what: "npm leftover".to_owned(),
            name: path.display().to_string(),
            bytes: None,
        })
        .collect()
}

pub(super) fn remove(system: &dyn System, path: &Path) -> bool {
    let path = path.to_string_lossy().into_owned();
    system
        .run(
            &Command::new("rm", ["-rf", "--one-file-system", "--", path.as_str()])
                .timeout(Duration::from_secs(600)),
        )
        .is_ok_and(|o| o.success())
}

fn now_secs(system: &dyn System) -> u64 {
    system.now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The path of the last report.
fn report_path(home: &Path) -> PathBuf {
    home.join(".local/state/devbox/clean.json")
}

/// Where what the cleanup could not do is kept, by the kind of run (`sync`, `clean`,
/// `maintain`), for [`problems`].
#[must_use]
pub fn cleanup_failed_path(home: &Path) -> PathBuf {
    home.join(".local/state/devbox/cleanup-failed.json")
}

/// The last report, as JSON; `None` before the first run.
#[must_use]
pub fn last_report(system: &dyn System, home: &Path) -> Option<Value> {
    serde_json::from_slice(&system.read(&report_path(home)).ok()?).ok()
}

/// The health problems the last report gives (`devbox busy --json` hands them to the gateway):
/// a cleanup that failed, and drift past its threshold. Their beginnings are an interface.
#[must_use]
pub fn problems(system: &dyn System, home: &Path) -> Vec<String> {
    let mut found = Vec::new();
    // What the cleanup that asks nothing could not do (a branch GitHub deleted, drift, the
    // archive): the first of each kind of run, until a run of that kind works.
    if let Some(failed) = system
        .read(&cleanup_failed_path(home))
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .and_then(|failed| failed.as_object().and_then(|runs| runs.values().next().cloned()))
        .and_then(|first| first.as_str().map(str::to_owned))
    {
        found.push(format!("cleanup failed: {failed}"));
    }
    let Some(report) = last_report(system, home) else { return found };
    if let Some(first) =
        report["problems"].as_array().and_then(|p| p.first()).and_then(Value::as_str)
    {
        found.push(format!("session cleanup failed: {first}"));
    }
    let grown = report["drift"]["grown"].as_u64().unwrap_or(0);
    let threshold = report["drift"]["threshold"].as_u64().unwrap_or(u64::MAX);
    if grown > threshold {
        found.push(format!(
            "disk use grew outside cleanup and its limits: {} in {} places (devbox status in the devbox lists them)",
            crate::pool::gib(grown),
            report["drift"]["items"].as_array().map_or(0, Vec::len)
        ));
    }
    found
}

/// From how full the VM's own disk is a health problem, in percent; from `DISK_PUSH` the gateway
/// pushes it too.
pub(crate) const DISK_PROBLEM: u64 = 85;

/// The VM's own disk (`/`): its size and free bytes, as `devbox busy --json` gives them to the
/// gateway (`disk`), which shows them in the host's `status`.
#[must_use]
pub fn disk(system: &dyn System) -> Option<(u64, u64)> {
    crate::agents::disk_of(system, Path::new("/"))
}

/// How full a disk is, in whole percent, rounded up so that 99.5% is never "99%".
#[must_use]
pub fn percent_used(total: u64, free: u64) -> u64 {
    if total == 0 {
        return 100;
    }
    (total.saturating_sub(free) * 100).div_ceil(total)
}

/// The health problem of a VM whose disk is past `DISK_PROBLEM`: at 100% agents, git and builds
/// fail and the disk can turn read-only. Its beginning, "VM's disk is ", is an interface.
#[must_use]
pub fn disk_problem(total: u64, free: u64) -> Option<String> {
    let percent = percent_used(total, free);
    (percent >= DISK_PROBLEM).then(|| {
        format!(
            "VM's disk is {percent}% full: {} free of {}; `devbox clean` in the devbox shows what takes it",
            crate::pool::gib(free),
            crate::pool::gib(total)
        )
    })
}

/// [`disk_problem`], with why a limit that is over was not held, when the last cleanup left one
/// so (a build runs in the repository whose output would go): the same string, with an ending.
#[must_use]
pub fn disk_problem_with(
    system: &dyn System,
    home: &Path,
    total: u64,
    free: u64,
) -> Option<String> {
    let mut problem = disk_problem(total, free)?;
    let report = last_report(system, home).unwrap_or_default();
    for cap in report["caps"].as_array().into_iter().flatten() {
        let (Some(used), Some(limit), Some(why)) =
            (cap["used"].as_u64(), cap["limit"].as_u64(), cap["skipped"].as_str())
        else {
            continue;
        };
        if used > limit {
            let _ = write!(
                problem,
                "; {} over its limit ({} of {}), not pruned: {why}",
                cap["name"].as_str().unwrap_or_default(),
                crate::pool::gib(used),
                crate::pool::gib(limit)
            );
        }
    }
    Some(problem)
}

/// The VM's own disk in one line, the same in the VM's `status` and the host's: used of its size,
/// and what is free; from `DISK_PROBLEM` a problem, with what to do.
#[must_use]
pub fn disk_line(total: u64, free: u64) -> String {
    let gib = crate::pool::gib;
    let percent = percent_used(total, free);
    let mut line = format!(
        "{} used of {} ({percent}%), {} free",
        gib(total.saturating_sub(free)),
        gib(total),
        gib(free)
    );
    if percent >= DISK_PROBLEM {
        line.push_str(" ✗ nearly full: `devbox clean` in the devbox frees build output and caches");
    }
    line
}

/// Whether the user switched the automatic cleanup off (`devbox up --cleanup off`).
#[must_use]
pub fn switched_off(system: &dyn System, home: &Path) -> bool {
    system
        .read(&home.join(".config/devbox/cleanup"))
        .is_ok_and(|d| String::from_utf8_lossy(&d).trim() == "off")
}

/// Runs the cleanup once.
pub fn clean(system: &dyn System, options: &CleanOptions) -> CleanReport {
    let mut report =
        CleanReport { at: now_secs(system), dry_run: options.dry_run, ..CleanReport::default() };
    if options.auto && switched_off(system, &options.home) {
        report.off = true;
        return report;
    }
    let all = records(system, &options.home);
    let mut terminals = Terminals::new(system, &options.cgroup_root);
    let mut open_ids = Vec::new();
    for record in &all {
        if record.cleaned_at.is_some() {
            continue;
        }
        let mut state = terminals.state(record);
        // A container the terminal started runs in Docker's cgroup, not the terminal's: while
        // one runs, the terminal is not over, and its containers stop with its leftovers (after
        // `[idle] leftovers`), never with an empty cgroup: going by the cgroup alone, a closed
        // terminal's `docker run -d` would be removed at the timer's next run.
        if state == State::Over && !running_containers(system, &record.id).is_empty() {
            state = State::Lingering;
        }
        if state != State::Over {
            open_ids.push(record.id.clone());
        }
        if state == State::Lingering && record.closed_at.is_none() && !options.dry_run {
            // When its leftovers' time starts: the first look that found the terminal closed.
            let mut closed = record.clone();
            closed.closed_at = Some(report.at);
            let _ = write_record(system, &options.home, &closed);
        }
        let outcome = match state {
            State::Over => clean_session(system, options, record, &mut report),
            other => SessionOutcome {
                id: record.id.clone(),
                state: serde_json::to_value(other)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                checkout: record.checkout.clone(),
                holds: du(system, &session_dir(&options.home, &record.id)),
                removed: Vec::new(),
                kept: Vec::new(),
            },
        };
        report.sessions.push(outcome);
    }
    expire_records(system, options, &all, &mut report);
    report.caps = caps(system, options, &open_ids, &mut report.problems);
    report.freed += report.caps.iter().map(|c| c.pruned).sum::<u64>();
    report.npm_leftovers = remove_npm_leftovers(system, options);
    report.drift = super::drift::measure(system, options, &report);
    if !options.dry_run {
        let text = serde_json::to_string(&report).unwrap_or_default() + "\n";
        let _ = system.create_dir_all(&options.home.join(".local/state/devbox"), 0o755);
        let _ = system.write(&report_path(&options.home), text.as_bytes(), 0o600);
        log(system, &options.home, &report);
    }
    report
}

/// One line per run that did something, in `clean.log`; lines older than seven days go.
fn log(system: &dyn System, home: &Path, report: &CleanReport) {
    let path = home.join(".local/state/devbox/clean.log");
    let cleaned = report.sessions.iter().filter(|s| s.state == "cleaned").count();
    if report.freed == 0 && cleaned == 0 && report.problems.is_empty() && report.records.is_empty()
    {
        return;
    }
    // What each cleaned terminal's cleanup removed, by name, so that a container or a directory
    // that went can be traced to the run that removed it.
    let removed: Vec<Value> = report
        .sessions
        .iter()
        .filter(|s| s.state == "cleaned" && !s.removed.is_empty())
        .map(|s| {
            json!({"terminal": s.id, "removed": s.removed.iter().map(|r| format!("{} {}", r.what, r.name)).collect::<Vec<_>>()})
        })
        .collect();
    let line = json!({"at": report.at, "sessions": cleaned, "records": report.records.len(), "freed": report.freed, "problems": report.problems, "cleaned": removed}).to_string();
    let old =
        system.read(&path).map(|d| String::from_utf8_lossy(&d).into_owned()).unwrap_or_default();
    let mut kept = String::new();
    for l in old.lines().filter(|l| {
        serde_json::from_str::<Value>(l)
            .ok()
            .and_then(|v| v["at"].as_u64())
            .is_some_and(|at| at + RECORDS_KEPT_SECS > report.at)
    }) {
        kept.push_str(l);
        kept.push('\n');
    }
    kept.push_str(&line);
    kept.push('\n');
    let _ = system.write(&path, kept.as_bytes(), 0o600);
}

/// Removes what one session that is over made.
fn clean_session(
    system: &dyn System,
    options: &CleanOptions,
    record: &Record,
    report: &mut CleanReport,
) -> SessionOutcome {
    let mut outcome = SessionOutcome {
        id: record.id.clone(),
        state: "cleaned".to_owned(),
        checkout: record.checkout.clone(),
        holds: 0,
        removed: Vec::new(),
        kept: Vec::new(),
    };
    let mut failed = Vec::new();
    docker(system, options, &record.id, &mut outcome, &mut failed);
    // The terminal's Docker socket: devbox's proxy stops listening on it once the file is gone.
    if let Some(runtime) = system.env("XDG_RUNTIME_DIR").filter(|r| !r.is_empty()) {
        let socket = Path::new(&runtime).join(format!("devbox/docker/{}.sock", record.id));
        if !options.dry_run && system.exists(&socket) {
            let _ = system.remove_file(&socket);
        }
    }
    // What `qa` left of this terminal: its keeper is gone with the terminal.
    let qa_state = options.home.join(".local/state/qa");
    for name in system.read_dir(&qa_state).unwrap_or_default() {
        let about = system
            .read(&qa_state.join(&name).join("about.json"))
            .ok()
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok());
        if about.is_some_and(|a| a["terminal"] == json!(record.id)) {
            let dir = qa_state.join(&name);
            if options.dry_run || remove(system, &dir) {
                outcome.removed.push(Removed {
                    what: "qa".into(),
                    name: dir.display().to_string(),
                    bytes: None,
                });
            }
        }
    }
    // Claude Code's temporary files of the session's agents, where they are not in its directory.
    let claude_tmp = options.tmp.join(format!("claude-{}", options.uid));
    for project in system.read_dir(&claude_tmp).unwrap_or_default() {
        for agent in &record.agents {
            let dir = claude_tmp.join(&project).join(&agent.id);
            if crate::system::is_dir(system, &dir) {
                let bytes = du(system, &dir);
                if options.dry_run || remove(system, &dir) {
                    outcome.removed.push(Removed {
                        what: "agent temp".into(),
                        name: dir.display().to_string(),
                        bytes: Some(bytes),
                    });
                    report.freed += bytes;
                } else {
                    failed.push(format!("{} could not be removed", dir.display()));
                }
            }
        }
    }
    let dir = session_dir(&options.home, &record.id);
    if system.exists(&dir) {
        let bytes = du(system, &dir);
        let gone = options.dry_run || remove(system, &dir) || {
            // Files a container wrote as root into the session's own directory: root removes
            // them, through the one program the user may run as root for it, which checks that
            // the id is one and builds the path itself.
            let _ = system.run(
                &Command::new(
                    "sudo",
                    ["-n", "/usr/local/sbin/devbox-root", "session-remove", record.id.as_str()],
                )
                .timeout(Duration::from_secs(600)),
            );
            !system.exists(&dir)
        };
        if gone {
            outcome.removed.push(Removed {
                what: "directory".into(),
                name: dir.display().to_string(),
                bytes: Some(bytes),
            });
            report.freed += bytes;
        } else {
            failed.push(format!("{} could not be removed", dir.display()));
        }
    }
    let freed: u64 = outcome.removed.iter().filter_map(|r| r.bytes).sum();
    if !failed.is_empty() {
        "over".clone_into(&mut outcome.state);
        report.problems.extend(failed.iter().map(|f| format!("terminal {}: {f}", &record.id[..8])));
    }
    if !options.dry_run && failed.is_empty() {
        let mut done = record.clone();
        let now = now_secs(system);
        done.over_at = Some(done.over_at.unwrap_or(now));
        done.cleaned_at = Some(now);
        done.freed = freed;
        if write_record(system, &options.home, &done).is_err() {
            report
                .problems
                .push(format!("terminal {}: its record could not be written", &record.id[..8]));
        }
    } else if options.dry_run {
        "over".clone_into(&mut outcome.state);
    }
    outcome
}

/// Everything Docker has with the session's label: containers with their anonymous volumes,
/// networks, named volumes (their names and sizes are written down first), and the images built
/// through the session's socket. An image another container uses stays.
fn docker(
    system: &dyn System,
    options: &CleanOptions,
    id: &str,
    outcome: &mut SessionOutcome,
    failed: &mut Vec<String>,
) {
    let filter = format!("label={LABEL}={id}");
    let list = |args: &[&str]| -> Option<Vec<String>> {
        let mut all = args.to_vec();
        all.extend(["--filter", filter.as_str()]);
        run_text(system, "docker", &all, 30).map(|t| {
            t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
        })
    };
    // No Docker, or one that does not answer: nothing of it is the session's to remove now, and
    // the next run tries again only if Docker answers then.
    let Some(containers) = list(&["ps", "-aq"]) else { return };
    let mut step = |what: &str,
                    names: Vec<String>,
                    remove_args: &[&str],
                    sizes: &dyn Fn(&str) -> Option<u64>| {
        for name in names {
            let bytes = sizes(&name);
            let ok = options.dry_run || {
                let mut args = remove_args.to_vec();
                args.push(name.as_str());
                run_text(system, "docker", &args, 120).is_some()
            };
            if ok {
                outcome.removed.push(Removed { what: what.to_owned(), name, bytes });
            } else if what == "image" {
                outcome.kept.push(format!("image {name}: something else uses it"));
            } else {
                failed.push(format!("docker {what} {name} could not be removed"));
            }
        }
    };
    step("container", containers, &["rm", "-f", "-v"], &|_| None);
    step(
        "network",
        list(&["network", "ls", "-q"]).unwrap_or_default(),
        &["network", "rm"],
        &|_| None,
    );
    let volumes = list(&["volume", "ls", "-q"]).unwrap_or_default();
    let sizes = if volumes.is_empty() { Value::Null } else { volume_sizes(system) };
    step("volume", volumes, &["volume", "rm"], &|name| {
        sizes
            .as_array()?
            .iter()
            .find(|v| v["Name"] == json!(name))
            .and_then(|v| v["Size"].as_str())
            .and_then(docker_bytes)
    });
    step("image", list(&["image", "ls", "-q"]).unwrap_or_default(), &["image", "rm"], &|_| None);
}

/// The containers terminal `id` started that run now (with its `devbox.session` label), by name;
/// empty when there are none or Docker does not answer.
#[must_use]
pub fn running_containers(system: &dyn System, id: &str) -> Vec<String> {
    let filter = format!("label={LABEL}={id}");
    run_text(system, "docker", &["ps", "--filter", filter.as_str(), "--format", "{{.Names}}"], 30)
        .map_or_else(Vec::new, |t| {
            t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
        })
}

/// Docker's volumes with their sizes, from `docker system df -v`.
fn volume_sizes(system: &dyn System) -> Value {
    run_text(system, "docker", &["system", "df", "-v", "--format", "json"], 120)
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map_or(Value::Null, |v| v["Volumes"].clone())
}

/// A size as Docker prints one: `1.5GB`, `120MB`, `0B` (powers of 1000).
#[must_use]
pub(crate) fn docker_bytes(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let number: f64 = text[..split].parse().ok()?;
    let unit = match &text[split..] {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((number * unit) as u64)
}

/// The agent records of sessions cleaned seven days ago: transcripts and what an agent keeps per
/// session, so that a session can be resumed for that long. An id another record still names (a
/// session resumed in another terminal) waits for that one.
fn expire_records(
    system: &dyn System,
    options: &CleanOptions,
    all: &[Record],
    report: &mut CleanReport,
) {
    let now = report.at;
    for record in all {
        let Some(cleaned) = record.cleaned_at else { continue };
        if cleaned + RECORDS_KEPT_SECS > now {
            continue;
        }
        for agent in &record.agents {
            let elsewhere = all.iter().any(|other| {
                other.id != record.id
                    && other.agents.iter().any(|a| a.id == agent.id)
                    && other.cleaned_at.is_none_or(|c| c + RECORDS_KEPT_SECS > now)
            });
            if elsewhere {
                continue;
            }
            for path in agent_files(system, &options.home, &agent.agent, &agent.id) {
                let bytes = du(system, &path);
                if options.dry_run || remove(system, &path) {
                    report.freed += bytes;
                    report.records.push(Removed {
                        what: "agent record".into(),
                        name: path.display().to_string(),
                        bytes: Some(bytes),
                    });
                }
            }
        }
        if !options.dry_run {
            let _ =
                system.remove_file(&state_dir(&options.home).join(format!("{}.json", record.id)));
        }
    }
}

/// What an agent keeps for one of its sessions (measured for Claude Code 2.1, from Codex's
/// source for Codex): never its memory, settings, hooks or skills.
#[must_use]
pub(crate) fn agent_files(system: &dyn System, home: &Path, agent: &str, id: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    match agent {
        "claude" => {
            let claude = home.join(".claude");
            for project in system.read_dir(&claude.join("projects")).unwrap_or_default() {
                for name in [format!("{id}.jsonl"), id.to_owned()] {
                    let path = claude.join("projects").join(&project).join(name);
                    if system.exists(&path) {
                        found.push(path);
                    }
                }
            }
            for path in [
                claude.join("file-history").join(id),
                claude.join("session-env").join(id),
                claude.join("debug").join(format!("{id}.txt")),
            ] {
                if system.exists(&path) {
                    found.push(path);
                }
            }
            for name in system.read_dir(&claude.join("todos")).unwrap_or_default() {
                if name.starts_with(id) {
                    found.push(claude.join("todos").join(name));
                }
            }
        }
        "codex" => {
            let sessions = home.join(".codex/sessions");
            for year in system.read_dir(&sessions).unwrap_or_default() {
                for month in system.read_dir(&sessions.join(&year)).unwrap_or_default() {
                    for day in
                        system.read_dir(&sessions.join(&year).join(&month)).unwrap_or_default()
                    {
                        let dir = sessions.join(&year).join(&month).join(&day);
                        for name in system.read_dir(&dir).unwrap_or_default() {
                            if name.starts_with("rollout-")
                                && name.ends_with(&format!("-{id}.jsonl"))
                            {
                                found.push(dir.join(name));
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
    found
}

/// Whether a build or an installer runs now: the shared caches are not pruned under it.
fn builder_running(system: &dyn System) -> Option<String> {
    let proc =
        system.env("DEVBOX_PROC").filter(|p| !p.is_empty()).unwrap_or_else(|| "/proc".to_owned());
    let proc = Path::new(&proc);
    for pid in system.read_dir(proc).unwrap_or_default() {
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = system.read(&proc.join(&pid).join("comm")) {
            let comm = String::from_utf8_lossy(&comm).trim().to_owned();
            if BUILDERS.contains(&comm.as_str()) {
                return Some(comm);
            }
        }
    }
    None
}

/// The default limit for a cache: a share of the VM's disk, within bounds.
fn share(disk: u64, percent: u64, low: u64, high: u64) -> u64 {
    (disk / 100 * percent).clamp(low, high)
}

/// Every limit, measured, and pruned when over it.
fn caps(
    system: &dyn System,
    options: &CleanOptions,
    open: &[String],
    problems: &mut Vec<String>,
) -> Vec<Cap> {
    let s = &options.settings;
    let (disk, free) =
        crate::agents::disk_of(system, &options.home).unwrap_or((64 * GIB, 64 * GIB));
    // Space is tight when it is said so (the gateway, for the pool) or the VM's own disk has less
    // than a tenth free: every limit is halved.
    let tight = options.tight || free < disk / 10;
    let gib = |given: Option<i64>, default: u64| {
        let limit = given.and_then(|g| u64::try_from(g).ok()).map_or(default, |g| g * GIB);
        if tight { limit / 2 } else { limit }
    };
    let busy = builder_running(system);
    let home = &options.home;
    let mut caps = Vec::new();
    caps.push(docker_cap(
        system,
        options,
        gib(s.docker_gib, share(disk, 15, 2 * GIB, 50 * GIB)),
        busy.as_deref(),
        open,
    ));
    // Cargo's downloads: the newest stay; what goes is downloaded again when a build needs it.
    let cargo_limit = gib(s.cargo_gib, share(disk, 5, GIB, 10 * GIB));
    let cargo = home.join(".cargo");
    let roots = [
        (cargo.join("registry/src"), 2),
        (cargo.join("registry/cache"), 2),
        (cargo.join("git/checkouts"), 1),
        (cargo.join("git/db"), 1),
    ];
    caps.push(dir_cap(
        system,
        options,
        "cargo",
        &cargo,
        &roots,
        &[],
        cargo_limit,
        busy.as_deref(),
        problems,
    ));
    let cache_limit = gib(s.cache_gib, share(disk, 5, GIB, 10 * GIB));
    let cache = home.join(".cache");
    caps.push(dir_cap(
        system,
        options,
        "cache",
        &cache,
        &[(cache.clone(), 1)],
        CACHE_KEPT,
        cache_limit,
        busy.as_deref(),
        problems,
    ));
    if let Some(store) =
        run_text(system, "pnpm", &["store", "path"], 20).map(|t| PathBuf::from(t.trim()))
    {
        caps.push(tool_cap(
            system,
            options,
            "pnpm",
            &store,
            gib(s.pnpm_gib, share(disk, 5, GIB, 10 * GIB)),
            ("pnpm", &["store", "prune"]),
            busy.as_deref(),
        ));
    }
    let npm = home.join(".npm/_cacache");
    if system.exists(&npm) {
        caps.push(tool_cap(
            system,
            options,
            "npm",
            &npm,
            gib(s.npm_gib, share(disk, 2, GIB / 2, 4 * GIB)),
            ("npm", &["cache", "clean", "--force"]),
            busy.as_deref(),
        ));
    }
    caps.push(builds_cap(
        system,
        options,
        gib(s.builds_gib, share(disk, 25, 4 * GIB, 40 * GIB)),
        problems,
    ));
    caps.extend(agent_versions_cap(system, options));
    caps.extend(held_by_systemd(system, options, disk));
    caps
}

/// Claude Code's own install keeps every version it ever updated to
/// (`~/.local/share/claude/versions/<version>`, some 200 MB each). The one that runs
/// (`~/.local/bin/claude` links to it) and the newest of the others stay, to go back to; the rest
/// go. Its limit is what those two take. `None` when there is no such install.
fn agent_versions_cap(system: &dyn System, options: &CleanOptions) -> Option<Cap> {
    let dir = options.home.join(".local/share/claude/versions");
    let mut versions = system.read_dir(&dir).ok()?;
    if versions.is_empty() {
        return None;
    }
    let number = |name: &String| -> Vec<u64> {
        name.split('.').map(|part| part.parse().unwrap_or(0)).collect()
    };
    versions.sort_by_key(number);
    let running = system
        .read_link(&options.home.join(".local/bin/claude"))
        .ok()
        .and_then(|target| target.file_name().map(|name| name.to_string_lossy().into_owned()))
        .filter(|name| versions.contains(name))
        .or_else(|| versions.last().cloned())?;
    let before = versions.iter().rev().find(|name| **name != running).cloned();
    let stays = |name: &String| *name == running || Some(name) == before.as_ref();
    let size = |name: &String| du(system, &dir.join(name));
    let limit: u64 = versions.iter().filter(|name| stays(name)).map(size).sum();
    let used: u64 = versions.iter().map(size).sum();
    let mut cap = Cap {
        name: "claude".into(),
        path: dir.display().to_string(),
        used: Some(used),
        limit,
        pruned: 0,
        skipped: None,
        items: Vec::new(),
    };
    for name in versions.iter().filter(|name| !stays(name)) {
        let path = dir.join(name);
        let bytes = du(system, &path);
        if options.dry_run || remove(system, &path) {
            cap.pruned += bytes;
        }
    }
    Some(cap)
}

/// What a build leaves at the top of a repository, and the next build makes again. Rust's
/// `target` alone can fill a 58 GB disk.
pub(crate) const BUILD_OUTPUT: &[&str] = &["target", "node_modules", ".next", "dist"];

/// The build output of every repository in `~/code`: its path, its size and the newest time of
/// anything in it. One that git tracks is source, not output, and is not listed.
#[must_use]
pub fn build_outputs(system: &dyn System, code: &Path) -> Vec<(PathBuf, u64, u64)> {
    let mut found = Vec::new();
    let mut repos = system.read_dir(code).unwrap_or_default();
    repos.sort();
    for repo in repos {
        let repo = code.join(repo);
        for name in BUILD_OUTPUT {
            let path = repo.join(name);
            if !crate::system::is_dir(system, &path) {
                continue;
            }
            let tracked = run_text(
                system,
                "git",
                &["-C", &repo.to_string_lossy(), "ls-files", "--", name],
                20,
            )
            .is_some_and(|out| !out.trim().is_empty());
            if tracked {
                continue;
            }
            if let Some((bytes, newest)) = du_time(system, &path) {
                found.push((path, bytes, newest));
            }
        }
    }
    found
}

/// A path's size and the newest time of anything in it, from one `du`.
fn du_time(system: &dyn System, path: &Path) -> Option<(u64, u64)> {
    let text = path.to_string_lossy().into_owned();
    let out = system
        .run(
            &Command::new("du", ["-sxB1", "--time", "--time-style=+%s", "--", text.as_str()])
                .timeout(Duration::from_secs(300)),
        )
        .ok()?;
    let line = out.text();
    let mut parts = line.lines().next()?.split('\t');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// More programs that write build output, beside [`BUILDERS`]: compilers and linkers as their
/// drivers start them, Go's own tools, and what builds or serves a Node project.
const BUILD_TOOLS: &[&str] = &[
    "cc",
    "gcc",
    "g++",
    "clang",
    "clang++",
    "collect2",
    "ld.lld",
    "ld.bfd",
    "ld.gold",
    "rust-lld",
    "rustdoc",
    "compile",
    "link",
    "asm",
    "cgo",
    "bun",
    "bunx",
    "tsc",
    "vite",
    "next",
    "webpack",
    "rollup",
    "esbuild",
    "turbo",
    "parcel",
    "astro",
    "nuxt",
    "svelte-kit",
    "eleventy",
    "wasm-pack",
    "wasm-bindgen",
    "trunk",
];
/// Programs that run another program's file: what builds is the file, by its name.
const RUNNERS: &[&str] = &["node", "MainThread", "bun", "deno", "sh", "bash", "dash", "env"];

fn build_tool(name: &str) -> bool {
    BUILDERS.contains(&name) || BUILD_TOOLS.contains(&name) || name.starts_with("cargo-")
}

/// The build that runs in each of `outputs`' repositories, in words (`cargo build`), by the
/// repository. A repository's build output is in use only while something writes it or runs
/// from it, which is decided from what each process is and never from where it stands: a
/// shell, an editor, a language server or an agent that waits in a repository held its output
/// for as long as its terminal stayed open, and the disk filled. A build is
///
/// - a build tool ([`BUILDERS`], [`BUILD_TOOLS`]: by its name, or by the file a runner like
///   Node runs) that stands in the repository or names a path in it (`--manifest-path`, a
///   compiler's `--out-dir`), and
/// - a program whose executable is inside the output itself: a build script, a test, something
///   built there that runs.
fn builds_running(system: &dyn System, outputs: &[PathBuf]) -> BTreeMap<PathBuf, String> {
    let proc =
        system.env("DEVBOX_PROC").filter(|p| !p.is_empty()).unwrap_or_else(|| "/proc".to_owned());
    let proc = Path::new(&proc);
    let repos: BTreeSet<&Path> = outputs.iter().filter_map(|output| output.parent()).collect();
    let mut found = BTreeMap::new();
    for pid in system.read_dir(proc).unwrap_or_default() {
        if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let dir = proc.join(&pid);
        let text = |name: &str| {
            String::from_utf8_lossy(&system.read(&dir.join(name)).unwrap_or_default()).into_owned()
        };
        let cmdline = text("cmdline");
        let arguments: Vec<&str> = cmdline.split('\0').filter(|a| !a.is_empty()).collect();
        let file = |path: &str| {
            let name = path.rsplit('/').next().unwrap_or(path);
            [".mjs", ".cjs", ".js"]
                .iter()
                .find_map(|end| name.strip_suffix(end))
                .unwrap_or(name)
                .to_owned()
        };
        // Its name as the kernel has it (npm and its like put their arguments there too), as
        // it was started, and for a runner the file it runs.
        let comm = text("comm");
        let mut names: Vec<(String, usize)> =
            vec![(comm.split_whitespace().next().unwrap_or_default().to_owned(), 0)];
        if let Some(first) = arguments.first() {
            names.push((file(first), 0));
        }
        if names.iter().any(|(name, _)| RUNNERS.contains(&name.as_str()))
            && let Some(at) = (1..arguments.len()).find(|at| !arguments[*at].starts_with('-'))
        {
            names.push((file(arguments[at]), at));
        }
        // Where the tool's own word is among the arguments: after a runner, and its flags.
        let tool = names.iter().find(|(name, _)| build_tool(name)).map(|(name, _)| {
            let at = arguments.iter().position(|a| file(a) == *name).unwrap_or(0);
            (name.clone(), at)
        });
        let exe = system.read_link(&dir.join("exe")).ok();
        let cwd = system.read_link(&dir.join("cwd")).ok();
        for repo in &repos {
            if found.contains_key(*repo) {
                continue;
            }
            let from_output = exe.as_deref().is_some_and(|exe| {
                outputs.iter().any(|o| o.parent() == Some(*repo) && exe.starts_with(o))
            });
            let inside = format!("{}/", repo.display());
            let there = cwd.as_deref().is_some_and(|cwd| cwd.starts_with(repo))
                || arguments
                    .iter()
                    .any(|a| a.contains(&inside) || Path::new(a.trim_end_matches('/')) == *repo);
            let what = match &tool {
                Some((name, at)) if there => {
                    // `cargo build`, `go test`, `pnpm install`: the word after the tool's own.
                    let word = arguments.get(at + 1).filter(|word| {
                        word.len() <= 20
                            && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                            && !word.starts_with('-')
                    });
                    word.map_or_else(|| name.clone(), |word| format!("{name} {word}"))
                }
                _ if from_output => exe.as_deref().map_or_else(String::new, |exe| {
                    exe.strip_prefix(repo).unwrap_or(exe).display().to_string()
                }),
                _ => continue,
            };
            found.insert(repo.to_path_buf(), what);
        }
    }
    found
}

/// Build output in `~/code`, held under its limit: the output least recently built goes first,
/// never one of a repository a build runs in ([`builds_running`]), nor a path the user keeps.
fn builds_cap(
    system: &dyn System,
    options: &CleanOptions,
    limit: u64,
    problems: &mut Vec<String>,
) -> Cap {
    let code = options.home.join("code");
    let mut cap = Cap {
        name: "builds".into(),
        path: code.display().to_string(),
        used: Some(0),
        limit,
        pruned: 0,
        skipped: None,
        items: Vec::new(),
    };
    let mut found = build_outputs(system, &code);
    let used: u64 = found.iter().map(|(_, bytes, _)| bytes).sum();
    cap.used = Some(used);
    if used <= limit {
        return cap;
    }
    let paths: Vec<PathBuf> = found.iter().map(|(path, _, _)| path.clone()).collect();
    let building = builds_running(system, &paths);
    let keep = super::drift::kept(system, options);
    found.sort_by_key(|(_, _, newest)| *newest);
    let mut left = used;
    let mut busy: Vec<String> = Vec::new();
    for (path, bytes, _) in found {
        if left <= limit {
            break;
        }
        let repo = path.parent().unwrap_or(&code);
        let repo_name = repo.file_name().map(|n| n.to_string_lossy().into_owned());
        if keep.iter().any(|k| path.starts_with(k)) {
            continue;
        }
        if let Some(what) = building.get(repo) {
            let held = format!("{what} runs in {}", repo_name.unwrap_or_default());
            if !busy.contains(&held) {
                busy.push(held);
            }
            continue;
        }
        if options.dry_run || remove(system, &path) {
            left = left.saturating_sub(bytes);
            cap.pruned += bytes;
            cap.items.push(Removed {
                what: "build output".to_owned(),
                name: path.display().to_string(),
                bytes: Some(bytes),
            });
        } else {
            problems.push(format!("{} could not be pruned", path.display()));
        }
    }
    if left > limit && !busy.is_empty() {
        cap.skipped = Some(busy.join("; "));
    }
    cap
}

/// The journal and `/var/tmp`, whose limits systemd keeps (journald's `SystemMaxUse`, and
/// `systemd-tmpfiles` by age), set as root when they differ from what is wanted.
fn held_by_systemd(system: &dyn System, options: &CleanOptions, disk: u64) -> Vec<Cap> {
    let s = &options.settings;
    let mut caps = Vec::new();
    let journal_limit = s
        .journal_mib
        .and_then(|m| u64::try_from(m).ok())
        .map_or_else(|| share(disk, 1, 128 * MIB, GIB), |m| m * MIB);
    let days = u64::try_from(s.var_tmp_days).unwrap_or(7);
    if !options.dry_run {
        let wanted = format!("[Journal]\nSystemMaxUse={}M\n", journal_limit / MIB);
        let have = system.read(Path::new("/etc/systemd/journald.conf.d/60-devbox.conf")).ok();
        let tmp_have = system.read(Path::new("/etc/tmpfiles.d/devbox.conf")).ok();
        let tmp_wanted = format!("d /var/tmp 1777 root root {days}d\n");
        if have.as_deref() != Some(wanted.as_bytes())
            || tmp_have
                .as_deref()
                .is_some_and(|t| !String::from_utf8_lossy(t).contains(&tmp_wanted))
        {
            let (mib, days) = ((journal_limit / MIB).to_string(), days.to_string());
            let _ = system.run(
                &Command::new(
                    "sudo",
                    ["-n", "/usr/local/sbin/devbox-root", "limits", mib.as_str(), days.as_str()],
                )
                .timeout(Duration::from_secs(60)),
            );
        }
    }
    let journal_used = run_text(system, "journalctl", &["--disk-usage"], 20).and_then(|t| {
        let word = t
            .split_whitespace()
            .find(|w| {
                w.ends_with(['B', 'K', 'M', 'G'])
                    && w.chars().next().is_some_and(|c| c.is_ascii_digit())
            })?
            .to_owned();
        let (number, unit) = word.split_at(word.len() - 1);
        let number: f64 = number.trim_end_matches('B').parse().ok()?;
        let unit = match unit {
            "K" => 1024.0,
            "M" => 1024.0 * 1024.0,
            "G" => 1024.0 * 1024.0 * 1024.0,
            _ => 1.0,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Some((number * unit) as u64)
    });
    caps.push(Cap {
        name: "journal".into(),
        path: "/var/log/journal".into(),
        used: journal_used,
        limit: journal_limit,
        pruned: 0,
        skipped: None,
        items: Vec::new(),
    });
    caps.push(Cap {
        name: "var-tmp".into(),
        path: options.var_tmp.display().to_string(),
        used: Some(du(system, &options.var_tmp)),
        limit: days,
        pruned: 0,
        skipped: None,
        items: Vec::new(),
    });
    caps
}

/// A cache of directories and files, pruned oldest first (by the newest time of anything in an
/// entry) until it is under its limit.
#[allow(clippy::too_many_arguments)]
fn dir_cap(
    system: &dyn System,
    options: &CleanOptions,
    name: &str,
    path: &Path,
    roots: &[(PathBuf, usize)],
    kept: &[&str],
    limit: u64,
    busy: Option<&str>,
    problems: &mut Vec<String>,
) -> Cap {
    let mut cap = Cap {
        name: name.into(),
        path: path.display().to_string(),
        used: None,
        limit,
        pruned: 0,
        skipped: None,
        items: Vec::new(),
    };
    if !system.exists(path) {
        cap.used = Some(0);
        return cap;
    }
    let used = du(system, path);
    cap.used = Some(used);
    if used <= limit {
        return cap;
    }
    if let Some(program) = busy {
        cap.skipped = Some(format!("{program} runs"));
        return cap;
    }
    let mut all: Vec<(PathBuf, u64, u64)> = Vec::new();
    for (root, depth) in roots {
        all.extend(entries(system, root, *depth).1);
    }
    all.retain(|(p, _, _)| {
        p.file_name().and_then(|n| n.to_str()).is_none_or(|n| !kept.contains(&n))
    });
    all.sort_by_key(|(_, _, time)| *time);
    let mut left = used;
    for (entry, bytes, _) in all {
        if left <= limit {
            break;
        }
        if options.dry_run || remove(system, &entry) {
            left = left.saturating_sub(bytes);
            cap.pruned += bytes;
        } else {
            problems.push(format!("{} could not be pruned", entry.display()));
        }
    }
    cap
}

/// A cache its own tool prunes (pnpm's store, npm's cache).
fn tool_cap(
    system: &dyn System,
    options: &CleanOptions,
    name: &str,
    path: &Path,
    limit: u64,
    prune: (&str, &[&str]),
    busy: Option<&str>,
) -> Cap {
    let used = du(system, path);
    let mut cap = Cap {
        name: name.into(),
        path: path.display().to_string(),
        used: Some(used),
        limit,
        pruned: 0,
        skipped: None,
        items: Vec::new(),
    };
    if used <= limit {
        return cap;
    }
    if let Some(program) = busy {
        cap.skipped = Some(format!("{program} runs"));
        return cap;
    }
    if options.dry_run {
        cap.pruned = used.saturating_sub(limit);
        return cap;
    }
    let _ = run_text(system, prune.0, prune.1, 600);
    cap.pruned = used.saturating_sub(du(system, path));
    cap
}

/// Docker's images and build cache: the build cache down to what the images leave of the limit
/// (Docker keeps the most recently used), then unused images, oldest first. An image of a session
/// that is not over, or one a container uses, stays.
fn docker_cap(
    system: &dyn System,
    options: &CleanOptions,
    limit: u64,
    busy: Option<&str>,
    open: &[String],
) -> Cap {
    let mut cap = Cap {
        name: "docker".into(),
        path: "images and build cache".into(),
        used: None,
        limit,
        pruned: 0,
        skipped: None,
        items: Vec::new(),
    };
    let usage = |system: &dyn System| -> Option<(u64, u64)> {
        let text = run_text(system, "docker", &["system", "df", "--format", "json"], 60)?;
        let mut images = 0;
        let mut cache = 0;
        for line in text.lines() {
            let value: Value = serde_json::from_str(line).ok()?;
            let size = value["Size"].as_str().and_then(docker_bytes).unwrap_or(0);
            match value["Type"].as_str() {
                Some("Images") => images = size,
                Some("Build Cache") => cache = size,
                _ => {}
            }
        }
        Some((images, cache))
    };
    let Some((images, cache)) = usage(system) else { return cap };
    cap.used = Some(images + cache);
    if images + cache <= limit {
        return cap;
    }
    if let Some(program) = busy {
        cap.skipped = Some(format!("{program} runs"));
        return cap;
    }
    if options.dry_run {
        cap.pruned = (images + cache) - limit;
        return cap;
    }
    let keep = limit.saturating_sub(images).to_string();
    let _ = run_text(
        system,
        "docker",
        &["builder", "prune", "-f", "--keep-storage", keep.as_str()],
        600,
    );
    let protected: Vec<String> = run_text(
        system,
        "docker",
        &["image", "ls", "-q", "--no-trunc", "--filter", &format!("label={LABEL}")],
        30,
    )
    .map(|t| t.lines().map(str::to_owned).collect::<Vec<_>>())
    .unwrap_or_default()
    .into_iter()
    .filter(|image| {
        let label = run_text(
            system,
            "docker",
            &[
                "image",
                "inspect",
                "--format",
                &format!("{{{{index .Config.Labels \"{LABEL}\"}}}}"),
                image,
            ],
            30,
        );
        label.is_some_and(|l| open.iter().any(|o| o == l.trim()))
    })
    .collect();
    let listed = run_text(system, "docker", &["image", "ls", "--no-trunc", "--format", "json"], 60)
        .unwrap_or_default();
    let mut images_by_age: Vec<(String, String)> = listed
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| Some((v["CreatedAt"].as_str()?.to_owned(), v["ID"].as_str()?.to_owned())))
        .filter(|(_, id)| !protected.contains(id))
        .collect();
    images_by_age.sort();
    for (_, id) in images_by_age {
        if usage(system).is_none_or(|(i, c)| i + c <= limit) {
            break;
        }
        // Without force: Docker refuses an image a container uses, and that one stays.
        let _ = run_text(system, "docker", &["image", "rm", id.as_str()], 120);
    }
    cap.pruned =
        (images + cache).saturating_sub(usage(system).map_or(images + cache, |(i, c)| i + c));
    cap
}
