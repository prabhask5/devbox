//! Looking at a host that is set up: `devbox status` (one screen) and `devbox doctor` (every
//! check, with the fix for each failure). Nothing here changes anything.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::vm::remembered;
use super::{Paths, SetupError, existing_config, existing_secrets, fail, files, read, run};
use crate::incus::{Exec, Incus, Instance};
use crate::system::{Command, System};
use crate::time;

fn fetch(system: &dyn System, url: &str) -> Option<Value> {
    let curl = Command::new("curl", ["--silent", "--show-error", "--max-time", "15", url])
        .timeout(Duration::from_secs(20));
    let output = system.run(&curl).ok()?;
    serde_json::from_slice(&output.stdout).ok()
}

/// Like `fetch`, for the gateway on this host: a local listener accepts or refuses at once, so an
/// address that does not answer within a moment is not this host's, and `status` does not wait on it.
pub(super) fn fetch_local(system: &dyn System, url: &str) -> Option<Value> {
    let curl = Command::new(
        "curl",
        ["--silent", "--show-error", "--connect-timeout", "0.05", "--max-time", "2", url],
    )
    .timeout(Duration::from_secs(5));
    let output = system.run(&curl).ok()?;
    serde_json::from_slice(&output.stdout).ok()
}

/// The gateway's HTTP address on this host, from its listen address: `:8080` and `0.0.0.0:8080`
/// are reached on the loopback.
pub(super) fn local(listen: &str) -> Option<String> {
    let (host, port) = listen.rsplit_once(':')?;
    if port.is_empty() {
        return None;
    }
    let host =
        if host.is_empty() || host == "0.0.0.0" || host == "[::]" { "127.0.0.1" } else { host };
    Some(format!("http://{host}:{port}"))
}

fn not_set_up<T>(paths: &Paths) -> Result<T, SetupError> {
    fail(format!(
        "this host is not set up: {} is missing or not valid. Run `devbox up --domain <your domain>`; `devbox doctor` says what is wrong with a file that is there.",
        paths.config().display()
    ))
}

/// Which host to look at.
#[derive(Clone, Debug, Default)]
pub struct StatusOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
}

/// What `devbox status` shows; serialized, it is what `--json` prints.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(transparent)]
pub struct StatusReport(pub Value);

/// Every check of `devbox doctor`; serialized, it is what `--json` prints.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(transparent)]
pub struct DoctorReport(pub Value);

impl DoctorReport {
    /// Whether no check failed.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.0["ok"] == true
    }
}

/// `devbox status`: the VM, the gateway, routing and health.
///
/// # Errors
///
/// When the host is not set up.
pub fn status(system: &dyn System, options: &StatusOptions) -> Result<StatusReport, SetupError> {
    let paths = &options.paths;
    let Some(config) = existing_config(system, paths) else { return not_set_up(paths) };
    let name = config["instance"].as_str().unwrap_or_default();
    let code_host = config["hosts"]["code"].as_str().unwrap_or_default();
    let incus = Incus::new(system, &paths.incus_socket);
    let instance = incus.instance(name);
    // Asked of Incus and the host only: a sleeping VM is not woken for it.
    let pool = instance.as_ref().ok().and_then(Option::as_ref).map(|found| {
        crate::pool::look(system, &incus, found, config["sleep"]["mode"] == json!("stateful"))
    });
    let vm = match &instance {
        Ok(Some(found)) => {
            json!({"name": name, "state": found.status.to_lowercase(), "memorySaved": found.stateful})
        }
        Ok(None) => json!({"name": name, "state": "missing", "memorySaved": false}),
        Err(error) => {
            json!({"name": name, "state": "unknown", "memorySaved": false, "error": error.to_string()})
        }
    };
    let health = fetch(system, &format!("https://{code_host}/__devbox/health"));
    // The gateway's own state is asked where it listens, on this host: the public path may have
    // something in front of it (Cloudflare Access) that lets only the health through. Health
    // itself is asked publicly, because that is what it reports on.
    let gateway = local(config["gateway"]["listen"].as_str().unwrap_or_default())
        .and_then(|base| fetch_local(system, &format!("{base}/__devbox/status")))
        .or_else(|| fetch(system, &format!("https://{code_host}/__devbox/status")))
        .unwrap_or(Value::Null);
    let routing_file = config["routing"]["file"].as_str().unwrap_or_default();
    let routed = config["routing"]["provider"] != json!("traefik-file")
        || system.exists(Path::new(routing_file));
    let record = remembered(system, paths);
    let user = super::vm_user(&config, &record);
    let dotfiles = config["provision"]["dotfiles"].as_str().or(record["dotfiles"].as_str());
    let running = matches!(&instance, Ok(Some(found)) if found.status == "Running");
    let metrics = config["metrics"]["key"].is_string().then(|| {
        let live = running
            .then(|| super::vm::metrics_state(&Incus::new(system, &paths.incus_socket), name));
        metrics_status(&record["metrics"], live.as_ref())
    });
    let mut report = json!({
        "v": 1,
        "domain": config["domain"],
        "hosts": config["hosts"],
        "vm": {"name": vm["name"], "state": vm["state"], "memorySaved": vm["memorySaved"], "address": config["vm"]["address"], "user": user},
        "gateway": {
            "version": gateway["version"],
            "health": health.as_ref().map_or(json!("unreachable"), |health| health["status"].clone()),
            "problems": health.as_ref().map_or(json!([]), |health| health["problems"].clone()),
            "phase": gateway["phase"],
            "lastStop": gateway["lastStop"],
            "idle": gateway["idle"],
            "ssh": gateway["ssh"],
        },
        "routing": {"provider": config["routing"]["provider"], "file": if routed { json!(routing_file) } else { Value::Null }},
        "sleep": {"idle": config["sleep"]["idle"], "mode": config["sleep"]["mode"]},
        "dotfiles": dotfiles,
        "release": super::update::installed(system, paths),
        "update": super::update::last(system, paths),
        "pool": pool.as_ref().map(crate::pool::Pool::report),
    });
    // Only on a host with a hub's key: without one the report is what it always was.
    if let Some(metrics) = metrics {
        report["metrics"] = metrics;
    }
    // Only while the host shell is on, for the same reason.
    if config["host_shell"].is_object() {
        let mut shell = super::host_shell::status(system, paths, &config);
        shell["open"] = gateway["hostShell"]["open"].clone();
        report["hostShell"] = shell;
    }
    // The dotfiles' agent kits, as the VM last applied them; only in a VM that runs and has
    // kits, so that the report is otherwise what it always was.
    let kits = user
        .as_deref()
        .filter(|_| running)
        .and_then(|user| {
            incus.pull_file(name, &format!("/home/{user}/{}", crate::kits::STATE)).ok()
        })
        .flatten()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .and_then(|state| state["kits"].as_array().cloned())
        .filter(|kits| !kits.is_empty());
    if let Some(kits) = kits {
        report["kits"] = Value::Array(kits);
    }
    Ok(StatusReport(report))
}

/// The metrics agent for `status`: asked in a VM that runs (`live`: `None` inside when it could
/// not be asked), and what `up` last recorded for one that sleeps, which is not woken.
fn metrics_status(record: &Value, live: Option<&Option<Live>>) -> Value {
    let recorded = || record["why"].as_str().map(str::to_owned);
    let (state, version, problem) = match live {
        None => ("asleep", record["version"].as_str().map(str::to_owned), recorded()),
        Some(None) => ("unknown", record["version"].as_str().map(str::to_owned), None),
        Some(Some(live)) => {
            let value = |name: &str| live.get(name).map_or("", String::as_str);
            let version = Some(value("version")).filter(|v| !v.is_empty()).map(str::to_owned);
            let taken = Some(value("taken"))
                .filter(|taken| !taken.is_empty())
                .map(super::vm::metrics_taken);
            if value("unit") != "yes" {
                ("missing", None, taken.or_else(recorded))
            } else if value("active") != "active" {
                ("stopped", version, taken.or_else(recorded))
            } else if crate::metrics::banner_version(value("banner")).is_none() {
                let problem =
                    format!("it runs and does not answer on port {}", crate::metrics::PORT);
                ("silent", version, Some(taken.unwrap_or(problem)))
            } else {
                ("running", version, None)
            }
        }
    };
    json!({
        "port": crate::metrics::PORT,
        "pinned": crate::metrics::VERSION,
        "state": state,
        "version": version,
        "problem": problem,
    })
}

type Live = std::collections::BTreeMap<String, String>;

/// The metrics line of `status`.
fn render_metrics(metrics: &Value) -> String {
    let port = metrics["port"].as_u64().unwrap_or_default();
    let agent = metrics["version"]
        .as_str()
        .map_or_else(|| "Beszel's agent".to_owned(), |version| format!("Beszel's agent {version}"));
    let mut line = match metrics["state"].as_str().unwrap_or_default() {
        "running" => format!("{agent}, running on port {port}"),
        "stopped" => format!("✗ {agent}, not running"),
        "silent" => format!("✗ {agent}"),
        "missing" => "✗ not installed in the VM".to_owned(),
        "asleep" if metrics["version"].is_string() => {
            format!("{agent} when `devbox up` last looked; the VM sleeps")
        }
        "asleep" => "✗ not installed; the VM sleeps".to_owned(),
        _ => format!("{agent}; the VM cannot be asked right now"),
    };
    if let Some(problem) = metrics["problem"].as_str() {
        let _ = write!(line, "\n              ✗ {problem}");
    }
    line
}

/// The storage line of `status`: used and total of the pool under the VM, or that it is not
/// known. Never "fine" for what could not be measured.
fn render_pool(pool: &Value) -> String {
    let size = |key: &str| crate::pool::gib(pool[key].as_u64().unwrap_or(0));
    let place = match (pool["name"].as_str(), pool["driver"].as_str()) {
        (Some(name), Some(driver)) => format!("pool {name}, {driver}"),
        (Some(name), None) => format!("pool {name}"),
        _ => return "unknown: Incus did not say which pool the VM is in".to_owned(),
    };
    let mut line = match pool["known"].as_str() {
        Some("yes") => {
            format!(
                "{} used of {}, {} free",
                size("usedBytes"),
                size("totalBytes"),
                size("freeBytes")
            )
        }
        Some("at-most") => format!(
            "{} used of {}, at most {} free",
            size("usedBytes"),
            size("totalBytes"),
            size("freeBytes")
        ),
        _ => {
            let why = pool["error"].as_str().unwrap_or("Incus does not say how full it is");
            return format!("unknown ({place}): {why}");
        }
    };
    match pool["cap"].as_str() {
        Some("metadata") => line.push_str(": btrfs has no room left for metadata"),
        Some("file") => line.push_str(": the disk under the pool's file has no more"),
        _ => {}
    }
    let _ = write!(line, " ({place})");
    if pool["known"] == json!("at-most") {
        line.push_str("; how much of that btrfs can still write is unknown");
    }
    if pool["sleepFits"] == json!(false) {
        let _ = write!(
            line,
            "\n              ✗ the VM is not put to sleep: its memory ({}) does not fit. `devbox doctor` says what helps",
            size("sleepBytes")
        );
    } else if pool["low"] == json!(true) {
        line.push_str("\n              ✗ nearly full: `devbox doctor` says what helps");
    }
    line
}

/// A status as the one screen people read.
pub(crate) fn render_status(status: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or("?").to_owned();
    let vm = &status["vm"];
    let state = match (vm["state"].as_str().unwrap_or("unknown"), vm["memorySaved"] == true) {
        ("stopped", true) => "asleep, its memory saved".to_owned(),
        ("stopped", false) => "stopped (it will boot fresh)".to_owned(),
        ("missing", _) => "missing: there is no such instance".to_owned(),
        (state, _) => state.to_owned(),
    };
    let gateway = &status["gateway"];
    let mut health = text(&gateway["health"]);
    for problem in gateway["problems"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let _ = write!(health, "\n              ✗ {problem}");
    }
    let mut out = format!("devbox — {}\n\n", text(&status["domain"]));
    let _ = writeln!(out, "  VM          {}: {state}, {}", text(&vm["name"]), text(&vm["address"]));
    let _ = writeln!(out, "  Storage     {}", render_pool(&status["pool"]));
    let version = gateway["version"].as_str().unwrap_or("unknown");
    let _ = writeln!(out, "  Gateway     version {version}");
    let mut release =
        status["release"].as_str().unwrap_or("not installed from a release").to_owned();
    if let (Some(at), Some(message)) =
        (status["update"]["at"].as_i64(), status["update"]["message"].as_str())
    {
        let mark = if status["update"]["ok"] == true { "" } else { "✗ " };
        let _ = write!(release, "; last update {}: {mark}{message}", time::rfc3339(at));
    }
    let _ = writeln!(out, "  Release     {release}");
    let _ = writeln!(out, "  Health      {health}");
    let _ = writeln!(out, "  Editor      https://{}", text(&status["hosts"]["code"]));
    let mut ssh = text(&status["hosts"]["ssh"]);
    // What its SSH server turned away in the last day: it faces the internet.
    let refused = &gateway["ssh"];
    if let (Some(failures), Some(bans)) = (refused["failures"].as_u64(), refused["bans"].as_u64()) {
        let _ = write!(ssh, " ({failures} failed logins, {bans} addresses banned in 24 h");
        match refused["banned"].as_u64() {
            Some(now) if now > 0 => {
                let _ = write!(ssh, "; {now} banned now)");
            }
            _ => ssh.push(')'),
        }
    }
    let _ = writeln!(out, "  SSH         {ssh}");
    let routing = match status["routing"]["file"].as_str() {
        Some(file) if !file.is_empty() => file.to_owned(),
        _ if status["routing"]["provider"] == json!("none") => "left to you".to_owned(),
        _ => "the routing file is missing: run `devbox up`".to_owned(),
    };
    let _ = writeln!(out, "  Routing     {routing}");
    let _ = writeln!(
        out,
        "  Sleeps      after {} idle ({})",
        text(&status["sleep"]["idle"]),
        text(&status["sleep"]["mode"])
    );
    if let Some(awake) = awake(&gateway["idle"], status["sleep"]["mode"] == json!("off")) {
        let _ = writeln!(out, "  Awake       {awake}");
    }
    if let Some(at) = gateway["lastStop"]["at"].as_i64() {
        let _ = writeln!(
            out,
            "  Last sleep  {} ({})",
            time::rfc3339(at / 1000),
            text(&gateway["lastStop"]["reason"])
        );
    }
    if let Some(dotfiles) = status["dotfiles"].as_str() {
        let _ = writeln!(out, "  Dotfiles    {dotfiles}");
    }
    if status["metrics"].is_object() {
        let _ = writeln!(out, "  Metrics     {}", render_metrics(&status["metrics"]));
    }
    if status["hostShell"]["on"] == true {
        let _ = writeln!(
            out,
            "  Host shell  {}",
            render_host_shell(&status["hostShell"], &status["hosts"]["ssh"])
        );
    }
    for (i, kit) in status["kits"].as_array().into_iter().flatten().enumerate() {
        let label = if i == 0 { "Kits" } else { "" };
        let _ = writeln!(out, "  {label:<12}{}", crate::kits::line(kit));
    }
    out
}

/// The host shell's line of `status`: how to reach it, as whom, and the keys that may.
fn render_host_shell(shell: &Value, ssh_host: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or("?").to_owned();
    let keys: Vec<String> = shell["keys"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|key| format!("{} ({})", text(&key["name"]), text(&key["fingerprint"])))
        .collect();
    let mut line = format!(
        "on: ssh {}@{}, as {} on this host",
        super::host_shell::SSH_USER,
        text(ssh_host),
        text(&shell["user"])
    );
    if keys.is_empty() {
        line.push_str("; no key may use it: `devbox ssh keys --host add <public key>`");
    } else {
        let _ = write!(line, "; keys: {}", keys.join(", "));
    }
    if let Some(open) = shell["open"].as_u64().filter(|open| *open > 0) {
        let _ = write!(line, "; {open} open");
    }
    line
}

/// Why a VM that is up is not asleep, from the gateway's idle accounting; `None` when it is not up.
fn awake(idle: &Value, never: bool) -> Option<String> {
    let limit = idle["limitMs"].as_u64()?;
    if let Some(silent) = idle["checkFailedMs"].as_u64().filter(|ms| *ms > 0) {
        return Some(format!(
            "✗ the VM has not said for {} min whether anything runs; it stays awake until it does",
            silent / 60_000
        ));
    }
    let running: Vec<&str> =
        idle["vmBusy"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !running.is_empty() {
        return Some(format!("running: {}", running.join(", ")));
    }
    if never {
        return Some("nothing runs; sleeping is turned off".to_owned());
    }
    let left = limit.saturating_sub(idle["idleMs"].as_u64().unwrap_or(0));
    Some(format!("nothing runs; sleeps in about {} min", left.div_ceil(60_000)))
}

struct Checks(Vec<Value>);

impl Checks {
    fn add(&mut self, id: &str, title: &str, result: Result<String, (String, &str)>) {
        self.0.push(match result {
            Ok(detail) => json!({"id": id, "title": title, "result": "ok", "detail": detail}),
            Err((detail, fix)) => {
                json!({"id": id, "title": title, "result": "fail", "detail": detail, "fix": fix})
            }
        });
    }

    fn skip(&mut self, id: &str, title: &str, why: &str) {
        self.0.push(json!({"id": id, "title": title, "result": "skipped", "detail": why}));
    }

    fn check(
        &mut self,
        id: &str,
        title: &str,
        ok: bool,
        detail: impl Into<String>,
        fix: &'static str,
    ) {
        let detail = detail.into();
        self.add(id, title, if ok { Ok(detail) } else { Err((detail, fix)) });
    }
}

const VM_CHECKS: &str = r#"u="$1"; h=$(getent passwd "$u" | cut -d: -f6); uid=$(id -u "$u")
as() { sudo -u "$u" -H env "XDG_RUNTIME_DIR=/run/user/$uid" "PATH=$h/.local/bin:/usr/local/bin:/usr/bin:/bin" "$@"; }
echo "code_server=$(systemctl is-active "code-server@$u" 2>/dev/null)"
echo "context_timer=$(as systemctl --user is-active devbox-context.timer 2>/dev/null)"
echo "gateway_key=$(grep -s ' devbox-gateway$' "$h/.ssh/authorized_keys" | tail -n 1 | sed 's/^[^ ]* //; s/ devbox-gateway$//')"
echo "host_key=$(cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub 2>/dev/null)"
for a in claude codex opencode; do as sh -c "command -v $a" >/dev/null 2>&1 && echo "agent_$a=yes" || echo "agent_$a=no"; done
as timeout 20 claude auth status >/dev/null 2>&1 && echo "login_claude=yes" || echo "login_claude=no"
as timeout 20 gh auth status >/dev/null 2>&1 && echo "github=yes" || echo "github=no"
as git -C "$h" config user.email >/dev/null 2>&1 && echo "git_author=yes" || echo "git_author=no"
as timeout 20 docker info >/dev/null 2>&1 && echo "docker=yes" || echo "docker=no"
[ -x "$h/.local/bin/playwright-cli" ] && echo "browser=yes" || echo "browser=no"
echo "sync=$(grep -s -- '--- sync done' "$h/.local/state/devbox/sync.log" | tail -n 1 | cut -d' ' -f1)"
echo "context=$(cat "$h/.local/state/devbox/context-last-run" 2>/dev/null)"
if [ -d "$h/dotfiles/.git" ]; then
  echo "dotfiles=$(as git -C "$h/dotfiles" status --porcelain | wc -l | tr -d ' ') $(as git -C "$h/dotfiles" rev-list --count '@{u}..HEAD' 2>/dev/null || echo 0)"
  as env GIT_TERMINAL_PROMPT=0 timeout 20 git -C "$h/dotfiles" fetch --quiet >/dev/null 2>&1
  echo "dotfiles_behind=$(as git -C "$h/dotfiles" rev-list --count 'HEAD..@{u}' 2>/dev/null || echo 0)"
  rules=$(sed -n 's/^ *instructions *= *"\([^"]*\)".*/\1/p' "$h/dotfiles/devbox.toml" 2>/dev/null | head -n 1)
  if [ -n "$rules" ]; then [ -s "$h/dotfiles/$rules" ] && grep -qsxF "@~/dotfiles/$rules" "$h/.claude/CLAUDE.md" && echo "agent_rules=yes" || echo "agent_rules=no"; fi
fi
[ -s "$h/.local/state/devbox/kits.json" ] && echo "kits=$(head -c 65536 "$h/.local/state/devbox/kits.json" | tr -d '\n')"
[ -s "$h/.local/state/devbox/dotfiles-check" ] && echo "dotfiles_check=$(head -n 20 "$h/.local/state/devbox/dotfiles-check" | tr '\n' '\037')"
true
"#;

/// The instance: that it is there, and that it is set up to sleep.
fn instance_checks(incus: &Incus, config: &Value, checks: &mut Checks) -> Option<Instance> {
    let name = config["instance"].as_str().unwrap_or_default();
    let instance = incus.instance(name).ok().flatten();
    match &instance {
        None => checks.check(
            "instance",
            "The VM exists",
            false,
            format!("there is no instance {name}"),
            "run `devbox up`",
        ),
        Some(found) => {
            checks.check(
                "instance",
                "The VM exists",
                found.kind == "virtual-machine",
                format!("{name}, {}", found.status.to_lowercase()),
                "devbox needs a virtual machine, not a container",
            );
            let setting = |key: &str| {
                found.expanded_config.get(key).map_or("(unset)", String::as_str).to_owned()
            };
            checks.check(
                "stateful",
                "Its memory is saved when it sleeps",
                setting("migration.stateful") == "true",
                format!("migration.stateful = {}", setting("migration.stateful")),
                "run `devbox up`",
            );
            checks.check(
                "autostart",
                "It does not start with the host",
                setting("boot.autostart") == "false",
                format!("boot.autostart = {}", setting("boot.autostart")),
                "run `devbox up`: a VM that starts by itself is awake with nobody using it",
            );
            let memory = found
                .expanded_config
                .get("limits.memory")
                .cloned()
                .unwrap_or_else(|| "1GiB".to_owned());
            let root = found
                .expanded_devices
                .values()
                .find(|device| device.get("path").is_some_and(|path| path == "/"));
            let reserved = root
                .and_then(|root| root.get("size.state"))
                .cloned()
                .unwrap_or_else(|| "(unset)".to_owned());
            let pool = root.and_then(|root| root.get("pool")).map_or("default", String::as_str);
            let driver = incus.pool_driver(pool).ok().flatten();
            let disk = root.and_then(|root| root.get("size")).map(String::as_str);
            let state = files::state_size(&memory);
            let needed = files::reserved_size(&memory, disk, driver.as_deref());
            let enough = files::gib(&reserved) >= needed.as_deref().and_then(files::gib);
            let mut detail = format!("size.state = {reserved} for {memory} of memory");
            if let Some(needed) = needed.filter(|needed| state.as_ref() != Some(needed)) {
                let _ = write!(
                    detail,
                    " and a {} disk on btrfs, which needs {needed}: with less, the VM's disk can turn read-only before it is full",
                    disk.unwrap_or("10GiB")
                );
            }
            checks.check(
                "state-size",
                "There is room on disk for its memory",
                enough,
                detail,
                "run `devbox up`",
            );
            // For information: snapshots take room in the pool, and devbox needs none of them.
            if let Ok(snapshots) = incus.snapshots(name) {
                let bytes: u64 = snapshots.iter().filter_map(|snapshot| snapshot.size).sum();
                let tenths = bytes.saturating_mul(10) / (1 << 30);
                let schedule = setting("snapshots.schedule");
                let schedule = if schedule.trim().is_empty() || schedule == "(unset)" {
                    "none scheduled".to_owned()
                } else {
                    format!("scheduled {schedule}")
                };
                checks.add(
                    "snapshots",
                    "Its snapshots",
                    Ok(format!(
                        "{} ({}.{} GiB), {schedule}",
                        snapshots.len(),
                        tenths / 10,
                        tenths % 10
                    )),
                );
            }
            pool_check(incus, config, name, found, checks);
        }
    }
    instance
}

/// The storage pool under the VM. A pool with room adds no line: a host without a problem
/// prints what it always did. One that is nearly full fails, with what uses it and how this
/// kind of pool is enlarged; one that cannot be measured says so.
fn pool_check(incus: &Incus, config: &Value, name: &str, found: &Instance, checks: &mut Checks) {
    const TITLE: &str = "The storage pool has room";
    let saves_memory = config["sleep"]["mode"] == json!("stateful");
    let pool = crate::pool::look(incus.system(), incus, found, saves_memory);
    let gib = crate::pool::gib;
    if pool.low() {
        let mut detail = format!(
            "{}; nearly full: the VM's next sleep saves {} of memory and a day of building may write {}",
            pool.summary(),
            gib(pool.sleep),
            gib(pool.space.build())
        );
        if !pool.space.fits(pool.sleep) {
            detail.push_str("\nthe VM is not put to sleep while its memory does not fit");
        }
        let fix = pool_help(incus, name, &pool);
        checks.add("pool-space", TITLE, Err((detail, &fix)));
    } else if pool.space.known == crate::pool::Known::No {
        checks.skip("pool-space", TITLE, &pool.summary());
    } else if pool.space.known == crate::pool::Known::AtMost {
        checks.add("pool-space", TITLE, Ok(pool.summary()));
    }
}

/// What helps with a pool that is nearly full: its largest snapshots and instances, and how
/// this kind of pool is enlarged.
fn pool_help(incus: &Incus, name: &str, pool: &crate::pool::Pool) -> String {
    use crate::pool::{Cap, gib};
    let largest = |mut sized: Vec<(String, u64)>| {
        sized.retain(|(_, bytes)| *bytes > 0);
        sized.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let named: Vec<String> =
            sized.iter().take(3).map(|(name, bytes)| format!("{name} {}", gib(*bytes))).collect();
        (!named.is_empty()).then(|| named.join(", "))
    };
    let mut lines = Vec::new();
    let snapshots = incus.snapshots(name).unwrap_or_default();
    let sized = snapshots.into_iter().filter_map(|s| Some((s.name, s.size?))).collect();
    match largest(sized) {
        Some(list) => lines.push(format!(
            "the largest snapshots of {name}: {list}; `incus snapshot delete {name} <snapshot>` deletes one"
        )),
        None => lines.push(format!(
            "`incus snapshot list {name}` lists its snapshots, and `incus snapshot delete {name} <snapshot>` deletes one"
        )),
    }
    let instances = incus.disk_usage().unwrap_or_default();
    let sized = instances
        .into_iter()
        .filter(|(_, in_pool, _)| *in_pool == pool.name)
        .filter_map(|(instance, _, bytes)| Some((instance, bytes?)))
        .collect();
    if let Some(list) = largest(sized) {
        lines.push(format!("the largest instances in the pool: {list}"));
    }
    let mount = format!("/var/lib/incus/storage-pools/{}", pool.name);
    if pool.space.cap == Some(Cap::Metadata) {
        lines.push(format!(
            "btrfs has room in its data chunks and none for metadata: `btrfs balance start -dusage=50 {mount}` gives unused chunks back"
        ));
    }
    let in_file = pool.source.as_deref().filter(|source| {
        source.starts_with('/') && !source.starts_with("/dev/") && pool.driver != "dir"
    });
    let larger = (pool.space.total / crate::pool::GIB).saturating_add(20);
    lines.push(match (in_file, pool.driver.as_str()) {
        (Some(file), _) if pool.space.cap == Some(Cap::File) => format!(
            "the pool is the file {file}, and the disk that file is on is what is full: make room on the host's disk"
        ),
        (Some(file), _) => format!(
            "to enlarge it: the pool is the file {file}, and `incus storage set {} size={larger}GiB` grows it, if the disk that file is on has the room",
            pool.name
        ),
        (None, "btrfs") => format!(
            "to enlarge it: `btrfs device add <device> {mount}` adds a disk, or enlarge its partition and run `btrfs filesystem resize max {mount}`"
        ),
        (None, "zfs") => "to enlarge it: `zpool add <zpool> <device>` adds a disk to its zpool, or enlarge the disk and run `zpool online -e <zpool> <device>`".to_owned(),
        (None, "lvm") => "to enlarge it: `vgextend <volume group> <device>` adds a disk, then `lvextend -l +100%FREE <volume group>/<thin pool>`".to_owned(),
        (None, "dir") => "it is a directory on the host's disk: make room there, or enlarge that disk".to_owned(),
        (None, driver) => format!("enlarge it as its driver ({driver}) allows"),
    });
    lines.join("\n")
}

fn host_checks(
    system: &dyn System,
    paths: &Paths,
    checks: &mut Checks,
) -> Option<(Value, Option<Instance>)> {
    let incus = Incus::new(system, &paths.incus_socket);
    match incus.version() {
        Ok(version) => checks.add("incus", "Incus answers", Ok(format!("Incus {version}"))),
        Err(error) => checks.add(
            "incus",
            "Incus answers",
            Err((
                error.to_string(),
                "start Incus (`systemctl start incus`) and check that this user may use its socket",
            )),
        ),
    }
    let config_text = read(system, &paths.config());
    let config = match config_text.as_deref().map(|text| crate::config::host("devbox.toml", text)) {
        Some(Ok(parsed)) => {
            checks.add(
                "config",
                "The host config is valid",
                Ok(paths.config().display().to_string()),
            );
            serde_json::to_value(parsed.value).ok()
        }
        Some(Err(error)) => {
            checks.add(
                "config",
                "The host config is valid",
                Err((
                    error.to_string(),
                    "run `devbox up`: it asks for the settings again and writes the config anew",
                )),
            );
            None
        }
        None => {
            checks.add(
                "config",
                "The host config is valid",
                Err((
                    format!("{} is missing", paths.config().display()),
                    "run `devbox up --domain <your domain>`",
                )),
            );
            None
        }
    };
    let private =
        system.metadata(&paths.secrets()).is_ok_and(|meta| meta.mode.trailing_zeros() >= 6);
    checks.check(
        "secrets",
        "The secrets are valid and private",
        existing_secrets(system, paths).is_some() && private,
        paths.secrets().display().to_string(),
        "run `devbox up` if they are missing; if others can read them, `devbox password wake` writes them again, private to the gateway",
    );
    let config = config?;
    let instance = instance_checks(&incus, &config, checks);
    Some((config, instance))
}

fn public_checks(system: &dyn System, config: &Value, checks: &mut Checks) {
    let (code, ssh) = (
        config["hosts"]["code"].as_str().unwrap_or_default(),
        config["hosts"]["ssh"].as_str().unwrap_or_default(),
    );
    if config["routing"]["provider"] == json!("traefik-file") {
        let file = config["routing"]["file"].as_str().unwrap_or_default();
        let routes = read(system, Path::new(file)).unwrap_or_default();
        checks.check(
            "routing",
            "The editor's host is routed to the gateway",
            files::existing_router(&routes, code).is_some(),
            file,
            "run `devbox up`",
        );
    } else {
        checks.skip(
            "routing",
            "The editor's host is routed to the gateway",
            "routing is left to you",
        );
    }
    for (id, host) in [("dns-code", code), ("dns-ssh", ssh)] {
        let resolved = run(system, "getent", &["hosts", host]).filter(|answer| !answer.is_empty());
        checks.check(
            id,
            &format!("{host} resolves"),
            resolved.is_some(),
            resolved.map_or_else(
                || "no address".to_owned(),
                |answer| answer.split_whitespace().next().unwrap_or_default().to_owned(),
            ),
            "add a DNS record for the host that points at this server, like the one for the editor",
        );
    }
    match fetch(system, &format!("https://{code}/__devbox/health")) {
        Some(health) if health["status"] == json!("ok") => checks.add(
            "health",
            "The gateway is healthy, asked through the public host",
            Ok("ok".to_owned()),
        ),
        Some(health) => {
            let problems: Vec<&str> = health["problems"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            checks.add(
                "health",
                "The gateway is healthy, asked through the public host",
                Err((problems.join("; "), "each problem names its part")),
            );
        }
        None if super::behind_access(system, &format!("https://{code}/__devbox/health")) => checks.add(
            "health",
            "The gateway is healthy, asked through the public host",
            Err((
                format!("https://{code}/__devbox/health is behind Cloudflare Access: its sign-in page answers"),
                "in Cloudflare Zero Trust, add an Access application for the host's /__devbox/health with a Bypass policy (Everyone); the editor stays behind Access",
            )),
        ),
        None => checks.add(
            "health",
            "The gateway is healthy, asked through the public host",
            Err((
                format!("https://{code}/__devbox/health does not answer"),
                "check DNS, Traefik's route and that Traefik reaches the gateway",
            )),
        ),
    }
}

/// This server's address on the internet, as a service out there sees it.
fn public_address(system: &dyn System) -> Option<String> {
    let curl =
        Command::new("curl", ["--silent", "--fail", "--max-time", "10", "https://api.ipify.org"])
            .timeout(Duration::from_secs(15));
    let output = system.run(&curl).ok().filter(crate::system::Output::success)?;
    let address = output.text().trim().to_owned();
    address.parse::<std::net::Ipv4Addr>().is_ok().then_some(address)
}

/// What only the internet sees (ARCHITECTURE.md § Setup): the SSH host's record points at this
/// server's public address, and port 22 there is the gateway (the router forwards it to port
/// 2222), which answers with the host key the owner's computers pin.
fn outside_checks(system: &dyn System, paths: &Paths, config: &Value, checks: &mut Checks) {
    let host = config["hosts"]["ssh"].as_str().unwrap_or_default();
    let title_dns = format!("{host} points at this server's public address");
    let title_ssh = format!("{host} port 22 is the gateway, from the internet");
    let Some(public) = public_address(system) else {
        let why = "this server's public address could not be found (https://api.ipify.org does not answer)";
        checks.skip("dns-public", &title_dns, why);
        checks.skip("ssh-public", &title_ssh, why);
        return;
    };
    let resolved = run(system, "getent", &["hosts", host])
        .and_then(|answer| answer.split_whitespace().next().map(str::to_owned));
    let private = |address: &str| {
        address.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_private() || ip.is_loopback())
    };
    match resolved {
        Some(address) if address == public => checks.add("dns-public", &title_dns, Ok(public.clone())),
        Some(address) if private(&address) => checks.skip(
            "dns-public",
            &title_dns,
            &format!("it is {address} here, from the local network's DNS; from the internet it must be {public}"),
        ),
        Some(address) => checks.add(
            "dns-public",
            &title_dns,
            Err((
                format!("it points at {address}; this server's public address is {public}"),
                "point the record at the public address, DNS only (not proxied), and keep it current with DDNS",
            )),
        ),
        None => checks.add(
            "dns-public",
            &title_dns,
            Err((
                "it has no address".to_owned(),
                "add the DNS record, DNS only (not proxied), for this server's public address",
            )),
        ),
    }
    let ours = read(system, &paths.gateway_ssh().join("host_ed25519_key.pub"))
        .and_then(|line| line.split_whitespace().nth(1).map(str::to_owned));
    let scan = Command::new("ssh-keyscan", ["-T", "10", "-t", "ed25519", "-p", "22", &public])
        .timeout(Duration::from_secs(20));
    let answered = system.run(&scan).ok().and_then(|output| {
        output.text().lines().find_map(|line| {
            let mut words = line.split_whitespace();
            (words.next().is_some() && words.next() == Some("ssh-ed25519"))
                .then(|| words.next().map(str::to_owned))
                .flatten()
        })
    });
    match (answered, ours) {
        (Some(key), Some(ours)) if key == ours => checks.add(
            "ssh-public",
            &title_ssh,
            Ok(format!("{public}:22 answers with the gateway's host key")),
        ),
        (Some(_), _) => checks.add(
            "ssh-public",
            &title_ssh,
            Err((
                format!("{public}:22 answers with another host key than the gateway's"),
                "forward TCP port 22 on the router to this host's port 2222 (the gateway), not to port 22",
            )),
        ),
        (None, _) => checks.skip(
            "ssh-public",
            &title_ssh,
            &format!("{public}:22 does not answer from this server, which is what a router that does not let a host reach its own public address does; check from elsewhere: `ssh devbox` from your computer, off this network"),
        ),
    }
}

/// SSH, as seen from inside the VM: it lets the gateway's own key in, and is the VM the
/// gateway expects.
fn ssh_checks(
    system: &dyn System,
    paths: &Paths,
    config: &Value,
    in_vm: (&str, &str),
    checks: &mut Checks,
) {
    let (gateway_key, host_key) = in_vm;
    let upstream = read(system, &paths.gateway_ssh().join("upstream_ed25519_key.pub"))
        .map(|public| public.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    checks.check(
        "ssh-upstream",
        "The VM lets the gateway's SSH key in",
        !upstream.is_empty() && gateway_key == upstream,
        if gateway_key.is_empty() {
            "the VM has no key of the gateway's"
        } else if gateway_key == upstream {
            "from the bridge only"
        } else {
            "the VM has another key than the gateway's"
        },
        "run `devbox up`: it puts the gateway's key into the VM",
    );
    let recorded = config["vm"]["ssh_host_key"].as_str().unwrap_or_default();
    checks.check(
        "ssh-host-key",
        "The VM's SSH host key is the one the gateway connects to",
        !recorded.is_empty() && host_key == recorded,
        if recorded.is_empty() { "none is recorded" } else if host_key == recorded { "recorded in the host config" } else { "the VM has another host key than the recorded one" },
        "run `devbox up` if the VM was rebuilt: it records the VM's host key again; if it was not, find out why the key changed",
    );
}

/// What an agent needs to take a task to a pull request by itself: the agents, Claude Code's
/// sign-in, GitHub, an author for its commits, and Docker.
fn agent_checks<'a>(
    system: &dyn System,
    config: &Value,
    value: &dyn Fn(&str) -> &'a str,
    checks: &mut Checks,
) {
    let installed: Vec<&str> = config["provision"]["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for agent in installed {
        checks.check(
            &format!("agent-{agent}"),
            &format!("{agent} is installed"),
            value(&format!("agent_{agent}")) == "yes",
            value(&format!("agent_{agent}")),
            "run `devbox up` again",
        );
        if agent == "claude" && value("agent_claude") == "yes" {
            let signed_in = value("login_claude") == "yes";
            checks.check(
                "login-claude",
                "claude is signed in",
                signed_in,
                if signed_in { "yes" } else { "no" },
                "in the VM: `claude auth login`, which shows a link to open on any device",
            );
        }
    }
    let signed_in = value("github") == "yes";
    let shortcoming = crate::github::token(system)
        .filter(|_| signed_in)
        .and_then(|token| crate::github::shortcoming(system, &token));
    checks.add(
        "github",
        "Agents can push and open pull requests on GitHub",
        match (signed_in, shortcoming) {
            (true, None) => Ok("gh is signed in".to_owned()),
            (true, Some(why)) => Err((
                format!("the host's GitHub token is not enough: {why}"),
                "run `devbox up` on a terminal: it asks for a new token and gives it to the VM",
            )),
            (false, _) => Err((
                "gh is not signed in".to_owned(),
                "run `devbox up` on a terminal: it asks for a token when the host has none; or in the VM: `gh auth login --scopes workflow`",
            )),
        },
    );
    checks.check(
        "git-author",
        "Commits have an author",
        value("git_author") == "yes",
        if value("git_author") == "yes" { "set" } else { "git has no user.email" },
        "in the VM: `git config --global user.email <address>`, or put it in your dotfiles' gitconfig",
    );
    checks.check(
        "docker",
        "Docker runs, without sudo",
        value("docker") == "yes",
        value("docker"),
        "run `devbox up` again; in the VM: `sudo systemctl status docker`",
    );
    checks.check(
        "browser",
        "Agents can open and look at web pages",
        value("browser") == "yes",
        if value("browser") == "yes" {
            "playwright-cli is installed"
        } else {
            "playwright-cli is not installed"
        },
        "in the VM: `sudo bash /var/lib/devbox-install/install.sh` shows why it fails",
    );
}

fn vm_checks(
    system: &dyn System,
    paths: &Paths,
    config: &Value,
    instance: Option<&Instance>,
    checks: &mut Checks,
) {
    const TITLES: [(&str, &str, &str); 2] = [
        (
            "code_server",
            "code-server runs",
            "in the VM: `sudo systemctl status code-server@<user>`; `devbox up` installs it again",
        ),
        (
            "context_timer",
            "The developer context is refreshed on a timer",
            "in the VM: `systemctl --user enable --now devbox-context.timer`",
        ),
    ];
    let record = remembered(system, paths);
    let user = super::vm_user(config, &record);
    let (name, user) = (config["instance"].as_str().unwrap_or_default(), user.as_deref());
    let (Some(user), true) = (user, instance.is_some_and(|found| found.status == "Running")) else {
        let why = if user.is_none() {
            "the VM was not provisioned by `devbox up`"
        } else {
            "the VM is asleep: open the editor to wake it, then run `devbox doctor` again"
        };
        checks.skip("vm", "Inside the VM: services, agents, sync, context, dotfiles", why);
        return;
    };
    let exec = Exec {
        command: ["sh", "-c", VM_CHECKS, "sh", user].map(str::to_owned).to_vec(),
        timeout: Some(Duration::from_secs(60)),
        ..Exec::default()
    };
    let Ok(ran) = Incus::new(system, &paths.incus_socket).exec(name, &exec) else {
        checks.skip(
            "vm",
            "Inside the VM: services, agents, sync, context, dotfiles",
            "no program can be run in the VM right now",
        );
        return;
    };
    let found: std::collections::BTreeMap<&str, &str> =
        ran.stdout.lines().filter_map(|line| line.split_once('=')).collect();
    let value = |key: &str| found.get(key).copied().unwrap_or_default();
    for (key, title, fix) in TITLES {
        checks.check(&key.replace('_', "-"), title, value(key) == "active", value(key), fix);
    }
    agent_checks(system, config, &value, checks);
    ssh_checks(system, paths, config, (value("gateway_key"), value("host_key")), checks);
    checks.check(
        "sync",
        "The repositories have been synced",
        !value("sync").is_empty(),
        if value("sync").is_empty() { "never" } else { value("sync") },
        "in the VM: `devbox sync`",
    );
    checks.check(
        "context",
        "The developer context has been written",
        !value("context").is_empty(),
        if value("context").is_empty() { "never" } else { value("context") },
        "in the VM: `devbox context`",
    );
    match value("dotfiles").split_once(' ') {
        Some((changed, unpushed)) => checks.check("dotfiles", "The dotfiles are committed and pushed", changed == "0" && unpushed == "0", format!("{changed} uncommitted file(s), {unpushed} unpushed commit(s)"), "in the VM: commit and push in ~/dotfiles, so a rebuilt devbox starts from the same setup"),
        None => checks.skip("dotfiles", "The dotfiles are committed and pushed", "there are no dotfiles in the VM"),
    }
    let behind = value("dotfiles_behind");
    if !behind.is_empty() {
        checks.check(
            "dotfiles-current",
            "The dotfiles in the VM are the newest",
            behind == "0",
            format!("{behind} commit(s) behind"),
            "in the VM: `devbox sync`, which says why when it cannot update ~/dotfiles",
        );
    }
    if config["metrics"]["key"].is_string() {
        metrics_check(&Incus::new(system, &paths.incus_socket), name, checks);
    }
    kit_checks(value("kits"), checks);
    let problems: Vec<&str> =
        value("dotfiles_check").split('\u{1f}').filter(|p| !p.trim().is_empty()).collect();
    if !problems.is_empty() {
        checks.add(
            "dotfiles-check",
            "The dotfiles are as devbox reads them",
            Err((problems.join("\n"), "in the VM: `devbox dotfiles check` says each problem; fix them in the dotfiles and push")),
        );
    }
    let rules = value("agent_rules");
    if !rules.is_empty() {
        checks.check(
            "agent-rules",
            "Claude Code reads your agent instructions",
            rules == "yes",
            if rules == "yes" {
                "from the dotfiles"
            } else {
                "~/.claude/CLAUDE.md does not name them"
            },
            "run `devbox up --dotfiles <url>`",
        );
    }
}

/// The dotfiles' agent kits as the VM last applied them: one check each, only with kits. A kit
/// that could not be fetched keeps its last copy, which is a warning and never a failure.
fn kit_checks(state: &str, checks: &mut Checks) {
    let Ok(state) = serde_json::from_str::<Value>(state) else { return };
    for kit in state["kits"].as_array().into_iter().flatten() {
        let name = kit["name"].as_str().unwrap_or_default();
        let title = format!("The agent kit {name} is fetched and loaded");
        let line = crate::kits::line(kit);
        match kit["problem"].as_str() {
            None => checks.add("kit", &title, Ok(line)),
            Some(_) => checks.0.push(json!({
                "id": "kit",
                "title": title,
                "result": "warn",
                "detail": line,
                "fix": if kit["version"].is_string() {
                    "nothing at once: its last good copy is used; in the VM, `devbox sync` fetches it again"
                } else {
                    "in the VM: `devbox dotfiles check` says why it cannot be fetched; fix [kits] in the dotfiles' devbox.toml"
                },
            })),
        }
    }
}

/// The metrics agent, on a host with a hub's key: it runs, and answers with the pinned version.
fn metrics_check(incus: &Incus, name: &str, checks: &mut Checks) {
    use crate::metrics::{PORT, VERSION, banner_version};
    let title = format!("The metrics agent runs and answers as version {VERSION}");
    let Some(live) = super::vm::metrics_state(incus, name) else {
        checks.skip("metrics", &title, "no program can be run in the VM right now");
        return;
    };
    let value = |name: &str| live.get(name).map_or("", String::as_str);
    let again = "run `devbox up --metrics-key <the hub's public key>` again: it installs the agent";
    let result = if !value("taken").is_empty() {
        Err((super::vm::metrics_taken(value("taken")), again))
    } else if value("unit") != "yes" {
        Err((
            "it is not installed in the VM".to_owned(),
            "run `devbox up --no-metrics`, then `devbox up --metrics-key <the hub's public key>`: it installs the agent anew",
        ))
    } else if value("version").is_empty() {
        Err((
            "the agent has not been downloaded yet".to_owned(),
            "in the VM: `devbox maintain --force` downloads it again and says why when it cannot",
        ))
    } else if value("active") != "active" {
        Err((
            format!("devbox-metrics.service is {}", value("active")),
            "in the VM: `journalctl -u devbox-metrics` says why",
        ))
    } else {
        match banner_version(value("banner")) {
            Some(VERSION) => Ok(format!("devbox-metrics.service, on port {PORT}")),
            Some(other) => Err((
                format!("it answers as version {other}"),
                "it is brought to this release's version when the VM next sleeps; at once, in the VM: `devbox maintain --force`",
            )),
            None => Err((
                format!("it runs and does not answer on port {PORT}"),
                "in the VM: `journalctl -u devbox-metrics` says why",
            )),
        }
    };
    checks.add("metrics", &title, result);
}

/// Whether the firewall lets in what the gateway needs, as far as the host's manager can tell.
fn firewall_check(system: &dyn System, config: &Value, checks: &mut Checks) {
    let title = "The firewall lets in the gateway's SSH port, and Traefik to the gateway";
    let network =
        config["routing"]["network"].as_str().and_then(|name| super::docker_network(system, name));
    let rule = super::firewall_rule(config, network.as_ref());
    // Asked of the manager `up` used; one of an embedder's is not here to be asked.
    let named = config["firewall"]["manager"].as_str();
    let Some(manager) =
        named.map_or_else(|| Some(crate::firewall::detect(system)), crate::firewall::named)
    else {
        let by = named.unwrap_or_default();
        checks.skip("firewall", title, &format!("the firewall is managed by {by}"));
        return;
    };
    match manager.check(system, &rule) {
        _ if manager.describe() == "none" => {
            checks.skip(
                "firewall",
                title,
                "no firewall manager is used here: the rule is left to you",
            );
        }
        Ok(change) => checks.check(
            "firewall",
            title,
            !change.changed,
            format!("{}: {}", manager.describe(), change.summary),
            "run `devbox up`: it puts the rule in force",
        ),
        Err(error) => checks.skip("firewall", title, &error.to_string()),
    }
}

/// The host shell, while it is on: the host's sshd answers as recorded, it lets the gateway's
/// key in, Rex's server is there for the owner, and some key may use it.
fn host_shell_checks(system: &dyn System, paths: &Paths, config: &Value, checks: &mut Checks) {
    use super::host_shell::{SSH_USER, account, authorized, rex_installed};
    let shell = &config["host_shell"];
    let user = shell["user"].as_str().unwrap_or_default();
    let address = shell["address"].as_str().unwrap_or(super::host_shell::ADDRESS);
    let (host, port) = address.rsplit_once(':').unwrap_or((address, "22"));
    let title =
        format!("This host's sshd answers on {address} with the host key devbox up recorded");
    let pinned = shell["ssh_host_key"].as_str().unwrap_or_default();
    let scan = Command::new("ssh-keyscan", ["-T", "5", "-t", "ed25519", "-p", port, host])
        .timeout(Duration::from_secs(10));
    let answered = system.run(&scan).ok().and_then(|output| {
        output.text().lines().find_map(|line| {
            let key = line.split_whitespace().skip(1).take(2).collect::<Vec<_>>().join(" ");
            key.starts_with("ssh-ed25519 ").then_some(key)
        })
    });
    match answered {
        Some(key) if key == pinned => checks.add("host-shell-sshd", &title, Ok(format!("{address} answers"))),
        Some(_) => checks.add("host-shell-sshd", &title, Err((format!("{address} answers with another host key"), "run `devbox up`: it records this host's key again"))),
        None => checks.add("host-shell-sshd", &title, Err((format!("nothing answers SSH on {address}"), "start OpenSSH's server on this host (`systemctl enable --now ssh`), listening on 127.0.0.1:22"))),
    }
    let Some(account) = account(system, user) else {
        checks.add(
            "host-shell-user",
            &format!("The user {user} is on this host"),
            Err((
                "there is no such user".to_owned(),
                "run `devbox up --host-shell --host-user <your user>`",
            )),
        );
        return;
    };
    let file = account.authorized_keys();
    checks.check(
        "host-shell-key",
        &format!("The gateway's key may log in as {user} on this host"),
        authorized(system, paths, &account),
        if authorized(system, paths, &account) {
            format!("devbox's block in {}", file.display())
        } else {
            format!(
                "devbox's block is not at the top of {}, or not for the gateway's key",
                file.display()
            )
        },
        "run `devbox up --host-shell`: it puts the block back",
    );
    checks.check(
        "host-shell-rex",
        &format!("Rex's server is installed for {user}"),
        rex_installed(system, &account),
        if rex_installed(system, &account) {
            "it starts with the host"
        } else {
            "Rex or its server for this user is not there"
        },
        "run `devbox up --host-shell`: it installs Rex and starts the server",
    );
    let keys = super::ssh::host_keys_listed(system, paths);
    checks.check(
        "host-shell-keys",
        &format!("A key may reach this host as {SSH_USER}@"),
        !keys.is_empty(),
        format!("{} key(s) in {}", keys.len(), paths.host_authorized_keys().display()),
        "add the Rex app's key: `devbox ssh keys --host add '<public key>'`",
    );
}

/// `devbox doctor`: every check, with the fix for each one that fails.
#[must_use]
pub fn doctor(system: &dyn System, options: &StatusOptions) -> DoctorReport {
    let paths = &options.paths;
    let mut checks = Checks(Vec::new());
    if let Some((config, instance)) = host_checks(system, paths, &mut checks) {
        firewall_check(system, &config, &mut checks);
        public_checks(system, &config, &mut checks);
        outside_checks(system, paths, &config, &mut checks);
        if config["host_shell"].is_object() {
            host_shell_checks(system, paths, &config, &mut checks);
        }
        vm_checks(system, paths, &config, instance.as_ref(), &mut checks);
    }
    let ok = !checks.0.iter().any(|check| check["result"] == json!("fail"));
    DoctorReport(json!({"v": 1, "ok": ok, "checks": checks.0}))
}

/// The checks as a list people read: what passed, what failed and how to fix it.
pub(crate) fn render_doctor(report: &Value) -> String {
    let mut out = String::new();
    let mut failed = 0;
    let mut warned = 0;
    for check in report["checks"].as_array().into_iter().flatten() {
        let text = |key: &str| check[key].as_str().unwrap_or_default();
        let mark = match text("result") {
            "ok" => '✓',
            "fail" => '✗',
            "warn" => '!',
            _ => '·',
        };
        let _ = writeln!(
            out,
            "  {mark} {} — {}",
            text("title"),
            text("detail").replace('\n', "\n      ")
        );
        if text("result") == "fail" {
            failed += 1;
        }
        if text("result") == "warn" {
            warned += 1;
        }
        if matches!(text("result"), "fail" | "warn") {
            let _ = writeln!(out, "      fix: {}", text("fix").replace('\n', "\n           "));
        }
    }
    match (failed, warned) {
        (0, 0) => out.push_str("\nEverything checks out.\n"),
        (0, 1) => out.push_str("\nEverything checks out, with 1 warning.\n"),
        (0, n) => {
            let _ = writeln!(out, "\nEverything checks out, with {n} warnings.");
        }
        (failed, _) => match failed {
            1 => out.push_str("\n1 check failed.\n"),
            n => {
                let _ = writeln!(out, "\n{n} checks failed.");
            }
        },
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{awake, json};

    #[test]
    fn a_vm_that_is_up_says_why() {
        let idle = |more: serde_json::Value| {
            let mut idle = json!({"gatewayIdleMs": 0, "idleMs": 0, "limitMs": 900_000});
            for (key, value) in more.as_object().into_iter().flatten() {
                idle[key] = value.clone();
            }
            idle
        };
        for (status, never, expected) in [
            (json!(null), false, None),
            (idle(json!({"vmBusy": ["claude on pts/3"]})), true, Some("running: claude on pts/3")),
            (idle(json!({"idleMs": 270_000})), false, Some("nothing runs; sleeps in about 11 min")),
            (idle(json!({"idleMs": 270_000})), true, Some("nothing runs; sleeping is turned off")),
            (
                idle(json!({"checkFailedMs": 1_200_000, "vmBusy": ["claude on pts/3"]})),
                false,
                Some(
                    "✗ the VM has not said for 20 min whether anything runs; it stays awake until it does",
                ),
            ),
        ] {
            assert_eq!(awake(&status, never).as_deref(), expected, "{status}");
        }
    }
}
