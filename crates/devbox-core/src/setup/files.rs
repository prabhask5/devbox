//! The text of the files `devbox up` writes on the host — the host config, the Traefik routes,
//! the firewall rules — and how existing ones are read and changed. Pure functions: nothing
//! here touches the machine.

use std::fmt::Write as _;

use serde_json::Value;

use super::Paths;
use crate::firewall::Allow;
use crate::system::System;

/// The comment that marks devbox's firewall rules, in every manager's format.
pub(crate) const RULE_COMMENT: &str = "devbox: gateway";

/// A config as TOML: the top-level values, then one table per object. `config` is the resolved
/// file as JSON, so every setting is written out and nothing depends on a default.
#[must_use]
pub fn host_config(config: &Value) -> String {
    let scalar = |value: &Value| match value {
        Value::String(text) => format!("{text:?}"),
        other => other.to_string(),
    };
    let mut out = "# Written by `devbox up`. The gateway picks up changes to this file by itself;\n# run `devbox up` again after changing what it set up (hosts, the VM's address, routing).\n".to_owned();
    let Some(top) = config.as_object() else { return out };
    for (key, value) in top.iter().filter(|(_, value)| !value.is_object()) {
        let _ = writeln!(out, "{key} = {}", scalar(value));
    }
    for (name, table) in top {
        let Some(table) = table.as_object() else { continue };
        let _ = writeln!(out, "\n[{name}]");
        for (key, value) in table {
            let _ = writeln!(out, "{key} = {}", scalar(value));
        }
    }
    out
}

/// `ssh-host.json`, from the resolved host config: the SSH host's public name, which the
/// gateway's SSH server puts in what it tells a refused client, and resolves to the house's own
/// address (never banned). A file of its own, so that `gateway.toml` keeps the keys an older
/// release reads. Under a program that embeds devbox, also how the user types devbox's commands
/// (`command`), which the gateway names in what it tells a person; absent, it says `devbox`.
#[must_use]
pub fn ssh_host(config: &Value, command: Option<&str>) -> String {
    let mut file = serde_json::json!({"v": 1, "host": config["hosts"]["ssh"]});
    if let Some(command) = command.filter(|command| *command != "devbox") {
        file["command"] = Value::from(command);
    }
    format!("{file}\n")
}

/// The program that embeds devbox on this host, as `up` recorded it in `ssh-host.json`
/// (`moi devbox` → `moi`); `None` for devbox itself.
#[must_use]
pub fn embedder(system: &dyn System, paths: &Paths) -> Option<String> {
    let file: Value = serde_json::from_str(&super::read(system, &paths.ssh_host_file())?).ok()?;
    let command = file["command"].as_str()?;
    command.split_whitespace().next().filter(|first| *first != "devbox").map(str::to_owned)
}

/// The gateway's config (`gateway.toml`), from the resolved host config: the part of it the
/// gateway reads, every setting written out.
#[must_use]
pub(crate) fn gateway_config(config: &Value) -> String {
    let at = |table: &str, key: &str| config[table][key].clone();
    let mut http = serde_json::Map::new();
    http.insert("listen".to_owned(), at("gateway", "listen"));
    if let Some(code) = config["hosts"]["code"].as_str() {
        http.insert("host".to_owned(), Value::from(code));
    }
    let mut gateway = serde_json::json!({
        "version": 1,
        "instance": config["instance"],
        "user": config["provision"]["user"].as_str().unwrap_or("dev"),
        "vm": config["vm"],
        "http": http,
        "ssh": {"listen": at("gateway", "ssh_listen"), "wake_timeout": "180s"},
        "sleep": config["sleep"],
        "wake": {"sync_wait": at("gateway", "sync_wait")},
    });
    // Where the VM's maintenance is reported, the monitor `devbox update` reports to.
    if let Some(url) = config["monitor"]["updates_url"].as_str() {
        gateway["monitor"] = serde_json::json!({"updates_url": url});
    }
    // The host's own shell, for the SSH user `host`: absent while it is off.
    if config["host_shell"].is_object() {
        gateway["host_shell"] = config["host_shell"].clone();
    }
    host_config(&gateway).replacen(
        "# Written by `devbox up`. The gateway picks up changes to this file by itself;\n# run `devbox up` again after changing what it set up (hosts, the VM's address, routing).\n",
        "# Written by `devbox up` from devbox.toml. The gateway picks up changes to this file by\n# itself, except to the listen addresses, which take a restart of devbox-gateway.service.\n",
        1,
    )
}

/// How an existing Traefik router for a host is set up: what a new router for the same host
/// must keep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RouterSettings {
    /// The entry points, as listed.
    pub entry_points: Vec<String>,
    /// The `tls:` setting as written: `{}` or the lines of its block, without indentation.
    pub tls: Vec<String>,
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Finds, in a Traefik dynamic file, the router whose rule names `host`, and reads its entry
/// points and TLS settings. The file is read by its indentation, which is all that is needed
/// of YAML here.
#[must_use]
pub(crate) fn existing_router(yaml: &str, host: &str) -> Option<RouterSettings> {
    let lines: Vec<&str> = yaml.lines().collect();
    let rule = lines.iter().position(|line| {
        let line = line.trim_start();
        line.starts_with("rule:")
            && (line.contains(&format!("`{host}`"))
                || line.contains(&format!("\"{host}\""))
                || line.contains(&format!("'{host}'")))
    })?;
    let depth = indent_of(lines[rule]);
    // The router's block: the lines around the rule that are indented at least as far.
    let inside = |line: &str| line.trim().is_empty() || indent_of(line) >= depth;
    let start = rule - lines[..rule].iter().rev().take_while(|line| inside(line)).count();
    let end = rule + lines[rule..].iter().take_while(|line| inside(line)).count();
    let block = &lines[start..end];
    let mut settings = RouterSettings { entry_points: Vec::new(), tls: Vec::new() };
    let mut at = 0;
    while at < block.len() {
        let line = block[at];
        let own = indent_of(line) == depth;
        let nested = |from: usize| -> Vec<&str> {
            block[from..]
                .iter()
                .take_while(|line| line.trim().is_empty() || indent_of(line) > depth)
                .copied()
                .collect()
        };
        if own && let Some(value) = line.trim().strip_prefix("entryPoints:") {
            let inline = value.trim().trim_start_matches('[').trim_end_matches(']');
            settings.entry_points = inline
                .split(',')
                .map(|name| name.trim().trim_matches(['"', '\'']).to_owned())
                .filter(|name| !name.is_empty())
                .collect();
            for item in nested(at + 1) {
                settings.entry_points.extend(
                    item.trim()
                        .strip_prefix("- ")
                        .map(|name| name.trim().trim_matches(['"', '\'']).to_owned()),
                );
            }
        } else if own && let Some(value) = line.trim().strip_prefix("tls:") {
            let below = nested(at + 1);
            let shallowest = below
                .iter()
                .filter(|line| !line.trim().is_empty())
                .map(|line| indent_of(line))
                .min()
                .unwrap_or(0);
            settings.tls = if value.trim().is_empty() {
                below
                    .iter()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| line[shallowest..].trim_end().to_owned())
                    .collect()
            } else {
                vec![value.trim().to_owned()]
            };
        }
        at += 1;
    }
    Some(settings)
}

/// How the routing file `up` writes begins, which is how one devbox wrote is known.
pub(crate) const ROUTES_MARK: &str = "# Written by `devbox up`";

/// The Traefik dynamic file that routes the editor's host to the gateway. SSH does not go
/// through Traefik: it reaches the gateway's own port.
#[must_use]
pub(crate) fn traefik_routes(
    code_host: &str,
    service_url: &str,
    settings: &RouterSettings,
) -> String {
    let mut out =
        format!("{ROUTES_MARK}: the editor, through the devbox gateway.\nhttp:\n  routers:\n");
    let _ = writeln!(out, "    devbox-code:\n      rule: Host(`{code_host}`)\n      entryPoints:");
    for entry_point in &settings.entry_points {
        let _ = writeln!(out, "        - {entry_point}");
    }
    out.push_str("      service: devbox-gateway\n");
    match settings.tls.as_slice() {
        [inline] if inline.starts_with('{') => {
            let _ = writeln!(out, "      tls: {inline}");
        }
        block => {
            out.push_str("      tls:\n");
            for line in block {
                let _ = writeln!(out, "        {line}");
            }
        }
    }
    let _ = writeln!(
        out,
        "  services:\n    devbox-gateway:\n      loadBalancer:\n        servers:\n          - url: {service_url}"
    );
    out
}

/// Whether a line of a rules file is devbox's.
#[must_use]
pub(crate) fn is_ours(line: &str) -> bool {
    line.contains(RULE_COMMENT)
}

/// One of devbox's rules in iptables-restore's format.
#[must_use]
pub(crate) fn iptables_line(allow: &Allow) -> String {
    let mut line = "-A INPUT".to_owned();
    if let Some(source) = &allow.source {
        let _ = write!(line, " -s {source}");
    }
    if let Some(address) = &allow.address {
        let _ = write!(line, " -d {address}/32");
    }
    let _ = write!(
        line,
        " -p tcp -m tcp --dport {} -m comment --comment \"{RULE_COMMENT}\" -j ACCEPT",
        allow.port
    );
    line
}

/// An iptables-restore rules file with devbox's rules in it, and no other of devbox's: they
/// go in front of the first rule of `INPUT` in the `filter` table, so that they come before its
/// drops. Everything else is kept as it is, byte for byte.
#[must_use]
pub(crate) fn iptables_rules(existing: &str, allow: &[Allow]) -> String {
    let mut lines: Vec<String> =
        existing.lines().filter(|line| !is_ours(line)).map(str::to_owned).collect();
    let rules = allow.iter().map(iptables_line);
    match lines.iter().position(|line| line.trim() == "*filter") {
        Some(filter) => {
            let end = lines[filter..]
                .iter()
                .position(|line| line.trim() == "COMMIT")
                .map_or(lines.len(), |at| filter + at);
            let at = lines[filter..end]
                .iter()
                .position(|line| line.starts_with("-A INPUT "))
                .map_or(end, |at| filter + at);
            lines.splice(at..at, rules);
        }
        None if allow.is_empty() => {}
        None => {
            lines.push("*filter".to_owned());
            lines.extend(rules);
            lines.push("COMMIT".to_owned());
        }
    }
    if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" }
}

/// devbox's own nftables table: an input chain that accepts what devbox lets in. A ruleset that
/// drops this traffic in another chain still drops it (nftables asks every chain), which
/// `devbox doctor` notices from outside.
#[must_use]
pub(crate) fn nftables_table(allow: &[Allow]) -> String {
    let mut rules = String::new();
    for allow in allow {
        rules.push_str("\t\t");
        if let Some(source) = &allow.source {
            let _ = write!(rules, "ip saddr {source} ");
        }
        if let Some(address) = &allow.address {
            let _ = write!(rules, "ip daddr {address} ");
        }
        let _ = writeln!(rules, "tcp dport {} accept comment \"{RULE_COMMENT}\"", allow.port);
    }
    format!(
        "# Written by `devbox up`.\ntable inet devbox\ndelete table inet devbox\ntable inet devbox {{\n\tchain input {{\n\t\ttype filter hook input priority filter - 1; policy accept;\n{rules}\t}}\n}}\n"
    )
}

/// One of devbox's rules as ufw's arguments, in the form `ufw show added` prints them back
/// (checked against ufw on Ubuntu 24.04): `allow 2222/tcp …` for a port open to anyone,
/// `allow from … to … port … proto tcp …` for the rest.
#[must_use]
pub(crate) fn ufw_args(allow: &Allow) -> Vec<String> {
    let mut args = vec!["allow".to_owned()];
    if allow.source.is_none() && allow.address.is_none() {
        args.push(format!("{}/tcp", allow.port));
    } else {
        for word in [
            "from",
            allow.source.as_deref().unwrap_or("any"),
            "to",
            allow.address.as_deref().unwrap_or("any"),
            "port",
            &allow.port.to_string(),
            "proto",
            "tcp",
        ] {
            args.push(word.to_owned());
        }
    }
    args.extend(["comment".to_owned(), RULE_COMMENT.to_owned()]);
    args
}

/// A line of `ufw show added` as arguments: `ufw` and the quotes around the comment taken off.
#[must_use]
pub(crate) fn ufw_parse(line: &str) -> Option<Vec<String>> {
    let rest = line.trim().strip_prefix("ufw ")?;
    let (head, comment) = match rest.split_once(" comment ") {
        Some((head, comment)) => (head, Some(comment.trim().trim_matches('\''))),
        None => (rest, None),
    };
    let mut args: Vec<String> = head.split_whitespace().map(str::to_owned).collect();
    if let Some(comment) = comment {
        args.extend(["comment".to_owned(), comment.to_owned()]);
    }
    Some(args)
}

/// The ntfy settings file, which the gateway and the VM's alerts read.
#[must_use]
pub(crate) fn ntfy_file(url: &str, topic: &str, token: Option<&str>) -> String {
    let mut out = format!(
        "# Written by `devbox up`: where pushes to your phone go. `devbox ntfy show` says how to\n# subscribe. On a public server the topic is the secret: keep this file private.\nversion = 1\nurl = {url:?}\ntopic = {topic:?}\n"
    );
    if let Some(token) = token {
        let _ = writeln!(out, "token = {token:?}");
    }
    out
}

/// A size like `5GiB` plus one gibibyte: what a VM with that much memory needs to save its
/// state. `None` when the size is not in whole GiB or MiB.
#[must_use]
pub(crate) fn state_size(memory: &str) -> Option<String> {
    if let Some(gib) = memory.strip_suffix("GiB").and_then(|n| n.parse::<u64>().ok()) {
        return Some(format!("{}GiB", gib + 1));
    }
    let mib = memory.strip_suffix("MiB").and_then(|n| n.parse::<u64>().ok())?;
    Some(format!("{}GiB", mib.div_ceil(1024) + 1))
}

/// The `size.state` a VM's root disk needs: room for its memory ([`state_size`]), and on a btrfs
/// pool at least twice the disk. Incus limits the VM to `size` plus `size.state` there, and btrfs
/// counts a block that was written again twice for a while, so a smaller limit is reached by a
/// disk that is not full: its writes fail and the VM's file system turns read-only.
///
/// `disk` is the root disk's `size`; without one Incus makes a VM's disk 10GiB.
#[must_use]
pub(crate) fn reserved_size(
    memory: &str,
    disk: Option<&str>,
    driver: Option<&str>,
) -> Option<String> {
    let state = state_size(memory)?;
    if driver != Some("btrfs") {
        return Some(state);
    }
    let twice = gib(disk.unwrap_or("10GiB")).map_or(0, |disk| disk.saturating_mul(2));
    Some(if gib(&state)? >= twice { state } else { format!("{twice}GiB") })
}

/// A size in GiB as a number, for comparing; `None` when it is not in GiB or MiB.
#[must_use]
pub fn gib(size: &str) -> Option<u64> {
    size.strip_suffix("GiB").and_then(|n| n.parse().ok()).or_else(|| {
        size.strip_suffix("MiB").and_then(|n| n.parse::<u64>().ok()).map(|mib| mib.div_ceil(1024))
    })
}

/// The address a new VM gets on a bridge whose own address is `bridge` (`10.77.0.1/24`): the
/// tenth of its network.
#[must_use]
pub(crate) fn vm_address(bridge: &str) -> Option<String> {
    let (address, _prefix) = bridge.split_once('/')?;
    let (network, _host) = address.rsplit_once('.')?;
    Some(format!("{network}.10"))
}

/// A cheap fingerprint of what was installed, to tell whether it has to be installed again
/// (64-bit FNV-1a; not a secret and not a checksum against tampering).
#[must_use]
pub fn fingerprint(parts: &[&[u8]]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.iter().chain(&[0xff]) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_host_config_is_written_out_in_full() {
        let config = json!({"version": 1, "domain": "example.com", "hosts": {"code": "code.example.com"}, "vm": {"address": "10.77.0.10", "code_port": 8080}, "sleep": {"idle": "15m"}});
        let text = host_config(&config);
        assert!(text.ends_with("domain = \"example.com\"\nversion = 1\n\n[hosts]\ncode = \"code.example.com\"\n\n[sleep]\nidle = \"15m\"\n\n[vm]\naddress = \"10.77.0.10\"\ncode_port = 8080\n"), "{text}");
    }

    const BEFORE: &str = "http:\n  routers:\n    other:\n      rule: Host(`blog.example.com`)\n      entryPoints: [web]\n      service: blog\n    code:\n      rule: Host(`code.example.com`)\n      entryPoints:\n        - websecure\n      service: code\n      tls:\n        certResolver: letsencrypt\n        domains:\n          - main: example.com\n  services:\n    code:\n      loadBalancer:\n        servers:\n          - url: http://10.77.0.10:8080\n";

    #[test]
    fn an_existing_routers_entry_points_and_tls_are_found() {
        let found = existing_router(BEFORE, "code.example.com").unwrap();
        assert_eq!(found.entry_points, ["websecure"]);
        assert_eq!(found.tls, ["certResolver: letsencrypt", "domains:", "  - main: example.com"]);
        let other = existing_router(BEFORE, "blog.example.com").unwrap();
        assert_eq!((other.entry_points, other.tls), (vec!["web".to_owned()], Vec::<String>::new()));
        assert_eq!(existing_router(BEFORE, "example.com"), None);
        let inline = existing_router("http:\n  routers:\n    code:\n      tls: {}\n      entryPoints: [\"websecure\", 'internal']\n      rule: \"Host(`code.example.com`)\"\n", "code.example.com").unwrap();
        assert_eq!(
            (inline.entry_points, inline.tls),
            (vec!["websecure".to_owned(), "internal".to_owned()], vec!["{}".to_owned()])
        );
    }

    #[test]
    fn the_routes_keep_the_tls_settings_they_are_given() {
        let simple = RouterSettings {
            entry_points: vec!["websecure".to_owned()],
            tls: vec!["{}".to_owned()],
        };
        assert_eq!(
            traefik_routes("code.example.com", "http://devbox-gateway:8080", &simple),
            "# Written by `devbox up`: the editor, through the devbox gateway.\nhttp:\n  routers:\n    devbox-code:\n      rule: Host(`code.example.com`)\n      entryPoints:\n        - websecure\n      service: devbox-gateway\n      tls: {}\n  services:\n    devbox-gateway:\n      loadBalancer:\n        servers:\n          - url: http://devbox-gateway:8080\n"
        );
        let resolver = existing_router(BEFORE, "code.example.com").unwrap();
        let routes = traefik_routes("code.example.com", "http://devbox-gateway:8080", &resolver);
        assert!(routes.contains("      tls:\n        certResolver: letsencrypt\n        domains:\n          - main: example.com\n  services:"), "{routes}");
        // What was written is read back the same.
        assert_eq!(existing_router(&routes, "code.example.com").unwrap(), resolver);
    }

    fn ssh() -> Allow {
        Allow { source: None, address: None, port: 2222 }
    }

    fn http() -> Allow {
        Allow {
            source: Some("172.18.0.0/16".to_owned()),
            address: Some("172.18.0.1".to_owned()),
            port: 8080,
        }
    }

    const RULES: &str = "*nat\n:POSTROUTING ACCEPT [0:0]\nCOMMIT\n*filter\n:INPUT DROP [0:0]\n:DOCKER-USER - [0:0]\n-A INPUT -i lo -j ACCEPT\n-A INPUT -p tcp --dport 22 -j ACCEPT\n-A DOCKER-USER -i incusbr0 -j ACCEPT\nCOMMIT\n";

    #[test]
    fn the_rules_go_first_in_input_and_nothing_else_changes() {
        let written = iptables_rules(RULES, &[ssh(), http()]);
        assert_eq!(
            written,
            "*nat\n:POSTROUTING ACCEPT [0:0]\nCOMMIT\n*filter\n:INPUT DROP [0:0]\n:DOCKER-USER - [0:0]\n-A INPUT -p tcp -m tcp --dport 2222 -m comment --comment \"devbox: gateway\" -j ACCEPT\n-A INPUT -s 172.18.0.0/16 -d 172.18.0.1/32 -p tcp -m tcp --dport 8080 -m comment --comment \"devbox: gateway\" -j ACCEPT\n-A INPUT -i lo -j ACCEPT\n-A INPUT -p tcp --dport 22 -j ACCEPT\n-A DOCKER-USER -i incusbr0 -j ACCEPT\nCOMMIT\n"
        );
        // Already as it should be: not a byte changes.
        assert_eq!(iptables_rules(&written, &[ssh(), http()]), written);
        // Other ports: the rules are replaced, not added to.
        let moved = iptables_rules(&written, &[Allow { port: 2200, ..ssh() }]);
        assert!(moved.contains("--dport 2200 ") && !moved.contains("--dport 2222 "), "{moved}");
        assert!(!moved.contains("--dport 8080 -m comment"), "{moved}");
        // None at all: what is left is what was there, without devbox's.
        assert_eq!(iptables_rules(&written, &[]), RULES);
    }

    #[test]
    fn without_an_input_rule_or_a_filter_table_they_are_added() {
        assert_eq!(
            iptables_rules("*filter\n:INPUT ACCEPT [0:0]\nCOMMIT\n", &[ssh()]),
            "*filter\n:INPUT ACCEPT [0:0]\n-A INPUT -p tcp -m tcp --dport 2222 -m comment --comment \"devbox: gateway\" -j ACCEPT\nCOMMIT\n"
        );
        assert_eq!(
            iptables_rules("", &[ssh()]),
            "*filter\n-A INPUT -p tcp -m tcp --dport 2222 -m comment --comment \"devbox: gateway\" -j ACCEPT\nCOMMIT\n"
        );
        assert_eq!(iptables_rules("", &[]), "");
    }

    #[test]
    fn ufw_rules_are_written_as_ufw_prints_them() {
        // What `ufw show added` printed for these (Ubuntu 24.04).
        let shown = [
            "ufw allow 2222/tcp comment 'devbox: gateway'",
            "ufw allow from 172.18.0.0/16 to 172.18.0.1 port 8080 proto tcp comment 'devbox: gateway'",
        ];
        assert_eq!(ufw_parse(shown[0]).unwrap(), ufw_args(&ssh()));
        assert_eq!(ufw_parse(shown[1]).unwrap(), ufw_args(&http()));
        assert_eq!(ufw_parse("Added user rules (see 'ufw status' for running firewall):"), None);
    }

    #[test]
    fn sizes_addresses_and_fingerprints() {
        assert_eq!(state_size("5GiB").as_deref(), Some("6GiB"));
        assert_eq!(state_size("4096MiB").as_deref(), Some("5GiB"));
        assert_eq!(state_size("lots"), None);
        let reserved = |memory, disk, driver| reserved_size(memory, disk, driver);
        assert_eq!(reserved("5GiB", Some("60GiB"), Some("zfs")).as_deref(), Some("6GiB"));
        assert_eq!(reserved("5GiB", Some("60GiB"), None).as_deref(), Some("6GiB"));
        assert_eq!(reserved("5GiB", Some("60GiB"), Some("btrfs")).as_deref(), Some("120GiB"));
        assert_eq!(reserved("5GiB", None, Some("btrfs")).as_deref(), Some("20GiB"));
        assert_eq!(reserved("64GiB", Some("20GiB"), Some("btrfs")).as_deref(), Some("65GiB"));
        assert_eq!(reserved("lots", Some("60GiB"), Some("btrfs")), None);
        assert_eq!((gib("6GiB"), gib("5000MiB"), gib("x")), (Some(6), Some(5), None));
        assert_eq!(vm_address("10.77.0.1/24").as_deref(), Some("10.77.0.10"));
        assert_eq!(vm_address("none"), None);
        assert_eq!(fingerprint(&[b"ab", b"c"]).len(), 16);
        assert_ne!(fingerprint(&[b"ab", b"c"]), fingerprint(&[b"a", b"bc"]));
        let table = nftables_table(&[ssh(), http()]);
        assert!(table.contains("\t\ttcp dport 2222 accept comment \"devbox: gateway\"\n\t\tip saddr 172.18.0.0/16 ip daddr 172.18.0.1 tcp dport 8080 accept comment \"devbox: gateway\"\n"), "{table}");
        assert!(
            table.contains("type filter hook input priority filter - 1; policy accept;"),
            "{table}"
        );
    }
}
