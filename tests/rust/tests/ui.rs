//! The terminal look (`devbox_core::ui`): what is drawn where, and that without a terminal
//! nothing changes, byte for byte.

use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use devbox_core::ui::{self, Status, Style, Tone, Ui};
use proptest::prelude::*;

/// A sink the tests can read back.
#[derive(Clone, Default)]
struct Screen(Arc<Mutex<Vec<u8>>>);

impl Screen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

impl Write for Screen {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const LIVE: Style =
    Style { color: true, live: true, unicode: true, width: 100, stdout_piped: false };

/// `text` without its ANSI escapes.
fn strip(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn env(vars: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_owned())
}

#[test]
fn a_terminal_gets_colour_and_the_live_region_and_a_pipe_gets_neither() {
    let style = Style::detect("devbox", &env(&[("TERM", "xterm-256color")]), true, true, Some(120));
    assert_eq!(
        style,
        Style { color: true, live: true, unicode: true, width: 120, stdout_piped: false }
    );
    let piped = Style::detect("devbox", &env(&[]), false, false, None);
    assert!(!piped.color && !piped.live);
}

#[test]
fn the_environment_can_turn_each_part_off_or_force_colour() {
    let tty = |vars| Style::detect("devbox", &env(vars), true, true, None);
    assert_eq!(tty(&[("DEVBOX_PLAIN", "1")]), Style::PLAIN);
    assert_eq!(tty(&[("TERM", "dumb")]), Style::PLAIN);
    assert!(!tty(&[("NO_COLOR", "1")]).color);
    assert!(tty(&[("NO_COLOR", "1")]).live);
    assert!(!tty(&[("CI", "true")]).live);
    assert!(!tty(&[("TERM", "linux")]).unicode);
    assert_eq!(tty(&[("COLUMNS", "132")]).width, 132);
    assert!(tty(&[("DEVBOX_PLAIN", "0")]).live);
    let forced = Style::detect("devbox", &env(&[("FORCE_COLOR", "1")]), false, false, None);
    assert!(forced.color && !forced.live);
}

#[test]
fn durations_and_time_left_read_like_people_say_them() {
    assert_eq!(ui::duration(Duration::from_secs(8)), "8s");
    assert_eq!(ui::duration(Duration::from_secs(65)), "1m 05s");
    assert_eq!(ui::duration(Duration::from_mins(123)), "2h 03m");
    assert_eq!(ui::remaining(Duration::from_secs(4)), "a few seconds left");
    assert_eq!(ui::remaining(Duration::from_secs(22)), "about 25s left");
    assert_eq!(ui::remaining(Duration::from_secs(150)), "about 3 min left");
}

#[test]
fn a_count_gives_a_bar_and_the_time_left_at_the_rate_so_far() {
    let status = Status {
        title: "Syncing repositories".to_owned(),
        detail: Some("fetching notes-app".to_owned()),
        count: Some((4, 12)),
        ..Status::default()
    };
    let lines: Vec<String> =
        ui::status_lines(LIVE, &status, Duration::from_secs(20)).iter().map(|l| strip(l)).collect();
    assert!(lines[0].contains("Syncing repositories"), "{lines:?}");
    assert!(lines[0].contains("4/12"), "{lines:?}");
    assert!(lines[0].contains("about 40s left"), "{lines:?}");
    assert!(lines[0].contains('━') && lines[0].contains('─'), "{lines:?}");
    assert_eq!(lines[1], "  ↳ fetching notes-app");
}

#[test]
fn an_expected_duration_that_ran_out_says_so_instead_of_a_full_bar() {
    let status = Status {
        title: "Provision the VM".to_owned(),
        explain: Some("Installing Rex".to_owned()),
        expect: Some(Duration::from_mins(1)),
        step: Some((5, 13)),
        ..Status::default()
    };
    let early = strip(&ui::status_lines(LIVE, &status, Duration::from_secs(15))[0]);
    assert!(
        early.contains("[5/13] Provision the VM") && early.contains("about 45s left"),
        "{early}"
    );
    let late = ui::status_lines(LIVE, &status, Duration::from_secs(90));
    assert!(strip(&late[0]).contains("taking longer than usual"));
    assert_eq!(strip(&late[1]), "  Installing Rex");
}

#[test]
fn a_task_draws_on_the_live_terminal_and_ends_with_a_permanent_line() {
    let screen = Screen::default();
    let ui = Ui::manual(LIVE, Box::new(screen.clone()));
    let task = ui.task("Creating the VM").explain("Incus is downloading the image");
    task.say("image 40 %");
    ui.redraw();
    let drawn = strip(&screen.text());
    assert!(drawn.contains("Creating the VM") && drawn.contains("image 40 %"), "{drawn}");
    task.done(None);
    let text = strip(&screen.text());
    let last = text.rsplit('\r').next().unwrap();
    assert!(last.contains("✓ Creating the VM"), "{text:?}");
    assert!(last.ends_with('\n'), "the region is gone after the last line: {text:?}");
}

#[test]
fn what_is_printed_while_a_task_runs_appears_above_it() {
    let screen = Screen::default();
    let ui = Ui::manual(LIVE, Box::new(screen.clone()));
    let _task = ui.task("Syncing");
    ui.redraw();
    let mut stdout = Vec::new();
    writeln!(ui.out(&mut stdout), "  ✓ notes-app").unwrap();
    assert_eq!(stdout, b"  \xe2\x9c\x93 notes-app\n");
    // Cleared before the line, drawn again after it.
    let text = screen.text();
    let cleared = text.rfind("\x1b[2K").unwrap();
    assert!(strip(&text[cleared..]).contains("Syncing"), "{text:?}");
}

#[test]
fn a_question_keeps_the_region_off_until_its_line_ends() {
    let screen = Screen::default();
    let ui = Ui::manual(LIVE, Box::new(screen.clone()));
    let _task = ui.task("Planning");
    let mut stdout = Vec::new();
    write!(ui.out(&mut stdout), "Apply? [y/N] ").unwrap();
    let before = screen.text().len();
    ui.redraw();
    assert_eq!(screen.text().len(), before, "nothing drawn while the question is open");
    writeln!(ui.out(&mut stdout), "y").unwrap();
    ui.redraw();
    assert!(strip(&screen.text()[before..]).contains("Planning"));
    let asked = ui.pause(|| {
        let before = screen.text().len();
        ui.redraw();
        screen.text().len() == before
    });
    assert!(asked, "nothing drawn during a pause");
}

#[test]
fn a_command_appears_only_if_it_takes_more_than_a_moment() {
    let screen = Screen::default();
    let ui = Ui::manual(LIVE, Box::new(screen.clone()));
    let command = ui.command("Checking everything", Some("one by one"));
    ui.redraw();
    assert_eq!(screen.text(), "");
    std::thread::sleep(Duration::from_millis(400));
    ui.redraw();
    assert!(strip(&screen.text()).contains("Checking everything"));
    command.finish(true);
}

#[test]
fn without_a_terminal_nothing_is_drawn_and_output_passes_through() {
    let screen = Screen::default();
    let ui = Ui::manual(Style::PLAIN, Box::new(screen.clone()));
    let command = ui.command("Setting up", None);
    let task = ui.task("Step").expect(Duration::from_secs(5)).step(1, 2);
    task.count(1, 2);
    task.say("detail");
    ui.note(Tone::Info, "a note");
    let mut stdout = Vec::new();
    write!(ui.out(&mut stdout), "Apply? ").unwrap();
    task.fail("why");
    command.finish(false);
    ui.redraw();
    assert_eq!(screen.text(), "");
    assert_eq!(stdout, b"Apply? ");
    assert_eq!(ui.highlight("  ✓ ok — `devbox up`\n"), "  ✓ ok — `devbox up`\n");
}

#[test]
fn a_report_gets_colour_by_what_its_lines_say() {
    let style = Style { color: true, ..Style::PLAIN };
    let report = "  ✓ Incus — 6.0\n  ✗ Gateway — down\n      fix: run `devbox up`\n 3. Secrets\n  Editor      https://code.example.com\n";
    let lit = ui::highlight(style, report);
    assert_eq!(strip(&lit), report);
    assert!(lit.contains("\x1b[32m✓"), "{lit:?}");
    assert!(lit.contains("\x1b[31m✗"), "{lit:?}");
    assert!(lit.contains("\x1b[33mfix"), "{lit:?}");
    assert!(lit.contains("\x1b[35m`devbox up`"), "{lit:?}");
    assert!(lit.contains("\x1b[35mhttps://code.example.com"), "{lit:?}");
    assert!(lit.contains("\x1b[1mSecrets"), "{lit:?}");
    let more = "[storage] down: sda failing\n  review **qbittorrent** `/config`\n";
    let lit = ui::highlight(style, more);
    assert_eq!(strip(&lit), more);
    assert!(lit.contains("\x1b[31mdown"), "{lit:?}");
    assert!(lit.contains("\x1b[33mreview"), "{lit:?}");
    assert!(lit.contains("\x1b[1m**qbittorrent**"), "{lit:?}");
}

#[test]
fn highlighted_output_colours_whole_lines_and_keeps_the_bytes_without_colour() {
    let colour = Ui::manual(Style { color: true, ..Style::PLAIN }, Box::new(std::io::sink()));
    let mut stdout = Vec::new();
    write!(colour.out_highlighted(&mut stdout), "  ✓ fine\nhalf ").unwrap();
    let text = String::from_utf8(stdout).unwrap();
    assert!(text.starts_with("  \x1b[32m✓\x1b[0m fine\n"), "{text:?}");
    assert!(text.ends_with("\nhalf "), "{text:?}");
    let plain = Ui::manual(Style::PLAIN, Box::new(std::io::sink()));
    let mut stdout = Vec::new();
    write!(plain.out_highlighted(&mut stdout), "  ✓ fine\nhalf ").unwrap();
    assert_eq!(stdout, "  ✓ fine\nhalf ".as_bytes());
}

proptest! {
    /// Colour only ever adds escapes: taking them out gives the report back.
    #[test]
    fn highlight_never_changes_the_words(text in "[ -~✓✗↓·\n`]{0,200}") {
        let style = Style { color: true, ..Style::PLAIN };
        prop_assert_eq!(strip(&ui::highlight(style, &text)), text);
    }

    /// The region's lines fit the terminal, so they never wrap and redrawing stays exact.
    #[test]
    fn live_lines_fit_the_terminal(
        title in "[a-zA-Z ]{0,200}",
        detail in "[a-z ]{0,200}",
        width in 20usize..200,
        secs in 0u64..10_000,
        done in 0u64..50,
    ) {
        let style = Style { width, ..LIVE };
        let status = Status {
            title,
            detail: Some(detail),
            explain: Some("why it takes long".repeat(10)),
            count: Some((done, 50)),
            step: Some((3, 13)),
            ..Status::default()
        };
        for line in ui::status_lines(style, &status, Duration::from_secs(secs)) {
            let shown = strip(&line).chars().count();
            prop_assert!(shown < width, "{} wide on {}: {:?}", shown, width, strip(&line));
        }
    }
}

/// A terminal `width` columns wide, as far as the live region uses one: printable characters
/// with autowrap (a line exactly as wide waits at its end, as VT terminals do), `\r`, `\n` (as
/// `\r\n`),
/// erase line (`ESC[2K`), cursor up (`ESC[<n>A`); colours are ignored. Resizing keeps each row's
/// text and cuts it, as xterm does.
struct Vt {
    width: usize,
    rows: Vec<Vec<char>>,
    row: usize,
    col: usize,
    pending_wrap: bool,
}

impl Vt {
    fn new(width: usize) -> Self {
        Self { width, rows: vec![Vec::new()], row: 0, col: 0, pending_wrap: false }
    }

    fn resize(&mut self, width: usize) {
        self.width = width;
        for row in &mut self.rows {
            row.truncate(width);
        }
        self.col = self.col.min(width - 1);
        self.pending_wrap = false;
    }

    fn down(&mut self) {
        self.row += 1;
        if self.row == self.rows.len() {
            self.rows.push(Vec::new());
        }
    }

    fn feed(&mut self, bytes: &str) {
        let mut chars = bytes.chars();
        while let Some(c) = chars.next() {
            match c {
                '\r' => {
                    self.col = 0;
                    self.pending_wrap = false;
                }
                // The terminal's driver sends `\n` as `\r\n` (ONLCR, on by default).
                '\n' => {
                    self.down();
                    self.col = 0;
                    self.pending_wrap = false;
                }
                '\x1b' => {
                    assert_eq!(chars.next(), Some('['), "only CSI is drawn");
                    let mut params = String::new();
                    let end = chars.by_ref().find(|c| {
                        let done = c.is_ascii_alphabetic();
                        if !done {
                            params.push(*c);
                        }
                        done
                    });
                    match (end, params.as_str()) {
                        (Some('K'), "2") => self.rows[self.row].clear(),
                        (Some('A'), n) => {
                            let n: usize = if n.is_empty() { 1 } else { n.parse().unwrap() };
                            self.row = self.row.saturating_sub(n);
                            self.pending_wrap = false;
                        }
                        (Some('m'), _) => {}
                        other => panic!("unexpected escape {other:?}"),
                    }
                }
                c => {
                    if self.pending_wrap {
                        self.down();
                        self.col = 0;
                        self.pending_wrap = false;
                    }
                    let row = &mut self.rows[self.row];
                    if row.len() <= self.col {
                        row.resize(self.col + 1, ' ');
                    }
                    row[self.col] = c;
                    if self.col + 1 == self.width {
                        self.pending_wrap = true;
                    } else {
                        self.col += 1;
                    }
                }
            }
        }
    }

    /// The rows that are not blank.
    fn shown(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| row.iter().collect::<String>().trim_end().to_owned())
            .filter(|row| !row.is_empty())
            .collect()
    }
}

/// A screen the region is drawn on and a terminal that shows what was sent to it so far.
struct Phone {
    screen: Screen,
    sent: usize,
    vt: Vt,
    width: Arc<Mutex<usize>>,
}

impl Phone {
    fn new(width: usize) -> (Self, Ui) {
        let screen = Screen::default();
        let ui = Ui::manual(LIVE, Box::new(screen.clone()));
        let shared = Arc::new(Mutex::new(width));
        let asked = Arc::clone(&shared);
        ui.measure(move || Some(*asked.lock().unwrap()));
        (Self { screen, sent: 0, vt: Vt::new(width), width: shared }, ui)
    }

    fn show(&mut self) -> Vec<String> {
        let text = self.screen.text();
        self.vt.feed(&text[self.sent..]);
        self.sent = text.len();
        self.vt.shown()
    }

    fn turn(&mut self, width: usize) {
        self.show();
        *self.width.lock().unwrap() = width;
        self.vt.resize(width);
    }
}

fn busy(ui: &Ui) -> ui::Task {
    let task = ui
        .task("Cleaning up after the closed terminals of three sessions")
        .explain("Measuring what sessions hold and what grew; a large directory takes a while")
        .expect(Duration::from_secs(60))
        .step(2, 5);
    task.say("measuring /home/dev/code/notes-app/node_modules and its neighbours");
    task
}

#[test]
fn the_live_region_at_38_and_80_columns_leaves_nothing_once_erased() {
    for width in [38, 80] {
        let (mut phone, ui) = Phone::new(width);
        let task = busy(&ui);
        for _ in 0..12 {
            ui.redraw();
        }
        let shown = phone.show();
        assert_eq!(shown.len(), 3, "the title, the detail and the explanation: {shown:#?}");
        assert!(shown.iter().all(|row| row.chars().count() < width), "{shown:#?}");
        drop(task);
        assert_eq!(phone.show(), [] as [String; 0], "at {width} columns");
    }
}

#[test]
fn a_width_change_between_two_draws_leaves_nothing() {
    for (from, to) in [(80, 38), (38, 80), (100, 24), (24, 60)] {
        let (mut phone, ui) = Phone::new(from);
        let task = busy(&ui);
        ui.redraw();
        phone.turn(to);
        ui.redraw();
        ui.redraw();
        let shown = phone.show();
        assert!(shown.iter().all(|row| row.chars().count() < to), "{from}→{to}: {shown:#?}");
        task.done(None);
        // Only the permanent line is left, which may wrap like any other line printed.
        let shown = phone.show().concat();
        assert!(shown.starts_with("✓ Cleaning") && shown.ends_with("0s"), "{from}→{to}: {shown}");
        assert!(!shown.contains('↳') && !shown.contains("Measuring"), "{from}→{to}: {shown}");
    }
}

#[test]
fn below_thirty_columns_the_region_is_the_title_and_the_time() {
    let (mut phone, ui) = Phone::new(24);
    let _task = busy(&ui);
    ui.redraw();
    let shown = phone.show();
    assert_eq!(shown.len(), 1, "{shown:#?}");
    assert!(shown[0].starts_with("⠋ [2/5] Cleaning") && shown[0].ends_with("0s"), "{shown:?}");
}

#[test]
fn a_line_exactly_as_wide_as_the_terminal_takes_one_row_and_a_wider_one_more() {
    let line = "x".repeat(38);
    assert_eq!(ui::rows(&line, 38), 1);
    assert_eq!(ui::rows(&format!("\x1b[1m{line}\x1b[0m"), 38), 1, "colour takes no room");
    assert_eq!(ui::rows(&format!("{line}y"), 38), 2);
    assert_eq!(ui::rows("", 38), 1);
    assert_eq!(ui::rows(&"漢".repeat(19), 38), 1, "wide characters take two columns");
    assert_eq!(ui::rows(&"漢".repeat(20), 38), 2);
    // On a terminal: a line that fills it exactly, then the next, are two rows, and erasing
    // them leaves nothing.
    let mut vt = Vt::new(38);
    vt.feed(&format!("{line}\nnext"));
    assert_eq!(vt.shown(), [line.clone(), "next".to_owned()]);
    vt.feed("\r\x1b[2K\x1b[1A\x1b[2K");
    assert_eq!(vt.shown(), [] as [String; 0]);
}

#[test]
fn a_title_of_wide_characters_is_cut_by_the_columns_it_takes() {
    let (mut phone, ui) = Phone::new(38);
    let task = ui.task(&"同步".repeat(30));
    ui.redraw();
    let shown = phone.show();
    assert_eq!(shown.len(), 1, "it does not wrap: {shown:#?}");
    drop(task);
    assert_eq!(phone.show(), [] as [String; 0]);
}

#[test]
fn without_an_answer_from_the_terminal_the_style_s_width_is_used() {
    let screen = Screen::default();
    let ui = Ui::manual(LIVE, Box::new(screen.clone()));
    ui.measure(|| None);
    let _task = busy(&ui);
    ui.redraw();
    let text = strip(&screen.text());
    let last_draw = text.rsplit('\r').next().unwrap();
    let widest = last_draw.lines().map(|l| l.chars().count()).max().unwrap();
    assert!((81..100).contains(&widest), "LIVE is 100 wide: {widest}");
}

/// With stdout on a pipe (`devbox status | less`) and the region on the terminal, what reads the
/// pipe prints on that terminal whenever it likes: the region is cleared before stdout gets a byte
/// and is not drawn again, so no spinner runs into what is printed. Seen on a real server, where
/// `status | cat` showed the spinner's leftovers in the middle of the report.
#[test]
fn with_stdout_on_a_pipe_the_region_is_gone_before_stdout_gets_a_byte_and_stays_gone() {
    let style = Style { stdout_piped: true, ..LIVE };
    assert!(Style::detect("devbox", &|_| None, false, true, Some(80)).stdout_piped);
    assert!(!Style::detect("devbox", &|_| None, true, true, Some(80)).stdout_piped);
    let screen = Screen::default();
    let ui = Ui::manual(style, Box::new(screen.clone()));
    let task = ui.task("Asking the gateway");
    ui.redraw();
    assert!(strip(&screen.text()).contains("Asking the gateway"));
    let mut stdout = Vec::new();
    writeln!(ui.out(&mut stdout), "Devbox").unwrap();
    let cleared = screen.text();
    assert!(cleared.ends_with("\r\x1b[2K"), "cleared before stdout: {cleared:?}");
    ui.redraw();
    task.say("still asking");
    ui.redraw();
    assert_eq!(screen.text(), cleared, "nothing drawn after stdout got a line");
    task.done(None);
    assert!(
        strip(&screen.text()[cleared.len()..]).contains("✓ Asking the gateway"),
        "the permanent line still comes"
    );
    assert_eq!(stdout, b"Devbox\n");
}
