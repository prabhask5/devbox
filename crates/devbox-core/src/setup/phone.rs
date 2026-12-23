//! `devbox ntfy`: where pushes to the user's phone go (`/etc/devbox/ntfy.toml`), how to
//! subscribe to them, a test push, and a new topic when the old one got out.

use std::fmt::Write as _;
use std::path::Path;

use serde::Serialize;

use super::{Paths, SetupError, existing_config, fail, files, read, vm};
use crate::config::{self, NtfySettings};
use crate::incus::Incus;
use crate::ntfy::{Message, publish};
use crate::system::{Command, System};

/// What `devbox ntfy` was asked.
#[derive(Clone, Debug, Default)]
pub struct NtfyOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
}

/// Where pushes go, and how to subscribe.
#[derive(Clone, Debug, Serialize)]
pub struct NtfyReport {
    /// The version of this report's shape.
    pub v: u32,
    /// The ntfy server.
    pub server: String,
    /// The topic's whole address: what the ntfy app subscribes to. On a public server it is the
    /// secret, so it is printed only here.
    pub subscribe: String,
    /// The address as a QR code for a terminal, when `qrencode` is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr: Option<String>,
    /// What was done: a push sent, a topic made.
    pub done: Vec<String>,
}

/// A random ntfy topic, `devbox-` and 22 letters and digits: on a public server, the topic is
/// the only secret.
///
/// # Errors
///
/// When the machine gives no random bytes.
pub(crate) fn new_topic(system: &dyn System) -> Result<String, SetupError> {
    const ALPHABET: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    const LENGTH: usize = 22;
    let mut topic = String::new();
    while topic.len() < LENGTH {
        let bytes = system
            .random_bytes(32)
            .map_err(|err| SetupError(format!("no random bytes for the ntfy topic: {err}")))?;
        // Without bias: bytes past the last whole round of the alphabet are skipped.
        for byte in bytes.into_iter().filter(|byte| *byte < 248) {
            if topic.len() < LENGTH {
                topic.push(char::from(ALPHABET[usize::from(byte % 62)]));
            }
        }
    }
    Ok(format!("devbox-{topic}"))
}

fn settings(system: &dyn System, path: &Path) -> Result<NtfySettings, SetupError> {
    let Some(text) = read(system, path) else {
        return fail(format!(
            "{} is not there: `devbox up` makes it, with a topic of its own.",
            path.display()
        ));
    };
    config::ntfy("ntfy.toml", &text)
        .map(|parsed| parsed.value)
        .map_err(|error| SetupError(error.to_string()))
}

fn report(system: &dyn System, settings: &NtfySettings, done: Vec<String>) -> NtfyReport {
    let server = settings.url.trim_end_matches('/').to_owned();
    let subscribe = format!("{server}/{}", settings.topic.expose());
    let qr = system
        .run(&Command::new("qrencode", ["-t", "UTF8", "-m", "2", &subscribe]))
        .ok()
        .filter(crate::system::Output::success)
        .map(|output| output.text());
    NtfyReport { v: 1, server, subscribe, qr, done }
}

/// `devbox ntfy show`: how to subscribe.
///
/// # Errors
///
/// When there are no ntfy settings, or they are not valid.
pub fn show(system: &dyn System, options: &NtfyOptions) -> Result<NtfyReport, SetupError> {
    let settings = settings(system, &options.paths.ntfy())?;
    Ok(report(system, &settings, Vec::new()))
}

/// Sends the test push, for `devbox ntfy test` and the end of a first `devbox up`.
///
/// # Errors
///
/// When there are no ntfy settings, or the server does not take the push.
pub fn test(system: &dyn System, options: &NtfyOptions) -> Result<NtfyReport, SetupError> {
    let settings = settings(system, &options.paths.ntfy())?;
    let mut message = Message::new("devbox", "Pushes from your devbox arrive here.");
    message.tags = vec!["white_check_mark".to_owned()];
    publish(system, &settings, &message).map_err(|error| {
        SetupError(format!(
            "{} did not take the test push: {error}. Check the server address, and the token if the server wants one ({}).",
            settings.url,
            options.paths.ntfy().display()
        ))
    })?;
    let done = vec![format!("sent a test push to {}", settings.url)];
    Ok(report(system, &settings, done))
}

/// `devbox ntfy rotate`: a new topic, on the same server, for the gateway and for the VM. The
/// phone has to subscribe to the new one.
///
/// # Errors
///
/// When the file cannot be written, or the VM cannot be given the new settings.
pub fn rotate(system: &dyn System, options: &NtfyOptions) -> Result<NtfyReport, SetupError> {
    let path = options.paths.ntfy();
    let old = settings(system, &path)?;
    let topic = new_topic(system)?;
    let content =
        files::ntfy_file(&old.url, &topic, old.token.as_ref().map(crate::secret::Secret::expose));
    let mode = system.metadata(&path).map_or(0o600, |meta| meta.mode);
    system
        .write(&path, content.as_bytes(), mode)
        .map_err(|err| SetupError(format!("{}: {err}", path.display())))?;
    let mut done =
        vec![format!("made a new topic in {}; the gateway uses it at once", path.display())];
    let config = existing_config(system, &options.paths).unwrap_or_default();
    let record = vm::remembered(system, &options.paths);
    let instance = config["instance"].as_str().or(record["instance"].as_str());
    let user = super::vm_user(&config, &record);
    if let (Some(instance), Some(user)) = (instance, user) {
        let incus = Incus::new(system, &options.paths.incus_socket);
        vm::ntfy(system, &options.paths, &incus, (instance, &user), content.as_bytes())?;
        done.push(format!("gave it to {instance}, for agent alerts"));
    }
    done.push("subscribe your phone to the new topic, and unsubscribe from the old one".to_owned());
    let settings = settings(system, &path)?;
    Ok(report(system, &settings, done))
}

/// The report as people read it.
#[must_use]
pub fn render(report: &NtfyReport) -> String {
    let mut out = String::new();
    for line in &report.done {
        let _ = writeln!(out, "{line}");
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = writeln!(
        out,
        "Pushes to your phone go through ntfy. In the ntfy app, subscribe to:\n\n  {}\n",
        report.subscribe
    );
    match &report.qr {
        Some(qr) => {
            let _ = writeln!(
                out,
                "or scan this in the ntfy app, with its \"Subscribe to topic\" (not the phone's camera):\n\n{qr}"
            );
        }
        None => {
            out.push_str("(With qrencode installed, a QR code for the ntfy app is shown here.)\n");
        }
    }
    if report.server != "https://ntfy.sh" {
        let _ = writeln!(out, "In the app, use the server {} for it.", report.server);
    }
    out.push_str("Anyone with this address can read and send your pushes: keep it to yourself.\n");
    out
}
