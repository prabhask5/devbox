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
    /// The day it was paired; `None` for a line that does not say.
    pub paired: Option<String>,
    /// When it last logged in (Unix time, ms); `None` when it never did.
    #[serde(rename = "lastUsed")]
    pub last_used: Option<i64>,
    /// Where it may go: `devbox` (the VM), `server` (this server's shell, as `host@`), or both.
    pub reaches: Vec<String>,
    /// The public key itself (`ssh-ed25519 AAAA…`), not a secret: a removal keeps it, so that
    /// its undo lets exactly this key in again. Not in `--json`.
    #[serde(skip)]
    pub key: String,
    /// What it is named in each list, when the two lists name it differently (a removal
    /// by the one name would otherwise fail halfway, on the other list). `name` is the one shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub names: Option<KeyNames>,
}

/// A key's own name in each list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyNames {
    /// In the devbox's list.
    pub devbox: String,
    /// In the server's list.
    pub server: String,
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
    /// The user in the VM, which the Rex app and `ssh` log in as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Whether the host shell is on: the Rex app reaches the server itself as `host`.
    #[serde(rename = "hostShell")]
    pub host_shell: bool,
    /// What to type into the Rex app, for people: [`crate::render::rex_entries`].
    #[serde(skip)]
    pub rex: String,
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
    /// The device it was paired under.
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

/// Which of the two lists of keys: those that may reach the VM (`authorized_keys`), or those
/// that may reach the host's shell (`host_authorized_keys`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyList {
    /// The VM's: `authorized_keys`.
    Vm,
    /// The host shell's: `host_authorized_keys`.
    Host,
}

impl KeyList {
    /// Both, the VM's first.
    pub const ALL: [Self; 2] = [Self::Vm, Self::Host];

    /// The file.
    #[must_use]
    pub fn path(self, paths: &Paths) -> std::path::PathBuf {
        match self {
            Self::Vm => paths.authorized_keys(),
            Self::Host => paths.host_authorized_keys(),
        }
    }

    /// What a key in it reaches, in one word: `devbox` or `server`.
    #[must_use]
    pub const fn reaches(self) -> &'static str {
        match self {
            Self::Vm => "devbox",
            Self::Host => "server",
        }
    }
}

use KeyList as List;

/// The lists that let `key` in (a public key line, or `<kind> <blob>`), and its name in each.
pub(crate) fn known_as(system: &dyn System, paths: &Paths, key: &str) -> Vec<(KeyList, String)> {
    let key = key.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    KeyList::ALL
        .into_iter()
        .filter_map(|list| {
            lines(system, &list.path(paths))
                .into_iter()
                .find(|line| line.key == key)
                .map(|line| (list, line.name))
        })
        .collect()
}

/// What a list other than `besides` calls `key` (`<kind> <blob>`): one key has one name.
pub(crate) fn name_elsewhere(
    system: &dyn System,
    paths: &Paths,
    key: &str,
    besides: KeyList,
) -> Option<String> {
    KeyList::ALL
        .into_iter()
        .filter(|other| *other != besides)
        .flat_map(|other| lines(system, &other.path(paths)))
        .find(|line| line.key == key && !line.name.is_empty())
        .map(|line| line.name)
}

/// The lines of a list of keys that are keys.
fn lines(system: &dyn System, path: &Path) -> Vec<Line> {
    let text = read(system, path).unwrap_or_default();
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

/// When the key with `fingerprint` last logged in (Unix ms), to the VM or the server, as the
/// gateway records it.
#[must_use]
pub(crate) fn last_used(system: &dyn System, paths: &Paths, fingerprint: &str) -> Option<i64> {
    last_uses(system, paths)["keys"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["fingerprint"] == fingerprint)
        .and_then(|entry| entry["at"].as_i64())
}

/// The public key (`type base64`) with `fingerprint` in `list`.
#[must_use]
pub fn public_key(
    system: &dyn System,
    paths: &Paths,
    list: KeyList,
    fingerprint: &str,
) -> Option<String> {
    lines(system, &list.path(paths))
        .into_iter()
        .map(|line| line.key)
        .find(|key| describe(system, key).is_some_and(|(_, found, _)| found == fingerprint))
}

/// Where the key with `fingerprint` may go: the [`KeyList::reaches`] of each list that has it.
#[must_use]
pub fn reaches(system: &dyn System, paths: &Paths, fingerprint: &str) -> Vec<String> {
    KeyList::ALL
        .into_iter()
        .filter(|list| {
            lines(system, &list.path(paths)).iter().any(|line| {
                describe(system, &line.key).is_some_and(|(_, found, _)| found == fingerprint)
            })
        })
        .map(|list| list.reaches().to_owned())
        .collect()
}

fn listed(system: &dyn System, paths: &Paths, lines: &[Line]) -> Vec<SshKey> {
    let used = last_uses(system, paths);
    let every: Vec<Line> =
        KeyList::ALL.into_iter().flat_map(|list| self::lines(system, &list.path(paths))).collect();
    let in_lists: Vec<(List, Vec<String>)> = KeyList::ALL
        .into_iter()
        .map(|list| {
            let keys =
                self::lines(system, &list.path(paths)).into_iter().map(|line| line.key).collect();
            (list, keys)
        })
        .collect();
    lines
        .iter()
        .map(|line| {
            let (_, fingerprint, kind) = describe(system, &line.key)
                .unwrap_or_else(|| (0, "(not a key ssh-keygen reads)".to_owned(), "?".to_owned()));
            let last_used = used["keys"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["fingerprint"] == fingerprint.as_str())
                .and_then(|entry| entry["at"].as_i64());
            let reaches = in_lists
                .iter()
                .filter(|(_, keys)| keys.contains(&line.key))
                .map(|(list, _)| list.reaches().to_owned())
                .collect();
            let own = |list: List| {
                self::lines(system, &list.path(paths))
                    .into_iter()
                    .find(|other| other.key == line.key)
                    .map(|other| other.name)
            };
            let names = match (own(List::Vm), own(List::Host)) {
                (Some(devbox), Some(server)) if devbox != server => {
                    Some(KeyNames { devbox, server })
                }
                _ => None,
            };
            SshKey {
                names,
                name: key_name(&every, line),
                kind,
                fingerprint,
                paired: line.paired.clone(),
                last_used,
                reaches,
                key: line.key.clone(),
            }
        })
        .collect()
}

/// The one name of a key, in every list and every line that shows it, so that no key goes by two
/// (`iphone-rex` in one list, the key's own comment `rex@iPhone` in another): the name it
/// was paired under, in either list; else its name in the devbox's list; else its line's own.
fn key_name(every: &[Line], line: &Line) -> String {
    let same = || every.iter().filter(|other| other.key == line.key);
    same()
        .find(|other| other.paired.is_some())
        .or_else(|| same().next())
        .map_or_else(|| line.name.clone(), |other| other.name.clone())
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

/// `devbox ssh keys`: every key that is let in, to the devbox, to this server's shell or to both
/// (each key once, with where it may go), the VM's list first.
///
/// # Errors
///
/// When the host is not set up.
pub fn keys(system: &dyn System, options: &SshOptions) -> Result<SshKeysReport, SetupError> {
    let (_, host) = ssh_host(system, &options.paths)?;
    let mut all = lines(system, &options.paths.authorized_keys());
    for line in lines(system, &options.paths.host_authorized_keys()) {
        if !all.iter().any(|seen| seen.key == line.key) {
            all.push(line);
        }
    }
    Ok(SshKeysReport {
        v: 1,
        host,
        keys: listed(system, &options.paths, &all),
        zone: crate::zone::Zone::load(system),
        now: unix_now(system),
    })
}

/// `devbox ssh keys --host`: the keys that may reach the host's shell, as `host@<SSH host>`.
///
/// # Errors
///
/// When the host is not set up.
pub(crate) fn host_keys(
    system: &dyn System,
    options: &SshOptions,
) -> Result<SshKeysReport, SetupError> {
    let (_, host) = ssh_host(system, &options.paths)?;
    Ok(SshKeysReport {
        v: 1,
        host,
        keys: host_keys_listed(system, &options.paths),
        zone: crate::zone::Zone::load(system),
        now: unix_now(system),
    })
}

/// The keys that may reach the host's shell.
pub(crate) fn host_keys_listed(system: &dyn System, paths: &Paths) -> Vec<SshKey> {
    listed(system, paths, &lines(system, &paths.host_authorized_keys()))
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

/// Writes a list of keys.
fn store(system: &dyn System, path: &Path, lines: &[Line]) -> Result<(), SetupError> {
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
    write_for_gateway(system, path, &text)
}

/// `devbox ssh keys add`: lets a key in without pairing. `key` is a public key line or a file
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
    add_to(system, &options.paths, List::Vm, key, name, name.is_some())
}

/// `devbox ssh keys --host add`: lets a key reach the host's shell, and nothing else; a key of
/// the VM's list is not let in to the host for being there, nor the other way round.
///
/// # Errors
///
/// As [`add_key`].
pub(crate) fn add_host_key(
    system: &dyn System,
    options: &SshOptions,
    key: &str,
    name: Option<&str>,
) -> Result<SshKeyChange, SetupError> {
    add_to(system, &options.paths, List::Host, key, name, name.is_some())
}

/// Lets a key in to the VM's list (`host`: the host shell's) under `name`; a key that is there
/// already keeps its name unless `rename`, which only a name the person gave asks for: pairing
/// again from the same computer does not rename its key to pair's default without a word.
///
/// # Errors
///
/// As [`add_key`].
pub(crate) fn let_key_in(
    system: &dyn System,
    options: &SshOptions,
    list: KeyList,
    key: &str,
    name: &str,
    rename: bool,
) -> Result<SshKeyChange, SetupError> {
    add_to(system, &options.paths, list, key, Some(name), rename)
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

fn add_to(
    system: &dyn System,
    paths: &Paths,
    list: List,
    key: &str,
    name: Option<&str>,
    rename: bool,
) -> Result<SshKeyChange, SetupError> {
    let (key, comment) = accepted(system, key).map_err(SetupError)?;
    let name = name.map_or(comment.as_str(), str::trim);
    let name = if name.is_empty() { "key" } else { name };
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
        return fail("the name must be at most 64 printable characters on one line.");
    }
    let path = list.path(paths);
    let mut all = lines(system, &path);
    let today = time::date(super::now(system), 0);
    // One key has one name: what another list calls it, unless the person named it.
    let known = name_elsewhere(system, paths, &key, list);
    let name = match &known {
        Some(known) if !rename => known.as_str(),
        _ => name,
    };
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
    store(system, &path, &all)?;
    let changed: Vec<Line> = all.into_iter().filter(|line| line.key == key).collect();
    let mut keys = listed(system, paths, &changed);
    // What was added or renamed is named as this list has it now, not as another list does.
    if change != "there" {
        for (key, line) in keys.iter_mut().zip(&changed) {
            key.name.clone_from(&line.name);
        }
    }
    Ok(SshKeyChange { v: 1, change: change.to_owned(), keys, was })
}

/// `devbox ssh keys --host remove`: takes a key away from the host's shell. The gateway closes
/// the host sessions that came in with it within two seconds.
///
/// # Errors
///
/// As [`remove_key`].
pub(crate) fn remove_host_key(
    system: &dyn System,
    options: &SshOptions,
    which: &str,
) -> Result<SshKeyChange, SetupError> {
    remove_from(system, &options.paths, List::Host, which)
}

/// The public keys `which` names: by the name a list shows for it, by its own name in any list,
/// or by its fingerprint. Found once, before anything is removed: the name a key is shown under
/// is one list's, and is another once its line there is gone.
fn keys_named(system: &dyn System, paths: &Paths, which: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for list in KeyList::ALL {
        let all = lines(system, &list.path(paths));
        let described = listed(system, paths, &all);
        for (line, key) in all.iter().zip(described) {
            let named = key.name == which || line.name == which || key.fingerprint == which;
            if named && !found.contains(&line.key) {
                found.push(line.key.clone());
            }
        }
    }
    found
}

/// The lists that have a key of this name or fingerprint, whatever it is named in each.
#[must_use]
pub(crate) fn lists_with(system: &dyn System, paths: &Paths, which: &str) -> Vec<KeyList> {
    let keys = keys_named(system, paths, which);
    KeyList::ALL
        .into_iter()
        .filter(|list| lines(system, &list.path(paths)).iter().any(|line| keys.contains(&line.key)))
        .collect()
}

/// [`remove_from_lists`], telling `told` of each list's removal as it happens, before the next
/// list is touched: the key as that list named it, reaching that list alone, so that its undo
/// lets exactly that line in again. A removal that fails afterwards leaves the ones before it
/// told (the first list's removal is not lost with the second's error).
///
/// # Errors
///
/// As [`remove_from_lists`].
pub fn remove_each(
    system: &dyn System,
    options: &SshOptions,
    which: &str,
    from: &[KeyList],
    told: &mut dyn FnMut(&SshKeyChange),
) -> Result<SshKeyChange, SetupError> {
    let paths = &options.paths;
    let keys = keys_named(system, paths, which);
    let mut removed: Vec<SshKey> = Vec::new();
    for list in from {
        let Some(change) = remove_keys(system, paths, *list, &keys)? else { continue };
        told(&change);
        for key in change.keys {
            match removed.iter_mut().find(|seen| seen.fingerprint == key.fingerprint) {
                Some(seen) => {
                    if seen.name != key.name {
                        seen.names =
                            Some(KeyNames { devbox: seen.name.clone(), server: key.name.clone() });
                    }
                    seen.reaches.extend(key.reaches);
                }
                None => removed.push(key),
            }
        }
    }
    if removed.is_empty() {
        return fail(format!(
            "no key is named {which} or has that fingerprint: `devbox ssh keys` lists them."
        ));
    }
    Ok(SshKeyChange { v: 1, change: "removed".to_owned(), keys: removed, was: None })
}

/// Takes the lines with one of `keys` out of `list`: each as that list named it, reaching that
/// list alone. `None` when the list has none of them, and is not written.
fn remove_keys(
    system: &dyn System,
    paths: &Paths,
    list: List,
    keys: &[String],
) -> Result<Option<SshKeyChange>, SetupError> {
    let path = list.path(paths);
    let all = lines(system, &path);
    let described = listed(system, paths, &all);
    let (mut kept, mut removed) = (Vec::new(), Vec::new());
    for (line, key) in all.into_iter().zip(described) {
        if keys.contains(&line.key) {
            removed.push(SshKey {
                name: line.name.clone(),
                reaches: vec![list.reaches().to_owned()],
                names: None,
                ..key
            });
        } else {
            kept.push(line);
        }
    }
    if removed.is_empty() {
        return Ok(None);
    }
    store(system, &path, &kept)?;
    Ok(Some(SshKeyChange { v: 1, change: "removed".to_owned(), keys: removed, was: None }))
}

fn remove_from(
    system: &dyn System,
    paths: &Paths,
    list: List,
    which: &str,
) -> Result<SshKeyChange, SetupError> {
    let keys = keys_named(system, paths, which);
    match remove_keys(system, paths, list, &keys)? {
        Some(change) => Ok(change),
        None => fail(format!(
            "no key is named {which} or has that fingerprint: `devbox ssh keys{}` lists them.",
            if list == List::Host { " --host" } else { "" }
        )),
    }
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
    let rex = user
        .as_deref()
        .map(|user| crate::render::rex_entries(&config, &host, user))
        .unwrap_or_default();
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
        paired: lines(system, &paths.authorized_keys()).len(),
        user,
        host_shell: config["host_shell"].is_object(),
        rex,
    })
}

/// An address the gateway's SSH server has banned now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Ban {
    /// The address.
    pub address: String,
    /// When the ban ends (Unix ms).
    pub until: i64,
    /// What its connections did: "5 logins that failed: not a key of the host shell".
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
    /// "203.0.113.7 until 13:38 EST, after 5 logins that failed: not a key of the host shell",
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

/// Where a key may go, in one word: `devbox`, `server` or `both`.
fn reach_word(reaches: &[String]) -> &'static str {
    match (reaches.iter().any(|r| r == "devbox"), reaches.iter().any(|r| r == "server")) {
        (true, true) => "both",
        (true, false) => "devbox",
        (false, true) => "server",
        (false, false) => "-",
    }
}

/// The keys as a table.
pub(crate) fn render_keys(report: &SshKeysReport) -> String {
    if report.keys.is_empty() {
        return format!(
            "No key is let in to {} yet. On the server, `devbox pair` lets a phone or a computer in, with one question for each.\n",
            report.host
        );
    }
    // A key the two lists name differently says the other name too.
    let shown = |key: &SshKey| match &key.names {
        Some(names) if names.devbox == key.name => {
            format!("{} ({} in the server's list)", key.name, names.server)
        }
        Some(names) => format!("{} ({} in the devbox's list)", key.name, names.devbox),
        None => key.name.clone(),
    };
    let width = report.keys.iter().map(|key| shown(key).chars().count()).max().unwrap_or(0).max(4);
    let mut out = format!(
        "{:<width$}  {:<7}  {:<50}  {:<7}  {:<10}  LAST USED\n",
        "NAME", "TYPE", "FINGERPRINT", "REACHES", "PAIRED"
    );
    for key in &report.keys {
        let used =
            key.last_used.map_or_else(|| "never".to_owned(), |at| report.zone.stamp(at / 1000));
        let _ = writeln!(
            out,
            "{:<width$}  {:<7}  {:<50}  {:<7}  {:<10}  {used}",
            shown(key),
            key.kind,
            key.fingerprint,
            reach_word(&key.reaches),
            key.paired.as_deref().unwrap_or("-")
        );
    }
    out.push_str("REACHES: devbox is where you work, server is this server's own shell (host@).\n");
    // A key that was not used for weeks is said, and stays: nothing removes a key but its user.
    for key in &report.keys {
        let weeks = key.last_used.map_or(0, |at| (report.now - at / 1000) / (7 * 86_400));
        if weeks >= UNUSED_WEEKS {
            let _ = writeln!(
                out,
                "Not used for {weeks} weeks: {}. A key stays let in until you take it away: `devbox ssh keys remove {}`",
                key.name,
                super::quoted(&key.name)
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
            "added" => {
                // The other list's name for the same key, when it differs.
                let elsewhere = key.names.as_ref().map_or_else(String::new, |names| {
                    if names.server == key.name {
                        format!(", which the devbox's list names {}", names.devbox)
                    } else {
                        format!(", which the server's list names {}", names.server)
                    }
                });
                format!(
                    "Added {} ({} {}){elsewhere}. It can log in now: ssh devbox\n",
                    key.name, key.kind, key.fingerprint
                )
            }
            "renamed" => format!(
                "That key was there already; it is now named {} ({}).\n",
                key.name, key.fingerprint
            ),
            "there" => format!(
                "That key was there already, as {} ({}); its name stays.\n",
                key.name, key.fingerprint
            ),
            _ => {
                let there = key
                    .names
                    .as_ref()
                    .map_or_else(String::new, |names| format!(" ({} there)", names.server));
                let from = match reach_word(&key.reaches) {
                    "both" => format!(" from the devbox and this server{there}"),
                    "server" => " from this server".to_owned(),
                    _ => String::new(),
                };
                format!(
                    "Removed {} ({} {}){from}. Connections that came in with it are closed within two seconds.\n",
                    key.name, key.kind, key.fingerprint
                )
            }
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
            |key| format!("{key} (what Rex and ssh are asked to trust the first time)")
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
    out.push_str(&report.rex);
    out
}

/// What `devbox ssh connect` prints: one block for a computer's shell that pins the gateway's
/// host key and writes a `Host` block into `~/.ssh/config`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SshConnectReport {
    /// The version of this report's shape.
    pub v: u32,
    /// The name the computer connects with: `ssh <name>`.
    pub name: String,
    /// The SSH host.
    pub host: String,
    /// The port the router forwards to the gateway.
    pub port: u16,
    /// The user in the VM.
    pub user: String,
    /// The gateway's host key, `type base64`.
    #[serde(rename = "hostKey")]
    pub host_key: String,
    /// The block to paste.
    pub script: String,
    /// The block that undoes it: what the first one added, and nothing else.
    pub undo: String,
}

/// A name that goes into an SSH configuration and a shell unquoted: letters, digits, `.`, `_`,
/// `-`, not starting with `-`.
fn plain(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// The block for a computer's shell: POSIX `sh` and OpenSSH, nothing of devbox. It writes
/// `~/.ssh/known_hosts_<name>` with `host_key` for the host and port, puts a `Host <name>`
/// block between `# >>> devbox <name>` and `# <<< devbox <name>` at the top of
/// `~/.ssh/config` (replacing the one an earlier run wrote, and copying the file to
/// `~/.ssh/config.before-devbox` before devbox first changes it), and tries `ssh <name> true`. Run
/// again, it changes nothing. The block ends with `Match all`, so that the lines that were at
/// the top of the file apply to every host as before. Why each setting is there, and which are
/// left out: ARCHITECTURE.md § The gateway's SSH server.
///
/// `name`, `host` and `user` are plain names and `host_key` is `type base64`, as
/// [`connect`] checks.
#[must_use]
pub fn connect_block(name: &str, host: &str, port: u16, user: &str, host_key: &str) -> String {
    let known = format!("~/.ssh/known_hosts_{name}");
    let pinned = if port == 22 { host.to_owned() } else { format!("[{host}]:{port}") };
    let (begin, end) = (format!("# >>> devbox {name}"), format!("# <<< devbox {name}"));
    // Run by `sh` whatever the computer's shell is, and whatever options it has set.
    format!(
        "sh <<'DEVBOX'\n\
         set -e\n\
         umask 077\n\
         mkdir -p ~/.ssh && chmod 700 ~/.ssh && touch ~/.ssh/config\n\
         printf '%s\\n' '{pinned} {host_key}' > {known}.new && mv {known}.new {known}\n\
         {{ cat <<'EOF'\n\
         {begin}\n\
         Host {name}\n\
         \x20 HostName {host}\n\
         \x20 Port {port}\n\
         \x20 User {user}\n\
         \x20 UserKnownHostsFile {known}\n\
         \x20 StrictHostKeyChecking yes\n\
         \x20 ConnectTimeout 15\n\
         \x20 ServerAliveInterval 15\n\
         \x20 ServerAliveCountMax 3\n\
         \x20 SendEnv COLORTERM\n\
         Match all\n\
         {end}\n\
         EOF\n\
         sed '/^{begin}$/,/^{end}$/d' ~/.ssh/config; }} > ~/.ssh/config.devbox-new\n\
         if cmp -s ~/.ssh/config.devbox-new ~/.ssh/config; then\n\
         \x20 rm ~/.ssh/config.devbox-new\n\
         else\n\
         \x20 if [ -s ~/.ssh/config ] && [ ! -e ~/.ssh/config.before-devbox ] && ! grep -q '^# >>> devbox ' ~/.ssh/config; then cp -p ~/.ssh/config ~/.ssh/config.before-devbox; fi\n\
         \x20 cat ~/.ssh/config.devbox-new > ~/.ssh/config && rm ~/.ssh/config.devbox-new\n\
         fi\n\
         {LOGIN}\
         if devbox_login {name}; then\n\
         \x20 if [ -n \"$devbox_asleep\" ]; then echo 'ok. The devbox is asleep: `ssh {name}` wakes it.'; else echo ok; fi\n\
         else\n\
         \x20 printf 'ssh {name} did not work: %s\\n' \"$said\" >&2\n\
         \x20 case $said in *'Permission denied'*) if ! ssh-add -L >/dev/null 2>&1 && ! ls ~/.ssh/id_* >/dev/null 2>&1; then echo 'The agent has no key for this: put the key back in the agent (on a Mac, /usr/bin/ssh-add --apple-use-keychain with its file), then paste this block again.' >&2; else echo 'This computer'\"'\"'s key is not let in yet: on the server, run `devbox ssh keys add -` and paste the line of ~/.ssh/id_ed25519.pub.' >&2; fi ;; esac\n\
         \x20 exit 1\n\
         fi\n\
         DEVBOX\n"
    )
}

/// The login test of the blocks a computer pastes ([`connect_block`] and pairing's): a shell
/// function, `devbox_login <alias>`, that never waits on a sleeping devbox.
/// `tests/go/gateway/openssh_test.go` runs it with the real client against the gateway.
pub(crate) const LOGIN: &str = include_str!("login.sh");

/// The block that undoes [`connect_block`] on the computer, so that the undo is no steps to
/// do by hand: it takes the `Host <name>` block out of `~/.ssh/config` and deletes
/// `~/.ssh/known_hosts_<name>`, nothing else, and says what it did. Run again, it changes
/// nothing.
#[must_use]
pub fn connect_undo_block(name: &str) -> String {
    let known = format!("~/.ssh/known_hosts_{name}");
    let (begin, end) = (format!("# >>> devbox {name}"), format!("# <<< devbox {name}"));
    format!(
        "sh <<'DEVBOX'\n\
         set -e\n\
         if [ -f ~/.ssh/config ] && grep -qx '{begin}' ~/.ssh/config; then\n\
         \x20 sed '/^{begin}$/,/^{end}$/d' ~/.ssh/config > ~/.ssh/config.devbox-new\n\
         \x20 cat ~/.ssh/config.devbox-new > ~/.ssh/config && rm ~/.ssh/config.devbox-new\n\
         \x20 echo 'took the Host {name} block out of ~/.ssh/config'\n\
         fi\n\
         if [ -e {known} ]; then rm {known} && echo 'deleted {known}'; fi\n\
         echo 'ssh {name} is undone on this computer'\n\
         DEVBOX\n"
    )
}

/// `devbox ssh connect`: the block for a computer, with the gateway's host key. `port` is the
/// one the router forwards to the gateway (22 when not given).
///
/// # Errors
///
/// When the host is not set up, the gateway has made no host key yet, or the name, host or
/// user cannot go into an SSH configuration.
pub fn connect(
    system: &dyn System,
    options: &SshOptions,
    name: Option<&str>,
    port: Option<u16>,
) -> Result<SshConnectReport, SetupError> {
    let paths = &options.paths;
    let (config, host) = ssh_host(system, paths)?;
    let name = name.unwrap_or("devbox").to_owned();
    let user = config["provision"]["user"].as_str().unwrap_or_default().to_owned();
    for (what, value) in [("--name", &name), ("the SSH host", &host), ("the user", &user)] {
        if !plain(value) {
            return fail(format!(
                "{what} `{value}` cannot go into an SSH configuration: letters, digits, `.`, `_` and `-` only."
            ));
        }
    }
    let host_key = gateway_host_key(system, paths)?;
    let port = port.unwrap_or(22);
    let script = connect_block(&name, &host, port, &user, &host_key);
    let undo = connect_undo_block(&name);
    Ok(SshConnectReport { v: 1, name, host, port, user, host_key, script, undo })
}

/// The gateway's SSH host key, `type base64`: what a device pins.
///
/// # Errors
///
/// When the gateway has made none yet.
pub(crate) fn gateway_host_key(system: &dyn System, paths: &Paths) -> Result<String, SetupError> {
    let file = paths.gateway_ssh().join("host_ed25519_key.pub");
    let host_key = read(system, &file)
        .map(|line| line.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
        .filter(|key| {
            key.split_once(' ').is_some_and(|(kind, blob)| {
                plain(kind) && blob.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c))
            })
        });
    let Some(host_key) = host_key else {
        return fail(format!(
            "{} is missing: the gateway makes its host key when it starts. Run `devbox up`, or `systemctl start devbox-gateway`.",
            file.display()
        ));
    };
    Ok(host_key)
}

/// The block and what it does.
pub(crate) fn render_connect(report: &SshConnectReport) -> String {
    let name = &report.name;
    let known = format!("~/.ssh/known_hosts_{name}");
    let steps = crate::talk::Steps::new(
        format!("On each Mac or Linux computer that should reach the devbox with `ssh {name}`"),
        format!("the block tries `ssh {name}` and prints ok."),
        "it says why. A computer whose key is not let in yet: `devbox ssh keys add -` on the server, then paste its ~/.ssh/id_ed25519.pub.",
    )
    .step(format!(
        "Open a terminal and paste the block below. It pins the gateway's host key in {known}, puts a `Host {name}` block at the top of ~/.ssh/config (copied to ~/.ssh/config.before-devbox first) and tries it. Pasting it again changes nothing."
    ))
    .step(format!(
        "To undo it, paste the second block on that computer: it takes out the `Host {name}` block and {known}, and nothing else."
    ));
    format!(
        "{}\n{}\nTo undo it:\n\n{}",
        steps.render(crate::talk::width()).trim_start_matches('\n'),
        report.script,
        report.undo
    )
}

/// How long a pairing link works.
const PAIR_FOR_SECS: i64 = 10 * 60;

/// A pairing link: what `devbox ssh keys pair` shows while it waits for the phone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PairLink {
    /// The version of this report's shape.
    pub v: u32,
    /// The name the key gets.
    pub name: String,
    /// The link to open on the phone. It works once and is the only secret.
    pub url: String,
    /// The link as a QR code for a terminal, when `qrencode` is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr: Option<String>,
    /// When it stops working (Unix time, ms).
    pub expires: i64,
    #[serde(skip)]
    token_sha256: String,
}

/// `devbox ssh keys pair`, its first half: makes a one-time link on the gateway, valid for ten
/// minutes, where a phone pastes its public key. Any link made before stops working.
///
/// # Errors
///
/// When the host is not set up, the machine gives no random bytes, or the file cannot be
/// written.
pub fn pair(system: &dyn System, options: &SshOptions, name: &str) -> Result<PairLink, SetupError> {
    pair_with(system, options, name, "phone", &[])
}

/// [`pair`], for a `device` (`phone` or `computer`), with the `entries` the page shows once the
/// key is in (`{label, host, port, user}` each): what `devbox pair` opens.
///
/// # Errors
///
/// As [`pair`].
pub(crate) fn pair_with(
    system: &dyn System,
    options: &SshOptions,
    name: &str,
    device: &str,
    entries: &[Value],
) -> Result<PairLink, SetupError> {
    let paths = &options.paths;
    let (config, _) = ssh_host(system, paths)?;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return fail("the name must be at most 64 printable characters on one line.");
    }
    let code = config["hosts"]["code"].as_str().unwrap_or_default();
    if code.is_empty() {
        return fail(
            "the editor has no host name yet: run `devbox up`, which asks for the domain.",
        );
    }
    let bytes = system
        .random_bytes(24)
        .map_err(|err| SetupError(format!("no random bytes for the pairing link: {err}")))?;
    let mut token = String::new();
    for byte in &bytes {
        let _ = write!(token, "{byte:02x}");
    }
    let token_sha256 = crate::sha256::hex(token.as_bytes());
    let expires = super::now(system).saturating_add(PAIR_FOR_SECS).saturating_mul(1000);
    let request = serde_json::json!({ "v": 1, "tokenSha256": token_sha256, "name": name, "expires": expires, "device": device, "entries": entries });
    let _ = system.remove_file(&paths.pair_received());
    write_for_gateway(system, &paths.pair(), &format!("{request}\n"))?;
    let url = format!("https://{code}/__devbox/pair/{token}");
    let qr = system
        .run(&Command::new("qrencode", ["-t", "UTF8", "-m", "2", &url]))
        .ok()
        .filter(crate::system::Output::success)
        .map(|output| output.text());
    Ok(PairLink { v: 1, name: name.to_owned(), url, qr, expires, token_sha256 })
}

/// `devbox ssh keys pair`, its second half: waits for the key the phone sends through `link`
/// and lets it in as `devbox ssh keys add` does. The link is spent either way.
///
/// # Errors
///
/// When the link expires first, or the key cannot be added.
pub fn pair_wait(
    system: &dyn System,
    options: &SshOptions,
    link: &PairLink,
) -> Result<SshKeyChange, SetupError> {
    let key = pair_key(system, options, link)?;
    add_key(system, options, &key, Some(&link.name))
}

/// Waits for the key the device sends through `link`, and returns it (`type base64`) without
/// letting it in anywhere. The link is spent either way.
///
/// # Errors
///
/// When the link expires first.
pub(crate) fn pair_key(
    system: &dyn System,
    options: &SshOptions,
    link: &PairLink,
) -> Result<String, SetupError> {
    let paths = &options.paths;
    let finish = || {
        let _ = system.remove_file(&paths.pair());
        let _ = system.remove_file(&paths.pair_received());
    };
    loop {
        let received = read(system, &paths.pair_received())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(|value| value["tokenSha256"] == link.token_sha256.as_str());
        if let Some(key) = received.as_ref().and_then(|value| value["key"].as_str()) {
            finish();
            return Ok(key.to_owned());
        }
        if super::now(system).saturating_mul(1000) >= link.expires {
            finish();
            return fail("the pairing link expired before a key came: run `devbox pair` again.");
        }
        system.sleep(std::time::Duration::from_secs(1));
    }
}

/// The link, the QR code and what to do with them.
pub(crate) fn render_pair(link: &PairLink) -> String {
    let steps = crate::talk::Steps::new(
        "On the phone or tablet: let Rex's key in",
        format!(
            "devbox lets it in as {}, or it keeps its name if it is let in already, and says so here.",
            link.name
        ),
        "the link works once, for 10 minutes: `devbox pair` makes another.",
    )
    .at(
        "Open the phone's Camera app and point it at the code below, or open this link in the phone's browser (it works once, for 10 minutes). Not Rex's \"Pair via QR Code\": that one is for Rex's own servers.",
        link.url.clone(),
    )
    .step("In Rex, copy your key: Settings → Keys → the key → Copy Public Key.")
    .step("Paste it on the page and send.");
    let mut out = steps.render(crate::talk::width()).trim_start_matches('\n').to_owned();
    out.push('\n');
    match &link.qr {
        Some(qr) => {
            let _ = writeln!(out, "The code for the phone's Camera app (step 1):\n\n{qr}");
        }
        None => out.push_str(
            "(With qrencode installed, a QR code for the phone's Camera app is shown here.)\n\n",
        ),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::connect_block;

    #[test]
    fn the_block_pins_the_key_for_the_port() {
        let on_22 =
            connect_block("devbox", "devbox.example.com", 22, "dev", "ssh-ed25519 AAAAFAKE");
        assert!(on_22.contains("printf '%s\\n' 'devbox.example.com ssh-ed25519 AAAAFAKE' > ~/.ssh/known_hosts_devbox.new"));
        assert!(on_22.contains("Host devbox\n  HostName devbox.example.com\n  Port 22\n  User dev\n  UserKnownHostsFile ~/.ssh/known_hosts_devbox\n  StrictHostKeyChecking yes\n  ConnectTimeout 15\n  ServerAliveInterval 15\n  ServerAliveCountMax 3\n  SendEnv COLORTERM\nMatch all\n# <<< devbox devbox\n"));
        let on_443 = connect_block("box", "devbox.example.com", 443, "dev", "ssh-ed25519 AAAAFAKE");
        assert!(on_443.contains(
            "'[devbox.example.com]:443 ssh-ed25519 AAAAFAKE' > ~/.ssh/known_hosts_box.new"
        ));
        assert!(on_443.contains("# >>> devbox box\nHost box\n"));
        assert!(on_443.contains("  Port 443\n"));
    }
}
