//! What `up` does inside the VM, through Incus: installing everything (`vm/install.sh` and the
//! files next to it, which are part of this crate) and applying the user's dotfiles.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Desired, Paths, SetupError, fail, files, read};
use crate::config;
use crate::incus::{Exec, ExecOutput, Incus};
use crate::system::System;

/// Where the bundle is put in the VM.
const BUNDLE: &str = "/var/lib/devbox-install";

/// The files of the bundle that are the same for every VM: path in the bundle and content.
const FILES: [(&str, &str); 18] = [
    ("install.sh", include_str!("../../vm/install.sh")),
    ("agents.sh", AGENTS_SCRIPT),
    ("packages.txt", include_str!("../../vm/packages.txt")),
    ("dotfiles.sh", include_str!("../../vm/dotfiles.sh")),
    ("units/devbox-context.service", include_str!("../../vm/units/devbox-context.service")),
    ("units/devbox-context.timer", include_str!("../../vm/units/devbox-context.timer")),
    ("units/devbox-alerts.service", include_str!("../../vm/units/devbox-alerts.service")),
    ("units/devbox-clean.service", include_str!("../../vm/units/devbox-clean.service")),
    ("units/devbox-clean.timer", include_str!("../../vm/units/devbox-clean.timer")),
    ("units/devbox-sync.service", include_str!("../../vm/units/devbox-sync.service")),
    ("units/devbox-sync.timer", include_str!("../../vm/units/devbox-sync.timer")),
    (
        "units/devbox-docker-proxy.service",
        include_str!("../../vm/units/devbox-docker-proxy.service"),
    ),
    ("root/devbox-root", include_str!("../../vm/root/devbox-root")),
    ("rex/devbox.lua", include_str!("../../vm/rex/devbox.lua")),
    ("mac/mac", include_str!("../../vm/mac/mac")),
    ("mac/bridge", include_str!("../../vm/mac/bridge")),
    ("code-server/settings.json", include_str!("../../vm/code-server/settings.json")),
    ("cloud-init.yaml.tmpl", CLOUD_INIT),
];

/// Puts back the agents that do not run (`vm/agents.sh`): part of the bundle, and run on its own
/// when only agents are missing.
pub(crate) const AGENTS_SCRIPT: &str = include_str!("../../vm/agents.sh");

/// The first-boot configuration of a new VM, with `{{user}}` and `{{ssh_keys}}` to fill in.
pub(crate) const CLOUD_INIT: &str = include_str!("../../vm/cloud-init.yaml.tmpl");

/// Which build of `devbox` goes into the VM.
#[derive(Clone, Debug)]
pub(crate) enum Release {
    /// Binaries from a directory on the host.
    Local(PathBuf),
    /// The release installed on the host (`current`), by its tag: what `devbox update` installed.
    Host { dir: PathBuf, tag: String },
    /// A release of the repository, by tag.
    Tag(String),
    /// The build the VM has already, by the name it is installed under.
    Installed(String),
    /// The repository's latest release, found out when installing.
    Latest,
}

/// Everything that decides what is installed into the VM.
#[derive(Clone, Debug)]
pub(crate) struct Provision {
    pub agents: Vec<String>,
    /// Whether the automatic session cleanup is on.
    pub cleanup: bool,
    /// The release installed on the host when the VM was provisioned.
    pub host_release: Option<String>,
    pub release: Release,
    /// The build that was asked for, when one was: remembered, to tell when another is.
    pub asked: Option<String>,
    pub repo: String,
    /// The host's GitHub token, for `gh` in the VM.
    pub github_token: Option<String>,
    /// A fingerprint of all of the above and of the bundle.
    pub stamp: String,
}

impl Provision {
    /// The fingerprint of what would be installed: the bundle, what the options say, and which
    /// GitHub token (by its SHA-256), so that a new one reaches the VM.
    pub fn fingerprint(
        desired: &Desired,
        agents: &[String],
        token: Option<&str>,
        cleanup: bool,
    ) -> String {
        let token = token.map(|token| crate::sha256::hex(token.as_bytes())).unwrap_or_default();
        // Cleanup that is on adds nothing: a host that never switched it off keeps its stamp.
        let off = if cleanup { "" } else { " cleanup-off" };
        let settings =
            format!("{} {} {} {token}{off}", desired.user, desired.ports[0], agents.join(","));
        let mut parts: Vec<&[u8]> = FILES.iter().map(|(_, content)| content.as_bytes()).collect();
        parts.push(settings.as_bytes());
        files::fingerprint(&parts)
    }
}

/// What `up` remembers of the VM it set up: enough to tell whether it has to do it again, and
/// what the options were when they are not given the next time.
pub(crate) fn remembered(system: &dyn System, paths: &Paths) -> Value {
    read(system, &paths.provisioned())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

fn remember(
    system: &dyn System,
    paths: &Paths,
    change: impl FnOnce(&mut Value),
) -> Result<(), SetupError> {
    let mut record = remembered(system, paths);
    if !record.is_object() {
        record = json!({});
    }
    change(&mut record);
    let path = paths.provisioned();
    let text = serde_json::to_string_pretty(&record).unwrap_or_default() + "\n";
    system
        .write(&path, text.as_bytes(), 0o644)
        .map_err(|err| SetupError(format!("{}: {err}", path.display())))
}

/// `value` as one word of a shell command.
pub(crate) fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The VM's user as Incus needs it to run programs and own files.
struct User {
    ids: (u32, u32),
    home: String,
}

struct Inside<'a> {
    incus: &'a Incus<'a>,
    instance: &'a str,
}

impl Inside<'_> {
    fn root(&self, command: &[&str], limit: Duration) -> Result<ExecOutput, SetupError> {
        let exec = Exec {
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            timeout: Some(limit),
            ..Exec::default()
        };
        Ok(self.incus.exec(self.instance, &exec)?)
    }

    fn user(&self, user: &User, script: &str, limit: Duration) -> Result<ExecOutput, SetupError> {
        let exec = Exec {
            command: vec!["sh".to_owned(), "-c".to_owned(), script.to_owned()],
            environment: BTreeMap::from([
                ("HOME".to_owned(), user.home.clone()),
                ("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned()),
                (
                    "GIT_SSH_COMMAND".to_owned(),
                    "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new -o ConnectTimeout=15"
                        .to_owned(),
                ),
                (
                    "PATH".to_owned(),
                    format!("{}/.local/bin:/usr/local/bin:/usr/bin:/bin", user.home),
                ),
            ]),
            user: Some(user.ids),
            cwd: Some(user.home.clone()),
            timeout: Some(limit),
        };
        Ok(self.incus.exec(self.instance, &exec)?)
    }

    fn push(&self, path: &str, data: &[u8], mode: u32) -> Result<(), SetupError> {
        Ok(self.incus.push_file(self.instance, &format!("{BUNDLE}/{path}"), data, mode, (0, 0))?)
    }

    /// Starts the VM if it is not running and waits until programs can be run in it.
    fn ready(&self, system: &dyn System) -> Result<(), SetupError> {
        let status = self.incus.instance(self.instance)?.map(|instance| instance.status);
        let mut restored = false;
        match status.as_deref() {
            None => return fail(format!("there is no instance {}", self.instance)),
            Some("Running") => {}
            Some(_) => {
                // A VM that sleeps with its memory saved wakes up where it was: Incus restores
                // only when the start asks for it, and throws the memory away otherwise.
                let asleep =
                    self.incus.instance(self.instance)?.is_some_and(|found| found.stateful);
                restored = asleep;
                self.incus.change_state(
                    self.instance,
                    "start",
                    asleep,
                    Duration::from_secs(300),
                )?;
            }
        }
        for _ in 0..90 {
            if self.root(&["true"], Duration::from_secs(20)).is_ok_and(|ran| ran.code == 0) {
                // The agent answers before the first boot has finished: the user and the
                // packages of a new VM are there only once cloud-init is done.
                let done = "if command -v cloud-init >/dev/null; then cloud-init status --wait >/dev/null 2>&1; fi; true";
                self.root(&["sh", "-c", done], Duration::from_secs(900))?;
                if restored {
                    self.set_clock(system)?;
                }
                return Ok(());
            }
            system.sleep(Duration::from_secs(2));
        }
        fail(format!(
            "the devbox's VM {} runs, but no program can be run in it: its Incus agent does not answer. One made from a cloud image has the agent; for another image, install `incus-agent` in it.",
            self.instance
        ))
    }

    /// Steps the VM's clock to the host's, first of all after a wake from saved memory: the VM
    /// goes on from the time it went to sleep at until NTP catches up, minutes later, and
    /// everything it writes meanwhile has the wrong time. A failure is said,
    /// never passed over.
    fn set_clock(&self, system: &dyn System) -> Result<(), SetupError> {
        let now = system.now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let set = self.root(&["date", "-u", "-s", &format!("@{now}")], Duration::from_secs(30))?;
        if set.code != 0 {
            return fail(format!(
                "the devbox {} woke from its saved memory, but its clock could not be set to the server's (exit code {}): it is behind by as long as it slept until its time service catches up.\n{}",
                self.instance,
                set.code,
                tail(&set)
            ));
        }
        Ok(())
    }

    fn find_user(&self, name: &str) -> Result<User, SetupError> {
        let script =
            format!("id -u {0} && id -g {0} && getent passwd {0} | cut -d: -f6", quoted(name));
        let found = self.root(&["sh", "-c", &script], Duration::from_secs(30))?;
        let lines: Vec<&str> = found.stdout.lines().collect();
        match (found.code, lines.as_slice()) {
            (0, [uid, gid, home]) => match (uid.parse(), gid.parse()) {
                (Ok(uid), Ok(gid)) => Ok(User { ids: (uid, gid), home: (*home).to_owned() }),
                _ => fail(format!(
                    "the devbox answered something unexpected about the user {name}: {}",
                    found.stdout.trim()
                )),
            },
            _ => fail(format!(
                "there is no user {name} in the devbox {}. Pass the user your work is under with --user, or create it in the devbox.",
                self.instance
            )),
        }
    }
}

/// The last lines of what a script printed, for an error message.
fn tail(output: &ExecOutput) -> String {
    let all = format!("{}{}", output.stdout, output.stderr);
    // Without the progress bars of downloads, which would be all there is to see.
    let lines: Vec<&str> = all
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .collect();
    lines[lines.len().saturating_sub(12)..].join("\n")
}

/// Installs everything into the VM: pushes the bundle and runs its installer.
pub(crate) fn provision(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    desired: &Desired,
    provision: &Provision,
) -> Result<(), SetupError> {
    let inside = Inside { incus, instance: &desired.instance };
    inside.ready(system)?;
    // The VM's clock first: one started from its saved memory other than by the gateway's wake
    // (`incus start`) keeps the time it went to sleep at until NTP's next poll, and apt refuses
    // package lists from "the future". The host's clock is the VM's (the gateway's wake sets it too).
    let now = system.now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let clock = inside.root(&["date", "-u", "-s", &format!("@{now}")], Duration::from_secs(30))?;
    if clock.code != 0 {
        return fail(format!(
            "setting the devbox's clock to the server's failed (exit code {})",
            clock.code
        ));
    }
    // The installer runs as root for the user: there must be one.
    inside.find_user(&desired.user)?;

    // Nothing of an earlier provision is ever read: the bundle is emptied before anything is
    // pushed (a `bin/devbox` an earlier provision pushed would otherwise still be there when
    // one that pushes none runs the installer, which would install it under the new name).
    let emptied = inside.root(&["rm", "-rf", BUNDLE], Duration::from_secs(60))?;
    if emptied.code != 0 {
        return fail(format!(
            "what the last install left in the devbox ({BUNDLE}) could not be removed (exit code {}), so nothing was installed:\n{}",
            emptied.code,
            tail(&emptied)
        ));
    }
    let release = match &provision.release {
        Release::Local(dir) | Release::Host { dir, .. } => {
            let local = match &provision.release {
                Release::Host { tag, .. } => tag.clone(),
                _ => format!("local-{}", &provision.stamp[..8]),
            };
            let path = dir.join("devbox");
            let data = system
                .read(&path)
                .map_err(|err| SetupError(format!("{}: {err}", path.display())))?;
            let sum = crate::sha256::hex(&data);
            if let Release::Host { tag, .. } = &provision.release {
                host_release_is(system, dir, tag, &sum)?;
            }
            inside.root(&["mkdir", "-p", &format!("{BUNDLE}/bin")], Duration::from_secs(30))?;
            inside.push("bin/devbox", &data, 0o755)?;
            // Which release it is and its checksum, beside it: the installer takes the file only
            // with this, and checks both.
            inside.push("bin/devbox.release", format!("{local} {sum}\n").as_bytes(), 0o644)?;
            local
        }
        Release::Tag(tag) | Release::Installed(tag) => tag.clone(),
        Release::Latest => latest_release(system, &provision.repo)?,
    };
    let env = format!(
        "DEVBOX_USER={}\nCODE_PORT={}\nAGENTS={}\nRELEASE={}\nREPO={}\n",
        quoted(&desired.user),
        desired.ports[0],
        quoted(&provision.agents.join(" ")),
        quoted(&release),
        quoted(&provision.repo)
    ) + if provision.cleanup { "" } else { "CLEANUP=off\n" };

    // Incus makes no directories for a file: every one the bundle has is made first.
    let directories: BTreeSet<String> = FILES
        .iter()
        .filter_map(|(path, _)| path.rsplit_once('/'))
        .map(|(directory, _)| format!("{BUNDLE}/{directory}"))
        .collect();
    let mut mkdir = vec!["mkdir", "-p", BUNDLE];
    mkdir.extend(directories.iter().map(String::as_str));
    inside.root(&mkdir, Duration::from_secs(30))?;
    inside.root(&["chmod", "700", BUNDLE], Duration::from_secs(30))?;
    for (path, content) in FILES.iter().filter(|(path, _)| *path != "cloud-init.yaml.tmpl") {
        inside.push(path, content.as_bytes(), 0o644)?;
    }
    inside.push("env", env.as_bytes(), 0o600)?;
    if let Some(token) = &provision.github_token {
        inside.push("github-token", token.as_bytes(), 0o600)?;
    }
    let installed =
        inside.root(&["bash", &format!("{BUNDLE}/install.sh")], Duration::from_secs(2400))?;
    if installed.code != 0 {
        return fail(format!(
            "installing into the devbox failed (exit code {}). The end of what it printed:\n{}\nFix what it complains about and run `devbox up` again; what is installed already is not installed twice.",
            installed.code,
            tail(&installed)
        ));
    }
    remember(system, paths, |record| {
        record["instance"] = json!(desired.instance);
        record["user"] = json!(desired.user);
        record["stamp"] = json!(provision.stamp);
        record["agents"] = json!(provision.agents);
        record["release"] = json!(release);
        record["host_release"] = json!(provision.host_release);
        if let Some(asked) = &provision.asked {
            record["asked"] = json!(asked);
        }
    })
}

/// The version the devbox in a running VM says it is ("1.4.0" of `devbox 1.4.0`), read from
/// it; `None` when it cannot be asked or does not say. What a record or a directory's name says
/// the VM has is not what it runs (one release's devbox can be in the VM under another's
/// name).
pub(crate) fn runs(incus: &Incus, instance: &str, user: &str) -> Option<String> {
    const ASK: &str = r#"h=$(getent passwd "$1" | cut -d: -f6) && exec sudo -u "$1" -H "$h/.local/bin/devbox" --version"#;
    let exec = Exec {
        command: ["sh", "-c", ASK, "sh", user].map(str::to_owned).to_vec(),
        timeout: Some(Duration::from_secs(20)),
        ..Exec::default()
    };
    let ran = incus.exec(instance, &exec).ok().filter(|ran| ran.code == 0)?;
    said_version(&ran.stdout)
}

/// "1.4.0" of what `devbox --version` printed, "devbox 1.4.0".
pub(crate) fn said_version(printed: &str) -> Option<String> {
    let version = printed.lines().next()?.strip_prefix("devbox ")?.trim();
    (!version.is_empty() && !version.contains(' ')).then(|| version.to_owned())
}

/// Whether a devbox that says it is `runs` is the release `tag` ("v1.4.0" and "1.4.0").
pub(crate) fn is_release(tag: &str, runs: &str) -> bool {
    tag.strip_prefix('v') == Some(runs)
}

/// Checks that the host release's devbox, whose SHA-256 is `sum`, is the file of release `tag`:
/// against the release's `SHA256SUMS`, which `devbox update` and `install.sh` keep beside it.
/// Without a sum to check it against, nothing is sent.
fn host_release_is(
    system: &dyn System,
    dir: &std::path::Path,
    tag: &str,
    sum: &str,
) -> Result<(), SetupError> {
    let name = format!("devbox-linux-{}", super::update::arch(system)?);
    let sums = system.read(&dir.join("SHA256SUMS")).unwrap_or_default();
    let sums = String::from_utf8_lossy(&sums);
    let want = sums.lines().find_map(|line| {
        let (want, file) = line.split_once("  ")?;
        (file.trim() == name).then(|| want.trim().to_owned())
    });
    match want {
        Some(want) if want == sum => Ok(()),
        Some(want) => fail(format!(
            "{} is not the devbox of release {tag}: its SHA256SUMS says {want}, and the file is {sum}. Nothing was sent to the devbox. `devbox update --release {tag}` installs the release again.",
            dir.join("devbox").display()
        )),
        None => fail(format!(
            "{} could not be checked: release {tag} has no SHA256SUMS beside it that lists {name}. Nothing was sent to the devbox. `devbox update --release {tag}` installs the release again.",
            dir.join("devbox").display()
        )),
    }
}

/// Records that the VM runs the host's release `tag`, which the gateway brings in at its next
/// wake if the VM was asleep.
pub(crate) fn record_release(
    system: &dyn System,
    paths: &Paths,
    tag: &str,
) -> Result<(), SetupError> {
    remember(system, paths, |record| {
        record["release"] = json!(tag);
        record["host_release"] = json!(tag);
    })
}

/// Records the release the gateway on the host was (re)started with.
pub(crate) fn record_gateway_release(
    system: &dyn System,
    paths: &Paths,
    tag: &str,
) -> Result<(), SetupError> {
    remember(system, paths, |record| record["gateway_release"] = json!(tag))
}

/// A release's number, `v1.2.3` as `(1, 2, 3)`: what says which of two is the newer. `None` for
/// a tag that is no release of devbox (`ssh-v0.1.0`) and for a pre-release (`v1.2.0-rc.1`).
fn number(tag: &str) -> Option<(u64, u64, u64)> {
    let mut parts = tag.strip_prefix('v')?.split('.').map(|part| {
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse::<u64>().ok()).flatten()
    });
    let number = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(number)
}

/// The tag of the repository's latest release of devbox itself: the `v…` release with the
/// highest number that is neither a draft nor a pre-release. The repository has other releases (the SSH client's, tagged
/// `ssh-v…`), so what GitHub calls its latest release is not asked for.
pub(crate) fn latest_release(system: &dyn System, repo: &str) -> Result<String, SetupError> {
    let url = format!("{}/repos/{repo}/releases?per_page=100", crate::github::api(system));
    let curl = crate::system::Command::new(
        "curl",
        ["--silent", "--show-error", "--fail", "--max-time", "30", &url],
    )
    .timeout(Duration::from_secs(40));
    let answer: Value = system
        .run(&curl)
        .ok()
        .filter(crate::system::Output::success)
        .and_then(|output| serde_json::from_slice(&output.stdout).ok())
        .unwrap_or(Value::Null);
    let Some(releases) = answer.as_array() else {
        return fail(format!(
            "the releases of {repo} could not be read from GitHub. Check the network, name a release with --release, or give a directory of binaries built for the devbox with --binaries."
        ));
    };
    // By number, never by place: GitHub does not list them by when each was made (a release made
    // again, or two of the same day, come in another order), so the first can be an older one.
    let newest = releases
        .iter()
        .filter(|release| release["draft"] != true && release["prerelease"] != true)
        .filter_map(|release| release["tag_name"].as_str())
        .max_by_key(|tag| number(tag))
        .filter(|tag| number(tag).is_some());
    match newest {
        Some(tag) => Ok(tag.to_owned()),
        None => fail(format!(
            "{repo} has no release of devbox yet. Name one with --release (a pre-release, say), or give a directory of binaries built for the devbox with --binaries."
        )),
    }
}

/// What the script that updates the dotfiles prints when it could not.
const NOT_UPDATED: &str = "devbox-dotfiles-not-updated";

/// Clones the user's dotfiles into the VM (a checkout that is there is fast-forwarded when that
/// loses nothing, and otherwise left as it is), reads their manifest and applies it. `Some` is
/// what the user should know: that what was applied is not the newest.
pub(crate) fn dotfiles(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    desired: &Desired,
    url: &str,
) -> Result<Option<String>, SetupError> {
    let inside = Inside { incus, instance: &desired.instance };
    inside.ready(system)?;
    let user = inside.find_user(&desired.user)?;
    // A checkout that is there is made the default branch as on GitHub, as a sync does (`devbox
    // dotfiles pull`, the release just installed in the VM): what is not on GitHub kept first in
    // a backup ref and an archive. Not `git pull`, which with the user's `pull.rebase` refuses
    // over any uncommitted change, and fails on a gone branch with git's own words.
    let clone = format!(
        "if [ -d dotfiles/.git ]; then \"$HOME/.local/bin/devbox\" dotfiles pull >&2 || echo {NOT_UPDATED}; else git clone --quiet {} dotfiles; fi",
        quoted(url)
    );
    let cloned = inside.user(&user, &clone, Duration::from_secs(600))?;
    if cloned.code != 0 {
        return fail(format!(
            "the dotfiles could not be cloned into the devbox:\n{}\nThe devbox needs access to the repository: pass --github-token-from gh (or env) so that `gh` in the devbox is signed in, or add the devbox user's SSH key to GitHub.",
            tail(&cloned)
        ));
    }
    let stale = cloned.stdout.lines().any(|line| line == NOT_UPDATED).then(|| {
        // What `devbox dotfiles pull` says is one line, `~/dotfiles <status>: <why>`, and the why
        // names what to do.
        let said = cloned.stderr.split_whitespace().collect::<Vec<_>>().join(" ");
        let why = said
            .split_once(": ")
            .filter(|(head, _)| head.starts_with("~/dotfiles "))
            .map_or(said.as_str(), |(_, why)| why);
        format!(
            "the dotfiles in the devbox could not be updated, so what was there is applied: {}",
            why.chars().take(600).collect::<String>()
        )
    });
    let manifest_path = format!("{}/dotfiles/devbox.toml", user.home);
    let text = incus.pull_file(&desired.instance, &manifest_path)?.map_or_else(
        || "version = 1\n".to_owned(),
        |bytes| String::from_utf8_lossy(&bytes).into_owned(),
    );
    let manifest = match config::dotfiles_manifest("devbox.toml", &text) {
        Ok(parsed) => parsed.value,
        Err(error) => return fail(format!("the dotfiles' devbox.toml is not valid:\n{error}")),
    };
    let optional = |value: &Option<String>| quoted(value.as_deref().unwrap_or_default());
    let env = format!(
        "PACKAGES={}\nINSTALL={}\nBASHRC={}\nGITCONFIG={}\nSETTINGS={}\nKEYBINDINGS={}\nEXTENSIONS={}\nINSTRUCTIONS={}\nSKILLS={}\nCONTEXT_DIR={}\nREX_ACTIONS={}\n",
        quoted(&manifest.vm.packages.join(" ")),
        optional(&manifest.vm.install),
        optional(&manifest.shell.bashrc),
        optional(&manifest.shell.gitconfig),
        optional(&manifest.code_server.settings),
        optional(&manifest.code_server.keybindings),
        optional(&manifest.code_server.extensions),
        optional(&manifest.agents.instructions),
        optional(&manifest.agents.skills),
        quoted(manifest.context.dir.as_deref().unwrap_or("context")),
        optional(&manifest.rex.actions),
    );
    inside.push("dotfiles.env", env.as_bytes(), 0o600)?;
    let applied =
        inside.root(&["bash", &format!("{BUNDLE}/dotfiles.sh")], Duration::from_secs(2400))?;
    if applied.code != 0 {
        return fail(format!(
            "applying the dotfiles failed (exit code {}). The end of what it printed:\n{}",
            applied.code,
            tail(&applied)
        ));
    }
    remember(system, paths, |record| record["dotfiles"] = json!(url))?;
    Ok(stale)
}

/// The script that lets one key in for a user, replacing an older line of the gateway's, and
/// prints the VM's SSH host key.
const TRUST: &str = r#"set -e
u="$1"; h=$(getent passwd "$u" | cut -d: -f6); [ -n "$h" ]
mkdir -p "$h/.ssh"; touch "$h/.ssh/authorized_keys"
{ grep -v ' devbox-gateway$' "$h/.ssh/authorized_keys" || true; [ -z "$2" ] || printf '%s\n' "$2"; } >"$h/.ssh/authorized_keys.devbox"
mv "$h/.ssh/authorized_keys.devbox" "$h/.ssh/authorized_keys"
chown -R "$u:" "$h/.ssh"; chmod 700 "$h/.ssh"; chmod 600 "$h/.ssh/authorized_keys"
cat /etc/ssh/ssh_host_ed25519_key.pub
"#;

/// Lets the gateway's SSH key into the VM, from one address only, and remembers the VM's SSH
/// host key, which the gateway will connect to and to no other.
pub(crate) fn trust(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    desired: &Desired,
    from: &str,
) -> Result<(), SetupError> {
    let path = paths.gateway_ssh().join("upstream_ed25519_key.pub");
    let Some(key) = read(system, &path).map(|public| super::steps::key_of(&public)) else {
        return fail(format!("{} cannot be read: run devbox up again", path.display()));
    };
    let inside = Inside { incus, instance: &desired.instance };
    inside.ready(system)?;
    let line = format!("from=\"{from}\",no-X11-forwarding {key} devbox-gateway");
    let ran =
        inside.root(&["sh", "-c", TRUST, "sh", &desired.user, &line], Duration::from_secs(60))?;
    let host_key: Vec<&str> = ran.stdout.split_whitespace().take(2).collect();
    if ran.code != 0 || host_key.len() != 2 || !host_key[0].starts_with("ssh-") {
        return fail(format!(
            "the gateway's SSH key could not be put into the devbox, or the devbox has no SSH host key to read:\n{}\nIs an SSH server installed in the devbox? `devbox up` installs one into the devbox's VM when it creates it; in an instance you brought, install openssh-server and run this again.",
            tail(&ran)
        ));
    }
    remember(system, paths, |record| {
        record["ssh"]["upstream"] = json!(key);
        record["ssh"]["from"] = json!(from);
        record["ssh"]["host_key"] = json!(host_key.join(" "));
    })
}

/// Puts the ntfy settings into the VM, where `devbox alerts` reads them: the user's
/// `~/.config/devbox/ntfy.toml`, mode 0600.
pub(crate) fn ntfy(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    (instance, user): (&str, &str),
    content: &[u8],
) -> Result<(), SetupError> {
    let inside = Inside { incus, instance };
    inside.ready(system)?;
    let user = inside.find_user(user)?;
    let made = inside.user(&user, "mkdir -p \"$HOME/.config/devbox\"", Duration::from_secs(30))?;
    if made.code != 0 {
        return fail(format!("~/.config/devbox could not be made in the devbox:\n{}", tail(&made)));
    }
    let path = format!("{}/.config/devbox/ntfy.toml", user.home);
    incus.push_file(instance, &path, content, 0o600, user.ids)?;
    remember(system, paths, |record| {
        record["ntfy"] = json!(super::files::fingerprint(&[content]));
    })
}

/// Sets the VM's time zone to `name`, the host's, so that `date`, sshd's "Last login", its logs
/// and its own `status` read like the host, and records it.
pub(crate) fn zone(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    instance: &str,
    name: &str,
) -> Result<(), SetupError> {
    let inside = Inside { incus, instance };
    inside.ready(system)?;
    let set = inside.root(&["timedatectl", "set-timezone", name], Duration::from_secs(30))?;
    if set.code != 0 {
        return fail(format!("the devbox's time zone could not be set to {name}:\n{}", tail(&set)));
    }
    remember(system, paths, |record| record["timezone"] = json!(name))
}

/// Switches the automatic cleanup after closed terminals in the VM: its setting is the file the
/// installer writes, `~/.config/devbox/cleanup` ("off"; on without it), which every cleanup run
/// reads. Nothing else is installed; `stamp` is the install's fingerprint with the setting.
pub(crate) fn cleanup(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    (instance, user): (&str, &str),
    (on, stamp): (bool, &str),
) -> Result<(), SetupError> {
    let inside = Inside { incus, instance };
    inside.ready(system)?;
    let user = inside.find_user(user)?;
    let script = if on {
        "rm -f \"$HOME/.config/devbox/cleanup\""
    } else {
        "mkdir -p \"$HOME/.config/devbox\" && printf 'off\\n' > \"$HOME/.config/devbox/cleanup\""
    };
    let set = inside.user(&user, script, Duration::from_secs(30))?;
    if set.code != 0 {
        return fail(format!(
            "the cleanup setting could not be written in the devbox (exit code {}):\n{}",
            set.code,
            tail(&set)
        ));
    }
    // The installer's own settings say the same, so that running it again from the bundle (a
    // `doctor` fix does) does not put the setting back to what the last install had.
    let env = format!("{BUNDLE}/env");
    if let Some(had) = incus.pull_file(instance, &env)? {
        let mut now = String::new();
        for line in String::from_utf8_lossy(&had).lines().filter(|l| !l.starts_with("CLEANUP=")) {
            now.push_str(line);
            now.push('\n');
        }
        if !on {
            now.push_str("CLEANUP=off\n");
        }
        incus.push_file(instance, &env, now.as_bytes(), 0o600, (0, 0))?;
    }
    remember(system, paths, |record| record["stamp"] = json!(stamp))
}

/// Records that the VM's time zone is `name`, read from it: what `up` knows of it while the VM
/// sleeps.
pub(crate) fn record_zone(
    system: &dyn System,
    paths: &Paths,
    name: &str,
) -> Result<(), SetupError> {
    remember(system, paths, |record| record["timezone"] = json!(name))
}

/// What the metrics script printed, as `name=value` lines.
fn said<'a>(output: &'a ExecOutput, name: &str) -> &'a str {
    output
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .map_or("", str::trim)
}

/// What has the metrics agent's port in the VM, as the script says it:
/// `<unit or -> <program> <pid> <timer or ->`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The systemd unit that started it; `None` for a program no unit started.
    pub unit: Option<String>,
    /// The program's name.
    pub program: String,
    /// Its process id.
    pub pid: String,
    /// The timer that starts the unit or one named after it (one that updates it), if any.
    pub timer: Option<String>,
}

impl Taken {
    /// The script's line; `None` when nothing else has the port.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let unit = words.next()?;
        let named = |word: Option<&str>| word.filter(|word| *word != "-").map(str::to_owned);
        Some(Self {
            unit: named(Some(unit)),
            program: words.next().unwrap_or("a program").to_owned(),
            pid: words.next().unwrap_or("?").to_owned(),
            timer: named(words.next()),
        })
    }

    /// "beszel-agent.service (beszel-agent, pid 812)", or "beszel-agent (pid 812)".
    fn who(&self) -> String {
        match &self.unit {
            Some(unit) => format!("{unit} ({}, pid {})", self.program, self.pid),
            None => format!("{} (pid {})", self.program, self.pid),
        }
    }

    /// Whether there are two to name: the unit and its timer.
    fn two(&self) -> bool {
        self.unit.is_some() && self.timer.is_some()
    }

    /// "beszel-agent.service and beszel-agent-update.timer", or the unit alone.
    fn units(&self) -> String {
        match (&self.unit, &self.timer) {
            (Some(unit), Some(timer)) => format!("{unit} and {timer}"),
            (Some(unit), None) => unit.clone(),
            (None, _) => self.who(),
        }
    }
}

/// What has the agent's port in the VM, from the script's line, and the command that asks what
/// to do about it (never a command for the user to type in the VM).
pub(crate) fn metrics_taken(taken: &str) -> String {
    let port = crate::metrics::PORT;
    let Some(taken) = Taken::parse(taken) else {
        return format!("port {port} in the devbox is taken");
    };
    if taken.unit.is_none() {
        return format!(
            "port {port} in the devbox is taken by {}, which no systemd unit started: `devbox doctor --fix` asks whether to stop it",
            taken.who()
        );
    }
    let timer =
        taken.timer.as_ref().map_or_else(String::new, |timer| format!(", and {timer} updates it"));
    format!(
        "port {port} in the devbox is taken by {}, which devbox did not install{timer}: `devbox doctor --fix` asks whether to stop and disable {}",
        taken.who(),
        if taken.timer.is_some() { "them" } else { "it" }
    )
}

/// The undo of stopping another program on the port: none, and why.
fn freed_undo(taken: &Taken) -> String {
    match &taken.unit {
        Some(_) => format!(
            "none: devbox puts back nothing of another program's, it only adds and removes its own; {} {} installed, disabled",
            taken.units(),
            if taken.two() { "stay" } else { "stays" }
        ),
        None => {
            "none: it was started by hand, outside systemd, and devbox does not know how".to_owned()
        }
    }
}

/// The question `up` puts at a terminal when something else has the agent's port.
#[must_use]
pub(crate) fn metrics_question(taken: &Taken) -> crate::talk::Question {
    let port = crate::metrics::PORT;
    let (now, yes, ask) = match &taken.unit {
        Some(unit) => (
            format!(
                "{} has it{}; devbox did not install {}.",
                taken.who(),
                taken
                    .timer
                    .as_ref()
                    .map_or_else(String::new, |timer| format!(", and {timer} updates it")),
                if taken.timer.is_some() { "them" } else { "it" }
            ),
            format!(
                "devbox stops and disables {} in the devbox ({} files stay), then installs its metrics agent on the port.",
                taken.units(),
                if taken.two() { "their" } else { "its" }
            ),
            format!("Stop {unit} and install devbox's agent?"),
        ),
        None => (
            format!("{} has it, and no systemd unit started it.", taken.who()),
            format!(
                "devbox ends {} in the devbox, then installs its metrics agent on the port.",
                taken.who()
            ),
            format!("Stop {} and install devbox's agent?", taken.program),
        ),
    };
    crate::talk::Question::yes_no(
        format!("Port {port} in the devbox, which devbox's metrics agent needs"),
        ask,
        "the metrics stay off; `devbox doctor` says so, and `devbox doctor --fix` asks again.",
    )
    .now(now)
    .yes(yes)
    .undo(freed_undo(taken))
}

/// What stopping it changed, one change per unit, or the process.
#[must_use]
pub(crate) fn metrics_freed(taken: &Taken) -> Vec<crate::talk::Change> {
    use crate::talk::{Change, Place};
    let port = crate::metrics::PORT;
    let why = format!("it had port {port}, which devbox's metrics agent needs, and you said yes");
    let undo = freed_undo(taken);
    let Some(unit) = &taken.unit else {
        return vec![
            Change::new(
                Place::Devbox,
                format!("{} in the devbox, which no unit started", taken.who()),
                why,
            )
            .before("running")
            .after("ended")
            .undo(undo),
        ];
    };
    let mut changes = vec![
        Change::new(
            Place::Devbox,
            format!("{unit} in the devbox ({}, pid {})", taken.program, taken.pid),
            &why,
        )
        .before(format!("enabled, running on port {port}"))
        .after("stopped and disabled")
        .undo(&undo),
    ];
    if let Some(timer) = &taken.timer {
        changes.push(
            Change::new(
                Place::Devbox,
                format!("{timer} in the devbox, which updated {unit}"),
                format!("it would have started {unit} again on port {port}, and you said yes"),
            )
            .before("enabled")
            .after("stopped and disabled")
            .undo(&undo),
        );
    }
    changes
}

/// Stops what has the port, once that was agreed to.
pub(crate) fn metrics_free(incus: &Incus, instance: &str, taken: &Taken) -> Result<(), SetupError> {
    let inside = Inside { incus, instance };
    let unit = taken.unit.as_deref().unwrap_or("-");
    let timer = taken.timer.as_deref().unwrap_or("-");
    let ran = metrics_script(&inside, &["free", unit, &taken.pid, timer], Duration::from_secs(60))?;
    if ran.code != 0 {
        return fail(format!(
            "{} could not be stopped in the devbox (exit code {}):\n{}",
            taken.units(),
            ran.code,
            tail(&ran)
        ));
    }
    Ok(())
}

/// Runs the metrics script in the VM as root.
fn metrics_script(
    inside: &Inside,
    args: &[&str],
    limit: Duration,
) -> Result<ExecOutput, SetupError> {
    let mut command = vec!["sh", "-c", crate::metrics::SCRIPT, "sh"];
    command.extend_from_slice(args);
    inside.root(&command, limit)
}

/// Installs the metrics agent in the VM for the hub's `key`: its user, the key, the unit and the
/// pinned version, started and asked for its version. `Some` is what kept it from being
/// installed, which the user should know and which does not stop `up`: something else on its
/// port (nothing is changed then), a download that failed (`devbox maintain` tries again), an
/// agent that does not answer.
pub(crate) fn metrics_on(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    instance: &str,
    key: &str,
) -> Result<Option<String>, SetupError> {
    use crate::metrics::{PORT, VERSION, checksum};
    let inside = Inside { incus, instance };
    inside.ready(system)?;
    let (kind, blob) = key.split_once(' ').unwrap_or((key, ""));
    let (amd64, arm64) =
        (checksum("amd64").unwrap_or_default(), checksum("arm64").unwrap_or_default());
    let ran = metrics_script(
        &inside,
        &["on", kind, blob, VERSION, amd64, arm64, crate::metrics::UNIT],
        Duration::from_secs(600),
    )?;
    let (state, why) = match ran.code {
        0 => ("installed", None),
        3 => (
            "blocked",
            Some(format!(
                "metrics: no agent was installed: {}.",
                metrics_taken(said(&ran, "taken"))
            )),
        ),
        4 => (
            "pending",
            Some(format!(
                "metrics: Beszel's agent {VERSION} could not be downloaded ({}); everything else of it is in place, and `devbox maintain` in the devbox tries again",
                last_line(&ran.stderr)
            )),
        ),
        5 => (
            "pending",
            Some(format!(
                "metrics: the agent is installed and does not answer on port {PORT} in the devbox. There: `journalctl -u devbox-metrics`"
            )),
        ),
        code => {
            return fail(format!(
                "the metrics agent could not be set up in the devbox (exit code {code}):\n{}\n`devbox up --no-metrics` goes on without it.",
                tail(&ran)
            ));
        }
    };
    remember(system, paths, |record| {
        record["metrics"] = json!({
            "key": key,
            "stamp": crate::metrics::stamp(key),
            "state": state,
            "version": Some(said(&ran, "version")).filter(|version| !version.is_empty()),
            "why": why.as_deref().map(|why| why.trim_start_matches("metrics: ")),
            "taken": Some(said(&ran, "taken")).filter(|taken| !taken.is_empty()),
        });
    })?;
    Ok(why)
}

fn last_line(text: &str) -> &str {
    text.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or("no reason was given")
}

/// Removes the metrics agent from the VM: the service, its user, the binary and its state.
pub(crate) fn metrics_off(
    system: &dyn System,
    paths: &Paths,
    incus: &Incus,
    desired: &Desired,
) -> Result<(), SetupError> {
    let inside = Inside { incus, instance: &desired.instance };
    inside.ready(system)?;
    let ran = metrics_script(&inside, &["off"], Duration::from_secs(120))?;
    if ran.code != 0 {
        return fail(format!(
            "the metrics agent could not be removed from the devbox (exit code {}):\n{}",
            ran.code,
            tail(&ran)
        ));
    }
    remember(system, paths, |record| {
        if let Some(record) = record.as_object_mut() {
            record.remove("metrics");
        }
    })
}

/// Removes the metrics agent from a VM that runs, for `down`; `false` when it does not run, and
/// is not woken for it.
pub(crate) fn metrics_gone(incus: &Incus, instance: &str) -> Result<bool, SetupError> {
    if incus.instance(instance)?.is_none_or(|found| found.status != "Running") {
        return Ok(false);
    }
    let ran = metrics_script(&Inside { incus, instance }, &["off"], Duration::from_secs(120))?;
    if ran.code != 0 {
        return fail(format!(
            "the metrics agent could not be removed from {instance}:\n{}",
            tail(&ran)
        ));
    }
    Ok(true)
}

/// Which of `agents` do not run as `user` in a VM that runs: each with whether its program is
/// there at all. `None` when no program can be run in the VM right now.
pub(crate) fn agents_not_running(
    incus: &Incus,
    instance: &str,
    user: &str,
    agents: &[String],
) -> Option<Vec<(String, bool)>> {
    const SCRIPT: &str = r#"u=$1; shift; h=$(getent passwd "$u" | cut -d: -f6)
as() { sudo -u "$u" -H env "PATH=$h/.local/bin:/usr/local/bin:/usr/bin:/bin" "$@"; }
for a; do as timeout 20 sh -c "$a --version" >/dev/null 2>&1 && continue
  as sh -c "command -v $a" >/dev/null 2>&1 && echo "there $a" || echo "missing $a"; done"#;
    if agents.is_empty() || incus.instance(instance).ok()??.status != "Running" {
        return Some(Vec::new());
    }
    let mut command = vec!["sh", "-c", SCRIPT, "agents", user];
    command.extend(agents.iter().map(String::as_str));
    let ran = Inside { incus, instance }.root(&command, Duration::from_secs(120)).ok()?;
    (ran.code == 0).then(|| {
        ran.stdout
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter(|(_, agent)| agents.iter().any(|wanted| wanted == agent))
            .map(|(state, agent)| (agent.to_owned(), state == "there"))
            .collect()
    })
}

/// Puts back the agents that do not run, and only them (`vm/agents.sh`); then each must run.
pub(crate) fn put_back_agents(
    system: &dyn System,
    incus: &Incus,
    desired: &Desired,
    agents: &[String],
) -> Result<(), SetupError> {
    let inside = Inside { incus, instance: &desired.instance };
    inside.ready(system)?;
    let mut command = vec!["bash", "-c", AGENTS_SCRIPT, "agents.sh", desired.user.as_str()];
    command.extend(agents.iter().map(String::as_str));
    let ran = inside.root(&command, Duration::from_secs(1200))?;
    if ran.code != 0 {
        return fail(format!(
            "putting back {} failed (exit code {}). The end of what it printed:\n{}\nRun `devbox up` again once that is fixed.",
            agents.join(" and "),
            ran.code,
            tail(&ran)
        ));
    }
    Ok(())
}

/// How the metrics agent is in a VM that runs: the script's `name=value` lines, or `None` when
/// no program can be run in the VM right now.
pub(crate) fn metrics_state(incus: &Incus, instance: &str) -> Option<BTreeMap<String, String>> {
    let ran =
        metrics_script(&Inside { incus, instance }, &["state"], Duration::from_secs(30)).ok()?;
    (ran.code == 0).then(|| {
        ran.stdout
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.trim().to_owned()))
            .collect()
    })
}

/// Takes the gateway's key out of the VM again; `false` when the VM is not running to be asked.
pub(crate) fn distrust(incus: &Incus, instance: &str, user: &str) -> Result<bool, SetupError> {
    if incus.instance(instance)?.is_none_or(|found| found.status != "Running") {
        return Ok(false);
    }
    let inside = Inside { incus, instance };
    let ran = inside.root(&["sh", "-c", TRUST, "sh", user, ""], Duration::from_secs(60))?;
    Ok(ran.code == 0)
}

/// The host config with the VM's SSH host key in it, once it is known.
pub(crate) fn with_host_key(system: &dyn System, paths: &Paths, content: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(content);
    let record = remembered(system, paths);
    let Some(key) = record["ssh"]["host_key"].as_str() else { return content.to_vec() };
    // One recorded before gives way to the key the VM has now: in [vm] only, since
    // [host_shell] has a key of the same name, the host's own.
    let mut table = String::new();
    let text: String = text
        .split_inclusive('\n')
        .filter(|line| {
            if line.starts_with('[') {
                line.trim().clone_into(&mut table);
            }
            !(table == "[vm]" && line.starts_with("ssh_host_key = "))
        })
        .collect();
    // The keys of a section are in alphabetical order: this one goes before ssh_port.
    text.replacen("\nssh_port = ", &format!("\nssh_host_key = {key:?}\nssh_port = "), 1)
        .into_bytes()
}

/// Lets the user's own keys in through the gateway's SSH server, and remembers that it did.
pub(crate) fn seed(system: &dyn System, paths: &Paths, lines: &[String]) -> Result<(), SetupError> {
    let mut text = read(system, &paths.authorized_keys()).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    super::ssh::write_authorized_keys(system, paths, &text)?;
    remember(system, paths, |record| record["ssh"]["seeded"] = json!(true))
}
