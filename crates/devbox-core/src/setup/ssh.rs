//! `devbox ssh keys` and `devbox ssh status`: the computers that may log in through the
//! gateway's SSH server, and how that server stands. The keys are the lines of
//! `/etc/devbox/authorized_keys`, which the gateway reads again whenever it changes. The file
//! belongs to root and is readable by the gateway's group (`authorized_keys_owner`).

use std::fmt::Write as _;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::{Paths, SetupError, existing_config, fail, read};
use crate::system::{Command, System};
use crate::time;

/// Which host to look at.
#[derive(Clone, Debug, Default)]
pub struct SshOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
}

/// One key that is let in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SshKey {
    /// The computer's name, as it was paired.
    pub name: String,
    /// The kind of key: `ED25519`, `ECDSA`, `RSA`.
    pub kind: String,
    /// Its fingerprint, as `ssh-keygen -l` prints it.
    pub fingerprint: String,
    /// The day it was let in; `None` for a line that does not say.
    pub paired: Option<String>,
    /// When it last logged in (Unix time, ms); `None` when it never did.
    #[serde(rename = "lastUsed")]
    pub last_used: Option<i64>,
    /// Who let it in: `server` (this command, or `up`), or `devrex` (DevRex's settings).
    #[serde(rename = "letInBy")]
    pub let_in_by: String,
    /// The public key itself (`ssh-ed25519 AAAA…`), not a secret: a removal keeps it, so that
    /// its undo lets exactly this key in again. Not in `--json`.
    #[serde(skip)]
    pub key: String,
}

/// The keys that are let in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SshKeysReport {
    /// The version of this report's shape.
    pub v: u32,
    /// The SSH host, for the hint when no key is there.
    pub host: String,
    /// The keys, in the order of the file.
    pub keys: Vec<SshKey>,
    /// The host's time zone, which "last used" is shown in; not in `--json`.
    #[serde(skip)]
    pub zone: crate::zone::Zone,
    /// When the report was made (Unix time, s), which "not used for" counts from; not in `--json`.
    #[serde(skip)]
    pub now: i64,
}

/// A key that was added or removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SshKeyChange {
    /// The version of this report's shape.
    pub v: u32,
    /// `added`, `renamed` or `removed`.
    pub change: String,
    /// The keys it was done to.
    pub keys: Vec<SshKey>,
    /// For a rename, the name before, for its undo. Not in `--json`.
    #[serde(skip)]
    pub was: Option<String>,
}

/// How the SSH server of this devbox stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SshStatusReport {
    /// The version of this report's shape.
    pub v: u32,
    /// The SSH host.
    pub host: String,
    /// The fingerprint of the gateway's SSH host key; `None` when the gateway has made none yet.
    #[serde(rename = "hostKey")]
    pub host_key: Option<String>,
    /// Whether `devbox up` put the gateway's current key into the VM.
    #[serde(rename = "vmAcceptsGateway")]
    pub vm_accepts_gateway: bool,
    /// Whether the VM's SSH host key is recorded for the gateway to check.
    #[serde(rename = "vmHostKeyRecorded")]
    pub vm_host_key_recorded: bool,
    /// How many keys are let in.
    pub paired: usize,
    /// The user in the VM, which `ssh` logs in as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Each key a device offered and never signed with, the last time, newest first; empty when
    /// none has, or the gateway does not say.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unsigned: Vec<Unsigned>,
    /// The host's time zone, which those times are shown in; not in `--json`.
    #[serde(skip)]
    pub zone: crate::zone::Zone,
}

/// A key the gateway accepted from a device that then never signed with it: the device's SSH
/// agent offered the public half without the private one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Unsigned {
    /// The device it is.
    pub name: String,
    /// Its fingerprint.
    pub fingerprint: String,
    /// The address it came from.
    pub from: String,
    /// When (Unix ms).
    pub at: i64,
}

impl Unsigned {
    /// "the key laptop was offered from 198.51.100.7 at 21:58 EST and never signed with: the
    /// device's agent has no private half for it".
    #[must_use]
    pub fn sentence(&self, zone: &crate::zone::Zone) -> String {
        format!(
            "the key {} was offered from {} at {} and never signed with: the device's agent has no private half for it (on a Mac, `ssh-add -l` says what it holds)",
            self.name,
            self.from,
            zone.clock(self.at / 1000)
        )
    }
}

/// The keys a device offered and never signed with, in a `/__devbox/status`; empty when it says
/// nothing of them.
#[must_use]
pub(crate) fn unsigned_in(status: &Value) -> Vec<Unsigned> {
    serde_json::from_value(status["ssh"]["unsigned"].clone()).unwrap_or_default()
}

struct Line {
    key: String,
    name: String,
    paired: Option<String>,
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> SetupError + '_ {
    move |err| SetupError(format!("{}: {err}", path.display()))
}

/// The lines of `authorized_keys` that are keys.
fn lines(system: &dyn System, paths: &Paths) -> Vec<Line> {
    let text = read(system, &paths.authorized_keys()).unwrap_or_default();
    let mut found = Vec::new();
    for line in
        text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let mut words = line.splitn(3, ' ');
        let (Some(kind), Some(blob)) = (words.next(), words.next()) else { continue };
        let comment = words.next().unwrap_or_default().trim();
        let (name, paired) = match comment.rsplit_once(" paired ") {
            Some((name, date)) => (name, Some(date.to_owned())),
            None => (comment, None),
        };
        found.push(Line { key: format!("{kind} {blob}"), name: name.to_owned(), paired });
    }
    found
}

/// What `ssh-keygen -l` says of a key: its size in bits, its fingerprint and its kind.
fn describe(system: &dyn System, key: &str) -> Option<(u32, String, String)> {
    let command = Command::new("ssh-keygen", ["-l", "-f", "/dev/stdin"]).stdin(format!("{key}\n"));
    let output = system.run(&command).ok().filter(crate::system::Output::success)?;
    let text = output.text();
    let mut words = text.split_whitespace();
    let (bits, fingerprint) = (words.next()?.parse().ok()?, words.next()?.to_owned());
    let kind = text.rsplit_once('(')?.1.trim_end_matches(')').to_owned();
    Some((bits, fingerprint, kind))
}

fn last_uses(system: &dyn System, paths: &Paths) -> Value {
    read(system, &paths.gateway_ssh().join("keys-used.json"))
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

/// The computers that DevRex's settings let in, or put out (`out`), in a `/__devbox/status` as
/// this server gets it.
fn in_devrex(status: &Value) -> Vec<(String, String, bool)> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    status["ssh"]["computers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| (text(&c["name"]), text(&c["fingerprint"]), c["out"] == Value::Bool(true)))
        .collect()
}

fn listed(system: &dyn System, paths: &Paths, lines: &[Line]) -> Vec<SshKey> {
    let used = last_uses(system, paths);
    lines
        .iter()
        .map(|line| {
            let (_, fingerprint, kind) = describe(system, &line.key)
                .unwrap_or_else(|| (0, "(not a key ssh-keygen reads)".to_owned(), "?".to_owned()));
            SshKey {
                name: line.name.clone(),
                kind,
                last_used: last_used(&used, &fingerprint),
                fingerprint,
                paired: line.paired.clone(),
                let_in_by: "server".to_owned(),
                key: line.key.clone(),
            }
        })
        .collect()
}

/// When a key last logged in (Unix ms), as the gateway records it.
fn last_used(used: &Value, fingerprint: &str) -> Option<i64> {
    used["keys"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["fingerprint"] == fingerprint)
        .and_then(|entry| entry["at"].as_i64())
}

fn ssh_host(system: &dyn System, paths: &Paths) -> Result<(Value, String), SetupError> {
    let Some(config) = existing_config(system, paths) else {
        return fail(format!(
            "this server is not set up: {} is missing or not valid. On the server, `devbox up` sets it up, asking for the domain and the rest.",
            paths.config().display()
        ));
    };
    let host = config["hosts"]["ssh"].as_str().unwrap_or_default().to_owned();
    Ok((config, host))
}

/// `devbox ssh keys`: every key that is let in, by this server and by DevRex's settings, whose
/// word is the last: a computer that was put out there is not listed.
///
/// # Errors
///
/// When the host is not set up.
pub fn keys(system: &dyn System, options: &SshOptions) -> Result<SshKeysReport, SetupError> {
    let paths = &options.paths;
    let (config, host) = ssh_host(system, paths)?;
    let devrex = super::inspect::gateway_status(system, &config)
        .map(|status| in_devrex(&status))
        .unwrap_or_default();
    let mut keys = listed(system, paths, &lines(system, paths));
    keys.retain(|key| !devrex.iter().any(|(_, of, out)| *out && *of == key.fingerprint));
    let used = last_uses(system, paths);
    for (name, fingerprint, out) in devrex {
        match keys.iter_mut().find(|key| key.fingerprint == fingerprint) {
            Some(key) => key.name = name,
            None if out => {}
            None => keys.push(SshKey {
                name,
                kind: "?".to_owned(),
                last_used: last_used(&used, &fingerprint),
                fingerprint,
                paired: None,
                let_in_by: "devrex".to_owned(),
                key: String::new(),
            }),
        }
    }
    Ok(SshKeysReport {
        v: 1,
        host,
        keys,
        zone: crate::zone::Zone::load(system),
        now: unix_now(system),
    })
}

/// The group the gateway runs in, which may read the key file: its id, when it exists.
fn gateway_group(system: &dyn System) -> Option<u32> {
    let output = system.run(&Command::new("getent", ["group", "devbox-gateway"])).ok()?;
    if !output.success() {
        return None;
    }
    output.text().split(':').nth(2)?.trim().parse().ok()
}

/// Writes the key file as `authorized_keys_owner` says.
pub(crate) fn write_authorized_keys(
    system: &dyn System,
    paths: &Paths,
    text: &str,
) -> Result<(), SetupError> {
    write_for_gateway(system, &paths.authorized_keys(), text)
}

/// Writes a file of the config directory that the gateway reads and must not write: root's,
/// readable by the gateway's group.
pub(crate) fn write_for_gateway(
    system: &dyn System,
    path: &Path,
    text: &str,
) -> Result<(), SetupError> {
    let path = path.to_path_buf();
    // Whoever owned it keeps it; a new one is root's, readable by the gateway's group. Nobody
    // else may write it: the gateway lets nobody in from a file others could change.
    let owner = system
        .metadata(&path)
        .map(|meta| (meta.uid, meta.gid))
        .ok()
        .or_else(|| gateway_group(system).map(|gid| (0, gid)));
    system.write(&path, text.as_bytes(), 0o640).map_err(io(&path))?;
    if let Some((uid, gid)) = owner {
        system.set_owner(&path, uid, gid).map_err(io(&path))?;
    }
    Ok(())
}

/// Writes `authorized_keys`.
fn store(system: &dyn System, paths: &Paths, lines: &[Line]) -> Result<(), SetupError> {
    let mut text = String::new();
    for line in lines {
        text.push_str(&line.key);
        if !line.name.is_empty() {
            text.push(' ');
            text.push_str(&line.name);
        }
        if let Some(date) = &line.paired {
            text.push_str(" paired ");
            text.push_str(date);
        }
        text.push('\n');
    }
    write_authorized_keys(system, paths, &text)
}

/// `devbox ssh keys add`: lets a key in. `key` is a public key line or a file
/// that holds one; `name` is the computer's name (the key's comment when not given).
///
/// # Errors
///
/// When it is not one public key of a kind that is accepted (ed25519, ECDSA, RSA of at least
/// 3072 bits), or the file cannot be written.
pub(crate) fn add_key(
    system: &dyn System,
    options: &SshOptions,
    key: &str,
    name: Option<&str>,
) -> Result<SshKeyChange, SetupError> {
    let (key, comment) = accepted(system, key).map_err(SetupError)?;
    let paths = &options.paths;
    let rename = name.is_some();
    let name = name.map_or(comment.as_str(), str::trim);
    let name = if name.is_empty() { "key" } else { name };
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
        return fail("the name must be at most 64 printable characters on one line.");
    }
    let mut all = lines(system, paths);
    let today = time::date(super::now(system), 0);
    let mut was = None;
    let change = if let Some(existing) = all.iter_mut().find(|line| line.key == key) {
        if rename && existing.name != name {
            was = Some(std::mem::replace(&mut existing.name, name.to_owned()));
            "renamed"
        } else {
            "there"
        }
    } else {
        all.push(Line { key: key.clone(), name: name.to_owned(), paired: Some(today) });
        "added"
    };
    store(system, paths, &all)?;
    let changed: Vec<Line> = all.into_iter().filter(|line| line.key == key).collect();
    Ok(SshKeyChange { v: 1, change: change.to_owned(), keys: listed(system, paths, &changed), was })
}

/// `devbox ssh keys remove`: takes a key away, by its name or fingerprint. The gateway closes the
/// connections that came in with it within two seconds.
///
/// # Errors
///
/// When no key of this server's is named so.
pub(crate) fn remove_key(
    system: &dyn System,
    options: &SshOptions,
    which: &str,
) -> Result<SshKeyChange, SetupError> {
    let paths = &options.paths;
    let all = lines(system, paths);
    let described = listed(system, paths, &all);
    let (mut kept, mut removed) = (Vec::new(), Vec::new());
    for (line, key) in all.into_iter().zip(described) {
        if key.name == which || key.fingerprint == which {
            removed.push(key);
        } else {
            kept.push(line);
        }
    }
    if removed.is_empty() {
        let in_settings = keys(system, options).is_ok_and(|report| {
            report.keys.iter().any(|key| key.name == which || key.fingerprint == which)
        });
        return fail(if in_settings {
            format!("{which} was let in by DevRex: remove it there, in Settings, Computers.")
        } else {
            format!(
                "no key is named {which} or has that fingerprint: `devbox ssh keys` lists them."
            )
        });
    }
    store(system, paths, &kept)?;
    Ok(SshKeyChange { v: 1, change: "removed".to_owned(), keys: removed, was: None })
}

/// One public key given as a line, or a file that holds one (`-`: standard input), checked:
/// the key (`<kind> <blob>`) and its comment. The reason is for a person.
pub(crate) fn accepted(system: &dyn System, key: &str) -> Result<(String, String), String> {
    let text = if key == "-" {
        // A key pasted into a terminal, or piped in.
        read(system, Path::new("/dev/stdin")).unwrap_or_default()
    } else if key.contains(' ') {
        key.to_owned()
    } else {
        read(system, Path::new(key)).unwrap_or_else(|| key.to_owned())
    };
    let given: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    // A fingerprint names a key but is not one: it cannot be checked against what a computer
    // proves when it logs in.
    if given.iter().any(|line| line.starts_with("SHA256:") || line.starts_with("MD5:")) {
        return Err(
            "that is a key's fingerprint, not the key: give the public key itself (the line in ~/.ssh/id_ed25519.pub on that computer).".to_owned(),
        );
    }
    let [line] = given.as_slice() else {
        return Err(
            "give one public key: a line like `ssh-ed25519 AAAA… name`, or a file that holds one (~/.ssh/id_ed25519.pub).".to_owned(),
        );
    };
    let mut words = line.splitn(3, ' ');
    let (kind, blob, comment) = (
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default().trim(),
    );
    let accepted = matches!(
        kind,
        "ssh-ed25519"
            | "ssh-rsa"
            | "ecdsa-sha2-nistp256"
            | "ecdsa-sha2-nistp384"
            | "ecdsa-sha2-nistp521"
    );
    let key = format!("{kind} {blob}");
    let described = if accepted && !blob.is_empty() { describe(system, &key) } else { None };
    let Some((bits, _, _)) = described else {
        return Err(
            "that is not a public key devbox accepts: ssh-ed25519, ecdsa-sha2-nistp256/384/521 or ssh-rsa, on one line and without options in front.".to_owned(),
        );
    };
    if kind == "ssh-rsa" && bits < 3072 {
        return Err(format!(
            "an RSA key of {bits} bits is too short: at least 3072, or better an ed25519 key (`ssh-keygen -t ed25519`)."
        ));
    }
    let name = if comment.is_empty() { "key" } else { comment };
    Ok((key, name.to_owned()))
}

/// `devbox ssh status`: the SSH host, the gateway's host key, whether the VM lets the gateway
/// in, and how many keys are let in.
///
/// # Errors
///
/// When the host is not set up.
pub fn status(system: &dyn System, options: &SshOptions) -> Result<SshStatusReport, SetupError> {
    let paths = &options.paths;
    let (config, host) = ssh_host(system, paths)?;
    let public = |name: &str| {
        read(system, &paths.gateway_ssh().join(name))
            .map(|line| line.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
            .filter(|key| key.contains(' '))
    };
    let host_key = public("host_ed25519_key.pub")
        .and_then(|key| describe(system, &key))
        .map(|(_, fingerprint, _)| fingerprint);
    let record = super::vm::remembered(system, paths);
    let upstream = public("upstream_ed25519_key.pub");
    let user = super::vm_user(&config, &record);
    let unsigned = existing_config(system, paths)
        .and_then(|config| super::inspect::gateway_status(system, &config))
        .map(|status| unsigned_in(&status))
        .unwrap_or_default();
    Ok(SshStatusReport {
        v: 1,
        unsigned,
        zone: crate::zone::Zone::load(system),
        host,
        host_key,
        vm_accepts_gateway: upstream.is_some()
            && record["ssh"]["upstream"].as_str() == upstream.as_deref(),
        vm_host_key_recorded: config["vm"]["ssh_host_key"].is_string(),
        paired: keys(system, options)?.keys.len(),
        user,
    })
}

/// An address the gateway's SSH server has banned now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Ban {
    /// The address.
    pub address: String,
    /// When the ban ends (Unix ms).
    pub until: i64,
    /// What its connections did: "5 logins that failed: not a key of the devbox".
    pub after: String,
    /// It is the house's own address, where the SSH host's name points.
    pub house: bool,
    /// It could be the user's: a key that is let in came from it, or it is in the house's range.
    /// A ban that is not is a stranger's, a scanner on the internet, and nothing to do. A gateway
    /// from before it says nothing, which is taken as could be.
    #[serde(default = "could_be")]
    pub yours: bool,
}

const fn could_be() -> bool {
    true
}

impl Ban {
    /// "203.0.113.7 until 13:38 EST, after 5 logins that failed: not a key of the devbox",
    /// in the host's zone, and that it is the house's when it is.
    #[must_use]
    pub fn sentence(&self, zone: &crate::zone::Zone) -> String {
        let mut text = format!(
            "{} until {}, after {}",
            self.address,
            zone.clock(self.until / 1000),
            self.after
        );
        if self.house {
            text.push_str(" (the house's own address: every device at home is shut out)");
        }
        text
    }
}

/// The addresses the gateway's SSH server has banned now; `None` when the gateway cannot be
/// asked.
#[must_use]
pub fn bans(system: &dyn System, paths: &Paths) -> Option<Vec<Ban>> {
    let config = existing_config(system, paths)?;
    bans_in(&super::inspect::gateway_status(system, &config)?)
}

/// The bans in a `/__devbox/status`: `None` when it says nothing of them (an older gateway).
pub(crate) fn bans_in(status: &Value) -> Option<Vec<Ban>> {
    serde_json::from_value(status["ssh"]["bannedAddresses"].clone()).ok()
}

/// What `devbox ssh unban` did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnbanReport {
    /// The version of this report's shape.
    pub v: u32,
    /// The address.
    pub address: String,
    /// Its ban, as it was; `None` when it was not banned (or the gateway could not say).
    pub was: Option<Ban>,
    /// The gateway lifted it, and said so.
    pub lifted: bool,
    /// The host's time zone, which the ban's end is shown in; not in `--json`.
    #[serde(skip)]
    pub zone: crate::zone::Zone,
}

/// How long `devbox ssh unban` waits for the gateway to say the ban is gone: it reads its files
/// every two seconds.
const UNBAN_WAIT_SECS: u64 = 6;

/// `devbox ssh unban <address>`: lifts the gateway's SSH ban of an address. It writes
/// `ssh-unban.json`, which the gateway reads within two seconds, and asks it until the ban is
/// gone. A ban that comes after this stands.
///
/// # Errors
///
/// When `address` is not an IP address, the host is not set up, or the file cannot be written.
pub fn unban(
    system: &dyn System,
    options: &SshOptions,
    address: &str,
) -> Result<UnbanReport, SetupError> {
    let paths = &options.paths;
    let Ok(ip) = address.trim().parse::<std::net::IpAddr>() else {
        return fail(format!(
            "{address} is not an IP address: `devbox status` lists the banned ones, like 203.0.113.7."
        ));
    };
    let address = ip.to_string();
    ssh_host(system, paths)?;
    let banned = |system: &dyn System| {
        bans(system, paths).map(|bans| bans.into_iter().find(|ban| ban.address == address))
    };
    let was = banned(system).flatten();
    let now = super::now(system).saturating_mul(1000);
    // What was asked before stays for a day, so that two unbans in a row both count.
    let mut asked: Vec<Value> = read(system, &paths.ssh_unban())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|file| file["unban"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry["address"] != address.as_str())
        .filter(|entry| entry["at"].as_i64().is_some_and(|at| now - at < 24 * 3600 * 1000))
        .collect();
    asked.push(serde_json::json!({"address": address, "at": now}));
    let file = serde_json::json!({"v": 1, "unban": asked});
    write_for_gateway(system, &paths.ssh_unban(), &format!("{file}\n"))?;
    let mut lifted = was.is_none();
    if was.is_some() {
        for _ in 0..UNBAN_WAIT_SECS {
            system.sleep(std::time::Duration::from_secs(1));
            if banned(system).is_some_and(|ban| ban.is_none()) {
                lifted = true;
                break;
            }
        }
    }
    Ok(UnbanReport { v: 1, address, was, lifted, zone: crate::zone::Zone::load(system) })
}

/// What `devbox ssh unban` did, in a sentence.
pub(crate) fn render_unban(report: &UnbanReport, program: &str) -> String {
    match (&report.was, report.lifted) {
        (None, _) => format!("{} is not banned: nothing to lift.\n", report.address),
        (Some(ban), true) => {
            format!("Lifted the ban on {}. It may connect again.\n", ban.sentence(&report.zone))
        }
        (Some(ban), false) => format!(
            "Asked the gateway to lift the ban on {}; it has not said it did. Is it running? `{program} status` says.\n",
            ban.sentence(&report.zone)
        ),
    }
}

/// The keys as a table.
pub(crate) fn render_keys(report: &SshKeysReport) -> String {
    if report.keys.is_empty() {
        return format!(
            "No computer is let in to {} yet. In DevRex, Settings, Computers lets one in; or on the server, `devbox ssh keys add`.\n",
            report.host
        );
    }
    let width = report.keys.iter().map(|key| key.name.chars().count()).max().unwrap_or(0).max(4);
    let mut out = format!(
        "{:<width$}  {:<7}  {:<50}  {:<11}  {:<10}  LAST USED\n",
        "NAME", "TYPE", "FINGERPRINT", "LET IN BY", "SINCE"
    );
    for key in &report.keys {
        let used =
            key.last_used.map_or_else(|| "never".to_owned(), |at| report.zone.stamp(at / 1000));
        let _ = writeln!(
            out,
            "{:<width$}  {:<7}  {:<50}  {:<11}  {:<10}  {used}",
            key.name,
            key.kind,
            key.fingerprint,
            if key.let_in_by == "devrex" { "DevRex" } else { "this server" },
            key.paired.as_deref().unwrap_or("-")
        );
    }
    // A key that was not used for weeks is said, and stays: nothing removes a key but its user.
    for key in &report.keys {
        let weeks = key.last_used.map_or(0, |at| (report.now - at / 1000) / (7 * 86_400));
        if weeks >= UNUSED_WEEKS {
            let how = if key.let_in_by == "devrex" {
                "in DevRex, Settings, Computers".to_owned()
            } else {
                format!("`devbox ssh keys remove {}`", super::quoted(&key.name))
            };
            let _ = writeln!(
                out,
                "Not used for {weeks} weeks: {}. A key stays let in until you take it away: {how}",
                key.name
            );
        }
    }
    out
}

/// From how many weeks without a login the keys' table says that a key was not used.
const UNUSED_WEEKS: i64 = 2;

pub(super) fn unix_now(system: &dyn System) -> i64 {
    system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// What was done to a key, in a sentence.
pub(crate) fn render_change(report: &SshKeyChange) -> String {
    let mut out = String::new();
    for key in &report.keys {
        let line = match report.change.as_str() {
            "added" => format!(
                "Added {} ({} {}). It can log in now: ssh devbox\n",
                key.name, key.kind, key.fingerprint
            ),
            "renamed" => format!(
                "That key was there already; it is now named {} ({}).\n",
                key.name, key.fingerprint
            ),
            "there" => format!(
                "That key was there already, as {} ({}); its name stays.\n",
                key.name, key.fingerprint
            ),
            _ => format!(
                "Removed {} ({} {}). Connections that came in with it are closed within two seconds.\n",
                key.name, key.kind, key.fingerprint
            ),
        };
        out.push_str(&line);
    }
    out
}

/// The status as a few lines.
pub(crate) fn render_status(report: &SshStatusReport) -> String {
    let yes = |ok: bool, good: &str, bad: &str| if ok { good.to_owned() } else { bad.to_owned() };
    let mut out = format!(
        "SSH — {}\n\n  Host key     {}\n  Devbox       {}\n               {}\n  Keys         {} (`devbox ssh keys`)\n",
        report.host,
        report.host_key.as_deref().map_or_else(
            || "the gateway has made none yet: on the server, `devbox up` starts it".to_owned(),
            |key| format!("{key} (what ssh is asked to trust the first time)")
        ),
        yes(
            report.vm_accepts_gateway,
            "lets the gateway's key in",
            "does not have the gateway's key: run `devbox up`"
        ),
        yes(
            report.vm_host_key_recorded,
            "its host key is recorded for the gateway",
            "its host key is not recorded: run `devbox up`"
        ),
        report.paired
    );
    for unsigned in &report.unsigned {
        let _ = writeln!(out, "  Not signed   {}", unsigned.sentence(&report.zone));
    }
    out
}
