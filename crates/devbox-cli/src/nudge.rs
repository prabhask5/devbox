//! `devbox nudge`: how the VM reaches the gateway at once. Nothing in the VM can reach the
//! gateway itself (it listens on the host, and a listener for the VM would need a credential of
//! its own), so the gateway keeps `devbox nudge --wait` waiting in the VM over the SSH it already
//! has, and whatever in the VM asks it for something pokes it ([`poke`]): `devbox sleep`,
//! `devbox awake keep` and `stop`, an agent's hook saying it works or waits, `devbox clean`. The
//! waiting command answers within a tenth of a second, and the gateway asks `devbox busy` afresh
//! at once (ARCHITECTURE.md § Gateway).
//!
//! What the gateway then does with a sleep the VM asked for comes back the same way:
//! `devbox nudge --answer` writes it where `devbox sleep` waits for it ([`answered`]).

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use devbox_core::system::System;
use serde_json::{Value, json};

/// The poke, in the VM's state directory: a stamp that changes at every poke.
pub const FILE: &str = "nudge";
/// What the gateway answered to the last sleep the VM asked for.
pub const ANSWER_FILE: &str = "gateway-answer.json";
/// How often the waiting command looks at the poke.
const LOOK: Duration = Duration::from_millis(100);

fn stamp(system: &dyn System, state_dir: &Path) -> Option<String> {
    system
        .read(&state_dir.join(FILE))
        .ok()
        .map(|data| String::from_utf8_lossy(&data).trim().to_owned())
        .filter(|stamp| !stamp.is_empty())
}

/// Tells the gateway that something in the VM asked it for something. A poke that cannot be
/// written leaves the gateway's look every 15 seconds, which still comes.
pub fn poke(system: &dyn System, state_dir: &Path) {
    let now =
        system.now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis());
    let mut stamp = format!("{now}.{}", system.monotonic().as_nanos());
    // Never the stamp before, even within one tick of the clock: the wait looks for a change.
    if let Some(before) = self::stamp(system, state_dir).filter(|before| before.starts_with(&stamp))
    {
        let count = before.rsplit_once('+').and_then(|(_, n)| n.parse::<u64>().ok()).unwrap_or(0);
        stamp = format!("{stamp}+{}", count + 1);
    }
    let _ = system.create_dir_all(state_dir, 0o755);
    let _ = system.write(&state_dir.join(FILE), format!("{stamp}\n").as_bytes(), 0o644);
}

/// `devbox nudge --wait <seconds> [--after <stamp>]`: prints `nudged <stamp>` as soon as the
/// poke differs from `after` (from what it was when this began, without `after`), or `quiet`
/// after `limit`. The gateway passes the stamp it was last told, so a poke between two waits is
/// not missed.
pub fn wait(
    system: &dyn System,
    state_dir: &Path,
    limit: Duration,
    after: Option<&str>,
    stdout: &mut dyn Write,
) -> ExitCode {
    let seen = after.map(str::to_owned).or_else(|| stamp(system, state_dir));
    let began = system.monotonic();
    loop {
        let now = stamp(system, state_dir);
        if now.is_some() && now != seen {
            let _ = writeln!(stdout, "nudged {}", now.unwrap_or_default());
            return ExitCode::SUCCESS;
        }
        if system.monotonic().saturating_sub(began) >= limit {
            let _ = writeln!(stdout, "quiet");
            return ExitCode::SUCCESS;
        }
        system.sleep(LOOK);
    }
}

/// `devbox nudge --answer`, with `{"at": <the request's>, "text": "…", "began": bool}` on
/// stdin: what the gateway did with a sleep the VM asked for.
pub fn answer(
    system: &dyn System,
    state_dir: &Path,
    input: &[u8],
    stderr: &mut dyn Write,
) -> ExitCode {
    let Ok(answer) = serde_json::from_slice::<Value>(input) else {
        let _ = writeln!(stderr, "devbox nudge --answer: not the gateway's answer");
        return ExitCode::from(crate::EXIT_FAILED);
    };
    let mut kept = json!({
        "at": answer["at"].as_i64().unwrap_or(0),
        "text": answer["text"].as_str().unwrap_or_default(),
        "began": answer["began"].as_bool().unwrap_or(false),
    });
    // A sleep under way: its step, when it began and how long it takes, in the gateway's clock
    // with its "now" beside them.
    for key in ["step", "step_began", "now", "expect_ms"] {
        if !answer[key].is_null() {
            kept[key] = answer[key].clone();
        }
    }
    let _ = system.create_dir_all(state_dir, 0o755);
    match system.write(&state_dir.join(ANSWER_FILE), format!("{kept}\n").as_bytes(), 0o644) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(stderr, "devbox nudge --answer: {error}");
            ExitCode::from(crate::EXIT_FAILED)
        }
    }
}

/// The gateway's answer to the request made at `at` (Unix ms): what it said, and whether the
/// sleep began.
#[must_use]
pub fn answered(system: &dyn System, state_dir: &Path, at: i64) -> Option<(String, bool)> {
    answer_of(system, state_dir, at).map(|answer| (answer.text, answer.began))
}

/// The gateway's whole answer to the request made at `at`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// What it said.
    pub text: String,
    /// Whether the sleep began.
    pub began: bool,
    /// The sleep's step: maintenance, looking or saving.
    pub step: Option<String>,
    /// How long the step has run, by the gateway's clock when it answered, in ms.
    pub step_ms: u64,
    /// How long saving the memory took the last time, in ms.
    pub expect_ms: Option<u64>,
}

/// [`answered`], with the sleep's step.
#[must_use]
pub fn answer_of(system: &dyn System, state_dir: &Path, at: i64) -> Option<Answer> {
    let data = system.read(&state_dir.join(ANSWER_FILE)).ok()?;
    let answer: Value = serde_json::from_slice(&data).ok()?;
    (answer["at"].as_i64() == Some(at)).then(|| Answer {
        text: answer["text"].as_str().unwrap_or_default().to_owned(),
        began: answer["began"].as_bool().unwrap_or(false),
        step: answer["step"].as_str().map(str::to_owned),
        step_ms: answer["now"]
            .as_i64()
            .zip(answer["step_began"].as_i64())
            .and_then(|(now, began)| u64::try_from(now - began).ok())
            .unwrap_or(0),
        expect_ms: answer["expect_ms"].as_u64(),
    })
}

/// `devbox nudge --tell`: the gateway's notice, on every terminal of the user in the VM (a pty
/// under `/dev/pts` that the user owns, as the home is): Rex's terminals and `ssh devbox`'s
/// sessions alike, which the gateway cannot write to itself, since the Rex app speaks its own
/// protocol over its connection. One line, on a line of its own, and nothing else. Prints how many
/// terminals were told.
pub fn tell(system: &dyn System, home: &Path, text: &[u8], stdout: &mut dyn Write) -> ExitCode {
    let text = String::from_utf8_lossy(text);
    // One line of plain text: nothing the gateway sends moves the cursor or colours the screen.
    let text: String = text.trim().chars().filter(|c| !c.is_control()).take(400).collect();
    let mut told = 0;
    if let (false, Ok(owner)) = (text.is_empty(), system.metadata(home)) {
        let line = format!("\r\n\x1b[1m{text}\x1b[0m\r\n");
        let pts = Path::new("/dev/pts");
        for name in system.read_dir(pts).unwrap_or_default() {
            if !name.bytes().all(|b| b.is_ascii_digit()) {
                continue; // ptmx
            }
            let path = pts.join(&name);
            if system.metadata(&path).is_ok_and(|pty| pty.uid == owner.uid)
                && system.append(&path, line.as_bytes(), 0o620).is_ok()
            {
                told += 1;
            }
        }
    }
    let _ = writeln!(stdout, "{{\"told\":{told},\"v\":1}}");
    ExitCode::SUCCESS
}
