//! The metrics agent in the VM: Beszel's agent (beszel.dev) as `devbox-metrics.service`, which a
//! hub on the server asks for the VM's numbers. devbox installs it and looks after it; the hub,
//! the way from the hub to the VM and everything else on the server are the embedder's (moi's).
//!
//! It is optional: a host without a hub key has no agent, and nothing here runs for it.
//!
//! Spec: ARCHITECTURE.md § In the devbox (The metrics agent).

use crate::setup::Paths;
use crate::system::System;

/// The port the agent listens on in the VM: Beszel's own default.
pub const PORT: u16 = 45876;

/// The version of Beszel's agent that devbox installs: the pin, here and nowhere else. Raising it
/// is described in CLAUDE.md § 7; [`CHECKSUMS`] goes with it.
pub const VERSION: &str = "0.21.2";

/// The SHA-256 of `beszel-agent_linux_<arch>.tar.gz` of [`VERSION`], by Debian architecture: what
/// a download must be before it is unpacked. Computed from the release's files, not read from the
/// checksum list beside them.
pub(crate) const CHECKSUMS: [(&str, &str); 2] = [
    ("amd64", "0359a4c3b9d800ba865b2be4081c7f0df8ba29a8c5c0ac76e72f490f28496909"),
    ("arm64", "4f5dcea27c3f9e2ba30218e7d7039f4df548ded1c470df9eefe00975722aad13"),
];

/// The systemd unit in the VM.
pub const SERVICE: &str = "devbox-metrics.service";

/// Where the unit is in the VM: there when metrics are on.
pub const UNIT_PATH: &str = "/etc/systemd/system/devbox-metrics.service";

/// Where the agent's versions are in the VM, each in a directory of its own, and `current`, a
/// link to the one in use.
pub const LIB: &str = "/usr/local/lib/devbox-metrics";

/// The unit, as it is installed.
pub const UNIT: &str = include_str!("../vm/metrics/devbox-metrics.service");

/// The script that sets the agent up in the VM, removes it and says how it is, run as root.
pub(crate) const SCRIPT: &str = include_str!("../vm/metrics/metrics.sh");

/// What `up` is asked about the metrics agent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Setting {
    /// As it is: an agent that is there stays, with its key, and none is installed.
    #[default]
    Keep,
    /// Install the agent, letting in the hub with this public key (`--metrics-key`).
    On(String),
    /// Remove the agent (`--no-metrics`).
    Off,
}

/// The checksum of the pinned version for a Debian architecture.
#[must_use]
pub fn checksum(arch: &str) -> Option<&'static str> {
    CHECKSUMS.iter().find(|(name, _)| *name == arch).map(|(_, sum)| *sum)
}

/// A hub's public key as it is kept and given to the agent: `ssh-ed25519 <key>`, without its
/// comment. Nothing else gets into the unit's environment.
///
/// # Errors
///
/// What is wrong with `given`, for the person who gave it.
pub fn public_key(given: &str) -> Result<String, String> {
    let given = given.trim();
    if given.is_empty() {
        return Err(
            "no key was given: it is the hub's public key, one line that starts with ssh-ed25519"
                .to_owned(),
        );
    }
    if given.lines().count() > 1 {
        let private = given.contains("PRIVATE KEY");
        return Err(if private {
            "that is a private key, which stays with the hub: give its public key, one line that starts with ssh-ed25519"
        } else {
            "more than one line was given: the hub has one public key, one line that starts with ssh-ed25519"
        }
        .to_owned());
    }
    let mut words = given.split_whitespace();
    let (kind, key) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    if kind.starts_with("SHA256:") {
        return Err("that is a key's fingerprint: give the public key itself, one line that starts with ssh-ed25519".to_owned());
    }
    if kind != "ssh-ed25519" {
        let what = if kind.starts_with("ssh-") || kind.starts_with("ecdsa-") {
            format!("a {kind} key was given")
        } else {
            "what was given does not start with a key type".to_owned()
        };
        return Err(format!(
            "{what}: Beszel's hub has an ed25519 key, one line that starts with ssh-ed25519 (and no options before it)"
        ));
    }
    // The key in SSH's wire format: the type's name, then 32 bytes, each with its length.
    let mut wire = vec![0, 0, 0, 11];
    wire.extend_from_slice(b"ssh-ed25519");
    wire.extend_from_slice(&[0, 0, 0, 32]);
    let plain =
        !key.is_empty() && key.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c));
    match crate::base64::decode(key).filter(|_| plain) {
        Some(bytes) if bytes.len() == wire.len() + 32 && bytes.starts_with(&wire) => {
            Ok(format!("ssh-ed25519 {}", crate::base64::encode(&bytes)))
        }
        _ => Err("the key after ssh-ed25519 is not an ed25519 public key: it was cut short or changed on the way".to_owned()),
    }
}

/// The hub's public key metrics are on with on this host (`[metrics] key` in `devbox.toml`), or
/// `None` when they are off or the host is not set up.
#[must_use]
pub fn configured(system: &dyn System, paths: &Paths) -> Option<String> {
    let config = crate::setup::existing_config(system, paths)?;
    config["metrics"]["key"].as_str().map(str::to_owned)
}

/// The version in the line the agent greets a connection with, `SSH-2.0-beszel_<version>`: proof
/// that it answers, and with what, which needs no key.
#[must_use]
pub fn banner_version(banner: &str) -> Option<&str> {
    let version = banner.trim().strip_prefix("SSH-2.0-beszel_")?;
    let version = version.split_whitespace().next()?;
    (!version.is_empty()).then_some(version)
}

/// Whether version `candidate` is newer than `installed`, number by number.
#[must_use]
pub fn newer(candidate: &str, installed: &str) -> bool {
    let numbers = |version: &str| -> Vec<u64> {
        version
            .trim_start_matches('v')
            .split(|c: char| !c.is_ascii_digit())
            .take_while(|part| !part.is_empty())
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    numbers(candidate) > numbers(installed)
}

/// A fingerprint of what `up` puts into the VM for a key: the key, the unit and the script, and
/// not the pinned version, which `devbox maintain` brings.
pub(crate) fn stamp(key: &str) -> String {
    crate::setup::files::fingerprint(&[key.as_bytes(), UNIT.as_bytes(), SCRIPT.as_bytes()])
}

/// A key as a plan shows it: its type and where it ends.
pub(crate) fn short(key: &str) -> String {
    let tail: String = key.chars().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
    format!("ssh-ed25519 …{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // FAKE: 32 bytes of 0x07 as an ed25519 public key.
    const KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";

    #[test]
    fn a_public_key_is_kept_without_its_comment_and_anything_else_is_refused_with_the_reason() {
        assert_eq!(public_key(&format!("  {KEY} hub@example.com\n")).as_deref(), Ok(KEY));
        assert_eq!(public_key(KEY).as_deref(), Ok(KEY));
        for (given, said) in [
            ("", "no key was given"),
            (
                // In two pieces, so that the scan for committed secrets does not take it for one.
                concat!(
                    "-----BEGIN OPENSSH ",
                    "PRIVATE KEY-----\nFAKE\n-----END OPENSSH ",
                    "PRIVATE KEY-----"
                ),
                "that is a private key",
            ),
            (&format!("{KEY}\n{KEY}"), "more than one line"),
            ("SHA256:FAKEfingerprint", "a key's fingerprint"),
            ("ssh-rsa AAAAB3NzaC1yc2EFAKE", "a ssh-rsa key was given"),
            (&format!("from=\"10.0.0.1\" {KEY}"), "does not start with a key type"),
            ("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcH", "cut short"),
            ("ssh-ed25519 AAAA\";touch${IFS}x", "cut short"),
            ("ssh-ed25519", "cut short"),
        ] {
            let error = public_key(given).unwrap_err();
            assert!(error.contains(said), "{given}: {error}");
        }
    }

    #[test]
    fn the_banner_names_the_version() {
        assert_eq!(banner_version("SSH-2.0-beszel_0.21.2\r\n"), Some("0.21.2"));
        assert_eq!(banner_version("SSH-2.0-OpenSSH_10.2"), None);
        assert_eq!(banner_version(""), None);
        assert!(
            newer("0.21.2", "0.21.1") && newer("0.22.0", "0.21.9") && !newer("0.21.2", "0.21.2")
        );
    }

    #[test]
    fn the_pin_and_the_unit_agree() {
        assert!(UNIT.contains(&format!("Environment=LISTEN={PORT}\n")));
        assert!(UNIT.contains(&format!("ExecStart={LIB}/current/beszel-agent\n")));
        assert!(SCRIPT.contains(&format!("port={PORT}\n")));
        assert_eq!(checksum("amd64").map(str::len), Some(64));
        assert_eq!(checksum("riscv64"), None);
    }
}
