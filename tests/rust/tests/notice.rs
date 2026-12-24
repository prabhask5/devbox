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

/// The line `vm/install.sh` adds to `~/.bashrc` for sessions: the notices come through it
/// too, so no VM needs a line of their own for them.
const BASHRC_LINE: &str = r#"case $- in *i*) [ -x "$HOME/.local/bin/devbox" ] && eval "$("$HOME/.local/bin/devbox" session env 2>/dev/null)" ;; esac # devbox: session"#;

const WARNING: &str = "devbox goes to sleep in 60s (idle 5m): press any key to keep it awake";
const SAVING: &str = "devbox is saving its memory, then sleeps (about 1m 19s): its terminals stop then; ssh devbox or the editor wakes it";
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
    /// Held for as long as the terminal is open, unless its test has the machine to itself.
    _beside: Option<std::sync::RwLockReadGuard<'static, ()>>,
}

/// The gateway's wait hears typing in every terminal of the machine, the other tests' too:
/// the test of what is typing has the machine's terminals to itself ([`Terminal::alone`]),
/// and every other test's terminal is open beside the others'.
static TERMINALS: std::sync::RwLock<()> = std::sync::RwLock::new(());

impl Terminal {
    fn open(home: &Path, environment: &[(&str, &str)]) -> Self {
        let beside = TERMINALS.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::opened(home, environment, Some(beside))
    }

    /// A terminal with no other test's open beside it, for as long as what it returns with it
    /// is kept.
    fn alone(home: &Path) -> (Self, std::sync::RwLockWriteGuard<'static, ()>) {
        let alone = TERMINALS.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        (Self::opened(home, &[], None), alone)
    }

    fn opened(
        home: &Path,
        environment: &[(&str, &str)],
        beside: Option<std::sync::RwLockReadGuard<'static, ()>>,
    ) -> Self {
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
        let terminal = Self { home: home.to_owned(), script, shown, _beside: beside };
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

    /// What devbox and the shell wrote down about the notice, for a failure to say: the notice, its
    /// countdown, and what each shell says it drew.
    fn kept(&self) -> String {
        use std::fmt::Write as _;
        let state = self.home.join(".local/state/devbox");
        let read = |path: &Path| {
            std::fs::read_to_string(path).unwrap_or_else(|error| format!("<{error}>"))
        };
        let mut kept = format!(
            "the notice {:?}, its countdown {:?}, the shells",
            read(&state.join("notice")),
            read(&state.join("notice-countdown"))
        );
        for entry in std::fs::read_dir(state.join("shells")).into_iter().flatten().flatten() {
            let path = entry.path();
            let _ = write!(kept, " {} {:?}", entry.file_name().display(), read(&path));
        }
        kept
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
                "waited for {what}; the terminal has: {:?}; {}",
                String::from_utf8_lossy(&bytes),
                self.kept()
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
                "waited for {what}; the terminal shows {shown:#?}, from these bytes: {:?}; {}",
                String::from_utf8_lossy(&bytes),
                self.kept()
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

/// A line written into the terminal from outside lands after the prompt, which is then gone
/// until Enter, and such lines stay one under another. So the shell draws the sleep's lines
/// itself: the warning is one line over the prompt, counted down in place;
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
    let kept = "devbox was kept awake: typing in a terminal of the devbox (pts/3)";
    assert_eq!(terminal.tell(kept, false), "{\"told\":1,\"v\":1}\n");
    let shown = terminal.shows("kept awake, in the warning's place", &[kept, "dev$ echo hell"]);
    assert!(!shown.iter().any(|row| row.contains("goes to sleep")), "{shown:#?}");

    // No Enter was needed for the prompt, and what was typed was never lost.
    terminal.keys("o\n");
    terminal
        .shows("the command typed around the notices", &[kept, "dev$ echo hello", "hello", "dev$"]);
}

/// The save's line, counted down in its place, and after the wake the same shell is told that it is awake again, once,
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
    // More than 80 columns on a terminal of 80: two rows, and the prompt under them.
    let (first, second) = SAVING.split_at(80);
    terminal.shows("the save's line over the prompt", &[first, second, "dev$ git sta"]);

    // The gateway looks at the devbox while it is saved, and the line counts in its place; past
    // the last save's length it is shorter, over the same prompt.
    for (step, left) in
        [("saving:20000:79000", "about 5"), ("saving:90000:79000", "a few more seconds")]
    {
        terminal.until(left, |bytes| {
            let _ = terminal.devbox(&["busy", "--json", "--sleeping", step], "");
            let shown = Screen::of(bytes, 80).shown();
            shown.last().is_some_and(|row| row == "dev$ git sta")
                && shown.iter().filter(|row| row.contains("saving its memory")).count() == 1
                && shown.iter().any(|row| row.contains(&format!("then sleeps ({left}")))
        });
    }

    assert_eq!(terminal.tell(AWAKE, false), "{\"told\":1,\"v\":1}\n");
    let shown = terminal.shows("awake again over the prompt", &[AWAKE, "dev$ git sta"]);
    assert!(!shown.iter().any(|row| row.contains("saving its memory")), "{shown:#?}");
    assert_eq!(count(&terminal.bytes(), "devbox is awake again"), 1, "drawn once");
}

/// Runs `command` and waits for it; its standard output, trimmed.
fn ran(command: &str, args: &[&str]) -> String {
    let done = Command::new(command).args(args).output().expect(command);
    assert!(done.status.success(), "{command} {args:?}: {done:?}");
    String::from_utf8_lossy(&done.stdout).trim().to_owned()
}

/// A shell with `echo hel` half typed is told that the devbox is awake again, and is held
/// (stopped) from the moment it has seen the notice until `meanwhile` has run, which gets the
/// terminal's device: what a shell does not get to do in the first moment after a wake. The
/// redraw it asked for begins a little late, so that it runs while the shell is held. Then
/// the terminal shows the line, and under it the prompt with what was typed, no key pressed.
fn held_while_told(name: &str, meanwhile: impl FnOnce(&str, &Path)) {
    let home = home(name);
    // A devbox whose redraw says when it begins, and begins a little later.
    let began = home.join("redraw-began");
    std::fs::remove_file(home.join(".local/bin/devbox")).unwrap();
    std::fs::write(
        home.join(".local/bin/devbox"),
        format!(
            "#!/bin/sh\nif [ \"$1 $2\" = 'session redraw' ]; then : >'{}'; sleep 0.4; fi\nexec '{}' \"$@\"\n",
            began.display(),
            devbox_tests::binary().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        home.join(".local/bin/devbox"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let mut terminal = Terminal::open(&home, &[]);
    let shells = home.join(".local/state/devbox/shells");
    let shell = std::fs::read_dir(&shells)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|name| name.parse::<u32>().is_ok())
        .expect("the shell wrote itself down");
    let pts = std::fs::read_link(format!("/proc/{shell}/fd/0")).unwrap();
    let pts = pts.to_str().unwrap();
    // The client's size for its terminal.
    ran("stty", &["-F", pts, "rows", "24", "cols", "80"]);
    terminal.keys("echo hel");
    terminal.shows("what is half typed", &["dev$ echo hel"]);

    let script = terminal.script.id().to_string();
    std::thread::scope(|scope| {
        let told = scope.spawn(|| terminal.tell(AWAKE, false));
        let waited = Instant::now();
        while !began.exists() {
            assert!(waited.elapsed() < Duration::from_secs(10), "the shell asked for no redraw");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The shell has seen the notice, and is held from here.
        std::thread::sleep(Duration::from_millis(100));
        ran("kill", &["-STOP", &shell]);
        meanwhile(pts, &shells.join(format!("{shell}.redraw")));
        // (`script` stops with the shell it runs, and goes on with it.)
        ran("kill", &["-CONT", &shell, &script]);
        told.join().unwrap();
    });
    terminal.shows("awake again, and the prompt under it", &[AWAKE, "dev$ echo hel"]);
    let waited = Instant::now();
    while ran("stty", &["-F", pts, "size"]) != "24 80" {
        assert!(waited.elapsed() < Duration::from_secs(10), "the client's size is not put back");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(count(&terminal.bytes(), "devbox is awake again"), 1, "drawn once");
}

/// After a wake the terminal's client attaches again and sets its terminal's size, as Rex does
/// for the size the app always had, while the shell draws that it is awake again: the size
/// lands between the redraw's own change of it and the shell's look at the window, which is
/// then as it always was, so that readline draws nothing. The prompt comes back all the same.
#[test]
fn the_prompt_comes_back_under_the_awake_line_when_the_client_sizes_its_terminal_meanwhile() {
    held_while_told("sized", |pts, _| {
        let waited = Instant::now();
        while ran("stty", &["-F", pts, "size"]) != "25 80" {
            assert!(waited.elapsed() < Duration::from_secs(10), "the redraw changed no size");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The client attaches: its terminal has the size it always had.
        ran("stty", &["-F", pts, "rows", "24", "cols", "80"]);
    });
}

/// A shell that does not get to run for as long as the redraw tries: the redraw gives up, and
/// the shell, which then draws the line over its prompt, asks for it again by itself.
#[test]
fn the_prompt_comes_back_under_the_awake_line_when_the_shell_was_held_past_the_redraw() {
    held_while_told("late", |_, redraw| {
        let waited = Instant::now();
        while !redraw.exists() {
            assert!(waited.elapsed() < Duration::from_secs(10), "the redraw did not begin");
            std::thread::sleep(Duration::from_millis(5));
        }
        while redraw.exists() {
            assert!(waited.elapsed() < Duration::from_secs(10), "the redraw did not give up");
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}

/// The shell's answer to the redraw is added to the file and never written over it. A file that
/// is emptied first is empty until the disk is done, and the redraw takes an empty one for the
/// answer of a shell with an older hook: it stopped there, and the prompt never came back.
#[test]
fn the_shells_answer_to_the_redraw_leaves_the_file_as_it_was() {
    let home = home("answer");
    let _terminal = Terminal::open(&home, &[]);
    let shells = home.join(".local/state/devbox/shells");
    let shell = std::fs::read_dir(&shells)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|name| name.parse::<u32>().is_ok())
        .expect("the shell wrote itself down");
    let pts = std::fs::read_link(format!("/proc/{shell}/fd/0")).unwrap();
    let asked = shells.join(format!("{shell}.redraw"));
    std::fs::write(&asked, "asked\n").unwrap();
    ran("stty", &["-F", pts.to_str().unwrap(), "rows", "31", "cols", "80"]);
    let began = Instant::now();
    loop {
        let kept = std::fs::read_to_string(&asked).unwrap();
        assert!(kept.starts_with("asked\n"), "{kept:?}");
        if kept.ends_with("31\n") {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(10), "the shell gave no answer: {kept:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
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

/// Never "kept awake: typing in a Rex terminal" with nobody typing, under an agent that
/// waits: a terminal's input time moves for everything its program reads,
/// what the terminal answers by itself included, and the kernel moves it once in eight seconds,
/// so it cannot tell a key from an answer. Here a program in front of a real terminal asks for
/// the cursor's position every second, and the test, as the terminal, answers each time: that is
/// never typing, however long. One report that the window lost the focus is not either. Someone
/// typing is: the second key answers the gateway's wait at once, and names the terminal.
/// (Someone typing in a terminal of their own while this runs on their machine is a key too;
/// the other tests' terminals are closed while it runs.)
#[test]
#[allow(clippy::too_many_lines)] // one terminal's story, read top to bottom
fn what_a_terminal_answers_its_program_is_no_typing_and_keys_are() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    let (mut terminal, _alone) = Terminal::alone(&home("answers"));
    terminal.keys("tty\n");
    let shown = terminal.until("the terminal's name", |bytes| contains(bytes, "/dev/pts/"));
    let shown = String::from_utf8_lossy(&shown).into_owned();
    let pts: String = shown
        .split("/dev/")
        .nth(1)
        .unwrap()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '/')
        .collect();
    // The program: in raw mode, it asks, and reads whatever comes, a byte at a time.
    std::fs::write(
        terminal.home.join("ask.sh"),
        "stty raw -echo\nprintf 'asking\\r\\n'\nwhile :; do\n  printf '\\033[6n'\n  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do IFS= read -r -s -n 1 -t 0.1 _; done\ndone\n",
    )
    .unwrap();
    terminal.keys("bash ~/ask.sh\n");
    terminal.until("the program in front", |bytes| contains(bytes, "asking"));

    // The terminal: every question is answered at once, as a terminal does by itself.
    let stdin = Arc::new(Mutex::new(terminal.script.stdin.take().unwrap()));
    let asked = Arc::new(Mutex::new((0_usize, Instant::now())));
    let over = Arc::new(AtomicBool::new(false));
    let answering = {
        let (stdin, asked, over) = (Arc::clone(&stdin), Arc::clone(&asked), Arc::clone(&over));
        let shown = terminal.shown.clone();
        std::thread::spawn(move || {
            while !over.load(Ordering::SeqCst) {
                let questions = count(&std::fs::read(&shown).unwrap_or_default(), "\x1b[6n");
                let answered = asked.lock().unwrap().0;
                if questions > answered {
                    let mut stdin = stdin.lock().unwrap();
                    for _ in answered..questions {
                        let _ = stdin.write_all(b"\x1b[12;40R");
                    }
                    let _ = stdin.flush();
                    *asked.lock().unwrap() = (questions, Instant::now());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })
    };
    // Writes `keys` between two questions: well after one was answered, well before the next.
    let between = |keys: &[u8]| {
        let before = asked.lock().unwrap().0;
        let began = Instant::now();
        while asked.lock().unwrap().0 == before {
            assert!(began.elapsed() < Duration::from_secs(10), "the program stopped asking");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(350));
        let mut stdin = stdin.lock().unwrap();
        stdin.write_all(keys).unwrap();
        stdin.flush().unwrap();
    };
    let wait = |seconds: &str| {
        Command::new(devbox_tests::binary())
            .args(["nudge", "--wait", seconds])
            .env_clear()
            .env("HOME", &terminal.home)
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("DEVBOX_NO_SUDO", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the built devbox starts")
    };
    let ended = |child: &mut Child, within: Duration| {
        let began = Instant::now();
        while began.elapsed() < within {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    };

    // No shell is at its prompt here: nothing draws the warning.
    assert_eq!(terminal.tell(WARNING, true), "{\"told\":0,\"v\":1}\n");
    // Nine seconds of questions and answers, which is past the kernel's eight: no key.
    let quiet = terminal.devbox(&["nudge", "--wait", "9"], "");
    let answered = asked.lock().unwrap().0;

    // The window loses the focus, and the terminal says so: one report, and no typing.
    let mut waiting = wait("20");
    std::thread::sleep(Duration::from_millis(500));
    between(b"\x1b[O");
    let after_focus = ended(&mut waiting, Duration::from_millis(2500));
    let _ = waiting.kill();
    let _ = waiting.wait();

    // Someone types: two keys.
    let mut waiting = wait("20");
    std::thread::sleep(Duration::from_millis(500));
    between(b"k");
    between(b"j");
    let typed = Instant::now();
    let after_keys = ended(&mut waiting, Duration::from_secs(3));
    let took = typed.elapsed();
    let _ = waiting.kill();
    let nudged = String::from_utf8_lossy(&waiting.wait_with_output().unwrap().stdout).into_owned();
    let kept = std::fs::read_to_string(terminal.home.join(".local/state/devbox/warned"));
    over.store(true, Ordering::SeqCst);
    answering.join().unwrap();

    assert_eq!(quiet, "quiet\n", "what the terminal answered was taken for a key");
    assert!(answered >= 8, "the program asked and was answered: {answered} times");
    assert!(!after_focus, "one report of the focus was taken for typing");
    assert!(after_keys && nudged.starts_with("nudged "), "typing did not answer: {nudged:?}");
    assert!(took < Duration::from_secs(1), "not at once: {took:?}");
    let kept = kept.expect("the warning is kept");
    assert_eq!(kept.trim().rsplit('\t').next().unwrap(), pts, "{kept:?}");
}
