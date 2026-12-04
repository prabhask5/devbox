//! The gateway's systemd unit (`crates/devbox-core/host/`): it runs the gateway as its own user
//! with access to Incus and nothing more, hardened because it faces the internet, with the
//! paths and flags the gateway takes.

use devbox_core::setup::host::{GATEWAY_UNIT, GATEWAY_UNIT_PATH};

/// Every `Key=value` line of the unit, in order.
fn settings() -> Vec<(&'static str, &'static str)> {
    GATEWAY_UNIT
        .lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .collect()
}

fn value(key: &str) -> Vec<&'static str> {
    settings().into_iter().filter(|(k, _)| *k == key).map(|(_, v)| v).collect()
}

#[test]
fn it_runs_the_installed_gateway_with_its_config_and_state() {
    assert_eq!(GATEWAY_UNIT_PATH, "/etc/systemd/system/devbox-gateway.service");
    let exec = value("ExecStart");
    assert_eq!(
        exec,
        [
            "/usr/local/lib/devbox/current/devbox-gateway --config-dir /etc/devbox --state-dir /var/lib/devbox/gateway"
        ]
    );
    // The flags are the gateway's own.
    let main = devbox_tests::read("cmd/devbox-gateway/main.go");
    for flag in ["\"config-dir\"", "\"state-dir\""] {
        assert!(main.contains(flag), "the gateway has no {flag} flag");
    }
    assert_eq!(value("StateDirectory"), ["devbox/gateway"]);
    assert_eq!(value("ReadWritePaths"), ["/var/lib/devbox/gateway"]);
    assert_eq!(value("Restart"), ["always"]);
    assert_eq!(value("WantedBy"), ["multi-user.target"]);
}

#[test]
fn it_is_its_own_user_with_incus_and_nothing_of_root() {
    assert_eq!(value("User"), ["devbox-gateway"]);
    assert_eq!(value("SupplementaryGroups"), ["incus-admin"]);
    assert_eq!(value("CapabilityBoundingSet"), [""]);
    assert_eq!(value("AmbientCapabilities"), [""]);
    for (key, want) in [
        ("NoNewPrivileges", "yes"),
        ("ProtectSystem", "strict"),
        ("ProtectHome", "yes"),
        ("PrivateTmp", "yes"),
        ("PrivateDevices", "yes"),
        ("RestrictSUIDSGID", "yes"),
        ("MemoryDenyWriteExecute", "yes"),
        ("UMask", "0077"),
        ("RestrictAddressFamilies", "AF_UNIX AF_INET AF_INET6"),
    ] {
        assert_eq!(value(key), [want], "{key}");
    }
}
