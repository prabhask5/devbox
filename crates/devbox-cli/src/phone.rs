//! What the devbox has to say to the user's phone. Nothing in the devbox reaches the gateway: a
//! notice is kept in the state directory, `devbox busy --json` has the ones of the last quarter
//! of an hour, and the gateway pushes each of them once (`BusyReport.Notices`), beside the pushes
//! of its own.

use std::path::Path;

use devbox_core::system::System;
use serde_json::{Value, json};

/// Where they are kept.
const FILE: &str = "notices.json";

/// How long a notice is given to the gateway, in seconds: it asks every 15 seconds, and once more
/// after the maintenance.
const FOR: u64 = 15 * 60;

/// Keeps a notice for the gateway: `about` is what it is about, of which one is told in
/// `at_most_every` seconds.
pub(crate) fn tell(
    system: &dyn System,
    state_dir: &Path,
    (about, at_most_every): (&str, u64),
    title: &str,
    text: &str,
) {
    let now = crate::unix_now(system);
    let mut kept = read(system, state_dir);
    if kept
        .iter()
        .any(|one| one["about"] == about && now.saturating_sub(at(one)) < at_most_every.max(FOR))
    {
        return;
    }
    kept.retain(|one| one["about"] != about && now.saturating_sub(at(one)) < 24 * 60 * 60);
    kept.push(json!({"about": about, "at": now, "title": title, "text": text}));
    let _ = system.create_dir_all(state_dir, 0o755);
    let _ = system.write(&state_dir.join(FILE), format!("{}\n", json!(kept)).as_bytes(), 0o644);
}

/// The notices of the last quarter of an hour, for `devbox busy --json`.
pub(crate) fn recent(system: &dyn System, state_dir: &Path) -> Vec<Value> {
    let now = crate::unix_now(system);
    read(system, state_dir)
        .into_iter()
        .filter(|one| now.saturating_sub(at(one)) < FOR)
        .map(|one| {
            json!({
                "id": format!("{}@{}", one["about"].as_str().unwrap_or_default(), at(&one)),
                "title": one["title"], "text": one["text"],
            })
        })
        .collect()
}

fn read(system: &dyn System, state_dir: &Path) -> Vec<Value> {
    system
        .read(&state_dir.join(FILE))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

fn at(one: &Value) -> u64 {
    one["at"].as_u64().unwrap_or(0)
}
