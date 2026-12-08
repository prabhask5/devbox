//! The host's systemd units (`crates/devbox-core/host/`). The gateway's runs it as its own user
//! with access to Incus and nothing more, hardened because it faces the internet, with the
//! paths and flags the gateway takes. The update's runs `devbox update --yes` once a day.

use devbox_core::setup::host::{GATEWAY_UNIT, UNITS, UPDATE_SERVICE, UPDATE_TIMER};

/// Every `Key=value` line of a unit, in order.
fn settings(unit: &'static str) -> Vec<(&'static str, &'static str)> {
    unit.lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .collect()
}

fn value_in(unit: &'static str, key: &str) -> Vec<&'static str> {
    settings(unit).into_iter().filter(|(k, _)| *k == key).map(|(_, v)| v).collect()
}

fn value(key: &str) -> Vec<&'static str> {
    value_in(GATEWAY_UNIT, key)
}

#[test]
fn it_runs_the_installed_gateway_with_its_config_and_state() {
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

#[test]
fn the_update_runs_daily_at_a_quiet_hour() {
    let names: Vec<&str> = UNITS.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["devbox-gateway.service", "devbox-update.service", "devbox-update.timer"]);
    assert_eq!(value_in(UPDATE_SERVICE, "ExecStart"), ["/usr/local/bin/devbox update --yes"]);
    assert_eq!(value_in(UPDATE_SERVICE, "Environment"), ["DEVBOX_UPDATE_WAIT=1"]);
    assert_eq!(value_in(UPDATE_SERVICE, "Type"), ["oneshot"]);
    assert_eq!(value_in(UPDATE_TIMER, "OnCalendar"), ["*-*-* 04:00:00"]);
    assert_eq!(value_in(UPDATE_TIMER, "RandomizedDelaySec"), ["1h"]);
    assert_eq!(value_in(UPDATE_TIMER, "Persistent"), ["true"]);
}
