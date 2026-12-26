//! The built `devbox` program at its real edges: its standard input and a real terminal. What
//! `run_on` is given by a test (`FakeSystem::set_stdin`), the program must be given by `run`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Runs the built program with `args` in `home`, `input` on its standard input.
fn devbox(home: &Path, args: &[&str], input: &str) -> (Option<i32>, String, String) {
    let mut child = Command::new(devbox_tests::binary())
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("DEVBOX_NO_SUDO", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the built devbox starts");
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let done = child.wait_with_output().unwrap();
    (
        done.status.code(),
        String::from_utf8_lossy(&done.stdout).into_owned(),
        String::from_utf8_lossy(&done.stderr).into_owned(),
    )
}

fn home(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("devbox-binary-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Waits until `file` holds `text`, and returns what it holds.
fn wait_for(file: &Path, text: &str, limit: Duration) -> String {
    let began = Instant::now();
    loop {
        let held = String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()).into_owned();
        if held.contains(text) || began.elapsed() > limit {
            return held;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The gateway's notice arrives on the program's standard input: a program that did not read it
/// for `nudge --tell` would keep an empty notice, and no terminal would ever show the line. Here
/// the gateway's notice is piped into the built program, which keeps it for the shells to draw.
/// A real pseudo-terminal of this user is open meanwhile (`script` makes one and keeps what is
/// written on it), with a program in front that is no shell at its prompt: nothing is written
/// on it.
#[test]
fn a_notice_piped_into_the_program_is_kept_for_the_shells_and_written_on_no_terminal() {
    let home = home("tell");
    let shown = home.join("shown");
    let mut terminal = Command::new("script")
        .args(["-qfc", "tty; exec sleep 30"])
        .arg(&shown)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("util-linux's script makes the pseudo-terminal");
    let opened = wait_for(&shown, "/dev/pts/", Duration::from_secs(10));
    assert!(opened.contains("/dev/pts/"), "no terminal was opened: {opened}");

    let notice = format!("devbox's tests: a notice for the shells ({})", std::process::id());
    let (code, out, err) = devbox(&home, &["nudge", "--tell"], &format!("{notice}\n"));
    let kept = std::fs::read_to_string(home.join(".local/state/devbox/notice"));
    std::thread::sleep(Duration::from_millis(300));
    let on_terminal = std::fs::read_to_string(&shown).unwrap_or_default();
    let _ = terminal.kill();
    let _ = terminal.wait();
    let _ = std::fs::remove_dir_all(&home);

    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(out, "{\"told\":0,\"v\":1}\n", "no shell draws notices in this home");
    let kept = kept.expect("the notice is kept");
    assert!(kept.ends_with(&format!("\n{notice}\nend\n")), "{kept}");
    assert!(!on_terminal.contains("notice"), "the terminal shows: {on_terminal:?}");
}

/// The gateway's answer to a sleep the VM asked for comes the same way, `devbox nudge --answer`
/// with the answer on standard input, and is kept where `devbox sleep` reads it.
#[test]
fn the_gateways_answer_piped_into_the_program_is_kept() {
    let home = home("answer");
    let answer =
        r#"{"at":1790000000123,"text":"going to sleep: put to sleep by you","began":true}"#;
    let (code, out, err) = devbox(&home, &["nudge", "--answer"], answer);
    let kept = std::fs::read_to_string(home.join(".local/state/devbox/gateway-answer.json"));
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!((code, out.as_str(), err.as_str()), (Some(0), "", ""));
    let kept: serde_json::Value = serde_json::from_str(&kept.expect("the answer is kept")).unwrap();
    assert_eq!(kept["at"], 1_790_000_000_123_i64);
    assert_eq!(kept["text"], "going to sleep: put to sleep by you");
    assert_eq!(kept["began"], true);
}

/// The gateway sees no key of a terminal it does not relay as a pty, such as a Rex terminal's,
/// so a key there during the warning would be counted minutes late. The VM tells it: a
/// pseudo-terminal's input time moves when what was typed is read, and never when something is
/// printed on it. Here against the kernel: a real pseudo-terminal with a real bash at its
/// prompt, the warning, then one key, with no Enter. (It waits nine seconds first: the kernel
/// moves the time once in eight. Someone typing in a terminal of their own while this runs on
/// their machine is a key too.)
#[test]
fn a_key_in_a_real_terminal_during_the_warning_answers_the_gateways_wait() {
    let home = home("typed");
    let shown = home.join("shown");
    let mut terminal = Command::new("script")
        .args(["-qfc", "tty; exec bash --norc --noprofile -i"])
        .arg(&shown)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("util-linux's script makes the pseudo-terminal");
    let opened = wait_for(&shown, "/dev/pts/", Duration::from_secs(10));
    assert!(opened.contains("/dev/pts/"), "no terminal was opened: {opened}");
    std::thread::sleep(Duration::from_secs(9));

    let warning = "devbox's tests: a warning for the shells (nothing goes to sleep)";
    let (code, _, err) = devbox(&home, &["nudge", "--tell", "--warning", "60"], warning);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    // Printing the warning on the terminal is not a key.
    let (_, quiet, _) = devbox(&home, &["nudge", "--wait", "1"], "");
    // A key: what a person types reaches the shell, which reads each key as it is typed.
    terminal.stdin.as_mut().unwrap().write_all(b"x").unwrap();
    terminal.stdin.as_mut().unwrap().flush().unwrap();
    let began = Instant::now();
    let (_, nudged, _) = devbox(&home, &["nudge", "--wait", "20"], "");
    let took = began.elapsed();
    let kept = std::fs::read_to_string(home.join(".local/state/devbox/warned"));
    let _ = terminal.kill();
    let _ = terminal.wait();
    let _ = std::fs::remove_dir_all(&home);

    assert_eq!(quiet, "quiet\n", "a warning printed on a terminal counted as a key");
    assert!(nudged.starts_with("nudged "), "the key did not answer the wait: {nudged:?}");
    assert!(took < Duration::from_secs(2), "not at once: {took:?}");
    // And it is this terminal's key, not one typed somewhere else on the machine meanwhile.
    let kept = kept.expect("the warning is kept");
    // Its name, without the prompt the shell printed after it.
    let ours: String = opened
        .split("/dev/")
        .nth(1)
        .unwrap_or_default()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '/')
        .collect();
    assert_eq!(kept.trim().rsplit('\t').next().unwrap(), ours, "{kept:?}");
}

/// A Claude Code just started would keep the VM awake until its first turn ended if nothing
/// said that it waits. Its session-start hook says so, run as an agent runs
/// it: the built program, started through a shell by a real process named `claude`, finds that
/// process among its parents in the real `/proc` and writes down that it has had no turn yet.
/// A prompt then says it works, and the start hook running again in that turn (a session being
/// compacted) leaves that as it is.
#[test]
fn the_start_hook_of_a_real_agent_process_says_it_has_had_no_turn_yet() {
    use std::os::unix::fs::PermissionsExt;
    let home = home("start-hook");
    let devbox = devbox_tests::binary();
    let hook =
        |what: &str| format!("echo '{{}}' | '{}' session hook claude {what}", devbox.display());
    let agent = home.join("claude");
    let step = home.join("step");
    std::fs::write(
        &agent,
        format!(
            "#!/bin/sh\n{}\necho started >> '{step}'\nread -r _\n{}\n{}\necho worked >> '{step}'\nread -r _\n",
            hook("start"),
            hook("working"),
            hook("start"),
            step = step.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut child = devbox_tests::started(
        Command::new(&agent)
            .env_clear()
            .env("HOME", &home)
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("DEVBOX_NO_SUDO", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    );
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", child.id())).unwrap();
    let began = stat.rsplit(") ").next().unwrap().split(' ').nth(19).unwrap().to_owned();
    let said = home.join(format!(".local/state/devbox/agents-said/{}-{began}", child.id()));
    let word = || {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&said).unwrap_or_default())
            .unwrap_or_default()
    };

    let reached = wait_for(&step, "started", Duration::from_secs(20));
    let fresh = word();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"\n").unwrap();
    let worked = wait_for(&step, "worked", Duration::from_secs(20));
    let working = word();
    drop(stdin);
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&home);

    assert!(reached.contains("started") && worked.contains("worked"), "{reached} {worked}");
    assert_eq!((&fresh["state"], &fresh["fresh"]), (&"waiting".into(), &true.into()), "{fresh}");
    assert_eq!(working["state"], "working", "{working}");
    assert!(working["fresh"].is_null(), "a start hook in a turn is no new beginning: {working}");
}

/// What DevRex answers goes to its own program as it was typed, its help too, with the input and
/// the exit code its own.
#[test]
fn devrexs_commands_are_answered_by_its_own_program() {
    use std::os::unix::fs::PermissionsExt;
    let home = home("devrexd");
    let dir = home.join(".local/lib/devbox/devrexd");
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("devrexd");
    std::fs::write(&program, "#!/bin/sh\nprintf '%s|' \"$@\"\ncat\nexit 7\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, out, err) = devbox(&home, &["doc", "new", "--plan", "A plan", "--help"], "# It\n");
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (Some(7), "doc|new|--plan|A plan|--help|# It\n", "")
    );
    let _ = std::fs::remove_dir_all(&home);
}
