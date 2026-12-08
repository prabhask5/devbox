//! `devbox down`: what `up` makes on the host is removed. Nothing is put back as it was before
//! devbox: the gateway and its units, the route, the firewall rule, the gateway's user and
//! devbox's config go; the VM stays unless it is to be destroyed.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::host::{GATEWAY_USER, UNITS};
use super::steps::OURS;
use super::{Paths, SetupError, docker_network, firewall_rule, gateway_ids, notices};
use crate::firewall::{self, Manager};
use crate::incus::Incus;
use crate::system::{Command, System};

/// What `devbox down` was asked for.
#[derive(Clone, Debug, Default)]
pub struct DownOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
    /// Also delete the VM.
    pub destroy: bool,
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
    /// What was done (or would be), one line each.
    pub done: Vec<String>,
}

/// The instance `down` is about: the one the config names, else the one `up` remembers.
#[must_use]
pub fn instance_name(system: &dyn System, paths: &Paths) -> Option<String> {
    let config = super::existing_config(system, paths).unwrap_or(Value::Null);
    let record = super::vm::remembered(system, paths);
    config["instance"].as_str().or(record["instance"].as_str()).map(str::to_owned)
}

/// Removes what `up` made on the host: the gateway's service and the daily update, their units,
/// the route, the firewall rule, the gateway's key in the VM, the gateway's user and devbox's
/// config and secrets. The VM is kept, and stays devbox's for a later `up`, unless `destroy`.
/// The keys that may log in, the gateway's own keys and the installed releases stay.
///
/// # Errors
///
/// When a file cannot be removed or Incus refuses; what was removed until then stays removed
/// and `down` can be run again.
pub fn down(system: &dyn System, options: &DownOptions) -> Result<DownReport, SetupError> {
    let done = remove(system, options)?;
    Ok(DownReport {
        v: 1,
        notices: notices(system, options.firewall_manager.is_some()),
        dry_run: options.dry_run,
        done,
    })
}

/// What is done as `down` goes, and what is said of it.
struct Removal<'a> {
    system: &'a dyn System,
    /// Whether things are done, or only said.
    real: bool,
    done: Vec<String>,
}

impl Removal<'_> {
    /// What is said of a thing: that it was done, or that it would be.
    fn said(&self, did: &str, would: &str) -> String {
        if self.real { did.to_owned() } else { would.to_owned() }
    }

    fn run(&mut self, words: &[&str]) {
        let line = words.join(" ");
        if !self.real {
            self.done.push(format!("run {line}"));
            return;
        }
        let Some((program, args)) = words.split_first() else { return };
        self.done.push(match self.system.run(&Command::new(program, args.iter().copied())) {
            Ok(output) if output.success() => format!("ran {line}"),
            Ok(output) => format!("`{line}` failed: {}", output.error_text()),
            Err(err) => format!("`{line}` could not be run: {err}"),
        });
    }

    fn delete(&mut self, path: &Path) -> Result<(), SetupError> {
        if !self.system.exists(path) {
            return Ok(());
        }
        if self.real {
            self.system
                .remove_file(path)
                .map_err(|err| SetupError(format!("{}: {err}", path.display())))?;
        }
        self.done.push(format!("{} {}", self.said("removed", "remove"), path.display()));
        Ok(())
    }

    /// The firewall manager takes the rule out of force.
    fn firewall(&mut self, options: &DownOptions, config: &Value) -> Result<(), SetupError> {
        let network = config["routing"]["network"]
            .as_str()
            .and_then(|name| docker_network(self.system, name));
        let rule = firewall_rule(config, network.as_ref());
        let manager = options
            .firewall_manager
            .clone()
            .or_else(|| config["firewall"]["manager"].as_str().and_then(firewall::named));
        match manager {
            Some(manager) if manager.describe() == "none" => {
                self.done.push(format!("the firewall is yours: stop allowing {}", rule.what()));
            }
            Some(manager) if self.real => {
                let change = manager.remove(self.system, &rule)?;
                if change.changed {
                    self.done.push(format!("{}: {}", manager.describe(), change.summary));
                }
            }
            Some(manager) => self.done.push(format!(
                "{}: take the rule for {} out of force",
                manager.describe(),
                rule.what()
            )),
            None if config.is_null() => {}
            None => self.done.push(format!(
                "the firewall rule for {} is not devbox's to remove: take it out of force yourself",
                rule.what()
            )),
        }
        Ok(())
    }

    /// The VM: deleted when it is to be destroyed; else it no longer lets the gateway in, and
    /// stays devbox's.
    fn instance(
        &mut self,
        options: &DownOptions,
        config: &Value,
        record: &Value,
    ) -> Result<(), SetupError> {
        let incus = Incus::new(self.system, &options.paths.incus_socket);
        let Some(name) = config["instance"].as_str().or(record["instance"].as_str()) else {
            return Ok(());
        };
        let Some(found) = incus.instance(name)? else { return Ok(()) };
        if options.destroy {
            if self.real {
                // It is deleted next: nothing in it is waited for.
                if found.status == "Running" {
                    incus.stop_now(name)?;
                }
                incus.delete(name)?;
            }
            self.done.push(format!("{} the instance {name}", self.said("deleted", "delete")));
            return Ok(());
        }
        // The gateway's keys and the computers paired with it stay: a later `up` brings SSH
        // back as it was.
        if let Some(user) = super::vm_user(config, record)
            && record["ssh"]["upstream"].is_string()
        {
            self.done.push(if !self.real {
                format!("take the gateway's SSH key out of {name}")
            } else if super::vm::distrust(&incus, name, &user)? {
                format!("took the gateway's SSH key out of {name}")
            } else {
                format!("{name} is not running: the gateway's SSH key stays in it, where it lets nobody in without the gateway")
            });
        }
        // Without the config that names it, the mark is what keeps it devbox's.
        if self.real && !found.config.contains_key(OURS) {
            let mut marked = found.config.clone();
            marked.insert(OURS.to_owned(), "true".to_owned());
            incus.configure(name, &marked, &found.devices)?;
        }
        self.done.push(format!(
            "kept the instance {name}: a later `devbox up` uses it again (delete it with `devbox down --destroy`)"
        ));
        Ok(())
    }
}

fn remove(system: &dyn System, options: &DownOptions) -> Result<Vec<String>, SetupError> {
    let paths = &options.paths;
    let config = super::existing_config(system, paths);
    let units: Vec<_> = UNITS
        .iter()
        .map(|(name, _)| paths.units.join(name))
        .filter(|unit| system.exists(unit))
        .collect();
    if config.is_none() && units.is_empty() {
        return Ok(vec!["nothing to remove: devbox is not set up on this host".to_owned()]);
    }
    let config = config.unwrap_or(Value::Null);
    let record = super::vm::remembered(system, paths);
    let mut removal = Removal { system, real: !options.dry_run, done: Vec::new() };

    // The triggers first, while their units are there; then the files, then systemd is told.
    if !units.is_empty() {
        removal.run(&[
            "systemctl",
            "disable",
            "--now",
            "devbox-gateway.service",
            "devbox-update.timer",
        ]);
        for unit in &units {
            removal.delete(unit)?;
        }
        removal.run(&["systemctl", "daemon-reload"]);
    }
    if config["routing"]["provider"] == json!("traefik-file")
        && let Some(file) = config["routing"]["file"].as_str()
    {
        removal.delete(Path::new(file))?;
    }
    removal.firewall(options, &config)?;
    removal.instance(options, &config, &record)?;
    if gateway_ids(system).is_some() {
        removal.run(&["userdel", GATEWAY_USER]);
    }
    for path in [
        paths.secrets(),
        paths.config(),
        paths.gateway_config(),
        paths.ntfy(),
        paths.github_token(),
        paths.provisioned(),
    ] {
        removal.delete(&path)?;
    }
    Ok(removal.done)
}
