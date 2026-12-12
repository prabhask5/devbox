//! The router, in the words every host command uses: `devbox up`'s step, `devbox doctor`'s fixes,
//! and moi's plan, which takes the forwarding line from here and puts its own `UPnP` step in its
//! place where the router offers that. One place, so that the two never read differently.
//!
//! Nothing here asks the router anything: a port counts as open only once a connection from the
//! internet has reached the gateway (`/__devbox/status`'s `ssh.reachedFromOutside`), never
//! because a rule says so.

/// How the forwarding line begins, whatever the address: what moi looks for to replace it.
pub const FORWARD_BEGINS: &str = "on your router's port forwarding page, forward TCP port 22 ";

/// What the router is told to forward, with this server's address on its network when it is
/// known.
#[must_use]
pub fn forward(lan: Option<&str>, port: &str) -> String {
    match lan {
        Some(address) => format!(
            "{FORWARD_BEGINS}(external) to {address} port {port} (this server, where the gateway listens)"
        ),
        None => format!(
            "{FORWARD_BEGINS}(external) to this server's port {port} (`hostname -I` on the server shows its address)"
        ),
    }
}

/// Keeping this server's address: a forwarding leads to an address, and a router that hands this
/// server another one after a restart breaks it.
#[must_use]
pub fn reserve(lan: Option<&str>) -> String {
    let address = lan.unwrap_or("this server's address");
    format!(
        "on your router's DHCP page (\"address reservation\", \"static lease\" or \"DHCP binding\"), reserve {address} for this server, so that the forwarding still leads to it after the router or the server restarts"
    )
}

/// When no forwarding can work: a provider that shares one internet address among several homes
/// (carrier-grade NAT). Only the router's own page tells, so it is said as what to look at.
#[must_use]
pub fn shared_address(public: Option<&str>) -> String {
    let seen = public.map_or_else(String::new, |p| format!("is not {p}, or "));
    format!(
        "if the internet address on your router's status page {seen}is between 100.64.0.0 and 100.127.255.255, your provider shares one address among several homes (CGNAT) and no forwarding reaches this server: ask them for a public IPv4 address"
    )
}

/// Whether a connection from the internet has reached the gateway's SSH, from its status.
#[must_use]
pub fn reached(status: &serde_json::Value) -> Option<i64> {
    status["ssh"]["reachedFromOutside"].as_i64().filter(|at| *at > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forwarding_line_begins_as_moi_looks_for_it() {
        assert!(forward(Some("192.168.1.20"), "2222").starts_with(FORWARD_BEGINS));
        assert!(forward(None, "2222").starts_with(FORWARD_BEGINS));
        assert!(shared_address(Some("203.0.113.7")).contains("is not 203.0.113.7, or is between"));
        assert!(shared_address(None).contains("page is between"));
        assert_eq!(reached(&serde_json::json!({"ssh": {"reachedFromOutside": 5}})), Some(5));
        assert_eq!(reached(&serde_json::json!({"ssh": {}})), None);
    }
}
