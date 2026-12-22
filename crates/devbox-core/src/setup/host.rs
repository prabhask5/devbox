//! What `devbox up` installs on the host: the gateway's systemd unit, and the timer that keeps
//! devbox up to date.

/// The gateway's unit: its own user in the `incus-admin` group, hardened, state in
/// `/var/lib/devbox/gateway`, config read from `/etc/devbox`.
pub const GATEWAY_UNIT: &str = include_str!("../../host/devbox-gateway.service");

/// `devbox update --yes`, once.
pub const UPDATE_SERVICE: &str = include_str!("../../host/devbox-update.service");

/// Runs the update daily.
pub const UPDATE_TIMER: &str = include_str!("../../host/devbox-update.timer");

/// The units, by file name.
pub const UNITS: [(&str, &str); 3] = [
    ("devbox-gateway.service", GATEWAY_UNIT),
    ("devbox-update.service", UPDATE_SERVICE),
    ("devbox-update.timer", UPDATE_TIMER),
];

/// The gateway's own user and group.
pub(crate) const GATEWAY_USER: &str = "devbox-gateway";
