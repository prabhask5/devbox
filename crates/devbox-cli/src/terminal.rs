//! devbox's own [`talk::Terminal`]: questions are put on the controlling terminal through
//! [`System`] (`commands::ask_on_terminal`, which tests answer with their fake), changes are
//! kept for the end of the command, and on a real terminal a choice is made with the arrow keys
//! (moi's list, the same code), which only [`crate::run`] turns on.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use devbox_core::commands;
use devbox_core::system::{Command, System};
use devbox_core::talk::{self, Record};

/// Whether the arrow keys can be used: set by [`crate::run`], the real machine's entry, when
/// standard input and standard error are terminals and `TERM` is neither empty nor `dumb`.
static ARROWS: AtomicBool = AtomicBool::new(false);

/// Lets [`Owner::choose`] draw its list: only for the real machine's terminal.
pub(crate) fn arrows(on: bool) {
    ARROWS.store(on, Ordering::Relaxed);
}

/// Whoever runs `devbox`, at its terminal.
pub struct Owner<'a> {
    system: &'a dyn System,
    record: Record,
    /// Where each change is written as it happens (`devbox log`'s file), if anywhere.
    journal: Option<std::path::PathBuf>,
}

impl<'a> Owner<'a> {
    /// The user at the terminal of `system`.
    #[must_use]
    pub fn new(system: &'a dyn System) -> Self {
        Self { system, record: Record::default(), journal: None }
    }

    /// The user at the terminal of `system`, each change written to `file` as it happens: a
    /// command killed halfway (its own restart, a dropped connection) keeps in `devbox log` what
    /// it did.
    #[must_use]
    pub fn keeping(system: &'a dyn System, file: std::path::PathBuf) -> Self {
        Self { system, record: Record::default(), journal: Some(file) }
    }
}

impl std::fmt::Debug for Owner<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Owner").finish_non_exhaustive()
    }
}

impl talk::Terminal for Owner<'_> {
    fn ask(&self, prompt: &str, _timeout: Duration) -> io::Result<Option<String>> {
        Ok(commands::ask_on_terminal(self.system, prompt, false))
    }

    /// Whether there is a controlling terminal, which a pipe is not and a timer does not have.
    fn at_terminal(&self) -> bool {
        let open = Command::new("sh", ["-c", "true 2>/dev/null >/dev/tty"]);
        self.system.run(&open).is_ok_and(|output| output.success())
    }

    fn can_choose(&self) -> bool {
        ARROWS.load(Ordering::Relaxed)
    }

    fn choose(
        &self,
        body: &str,
        options: &[String],
        default: usize,
        timeout: Duration,
    ) -> io::Result<Option<usize>> {
        devbox_core::ui::current().pause(|| choose::run(body, options, default, timeout))
    }

    fn ask_secret(&self, prompt: &str, _timeout: Duration) -> io::Result<Option<String>> {
        Ok(commands::ask_on_terminal(self.system, prompt, true))
    }

    fn changes(&self) -> &Record {
        &self.record
    }

    fn changed(&self, change: devbox_core::talk::Change) {
        let before = self.record.len();
        self.record.add(change);
        if let Some(file) = &self.journal {
            // As it was filled in: who made it, in which run.
            let _ = devbox_core::kept::keep(self.system, file, &self.record.since(before));
        }
    }
}

/// The end of a command that changed something: what changed, summed up ([`talk::summary`]) on
/// `stdout` unless it is `json`, and kept in `file` for `devbox log` ([`devbox_core::kept`]).
pub fn finish(
    owner: &Owner<'_>,
    file: &std::path::Path,
    json: bool,
    stdout: &mut dyn std::io::Write,
    stderr: &mut dyn std::io::Write,
) {
    let changes = owner.record.take();
    if changes.is_empty() {
        return;
    }
    if !json {
        let _ = write!(stdout, "\n{}", talk::summary(&changes, talk::width()));
    }
    // Written down as each happened already.
    if owner.journal.as_deref() == Some(file) {
        return;
    }
    if let Err(error) = devbox_core::kept::keep(owner.system, file, &changes) {
        let _ = writeln!(
            stderr,
            "devbox: these changes could not be kept in {}, so `devbox log` will not show them: {error}",
            file.display()
        );
    }
}

/// The list that is chosen from with the arrow keys ([`talk::Terminal::choose`]): drawn on
/// stderr, the terminal in raw mode only while it is shown, and put back however it ends. moi's
/// code, as it is in moi's real host.
mod choose {
    use std::io::{self, Read, Write};
    use std::time::{Duration, Instant};

    use rustix::termios::{OptionalActions, tcgetattr, tcgetwinsize, tcsetattr};

    fn columns() -> usize {
        tcgetwinsize(io::stderr())
            .ok()
            .map(|s| usize::from(s.ws_col))
            .filter(|w| *w > 0)
            .unwrap_or(80)
    }

    fn color() -> bool {
        std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
    }

    /// One line of the list, cut to the terminal's width at this redraw.
    fn line(option: &str, selected: bool, width: usize) -> String {
        let room = width.saturating_sub(3).max(1);
        let text: String = option.chars().take(room).collect();
        match (selected, color()) {
            (true, true) => format!("\x1b[1m\x1b[36m❯ {text}\x1b[0m"),
            (true, false) => format!("> {text}"),
            (false, _) => format!("  {text}"),
        }
    }

    fn draw(
        err: &mut io::Stderr,
        options: &[String],
        selected: usize,
        first: bool,
    ) -> io::Result<()> {
        if !first && options.len() > 1 {
            // back to the first line of the list
            write!(err, "\x1b[{}A", options.len() - 1)?;
        }
        let width = columns();
        for (n, option) in options.iter().enumerate() {
            write!(err, "\r\x1b[2K{}", line(option, n == selected, width))?;
            if n + 1 < options.len() {
                write!(err, "\r\n")?;
            }
        }
        err.flush()
    }

    /// One byte from stdin, or `None` when the time is up (the reading thread then ends with the
    /// next key, which is lost: as with a line that is asked for and not answered in time).
    fn byte(deadline: Instant) -> Option<u8> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("devbox-choose".into())
            .spawn(move || {
                let mut b = [0u8; 1];
                let _ =
                    tx.send(io::stdin().lock().read(&mut b).ok().filter(|n| *n == 1).map(|_| b[0]));
            })
            .ok()?;
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok().flatten()
    }

    pub(super) fn run(
        body: &str,
        options: &[String],
        default: usize,
        timeout: Duration,
    ) -> io::Result<Option<usize>> {
        let saved = tcgetattr(io::stdin())?;
        let mut raw = saved.clone();
        raw.make_raw();
        let mut err = io::stderr();
        // the question as written, then the list (raw mode writes \r\n itself)
        write!(err, "{}\r\n", body.trim_end().replace('\n', "\r\n"))?;
        tcsetattr(io::stdin(), OptionalActions::Flush, &raw)?;
        let deadline = Instant::now() + timeout;
        let mut selected = default.min(options.len().saturating_sub(1));
        let mut answer = None;
        let mut interrupted = false;
        let drawn = draw(&mut err, options, selected, true);
        if drawn.is_ok() {
            while let Some(key) = byte(deadline) {
                match key {
                    b'\r' | b'\n' => {
                        answer = Some(selected);
                        break;
                    }
                    3 => {
                        interrupted = true;
                        break;
                    }
                    4 => break,
                    0x1b => {
                        // an arrow: ESC [ A (up) or ESC [ B (down)
                        if byte(deadline) == Some(b'[') {
                            match byte(deadline) {
                                Some(b'A') => {
                                    selected = selected.checked_sub(1).unwrap_or(options.len() - 1);
                                }
                                Some(b'B') => selected = (selected + 1) % options.len(),
                                _ => {}
                            }
                        }
                    }
                    b'k' => selected = selected.checked_sub(1).unwrap_or(options.len() - 1),
                    b'j' => selected = (selected + 1) % options.len(),
                    b'1'..=b'9' if usize::from(key - b'0') <= options.len() => {
                        answer = Some(usize::from(key - b'1'));
                        break;
                    }
                    other => {
                        let typed = char::from(other).to_ascii_lowercase();
                        let starts: Vec<usize> = options
                            .iter()
                            .enumerate()
                            .filter(|(_, o)| {
                                o.chars().next().is_some_and(|c| c.to_ascii_lowercase() == typed)
                            })
                            .map(|(n, _)| n)
                            .collect();
                        if let [one] = starts.as_slice() {
                            answer = Some(*one);
                            break;
                        }
                    }
                }
                if draw(&mut err, options, selected, false).is_err() {
                    break;
                }
            }
        }
        // the list gives way to the answer, on one line; the terminal is as it was
        if options.len() > 1 {
            let _ = write!(err, "\x1b[{}A", options.len() - 1);
        }
        let _ = write!(err, "\r\x1b[J");
        if let Some(index) = answer {
            let _ = write!(err, "  → {}\r\n", options[index]);
        } else {
            let _ = write!(err, "\r\n");
        }
        let _ = err.flush();
        tcsetattr(io::stdin(), OptionalActions::Now, &saved)?;
        if interrupted {
            // Ctrl-C in raw mode is a key: end as an interrupt would, with the terminal put back
            std::process::exit(130);
        }
        drawn?;
        Ok(answer)
    }
}
