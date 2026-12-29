//! The plan of `devbox up`: its steps, each looking at what is there and saying what it will
//! change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use super::host::{GATEWAY_USER, UNITS};
use super::resize::{Resize, When};
use super::traefik;
use super::vm::{self, CLOUD_INIT, Provision, Release, remembered};
use super::{
    Action, Context, Desired, Network, Plan, Routing, SetupError, Step, docker_network, earlier,
    existing_config, fail, files, firewall_rule, gateway_ids, passcode, read, run,
};
use crate::config;
use crate::firewall::{self, Manager};
use crate::incus::{Devices, Instance};

const DEFAULT_REPO: &str = "prabhask5/devbox";
/// What the plan says when there is no GitHub token.
const NO_TOKEN: &str = "no GitHub token on this server: your repositories are not cloned or kept current. Run devbox up on a terminal to be asked for one, or sign in with `gh auth login`";

type Device = BTreeMap<String, String>;

/// What the preflight found out, for the steps after it.
struct Host {
    firewall: Arc<dyn Manager>,
    routing: Routing,
    routing_file: PathBuf,
    /// devbox's instance, when it is there.
    instance: Option<Instance>,
    /// An instance with that name which devbox did not make, to be set aside first.
    aside: Option<(Stranger, Instance)>,
    /// The devices a new instance gets from the default profile.
    profile: Devices,
    existing: Option<Value>,
    remembered: Value,
    /// Traefik's Docker network, where the gateway's HTTP listener is.
    network: Option<Network>,
    /// The gateway's user's ids, when it exists.
    gateway: Option<(u32, u32)>,
    /// The tag of the release installed on the host, when there is one, or of the one `up`
    /// installs.
    release: Option<String>,
    /// The release `up` installs first, because none is.
    install: Option<String>,
    /// Another size for the instance that is there, when the options ask for one.
    resize: Option<Resize>,
}

fn words(line: &[&str]) -> Vec<String> {
    line.iter().map(|word| (*word).to_owned()).collect()
}

/// The release `current` links to, by its tag.
fn installed_release(c: &Context) -> Option<String> {
    let target = c.system.read_link(&c.paths.current()).ok()?;
    target.file_name().map(|name| name.to_string_lossy().into_owned())
}

/// The listeners on the ports the gateway takes that are not the gateway's, one line each.
fn taken(c: &Context, ports: &[u16]) -> Vec<String> {
    let Some(listening) = run(c.system, "ss", &["-Hltnp"]) else { return Vec::new() };
    let mut found = Vec::new();
    for line in listening.lines().filter(|line| !line.contains("\"devbox-gateway\"")) {
        let Some(local) = line.split_whitespace().nth(3) else { continue };
        for port in ports {
            if local.ends_with(&format!(":{port}")) {
                let by = line.split("((\"").nth(1).and_then(|rest| rest.split('"').next());
                found.push(format!(
                    "port {port} is taken ({local}{})",
                    by.map_or_else(String::new, |by| format!(", by {by}"))
                ));
            }
        }
    }
    found
}

fn version_at_least(version: &str, major: u32, minor: u32) -> bool {
    let mut parts = version.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (major, minor)
}

/// What manages the firewall: the embedder's manager, the one named, or the one found.
fn firewall_manager(c: &Context, existing: Option<&Value>) -> Result<Arc<dyn Manager>, String> {
    if let Some(manager) = &c.options.firewall_manager {
        return Ok(Arc::clone(manager));
    }
    // The manager of the last run is kept, unless it was an embedder's that is not here now.
    let kept = existing
        .and_then(|config| config["firewall"]["manager"].as_str())
        .and_then(firewall::named);
    match &c.options.firewall {
        None => Ok(kept.unwrap_or_else(|| firewall::detect(c.system))),
        Some(name) => firewall::named(name).ok_or_else(|| {
            format!("--firewall {name}: the managers are ufw, nftables, moi and none.")
        }),
    }
}

/// Where the routes go: the file to write, or why there is none.
fn routing_file(c: &Context, existing: Option<&Value>) -> Result<PathBuf, String> {
    let was = existing.and_then(|config| config["routing"]["file"].as_str().map(PathBuf::from));
    // Asked for, else the one before, else beside the files a running Traefik watches.
    let found = || traefik::watched(c.system).map(|(dir, _)| dir.join("devbox.yml"));
    match c.options.traefik_file.clone().or(was).or_else(found) {
        Some(file) if file.parent().is_some_and(|dir| c.system.exists(dir)) => Ok(file),
        Some(file) => Err(format!(
            "the directory of {} does not exist: --traefik-file must be a file in the directory Traefik watches for dynamic configuration.",
            file.display()
        )),
        None => Err(
            "no Traefik found: no running container of Traefik's image has a file provider with a directory on this server. Pass --traefik-file with a file in the directory your Traefik watches, or --routing none to route the hosts yourself."
                .to_owned(),
        ),
    }
}

/// Traefik's Docker network, with where it came from: asked for, the one before, or detected
/// from Traefik's container.
fn traefik_network(
    c: &Context,
    existing: Option<&Value>,
    routing_file: Option<&Path>,
    problems: &mut Vec<String>,
) -> Option<(Network, String)> {
    // The gateway listens where Traefik reaches it and the internet does not: the host's
    // address on Traefik's Docker network.
    let named =
        c.options.traefik_network.clone().map(|name| (name, "--traefik-network")).or_else(|| {
            existing
                .and_then(|config| config["routing"]["network"].as_str())
                .map(|name| (name.to_owned(), "the last run"))
        });
    if let Some((name, from)) = named {
        let found = docker_network(c.system, &name);
        if found.is_none() {
            problems.push(format!(
                "Traefik's Docker network {name} was not found (`docker network inspect {name}`): pass --traefik-network with the name of the bridge network your Traefik container is on."
            ));
        }
        return found.map(|network| {
            let why = format!("{}; from {from}", network.gateway);
            (network, why)
        });
    }
    let dir = routing_file?.parent()?;
    match traefik::detect(c.system, dir) {
        Ok(detected) => {
            let mut why = format!(
                "bridge, {}; detected from {}",
                detected.network.gateway, detected.container
            );
            if let Some(more) = detected.why {
                why = format!("{why}: {more}");
            }
            Some((detected.network, why))
        }
        Err(problem) => {
            problems.push(problem);
            None
        }
    }
}

/// What stands in the way of the gateway: it is not installed, or its ports are taken.
fn gateway_problems(c: &Context, existing: Option<&Value>) -> Vec<String> {
    let mut problems = Vec::new();
    let gateway_binary = c.paths.current().join("devbox-gateway");
    if c.options.no_install && !c.system.exists(&gateway_binary) {
        problems.push(format!(
            "the gateway is not installed ({} is missing), and --no-install says not to install it: install devbox with its install.sh, which puts a release in {}, or run devbox up without --no-install.",
            gateway_binary.display(),
            c.paths.lib.display()
        ));
    }
    let port_of = |given: Option<u16>, key: &str, usual: u16| {
        given.or_else(|| {
            let listen = existing.and_then(|config| config["gateway"][key].as_str());
            listen.map_or(Some(usual), |listen| {
                listen.rsplit_once(':').and_then(|(_, port)| port.parse().ok())
            })
        })
    };
    for (port, flag) in [
        (port_of(c.options.ssh_port, "ssh_listen", 2222), "--ssh-port"),
        (port_of(c.options.http_port, "listen", 8080), "--http-port"),
    ] {
        let Some(port) = port else { continue };
        problems.extend(taken(c, &[port]).into_iter().map(|taken| {
            format!("{taken}: the gateway listens there. Stop what listens, or give the gateway another port: `devbox up {flag} {}` (any free port works).", port + 1)
        }));
    }
    problems
}

/// The release to install when the gateway is not: `--release`, else the newest final one.
fn release_to_install(c: &Context, problems: &mut Vec<String>) -> Option<String> {
    if c.options.no_install || c.system.exists(&c.paths.current().join("devbox-gateway")) {
        return None;
    }
    match &c.options.release {
        Some(tag) => Some(tag.clone()),
        None => match vm::latest_release(c.system, super::update::REPOSITORY) {
            Ok(tag) => Some(tag),
            Err(error) => {
                problems.push(format!(
                    "devbox is not installed on this server, and {error} Or install it with its install.sh."
                ));
                None
            }
        },
    }
}

/// Step 1: is this host ready? Every problem is said at once, each with what to do about it.
fn preflight(c: &Context) -> Result<(Step, Host), SetupError> {
    let mut problems: Vec<String> = Vec::new();
    if run(c.system, "id", &["-u"]).as_deref() != Some("0") {
        problems.push("not running as root: devbox up changes Incus, routing and the firewall. Run it with sudo.".to_owned());
    }
    let incus_version = match c.incus.version() {
        Ok(version) if version_at_least(&version, 6, 0) => version,
        Ok(version) => {
            problems.push(format!("Incus {version} is too old: devbox needs Incus 6.0 or newer."));
            version
        }
        Err(error) => {
            problems.push(format!(
                "{error}. Install Incus and run `incus admin init`, then run devbox up again."
            ));
            String::new()
        }
    };
    let existing = existing_config(c.system, c.paths);
    let was_none =
        existing.as_ref().is_some_and(|config| config["routing"]["provider"] == json!("none"));
    let usual = if was_none { Routing::None } else { Routing::TraefikFile };
    let routing = c.options.routing.unwrap_or(usual);
    let mut file = PathBuf::new();
    if routing == Routing::TraefikFile {
        match routing_file(c, existing.as_ref()) {
            Ok(found) => file = found,
            Err(problem) => problems.push(problem),
        }
    }
    let manager = match firewall_manager(c, existing.as_ref()) {
        Ok(manager) => Some(manager),
        Err(problem) => {
            problems.push(problem);
            None
        }
    };
    let watched =
        (routing == Routing::TraefikFile && !file.as_os_str().is_empty()).then_some(file.as_path());
    let network = traefik_network(c, existing.as_ref(), watched, &mut problems);
    problems.extend(gateway_problems(c, existing.as_ref()));
    let install = release_to_install(c, &mut problems);
    let (true, Some(manager)) = (problems.is_empty(), manager) else {
        let list: Vec<String> = problems.iter().map(|problem| format!("  ✗ {problem}")).collect();
        return fail(format!("devbox up cannot start:\n{}", list.join("\n")));
    };

    let name = c
        .options
        .instance
        .clone()
        .or_else(|| {
            existing.as_ref().and_then(|config| config["instance"].as_str().map(str::to_owned))
        })
        .unwrap_or_else(|| "devbox".to_owned());
    // An instance devbox did not make is never used: it is set aside when the user agreed.
    let found = c.incus.instance(&name)?;
    let (instance, aside) = match stranger(c, existing.as_ref(), &name, found.as_ref())? {
        Some(stranger) if !c.options.set_aside => return fail(stranger.refusal()),
        Some(stranger) => (None, found.map(|found| (stranger, found))),
        None => (found, None),
    };
    let resize = another_size(c, existing.as_ref(), instance.as_ref())?;
    let host = Host {
        firewall: manager,
        routing,
        routing_file: file,
        instance,
        aside,
        profile: c.incus.profile_devices("default")?.unwrap_or_default(),
        existing,
        remembered: remembered(c.system, c.paths),
        network: network.as_ref().map(|(network, _)| network.clone()),
        gateway: gateway_ids(c.system),
        release: installed_release(c).or_else(|| install.clone()),
        install,
        resize,
    };
    let mut step = Step::new(1, "Preflight");
    let routes = match (routing, embedder(c)) {
        (Routing::TraefikFile, _) => format!("routes in {}", host.routing_file.display()),
        (Routing::None, Some(by)) => format!("routing by {by}"),
        (Routing::None, None) => "routing left to you".to_owned(),
    };
    step.say(format!(
        "ok: root, Incus {incus_version}, {routes}, firewall: {}",
        host.firewall.describe()
    ));
    if let Some((network, why)) = &network {
        step.say(format!("Traefik network: {} ({why})", network.name));
    }
    Ok((step, host))
}

/// Another size for the instance that is there, when the options ask for one it can be given.
fn another_size(
    c: &Context,
    existing: Option<&Value>,
    instance: Option<&Instance>,
) -> Result<Option<Resize>, SetupError> {
    let Some(found) = instance.filter(|found| found.kind == "virtual-machine") else {
        return Ok(None);
    };
    let resize = super::resize::wanted(c.system, &c.incus, c.options, found)?;
    if resize.as_ref().is_some_and(|resize| resize.when == When::NextSleep)
        && existing.is_some_and(|config| config["sleep"]["mode"] == json!("off"))
    {
        return fail(
            "the devbox never sleeps (sleep.mode is off), so it would never get its new size: add --now, which shuts it down for that and starts it again.",
        );
    }
    Ok(resize)
}

/// An instance with the name devbox wants, which devbox did not make.
#[derive(Clone, Debug)]
pub(crate) struct Stranger {
    /// Its name.
    pub name: String,
    /// The name it gets when it is set aside.
    pub aside: String,
}

impl Stranger {
    /// What `up` says when it stops at it.
    pub(crate) fn refusal(&self) -> String {
        let Self { name, aside } = self;
        format!(
            "an instance named {name} is on this server, and devbox did not make it. On a terminal, `devbox up` asks whether to set it aside (stopped and renamed {aside}, never deleted); or run `devbox up --instance devbox-vm` to create devbox's own beside it, under that name. Nothing was changed."
        )
    }
}

/// Whether `found`, the instance called `name`, is one devbox did not make: neither named in
/// `devbox.toml` nor marked as devbox's.
fn stranger(
    c: &Context,
    existing: Option<&Value>,
    name: &str,
    found: Option<&Instance>,
) -> Result<Option<Stranger>, SetupError> {
    let Some(found) = found else { return Ok(None) };
    let ours = existing.is_some_and(|config| config["instance"] == json!(name))
        || found.config.contains_key(super::MARK);
    if ours {
        return Ok(None);
    }
    let aside = format!("{name}-old");
    if c.incus.instance(&aside)?.is_some() {
        return fail(format!(
            "an instance named {name} is on this server, and devbox did not make it; it cannot be set aside as {aside}, because an instance of that name is there too. Rename one of them with `incus rename {aside} {aside}-1` (on the server, while it is stopped), or run `devbox up --instance devbox-vm` to create devbox's own beside them. Nothing was changed."
        ));
    }
    Ok(Some(Stranger { name: name.to_owned(), aside }))
}

/// What `up` finds on a host before it plans, for the questions it asks first.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    /// Whether this host has no valid `devbox.toml` yet.
    pub first: bool,
    /// The domain that is set.
    pub domain: Option<String>,
    /// The user in the VM: the one set, else the one who ran sudo.
    pub user: Option<String>,
    /// The dotfiles repository that is set.
    pub dotfiles: Option<String>,
    /// When `up` will create a VM: the vCPUs, memory and disk it would get.
    pub new_vm: Option<(u64, String, String)>,
    /// Another size the options ask for, which the VM can only be given shut down: in words, what
    /// becomes what.
    pub resize: Option<(String, String)>,
    /// An instance in the way of devbox's.
    pub stranger: Option<Stranger>,
}

/// Looks at what is set and what is there, without the preflight's checks.
pub(crate) fn found(c: &Context) -> Result<Found, SetupError> {
    let existing = existing_config(c.system, c.paths);
    let record = remembered(c.system, c.paths);
    let settings = existing.as_ref().unwrap_or(&Value::Null);
    let name = c
        .options
        .instance
        .clone()
        .or_else(|| settings["instance"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "devbox".to_owned());
    let instance = c.incus.instance(&name)?;
    let stranger = stranger(c, existing.as_ref(), &name, instance.as_ref())?;
    let usual = config::host(
        "devbox.toml",
        "version = 1\ndomain = \"example.com\"\n[vm]\naddress = \"10.0.0.10\"\n",
    )
    .ok()
    .and_then(|parsed| serde_json::to_value(parsed.value).ok())
    .unwrap_or(Value::Null);
    let built = |key: &str| {
        let set = &settings["provision"][key];
        if set.is_null() { usual["provision"][key].clone() } else { set.clone() }
    };
    let resize = match &instance {
        Some(found) if stranger.is_none() => {
            super::resize::wanted(c.system, &c.incus, c.options, found)?
        }
        _ => None,
    };
    let size = |key: &str| built(key).as_str().unwrap_or_default().to_owned();
    let invoking = c.system.env("SUDO_USER").filter(|user| !user.is_empty() && user != "root");
    Ok(Found {
        first: existing.is_none(),
        domain: settings["domain"].as_str().map(str::to_owned),
        user: super::vm_user(settings, &record).or(invoking),
        dotfiles: settings["provision"]["dotfiles"]
            .as_str()
            .or(record["dotfiles"].as_str())
            .map(str::to_owned),
        new_vm: (instance.is_none() || stranger.is_some())
            .then(|| (built("cpu").as_u64().unwrap_or(1), size("memory"), size("disk"))),
        resize: resize
            .filter(|resize| resize.when == When::NextSleep)
            .map(|resize| (resize.from.words(), resize.to.words())),
        stranger,
    })
}

pub(super) fn device_of(
    devices: &Devices,
    wanted: fn(&Device) -> bool,
) -> Option<(&String, &Device)> {
    devices.iter().find(|(_, device)| wanted(device))
}

fn is_nic(device: &Device) -> bool {
    device.get("type").is_some_and(|kind| kind == "nic")
}

pub(super) fn is_root(device: &Device) -> bool {
    device.get("type").is_some_and(|kind| kind == "disk")
        && device.get("path").is_some_and(|path| path == "/")
}

/// The address the gateway reaches the VM at: the one reserved for it, the one it has, the one
/// the config names, or the tenth of its bridge's network.
fn address(c: &Context, host: &Host, instance: &str) -> Result<String, SetupError> {
    let devices = host.instance.as_ref().map_or(&host.profile, |found| &found.expanded_devices);
    let nic = device_of(devices, is_nic).map(|(_, device)| device);
    if let Some(reserved) = nic.and_then(|device| device.get("ipv4.address")) {
        return Ok(reserved.clone());
    }
    if host.instance.as_ref().is_some_and(|found| found.status == "Running")
        && let Some(current) = c.incus.addresses(instance)?.into_iter().next()
    {
        return Ok(current);
    }
    if let Some(configured) =
        host.existing.as_ref().and_then(|config| config["vm"]["address"].as_str())
    {
        return Ok(configured.to_owned());
    }
    let bridge = nic.and_then(|device| device.get("network").or_else(|| device.get("parent")));
    let on_bridge = match bridge {
        Some(bridge) => c.incus.network(bridge)?.and_then(|config| {
            config.get("ipv4.address").and_then(|address| files::vm_address(address))
        }),
        None => None,
    };
    on_bridge.map_or_else(
        || {
            fail(format!(
                "the address of the devbox cannot be worked out: the instance {instance} has no network device on a bridge Incus manages. Give it one (`incus config device add {instance} eth0 nic network=incusbr0`) and run devbox up again."
            ))
        },
        Ok,
    )
}

/// The `[provision]` section: how the VM is built, so that it can be built again without
/// anybody being asked. What the options do not say stays as it is.
fn built(c: &Context, host: &Host, user: &str, provision: &mut Value) -> Result<(), SetupError> {
    provision["user"] = json!(user);
    if let Some(cpu) = c.options.cpu {
        provision["cpu"] = json!(cpu);
    }
    for (key, given) in
        [("memory", &c.options.memory), ("disk", &c.options.disk), ("image", &c.options.image)]
    {
        if let Some(given) = given {
            provision[key] = json!(given);
        }
    }
    if c.options.disk.as_deref() == Some("auto") {
        provision["disk"] = json!(match &host.resize {
            Some(resize) => resize.to.disk.clone(),
            // The size it has is what fits.
            None if host.instance.is_some() => host
                .instance
                .as_ref()
                .map(|found| super::resize::Size::of(found).disk)
                .unwrap_or_default(),
            None => {
                let pool =
                    device_of(&host.profile, is_root).map_or("default", |(_, root)| pool_of(root));
                let memory = provision["memory"].as_str().unwrap_or("5GiB");
                super::resize::auto_disk(c.system, &c.incus, pool, memory)?
            }
        });
    }
    if let Some(unknown) = c
        .options
        .no_agents
        .iter()
        .find(|agent| *agent != "none" && !crate::agents::programs().contains(&agent.as_str()))
    {
        return fail(format!(
            "--no-agents {unknown}: the agents are claude, codex and opencode, and `none` leaves none out."
        ));
    }
    if !c.options.no_agents.is_empty() {
        let kept: Vec<&str> = crate::agents::programs()
            .into_iter()
            .filter(|agent| !c.options.no_agents.iter().any(|skipped| skipped == agent))
            .collect();
        provision["agents"] = json!(kept);
    }
    match c.options.cleanup {
        Some(false) => provision["cleanup"] = json!(false),
        Some(true) => {
            if let Some(map) = provision.as_object_mut() {
                map.remove("cleanup");
            }
        }
        None => {}
    }
    let remembered_dotfiles = host.remembered["dotfiles"].as_str().map(str::to_owned);
    if let Some(dotfiles) = c.options.dotfiles.clone().or(remembered_dotfiles) {
        provision["dotfiles"] = json!(dotfiles);
    }
    Ok(())
}

/// How the host reaches the gateway, and what reports on it: routing, the firewall manager,
/// where the gateway listens (on Traefik's network) and the updates monitor.
fn gateway_settings(c: &Context, host: &Host, settings: &mut Value) {
    if host.routing == Routing::TraefikFile {
        settings["routing"]["provider"] = json!("traefik-file");
        settings["routing"]["file"] = json!(host.routing_file);
    } else {
        settings["routing"]["provider"] = json!("none");
    }
    settings["firewall"]["manager"] = json!(host.firewall.describe());
    if let Some(network) = &host.network {
        let port = settings["gateway"]["listen"]
            .as_str()
            .and_then(|listen| {
                listen.rsplit_once(':').and_then(|(_, port)| port.parse::<u16>().ok())
            })
            .unwrap_or(8080);
        let listen = format!("{}:{port}", network.gateway);
        settings["routing"]["service_url"] = json!(format!("http://{listen}"));
        settings["gateway"]["listen"] = json!(listen);
        settings["routing"]["network"] = json!(network.name);
    }
    if let Some(url) = &c.options.kuma_updates_url {
        settings["monitor"]["updates_url"] = json!(url);
    }
}

/// The `[metrics]` section: the hub's key as the options say, else as it is.
fn metrics_setting(c: &Context, settings: &mut Value) -> Result<(), SetupError> {
    use crate::metrics::{Setting, public_key};
    match &c.options.metrics {
        Setting::On(given) => match public_key(given) {
            Ok(key) => settings["metrics"] = json!({"key": key}),
            Err(why) => return fail(format!("--metrics-key: {why}.")),
        },
        Setting::Off => {
            if let Some(settings) = settings.as_object_mut() {
                settings.remove("metrics");
            }
        }
        Setting::Keep => {}
    }
    Ok(())
}

/// `sleep.idle` from `--idle`.
fn sleep_settings(c: &Context, settings: &mut Value) {
    if let Some(idle) = &c.options.idle {
        settings["sleep"]["idle"] = json!(idle);
    }
}

/// What the host is to be like: the options, where given; else what is there; else the default.
fn desired(c: &Context, host: &Host) -> Result<Desired, SetupError> {
    let was = |keys: &[&str]| -> Option<String> {
        let mut value = host.existing.as_ref()?;
        for key in keys {
            value = &value[*key];
        }
        value.as_str().map(str::to_owned)
    };
    let Some(domain) = c.options.domain.clone().or_else(|| was(&["domain"])) else {
        return fail(
            "which domain? Pass --domain example.com: DevRex will be at dev.example.com, the editor at code.example.com and SSH at devbox.example.com.",
        );
    };
    let same_domain = was(&["domain"]).as_deref() == Some(domain.as_str());
    let host_name = |given: &Option<String>, key: &str| {
        given
            .clone()
            .or_else(|| was(&["hosts", key]).filter(|_| same_domain))
            .unwrap_or_else(|| format!("{key}.{domain}"))
    };
    let instance = c
        .options
        .instance
        .clone()
        .or_else(|| was(&["instance"]))
        .unwrap_or_else(|| "devbox".to_owned());
    let address = address(c, host, &instance)?;
    let invoking = c.system.env("SUDO_USER").filter(|user| !user.is_empty() && user != "root");
    let remembered =
        super::vm_user(host.existing.as_ref().unwrap_or(&Value::Null), &host.remembered);
    let Some(user) = c.options.user.clone().or(remembered).or(invoking) else {
        return fail(
            "which user in the devbox? Run `devbox up` on a terminal and it asks, or pass --user followed by a name in lower case, such as --user dev: the user your repositories and agent sessions belong to.",
        );
    };

    // The config that is there, with what the options say; a new one from the defaults.
    let mut settings = if let Some(existing) = &host.existing {
        existing.clone()
    } else {
        let minimal =
            format!("version = 1\ndomain = \"{domain}\"\n[vm]\naddress = \"{address}\"\n");
        match config::host("devbox.toml", &minimal) {
            Ok(parsed) => serde_json::to_value(parsed.value).unwrap_or(Value::Null),
            Err(error) => {
                return fail(format!(
                    "{domain} and {address} do not make a valid configuration:\n{error}"
                ));
            }
        }
    };
    settings["domain"] = json!(domain);
    settings["instance"] = json!(instance);
    let ssh_host = c
        .options
        .ssh_host
        .clone()
        .or_else(|| was(&["hosts", "ssh"]).filter(|_| same_domain))
        .unwrap_or_else(|| format!("devbox.{domain}"));
    settings["hosts"] = json!({
        "code": host_name(&c.options.code_host, "code"),
        "ssh": ssh_host,
    });
    // Recorded when the VM was last asked for it; the gateway connects to no other.
    if let Some(key) = host.remembered["ssh"]["host_key"].as_str() {
        settings["vm"]["ssh_host_key"] = json!(key);
    }
    settings["vm"]["address"] = json!(address);
    sleep_settings(c, &mut settings);
    if let Some(port) = c.options.ssh_port {
        settings["gateway"]["ssh_listen"] = json!(format!(":{port}"));
    }
    if let Some(port) = c.options.http_port {
        settings["gateway"]["listen"] = json!(format!(":{port}"));
    }
    gateway_settings(c, host, &mut settings);
    built(c, host, &user, &mut settings["provision"])?;
    metrics_setting(c, &mut settings)?;
    let resolved = match config::host("devbox.toml", &files::host_config(&settings)) {
        Ok(parsed) => serde_json::to_value(parsed.value).unwrap_or(Value::Null),
        Err(error) => {
            return fail(format!("these options do not make a valid configuration:\n{error}"));
        }
    };
    let port = |name: &str| {
        resolved["vm"][name].as_u64().and_then(|port| u16::try_from(port).ok()).unwrap_or(0)
    };
    let code_host = resolved["hosts"]["code"].as_str().unwrap_or_default().to_owned();
    Ok(Desired {
        instance,
        devrex: devrex(c, &domain, same_domain, &code_host)?,
        code_host,
        ssh_host: resolved["hosts"]["ssh"].as_str().unwrap_or_default().to_owned(),
        address,
        ports: [port("code_port"), port("ssh_port")],
        user,
        rule: firewall_rule(&resolved, host.network.as_ref()),
        config: resolved,
        firewall: Arc::clone(&host.firewall),
    })
}

/// Where DevRex is: as asked, else as it was, else at `dev.` of the domain. A passkey belongs to the
/// domain, so that one opens DevRex and the editor both.
fn devrex(
    c: &Context,
    domain: &str,
    same_domain: bool,
    code_host: &str,
) -> Result<passcode::DevRex, SetupError> {
    let was = passcode::devrex(c.system, c.paths);
    let host = c
        .options
        .dev_host
        .clone()
        .or_else(|| was.as_ref().filter(|_| same_domain).map(|was| was.host.clone()))
        .unwrap_or_else(|| format!("dev.{domain}"));
    if !config::is_hostname(&host) {
        return fail(format!(
            "--dev-host {host} is not a host name: it takes a lowercase name like dev.example.com."
        ));
    }
    let under = |host: &str| host.ends_with(&format!(".{domain}"));
    Ok(passcode::DevRex {
        v: 1,
        party: if under(&host) { domain.to_owned() } else { host.clone() },
        host,
        code: code_host.to_owned(),
        home: c.options.home.clone().or(was.map(|was| was.home)).unwrap_or_default(),
    })
}

/// A server that ran devbox 1 has its editor and its computers on their addresses already: nothing
/// is changed there before DevRex's own address leads here too, so that the daily update, which
/// asks nobody, leaves devbox 1 running until it does.
fn reachable(c: &Context, host: &Host, desired: &Desired) -> Result<(), SetupError> {
    if c.options.routes_follow || host.existing.is_none() || c.system.exists(&c.paths.devrex()) {
        return Ok(());
    }
    let dev = &desired.devrex.host;
    if host.routing == Routing::TraefikFile {
        // The route is written here; the name is the user's.
        if super::inspect::resolves(c.system, dev).is_some() {
            return Ok(());
        }
        return fail(format!(
            "DevRex gets an address of its own, {dev}, and that name does not resolve yet: {}. Then run `devbox up`. Nothing was changed.",
            super::inspect::web_record_words(
                dev,
                super::inspect::public_address(c.system).as_deref()
            )
        ));
    }
    let url = format!("https://{dev}/__devbox/health");
    if super::answers(c.system, &url) || super::behind_access(c.system, &url) {
        return Ok(());
    }
    let service = desired.config["routing"]["service_url"].as_str().unwrap_or_default();
    fail(match (embedder(c), command(c)) {
        (Some(by), Some(command)) => format!(
            "DevRex gets an address of its own, https://{dev}, and {by} does not route it to the gateway yet: with the newest {by}, `{command} update` at a terminal adds the route. Nothing was changed."
        ),
        _ => format!(
            "DevRex gets an address of its own: route https://{dev} to {service}, as https://{} is, then run `devbox up`. Nothing was changed.",
            desired.code_host
        ),
    })
}

fn shown(device: &Device, key: &str) -> String {
    device.get(key).cloned().unwrap_or_else(|| "(unset)".to_owned())
}

/// The pool a root disk is in.
pub(super) fn pool_of(root: &Device) -> &str {
    root.get("pool").map_or("default", String::as_str)
}

/// Refuses when the pool has no room for the saved memory. A pool Incus cannot measure is not
/// refused: what is not known is not called full.
fn check_space(c: &Context, pool: &str, state: &str) -> Result<(), SetupError> {
    let free = match c.incus.pool_free(pool) {
        Err(crate::incus::Error::Refused(_)) => None,
        other => other?,
    };
    let (Some(free), Some(needed)) = (free, files::gib(state)) else {
        return Ok(());
    };
    if free >> 30 < needed {
        return fail(format!(
            "the storage pool {pool} has {} GiB free, and saving the devbox's memory on sleep needs {state}. Free some space or grow the pool, then run devbox up again.",
            free >> 30
        ));
    }
    Ok(())
}

/// The SSH public keys the new VM's user gets.
fn ssh_keys(c: &Context) -> Result<Vec<String>, SetupError> {
    let path = if let Some(path) = &c.options.ssh_keys {
        path.clone()
    } else {
        let invoking = c.system.env("SUDO_USER").filter(|user| !user.is_empty() && user != "root");
        let home = match invoking {
            Some(user) => {
                let lookup = format!("getent passwd {user} | cut -d: -f6");
                run(c.system, "sh", &["-c", &lookup])
                    .filter(|home| !home.is_empty())
                    .unwrap_or_else(|| format!("/home/{user}"))
            }
            None => c.system.env("HOME").unwrap_or_else(|| "/root".to_owned()),
        };
        Path::new(&home).join(".ssh/authorized_keys")
    };
    let text = read(c.system, &path).unwrap_or_default();
    let keys: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect();
    if keys.is_empty() && c.options.ssh_keys.is_some() {
        return fail(format!("{} has no SSH public keys in it.", path.display()));
    }
    Ok(keys)
}

/// A new instance, as devbox wants it.
fn create(c: &Context, host: &Host, desired: &Desired, step: &mut Step) -> Result<(), SetupError> {
    let name = &desired.instance;
    let built = &desired.config["provision"];
    let text = |key: &str| built[key].as_str().unwrap_or_default().to_owned();
    let (cpu, memory, disk, image) =
        (built["cpu"].as_u64().unwrap_or(1), text("memory"), text("disk"), text("image"));
    let Some(state) = files::state_size(&memory) else {
        return fail(format!(
            "--memory {memory} is not a size devbox understands: use whole GiB or MiB, like 5GiB."
        ));
    };
    let (Some((root_name, root)), Some((nic_name, nic))) =
        (device_of(&host.profile, is_root), device_of(&host.profile, is_nic))
    else {
        return fail(
            "the default Incus profile has no root disk or no network device: run `incus admin init` first.",
        );
    };
    if let Some(pool) =
        super::resize::pool_for_new(c.system, &c.incus, pool_of(root), &disk, &memory)
    {
        grown(step, &pool);
    } else {
        check_space(c, pool_of(root), &state)?;
    }
    let driver = c.incus.pool_driver(pool_of(root))?;
    let reserved = files::reserved_size(&memory, Some(&disk), driver.as_deref())
        .unwrap_or_else(|| state.clone());
    let Some((remote, alias)) = image.split_once(':') else {
        return fail(format!(
            "--image {image} must be a remote and an image's alias, like images:ubuntu/26.04/cloud."
        ));
    };
    if remote != "images" {
        return fail(format!(
            "the image remote {remote} is not known to devbox: use images: and the image's alias, like images:ubuntu/26.04/cloud."
        ));
    }
    let keys = ssh_keys(c)?;
    let key_lines: Vec<String> = keys.iter().map(|key| format!("      - {key}")).collect();
    let cloud_init = CLOUD_INIT
        .replace("{{user}}", &desired.user)
        .replace("{{ssh_keys}}", &key_lines.join("\n"));
    let (mut root, mut nic) = (root.clone(), nic.clone());
    root.insert("size".to_owned(), disk.clone());
    root.insert("size.state".to_owned(), reserved);
    nic.insert("ipv4.address".to_owned(), desired.address.clone());
    let bridge = nic.get("network").cloned().unwrap_or_else(|| "the bridge".to_owned());
    let definition = json!({
        "name": name, "type": "virtual-machine",
        "source": {
            "type": "image", "mode": "pull", "protocol": "simplestreams",
            "server": "https://images.linuxcontainers.org", "alias": alias,
        },
        "config": {
            "limits.cpu": cpu.to_string(), "limits.memory": memory,
            "migration.stateful": "true", "boot.autostart": "false",
            "cloud-init.user-data": cloud_init, super::MARK: "true",
        },
        "devices": {root_name: root, nic_name: nic},
    });
    step.act(
        format!(
            "+ create {name}: {image}, {cpu} CPU, {memory} memory, {disk} disk, {} on {bridge}, memory saved on sleep ({state} of disk), not started with the server, user {} with {} SSH key(s)",
            desired.address,
            desired.user,
            keys.len()
        ),
        Action::Create(definition),
    );
    Ok(())
}

/// Step 3: the instance. A new one is created as devbox wants it, after an instance devbox did
/// not make is set aside; devbox's own keeps its disk and everything in it, and gets only what
/// sleeping needs. Returns whether it is new.
fn instance(c: &Context, host: &Host, desired: &Desired) -> Result<(Step, bool), SetupError> {
    let (mut step, new) = instance_as_wanted(c, host, desired)?;
    resized(host, &mut step);
    Ok((step, new))
}

fn instance_as_wanted(
    c: &Context,
    host: &Host,
    desired: &Desired,
) -> Result<(Step, bool), SetupError> {
    let mut step = Step::new(4, "Incus instance");
    let name = &desired.instance;
    let Some(found) = &host.instance else {
        if let Some((stranger, instance)) = &host.aside {
            // Two instances cannot have one fixed address: the one set aside gives it up.
            let free = device_of(&instance.devices, is_nic)
                .filter(|(_, nic)| nic.get("ipv4.address") == Some(&desired.address))
                .map(|(device, _)| device.clone());
            step.act(
                format!(
                    "- set aside {name}, which devbox did not make: {}renamed {}{}. Nothing in it is deleted",
                    if instance.status == "Running" { "shut down and " } else { "" },
                    stranger.aside,
                    if free.is_some() {
                        format!(", and its fixed address {} given up", desired.address)
                    } else {
                        String::new()
                    }
                ),
                Action::SetAside { to: stranger.aside.clone(), free },
            );
        }
        create(c, host, desired, &mut step)?;
        return Ok((step, true));
    };
    if found.kind != "virtual-machine" {
        return fail(format!(
            "{name} is a container: devbox saves and restores memory, which Incus does for virtual machines only."
        ));
    }
    let memory =
        found.expanded_config.get("limits.memory").cloned().unwrap_or_else(|| "1GiB".to_owned());
    let state = files::state_size(&memory).unwrap_or_else(|| "2GiB".to_owned());
    let (mut config, mut devices) = (found.config.clone(), found.devices.clone());
    let mut changes = Vec::new();
    for (key, value) in [("migration.stateful", "true"), ("boot.autostart", "false")] {
        let current = found.expanded_config.get(key).map(String::as_str);
        if current != Some(value) {
            changes.push(format!("~ {key}: {} → {value}", current.unwrap_or("(unset)")));
            config.insert(key.to_owned(), value.to_owned());
        }
    }
    if let Some((root_name, root)) = device_of(&found.expanded_devices, is_root) {
        let driver = c.incus.pool_driver(pool_of(root))?;
        let disk = root.get("size").map(String::as_str);
        let needed =
            files::reserved_size(&memory, disk, driver.as_deref()).unwrap_or_else(|| state.clone());
        let current = root.get("size.state").and_then(|size| files::gib(size));
        if current < files::gib(&needed) {
            // The rest of a larger reserve is a limit, not space that is taken.
            if current < files::gib(&state) {
                check_space(c, pool_of(root), &state)?;
            }
            let why = if needed == state {
                format!("room for {memory} of memory")
            } else {
                "twice the disk, which btrfs needs so that its writes do not fail".to_owned()
            };
            changes.push(format!(
                "~ root disk size.state: {} → {needed} ({why})",
                shown(root, "size.state")
            ));
            // A device that comes from a profile is overridden by a device of the instance's own.
            let own = devices.entry(root_name.clone()).or_insert_with(|| root.clone());
            own.insert("size.state".to_owned(), needed);
        }
    }
    if let Some((nic_name, nic)) = device_of(&found.expanded_devices, is_nic)
        && nic.get("ipv4.address") != Some(&desired.address)
        && nic.contains_key("network")
    {
        changes.push(format!(
            "~ {nic_name} ipv4.address: {} → {} (so the address the gateway reaches it at never changes)",
            shown(nic, "ipv4.address"),
            desired.address
        ));
        let own = devices.entry(nic_name.clone()).or_insert_with(|| nic.clone());
        own.insert("ipv4.address".to_owned(), desired.address.clone());
    }
    if changes.is_empty() {
        step.say(format!(
            "up to date: {name} ({}, {memory} memory, {})",
            found.status.to_lowercase(),
            desired.address
        ));
        return Ok((step, false));
    }
    let how = if found.status == "Running" {
        "it is shut down for the change and started again"
    } else {
        "it is stopped, and stays stopped"
    };
    step.say(format!("{name} is kept, with its disk and everything on it; {how}:"));
    for change in &changes {
        step.say(change.clone());
    }
    let said = format!(
        "~ {name}'s settings: {}",
        changes.iter().map(|change| change.trim_start_matches("~ ")).collect::<Vec<_>>().join("; ")
    );
    step.also(said, Action::Configure { config, devices });
    Ok((step, false))
}

/// The line for a storage pool whose file has to grow for the devbox's disk.
fn grown(step: &mut Step, pool: &(String, u64, u64)) {
    let (name, now, needed) = pool;
    let (now, needed) = (crate::pool::gib(*now), needed / crate::pool::GIB);
    step.act_from(
        format!("~ the storage pool {name}: {now} → {needed}GiB, so that the devbox's disk can fill; its file takes room on the server's disk only as it does"),
        Action::GrowPool { pool: name.clone(), gib: needed },
        now,
        format!("{needed}GiB"),
    );
}

/// The lines for another size of the devbox that is there.
fn resized(host: &Host, step: &mut Step) {
    let Some(resize) = &host.resize else { return };
    if let Some(pool) = &resize.pool {
        grown(step, pool);
    }
    let action = Action::Resize(Box::new(resize.clone()));
    if resize.when == When::TakenBack {
        step.act_from(
            format!("- {}", resize.line()),
            action,
            "waiting for its next sleep".to_owned(),
            "taken back".to_owned(),
        );
        step.because("you asked for the size it has");
        return;
    }
    let after = if resize.when == When::NextSleep {
        format!("{}, from its next sleep on", resize.to.words())
    } else {
        resize.to.words()
    };
    step.act_from(format!("~ {}", resize.line()), action, resize.from.words(), after);
    step.because("you asked for it");
    if let Some(note) = resize.note() {
        step.say(note);
    }
}

/// The devbox that goes into the VM, and what was asked for.
struct Chosen {
    /// What the options or the host's release ask for, if anything.
    asked: Option<Release>,
    /// What is installed.
    release: Release,
    /// Whether that is what was installed the last time.
    same_build: bool,
    /// The host release's devbox, when the VM runs it.
    vm_devbox: Option<String>,
    /// The version the VM says it runs, when that is not the release the record names.
    instead: Option<String>,
}

fn chosen_release(c: &Context, host: &Host, same_vm: bool, runs: Option<&str>) -> Chosen {
    // The build that was asked for; without one, the build the VM has, and the latest release
    // for a VM that has none.
    let explicit = match (&c.options.binaries, &c.options.release) {
        (Some(dir), _) => Some(Release::Local(dir.clone())),
        (None, Some(tag)) => Some(Release::Tag(tag.clone())),
        (None, None) => None,
    };
    let recorded = host.remembered["release"].as_str().filter(|_| same_vm);
    // What the record says the VM has is installed only while the VM does not say it runs
    // another (`runs`, read from a VM that is awake): a release's name over another release's
    // file is not that release.
    let other = recorded
        .zip(runs)
        .is_some_and(|(name, runs)| name.starts_with('v') && !vm::is_release(name, runs));
    let installed = recorded.filter(|_| !other);
    // Without one, the release installed on this host goes in when the VM has none, and again
    // whenever the host's changes (`devbox update`): the VM runs the devbox the host runs.
    let current = c.paths.current();
    let from_host = host
        .release
        .clone()
        .filter(|_| host.install.is_some() || c.system.exists(&current.join("devbox")))
        .map(|tag| Release::Host { dir: current.clone(), tag });
    let host_moved = host.remembered["host_release"] != json!(host.release);
    let asked = explicit
        .or_else(|| from_host.filter(|_| installed.is_none() || host_moved))
        // Without a release on the host, the release the record names is installed again.
        .or_else(|| recorded.filter(|_| other).map(|name| Release::Tag(name.to_owned())));
    let same_build = !other
        && asked
            .as_ref()
            .is_none_or(|asked| host.remembered["asked"] == json!(format!("{asked:?}")));
    let release = asked
        .clone()
        .or_else(|| installed.map(|name| Release::Installed(name.to_owned())))
        .unwrap_or(Release::Latest);
    let runs_host_release = match &release {
        Release::Host { .. } => true,
        Release::Installed(name) => host.release.as_deref() == Some(name.as_str()),
        _ => false,
    };
    let vm_devbox = host
        .release
        .as_ref()
        .filter(|_| {
            runs_host_release
                && (host.install.is_some() || c.system.exists(&current.join("devbox")))
        })
        .map(|tag| c.paths.lib.join("releases").join(tag).join("devbox").display().to_string());
    let instead = runs.filter(|_| other).map(str::to_owned);
    Chosen { asked, release, same_build, vm_devbox, instead }
}

/// The GitHub token the VM gets: the one just given (stored for later runs, which the step
/// says), else the environment's, the stored one or `gh`'s. Without one, a failure only when
/// `--github-token-from` asked for one.
fn github_token(c: &Context, step: &mut Step) -> Result<Option<String>, SetupError> {
    let token = match &c.options.new_github_token {
        Some(given) => {
            let path = c.paths.github_token();
            step.act(
                format!(
                    "+ store the GitHub token you gave in {} (mode 0600), and use it from now on",
                    path.display()
                ),
                Action::Write {
                    path,
                    content: format!("{}\n", given.expose().trim()).into_bytes(),
                    mode: 0o600,
                    gateway: false,
                },
            );
            Some(given.expose().trim().to_owned())
        }
        None => crate::github::token(c.system),
    };
    if token.is_none() && c.options.github_token {
        return fail(
            "--github-token-from: there is no GitHub token on this server. Sign in with `gh auth login`, or set GITHUB_TOKEN.",
        );
    }
    Ok(token)
}

/// Steps 5 and 6: what is installed into the VM, and the dotfiles; and, when the VM runs the
/// host's release, that release's devbox, for the gateway to bring into a VM that slept through
/// an update.
#[allow(clippy::too_many_lines)] // what is in the VM, part by part, in the order it is installed
fn inside(
    c: &Context,
    host: &Host,
    desired: &Desired,
    created: bool,
) -> Result<(Step, Step, Option<String>), SetupError> {
    let mut step = Step::new(5, "Provision the devbox");
    let agents: Vec<String> = desired.config["provision"]["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|agent| agent.as_str().map(str::to_owned))
        .collect();
    let same_vm = !created
        && host.remembered["instance"] == json!(desired.instance)
        && host.remembered["user"] == json!(desired.user);
    // What the VM runs is read from it while it is awake, never taken from the record.
    let awake = host.instance.as_ref().is_some_and(|found| found.status == "Running");
    let runs =
        (same_vm && awake).then(|| vm::runs(&c.incus, &desired.instance, &desired.user)).flatten();
    let Chosen { asked, release, same_build, vm_devbox, instead } =
        chosen_release(c, host, same_vm, runs.as_deref());
    let repo = DEFAULT_REPO.to_owned();
    let github_token = github_token(c, &mut step)?;
    let github_token_missing = github_token.is_none();
    let cleanup = desired.config["provision"]["cleanup"] != json!(false);
    let stamp = Provision::fingerprint(desired, &agents, github_token.as_deref(), cleanup);
    // The same install but for the cleanup setting is the same install: the setting changes only
    // what reads it, its file in the VM (`--cleanup off` does not install the whole VM
    // again or apply the dotfiles again). The stamp keeps the setting in it, as the release
    // before reads it.
    let only_cleanup = same_vm
        && host.remembered["stamp"]
            == json!(Provision::fingerprint(desired, &agents, github_token.as_deref(), !cleanup));
    let same_install = host.remembered["stamp"] == json!(stamp) || only_cleanup;
    let dotfiles_url = desired.config["provision"]["dotfiles"].as_str().map(str::to_owned);
    // The dotfiles are applied again when they are named, and when the VM gets more than a new
    // devbox. Not by the unattended update, which a failing install hook would take back.
    let dotfiles_again = c.options.dotfiles.is_some() || (!c.options.keep_asleep && !same_install);
    let asleep = host.instance.as_ref().is_some_and(|found| found.status != "Running");
    let only_the_release = same_vm && same_install && matches!(release, Release::Host { .. });
    let cleanup_stamp = stamp.clone();
    if same_vm && same_build && same_install {
        // Up to date only when every agent there should be runs: an upgrade that failed
        // partway leaves none (npm removes the old one first), which nothing else here sees.
        let gone =
            super::vm::agents_not_running(&c.incus, &desired.instance, &desired.user, &agents)
                .unwrap_or_default();
        if gone.is_empty() {
            step.say(format!("up to date: installed as {} in {}", desired.user, desired.instance));
        } else {
            step.act(
                agents_line(&gone),
                Action::Agents(gone.into_iter().map(|(agent, _)| agent).collect()),
            );
        }
    } else if c.options.keep_asleep && asleep && only_the_release {
        let tag = host.release.clone().unwrap_or_default();
        // Its own before and after: "v1.3.0 → v1.4.0, when it next wakes".
        let was = host.remembered["release"].as_str().unwrap_or("the release it had").to_owned();
        step.act_from(
            format!(
                "~ {} sleeps: it gets devbox {tag} from the gateway when it next wakes",
                desired.instance
            ),
            Action::Release(tag.clone()),
            was,
            format!("{tag}, when it next wakes"),
        );
    } else {
        let source = match &release {
            Release::Local(dir) => format!("from {}", dir.display()),
            Release::Host { tag, .. } => format!("{tag}, as on this server"),
            Release::Tag(tag) => format!("release {tag} of {repo}"),
            Release::Installed(name) => format!("{name}, which is installed"),
            Release::Latest => format!("the latest release of {repo}"),
        };
        let agent_list = if agents.is_empty() { "no agents".to_owned() } else { agents.join(", ") };
        let line = format!(
            "+ install as {} in {}: base packages, Docker, code-server on :{}, {agent_list}, devbox ({source}) and its timer, agent instructions{}",
            desired.user,
            desired.instance,
            desired.ports[0],
            if github_token.is_some() { ", GitHub sign-in" } else { "" }
        );
        // What is there before, read (an install over one that is there never says
        // "not there → made"): the record of the install, and the devbox the VM says it runs.
        let before = host.remembered["stamp"].as_str().filter(|_| same_vm).map(|_| {
            let was = host.remembered["release"].as_str().unwrap_or("a build without a name");
            let had = host.remembered["agents"]
                .as_array()
                .map(|list| list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
                .filter(|list| !list.is_empty())
                .unwrap_or_else(|| "no agents".to_owned());
            match &instead {
                Some(runs) => {
                    format!(
                        "installed, with {had}; the devbox runs devbox {runs} under the name {was}"
                    )
                }
                None => format!("installed, with {had} and devbox {was}"),
            }
        });
        let after = match &release {
            Release::Local(_) => {
                format!("installed again, with {agent_list} and the devbox {source}")
            }
            Release::Host { tag, .. } | Release::Tag(tag) | Release::Installed(tag) => {
                format!("installed again, with {agent_list} and devbox {tag}")
            }
            Release::Latest => format!("installed again, with {agent_list} and {source}"),
        };
        let provision = Provision {
            agents,
            cleanup,
            host_release: host.release.clone(),
            release,
            asked: asked.map(|asked| format!("{asked:?}")),
            repo,
            github_token,
            stamp,
        };
        match before {
            Some(before) => {
                step.act_from(line, Action::Provision(Box::new(provision)), before, after);
            }
            None => step.act(line, Action::Provision(Box::new(provision))),
        }
    }

    let installs = step.actions.iter().any(|action| matches!(action, Action::Provision(_)));
    if only_cleanup && !installs {
        let (before, after) = if cleanup { ("off", "on") } else { ("on", "off") };
        if asleep && c.options.keep_asleep {
            step.say(format!(
                "the cleanup after closed terminals in the devbox: {before} → {after} at the next devbox up: the devbox is asleep, and is not woken for it"
            ));
        } else {
            let wakes = if asleep { " (wakes the devbox to write it)" } else { "" };
            step.act_from(
                format!(
                    "~ the cleanup after closed terminals in the devbox: {before} → {after}{wakes}"
                ),
                Action::Cleanup { on: cleanup, stamp: cleanup_stamp },
                before,
                after,
            );
            step.because("you switched the automatic cleanup after closed terminals");
        }
    }
    vm_zone(c, host, &desired.instance, same_vm, &mut step);
    trust(c, host, same_vm, &mut step)?;
    if github_token_missing {
        step.say(NO_TOKEN);
    }
    metrics(c, host, desired, same_vm, &mut step);

    let mut dotfiles = Step::new(6, "Dotfiles");
    match dotfiles_url {
        None => dotfiles.say(
            "none given: `devbox up --dotfiles` followed by your dotfiles repository's clone URL (GitHub's Code button shows it) brings your shell, editor and agent setup",
        ),
        Some(url) if same_vm && host.remembered["dotfiles"] == json!(url) && !dotfiles_again => {
            dotfiles.say(format!(
                "up to date: {url} (name it with --dotfiles to apply its changes)"
            ));
        }
        Some(url) => dotfiles.act(
            format!(
                "+ clone {url} into ~/dotfiles (a checkout that is there is kept, and fast-forwarded if it can be) and apply its devbox.toml: packages, shell, git, editor, agent instructions, install hook"
            ),
            Action::Dotfiles(url),
        ),
    }
    Ok((step, dotfiles, vm_devbox))
}

/// What the plan says of agents that do not run: `+ agents: put back codex and opencode
/// (missing in the VM)`, and those that are there but do not run.
/// The VM's time zone, which follows the host's, so that its clock reads like the host's.
/// The before is read, never assumed (with no record, a VM set to the host's zone already
/// would be planned as UTC, the image's, and woken for it): devbox's
/// record of the zone it set, else the zone a running VM says it has. A sleeping VM with no
/// record is not checked, and not woken for it.
fn vm_zone(c: &Context, host: &Host, instance: &str, same_vm: bool, step: &mut Step) {
    let Some(found) = host.instance.as_ref() else {
        // A VM `up` creates now gets the host's zone.
        if let Some(name) = crate::zone::Zone::name(c.system) {
            step.act_from(
                format!("+ set the new devbox's time zone to {name}, the server's"),
                Action::VmZone(name.clone()),
                "not set: the devbox is new",
                name,
            );
            step.because("the devbox's clock reads in your zone, as the server's does");
        }
        return;
    };
    let Some(name) = crate::zone::Zone::name(c.system) else { return };
    let asleep = found.status != "Running";
    let recorded = host.remembered["timezone"].as_str().filter(|_| same_vm).map(str::to_owned);
    let before = match recorded {
        Some(zone) => zone,
        None if asleep => {
            step.say("the devbox's time zone: not checked: the devbox is asleep, and devbox has no record of the zone it set; the next devbox up while it is awake reads it");
            return;
        }
        None => match read_vm_zone(c, instance) {
            Ok(zone) => zone,
            Err(why) => {
                step.say(format!("the devbox's time zone: not checked: {why}"));
                return;
            }
        },
    };
    if before == name {
        step.say(format!("up to date: the devbox's time zone is {name}, the server's"));
        if host.remembered["timezone"].as_str() != Some(name.as_str()) {
            // Read from the VM: kept, so that a later plan knows it while the VM sleeps.
            step.also("the devbox's time zone, recorded", Action::RecordZone(name));
        }
        return;
    }
    if asleep && c.options.keep_asleep {
        step.say(format!(
            "the devbox's time zone: {before} → {name}, the server's, at the next devbox up: the devbox is asleep, and is not woken for it"
        ));
        return;
    }
    let wakes = if asleep { " (wakes the devbox to set it)" } else { "" };
    step.act_from(
        format!("~ the devbox's time zone: {before} → {name}, the server's{wakes}"),
        Action::VmZone(name.clone()),
        before,
        name,
    );
    step.because("the devbox's clock reads in your zone, as the server's does");
}

/// The time zone a running VM says it has.
fn read_vm_zone(c: &Context, instance: &str) -> Result<String, String> {
    let exec = crate::incus::Exec {
        command: ["timedatectl", "show", "--property=Timezone", "--value"]
            .map(str::to_owned)
            .to_vec(),
        timeout: Some(std::time::Duration::from_secs(20)),
        ..crate::incus::Exec::default()
    };
    match c.incus.exec(instance, &exec) {
        Ok(out) if out.code == 0 && !out.stdout.trim().is_empty() => {
            Ok(out.stdout.trim().to_owned())
        }
        Ok(out) => Err(format!("the devbox did not say its zone ({})", out.stderr.trim())),
        Err(error) => Err(format!("the devbox could not be asked ({error})")),
    }
}

fn agents_line(gone: &[(String, bool)]) -> String {
    let words = |there: bool| {
        let names: Vec<&str> =
            gone.iter().filter(|(_, is)| *is == there).map(|(agent, _)| agent.as_str()).collect();
        match names.as_slice() {
            [] => None,
            [one] => Some((*one).to_owned()),
            [rest @ .., last] => Some(format!("{} and {last}", rest.join(", "))),
        }
    };
    let mut parts = Vec::new();
    if let Some(missing) = words(false) {
        parts.push(format!("put back {missing} (missing in the devbox)"));
    }
    if let Some(broken) = words(true) {
        parts.push(format!("install {broken} again (there, but `--version` does not run)"));
    }
    format!("+ agents: {}", parts.join("; "))
}

/// The rest of step 5: the metrics agent, when a hub's key is set (ARCHITECTURE.md § In the devbox).
/// Without a key and without an agent to remove, nothing is said.
fn metrics(c: &Context, host: &Host, desired: &Desired, same_vm: bool, step: &mut Step) {
    use crate::metrics::{PORT, Setting, VERSION, short, stamp};
    let name = &desired.instance;
    let record = if same_vm { &host.remembered["metrics"] } else { &Value::Null };
    let Some(key) = desired.config["metrics"]["key"].as_str() else {
        // Removed from a VM that has one, or may have: it was set, or `up` remembers it.
        let was_set =
            host.existing.as_ref().is_some_and(|config| !config["metrics"]["key"].is_null());
        if c.options.metrics == Setting::Off && (was_set || !host.remembered["metrics"].is_null()) {
            step.act(
                format!("- metrics: remove the agent from {name}, with its service, its user and its state"),
                Action::Metrics(None),
            );
        }
        return;
    };
    let asleep = host.instance.as_ref().is_some_and(|found| found.status != "Running");
    let same = record["stamp"] == json!(stamp(key));
    let about = format!("for the hub's key {}", short(key));
    if same && record["state"] == json!("installed") {
        step.say(format!("up to date: the metrics agent in {name}, on port {PORT}, {about}"));
    } else if same && c.options.keep_asleep && asleep {
        // What kept it from being installed is looked at again when somebody is there, or the
        // VM is up anyway: not by waking it every morning.
        step.say(format!(
            "metrics: the agent is not installed yet ({}); {name} sleeps and is not woken for another try",
            record["why"].as_str().unwrap_or("the last try failed")
        ));
    } else {
        step.act(
            format!(
                "+ metrics: Beszel's agent {VERSION} in {name} as devbox-metrics.service, on port {PORT}, {about}"
            ),
            Action::Metrics(Some(key.to_owned())),
        );
    }
}

/// The address the gateway's connections to the VM come from: the host's own on the VM's bridge.
fn bridge_address(c: &Context, host: &Host) -> Result<Option<String>, SetupError> {
    let devices = host.instance.as_ref().map_or(&host.profile, |found| &found.expanded_devices);
    let nic = device_of(devices, is_nic).map(|(_, device)| device);
    let Some(bridge) =
        nic.and_then(|device| device.get("network").or_else(|| device.get("parent")))
    else {
        return Ok(None);
    };
    let address = c.incus.network(bridge)?.and_then(|config| config.get("ipv4.address").cloned());
    Ok(address.map(|address| address.split('/').next().unwrap_or_default().to_owned()))
}

/// The second half of step 4: the VM lets the gateway's own SSH key in, from the bridge and
/// nowhere else, and says which host key it has. A key this very run makes (`gateway_user`, a step
/// before) has no public half to read yet: it is read when the step is applied.
fn trust(c: &Context, host: &Host, same_vm: bool, step: &mut Step) -> Result<(), SetupError> {
    let private = c.paths.gateway_ssh().join("upstream_ed25519_key");
    let public = read(c.system, &private.with_extension("pub"));
    if public.is_none() && c.system.exists(&private) {
        step.say(format!(
            "SSH: {} has no public half next to it, which the gateway writes when it starts: run devbox up again after this",
            private.display()
        ));
        return Ok(());
    }
    let Some(from) = bridge_address(c, host)? else {
        step.say("SSH: the devbox is on no bridge Incus manages, so the gateway's key is not restricted to one address: left to you");
        return Ok(());
    };
    let known = &host.remembered["ssh"];
    if same_vm
        && public.is_some_and(|public| known["upstream"] == json!(key_of(&public)))
        && known["from"] == json!(from)
        && known["host_key"].is_string()
    {
        step.say(format!("up to date: the devbox lets the gateway's SSH key in, from {from} only"));
    } else {
        step.act(
            format!("+ let the gateway's SSH key into the devbox, from {from} only, and record the devbox's SSH host key"),
            Action::Trust { from },
        );
    }
    Ok(())
}

/// The kind and the key of a public key line, without its comment.
pub(crate) fn key_of(line: &str) -> String {
    line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

/// The name a key of the user's own is let in under: its comment in the file it came from
/// (`ada@laptop`), which is how its user knows it; without one, where it came from and the end of
/// the key, so that two such keys have two names.
fn seeded_name(line: &str) -> String {
    let mut words = line.split_whitespace();
    let blob = words.nth(1).unwrap_or_default();
    let comment = words.collect::<Vec<_>>().join(" ");
    // " paired " is how a line's date is found: a comment never carries it.
    let comment = comment.replace(" paired ", " ");
    if comment.is_empty() {
        let end: String =
            blob.chars().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        return format!("from ~/.ssh/authorized_keys: …{end}");
    }
    comment
}

/// The user's own keys, let in through the gateway's SSH server the first time: the ones the
/// VM's user gets (`--ssh-keys`, or the invoking user's). Later, keys are paired and removed
/// with `devbox ssh keys`, and `up` does not bring a removed one back.
fn seed(c: &Context, host: &Host, step: &mut Step) {
    let path = c.paths.authorized_keys();
    if host.remembered["ssh"]["seeded"] == json!(true) {
        return;
    }
    let present = read(c.system, &path).unwrap_or_default();
    let has = |key: &str| {
        present
            .lines()
            .any(|line| line.split_whitespace().take(2).collect::<Vec<_>>().join(" ") == key)
    };
    let today = crate::time::date(super::now(c.system), 0);
    let lines: Vec<String> = ssh_keys(c)
        .unwrap_or_default()
        .iter()
        .map(|line| (key_of(line), seeded_name(line)))
        .filter(|(key, _)| key.contains(' ') && !has(key))
        .map(|(key, name)| format!("{key} {name} paired {today}"))
        .collect();
    if lines.is_empty() {
        return;
    }
    step.act(
        format!(
            "+ let {} SSH key(s) of yours in through the gateway ({})",
            lines.len(),
            path.display()
        ),
        Action::Seed(lines),
    );
}

/// Plans writing one file, when it is not already what it should be. Returns whether it is.
fn write_if_changed(c: &Context, step: &mut Step, path: &Path, content: &str, what: &str) -> bool {
    let existing = read(c.system, path);
    if existing.as_deref() == Some(content) {
        step.say(format!("up to date: {}", path.display()));
        return false;
    }
    let action = Action::Write {
        path: path.to_owned(),
        content: content.as_bytes().to_vec(),
        mode: 0o644,
        gateway: false,
    };
    match existing {
        None => {
            step.act_from(format!("+ write {}: {what}", path.display()), action, "not there", what);
        }
        Some(existing) => {
            // What differs is said, so a rewrite is never a mystery.
            let (before, after) = differences(&existing, content);
            step.act_from(
                format!("~ replace {}: {what}; {before} → {after}", path.display()),
                action,
                before,
                after,
            );
        }
    }
    true
}

/// What differs between two versions of a settings file (TOML or JSON), setting by setting:
/// `hosts.ssh = "a"` before and `hosts.ssh = "b"` after. A setting that could be a secret is
/// named without its value.
pub(crate) fn differences(old: &str, new: &str) -> (String, String) {
    fn settings(text: &str) -> Vec<(String, String)> {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) {
            return map.into_iter().map(|(key, value)| (key, value.to_string())).collect();
        }
        let mut section = String::new();
        let mut out = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = format!("{name}.");
            } else if let Some((key, value)) = line.split_once(" = ") {
                out.push((format!("{section}{key}"), value.to_owned()));
            }
        }
        out
    }
    let (old, new) = (settings(old), settings(new));
    let shown = |key: &str, value: Option<&String>| {
        let secret = ["url", "token", "secret", "password", "hash"].iter().any(|w| key.contains(w));
        match value {
            None => format!("{key} not set"),
            Some(_) if secret => format!("{key} (not shown)"),
            Some(value) => format!("{key} = {value}"),
        }
    };
    let get = |list: &[(String, String)], key: &str| {
        list.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    };
    let mut keys: Vec<&String> = old.iter().chain(&new).map(|(k, _)| k).collect();
    keys.sort();
    keys.dedup();
    let changed: Vec<&String> =
        keys.into_iter().filter(|key| get(&old, key) != get(&new, key)).collect();
    if changed.is_empty() {
        return ("its comments or layout".to_owned(), "this release's".to_owned());
    }
    let side = |list: &[(String, String)]| {
        changed.iter().map(|key| shown(key, get(list, key).as_ref())).collect::<Vec<_>>().join(", ")
    };
    (side(&old), side(&new))
}

/// How the user types devbox's commands: what this `up` was told, else what an embedder's `up`
/// recorded before. The daily update and `devbox up` on a host moi set up keep it: the host is
/// still the embedder's.
fn command(c: &Context) -> Option<String> {
    c.options.command.clone().or_else(|| {
        let file: Value = serde_json::from_str(&read(c.system, &c.paths.ssh_host_file())?).ok()?;
        file["command"].as_str().map(str::to_owned)
    })
}

/// The program that embeds devbox on this host (`moi`), from [`command`]; `None` for devbox.
fn embedder(c: &Context) -> Option<String> {
    command(c)
        .and_then(|command| command.split_whitespace().next().map(str::to_owned))
        .filter(|by| by != "devbox")
}

/// The routes from the public hosts to the gateway.
fn routing(c: &Context, host: &Host, desired: &Desired) -> Result<Step, SetupError> {
    let mut step = Step::new(9, "Routing");
    let service_url = desired.config["routing"]["service_url"].as_str().unwrap_or_default();
    let (dev, code) = (&desired.devrex.host, &desired.code_host);
    if host.routing == Routing::None {
        // Under a program that embeds devbox (moi), the route is that program's.
        step.say(match embedder(c) {
            Some(by) => format!("{by}'s routes: https://{dev} and https://{code} to {service_url}"),
            None => format!("left to you: route https://{dev} and https://{code} to {service_url}"),
        });
        // devbox's own routing file from before is taken out when `--routing none` is asked for
        // (doctor's fix): Traefik would have two routes. The daily update leaves it.
        let old = host.existing.as_ref().and_then(|config| config["routing"]["file"].as_str());
        let file = &old.map(PathBuf::from).unwrap_or_default();
        if c.options.routing == Some(Routing::None)
            && !file.as_os_str().is_empty()
            && read(c.system, file).is_some_and(|text| text.starts_with(files::ROUTES_MARK))
        {
            step.act_from(
                format!("- delete {}: devbox's own route, which is not used now", file.display()),
                Action::Remove(vec![file.clone()]),
                format!("devbox's route in {}", file.display()),
                "gone",
            );
        }
        return Ok(step);
    }
    // A file that is there and that devbox did not write is somebody's: it is not replaced.
    let file = &host.routing_file;
    if read(c.system, file).is_some_and(|text| !text.starts_with(files::ROUTES_MARK)) {
        return fail(format!(
            "{} is there, and devbox did not write it. Move it away (a router in it for {dev} or {code} must go, or Traefik has two), or have devbox write its routes elsewhere with `devbox up --traefik-file {}`. Nothing was changed.",
            file.display(),
            file.with_file_name("devbox-gateway.yml").display()
        ));
    }
    // A router that serves one of the hosts today says how TLS is done here: the new routes do
    // it the same way.
    let dir = host.routing_file.parent().unwrap_or(Path::new("/"));
    let mut candidates = vec![host.routing_file.clone()];
    for entry in c.system.read_dir(dir).unwrap_or_default() {
        let yaml = Path::new(&entry)
            .extension()
            .is_some_and(|extension| extension == "yml" || extension == "yaml");
        if yaml {
            candidates.push(dir.join(entry));
        }
    }
    let found = candidates.iter().filter_map(|file| read(c.system, file)).find_map(|yaml| {
        files::existing_router(&yaml, code).or_else(|| files::existing_router(&yaml, dev))
    });
    let entrypoint = desired.config["routing"]["entrypoint"].as_str().unwrap_or("websecure");
    let mut settings =
        found.unwrap_or(files::RouterSettings { entry_points: Vec::new(), tls: Vec::new() });
    if settings.entry_points.is_empty() {
        settings.entry_points = vec![entrypoint.to_owned()];
    }
    if settings.tls.is_empty() {
        settings.tls = vec!["{}".to_owned()];
    }
    let content = files::traefik_routes((dev, code), service_url, &settings);
    let what = format!("{dev} and {code} → {service_url}");
    write_if_changed(c, &mut step, &host.routing_file, &content, &what);
    Ok(step)
}

/// The firewall lets in the gateway's SSH port from anywhere and its HTTP port from Traefik's
/// network. The manager says whether that is so already; putting it in force is its work too.
fn firewall(c: &Context, host: &Host, desired: &Desired) -> Result<Step, SetupError> {
    let mut step = Step::new(10, "Firewall");
    let rule = desired.rule.clone();
    let change = host.firewall.check(c.system, &rule)?;
    let name = host.firewall.describe();
    if change.changed {
        step.act(format!("+ {name}: {}", change.summary), Action::Firewall(rule));
    } else if name == "none" {
        step.say(change.summary);
    } else {
        step.say(format!("up to date: {name}: {}", change.summary));
    }
    Ok(step)
}

/// The gateway's own user, and its SSH keys: the VM is told to let the gateway's key in
/// before the gateway first runs.
fn gateway_user(c: &Context, host: &Host) -> Step {
    let mut step = Step::new(2, "Gateway user and keys");
    if host.gateway.is_some() {
        step.say(format!("up to date: the user {GATEWAY_USER}"));
    } else {
        step.act(
            format!("+ create the system user {GATEWAY_USER}, which the gateway runs as"),
            Action::Run(words(&[
                "useradd",
                "--system",
                "--user-group",
                "--no-create-home",
                "--home-dir",
                "/nonexistent",
                "--shell",
                "/usr/sbin/nologin",
                GATEWAY_USER,
            ])),
        );
    }
    let dir = c.paths.gateway_ssh();
    for (file, comment, what) in [
        ("host_ed25519_key", "devbox-gateway host key", "host key, which your computers pin"),
        ("upstream_ed25519_key", "devbox-gateway", "own key, which lets it log in to the devbox"),
    ] {
        let path = dir.join(file);
        if !c.system.exists(&path) {
            step.act(
                format!("+ make the gateway's {what} ({})", path.display()),
                Action::Keygen { path, comment: comment.to_owned() },
            );
        }
    }
    step
}

/// Whether a file, and everything in it, is the gateway's user's.
fn owned_by_gateway(c: &Context, host: &Host, path: &Path) -> bool {
    let Some((uid, _)) = host.gateway else { return false };
    let mut todo = vec![path.to_owned()];
    while let Some(path) = todo.pop() {
        if c.system.metadata(&path).is_ok_and(|meta| meta.uid != uid) {
            return false;
        }
        if crate::system::is_dir(c.system, &path) {
            todo.extend(
                c.system.read_dir(&path).unwrap_or_default().iter().map(|name| path.join(name)),
            );
        }
    }
    true
}

/// The gateway as a service of the host: its units, enabled and running, and healthy.
fn gateway_service(c: &Context, host: &Host, desired: &Desired, gateway_toml: &str) -> Step {
    let mut step = Step::new(8, "Gateway");
    // Files from before that the gateway reads must be its own: it reads no other.
    let own: Vec<PathBuf> = [c.paths.state.join("gateway")]
        .into_iter()
        .filter(|path| c.system.exists(path) && !owned_by_gateway(c, host, path))
        .collect();
    if !own.is_empty() {
        let list: Vec<String> = own.iter().map(|path| path.display().to_string()).collect();
        step.act_from(
            format!("~ make {} the gateway's own", list.join(", ")),
            Action::Own(own),
            "owned by root",
            "owned by the gateway's user, which reads them",
        );
    }
    let mut units_changed = false;
    for (name, content) in UNITS {
        units_changed |= write_if_changed(
            c,
            &mut step,
            &c.paths.units.join(name),
            content,
            "the unit as this release has it",
        );
    }
    if units_changed {
        step.act(
            "+ systemctl daemon-reload".to_owned(),
            Action::Run(words(&["systemctl", "daemon-reload"])),
        );
    }
    let units = ["devbox-gateway.service", "devbox-update.timer"];
    let enabled =
        run(c.system, "systemctl", &[&["is-enabled"][..], &units].concat()).is_some_and(|out| {
            out.lines().filter(|line| line.trim() == "enabled").count() == units.len()
        });
    let active = run(c.system, "systemctl", &["is-active", units[0]])
        .is_some_and(|out| out.trim() == "active");
    let listen = |text: &str| -> Vec<String> {
        text.lines().filter(|line| line.starts_with("listen = ")).map(str::to_owned).collect()
    };
    let moved = read(c.system, &c.paths.gateway_config())
        .is_some_and(|was| listen(&was) != listen(gateway_toml));
    // A new release (`devbox update`) has a new gateway behind the same unit.
    let release_moved =
        host.release.is_some() && host.remembered["gateway_release"] != json!(host.release);
    let record = |step: &mut Step| {
        if let Some(tag) = host.release.clone().filter(|_| release_moved) {
            step.also("record the gateway's release", Action::GatewayRelease(tag));
        }
    };
    if !enabled || !active {
        let mut command = words(&["systemctl", "enable", "--now"]);
        command.extend(words(&units));
        step.act(
            "+ start the gateway, and the daily update, now and with the server".to_owned(),
            Action::Run(command),
        );
        record(&mut step);
    } else if units_changed || moved || release_moved {
        let (why, before, after) = if release_moved && !units_changed && !moved {
            let tag = host.release.as_deref().unwrap_or_default();
            (
                format!("~ restart the gateway: {tag} is the release in use now"),
                "running the release before".to_owned(),
                format!("running {tag}"),
            )
        } else {
            (
                "~ restart the gateway: its unit or where it listens changed".to_owned(),
                "running as its unit was".to_owned(),
                "running as its unit is now".to_owned(),
            )
        };
        step.act_from(why, Action::Run(words(&["systemctl", "restart", units[0]])), before, after);
        record(&mut step);
    } else {
        step.say("up to date: the gateway runs, and updates daily");
    }
    let listen = desired.config["gateway"]["listen"].as_str().unwrap_or(":8080");
    let address =
        if listen.starts_with(':') { format!("127.0.0.1{listen}") } else { listen.to_owned() };
    let health = format!("http://{address}/__devbox/health");
    step.act(format!("check that it answers at {health}"), Action::Health(health));
    step
}

/// What devbox cannot do itself: DNS, what stands in front of DevRex, and the router. `devbox
/// doctor` checks each from outside.
fn outside(c: &Context, desired: &Desired) -> Step {
    let system = c.system;
    let mut step = Step::new(11, "From the internet");
    web(c, desired, &mut step);
    let port = desired.config["gateway"]["ssh_listen"]
        .as_str()
        .and_then(|listen| listen.rsplit_once(':').map(|(_, port)| port.to_owned()));
    let Some(port) = port else {
        step.say("SSH is turned off on this server: nothing to forward. `devbox up --ssh-port 2222` turns it on");
        return step;
    };
    let lan = super::inspect::lan_address(system);
    let public = super::inspect::public_address(system);
    // What was seen working is not left to anyone: once a connection from the
    // internet reached the gateway, the router's part is done.
    let reached = super::inspect::gateway_status(system, &desired.config)
        .as_ref()
        .and_then(crate::router::reached);
    if let Some(at) = reached {
        let zone = crate::zone::Zone::load(system);
        let now = system
            .now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0));
        step.say(format!(
            "ok, seen at {}: a connection from the internet reached the gateway's SSH, so the router forwards port 22 to it",
            zone.near(at / 1000, now)
        ));
        step.say(match (embedder(c), command(c)) {
            (Some(by), Some(command)) => format!(
                "{by}'s: the DNS record of {}, which `{command} up` sets and {by} keeps current",
                desired.ssh_host
            ),
            _ => format!("ok: {} leads here, as that connection shows", desired.ssh_host),
        });
        return step;
    }
    step.say(format!("left to you: {}", crate::router::reserve(lan.as_deref())));
    step.say(format!("left to you: {}", crate::router::forward(lan.as_deref(), &port)));
    // Under a program that embeds devbox (moi), the record is that program's to keep.
    step.say(match (embedder(c), command(c)) {
        (Some(by), Some(command)) => format!(
            "{by}'s: the DNS record of {}, which `{command} up` sets and {by} keeps current",
            desired.ssh_host
        ),
        _ => format!(
            "left to you: {}",
            super::inspect::record_words(&desired.ssh_host, public.as_deref())
        ),
    });
    step.say(crate::router::shared_address(public.as_deref()));
    step.owner = Some(crate::router::steps(lan.as_deref(), &port, public.as_deref()));
    step.say("the port counts as open once a connection from the internet reaches the gateway, which `devbox status` shows; `devbox doctor` checks both from outside, and `devbox ssh status` shows the host key your computers pin");
    step
}

/// The names DevRex and the editor are at, and what may stand in front of them.
fn web(c: &Context, desired: &Desired, step: &mut Step) {
    if let Some(by) = embedder(c) {
        step.say(format!(
            "{by}'s: the DNS records of {} and {}, their routes, and what stands in front of them",
            desired.devrex.host, desired.code_host
        ));
        return;
    }
    let hosts = [&desired.devrex.host, &desired.code_host];
    let missing: Vec<&String> = hosts
        .into_iter()
        .filter(|host| super::inspect::resolves(c.system, host).is_none())
        .collect();
    if missing.is_empty() {
        step.say(format!("ok: {} and {} resolve", hosts[0], hosts[1]));
    } else {
        let public = super::inspect::public_address(c.system);
        for host in missing {
            let words = super::inspect::web_record_words(host, public.as_deref());
            step.say(format!("left to you: {words}"));
        }
    }
    step.say(format!(
        "with Cloudflare Access in front: let https://{0}/api and https://{0}/demo past it (a Bypass policy for Everyone, for each path); DevRex signs you in there itself",
        desired.devrex.host
    ));
}

/// The release step, first of all: devbox installed on a host that has none.
fn release_step(c: &Context, host: &Host) -> Option<Step> {
    let tag = host.install.as_ref()?;
    let mut step = Step::new(0, "Release");
    step.act(
        format!(
            "+ install devbox {tag}: downloaded, checked against its SHA256SUMS (and its build attestations, where gh can), unpacked into {} and made current, with {} linked to it unless it is there, as install.sh does",
            c.paths.lib.join("releases").join(tag).display(),
            super::update::command_link(c.system).display()
        ),
        Action::InstallRelease(tag.clone()),
    );
    Some(step)
}

/// Whether `action` is done inside the VM, which then has to be awake.
fn in_the_vm(action: &Action) -> bool {
    matches!(
        action,
        Action::VmZone(_)
            | Action::Cleanup { .. }
            | Action::Trust { .. }
            | Action::Provision(_)
            | Action::Agents(_)
            | Action::Dotfiles(_)
            | Action::Metrics(_)
    )
}

/// A sleeping VM is woken only for a change that needs it, and the plan says so first.
fn wakes_the_vm(host: &Host, steps: [&Step; 4]) -> Option<String> {
    let asleep = host.instance.as_ref().is_some_and(|found| found.status != "Running");
    let inside: Vec<&str> = steps
        .iter()
        .flat_map(|step| step.actions.iter().zip(step.said.iter()))
        .filter(|(action, _)| in_the_vm(action))
        .map(|(_, said)| said.trim_start_matches(['+', '~', '-', ' ']))
        .collect();
    (asleep && !inside.is_empty()).then(|| {
        let what: Vec<&str> = inside
            .iter()
            .map(|said| said.split_once(':').map_or(*said, |(what, _)| what))
            .collect();
        format!("the devbox is asleep: applying this wakes it, to {}", what.join("; "))
    })
}

/// Works out the whole plan.
pub(crate) fn plan(c: &Context) -> Result<Plan, SetupError> {
    let (preflight, host) = preflight(c)?;
    let mut desired = desired(c, &host)?;
    reachable(c, &host, &desired)?;
    let user = gateway_user(c, &host);
    let (instance, created) = instance(c, &host, &desired)?;
    let (provision, dotfiles, vm_devbox) = inside(c, &host, &desired, created)?;
    if let Some(path) = vm_devbox {
        desired.config["vm"]["devbox"] = json!(path);
    }

    let mut config = Step::new(7, "Server config");
    let content = files::host_config(&desired.config) + &earlier::kept(c, &host.remembered);
    let devrex = desired.devrex.text();
    let what = format!("{} → {} ({})", desired.code_host, desired.instance, desired.address);
    let gateway = files::gateway_config(&desired.config);
    let ssh_host = files::ssh_host(&desired.config, command(c).as_deref());
    // The VM's host key is asked for while the plan is applied, and both files record it: they are
    // written then even when nothing else in them changes.
    let records_host_key =
        provision.actions.iter().any(|action| matches!(action, Action::Trust { .. }));
    for (path, content, what) in [
        (c.paths.config(), &content, what.as_str()),
        (c.paths.gateway_config(), &gateway, "what the gateway reads of it"),
        (c.paths.ssh_host_file(), &ssh_host, "the SSH host's name, for the gateway's SSH server"),
        (c.paths.devrex(), &devrex, "where DevRex and the editor are"),
    ] {
        // The two JSON files hold no host key: they are written only when what they say changes,
        // never in a run with nothing to change.
        let holds_host_key = path != c.paths.ssh_host_file() && path != c.paths.devrex();
        if records_host_key
            && holds_host_key
            && read(c.system, &path).as_deref() == Some(content.as_str())
        {
            config.act_from(
                format!("~ write the devbox's SSH host key into {}", path.display()),
                Action::Write {
                    path,
                    content: content.clone().into_bytes(),
                    mode: 0o644,
                    gateway: false,
                },
                "without the devbox's SSH host key",
                "with the devbox's SSH host key, which the gateway checks the devbox by",
            );
        } else {
            write_if_changed(c, &mut config, &path, content, what);
        }
    }
    seed(c, &host, &mut config);
    let earlier = earlier::step(c, &host.remembered);
    let service = gateway_service(c, &host, &desired, &gateway);
    let routing = routing(c, &host, &desired)?;
    let firewall = firewall(c, &host, &desired)?;
    let outside = outside(c, &desired);

    let health = format!("https://{}/api/v1/health", desired.devrex.host);
    let mut monitor = Step::new(12, "Monitors");
    match &c.options.kuma_monitor {
        Some(name) => monitor.say(format!(
            "left to you: point the Uptime Kuma monitor \"{name}\" at {health} (HTTP, accepted status 200-299, every 60 s) and resume it. A sleeping devbox is healthy."
        )),
        None => monitor.say(format!("the health URL for a monitor is {health}")),
    }
    match desired.config["monitor"]["updates_url"].as_str() {
        Some(_) => monitor.say("updates report to your Uptime Kuma push monitor"),
        None => monitor.say("left to you: an Uptime Kuma push monitor \"Devbox updates\" (heartbeat interval 26 h); pass its URL with --kuma-updates-url, and every update reports to it"),
    }
    let mut verify = Step::new(13, "Verify");
    verify.act(
        format!("ask {health} through the public path, as a browser would"),
        Action::Verify(health),
    );
    let mut provision = provision;
    if let Some(line) = wakes_the_vm(&host, [&instance, &provision, &dotfiles, &config]) {
        provision.lines.insert(0, line);
    }
    let repo_sync = !provision.lines.iter().any(|line| line == NO_TOKEN);
    let mut steps = vec![preflight];
    steps.extend(release_step(c, &host));
    steps.extend([user, instance, provision, dotfiles, config]);
    steps.extend(earlier);
    steps.extend([service, routing, firewall, outside, monitor, verify]);
    for (number, step) in (1..).zip(steps.iter_mut()) {
        step.number = number;
    }
    let first = host.existing.is_none();
    Ok(Plan { steps, desired, repo_sync, first })
}

#[cfg(test)]
mod seeded_tests {
    use super::seeded_name;

    #[test]
    fn a_key_let_in_at_setup_is_named_by_its_comment_or_by_where_it_came_from() {
        assert_eq!(seeded_name("ssh-ed25519 FAKEkeyFAKEkeyFAKEkey ada@laptop"), "ada@laptop");
        assert_eq!(seeded_name("ssh-ed25519 FAKEkey Ada's  MacBook Pro"), "Ada's MacBook Pro");
        assert_eq!(
            seeded_name("ssh-ed25519 FAKEkeyFAKEkeyFAKEkey"),
            "from ~/.ssh/authorized_keys: …yFAKEkey"
        );
        assert_eq!(seeded_name("ssh-rsa FAKE one paired 2026-01-01"), "one 2026-01-01");
    }
}
