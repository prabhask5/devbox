//! `devbox pair`: one command lets a device in, everywhere it should go. The user chooses what
//! the device reaches (the devbox, this server's own shell, or both) and which kind of device it
//! is; the device hands its public key over a one-time link (a phone opens it, a computer pastes
//! one block that sends it); the key goes into every list chosen; then each entry is tested the
//! way the device will reach it, through the gateway's SSH server, and the device's first login is
//! waited for.
//!
//! Spec: ARCHITECTURE.md § Pairing a device.

use std::fmt::Write as _;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use super::ssh::{self, KeyList, SshKey, SshOptions};
use super::{Paths, SetupError, existing_config, fail, read, vm_user};
use crate::system::{Command, System};

/// What a paired device may reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// The devbox: the VM user.
    Devbox,
    /// This server's own shell, as `host@`.
    Server,
    /// Both.
    Both,
}

impl Reach {
    /// The word for it, as `--to` takes it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Devbox => "devbox",
            Self::Server => "server",
            Self::Both => "both",
        }
    }

    /// An answer or a flag: `devbox` (`vm`), `server` (`host`), `both`, or the number of each.
    ///
    /// # Errors
    ///
    /// What is wrong with it, for a person.
    pub fn parse(given: &str) -> Result<Self, String> {
        match given.trim().to_ascii_lowercase().as_str() {
            "devbox" | "vm" | "1" => Ok(Self::Devbox),
            "server" | "host" | "2" => Ok(Self::Server),
            "both" | "3" => Ok(Self::Both),
            _ => Err("answer devbox, server or both".to_owned()),
        }
    }

    /// The lists of keys it means.
    #[must_use]
    pub fn lists(self) -> Vec<KeyList> {
        match self {
            Self::Devbox => vec![KeyList::Vm],
            Self::Server => vec![KeyList::Host],
            Self::Both => vec![KeyList::Vm, KeyList::Host],
        }
    }

    /// What reaches the lists given: `None` for none.
    #[must_use]
    pub fn of(lists: &[KeyList]) -> Option<Self> {
        match (lists.contains(&KeyList::Vm), lists.contains(&KeyList::Host)) {
            (true, true) => Some(Self::Both),
            (true, false) => Some(Self::Devbox),
            (false, true) => Some(Self::Server),
            (false, false) => None,
        }
    }
}

/// Which kind of device is paired.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    /// A phone or tablet with the Rex app: it opens the link, from a QR code.
    Phone,
    /// A computer (Rex on a Mac, Terminal, VS Code): it pastes one block.
    Computer,
}

impl Device {
    /// An answer or a flag: `phone` (`tablet`, `1`) or `computer` (`mac`, `2`).
    ///
    /// # Errors
    ///
    /// What is wrong with it, for a person.
    pub fn parse(given: &str) -> Result<Self, String> {
        match given.trim().to_ascii_lowercase().as_str() {
            "phone" | "tablet" | "ipad" | "1" => Ok(Self::Phone),
            "computer" | "mac" | "laptop" | "2" => Ok(Self::Computer),
            _ => Err("answer phone or computer".to_owned()),
        }
    }

    /// The word for it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Computer => "computer",
        }
    }
}

/// One server a paired device adds: in the Rex app, or as a `Host` in `~/.ssh/config`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// What it is, for people: `the devbox`, `this server`.
    pub label: String,
    /// The name of it in `~/.ssh/config`: `devbox`, `devbox-host`.
    pub alias: String,
    /// The SSH host.
    pub host: String,
    /// The port the router forwards to the gateway.
    pub port: u16,
    /// The user to log in as.
    pub user: String,
    /// The list of keys that lets a key in here.
    pub list: KeyList,
}

/// What a device may reach on this host, as the server's config says it: the SSH host, the
/// user in the VM, and whether the host shell is on and as whom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The SSH host.
    pub host: String,
    /// The VM user.
    pub vm_user: String,
    /// The user's account on this server, which the host shell logs in as (or would).
    pub host_user: String,
    /// Whether the host shell is on.
    pub host_shell: bool,
    /// This server's name.
    pub server: String,
}

/// The place this host offers.
///
/// # Errors
///
/// When the host is not set up, or the gateway's SSH server is off.
pub fn place(system: &dyn System, paths: &Paths) -> Result<Place, SetupError> {
    let Some(config) = existing_config(system, paths) else {
        return fail(format!(
            "this server is not set up: {} is missing or not valid. On the server, `devbox up` sets it up.",
            paths.config().display()
        ));
    };
    if !config["gateway"]["ssh_listen"].is_string() {
        return fail(
            "the gateway's SSH server is off, so no device reaches anything over SSH. `devbox up --ssh-port 2222` turns it on.",
        );
    }
    let record = super::vm::remembered(system, paths);
    let host_user = config["host_shell"]["user"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| system.env("SUDO_USER").filter(|user| !user.is_empty() && user != "root"))
        .unwrap_or_default();
    let server = read(system, std::path::Path::new("/etc/hostname"))
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "this server".to_owned());
    Ok(Place {
        host: config["hosts"]["ssh"].as_str().unwrap_or_default().to_owned(),
        vm_user: vm_user(&config, &record).unwrap_or_default(),
        host_user,
        host_shell: config["host_shell"].is_object(),
        server,
    })
}

/// The entries for what a device reaches.
#[must_use]
pub fn entries(place: &Place, reach: Reach) -> Vec<Entry> {
    reach
        .lists()
        .into_iter()
        .map(|list| match list {
            KeyList::Vm => Entry {
                label: "the devbox".to_owned(),
                alias: "devbox".to_owned(),
                host: place.host.clone(),
                port: 22,
                user: place.vm_user.clone(),
                list,
            },
            KeyList::Host => Entry {
                label: "this server".to_owned(),
                alias: "devbox-host".to_owned(),
                host: place.host.clone(),
                port: 22,
                user: super::host_shell::SSH_USER.to_owned(),
                list,
            },
        })
        .collect()
}

/// `label (user@)`, for each entry: "the devbox (dev@), this server (host@)".
#[must_use]
pub fn named(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(|entry| format!("{} ({}@)", entry.label, entry.user))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Opens a one-time link where the device hands its key, as `devbox ssh keys pair` does,
/// with what the page shows once it has: the entries to add in Rex.
///
/// # Errors
///
/// As [`ssh::pair`].
pub fn open(
    system: &dyn System,
    paths: &Paths,
    name: &str,
    device: Device,
    entries: &[Entry],
) -> Result<ssh::PairLink, SetupError> {
    let shown: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let mut label = entry.label.clone();
            if let Some(first) = label.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            json!({"label": label, "host": entry.host, "port": entry.port, "user": entry.user})
        })
        .collect();
    ssh::pair_with(system, &SshOptions { paths: paths.clone() }, name, device.word(), &shown)
}

/// Lets `key` in to every list of `entries`, under `name`. A list that has it already keeps it,
/// under the name it has there unless `rename` (a name the person gave). Returns the key as the
/// lists have it, and the names it had before in the lists that had it.
///
/// # Errors
///
/// As [`ssh::add_key`].
pub fn let_in(
    system: &dyn System,
    paths: &Paths,
    key: &str,
    named: (&str, bool),
    entries: &[Entry],
) -> Result<LetIn, SetupError> {
    let_in_each(system, paths, key, named, entries, &mut |_, _| {})
}

/// [`let_in`], telling `told` of each list the key was let in to as it happens (the list, and
/// the key as it is there), before the next list is touched: when a later list fails, what was
/// let in before it is known, and can be recorded.
///
/// # Errors
///
/// As [`let_in`].
pub(crate) fn let_in_each(
    system: &dyn System,
    paths: &Paths,
    key: &str,
    (name, rename): (&str, bool),
    entries: &[Entry],
    told: &mut dyn FnMut(KeyList, &SshKey),
) -> Result<LetIn, SetupError> {
    let options = SshOptions { paths: paths.clone() };
    let mut added = None;
    // Where it was let in before, and as what: any list, not only those it is let in to now.
    let known_as = ssh::known_as(system, paths, key);
    for entry in entries {
        let change = ssh::let_key_in(system, &options, entry.list, key, name, rename)?;
        if let Some(key) = change.keys.first() {
            told(entry.list, key);
        }
        added = added.or_else(|| change.keys.into_iter().next());
    }
    let Some(mut added) = added else { return fail("nothing was chosen for the key to reach.") };
    added.reaches = ssh::reaches(system, paths, &added.fingerprint);
    Ok(LetIn { key: added, known_as })
}

/// What [`let_in`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LetIn {
    /// The key, as the first list has it, and everywhere it reaches now.
    pub key: SshKey,
    /// The lists that had it already, and its name in each.
    pub known_as: Vec<(KeyList, String)>,
}

/// What the gateway said when asked whether it would let a key in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "lowercase")]
pub enum Probe {
    /// It would.
    Accepted,
    /// It would not.
    Refused,
    /// It could not be asked: why.
    Unknown {
        /// Why, for a person.
        why: String,
    },
}

/// Asks the gateway's SSH server on this host whether it would let `key` in as `user`: what a
/// device's client asks before it signs, so only the public key is needed
/// (`devbox-gateway probe-key`).
#[must_use]
pub fn probe(system: &dyn System, paths: &Paths, user: &str, key: &str) -> Probe {
    let gateway = paths.current().join("devbox-gateway");
    let config = paths.etc.to_string_lossy().into_owned();
    let state = paths.state.join("gateway").to_string_lossy().into_owned();
    let command = Command::new(
        gateway.to_string_lossy().as_ref(),
        ["probe-key", "--config-dir", &config, "--state-dir", &state, "--user", user, "--key", key],
    )
    .timeout(Duration::from_secs(20));
    let output = match system.run(&command) {
        Ok(output) => output,
        Err(error) => {
            return Probe::Unknown { why: format!("the gateway could not be run: {error}") };
        }
    };
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    match (answer["accepted"].as_bool(), answer["error"].as_str()) {
        (_, Some(why)) => Probe::Unknown { why: why.to_owned() },
        (Some(true), None) => Probe::Accepted,
        (Some(false), None) => Probe::Refused,
        (None, None) => Probe::Unknown {
            why: format!("the gateway did not say: {}", output.error_text().trim()),
        },
    }
}

/// How long `devbox pair` waits for the device's first login.
pub(crate) const FIRST_LOGIN_WITHIN: Duration = Duration::from_secs(5 * 60);

/// When the key with `fingerprint` first logged in at or after `since` (Unix ms), as the gateway
/// records it, waiting up to `within`. `None` when it did not.
#[must_use]
pub(crate) fn first_login(
    system: &dyn System,
    paths: &Paths,
    fingerprint: &str,
    since: i64,
    within: Duration,
) -> Option<i64> {
    let until = super::now(system).saturating_mul(1000)
        + i64::try_from(within.as_millis()).unwrap_or(i64::MAX);
    loop {
        let used = ssh::last_used(system, paths, fingerprint).filter(|at| *at >= since);
        if used.is_some() {
            return used;
        }
        if super::now(system).saturating_mul(1000) >= until {
            return None;
        }
        system.sleep(Duration::from_secs(1));
    }
}

/// The `LaunchAgent` the block installs on a Mac, which puts the keys of the Keychain back in the
/// agent at every login (`ssh-add --apple-load-keychain`): macOS's agent forgets them at a restart,
/// and the Rex app ("SSH agent: System") then has no key.
pub(crate) const MAC_AGENT: &str = "~/Library/LaunchAgents/io.devbox.ssh-add.plist";

/// The marked lines at the very top of a Mac's `~/.ssh/config`, outside any `Host`, that hold
/// `IgnoreUnknown UseKeychain`: only Apple's ssh knows `UseKeychain`, an option ssh does not
/// know is an error in every `Host` entry, matching or not, and `IgnoreUnknown` counts only
/// where it applies to the host asked for (written inside devbox's entries, it
/// would leave an ssh that is not Apple's refusing the file for every other host).
const KEYCHAIN_BEGIN: &str = "# >>> devbox keychain";
const KEYCHAIN_END: &str = "# <<< devbox keychain";

/// The block a computer pastes into its terminal: POSIX `sh` and OpenSSH, nothing of devbox.
/// It finds the computer's key: the SSH agent's (for Rex on a Mac with the system agent and for
/// every client that uses the agent), else `~/.ssh/id_ed25519`, else it makes one. When the
/// agent's key has its private file on the computer (an `~/.ssh/id_*` whose public half is the
/// same), the `Host` entries use that file; only a key that lives in the agent alone (1Password,
/// Secretive, a hardware key) gets a public-only copy, and the block says the computer logs in
/// only while the agent holds it (macOS's agent forgets a key at a restart, and a public-only
/// copy leaves ssh nothing to sign with). On a Mac, for a key with its file, it adds the
/// Keychain lines, puts the key in the Keychain once with Apple's own `/usr/bin/ssh-add`
/// (Homebrew's has no `--apple-use-keychain`), and installs [`MAC_AGENT`]. It sends the key over
/// the one-time link `url`, pins the gateway's `host_key` in `~/.ssh/known_hosts_devbox`, writes
/// a `Host` block for each entry at the top of `~/.ssh/config` (replacing what an earlier block
/// wrote), logs in once with each, and says what to type into Rex. Run again, it changes nothing
/// but the link, which works once. [`computer_undo_block`] takes each of these away.
#[must_use]
pub fn computer_block(url: &str, entries: &[Entry], host_key: &str) -> String {
    let (begin, end) = ("# >>> devbox pair", "# <<< devbox pair");
    let Some(first) = entries.first() else { return String::new() };
    let pinned = if first.port == 22 {
        first.host.clone()
    } else {
        format!("[{}]:{}", first.host, first.port)
    };
    let mut hosts = String::new();
    for entry in entries {
        let _ = writeln!(
            hosts,
            "printf '%s\\n' 'Host {alias}' '  HostName {host}' '  Port {port}' '  User {user}' \"  IdentityFile $id\" '  IdentitiesOnly yes'; keep; printf '%s\\n' '  UserKnownHostsFile ~/.ssh/known_hosts_devbox' '  StrictHostKeyChecking yes' '  ConnectTimeout 15' '  ServerAliveInterval 15' '  ServerAliveCountMax 3' '  SendEnv COLORTERM'",
            alias = entry.alias,
            host = entry.host,
            port = entry.port,
            user = entry.user,
        );
    }
    // The host the link is on, as the block names it when something else answers for it.
    let code = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or_default();
    let aliases = entries.iter().map(|entry| entry.alias.as_str()).collect::<Vec<_>>().join(" ");
    // The login test, then one login with each entry: which one the gateway said sleeps.
    let mut tries = format!("{}asleep=\n", super::ssh::LOGIN);
    let mut rex = String::new();
    for entry in entries {
        let _ = writeln!(
            tries,
            "n=0; until devbox_login {alias}; do n=$((n+1)); if [ $n -ge 10 ]; then if ! ssh-add -L 2>/dev/null | grep -qF \"$key\" && [ ! -f \"${{id%.pub}}\" ]; then echo 'ssh {alias} does not log in: the agent has no key for this. Put it back in the agent, then paste this block again.' >&2; else echo 'ssh {alias} does not log in yet: on the server, `devbox pair` says why.' >&2; fi; break; fi; sleep 2; done; if [ -n \"$devbox_asleep\" ]; then asleep='{alias}'; fi",
            alias = entry.alias,
        );
        let _ = writeln!(
            rex,
            "echo '  {label}: {address}   (or: ssh {alias})'",
            label = entry.label,
            address = crate::render::rex_address(&entry.user, &entry.host, entry.port),
            alias = entry.alias,
        );
    }
    format!(
        "sh <<'DEVBOX'\n\
         set -e\n\
         umask 077\n\
         mkdir -p ~/.ssh && chmod 700 ~/.ssh && touch ~/.ssh/config\n\
         mac=; if [ \"$(uname -s)\" = Darwin ]; then mac=1; fi\n\
         line=$(ssh-add -L 2>/dev/null | grep -m 1 '^ssh-ed25519 ' || ssh-add -L 2>/dev/null | grep -m 1 '^ecdsa-sha2-' || true)\n\
         key=$(printf '%s' \"$line\" | cut -d' ' -f1,2); id=\n\
         if [ -n \"$key\" ]; then\n\
         \x20 for pub in ~/.ssh/id_*.pub; do if [ -f \"$pub\" ] && [ -f \"${{pub%.pub}}\" ] && [ \"$(cut -d' ' -f1,2 \"$pub\")\" = \"$key\" ]; then id=${{pub%.pub}}; break; fi; done\n\
         \x20 if [ -z \"$id\" ]; then id=~/.ssh/devbox_agent_key.pub; printf '%s\\n' \"$line\" > \"$id\"; fi\n\
         else\n\
         \x20 [ -f ~/.ssh/id_ed25519.pub ] || ssh-keygen -q -t ed25519 -N '' -C \"$(whoami)@$(hostname -s)\" -f ~/.ssh/id_ed25519\n\
         \x20 key=$(cut -d' ' -f1,2 ~/.ssh/id_ed25519.pub); id=~/.ssh/id_ed25519\n\
         fi\n\
         keep() {{ case $id in *.pub) ;; *) printf '%s\\n' '  AddKeysToAgent yes'; if [ -n \"$mac\" ]; then printf '%s\\n' '  UseKeychain yes'; fi ;; esac; }}\n\
         answer=$(curl -sS -H 'Content-Type: application/json' -H 'Accept: application/json' -w '\\n%{{http_code}} %{{redirect_url}}' --data \"{{\\\"key\\\":\\\"$key\\\"}}\" '{url}') || {{ echo 'The key did not reach the devbox: {code} could not be asked (curl says why, above). Nothing was written to ~/.ssh/config.' >&2; exit 1; }}\n\
         status=$(printf '%s\\n' \"$answer\" | tail -n 1); body=$(printf '%s\\n' \"$answer\" | sed '$d'); to=${{status#* }}\n\
         case $body in\n\
         \x20 *'\"ok\":true'*) ;;\n\
         \x20 *'\"error\":\"'*) said=${{body#*\\\"error\\\":\\\"}}; printf '%s\\n' \"The key did not reach the devbox: it said: ${{said%%\\\"*}}\" 'Nothing was written to ~/.ssh/config.' >&2; exit 1 ;;\n\
         \x20 *) case $status in 30*) said=\"a sign-in or a redirect answered in its place (HTTP ${{status%% *}}, to ${{to%%\\?*}})\" ;; *) said=\"HTTP ${{status%% *}} answered, and not with the devbox's own answer\" ;; esac\n\
         \x20   printf '%s\\n' \"The key did not reach the devbox: $said.\" 'Whatever is in front of {code} (Cloudflare Access, another sign-in) has to let the path __devbox/pair through without a sign-in: the link is the secret, works once and for ten minutes, and takes only a public key. In Cloudflare Zero Trust, Access, Applications: add a self-hosted application for {code} with the path __devbox/pair, and give it a policy with the action Bypass for Everyone; the editor stays behind Access. Then paste this block again, or after ten minutes the new one `devbox pair` gives on the server.' 'Nothing was written to ~/.ssh/config.' >&2; exit 1 ;;\n\
         esac\n\
         echo \"Sent this computer's key: $key\"\n\
         case $id in\n\
         \x20 *.pub) case ${{SSH_AUTH_SOCK:-}} in *1password*|*1Password*) agent=1Password ;; *ecretive*) agent=Secretive ;; *) agent='its SSH agent' ;; esac\n\
         \x20   echo \"This computer logs in only while $agent holds the key: its private half is not in ~/.ssh.\" ;;\n\
         \x20 *) if [ -n \"$mac\" ]; then\n\
         \x20     if /usr/bin/ssh-add --apple-use-keychain \"$id\" </dev/tty; then printf '%s\\n' \"$id\" > ~/.ssh/devbox_keychain_key; else echo \"The key was not put in the Keychain: /usr/bin/ssh-add --apple-use-keychain $id does it.\" >&2; fi\n\
         \x20     mkdir -p ~/Library/LaunchAgents\n\
         \x20     printf '%s\\n' '<?xml version=\"1.0\" encoding=\"UTF-8\"?>' '<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">' '<plist version=\"1.0\"><dict>' '<key>Label</key><string>io.devbox.ssh-add</string>' '<key>ProgramArguments</key><array><string>/usr/bin/ssh-add</string><string>--apple-load-keychain</string></array>' '<key>RunAtLoad</key><true/>' '</dict></plist>' > {MAC_AGENT}\n\
         \x20     launchctl bootout \"gui/$(id -u)\" {MAC_AGENT} 2>/dev/null || true\n\
         \x20     launchctl bootstrap \"gui/$(id -u)\" {MAC_AGENT} || echo 'The login item was not loaded: it loads at the next login.' >&2\n\
         \x20     echo \"The key is in the Keychain, and put back in the agent at every login ({MAC_AGENT}).\"\n\
         \x20   fi ;;\n\
         esac\n\
         printf '%s\\n' '{pinned} {host_key}' > ~/.ssh/known_hosts_devbox.new && mv ~/.ssh/known_hosts_devbox.new ~/.ssh/known_hosts_devbox\n\
         {{ if [ -n \"$mac\" ]; then case $id in *.pub) ;; *) printf '%s\\n' '{KEYCHAIN_BEGIN}' 'IgnoreUnknown UseKeychain' '{KEYCHAIN_END}' ;; esac; fi\n\
         echo '{begin}'\n\
         {hosts}\
         echo 'Match all'\n\
         echo '{end}'\n\
         sed -e '/^{KEYCHAIN_BEGIN}$/,/^{KEYCHAIN_END}$/d' -e '/^{begin}$/,/^{end}$/d' ~/.ssh/config; }} > ~/.ssh/config.devbox-new\n\
         if [ -s ~/.ssh/config ] && [ ! -e ~/.ssh/config.before-devbox ] && ! grep -q '^# >>> devbox ' ~/.ssh/config; then cp -p ~/.ssh/config ~/.ssh/config.before-devbox; fi\n\
         cp -p ~/.ssh/config ~/.ssh/config.devbox-was\n\
         cat ~/.ssh/config.devbox-new > ~/.ssh/config && rm ~/.ssh/config.devbox-new\n\
         for h in {aliases} example.invalid; do\n\
         \x20 if ! why=$(ssh -G \"$h\" 2>&1 >/dev/null </dev/null); then\n\
         \x20   cat ~/.ssh/config.devbox-was > ~/.ssh/config && rm ~/.ssh/config.devbox-was\n\
         \x20   printf '%s\\n' \"ssh does not read ~/.ssh/config with devbox's entries in it, so the file was put back as it was. For ssh $h it said:\" \"$why\" >&2\n\
         \x20   if ssh -G example.invalid >/dev/null 2>&1 </dev/null; then echo 'The key was sent, and this computer has no entry to log in with yet. Take the line ssh names out of ~/.ssh/config, or put it under the Host it is for; then on the server `devbox pair` gives a new block to paste (this one works once).' >&2; else echo 'ssh does not read the file as it was either. Take the line it names out of ~/.ssh/config; then on the server `devbox pair` gives a new block to paste (this one works once).' >&2; fi\n\
         \x20   exit 1\n\
         \x20 fi\n\
         done\n\
         rm -f ~/.ssh/config.devbox-was\n\
         {tries}\
         if [ -n \"$asleep\" ]; then printf '%s\\n' \"Done. The devbox is asleep: \\`ssh $asleep\\` wakes it.\" 'In Rex on this computer (SSH agent: System), add a host for each line, pasted as its Server Address (a host Rex has already needs nothing):'; else echo 'Done. In Rex on this computer (SSH agent: System), add a host for each line, pasted as its Server Address (a host Rex has already needs nothing):'; fi\n\
         {rex}\
         DEVBOX\n",
    )
}

/// The block that undoes [`computer_block`] on the computer, each of its changes on a line of its
/// own: the `Host` entries, the pinned host key, the public-only copy of an agent's key, and on a
/// Mac the login item and the key's place in the Keychain. Run again, it changes nothing.
#[must_use]
pub fn computer_undo_block() -> String {
    let (begin, end) = ("# >>> devbox pair", "# <<< devbox pair");
    format!(
        "sh <<'DEVBOX'\n\
         set -e\n\
         if [ -f ~/.ssh/config ] && grep -qx '{begin}' ~/.ssh/config; then sed '/^{begin}$/,/^{end}$/d' ~/.ssh/config > ~/.ssh/config.devbox-new && cat ~/.ssh/config.devbox-new > ~/.ssh/config && rm ~/.ssh/config.devbox-new && echo 'took the devbox Host entries out of ~/.ssh/config'; fi\n\
         if [ -f ~/.ssh/config ] && grep -qx '{KEYCHAIN_BEGIN}' ~/.ssh/config; then sed '/^{KEYCHAIN_BEGIN}$/,/^{KEYCHAIN_END}$/d' ~/.ssh/config > ~/.ssh/config.devbox-new && cat ~/.ssh/config.devbox-new > ~/.ssh/config && rm ~/.ssh/config.devbox-new && echo 'took the IgnoreUnknown UseKeychain line devbox wrote out of ~/.ssh/config'; fi\n\
         if [ -e ~/.ssh/known_hosts_devbox ]; then rm ~/.ssh/known_hosts_devbox && echo 'deleted ~/.ssh/known_hosts_devbox'; fi\n\
         if [ -e ~/.ssh/devbox_agent_key.pub ]; then rm ~/.ssh/devbox_agent_key.pub && echo 'deleted ~/.ssh/devbox_agent_key.pub'; fi\n\
         if [ -e {MAC_AGENT} ]; then launchctl bootout \"gui/$(id -u)\" {MAC_AGENT} 2>/dev/null || true; rm {MAC_AGENT} && echo 'deleted the login item {MAC_AGENT}'; fi\n\
         if [ -f ~/.ssh/devbox_keychain_key ]; then k=$(cat ~/.ssh/devbox_keychain_key); /usr/bin/ssh-add -d --apple-use-keychain \"$k\" 2>/dev/null && echo \"took $k out of the Keychain\" || true; rm ~/.ssh/devbox_keychain_key; fi\n\
         echo 'devbox pair is undone on this computer'\n\
         DEVBOX\n",
    )
}

/// How each entry answered the probe, for people: "✓ Rex can reach: the devbox (dev@), this
/// server (host@)", and a line for each that cannot.
#[must_use]
pub fn tested(results: &[(Entry, Probe)], program: &str) -> String {
    let reached: Vec<Entry> = results
        .iter()
        .filter(|(_, probe)| *probe == Probe::Accepted)
        .map(|(entry, _)| entry.clone())
        .collect();
    let mut out = String::new();
    if !reached.is_empty() {
        let _ = writeln!(out, "✓ Rex can reach: {}", named(&reached));
    }
    for (entry, probe) in results {
        match probe {
            Probe::Accepted => {}
            Probe::Refused => {
                let _ = writeln!(
                    out,
                    "✗ The gateway does not let this key reach {} ({}@): `{program} doctor` says why",
                    entry.label, entry.user
                );
            }
            Probe::Unknown { why } => {
                let _ = writeln!(out, "? Not tested for {} ({}@): {why}", entry.label, entry.user);
            }
        }
    }
    out
}
