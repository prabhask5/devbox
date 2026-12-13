//! How a command looks on a terminal: colour, a live status region with a spinner, a progress
//! bar, the time taken and the time left, and a plain-words line about what is going on.
//!
//! The rule everything here keeps: **what a command prints for programs and logs does not
//! change.** The live region is drawn on stderr, only when stderr is a terminal, and with
//! stdout on a pipe only until stdout gets its first byte; colour is added to stdout only when
//! stdout is a terminal. Piped, redirected, under CI, with
//! `NO_COLOR`, `TERM=dumb` or `<PROGRAM>_PLAIN=1`, a command prints exactly what it printed
//! before this module existed, so golden tests and `--json` are untouched.
//!
//! The pieces, in the order a command meets them:
//!
//! - [`Style`]: what this terminal can show, decided once by [`Style::detect`]; the width is
//!   asked again at every redraw when the program gives [`Ui::measure`] a way to ask.
//! - [`Ui`]: one per process ([`install`] at the real entry, [`current`] everywhere else).
//!   Tests and library calls that never install one get [`Style::PLAIN`], which draws nothing.
//! - [`Ui::command`]: the whole command as one activity with an explanation; it appears only if
//!   the command takes longer than a moment, and says how long it took at the end.
//! - [`Ui::task`]: one piece of long work: a spinner, an optional bar (from a count or an
//!   expected duration), elapsed and remaining time, the latest mid-message, the explanation.
//!   It ends with a permanent `✓`/`✕`/`·` line.
//! - [`Ui::note`]: a permanent line above the live region.
//! - [`Ui::out`]: wraps stdout so whatever a handler prints appears above the region instead
//!   of through it. [`Ui::pause`]: clears the region while the terminal is asked something.
//! - [`Ui::paint`], [`Ui::mark`], [`Ui::highlight`]: colour for text and for whole reports.
//!
//! No dependency: ANSI escapes, one ticker thread while something is live, `std` only. Every
//! program that embeds devbox uses this module for its whole terminal (moi does, under the
//! program name `moi`), so `devbox …` and `moi devbox …` look the same and there is one copy.
//!
//! Spec: ARCHITECTURE.md § The terminal.

// The terminal's own clock and ticker thread are the one exception besides `system::Host` to the
// rule that the library reaches the machine through `System`: they read no state of the machine,
// only time how long a step is taking, and a test drives the drawing by hand (`Ui::manual`).
#![allow(clippy::disallowed_methods)]

use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// What the terminal can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // four independent facts about one terminal
pub struct Style {
    /// ANSI colour in what is printed on stdout and in the live region.
    pub color: bool,
    /// A live region redrawn on stderr: spinners, bars, the time left.
    pub live: bool,
    /// Braille spinners and box-drawing bars; plain ASCII otherwise.
    pub unicode: bool,
    /// Columns the live region may use; its lines are cut to fit, so they never wrap. With
    /// [`Ui::measure`] this is only what is used when the terminal cannot be asked.
    pub width: usize,
    /// Stdout goes to a pipe or a file while the region is drawn on a terminal: once something
    /// was printed on stdout, the region stays off, because what reads the pipe prints it on the
    /// same terminal later, into whatever line the region holds then.
    pub stdout_piped: bool,
}

impl Style {
    /// No colour and nothing live: exactly the plain output.
    pub const PLAIN: Self =
        Self { color: false, live: false, unicode: true, width: 80, stdout_piped: false };

    /// What `program`'s terminal can show, from the environment (`env` reads a variable) and
    /// whether stdout and stderr are terminals. `width` is the terminal's, when known.
    ///
    /// - `<PROGRAM>_PLAIN` set (to anything but `0`): [`Style::PLAIN`].
    /// - `TERM=dumb`: plain.
    /// - Colour when stdout is a terminal, unless `NO_COLOR` is set; `FORCE_COLOR` or
    ///   `CLICOLOR_FORCE` turn it on for a pipe.
    /// - The live region when stderr is a terminal and `CI` is not set.
    /// - ASCII on the Linux console (`TERM=linux`), whose font has no braille.
    #[must_use]
    pub fn detect(
        program: &str,
        env: &dyn Fn(&str) -> Option<String>,
        stdout_tty: bool,
        stderr_tty: bool,
        width: Option<usize>,
    ) -> Self {
        let set = |name: &str| env(name).is_some_and(|value| !value.is_empty() && value != "0");
        let term = env("TERM").unwrap_or_default();
        if set(&format!("{}_PLAIN", program.to_uppercase())) || term == "dumb" {
            return Self::PLAIN;
        }
        let forced = set("FORCE_COLOR") || set("CLICOLOR_FORCE");
        let columns = width.or_else(|| env("COLUMNS").and_then(|cols| cols.trim().parse().ok()));
        Self {
            color: !set("NO_COLOR") && (stdout_tty || forced),
            live: stderr_tty && !set("CI"),
            unicode: term != "linux",
            width: columns.unwrap_or(80).max(20),
            stdout_piped: !stdout_tty,
        }
    }
}

/// The variables besides `<PROGRAM>_PLAIN` that [`Style::detect`] reads: a command that starts
/// itself again through sudo passes them along, so that the terminal looks the same as root.
pub const VARIABLES: [&str; 6] =
    ["NO_COLOR", "FORCE_COLOR", "CLICOLOR_FORCE", "COLUMNS", "CI", "TERM"];

/// The kind of thing a piece of text says, which decides its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// It worked, it is healthy: green.
    Good,
    /// Worth a look, not broken: yellow.
    Warn,
    /// Failed or broken: red.
    Bad,
    /// Something happening, a count, a spinner: cyan.
    Info,
    /// Something to type or open: a command, an address: magenta.
    Accent,
    /// Secondary: times, labels, explanations.
    Dim,
    /// A title.
    Strong,
}

impl Tone {
    const fn sgr(self) -> &'static str {
        match self {
            Self::Good => "32",
            Self::Warn => "33",
            Self::Bad => "31",
            Self::Info => "36",
            Self::Accent => "35",
            Self::Dim => "2",
            Self::Strong => "1",
        }
    }
}

/// `text` in `tone`'s colour when `style` has colour; `text` itself otherwise.
#[must_use]
pub fn paint(style: Style, tone: Tone, text: &str) -> String {
    if style.color && !text.is_empty() {
        format!("\x1b[{}m{text}\x1b[0m", tone.sgr())
    } else {
        text.to_owned()
    }
}

/// The mark a line starts with for `tone`: `✓`, `!`, `✕`, `•`, `→`, `·`, `›`.
#[must_use]
pub const fn symbol(style: Style, tone: Tone) -> &'static str {
    match (tone, style.unicode) {
        (Tone::Good, true) => "✓",
        (Tone::Good, false) => "+",
        (Tone::Warn, _) => "!",
        (Tone::Bad, true) => "✕",
        (Tone::Bad, false) => "x",
        (Tone::Info, true) => "•",
        (Tone::Info, false) => "*",
        (Tone::Accent, true) => "→",
        (Tone::Accent | Tone::Strong, false) => ">",
        (Tone::Dim, true) => "·",
        (Tone::Dim, false) => "-",
        (Tone::Strong, true) => "›",
    }
}

/// A duration as people say it: `8s`, `1m 05s`, `2h 03m`.
#[must_use]
pub fn duration(span: Duration) -> String {
    let secs = span.as_secs();
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs / 60 % 60),
    }
}

/// The time left as people say it, rounded so that it does not jitter: `a few seconds left`,
/// `about 25s left`, `about 3 min left`, `about 2 h left`.
#[must_use]
pub fn remaining(span: Duration) -> String {
    let secs = span.as_secs();
    match secs {
        0..10 => "a few seconds left".to_owned(),
        10..60 => format!("about {}s left", secs.div_ceil(5) * 5),
        60..5400 => format!("about {} min left", (secs + 30) / 60),
        _ => format!("about {} h left", (secs + 1800) / 3600),
    }
}

/// One piece of work as the live region shows it. Everything but `title` is optional.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// What is being done, in a few words: "Creating the VM".
    pub title: String,
    /// The latest thing that happened inside it: "cloning dev/notes-app".
    pub detail: Option<String>,
    /// Why it takes the time it takes, in plain words, for whoever is waiting.
    pub explain: Option<String>,
    /// How long it usually takes: a bar that fills over that time and the time left.
    pub expect: Option<Duration>,
    /// How many of how many are done: a bar and the time left at the rate so far.
    pub count: Option<(u64, u64)>,
    /// Which step of how many this is: `[3/9]` before the title.
    pub step: Option<(usize, usize)>,
}

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SPINNER_ASCII: [&str; 4] = ["|", "/", "-", "\\"];
const TICK: Duration = Duration::from_millis(80);
const BAR: usize = 22;

/// How far along `status` is after `elapsed` (0.0 to 1.0), and the time left, when either
/// can be told. An expected duration that has run out is reported as such, never as 100 %.
// Counts of things done are far below 2^52, where f64 stops being exact.
#[allow(clippy::cast_precision_loss)]
fn progress(status: &Status, elapsed: Duration) -> (Option<f64>, Option<Result<Duration, ()>>) {
    if let Some((done, total)) = status.count.filter(|(_, total)| *total > 0) {
        let done = done.min(total);
        let fraction = done as f64 / total as f64;
        let left = (done > 0 && elapsed >= Duration::from_secs(1) && done < total)
            .then(|| Ok(elapsed.mul_f64((total - done) as f64 / done as f64)));
        return (Some(fraction), left);
    }
    if let Some(expect) = status.expect.filter(|expect| !expect.is_zero()) {
        let fraction = (elapsed.as_secs_f64() / expect.as_secs_f64()).min(0.97);
        let left = expect.checked_sub(elapsed).filter(|left| !left.is_zero()).ok_or(());
        return (Some(fraction), Some(left));
    }
    (None, None)
}

// The bar is BAR (22) cells: nothing is lost either way.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
fn bar(style: Style, fraction: f64) -> String {
    let filled = ((fraction.clamp(0.0, 1.0) * BAR as f64).round() as usize).min(BAR);
    let (full, empty) = if style.unicode { ("━", "─") } else { ("#", "-") };
    format!(
        "{}{}",
        paint(style, Tone::Info, &full.repeat(filled)),
        paint(style, Tone::Dim, &empty.repeat(BAR - filled))
    )
}

/// Below this many columns the live region is one line: the title and the time.
pub const NARROW: usize = 30;

/// The columns a character takes on a terminal: two for the wide ones (CJK, most emoji), one
/// for the rest. An approximation of `wcwidth` that is right for what devbox prints.
fn char_columns(c: char) -> usize {
    let wide = matches!(
        u32::from(c),
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD
    );
    if wide { 2 } else { 1 }
}

/// The columns `text` takes on a terminal, its ANSI escapes left out.
#[must_use]
pub fn columns(text: &str) -> usize {
    let mut total = 0;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI: ESC [ parameters, then a final letter.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if !c.is_control() {
            total += char_columns(c);
        }
    }
    total
}

/// The rows a line of `text` takes on a terminal `width` columns wide: one, or more when it
/// wraps. A line exactly as wide as the terminal takes one row: the cursor waits at its end.
#[must_use]
pub fn rows(text: &str, width: usize) -> usize {
    columns(text).div_ceil(width.max(1)).max(1)
}

/// Cuts `text` to `width` columns, ending it with `…` when something was cut.
fn fit(text: &str, width: usize) -> String {
    if columns(text) <= width {
        return text.to_owned();
    }
    let mut cut = String::new();
    let mut used = 0;
    for c in text.chars() {
        let wide = char_columns(c);
        if used + wide + 1 > width {
            break;
        }
        used += wide;
        cut.push(c);
    }
    cut.push('…');
    cut
}

/// The lines the live region shows for `status` after `elapsed`: the spinner, the title, the
/// bar and the times; then the latest detail; then the explanation. Each fits `style.width`.
/// Below [`NARROW`] columns, only the title and the time.
#[must_use]
pub fn status_lines(style: Style, status: &Status, elapsed: Duration) -> Vec<String> {
    let narrow = style.width < NARROW;
    let width = style.width.saturating_sub(1);
    let frames: &[&str] = if style.unicode { &SPINNER } else { &SPINNER_ASCII };
    let tick = usize::try_from(elapsed.as_millis() / TICK.as_millis()).unwrap_or(0);
    let spin = frames[tick % frames.len()];
    let step = match status.step {
        Some((at, of)) => format!("[{at}/{of}] "),
        None => String::new(),
    };
    let (fraction, left) = progress(status, elapsed);
    let mut times = duration(elapsed);
    if let Some((done, total)) = status.count {
        times = format!("{done}/{total}  {times}");
    }
    match left {
        Some(Ok(left)) => {
            let _ = write!(times, " · {}", remaining(left));
        }
        Some(Err(())) => times.push_str(" · taking longer than usual"),
        None => {}
    }
    // The title gives way first, then the bar, then the time left; on a very narrow terminal
    // the line is cut as a whole.
    let elapsed_only = duration(elapsed);
    let fixed = |times: &str| 2 + step.chars().count() + 2 + times.chars().count();
    let (show_bar, times) = if narrow {
        (false, elapsed_only)
    } else if fraction.is_some() && width >= fixed(&times) + 8 + BAR + 2 {
        (true, times)
    } else if width >= fixed(&times) + 8 {
        (false, times)
    } else {
        (false, elapsed_only)
    };
    let room = width.saturating_sub(fixed(&times) + if show_bar { BAR + 2 } else { 0 });
    if room < 4 {
        let plain = format!("{spin} {step}{}  {times}", status.title);
        return vec![paint(style, Tone::Strong, &fit(&plain, width))];
    }
    let mut first = format!(
        "{} {}{}  ",
        paint(style, Tone::Info, spin),
        paint(style, Tone::Dim, &step),
        paint(style, Tone::Strong, &fit(&status.title, room))
    );
    if let (true, Some(fraction)) = (show_bar, fraction) {
        let _ = write!(first, "{}  ", bar(style, fraction));
    }
    first.push_str(&paint(style, Tone::Dim, &times));
    let mut lines = vec![first];
    if narrow {
        return lines;
    }
    let arrow = if style.unicode { "↳" } else { ">" };
    if let Some(detail) = status.detail.as_deref().filter(|detail| !detail.is_empty()) {
        lines.push(format!(
            "  {} {}",
            paint(style, Tone::Info, arrow),
            fit(detail, width.saturating_sub(4))
        ));
    }
    if let Some(explain) = status.explain.as_deref().filter(|explain| !explain.is_empty()) {
        lines
            .push(format!("  {}", paint(style, Tone::Dim, &fit(explain, width.saturating_sub(2)))));
    }
    lines
}

/// An activity being shown: what it is and since when.
#[derive(Debug)]
struct Live {
    status: Status,
    started: Instant,
}

/// Asks the terminal how many columns it has; `None` when it cannot say.
type Measure = Box<dyn Fn() -> Option<usize> + Send>;

struct Inner {
    sink: Box<dyn Write + Send>,
    command: Option<Live>,
    task: Option<Live>,
    /// Rows of the region on the screen now, counted at the width it was drawn with (a line
    /// that wrapped counts every row it took); the cursor is at the end of the last one.
    drawn: usize,
    /// Asked for the width at every redraw; without it, the style's width.
    measure: Option<Measure>,
    /// Asked to stay off the screen: a question is on it, or a line is half written.
    hold: u32,
    /// Something was printed on a piped stdout: the region stays off for good ([`Style::stdout_piped`]).
    piped_out: bool,
    held_since: Option<Instant>,
    /// Whether a ticker thread is running.
    ticking: bool,
}

/// A command that shows nothing for this long finishes without its region ever appearing.
const REVEAL: Duration = Duration::from_millis(350);

impl Inner {
    fn clear(&mut self) {
        if self.drawn > 0 {
            let mut erase = String::from("\r\x1b[2K");
            for _ in 1..self.drawn {
                erase.push_str("\x1b[1A\x1b[2K");
            }
            let _ = self.sink.write_all(erase.as_bytes());
            let _ = self.sink.flush();
            self.drawn = 0;
        }
    }

    fn lines(&self, style: Style, now: Instant) -> Vec<String> {
        if self.hold > 0 || self.piped_out {
            return Vec::new();
        }
        let shown = match (&self.task, &self.command) {
            (Some(task), _) => task,
            (None, Some(command)) if now.duration_since(command.started) >= REVEAL => command,
            _ => return Vec::new(),
        };
        status_lines(style, &shown.status, now.duration_since(shown.started))
    }

    /// `style` with the terminal's width now, when it can be asked.
    fn measured(&self, style: Style) -> Style {
        let width = self.measure.as_ref().and_then(|measure| measure()).filter(|width| *width > 0);
        Style { width: width.unwrap_or(style.width), ..style }
    }

    fn draw(&mut self, style: Style, now: Instant) {
        let style = self.measured(style);
        let lines = self.lines(style, now);
        self.clear();
        if !lines.is_empty() {
            let _ = self.sink.write_all(lines.join("\n").as_bytes());
            let _ = self.sink.flush();
            self.drawn = lines.iter().map(|line| rows(line, style.width)).sum();
        }
    }

    /// A permanent line on the sink, above the region.
    fn line(&mut self, style: Style, text: &str) {
        self.clear();
        let _ = writeln!(self.sink, "{text}");
        self.draw(style, Instant::now());
    }
}

struct Shared {
    style: Style,
    inner: Mutex<Inner>,
    /// Off in tests, which draw with [`Ui::redraw`] themselves.
    ticker: bool,
}

/// The terminal of one process. Cheap to share: clones draw on the same region.
#[derive(Clone)]
pub struct Ui {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Ui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui").field("style", &self.shared.style).finish_non_exhaustive()
    }
}

impl Ui {
    /// A terminal of `style` whose live region is drawn on `sink` (stderr, for real).
    #[must_use]
    pub fn new(style: Style, sink: Box<dyn Write + Send>) -> Self {
        Self::build(style, sink, style.live)
    }

    /// Like [`Ui::new`], with no ticker thread: the region is drawn only by [`Ui::redraw`].
    /// For tests.
    #[must_use]
    pub fn manual(style: Style, sink: Box<dyn Write + Send>) -> Self {
        Self::build(style, sink, false)
    }

    fn build(style: Style, sink: Box<dyn Write + Send>, ticker: bool) -> Self {
        let inner = Inner {
            sink,
            command: None,
            task: None,
            drawn: 0,
            measure: None,
            hold: 0,
            piped_out: false,
            held_since: None,
            ticking: false,
        };
        Self { shared: Arc::new(Shared { style, inner: Mutex::new(inner), ticker }) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.shared.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks `columns` for the terminal's width at every redraw, so that a window resized or a
    /// phone turned while a command runs is drawn at its new width. When it answers `None` (or
    /// 0), the style's width is used.
    pub fn measure(&self, columns: impl Fn() -> Option<usize> + Send + 'static) {
        self.lock().measure = Some(Box::new(columns));
    }

    /// What this terminal shows.
    #[must_use]
    pub fn style(&self) -> Style {
        self.shared.style
    }

    /// [`Ui::style`] with the terminal's width asked now, through [`Ui::measure`]: a phone turned
    /// or a window resized is drawn at its new width.
    #[must_use]
    pub fn measured(&self) -> Style {
        let style = self.shared.style;
        self.lock().measured(style)
    }

    /// Whether the live region is drawn. When it is not, a command prints its plain lines.
    #[must_use]
    pub fn live(&self) -> bool {
        self.shared.style.live
    }

    /// `text` in `tone`'s colour, when this terminal has colour.
    #[must_use]
    pub fn paint(&self, tone: Tone, text: &str) -> String {
        paint(self.shared.style, tone, text)
    }

    /// The mark for `tone` ([`symbol`]), in its colour.
    #[must_use]
    pub fn mark(&self, tone: Tone) -> String {
        self.paint(tone, symbol(self.shared.style, tone))
    }

    /// A report for people, coloured by what its lines say; unchanged without colour. See
    /// [`highlight`].
    #[must_use]
    pub fn highlight(&self, text: &str) -> String {
        highlight(self.shared.style, text)
    }

    /// Draws the region as it is now. The ticker does this every 80 ms; tests call it.
    pub fn redraw(&self) {
        self.lock().draw(self.shared.style, Instant::now());
    }

    fn start_ticker(&self, inner: &mut Inner) {
        if !self.shared.ticker || inner.ticking {
            return;
        }
        inner.ticking = true;
        let ui = self.clone();
        let started = thread::Builder::new().name("ui-ticker".to_owned()).spawn(move || {
            loop {
                thread::sleep(TICK);
                let mut inner = ui.lock();
                if inner.command.is_none() && inner.task.is_none() {
                    inner.clear();
                    inner.ticking = false;
                    return;
                }
                inner.draw(ui.shared.style, Instant::now());
            }
        });
        if started.is_err() {
            inner.ticking = false;
        }
    }

    /// The whole command as one activity: `title` ("Taking a snapshot of the server") and
    /// why it takes time. It is shown only if the command is still running after a moment,
    /// and only while no [`Task`] is. [`Command::finish`] says how long it took.
    #[must_use]
    pub fn command(&self, title: &str, explain: Option<&str>) -> Command {
        if self.live() {
            let mut inner = self.lock();
            let status = Status {
                title: title.to_owned(),
                explain: explain.map(str::to_owned),
                ..Status::default()
            };
            inner.command = Some(Live { status, started: Instant::now() });
            self.start_ticker(&mut inner);
        }
        Command { ui: self.clone(), started: Instant::now(), ended: false }
    }

    /// Starts one piece of long work called `title`. Set what is known about it with the
    /// builder methods, tell it what happens with [`Task::say`] and [`Task::count`], and end
    /// it with [`Task::done`], [`Task::fail`] or [`Task::skip`]. Starting a task ends the one
    /// before it without a line.
    #[must_use]
    pub fn task(&self, title: &str) -> Task {
        if self.live() {
            let mut inner = self.lock();
            let status = Status { title: title.to_owned(), ..Status::default() };
            inner.task = Some(Live { status, started: Instant::now() });
            inner.draw(self.shared.style, Instant::now());
            self.start_ticker(&mut inner);
        }
        Task { ui: self.clone(), title: title.to_owned(), started: Instant::now(), ended: false }
    }

    /// A permanent line on the live terminal: `mark text`. Nothing without the live region,
    /// where the plain output says what is needed.
    pub fn note(&self, tone: Tone, text: &str) {
        if self.live() {
            let line = format!("{} {text}", self.mark(tone));
            self.lock().line(self.shared.style, &line);
        }
    }

    /// Runs `ask` with the region off the screen: for a question on the terminal, an editor,
    /// sudo. The time it takes does not count as the activity's.
    pub fn pause<R>(&self, ask: impl FnOnce() -> R) -> R {
        if !self.live() {
            return ask();
        }
        let since = Instant::now();
        {
            let mut inner = self.lock();
            inner.clear();
            inner.hold += 1;
        }
        let answer = ask();
        let mut inner = self.lock();
        inner.hold = inner.hold.saturating_sub(1);
        let waited = since.elapsed();
        let inner = &mut *inner;
        for live in [&mut inner.command, &mut inner.task].into_iter().flatten() {
            live.started += waited;
        }
        inner.draw(self.shared.style, Instant::now());
        answer
    }

    /// `out` (stdout) as a writer that keeps the region below what is printed: lines appear
    /// above it, and a half-written line (a question) keeps it off until the line ends.
    pub fn out<'a>(&'a self, out: &'a mut dyn Write) -> Out<'a> {
        Out { ui: self, inner: out, highlight: false }
    }

    /// Like [`Ui::out`], and every whole line written is coloured by [`highlight`]: for a
    /// program whose output is reports for people, so that every command gets colour without
    /// doing anything. Without colour the bytes are untouched.
    pub fn out_highlighted<'a>(&'a self, out: &'a mut dyn Write) -> Out<'a> {
        Out { ui: self, inner: out, highlight: self.shared.style.color }
    }

    /// One line on stderr, above the live region when there is one.
    pub fn eprintln(&self, text: &str) {
        if self.live() {
            self.lock().line(self.shared.style, text);
        } else {
            let _ = writeln!(io::stderr(), "{text}");
        }
    }

    fn update(&self, edit: impl FnOnce(&mut Status)) {
        if self.live() {
            let mut inner = self.lock();
            if let Some(task) = inner.task.as_mut() {
                edit(&mut task.status);
            }
        }
    }

    fn end(&self, line: Option<String>) {
        if self.live() {
            let mut inner = self.lock();
            inner.task = None;
            match line {
                Some(line) => inner.line(self.shared.style, &line),
                None => inner.draw(self.shared.style, Instant::now()),
            }
        }
    }
}

/// The command as one activity; see [`Ui::command`]. Dropped without [`Command::finish`], it
/// leaves the screen without a line.
#[derive(Debug)]
pub struct Command {
    ui: Ui,
    started: Instant,
    ended: bool,
}

impl Command {
    /// Ends the command: on a live terminal, a command that took a while says
    /// `✓ done in 1m 04s` or `✕ failed after 12s`.
    pub fn finish(mut self, ok: bool) {
        self.ended = true;
        if !self.ui.live() {
            return;
        }
        let took = self.started.elapsed();
        let mut inner = self.ui.lock();
        inner.command = None;
        inner.clear();
        if took >= Duration::from_secs(2) {
            let (tone, words) =
                if ok { (Tone::Good, "done in") } else { (Tone::Bad, "failed after") };
            let line = format!(
                "{} {}",
                self.ui.mark(tone),
                self.ui.paint(Tone::Dim, &format!("{words} {}", duration(took)))
            );
            inner.line(self.ui.shared.style, &line);
        }
    }
}

impl Drop for Command {
    fn drop(&mut self) {
        if !self.ended && self.ui.live() {
            let mut inner = self.ui.lock();
            inner.command = None;
            inner.clear();
        }
    }
}

/// One piece of long work on the live region; see [`Ui::task`]. Every method does nothing
/// without the live region. Dropped without an end, it leaves the screen without a line.
#[derive(Debug)]
pub struct Task {
    ui: Ui,
    title: String,
    started: Instant,
    ended: bool,
}

impl Task {
    /// Why this takes the time it does, in plain words, shown under it.
    #[must_use]
    pub fn explain(self, text: &str) -> Self {
        self.ui.update(|status| status.explain = Some(text.to_owned()));
        self
    }

    /// How long this usually takes: a bar that fills over it and the time left.
    #[must_use]
    pub fn expect(self, usually: Duration) -> Self {
        self.ui.update(|status| status.expect = Some(usually));
        self
    }

    /// That this is step `at` of `of`.
    #[must_use]
    pub fn step(self, at: usize, of: usize) -> Self {
        self.ui.update(|status| status.step = Some((at, of)));
        self
    }

    /// The latest thing that happened inside it: "cloning notes-app".
    pub fn say(&self, detail: &str) {
        self.ui.update(|status| status.detail = Some(detail.to_owned()));
    }

    /// `done` of `total` are done: a bar, and the time left at the rate so far.
    pub fn count(&self, done: u64, total: u64) {
        self.ui.update(|status| status.count = Some((done, total)));
    }

    /// A permanent line above the region while this runs (one repository's result, say).
    pub fn note(&self, tone: Tone, text: &str) {
        self.ui.note(tone, text);
    }

    /// How long it has run.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn finish(mut self, tone: Tone, text: Option<&str>) {
        self.ended = true;
        let ui = &self.ui;
        let title = ui.paint(if tone == Tone::Dim { Tone::Dim } else { Tone::Strong }, &self.title);
        let mut line = format!("{} {title}", ui.mark(tone));
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            let _ = write!(
                line,
                " {}",
                ui.paint(if tone == Tone::Bad { Tone::Bad } else { Tone::Dim }, text)
            );
        }
        let _ = write!(line, "  {}", ui.paint(Tone::Dim, &duration(self.started.elapsed())));
        ui.end(Some(line));
    }

    /// It worked: `✓ title  (note)  12s`.
    pub fn done(self, note: Option<&str>) {
        self.finish(Tone::Good, note);
    }

    /// [`Task::done`] when `ok`, else [`Task::fail`] with `why_not`.
    pub fn end(self, ok: bool, why_not: &str) {
        if ok { self.done(None) } else { self.fail(why_not) }
    }

    /// It failed, and `why`: `✕ title  why  12s`.
    pub fn fail(self, why: &str) {
        self.finish(Tone::Bad, Some(why));
    }

    /// There was nothing to do: `· title  (why)`.
    pub fn skip(self, why: Option<&str>) {
        self.finish(Tone::Dim, why);
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        if !self.ended {
            self.ui.end(None);
        }
    }
}

/// Stdout that prints above the live region; see [`Ui::out`].
pub struct Out<'a> {
    ui: &'a Ui,
    inner: &'a mut dyn Write,
    highlight: bool,
}

impl Out<'_> {
    /// `buf` as it goes out: its whole lines coloured when asked, the rest as it is.
    fn send(&mut self, buf: &[u8]) -> io::Result<()> {
        let text = match std::str::from_utf8(buf) {
            Ok(text) if self.highlight => text,
            _ => return self.inner.write_all(buf),
        };
        let (lines, rest) =
            text.rsplit_once('\n').map_or(("", text), |(lines, rest)| (lines, rest));
        if text.contains('\n') {
            let style = self.ui.shared.style;
            self.inner.write_all(highlight(style, lines).as_bytes())?;
            self.inner.write_all(b"\n")?;
        }
        self.inner.write_all(rest.as_bytes())
    }
}

impl std::fmt::Debug for Out<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Out").finish_non_exhaustive()
    }
}

impl Write for Out<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !self.ui.live() {
            self.send(buf)?;
            return Ok(buf.len());
        }
        let ui = self.ui;
        let mut inner = ui.lock();
        let was_held = inner.held_since.is_some();
        // Cleared before anything reaches stdout; on a pipe, for good: what reads it prints on
        // the region's terminal whenever it likes.
        inner.clear();
        inner.piped_out |= ui.shared.style.stdout_piped;
        self.send(buf)?;
        self.inner.flush()?;
        // A line left open is a question, or a line still being written: the region stays off
        // until it ends.
        match (buf.last() == Some(&b'\n'), was_held) {
            (true, true) => {
                inner.held_since = None;
                inner.hold = inner.hold.saturating_sub(1);
            }
            (false, false) => {
                inner.held_since = Some(Instant::now());
                inner.hold += 1;
            }
            _ => {}
        }
        inner.draw(ui.shared.style, Instant::now());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// `text` (a report for people) with colour by what its lines say. Without colour it is
/// returned unchanged, byte for byte. A line's start decides its colour:
///
/// - `✓`, `ok`, `Done.`, `Everything …` → green; `✗`, `✕`, `FAIL`, `ERROR`, `… failed` → red;
///   `⚠`, `!`, `warning`, `fix:` → yellow; `↓`, `•` → cyan; `·` → dim.
/// - A numbered step (` 3. Create the VM`): the number dim, the title bold.
/// - A label column (`  Editor      https://…`): the label dim.
///
/// - `review …` → the word yellow; a check's result (`[storage] up: …`) → its state green, red
///   or yellow.
///
/// And anywhere: `https://…` addresses and `` `commands` `` in magenta, `**names**` bold.
#[must_use]
pub fn highlight(style: Style, text: &str) -> String {
    if !style.color {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&highlight_line(style, line));
    }
    out
}

fn highlight_line(style: Style, line: &str) -> String {
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    let lower = body.to_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| body.starts_with(prefix));
    let whole = |tone: Tone| format!("{indent}{}", paint(style, tone, &inline(style, body)));
    // A mark and the rest: the mark coloured, the rest with its addresses and commands.
    let marked = |tone: Tone| {
        let mark_len = body.chars().next().map_or(0, char::len_utf8);
        let (mark, rest) = body.split_at(mark_len);
        format!("{indent}{}{}", paint(style, tone, mark), inline(style, rest))
    };
    if starts(&["✓", "↓", "•", "·", "✗", "✕", "⚠"]) {
        let tone = match body.chars().next() {
            Some('✓') => Tone::Good,
            Some('↓' | '•') => Tone::Info,
            Some('·') => Tone::Dim,
            Some('⚠') => Tone::Warn,
            _ => Tone::Bad,
        };
        return marked(tone);
    }
    if starts(&["FAIL", "ERROR", "error:"])
        || lower.ends_with(" failed.")
        || lower.contains("failed with errors")
    {
        return whole(Tone::Bad);
    }
    if starts(&["warning", "Warning", "fix:", "! "]) {
        let (label, rest) = body.split_once(':').unwrap_or((body, ""));
        if rest.is_empty() {
            return whole(Tone::Warn);
        }
        return format!("{indent}{}:{}", paint(style, Tone::Warn, label), inline(style, rest));
    }
    if let Some(rest) = body.strip_prefix("review ") {
        return format!("{indent}{} {}", paint(style, Tone::Warn, "review"), inline(style, rest));
    }
    // A check's result: `[storage] up: …`, `[backup] down: …`.
    if body.starts_with('[')
        && let Some((tag, rest)) = body.split_once("] ")
        && let Some((state, message)) = rest.split_once(':')
        && let Some(tone) = match state {
            "up" | "ok" => Some(Tone::Good),
            "down" | "failed" => Some(Tone::Bad),
            "pending" | "warning" => Some(Tone::Warn),
            _ => None,
        }
    {
        return format!(
            "{indent}{} {}:{}",
            paint(style, Tone::Dim, &format!("{tag}]")),
            paint(style, tone, state),
            inline(style, message)
        );
    }
    if starts(&["ok ", "Done.", "Everything ", "Backup OK"]) {
        return whole(Tone::Good);
    }
    // A numbered step: " 3. Create the VM".
    if let Some((number, title)) = body.split_once(". ")
        && !number.is_empty()
        && number.len() <= 3
        && number.bytes().all(|byte| byte.is_ascii_digit())
    {
        return format!(
            "{indent}{} {}",
            paint(style, Tone::Dim, &format!("{number}.")),
            paint(style, Tone::Strong, title)
        );
    }
    // A label column: two spaces in, a label, then at least two spaces.
    if !indent.is_empty()
        && let Some(gap) = body.find("  ")
        && gap <= 20
        && body[..gap].chars().all(|c| c.is_alphanumeric() || " -_/".contains(c))
    {
        let (label, rest) = body.split_at(gap);
        return format!("{indent}{}{}", paint(style, Tone::Dim, label), inline(style, rest));
    }
    format!("{indent}{}", inline(style, body))
}

/// Addresses and `` `commands` `` in a line, in the accent colour.
fn inline(style: Style, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let url = rest.find("https://").or_else(|| rest.find("http://"));
        let tick = rest.find('`');
        let strong = rest.find("**");
        let Some(next) = [url, tick, strong].into_iter().flatten().min() else { break };
        out.push_str(&rest[..next]);
        rest = &rest[next..];
        if rest.starts_with("**") {
            let Some(close) = rest[2..].find("**") else { break };
            out.push_str(&paint(style, Tone::Strong, &rest[..close + 4]));
            rest = &rest[close + 4..];
        } else if rest.starts_with('`') {
            let Some(close) = rest[1..].find('`') else { break };
            out.push_str(&paint(style, Tone::Accent, &rest[..close + 2]));
            rest = &rest[close + 2..];
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || c == ')' || c == ',')
                .unwrap_or(rest.len());
            let (address, after) = rest.split_at(end);
            // A sentence's full stop is not part of the address.
            let address_end = address.trim_end_matches(['.', ':', ';']).len();
            out.push_str(&paint(style, Tone::Accent, &address[..address_end]));
            out.push_str(&address[address_end..]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

static CURRENT: OnceLock<Ui> = OnceLock::new();

/// Makes `ui` the process's terminal. Only the real entry calls this, once; a second call is
/// ignored.
pub fn install(ui: Ui) {
    let _ = CURRENT.set(ui);
}

/// The process's terminal: the one [`install`]ed, or a plain one that draws nothing.
pub fn current() -> &'static Ui {
    CURRENT.get_or_init(|| Ui::manual(Style::PLAIN, Box::new(io::sink())))
}
