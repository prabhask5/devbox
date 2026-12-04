//! What `devbox up` installs on the host: the gateway's systemd unit.

/// Where the gateway's unit is installed.
pub const GATEWAY_UNIT_PATH: &str = "/etc/systemd/system/devbox-gateway.service";

/// The gateway's unit: its own user in the `incus-admin` group, hardened, state in
/// `/var/lib/devbox/gateway`, config read from `/etc/devbox`.
pub const GATEWAY_UNIT: &str = include_str!("../../host/devbox-gateway.service");
