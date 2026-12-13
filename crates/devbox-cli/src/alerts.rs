//! `devbox alerts`: pushes to the owner's phone when an agent needs them or a long task ends
//! (ARCHITECTURE.md § In the VM). A user service in the VM follows `rex events --all --json` and sends through
//! ntfy when
//!
//! - a program's status becomes `blocked` (it asks a question or for permission): priority high;
//! - a status that was `working` for at least `alerts.min_work` becomes `done` or `error`;
//! - a terminal asks for a desktop notification (OSC 9, 99, 777): passed on as it is.
//!
//! Each push names the session and the directory. One push per record and change of state, and
//! at most one per record per `alerts.cooldown`.
//!
//! Rex documents the events' envelopes (`session_event` > `block_event` > the terminal's event)
//! but not the fields of a program status record; [`Watcher`] reads the keys of the Program
//! Status Protocol (`state`, `kind`, `app`, `title`, `msg`, `id`), decoded or still in base64.

use std::collections::HashMap;
use std::io::BufRead;
use std::time::Duration;

use devbox_core::config::{DotfilesAlerts, NtfySettings};
use devbox_core::ntfy::{self, Message, Priority};
use devbox_core::system::System;
use serde_json::Value;

/// When pushes are sent.
#[derive(Clone, Debug)]
pub struct Rules {
    /// How long a program must have worked for its end to be worth a push.
    pub min_work: Duration,
    /// The shortest time between two pushes about the same record.
    pub cooldown: Duration,
    /// The user's home, shown as `~`.
    pub home: String,
}

impl Rules {
    /// The rules of the dotfiles manifest.
    #[must_use]
    pub fn from(config: &DotfilesAlerts, home: &str) -> Self {
        let parse = |value: &str, otherwise: u64| {
            devbox_core::config::duration(value).unwrap_or(Duration::from_secs(otherwise))
        };
        Self {
            min_work: parse(&config.min_work, 60),
            cooldown: parse(&config.cooldown, 120),
            home: home.trim_end_matches('/').to_owned(),
        }
    }
}

#[derive(Debug, Default)]
struct Record {
    state: String,
    working_since: Option<Duration>,
    last_push: Option<Duration>,
}

/// Follows Rex's events and decides what to push.
#[derive(Debug)]
pub struct Watcher {
    rules: Rules,
    labels: HashMap<String, String>,
    pwds: HashMap<String, String>,
    records: HashMap<(String, String), Record>,
}

/// One terminal event, out of its envelopes.
struct Event<'a> {
    session: Option<String>,
    block: Option<String>,
    name: &'a str,
    payload: &'a Value,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    // Blank is missing: a title of spaces made a push with neither title nor text (2026-12-12).
    value.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

fn unwrap(value: &Value) -> Option<Event<'_>> {
    let mut event = Event {
        session: None,
        block: None,
        name: value.get("type")?.as_str()?,
        payload: value.get("payload").unwrap_or(&Value::Null),
    };
    // At most a few envelopes deep.
    for _ in 0..4 {
        match event.name {
            "session_event" => {
                event.session =
                    text(event.payload, "session_id").map(str::to_owned).or(event.session);
                let inner = event.payload.get("event")?;
                event.name = inner.get("type")?.as_str()?;
                event.payload = inner.get("payload").unwrap_or(&Value::Null);
            }
            "block_event" => {
                event.block = text(event.payload, "block_id").map(str::to_owned).or(event.block);
                event.name = event.payload.get("name")?.as_str()?;
                event.payload = event.payload.get("payload").unwrap_or(&Value::Null);
            }
            _ => break,
        }
    }
    let name = event.name;
    event.name = name.rsplit('.').next().unwrap_or(name);
    Some(event)
}

/// A field the program reported, which the protocol sends in base64: decoded when it is that.
fn reported(value: &Value, key: &str) -> Option<String> {
    let raw = text(value, key)?;
    let looks_encoded = raw.len() % 4 == 0
        && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=');
    if looks_encoded
        && let Some(decoded) =
            devbox_core::base64::decode(raw).and_then(|b| String::from_utf8(b).ok())
        && !decoded.is_empty()
        && !decoded.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Some(decoded);
    }
    Some(raw.to_owned())
}

fn app_name(app: Option<&str>) -> String {
    match app {
        Some("claude-code" | "claude") => "Claude Code".to_owned(),
        Some("codex") => "Codex".to_owned(),
        Some(other) => other.to_owned(),
        None => "A program".to_owned(),
    }
}

fn one_line(text: &str, limit: usize) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= limit {
        line
    } else {
        line.chars().take(limit.saturating_sub(1)).collect::<String>() + "…"
    }
}

impl Watcher {
    /// A watcher that has seen nothing yet.
    #[must_use]
    pub fn new(rules: Rules) -> Self {
        Self { rules, labels: HashMap::new(), pwds: HashMap::new(), records: HashMap::new() }
    }

    /// Where something happened: the session's label and the terminal's directory.
    fn place(&self, event: &Event<'_>) -> String {
        let session = event.session.as_ref().map(|id| {
            self.labels
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.trim_start_matches("session:").chars().take(8).collect())
        });
        let pwd =
            event.block.as_ref().and_then(|block| self.pwds.get(block)).map(|path| {
                match path.strip_prefix(&self.rules.home) {
                    Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
                    _ => path.clone(),
                }
            });
        match (session, pwd) {
            (Some(session), Some(pwd)) => format!("{session} · {pwd}"),
            (Some(session), None) => session,
            (None, Some(pwd)) => pwd,
            (None, None) => String::new(),
        }
    }

    /// Takes one line of `rex events --json`; returns what to push.
    pub fn feed(&mut self, line: &str, now: Duration) -> Vec<Message> {
        let Ok(value) = serde_json::from_str::<Value>(line) else { return Vec::new() };
        let Some(event) = unwrap(&value) else { return Vec::new() };
        match event.name {
            "session_created" => {
                let session = event.payload.get("session").unwrap_or(event.payload);
                if let (Some(id), Some(label)) =
                    (text(session, "session_id"), text(session, "label"))
                {
                    self.labels.insert(id.to_owned(), label.to_owned());
                }
                Vec::new()
            }
            "session_label_changed" => {
                let id =
                    text(event.payload, "session_id").map(str::to_owned).or(event.session.clone());
                if let (Some(id), Some(label)) = (id, text(event.payload, "label")) {
                    self.labels.insert(id, label.to_owned());
                }
                Vec::new()
            }
            "session_destroyed" => {
                if let Some(id) = &event.session {
                    self.labels.remove(id);
                }
                Vec::new()
            }
            "pwd_changed" => {
                if let (Some(block), Some(pwd)) = (&event.block, text(event.payload, "pwd")) {
                    // A URL like file://host/home/dev/code/api.
                    let path = pwd
                        .strip_prefix("file://")
                        .map_or(pwd, |rest| rest.find('/').map_or("", |at| &rest[at..]));
                    self.pwds.insert(block.clone(), percent_decoded(path));
                }
                Vec::new()
            }
            "desktop_notification" => {
                let title = text(event.payload, "title").unwrap_or("Notification");
                let body = text(event.payload, "body").unwrap_or("");
                let place = self.place(&event);
                let body = [body, place.as_str()]
                    .iter()
                    .filter(|s| !s.trim().is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join("\n");
                // A notice with only a title still says where it came from.
                let body =
                    if body.is_empty() { "from a terminal of the VM".to_owned() } else { body };
                vec![Message::new(one_line(title, 120), body)]
            }
            "program_status_changed" => self.status(&event, now).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    fn status(&mut self, event: &Event<'_>, now: Duration) -> Option<Message> {
        let record = event.payload.get("record").filter(|r| r.is_object());
        let id = record
            .and_then(|r| text(r, "id"))
            .or_else(|| text(event.payload, "id"))
            .unwrap_or("")
            .to_owned();
        let key = (event.block.clone().unwrap_or_default(), id);
        let Some(record) = record else {
            // Cleared: the program ended or a new prompt began.
            self.records.remove(&key);
            return None;
        };
        let state = text(record, "state").unwrap_or("").to_owned();
        let place = self.place(event);
        let app = app_name(text(record, "app"));
        let msg = reported(record, "msg")
            .or_else(|| reported(record, "title"))
            .map(|m| one_line(&m, 400));
        let rules = self.rules.clone();
        let entry = self.records.entry(key).or_default();
        let before = std::mem::replace(&mut entry.state, state.clone());
        if before == state {
            return None;
        }
        let worked = entry.working_since.map(|since| now.saturating_sub(since));
        if state == "working" {
            entry.working_since = Some(now);
        } else {
            entry.working_since = None;
        }
        let message = match state.as_str() {
            "blocked" => {
                let what = match text(record, "kind") {
                    Some("permission") => "wants your permission",
                    Some("question") => "has a question",
                    Some("auth") => "needs you to sign in",
                    _ => "is waiting for you",
                };
                let mut message = Message::new(
                    format!("{app} needs you"),
                    lines(&[msg.as_deref().unwrap_or(what), &place]),
                );
                message.priority = Priority::High;
                message.tags = vec!["raising_hand".to_owned()];
                message
            }
            "done" | "error"
                if before == "working" && worked.is_some_and(|w| w >= rules.min_work) =>
            {
                let (title, tag) = if state == "done" {
                    (format!("{app} finished"), "white_check_mark")
                } else {
                    (format!("{app} failed"), "x")
                };
                let took = worked.map_or(0, |w| w.as_secs());
                let fallback = format!("after {}", minutes(took));
                let mut message =
                    Message::new(title, lines(&[msg.as_deref().unwrap_or(&fallback), &place]));
                message.tags = vec![tag.to_owned()];
                message
            }
            _ => return None,
        };
        if entry.last_push.is_some_and(|at| now.saturating_sub(at) < rules.cooldown) {
            return None;
        }
        entry.last_push = Some(now);
        Some(message)
    }
}

fn lines(parts: &[&str]) -> String {
    parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n")
}

fn minutes(secs: u64) -> String {
    if secs < 120 { format!("{secs}s") } else { format!("{} min", secs / 60) }
}

fn percent_decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Follows events from `open` until `stop` says so, pushing what the watcher decides. When the
/// events end or cannot be opened (Rex restarting, say), it opens them again after a pause that
/// doubles up to a minute. A push that fails is told to `log` and never stops anything.
pub fn follow(
    system: &dyn System,
    settings: &NtfySettings,
    watcher: &mut Watcher,
    open: &mut dyn FnMut() -> std::io::Result<Box<dyn BufRead>>,
    stop: &dyn Fn() -> bool,
    log: &mut dyn FnMut(&str),
) {
    let mut pause = Duration::from_secs(1);
    while !stop() {
        let opened = system.monotonic();
        match open() {
            Ok(events) => {
                for line in events.lines() {
                    let Ok(line) = line else { break };
                    for message in watcher.feed(&line, system.monotonic()) {
                        if let Err(error) = ntfy::publish(system, settings, &message) {
                            log(&format!("couldn't push \"{}\": {error}", message.title));
                        }
                    }
                    if stop() {
                        return;
                    }
                }
                log("the events of rex ended; following them again");
            }
            Err(error) => log(&format!("couldn't follow rex's events: {error}")),
        }
        if system.monotonic().saturating_sub(opened) > Duration::from_secs(60) {
            pause = Duration::from_secs(1);
        }
        if stop() {
            return;
        }
        system.sleep(pause);
        pause = (pause * 2).min(Duration::from_secs(60));
    }
}
