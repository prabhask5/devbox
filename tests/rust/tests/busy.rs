//! `devbox busy` on a machine made of a fake `/proc`: which terminals and programs keep the VM
//! awake, and what the gateway reads (`--json`, held to `tests/fixtures/contracts/`).

use std::process::ExitCode;

use devbox_core::fake::FakeSystem;
use serde_json::Value;

const HOME: &str = "/home/dev";

/// The `tty_nr` of `/proc/<pid>/stat` for `pts/<n>`.
fn pts(n: u32) -> u32 {
    (136 << 8) | (n & 0xff) | ((n & !0xff) << 12)
}

/// A VM up for an hour with nothing but its init and Rex's server.
fn vm() -> FakeSystem {
    let system = FakeSystem::new();
    system.set_env("HOME", HOME);
    system.put("/proc/uptime", "3600.25 7000.00\n");
    system.put("/proc/loadavg", "0.10 0.08 0.05 1/180 4321\n");
    system.put("/proc/cpuinfo", "processor\t: 0\nprocessor\t: 1\nprocessor\t: 2\n");
    process(&system, 1, "systemd", 1, 0, -1);
    process(&system, 900, "rex", 900, 0, -1);
    system
}

/// A process: its group, its terminal (`tty_nr`, 0 for none) and that terminal's foreground group.
fn process(system: &FakeSystem, pid: u32, comm: &str, pgrp: u32, tty_nr: u32, tpgid: i64) {
    system.put(
        &format!("/proc/{pid}/stat"),
        format!("{pid} ({comm}) S 1 {pgrp} {pgrp} {tty_nr} {tpgid} 4194560 100 0 0 0 1 2 0 0 20 0 1 0 100 1000 100\n"),
    );
}

/// A terminal with a login shell, and `foreground` running in front of it (or the shell).
fn terminal(system: &FakeSystem, n: u32, shell: u32, foreground: Option<(u32, &str)>) {
    let front = foreground.map_or(i64::from(shell), |(pid, _)| i64::from(pid));
    process(system, shell, "bash", shell, pts(n), front);
    if let Some((pid, comm)) = foreground {
        process(system, pid, comm, pid, pts(n), front);
    }
}

fn busy(system: &FakeSystem, json: bool) -> String {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args: &[&str] = if json { &["devbox", "busy", "--json"] } else { &["devbox", "busy"] };
    let code = devbox_cli::run_on(system, args, &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(String::from_utf8(err).unwrap(), "");
    String::from_utf8(out).unwrap()
}

fn json(system: &FakeSystem) -> Value {
    serde_json::from_str(&busy(system, true)).unwrap()
}

#[test]
fn shells_waiting_for_a_command_are_idle() {
    let system = vm();
    terminal(&system, 0, 1000, None);
    terminal(&system, 1, 1100, None);
    let found = json(&system);
    assert_eq!(found["busy"], false, "{found}");
    assert_eq!(found["reasons"], serde_json::json!([]));
    // Never seen busy since boot: idle for as long as the VM has been up.
    assert_eq!(found["idle_secs"], 3600);
    assert_eq!(busy(&system, false), "idle for 1h 0m\n");
}

#[test]
fn an_agent_keeps_the_vm_awake_even_while_it_waits_for_an_answer() {
    let system = vm();
    terminal(&system, 0, 1000, None);
    terminal(&system, 3, 1200, Some((4242, "claude")));
    let found = json(&system);
    assert_eq!(found["busy"], true);
    assert_eq!(
        found["reasons"],
        serde_json::json!([{"comm": "claude", "kind": "terminal", "pid": 4242, "tty": "pts/3"}])
    );
    assert_eq!(found["idle_secs"], 0);
    assert_eq!(busy(&system, false), "busy: claude on pts/3 (pid 4242)\n");
}

#[test]
fn any_program_in_front_of_a_terminal_counts_but_pagers_and_monitors_do_not() {
    for (comm, expected) in [
        ("make", true),
        ("sleep", true),
        ("codex", true),
        ("less", false),
        ("htop", false),
        ("watch", false),
    ] {
        let system = vm();
        terminal(&system, 2, 1300, Some((5000, comm)));
        assert_eq!(json(&system)["busy"], expected, "{comm}");
    }
}

#[test]
fn login_shells_and_large_terminal_numbers_are_read_right() {
    let system = vm();
    // A login shell is named -bash by some programs.
    process(&system, 1400, "-bash", 1400, pts(4), 1400);
    // A program on pts/300, whose number does not fit in the minor's low byte.
    process(&system, 1500, "zsh", 1500, pts(300), 1501);
    process(&system, 1501, "cargo", 1501, pts(300), 1501);
    let found = json(&system);
    assert_eq!(
        found["reasons"],
        serde_json::json!([{"comm": "cargo", "kind": "terminal", "pid": 1501, "tty": "pts/300"}])
    );
}

#[test]
fn rexs_connections_and_programs_without_a_terminal_do_not_count() {
    let system = vm();
    // The Rex app's two channels, and a service: no terminal.
    process(&system, 2000, "rex", 2000, 0, -1);
    process(&system, 2001, "rex", 2001, 0, -1);
    process(&system, 2100, "dockerd", 2100, 0, -1);
    // A terminal that is not a pseudo-terminal (the console).
    process(&system, 2200, "agetty", 2200, 4 << 8, 2200);
    assert_eq!(json(&system)["busy"], false);
}

#[test]
fn the_dotfiles_decide_what_counts() {
    let system = vm();
    system.put(
        &format!("{HOME}/dotfiles/devbox.toml"),
        "version = 1\n[idle]\nignore = [\"make\"]\nalways_busy = [\"rsync\"]\nload = 0\n",
    );
    terminal(&system, 1, 1000, Some((3000, "make")));
    process(&system, 3100, "rsync", 3100, 0, -1);
    system.put("/proc/loadavg", "9.00 9.00 9.00 1/180 4321\n");
    let found = json(&system);
    assert_eq!(
        found["reasons"],
        serde_json::json!([{"comm": "rsync", "kind": "process", "pid": 3100, "tty": null}]),
        "make is ignored, rsync always counts, and the load does not with load = 0"
    );
}

#[test]
fn a_high_load_keeps_the_vm_awake() {
    let system = vm();
    // 2.7 on 3 CPUs is 90%, above the default of 80%.
    system.put("/proc/loadavg", "2.70 1.00 0.50 4/180 4321\n");
    let found = json(&system);
    assert_eq!(
        found["reasons"],
        serde_json::json!([{"comm": "load 2.70 on 3 CPUs", "kind": "load", "pid": null, "tty": null}])
    );
    system.put("/proc/loadavg", "2.30 1.00 0.50 4/180 4321\n");
    assert_eq!(json(&system)["busy"], false, "77% is below the limit");
}

#[test]
fn idle_time_is_counted_from_the_last_time_it_was_busy_by_uptime() {
    let system = vm();
    terminal(&system, 1, 1000, Some((3000, "claude")));
    assert_eq!(json(&system)["idle_secs"], 0);
    // The agent ends; 10 minutes of uptime later the VM has been idle for 10 minutes, whatever
    // the wall clock says (it is behind after a restore).
    process(&system, 1000, "bash", 1000, pts(1), 1000);
    system.put("/proc/3000/stat", "");
    system.put("/proc/uptime", "4200.00 8000.00\n");
    assert_eq!(json(&system)["idle_secs"], 600);
    // A reboot: the uptime starts again, and so does the count.
    system.put("/proc/uptime", "30.00 50.00\n");
    assert_eq!(json(&system)["idle_secs"], 30);
}

#[test]
fn the_output_the_gateway_reads_is_the_shared_fixture() {
    let system = vm();
    terminal(&system, 3, 1200, Some((4242, "claude")));
    assert_eq!(busy(&system, true), devbox_tests::read("tests/fixtures/contracts/busy.busy.json"));
    let system = vm();
    terminal(&system, 0, 1000, None);
    assert_eq!(busy(&system, true), devbox_tests::read("tests/fixtures/contracts/busy.idle.json"));
}
