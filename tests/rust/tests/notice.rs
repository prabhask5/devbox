//! The gateway's notice on the terminals, through the real edges: a real pseudo-terminal with a
//! real bash at its prompt, whose `~/.bashrc` has the line `vm/install.sh` puts there, and the
//! built `devbox`. A shell draws the line itself, over its prompt, and nothing else is written
//! into a terminal: not under a full-screen program, and not in the editor's terminals.
//!
//! What the terminal shows is read as a terminal would show it ([`Screen`]): the bytes the
//! shell wrote, drawn on a grid.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The line `vm/install.sh` adds to `~/.bashrc`, as it has since sessions were kept: the
/// notices come through it, so a VM installed by an older release needs no new line.
const BASHRC_LINE: &str = r#"case $- in *i*) [ -x "$HOME/.local/bin/devbox" ] && eval "$("$HOME/.local/bin/devbox" session env 2>/dev/null)" ;; esac # devbox: session"#;

const WARNING: &str = "devbox goes to sleep in 60s (idle 5m): press any key to keep it awake";
const SAVING: &str = "devbox is saving its memory, then sleeps (about 1m 19s): this terminal closes then; reconnect to wake it";
const AWAKE: &str = "✓ devbox is awake again (asleep 18:04–18:12 EST)";

/// What a terminal of `columns` by 24 shows after `bytes`: the cursor's moves, erasing, and
/// wrapping at the right edge, as xterm does them. Colours and modes change no cell.
struct Screen {
    rows: Vec<Vec<char>>,
    columns: usize,
    at: (usize, usize),
    saved: (usize, usize),
}

impl Screen {
    const LINES: usize = 24;

    fn of(bytes: &[u8], columns: usize) -> Self {
        let mut screen = Self {
            rows: vec![vec![' '; columns]; Self::LINES],
            columns,
            at: (0, 0),
            saved: (0, 0),
        };
        let text: Vec<char> = String::from_utf8_lossy(bytes).chars().collect();
        let mut i = 0;
        while i < text.len() {
            i = screen.take(&text, i);
        }
        screen
    }

    fn down(&mut self) {
        if self.at.0 + 1 == Self::LINES {
            self.rows.remove(0);
            self.rows.push(vec![' '; self.columns]);
        } else {
            self.at.0 += 1;
        }
    }

    fn erase(&mut self, below: bool) {
        let (row, column) = (self.at.0, self.at.1.min(self.columns - 1));
        self.rows[row][column..].fill(' ');
        if below {
            for row in &mut self.rows[row + 1..] {
                row.fill(' ');
            }
        }
    }

    /// Takes what begins at `i`, and returns where the next thing begins.
    fn take(&mut self, text: &[char], i: usize) -> usize {
        match text[i] {
            '\x1b' => match text.get(i + 1) {
                Some('7') => {
                    self.saved = self.at;
                    i + 2
                }
                Some('8') => {
                    self.at = self.saved;
                    i + 2
                }
                Some('[') => {
                    let mut end = i + 2;
                    while text.get(end).is_some_and(|c| !c.is_ascii_alphabetic()) {
                        end += 1;
                    }
                    let argument: String = text[i + 2..end.min(text.len())].iter().collect();
                    let n = argument.parse::<usize>().unwrap_or(1);
                    let edge = self.columns - 1;
                    match text.get(end) {
                        Some('A') => self.at = (self.at.0.saturating_sub(n), self.at.1.min(edge)),
                        Some('B') => {
                            self.at = ((self.at.0 + n).min(Self::LINES - 1), self.at.1.min(edge));
                        }
                        Some('C') => self.at.1 = (self.at.1 + n).min(edge),
                        Some('D') => self.at.1 = self.at.1.min(edge).saturating_sub(n),
                        Some('K') => self.erase(false),
                        Some('J') => self.erase(true),
                        _ => {}
                    }
                    end + 1
                }
                Some(']') => {
                    let mut end = i + 2;
                    while text.get(end).is_some_and(|c| *c != '\x07') {
                        end += 1;
                    }
                    end + 1
                }
                _ => i + 2,
            },
            '\r' => {
                self.at.1 = 0;
                i + 1
            }
            '\n' => {
                self.down();
                i + 1
            }
            '\x08' => {
                self.at.1 = self.at.1.saturating_sub(1);
                i + 1
            }
            c if c >= ' ' => {
                if self.at.1 == self.columns {
                    self.at.1 = 0;
                    self.down();
                }
                self.rows[self.at.0][self.at.1] = c;
                self.at.1 += 1;
                i + 1
            }
            _ => i + 1,
        }
    }

    /// The rows that show something, down to the last.
    fn shown(&self) -> Vec<String> {
        let mut rows: Vec<String> = self
            .rows
            .iter()
            .map(|row| row.iter().collect::<String>().trim_end().to_owned())
            .collect();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows
    }
}

/// A home with the built devbox where the VM has it, and the `~/.bashrc` of a VM.
fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("devbox-notice-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".local/bin")).unwrap();
    std::os::unix::fs::symlink(devbox_tests::binary(), dir.join(".local/bin/devbox")).unwrap();
    std::fs::write(dir.join(".bashrc"), format!("PS1='dev$ '\n{BASHRC_LINE}\n")).unwrap();
    dir
}

/// A real pseudo-terminal (`script` makes it, and keeps every byte written on it) with a real
/// interactive bash, which reads the home's `~/.bashrc`.
struct Terminal {
    home: PathBuf,
    script: Child,
    shown: PathBuf,
}

impl Terminal {
    fn open(home: &Path, environment: &[(&str, &str)]) -> Self {
        let shown = home.join("shown");
        let script = Command::new("script")
            .args(["-qfc", "exec bash --noprofile -i"])
            .arg(&shown)
            .env_clear()
            .env("HOME", home)
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("TERM", "xterm")
            .envs(environment.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("util-linux's script makes the pseudo-terminal");
        let terminal = Self { home: home.to_owned(), script, shown };
        terminal.until("the shell's first prompt", |bytes| contains(bytes, "dev$ "));
        terminal
    }

    /// Every byte written on the terminal so far (after the line `script` begins its file with,
    /// which no terminal saw).
    fn bytes(&self) -> Vec<u8> {
        let kept = std::fs::read(&self.shown).unwrap_or_default();
        let header = if kept.starts_with(b"Script started") {
            kept.windows(2).position(|pair| pair == b"]\n").map_or(kept.len(), |at| at + 2)
        } else {
            0
        };
        kept[header..].to_vec()
    }

    /// Waits until what was written on the terminal is as `ready` wants it.
    fn until(&self, what: &str, ready: impl Fn(&[u8]) -> bool) -> Vec<u8> {
        let began = Instant::now();
        loop {
            let bytes = self.bytes();
            if ready(&bytes) {
                return bytes;
            }
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "waited for {what}; the terminal has: {:?}",
                String::from_utf8_lossy(&bytes)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until the terminal shows `rows` as its last rows.
    fn shows(&self, what: &str, rows: &[&str]) -> Vec<String> {
        let ends = |bytes: &[u8]| {
            Screen::of(bytes, 80)
                .shown()
                .ends_with(&rows.iter().map(|row| (*row).to_owned()).collect::<Vec<String>>())
        };
        let began = Instant::now();
        loop {
            let bytes = self.bytes();
            let shown = Screen::of(&bytes, 80).shown();
            if ends(&bytes) {
                return shown;
            }
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "waited for {what}; the terminal shows {shown:#?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn keys(&mut self, keys: &str) {
        let stdin = self.script.stdin.as_mut().unwrap();
        stdin.write_all(keys.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }

    /// The built devbox, as the gateway runs it in the VM: `input` on its standard input.
    fn devbox(&self, args: &[&str], input: &str) -> String {
        let mut child = Command::new(devbox_tests::binary())
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("DEVBOX_NO_SUDO", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the built devbox starts");
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let done = child.wait_with_output().unwrap();
        assert!(done.status.success(), "{done:?}");
        assert_eq!(String::from_utf8_lossy(&done.stderr), "");
        String::from_utf8_lossy(&done.stdout).into_owned()
    }

    fn tell(&self, text: &str, warning: bool) -> String {
        if warning {
            self.devbox(&["nudge", "--tell", "--warning", "60"], text)
        } else {
            self.devbox(&["nudge", "--tell"], text)
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.script.kill();
        let _ = self.script.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn contains(bytes: &[u8], text: &str) -> bool {
    String::from_utf8_lossy(bytes).contains(text)
}

fn count(bytes: &[u8], text: &str) -> usize {
    String::from_utf8_lossy(bytes).matches(text).count()
}

/// The line `~/.bashrc` has is the one the installer writes: these tests run what a VM runs.
#[test]
fn the_bashrc_line_of_these_tests_is_the_installers() {
    let installer = devbox_tests::read("crates/devbox-core/vm/install.sh");
    let line = installer
        .lines()
        .find_map(|line| line.strip_prefix("session='"))
        .and_then(|line| line.strip_suffix('\''))
        .expect("the installer's line");
    assert_eq!(line, BASHRC_LINE);
}

/// 7C of QA pass 7: each of the sleep's lines was written into the terminal from outside,
/// after the prompt, which was then gone until Enter, and the lines stayed one under another.
/// The shell draws them itself: the warning is one line over the prompt, counted down in place;
/// what was half typed stays under it; a key turns it into the kept-awake line in the same
/// place, with no Enter; and what was typed is still the shell's to run.
#[test]
fn a_shell_at_its_prompt_draws_the_warning_over_it_and_counts_it_down_in_place() {
    let mut terminal = Terminal::open(&home("prompt"), &[]);
    terminal.keys("echo hel");
    terminal.shows("what is half typed", &["dev$ echo hel"]);

    assert_eq!(terminal.tell(WARNING, true), "{\"told\":1,\"v\":1}\n");
    terminal.shows("the warning over the prompt", &[WARNING, "dev$ echo hel"]);

    // The gateway's wait in the VM counts the seconds down: the same line, in the same place.
    let _ = terminal.devbox(&["nudge", "--wait", "2"], "");
    let _ = terminal.devbox(&["nudge", "--wait", "2"], "");
    let shown = terminal.shows("the prompt under the countdown", &["dev$ echo hel"]);
    let lines: Vec<&String> = shown.iter().filter(|row| row.contains("goes to sleep")).collect();
    assert_eq!(lines.len(), 1, "one line, which never scrolls: {shown:#?}");
    assert_eq!(shown[shown.len() - 2], *lines[0], "over the prompt: {shown:#?}");
    let seconds: u64 = lines[0]
        .strip_prefix("devbox goes to sleep in ")
        .and_then(|rest| rest.strip_suffix("s (idle 5m): press any key to keep it awake"))
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or_else(|| panic!("the warning, with its seconds: {shown:#?}"));
    assert!((50..60).contains(&seconds), "counted down from 60: {seconds}");

    // A key: the gateway says it was kept awake, and the line turns into that where it is.
    terminal.keys("l");
    let kept = "devbox was kept awake: typing in a terminal of the VM (pts/3)";
    assert_eq!(terminal.tell(kept, false), "{\"told\":1,\"v\":1}\n");
    let shown = terminal.shows("kept awake, in the warning's place", &[kept, "dev$ echo hell"]);
    assert!(!shown.iter().any(|row| row.contains("goes to sleep")), "{shown:#?}");

    // No Enter was needed for the prompt, and what was typed was never lost.
    terminal.keys("o\n");
    terminal
        .shows("the command typed around the notices", &[kept, "dev$ echo hello", "hello", "dev$"]);
}

/// The save's line, and after the wake the same shell is told that it is awake again, once,
/// in that line's place, with the prompt under it: the line of before the sleep is not left as
/// the last word.
#[test]
fn after_the_wake_the_shell_draws_that_it_is_awake_again_once_with_its_prompt() {
    let mut terminal = Terminal::open(&home("wake"), &[]);
    terminal.keys("git sta");
    terminal.shows("what is half typed", &["dev$ git sta"]);

    assert_eq!(
        terminal.devbox(&["nudge", "--tell", "--sleeping", "saving:0:79000"], SAVING),
        "{\"told\":1,\"v\":1}\n"
    );
    // 104 columns on a terminal of 80: two rows, and the prompt under them.
    let (first, second) = SAVING.split_at(80);
    terminal.shows("the save's line over the prompt", &[first, second, "dev$ git sta"]);

    assert_eq!(terminal.tell(AWAKE, false), "{\"told\":1,\"v\":1}\n");
    let shown = terminal.shows("awake again over the prompt", &[AWAKE, "dev$ git sta"]);
    assert!(!shown.iter().any(|row| row.contains("saving its memory")), "{shown:#?}");
    assert_eq!(count(&terminal.bytes(), "devbox is awake again"), 1, "drawn once");
}

/// Nothing at all is written under a full-screen program: here `less`, in front of a shell
/// that would draw. Not the warning, not its countdown, not what follows it.
#[test]
fn a_terminal_with_a_full_screen_program_in_front_receives_no_byte() {
    let mut terminal = Terminal::open(&home("less"), &[]);
    let lines: Vec<String> = (1..=200).map(|n| format!("line {n} of a file\n")).collect();
    let text = lines.concat();
    std::fs::write(terminal.home.join("file"), text).unwrap();
    terminal.keys("less ~/file\n");
    terminal.until("less, drawn", |bytes| contains(bytes, "line 20 of a file"));
    std::thread::sleep(Duration::from_millis(300));
    let before = terminal.bytes();

    assert_eq!(terminal.tell(WARNING, true), "{\"told\":0,\"v\":1}\n");
    let _ = terminal.devbox(&["nudge", "--wait", "2"], "");
    let _ = terminal.devbox(&["nudge", "--wait", "2"], "");
    assert_eq!(terminal.tell("devbox was kept awake: x", false), "{\"told\":0,\"v\":1}\n");
    assert_eq!(terminal.tell(SAVING, false), "{\"told\":0,\"v\":1}\n");
    std::thread::sleep(Duration::from_millis(300));
    let after = terminal.bytes();
    assert_eq!(String::from_utf8_lossy(&after[before.len()..]), "", "bytes written under less");
}

/// Nor in the editor's terminals, where the editor's own bar says it: a shell started with
/// `TERM_PROGRAM=vscode` draws nothing, and is not counted.
#[test]
fn a_shell_of_the_editors_terminal_receives_no_byte() {
    let terminal = Terminal::open(&home("editor"), &[("TERM_PROGRAM", "vscode")]);
    std::thread::sleep(Duration::from_millis(300));
    let before = terminal.bytes();

    assert_eq!(terminal.tell(WARNING, true), "{\"told\":0,\"v\":1}\n");
    let _ = terminal.devbox(&["nudge", "--wait", "2"], "");
    assert_eq!(terminal.tell("devbox was kept awake: x", false), "{\"told\":0,\"v\":1}\n");
    std::thread::sleep(Duration::from_millis(300));
    let after = terminal.bytes();
    assert_eq!(String::from_utf8_lossy(&after[before.len()..]), "", "bytes in the editor's shell");
}
