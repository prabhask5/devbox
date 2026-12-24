//! `devbox nudge`: how the VM reaches the gateway at once. Nothing in the VM can reach the
//! gateway itself (it listens on the host, and a listener for the VM would need a credential of
//! its own), so the gateway keeps `devbox nudge --wait` waiting in the VM over the SSH it already
//! has, and whatever in the VM asks it for something pokes it ([`poke`]): `devbox sleep`,
//! `devbox awake keep` and `stop`, an agent's hook saying it works or waits, `devbox clean`. The
//! waiting command answers within a tenth of a second, and the gateway asks `devbox busy` afresh
//! at once (ARCHITECTURE.md § Gateway).
//!
//! What the gateway then does with a sleep the VM asked for comes back the same way:
//! `devbox nudge --answer` writes it where `devbox sleep` waits for it ([`answered`]). What the
//! gateway says on the terminals (`devbox nudge --tell`) is [`crate::notice`].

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
/// The warning the gateway said last, while it holds: when it was said and until when it holds
/// (Unix seconds, by the VM's clock), and the terminal a key was typed in since, once one was.
pub const WARNED_FILE: &str = "warned";
/// How often the waiting command looks at the terminals while a warning is said.
const TYPED_LOOK: Duration = Duration::from_millis(300);
/// The kernel moves a terminal's input time only when it is 8 s or more behind
/// (`tty_update_time`, against timing a person's keys), so a key just before the warning hides
/// one just after it: a key up to this long before the warning counts as one during it.
const INPUT_GRAIN: u64 = 8;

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
///
/// While a warning is said ([`warned`]), a key in any terminal of the user is a poke too
/// ([`typed`], looked for every [`TYPED_LOOK`], with what `watch` saw of the terminals between
/// two looks): Rex's connection has no pty at the gateway, so the gateway sees no key of a Rex
/// terminal itself. And the warning's seconds are counted down on the shells
/// that show it ([`crate::notice::tick`]).
pub fn wait(
    system: &dyn System,
    (state_dir, home, proc): (&Path, &Path, &Path),
    (at_prompt, watch): (&dyn Fn() -> std::collections::BTreeSet<String>, &mut Watch),
    limit: Duration,
    after: Option<&str>,
    stdout: &mut dyn Write,
) -> ExitCode {
    let seen = after.map(str::to_owned).or_else(|| stamp(system, state_dir));
    let began = system.monotonic();
    // At its first look, and then every `TYPED_LOOK`.
    let mut looked: Option<Duration> = None;
    loop {
        let since = system.monotonic().saturating_sub(began);
        let warned = system.exists(&state_dir.join(WARNED_FILE));
        if warned {
            watch.look();
        } else {
            watch.forget();
        }
        if warned && looked.is_none_or(|looked| since.saturating_sub(looked) >= TYPED_LOOK) {
            looked = Some(since);
            crate::notice::tick(system, state_dir, proc, None);
            if typed(system, state_dir, home, at_prompt, Some(&mut *watch))
                .is_some_and(|typed| typed.new)
            {
                poke(system, state_dir);
            }
        }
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

/// Keeps that the gateway warned every terminal of a sleep in `seconds` (`--tell --warning`), or
/// forgets it (any other notice: it was kept awake, or its memory is being saved).
pub fn warned(system: &dyn System, state_dir: &Path, seconds: Option<u64>) {
    let path = state_dir.join(WARNED_FILE);
    match seconds {
        Some(seconds) => {
            let now = unix(system);
            let _ = system.create_dir_all(state_dir, 0o755);
            // A little longer than the warning: the gateway acts at its next look.
            let _ =
                system.write(&path, format!("{now}\t{}\n", now + seconds + 30).as_bytes(), 0o644);
        }
        None => {
            let _ = system.remove_file(&path);
        }
    }
}

fn unix(system: &dyn System) -> u64 {
    system.now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// A key typed in a terminal while a warning is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    /// The terminal, like `pts/3`.
    pub terminal: String,
    /// Whether this look found it: the gateway is poked once for it.
    pub new: bool,
}

/// How long after a program wrote on its terminal what it reads there is taken for the
/// terminal's answer (a cursor position, a colour, the device's attributes) and not for a key.
const ANSWER_WITHIN: Duration = Duration::from_millis(200);

/// How far apart two inputs a program had not asked for must be read to be someone typing. One
/// alone is as often the terminal saying that its window lost the focus: Claude Code and Codex
/// ask to be told (measured, ARCHITECTURE.md § Outside programs), and going to another tab to
/// look at the warning is what sends it.
const TWICE_APART: Duration = Duration::from_millis(500);

/// One thing the kernel told of a watched terminal: when, which watch, and what.
type Told = (std::time::Instant, i32, rustix::fs::inotify::ReadFlags);

/// What one terminal's programs did while the gateway's wait watched it.
#[derive(Default)]
struct Watched {
    /// When a program last wrote on it.
    wrote: Option<std::time::Instant>,
    /// When a program first read from it something it had not just asked for.
    first: Option<std::time::Instant>,
    /// Whether it read such input again, [`TWICE_APART`] or more after the first.
    key: bool,
    /// Whether a program read from it at all since its input time was last accounted for.
    read: bool,
    /// Its input time when the watch began, or when what moved it was last accounted for.
    input: Option<u64>,
    /// Whether the look before found its input time moved with nothing read from it.
    moved: bool,
}

/// The terminals of the user as the gateway's wait watches them while a warning is said: every
/// read and write on each (inotify on its `/dev/pts` entry, which the kernel tells of each
/// `read` and `write` of the programs on it, in their order). The input time alone cannot tell
/// a key from what a terminal answers by itself, and the kernel moves it only once in eight
/// seconds: a program that asks its terminal something every second keeps it moving, and a key
/// between two answers moves nothing (taken for a key, such answers would read "kept awake: typing
/// in a Rex terminal" with nobody typing, under an agent that waits). Only on the machine itself
/// ([`Watch::real`]): a `System` of a test's has no terminals to watch.
#[derive(Default)]
pub struct Watch {
    inotify: Option<std::sync::Arc<std::os::fd::OwnedFd>>,
    /// What the kernel told of, each with the moment it did and the watch it is of: taken off
    /// the descriptor as it comes, by a thread of its own. An answer follows its question by
    /// a millisecond, and a look comes when the wait gets to it, which on a busy machine is
    /// later than [`ANSWER_WITHIN`].
    told: std::sync::Arc<std::sync::Mutex<Vec<Told>>>,
    terminals: std::collections::HashMap<i32, String>,
    seen: std::collections::HashMap<String, Watched>,
}

impl Watch {
    /// A watch on this machine's terminals. One that cannot be made watches nothing, and only
    /// a shell at its prompt then says that a key was typed.
    #[must_use]
    pub fn real() -> Self {
        use rustix::fs::inotify::{CreateFlags, Reader, init};
        let Ok(inotify) = init(CreateFlags::CLOEXEC) else { return Self::default() };
        let inotify = std::sync::Arc::new(inotify);
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (from, to) = (std::sync::Arc::clone(&inotify), std::sync::Arc::clone(&told));
        // For as long as this process: it waits where nothing is told.
        let reads = std::thread::Builder::new().name("terminals".to_owned()).spawn(move || {
            let mut buffer = [std::mem::MaybeUninit::<u8>::uninit(); 4096];
            let mut events = Reader::new(&*from, &mut buffer);
            loop {
                match events.next() {
                    Ok(event) => {
                        let one = (std::time::Instant::now(), event.wd(), event.events());
                        to.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(one);
                    }
                    Err(error) if error == rustix::io::Errno::INTR => {}
                    Err(_) => break,
                }
            }
        });
        if reads.is_err() {
            return Self::default();
        }
        Self { inotify: Some(inotify), told, ..Self::default() }
    }

    /// No warning is said: what was seen during the last one says nothing about the next, and
    /// nothing is watched until then.
    fn forget(&mut self) {
        if let Some(inotify) = &self.inotify {
            for watch in self.terminals.keys() {
                let _ = rustix::fs::inotify::remove_watch(&**inotify, *watch);
            }
        }
        self.terminals.clear();
        self.seen.clear();
        self.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    /// Begins to watch `terminal` (`pts/3`), whose input time is `input` now.
    fn add(&mut self, terminal: &str, input: u64) {
        use rustix::fs::inotify::{WatchFlags, add_watch};
        let Some(inotify) = self.inotify.as_deref() else { return };
        if self.seen.contains_key(terminal) {
            return;
        }
        let path = format!("/dev/{terminal}");
        if let Ok(watch) =
            add_watch(inotify, path.as_str(), WatchFlags::ACCESS | WatchFlags::MODIFY)
        {
            self.terminals.insert(watch, terminal.to_owned());
            self.seen
                .insert(terminal.to_owned(), Watched { input: Some(input), ..Watched::default() });
        }
    }

    /// Takes in what happened on the terminals since the last look, in its order, each at the
    /// moment the kernel told of it.
    fn look(&mut self) {
        use rustix::fs::inotify::ReadFlags;
        let told = std::mem::take(
            &mut *self.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for (at, watch, what) in told {
            let Some(terminal) = self.terminals.get(&watch) else { continue };
            if what.contains(ReadFlags::IGNORED) {
                // The terminal closed.
                self.seen.remove(terminal);
                self.terminals.remove(&watch);
                continue;
            }
            let Some(seen) = self.seen.get_mut(terminal) else { continue };
            if what.contains(ReadFlags::MODIFY) {
                seen.wrote = Some(at);
            }
            if what.contains(ReadFlags::ACCESS) {
                seen.read = true;
                // What is read just after the program wrote is the terminal's answer to it.
                if seen.wrote.is_none_or(|wrote| at.duration_since(wrote) >= ANSWER_WITHIN) {
                    match seen.first {
                        None => seen.first = Some(at),
                        Some(first) => seen.key |= at.duration_since(first) >= TWICE_APART,
                    }
                }
            }
        }
    }

    /// Whether someone types in `terminal`, whose input time is `input` now: its program read,
    /// twice, something it had not just asked its terminal for; or the input time moved while nothing
    /// was read from the terminal's own entry, over two looks, which is a program that reads
    /// its keys from `/dev/tty` (a pager).
    fn key(&mut self, terminal: &str, input: u64) -> bool {
        let Some(seen) = self.seen.get_mut(terminal) else { return false };
        if seen.key {
            return true;
        }
        if seen.input.is_some_and(|before| input > before) {
            if seen.read {
                // Moved by what was read, and none of that was a key.
                seen.input = Some(input);
                seen.read = false;
                seen.moved = false;
            } else if seen.moved {
                return true;
            } else {
                seen.moved = true;
            }
        }
        false
    }
}

/// The terminal of the user a key was typed in since the gateway's warning, while the warning
/// holds. Found once, it is kept with the warning, so that `devbox busy`, asked next, says the
/// same terminal. A key is, of a pty under `/dev/pts` that the user owns:
///
/// - where a shell waits at its prompt (`at_prompt`), an input time (`stat`'s access time,
///   which the kernel moves when a program reads what was typed, and never for what is
///   printed) that is the warning's or later: a shell at its prompt asks its terminal nothing,
///   so what it reads was typed;
/// - where anything else is in front, what `watch` saw ([`Watch`]): input the program read
///   without having written to its terminal in the [`ANSWER_WITHIN`] before, twice and
///   [`TWICE_APART`]. What a terminal answers by itself follows the program's question at
///   once, and is no key; nor is one report that its window lost the focus.
#[must_use]
pub fn typed(
    system: &dyn System,
    state_dir: &Path,
    home: &Path,
    at_prompt: &dyn Fn() -> std::collections::BTreeSet<String>,
    mut watch: Option<&mut Watch>,
) -> Option<Typed> {
    let path = state_dir.join(WARNED_FILE);
    let kept = String::from_utf8_lossy(&system.read(&path).ok()?).trim().to_owned();
    let mut parts = kept.split('\t');
    let said: u64 = parts.next()?.parse().ok()?;
    let until: u64 = parts.next()?.parse().ok()?;
    if !(said..=until).contains(&unix(system)) {
        return None;
    }
    if let Some(terminal) = parts.next().filter(|terminal| !terminal.is_empty()) {
        return Some(Typed { terminal: terminal.to_owned(), new: false });
    }
    let owner = system.metadata(home).ok()?.uid;
    let pts = Path::new("/dev/pts");
    let mut terminals: Vec<String> = system
        .read_dir(pts)
        .unwrap_or_default()
        .into_iter()
        .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()))
        .filter(|name| system.metadata(&pts.join(name)).is_ok_and(|pty| pty.uid == owner))
        .map(|name| format!("/dev/pts/{name}"))
        .collect();
    if terminals.is_empty() {
        return None;
    }
    terminals.sort();
    // `stat`, because the input time is not among what `System::metadata` gives.
    let mut args = vec!["-c".to_owned(), "%X %n".to_owned()];
    args.append(&mut terminals);
    let times = system.run(&devbox_core::system::Command::new("stat", args)).ok()?;
    let times: Vec<(u64, String)> = String::from_utf8_lossy(&times.stdout)
        .lines()
        .filter_map(|line| {
            let (at, name) = line.split_once(' ')?;
            Some((at.parse::<u64>().ok()?, name.strip_prefix("/dev/")?.to_owned()))
        })
        .collect();
    let prompts = at_prompt();
    let mut found: Vec<&(u64, String)> = Vec::new();
    for time in &times {
        let (at, terminal) = time;
        let watched = watch.as_deref_mut().is_some_and(|watch| {
            watch.add(terminal, *at);
            watch.key(terminal, *at)
        });
        if watched || (prompts.contains(terminal) && at + INPUT_GRAIN >= said) {
            found.push(time);
        }
    }
    let (_, terminal) = found.into_iter().max()?.clone();
    let _ = system.write(&path, format!("{said}\t{until}\t{terminal}\n").as_bytes(), 0o644);
    Some(Typed { terminal, new: true })
}
