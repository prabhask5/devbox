//! `devbox passcode`: the one-time link that opens the page where DevRex's passcode is chosen, the
//! first time and when it is forgotten. The gateway knows a hash of its key and until when it holds
//! (`passcode.json`), never the key; the key is printed once.
//!
//! And where DevRex is: `dev.json`, a file of its own, which `up` writes and the gateway reads.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Paths, SetupError, existing_config, fail, inspect, read, secret};
use crate::sha256;
use crate::system::{Command, System};

/// How long a link holds.
const HOLDS_SECS: i64 = 10 * 60;

/// `dev.json`: the addresses DevRex and the editor are at. The gateway serves the first as DevRex
/// and the second as the editor, both behind one sign-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevRex {
    /// The version of this file's format.
    pub v: u32,
    /// DevRex's address, `dev.example.com`.
    pub host: String,
    /// The editor's, `code.example.com`.
    #[serde(default)]
    pub code: String,
    /// The domain a passkey is bound to: it opens every address under it.
    #[serde(default)]
    pub party: String,
    /// The same two under names of the house, on a server whose embedder gives it some.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub home: Vec<HomeAddress>,
    /// How the user types devbox's commands under a program that embeds it (`moi devbox`), for the
    /// runs nobody types; absent: `devbox`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// DevRex's address and the editor's under a name of the house (`dev.home`, `code.home`), where a
/// passkey does not reach and the passcode opens it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeAddress {
    /// DevRex's.
    pub host: String,
    /// The editor's.
    #[serde(default)]
    pub code: String,
}

impl DevRex {
    /// What `dev.json` holds, one line.
    #[must_use]
    pub(crate) fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default() + "\n"
    }
}

impl Paths {
    /// Where DevRex is: written by `devbox up`, read by the gateway.
    #[must_use]
    pub fn devrex(&self) -> PathBuf {
        self.etc.join("dev.json")
    }

    /// The link that lets a passcode be chosen: written by `devbox passcode`, read by the gateway.
    #[must_use]
    pub(crate) fn passcode(&self) -> PathBuf {
        self.etc.join("passcode.json")
    }
}

/// Where DevRex is on this server; `None` when `up` has not said it.
#[must_use]
pub fn devrex(system: &dyn System, paths: &Paths) -> Option<DevRex> {
    serde_json::from_str(&read(system, &paths.devrex())?).ok()
}

/// A link that opens the page where a passcode is chosen, once.
#[derive(Clone, Debug, Serialize)]
pub struct PasscodeLink {
    /// The version of this report's shape.
    pub v: u32,
    /// The link.
    pub url: String,
    /// Until when it holds (Unix ms).
    pub until: i64,
    /// The link's key, as the gateway is asked about it.
    #[serde(skip)]
    key: String,
}

impl PasscodeLink {
    /// The link as a code for a phone's camera.
    #[must_use]
    pub fn code(&self) -> String {
        qr(&self.url)
    }
}

/// Makes a link that lets a passcode be chosen: `https://dev.<domain>/link/<key>`. The one before it, if it
/// was not used, holds until its own time.
///
/// # Errors
///
/// When the host is not set up, or the file cannot be written.
pub fn link(system: &dyn System, paths: &Paths) -> Result<PasscodeLink, SetupError> {
    let (Some(_), Some(place)) = (existing_config(system, paths), devrex(system, paths)) else {
        return fail(
            "this server is not set up. On the server, `devbox up` sets it up, and gives the first link itself.",
        );
    };
    let key = secret(system)?;
    let until = (super::now(system) + HOLDS_SECS).saturating_mul(1000);
    let file = serde_json::json!({"v": 1, "hash": sha256::hex(key.as_bytes()), "until": until});
    super::write_for_gateway(system, &paths.passcode(), &format!("{file}\n"))?;
    Ok(PasscodeLink { v: 1, url: format!("https://{}/link/{key}", place.host), until, key })
}

/// What became of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// The gateway cannot be asked, or has not read it yet.
    Unknown,
    /// Nobody opened it.
    New,
    /// It is open in a browser.
    Open,
    /// A passcode was chosen with it.
    Used,
    /// It holds no longer.
    Gone,
}

/// What became of `link`, as the gateway says.
#[must_use]
pub fn state(system: &dyn System, paths: &Paths, link: &PasscodeLink) -> LinkState {
    match ask(system, paths, &format!("auth/link/{}", link.key)).as_ref().map(|v| &v["state"]) {
        Some(state) if state == "new" => LinkState::New,
        Some(state) if state == "open" => LinkState::Open,
        Some(state) if state == "used" => LinkState::Used,
        Some(state) if state == "gone" => LinkState::Gone,
        _ => LinkState::Unknown,
    }
}

/// Whether somebody can sign in to DevRex: there is a passcode, or a passkey. `None` when the gateway
/// does not say.
#[must_use]
pub fn made(system: &dyn System, paths: &Paths) -> Option<bool> {
    let me = ask(system, paths, "me")?;
    match me["gate"]["is"].as_str() {
        Some("setup") => Some(false),
        Some(_) => Some(true),
        None => None,
    }
}

/// Asks DevRex's API on this server, at DevRex's own name. The address goes through standard input:
/// a link's key is no other user's to see among the processes.
fn ask(system: &dyn System, paths: &Paths, path: &str) -> Option<Value> {
    let config = existing_config(system, paths)?;
    let place = devrex(system, paths)?;
    let base = inspect::local(config["gateway"]["listen"].as_str().unwrap_or_default())?;
    let curl = Command::new("curl", ["--silent", "--max-time", "5", "--config", "-"])
        .stdin(format!("url = \"{base}/api/v1/{path}\"\nheader = \"Host: {}\"\n", place.host));
    let output = system.run(&curl).ok().filter(crate::system::Output::success)?;
    serde_json::from_slice(&output.stdout).ok()
}

/// Text as a code for a phone's camera, for a terminal: two rows of it in each line, light where
/// the terminal's text is.
#[must_use]
fn qr(text: &str) -> String {
    use qrcodegen::{QrCode, QrCodeEcc};
    const EDGE: i32 = 2;
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Low) else { return String::new() };
    let light = |x: i32, y: i32| !code.get_module(x, y);
    let range = || -EDGE..code.size() + EDGE;
    let mut out = String::new();
    for y in range().step_by(2) {
        for x in range() {
            out.push(match (light(x, y), light(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::qr;

    #[test]
    fn a_code_has_a_light_edge_and_lines_of_one_length() {
        let code = qr("https://dev.example.com/link/FAKE");
        let lines: Vec<&str> = code.lines().collect();
        let width = lines[0].chars().count();
        assert!(lines.iter().all(|line| line.chars().count() == width), "{code}");
        assert!(lines[0].chars().all(|c| c == '█'), "{code}");
        assert_eq!(width, 29 + 4);
    }
}
