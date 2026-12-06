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

const LIVE: Style = Style { color: true, live: true, unicode: true, width: 100 };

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
    assert_eq!(style, Style { color: true, live: true, unicode: true, width: 120 });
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
