//! Which Docker network Traefik reaches the gateway on, found by asking Docker.
//!
//! The gateway's HTTP listener is the host's address on one of Traefik's networks: there
//! Traefik's container reaches the host, and the internet does not. Only a `bridge` network
//! gives the host an address (its IPAM gateway); an overlay, such as Dokploy's
//! `dokploy-network` under Docker Swarm, or the `host` network, does not.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use super::{Network, run};
use crate::system::System;

/// The container Dokploy runs its Traefik as.
const DOKPLOY_TRAEFIK: &str = "dokploy-traefik";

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
    mounts: Vec<String>,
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
            mounts: value["Mounts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|mount| text(&mount["Source"]))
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
            "which Docker network is Traefik on? Docker could not be asked (`docker ps`): {pass}. The gateway listens on that network's address on this host, where Traefik reaches it and the internet does not."
        ));
    };
    // Dokploy's, else one running Traefik's image, else one that mounts the watched directory.
    let traefik = containers
        .iter()
        .find(|container| container.name == DOKPLOY_TRAEFIK)
        .or_else(|| containers.iter().find(|container| container.runs_traefik()))
        .or_else(|| {
            containers
                .iter()
                .find(|container| container.mounts.iter().any(|source| watched.starts_with(source)))
        });
    let Some(traefik) = traefik else {
        return Err(format!(
            "no Traefik container found (none named {DOKPLOY_TRAEFIK}, none running a traefik image, none mounting {}): {pass}.",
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
            "Traefik (the container {}) is on no bridge network{}, and this host has an address only on a bridge network. Attach it to one: `docker network create devbox-traefik && docker network connect devbox-traefik {}`, then run devbox up again; or {pass}.",
            traefik.name,
            if others.is_empty() { String::new() } else { format!(" ({})", others.join(", ")) },
            traefik.name,
        )),
        1 => Ok(found(candidates.remove(0), None)),
        _ => match busiest(system, watched, &containers, traefik, &candidates) {
            Ok((network, why)) => Ok(found(network, Some(why))),
            Err(tied) => {
                // Each network's own command, as typed: no name left for the owner to fill in.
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
