//! `devbox update` (ARCHITECTURE.md § Automatic updates): the newest release of devbox, checked against its
//! `SHA256SUMS` (and its build attestation, where `gh` can check one), installed beside the
//! release in use, then set up by its own `devbox up`. If that fails, the release before is put
//! back. Every run's result goes to the Uptime Kuma push monitor "Devbox updates", and is kept
//! in `/var/lib/devbox/update.json` for `devbox status`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};

use super::inspect::{fetch_local, local};
use super::{Paths, SetupError, existing_config, fail, read, vm};
use crate::incus::Incus;
use crate::system::{Command, System};

/// The repository releases come from.
pub const REPOSITORY: &str = "prabhask5/devbox";

/// The workflow that builds and signs the releases: the shared pipeline's, which devbox's own calls. `gh`
/// takes the caller for the signer unless it is told, and then refuses every release. The pipeline is in
/// the user's own copy of standards; before there was one it was in standards itself.
const SIGNERS: [&str; 2] = [
    "prabhask5/my-standards/.github/workflows/standards.yml",
    "prabhask5/standards/.github/workflows/standards.yml",
];

/// How many releases are kept: the one in use and the one before, to go back to.
const KEEP: usize = 2;

/// Set by the timer's unit: the update waits until nothing runs in the VM. One a person asks for
/// does not.
const WAIT: &str = "DEVBOX_UPDATE_WAIT";

/// How long nothing must have run, and the user been away, for a running VM to be updated.
const QUIET: Duration = Duration::from_secs(5 * 60);

/// How often a waiting update looks again, and for how long: until before the timer's next run.
const LOOK_EVERY: Duration = Duration::from_secs(60);
const WAIT_AT_MOST: Duration = Duration::from_secs(20 * 3600);

/// What `devbox update` was asked.
#[derive(Clone, Debug, Default)]
pub struct UpdateOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
    /// A release to install instead of the newest (a tag such as `v1.3.0`), also to go back to
    /// one.
    pub release: Option<String>,
    /// Say what would be done, and do nothing.
    pub dry_run: bool,
}

/// How an update went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateOutcome {
    /// The release in use is the newest.
    UpToDate,
    /// Nothing was done: what would be.
    Planned,
    /// Something ran in the VM all the time, so nothing was changed: the next run tries again.
    Waiting,
    /// The new release is in use.
    Updated,
    /// The new release failed its setup, and the one before is in use again.
    RolledBack,
}

/// What `devbox update` did.
#[derive(Clone, Debug, Serialize)]
pub struct UpdateReport {
    /// The version of this report's shape.
    pub v: u32,
    /// The release that was in use, if devbox was installed from one.
    pub from: Option<String>,
    /// The release asked for or found newest.
    pub to: String,
    /// How it went.
    pub outcome: UpdateOutcome,
    /// What was done, one line each.
    pub done: Vec<String>,
}

impl UpdateReport {
    /// Whether the update did what it was for (a roll-back did not).
    #[must_use]
    pub fn ok(&self) -> bool {
        self.outcome != UpdateOutcome::RolledBack
    }
}

/// The release a `releases/<tag>` link points at.
#[must_use]
pub fn installed(system: &dyn System, paths: &Paths) -> Option<String> {
    let target = system.read_link(&paths.current()).ok()?;
    let tag = target.file_name()?.to_str()?.to_owned();
    tag_ok(&tag).then_some(tag)
}

/// The major of a version or a tag: 1 of `v1.23.0`.
fn major(version: &str) -> Option<u64> {
    version.trim_start_matches('v').split('.').next()?.parse().ok()
}

/// The release in use, when it is of an earlier major than this library: an embedder that carries a
/// newer devbox than the server runs has [`update`] install the release first, which goes back when
/// that fails, and only then runs its own `up`.
#[must_use]
pub fn behind(system: &dyn System, paths: &Paths) -> Option<String> {
    installed(system, paths).filter(|tag| major(tag) < major(crate::CORE_VERSION))
}

/// What a release's directory may be called.
fn tag_ok(tag: &str) -> bool {
    tag.starts_with('v')
        && tag.len() > 1
        && tag.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-+".contains(&byte))
}

/// Updates devbox, and reports the result to the "Devbox updates" monitor whatever it is.
///
/// # Errors
///
/// When the release cannot be found, downloaded or checked (nothing is changed then), or when
/// a roll-back fails too.
pub fn update(system: &dyn System, options: &UpdateOptions) -> Result<UpdateReport, SetupError> {
    let mut outcome = run(system, options);
    tell(system, options, &outcome);
    if !matches!(&outcome, Ok(report) if report.outcome == UpdateOutcome::Waiting) {
        return outcome;
    }
    let began = system.monotonic();
    while matches!(&outcome, Ok(report) if report.outcome == UpdateOutcome::Waiting) {
        // Only this host is asked again and again; GitHub once there is a chance.
        while in_the_way(system, &options.paths).is_some() {
            if system.monotonic().saturating_sub(began) >= WAIT_AT_MOST {
                return outcome;
            }
            system.sleep(LOOK_EVERY);
        }
        outcome = run(system, options);
    }
    tell(system, options, &outcome);
    outcome
}

/// Keeps the result for `devbox status`, and tells the monitor.
fn tell(system: &dyn System, options: &UpdateOptions, outcome: &Result<UpdateReport, SetupError>) {
    if options.dry_run {
        return;
    }
    let (status, message) = match outcome {
        Ok(report) if report.ok() => ("up", summary(report)),
        Ok(report) => ("down", summary(report)),
        Err(error) => ("down", error.to_string()),
    };
    keep(system, &options.paths, status, &message, outcome.as_ref().ok());
    note_drive(system, &options.paths);
    if let Some(url) = existing_config(system, &options.paths)
        .and_then(|config| config["monitor"]["updates_url"].as_str().map(str::to_owned))
    {
        push(system, &url, status, &message);
    }
}

/// Why this is no moment to change things in the VM; `None` when it is asleep, or when nothing has
/// run in it for a while and the user is away. Whoever does not answer is in the way: a VM that
/// cannot be asked may be at work.
fn in_the_way(system: &dyn System, paths: &Paths) -> Option<String> {
    let config = existing_config(system, paths)?;
    let name = config["instance"].as_str().unwrap_or_default();
    match Incus::new(system, &paths.incus_socket).instance(name) {
        Ok(None) => return None,
        Ok(Some(found)) if found.status == "Stopped" => return None,
        Ok(Some(_)) => {}
        Err(_) => return Some("Incus does not say how the devbox is".to_owned()),
    }
    let Some(gateway) = local(config["gateway"]["listen"].as_str().unwrap_or_default())
        .and_then(|base| fetch_local(system, &format!("{base}/__devbox/status")))
    else {
        return Some("the gateway does not say what runs in the devbox".to_owned());
    };
    let idle = &gateway["idle"];
    let running: Vec<&str> =
        idle["vmBusy"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if gateway["phase"] != json!("idle") {
        Some("the devbox is waking up or going to sleep".to_owned())
    } else if !running.is_empty() {
        Some(format!("running: {}", running.join(", ")))
    } else if !idle["vmIdleMs"].is_u64() {
        Some("the devbox does not say whether anything runs".to_owned())
    } else if idle["idleMs"].as_u64().is_none_or(|ms| u128::from(ms) < QUIET.as_millis()) {
        Some("the devbox was in use a moment ago".to_owned())
    } else {
        None
    }
}

fn summary(report: &UpdateReport) -> String {
    let from = report.from.as_deref().unwrap_or("none");
    match report.outcome {
        UpdateOutcome::UpToDate => format!("devbox {} is the newest", report.to),
        UpdateOutcome::Planned => format!("devbox {from} would be updated to {}", report.to),
        UpdateOutcome::Waiting => {
            format!("devbox {} waits until nothing runs in the devbox; {from} is in use", report.to)
        }
        UpdateOutcome::Updated => format!("devbox updated from {from} to {}", report.to),
        UpdateOutcome::RolledBack => {
            format!("devbox {} failed its setup; back on {from}", report.to)
        }
    }
}

fn run(system: &dyn System, options: &UpdateOptions) -> Result<UpdateReport, SetupError> {
    let paths = &options.paths;
    let from = installed(system, paths);
    let to = match &options.release {
        Some(tag) if tag_ok(tag) => tag.clone(),
        Some(tag) => return fail(format!("{tag} is not the tag of a release, such as v1.3.0.")),
        None => vm::latest_release(system, REPOSITORY)?,
    };
    let mut report = UpdateReport {
        v: 1,
        from: from.clone(),
        to: to.clone(),
        outcome: UpdateOutcome::UpToDate,
        done: Vec::new(),
    };
    if from.as_deref() == Some(to.as_str()) && options.release.is_none() {
        report.done.push(format!("devbox {to} is in use, and is the newest release"));
        return Ok(report);
    }
    let release = paths.lib.join("releases").join(&to);
    if options.dry_run {
        report.outcome = UpdateOutcome::Planned;
        report.done = vec![
            format!(
                "download devbox {to}, check it against its SHA256SUMS, and install it in {}",
                release.display()
            ),
            format!(
                "make it current, and set it up with its own `devbox up`; if that fails, go back to {}",
                from.as_deref().unwrap_or("nothing")
            ),
        ];
        return Ok(report);
    }

    // Asked before the download, which a busy VM makes pointless, and after it: something may
    // have begun meanwhile.
    let wait = system.env(WAIT).is_some_and(|value| !value.is_empty());
    let waits = |report: &mut UpdateReport| match wait.then(|| in_the_way(system, paths)).flatten()
    {
        None => false,
        Some(why) => {
            report.outcome = UpdateOutcome::Waiting;
            report.done.push(format!("not now: {why}"));
            true
        }
    };
    if waits(&mut report) {
        return Ok(report);
    }
    download(system, &to, &release, &mut report.done)?;
    if waits(&mut report) {
        return Ok(report);
    }
    switch(system, paths, &to)?;
    report.done.push(format!("{} is now current", release.display()));
    let set_up = up(system, paths);
    match set_up {
        Ok(()) => {
            report.outcome = UpdateOutcome::Updated;
            report.done.push(format!("devbox up ran with {to}, and the gateway is healthy"));
            prune(system, paths, &to, from.as_deref(), &mut report.done);
            Ok(report)
        }
        Err(why) => {
            let Some(previous) = from else {
                return fail(format!(
                    "devbox {to} is installed, but its setup failed, and there is no release before it to go back to:\n{why}"
                ));
            };
            report.done.push(format!("devbox up failed with {to}:\n{why}"));
            switch(system, paths, &previous)?;
            report.done.push(format!("{previous} is current again"));
            let restart = Command::new("systemctl", ["restart", "devbox-gateway.service"])
                .timeout(Duration::from_secs(120));
            let _ = system.run(&restart);
            match up(system, paths) {
                Ok(()) => report
                    .done
                    .push(format!("devbox up ran with {previous}, and the gateway is healthy")),
                Err(again) => {
                    return fail(format!(
                        "devbox {to} failed its setup, and {previous}, put back, failed too: run `devbox doctor`.\n{to}: {why}\n{previous}: {again}"
                    ));
                }
            }
            let _ =
                system.run(&Command::new("rm", ["-rf".to_owned(), release.display().to_string()]));
            report.done.push(format!("removed {}", release.display()));
            report.outcome = UpdateOutcome::RolledBack;
            Ok(report)
        }
    }
}

/// The machine's architecture, as the release names it.
pub(crate) fn arch(system: &dyn System) -> Result<&'static str, SetupError> {
    let machine = system
        .run(&Command::new("uname", ["-m"]))
        .ok()
        .filter(crate::system::Output::success)
        .map(|output| output.text().trim().to_owned())
        .unwrap_or_default();
    match machine.as_str() {
        "x86_64" | "amd64" => Ok("amd64"),
        "aarch64" | "arm64" => Ok("arm64"),
        other => fail(format!(
            "there is no build of devbox for this machine ({other}): amd64 and arm64 are built."
        )),
    }
}

fn fetch(system: &dyn System, url: &str) -> Result<Vec<u8>, SetupError> {
    let curl = Command::new(
        "curl",
        ["--silent", "--show-error", "--fail", "--location", "--max-time", "600", url],
    )
    .timeout(Duration::from_secs(660));
    match system.run(&curl) {
        Ok(output) if output.success() => Ok(output.stdout),
        Ok(output) => fail(format!(
            "could not download {url}: {}. Nothing was changed.",
            output.error_text().trim()
        )),
        Err(err) => fail(format!("could not download {url}: {err}. Nothing was changed.")),
    }
}

/// Downloads the release's two programs into its directory, checked.
fn download(
    system: &dyn System,
    tag: &str,
    release: &Path,
    done: &mut Vec<String>,
) -> Result<(), SetupError> {
    let arch = arch(system)?;
    let releases = system
        .env("DEVBOX_RELEASES_URL")
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| format!("https://github.com/{REPOSITORY}/releases"));
    let base = format!("{}/download/{tag}", releases.trim_end_matches('/'));
    let sums = String::from_utf8_lossy(&fetch(system, &format!("{base}/SHA256SUMS"))?).into_owned();
    // Both programs are downloaded and checked before either is written: a release that does
    // not match leaves nothing behind.
    let mut checked = Vec::new();
    for program in ["devbox", "devbox-gateway"] {
        let name = format!("{program}-linux-{arch}");
        let Some(want) = sums.lines().find_map(|line| {
            let (sum, file) = line.split_once("  ")?;
            (file.trim() == name).then(|| sum.trim().to_owned())
        }) else {
            return fail(format!(
                "the SHA256SUMS of {tag} does not list {name}. Nothing was changed."
            ));
        };
        let data = fetch(system, &format!("{base}/{name}"))?;
        let got = crate::sha256::hex(&data);
        if got != want {
            return fail(format!(
                "{name} of {tag} does not match its checksum (expected {want}, got {got}). Nothing was changed."
            ));
        }
        checked.push((program, name, data));
    }
    // The release's checksums stay beside its programs: `up` checks the devbox it sends into
    // the VM against them.
    let kept = release.join("SHA256SUMS");
    system
        .write(&kept, sums.as_bytes(), 0o644)
        .map_err(|err| SetupError(format!("could not write {}: {err}", kept.display())))?;
    let attest = attestations(system);
    for (program, name, data) in checked {
        let path = release.join(program);
        system
            .write(&path, &data, 0o755)
            .map_err(|err| SetupError(format!("could not write {}: {err}", path.display())))?;
        if attest {
            let verified = SIGNERS.iter().any(|signer| {
                let verify = Command::new(
                    "gh",
                    [
                        "attestation".to_owned(),
                        "verify".to_owned(),
                        path.display().to_string(),
                        "--repo".to_owned(),
                        REPOSITORY.to_owned(),
                        "--signer-workflow".to_owned(),
                        (*signer).to_owned(),
                    ],
                )
                .timeout(Duration::from_secs(120));
                system.run(&verify).is_ok_and(|output| output.success())
            });
            if !verified {
                let _ = system
                    .run(&Command::new("rm", ["-rf".to_owned(), release.display().to_string()]));
                return fail(format!(
                    "{name} of {tag} has no build attestation from {REPOSITORY} that gh can verify. Nothing was changed."
                ));
            }
        }
    }
    done.push(format!("downloaded devbox {tag} ({arch}); it matches its SHA256SUMS"));
    if attest {
        done.push("its build attestations verify (gh attestation verify)".to_owned());
    }
    done.push(format!("installed it in {}", release.display()));
    Ok(())
}

/// Installs release `tag` on a host that has none, as `install.sh` does: downloaded, checked
/// against its `SHA256SUMS` (and its attestations, where `gh` can), unpacked into
/// `releases/<tag>`, and made current. `devbox up` runs this when the gateway is not installed.
pub(crate) fn install(
    system: &dyn System,
    paths: &Paths,
    tag: &str,
) -> Result<Vec<String>, SetupError> {
    if !tag_ok(tag) {
        return fail(format!("{tag} is not the tag of a release, such as v1.3.0."));
    }
    let mut done = Vec::new();
    download(system, tag, &paths.lib.join("releases").join(tag), &mut done)?;
    switch(system, paths, tag)?;
    // The command, as install.sh links it, which the update timer runs; one that is there is
    // left as it is.
    let command = command_link(system);
    if system.read_link(&command).is_err() && !system.exists(&command) {
        system
            .symlink(&paths.current().join("devbox"), &command)
            .map_err(|err| SetupError(format!("could not link {}: {err}", command.display())))?;
        done.push(format!("linked {} to the release's devbox", command.display()));
    }
    Ok(done)
}

/// Where the `devbox` command is linked: `DEVBOX_INSTALL_DIR`, as install.sh reads it, else
/// `/usr/local/bin`.
pub(crate) fn command_link(system: &dyn System) -> PathBuf {
    let dir = system
        .env("DEVBOX_INSTALL_DIR")
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| "/usr/local/bin".to_owned());
    PathBuf::from(dir).join("devbox")
}

/// Whether `gh` is there and signed in, so it can verify attestations.
pub(super) fn attestations(system: &dyn System) -> bool {
    system
        .run(&Command::new("gh", ["auth", "status"]).timeout(Duration::from_secs(30)))
        .is_ok_and(|output| output.success())
}

/// Makes `releases/<tag>` current; the devbox command links through it.
fn switch(system: &dyn System, paths: &Paths, tag: &str) -> Result<(), SetupError> {
    system
        .symlink(&PathBuf::from("releases").join(tag), &paths.current())
        .map_err(|err| SetupError(format!("could not make {tag} current: {err}")))
}

/// The current release's own `devbox up`, which leaves a sleeping VM asleep.
fn up(system: &dyn System, paths: &Paths) -> Result<(), String> {
    let devbox = paths.current().join("devbox").display().to_string();
    let command =
        Command::new(&devbox, ["up", "--yes", "--keep-asleep"]).timeout(Duration::from_secs(3600));
    match system.run(&command) {
        Ok(output) if output.success() => Ok(()),
        Ok(output) => {
            let text = format!("{}{}", output.text(), output.error_text());
            let tail: Vec<&str> = text.lines().rev().take(15).collect();
            Err(tail.into_iter().rev().collect::<Vec<_>>().join("\n"))
        }
        Err(err) => Err(err.to_string()),
    }
}

/// Removes releases other than the one in use and the one before it.
fn prune(
    system: &dyn System,
    paths: &Paths,
    current: &str,
    previous: Option<&str>,
    done: &mut Vec<String>,
) {
    let dir = paths.lib.join("releases");
    let Ok(names) = system.read_dir(&dir) else { return };
    let keep: Vec<&str> = [Some(current), previous].into_iter().flatten().take(KEEP).collect();
    for name in names.iter().filter(|name| !keep.contains(&name.as_str()) && tag_ok(name)) {
        let path = dir.join(name);
        if system
            .run(&Command::new("rm", ["-rf".to_owned(), path.display().to_string()]))
            .is_ok_and(|out| out.success())
        {
            done.push(format!("removed {}, an older release", path.display()));
        }
    }
}

/// Keeps the result for `devbox status`.
fn keep(
    system: &dyn System,
    paths: &Paths,
    status: &str,
    message: &str,
    report: Option<&UpdateReport>,
) {
    let at = system.now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let record = json!({
        "v": 1,
        "at": at,
        "ok": status == "up",
        "message": message,
        "release": report.map(|report| if matches!(report.outcome, UpdateOutcome::RolledBack | UpdateOutcome::Waiting) { report.from.clone() } else { Some(report.to.clone()) }),
    });
    let text = serde_json::to_string_pretty(&record).unwrap_or_default() + "\n";
    let _ = system.write(&paths.state.join("update.json"), text.as_bytes(), 0o644);
}

/// Notes how much was written to the drive under the devbox's pool, which `status` and `doctor`
/// read its pace from.
fn note_drive(system: &dyn System, paths: &Paths) {
    let Some(config) = existing_config(system, paths) else { return };
    let incus = Incus::new(system, &paths.incus_socket);
    let Ok(Some(found)) = incus.instance(config["instance"].as_str().unwrap_or_default()) else {
        return;
    };
    let pool = crate::pool::look(system, &incus, &found, true);
    let now = system.now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    if let Some(drive) = super::drive::under(system, &pool) {
        super::drive::note(system, paths, &drive, i64::try_from(now).unwrap_or(0));
    }
}

/// The last update's result, as `keep` left it.
#[must_use]
pub fn last(system: &dyn System, paths: &Paths) -> Option<Value> {
    read(system, &paths.state.join("update.json")).and_then(|text| serde_json::from_str(&text).ok())
}

/// Tells an Uptime Kuma push monitor how the update went: its URL, without the query it is
/// shown with, and the status and message of this run.
fn push(system: &dyn System, url: &str, status: &str, message: &str) {
    let base = url.split_once('?').map_or(url, |(base, _)| base);
    let url = format!(
        "{base}?status={status}&msg={}",
        encode(message.lines().next().unwrap_or_default())
    );
    let curl =
        Command::new("curl", ["--silent", "--show-error", "--fail", "--max-time", "30", &url])
            .timeout(Duration::from_secs(40));
    let _ = system.run(&curl);
}

/// Percent-encodes a query value.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// The report as people read it: what was done, then how it went.
#[must_use]
pub fn render(report: &UpdateReport) -> String {
    let mut text = String::new();
    for line in &report.done {
        text.push_str(line);
        text.push('\n');
    }
    match report.outcome {
        UpdateOutcome::Planned => {
            text.push_str("Nothing was changed: run it without --dry-run to update.\n");
        }
        UpdateOutcome::UpToDate => {}
        _ => {
            let _ = writeln!(text, "{}.", summary(report));
        }
    }
    text
}
