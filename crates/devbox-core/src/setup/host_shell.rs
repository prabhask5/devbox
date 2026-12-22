//! The host's own shell through the gateway (`devbox up --host-shell`): a client that logs in
//! to the gateway's SSH server as `host`, with a key of `/etc/devbox/host_authorized_keys`, is
//! relayed to the host's sshd on `127.0.0.1:22` as the user's account on the host. For that the
//! gateway has a key of its own (`host_shell_ed25519_key` in its state directory), which only
//! that user lets in, through a block of their `~/.ssh/authorized_keys` that devbox marks as
//! its own. Rex's server runs for that user, so that the Rex app finds their sessions.
//!
//! The block is put at the top of the file and taken out exactly as it was put in, so that
//! turning the host shell off leaves the file as it was before, byte for byte.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Action, Context, Paths, SetupError, Step, fail, read, run};
use crate::system::{Command, System};

/// The SSH user name that asks the gateway for the host instead of the VM.
pub const SSH_USER: &str = "host";
/// The gateway's own key for the host's sshd, in its state directory's `ssh/`.
pub(crate) const KEY_FILE: &str = "host_shell_ed25519_key";
/// The comment of that key.
const KEY_COMMENT: &str = "devbox-gateway host shell";
/// Where the gateway reaches the host's sshd.
pub(crate) const ADDRESS: &str = "127.0.0.1:22";
/// The host's sshd's own ed25519 host key, which the gateway pins.
pub(crate) const SSHD_HOST_KEY: &str = "/etc/ssh/ssh_host_ed25519_key.pub";
/// The first and last lines of devbox's block in the user's `authorized_keys`.
const BEGIN: &str =
    "# >>> devbox host shell: the gateway's key; `devbox up --no-host-shell` takes it out";
const END: &str = "# <<< devbox host shell";
/// What the gateway's key may do on the host: log in from this host only, and forward nothing
/// (the gateway refuses forwards before they get here as well).
const KEY_OPTIONS: &str =
    "from=\"127.0.0.1,::1\",no-port-forwarding,no-agent-forwarding,no-X11-forwarding";
/// Installs Rex for a user on the host, from Rex's apt repository as the VM gets it, and takes
/// its server away again (`on <user>`, `off <user>`).
const REX_SCRIPT: &str = include_str!("../../host/host-shell-rex.sh");

impl Paths {
    /// The keys that may reach the host's shell, apart from those that may reach the VM:
    /// written by `devbox up --host-shell-key` and `devbox ssh keys --host`, read by the gateway.
    #[must_use]
    pub fn host_authorized_keys(&self) -> PathBuf {
        self.etc.join("host_authorized_keys")
    }

    /// The gateway's own key for the host's sshd.
    #[must_use]
    pub fn host_shell_key(&self) -> PathBuf {
        self.gateway_ssh().join(KEY_FILE)
    }
}

/// The user's account on the host, as the system knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Account {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
}

impl Account {
    /// Their `~/.ssh/authorized_keys`.
    pub fn authorized_keys(&self) -> PathBuf {
        self.home.join(".ssh/authorized_keys")
    }

    /// Where `rex server install` leaves the user unit that starts their Rex server.
    fn rex_socket(&self) -> PathBuf {
        self.home.join(".config/systemd/user/sockets.target.wants/rex.socket")
    }
}

/// A user of the host, from `getent passwd`.
pub(crate) fn account(system: &dyn System, name: &str) -> Option<Account> {
    let line = run(system, "getent", &["passwd", name])?;
    let fields: Vec<&str> = line.trim().split(':').collect();
    let [_, _, uid, gid, _, home, ..] = fields.as_slice() else { return None };
    Some(Account {
        name: name.to_owned(),
        uid: uid.parse().ok()?,
        gid: gid.parse().ok()?,
        home: PathBuf::from(home),
    })
}

/// The block for the gateway's public key `key` (`ssh-ed25519 AAAA…`), as it is put in.
fn block(key: &str) -> String {
    format!("{BEGIN}\n{KEY_OPTIONS} {} {KEY_COMMENT}\n{END}\n", super::steps::key_of(key))
}

/// `text` (an `authorized_keys`) with devbox's block for `key` at the top, in place of any block
/// of devbox's there was.
#[must_use]
pub fn with_block(text: &str, key: &str) -> String {
    block(key) + &without_block(text)
}

/// `text` without devbox's block: every line from its first line to its last, each with its
/// line ending. What was around it stays exactly as it was.
#[must_use]
pub fn without_block(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if !inside && bare == BEGIN {
            inside = true;
        } else if inside && bare == END {
            inside = false;
        } else if !inside {
            out.push_str(line);
        }
    }
    out
}

/// The gateway's public key for the host, when it has made one.
fn public_key(system: &dyn System, paths: &Paths) -> Option<String> {
    let line = read(system, &paths.host_shell_key().with_extension("pub"))?;
    let key = super::steps::key_of(&line);
    key.contains(' ').then_some(key)
}

/// Whether the user's `authorized_keys` holds devbox's block for the gateway's current key.
pub(crate) fn authorized(system: &dyn System, paths: &Paths, account: &Account) -> bool {
    let (Some(key), Some(text)) =
        (public_key(system, paths), read(system, &account.authorized_keys()))
    else {
        return false;
    };
    text.starts_with(&block(&key))
}

/// Whether the user's `authorized_keys` holds a block of devbox's.
pub(crate) fn has_block(system: &dyn System, account: &Account) -> bool {
    read(system, &account.authorized_keys()).is_some_and(|text| text.lines().any(|l| l == BEGIN))
}

/// Whether Rex is installed and its server set to start for the user.
pub(crate) fn rex_installed(system: &dyn System, account: &Account) -> bool {
    system.exists(Path::new("/usr/bin/rex")) && system.read_link(&account.rex_socket()).is_ok()
}

/// The `[host_shell]` section of the host config, as the options say, else as it is: on, with
/// the user's account and the host's sshd host key read now; off, absent.
pub(crate) fn setting(
    c: &Context,
    existing: Option<&Value>,
    vm_user: &str,
    settings: &mut Value,
) -> Result<(), SetupError> {
    let was = existing.map_or(&Value::Null, |config| &config["host_shell"]);
    let on = c.options.host_shell.unwrap_or(was.is_object());
    if !on && !c.options.host_shell_keys.is_empty() {
        return fail(
            "--host-shell-key is for the server's own shell, which is off: pass --host-shell with it.",
        );
    }
    if !on {
        if let Some(settings) = settings.as_object_mut() {
            settings.remove("host_shell");
        }
        return Ok(());
    }
    let invoking = c.system.env("SUDO_USER").filter(|user| !user.is_empty() && user != "root");
    let Some(user) = c
        .options
        .host_user
        .clone()
        .or_else(|| was["user"].as_str().map(str::to_owned))
        .or(invoking)
    else {
        return fail(
            "which user on this server may the server's own shell log in as? Pass --host-user followed by the user you log in to the server with (`whoami` shows it when you are logged in as yourself); its sudo asks for your password.",
        );
    };
    if user == "root" {
        return fail(
            "the server's own shell logs in as your own user on the server, never as root: pass --host-user followed by the user you log in to the server with (`whoami` shows it when you are logged in as yourself). sudo there asks for your password as it does now.",
        );
    }
    if vm_user == SSH_USER {
        return fail(format!(
            "the user in the devbox is called {SSH_USER}, which is the SSH user name that asks for the server's own shell: the two cannot be told apart."
        ));
    }
    if account(c.system, &user).is_none() {
        return fail(format!(
            "there is no user {user} on this server: pass --host-user followed by the user you log in to the server with (`whoami` shows it when you are logged in as yourself)."
        ));
    }
    let Some(host_key) = read(c.system, Path::new(SSHD_HOST_KEY))
        .map(|line| super::steps::key_of(&line))
        .filter(|key| key.starts_with("ssh-ed25519 "))
    else {
        return fail(format!(
            "the server's own shell goes through this server's own sshd, and {SSHD_HOST_KEY} is not there: install OpenSSH's server (`apt install openssh-server`), then run devbox up --host-shell again."
        ));
    };
    let address = was["address"].as_str().unwrap_or(ADDRESS);
    settings["host_shell"] = json!({"user": user, "address": address, "ssh_host_key": host_key});
    Ok(())
}

/// A key line given for the host shell, checked: `<kind> <key> <name>`, the name being the key's
/// comment, else `key`.
fn checked(system: &dyn System, given: &str) -> Result<(String, String), SetupError> {
    super::ssh::accepted(system, given)
        .map_err(|why| SetupError(format!("--host-shell-key: {why}")))
}

/// The step of `up` for the host shell: on, the gateway's key for it, the keys that may use it,
/// the block in the user's `authorized_keys` and Rex's server for them; off, what is left of
/// it taken away. `None` when there is nothing to say.
pub(crate) fn step(
    c: &Context,
    existing: Option<&Value>,
    desired: &Value,
) -> Result<Option<Step>, SetupError> {
    let mut step = Step::new(0, "Server's own shell");
    match desired["host_shell"]["user"].as_str() {
        Some(user) => on(c, user, desired["hosts"]["ssh"].as_str().unwrap_or_default(), &mut step)?,
        None => off(c, existing, &mut step),
    }
    Ok((!step.lines.is_empty()).then_some(step))
}

/// The host shell on: the gateway's key for it, the keys that may use it, the block in the
/// user's `authorized_keys`, Rex's server for them.
fn on(c: &Context, user: &str, ssh_host: &str, step: &mut Step) -> Result<(), SetupError> {
    let paths = c.paths;
    {
        let Some(account) = account(c.system, user) else {
            return fail(format!(
                "there is no user {user} on this server: pass --host-user followed by the user you log in to the server with (`whoami` shows it when you are logged in as yourself)."
            ));
        };
        let key = paths.host_shell_key();
        if !c.system.exists(&key) {
            step.act(
                format!("+ make the gateway's own key for this server's sshd ({})", key.display()),
                Action::Keygen { path: key, comment: KEY_COMMENT.to_owned() },
            );
        }
        // The keys that may reach the host: those there are, and those given.
        let list = paths.host_authorized_keys();
        let present = read(c.system, &list).unwrap_or_default();
        let mut text = present.clone();
        let today = crate::time::date(super::now(c.system), 0);
        for given in &c.options.host_shell_keys {
            let (key, name) = checked(c.system, given)?;
            // Under the name the VM's list has for it, if it has it: one key, one name.
            let name = super::ssh::name_elsewhere(c.system, paths, &key, super::ssh::KeyList::Host)
                .unwrap_or(name);
            if !text.lines().any(|line| super::steps::key_of(line) == key) {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                let _ = writeln!(text, "{key} {name} paired {today}");
            }
        }
        let count =
            text.lines().filter(|line| line.contains(' ') && !line.starts_with('#')).count();
        if text == present {
            step.say(format!(
                "up to date: {count} key(s) may reach this server as {SSH_USER}@ ({})",
                list.display()
            ));
        } else {
            step.act(
                format!(
                    "+ let {count} key(s) reach this server as {SSH_USER}@, apart from the devbox's ({})",
                    list.display()
                ),
                Action::HostKeys(text),
            );
        }
        if count == 0 {
            if c.options.host_shell == Some(true) {
                return fail(format!(
                    "the server's own shell needs a key that may use it: in the Rex app, add a host with the Server Address ssh://{SSH_USER}@{ssh_host}:22, and copy its public key; then run `devbox up --host-shell` on a terminal and paste it when asked, or pass it with --host-shell-key '…' in single quotes."
                ));
            }
            step.say(format!("no key may use the server's own shell yet: in the Rex app, add a host with the Server Address ssh://{SSH_USER}@{ssh_host}:22, copy its public key, and paste it when `devbox up --host-shell` on a terminal asks"));
        }
        let file = account.authorized_keys();
        if authorized(c.system, paths, &account) {
            step.say(format!(
                "up to date: {} lets the gateway in, from this server only",
                file.display()
            ));
        } else {
            step.act(
                format!("+ let the gateway's key into {}, from this server only, in a block marked as devbox's at the top", file.display()),
                Action::HostAuthorize(user.to_owned()),
            );
        }
        if rex_installed(c.system, &account) {
            step.say(format!("up to date: Rex's server runs for {user}"));
        } else {
            step.act(
                format!("+ install Rex for {user}, from Rex's apt repository as the devbox gets it, and start their Rex server"),
                Action::HostRex { user: user.to_owned(), on: true },
            );
        }
    }
    Ok(())
}

/// The host shell off: what was there of it goes; Rex's server stays unless stopping
/// it was asked for.
fn off(c: &Context, existing: Option<&Value>, step: &mut Step) {
    let paths = c.paths;
    let was = existing.and_then(|config| config["host_shell"]["user"].as_str());
    let invoking = c.system.env("SUDO_USER").filter(|user| !user.is_empty() && user != "root");
    let candidate = was.map(str::to_owned).or_else(|| c.options.host_user.clone()).or(invoking);
    if let Some(account) = candidate.as_deref().and_then(|user| account(c.system, user)) {
        if has_block(c.system, &account) {
            step.act(
                format!(
                    "- take the gateway's key out of {}: devbox's block, nothing else",
                    account.authorized_keys().display()
                ),
                Action::HostUnauthorize(account.name.clone()),
            );
        }
        if was.is_some() && rex_installed(c.system, &account) {
            if c.options.remove_host_rex {
                step.act(
                    format!(
                        "- stop Rex's server for {}, and stop starting it with the server",
                        account.name
                    ),
                    Action::HostRex { user: account.name.clone(), on: false },
                );
            } else {
                step.say(format!("Rex's server stays for {} on this server", account.name));
            }
        }
    }
    let key = paths.host_shell_key();
    if c.system.exists(&key) {
        step.act(
            format!("- delete the gateway's key for this server's sshd ({})", key.display()),
            Action::Remove(vec![key.clone(), key.with_extension("pub")]),
        );
    }
}

/// Puts devbox's block for the gateway's key at the top of the user's `authorized_keys`, which
/// stays theirs: `~/.ssh` 0700 and the file 0600 when devbox makes them.
pub(crate) fn authorize(system: &dyn System, paths: &Paths, user: &str) -> Result<(), SetupError> {
    let Some(account) = account(system, user) else {
        return fail(format!("there is no user {user} on this server"));
    };
    let Some(key) = public_key(system, paths) else {
        return fail(format!(
            "{} has no public half next to it: run devbox up --host-shell again",
            paths.host_shell_key().display()
        ));
    };
    let dir = account.home.join(".ssh");
    if !system.exists(&dir) {
        system.create_dir_all(&dir, 0o700).map_err(io(&dir))?;
        system.set_owner(&dir, account.uid, account.gid).map_err(io(&dir))?;
    }
    let file = account.authorized_keys();
    let (mode, owner) = system
        .metadata(&file)
        .map_or((0o600, (account.uid, account.gid)), |meta| (meta.mode, (meta.uid, meta.gid)));
    let text = read(system, &file).unwrap_or_default();
    system.write(&file, with_block(&text, &key).as_bytes(), mode).map_err(io(&file))?;
    system.set_owner(&file, owner.0, owner.1).map_err(io(&file))
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> SetupError + '_ {
    move |err| SetupError(format!("{}: {err}", path.display()))
}

/// Takes devbox's block out of the user's `authorized_keys`, and nothing else: a file that held
/// nothing else is removed.
pub(crate) fn unauthorize(system: &dyn System, user: &str) -> Result<(), SetupError> {
    let Some(account) = account(system, user) else { return Ok(()) };
    let file = account.authorized_keys();
    let Some(text) = read(system, &file) else { return Ok(()) };
    let left = without_block(&text);
    if left == text {
        return Ok(());
    }
    if left.is_empty() {
        return system.remove_file(&file).map_err(io(&file));
    }
    let meta = system.metadata(&file).map_err(io(&file))?;
    system.write(&file, left.as_bytes(), meta.mode).map_err(io(&file))?;
    system.set_owner(&file, meta.uid, meta.gid).map_err(io(&file))
}

/// `devbox down`, when that was asked for: stops the user's Rex server on the host and its start
/// with the host. Rex's package stays.
///
/// # Errors
///
/// When the server could not be stopped; the message says why.
pub(crate) fn stop_rex(system: &dyn System, user: &str) -> Result<(), SetupError> {
    rex(system, user, false)
}

/// Installs Rex and starts the user's Rex server (`on`), or stops it and its start with the
/// host (`off`, which leaves the package).
pub(crate) fn rex(system: &dyn System, user: &str, on: bool) -> Result<(), SetupError> {
    let verb = if on { "on" } else { "off" };
    let command = Command::new("sh", ["-c", REX_SCRIPT, "sh", verb, user])
        .timeout(std::time::Duration::from_secs(600));
    match system.run(&command) {
        Ok(output) if output.success() => Ok(()),
        Ok(output) => fail(format!(
            "Rex's server could not be {} for {user}: {}",
            if on { "set up" } else { "stopped" },
            output.error_text()
        )),
        Err(err) => fail(format!("Rex's server for {user}: {err}")),
    }
}

/// The host shell for `status`: on or off, the user, and the keys that may use it.
pub(crate) fn status(system: &dyn System, paths: &Paths, config: &Value) -> Value {
    let shell = &config["host_shell"];
    let Some(user) = shell["user"].as_str() else { return json!({"on": false}) };
    let keys = super::ssh::host_keys_listed(system, paths);
    json!({"on": true, "user": user, "address": shell["address"], "keys": keys})
}
