//! Pushes to the owner's phone through ntfy (<https://ntfy.sh>). A push is one `curl`, whose
//! whole request (the URL with the topic, the token, the message) goes in on standard input as a
//! curl config, so no secret is ever on a command line.

use std::fmt::Write as _;
use std::time::Duration;

use crate::config::NtfySettings;
use crate::system::{Command, System};

/// How long a push may take before it is given up.
const TIMEOUT: Duration = Duration::from_secs(15);

/// How urgent a push is; ntfy's priorities 1 to 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// Shown, no sound.
    Low,
    /// The usual.
    Default,
    /// Something needs the owner.
    High,
}

impl Priority {
    const fn number(self) -> u8 {
        match self {
            Self::Low => 2,
            Self::Default => 3,
            Self::High => 4,
        }
    }
}

/// One push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The first line.
    pub title: String,
    /// The text.
    pub body: String,
    /// How urgent it is.
    pub priority: Priority,
    /// ntfy tags; a tag that names an emoji (`hourglass`) shows as one.
    pub tags: Vec<String>,
    /// Pushes with the same sequence id are one notification to ntfy, which can then clear it.
    pub sequence_id: Option<String>,
    /// A link opened when the notification is tapped.
    pub click: Option<String>,
}

impl Message {
    /// A push with this title and text, of default priority.
    #[must_use]
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            priority: Priority::Default,
            tags: Vec::new(),
            sequence_id: None,
            click: None,
        }
    }
}

/// Why a push did not arrive at the server.
#[derive(Debug, thiserror::Error)]
pub enum NtfyError {
    /// `curl` could not be started.
    #[error("couldn't run curl: {0}")]
    Curl(#[source] std::io::Error),
    /// The server did not take it.
    #[error("ntfy did not take the push: {0}")]
    Refused(String),
    /// A push without a title or a text, which would reach the phone as a blank notice: refused,
    /// naming the code that built it.
    #[error("refused a push without a title or a text, from {0}")]
    Blank(String),
}

/// Sends a push.
///
/// # Errors
///
/// When the server cannot be reached or refuses it, or the message has no title or no text
/// ([`NtfyError::Blank`], which names the caller).
#[track_caller]
pub fn publish(
    system: &dyn System,
    settings: &NtfySettings,
    message: &Message,
) -> Result<(), NtfyError> {
    if message.title.trim().is_empty() || message.body.trim().is_empty() {
        let from = std::panic::Location::caller();
        return Err(NtfyError::Blank(format!("{}:{}", from.file(), from.line())));
    }
    let mut config = request(settings, "POST", &topic_url(settings, ""));
    let mut header = |name: &str, value: &str| {
        let _ =
            writeln!(config, "header = {}", quoted(&format!("{name}: {}", header_value(value))));
    };
    header("Title", &message.title);
    header("Priority", &message.priority.number().to_string());
    if !message.tags.is_empty() {
        header("Tags", &message.tags.join(","));
    }
    if let Some(id) = &message.sequence_id {
        header("X-Sequence-ID", id);
    }
    if let Some(click) = &message.click {
        header("Click", click);
    }
    let _ = writeln!(config, "data-binary = {}", quoted(&message.body));
    send(system, &config)
}

/// Takes back the notification of a sequence id, on the clients that can.
///
/// # Errors
///
/// When the server cannot be reached or refuses it.
pub fn clear(
    system: &dyn System,
    settings: &NtfySettings,
    sequence_id: &str,
) -> Result<(), NtfyError> {
    let path = format!("/{}/clear", sequence_id.trim_matches('/'));
    send(system, &request(settings, "PUT", &topic_url(settings, &path)))
}

fn topic_url(settings: &NtfySettings, rest: &str) -> String {
    format!("{}/{}{rest}", settings.url.trim_end_matches('/'), settings.topic.expose())
}

fn request(settings: &NtfySettings, method: &str, url: &str) -> String {
    let mut config = String::new();
    let _ = writeln!(config, "url = {}", quoted(url));
    let _ = writeln!(config, "request = {}", quoted(method));
    if let Some(token) = &settings.token {
        let _ = writeln!(
            config,
            "header = {}",
            quoted(&format!("Authorization: Bearer {}", token.expose()))
        );
    }
    config
}

fn send(system: &dyn System, config: &str) -> Result<(), NtfyError> {
    let command = Command::new(
        "curl",
        ["--silent", "--show-error", "--fail", "--max-time", "15", "--config", "-"],
    )
    .stdin(config.as_bytes().to_vec())
    .timeout(TIMEOUT);
    let output = system.run(&command).map_err(NtfyError::Curl)?;
    if output.success() {
        Ok(())
    } else {
        let why = output.error_text();
        let why = why.trim();
        Err(NtfyError::Refused(if why.is_empty() {
            "curl failed".to_owned()
        } else {
            why.to_owned()
        }))
    }
}

/// A value for a curl config file: in double quotes, with `\` and `"` escaped and line ends
/// written as escapes.
fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A header value: one line, and RFC 2047 encoded when it is not plain ASCII, which ntfy decodes.
fn header_value(value: &str) -> String {
    let line: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned();
    if line.is_ascii() {
        line
    } else {
        format!("=?UTF-8?B?{}?=", crate::base64::encode(line.as_bytes()))
    }
}
