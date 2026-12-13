//! `devbox down`: removes what `up` makes on the host, and puts nothing back. It works from
//! `devbox.toml` and the places devbox always uses, so it needs no record of what an `up` did.
//! What a later `up` needs to bring SSH back as it was stays: the gateway's keys, the keys let
//! in, and the secrets. The VM stays unless the owner asks for it to be deleted.
//!
//! Spec: ARCHITECTURE.md § Setup (What `down` removes).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::host::{GATEWAY_USER, UNITS};
use super::{
    Paths, SetupError, docker_network, existing_config, firewall_rule, gateway_ids, notices, vm,
};
use crate::firewall::{self, Manager};
use crate::incus::{Incus, Instance};
use crate::system::{Command, System};

/// Dokploy's routing file of devbox's, which `up` writes where nothing else is asked for.
const DOKPLOY_ROUTES: &str = "/etc/dokploy/traefik/dynamic/devbox.yml";

/// What `devbox down` was asked for.
#[derive(Clone, Debug, Default)]
pub struct DownOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
    /// Also delete the VM with everything on it: what the owner answered when asked.
    pub delete_vm: bool,
    /// Only say what would be removed.
    pub dry_run: bool,
    /// The embedder's own firewall manager: the one it gave `up`.
    pub firewall_manager: Option<Arc<dyn Manager>>,
}

/// What `down` removed, or would remove.
#[derive(Clone, Debug, serde::Serialize)]
pub struct DownReport {
    /// The version of this report's shape.
    pub v: u32,
    /// What the owner should know before anything else, one line each.
    pub notices: Vec<String>,
    /// Whether this is only what would be done.
    pub dry_run: bool,
    /// What was removed (or would be), one line each. Empty when devbox is not set up here.
    pub done: Vec<String>,
    /// What stays, one line each.
    pub kept: Vec<String>,
    /// devbox's VM, when it is there: the one `delete_vm` deletes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vm: Option<String>,
    /// The user on the host whose Rex server the host shell installed, when it is there: it
    /// stays unless the owner asks ([`super::host_shell::stop_rex`]).
    #[serde(rename = "hostRex", skip_serializing_if = "Option::is_none")]
    pub host_rex: Option<String>,
}

/// One pass over what `up` makes: looked at, and removed unless this is a dry run.
struct Pass<'a> {
    system: &'a dyn System,
    real: bool,
    done: Vec<String>,
    kept: Vec<String>,
}

impl Pass<'_> {
    /// Says that something was done, or that it would be.
    fn did(&mut self, did: &str, would: &str, what: &str) {
        self.done.push(format!("{} {what}", if self.real { did } else { would }));
    }

    /// Runs a command; one that fails is said and does not stop the rest.
    fn run(&mut self, words: &[&str]) {
        if !self.real {
            return;
        }
        let line = words.join(" ");
        let Some((program, args)) = words.split_first() else { return };
        let command = Command::new(program, args.iter().copied()).timeout(Duration::from_secs(120));
        match self.system.run(&command) {
            Ok(output) if output.success() => {}
            Ok(output) => self.done.push(format!("`{line}` failed: {}", output.error_text())),
            Err(err) => self.done.push(format!("`{line}` could not be run: {err}")),
        }
    }

    /// Removes a file that is there.
    fn remove(&mut self, path: &Path, what: &str) -> Result<(), SetupError> {
        if !self.system.exists(path) {
            return Ok(());
        }
        if self.real {
            self.system
                .remove_file(path)
                .map_err(|err| SetupError(format!("{}: {err}", path.display())))?;
        }
        self.did("removed", "remove", &format!("{}{what}", path.display()));
        Ok(())
    }

    /// Says that a file that is there stays, and what it is.
    fn keep(&mut self, path: &Path, what: &str) {
        if self.system.exists(path) {
            self.kept.push(format!("{}: {what}", path.display()));
        }
    }
}

/// Removes what `up` makes on this host: the gateway's units and the update timer, the route,
/// the firewall rule, the gateway's key in the VM, the config `up` generated and the gateway's
/// user. The VM is deleted only with `delete_vm`. Run again, it goes on where it stopped.
///
/// # Errors
///
/// When a file cannot be removed or the firewall manager fails; what was removed until then
/// stays removed.
pub fn down(system: &dyn System, options: &DownOptions) -> Result<DownReport, SetupError> {
    let paths = &options.paths;
    let config = existing_config(system, paths);
    let record = vm::remembered(system, paths);
    let mut pass = Pass { system, real: !options.dry_run, done: Vec::new(), kept: Vec::new() };

    units(&mut pass, paths)?;
    let routes = match &config {
        Some(config) => config["routing"]["file"].as_str().map(PathBuf::from),
        None => Some(PathBuf::from(DOKPLOY_ROUTES)),
    };
    // Only the file devbox wrote: one of somebody else's in its place stays.
    let written = |path: &PathBuf| {
        system.read(path).is_ok_and(|bytes| bytes.starts_with(super::files::ROUTES_MARK.as_bytes()))
    };
    if let Some(routes) = routes.filter(written) {
        pass.remove(&routes, ": the route to the gateway")?;
    }
    firewall_rule_out(&mut pass, options, config.as_ref())?;

    let incus = Incus::new(system, &paths.incus_socket);
    let settings = config.as_ref().unwrap_or(&Value::Null);
    let name = settings["instance"].as_str().or(record["instance"].as_str());
    // Incus that does not answer does not keep the rest from being removed.
    let found = name.and_then(|name| Some((name, incus.instance(name).ok()??)));
    let ours = found.as_ref().filter(|(name, instance)| {
        settings["instance"] == json!(name) || instance.config.contains_key(super::MARK)
    });
    let deleted = options.delete_vm && ours.is_some();
    if let (Some((name, _)), Some(user), true, false) =
        (&found, super::vm_user(settings, &record), record["ssh"]["upstream"].is_string(), deleted)
    {
        if !pass.real {
            pass.done.push(format!("take the gateway's SSH key out of {name}"));
        } else if vm::distrust(&incus, name, &user)? {
            pass.done.push(format!("took the gateway's SSH key out of {name}"));
        } else {
            pass.done.push(format!("{name} is not running: the gateway's SSH key stays in it, where it lets nobody in without the gateway"));
        }
    }

    // The metrics agent, when this host has one: out of a VM that runs. One that sleeps is not
    // woken for it.
    let metrics = !settings["metrics"]["key"].is_null() || !record["metrics"].is_null();
    if let (Some((name, instance)), true, false) = (&found, metrics, deleted) {
        let running = instance.status == "Running";
        if running && !pass.real {
            pass.done.push(format!("remove the metrics agent from {name}"));
        } else if running && vm::metrics_gone(&incus, name)? {
            pass.done.push(format!(
                "removed the metrics agent from {name}: its service, its user and its state"
            ));
        } else {
            pass.done.push(format!("{name} is not running: the metrics agent stays in it, where it answers nobody without the hub's private key"));
        }
    }

    let host_rex = host_shell(&mut pass, paths, settings)?;

    // Before the config goes, which is what says that the VM is devbox's.
    if let Some((name, instance)) = ours {
        the_vm(&mut pass, &incus, paths, name, instance, deleted)?;
    }
    for (path, what) in [
        (paths.config(), ""),
        (paths.gateway_config(), ""),
        (paths.pair(), ": a pairing link that was open"),
        (paths.ssh_host_file(), ""),
        (paths.ssh_unban(), ": the SSH bans lifted by hand"),
    ] {
        pass.remove(&path, what)?;
    }
    if gateway_ids(system).is_some() {
        pass.run(&["userdel", GATEWAY_USER]);
        pass.did("removed", "remove", &format!("the user {GATEWAY_USER}"));
    }
    if pass.real {
        // What `up` remembers about a host that is set up, which it no longer is. Its note of
        // the snapshot it took stays with a VM that stays: a later `up` deletes that snapshot
        // once the VM has woken.
        let _ = system.remove_file(&paths.provisioned());
        if deleted || ours.is_none() {
            let _ = system.remove_file(&paths.pre_up_snapshot());
        }
    }
    if !pass.done.is_empty() {
        pass.keep(
            &paths.state.join("gateway"),
            "the gateway's SSH keys, which your computers pin, and its wake history",
        );
        pass.keep(&paths.authorized_keys(), "the keys that are let in over SSH");
        pass.keep(&paths.secrets(), "the wake password's hash");
        pass.keep(&paths.ntfy(), "where pushes to your phone go");
        pass.keep(&paths.github_token(), "the GitHub token you gave");
        pass.keep(
            &crate::kept::file(paths),
            "every change devbox made here, which `devbox log` shows",
        );
    }
    Ok(DownReport {
        v: 1,
        notices: notices(system, options.firewall_manager.is_some()),
        dry_run: options.dry_run,
        vm: ours.filter(|_| !pass.done.is_empty()).map(|(name, _)| (*name).to_owned()),
        kept: if pass.done.is_empty() { Vec::new() } else { pass.kept },
        done: pass.done,
        host_rex,
    })
}

/// The host shell: devbox's block out of the owner's `authorized_keys` and the gateway's key
/// for the host's sshd deleted. Rex's server for the owner stays; its user is returned, for the
/// question whether to stop it too.
fn host_shell(
    pass: &mut Pass,
    paths: &Paths,
    settings: &Value,
) -> Result<Option<String>, SetupError> {
    use super::host_shell::{account, has_block, rex_installed, unauthorize};
    let account =
        settings["host_shell"]["user"].as_str().and_then(|user| account(pass.system, user));
    let mut rex = None;
    if let Some(account) = &account {
        if has_block(pass.system, account) {
            if pass.real {
                unauthorize(pass.system, &account.name)?;
            }
            pass.did(
                "took",
                "take",
                &format!(
                    "the gateway's key out of {}: devbox's block, nothing else",
                    account.authorized_keys().display()
                ),
            );
        }
        if rex_installed(pass.system, account) {
            pass.kept.push(format!(
                "Rex's server for {} on this host, with their sessions",
                account.name
            ));
            rex = Some(account.name.clone());
        }
    }
    let key = paths.host_shell_key();
    pass.remove(&key, ": the gateway's key for this host's sshd")?;
    if pass.real {
        let _ = pass.system.remove_file(&key.with_extension("pub"));
    }
    if account.is_some() {
        pass.keep(&paths.host_authorized_keys(), "the keys that may reach the host's shell");
    }
    Ok(rex)
}

/// The gateway and the daily update: stopped, and their units gone.
fn units(pass: &mut Pass, paths: &Paths) -> Result<(), SetupError> {
    let files: Vec<PathBuf> = UNITS
        .iter()
        .map(|(name, _)| paths.units.join(name))
        .filter(|path| pass.system.exists(path))
        .collect();
    if files.is_empty() {
        return Ok(());
    }
    // Stopped while their units are there; then the units go, and systemd is told.
    pass.run(&["systemctl", "disable", "--now", "devbox-gateway.service", "devbox-update.timer"]);
    pass.did("stopped", "stop", "the gateway and the daily update");
    for file in &files {
        pass.remove(file, "")?;
    }
    pass.run(&["systemctl", "daemon-reload"]);
    Ok(())
}

/// The firewall rule, taken out of force by the manager that put it there.
fn firewall_rule_out(
    pass: &mut Pass,
    options: &DownOptions,
    config: Option<&Value>,
) -> Result<(), SetupError> {
    let system = pass.system;
    let named = config.and_then(|config| config["firewall"]["manager"].as_str());
    let network = config
        .and_then(|config| config["routing"]["network"].as_str())
        .and_then(|name| docker_network(system, name));
    let rule = firewall_rule(config.unwrap_or(&Value::Null), network.as_ref());
    let manager = match (&options.firewall_manager, named) {
        (Some(manager), _) => Arc::clone(manager),
        (None, Some(name)) => {
            // An embedder's manager, which is not here now.
            let Some(manager) = firewall::named(name) else {
                pass.done.push(format!(
                    "the firewall rule for {} was put in force by {name}: take it out of force there",
                    rule.what()
                ));
                return Ok(());
            };
            manager
        }
        // Without a config, whatever manages this host's firewall is asked for devbox's rules.
        (None, None) => firewall::detect(system),
    };
    let by = manager.describe().to_owned();
    // Nobody manages the firewall here: what `up` left to the owner is the owner's to take back.
    if by == "none" {
        if config.is_some() {
            pass.done.push(format!("left to you: stop allowing {}", rule.what()));
        }
        return Ok(());
    }
    if !pass.real {
        if config.is_some() {
            pass.done.push(format!("{by}: take the rule for {} out of force", rule.what()));
        }
        return Ok(());
    }
    let change = manager.remove(system, &rule)?;
    if change.changed {
        pass.done.push(format!("{by}: {}", change.summary));
    }
    Ok(())
}

/// devbox's VM: deleted when the owner asked for that; else kept, and marked as devbox's so
/// that a later `up` uses it again, whoever first made it.
fn the_vm(
    pass: &mut Pass,
    incus: &Incus,
    paths: &Paths,
    name: &str,
    instance: &Instance,
    delete: bool,
) -> Result<(), SetupError> {
    if delete {
        if pass.real {
            // It is deleted next: nothing in it is waited for.
            if instance.status == "Running" {
                incus.stop_now(name)?;
            }
            incus.delete(name)?;
        }
        pass.did("deleted", "delete", &format!("the VM {name}, with everything on it"));
        return Ok(());
    }
    if pass.real && !instance.config.contains_key(super::MARK) {
        let mut config = instance.config.clone();
        config.insert(super::MARK.to_owned(), "true".to_owned());
        incus.configure(name, &config, &instance.devices)?;
    }
    pass.kept
        .push(format!("the VM {name}, with everything on it: a later `devbox up` uses it again"));
    // The snapshot `up` took before changing the VM is the way back to what was in it.
    if let Some((snapshot, _)) = super::steps::pending_snapshot(pass.system, paths, name) {
        pass.kept.push(format!(
            "its snapshot {snapshot}, taken before `devbox up` changed it: `incus snapshot restore {name} {snapshot}` puts that back"
        ));
    }
    Ok(())
}
