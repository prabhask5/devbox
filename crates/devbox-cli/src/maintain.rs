//! `devbox maintain`: the VM's upgrades, run by the gateway just before an idle sleep, at most
//! once per `maintain.every` (ARCHITECTURE.md § Automatic updates).
//!
//! It upgrades the system's packages (which covers Rex, from its own repository), installs a
//! newer code-server keeping the one it replaces, upgrades each agent installed with npm through a
//! staging prefix (never leaving it missing), and
//! brings the metrics agent, where there is one, to the version this devbox pins. Then it
//! restarts what changed and checks code-server, the Rex server and the metrics agent; whichever
//! fails its check goes back to the version it had. What needs root goes through one program,
//! `/usr/local/sbin/devbox-root`, which the user may run as root and which does a few fixed
//! things only. The result is kept in `maintain.json` in the state directory.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::metrics;
use devbox_core::system::{Command, Output, System};
use devbox_core::talk;
use serde_json::{Map, Value, json};

/// The version of `devbox maintain --json` and `maintain.json`.
pub const VERSION: i64 = 1;

/// The program that does what needs root, installed by `install.sh`.
pub const ROOT: &str = "/usr/local/sbin/devbox-root";

/// Where code-server's releases come from.
pub const CODE_SERVER_RELEASES: &str =
    "https://api.github.com/repos/coder/code-server/releases/latest";

/// How long code-server and Rex have to answer after a restart.
const HEALTHY_WITHIN: Duration = Duration::from_secs(30);

/// What `devbox maintain` works with.
#[derive(Clone, Debug)]
pub struct Options {
    /// The user's home.
    pub home: PathBuf,
    /// Where `maintain.json` is kept.
    pub state_dir: PathBuf,
    /// How often, at most.
    pub every: Duration,
    /// Run even when not due.
    pub force: bool,
    /// Why Rex's server may not be restarted now: the Rex terminals that are open, or what is
    /// at work: a restart ends every terminal, the maintenance's own among them, and relaunches
    /// every agent. `None` when nothing would be ended.
    pub held: Option<String>,
    /// Why code-server may not be restarted now: the editor's own terminals that are open, and
    /// what runs in them (never Rex's, which a restart of code-server does not end). `None` when
    /// nothing would be ended.
    pub held_editor: Option<String>,
}

/// One step and how it went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// What it was.
    pub name: String,
    /// Whether it worked.
    pub ok: bool,
    /// One line about it.
    pub detail: String,
}

/// The outcome: either not due, or what was done.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Whether it was due (or forced).
    pub due: bool,
    /// When the last run ended, Unix seconds.
    pub last: Option<u64>,
    /// Whether everything worked, or was put back.
    pub ok: bool,
    /// Unix seconds.
    pub started_at: u64,
    /// How long it took.
    pub took_ms: u64,
    /// What it did.
    pub steps: Vec<Step>,
    /// Versions before and after, by component.
    pub versions: Vec<(String, Option<String>, Option<String>)>,
    /// Components that went back to their previous version.
    pub rolled_back: Vec<String>,
    /// What it changed, each kept in the VM's log of changes.
    pub changes: Vec<talk::Change>,
}

impl Report {
    /// `devbox maintain --json`, and `maintain.json`.
    #[must_use]
    pub fn json(&self) -> Value {
        if !self.due {
            return json!({"due": false, "last": self.last, "ran": false, "v": VERSION});
        }
        let steps: Vec<Value> = self
            .steps
            .iter()
            .map(|s| json!({"detail": s.detail, "name": s.name, "ok": s.ok}))
            .collect();
        let mut versions = Map::new();
        for (name, before, after) in &self.versions {
            versions.insert(name.clone(), json!({"after": after, "before": before}));
        }
        json!({
            "due": true,
            "finished_at": self.started_at + self.took_ms / 1000,
            "ok": self.ok,
            "ran": true,
            "rolled_back": self.rolled_back,
            "started_at": self.started_at,
            "steps": steps,
            "took_ms": self.took_ms,
            "v": VERSION,
            "versions": Value::Object(versions),
        })
    }

    /// `devbox maintain`: times in `zone`, the next run `every` after the last.
    #[must_use]
    pub fn human(&self, zone: &devbox_core::zone::Zone, every: Duration) -> String {
        if !self.due {
            let now = i64::try_from(self.started_at).unwrap_or(0);
            return match self.last.and_then(|last| i64::try_from(last).ok()) {
                Some(last) => format!(
                    "not due: last run at {}, next at {}; `devbox maintain --force` runs it now\n",
                    zone.near(last, now),
                    zone.near(last + i64::try_from(every.as_secs()).unwrap_or(0), now)
                ),
                None => "not due; `devbox maintain --force` runs it now\n".to_owned(),
            };
        }
        let mut text = String::new();
        for step in &self.steps {
            let icon = if step.ok { '✓' } else { '✕' };
            let _ = writeln!(text, "  {icon} {:<17} {}", step.name, step.detail);
        }
        for (name, before, after) in &self.versions {
            if before != after {
                let show =
                    |v: &Option<String>| v.clone().unwrap_or_else(|| "not installed".to_owned());
                let _ = writeln!(text, "  {name}: {} → {}", show(before), show(after));
            }
        }
        let secs = self.took_ms / 1000;
        let _ = if self.ok {
            writeln!(text, "Maintenance done in {secs}s.")
        } else {
            writeln!(text, "Maintenance had problems ({secs}s); see above.")
        };
        text
    }
}

fn unix_now(system: &dyn System) -> u64 {
    system.now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// When the last maintenance ended, from `maintain.json`.
#[must_use]
pub fn last_run(system: &dyn System, state_dir: &Path) -> Option<u64> {
    let data = system.read(&state_dir.join("maintain.json")).ok()?;
    serde_json::from_slice::<Value>(&data).ok()?.get("finished_at")?.as_u64()
}

fn run(
    system: &dyn System,
    program: &str,
    args: &[&str],
    limit: Duration,
) -> Result<Output, String> {
    let command = Command::new(program, args.iter().copied()).timeout(limit);
    match system.run(&command) {
        Ok(output) if output.success() => Ok(output),
        Ok(output) => {
            let why = output.error_text();
            let line =
                why.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it failed");
            Err(format!("{program} {}: {line}", args.first().copied().unwrap_or("")))
        }
        Err(error) => Err(format!("{program}: {error}")),
    }
}

fn root(system: &dyn System, args: &[&str], limit: Duration) -> Result<Output, String> {
    let mut all = vec!["-n", ROOT];
    all.extend_from_slice(args);
    run(system, "sudo", &all, limit)
}

/// The installed version of a Debian package.
fn package_version(system: &dyn System, package: &str) -> Option<String> {
    let output =
        run(system, "dpkg-query", &["-W", "-f=${Version}", package], Duration::from_secs(10))
            .ok()?;
    let version = output.text().trim().to_owned();
    (!version.is_empty()).then_some(version)
}

use devbox_core::metrics::newer;

/// The version of the metrics agent that is in use in this VM: where `current` points.
fn metrics_version(system: &dyn System) -> Option<String> {
    let current = format!("{}/current", metrics::LIB);
    let target = run(system, "readlink", &[&current], Duration::from_secs(5)).ok()?;
    let target = target.text();
    let version = target.trim().rsplit('/').next().unwrap_or_default();
    (!version.is_empty()).then(|| version.to_owned())
}

/// The metrics agent of this VM.
struct MetricsAgent {
    /// Whether the VM has its unit, which `devbox up --metrics-key` puts there. Without it
    /// nothing is looked at, done or reported.
    there: bool,
    /// The version in use when the maintenance began, if one was installed yet.
    before: Option<String>,
}

impl MetricsAgent {
    fn find(system: &dyn System) -> Self {
        let there = system.exists(Path::new(metrics::UNIT_PATH));
        Self { there, before: there.then(|| metrics_version(system)).flatten() }
    }

    /// Brings it to the version this devbox pins.
    fn upgrade(&self, system: &dyn System, report: &mut Report, arch: &str) {
        if !self.there {
            return;
        }
        let outcome = upgrade_metrics(system, self.before.as_deref(), arch);
        step(report, "metrics agent", outcome);
    }

    /// Restarts an agent whose version changed and asks it for that version; one that does not
    /// answer goes back to the version before. Then its versions are put in the report.
    fn check(&self, system: &dyn System, report: &mut Report) {
        if !self.there {
            return;
        }
        let before = self.before.as_deref();
        let installed = metrics_version(system);
        // the agent greets with the version that runs: one an earlier run installed and never
        // restarted onto is started now, as a new one would be
        let runs = metrics_banner(system)
            .and_then(|banner| metrics::banner_version(&banner).map(str::to_owned));
        if installed.as_deref() != before || (installed.is_some() && runs != installed) {
            let restart = || root(system, &["metrics-restart"], Duration::from_secs(60));
            // What answers must be the version that is in use: the new one, or the one put back.
            let answers = || {
                metrics_banner(system).is_some_and(|banner| {
                    metrics::banner_version(&banner) == metrics_version(system).as_deref()
                })
            };
            let put_back = |previous: &str| {
                root(system, &["metrics-use", previous], Duration::from_secs(60))
                    .and_then(|_| restart())
            };
            // nothing to go back to when the version did not change in this run
            let previous = before.filter(|b| Some(*b) != installed.as_deref());
            verify(system, report, "metrics agent", previous, &restart, &answers, &put_back);
        }
        let after = metrics_version(system);
        report.versions.push(("beszel-agent".to_owned(), self.before.clone(), after));
    }
}

/// The line the metrics agent greets a connection with, which names its version and needs no key.
fn metrics_banner(system: &dyn System) -> Option<String> {
    let script =
        r#"exec 3<>"/dev/tcp/127.0.0.1/$1" && IFS= read -r -t 4 line <&3 && printf '%s' "$line""#;
    let port = metrics::PORT.to_string();
    run(system, "bash", &["-c", script, "bash", &port], Duration::from_secs(8))
        .ok()
        .map(|output| output.text().trim().to_owned())
}

/// Brings the metrics agent to the pinned version when it has none or an older one. The pin and
/// its checksum come from this program; `devbox-root` makes the address from them and refuses a
/// file that is not the pinned one.
fn upgrade_metrics(
    system: &dyn System,
    installed: Option<&str>,
    arch: &str,
) -> Result<String, String> {
    let pinned = metrics::VERSION;
    if let Some(installed) = installed.filter(|installed| !newer(pinned, installed)) {
        return Ok(format!("{installed} is the pinned version"));
    }
    let Some(checksum) = metrics::checksum(arch) else {
        return Err(format!("Beszel's agent is not pinned for {arch}"));
    };
    root(system, &["metrics-install", pinned, arch, checksum], Duration::from_secs(600))?;
    Ok(format!("{} → {pinned}", installed.unwrap_or("not installed")))
}

fn latest_code_server(system: &dyn System) -> Result<String, String> {
    let output = run(
        system,
        "curl",
        &[
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--max-time",
            "30",
            CODE_SERVER_RELEASES,
        ],
        Duration::from_secs(40),
    )?;
    let value: Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("GitHub's answer: {e}"))?;
    let tag =
        value.get("tag_name").and_then(Value::as_str).ok_or("GitHub's answer has no tag_name")?;
    Ok(tag.trim_start_matches('v').to_owned())
}

/// The port code-server listens on, from its config.
fn code_server_port(system: &dyn System, home: &Path) -> String {
    let config = system.read(&home.join(".config/code-server/config.yaml")).unwrap_or_default();
    String::from_utf8_lossy(&config)
        .lines()
        .find_map(|line| line.strip_prefix("bind-addr:"))
        .and_then(|addr| addr.trim().rsplit(':').next().map(str::to_owned))
        .filter(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or_else(|| "8080".to_owned())
}

fn healthy(system: &dyn System, check: &dyn Fn() -> bool) -> bool {
    let started = system.monotonic();
    loop {
        if check() {
            return true;
        }
        if system.monotonic().saturating_sub(started) >= HEALTHY_WITHIN {
            return false;
        }
        system.sleep(Duration::from_secs(1));
    }
}

/// An agent installed with npm: its package, its program, and the install scripts npm must be
/// allowed to run for it (npm holds back every other).
pub struct NpmAgent {
    /// npm's name for it.
    pub package: &'static str,
    /// The program it installs.
    pub program: &'static str,
    /// `--allow-scripts`, when it needs any.
    pub allow_scripts: Option<&'static str>,
}

/// The agents devbox installs with npm (`vm/agents.sh` installs them the same way), from the one
/// list of agents.
#[must_use]
pub fn npm_agents() -> Vec<NpmAgent> {
    devbox_core::agents::AGENTS
        .iter()
        .filter_map(|agent| match agent.updates {
            devbox_core::agents::Updates::Npm { package, allow_scripts } => {
                Some(NpmAgent { package, program: agent.program, allow_scripts })
            }
            devbox_core::agents::Updates::Itself => None,
        })
        .collect()
}

/// An agent that updates itself: its version, said as a step (`claude: 2.1.346; Claude Code
/// updates itself`), or nothing when it is not installed.
fn self_updating(
    system: &dyn System,
    home: &Path,
    agent: &devbox_core::agents::Agent,
    report: &mut Report,
) {
    let local = home.join(".local/bin").join(agent.program);
    let program =
        if system.exists(&local) { local.display().to_string() } else { agent.program.to_owned() };
    let Ok(output) = run(system, &program, &["--version"], Duration::from_secs(20)) else { return };
    let version = output.text().split_whitespace().next().unwrap_or_default().to_owned();
    if version.is_empty() {
        return;
    }
    step(report, agent.program, Ok(format!("{version}; {} updates itself", agent.name)));
}

/// Why the maintenance changes what it changes.
const MAINTENANCE_WHY: &str = "the devbox's maintenance found a newer version";
/// The way back from a package's upgrade: apt keeps no older version to go back to.
const NO_PACKAGE_UNDO: &str = "none: apt keeps no older version of a package";

/// Every installed Debian package and its version.
fn installed_packages(system: &dyn System) -> std::collections::BTreeMap<String, String> {
    run(system, "dpkg-query", &["-W", "-f=${Package} ${Version}\n"], Duration::from_secs(30))
        .map_or_else(
            |_| std::collections::BTreeMap::new(),
            |output| {
                output
                    .text()
                    .lines()
                    .filter_map(|line| line.split_once(' '))
                    .map(|(name, version)| (name.to_owned(), version.to_owned()))
                    .collect()
            },
        )
}

/// The packages step's line: which were upgraded, from → to.
fn packages_line(moved: &[(String, String, String)]) -> String {
    if moved.is_empty() {
        return "nothing to upgrade".to_owned();
    }
    let shown: Vec<String> =
        moved.iter().take(5).map(|(name, from, to)| format!("{name} {from} → {to}")).collect();
    let more = match moved.len() {
        n if n > 5 => format!(", and {} more (`devbox log` lists them)", n - 5),
        _ => String::new(),
    };
    format!("upgraded {}: {}{more}", moved.len(), shown.join(", "))
}

/// The caches and build output, held under their limits by `devbox clean`'s own rules: a step
/// that names what was over its limit and what was freed, or says each is within it.
fn caches(system: &dyn System, options: &Options, report: &mut Report) {
    let manifest = crate::manifest(system, &mut std::io::sink());
    let clean_options = crate::clean::options(system, &manifest, false, true, false);
    let clean = devbox_core::sessions::clean(system, &clean_options);
    // The cleanup that asks nothing: drift no open terminal could be using,
    // the branches GitHub deleted, and what the archive held for its 14 days.
    if !clean.off {
        let mut cleaned = crate::cleanup::Cleaned::default();
        crate::cleanup::drift(system, &clean_options, &clean, &options.state_dir, &mut cleaned);
        {
            let sync_options = devbox_sync::Options::from_env(system);
            let _lock = crate::wake::SyncLock::take(system, &options.state_dir);
            crate::gone::clean(system, &sync_options, &mut cleaned);
        }
        let archive = devbox_core::archive::in_vm(system, &options.home);
        let (expired, failed) = devbox_core::archive::expire(
            system,
            &archive,
            devbox_core::archive::KEPT_FOR,
            talk::Place::Devbox,
        );
        cleaned.also(
            "thing the archive held for 14 days",
            "things the archive held for 14 days",
            expired,
        );
        cleaned.failed.extend(failed);
        let failed = cleaned.failed.first().cloned();
        let said = cleaned.finish(system, &options.state_dir, "maintain");
        match (failed, said.first()) {
            (Some(failed), _) => step(report, "cleanup", Err(failed)),
            (None, Some(line)) if line.starts_with("cleaned up: ") => {
                step(report, "cleanup", Ok(line.clone()));
            }
            _ => {}
        }
    }
    let gib = devbox_core::pool::gib;
    let mut over = Vec::new();
    for cap in clean.caps.iter().filter(|cap| cap.name != "var-tmp" && cap.name != "journal") {
        if cap.pruned > 0 {
            let used = cap.used.unwrap_or(0);
            over.push(format!("{} pruned {}", cap.name, gib(cap.pruned)));
            report.changes.push(
                talk::Change::new(
                    talk::Place::Devbox,
                    format!("{} ({})", cap.name, cap.path),
                    format!("it was over its limit of {}", gib(cap.limit)),
                )
                .before(gib(used))
                .after(gib(used.saturating_sub(cap.pruned)))
                .undo("none: what went is downloaded or built again when it is needed"),
            );
        } else if let Some(why) = &cap.skipped {
            over.push(format!("{} over its limit, not pruned: {why}", cap.name));
        }
    }
    let outcome = if clean.off {
        Ok("cleanup is switched off (devbox up --cleanup on)".to_owned())
    } else if over.is_empty() {
        Ok("each within its limit".to_owned())
    } else {
        Ok(over.join("; "))
    };
    step(report, "caches", outcome);
    if !clean.off {
        build_output(system, options, report);
    }
}

/// Build output that an older version left, or that nobody has built for two weeks, in every
/// repository: `standards tidy`, where the user's kits bring that command. It removes only what
/// a build tool marked as its own output.
fn build_output(system: &dyn System, options: &Options, report: &mut Report) {
    let standards = options.home.join(".local/bin/standards");
    if !system.exists(&standards) {
        return;
    }
    let code = devbox_sync::Options::from_env(system).code_dir;
    let args = ["tidy", &code.to_string_lossy()];
    let tidied = run(system, &standards.to_string_lossy(), &args, Duration::from_secs(600));
    let outcome = tidied.map(|said| {
        let text = said.text();
        let freed = text.lines().filter(|line| line.starts_with("freed ")).count();
        match freed {
            0 => "nothing to remove".to_owned(),
            1 => text.trim().to_owned(),
            many => format!("removed in {many} places"),
        }
    });
    step(report, "build output", outcome);
}

/// The staged upgrade of one agent (`upgrade-agent.sh`).
pub const UPGRADE_AGENT: &str = include_str!("upgrade-agent.sh");

/// Upgrades one agent with [`UPGRADE_AGENT`]; one that could not be upgraded keeps its version,
/// is a step that failed, and is pushed to the phone at most once a day.
fn upgrade_agent(system: &dyn System, options: &Options, agent: &NpmAgent, report: &mut Report) {
    let prefix = options.home.join(".local").display().to_string();
    let staging = options.home.join(".local/lib/devbox/npm-staging").join(agent.program);
    let staging = staging.display().to_string();
    let args = [
        "-c",
        UPGRADE_AGENT,
        "upgrade-agent.sh",
        &prefix,
        agent.package,
        agent.program,
        agent.allow_scripts.unwrap_or(""),
        &staging,
    ];
    let said = run(system, "bash", &args, Duration::from_mins(15))
        .map(|output| output.text().lines().last().unwrap_or_default().to_owned());
    let name = agent.program;
    let outcome = match said {
        Err(why) => Err(format!("couldn't be upgraded: {why}")),
        Ok(line) => {
            let words: Vec<&str> = line.splitn(4, ' ').collect();
            match words.as_slice() {
                ["latest", version] => Ok(format!("{version} is the latest")),
                ["upgraded", from, to] => {
                    report.changes.push(
                        talk::Change::new(
                            talk::Place::Devbox,
                            format!("agent {name}"),
                            MAINTENANCE_WHY,
                        )
                        .before(*from)
                        .after(*to)
                        .undo(format!(
                            "in the devbox, `npm install -g --prefix ~/.local {}@{from}`",
                            agent.package
                        )),
                    );
                    Ok(format!("{from} → {to}"))
                }
                ["kept", from, to, why] => {
                    let said = format!("{name} {to} couldn't be upgraded ({why}); {from} stays");
                    tell_once_a_day(system, options, name, &said);
                    Err(said)
                }
                _ => Err(format!("couldn't be upgraded: it said {line:?}")),
            }
        }
    };
    step(report, name, outcome);
}

/// Pushes `said` to the phone, at most once a day for `name`, when ntfy is set up in the VM.
fn tell_once_a_day(system: &dyn System, options: &Options, name: &str, said: &str) {
    let marker = options.state_dir.join(format!("maintain-told-{name}"));
    let now = unix_now(system);
    let told = system
        .read(&marker)
        .ok()
        .and_then(|text| String::from_utf8_lossy(&text).trim().parse::<u64>().ok());
    if told.is_some_and(|at| now.saturating_sub(at) < 24 * 60 * 60) {
        return;
    }
    let Ok(settings) = crate::ntfy_settings(system) else { return };
    let message = devbox_core::ntfy::Message::new(format!("devbox: {name} was not upgraded"), said);
    if devbox_core::ntfy::publish(system, &settings, &message).is_ok() {
        let _ = system.create_dir_all(&options.state_dir, 0o755);
        let _ = system.write(&marker, format!("{now}\n").as_bytes(), 0o644);
    }
}

/// The npm packages installed in the user's prefix, with their versions.
fn npm_packages(system: &dyn System, home: &Path) -> Option<Vec<(String, String)>> {
    let prefix = home.join(".local").display().to_string();
    let output = run(
        system,
        "npm",
        &["ls", "--global", "--depth=0", "--json", "--prefix", &prefix],
        Duration::from_secs(60),
    )
    .ok()?;
    let value: Value = serde_json::from_slice(&output.stdout).ok()?;
    let deps = value.get("dependencies")?.as_object()?;
    Some(
        deps.iter()
            .filter(|(name, _)| name.as_str() != "npm" && name.as_str() != "corepack")
            .map(|(name, dep)| {
                (name.clone(), dep.get("version").and_then(Value::as_str).unwrap_or("").to_owned())
            })
            .collect(),
    )
}

/// Installs code-server's latest release when it is newer, keeping the installed one's package.
fn upgrade_code_server(
    system: &dyn System,
    installed: Option<&str>,
    arch: &str,
) -> Result<String, String> {
    let latest = latest_code_server(system)
        .map_err(|why| format!("couldn't find the latest release: {why}"))?;
    let Some(installed) = installed else {
        return Ok("not installed as a package; left alone".to_owned());
    };
    if !newer(&latest, installed) {
        return Ok(format!("{installed} is the latest"));
    }
    let long = Duration::from_secs(600);
    root(system, &["code-server-fetch", installed, arch], long)?;
    root(system, &["code-server-fetch", &latest, arch], long)?;
    root(system, &["code-server-install", &latest, arch], long)?;
    Ok(format!("{installed} → {latest}"))
}

type Packages = Option<Vec<(String, String)>>;

fn npm_versions(report: &mut Report, before: Packages, after: Packages) {
    if let (Some(before), Some(after)) = (before, after) {
        for (name, version) in after {
            let was = before.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone());
            report.versions.push((name, was, Some(version)));
        }
    }
}

/// Applies what every agent gets (`devbox_core::dotfiles::apply`, without fetching the kits
/// again: the hourly sync does), and names the hooks of devbox's it put right, each a change.
fn agents(system: &dyn System, options: &Options, report: &mut Report) {
    let manifest = crate::manifest(system, &mut std::io::sink());
    let dotfiles = system
        .env("DEVBOX_DOTFILES")
        .filter(|d| !d.is_empty())
        .map_or_else(|| options.home.join("dotfiles"), PathBuf::from);
    let apply = devbox_core::dotfiles::Apply {
        home: &options.home,
        dotfiles: &dotfiles,
        manifest: &manifest,
        fetch: false,
    };
    let righted = devbox_core::dotfiles::apply(system, &apply).agents.righted;
    if righted.is_empty() {
        return;
    }
    let hooks = match righted.len() {
        1 => "1 hook".to_owned(),
        n => format!("{n} hooks"),
    };
    report.changes.extend(righted);
    step(
        report,
        "agents",
        Ok(format!("put right {hooks} as this release writes them; `devbox log` lists them")),
    );
}

fn step(report: &mut Report, name: &str, outcome: Result<String, String>) {
    let (ok, detail) = match outcome {
        Ok(detail) => (true, detail),
        Err(detail) => (false, detail),
    };
    report.ok &= ok;
    report.steps.push(Step { name: name.to_owned(), ok, detail });
}

type Run<'a> = &'a dyn Fn() -> Result<Output, String>;

/// Restarts a component that changed and checks it; when it fails its check, puts back the
/// version it had and checks that.
fn verify(
    system: &dyn System,
    report: &mut Report,
    name: &str,
    previous: Option<&str>,
    restart: Run<'_>,
    check: &dyn Fn() -> bool,
    put_back: &dyn Fn(&str) -> Result<Output, String>,
) -> bool {
    let label = format!("{name} check");
    if restart().is_ok() && healthy(system, check) {
        step(report, &label, Ok("answers".to_owned()));
        return true;
    }
    let Some(previous) = previous else {
        step(report, &label, Err("it does not answer".to_owned()));
        return false;
    };
    report.rolled_back.push(name.to_owned());
    let again = put_back(previous).is_ok() && healthy(system, check);
    let why = if again {
        format!("the new version did not answer; back to {previous}")
    } else {
        format!("the new version did not answer, and going back to {previous} did not help")
    };
    step(report, &label, Err(why));
    again
}

/// Where the version each service was last started onto and answered with is kept.
pub const STARTED: &str = "maintain-started.json";

/// The version each service was last started onto (`STARTED`): what runs, as far as devbox knows.
fn started(system: &dyn System, state_dir: &Path) -> BTreeMap<String, String> {
    system
        .read(&state_dir.join(STARTED))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

/// Whether `name` must be started again: the version installed is not the one it was last started
/// onto. A run cut off between the install and the restart left the old version running, and the
/// next run sees no change of its own. With no record yet, nothing tells, and it is not restarted:
/// [`maintain`] records what is installed when the service answers, since a restart for nothing
/// ends every terminal.
fn to_restart(started: &BTreeMap<String, String>, name: &str, installed: Option<&str>) -> bool {
    installed.is_some_and(|installed| {
        started.get(name).is_some_and(|started| started.as_str() != installed)
    })
}

/// Writes what is known to run, at once: a run that a restart ends keeps it.
fn record(system: &dyn System, state_dir: &Path, started: &BTreeMap<String, String>) {
    let _ = system.create_dir_all(state_dir, 0o755);
    if let Ok(text) = serde_json::to_vec(started) {
        let _ = system.write(&state_dir.join(STARTED), &text, 0o644);
    }
}

/// Keeps the changes made since the last call, at once: a run that a restart ends keeps them,
/// so its upgrade still reaches `devbox log`.
fn keep_new(system: &dyn System, options: &Options, report: &Report, kept: &mut usize) {
    let new = &report.changes[(*kept).min(report.changes.len())..];
    if new.is_empty() {
        return;
    }
    let _ = system.create_dir_all(&options.state_dir, 0o755);
    let _ = devbox_core::kept::keep(system, &options.state_dir.join(devbox_core::kept::FILE), new);
    *kept = report.changes.len();
}

/// The version to go back to: the one before this run when it changed, else the one last started.
fn before_this<'a>(
    started: &'a BTreeMap<String, String>,
    name: &str,
    before: Option<&'a str>,
    after: Option<&str>,
) -> Option<&'a str> {
    if before == after {
        started.get(name).map(String::as_str).filter(|v| Some(*v) != after)
    } else {
        before
    }
}

/// Runs the maintenance if it is due.
#[must_use]
#[allow(clippy::too_many_lines)] // the steps in their order, each a few lines
pub fn maintain(
    system: &dyn System,
    options: &Options,
    ask: &mut dyn FnMut(&str, &str) -> bool,
) -> Report {
    let started_at = unix_now(system);
    let last = last_run(system, &options.state_dir);
    let due = options.force
        || last.is_none_or(|last| started_at.saturating_sub(last) >= options.every.as_secs());
    let mut report = Report {
        due,
        last,
        ok: true,
        started_at,
        took_ms: 0,
        steps: Vec::new(),
        versions: Vec::new(),
        rolled_back: Vec::new(),
        changes: Vec::new(),
    };
    if !due {
        return report;
    }
    let clock = system.monotonic();

    let rex_before = package_version(system, "rex");
    let code_before = package_version(system, "code-server");
    let npm_before = npm_packages(system, &options.home);
    let metrics = MetricsAgent::find(system);

    // 1. The system's packages, Rex among them: which, from → to.
    let packages_before = installed_packages(system);
    let upgraded = root(system, &["upgrade"], Duration::from_mins(30)).map(|_| {
        let after = installed_packages(system);
        let moved: Vec<(String, String, String)> = after
            .iter()
            .filter_map(|(name, to)| {
                let from = packages_before.get(name)?;
                (from != to).then(|| (name.clone(), from.clone(), to.clone()))
            })
            .collect();
        for (name, from, to) in &moved {
            report.changes.push(
                talk::Change::new(talk::Place::Devbox, format!("package {name}"), MAINTENANCE_WHY)
                    .before(from.clone())
                    .after(to.clone())
                    .undo(NO_PACKAGE_UNDO),
            );
        }
        packages_line(&moved)
    });
    step(&mut report, "packages", upgraded);

    let mut kept = 0;
    keep_new(system, options, &report, &mut kept);

    // 2. code-server, from its releases; the installed one is kept to go back to.
    let arch = run(system, "dpkg", &["--print-architecture"], Duration::from_secs(10))
        .map_or_else(|_| "amd64".to_owned(), |o| o.text().trim().to_owned());
    let code_outcome = upgrade_code_server(system, code_before.as_deref(), &arch);
    step(&mut report, "code-server", code_outcome);

    // 3. Agents installed with npm, each through a staging prefix: one that cannot be upgraded
    // stays as it was, and is said, on the phone too once a day.
    for agent in &npm_agents() {
        if npm_before
            .as_ref()
            .is_some_and(|packages| packages.iter().any(|(name, _)| name == agent.package))
        {
            upgrade_agent(system, options, agent, &mut report);
        }
    }

    // Those that update themselves are said, with their version.
    for agent in &devbox_core::agents::AGENTS {
        if agent.updates == devbox_core::agents::Updates::Itself {
            self_updating(system, &options.home, agent, &mut report);
        }
    }

    // 4. The metrics agent, to the version this devbox pins.
    metrics.upgrade(system, &mut report, &arch);
    keep_new(system, options, &report, &mut kept);

    // 5. Restart what changed, check it, and put back what fails.
    let rex_after = package_version(system, "rex");
    let code_after = package_version(system, "code-server");
    let port = code_server_port(system, &options.home);
    let url = format!("http://127.0.0.1:{port}/healthz");
    let code_ok = || {
        run(
            system,
            "curl",
            &["--silent", "--fail", "--max-time", "3", &url],
            Duration::from_secs(5),
        )
        .is_ok()
    };
    let rex_ok = || run(system, "rex", &["server", "status"], Duration::from_secs(10)).is_ok();
    let restart_rex = || {
        let _ = run(system, "rex", &["server", "stop"], Duration::from_secs(60));
        run(system, "rex", &["server", "start"], Duration::from_secs(60))
    };

    let mut started = started(system, &options.state_dir);
    // No record: what answers runs what is installed, as far as anything can tell. It is
    // recorded, and nothing is restarted.
    for (name, installed, answers) in [
        ("code-server", code_after.as_deref(), &code_ok as &dyn Fn() -> bool),
        ("rex", rex_after.as_deref(), &rex_ok),
    ] {
        if let Some(installed) = installed.filter(|_| !started.contains_key(name))
            && answers()
        {
            started.insert(name.to_owned(), installed.to_owned());
        }
    }
    record(system, &options.state_dir, &started);
    // A restart ends what runs in it: only when nothing would be ended, or when asked at a
    // terminal; otherwise at a later run, before a sleep with no terminal open.
    let mut may_restart = |name: &str, version: &str, report: &mut Report| {
        let held = if name == "rex" { &options.held } else { &options.held_editor };
        let Some(held) = held else { return true };
        if ask(name, version) {
            return true;
        }
        step(
            report,
            &format!("{name} restart"),
            Ok(format!(
                "{version} is installed and starts at a later maintenance with no terminal open; now {held}"
            )),
        );
        false
    };
    if to_restart(&started, "code-server", code_after.as_deref())
        && may_restart("code-server", code_after.as_deref().unwrap_or_default(), &mut report)
    {
        let restart = || root(system, &["code-server-restart"], Duration::from_secs(60));
        let put_back = |previous: &str| {
            root(system, &["code-server-install", previous, &arch], Duration::from_secs(600))
                .and_then(|_| restart())
        };
        let previous =
            before_this(&started, "code-server", code_before.as_deref(), code_after.as_deref())
                .map(str::to_owned);
        if verify(
            system,
            &mut report,
            "code-server",
            previous.as_deref(),
            &restart,
            &code_ok,
            &put_back,
        ) && let Some(now) = package_version(system, "code-server")
        {
            started.insert("code-server".to_owned(), now);
            record(system, &options.state_dir, &started);
        }
    }
    if to_restart(&started, "rex", rex_after.as_deref())
        && may_restart("rex", rex_after.as_deref().unwrap_or_default(), &mut report)
    {
        let put_back = |previous: &str| {
            root(system, &["rex-install", previous], Duration::from_secs(600))
                .and_then(|_| restart_rex())
        };
        let previous = before_this(&started, "rex", rex_before.as_deref(), rex_after.as_deref())
            .map(str::to_owned);
        if verify(system, &mut report, "rex", previous.as_deref(), &restart_rex, &rex_ok, &put_back)
            && let Some(now) = package_version(system, "rex")
        {
            started.insert("rex".to_owned(), now);
            record(system, &options.state_dir, &started);
        }
    }

    metrics.check(system, &mut report);

    // 6. The caches and build output, each held under its limit, as `devbox clean` does.
    caches(system, options, &mut report);

    // 7. What every agent gets, as this release writes it: its own hooks above all, put right
    // when they differ. A step only when something was.
    agents(system, options, &mut report);

    report.versions.push((
        "code-server".to_owned(),
        code_before,
        package_version(system, "code-server"),
    ));
    report.versions.push(("rex".to_owned(), rex_before, package_version(system, "rex")));
    npm_versions(&mut report, npm_before, npm_packages(system, &options.home));
    report.took_ms =
        u64::try_from(system.monotonic().saturating_sub(clock).as_millis()).unwrap_or(u64::MAX);
    // What changed is kept with every other change (`devbox log` in the VM, which moi reads),
    // each as it happened.
    keep_new(system, options, &report, &mut kept);
    let _ = system.write(
        &options.state_dir.join("maintain.json"),
        (report.json().to_string() + "\n").as_bytes(),
        0o644,
    );
    report
}
