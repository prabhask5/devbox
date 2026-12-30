//! The gateway's notice on the terminals of the VM: an idle sleep's warning with its seconds,
//! that it was kept awake, that its memory is being saved, that it is awake again.
//!
//! Nothing writes into a terminal from outside: bytes written into a pty land wherever the
//! program in front has its cursor, over an agent's screen or after a shell's prompt, which is
//! then gone. A shell draws the line itself. Its hook (`notice.bash`, which `devbox session env`
//! prints for `~/.bashrc` to evaluate) puts the shell in [`SHELLS`], and [`tell`] writes the
//! notice down ([`FILE`]) and sends each shell that is in front of its terminal `SIGWINCH`: the
//! one signal whose trap bash runs while it waits for a key. The shell draws the line over its
//! prompt, has readline draw the prompt and what is typed again under it
//! (`devbox session redraw`, until readline has), and says that it drew. A terminal without such a shell in front
//! (an agent, an editor, a pager, a build, the editor's own terminals) gets nothing at all.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use devbox_core::system::{Command, System};

use crate::busy;

/// The hook a shell evaluates, after the two paths it needs.
const HOOK: &str = include_str!("notice.bash");

/// The notice, in the VM's state directory: `<id>\t<step>\t<kind>\t<until>\t<columns>`, the
/// line, and `end`. The step changes when the same notice is drawn again in place (a
/// warning's seconds); `until` is when it is no longer drawn (Unix seconds).
pub const FILE: &str = "notice";
/// The shells that draw notices, one file each, named by the shell's process: when the process
/// started (as `/proc/<pid>/stat` says it), and the notice it drew last.
pub const SHELLS: &str = "shells";
/// The time that is counted down on the terminals ([`Counts`]): the notice it is in, when it is
/// over and until when it is drawn (Unix seconds), the line before and after it, and `save` when
/// it is a save's.
const COUNTDOWN_FILE: &str = "notice-countdown";

/// What a notice's line counts down, with the seconds it has left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counts {
    /// The warning of an idle sleep: ` in 60s`, and ` now` once it is due.
    Warning(u64),
    /// The save of the memory, by the last one's length: `about 1m 13s`, and `a few more
    /// seconds` past it.
    Save(u64),
}

impl Counts {
    fn left(self) -> u64 {
        match self {
            Self::Warning(left) | Self::Save(left) => left,
        }
    }

    /// The time as the line says it.
    fn says(self) -> String {
        match self {
            Self::Warning(0) => " now".to_owned(),
            Self::Warning(left) => format!(" in {left}s"),
            Self::Save(0) => "a few more seconds".to_owned(),
            Self::Save(left) => {
                format!("about {}", devbox_core::ui::duration(Duration::from_secs(left)))
            }
        }
    }

    /// The line before and after its time. The save's is found by where it stands, not by its
    /// number: the clock can be a second further than when the gateway wrote it.
    fn around(self, line: &str) -> Option<(&str, &str)> {
        match self {
            Self::Warning(_) => line.split_once(&self.says()),
            Self::Save(_) => {
                let (before, rest) = line.split_once("(about ")?;
                let (_, after) = rest.split_once(')')?;
                Some((&line[..=before.len()], &line[line.len() - after.len() - 1..]))
            }
        }
    }

    /// How long past its end the line is still counted: the gateway goes on at its next look,
    /// and a save can take longer than the last one.
    fn past(self) -> u64 {
        match self {
            Self::Warning(_) => 30,
            Self::Save(_) => 600,
        }
    }
}

/// How long a line that is not a warning is still drawn by a shell that comes to its prompt.
const HOLDS: u64 = 20;
/// How long [`tell`] waits for the shells to say that they drew.
const DRAWN_WAIT: Duration = Duration::from_millis(600);
/// How often it looks.
const DRAWN_LOOK: Duration = Duration::from_millis(20);
/// A shell that has not drawn by then is sent the signal once more.
const AGAIN_AFTER: Duration = Duration::from_millis(200);
/// How long `devbox session redraw` waits for the shell to answer.
const REDRAW_WAIT: Duration = Duration::from_millis(500);
/// How often it changes the window's size until readline has taken it.
const REDRAW_TRIES: u32 = 3;

/// What `devbox session env` prints for every shell: where the notice is and which devbox
/// draws the prompt again, then the hook.
#[must_use]
pub fn hook(state_dir: &Path, devbox: &Path) -> String {
    let quote = devbox_core::sessions::sh_quote;
    format!(
        "__devbox_dir={}\n__devbox_bin={}\n{HOOK}",
        quote(&state_dir.display().to_string()),
        quote(&devbox.display().to_string())
    )
}

fn unix(system: &dyn System) -> u64 {
    system.now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// What a new notice is known by: the clock, and never the id of the notice before, even within
/// one tick of it. A shell draws an id once, so a second notice with the same one would be
/// taken for drawn and shown nowhere.
fn id(system: &dyn System, state_dir: &Path) -> String {
    let id = system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_micros())
        .to_string();
    let before = system.read(&state_dir.join(FILE)).unwrap_or_default();
    let before = String::from_utf8_lossy(&before);
    let before = before.split('\t').next().unwrap_or_default();
    match before.split_once('+') {
        _ if before == id => format!("{id}+1"),
        Some((same, count)) if same == id => {
            format!("{id}+{}", count.parse::<u64>().unwrap_or(0) + 1)
        }
        _ => id,
    }
}

/// One line of plain text: nothing the gateway sends moves the cursor or colours the screen.
fn plain(text: &[u8]) -> String {
    String::from_utf8_lossy(text).trim().chars().filter(|c| !c.is_control()).take(400).collect()
}

fn write(system: &dyn System, state_dir: &Path, header: (&str, u64, &str, u64), line: &str) {
    let (id, step, kind, until) = header;
    let columns = line.chars().count();
    let _ = system.create_dir_all(&state_dir.join(SHELLS), 0o700);
    let _ = system.write(
        &state_dir.join(FILE),
        format!("{id}\t{step}\t{kind}\t{until}\t{columns}\n{line}\nend\n").as_bytes(),
        0o600,
    );
}

/// The shells that draw notices and are in front of their terminal now, by process. A file
/// whose process is gone, or is another by now, is removed.
fn shells(system: &dyn System, state_dir: &Path, proc: &Path) -> Vec<u32> {
    let dir = state_dir.join(SHELLS);
    let mut found = Vec::new();
    for name in system.read_dir(&dir).unwrap_or_default() {
        let Ok(pid) = name.parse::<u32>() else { continue };
        let kept = system.read(&dir.join(&name)).unwrap_or_default();
        let started = String::from_utf8_lossy(&kept)
            .split_whitespace()
            .next()
            .and_then(|start| start.parse::<u64>().ok());
        match busy::shell(system, proc, pid) {
            // A shell writes its file anew when it has drawn: one that is empty is being written.
            Some(shell) if started.is_none_or(|start| start == shell.start) => {
                if shell.front && !shell.editor {
                    found.push(pid);
                }
            }
            _ => {
                let _ = system.remove_file(&dir.join(&name));
                let _ = system.remove_file(&dir.join(format!("{name}.redraw")));
            }
        }
    }
    found.sort_unstable();
    found
}

/// Has each of `shells` look at the notice.
fn signal(system: &dyn System, shells: &[u32]) {
    if shells.is_empty() {
        return;
    }
    let mut arguments = vec!["-WINCH".to_owned()];
    arguments.extend(shells.iter().map(u32::to_string));
    let _ = system.run(&Command::new("kill", arguments));
}

/// Whether the shell `pid` said that it drew the notice `id`.
fn drew(system: &dyn System, state_dir: &Path, pid: u32, id: &str) -> bool {
    system
        .read(&state_dir.join(SHELLS).join(pid.to_string()))
        .is_ok_and(|kept| String::from_utf8_lossy(&kept).split_whitespace().nth(1) == Some(id))
}

/// `devbox nudge --tell`: the gateway's notice, drawn by every shell of the user that waits at
/// its prompt, and by nothing else. With `counts`, [`tick`] counts the time the line says down in
/// place. Prints how many shells drew it.
pub fn tell(
    system: &dyn System,
    (state_dir, proc): (&Path, &Path),
    text: &[u8],
    counts: Option<Counts>,
    stdout: &mut dyn Write,
) -> ExitCode {
    let line = plain(text);
    let mut told = 0;
    if !line.is_empty() {
        let now = unix(system);
        let id = id(system, state_dir);
        let countdown = state_dir.join(COUNTDOWN_FILE);
        let _ = system.remove_file(&countdown);
        if let Some(counts) = counts {
            let seconds = counts.left();
            let until = now + seconds + counts.past();
            // `warning` is what the shells call a line they draw again in place.
            write(system, state_dir, (&id, seconds, "warning", until), &line);
            // The time is counted where the line says it, when it does.
            if let Some((before, after)) = counts.around(&line) {
                let save = if matches!(counts, Counts::Save(_)) { "save" } else { "" };
                let kept = format!("{id}\t{}\t{until}\t{before}\t{after}\t{save}\n", now + seconds);
                let _ = system.write(&countdown, kept.as_bytes(), 0o600);
            }
        } else {
            write(system, state_dir, (&id, 0, "line", now + HOLDS), &line);
        }
        let shells = shells(system, state_dir, proc);
        signal(system, &shells);
        let began = system.monotonic();
        let mut again = false;
        loop {
            told = shells.iter().filter(|pid| drew(system, state_dir, **pid, &id)).count();
            let waited = system.monotonic().saturating_sub(began);
            if told == shells.len() || waited >= DRAWN_WAIT {
                break;
            }
            if !again && waited >= AGAIN_AFTER {
                again = true;
                let late: Vec<u32> = shells
                    .iter()
                    .copied()
                    .filter(|pid| !drew(system, state_dir, *pid, &id))
                    .collect();
                signal(system, &late);
            }
            system.sleep(DRAWN_LOOK);
        }
    }
    let _ = writeln!(stdout, "{{\"told\":{told},\"v\":1}}");
    ExitCode::SUCCESS
}

/// Counts the time of a warning or a save down on the shells that show it: called while the
/// gateway's wait runs in the VM, and at each of its looks during a save (the VM runs until the
/// save ends), it writes the line again when the time has changed, and the shells draw it in the
/// place of the one before. `save` is what the gateway says a save has left at that look;
/// without it, a warning's own clock counts.
pub fn tick(system: &dyn System, state_dir: &Path, proc: &Path, save: Option<u64>) {
    let Ok(kept) = system.read(&state_dir.join(COUNTDOWN_FILE)) else { return };
    let kept = String::from_utf8_lossy(&kept);
    let mut parts = kept.trim_end_matches('\n').split('\t');
    let (Some(id), Some(at), Some(until), Some(before), Some(after)) =
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return;
    };
    if save.is_some() != (parts.next() == Some("save")) {
        return;
    }
    let (Ok(at), Ok(until)) = (at.parse::<u64>(), until.parse::<u64>()) else { return };
    let now = unix(system);
    if now > until {
        return;
    }
    let left = save.unwrap_or(at.saturating_sub(now));
    // Only the notice the countdown is of, and only a second it does not show yet.
    let shown = system.read(&state_dir.join(FILE)).unwrap_or_default();
    let shown = String::from_utf8_lossy(&shown);
    let mut header = shown.lines().next().unwrap_or_default().split('\t');
    if header.next() != Some(id) {
        return;
    }
    if header.next() == Some(left.to_string().as_str()) {
        // A signal that reaches bash just before it waits for a key is seen at the next one: a
        // save's looks are seconds apart, so each sends one. A shell that drew this does nothing.
        if save.is_some() {
            signal(system, &shells(system, state_dir, proc));
        }
        return;
    }
    let says = save.map_or(Counts::Warning(left), Counts::Save).says();
    write(system, state_dir, (id, left, "warning", until), &format!("{before}{says}{after}"));
    signal(system, &shells(system, state_dir, proc));
}

/// `devbox session redraw <shell>`: has the shell that called it draw its prompt, and what is
/// typed at it, again where the cursor is. Readline does that when it takes its window for
/// another size, and for nothing else a program can do from outside it, so the terminal is made
/// one row taller and, once the shell has answered that readline took it for that (its trap
/// writes the rows readline counts into the file this makes), as it was: readline draws for
/// each. That a trap ran says nothing: it runs for every signal, whoever sent it, and two
/// changes of the size that the shell looks at once are none. So when the terminal's client
/// set the size meanwhile (Rex sets it whenever the app asks, also for the size it has), or
/// the shell did not answer in time, it is done again, [`REDRAW_TRIES`] times at most. A size
/// someone else set is left alone. On the terminal this was started on only: never a
/// `System`'s.
pub fn redraw(state_dir: &Path, shell: u32) -> ExitCode {
    use rustix::termios::{Winsize, tcgetwinsize, tcsetwinsize};
    let Ok(terminal) = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty") else {
        return ExitCode::SUCCESS;
    };
    let asked = state_dir.join(SHELLS).join(format!("{shell}.redraw"));
    let look = Duration::from_millis(2);
    // One at a time: two would each take the other's size for the terminal's own. The file is
    // the turn; one that nothing has written for longer than a redraw waits is nobody's.
    let began = std::time::Instant::now();
    let mut turn = std::fs::OpenOptions::new();
    turn.write(true).create_new(true);
    while turn.open(&asked).is_err() {
        let left = std::fs::metadata(&asked)
            .and_then(|file| file.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > 3 * REDRAW_WAIT));
        if left {
            let _ = std::fs::remove_file(&asked);
        }
        if began.elapsed() > 2 * REDRAW_TRIES * REDRAW_WAIT + REDRAW_WAIT {
            return ExitCode::SUCCESS;
        }
        std::thread::sleep(look);
    }
    let same = |one: Winsize, other: Winsize| {
        (one.ws_row, one.ws_col, one.ws_xpixel, one.ws_ypixel)
            == (other.ws_row, other.ws_col, other.ws_xpixel, other.ws_ypixel)
    };
    // The rows the shell answered with, which are the file's last line; none for a shell whose
    // hook is an older devbox's, which empties the file. One a little newer empties it before it
    // writes, so what is empty is looked at once more.
    let answer = || {
        let said = || std::fs::read_to_string(&asked).ok();
        said()
            .and_then(|said_now| {
                if said_now.is_empty() {
                    std::thread::sleep(10 * look);
                    return said();
                }
                Some(said_now)
            })
            .filter(|said| said != "asked\n")
            .map(|said| said.lines().last().and_then(|rows| rows.trim().parse::<u16>().ok()))
    };
    for _ in 0..REDRAW_TRIES {
        let Ok(size) = tcgetwinsize(&terminal) else { break };
        let mut taller = size;
        taller.ws_row = if size.ws_row == u16::MAX { size.ws_row - 1 } else { size.ws_row + 1 };
        if std::fs::write(&asked, "asked\n").is_err() || tcsetwinsize(&terminal, taller).is_err() {
            break;
        }
        let began = std::time::Instant::now();
        let mut seen = false;
        let mut ours = true;
        while !seen && ours && began.elapsed() < REDRAW_WAIT {
            std::thread::sleep(look);
            seen = answer().is_some_and(|rows| rows.is_none_or(|rows| rows == taller.ws_row));
            ours = tcgetwinsize(&terminal).is_ok_and(|now| same(now, taller));
        }
        if tcgetwinsize(&terminal).is_ok_and(|now| same(now, taller)) {
            let _ = tcsetwinsize(&terminal, size);
        }
        if seen {
            // Readline took the taller window, so it draws for the next one, whoever set it.
            let began = std::time::Instant::now();
            while answer() == Some(Some(taller.ws_row)) && began.elapsed() < REDRAW_WAIT {
                std::thread::sleep(look);
            }
            break;
        }
    }
    let _ = std::fs::remove_file(&asked);
    ExitCode::SUCCESS
}
