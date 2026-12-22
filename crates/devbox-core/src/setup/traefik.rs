//! Which Docker network Traefik reaches the gateway on, found by asking Docker.
//!
//! The gateway's HTTP listener is the host's address on one of Traefik's networks: there
//! Traefik's container reaches the host, and the internet does not. Only a `bridge` network
//! gives the host an address (its IPAM gateway); an overlay, as under Docker
//! Swarm, or the `host` network, does not.
//!
//! Which directory Traefik's file provider watches is found the same way: from the container
//! that runs Traefik's image, by its arguments or its static configuration.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Network, run};
use crate::system::System;

/// Traefik's network as detected, with what it was detected from.
pub(crate) struct Detected {
    pub network: Network,
    /// The Traefik container's name.
    pub container: String,
    /// Why this network over the others, when there were others.
    pub why: Option<String>,
}

/// A running container, as much of `docker inspect` as detection reads.
struct Container {
    name: String,
    image: String,
    /// What it was started with: its entrypoint's arguments.
    args: Vec<String>,
    /// Its mounts: the path on this host, and the path inside it.
    mounts: Vec<(String, String)>,
    /// Its networks, each with its address there.
    networks: Vec<(String, String)>,
    /// Whether its Docker labels give Traefik a route to it.
    labelled: bool,
}

impl Container {
    fn from(value: &Value) -> Self {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let labels = value["Config"]["Labels"].as_object();
        let labelled = labels.is_some_and(|labels| {
            labels.iter().any(|(key, value)| {
                (key == "traefik.enable" && value == "true")
                    || ["traefik.http.", "traefik.tcp.", "traefik.udp."]
                        .iter()
                        .any(|prefix| key.starts_with(prefix))
            }) && labels.get("traefik.enable").is_none_or(|enabled| enabled != "false")
        });
        Self {
            name: text(&value["Name"]).trim_start_matches('/').to_owned(),
            image: text(&value["Config"]["Image"]),
            args: value["Args"].as_array().into_iter().flatten().map(text).collect(),
            mounts: value["Mounts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|mount| (text(&mount["Source"]), text(&mount["Destination"])))
                .collect(),
            networks: value["NetworkSettings"]["Networks"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, endpoint)| (name.clone(), text(&endpoint["IPAddress"])))
                .collect(),
            labelled,
        }
    }

    /// Whether the image is Traefik's: `traefik`, `traefik:v3`, `docker.io/library/traefik@…`.
    fn runs_traefik(&self) -> bool {
        let image = self.image.split('@').next().unwrap_or_default();
        let last = image.rsplit('/').next().unwrap_or_default();
        last.split(':').next() == Some("traefik")
    }

    /// Where on this host a path inside the container is, when a mount holds it: the longest
    /// mount that does.
    fn on_host(&self, inside: &Path) -> Option<PathBuf> {
        self.mounts
            .iter()
            .filter(|(source, inside_at)| !source.is_empty() && inside.starts_with(inside_at))
            .max_by_key(|(_, inside_at)| inside_at.len())
            .and_then(|(source, inside_at)| {
                Some(Path::new(source).join(inside.strip_prefix(inside_at).ok()?))
            })
    }

    /// The directory its file provider watches, as a path inside the container: from
    /// `--providers.file.directory`, else from the static configuration it was given
    /// (`--configFile`, else a mounted `traefik.yml`, `traefik.yaml` or `traefik.toml`).
    fn watched_inside(&self, system: &dyn System) -> Option<PathBuf> {
        let argument = |name: &str| {
            let mut args = self.args.iter();
            while let Some(arg) = args.next() {
                let arg = arg.trim_start_matches('-');
                if let Some(value) = arg.strip_prefix(name).and_then(|v| v.strip_prefix('=')) {
                    return Some(value.to_owned());
                }
                if arg.eq_ignore_ascii_case(name) {
                    return args.next().cloned();
                }
            }
            None
        };
        if let Some(directory) = argument("providers.file.directory") {
            return Some(PathBuf::from(directory));
        }
        let named = argument("configFile").or_else(|| argument("configfile"));
        let files: Vec<PathBuf> = match named {
            Some(file) => self.on_host(Path::new(&file)).into_iter().collect(),
            None => self
                .mounts
                .iter()
                .filter(|(_, inside)| {
                    ["traefik.yml", "traefik.yaml", "traefik.toml"]
                        .iter()
                        .any(|name| Path::new(inside).file_name().is_some_and(|f| f == *name))
                })
                .map(|(source, _)| PathBuf::from(source))
                .collect(),
        };
        files.iter().find_map(|file| {
            let bytes = system.read(file).ok()?;
            file_provider_directory(&String::from_utf8_lossy(&bytes))
        })
    }
}

/// The file provider's `directory` in Traefik's static configuration, YAML or TOML: the one
/// setting of that name it has.
fn file_provider_directory(text: &str) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix("directory")?.trim_start();
        let value = rest.strip_prefix([':', '='])?.trim();
        let value = value.trim_matches(['"', '\'']);
        value.starts_with('/').then(|| PathBuf::from(value))
    })
}

/// The directory on this host that a running Traefik's file provider watches, and the container
/// it was found from. `None` when Docker cannot be asked, no container runs Traefik's image, or
/// its file provider has no directory that is on this host.
pub(crate) fn watched(system: &dyn System) -> Option<(PathBuf, String)> {
    containers(system)?.iter().filter(|container| container.runs_traefik()).find_map(|traefik| {
        let inside = traefik.watched_inside(system)?;
        Some((traefik.on_host(&inside)?, traefik.name.clone()))
    })
}

/// The hosts that the file provider's routes go to: every `scheme://host` in the files of the
/// directory Traefik watches.
fn file_backends(system: &dyn System, dir: &Path) -> BTreeSet<String> {
    let mut hosts = BTreeSet::new();
    for name in system.read_dir(dir).unwrap_or_default() {
        let Ok(bytes) = system.read(&dir.join(&name)) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        for (at, _) in text.match_indices("://") {
            let host: String = text[at + 3..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                .collect();
            if !host.is_empty() {
                hosts.insert(host);
            }
        }
    }
    hosts
}

/// The running containers, by `docker ps` and `docker inspect`. `None` when Docker cannot be
/// asked.
fn containers(system: &dyn System) -> Option<Vec<Container>> {
    let ids = run(system, "docker", &["ps", "-q", "--no-trunc"])?;
    let ids: Vec<&str> = ids.split_whitespace().collect();
    if ids.is_empty() {
        return Some(Vec::new());
    }
    let mut args = vec!["inspect"];
    args.extend(&ids);
    let all: Value = serde_json::from_str(&run(system, "docker", &args)?).ok()?;
    Some(all.as_array()?.iter().map(Container::from).collect())
}

/// Finds Traefik's network, or says why it cannot, with what to do.
pub(crate) fn detect(system: &dyn System, watched: &Path) -> Result<Detected, String> {
    let pass =
        "pass --traefik-network with the name of the bridge network your Traefik container is on";
    let Some(containers) = containers(system) else {
        return Err(format!(
            "which Docker network is Traefik on? Docker could not be asked (`docker ps`): {pass}. The gateway listens on that network's address on this server, where Traefik reaches it and the internet does not."
        ));
    };
    // One running Traefik's image (the one that mounts the watched directory, when several
    // do), else any that mounts the watched directory.
    let mounts = |container: &&Container| {
        container.mounts.iter().any(|(source, _)| !source.is_empty() && watched.starts_with(source))
    };
    let traefik = containers
        .iter()
        .filter(|container| container.runs_traefik())
        .find(mounts)
        .or_else(|| containers.iter().find(|container| container.runs_traefik()))
        .or_else(|| containers.iter().find(mounts));
    let Some(traefik) = traefik else {
        return Err(format!(
            "no Traefik container found (none running a traefik image, none mounting {}): {pass}.",
            watched.display()
        ));
    };

    let (mut candidates, others) = bridges(system, traefik);
    let found = |network: Network, why: Option<String>| Detected {
        network,
        container: traefik.name.clone(),
        why,
    };
    match candidates.len() {
        0 => Err(format!(
            "Traefik (the container {}) is on no bridge network{}, and this server has an address only on a bridge network. Attach it to one: `docker network create devbox-traefik && docker network connect devbox-traefik {}`, then run devbox up again; or {pass}.",
            traefik.name,
            if others.is_empty() { String::new() } else { format!(" ({})", others.join(", ")) },
            traefik.name,
        )),
        1 => Ok(found(candidates.remove(0), None)),
        _ => match busiest(system, watched, &containers, traefik, &candidates) {
            Ok((network, why)) => Ok(found(network, Some(why))),
            Err(tied) => {
                // Each network's own command, as typed: no name left for the user to fill in.
                let commands: Vec<String> = tied
                    .split(", ")
                    .filter_map(|network| network.split(" (").next())
                    .map(|network| format!("`devbox up --traefik-network {network}`"))
                    .collect();
                Err(format!(
                    "Traefik (the container {}) is on more than one bridge network, each shared with as many of the containers it routes to: {tied}. Pick the one the gateway should listen on: {}.",
                    traefik.name,
                    commands.join(" or ")
                ))
            }
        },
    }
}

/// Traefik's networks where the host has an address (bridges with an IPv4 IPAM gateway), and the
/// others, as `name: driver`.
fn bridges(system: &dyn System, traefik: &Container) -> (Vec<Network>, Vec<String>) {
    let mut args = vec!["network", "inspect"];
    args.extend(traefik.networks.iter().map(|(name, _)| name.as_str()));
    let networks: Value = if traefik.networks.is_empty() {
        Value::Array(Vec::new())
    } else {
        run(system, "docker", &args)
            .and_then(|out| serde_json::from_str(&out).ok())
            .unwrap_or(Value::Null)
    };
    let mut others = Vec::new();
    let mut candidates: Vec<Network> = Vec::new();
    for network in networks.as_array().into_iter().flatten() {
        let name = network["Name"].as_str().unwrap_or_default().to_owned();
        let driver = network["Driver"].as_str().unwrap_or_default();
        let ipv4 = network["IPAM"]["Config"].as_array().into_iter().flatten().find_map(|config| {
            let subnet = config["Subnet"].as_str()?;
            let gateway = config["Gateway"].as_str()?;
            let parse = |text: &str| text.split('/').next()?.parse::<std::net::Ipv4Addr>().ok();
            parse(subnet)?;
            parse(gateway)?;
            Some((subnet.to_owned(), gateway.to_owned()))
        });
        match ipv4 {
            Some((subnet, gateway)) if driver == "bridge" => {
                candidates.push(Network { name, subnet, gateway });
            }
            _ => others.push(format!("{name}: {driver}")),
        }
    }
    (candidates, others)
}

/// Of several bridges, the one shared with the most containers Traefik routes to, with why; or
/// the tied ones, listed.
fn busiest(
    system: &dyn System,
    watched: &Path,
    containers: &[Container],
    traefik: &Container,
    candidates: &[Network],
) -> Result<(Network, String), String> {
    let backends = file_backends(system, watched);
    let routed: Vec<&Container> = containers
        .iter()
        .filter(|container| container.name != traefik.name)
        .filter(|container| {
            container.labelled
                || backends.contains(&container.name)
                || container.networks.iter().any(|(_, address)| backends.contains(address.as_str()))
        })
        .collect();
    let count = |network: &Network| {
        routed
            .iter()
            .filter(|container| container.networks.iter().any(|(name, _)| *name == network.name))
            .count()
    };
    let most = candidates.iter().map(count).max().unwrap_or(0);
    let best: Vec<&Network> = candidates.iter().filter(|network| count(network) == most).collect();
    if let [only] = best.as_slice() {
        let rest: Vec<String> = candidates
            .iter()
            .filter(|network| network.name != only.name)
            .map(|network| format!("{} on {}", count(network), network.name))
            .collect();
        Ok(((*only).clone(), format!("{most} routed container(s) there, {}", rest.join(", "))))
    } else {
        Err(best
            .iter()
            .map(|network| format!("{} ({})", network.name, network.gateway))
            .collect::<Vec<_>>()
            .join(", "))
    }
}
