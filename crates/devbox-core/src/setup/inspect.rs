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

/// The gateway's `/__devbox/status` after it asked the VM what runs now (`?fresh=1`), for a
/// command that acts on it: its last check can be a minute old. Asked where it listens on this
/// host; else as [`gateway_status`].
pub(super) fn gateway_status_fresh(system: &dyn System, config: &Value) -> Option<Value> {
    local(config["gateway"]["listen"].as_str().unwrap_or_default())
        .and_then(|base| {
            let url = format!("{base}/__devbox/status?fresh=1");
            // The gateway waits for the VM's answer: seconds, more when it is loaded.
            let curl = Command::new(
                "curl",
                ["--silent", "--show-error", "--connect-timeout", "0.05", "--max-time", "20", &url],
            )
            .timeout(Duration::from_secs(25));
            let output = system.run(&curl).ok()?;
            serde_json::from_slice(&output.stdout).ok()
        })
        .or_else(|| gateway_status(system, config))
}

/// The gateway's `/__devbox/status`, asked where it listens on this host, twice before it gives
/// up. Never the public status: the gateway gives that to anyone with what only the user sees
/// taken out (what runs, the answer to a sleep asked for), and a command that reads it takes "no
/// answer" for "nothing runs".
pub(super) fn gateway_status(system: &dyn System, config: &Value) -> Option<Value> {
    gateway_status_or_why(system, config).ok()
}

/// [`gateway_status`], or why the gateway on this host could not be asked, for people: "the
/// gateway on this host does not answer at 172.19.0.1:8080: …".
pub(super) fn gateway_status_or_why(system: &dyn System, config: &Value) -> Result<Value, String> {
    let listen = config["gateway"]["listen"].as_str().unwrap_or_default();
    let Some(base) = local(listen) else {
        return Err(format!("the gateway's listen address {listen:?} is not one of this server's"));
    };
    let url = format!("{base}/__devbox/status");
    let mut why = String::new();
    for max_time in ["2", "8"] {
        let curl = Command::new(
            "curl",
            // The address is this host's own: a connection is made at once or refused at once.
            ["--silent", "--show-error", "--connect-timeout", "0.05", "--max-time", max_time, &url],
        )
        .timeout(Duration::from_secs(12));
        match system.run(&curl) {
            Ok(output) => {
                if let Ok(status) = serde_json::from_slice(&output.stdout) {
                    return Ok(status);
                }
                let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                why =
                    if said.is_empty() { "its answer is not its status".to_owned() } else { said };
            }
            Err(error) => why = error.to_string(),
        }
    }
    Err(format!(
        "the gateway on this server does not answer at {}: {why}",
        base.trim_start_matches("http://")
    ))
}

fn not_set_up<T>(paths: &Paths) -> Result<T, SetupError> {
    fail(format!(
        "this server is not set up: {} is missing or not valid. On the server, `devbox up` sets it up, asking for the domain and the rest; `devbox doctor` says what is wrong with a file that is there.",
        paths.config().display()
    ))
}

/// Which host to look at.
#[derive(Clone, Debug, Default)]
pub struct StatusOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
}

/// "the VM runs devbox 1.2.0, the host 1.4.0: `devbox up` installs the host's in the VM", when
/// the VM says it runs another devbox than the release on the host; `None`
/// when they are the same, the host runs no release, or the VM did not say.
#[must_use]
pub(crate) fn vm_runs_another(host: Option<&str>, vm: Option<&str>) -> Option<String> {
    let (host, vm) = (host?, vm?);
    (!super::vm::is_release(host, vm)).then(|| {
        format!(
            "the devbox runs devbox {vm}, the server {}: `devbox up` installs the server's in the devbox",
            host.trim_start_matches('v')
        )
    })
}

/// What `devbox status` shows; serialized, it is what `--json` prints.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(transparent)]
pub struct StatusReport(
    pub Value,
    /// The host's time zone, which the times shown for people are in; not in `--json`.
    #[serde(skip)]
    pub crate::zone::Zone,
);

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
#[allow(clippy::too_many_lines)] // one report, part by part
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
    let gateway = gateway_status(system, &config).unwrap_or(Value::Null);
    // The routing file only when devbox routes with one: a host that routes otherwise (moi's own
    // route) may still have the old file's path in its config, which is no longer its route.
    let routing_file = config["routing"]["file"].as_str().unwrap_or_default();
    let file_routes = config["routing"]["provider"] == json!("traefik-file")
        && system.exists(Path::new(routing_file));
    let record = remembered(system, paths);
    let user = super::vm_user(&config, &record);
    let dotfiles = config["provision"]["dotfiles"].as_str().or(record["dotfiles"].as_str());
    let running = matches!(&instance, Ok(Some(found)) if found.status == "Running");
    let metrics = config["metrics"]["key"].is_string().then(|| {
        let live = running
            .then(|| super::vm::metrics_state(&Incus::new(system, &paths.incus_socket), name));
        metrics_status(&record["metrics"], live.as_ref())
    });
    // The devbox the VM says it runs, read from it while it is awake (one release's
    // could otherwise run there under another's name, with nothing saying so).
    let vm_devbox = user
        .as_deref()
        // A VM given a build from a directory (`--binaries`) runs that, as asked.
        .filter(|_| running && record["release"].as_str().is_some_and(|name| name.starts_with('v')))
        .and_then(|user| super::vm::runs(&Incus::new(system, &paths.incus_socket), name, user));
    let now = system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let mut report = json!({
        "v": 1,
        "now": now,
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
        "routing": routing_of(&config, file_routes.then_some(routing_file), super::files::embedder(system, paths).as_deref()),
        "sleep": {"idle": config["sleep"]["idle"], "mode": config["sleep"]["mode"]},
        "dotfiles": dotfiles,
        "release": super::update::installed(system, paths),
        "update": super::update::last(system, paths),
        "pool": pool.as_ref().map(crate::pool::Pool::report),
    });
    // How often the VM slept in the last day, and about how much that wrote: each sleep writes its
    // memory to the disk, an SSD on most servers. As much as the gateway measured of the last save;
    // until it has, all of the memory, which is the most one writes.
    let slept = super::sleep::slept_in_a_day(system, paths);
    let per_sleep = if config["sleep"]["mode"] == json!("stateful") {
        gateway["lastStop"]["wrote"]
            .as_u64()
            .unwrap_or_else(|| pool.as_ref().map_or(0, |pool| pool.sleep))
    } else {
        0
    };
    report["sleeps"] = json!({"day": slept, "bytesWritten": slept * per_sleep});
    // The longer idle time of a day whose sleeps wrote a lot, from the gateway, which counts them.
    if let Some(longer) = gateway["sleepWrites"]["longerIdleMs"].as_u64() {
        report["sleeps"]["longerIdleMs"] = json!(longer);
        report["sleeps"]["today"] = gateway["sleepWrites"]["bytes"].clone();
    }
    // The drive they are written to, where it says how worn it is.
    if let Some(drive) = pool.as_ref().and_then(|pool| super::drive::under(system, pool)) {
        let pace = super::drive::pace(system, paths, &drive, now);
        report["drive"] = json!({
            "name": drive.name, "wornPercent": drive.worn, "bytesWritten": drive.written,
            "yearsLeft": pace.map(|pace| (pace.years * 10.0).round() / 10.0),
            "line": super::drive::line(&drive, pace),
        });
    }
    if let Some(runs) = vm_devbox {
        report["vm"]["devbox"] = json!(runs);
    }
    if let Some(size) = super::resize::pending(system, paths) {
        report["vm"]["nextSize"] = json!(size.words());
    }
    // What keeps the VM awake, or when it sleeps: the line `status` prints, and its facts. While
    // a sleep is under way, that, never a countdown that has ended.
    let zone = crate::zone::Zone::load(system);
    if let Some(going) = super::sleep::going(&gateway) {
        // The warning, which the step's words name, or the sleep under way.
        report["awake"] = json!({"text": going, "goingToSleep": gateway["lifecycle"] != "warning"});
    } else if let Some(text) = awake(
        &gateway["idle"],
        config["sleep"]["mode"] == json!("off"),
        &zone,
        gateway["serverNow"].as_i64(),
    ) {
        report["awake"] = json!({
            "text": super::sleep::with_kept_awake(&text, &gateway, &zone),
            "sleepsAt": gateway["idle"]["sleepsAt"],
            "lastActivity": gateway["idle"]["lastActivity"],
            "running": gateway["idle"]["vmBusy"].as_array().cloned().unwrap_or_default(),
            "agents": gateway["idle"]["agents"].as_array().cloned().unwrap_or_default(),
        });
    }
    // The VM's state in the word every place uses, from a gateway that says it.
    if gateway["state"].is_string() {
        report["gateway"]["state"] = gateway["state"].clone();
    }
    // The state of the sleep's lifecycle (ARCHITECTURE.md § Sleep and wake), from a gateway that
    // says it: awake, counting down, warning, maintenance, last look, saving, asleep or waking.
    if gateway["lifecycle"].is_string() {
        report["gateway"]["lifecycle"] = gateway["lifecycle"].clone();
    }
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
    vm_files(&mut report, user.as_deref().filter(|_| running).map(|user| (&incus, name, user)));
    Ok(StatusReport(report, crate::zone::Zone::load(system)))
}

/// What of the dotfiles waits for `up`, what a sync kept from `~/dotfiles`, and hook entries
/// that run a file that is gone, as the VM last wrote them: only when there are some, and only of
/// a VM that runs (`vm`: Incus, the instance, the user).
fn vm_files(report: &mut Value, vm: Option<(&Incus, &str, &str)>) {
    let lines_of = |file: &str| -> Vec<Value> {
        vm.and_then(|(incus, name, user)| {
            incus.pull_file(name, &format!("/home/{user}/{file}")).ok()
        })
        .flatten()
        .map(|data| {
            String::from_utf8_lossy(&data)
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| json!(line))
                .collect()
        })
        .unwrap_or_default()
    };
    let waiting = lines_of(crate::dotfiles::WAITING);
    if !waiting.is_empty() {
        report["dotfilesWaiting"] = Value::Array(waiting);
    }
    // What a sync kept from `~/dotfiles` before it made it the default branch again.
    let kept: Vec<Value> = lines_of(crate::dotfiles::KEPT)
        .iter()
        .filter_map(Value::as_str)
        .flat_map(crate::dotfiles::kept_lines)
        .map(Value::from)
        .collect();
    if !kept.is_empty() {
        report["dotfilesKept"] = Value::Array(kept);
    }
    let broken = lines_of(crate::agents::BROKEN_HOOKS);
    if !broken.is_empty() {
        report["brokenHooks"] = Value::Array(broken);
    }
}

/// `status`'s routing: how the editor's host reaches the gateway; `file` when devbox's routing file
/// is that, `by` when a program that embeds devbox keeps the route (`moi`).
fn routing_of(config: &Value, file: Option<&str>, embedder: Option<&str>) -> Value {
    let mut routing = json!({"provider": config["routing"]["provider"], "file": file});
    if config["routing"]["provider"] == json!("none")
        && let Some(by) = embedder
    {
        routing["by"] = json!(by);
    }
    routing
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
        "missing" => "✗ not installed in the devbox".to_owned(),
        "asleep" if metrics["version"].is_string() => {
            format!("{agent} when `devbox up` last looked; the devbox sleeps")
        }
        "asleep" => "✗ not installed; the devbox sleeps".to_owned(),
        _ => format!("{agent}; the devbox cannot be asked right now"),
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
        _ => return "unknown: Incus did not say which pool the devbox's VM is in".to_owned(),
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
            "\n              ✗ the devbox is not put to sleep: its memory ({}) does not fit. `devbox doctor` says what helps",
            size("sleepBytes")
        );
    } else if pool["low"] == json!(true) {
        line.push_str("\n              ✗ nearly full: `devbox doctor` says what helps");
    }
    line
}

/// The dotfiles in `status`, with what of them waits for the server, and hook entries that run a
/// file that is gone.
fn dotfiles_lines(status: &Value, zone: &crate::zone::Zone, out: &mut String) {
    let strings = |key: &str| -> Vec<&str> {
        status[key].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
    };
    if let Some(dotfiles) = status["dotfiles"].as_str() {
        let _ = writeln!(out, "  Dotfiles    {dotfiles}");
        let waiting = strings("dotfilesWaiting");
        if !waiting.is_empty() {
            let _ = writeln!(
                out,
                "              ✗ waits for the server: {}; `devbox up --dotfiles {dotfiles}` applies it",
                waiting.join("; ")
            );
        }
        if let Some(line) =
            crate::dotfiles::kept_summary(&strings("dotfilesKept"), zone, now_of(status))
        {
            let _ = writeln!(out, "              {line}");
        }
    }
    let broken = strings("brokenHooks");
    for (i, line) in broken.iter().enumerate() {
        let label = if i == 0 { "Hooks" } else { "" };
        let _ = writeln!(out, "  {label:<12}✗ {line}");
    }
    if !broken.is_empty() {
        let _ = writeln!(
            out,
            "              in the devbox, `devbox agents --remove-broken-hooks` takes them out (`devbox doctor --fix` asks first)"
        );
    }
}

/// A status as the one screen people read.
/// The SSH host, with what its SSH server turned away in the last day (it faces the internet), and
/// how many of the day's bans could be the user's.
fn ssh_line(host: String, gateway: &Value) -> String {
    let mut ssh = host;
    let refused = &gateway["ssh"];
    if let (Some(failures), Some(bans)) = (refused["failures"].as_u64(), refused["bans"].as_u64()) {
        let _ = write!(
            ssh,
            " ({failures} failed login{}, {bans} address{} banned in 24 h",
            if failures == 1 { "" } else { "s" },
            if bans == 1 { "" } else { "es" }
        );
        // Of them, those that could be the user's; the rest are scanners on the internet.
        match refused["yoursBans"].as_u64() {
            Some(_) if bans == 0 => {}
            Some(0) => ssh.push_str(", none of them ever yours"),
            Some(yours) => {
                let _ = write!(ssh, ", {yours} of them maybe yours");
            }
            None => {}
        }
        match refused["banned"].as_u64() {
            Some(now) if now > 0 => {
                let _ = write!(ssh, "; {now} banned now)");
            }
            _ => ssh.push(')'),
        }
    }
    ssh
}

/// The moment a report was made, Unix seconds: what "today" is for its times.
fn now_of(status: &Value) -> i64 {
    status["now"].as_i64().unwrap_or(0)
}

#[allow(clippy::too_many_lines)] // one screen, line by line
pub(crate) fn render_status(status: &Value, zone: &crate::zone::Zone) -> String {
    let text = |value: &Value| value.as_str().unwrap_or("?").to_owned();
    let vm = &status["vm"];
    let gateway = &status["gateway"];
    let since = gateway["lastStop"]["at"].as_i64().map_or(String::new(), |at| {
        let by = if gateway["lastStop"]["by"] == "you" { ", put to sleep by you" } else { "" };
        format!(" since {}{by}", zone.clock(at / 1000))
    });
    let state = match (vm["state"].as_str().unwrap_or("unknown"), vm["memorySaved"] == true) {
        ("stopped", true) => format!("asleep{since}, its memory saved"),
        ("stopped", false) => "stopped (it will boot fresh)".to_owned(),
        ("missing", _) => "missing: there is no such instance".to_owned(),
        (state, _) => state.to_owned(),
    };
    let mut health = text(&gateway["health"]);
    for problem in gateway["problems"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let _ = write!(health, "\n              ✗ {problem}");
    }
    let mut out = format!("devbox — {}\n\n", text(&status["domain"]));
    // The instance is named only when it is not the `devbox` everyone has.
    let named = match vm["name"].as_str() {
        None | Some("devbox") => String::new(),
        Some(name) => format!("{name}, "),
    };
    let _ = writeln!(out, "  VM          {named}{state}, {}", text(&vm["address"]));
    if let Some(size) = vm["nextSize"].as_str() {
        let _ = writeln!(
            out,
            "              its next sleep shuts it down for a new size: {size} (`devbox up` with the size it has takes that back)"
        );
    }
    let _ = writeln!(out, "  Storage     {}", render_pool(&status["pool"]));
    if let (Some(total), Some(free)) =
        (gateway["vmDisk"]["total"].as_u64(), gateway["vmDisk"]["free"].as_u64())
    {
        let mut line = crate::sessions::disk_line(total, free);
        if let Some(at) = gateway["vmDisk"]["at"].as_i64() {
            let when = zone.near(at / 1000, now_of(status));
            if vm["state"] == "running" {
                let _ = write!(line, " (the devbox said at {when})");
            } else {
                // Asleep: what it was when last seen awake.
                let _ = write!(line, " (when last seen awake, {when})");
            }
        }
        let _ = writeln!(out, "  Its disk    {line}");
    }
    let version = gateway["version"].as_str().unwrap_or("unknown");
    let _ = writeln!(out, "  Gateway     version {version}");
    let mut release =
        status["release"].as_str().unwrap_or("not installed from a release").to_owned();
    if let (Some(at), Some(message)) =
        (status["update"]["at"].as_i64(), status["update"]["message"].as_str())
    {
        let mark = if status["update"]["ok"] == true { "" } else { "✗ " };
        let _ = write!(release, "; last update {}: {mark}{message}", zone.near(at, now_of(status)));
    }
    let _ = writeln!(out, "  Release     {release}");
    if let Some(differs) = vm_runs_another(status["release"].as_str(), vm["devbox"].as_str()) {
        let _ = writeln!(out, "              ✗ {differs}");
    }
    let _ = writeln!(out, "  Health      {health}");
    let _ = writeln!(out, "  Editor      https://{}", text(&status["hosts"]["code"]));
    let ssh = ssh_line(text(&status["hosts"]["ssh"]), gateway);
    let _ = writeln!(out, "  SSH         {ssh}");
    if let Some(at) = crate::router::reached(gateway) {
        let _ =
            writeln!(out, "              reached from the internet at {}", zone.stamp(at / 1000));
    }
    for ban in super::ssh::bans_in(gateway).unwrap_or_default().into_iter().filter(|ban| ban.yours)
    {
        let _ = writeln!(
            out,
            "              banned: {} — `devbox ssh unban {}` lifts it",
            ban.sentence(zone),
            ban.address
        );
    }
    let routing = match (status["routing"]["file"].as_str(), status["routing"]["by"].as_str()) {
        (Some(file), _) if !file.is_empty() => file.to_owned(),
        (_, Some(by)) => format!("{by}'s route"),
        _ if status["routing"]["provider"] == json!("none") => "left to you".to_owned(),
        _ => "the routing file is missing: run `devbox up`".to_owned(),
    };
    let _ = writeln!(out, "  Routing     {routing}");
    let _ = writeln!(out, "  Sleeps      {}", sleeps_line(status));
    if let Some(line) = status["drive"]["line"].as_str() {
        let _ = writeln!(out, "  Drive       {line}");
    }
    if let Some(awake) = status["awake"]["text"].as_str() {
        let _ = writeln!(out, "  Awake       {awake}");
    }
    leftover_lines(gateway, zone, &mut out);
    if let Some(at) = gateway["lastStop"]["at"].as_i64() {
        let _ = writeln!(
            out,
            "  Last sleep  {} ({})",
            zone.near(at / 1000, now_of(status)),
            text(&gateway["lastStop"]["reason"])
        );
    }
    dotfiles_lines(status, zone, &mut out);
    if status["metrics"].is_object() {
        let _ = writeln!(out, "  Metrics     {}", render_metrics(&status["metrics"]));
    }
    if status["hostShell"]["on"] == true {
        let _ = writeln!(
            out,
            "  Server      {}",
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
        "its own shell is on: ssh {}@{}, as {} on this server",
        super::host_shell::SSH_USER,
        text(ssh_host),
        text(&shell["user"])
    );
    if keys.is_empty() {
        line.push_str("; no key may use it: on the server, `devbox up --host-shell` asks for the Rex app's key");
    } else {
        let _ = write!(line, "; keys: {}", keys.join(", "));
    }
    if let Some(open) = shell["open"].as_u64().filter(|open| *open > 0) {
        let _ = write!(line, "; {open} open");
    }
    line
}

/// Why a VM that is up is not asleep, from the gateway's idle accounting; `None` when it is not up.
/// `now_ms` is the gateway's own time (`serverNow`): when it sleeps and in how long are both from
/// its `sleepsAt`, so that "in N min" counts the floor after a wake as "at" does.
pub(super) fn awake(
    idle: &Value,
    never: bool,
    zone: &crate::zone::Zone,
    now_ms: Option<i64>,
) -> Option<String> {
    let limit = idle["limitMs"].as_u64()?;
    if let Some(silent) = idle["checkFailedMs"].as_u64().filter(|ms| *ms > 0) {
        return Some(format!(
            "✗ the devbox has not said for {}m whether anything runs; it stays awake until it does",
            silent / 60_000
        ));
    }
    let found: Vec<&str> =
        idle["vmBusy"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    // Agents waiting for the user, from a gateway that tells them apart.
    let waiting: Vec<String> = idle["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|agent| agent["state"] == "waiting")
        .map(|agent| {
            let since = agent["waitingSince"]
                .as_i64()
                .map_or(String::new(), |at| format!(" since {}", zone.clock(at / 1000)));
            format!("{} on {}{since}", text_of(&agent["name"]), text_of(&agent["terminal"]))
        })
        .collect();
    let waiting = if waiting.is_empty() {
        String::new()
    } else {
        format!("; waiting for you, which does not keep it awake: {}", waiting.join(", "))
    };
    // One state for each agent: its own word is newer than the VM's last look at what runs, so
    // one that waits is not also running. And each cause once.
    let waits: Vec<String> = idle["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|agent| agent["state"] == "waiting")
        .map(|agent| format!("{} on {}", text_of(&agent["name"]), text_of(&agent["terminal"])))
        .collect();
    let mut running: Vec<&str> = Vec::new();
    for entry in found {
        if !running.contains(&entry) && !waits.iter().any(|agent| agent == entry) {
            running.push(entry);
        }
    }
    if !running.is_empty() {
        // An agent at work says why: what its hooks said, what it printed, what it runs.
        let running: Vec<String> = running
            .iter()
            .map(|entry| {
                let why = idle["agents"].as_array().into_iter().flatten().find_map(|agent| {
                    let named =
                        format!("{} on {}", text_of(&agent["name"]), text_of(&agent["terminal"]));
                    (named == *entry && agent["state"] != "waiting")
                        .then(|| agent["why"].as_str())
                        .flatten()
                });
                why.map_or_else(|| (*entry).to_owned(), |why| format!("{entry} ({why})"))
            })
            .collect();
        let after = if never {
            String::new()
        } else {
            format!("; it sleeps {}m after that stops", limit.div_ceil(60_000))
        };
        return Some(format!("running: {}{after}{waiting}", running.join(", ")));
    }
    if never {
        return Some(format!("nothing runs; sleeping is turned off{waiting}"));
    }
    let left = limit.saturating_sub(idle["idleMs"].as_u64().unwrap_or(0));
    let Some(at) = idle["sleepsAt"].as_i64() else {
        return Some(format!("nothing runs; sleeps in about {}m", left.div_ceil(60_000)));
    };
    // A gateway that says when, and what last restarted its countdown.
    let minutes = now_ms.map_or(left, |now| u64::try_from(at - now).unwrap_or(0)).div_ceil(60_000);
    let after_wake = idle["afterWakeMs"].as_u64().map(|ms| ms / 60_000);
    let mut line =
        format!("nothing: {}", crate::zone::sleeps_at_after(zone, at / 1000, minutes, after_wake));
    let last = &idle["lastActivity"];
    if let (Some(at), Some(detail)) = (last["at"].as_i64(), last["detail"].as_str()) {
        let _ = write!(line, "; last activity {}, {detail}", zone.clock(at / 1000));
    }
    line.push_str(&waiting);
    Some(line)
}

/// `status`'s Sleeps line: after how long, how, and the last day's sleeps.
fn sleeps_line(status: &Value) -> String {
    // The mode's names are the config's (`stateful`, `shutdown`, `off`); the line says what
    // each does.
    let how = match status["sleep"]["mode"].as_str() {
        Some("stateful") => "its memory is saved",
        Some("shutdown") => "it shuts down, and starts fresh at the wake",
        Some("off") => "turned off: it never sleeps by itself",
        _ => text_of(&status["sleep"]["mode"]),
    };
    format!(
        "after {} idle ({how}){}",
        text_of(&status["sleep"]["idle"]),
        sleeps_today(&status["sleeps"])
    )
}

/// The VM's sleeps of the last day, as `status` adds them to its Sleeps line: how many, about how
/// much they wrote, and a warning past [`SLEEP_WRITES_WARN`].
fn sleeps_today(sleeps: &Value) -> String {
    let day = sleeps["day"].as_u64().unwrap_or(0);
    if day == 0 {
        return String::new();
    }
    let bytes = sleeps["bytesWritten"].as_u64().unwrap_or(0);
    let mut line = format!("; {day} in the last day");
    if bytes > 0 {
        let _ = write!(line, ", about {} written", crate::pool::gib(bytes));
    }
    if let Some(ms) = sleeps["longerIdleMs"].as_u64() {
        let _ = write!(
            line,
            "; {} of it today, so until midnight it sleeps after {}m idle",
            crate::pool::gib(sleeps["today"].as_u64().unwrap_or(0)),
            ms / 60_000
        );
    }
    if bytes > SLEEP_WRITES_WARN {
        let _ = write!(
            line,
            " — ⚠ more than {} a day: each sleep writes the devbox's memory to the disk; a longer `--idle` writes less",
            crate::pool::gib(SLEEP_WRITES_WARN)
        );
    }
    line
}

/// What the sleeps of a day may write before `status` warns: an SSD wears with what is written.
pub const SLEEP_WRITES_WARN: u64 = 100 * 1024 * 1024 * 1024;

/// A closed terminal's programs that stop at a time, before they do: a line each in `status`.
fn leftover_lines(gateway: &Value, zone: &crate::zone::Zone, out: &mut String) {
    for left in gateway["idle"]["leftovers"].as_array().into_iter().flatten() {
        let at = |key: &str| zone.clock(left[key].as_i64().unwrap_or_default());
        let _ = writeln!(
            out,
            "  Leftover    {} (from a Rex terminal closed at {}) stops at {}; in the devbox, `devbox awake keep {}` keeps it",
            text_of(&left["name"]),
            at("closed_at"),
            at("stops_at"),
            text_of(&left["id"])
        );
    }
}

fn text_of(value: &Value) -> &str {
    value.as_str().unwrap_or("?")
}

/// What fixes a failed check: words for people, naming where and what to type with every value
/// filled in, and, when devbox can do it itself, the command `devbox doctor --fix` runs.
#[derive(Clone, Debug)]
struct Fix {
    text: String,
    run: Option<Run>,
}

/// A command that fixes a check: where it runs, what it is, and whether it loses nothing and
/// needs no decision (`safe`), so that `devbox doctor --fix` runs it without asking.
#[derive(Clone, Debug)]
struct Run {
    place: Place,
    command: String,
    safe: bool,
}

/// Where a fix runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// On the server, as root.
    Server,
    /// In the VM, as the VM user.
    Vm,
    /// In the VM, as root (the command as shown starts with `sudo`).
    VmRoot,
}

impl Place {
    const fn name(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Vm => "vm",
            Self::VmRoot => "vm-root",
        }
    }
}

impl Fix {
    /// Words only: what a person does, which devbox cannot.
    fn say(text: impl Into<String>) -> Self {
        Self { text: text.into(), run: None }
    }

    /// `command`, to be typed `where`, said as "on the server: `…`" or "in the VM: `…`", with
    /// `more` after it; devbox can run it itself.
    fn run(place: Place, command: impl Into<String>, safe: bool, more: &str) -> Self {
        let command = command.into();
        let at = if place == Place::Server { "on the server" } else { "in the devbox" };
        let text = if more.is_empty() {
            format!("{at}: `{command}`")
        } else {
            format!("{at}: `{command}` {more}")
        };
        Self { text, run: Some(Run { place, command, safe }) }
    }

    /// `devbox up` on the server, with `args`: what it changes is shown and asked about first.
    fn up(args: &str, more: &str) -> Self {
        let command =
            if args.is_empty() { "devbox up".to_owned() } else { format!("devbox up {args}") };
        Self::run(Place::Server, command, false, more)
    }
}

impl From<&str> for Fix {
    fn from(text: &str) -> Self {
        Self::say(text)
    }
}

impl From<String> for Fix {
    fn from(text: String) -> Self {
        Self::say(text)
    }
}

struct Checks(Vec<Value>);

impl Checks {
    fn add(&mut self, id: &str, title: &str, result: Result<String, (String, Fix)>) {
        self.0.push(match result {
            Ok(detail) => json!({"id": id, "title": title, "result": "ok", "detail": detail}),
            Err((detail, fix)) => failed(id, title, "fail", &detail, &fix),
        });
    }

    /// A problem that fails nothing: the warning `!`.
    fn warn(&mut self, id: &str, title: &str, detail: &str, fix: &Fix) {
        self.0.push(failed(id, title, "warn", detail, fix));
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
        fix: impl Into<Fix>,
    ) {
        let detail = detail.into();
        self.add(id, title, if ok { Ok(detail) } else { Err((detail, fix.into())) });
    }
}

/// A check that failed or warns, with its fix; `run` only when devbox can run it.
fn failed(id: &str, title: &str, result: &str, detail: &str, fix: &Fix) -> Value {
    let mut check =
        json!({"id": id, "title": title, "result": result, "detail": detail, "fix": fix.text});
    if let Some(run) = &fix.run {
        check["run"] = json!({"where": run.place.name(), "command": run.command, "safe": run.safe});
    }
    check
}

const VM_CHECKS: &str = r#"u="$1"; h=$(getent passwd "$u" | cut -d: -f6); uid=$(id -u "$u")
as() { sudo -u "$u" -H env "XDG_RUNTIME_DIR=/run/user/$uid" "PATH=$h/.local/bin:/usr/local/bin:/usr/bin:/bin" "$@"; }
echo "code_server=$(systemctl is-active "code-server@$u" 2>/dev/null)"
echo "context_timer=$(as systemctl --user is-active devbox-context.timer 2>/dev/null)"
echo "gateway_key=$(grep -s ' devbox-gateway$' "$h/.ssh/authorized_keys" | tail -n 1 | sed 's/^[^ ]* //; s/ devbox-gateway$//')"
echo "host_key=$(cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub 2>/dev/null)"
for a in __AGENTS__; do
  if v=$(as timeout 20 sh -c "$a --version" 2>/dev/null); then echo "agent_$a=yes"; echo "version_$a=$(printf '%s\n' "$v" | head -n 1)"
  elif as sh -c "command -v $a" >/dev/null 2>&1; then echo "agent_$a=there, but \`$a --version\` does not run"
  else echo "agent_$a=no"; fi
done
as timeout 20 claude auth status >/dev/null 2>&1 && echo "login_claude=yes" || echo "login_claude=no"
as timeout 20 gh auth status >/dev/null 2>&1 && echo "github=yes" || echo "github=no"
as git -C "$h" config user.email >/dev/null 2>&1 && echo "git_author=yes" || echo "git_author=no"
as timeout 20 docker info >/dev/null 2>&1 && echo "docker=yes" || echo "docker=no"
[ -x "$h/.local/bin/playwright-cli" ] && echo "browser=yes" || echo "browser=no"
echo "devbox=$(as timeout 20 devbox --version 2>/dev/null | head -n 1)"
echo "sync=$(grep -s -- '--- sync done' "$h/.local/state/devbox/sync.log" | tail -n 1 | cut -d' ' -f1)"
echo "context=$(cat "$h/.local/state/devbox/context-last-run" 2>/dev/null)"
if [ -d "$h/dotfiles/.git" ]; then
  as env GIT_TERMINAL_PROMPT=0 timeout 20 git -C "$h/dotfiles" fetch --quiet >/dev/null 2>&1
  d=$(as git -C "$h/dotfiles" symbolic-ref --quiet --short refs/remotes/origin/HEAD 2>/dev/null | sed 's#^origin/##')
  b=$(as git -C "$h/dotfiles" symbolic-ref --quiet --short HEAD 2>/dev/null)
  ab=$(as git -C "$h/dotfiles" rev-list --left-right --count "HEAD...refs/remotes/origin/${d:-main}" 2>/dev/null | tr '\t' ' ')
  # The file the editor's settings are linked to is written by the editor: named apart, not counted.
  e=$(readlink -f "$h/.local/share/code-server/User/settings.json" 2>/dev/null)
  case "$e" in "$h/dotfiles/"*) e=${e#"$h/dotfiles/"} ;; *) e= ;; esac
  f=$(as git -C "$h/dotfiles" -c core.quotePath=false status --porcelain --ignored --untracked-files=all 2>/dev/null | grep -v -e __pycache__ -e '\.pyc$' -e node_modules/.cache -e .pytest_cache -e .mypy_cache -e .ruff_cache | cut -c4-)
  if [ -n "$e" ] && printf '%s\n' "$f" | grep -qxF -- "$e"; then
    echo "dotfiles_editor=$e"
    f=$(printf '%s\n' "$f" | grep -vxF -- "$e")
  fi
  n=$(printf '%s' "$f" | grep -c .)
  echo "dotfiles_mirror=${d:-?} ${b:-?} ${ab:-? ?} $n"
  [ "$n" -gt 0 ] && echo "dotfiles_files=$(printf '%s\n' "$f" | head -n 10 | tr '\n' '\037')"
  rules=$(sed -n 's/^ *instructions *= *"\([^"]*\)".*/\1/p' "$h/dotfiles/devbox.toml" 2>/dev/null | head -n 1)
  l=
  if [ -n "$rules" ] && [ ! -s "$h/dotfiles/$rules" ]; then l="missing "; rules=; fi
  # The context's summary, where devbox writes it (dotfiles.rs, `context_home`).
  t() { sed -n '/^\[context\]/,/^\[/s/^ *'"$1"' *= *"\([^"]*\)".*/\1/p' "$h/dotfiles/devbox.toml" 2>/dev/null | head -n 1; }
  c=$(t dir); c="${c:-context}/summary.md"
  if [ -n "$(t branch)" ]; then c=".local/share/devbox/context-branch/$c"; else c="dotfiles/$c"; fi
  grep -qs '[^[:space:]]' "$h/$c" || c=
  has() { grep -qsF -- "$3" "$h/$2" || l="$l$1 "; }
  if [ -n "$rules" ]; then
    has "claude:rules" .claude/CLAUDE.md "@~/dotfiles/$rules"
    has "codex:rules" .codex/AGENTS.md "$(grep -m 1 '[^[:space:]]' "$h/dotfiles/$rules")"
    has "opencode:rules" .config/opencode/opencode.json "~/dotfiles/$rules"
  fi
  if [ -n "$c" ]; then
    has "claude:context" .claude/CLAUDE.md "@~/$c"
    has "codex:context" .codex/AGENTS.md "~/$c"
    has "opencode:context" .config/opencode/opencode.json "~/$c"
  fi
  if [ -n "$l" ]; then echo "agent_rules=$l"; elif [ -n "$rules$c" ]; then echo "agent_rules=yes"; fi
fi
[ -s "$h/.local/state/devbox/kits.json" ] && echo "kits=$(head -c 65536 "$h/.local/state/devbox/kits.json" | tr -d '\n')"
[ -s "$h/.local/state/devbox/dotfiles-check" ] && echo "dotfiles_check=$(head -n 20 "$h/.local/state/devbox/dotfiles-check" | tr '\n' '\037')"
[ -s "$h/.local/state/devbox/dotfiles-waiting" ] && echo "dotfiles_waiting=$(head -n 20 "$h/.local/state/devbox/dotfiles-waiting" | tr '\n' '\037')"
[ -s "$h/.local/state/devbox/broken-hooks" ] && echo "broken_hooks=$(head -n 20 "$h/.local/state/devbox/broken-hooks" | tr '\n' '\037')"
echo "failed_units=$(systemctl list-units --state=failed --plain --no-legend 2>/dev/null | awk '{print $1}' | head -n 20 | tr '\n' ' ')"
echo "failed_user_units=$(as systemctl --user list-units --state=failed --plain --no-legend 2>/dev/null | awk '{print $1}' | head -n 20 | tr '\n' ' ')"
true
"#;

/// The instance: that it is there, and that it is set up to sleep.
fn instance_checks(incus: &Incus, config: &Value, checks: &mut Checks) -> Option<Instance> {
    let name = config["instance"].as_str().unwrap_or_default();
    let instance = incus.instance(name).ok().flatten();
    match &instance {
        None => checks.check(
            "instance",
            "The devbox's VM exists",
            false,
            format!("there is no instance {name}"),
            Fix::up("", "creates it"),
        ),
        Some(found) => {
            checks.check(
                "instance",
                "The devbox's VM exists",
                found.kind == "virtual-machine",
                format!("{name}, {}", found.status.to_lowercase()),
                format!("devbox needs a virtual machine, not a container: on the server, `devbox up --instance {name}-vm` creates one of devbox's beside it"),
            );
            let setting = |key: &str| {
                found.expanded_config.get(key).map_or("(unset)", String::as_str).to_owned()
            };
            checks.check(
                "stateful",
                "Its memory is saved when it sleeps",
                setting("migration.stateful") == "true",
                format!("migration.stateful = {}", setting("migration.stateful")),
                Fix::up("", "sets it; it asks before it restarts the devbox"),
            );
            checks.check(
                "autostart",
                "It does not start with the server",
                setting("boot.autostart") == "false",
                format!("boot.autostart = {}", setting("boot.autostart")),
                Fix::up(
                    "",
                    "turns it off: a devbox that starts by itself is awake with nobody using it",
                ),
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
                    " and a {} disk on btrfs, which needs {needed}: with less, the devbox's disk can turn read-only before it is full",
                    disk.unwrap_or("10GiB")
                );
            }
            checks.check(
                "state-size",
                "There is room on disk for its memory",
                enough,
                detail,
                Fix::up("", "reserves it; it asks before it restarts the devbox"),
            );
            // For information: snapshots take room in the pool. devbox takes none and deletes
            // none.
            if let Ok(snapshots) = incus.snapshots(name) {
                let schedule = setting("snapshots.schedule");
                let schedule = if schedule.trim().is_empty() || schedule == "(unset)" {
                    "none scheduled".to_owned()
                } else {
                    format!("scheduled {schedule}, not by devbox")
                };
                checks.add("snapshots", "Its snapshots", Ok(snapshot_words(&snapshots, &schedule)));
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
            "{}; nearly full: the devbox's next sleep saves {} of memory and a day of building may write {}",
            pool.summary(),
            gib(pool.sleep),
            gib(pool.space.build())
        );
        if !pool.space.fits(pool.sleep) {
            detail.push_str("\nthe devbox is not put to sleep while its memory does not fit");
        }
        let fix = pool_help(incus, name, &pool);
        checks.add("pool-space", TITLE, Err((detail, fix)));
    } else if pool.space.known == crate::pool::Known::No {
        checks.skip("pool-space", TITLE, &pool.summary());
    } else if pool.space.known == crate::pool::Known::AtMost {
        checks.add("pool-space", TITLE, Ok(pool.summary()));
    }
}

/// What helps with a pool that is nearly full: its largest snapshots and instances, and how
/// this kind of pool is enlarged.
fn pool_help(incus: &Incus, name: &str, pool: &crate::pool::Pool) -> Fix {
    use crate::pool::{Cap, gib};
    let largest = |mut sized: Vec<(String, u64)>| {
        sized.retain(|(_, bytes)| *bytes > 0);
        sized.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let named: Vec<String> =
            sized.iter().take(3).map(|(name, bytes)| format!("{name} {}", gib(*bytes))).collect();
        (!named.is_empty()).then(|| named.join(", "))
    };
    let mut lines = Vec::new();
    let snapshots = snapshots_of(incus, name);
    if let Some(list) = largest(sized_list(&snapshots)) {
        lines.push(format!(
            "the largest snapshots of {name} that devbox did not take: {list}; they are whoever took them, and devbox never deletes them"
        ));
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
    let balance = format!("btrfs balance start -dusage=50 {mount}");
    if pool.space.cap == Some(Cap::Metadata) {
        lines.push(format!(
            "btrfs has room in its data chunks and none for metadata: on the server, `{balance}` gives unused chunks back (it reads and writes for a while; nothing is lost)"
        ));
    }
    let in_file = pool.source.as_deref().filter(|source| {
        source.starts_with('/') && !source.starts_with("/dev/") && pool.driver != "dir"
    });
    let larger = (pool.space.total / crate::pool::GIB).saturating_add(20);
    lines.push(match (in_file, pool.driver.as_str()) {
        (Some(file), _) if pool.space.cap == Some(Cap::File) => format!(
            "the pool is the file {file}, and the disk that file is on is what is full: make room on the server's disk"
        ),
        (Some(file), _) => format!(
            "to enlarge it: the pool is the file {file}, and on the server `incus storage set {} size={larger}GiB` grows it, if the disk that file is on has the room",
            pool.name
        ),
        (None, "btrfs") => format!(
            "to enlarge it, with a new disk in the server (`lsblk` lists the disks; say it is /dev/sdb): `btrfs device add /dev/sdb {mount}`; or, after enlarging the pool's partition, `btrfs filesystem resize max {mount}`"
        ),
        (None, "zfs") => format!(
            "to enlarge it, with a new disk in the server (`lsblk` lists the disks; say it is /dev/sdb): `zpool add {0} /dev/sdb`, where {0} is the zpool `zpool list` names",
            pool.source.as_deref().unwrap_or(&pool.name)
        ),
        (None, "lvm") => format!(
            "to enlarge it, with a new disk in the server (`lsblk` lists the disks; say it is /dev/sdb): `vgextend {0} /dev/sdb`, then `lvextend -l +100%FREE {0}/IncusThinPool`, where {0} is the volume group `vgs` names",
            pool.source.as_deref().unwrap_or(&pool.name)
        ),
        (None, "dir") => "it is a directory on the server's disk: make room there (`du -xh / --max-depth=2 | sort -h | tail` shows what takes it), or enlarge that disk".to_owned(),
        (None, driver) => format!("enlarge it as its driver ({driver}) allows"),
    });
    let text = lines.join("\n");
    // Giving unused chunks back loses nothing, and takes a while: devbox asks first.
    if pool.space.cap == Some(Cap::Metadata) {
        let mut fix = Fix::run(Place::Server, balance, false, "");
        fix.text = text;
        fix
    } else {
        Fix::say(text)
    }
}

fn snapshots_of(incus: &Incus, name: &str) -> Vec<crate::incus::Snapshot> {
    incus.snapshots(name).unwrap_or_default()
}

fn sized_list(snapshots: &[crate::incus::Snapshot]) -> Vec<(String, u64)> {
    snapshots.iter().filter_map(|s| Some((s.name.clone(), s.size?))).collect()
}

/// What `doctor` says of the VM's snapshots: devbox takes none, so each is somebody else's,
/// which devbox leaves alone.
fn snapshot_words(snapshots: &[crate::incus::Snapshot], schedule: &str) -> String {
    if snapshots.is_empty() {
        return format!("none, {schedule}");
    }
    let known: Option<u64> = snapshots.iter().map(|s| s.size).sum();
    let size = known.map_or_else(|| "size not known".to_owned(), crate::pool::gib);
    format!(
        "{} not devbox's ({size}): somebody else's, which devbox never deletes; {schedule}",
        snapshots.len()
    )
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
                Fix::run(Place::Server, "systemctl start incus", true, "starts it"),
            )),
        ),
    }
    let config_text = read(system, &paths.config());
    let config = match config_text.as_deref().map(|text| crate::config::host("devbox.toml", text)) {
        Some(Ok(parsed)) => {
            checks.add(
                "config",
                "The server's config is valid",
                Ok(paths.config().display().to_string()),
            );
            serde_json::to_value(parsed.value).ok()
        }
        Some(Err(error)) => {
            checks.add(
                "config",
                "The server's config is valid",
                Err((
                    error.to_string(),
                    Fix::up("", "asks for the settings again and writes the config anew"),
                )),
            );
            None
        }
        None => {
            checks.add(
                "config",
                "The server's config is valid",
                Err((
                    format!("{} is missing", paths.config().display()),
                    Fix::up("", "sets this server up, asking for the domain and the rest"),
                )),
            );
            None
        }
    };
    let private =
        system.metadata(&paths.secrets()).is_ok_and(|meta| meta.mode.trailing_zeros() >= 6);
    let valid = existing_secrets(system, paths).is_some();
    let secrets = paths.secrets().display().to_string();
    let fix = if valid {
        // Only the gateway, which owns the file, reads it.
        Fix::run(
            Place::Server,
            format!("chmod 600 {secrets}"),
            true,
            "makes it private to the gateway again",
        )
    } else {
        Fix::up("", "writes them; it asks for the wake password")
    };
    checks.check("secrets", "The secrets are valid and private", valid && private, secrets, fix);
    let config = config?;
    let instance = instance_checks(&incus, &config, checks);
    if let Some(found) = &instance {
        disk_check(system, &incus, &config, found, checks);
        drive_check(system, (&config, paths), &incus, found, checks);
    }
    Some((config, instance))
}

/// The server's drive, when it wears out within five years at the rate it is written: with what
/// the devbox's sleeps have to do with it. One that lasts longer adds no line.
fn drive_check(
    system: &dyn System,
    (config, paths): (&Value, &Paths),
    incus: &Incus,
    instance: &Instance,
    checks: &mut Checks,
) {
    let saves = config["sleep"]["mode"] == json!("stateful");
    let pool = crate::pool::look(system, incus, instance, saves);
    let Some(drive) = super::drive::under(system, &pool) else { return };
    let now = super::ssh::unix_now(system);
    let Some(pace) = super::drive::pace(system, paths, &drive, now)
        .filter(|pace| pace.years < super::drive::SOON)
    else {
        return;
    };
    let memory = instance.expanded_config.get("limits.memory").and_then(|m| crate::pool::bytes(m));
    let each = if saves { memory.unwrap_or(0) } else { 0 };
    let sleeps = super::sleep::slept_in_a_day(system, paths) * each;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let (a_day, much) = (pace.bytes_a_day as u64, sleeps as f64 > pace.bytes_a_day / 5.0);
    let detail = format!(
        "{}; about {} is written to it a day, and the devbox's sleeps wrote about {} in the last day",
        super::drive::line(&drive, Some(pace)),
        crate::pool::gib(a_day),
        crate::pool::gib(sleeps)
    );
    let idle = config["sleep"]["idle"].as_str().unwrap_or_default();
    let twice = crate::config::duration(idle).map(|idle| idle.as_secs() * 2 / 60);
    let fix = match twice.filter(|_| much) {
        Some(minutes) => Fix::up(
            &format!("--idle {minutes}m"),
            "makes it sleep less often: each sleep writes its memory to the drive",
        ),
        None => Fix::say(
            "the devbox's sleeps are a small part of that: on the server, `sudo iotop --only --accumulated` shows what writes. Plan for another drive, and see that the backups work",
        ),
    };
    checks.add("drive", "The server's drive lasts", Err((detail, fix)));
}

/// The devbox's own disk, when it is nearly full after the cleanup did what it may: the size that
/// would do, when the server has the room. A disk with room adds no line.
fn disk_check(
    system: &dyn System,
    incus: &Incus,
    config: &Value,
    instance: &Instance,
    checks: &mut Checks,
) {
    let gateway = gateway_status(system, config).unwrap_or(Value::Null);
    let (Some(total), Some(free)) =
        (gateway["vmDisk"]["total"].as_u64(), gateway["vmDisk"]["free"].as_u64())
    else {
        return;
    };
    if crate::sessions::disk_problem(total, free).is_none() {
        return;
    }
    let fix = match super::resize::larger_disk(system, incus, instance) {
        Some(gib) => Fix::up(
            &format!("--disk {gib}GiB"),
            "makes it larger, which this server has the room for; it asks whether the devbox restarts for that now or gets it at its next sleep",
        ),
        None => Fix::say(
            "this server's disk has no room for a larger one: `devbox clean` in the devbox shows what takes the room there",
        ),
    };
    checks.add(
        "vm-disk",
        "The devbox's disk has room",
        Err((crate::sessions::disk_line(total, free), fix)),
    );
}

#[allow(clippy::too_many_lines)] // the checks of the public side, in the order doctor shows them
fn public_checks(
    system: &dyn System,
    (config, paths): (&Value, &Paths),
    public: Option<&str>,
    checks: &mut Checks,
) {
    let (code, ssh) = (
        config["hosts"]["code"].as_str().unwrap_or_default(),
        config["hosts"]["ssh"].as_str().unwrap_or_default(),
    );
    let by = super::files::embedder(system, paths);
    // When the program that embeds devbox (moi) routes the editor's host itself,
    // the route is its, and devbox's own file beside it is an extra one, named.
    let theirs = |file: &str| -> Option<String> {
        let dir = Path::new(file).parent()?;
        system.read_dir(dir).ok()?.into_iter().find_map(|name| {
            let path = dir.join(&name);
            let text = read(system, &path)?;
            (path != Path::new(file)
                && !text.starts_with(files::ROUTES_MARK)
                && files::existing_router(&text, code).is_some())
            .then(|| path.display().to_string())
        })
    };
    if config["routing"]["provider"] == json!("traefik-file") {
        let file = config["routing"]["file"].as_str().unwrap_or_default();
        let routes = read(system, Path::new(file)).unwrap_or_default();
        match (by.as_deref(), theirs(file)) {
            (Some(by), Some(other)) => checks.check(
                "routing",
                "The editor's host is routed to the gateway",
                false,
                format!("the route is {by}'s, in {other}; devbox's {file} routes it too, an extra one Traefik must choose between"),
                Fix::up("--routing none", &format!("takes devbox's {file} out and leaves the route to {by}")),
            ),
            _ => checks.check(
                "routing",
                "The editor's host is routed to the gateway",
                files::existing_router(&routes, code).is_some(),
                file,
                Fix::up("", "writes the route"),
            ),
        }
    } else if let Some((by, file)) =
        by.as_deref().zip(config["routing"]["file"].as_str().filter(|file| {
            read(system, Path::new(file)).is_some_and(|text| text.starts_with(files::ROUTES_MARK))
        }))
    {
        checks.check(
            "routing",
            "The editor's host is routed to the gateway",
            false,
            format!("the route is {by}'s; devbox's own {file} routes it too, an extra one Traefik must choose between"),
            Fix::up("--routing none", &format!("takes devbox's {file} out and leaves the route to {by}")),
        );
    } else {
        checks.skip(
            "routing",
            "The editor's host is routed to the gateway",
            &by.map_or_else(
                || "routing is left to you".to_owned(),
                |by| format!("the route is {by}'s, which checks it"),
            ),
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
            record_fix(host, public),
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
                Err((problems.join("; "), Fix::say("each problem names its part; `devbox status` on the server shows them too"))),
            );
        }
        None if super::behind_access(system, &format!("https://{code}/__devbox/health")) => checks.add(
            "health",
            "The gateway is healthy, asked through the public host",
            Err((
                format!("https://{code}/__devbox/health is behind Cloudflare Access: its sign-in page answers"),
                Fix::say(format!("in Cloudflare Zero Trust, Access, Applications: add a self-hosted application for {code} with the path __devbox/health, and give it a policy with the action Bypass for Everyone; the editor stays behind Access")),
            )),
        ),
        None => checks.add(
            "health",
            "The gateway is healthy, asked through the public host",
            Err((
                format!("https://{code}/__devbox/health does not answer"),
                Fix::say(format!(
                    "the checks above say whether {code} resolves and is routed; on the server, `curl {}/__devbox/health` answers when the gateway runs, and then Traefik does not reach it",
                    local(config["gateway"]["listen"].as_str().unwrap_or_default()).unwrap_or_else(|| "http://127.0.0.1:8080".to_owned())
                )),
            )),
        ),
    }
}

/// What to add at the DNS provider for `host`, with the address when it is known.
fn record_fix(host: &str, public: Option<&str>) -> Fix {
    Fix::say(record_words(host, public))
}

/// What to add at the DNS provider for `host`, in words.
pub(super) fn record_words(host: &str, public: Option<&str>) -> String {
    match public {
        Some(address) => format!(
            "at your DNS provider: an A record for {host} with the address {address}, DNS only (not proxied); if that address changes, a DDNS updater keeps the record current"
        ),
        None => format!(
            "at your DNS provider: an A record for {host} with this server's public address (https://api.ipify.org, opened on the server's network, shows it), DNS only (not proxied)"
        ),
    }
}

/// This server's address on its own network, where the router forwards to: the source address of
/// its route to the internet.
pub(super) fn lan_address(system: &dyn System) -> Option<String> {
    let route =
        Command::new("ip", ["-4", "route", "get", "1.1.1.1"]).timeout(Duration::from_secs(5));
    let output = system.run(&route).ok().filter(crate::system::Output::success)?;
    let text = output.text();
    let mut words = text.split_whitespace();
    words.find(|word| *word == "src")?;
    let address = words.next()?.to_owned();
    address.parse::<std::net::Ipv4Addr>().is_ok().then_some(address)
}

/// What the router is told to forward (`crate::router`).
pub(super) fn forward_words(lan: Option<&str>, port: &str) -> String {
    crate::router::forward(lan, port)
}

/// This server's address on the internet, as a service out there sees it.
pub(super) fn public_address(system: &dyn System) -> Option<String> {
    let curl =
        Command::new("curl", ["--silent", "--fail", "--max-time", "10", "https://api.ipify.org"])
            .timeout(Duration::from_secs(15));
    let output = system.run(&curl).ok().filter(crate::system::Output::success)?;
    let address = output.text().trim().to_owned();
    address.parse::<std::net::Ipv4Addr>().is_ok().then_some(address)
}

/// What only the internet sees (ARCHITECTURE.md § Setup): the SSH host's record points at this
/// server's public address, and port 22 there is the gateway (the router forwards it to port
/// 2222), which answers with the host key the user's computers pin.
fn outside_checks(
    system: &dyn System,
    paths: &Paths,
    config: &Value,
    public: Option<&str>,
    checks: &mut Checks,
) {
    let host = config["hosts"]["ssh"].as_str().unwrap_or_default();
    let title_dns = format!("{host} points at this server's public address");
    let title_ssh = format!("{host} port 22 is the gateway, from the internet");
    let Some(public) = public.map(str::to_owned) else {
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
                Fix::say(format!("at your DNS provider: change the A record for {host} to {public}, DNS only (not proxied); if that address changes, a DDNS updater keeps the record current")),
            )),
        ),
        None => checks.add(
            "dns-public",
            &title_dns,
            Err(("it has no address".to_owned(), record_fix(host, Some(&public)))),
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
                Fix::say(format!(
                    "{}, not to port 22",
                    forward_words(lan_address(system).as_deref(), &gateway_port(config))
                )),
            )),
        ),
        (None, _) => match gateway_status(system, config).as_ref().and_then(crate::router::reached) {
            // A connection from the internet reached the gateway: the router forwards the port.
            Some(at) => checks.add(
                "ssh-public",
                &title_ssh,
                Ok(format!("a connection from the internet reached the gateway at {}; {public}:22 does not answer from this server, which is what a router that does not let a server reach its own public address does", crate::zone::Zone::load(system).stamp(at / 1000))),
            ),
            None => checks.skip(
                "ssh-public",
                &title_ssh,
                &format!("{public}:22 does not answer from this server, which is what a router that does not let a server reach its own public address does, and no connection from the internet has reached the gateway since it started; check from elsewhere: `ssh-keyscan -p 22 {host}` on a computer off this network (a phone's hotspot) prints the gateway's key. {}", capital(&crate::router::shared_address(Some(&public)))),
            ),
        },
    }
}

/// The gateway's SSH port on this server, from its listen address.
fn gateway_port(config: &Value) -> String {
    config["gateway"]["ssh_listen"]
        .as_str()
        .and_then(|listen| listen.rsplit_once(':').map(|(_, port)| port.to_owned()))
        .unwrap_or_else(|| "2222".to_owned())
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
        "The devbox lets the gateway's SSH key in",
        !upstream.is_empty() && gateway_key == upstream,
        if gateway_key.is_empty() {
            "the devbox has no key of the gateway's"
        } else if gateway_key == upstream {
            "from the bridge only"
        } else {
            "the devbox has another key than the gateway's"
        },
        Fix::up("", "puts the gateway's key into the devbox"),
    );
    let recorded = config["vm"]["ssh_host_key"].as_str().unwrap_or_default();
    checks.check(
        "ssh-host-key",
        "The devbox's SSH host key is the one the gateway connects to",
        !recorded.is_empty() && host_key == recorded,
        if recorded.is_empty() { "none is recorded" } else if host_key == recorded { "recorded in the server's config" } else { "the devbox has another host key than the recorded one" },
        Fix::up("", "records the devbox's host key again, which is right when the devbox was rebuilt; if it was not, find out first why its key changed (`journalctl -u ssh` in the devbox)"),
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
        // It runs: `<agent> --version` answered, with the version it said.
        let runs = value(&format!("agent_{agent}")) == "yes";
        let version = value(&format!("version_{agent}"));
        let found = match (runs, version.is_empty()) {
            (true, false) => format!("yes, {version}"),
            _ => value(&format!("agent_{agent}")).to_owned(),
        };
        checks.check(
            &format!("agent-{agent}"),
            &format!("{agent} runs"),
            runs,
            &found,
            Fix::up("", "puts it back, and only it"),
        );
        if agent == "claude" && value("agent_claude") == "yes" {
            let signed_in = value("login_claude") == "yes";
            checks.check(
                "login-claude",
                "claude is signed in",
                signed_in,
                if signed_in { "yes" } else { "no" },
                "in the devbox: `claude auth login`, which shows a link to open on any device",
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
                format!("the server's GitHub token is not enough: {why}"),
                Fix::up("", "asks for a new token and gives it to the devbox"),
            )),
            (false, _) => Err((
                "gh is not signed in".to_owned(),
                Fix::up(
                    "",
                    "asks for a token when the server has none, and gives it to the devbox",
                ),
            )),
        },
    );
    checks.check(
        "git-author",
        "Commits have an author",
        value("git_author") == "yes",
        if value("git_author") == "yes" { "set" } else { "git has no user.email" },
        if signed_in {
            Fix::run(
                Place::Vm,
                r#"git config --global user.email "$(gh api user --jq '"\(.id)+\(.login)@users.noreply.github.com"')""#,
                true,
                "gives your commits the address GitHub keeps for them, as `devbox up` does; a user.email in your dotfiles' gitconfig wins over it",
            )
        } else {
            Fix::say("sign gh in first (the check above); then `devbox doctor --fix` gives your commits the address GitHub keeps for them")
        },
    );
    checks.check(
        "docker",
        "Docker runs, without sudo",
        value("docker") == "yes",
        value("docker"),
        Fix::run(Place::VmRoot, "sudo systemctl restart docker", false, "starts it again (containers that run stop for a moment); `sudo systemctl status docker` says why it stopped"),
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
        Fix::run(
            Place::VmRoot,
            "sudo bash /var/lib/devbox-install/install.sh",
            false,
            "installs it again and shows why when it fails (a few minutes)",
        ),
    );
}

#[allow(clippy::too_many_lines)] // one check after the other, each a few lines
fn vm_checks(
    system: &dyn System,
    paths: &Paths,
    config: &Value,
    instance: Option<&Instance>,
    checks: &mut Checks,
) {
    let record = remembered(system, paths);
    let user = super::vm_user(config, &record);
    let (name, user) = (config["instance"].as_str().unwrap_or_default(), user.as_deref());
    let (Some(user), true) = (user, instance.is_some_and(|found| found.status == "Running")) else {
        let why = if user.is_none() {
            "the devbox was not provisioned by `devbox up`"
        } else {
            "the devbox is asleep: open the editor to wake it, then run `devbox doctor` again"
        };
        checks.skip("vm", "Inside the devbox: services, agents, sync, context, dotfiles", why);
        return;
    };
    let exec = Exec {
        // The agents from the one list of them (`crate::agents::AGENTS`).
        command: [
            "sh",
            "-c",
            &VM_CHECKS.replace("__AGENTS__", &crate::agents::programs().join(" ")),
            "sh",
            user,
        ]
        .map(str::to_owned)
        .to_vec(),
        timeout: Some(Duration::from_secs(60)),
        ..Exec::default()
    };
    let Ok(ran) = Incus::new(system, &paths.incus_socket).exec(name, &exec) else {
        checks.skip(
            "vm",
            "Inside the devbox: services, agents, sync, context, dotfiles",
            "no program can be run in the devbox right now",
        );
        return;
    };
    let found: std::collections::BTreeMap<&str, &str> =
        ran.stdout.lines().filter_map(|line| line.split_once('=')).collect();
    let value = |key: &str| found.get(key).copied().unwrap_or_default();
    checks.check(
        "code-server",
        "code-server runs",
        value("code_server") == "active",
        value("code_server"),
        Fix::run(
            Place::VmRoot,
            format!("sudo systemctl restart code-server@{user}"),
            true,
            &format!(
                "starts it again; `sudo systemctl status code-server@{user}` says why it stopped"
            ),
        ),
    );
    checks.check(
        "context-timer",
        "The developer context is refreshed on a timer",
        value("context_timer") == "active",
        value("context_timer"),
        Fix::run(Place::Vm, "systemctl --user enable --now devbox-context.timer", true, ""),
    );
    agent_checks(system, config, &value, checks);
    ssh_checks(system, paths, config, (value("gateway_key"), value("host_key")), checks);
    // The VM says when, in RFC 3339; shown local, with the zone.
    let zone = crate::zone::Zone::load(system);
    let now = system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let when = |key: &str| {
        if value(key).is_empty() { "never".to_owned() } else { zone.localize(value(key), now) }
    };
    // The devbox the VM runs is the host's release, asked of the VM's own.
    let released = record["release"].as_str().is_some_and(|name| name.starts_with('v'));
    if let Some(release) = super::update::installed(system, paths).filter(|_| released) {
        let said = super::vm::said_version(value("devbox"));
        let differs = vm_runs_another(Some(&release), said.as_deref());
        checks.check(
            "vm-devbox",
            "The devbox runs the release of devbox this server runs",
            said.is_some() && differs.is_none(),
            match (&said, &differs) {
                (None, _) => "devbox in the devbox did not say which version it is".to_owned(),
                (Some(_), Some(differs)) => {
                    differs.split_once(": ").map_or(differs.as_str(), |(what, _)| what).to_owned()
                }
                (Some(said), None) => format!("devbox {said}"),
            },
            Fix::run(
                Place::Server,
                "devbox up",
                false,
                "installs the server's release in the devbox; the gateway does the same when the devbox next wakes",
            ),
        );
    }
    checks.check(
        "sync",
        "The repositories have been synced",
        !value("sync").is_empty(),
        when("sync"),
        Fix::run(Place::Vm, "devbox sync", true, "updates them and keeps every local change"),
    );
    checks.check(
        "context",
        "The developer context has been written",
        !value("context").is_empty(),
        when("context"),
        Fix::run(Place::Vm, "devbox context", true, "writes it"),
    );
    let title = "~/dotfiles is the dotfiles repository's default branch";
    if value("dotfiles_mirror").is_empty() {
        checks.skip("dotfiles", title, "there are no dotfiles in the devbox");
    } else {
        let (ok, detail) = mirror_state(
            value("dotfiles_mirror"),
            value("dotfiles_files"),
            value("dotfiles_editor"),
        );
        let fix = Fix::run(
            Place::Vm,
            "devbox sync",
            true,
            "makes it the default branch as on GitHub; what is not on GitHub is kept first, and `devbox status` names where",
        );
        checks.check("dotfiles", title, ok, detail, fix);
    }
    if let Some(key) = config["metrics"]["key"].as_str() {
        metrics_check(&Incus::new(system, &paths.incus_socket), name, key, checks);
    }
    kit_checks(value("kits"), checks);
    dotfiles_checks(config, &record, &found, checks);
}

/// Whether `~/dotfiles` is its repository's default branch as on GitHub, from the VM's
/// `<default> <branch> <ahead> <behind> <files>`, and what it is otherwise. `names` are the first
/// of those files, which are the user's; `editor` is the file the editor's settings are linked
/// to when it differs, which the editor wrote and which is not among them.
fn mirror_state(found: &str, names: &str, editor: &str) -> (bool, String) {
    let fields: Vec<&str> = found.split_whitespace().collect();
    let [default, branch, ahead, behind, files] = fields[..] else {
        return (false, format!("could not be read: {found}"));
    };
    if default == "?" {
        return (false, "GitHub names no default branch for it".to_owned());
    }
    let count = |n: &str, one: &str, many: &str| {
        if n == "1" { format!("1 {one}") } else { format!("{n} {many}") }
    };
    let mut off = Vec::new();
    if branch != default {
        off.push(if branch == "?" {
            format!("not on a branch, not {default}")
        } else {
            format!("on {branch}, not {default}")
        });
    }
    if ahead != "0" {
        off.push(count(ahead, "commit GitHub does not have", "commits GitHub does not have"));
    }
    if files != "0" {
        let listed: Vec<&str> = names.split('\u{1f}').filter(|name| !name.is_empty()).collect();
        let more = files.parse::<usize>().map_or(0, |n| n.saturating_sub(listed.len()));
        let mut line = count(files, "file git does not have", "files git does not have");
        if !listed.is_empty() {
            let _ = write!(line, ", yours: {}", listed.join(", "));
            if more > 0 {
                let _ = write!(line, " and {more} more");
            }
        }
        off.push(line);
    }
    if behind != "0" {
        off.push(count(behind, "commit behind GitHub", "commits behind GitHub"));
    }
    let editor = if editor.is_empty() {
        String::new()
    } else {
        format!(
            "; {editor} differs{} and is not counted: the editor writes its settings there, through the link devbox made",
            if off.is_empty() { "" } else { " too" }
        )
    };
    if off.is_empty() {
        (true, format!("on {default}, as on GitHub{editor}"))
    } else {
        (false, off.join("; ") + &editor)
    }
}

/// Which agents do not read what, from what the VM's checks print: pairs (`codex:context`), and
/// `missing` when the file the dotfiles name is not there.
fn agents_lack(rules: &str) -> String {
    let said: Vec<String> = rules
        .split_whitespace()
        .map(|lack| match lack.split_once(':') {
            Some((agent, "rules")) => format!("{agent} does not read your instructions"),
            Some((agent, _)) => format!("{agent} does not read the context"),
            None => "the file `[agents] instructions` names is not in the dotfiles".to_owned(),
        })
        .collect();
    said.join("; ")
}

/// The dotfiles and agents as the VM's checks found them: problems in the dotfiles, whether
/// every agent reads the user's instructions and the context, what waits for `devbox up` on the server, and hook
/// entries that run a file that is gone (warnings).
fn dotfiles_checks(
    config: &Value,
    record: &Value,
    found: &std::collections::BTreeMap<&str, &str>,
    checks: &mut Checks,
) {
    let value = |key: &str| found.get(key).copied().unwrap_or_default();
    let problems: Vec<&str> =
        value("dotfiles_check").split('\u{1f}').filter(|p| !p.trim().is_empty()).collect();
    if !problems.is_empty() {
        checks.add(
            "dotfiles-check",
            "The dotfiles are as devbox reads them",
            Err((problems.join("\n"), Fix::say("in the devbox: `devbox dotfiles check` names each problem with its file; fix them in your dotfiles' clone in ~/code and merge the pull request: the next sync brings them into ~/dotfiles"))),
        );
    }
    let rules = value("agent_rules");
    if !rules.is_empty() {
        checks.check(
            "agent-rules",
            "Every agent reads your instructions and the context",
            rules == "yes",
            if rules == "yes" { "from the dotfiles".to_owned() } else { agents_lack(rules) },
            Fix::run(Place::Vm, "devbox agents", true, "writes each agent's instructions again"),
        );
    }
    let waiting: Vec<&str> =
        value("dotfiles_waiting").split('\u{1f}').filter(|p| !p.trim().is_empty()).collect();
    if !waiting.is_empty() {
        let url = config["provision"]["dotfiles"].as_str().or(record["dotfiles"].as_str());
        let fix = match url {
            Some(url) => Fix::up(
                &format!("--dotfiles {url}"),
                "applies them; the rest of the dotfiles is applied by every sync",
            ),
            None => Fix::say(
                "on the server: `devbox up` with --dotfiles and your dotfiles' clone URL applies them",
            ),
        };
        checks.warn(
            "dotfiles-waiting",
            "What the dotfiles ask for is applied",
            &format!("waits for devbox up on the server: {}", waiting.join("; ")),
            &fix,
        );
    }
    // A unit that failed in the VM is named, with where to read why.
    let failed: Vec<String> = value("failed_units")
        .split_whitespace()
        .map(str::to_owned)
        .chain(value("failed_user_units").split_whitespace().map(|unit| format!("{unit} (yours)")))
        .collect();
    if !failed.is_empty() {
        let first = failed[0].trim_end_matches(" (yours)");
        let user = if failed[0].ends_with(" (yours)") { " --user" } else { "" };
        checks.warn(
            "vm-units",
            "No service in the devbox has failed",
            &format!("failed: {}", failed.join(", ")),
            &Fix::run(
                Place::Vm,
                format!("journalctl{user} -u {first} -n 30"),
                false,
                "shows why it failed; `devbox up` puts back what devbox installed",
            ),
        );
    }
    let broken: Vec<&str> =
        value("broken_hooks").split('\u{1f}').filter(|p| !p.trim().is_empty()).collect();
    if !broken.is_empty() {
        checks.warn(
            "agent-hooks",
            "Every agent hook runs a file that is there",
            &broken.join("\n"),
            &Fix::run(
                Place::Vm,
                "devbox agents --remove-broken-hooks",
                false,
                "takes them out (they are your entries, so devbox asks first); or put the files back. An agent fails on such a hook at every turn",
            ),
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
            Some(_) if kit["version"].is_string() => checks.warn(
                "kit",
                &title,
                &line,
                &Fix::run(Place::Vm, "devbox sync", true, "fetches it again; until then its last good copy is used"),
            ),
            Some(_) => checks.warn(
                "kit",
                &title,
                &line,
                &Fix::say("in the devbox: `devbox dotfiles check` says why it cannot be fetched; fix its line under [kits] of devbox.toml in your dotfiles' clone in ~/code and merge the pull request: the next sync brings it into ~/dotfiles"),
            ),
        }
    }
}

/// The metrics agent, on a host with a hub's key: it runs, and answers with the pinned version.
fn metrics_check(incus: &Incus, name: &str, key: &str, checks: &mut Checks) {
    use crate::metrics::{PORT, VERSION, banner_version};
    let title = format!("The metrics agent runs and answers as version {VERSION}");
    let Some(live) = super::vm::metrics_state(incus, name) else {
        checks.skip("metrics", &title, "no program can be run in the devbox right now");
        return;
    };
    let value = |name: &str| live.get(name).map_or("", String::as_str);
    let result = if !value("taken").is_empty() {
        Err((
            super::vm::metrics_taken(value("taken")),
            Fix::up(
                "",
                "asks at a terminal whether devbox stops what has the port, then installs the agent",
            ),
        ))
    } else if value("unit") != "yes" {
        Err((
            "it is not installed in the devbox".to_owned(),
            Fix::say(format!(
                "on the server: `devbox up --no-metrics`, then `devbox up --metrics-key '{key}'`: it installs the agent anew"
            )),
        ))
    } else if value("version").is_empty() {
        Err((
            "the agent has not been downloaded yet".to_owned(),
            Fix::run(
                Place::Vm,
                "devbox maintain --force",
                true,
                "downloads it again and says why when it cannot",
            ),
        ))
    } else if value("active") != "active" {
        Err((
            format!("devbox-metrics.service is {}", value("active")),
            Fix::say("in the devbox: `journalctl -u devbox-metrics` says why"),
        ))
    } else {
        match banner_version(value("banner")) {
            Some(VERSION) => Ok(format!("devbox-metrics.service, on port {PORT}")),
            Some(other) => Err((
                format!("it answers as version {other}"),
                Fix::run(
                    Place::Vm,
                    "devbox maintain --force",
                    true,
                    "brings it to this release's version at once; otherwise that happens when the devbox next sleeps",
                ),
            )),
            None => Err((
                format!("it runs and does not answer on port {PORT}"),
                Fix::say("in the devbox: `journalctl -u devbox-metrics` says why"),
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
            Fix::up("", "puts the rule in force"),
        ),
        Err(error) => checks.skip("firewall", title, &error.to_string()),
    }
}

/// The host shell, while it is on: the host's sshd answers as recorded, it lets the gateway's
/// key in, Rex's server is there for the user, and some key may use it.
fn host_shell_checks(system: &dyn System, paths: &Paths, config: &Value, checks: &mut Checks) {
    use super::host_shell::{SSH_USER, account, authorized, rex_installed};
    let shell = &config["host_shell"];
    let user = shell["user"].as_str().unwrap_or_default();
    let address = shell["address"].as_str().unwrap_or(super::host_shell::ADDRESS);
    let (host, port) = address.rsplit_once(':').unwrap_or((address, "22"));
    let title =
        format!("This server's sshd answers on {address} with the host key devbox up recorded");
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
        Some(key) if key == pinned => {
            checks.add("host-shell-sshd", &title, Ok(format!("{address} answers")));
        }
        Some(_) => checks.add(
            "host-shell-sshd",
            &title,
            Err((
                format!("{address} answers with another host key"),
                Fix::up("--host-shell", "records this server's key again"),
            )),
        ),
        None => checks.add(
            "host-shell-sshd",
            &title,
            Err((
                format!("nothing answers SSH on {address}"),
                Fix::run(
                    Place::Server,
                    "systemctl enable --now ssh",
                    false,
                    &format!(
                        "starts OpenSSH's server, which the server's own shell reaches on {address}"
                    ),
                ),
            )),
        ),
    }
    let Some(account) = account(system, user) else {
        checks.add(
            "host-shell-user",
            &format!("The user {user} is on this server"),
            Err((
                "there is no such user".to_owned(),
                match system.env("SUDO_USER").filter(|u| !u.is_empty() && u != "root") {
                    Some(you) => Fix::up(&format!("--host-shell --host-user {you}"), "logs in as you, the user who ran it"),
                    None => Fix::say("on the server: `devbox up --host-shell --host-user` followed by the user you log in to the server with (`whoami` shows it), never root"),
                },
            )),
        );
        return;
    };
    let file = account.authorized_keys();
    checks.check(
        "host-shell-key",
        &format!("The gateway's key may log in as {user} on this server"),
        authorized(system, paths, &account),
        if authorized(system, paths, &account) {
            format!("devbox's block in {}", file.display())
        } else {
            format!(
                "devbox's block is not at the top of {}, or not for the gateway's key",
                file.display()
            )
        },
        Fix::up("--host-shell", "puts the block back"),
    );
    checks.check(
        "host-shell-rex",
        &format!("Rex's server is installed for {user}"),
        rex_installed(system, &account),
        if rex_installed(system, &account) {
            "it starts with the server"
        } else {
            "Rex or its server for this user is not there"
        },
        Fix::up("--host-shell", "installs Rex and starts its server"),
    );
    let keys = super::ssh::host_keys_listed(system, paths);
    checks.check(
        "host-shell-keys",
        &format!("A key may reach this server as {SSH_USER}@"),
        !keys.is_empty(),
        format!("{} key(s) in {}", keys.len(), paths.host_authorized_keys().display()),
        Fix::up("--host-shell", &format!("asks for the Rex app's key: in the Rex app, add a host with the Server Address {}, and copy its public key", crate::render::rex_address(super::host_shell::SSH_USER, config["hosts"]["ssh"].as_str().unwrap_or_default(), 22))),
    );
}

/// No address that could be the user's is banned from the gateway's SSH server; the house's own
/// address never should be. A stranger's ban is fine.
fn ban_checks(system: &dyn System, config: &Value, checks: &mut Checks) {
    let title = "No address of yours is banned from the gateway's SSH server";
    // A gateway that is not running, or from before bans were reported, says nothing here: the
    // gateway's own checks say so.
    let Some(bans) = gateway_status(system, config).as_ref().and_then(super::ssh::bans_in) else {
        return;
    };
    // A stranger's ban is the guard working: fine, and said as such.
    let (bans, strangers): (Vec<_>, Vec<_>) =
        bans.into_iter().partition(|ban| ban.yours || ban.house);
    if bans.is_empty() {
        let said = match strangers.len() {
            0 => "none".to_owned(),
            1 => "1 address is banned, never one of yours: a scanner on the internet".to_owned(),
            n => format!(
                "{n} addresses are banned, none of them ever yours: scanners on the internet"
            ),
        };
        checks.add("ssh-bans", title, Ok(said));
    }
    let zone = crate::zone::Zone::load(system);
    for ban in bans {
        let fix = Fix::run(
            Place::Server,
            format!("devbox ssh unban {}", ban.address),
            ban.house,
            "lets it connect again; a ban ends by itself after 15 minutes",
        );
        if ban.house {
            checks.add("ssh-bans", title, Err((format!("banned: {}", ban.sentence(&zone)), fix)));
        } else {
            checks.warn("ssh-bans", title, &format!("banned: {}", ban.sentence(&zone)), &fix);
        }
    }
}

/// Each key that is let in: where it may go, and whether the gateway lets it in there, asked the
/// way a device asks before it logs in.
fn key_checks(system: &dyn System, paths: &Paths, checks: &mut Checks) {
    use super::pair::{Probe, entries, named, place, probe};
    use super::ssh::{self, KeyList, SshOptions};
    let (Ok(place), Ok(report)) =
        (place(system, paths), ssh::keys(system, &SshOptions { paths: paths.clone() }))
    else {
        return;
    };
    let zone = crate::zone::Zone::load(system);
    let unsigned = existing_config(system, paths)
        .and_then(|config| gateway_status(system, &config))
        .map(|status| ssh::unsigned_in(&status))
        .unwrap_or_default();
    for key in &report.keys {
        let reach = key.reaches.iter().filter_map(|word| match word.as_str() {
            "devbox" => Some(KeyList::Vm),
            "server" => Some(KeyList::Host),
            _ => None,
        });
        let lists: Vec<KeyList> = reach.collect();
        let Some(reach) = super::pair::Reach::of(&lists) else { continue };
        let entries = entries(&place, reach);
        let title = format!("The key {} may reach {}", key.name, named(&entries));
        let id = format!("ssh-key-{}", key.fingerprint.trim_start_matches("SHA256:"));
        let mut refused = Vec::new();
        let mut unknown = None;
        let mut tested = 0;
        for entry in &entries {
            let Some(public) = ssh::public_key(system, paths, entry.list, &key.fingerprint) else {
                continue;
            };
            if entry.list == KeyList::Host && !place.host_shell {
                continue;
            }
            tested += 1;
            match probe(system, paths, &entry.user, &public) {
                Probe::Accepted => {}
                Probe::Refused => refused.push(format!("{} ({}@)", entry.label, entry.user)),
                Probe::Unknown { why } => unknown = Some(why),
            }
        }
        // Only what was asked of the gateway is said: a key whose line cannot be read again
        // was not tested, and is no line of its own.
        if tested == 0 {
            continue;
        }
        let offered = unsigned.iter().find(|u| {
            u.fingerprint == key.fingerprint && key.last_used.is_none_or(|used| used < u.at)
        });
        match (refused.is_empty(), unknown, offered) {
            (false, ..) => checks.add(
                &id,
                &title,
                Err((
                    format!("the gateway does not let it reach {}", refused.join(", ")),
                    Fix::say("on the server: `devbox pair` lets the device in again, or `journalctl -u devbox-gateway` says why it refused"),
                )),
            ),
            (true, Some(why), _) => checks.skip(&id, &title, &format!("not tested: {why}")),
            // Offered by its device since it last logged in, and never signed with: the
            // device cannot log in, whatever the gateway takes.
            (true, None, Some(offered)) => checks.add(
                &id,
                &title,
                Err((
                    format!("the gateway takes this key, but {}", offered.sentence(&zone)),
                    Fix::say("on that device, put the key back in its agent (on a Mac, `/usr/bin/ssh-add --apple-use-keychain ~/.ssh/id_ed25519`), or pair it again: on the server, `devbox pair`"),
                )),
            ),
            // Only what was asked is said, never that a login works: the gateway was asked about
            // the public key, as a device's client asks before it signs, and only the device can
            // sign.
            (true, None, None) => checks.add(
                &id,
                &title,
                Ok("the gateway takes this key and lets it reach where it should; a login needs its private half, which only the device holds, and was not tried".to_owned()),
            ),
        }
    }
}

/// Whether an update also checks who built the release: said here, where it can be put right, and
/// not at every update, which checks the checksums either way.
fn attestation_check(system: &dyn System, checks: &mut Checks) {
    let (id, title) = ("attestations", "Updates check who built the release");
    if super::update::attestations(system) {
        checks.add(id, title, Ok("gh verifies each release's build attestations".to_owned()));
    } else {
        checks.skip(
            id,
            title,
            "only its SHA256SUMS: the build attestations take gh, installed and signed in (`sudo gh auth login` on the server)",
        );
    }
}

/// `devbox doctor`: every check, with the fix for each one that fails.
#[must_use]
pub fn doctor(system: &dyn System, options: &StatusOptions) -> DoctorReport {
    let paths = &options.paths;
    let mut checks = Checks(Vec::new());
    if let Some((config, instance)) = host_checks(system, paths, &mut checks) {
        firewall_check(system, &config, &mut checks);
        let public = public_address(system);
        public_checks(system, (&config, paths), public.as_deref(), &mut checks);
        outside_checks(system, paths, &config, public.as_deref(), &mut checks);
        if config["host_shell"].is_object() {
            host_shell_checks(system, paths, &config, &mut checks);
        }
        if config["gateway"]["ssh_listen"].is_string() {
            ban_checks(system, &config, &mut checks);
            key_checks(system, paths, &mut checks);
        }
        attestation_check(system, &mut checks);
        vm_checks(system, paths, &config, instance.as_ref(), &mut checks);
    }
    let ok = !checks.0.iter().any(|check| check["result"] == json!("fail"));
    DoctorReport(json!({"v": 1, "ok": ok, "checks": checks.0}))
}

/// Runs the fix of one check of a [`DoctorReport`], when it has one devbox runs itself (`run`) and
/// it is not `devbox up` (which [`crate::commands::doctor`] runs through its own flow): on the
/// server as root, or in the VM as the VM user or as root. `Ok` is the end of what it
/// printed; `Err` says why it did not work.
///
/// # Errors
///
/// When it cannot be run, or fails.
pub(crate) fn run_fix(
    system: &dyn System,
    options: &StatusOptions,
    check: &Value,
) -> Result<String, String> {
    let run = &check["run"];
    let command = run["command"].as_str().ok_or("this check has nothing devbox runs")?;
    let tail = |stdout: &str, stderr: &str| {
        let text = format!("{stdout}{stderr}");
        text.lines().rfind(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_owned()
    };
    match run["where"].as_str() {
        Some("server") => {
            let ran = system
                .run(&Command::new("sh", ["-c", command]).timeout(Duration::from_secs(1800)))
                .map_err(|e| format!("it could not be run: {e}"))?;
            let said = tail(&String::from_utf8_lossy(&ran.stdout), &ran.error_text());
            if ran.success() { Ok(said) } else { Err(said) }
        }
        Some(place @ ("vm" | "vm-root")) => {
            let paths = &options.paths;
            let config = existing_config(system, paths).ok_or("this server is not set up")?;
            let record = remembered(system, paths);
            let user =
                super::vm_user(&config, &record).ok_or("the devbox has no user of devbox's")?;
            let name = config["instance"].as_str().unwrap_or_default();
            let words = if place == "vm" {
                ["sh", "-c", AS_USER, "sh", user.as_str(), command].map(str::to_owned).to_vec()
            } else {
                let root = command.strip_prefix("sudo ").unwrap_or(command);
                ["sh", "-c", root].map(str::to_owned).to_vec()
            };
            let exec = Exec {
                command: words,
                timeout: Some(Duration::from_secs(1800)),
                ..Exec::default()
            };
            let ran = Incus::new(system, &paths.incus_socket)
                .exec(name, &exec)
                .map_err(|e| format!("nothing can be run in the devbox right now: {e}"))?;
            let said = tail(&ran.stdout, &ran.stderr);
            if ran.code == 0 { Ok(said) } else { Err(said) }
        }
        _ => Err("this check has nothing devbox runs".to_owned()),
    }
}

/// Runs a command (`$2`) in the VM as its user (`$1`), with their home, runtime directory and the
/// PATH their shells have.
const AS_USER: &str = r#"u="$1"; h=$(getent passwd "$u" | cut -d: -f6); uid=$(id -u "$u")
cd "$h" && exec sudo -u "$u" -H env "XDG_RUNTIME_DIR=/run/user/$uid" "PATH=$h/.local/bin:$h/.cargo/bin:/usr/local/bin:/usr/bin:/bin" sh -c "$2""#;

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

/// `text` with its first letter capital, to begin a sentence.
fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::{awake, json};

    /// "At" and "in" never disagree. A wake 2 minutes ago, an idle limit of 5: the floor after a
    /// wake (10m) holds it, "at" is 8 minutes away and "in" says 8, and why.
    #[test]
    fn when_and_in_how_long_it_sleeps_come_from_the_same_deadline() {
        let now = 1_790_000_000_000_i64;
        let idle = json!({"gatewayIdleMs": 120_000, "idleMs": 120_000, "limitMs": 300_000,
            "sleepsAt": now + 480_000, "afterWakeMs": 600_000});
        let utc = crate::zone::Zone::utc();
        assert_eq!(
            awake(&idle, false, &utc, Some(now)).as_deref(),
            Some(
                "nothing: it sleeps at 14:21 UTC (in 8m): 10 minutes after its wake, unless you type, an agent works or a program runs"
            )
        );
    }

    /// One state for each agent, and each cause once. The VM's last look said the agent ran; the
    /// agent has said since that it waits: it waits, and is not also "running". What was found
    /// twice is said once.
    #[test]
    fn an_agent_has_one_state_and_a_cause_is_said_once() {
        let utc = crate::zone::Zone::utc();
        let idle = json!({"gatewayIdleMs": 0, "idleMs": 0, "limitMs": 300_000,
            "vmBusy": ["claude on pts/3", "cargo on pts/4", "cargo on pts/4"],
            "agents": [{"name": "claude", "terminal": "pts/3", "state": "waiting"}]});
        assert_eq!(
            awake(&idle, false, &utc, None).as_deref(),
            Some(
                "running: cargo on pts/4; it sleeps 5m after that stops; waiting for you, which does not keep it awake: claude on pts/3"
            )
        );
        // What kept it awake is not said again when the line names it already.
        let status = json!({"serverNow": 1_790_000_060_000_i64,
            "keptAwake": {"at": 1_790_000_000_000_i64, "why": "typing in a Rex terminal"}});
        let line =
            "nothing: it sleeps at 14:21 UTC; last activity 14:13 UTC, typing in a Rex terminal";
        assert_eq!(
            super::super::sleep::with_kept_awake(line, &status, &utc),
            format!("{line} (kept awake at 14:13 UTC)")
        );
        assert_eq!(
            super::super::sleep::with_kept_awake("awake", &status, &utc),
            "awake (kept awake at 14:13 UTC: typing in a Rex terminal)"
        );
    }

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
            (idle(json!({"idleMs": 270_000})), false, Some("nothing runs; sleeps in about 11m")),
            (idle(json!({"idleMs": 270_000})), true, Some("nothing runs; sleeping is turned off")),
            (
                idle(json!({
                    "idleMs": 120_000,
                    "sleepsAt": 1_790_001_000_000_i64,
                    "lastActivity": {"at": 1_790_000_100_000_i64, "kind": "ssh-vm", "detail": "typing in a terminal of the devbox (laptop)"},
                    "agents": [{"name": "claude", "terminal": "pts/2", "state": "waiting", "waitingSince": 1_789_999_000_000_i64, "keepsAwake": false}],
                })),
                false,
                Some(
                    "nothing: it sleeps at 14:30 UTC (in 13m), unless you type, an agent works or a program runs; last activity 14:15 UTC, typing in a terminal of the devbox (laptop); waiting for you, which does not keep it awake: claude on pts/2 since 13:56 UTC",
                ),
            ),
            (
                idle(json!({"checkFailedMs": 1_200_000, "vmBusy": ["claude on pts/3"]})),
                false,
                Some(
                    "✗ the devbox has not said for 20m whether anything runs; it stays awake until it does",
                ),
            ),
        ] {
            let utc = crate::zone::Zone::utc();
            assert_eq!(
                awake(&status, never, &utc, Some(1_790_000_220_000)).as_deref(),
                expected,
                "{status}"
            );
        }
    }
}
