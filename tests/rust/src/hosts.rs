//! Servers that exist only in memory, for the tests of `devbox up` and what follows it.

#![allow(clippy::must_use_candidate, clippy::missing_panics_doc)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex};

use devbox_core::fake::{FakeInstance, FakeSystem};
use devbox_core::system::{Output, System};

/// What the gateway's health endpoint answers when all is well.
pub const HEALTH_OK: &str = r#"{"v":1,"status":"ok","problems":[],"vm":"running","phase":"idle","checkedAt":1790000000000}"#;

/// What the checks inside a VM print when everything is as it should be.
pub const VM_FINE: &str = "code_server=active\ndevrexd=active\ncontext_timer=active\ngateway_key=ssh-ed25519 AAAAFAKEGATEWAYUPSTREAMKEY\nhost_key=ssh-ed25519 AAAAFAKEVMHOSTKEY\nagent_claude=yes\nversion_claude=2.1.332 (Claude Code)\nagent_codex=yes\nversion_codex=codex-cli 0.174.0\nagent_opencode=yes\nversion_opencode=1.4.2\nlogin_claude=yes\ngithub=yes\ngit_author=yes\ndocker=yes\nbrowser=yes\nsync=2026-09-21T14:00:00Z\ncontext=2026-09-21T12:00:00Z\ndotfiles_mirror=main main 0 0 0\nagent_rules=yes\ndevbox=devbox 1.1.0\n";

/// A program that succeeds and prints `text`.
#[allow(clippy::unnecessary_wraps)] // the shape a program handler answers in
pub fn printed(text: &str) -> Option<Output> {
    Some(Output { code: Some(0), stdout: text.as_bytes().to_vec(), ..Output::default() })
}

/// A program that fails with `code`, saying `stderr`.
pub fn failed(code: i32, stderr: &str) -> Option<Output> {
    Some(Output { code: Some(code), stderr: stderr.as_bytes().to_vec(), ..Output::default() })
}

/// `useradd`, `userdel` and `id` for the gateway's user, which is there once it is made.
fn users(system: &FakeSystem, there: bool) {
    let made = Arc::new(Mutex::new(there));
    for (program, there) in [("useradd", true), ("userdel", false)] {
        let made = Arc::clone(&made);
        system.program(program, move |_| {
            *made.lock().unwrap() = there;
            printed("")
        });
    }
    system.program("id", move |command| match command.args.as_slice() {
        [flag, user] if user == "devbox-gateway" && *made.lock().unwrap() => {
            printed(if flag == "-u" { "998\n" } else { "997\n" })
        }
        [_, user] if user == "devbox-gateway" => failed(1, "id: 'devbox-gateway': no such user\n"),
        _ => printed("0\n"),
    });
}

/// `systemctl`, which remembers what is enabled and running.
fn systemd(system: &FakeSystem, running: &[&str]) {
    let on =
        Arc::new(Mutex::new(running.iter().map(|&unit| unit.to_owned()).collect::<BTreeSet<_>>()));
    system.program("systemctl", move |command| {
        let args = &command.args;
        let units = args.iter().skip(1).filter(|arg| !arg.starts_with('-'));
        let mut on = on.lock().unwrap();
        match args.first().map(String::as_str) {
            Some("enable") => on.extend(units.cloned()),
            Some("disable") => units.for_each(|unit| {
                on.remove(unit);
            }),
            Some(ask @ ("is-enabled" | "is-active")) => {
                let (yes, no) = if ask == "is-active" {
                    ("active", "inactive")
                } else {
                    ("enabled", "disabled")
                };
                let lines: Vec<&str> =
                    units.clone().map(|unit| if on.contains(unit) { yes } else { no }).collect();
                let all = units.clone().all(|unit| on.contains(unit));
                let out = lines.join("\n") + "\n";
                return Some(Output {
                    code: Some(if all { 0 } else { 3 }),
                    stdout: out.into_bytes(),
                    ..Output::default()
                });
            }
            _ => {}
        }
        printed("")
    });
}

/// A release on GitHub: its two programs for amd64, and SHA256SUMS of them (of other bytes, when
/// `tampered`).
pub fn publish(system: &FakeSystem, tag: &'static str, tampered: bool) {
    let program = move |name: &str| format!("FAKE {name} {tag}\n");
    let mut sums = String::new();
    for name in ["devbox", "devbox-gateway"] {
        let content = if tampered && name == "devbox-gateway" {
            "other bytes".to_owned()
        } else {
            program(name)
        };
        let _ =
            writeln!(sums, "{}  {name}-linux-amd64", devbox_core::sha256::hex(content.as_bytes()));
    }
    sums.push_str("0000  devbox-vm-linux-amd64.tar.gz\n");
    system.program("curl", move |command| {
        let url = command.args.last()?.clone();
        let file = url.strip_prefix(&format!(
            "https://github.com/prabhask5/devbox/releases/download/{tag}/"
        ))?;
        match file {
            "SHA256SUMS" => printed(&sums),
            "devbox-linux-amd64" => printed(&program("devbox")),
            "devbox-gateway-linux-amd64" => printed(&program("devbox-gateway")),
            _ => failed(22, "curl: (22) The requested URL returned error: 404"),
        }
    });
}

/// Docker on a host as recorded in `tests/fixtures/docker/<host>/`: `docker ps -q`, `docker
/// inspect` and `docker network inspect`, as JSON or with the format `docker_network` asks for.
/// What is not there fails as Docker fails; other commands are left to other handlers.
pub fn docker(system: &FakeSystem, host: &str) {
    let fixture = |name: &str| -> Vec<serde_json::Value> {
        serde_json::from_str(&crate::read(&format!("tests/fixtures/docker/{host}/{name}"))).unwrap()
    };
    let (containers, networks) = (fixture("containers.json"), fixture("networks.json"));
    let field =
        |value: &serde_json::Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    system.program("docker", move |command| {
        let args: Vec<&str> = command.args.iter().map(String::as_str).collect();
        let pick = |all: &[serde_json::Value], key: &str, names: &[&str]| {
            names
                .iter()
                .map(|name| all.iter().find(|value| field(value, key) == *name).cloned())
                .collect::<Option<Vec<_>>>()
        };
        let missing = || failed(1, "Error response from daemon: No such object\n");
        match args.as_slice() {
            ["ps", "-q", "--no-trunc"] => printed(
                &containers.iter().map(|value| field(value, "Id") + "\n").collect::<String>(),
            ),
            ["inspect", ids @ ..] => pick(&containers, "Id", ids)
                .map_or_else(missing, |found| printed(&serde_json::to_string(&found).unwrap())),
            ["network", "inspect", name, "--format", _] => pick(&networks, "Name", &[name])
                .map_or_else(missing, |found| {
                    let configs =
                        found[0]["IPAM"]["Config"].as_array().cloned().unwrap_or_default();
                    let mut out = String::new();
                    for config in &configs {
                        out += &field(config, "Subnet");
                        out += " ";
                        out += &field(config, "Gateway");
                        out += "\n";
                    }
                    printed(&out)
                }),
            ["network", "inspect", names @ ..] => pick(&networks, "Name", names)
                .map_or_else(missing, |found| printed(&serde_json::to_string(&found).unwrap())),
            _ => None,
        }
    });
}

/// The `SHA256SUMS` beside the release in use, of the two programs that are there, as install.sh
/// and `devbox update` keep it: `up` sends the VM only a devbox that matches it.
pub fn sums(system: &FakeSystem) {
    let mut sums = String::new();
    for name in ["devbox", "devbox-gateway"] {
        let program = system.text(&format!("/usr/local/lib/devbox/current/{name}"));
        let sum = devbox_core::sha256::hex(program.unwrap_or_default().as_bytes());
        let _ = writeln!(sums, "{sum}  {name}-linux-amd64");
    }
    system.put("/usr/local/lib/devbox/current/SHA256SUMS", sums);
}

/// A server with Incus, devbox installed and the gateway's keys made, where `sudo devbox up`
/// is run by the user `dev`. Nothing else is there: no instance, no routes, no firewall devbox
/// knows.
pub fn host() -> FakeSystem {
    let system = FakeSystem::new();
    system.set_env("SUDO_USER", "dev");
    users(&system, false);
    systemd(&system, &[]);
    system.prints("chown", "");
    // Docker, with Dokploy's Traefik on its bridge network.
    docker(&system, "dokploy");
    // A release of devbox, as install.sh puts it.
    system.put("/usr/local/lib/devbox/current/devbox", "FAKE devbox binary");
    system.put("/usr/local/lib/devbox/current/devbox-gateway", "FAKE gateway binary");
    system
        .symlink(Path::new("releases/v1.1.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    sums(&system);
    system.prints("uname", "x86_64\n");
    system.program("getent", |command| {
        printed(&format!("203.0.113.7 {}\n", command.args.last().map_or_default(String::as_str)))
    });
    system.program("sh", |command| {
        let script = command.args.get(1).map_or_default(String::as_str);
        if script.starts_with("getent passwd dev") { printed("/home/dev\n") } else { None }
    });
    // ssh-keygen -l: the size, a fingerprint made from the key and its kind. Making a key works, and leaves
    // its files (`FakeSystem`).
    system.program("ssh-keygen", |command| {
        if command.args.iter().any(|arg| arg == "-t") {
            return printed("");
        }
        let line =
            String::from_utf8_lossy(command.stdin.as_deref().unwrap_or_default()).into_owned();
        let mut words = line.split_whitespace();
        let (kind, blob) = (words.next()?, words.next()?);
        if !blob.starts_with("AAAA") {
            return Some(Output { code: Some(255), ..Output::default() });
        }
        let (bits, name) = match kind {
            "ssh-rsa" if blob.contains("SHORT") => (2048, "RSA"),
            "ssh-rsa" => (4096, "RSA"),
            "ssh-ed25519" => (256, "ED25519"),
            _ => (256, "ECDSA"),
        };
        printed(&format!("{bits} SHA256:{} no comment ({name})\n", blob.trim_start_matches("AAAA")))
    });
    system.program("curl", |command| {
        let url = command.args.last().map_or_default(String::as_str);
        if url == "https://api.ipify.org" {
            printed("203.0.113.7")
        } else if url.ends_with("/__devbox/health") || url.ends_with("/api/v1/health") {
            printed(HEALTH_OK)
        } else if url.ends_with("/__devbox/status") {
            let reached = REACHED_FROM_OUTSIDE.with(std::cell::Cell::get);
            let reached = if reached > 0 { format!(r#","reachedFromOutside":{reached}"#) } else { String::new() };
            printed(&format!(r#"{{"v":1,"version":"3f9c2d1","phase":"idle","vm":"running","idle":{{"gatewayIdleMs":240000,"idleMs":0,"limitMs":900000,"vmBusy":["claude on pts/3","node vite"],"vmIdleMs":0}},"lastStop":{{"at":1789990000000,"reason":"idle","mode":"stateful","ms":4200}},"ssh":{{"banned":1,"bans":2,"failures":14,"yoursBans":0{reached}}}}}"#))
        } else if url == "-" {
            // DevRex's API, asked at its own name, the address on standard input.
            let config = String::from_utf8_lossy(command.stdin.as_deref().unwrap_or_default()).into_owned();
            if !config.contains("header = \"Host: dev.") {
                None
            } else if config.contains("/api/v1/me\"") {
                let gate = if NO_PASSKEY.with(std::cell::Cell::get) { "setup" } else { "out" };
                printed(&format!(r#"{{"gate":{{"is":"{gate}"}},"signedIn":false}}"#))
            } else if config.contains("/api/v1/auth/link/") {
                // What became of the link, one answer after the other; then the last one again.
                let state = LINK.with_borrow_mut(|link| if link.len() > 1 { link.remove(0) } else { link.first().copied().unwrap_or("gone") });
                if state == "used" {
                    NO_PASSKEY.set(false);
                }
                printed(&format!(r#"{{"state":"{state}"}}"#))
            } else {
                None
            }
        } else if url.ends_with("/releases?per_page=100") {
            // The newest first, as GitHub lists them: another kind of tag, a pre-release, a release.
            printed(r#"[{"tag_name": "ssh-v0.3.0"}, {"tag_name": "v1.3.0-rc.1", "prerelease": true}, {"tag_name": "v1.2.3"}, {"tag_name": "v1.2.2"}]"#)
        } else {
            None
        }
    });
    // Its route to the internet leaves from its address on the home network.
    system.prints("ip", "1.1.1.1 via 192.168.1.1 dev eth0 src 192.168.1.20 uid 0\n    cache\n");
    // From the internet, port 22 of the public address is the gateway (the router forwards it).
    system.prints("ssh-keyscan", "203.0.113.7 ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY\n");
    system.put(
        "/home/dev/.ssh/authorized_keys",
        "ssh-ed25519 FAKEkeyFAKEkeyFAKEkey dev@laptop\n# a comment\n",
    );
    system.incus(|incus| incus.inside = Some(Box::new(inside)));
    system
}

/// What programs run inside the VM of [`host`] answer.
/// What the VM answers when a test says nothing else: the user's ids, its host key, every
/// check fine.
#[must_use]
pub fn inside(command: &[String]) -> (i64, String, String) {
    let script = command.get(2).map_or_default(String::as_str);
    if script.starts_with("id -u 'dev'") {
        (0, "1000\n1000\n/home/dev\n".to_owned(), String::new())
    } else if script.starts_with("id -u") {
        (1, String::new(), "id: no such user\n".to_owned())
    } else if script.contains("ssh_host_ed25519_key.pub") && !script.contains("code_server=") {
        (0, "ssh-ed25519 AAAAFAKEVMHOSTKEY root@devbox\n".to_owned(), String::new())
    } else if script.contains("echo \"code_server=") {
        (0, VM_FINE.to_owned(), String::new())
    } else {
        (0, "done\n".to_owned(), String::new())
    }
}

/// A hub's public key: 32 bytes of 7 as an ed25519 key, and another of 8.
pub const HUB_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";
/// See [`HUB_KEY`].
pub const OTHER_HUB_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI";

/// The metrics agent in the pretend VM: what is there, and how the next install goes.
#[derive(Clone, Debug, Default)]
pub struct Agent {
    /// What else has the agent's port, as the script says it: `<unit> <program> <pid> [<timer>]`.
    pub taken: Option<&'static str>,
    /// GitHub cannot be reached.
    pub no_download: bool,
    /// The agent starts and does not answer.
    pub silent: bool,
    /// devbox's unit is there, with this key in its environment.
    pub key: Option<String>,
    /// The version that is installed.
    pub version: Option<String>,
    /// Whether the service runs.
    pub active: bool,
    /// How the script was called: `on`, `off`, `state`, `free`.
    pub calls: Vec<String>,
    /// What `free` was given: `<unit or -> <pid> <timer or ->`.
    pub freed: Option<String>,
}

/// Gives the VM of `system` a stand-in for `vm/metrics/metrics.sh`, which answers as the script
/// does; everything else in the VM answers as before.
pub fn agent(system: &FakeSystem, agent: Agent) -> Arc<Mutex<Agent>> {
    let agent = Arc::new(Mutex::new(agent));
    let state = Arc::clone(&agent);
    let program = move |command: &[String]| {
        let script = command.get(2).map_or_default(String::as_str);
        if !script.starts_with("#!/bin/sh\n# devbox's metrics agent in the VM") {
            return inside(command);
        }
        let mut agent = state.lock().unwrap();
        let verb = command.get(4).map_or_default(String::as_str).to_owned();
        agent.calls.push(verb.clone());
        let taken = agent.taken.unwrap_or_default();
        match verb.as_str() {
            "on" if agent.taken.is_some() => (3, format!("taken={taken}\n"), String::new()),
            "on" => {
                assert_eq!(command.len(), 11, "on <kind> <key> <version> <sha> <sha> <unit>");
                assert!(command[10].starts_with("# devbox's metrics agent"), "the unit");
                agent.key = Some(format!("{} {}", command[5], command[6]));
                if agent.no_download && agent.version.is_none() {
                    let why = "curl: (6) Could not resolve host: github.com\n";
                    return (4, "version=\n".to_owned(), why.to_owned());
                }
                agent.version.get_or_insert_with(|| command[7].clone());
                let version = agent.version.clone().unwrap_or_default();
                agent.active = true;
                if agent.silent {
                    (5, format!("version={version}\nbanner=\n"), String::new())
                } else {
                    let said = format!("version={version}\nbanner=SSH-2.0-beszel_{version}\n");
                    (0, said, String::new())
                }
            }
            "free" => {
                assert_eq!(command.len(), 8, "free <unit> <pid> <timer>");
                agent.freed = Some(command[5..8].join(" "));
                agent.taken = None;
                (0, "freed=yes\n".to_owned(), String::new())
            }
            "off" => {
                (agent.key, agent.version, agent.active) = (None, None, false);
                (0, "removed=yes\n".to_owned(), String::new())
            }
            "state" if agent.key.is_none() => {
                (0, format!("unit=no\ntaken={taken}\n"), String::new())
            }
            "state" => {
                let version = agent.version.clone().unwrap_or_default();
                let active = if agent.active { "active" } else { "inactive" };
                let banner = if agent.active && !agent.silent {
                    format!("SSH-2.0-beszel_{version}")
                } else {
                    String::new()
                };
                let said = format!(
                    "unit=yes\nactive={active}\nversion={version}\nbanner={banner}\ntaken={taken}\n"
                );
                (0, said, String::new())
            }
            other => (2, String::new(), format!("usage: metrics … (got {other})\n")),
        }
    };
    system.incus(|incus| incus.inside = Some(Box::new(program)));
    agent
}

thread_local! {
    /// When the gateway's status says a connection from the internet reached it (Unix ms; 0: never),
    /// for the test on this thread.
    pub static REACHED_FROM_OUTSIDE: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    /// Whether nobody can sign in to DevRex yet.
    pub static NO_PASSKEY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What the gateway says of the link of `devbox passkey`, in the order it is asked.
    pub static LINK: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The same server with Dokploy: its Traefik's static configuration names the directory of
/// dynamic configuration that it watches.
pub fn dokploy() -> FakeSystem {
    let system = host();
    system.put(
        "/etc/dokploy/traefik/traefik.yml",
        "providers:\n  file:\n    directory: /etc/dokploy/traefik/dynamic\n    watch: true\n",
    );
    system.put("/etc/dokploy/traefik/dynamic/dokploy.yml", "http: {}\n");
    system
}

/// A VM somebody made by hand, as there was one on the host before devbox: running, started with
/// the host, at the address devbox would give its own.
pub fn hand_made() -> FakeInstance {
    FakeInstance::stopped()
        .running()
        .config("limits.cpu", "3")
        .config("limits.memory", "5GiB")
        .config("boot.autostart", "true")
        .device(
            "eth0",
            &[
                ("ipv4.address", "10.77.0.10"),
                ("name", "eth0"),
                ("network", "incusbr0"),
                ("type", "nic"),
            ],
        )
        .device("root", &[("path", "/"), ("pool", "default"), ("size", "60GiB"), ("type", "disk")])
}

/// Dokploy's server with an instance called devbox on it that devbox did not make.
pub fn stranger() -> FakeSystem {
    let system = dokploy();
    system.incus(|incus| {
        incus.instances.insert("devbox".to_owned(), hand_made());
    });
    system
}

/// moi on a host it manages, as devbox asks it about the firewall.
pub fn moi(system: &FakeSystem) {
    system.program("moi", |command| match command.args.as_slice() {
        [firewall, status] if firewall == "firewall" && status == "status" => {
            printed("v4: in sync\n")
        }
        [firewall, apply] if firewall == "firewall" && apply == "apply" => printed("applied\n"),
        _ => None,
    });
}

/// The server as release v1.0.0 left it (`tests/fixtures/hosts/v1.0.0/`): set up, with the VM
/// that release created. moi manages the firewall. The VM is asleep, as it is when the daily
/// update runs.
pub fn v1_0_0() -> FakeSystem {
    let system = dokploy();
    users(&system, true);
    systemd(&system, &["devbox-gateway.service", "devbox-update.timer"]);
    moi(&system);
    let state: serde_json::Value =
        serde_json::from_str(&crate::read("tests/fixtures/hosts/v1.0.0/state.json")).unwrap();
    for (path, file) in state["files"].as_object().unwrap() {
        system.put(path, file["text"].as_str().unwrap());
        system.set_mode_of(path, u32::from_str_radix(file["mode"].as_str().unwrap(), 8).unwrap());
        let id = |at: usize| u32::try_from(file["owner"][at].as_u64().unwrap()).unwrap();
        system.set_owner_of(path, (id(0), id(1)));
    }
    // The gateway's directories are its own, as `up` made them (the recording holds files only).
    for dir in ["/var/lib/devbox/gateway", "/var/lib/devbox/gateway/ssh"] {
        system.set_owner(Path::new(dir), 998, 997).unwrap();
    }
    system
        .symlink(Path::new("releases/v1.0.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
    let mut vm = FakeInstance::stopped();
    vm.stateful = true;
    let recorded = &state["instance"];
    for (key, value) in recorded["config"].as_object().unwrap() {
        vm.config.insert(key.clone(), text(value));
    }
    for (name, device) in recorded["devices"].as_object().unwrap() {
        let device = device.as_object().unwrap();
        vm.devices.insert(name.clone(), device.iter().map(|(k, v)| (k.clone(), text(v))).collect());
    }
    system.incus(|incus| {
        incus.instances.insert("devbox".to_owned(), vm);
    });
    system
}
