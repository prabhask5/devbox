//! What `devbox wake` and `devbox sync` share: one sync at a time, the results of the last one,
//! and setting the clock after a restore.
//!
//! The gateway runs `devbox wake --json --now <unix seconds>` over SSH as soon as the VM answers
//! (ARCHITECTURE.md § Gateway): it sets the clock if the VM's is off (a restored VM's clock is where it was
//! when it went to sleep), then runs a sync, or waits for the one already running and reports
//! what it did.

use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::system::{Command, System};
use devbox_sync::{RepoResult, SyncStatus};
use serde_json::{Value, json};

/// The version of `devbox wake --json`.
pub const VERSION: i64 = 1;

/// The program, installed by `install.sh`, that sets the clock and that the user may run as root.
pub const SET_CLOCK: &str = "/usr/local/sbin/devbox-set-clock";

/// A difference of the clocks below this is left alone.
const TOLERANCE: Duration = Duration::from_secs(2);

/// How long a sync may hold the lock before another stops waiting for it.
const LONGEST_SYNC: Duration = Duration::from_mins(15);

/// What became of the clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    /// How far the VM's clock was behind the host's, in milliseconds (ahead is negative); `None`
    /// when the host's time was not given.
    pub drift_ms: Option<i64>,
    /// Whether it was set.
    pub fixed: bool,
    /// Why it could not be set.
    pub error: Option<String>,
}

impl Clock {
    /// The line of `devbox wake --json`.
    #[must_use]
    pub fn json(&self) -> Value {
        let mut line =
            json!({"drift_ms": self.drift_ms, "fixed": self.fixed, "type": "clock", "v": VERSION});
        if let Some(error) = &self.error {
            line["error"] = Value::from(error.as_str());
        }
        line
    }

    /// The line of `devbox wake`.
    #[must_use]
    pub fn human(&self) -> String {
        match (self.drift_ms, self.fixed, &self.error) {
            (None, _, _) => "clock: not checked (no --now)\n".to_owned(),
            (Some(_), _, Some(error)) => format!("clock: off and not set: {error}\n"),
            (Some(ms), true, None) => {
                let (secs, tenths) = (ms.unsigned_abs() / 1000, ms.unsigned_abs() % 1000 / 100);
                format!("clock: was {secs}.{tenths}s off, set\n")
            }
            (Some(_), false, None) => "clock: right\n".to_owned(),
        }
    }
}

/// Sets the clock to the host's time, `now` in Unix seconds, when the VM's is off.
pub fn fix_clock(system: &dyn System, now: Option<u64>) -> Clock {
    let Some(host) = now else { return Clock { drift_ms: None, fixed: false, error: None } };
    let mine = system.now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let host_ms = i128::from(host) * 1000;
    let drift =
        i64::try_from(host_ms - i128::try_from(mine.as_millis()).unwrap_or(0)).unwrap_or(i64::MAX);
    if u128::from(drift.unsigned_abs()) < TOLERANCE.as_millis() {
        return Clock { drift_ms: Some(drift), fixed: false, error: None };
    }
    let command =
        Command::new("sudo", ["-n", SET_CLOCK, &host.to_string()]).timeout(Duration::from_secs(10));
    let error = match system.run(&command) {
        Ok(output) if output.success() => None,
        Ok(output) => Some(first_line(&output.error_text(), "it failed")),
        Err(error) => Some(error.to_string()),
    };
    Clock { drift_ms: Some(drift), fixed: error.is_none(), error }
}

fn first_line(text: &str, otherwise: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(otherwise).to_owned()
}

/// One sync at a time: a file with the process id of the sync that runs.
pub struct SyncLock<'a> {
    system: &'a dyn System,
    path: PathBuf,
}

impl SyncLock<'_> {
    fn path(state_dir: &Path) -> PathBuf {
        state_dir.join("sync.lock")
    }

    /// The process that holds the lock, if one does and still runs.
    #[must_use]
    pub fn holder(system: &dyn System, state_dir: &Path) -> Option<u32> {
        let data = system.read(&Self::path(state_dir)).ok()?;
        let pid: u32 = String::from_utf8_lossy(&data).trim().parse().ok()?;
        (pid != std::process::id() && system.exists(&PathBuf::from(format!("/proc/{pid}"))))
            .then_some(pid)
    }

    /// Waits until no other sync runs, at most `LONGEST_SYNC`, and returns whether one did.
    pub fn wait(system: &dyn System, state_dir: &Path) -> bool {
        let started = system.monotonic();
        let mut waited = false;
        while Self::holder(system, state_dir).is_some() {
            if system.monotonic().saturating_sub(started) > LONGEST_SYNC {
                break;
            }
            waited = true;
            system.sleep(Duration::from_millis(250));
        }
        waited
    }

    /// Takes the lock, after any sync that runs.
    #[must_use]
    pub fn take<'a>(system: &'a dyn System, state_dir: &Path) -> SyncLock<'a> {
        Self::wait(system, state_dir);
        let path = Self::path(state_dir);
        let _ = system.create_dir_all(state_dir, 0o755);
        let _ = system.write(&path, format!("{}\n", std::process::id()).as_bytes(), 0o644);
        SyncLock { system, path }
    }
}

impl Drop for SyncLock<'_> {
    fn drop(&mut self) {
        let _ = self.system.remove_file(&self.path);
    }
}

/// How long the VM has been awake since it booted, by `/proc/uptime` (a VM restored from its
/// saved memory does not count the time it slept), and which boot that is.
pub fn awake(system: &dyn System) -> Option<(u64, String)> {
    let proc =
        system.env("DEVBOX_PROC").filter(|p| !p.is_empty()).unwrap_or_else(|| "/proc".to_owned());
    let proc = Path::new(&proc);
    let uptime = String::from_utf8_lossy(&system.read(&proc.join("uptime")).ok()?).into_owned();
    let secs = uptime.split_whitespace().next()?.split('.').next()?.parse().ok()?;
    let boot = system
        .read(&proc.join("sys/kernel/random/boot_id"))
        .map_or_else(|_| String::new(), |b| String::from_utf8_lossy(&b).trim().to_owned());
    Some((secs, boot))
}

fn last_sync(system: &dyn System, state_dir: &Path) -> Value {
    system
        .read(&state_dir.join("last-sync.json"))
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .unwrap_or(Value::Null)
}

/// Keeps the results of a sync, for a `devbox wake` that waited for it and for `status`. A sync
/// in which no repository failed is a success, and when it was is kept in awake time as well
/// (`ok_awake`, `ok_boot`), so that a day without one is counted only while the VM is awake.
pub fn save_results(system: &dyn System, state_dir: &Path, results: &[RepoResult]) {
    let finished_at = system.now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let repos: Vec<Value> = results
        .iter()
        .map(|r| json!({"detail": r.detail, "name": r.name, "status": r.status.as_str()}))
        .collect();
    let failed = results.iter().find(|r| r.status == SyncStatus::Error);
    let mut data = json!({"finished_at": finished_at, "repos": repos, "v": VERSION});
    record_outcome(
        system,
        state_dir,
        &mut data,
        failed.map(|r| format!("{}: {}", r.name, r.detail)),
        finished_at,
    );
    let _ = system.write(
        &state_dir.join("last-sync.json"),
        (data.to_string() + "\n").as_bytes(),
        0o644,
    );
}

/// Writes down a sync that could not run at all; the results of the last one stay.
pub fn save_failure(system: &dyn System, state_dir: &Path, error: &str) {
    let now = system.now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut data = last_sync(system, state_dir);
    if !data.is_object() {
        data = json!({"repos": [], "v": VERSION});
    }
    record_outcome(system, state_dir, &mut data, Some(error.to_owned()), now);
    let _ = system.create_dir_all(state_dir, 0o755);
    let _ = system.write(
        &state_dir.join("last-sync.json"),
        (data.to_string() + "\n").as_bytes(),
        0o644,
    );
}

fn record_outcome(
    system: &dyn System,
    state_dir: &Path,
    data: &mut Value,
    error: Option<String>,
    at: u64,
) {
    let before = last_sync(system, state_dir);
    data["tried_at"] = json!(at);
    match error {
        None => {
            data["ok_at"] = json!(at);
            if let Some((secs, boot)) = awake(system) {
                data["ok_awake"] = json!(secs);
                data["ok_boot"] = json!(boot);
            }
        }
        Some(error) => {
            data["error"] = json!(error);
            for key in ["ok_at", "ok_awake", "ok_boot"] {
                if !before[key].is_null() {
                    data[key] = before[key].clone();
                }
            }
        }
    }
}

/// How long the VM has been awake without a sync that succeeded. After a reboot only the awake
/// time since it counts, so this is never more than the truth; before any sync was tried, it is
/// not known.
#[must_use]
pub fn awake_without_sync(system: &dyn System, state_dir: &Path) -> Option<u64> {
    let (now, boot) = awake(system)?;
    let last = last_sync(system, state_dir);
    // Nothing written by this release yet (a VM from before it, or one that never synced): the
    // hourly sync writes it within the hour, and only then is there something to count from.
    last["tried_at"].as_u64()?;
    match (last["ok_awake"].as_u64(), last["ok_boot"].as_str()) {
        (Some(then), Some(at)) if at == boot => Some(now.saturating_sub(then)),
        _ => Some(now),
    }
}

/// The health problem of a VM that has been awake for a day without a sync that succeeded.
/// Its beginning is an interface: monitors match on it.
#[must_use]
pub fn sync_problem(system: &dyn System, state_dir: &Path) -> Option<String> {
    let awake = awake_without_sync(system, state_dir)?;
    if awake < 24 * 3600 {
        return None;
    }
    let last = last_sync(system, state_dir);
    let why = last["error"]
        .as_str()
        .filter(|_| last["tried_at"] != last["ok_at"])
        .map(|e| format!(": {}", first_line(e, "")));
    Some(format!(
        "no sync has succeeded in {} h while the devbox was awake{}",
        awake / 3600,
        why.unwrap_or_default()
    ))
}

/// The last sync's outcome, for `status`: when it was tried, whether it succeeded, and the error.
#[must_use]
pub fn last_outcome(
    system: &dyn System,
    state_dir: &Path,
) -> (Option<u64>, Option<u64>, Option<String>) {
    let last = last_sync(system, state_dir);
    let tried = last["tried_at"].as_u64().or_else(|| last["finished_at"].as_u64());
    let ok = last["ok_at"].as_u64();
    let error = last["error"].as_str().filter(|_| tried != ok).map(str::to_owned);
    (tried, ok, error)
}

/// When the last sync ended, Unix seconds.
#[must_use]
pub fn last_sync_at(system: &dyn System, state_dir: &Path) -> Option<u64> {
    let data = system.read(&state_dir.join("last-sync.json")).ok()?;
    serde_json::from_slice::<Value>(&data).ok()?.get("finished_at")?.as_u64()
}

/// The results of the last sync.
#[must_use]
pub fn last_results(system: &dyn System, state_dir: &Path) -> Vec<RepoResult> {
    let Ok(data) = system.read(&state_dir.join("last-sync.json")) else { return Vec::new() };
    let Ok(value) = serde_json::from_slice::<Value>(&data) else { return Vec::new() };
    let text =
        |repo: &Value, key: &str| repo.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    value.get("repos").and_then(Value::as_array).map_or_default(|repos| {
        repos
            .iter()
            .filter_map(|repo| {
                Some(RepoResult {
                    name: text(repo, "name"),
                    status: SyncStatus::parse(&text(repo, "status"))?,
                    detail: text(repo, "detail"),
                })
            })
            .collect()
    })
}
