//! How devbox and moi talk to the user: one shape for every question ([`Question`]), one for every
//! step the user takes outside the server ([`Steps`]), and one record of every change made
//! ([`Change`], kept by the [`Record`] of the [`Terminal`]).
//!
//! Spec: ARCHITECTURE.md § The terminal, and moi's ARCHITECTURE.md § How moi talks. This is moi's
//! `talk` module, moved here so that `devbox …` and `moi devbox …` talk alike and moi re-exports it:
//! the same names, signatures and output. Whoever reads this text runs their own server and knows
//! what it is for, but not our words for its parts; often they are on a phone. So every question says
//! what is there now, what a yes changes and what a no keeps, in the names of the user's own things,
//! and how to undo it; every change is shown as it happens, before → after and why, again at the end
//! of the run, and later in `moi log` or `devbox log`.

// moi's code as it is: `#[must_use]` here would warn in moi where a result is left.
#![allow(clippy::must_use_candidate, clippy::similar_names)]

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::io;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Whoever answers the questions, and where the changes of the running command are kept: moi's
/// `Host` (which has this as a supertrait), devbox's own terminal, or answers given in advance
/// ([`Answers`]). These are the methods of moi's `Host` that this module uses, with the same
/// names, documentation and defaults.
pub trait Terminal {
    /// Ask whoever is at the terminal a question and wait for a line, at most `timeout`. `None` when
    /// nobody answers in time or there is no terminal to ask on.
    ///
    /// # Errors
    /// When the terminal cannot be asked.
    fn ask(&self, prompt: &str, timeout: Duration) -> io::Result<Option<String>>;

    /// Whether a person is at a terminal to answer [`Terminal::ask`]. A question whose yes changes
    /// the machine is put only to a person: a pipe that happens to hold a `y` is not one, and a
    /// terminal that is not there must not be waited for.
    fn at_terminal(&self) -> bool {
        false
    }

    /// Whether [`Terminal::choose`] can be used: a person at a terminal that can draw a list to
    /// move through with the arrow keys (not `TERM=dumb`).
    fn can_choose(&self) -> bool {
        false
    }

    /// Show `body` and `options` and let whoever is at the terminal choose one with the arrow keys
    /// and Enter (a number, or the first letter of an option, chooses it too), `default`
    /// highlighted at first. `None` when nobody answers in time. Only where
    /// [`Terminal::can_choose`].
    ///
    /// # Errors
    /// Where there is no terminal to choose on.
    fn choose(
        &self,
        body: &str,
        options: &[String],
        default: usize,
        timeout: Duration,
    ) -> io::Result<Option<usize>> {
        let _ = (body, options, default, timeout);
        Err(io::Error::new(io::ErrorKind::Unsupported, "no terminal to choose on"))
    }

    /// Like [`Terminal::ask`], but what is typed is not shown (passwords, API tokens). `None` when
    /// nobody answers in time; an error of kind `NotConnected` when stdin is not a terminal.
    ///
    /// # Errors
    /// When stdin is not a terminal.
    fn ask_secret(&self, prompt: &str, timeout: Duration) -> io::Result<Option<String>>;

    /// The changes made through this terminal in the running command or job, shown as they
    /// happen, summed up at the end and kept (`moi log`, `devbox log`).
    fn changes(&self) -> &Record {
        &NOWHERE
    }

    /// Records `change`: by default into [`Terminal::changes`], shown at once and kept for the
    /// end of the run. A terminal that also writes each change down as it happens, so that a run
    /// killed halfway keeps in its log what it did, adds that here.
    fn changed(&self, change: Change) {
        self.changes().add(change);
    }
}

/// Answers given in advance, as a function from the question (and whether it is secret) to the
/// answer: for tests, and for an embedder that asks its own way. Its changes are kept in its
/// own [`Record`].
pub struct Answers<'a> {
    answer: &'a dyn Fn(&str, bool) -> Option<String>,
    record: Record,
}

impl<'a> Answers<'a> {
    /// Answers from `answer`, which returns `None` when nobody is there.
    #[must_use]
    pub fn new(answer: &'a dyn Fn(&str, bool) -> Option<String>) -> Self {
        Self { answer, record: Record::default() }
    }
}

impl std::fmt::Debug for Answers<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answers").finish_non_exhaustive()
    }
}

impl Terminal for Answers<'_> {
    fn ask(&self, prompt: &str, _timeout: Duration) -> io::Result<Option<String>> {
        Ok((self.answer)(prompt, false))
    }

    fn at_terminal(&self) -> bool {
        true
    }

    fn ask_secret(&self, prompt: &str, _timeout: Duration) -> io::Result<Option<String>> {
        Ok((self.answer)(prompt, true))
    }

    fn changes(&self) -> &Record {
        &self.record
    }
}

/// How long a question waits for its answer.
pub const WAIT: Duration = Duration::from_secs(600);

/// The width plain output is written for, as the screen's goldens are.
const PLAIN_WIDTH: usize = 76;
/// Below this many columns a label stands on a line of its own, above its text.
const NARROW: usize = 60;

/// How text is drawn: its width in columns, and whether it has colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// The columns to write for.
    pub width: usize,
    /// Whether there is colour.
    pub color: bool,
}

thread_local! {
    /// A look set by [`look_as`], for goldens at a given width, with or without colour.
    static LOOK: Cell<Option<Look>> = const { Cell::new(None) };
}

/// The look of the terminal now. On a live terminal its width is asked at every call (through what
/// the program gave [`crate::ui::Ui::measure`]), so that a phone turned or a window resized is drawn
/// at its new width (a width learnt once leaves copies of lines behind); colour as `crate::ui` decided
/// it (none with `NO_COLOR`, for a pipe, `TERM=dumb`). For pipes and tests: [`PLAIN_WIDTH`] columns
/// and no colour, so that the output never depends on where it runs.
#[must_use]
pub fn look() -> Look {
    if let Some(look) = LOOK.with(Cell::get) {
        return look;
    }
    let style = crate::ui::current().style();
    if !style.live {
        return Look { width: PLAIN_WIDTH, color: style.color };
    }
    let measured = crate::ui::current().measured();
    Look { width: measured.width.max(20), color: style.color }
}

/// While the guard lives, this thread draws with `look`: for goldens at 40 and 100 columns, with and
/// without colour.
pub fn look_as(look: Look) -> LookGuard {
    let before = LOOK.with(|l| l.replace(Some(look)));
    LookGuard(before)
}

/// Ends what [`look_as`] began.
#[derive(Debug)]
pub struct LookGuard(Option<Look>);

impl Drop for LookGuard {
    fn drop(&mut self) {
        LOOK.with(|l| l.set(self.0));
    }
}

/// The columns to write for ([`look`]).
pub fn width() -> usize {
    look().width
}

const BOLD: &str = "\x1b[1m";
const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const YELLOW: &str = "\x1b[33m";
const RESET: &str = "\x1b[0m";

fn paint(code: &str, text: &str) -> String {
    if look().color { format!("{code}{text}{RESET}") } else { text.to_string() }
}

/// `text` in bold, where there is colour.
pub fn bold(text: &str) -> String {
    paint(BOLD, text)
}

/// `✓`, green where there is colour.
pub fn tick() -> String {
    paint(GREEN, "✓")
}

/// `✗`, red where there is colour.
pub fn cross() -> String {
    paint(RED, "✗")
}

/// `!`, yellow where there is colour.
pub fn bang() -> String {
    paint(YELLOW, "!")
}

/// The header of step `n` of `of` (a group of `moi init`): a blank line, then
/// `── 3 of 9 · Backups off this server (R2) ──` filled to the width, in bold. Where the width is too
/// small for the title, the rule holds the count and the title follows on lines of its own.
pub fn step_header(n: usize, of: usize, title: &str) -> String {
    let width = width();
    let count = format!("{n} of {of}");
    let full = format!("── {count} · {title} ");
    let mut out = String::from("\n");
    if full.chars().count() + 2 <= width {
        let fill = "─".repeat(width - full.chars().count());
        out.push_str(&bold(&format!("{full}{fill}")));
        out.push('\n');
    } else {
        let lead = format!("── {count} ");
        let fill = "─".repeat(width.saturating_sub(lead.chars().count()).max(2));
        out.push_str(&bold(&format!("{lead}{fill}")));
        out.push('\n');
        for line in wrap(title, width) {
            out.push_str(&bold(&line));
            out.push('\n');
        }
    }
    out
}

/// The line that closes a step: `✓ <title>: <what changed>`, or `· <title>: nothing changed`; wrapped
/// with the following lines under the title.
pub fn step_done(title: &str, changed: Option<&str>) -> String {
    let (mark, text) = match changed {
        Some(what) => (tick(), format!("{title}: {what}")),
        None => ("·".to_string(), format!("{title}: nothing changed")),
    };
    let mut out = String::new();
    for (n, line) in wrap(&text, width().saturating_sub(2).max(12)).into_iter().enumerate() {
        let lead = if n == 0 { mark.clone() } else { " ".to_string() };
        let _ = writeln!(out, "{lead} {line}");
    }
    out
}

/// `text` with its colour escapes written as readable markers (`[bold]…[/]`, `[green]`, `[red]`,
/// `[yellow]`, `[reverse]`): how a golden with colour is kept, so that it can be read.
pub fn markers(text: &str) -> String {
    text.replace(BOLD, "[bold]")
        .replace(GREEN, "[green]")
        .replace(RED, "[red]")
        .replace(YELLOW, "[yellow]")
        .replace("\x1b[7m", "[reverse]")
        .replace(RESET, "[/]")
}

/// Words of `text` in lines of at most `width` columns (a word longer than that stands alone). Line
/// breaks in `text` are kept.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ').filter(|w| !w.is_empty()) {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

/// `label` and `text` as a block: on a wide terminal the label in a column of its own, the text
/// wrapped beside it; on a narrow one the label on its line and the text under it.
fn labelled(out: &mut String, indent: usize, label: &str, column: usize, text: &str, width: usize) {
    let pad = " ".repeat(indent);
    // a step's number is short enough to stay beside its text on any terminal
    if width < NARROW && column > 5 {
        let _ = writeln!(out, "{pad}{label}");
        for line in wrap(text, width.saturating_sub(indent + 2).max(12)) {
            let _ = writeln!(out, "{pad}  {line}");
        }
        return;
    }
    let lead = format!("{label:<column$}");
    let room = width.saturating_sub(indent + column).max(20);
    for (n, line) in wrap(text, room).into_iter().enumerate() {
        let first = if n == 0 { lead.as_str() } else { "" };
        let _ = writeln!(out, "{pad}{first:<column$}{line}");
    }
}

// ------------------------------------------------------------------------------------------ Question

/// What kind of answer a [`Question`] takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Yes or no.
    YesNo,
    /// A line of text; Enter alone keeps what [`Question::no`] says.
    Text,
    /// A line of text that is not shown as it is typed (a password, a token).
    Secret,
}

/// One question to the user, rendered the same way everywhere:
///
/// ```text
/// The catch-all record *.example.com
///   Now:      every name in example.com without a record of its own …
///   If yes:   the same names go to Traefik through this server's tunnel …
///   If no:    nothing changes …
///   Undo:     `moi init domain` puts the old record back …
/// Change it? [y/N]
/// ```
///
/// `Now` and `If yes` name the user's own things (names, containers, files, records, units), not
/// categories. `If no` is always there. `Undo` names the command, or the copy and how to put it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// What the question is about: its first line, in bold.
    pub subject: String,
    /// What is there now.
    pub now: Option<String>,
    /// What a yes (or the typed answer) changes.
    pub yes: Option<String>,
    /// What the answer that keeps things as they are does: always there.
    pub no: String,
    /// How to undo it: the command, or the copy and how to put it back.
    pub undo: Option<String>,
    /// The question itself: its last line.
    pub prompt: String,
    /// What kind of answer it takes.
    pub kind: Kind,
    /// What the user does elsewhere before answering, shown under the subject.
    pub steps: Option<Steps>,
}

impl Question {
    /// A question with a yes or no answer: `subject` is what it is about (its first line), `prompt` the
    /// question itself (its last line), `no` what the answer that keeps things as they are does.
    pub fn yes_no(
        subject: impl Into<String>,
        prompt: impl Into<String>,
        no: impl Into<String>,
    ) -> Self {
        Self {
            subject: subject.into(),
            now: None,
            yes: None,
            no: no.into(),
            undo: None,
            prompt: prompt.into(),
            kind: Kind::YesNo,
            steps: None,
        }
    }

    /// A question answered with a line of text: `yes` says what the answer does, `no` what Enter alone
    /// does.
    pub fn text(
        subject: impl Into<String>,
        prompt: impl Into<String>,
        no: impl Into<String>,
    ) -> Self {
        Self { kind: Kind::Text, ..Self::yes_no(subject, prompt, no) }
    }

    /// Like [`Question::text`], and what is typed is not shown.
    pub fn secret(
        subject: impl Into<String>,
        prompt: impl Into<String>,
        no: impl Into<String>,
    ) -> Self {
        Self { kind: Kind::Secret, ..Self::yes_no(subject, prompt, no) }
    }

    /// What is there now.
    #[must_use]
    pub fn now(mut self, text: impl Into<String>) -> Self {
        self.now = Some(text.into());
        self
    }

    /// What the yes (or the typed answer) changes.
    #[must_use]
    pub fn yes(mut self, text: impl Into<String>) -> Self {
        self.yes = Some(text.into());
        self
    }

    /// What the user does elsewhere first (at Cloudflare, on the router): shown before the answers.
    #[must_use]
    pub fn after_steps(mut self, steps: Steps) -> Self {
        self.steps = Some(steps);
        self
    }

    /// How to undo it: the command, or the copy and how to put it back.
    #[must_use]
    pub fn undo(mut self, text: impl Into<String>) -> Self {
        self.undo = Some(text.into());
        self
    }

    fn labels(&self) -> (&'static str, &'static str) {
        match self.kind {
            Kind::YesNo => ("If yes:", "If no:"),
            Kind::Text | Kind::Secret => ("Typed:", "If empty:"),
        }
    }

    /// Everything above the prompt line.
    pub fn body(&self, width: usize) -> String {
        let (yes, no) = self.labels();
        let column = 10;
        // a question stands apart from what came before it
        let mut out = String::from("\n");
        for line in wrap(&self.subject, width) {
            let _ = writeln!(out, "{}", bold(&line));
        }
        if let Some(steps) = &self.steps {
            out.push_str(&steps.render(width));
            out.push('\n');
        }
        if let Some(now) = &self.now {
            labelled(&mut out, 2, "Now:", column, now, width);
        }
        if let Some(text) = &self.yes {
            labelled(&mut out, 2, yes, column, text, width);
        }
        labelled(&mut out, 2, no, column, &self.no, width);
        if let Some(undo) = &self.undo {
            labelled(&mut out, 2, "Undo:", column, undo, width);
        }
        out
    }

    /// The question as it is asked: its body, then the prompt with `hint` (`[y/N]`) after it.
    pub fn render(&self, hint: &str, width: usize) -> String {
        format!("{}{}", self.body(width), self.prompt_line(hint))
    }

    /// The prompt, on its line of its own: with `hint` after it, and for a secret the note that what is
    /// typed is not shown (only for a secret: an address or a key's id is shown as it is typed).
    pub fn prompt_line(&self, hint: &str) -> String {
        let mut line = self.prompt.clone();
        if self.kind == Kind::Secret {
            line.push_str(" (not shown as you type)");
        }
        if !hint.is_empty() {
            let _ = write!(line, " {hint}");
        }
        line.push(' ');
        line
    }
}

/// `[Y/n]` or `[y/N]`.
pub fn hint(default: bool) -> &'static str {
    if default { "[Y/n]" } else { "[y/N]" }
}

/// Put a yes-or-no [`Question`] to whoever is at the terminal: `None` when nobody is there (no
/// terminal, no answer in time, or three answers that were neither yes nor no). On a terminal that can,
/// the answer is chosen with the arrow keys and Enter, the default highlighted; `y` and `n` still work.
pub fn ask_yes_no(host: &dyn Terminal, question: &Question, default: bool) -> Option<bool> {
    if !host.at_terminal() {
        return None;
    }
    yes_no_within(host, question, default, WAIT)
}

/// A yes or no that must come within `limit`, asked also where stdin is no terminal: what is in force
/// now undoes itself unless somebody answers yes in time (the firewall applied over SSH, whose session
/// may be cut off by the rules themselves). No answer, an empty line or the time running out is a no.
pub fn confirm_within(host: &dyn Terminal, question: &Question, limit: Duration) -> Option<bool> {
    yes_no_within(host, question, false, limit)
}

fn yes_no_within(
    host: &dyn Terminal,
    question: &Question,
    default: bool,
    limit: Duration,
) -> Option<bool> {
    if host.can_choose() {
        let options = ["Yes".to_string(), "No".to_string()];
        let body = format!("{}{}", question.body(width()), question.prompt_line(""));
        return match host.choose(&body, &options, usize::from(!default), limit) {
            Ok(Some(index)) => Some(index == 0),
            _ => None,
        };
    }
    let text = question.render(hint(default), width());
    for _ in 0..3 {
        let answer = host.ask(&text, limit).ok().flatten()?;
        match answer.trim().to_lowercase().as_str() {
            "" => return Some(default),
            "y" | "yes" => return Some(true),
            "n" | "no" => return Some(false),
            _ => {}
        }
    }
    None
}

/// One thing a [`Choice`] offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// Its name: what is chosen, and what can be typed.
    pub name: String,
    /// What choosing it does, on its own line beside the name.
    pub does: String,
}

/// A question answered by choosing one of several things, each with its own line of what it does:
///
/// ```text
/// What should this device reach?
///   Devbox    dev@ in the VM, where your code and agents are
///   Server    a shell on the server itself, as dev
/// ❯ Both      the two
/// ```
///
/// It has no yes and no no, so it is a type of its own and not a [`Question`]: Enter takes the
/// default, which is the one marked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What the question is about: its first line, in bold.
    pub subject: String,
    /// What is there now.
    pub now: Option<String>,
    /// What can be chosen, in the order shown.
    pub offers: Vec<Offer>,
    /// Which one Enter alone takes: an index into `offers`.
    pub default: usize,
    /// How to undo it: the command, or the copy and how to put it back.
    pub undo: Option<String>,
}

impl Choice {
    /// A choice between `offers`, each a name and what choosing it does; Enter alone takes the one
    /// at `default`.
    pub fn new<N: Into<String>, D: Into<String>>(
        subject: impl Into<String>,
        offers: impl IntoIterator<Item = (N, D)>,
        default: usize,
    ) -> Self {
        let offers: Vec<Offer> = offers
            .into_iter()
            .map(|(name, does)| Offer { name: name.into(), does: does.into() })
            .collect();
        let default = default.min(offers.len().saturating_sub(1));
        Self { subject: subject.into(), now: None, offers, default, undo: None }
    }

    /// What is there now.
    #[must_use]
    pub fn now(mut self, text: impl Into<String>) -> Self {
        self.now = Some(text.into());
        self
    }

    /// How to undo it: the command, or the copy and how to put it back.
    #[must_use]
    pub fn undo(mut self, text: impl Into<String>) -> Self {
        self.undo = Some(text.into());
        self
    }

    /// Everything above what is chosen from: the subject, then what is there now and the undo.
    pub fn body(&self, width: usize) -> String {
        let mut out = String::from("\n");
        for line in wrap(&self.subject, width) {
            let _ = writeln!(out, "{}", bold(&line));
        }
        if let Some(now) = &self.now {
            labelled(&mut out, 2, "Now:", 10, now, width);
        }
        if let Some(undo) = &self.undo {
            labelled(&mut out, 2, "Undo:", 10, undo, width);
        }
        out
    }

    /// One line per offer: its name, then what it does, the names in one column.
    pub fn lines(&self) -> Vec<String> {
        let column = self.offers.iter().map(|o| o.name.chars().count()).max().unwrap_or(0) + 4;
        self.offers
            .iter()
            .map(|o| format!("{:<column$}{}", o.name, o.does).trim_end().to_string())
            .collect()
    }
}

/// Put a [`Choice`] to whoever is at the terminal: the index chosen, `None` when nobody is there. On
/// a terminal that can, with the arrow keys and Enter, the default highlighted; otherwise the offers
/// are numbered, and a number or a name is typed (Enter alone: the default).
pub fn ask_choice(host: &dyn Terminal, choice: &Choice) -> Option<usize> {
    if !host.at_terminal() || choice.offers.is_empty() {
        return None;
    }
    let default = choice.default.min(choice.offers.len() - 1);
    let lines = choice.lines();
    let mut text = choice.body(width());
    if host.can_choose() {
        return host.choose(&text, &lines, default, WAIT).ok().flatten();
    }
    for (n, line) in lines.iter().enumerate() {
        let mark = if n == default { " (Enter)" } else { "" };
        let _ = writeln!(text, "  {}. {line}{mark}", n + 1);
    }
    let _ = write!(text, "Number or name [{}] ", default + 1);
    let names: Vec<&str> = choice.offers.iter().map(|o| o.name.as_str()).collect();
    for _ in 0..3 {
        let answer = host.ask(&text, WAIT).ok().flatten()?;
        if let Some(index) = chosen(&answer, &names, default) {
            return Some(index);
        }
    }
    None
}

/// Which of `options` a typed answer names: Enter alone the default, a number from 1, or the start of
/// one option's name (case ignored) when it starts only that one.
pub fn chosen(answer: &str, options: &[&str], default: usize) -> Option<usize> {
    let answer = answer.trim().to_lowercase();
    if answer.is_empty() {
        return Some(default);
    }
    if let Ok(n) = answer.parse::<usize>() {
        return (1..=options.len()).contains(&n).then(|| n - 1);
    }
    let starts: Vec<usize> = options
        .iter()
        .enumerate()
        .filter(|(_, o)| o.to_lowercase().starts_with(&answer))
        .map(|(n, _)| n)
        .collect();
    match starts.as_slice() {
        [one] => Some(*one),
        _ => options.iter().position(|o| o.to_lowercase() == answer),
    }
}

/// Put a [`Question`] answered with text: the line, trimmed (empty for Enter alone); `None` when
/// nobody is there. A [`Kind::Secret`] question is not echoed.
pub fn ask_line(host: &dyn Terminal, question: &Question) -> Option<String> {
    let text = question.render("", width());
    let answer = match question.kind {
        Kind::Secret => host.ask_secret(&text, WAIT),
        Kind::YesNo | Kind::Text => {
            if !host.at_terminal() {
                return None;
            }
            host.ask(&text, WAIT)
        }
    };
    answer.ok().flatten().map(|a| a.trim().to_string())
}

/// A line answered also where stdin is no terminal, within `limit`: a word the user types to let
/// something happen that `--yes` never answers (the rebuild's firewall and ports), which may come
/// through a pipe (`echo yes | moi restore …`). `None` when nothing came in time.
pub fn ask_line_within(
    host: &dyn Terminal,
    question: &Question,
    limit: Duration,
) -> Option<String> {
    let text = question.render("", width());
    host.ask(&text, limit).ok().flatten().map(|a| a.trim().to_string())
}

// ---------------------------------------------------------------------------------------------- Steps

/// One step of [`Steps`], with a warning where a wrong click costs something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// What is done in this step.
    pub text: String,
    /// An address, drawn on a line of its own and never broken, so that it can be long-pressed and
    /// copied on a phone.
    pub address: Option<String>,
    /// What a wrong click costs, when one does.
    pub careful: Option<String>,
}

/// What the user does outside the server (at Cloudflare, on the router, on a phone, in another app),
/// rendered the same way everywhere: numbered steps from the exact address, the exact clicks and
/// values, how moi checks it afterwards and what to do when that check fails; the simplest way first,
/// then another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Steps {
    /// What is done, and where: "At Cloudflare: give the token moi has one more permission".
    pub title: String,
    /// Why it is needed, in the user's words.
    pub why: Option<String>,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// How moi checks it afterwards.
    pub check: String,
    /// What to do when that check fails.
    pub fails: String,
    /// Another way, when the first is not possible.
    pub instead: Option<Box<Steps>>,
}

impl Steps {
    /// Steps titled `title`, checked by `check`, with what to do when that check fails.
    pub fn new(
        title: impl Into<String>,
        check: impl Into<String>,
        fails: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            why: None,
            steps: Vec::new(),
            check: check.into(),
            fails: fails.into(),
            instead: None,
        }
    }

    /// Why it is needed, in the user's words.
    #[must_use]
    pub fn why(mut self, text: impl Into<String>) -> Self {
        self.why = Some(text.into());
        self
    }

    /// The next step.
    #[must_use]
    pub fn step(mut self, text: impl Into<String>) -> Self {
        self.steps.push(Step { text: text.into(), address: None, careful: None });
        self
    }

    /// The next step, with a warning about what a wrong click costs.
    #[must_use]
    pub fn careful(mut self, text: impl Into<String>, careful: impl Into<String>) -> Self {
        self.steps.push(Step { text: text.into(), address: None, careful: Some(careful.into()) });
        self
    }

    /// The step that opens a page: `Open the page "<page>" (<where>):` with `url` on the line under it.
    #[must_use]
    pub fn open(mut self, page: &str, url: impl Into<String>) -> Self {
        self.steps.push(Step {
            text: format!("Open the page \"{page}\":"),
            address: Some(url.into()),
            careful: None,
        });
        self
    }

    /// A step with an address to open or copy, which stands on its own line under the step's text.
    #[must_use]
    pub fn at(mut self, text: impl Into<String>, address: impl Into<String>) -> Self {
        self.steps.push(Step { text: text.into(), address: Some(address.into()), careful: None });
        self
    }

    /// Another way to the same end.
    #[must_use]
    pub fn instead(mut self, other: Steps) -> Self {
        // each way ends in its own words: the first way's check is not the other's
        debug_assert!(
            other.check != self.check && other.fails != self.fails,
            "the other way of \"{}\" shares its Then or If not word for word",
            self.title
        );
        self.instead = Some(Box::new(other));
        self
    }

    /// The steps as they are shown, at `width` columns.
    pub fn render(&self, width: usize) -> String {
        let mut out = String::new();
        self.write(&mut out, width);
        out
    }

    fn write(&self, out: &mut String, width: usize) {
        out.push('\n');
        for line in wrap(&self.title, width) {
            let _ = writeln!(out, "{}", bold(&line));
        }
        if let Some(why) = &self.why {
            labelled(out, 2, "Why:", 6, why, width);
        }
        for (n, step) in self.steps.iter().enumerate() {
            let number = format!("{}.", n + 1);
            let column = number.len() + 1;
            labelled(out, 2, &number, column, &step.text, width);
            if let Some(address) = &step.address {
                let _ = writeln!(out, "{}{address}", " ".repeat(2 + column));
            }
            if let Some(careful) = &step.careful {
                labelled(out, 2 + column, "Careful:", 10, careful, width);
            }
        }
        labelled(out, 2, "Then:", 12, &self.check, width);
        labelled(out, 2, "If not:", 12, &self.fails, width);
        if let Some(other) = &self.instead {
            let _ = writeln!(out, "\nOr, instead:");
            other.write(out, width);
        }
    }
}

// --------------------------------------------------------------------------------------------- Change

/// Where a change happened: the summary at the end of a run groups by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// This server.
    Server,
    /// Cloudflare.
    Cloudflare,
    /// Uptime Kuma.
    Kuma,
    /// The reverse proxy.
    Proxy,
    /// `AdGuard` Home.
    AdGuard,
    /// Homepage.
    Homepage,
    /// Beszel.
    Beszel,
    /// The router.
    Router,
    /// Dokploy.
    Dokploy,
    /// The devbox VM: what is installed or set up in it.
    Devbox,
}

impl Place {
    /// Its name in the summary.
    pub fn title(self) -> &'static str {
        match self {
            Place::Server => "This server",
            Place::Cloudflare => "Cloudflare",
            Place::Kuma => "Uptime Kuma",
            Place::Proxy => "The reverse proxy",
            Place::AdGuard => "AdGuard Home",
            Place::Homepage => "Homepage",
            Place::Beszel => "Beszel",
            Place::Router => "The router",
            Place::Dokploy => "Dokploy",
            Place::Devbox => "The devbox VM",
        }
    }

    /// Its name where it is stored.
    pub fn key(self) -> &'static str {
        match self {
            Place::Server => "server",
            Place::Cloudflare => "cloudflare",
            Place::Kuma => "kuma",
            Place::Proxy => "proxy",
            Place::AdGuard => "adguard",
            Place::Homepage => "homepage",
            Place::Beszel => "beszel",
            Place::Router => "router",
            Place::Dokploy => "dokploy",
            Place::Devbox => "devbox",
        }
    }

    /// The place stored as `key`; [`Place::Server`] for one not known.
    pub fn from_key(key: &str) -> Self {
        [
            Place::Cloudflare,
            Place::Kuma,
            Place::Proxy,
            Place::AdGuard,
            Place::Homepage,
            Place::Beszel,
            Place::Router,
            Place::Dokploy,
            Place::Devbox,
        ]
        .into_iter()
        .find(|p| p.key() == key)
        .unwrap_or(Place::Server)
    }
}

/// One change moi made (or, in a dry run, would make): what, before → after, why, where the copy of
/// the old state is kept and how to undo it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Where it happened.
    pub place: Place,
    /// The thing changed, by its own name: "DNS record *.example.com", "monitor atlas: dozzle".
    pub what: String,
    /// How it was; `None` when it did not exist.
    pub before: Option<String>,
    /// How it is now; `None` when it is gone.
    pub after: Option<String>,
    /// Why: the answer, the flag or what moi saw that made it.
    pub why: String,
    /// Where the copy of what was there is kept.
    pub copy: Option<String>,
    /// The command (or the steps) that undoes it.
    pub undo: Option<String>,
    /// The command or the daemon's job that made it; filled in by the [`Record`].
    pub by: String,
    /// The run it belongs to, which stores it: the outermost command or job on the thread. Not
    /// stored: a kept change says only who made it.
    #[serde(skip)]
    pub run: String,
}

impl Change {
    /// A change to `what` at `place`, because `why`.
    pub fn new(place: Place, what: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            place,
            what: what.into(),
            before: None,
            after: None,
            why: why.into(),
            copy: None,
            undo: None,
            by: String::new(),
            run: String::new(),
        }
    }

    /// How it was.
    #[must_use]
    pub fn before(mut self, text: impl Into<String>) -> Self {
        self.before = Some(text.into());
        self
    }

    /// How it is now.
    #[must_use]
    pub fn after(mut self, text: impl Into<String>) -> Self {
        self.after = Some(text.into());
        self
    }

    /// Where the copy of what was there is kept.
    #[must_use]
    pub fn copy(mut self, text: impl Into<String>) -> Self {
        self.copy = Some(text.into());
        self
    }

    /// The command (or the steps) that undoes it.
    #[must_use]
    pub fn undo(mut self, text: impl Into<String>) -> Self {
        self.undo = Some(text.into());
        self
    }

    /// `before → after`, with "none" and "gone" for the ends that are not there.
    pub fn transition(&self) -> String {
        let before = self.before.as_deref().unwrap_or("none");
        let after = self.after.as_deref().unwrap_or("gone");
        format!("{before} → {after}")
    }

    /// The change on one line: `what: before → after; because why; the old one is in copy; undo: …`.
    pub fn line(&self) -> String {
        let mut line = format!("{}: {}; because {}", self.what, self.transition(), self.why);
        if let Some(copy) = &self.copy {
            let _ = write!(line, "; the old one is in {copy}");
        }
        if let Some(undo) = &self.undo {
            let _ = write!(line, "; undo: {undo}");
        }
        line
    }

    /// The same line for a dry run: what would change.
    pub fn would(&self) -> String {
        let mut line =
            format!("would change {}: {}; because {}", self.what, self.transition(), self.why);
        if let Some(undo) = &self.undo {
            let _ = write!(line, "; undo: {undo}");
        }
        line
    }
}

/// The summary of `changes`, grouped by where they happened: empty when there are none.
pub fn summary(changes: &[Change], width: usize) -> String {
    if changes.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let count = changes.len();
    let _ = writeln!(
        out,
        "What changed in this run ({count} {}):",
        if count == 1 { "change" } else { "changes" }
    );
    let mut places: Vec<Place> = changes.iter().map(|c| c.place).collect();
    places.sort();
    places.dedup();
    for place in places {
        let _ = writeln!(out, "  {}", place.title());
        for change in changes.iter().filter(|c| c.place == place) {
            for (n, line) in
                wrap(&change.line(), width.saturating_sub(6).max(20)).into_iter().enumerate()
            {
                let _ = writeln!(out, "    {}{line}", if n == 0 { "- " } else { "  " });
            }
        }
    }
    let _ = writeln!(
        out,
        "Every change is kept: `{}` shows them again, with what made each.",
        log_command()
    );
    out
}

/// The command that shows the changes kept: `moi log` unless the program said otherwise.
static LOG: Mutex<Option<String>> = Mutex::new(None);

/// What [`summary`] names as the command that shows the changes kept: `devbox log` for devbox.
/// Without it, `moi log`.
pub fn log_with(command: &str) {
    *LOG.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(command.to_owned());
}

fn log_command() -> String {
    LOG.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| "moi log".to_owned())
}

thread_local! {
    /// The command or job running on this thread, for [`Change::by`].
    static BY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// While the guard lives, changes recorded on this thread were made by `by` (`moi init`, `the
/// daemon's job monitors`).
pub fn by(by: impl Into<String>) -> ByGuard {
    BY.with(|b| b.borrow_mut().push(by.into()));
    ByGuard(())
}

/// Ends what [`by`] began.
#[derive(Debug)]
pub struct ByGuard(());

impl Drop for ByGuard {
    fn drop(&mut self) {
        BY.with(|b| b.borrow_mut().pop());
    }
}

/// The command or job running on this thread, as [`by`] named it: who makes a change now.
/// `None` when nothing named one.
#[must_use]
pub fn running_by() -> Option<String> {
    BY.with(|b| b.borrow().last().cloned())
}

/// Who made a change on a thread that runs no command or job of its own.
const UNNAMED: &str = "moi";

/// The run a change belongs to (the outermost label on the thread) and who made it (the innermost).
fn current_by() -> (String, String) {
    BY.with(|b| {
        let b = b.borrow();
        let run = b.first().cloned().unwrap_or_else(|| UNNAMED.to_string());
        let by = b.last().cloned().unwrap_or_else(|| UNNAMED.to_string());
        (run, by)
    })
}

/// The changes of the running command or job, kept by its `Host` until they are shown and stored.
#[derive(Debug, Default)]
pub struct Record {
    changes: Mutex<Vec<Change>>,
}

/// The record of a `Host` that keeps none of its own.
pub static NOWHERE: LazyLock<Record> = LazyLock::new(Record::default);

impl Record {
    /// Keep `change` without showing it: it was shown already, as an embedder's record keeps what
    /// devbox's own record showed as it happened.
    pub fn keep(&self, mut change: Change) {
        fill(&mut change);
        self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(change);
    }

    /// Keep `change`, and show it on the terminal as it happens.
    pub fn add(&self, mut change: Change) {
        fill(&mut change);
        crate::ui::current().note(crate::ui::Tone::Info, &change.line());
        self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(change);
    }

    /// How many changes are kept now: a step notes it when it begins, to say at its end what it changed.
    pub fn len(&self) -> usize {
        self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// Whether none is kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The changes kept since there were `count` (a copy: they stay kept for the end of the run).
    pub fn since(&self, count: usize) -> Vec<Change> {
        self.changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .skip(count)
            .cloned()
            .collect()
    }

    /// Everything kept so far, which is then no longer kept.
    pub fn take(&self) -> Vec<Change> {
        std::mem::take(&mut *self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// The changes of the run `by` (what a command or job inside it made too), and those of threads
    /// that run none, which are then no longer kept (a daemon's jobs run at once on their own threads).
    pub fn take_by(&self, by: &str) -> Vec<Change> {
        let mut all = self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // what a thread without a command or job of its own changed is the running one's
        let (mut mine, rest): (Vec<Change>, Vec<Change>) =
            std::mem::take(&mut *all).into_iter().partition(|c| c.run == by || c.run == UNNAMED);
        *all = rest;
        for change in mine.iter_mut().filter(|c| c.by == UNNAMED) {
            by.clone_into(&mut change.by);
        }
        mine
    }
}

/// The run and who made it, where the change does not say them already.
fn fill(change: &mut Change) {
    let (run, by) = current_by();
    if change.run.is_empty() {
        change.run = run;
    }
    if change.by.is_empty() {
        change.by = by;
    }
}

/// Record a change of `host`'s: shown at once, summed up at the end of the run, stored for `moi log`.
pub fn changed(host: &dyn Terminal, change: Change) {
    host.changed(change);
}

/// A change as `moi log` shows it: when, and the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// RFC 3339, UTC.
    pub time: String,
    /// The change.
    #[serde(flatten)]
    pub change: Change,
}
