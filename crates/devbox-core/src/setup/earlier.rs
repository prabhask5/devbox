//! What an earlier devbox left on a server that this one has no use for: devbox 1's wake password,
//! push settings, pairing files and the server's own shell through the gateway, and devbox 2's SSH
//! server. The first `up` of this devbox leaves it all where it is, so that the earlier one, put
//! back when that `up` fails, finds what it had; the next one takes it away. None of it is turned
//! into something else or kept.

use std::path::{Path, PathBuf};

use super::{Action, Context, Paths, SetupError, Step, read, run};
use crate::system::System;

/// The first and last lines of devbox 1's block in the user's `authorized_keys` on the server.
const BEGIN: &str =
    "# >>> devbox host shell: the gateway's key; `devbox up --no-host-shell` takes it out";
const END: &str = "# <<< devbox host shell";

/// The files, whether they are there or not.
pub(crate) fn files(paths: &Paths) -> Vec<PathBuf> {
    let ssh = paths.gateway_ssh();
    let shell = ssh.join("host_shell_ed25519_key");
    vec![
        paths.etc.join("secrets.toml"),
        paths.etc.join("ntfy.toml"),
        paths.etc.join("host_authorized_keys"),
        paths.etc.join("pair.json"),
        paths.state.join("gateway/pair-received.json"),
        shell.with_extension("pub"),
        shell,
        paths.etc.join("authorized_keys"),
        command_file(paths),
        paths.etc.join("ssh-unban.json"),
        ssh.join("host_ed25519_key"),
        ssh.join("host_ed25519_key.pub"),
        ssh.join("keys-used.json"),
        ssh.join("keys-unsigned.json"),
    ]
}

/// Where devbox 2 wrote how the user types its commands, beside its SSH host's name.
pub(crate) fn command_file(paths: &Paths) -> PathBuf {
    paths.etc.join("ssh-host.json")
}

/// Whether the gateway that ran here last was an earlier devbox's, by the release `up` recorded; a
/// build without a release is this one.
fn was_there(remembered: &serde_json::Value) -> bool {
    remembered["gateway_release"]
        .as_str()
        .is_some_and(|tag| tag.starts_with("v1.") || tag.starts_with("v2."))
}

/// The table of devbox 1's config that turned the server's own shell on, as it stands in
/// `devbox.toml`, for as long as devbox 1 may come back; empty otherwise.
pub(crate) fn kept(c: &Context, remembered: &serde_json::Value) -> String {
    if !was_there(remembered) {
        return String::new();
    }
    let text = read(c.system, &c.paths.config()).unwrap_or_default();
    let table: Vec<&str> = text
        .lines()
        .skip_while(|line| line.trim() != "[host_shell]")
        .enumerate()
        .take_while(|(n, line)| *n == 0 || !line.starts_with('['))
        .map(|(_, line)| line.trim_end())
        .collect();
    if table.is_empty() { String::new() } else { format!("\n{}\n", table.join("\n").trim_end()) }
}

/// The step that takes it away, once this devbox has run here; `None` when there is nothing.
pub(crate) fn step(c: &Context, remembered: &serde_json::Value) -> Option<Step> {
    let mut step = Step::new(0, "Earlier devbox");
    let there: Vec<PathBuf> =
        files(c.paths).into_iter().filter(|path| c.system.exists(path)).collect();
    let user = block_of(c.system);
    if there.is_empty() && user.is_none() {
        return None;
    }
    if was_there(remembered) {
        step.say("some of its files are not used any more; they go at the next `devbox up`, so that it can come back if this one fails");
        return Some(step);
    }
    if !there.is_empty() {
        let list: Vec<String> = there.iter().map(|path| path.display().to_string()).collect();
        step.act(
            format!(
                "- delete what the earlier devbox used and nothing reads now: {}",
                list.join(", ")
            ),
            Action::Remove(there),
        );
    }
    if let Some(file) = user {
        step.act(
            format!(
                "- take the gateway's key out of {}: devbox's block, nothing else",
                file.display()
            ),
            Action::Unblock(file),
        );
    }
    Some(step)
}

/// The `authorized_keys` of a user of the server that holds an earlier devbox's block: the user who runs
/// this, or whoever `/home` has.
pub(crate) fn block_of(system: &dyn System) -> Option<PathBuf> {
    let invoking = system.env("SUDO_USER").filter(|user| !user.is_empty() && user != "root");
    let home = invoking
        .and_then(|user| run(system, "getent", &["passwd", &user]))
        .and_then(|line| line.trim().split(':').nth(5).map(PathBuf::from));
    let others = system
        .read_dir(Path::new("/home"))
        .unwrap_or_default()
        .into_iter()
        .map(|name| Path::new("/home").join(name));
    home.into_iter()
        .chain(others)
        .map(|home| home.join(".ssh/authorized_keys"))
        .find(|file| read(system, file).is_some_and(|text| text.lines().any(|line| line == BEGIN)))
}

/// `text` without devbox 1's block: every line from its first line to its last, each with its
/// line ending. What was around it stays exactly as it was.
fn without_block(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if !inside && bare == BEGIN {
            inside = true;
        } else if inside && bare == END {
            inside = false;
        } else if !inside {
            out.push_str(line);
        }
    }
    out
}

/// Takes the block out of `file`, and nothing else: a file that held nothing else is removed.
pub(crate) fn unblock(system: &dyn System, file: &Path) -> Result<(), SetupError> {
    let io = |err: std::io::Error| SetupError(format!("{}: {err}", file.display()));
    let Some(text) = read(system, file) else { return Ok(()) };
    let left = without_block(&text);
    if left == text {
        return Ok(());
    }
    if left.is_empty() {
        return system.remove_file(file).map_err(io);
    }
    let meta = system.metadata(file).map_err(io)?;
    system.write(file, left.as_bytes(), meta.mode).map_err(io)?;
    system.set_owner(file, meta.uid, meta.gid).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::{BEGIN, END, without_block};

    #[test]
    fn the_block_comes_out_and_what_was_around_it_stays() {
        let text = format!("ssh-ed25519 FAKE a\r\n{BEGIN}\nkey\n{END}\n\n# mine\nssh-rsa FAKE b");
        assert_eq!(without_block(&text), "ssh-ed25519 FAKE a\r\n\n# mine\nssh-rsa FAKE b");
        assert_eq!(without_block("nothing of devbox's\n"), "nothing of devbox's\n");
    }
}
