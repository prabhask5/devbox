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
pub(crate) fn shared_address(public: Option<&str>) -> String {
    let seen = public.map_or_else(String::new, |p| format!("is not {p}, or "));
    format!(
        "if the internet address on your router's status page {seen}is between 100.64.0.0 and 100.127.255.255, your provider shares one address among several homes (CGNAT) and no forwarding reaches this server: ask them for a public IPv4 address"
    )
}

/// The router's part as numbered steps ([`crate::talk::Steps`]): keeping this server's address,
/// forwarding the port, how devbox sees that it works, and what it means when it does not. The
/// steps are the same words as the plan's lines ([`reserve`], [`forward`], [`shared_address`]),
/// which moi's plan reads by [`FORWARD_BEGINS`].
#[must_use]
pub fn steps(lan: Option<&str>, port: &str, public: Option<&str>) -> crate::talk::Steps {
    crate::talk::Steps::new(
        "On your router: let SSH from the internet reach this server",
        "the port counts as open once a connection from the internet reaches the gateway: `devbox status` shows it, and `devbox doctor` checks it from outside.",
        capital(&shared_address(public)),
    )
    .step(capital(&reserve(lan)))
    .step(capital(&forward(lan, port)))
}

/// Whether `line`, one of a plan's, is one that [`steps`] says: the router's address, its
/// forwarding, or the shared address.
#[must_use]
pub(crate) fn is_router_line(line: &str) -> bool {
    let said = line.strip_prefix("left to you: ").unwrap_or(line);
    said.starts_with(FORWARD_BEGINS)
        || said.starts_with(RESERVE_BEGINS)
        || said.starts_with(SHARED_BEGINS)
}

/// How the line that keeps this server's address begins.
const RESERVE_BEGINS: &str = "on your router's DHCP page ";

/// How the line on a shared internet address begins.
const SHARED_BEGINS: &str = "if the internet address on your router's status page ";

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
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
    fn the_steps_say_what_the_lines_say() {
        let lines = [
            reserve(Some("192.168.1.20")),
            forward(Some("192.168.1.20"), "2222"),
            shared_address(None),
        ];
        assert!(lines.iter().all(|line| is_router_line(line)));
        assert!(!is_router_line("left to you: at your DNS provider: an A record"));
        let steps = steps(Some("192.168.1.20"), "2222", None);
        assert_eq!(steps.steps.len(), 2);
        assert!(
            steps.steps[1]
                .text
                .starts_with("On your router's port forwarding page, forward TCP port 22 ")
        );
    }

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
