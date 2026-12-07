//! Servers that exist only in memory, for the tests of `devbox up` and what follows it.

#![allow(clippy::must_use_candidate, clippy::missing_panics_doc)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex};

use devbox_core::fake::FakeSystem;
use devbox_core::system::{Output, System};

/// What the gateway's health endpoint answers when all is well.
pub const HEALTH_OK: &str = r#"{"v":1,"status":"ok","problems":[],"vm":"running","phase":"idle","checkedAt":1790000000000}"#;

/// What the checks inside a VM print when everything is as it should be.
pub const VM_FINE: &str = "code_server=active\ncontext_timer=active\ngateway_key=ssh-ed25519 AAAAFAKEGATEWAYUPSTREAMKEY\nhost_key=ssh-ed25519 AAAAFAKEVMHOSTKEY\nagent_claude=yes\nagent_codex=yes\nagent_opencode=yes\nlogin_claude=yes\ngithub=yes\ngit_author=yes\ndocker=yes\nbrowser=yes\nsync=2026-09-21T14:00:00Z\ncontext=2026-09-21T12:00:00Z\ndotfiles=0 0\n";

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
fn users(system: &FakeSystem) {
    let made = Arc::new(Mutex::new(false));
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
fn systemd(system: &FakeSystem) {
    let on = Arc::new(Mutex::new(BTreeSet::<String>::new()));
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

/// A server with Incus, devbox installed and the gateway's keys made, where `sudo devbox up`
/// is run by the user `dev`. Nothing else is there: no instance, no routes, no firewall devbox
/// knows.
pub fn host() -> FakeSystem {
    let system = FakeSystem::new();
    system.set_env("SUDO_USER", "dev");
    users(&system);
    systemd(&system);
    system.prints("chown", "");
    // Docker, with Dokploy's Traefik on its bridge network.
    docker(&system, "dokploy");
    // A release of devbox, as install.sh puts it.
    system.put("/usr/local/lib/devbox/current/devbox", "FAKE devbox binary");
    system.put("/usr/local/lib/devbox/current/devbox-gateway", "FAKE gateway binary");
    system
        .symlink(Path::new("releases/v2.0.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    system.program("getent", |command| {
        printed(&format!("203.0.113.7 {}\n", command.args.last().map_or_default(String::as_str)))
    });
    system.program("sh", |command| {
        let script = command.args.get(1).map_or_default(String::as_str);
        if script.starts_with("getent passwd dev") { printed("/home/dev\n") } else { None }
    });
    // ssh-keygen -l: the size, a fingerprint made from the key and its kind. Making a key works.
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
        } else if url.ends_with("/__devbox/health") {
            printed(HEALTH_OK)
        } else if url.ends_with("/__devbox/status") {
            printed(r#"{"v":1,"version":"3f9c2d1","phase":"idle","vm":"running","lastStop":{"at":1789990000000,"reason":"idle","mode":"stateful","ms":4200},"ssh":{"banned":1,"bans":2,"failures":14}}"#)
        } else if url == "-" {
            // A push to ntfy, whose request is on standard input.
            let config = String::from_utf8_lossy(command.stdin.as_deref().unwrap_or_default()).into_owned();
            config.contains("url = \"https://ntfy.sh/devbox-").then(|| printed("{}")).flatten()
        } else if url.ends_with("/releases?per_page=100") {
            // The newest first, as GitHub lists them: another kind of tag, a pre-release, a release.
            printed(r#"[{"tag_name": "ssh-v0.3.0"}, {"tag_name": "v1.3.0-rc.1", "prerelease": true}, {"tag_name": "v1.2.3"}, {"tag_name": "v1.2.2"}]"#)
        } else {
            None
        }
    });
    // From the internet, port 22 of the public address is the gateway (the router forwards it).
    system.prints("ssh-keyscan", "203.0.113.7 ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY\n");
    system.put(
        "/var/lib/devbox/gateway/ssh/upstream_ed25519_key.pub",
        "ssh-ed25519 AAAAFAKEGATEWAYUPSTREAMKEY devbox-gateway\n",
    );
    system.put(
        "/var/lib/devbox/gateway/ssh/host_ed25519_key.pub",
        "ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY devbox-gateway host key\n",
    );
    for key in ["upstream_ed25519_key", "host_ed25519_key"] {
        system.put(&format!("/var/lib/devbox/gateway/ssh/{key}"), "FAKE private key\n");
    }
    system.put(
        "/home/dev/.ssh/authorized_keys",
        "ssh-ed25519 FAKEkeyFAKEkeyFAKEkey dev@laptop\n# a comment\n",
    );
    system.put("/run/secrets/wake", "FAKE-wake-password\n");
    system.incus(|incus| {
        incus.inside = Some(Box::new(|command: &[String]| {
            let script = command.get(2).map_or_default(String::as_str);
            if script.starts_with("id -u 'dev'") {
                (0, "1000\n1000\n/home/dev\n".to_owned(), String::new())
            } else if script.starts_with("id -u") {
                (1, String::new(), "id: no such user\n".to_owned())
            } else if script.contains("ssh_host_ed25519_key.pub")
                && !script.contains("code_server=")
            {
                (0, "ssh-ed25519 AAAAFAKEVMHOSTKEY root@devbox\n".to_owned(), String::new())
            } else if script.contains("echo \"code_server=") {
                (0, VM_FINE.to_owned(), String::new())
            } else {
                (0, "done\n".to_owned(), String::new())
            }
        }));
    });
    system
}

/// The same server with Dokploy: its Traefik watches a directory of dynamic configuration.
pub fn dokploy() -> FakeSystem {
    let system = host();
    system.put("/etc/dokploy/traefik/dynamic/dokploy.yml", "http: {}\n");
    system
}
