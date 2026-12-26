//! `devbox busy` on a machine made of a fake `/proc`: which terminals and programs keep the VM
//! awake, and what the gateway reads (`--json`, held to `tests/fixtures/contracts/`).

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::fake::FakeSystem;
use devbox_core::system::{Output, System};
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

/// A process in a Rex terminal: its parent, its group and session, and the terminal it has.
#[allow(clippy::too_many_arguments)]
fn in_rex(
    system: &FakeSystem,
    terminal: &str,
    pid: u32,
    argv: &[&str],
    comm: &str,
    parent: u32,
    (pgrp, session): (u32, u32),
    (tty_nr, tpgid): (u32, i64),
) {
    system.put(
        &format!("/proc/{pid}/stat"),
        format!("{pid} ({comm}) S {parent} {pgrp} {session} {tty_nr} {tpgid} 4194560 100 0 0 0 1 2 0 0 20 0 1 0 {} 1000 25600\n", pid * 10),
    );
    system.put(
        &format!("/proc/{pid}/cgroup"),
        format!(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/{terminal}\n"
        ),
    );
    system.put(&format!("/proc/{pid}/cmdline"), argv.join("\0") + "\0");
    system.put(&format!("/proc/{pid}/oom_score_adj"), "100\n");
    system
        .symlink(Path::new("/home/dev/code/feed"), Path::new(&format!("/proc/{pid}/cwd")))
        .unwrap();
}

/// A Rex terminal whose shell waits, on `pts/<n>`.
fn rex_shell(system: &FakeSystem, n: u32, pid: u32, front: u32) {
    in_rex(
        system,
        &format!("terminal-{n}"),
        pid,
        &["-bash"],
        "bash",
        900,
        (pid, pid),
        (pts(n), i64::from(front)),
    );
}

fn ended(system: &FakeSystem, pid: u32) {
    system.remove_file(Path::new(&format!("/proc/{pid}/stat"))).unwrap();
}

fn names(found: &Value) -> Vec<String> {
    found["programs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_owned())
        .collect()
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
fn an_agent_that_has_just_been_seen_is_at_work() {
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
    assert_eq!(found["programs"][0]["state"], "working");
    assert_eq!(
        busy(&system, false),
        "busy: claude on pts/3 (pid 4242)\nagent: claude on pts/3 (pid 4242), at work (just seen)\n"
    );
}

/// Claude Code in Rex terminal 2 at uptime `uptime`, its terminal last drawn at the clock's
/// 1 000 000 s; `tools` are what it runs through its pipes, `(pid, argv, cpu ticks)`, and
/// `started` what it started that writes elsewhere.
fn agent(system: &FakeSystem, tools: &[(u32, &[&str], u64)], started: &[(u32, &[&str])]) {
    rex_shell(system, 2, 1000, 1100);
    in_rex(system, "terminal-2", 1100, &["claude"], "claude", 1000, (1100, 1000), (pts(2), 1100));
    let fd = |pid: u32, n: u32, target: &str| {
        let link = format!("/proc/{pid}/fd/{n}");
        let _ = system.remove_file(Path::new(&link));
        system.symlink(Path::new(target), Path::new(&link)).unwrap();
    };
    fd(1100, 0, "/dev/pts/2");
    for (n, (pid, argv, ticks)) in tools.iter().enumerate() {
        let pipe = format!("pipe:[{}]", 7000 + n);
        fd(1100, 20 + u32::try_from(n).unwrap(), &pipe);
        in_rex(system, "terminal-2", *pid, argv, argv[0], 1100, (1100, 1000), (0, -1));
        // Its CPU, in ticks: what changes while it works.
        let stat = system.text(&format!("/proc/{pid}/stat")).unwrap();
        let fields: Vec<&str> = stat.split(' ').collect();
        let mut fields: Vec<String> = fields.iter().map(|f| (*f).to_owned()).collect();
        fields[13] = ticks.to_string();
        system.put(&format!("/proc/{pid}/stat"), fields.join(" "));
        fd(*pid, 1, &pipe);
    }
    for (pid, argv) in started {
        in_rex(system, "terminal-2", *pid, argv, argv[0], 1100, (1100, 1000), (0, -1));
        fd(*pid, 1, "/home/dev/code/feed/.vite.log");
    }
    system.set_now(UNIX_EPOCH + Duration::from_secs(1_000_000));
    system.put("/dev/pts/2", "");
}

/// `devbox busy --json` with the gateway's sleep.idle, at an uptime.
fn busy_at(system: &FakeSystem, uptime: u64) -> Value {
    system.put("/proc/uptime", format!("{uptime}.00 1.00\n"));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["devbox", "busy", "--json", "--idle-secs", "900"];
    let code = devbox_cli::run_on(system, args, &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn an_agent_silent_for_the_idle_period_with_nothing_running_waits_and_keeps_nothing_awake() {
    let system = vm();
    // Its MCP server talks to it through a pipe and does nothing.
    agent(&system, &[(1150, &["node", "mcp-server"], 3)], &[]);
    assert_eq!(busy_at(&system, 3600)["busy"], true, "just seen: at work");
    let found = busy_at(&system, 3600 + 899);
    assert_eq!(found["programs"][0]["state"], "working");
    let found = busy_at(&system, 3600 + 900);
    assert_eq!(found["busy"], false, "{found}");
    assert_eq!(found["reasons"], serde_json::json!([]));
    let claude = &found["programs"][0];
    assert_eq!((&claude["state"], &claude["keeps_awake"]), (&"waiting".into(), &false.into()));
    // `devbox busy` says it, with when it began to wait. (The fake's terminal shows something
    // new whenever its clock moves, so the clock stays.)
    let said = busy(&system, false);
    assert!(said.contains("agent: claude on pts/2 (pid 1100), waiting for you since"), "{said}");
    assert!(said.ends_with("UTC; it does not keep the devbox awake\n"), "{said}");
}

#[test]
fn an_agent_whose_child_process_works_is_at_work() {
    let system = vm();
    agent(&system, &[(1150, &["bash", "-c", "cargo test"], 100)], &[]);
    let _ = busy_at(&system, 3600);
    // The terminal shows nothing new, but the test it runs uses the CPU.
    let mut fields: Vec<String> =
        system.text("/proc/1150/stat").unwrap().split(' ').map(str::to_owned).collect();
    fields[13] = "900".to_owned();
    system.put("/proc/1150/stat", fields.join(" "));
    let found = busy_at(&system, 3600 + 900);
    assert_eq!(found["busy"], true, "{found}");
    let claude = &found["programs"][0];
    assert_eq!(claude["state"], "working", "{claude}");
    assert_eq!(found["reasons"][0]["comm"], "claude");
    assert_eq!(claude.get("doing"), None, "begun long ago: not what it does now");
    // A tool it began within the idle period is what it does now.
    let mut fields: Vec<String> =
        system.text("/proc/1150/stat").unwrap().split(' ').map(str::to_owned).collect();
    fields[13] = "1700".to_owned();
    fields[21] = ((3600 + 850) * 100).to_string();
    system.put("/proc/1150/stat", fields.join(" "));
    let found = busy_at(&system, 3600 + 950);
    assert_eq!(found["programs"][0]["doing"], "cargo test", "{found}");
}

#[test]
fn a_waiting_agents_dev_server_keeps_the_vm_awake_as_itself() {
    let system = vm();
    agent(&system, &[], &[(1160, &["node", "vite"])]);
    let _ = busy_at(&system, 3600);
    let found = busy_at(&system, 3600 + 900);
    assert_eq!(found["busy"], true, "{found}");
    assert_eq!(
        found["reasons"],
        serde_json::json!([{"comm": "node vite (started by claude)", "kind": "background", "pid": 1160, "tty": null}])
    );
    let claude = &found["programs"][0];
    assert_eq!(claude["state"], "waiting");
    assert_eq!(claude["started"], serde_json::json!(["node vite"]));
    assert_eq!(claude["keeps_awake"], true);
}

#[test]
fn the_dotfiles_can_have_waiting_agents_keep_the_vm_awake() {
    let system = vm();
    system.put(
        &format!("{HOME}/dotfiles/devbox.toml"),
        "version = 1\n[idle]\nagents_waiting = \"awake\"\n",
    );
    agent(&system, &[], &[]);
    let _ = busy_at(&system, 3600);
    let found = busy_at(&system, 3600 + 3600);
    assert_eq!(found["programs"][0]["state"], "waiting");
    assert_eq!(found["busy"], true, "a waiting agent keeps the devbox awake: {found}");
    assert_eq!(found["reasons"][0]["comm"], "claude");
}

#[test]
fn the_gateways_idle_period_is_kept_for_the_vms_other_commands() {
    let system = vm();
    agent(&system, &[], &[]);
    let _ = busy_at(&system, 3600);
    // `devbox busy` without the gateway, an hour later, knows the 900 s the gateway said.
    system.put("/proc/uptime", "3600.00 1.00\n");
    let found = json(&system);
    assert_eq!(found["programs"][0]["state"], "working");
    system.put("/proc/uptime", "4600.00 1.00\n");
    let found = json(&system);
    assert_eq!(found["programs"][0]["state"], "waiting", "{found}");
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

/// The hub asks the metrics agent every minute, over the agent's own SSH server. The agent is a
/// system service: it and what it starts have no terminal and are in no Rex terminal's cgroup,
/// so a VM that is only watched is idle, and sleeps.
#[test]
fn the_metrics_agent_being_asked_by_its_hub_keeps_nothing_awake() {
    let system = vm();
    let service = "0::/system.slice/devbox-metrics.service\n";
    // The agent with a connection of the hub's open, and a program it runs for an answer.
    for (pid, comm, argv) in [
        (700, "beszel-agent", &["/usr/local/lib/devbox-metrics/current/beszel-agent"][..]),
        (7001, "systemctl", &["systemctl", "list-units", "--type=service"][..]),
    ] {
        system.put(
            &format!("/proc/{pid}/stat"),
            format!("{pid} ({comm}) R {} 700 700 0 -1 4194560 100 0 0 0 9000 4000 0 0 20 0 9 0 100 1000 100\n", if pid == 700 { 1 } else { 700 }),
        );
        system.put(&format!("/proc/{pid}/cgroup"), service);
        system.put(&format!("/proc/{pid}/cmdline"), argv.join("\0") + "\0");
    }
    let found = json(&system);
    assert_eq!(
        (found["busy"].clone(), found["reasons"].clone(), found["programs"].clone()),
        (false.into(), serde_json::json!([]), serde_json::json!([])),
        "{found}"
    );
    // Beside a waiting shell of the user's it changes nothing either, and what does keep the
    // VM awake is still the only thing named.
    rex_shell(&system, 1, 1000, 1000);
    assert_eq!(json(&system)["busy"], false);
    terminal(&system, 3, 1500, Some((1501, "cargo")));
    let found = json(&system);
    assert_eq!(found["busy"], true);
    assert_eq!(names(&found), ["cargo"], "{found}");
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

#[test]
fn everything_a_rex_terminal_started_counts_in_front_or_not() {
    let shell = || {
        let system = vm();
        rex_shell(&system, 2, 1000, 1000);
        system
    };
    assert_eq!(json(&shell())["busy"], false, "a shell that waits for a command");

    // `vite &`: not in front.
    let system = shell();
    in_rex(
        &system,
        "terminal-2",
        1100,
        &["node", "/x/bin/vite", "--host"],
        "MainThread",
        1000,
        (1100, 1000),
        (pts(2), 1000),
    );
    assert_eq!(names(&json(&system)), ["node vite"]);

    // Detached, its parent gone, without a terminal: what an agent's tools or `setsid` leave.
    let system = shell();
    in_rex(&system, "terminal-2", 1200, &["./server"], "server", 1, (1200, 1200), (0, -1));
    let found = json(&system);
    assert_eq!(names(&found), ["server"]);
    assert_eq!(
        found["reasons"],
        serde_json::json!([{"comm": "server", "kind": "background", "pid": 1200, "tty": null}])
    );
    assert_eq!(busy(&system, false), "busy: server in the background (pid 1200)\n");

    // A shell that has something to run is a program, and so is a loop put in the background.
    for argv in [&["bash", "build.sh"][..], &["bash", "-lc", "make"]] {
        let system = vm();
        rex_shell(&system, 2, 1000, 1300);
        in_rex(&system, "terminal-2", 1300, argv, "bash", 1000, (1300, 1000), (pts(2), 1300));
        assert_eq!(json(&system)["busy"], true, "{argv:?}");
    }
    let system = shell();
    in_rex(&system, "terminal-2", 1400, &["-bash"], "bash", 1000, (1400, 1000), (pts(2), 1000));
    assert_eq!(json(&system)["busy"], true, "(while true; do …; done) &");

    // A shell in a shell waits as well; the options of a shell are not a command.
    let system = vm();
    rex_shell(&system, 2, 1000, 1500);
    in_rex(
        &system,
        "terminal-2",
        1500,
        &["bash", "--init-file", "/x/integration.sh", "-i"],
        "bash",
        1000,
        (1500, 1000),
        (pts(2), 1500),
    );
    assert_eq!(json(&system)["busy"], false);
}

#[test]
fn what_waits_or_holds_keys_in_a_rex_terminal_does_not_count() {
    let system = vm();
    // `watch` runs its command again and again: that is still only watch.
    rex_shell(&system, 2, 1000, 1100);
    in_rex(
        &system,
        "terminal-2",
        1100,
        &["watch", "df"],
        "watch",
        1000,
        (1100, 1000),
        (pts(2), 1100),
    );
    in_rex(
        &system,
        "terminal-2",
        1101,
        &["sh", "-c", "df"],
        "sh",
        1100,
        (1100, 1000),
        (pts(2), 1100),
    );
    in_rex(&system, "terminal-2", 1200, &["ssh-agent"], "ssh-agent", 1, (1200, 1200), (0, -1));
    assert_eq!(json(&system)["busy"], false, "{}", json(&system));
    // Stopped with ctrl-z: it does nothing, and is there after a sleep.
    in_rex(&system, "terminal-2", 1300, &["vim"], "vim", 1000, (1300, 1000), (pts(2), 1100));
    let stat = system.text("/proc/1300/stat").unwrap().replace(") S ", ") T ");
    system.put("/proc/1300/stat", stat);
    assert_eq!(json(&system)["busy"], false);
    // The Rex server, which is not in a terminal, and a process that ended and was not collected.
    system
        .put("/proc/900/cgroup", "0::/user.slice/user@1000.service/app.slice/rex.service/server\n");
    in_rex(&system, "terminal-2", 1400, &["cargo"], "cargo", 1000, (1400, 1000), (pts(2), 1100));
    let stat = system.text("/proc/1400/stat").unwrap().replace(") S ", ") Z ");
    system.put("/proc/1400/stat", stat);
    assert_eq!(json(&system)["busy"], false);
}

/// Claude with a command it runs, a dev server beside it, and a database in another terminal.
fn work() -> FakeSystem {
    let system = vm();
    rex_shell(&system, 2, 1000, 1100);
    in_rex(&system, "terminal-2", 1100, &["claude"], "claude", 1000, (1100, 1000), (pts(2), 1100));
    in_rex(
        &system,
        "terminal-2",
        1110,
        &["bash", "-c", "cargo test"],
        "bash",
        1100,
        (1110, 1110),
        (0, -1),
    );
    in_rex(&system, "terminal-2", 1111, &["cargo", "test"], "cargo", 1110, (1110, 1110), (0, -1));
    in_rex(
        &system,
        "terminal-2",
        1200,
        &["node", "vite"],
        "node",
        1000,
        (1200, 1000),
        (pts(2), 1100),
    );
    rex_shell(&system, 5, 2000, 2000);
    in_rex(
        &system,
        "terminal-5",
        2100,
        &["postgres"],
        "postgres",
        2000,
        (2100, 2000),
        (pts(5), 2000),
    );
    in_rex(
        &system,
        "terminal-5",
        2101,
        &["postgres: writer"],
        "postgres",
        2100,
        (2101, 2101),
        (0, -1),
    );
    system
}

#[test]
fn a_program_is_one_entry_with_all_it_started_and_knows_whether_an_agent_is_near() {
    let system = work();
    let found = json(&system);
    assert_eq!(names(&found), ["claude", "node vite", "postgres"]);
    let programs = found["programs"].as_array().unwrap();
    assert_eq!(
        programs[0],
        serde_json::json!({
            "age_secs": 3490, "agent": true, "beside_agent": false, "dir": "~/code/feed",
            "id": "1100-11000", "keeps_awake": true, "kept": false, "name": "claude", "pid": 1100,
            "processes": 3, "quiet_secs": 0, "rss_kb": 3 * 25600 * 4, "state": "working",
            "terminal": "pts/2", "why": "just seen",
        })
    );
    let near: Vec<_> =
        programs.iter().map(|p| (p["agent"] == true, p["beside_agent"] == true)).collect();
    assert_eq!(near, [(true, false), (false, true), (false, false)]);
    assert_eq!(programs[2]["processes"], 2);
    assert_eq!(found["alerts"], serde_json::json!({"after_secs": 7200, "again_secs": 21600}));
}

#[test]
fn agents_are_known_however_they_were_installed() {
    for (argv, comm, agent) in [
        (&["claude"][..], "claude", true),
        (&["node", "/home/dev/.local/bin/codex"], "MainThread", true),
        (&["node", "/x/opencode.js"], "node", true),
        (&["/home/dev/.local/share/claude/versions/claude"], "2.1.332", true),
        (&["vim", "claude"], "vim", false),
    ] {
        let system = vm();
        rex_shell(&system, 2, 1000, 1100);
        in_rex(&system, "terminal-2", 1100, argv, comm, 1000, (1100, 1000), (pts(2), 1100));
        assert_eq!(json(&system)["programs"][0]["agent"], agent, "{argv:?}");
    }
}

/// What a process has written, as `/proc/<pid>/io` says it.
fn wrote(system: &FakeSystem, pid: u32, bytes: u64) {
    system.put(
        &format!("/proc/{pid}/io"),
        format!("rchar: 1000\nwchar: {bytes}\nsyscr: 10\nsyscw: 10\n"),
    );
}

#[test]
fn an_agent_is_quiet_for_as_long_as_it_writes_nothing_much() {
    let system = work();
    wrote(&system, 1100, 50_000);
    let quiet = |uptime: u64, bytes: u64| {
        wrote(&system, 1100, bytes);
        system.put("/proc/uptime", format!("{uptime}.00 1.00\n"));
        json(&system)["programs"][0]["quiet_secs"].as_u64().unwrap()
    };
    assert_eq!(quiet(3600, 50_000), 0);
    assert_eq!(quiet(3630, 52_000), 30, "one write, however large, is a redraw");
    assert_eq!(quiet(3660, 54_000), 0, "it writes over two looks: at work");
    assert_eq!(quiet(4260, 54_000), 600);
    // The terminal changing is not a sign: the fake's terminal changes with the clock.
    system.set_now(UNIX_EPOCH + Duration::from_secs(2_000_000));
    assert_eq!(quiet(4320, 54_000), 660);
}

/// An idle Claude Code at its prompt redraws its screen every 9 to 30 minutes, which would keep
/// the VM awake all day. A redraw now and then is not work.
#[test]
fn an_idle_agent_that_redraws_now_and_then_waits_and_the_vm_sleeps() {
    let system = vm();
    agent(&system, &[(1150, &["node", "mcp-server"], 3)], &[]);
    wrote(&system, 1100, 10_000);
    let _ = busy_at(&system, 3600);
    // A redraw of 6 KB after 9 minutes, its status line now and then: never twice in two minutes.
    let mut bytes = 10_000;
    for (at, more) in [(540, 6000), (600, 0), (700, 300), (840, 0)] {
        bytes += more;
        wrote(&system, 1100, bytes);
        let found = busy_at(&system, 3600 + at);
        assert_eq!(found["programs"][0]["state"], "working", "at {at}: {found}");
    }
    wrote(&system, 1100, bytes + 200);
    let found = busy_at(&system, 3600 + 900);
    assert_eq!(found["busy"], false, "{found}");
    let claude = &found["programs"][0];
    assert_eq!(claude["state"], "waiting");
    assert_eq!(claude["why"], "it has done nothing for 15m 0s");
}

#[test]
fn an_agent_that_writes_on_is_at_work_and_says_how_much() {
    let system = vm();
    agent(&system, &[], &[]);
    wrote(&system, 1100, 0);
    let _ = busy_at(&system, 3600);
    for (at, bytes) in [(1000, 1500), (1015, 3000), (1030, 4600)] {
        wrote(&system, 1100, bytes);
        let _ = busy_at(&system, 3600 + at);
    }
    let found = busy_at(&system, 3600 + 1030);
    let claude = &found["programs"][0];
    assert_eq!(claude["state"], "working", "{found}");
    assert_eq!(claude["why"], "its terminal printed 4.6 KB in the last 2m");
    let said = busy(&system, false);
    assert!(
        said.contains("agent: claude on pts/2 (pid 1100), at work (its terminal printed"),
        "{said}"
    );
}

#[test]
fn an_agent_that_uses_the_cpu_is_at_work() {
    let system = vm();
    agent(&system, &[], &[]);
    let ticks = |n: u64| {
        let mut fields: Vec<String> =
            system.text("/proc/1100/stat").unwrap().split(' ').map(str::to_owned).collect();
        fields[13] = n.to_string();
        system.put("/proc/1100/stat", fields.join(" "));
    };
    ticks(0);
    let _ = busy_at(&system, 3600);
    // Under 10% of a CPU: an idle agent's timers.
    ticks(60);
    assert_eq!(busy_at(&system, 3660)["programs"][0]["quiet_secs"], 60);
    ticks(1060);
    let found = busy_at(&system, 3720);
    assert_eq!(found["programs"][0]["quiet_secs"], 0, "{found}");
    assert_eq!(found["programs"][0]["why"], "it used 16% of a CPU");
}

/// What the agent's hooks said: `devbox session hook claude <what>`, run through a shell by the
/// agent of terminal 2 (pid 1100).
fn hook(system: &FakeSystem, what: &str) {
    in_rex(system, "terminal-2", 1170, &["sh", "-c", "devbox"], "sh", 1100, (1100, 1000), (0, -1));
    in_rex(system, "terminal-2", 1180, &["devbox"], "devbox", 1170, (1100, 1000), (0, -1));
    let _ = system.remove_file(Path::new("/proc/self"));
    system.symlink(Path::new("1180"), Path::new("/proc/self")).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(
        system,
        ["devbox", "session", "hook", "claude", what],
        &mut out,
        &mut err,
    );
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    assert_eq!((out.len(), err.len()), (0, 0), "a hook says nothing");
    // The hook has ended.
    for pid in [1170, 1180] {
        ended(system, pid);
    }
    let _ = system.remove_file(Path::new("/proc/self"));
}

#[test]
fn an_agent_that_says_it_waits_waits_at_once_whatever_it_draws() {
    let system = vm();
    agent(&system, &[(1150, &["node", "mcp-server"], 3)], &[]);
    wrote(&system, 1100, 0);
    let _ = busy_at(&system, 3600);
    system.put("/proc/uptime", "3700.00 1.00\n");
    hook(&system, "waiting");
    // It redraws its prompt, as Claude Code does, over every look.
    for (at, bytes) in [(3730, 9000), (3760, 18_000)] {
        wrote(&system, 1100, bytes);
        let found = busy_at(&system, at);
        assert_eq!(found["busy"], false, "{found}");
        let claude = &found["programs"][0];
        assert_eq!(claude["state"], "waiting");
        assert_eq!(claude["why"], "Claude Code says it waits for you");
        assert_eq!(claude["quiet_secs"], at - 3700);
    }
    // What it runs through its pipes begins: at work again, whatever it said.
    in_rex(&system, "terminal-2", 1190, &["cargo", "build"], "cargo", 1100, (1100, 1000), (0, -1));
    let mut fields: Vec<String> =
        system.text("/proc/1190/stat").unwrap().split(' ').map(str::to_owned).collect();
    fields[21] = (3770 * 100).to_string();
    system.put("/proc/1190/stat", fields.join(" "));
    system.symlink(Path::new("pipe:[7000]"), Path::new("/proc/1190/fd/1")).unwrap();
    let found = busy_at(&system, 3790);
    let claude = &found["programs"][0];
    assert_eq!(claude["state"], "working", "{found}");
    assert_eq!(claude["why"], "a tool it began after it waited runs: cargo build");
    assert_eq!(found["busy"], true);
    // A tool the user allowed after the agent waited keeps it at work while it runs, however
    // quiet.
    let found = busy_at(&system, 3790 + 1800);
    assert_eq!(found["programs"][0]["state"], "working", "{found}");
    ended(&system, 1190);
    let found = busy_at(&system, 3790 + 1860);
    assert_eq!(found["programs"][0]["state"], "waiting", "{found}");
}

/// A Claude Code just started, with nobody typing, redraws its terminal by itself (a steady 2.3
/// to 2.5 KB in two minutes): judged by what its terminal prints, for want of a word from its
/// hooks, it would keep the VM awake for as long as it has no turn. Its session-start hook says
/// it has had no turn yet: it waits, whatever it draws, and the VM sleeps. Once its hook says
/// it works, it keeps the VM awake; and the same hook running again in the middle of that turn
/// (a session being compacted) changes nothing.
#[test]
fn an_agent_that_has_had_no_turn_yet_waits_whatever_its_terminal_prints() {
    let system = vm();
    agent(&system, &[(1150, &["node", "mcp-server"], 3)], &[]);
    wrote(&system, 1100, 0);
    system.put("/proc/uptime", "3600.00 1.00\n");
    hook(&system, "start");
    // 2.5 KB every two minutes, over every look, for ten minutes.
    let mut bytes = 0;
    for at in (3630..=4200).step_by(30) {
        bytes += 625;
        wrote(&system, 1100, bytes);
        let found = busy_at(&system, at);
        assert_eq!(found["busy"], false, "at {at}: {found}");
        let claude = &found["programs"][0];
        assert_eq!(claude["state"], "waiting");
        assert_eq!(claude["keeps_awake"], false);
        assert_eq!(claude["why"], "Claude Code has had no turn yet");
        assert_eq!(claude["quiet_secs"], at - 3600);
    }
    // Its first prompt: at work, and the VM stays awake.
    system.put("/proc/uptime", "4210.00 1.00\n");
    hook(&system, "working");
    let found = busy_at(&system, 4220);
    assert_eq!(found["busy"], true, "{found}");
    assert_eq!(found["programs"][0]["state"], "working");
    // The session is compacted in the middle of the turn, which runs the start hook again.
    system.put("/proc/uptime", "4300.00 1.00\n");
    hook(&system, "start");
    let found = busy_at(&system, 4310);
    assert_eq!(found["programs"][0]["state"], "working", "{found}");
    assert_eq!(found["busy"], true);
}

/// A program an agent started before its first turn counts as itself while the agent waits.
#[test]
fn what_an_agent_with_no_turn_yet_started_still_keeps_the_vm_awake() {
    let system = vm();
    agent(&system, &[], &[(1160, &["vite"])]);
    system.put("/proc/uptime", "3600.00 1.00\n");
    hook(&system, "start");
    let found = busy_at(&system, 3660);
    assert_eq!(found["programs"][0]["state"], "waiting", "{found}");
    assert_eq!(found["busy"], true, "{found}");
    assert_eq!(found["reasons"][0]["comm"], "vite (started by claude)");
}

/// What a process has read and written, as `/proc/<pid>/io` says it.
fn io(system: &FakeSystem, pid: u32, read: u64, written: u64) {
    system.put(
        &format!("/proc/{pid}/io"),
        format!("rchar: {read}\nwchar: {written}\nsyscr: 10\nsyscw: 10\n"),
    );
}

/// A model thinking fires no hook, prints a spinner and uses no CPU, so the VM must not sleep
/// under it mid-turn: its hooks said it works, and it is at work until they say it waits,
/// whatever it prints or uses. Then the VM may sleep.
#[test]
fn an_agent_that_says_it_works_is_at_work_until_it_says_it_waits() {
    let system = vm();
    agent(&system, &[], &[]);
    io(&system, 1100, 1000, 0);
    let _ = busy_at(&system, 3000);
    system.put("/proc/uptime", "3600.00 1.00\n");
    hook(&system, "working");
    // 20 minutes with no output, no CPU, no tools and nothing read: it thinks.
    for at in [60, 600, 1200] {
        // The clock moves with the uptime: it said so at 13:46.
        system.set_now(UNIX_EPOCH + Duration::from_secs(1_000_000 + at));
        let found = busy_at(&system, 3600 + at);
        let claude = &found["programs"][0];
        assert_eq!(claude["state"], "working", "at {at}: {found}");
        assert_eq!(claude["why"], "Claude Code says it is working (since 13:46 UTC)");
        assert_eq!(found["busy"], true);
    }
    system.put("/proc/uptime", "4800.00 1.00\n");
    hook(&system, "waiting");
    let found = busy_at(&system, 4860);
    assert_eq!(found["programs"][0]["state"], "waiting", "{found}");
    assert_eq!(found["busy"], false);
}

/// A `Stop` that never came (an agent that hangs, a hook that failed): an agent that said it works
/// and shows no sign of life for an hour (no reads, writes, CPU or tools) is taken as waiting, and
/// the phone hears it once. Its model's stream coming in is a sign of life.
#[test]
fn an_agent_whose_stop_was_lost_waits_after_an_hour_without_a_sign_of_life() {
    let system = vm();
    agent(&system, &[], &[]);
    system.put(
        &format!("{HOME}/.config/devbox/ntfy.toml"),
        "version = 1\ntopic = \"devbox-FAKEtopicFAKEtopic12\"\n",
    );
    let pushed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&pushed);
    system.program("curl", move |c: &devbox_core::system::Command| {
        seen.lock().unwrap().push(String::from_utf8(c.stdin.clone()?).unwrap());
        Some(Output { code: Some(0), ..Output::default() })
    });
    io(&system, 1100, 1000, 0);
    let _ = busy_at(&system, 3000);
    system.put("/proc/uptime", "3600.00 1.00\n");
    hook(&system, "working");
    // Its stream comes in at 30 minutes: alive then.
    let _ = busy_at(&system, 3600 + 1740);
    io(&system, 1100, 9000, 0);
    assert_eq!(busy_at(&system, 3600 + 1800)["programs"][0]["state"], "working");
    let found = busy_at(&system, 3600 + 1800 + 3599);
    assert_eq!(found["programs"][0]["state"], "working", "{found}");
    assert!(pushed.lock().unwrap().is_empty());
    // An hour after the last sign of life.
    let found = busy_at(&system, 3600 + 1800 + 3600);
    let claude = &found["programs"][0];
    assert_eq!(claude["state"], "waiting", "{found}");
    assert_eq!(
        claude["why"],
        "Claude Code said it was working, but nothing of it has moved for 1h 0m: taken as waiting"
    );
    assert_eq!(found["busy"], false);
    let _ = busy_at(&system, 3600 + 1800 + 3660);
    let pushed = pushed.lock().unwrap();
    assert_eq!(pushed.len(), 1, "one push: {pushed:?}");
    assert!(pushed[0].contains("looks stuck"), "{}", pushed[0]);
}

/// An agent without hooks (or before its first) whose model's stream comes in is at work: it
/// thinks, printing little and using no CPU.
#[test]
fn an_agent_without_hooks_that_reads_its_stream_is_at_work() {
    let system = vm();
    agent(&system, &[], &[]);
    io(&system, 1100, 1000, 0);
    let _ = busy_at(&system, 3600);
    let mut read = 1000;
    for at in (60..=1200).step_by(60) {
        read += 4096;
        io(&system, 1100, read, 0);
        let found = busy_at(&system, 3600 + at);
        let claude = &found["programs"][0];
        assert_eq!(claude["state"], "working", "at {at}: {found}");
        // From the second look that reads it: one look is what an idle client's refresh reads.
        if at >= 120 {
            assert_eq!(claude["why"], "it receives its model's stream: 4.1 KB since the last look");
        }
    }
    // Its stream ends, and nothing else moves: after the idle period it waits.
    let found = busy_at(&system, 3600 + 1200 + 900);
    assert_eq!(found["programs"][0]["state"], "waiting", "{found}");
}

#[test]
fn what_the_hooks_said_of_an_agent_that_ended_goes() {
    let system = vm();
    agent(&system, &[], &[]);
    hook(&system, "waiting");
    let said = format!("{HOME}/.local/state/devbox/agents-said");
    assert_eq!(system.read_dir(Path::new(&said)).unwrap(), ["1100-11000"]);
    ended(&system, 1100);
    let _ = json(&system);
    assert_eq!(system.read_dir(Path::new(&said)).unwrap(), Vec::<String>::new());
}

#[test]
fn the_kernel_is_told_to_end_agents_last() {
    let system = work();
    busy(&system, true);
    let score = |pid: u32| system.text(&format!("/proc/{pid}/oom_score_adj")).unwrap();
    for pid in [1110, 1111, 1200, 2100, 2101] {
        assert!(score(pid).ends_with("500"), "{pid}: {}", score(pid));
    }
    for pid in [1000, 1100, 2000] {
        assert_eq!(score(pid), "100\n", "agents and shells stay: {pid}");
    }
}

#[test]
fn a_machine_that_cannot_be_looked_at_is_an_error_and_never_idle() {
    let system = FakeSystem::new();
    system.set_env("HOME", HOME);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "busy", "--json"], &mut out, &mut err);
    assert_eq!(code, ExitCode::from(2));
    assert_eq!(String::from_utf8(out).unwrap(), "");
    assert!(String::from_utf8(err).unwrap().starts_with("devbox: can't tell what runs: "));
}

/// Runs `devbox awake …`; returns whether it succeeded and what it printed.
fn awake(system: &FakeSystem, args: &[&str]) -> (bool, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args: Vec<&str> = ["devbox", "awake"].iter().chain(args).copied().collect();
    let code = devbox_cli::run_on(system, args, &mut out, &mut err);
    out.extend(err);
    (code == ExitCode::SUCCESS, String::from_utf8(out).unwrap())
}

/// A `kill` that writes down what it was asked and ends nothing; the test ends processes.
fn kills(system: &FakeSystem) {
    system.program("kill", |_| Some(Output { code: Some(0), ..Output::default() }));
}

fn killed(system: &FakeSystem) -> Vec<String> {
    system.ran().iter().filter(|c| c.program == "kill").map(|c| c.args.join(" ")).collect()
}

#[test]
fn awake_shows_every_program_with_its_terminal() {
    assert_eq!(
        awake(&work(), &[]).1,
        "\
pts/2
  1100-11000       claude · 58m 10s · 300 MB · agent at work (just seen)
                   ~/code/feed
  1200-12000       node vite · 58m 0s · 100 MB · an agent may be using it
                   ~/code/feed
pts/5
  2100-21000       postgres · 56m 30s · 200 MB
                   ~/code/feed

End one: `devbox awake stop` with its id, as in `devbox awake stop 1100-11000`. All but agents: `devbox awake stop --leftovers`
"
    );
    assert_eq!(
        awake(&work(), &["--lines"]).1.lines().next().unwrap(),
        "1100-11000\tclaude · 58m 10s · 300 MB · agent at work (just seen) · ~/code/feed"
    );
    assert_eq!(awake(&vm(), &[]).1, "Nothing keeps the devbox awake: idle for 1h 0m\n");
}

#[test]
fn stopping_one_ends_all_it_started_and_nothing_else() {
    let system = work();
    kills(&system);
    // It does not end when asked, so it is ended.
    let (ok, out) = awake(&system, &["stop", "2100-21000"]);
    assert!(!ok && out == "devbox: postgres did not end\n", "{out}");
    assert_eq!(
        killed(&system),
        ["-TERM 2100 2101", "-CONT 2100 2101", "-KILL 2100 2101", "-CONT 2100 2101"]
    );
    ended(&system, 2100);
    ended(&system, 2101);
    assert_eq!(
        awake(&system, &["stop", "2100-21000"]),
        (true, "2100-21000 has ended already\n".to_owned())
    );
    // The id was used again by another program: that one is left alone.
    in_rex(&system, "terminal-5", 2100, &["make"], "make", 2000, (2100, 2000), (pts(5), 2100));
    let stat = system.text("/proc/2100/stat").unwrap().replace(" 21000 ", " 99999 ");
    system.put("/proc/2100/stat", stat);
    assert_eq!(awake(&system, &["stop", "2100-21000"]).1, "2100-21000 has ended already\n");
    assert_eq!(killed(&system).len(), 4);
}

#[test]
fn stopping_the_leftovers_leaves_agents_and_what_is_beside_them() {
    let system = work();
    kills(&system);
    awake(&system, &["stop", "--leftovers"]);
    assert!(killed(&system).iter().all(|k| k.ends_with(" 2100 2101")), "{:?}", killed(&system));
    ended(&system, 2100);
    ended(&system, 2101);
    assert_eq!(awake(&system, &["stop", "--leftovers"]), (true, "nothing to stop\n".to_owned()));
}

#[test]
fn keeping_a_program_is_remembered_until_it_ends() {
    let system = work();
    let kept = |system: &FakeSystem| -> Vec<bool> {
        json(system)["programs"].as_array().unwrap().iter().map(|p| p["kept"] == true).collect()
    };
    assert!(awake(&system, &["keep", "2100-21000"]).0);
    assert_eq!(kept(&system), [false, false, true]);
    assert_eq!(json(&system)["busy"], true, "it still keeps the devbox awake");
    awake(&system, &["keep", "2100-21000", "--undo"]);
    assert_eq!(kept(&system), [false, false, false]);
    assert_eq!(awake(&system, &["keep", "1-1"]).1, "1-1 has ended already\n");
}

/// A VM awake for 25 hours of this boot, whose last sync that succeeded was in its first hour.
fn without_a_sync_for_a_day(system: &FakeSystem, boot: &str) {
    system.put("/proc/uptime", format!("{}.00 1.00\n", 25 * 3600));
    system.put("/proc/sys/kernel/random/boot_id", format!("{boot}\n"));
    system.put(
        &format!("{HOME}/.local/state/devbox/last-sync.json"),
        r#"{"error":"example: could not fetch","finished_at":1790000000,"ok_at":1789990000,"ok_awake":3000,"ok_boot":"FAKE-boot-1","repos":[],"tried_at":1790090000,"v":1}"#,
    );
}

#[test]
fn a_day_awake_without_a_sync_that_succeeded_is_a_problem_the_gateway_is_told() {
    let system = vm();
    terminal(&system, 0, 1000, None);
    without_a_sync_for_a_day(&system, "FAKE-boot-1");
    assert_eq!(
        json(&system)["problems"],
        serde_json::json!([
            "no sync has succeeded in 24 h while the devbox was awake: example: could not fetch"
        ])
    );
    // After a reboot, only the time awake since counts.
    without_a_sync_for_a_day(&system, "FAKE-boot-2");
    system.put("/proc/uptime", "7200.00 1.00\n");
    assert!(json(&system).get("problems").is_none(), "an answer without problems has no key");
    // A VM from before the hourly sync wrote down its outcomes: nothing to count from yet.
    system.put("/proc/uptime", format!("{}.00 1.00\n", 30 * 3600));
    system.put(
        &format!("{HOME}/.local/state/devbox/last-sync.json"),
        r#"{"finished_at":1790000000,"repos":[],"v":1}"#,
    );
    assert!(json(&system).get("problems").is_none());
}

/// `devbox sleep` in the VM: it says first what becomes of this terminal, stops for what keeps
/// the VM awake (`--if-idle`; nobody to answer is "not now"), and with `--yes` hands the request
/// to the gateway in `devbox busy --json`, pokes the gateway (`devbox nudge`), and prints its
/// answer; a gateway that does not answer in 10 s reads it at its next look.
#[test]
fn devbox_sleep_in_the_vm_asks_the_gateway_through_busy() {
    let system = vm();
    // What `devbox up` installs in the VM, which tells the VM from the host.
    system.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
    agent(&system, &[], &[(1160, &["node", "vite"])]);
    let _ = busy_at(&system, 3600);
    system.put("/proc/uptime", format!("{}.00 1.00\n", 3600 + 900));
    let sleep = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = devbox_cli::run_on(
            &system,
            ["devbox", "sleep"].into_iter().chain(args.iter().copied()),
            &mut out,
            &mut err,
        );
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let freezes = "Terminals stop when the memory is saved; ssh devbox or the editor wakes it.\n";
    let (code, out, err) = sleep(&["--if-idle"]);
    assert_eq!((code, err.as_str()), (ExitCode::from(1), ""), "{out}");
    assert!(out.starts_with(freezes), "{out}");
    assert!(out.contains("--if-idle sleeps only when nothing does.\n"), "{out}");
    assert!(out.contains("  node vite (started by claude)\n"), "{out}");
    let (code, out, _) = sleep(&[]);
    assert_eq!(code, ExitCode::from(1), "nobody to answer is not now: {out}");
    assert!(out.ends_with("Not now: nothing was changed.\n"), "{out}");
    assert!(busy_at(&system, 3600 + 900).get("sleep_request").is_none());

    let state = format!("{HOME}/.local/state/devbox");
    let (code, out, err) = sleep(&["--yes"]);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    assert!(out.starts_with(freezes), "{out}");
    assert!(out.ends_with("Asked the gateway, which has not answered in 10 s: it reads the request when it next asks the devbox what runs, within 15 seconds, and the sleep begins then.\n"), "{out}");
    assert!(system.text(&format!("{state}/nudge")).is_some(), "the gateway is poked");
    let found = busy_at(&system, 3600 + 900);
    let request = &found["sleep_request"];
    assert_eq!(request["v"], 1, "{found}");
    assert_eq!(request["force"], true);
    assert_eq!(request["if_idle"], false);
    // The gateway, poked, answers the request it read: what it says is printed at once. Then
    // the command follows the sleep, so that it never sits silent and looks hung: the save
    // is said, with what happens to this connection, until the VM freezes. It wakes an hour
    // later, and the command says so.
    let gateway_state = state.clone();
    let looks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    system.meanwhile(move |system| {
        let request = system.text(&format!("{gateway_state}/sleep-request.json"));
        let answer_file = format!("{gateway_state}/gateway-answer.json");
        if request.is_none() && looks.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            return; // not asked yet
        }
        let n = looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n == 0 {
            let request = request.expect("the request is there until it is answered");
            let at = serde_json::from_str::<serde_json::Value>(&request).unwrap()["at"].clone();
            let answer = serde_json::json!({"at": at, "text": "The gateway began the sleep at 16:40 EST: its maintenance first when it is due, then its memory is saved, and this terminal closes.", "began": true, "step": "maintenance", "step_began": 1000, "now": 1000});
            system.put(&answer_file, format!("{answer}\n"));
        } else if n == 5 {
            let mut answer: serde_json::Value = serde_json::from_str(&system.text(&answer_file).unwrap()).unwrap();
            answer["text"] = "Saving its memory now: saving its memory, 0s of about 1m 30s.".into();
            answer["step"] = "saving".into();
            answer["expect_ms"] = 90_000.into();
            system.put(&answer_file, format!("{answer}\n"));
        } else if n == 10 {
            system.set_now(system.now() + std::time::Duration::from_secs(3600)); // frozen, then woken
        }
    });
    let (code, out, err) = sleep(&["--yes"]);
    assert_eq!(
        code,
        ExitCode::SUCCESS,
        "{out}{err}{:?}",
        system.text(&format!("{state}/gateway-answer.json"))
    );
    assert!(out.contains("\nThe gateway began the sleep at 16:40 EST: its maintenance first when it is due, then its memory is saved, and this terminal closes.\nSaving its memory now: saving its memory, 0s of about 1m 30s.\nAsleep once its memory is saved: its terminals stop then; ssh devbox or the editor wakes it.\n"), "{out}");
    assert!(
        out.ends_with("Awake again: it slept for 1h 0m.\n")
            || out.contains("\nAwake again: it slept for 1h"),
        "{out}"
    );
    assert!(
        system.text(&format!("{state}/sleep-request.json")).is_none(),
        "the request is gone once answered: it is for this time awake"
    );

    // A request is for now: after five minutes the gateway is not handed it.
    system.set_now(system.now() + std::time::Duration::from_secs(301));
    assert!(busy_at(&system, 3600 + 1201).get("sleep_request").is_none());
}

/// `devbox nudge --wait` answers within a tenth of a second of a poke, one made between two waits
/// too (`--after`), and says `quiet` when none came in time; what asks the gateway for something
/// in the VM pokes it (`devbox awake keep`, here).
#[test]
fn a_poke_in_the_vm_answers_the_gateways_wait_at_once() {
    let system = vm();
    let run = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = devbox_cli::run_on(&system, args.iter().copied(), &mut out, &mut err);
        (code, String::from_utf8(out).unwrap() + &String::from_utf8(err).unwrap())
    };
    let (code, out) = run(&["devbox", "nudge", "--wait", "2"]);
    assert_eq!((code, out.as_str()), (ExitCode::SUCCESS, "quiet\n"));

    let poked = std::sync::atomic::AtomicBool::new(false);
    let poked = std::sync::Arc::new(poked);
    let once = poked.clone();
    system.meanwhile(move |system| {
        if !once.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let _ =
                devbox_cli::run_on(system, ["devbox", "nudge"], &mut Vec::new(), &mut Vec::new());
        }
    });
    let began = system.monotonic();
    let (code, out) = run(&["devbox", "nudge", "--wait", "300"]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    let stamp =
        out.strip_prefix("nudged ").and_then(|s| s.strip_suffix('\n')).expect(&out).to_owned();
    assert!(
        system.monotonic().saturating_sub(began) <= std::time::Duration::from_millis(200),
        "at once"
    );

    // Poked again before the gateway waits again: the next wait, after what it was told, answers at once.
    let _ = run(&["devbox", "nudge"]);
    let began = system.monotonic();
    let (_, out) = run(&["devbox", "nudge", "--wait", "300", "--after", &stamp]);
    assert!(out.starts_with("nudged ") && out != format!("nudged {stamp}\n"), "{out}");
    assert_eq!(system.monotonic(), began, "without waiting");

    // `devbox awake keep` pokes it.
    agent(&system, &[], &[(1160, &["node", "vite"])]);
    let before = system.text(&format!("{HOME}/.local/state/devbox/nudge"));
    let (_, listed) = run(&["devbox", "awake", "--lines"]);
    let id = listed.lines().next().and_then(|l| l.split('\t').next()).expect(&listed).to_owned();
    let (code, out) = run(&["devbox", "awake", "keep", &id]);
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    assert_ne!(
        system.text(&format!("{HOME}/.local/state/devbox/nudge")),
        before,
        "awake keep pokes the gateway"
    );
}

const CLOSED: &str = "01a26005-0000-7000-8000-00000000c105";

/// A Rex terminal closed at `closed_at` (as `devbox clean` recorded it) with `node qa-session`
/// still running from it; `with_agent` puts an agent at work in it too.
fn closed_terminal(system: &FakeSystem, closed_at: u64, with_agent: bool) {
    system.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
    let terminal = format!("terminal-{CLOSED}");
    in_rex(system, &terminal, 3000, &["node", "qa-session"], "node", 1, (3000, 3000), (0, -1));
    if with_agent {
        in_rex(system, &terminal, 3100, &["claude"], "claude", 1, (3100, 3100), (0, -1));
    }
    let record = serde_json::json!({
        "id": CLOSED,
        "cgroup": format!("/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/{terminal}"),
        "started_at": closed_at - 3600, "agents": [], "closed_at": closed_at, "freed": 0,
    });
    system
        .put(&format!("{HOME}/.local/state/devbox/sessions/{CLOSED}.json"), format!("{record}\n"));
}

fn clean(system: &FakeSystem) -> String {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(system, ["devbox", "clean"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    String::from_utf8(out).unwrap()
}

/// A closed terminal where only a container it started still runs (`docker run -d` and the
/// terminal closed): the container is a leftover of its own, said in advance with its keep
/// command, kept when the user says so, and stopped with `docker stop` a day after the terminal
/// closed, never before.
#[test]
fn a_closed_terminals_lone_container_stops_after_a_day_and_can_be_kept() {
    let setup = |now: u64| {
        let system = vm();
        system.set_now(UNIX_EPOCH + Duration::from_secs(now));
        system.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
        let record = serde_json::json!({
            "id": CLOSED,
            "cgroup": format!("/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/terminal-{CLOSED}"),
            "started_at": now - 7200, "agents": [], "closed_at": now - 3600, "freed": 0,
        });
        system.put(
            &format!("{HOME}/.local/state/devbox/sessions/{CLOSED}.json"),
            format!("{record}\n"),
        );
        system.program("docker", |command: &devbox_core::system::Command| {
            let listed = command.args.first().is_some_and(|a| a == "ps")
                && command.args.iter().any(|a| a.starts_with("label=devbox.session"));
            let stopped = command.args.first().is_some_and(|a| a == "stop");
            (listed || stopped).then(|| devbox_core::system::Output {
                code: Some(0),
                stdout: if listed { b"qa-leftover\n".to_vec() } else { Vec::new() },
                ..devbox_core::system::Output::default()
            })
        });
        system
    };
    let stops = |system: &FakeSystem| -> Vec<String> {
        system
            .ran()
            .iter()
            .filter(|c| c.program == "docker" && c.args.first().is_some_and(|a| a == "stop"))
            .map(|c| c.args.join(" "))
            .collect()
    };
    let now = 1_000_000;
    let system = setup(now);
    let out = clean(&system);
    assert!(
        out.contains("container qa-leftover (from a Rex terminal closed at 12:46 UTC) stops at tomorrow 12:46 UTC; `devbox awake keep qa-leftover` keeps it\n"),
        "{out}"
    );
    assert!(stops(&system).is_empty(), "nothing stops before its time");
    assert_eq!(json(&system)["leftovers"][0]["name"], "container qa-leftover");

    system.set_now(UNIX_EPOCH + Duration::from_secs(now + 23 * 3600));
    let out = clean(&system);
    assert!(out.contains("container qa-leftover stopped (from a Rex terminal closed at"), "{out}");
    assert_eq!(stops(&system), ["stop qa-leftover"]);

    let system = setup(now);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code =
        devbox_cli::run_on(&system, ["devbox", "awake", "keep", "qa-leftover"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    system.set_now(UNIX_EPOCH + Duration::from_secs(now + 48 * 3600));
    let out = clean(&system);
    assert!(stops(&system).is_empty(), "a kept container stays");
    assert!(
        out.contains("container qa-leftover (from a Rex terminal closed at 1970-01-12 12:46 UTC) does not stop: you kept it (`devbox awake keep qa-leftover`)\n"),
        "{out}"
    );
}

/// A closed terminal's program stops 24 hours after the terminal closed: shown in advance by
/// `devbox clean`, told to the gateway (which tells the phone an hour before), then stopped, and
/// told again for the gateway's history.
#[test]
fn a_closed_terminals_leftover_stops_after_a_day() {
    let system = vm();
    kills(&system);
    let now = 1_000_000;
    system.set_now(UNIX_EPOCH + Duration::from_secs(now));
    closed_terminal(&system, now - 23 * 3600, false);
    let found = json(&system);
    assert_eq!(
        found["leftovers"],
        serde_json::json!([{"id": "3000-30000", "name": "node qa-session", "closed_at": now - 23 * 3600, "stops_at": now + 3600}]),
        "{found}"
    );
    let out = clean(&system);
    assert!(
        out.contains("node qa-session (from a Rex terminal closed at yesterday 14:46 UTC) stops at 14:46 UTC; `devbox awake keep 3000-30000` keeps it\n"),
        "{out}"
    );
    assert!(killed(&system).is_empty(), "nothing is stopped before its time");

    system.set_now(UNIX_EPOCH + Duration::from_secs(now + 3600));
    let out = clean(&system);
    assert!(
        out.contains("node qa-session stopped (from a Rex terminal closed at yesterday 14:46 UTC)"),
        "{out}"
    );
    assert_eq!(killed(&system)[0], "-TERM 3000");
    let found = json(&system);
    assert_eq!(found["leftovers_stopped"][0]["name"], "node qa-session", "{found}");
}

/// Kept with `devbox awake keep`, or beside an agent at work, a closed terminal's program stays.
#[test]
fn a_kept_leftover_and_one_beside_an_agent_at_work_stay() {
    let system = vm();
    kills(&system);
    let now = 1_000_000;
    system.set_now(UNIX_EPOCH + Duration::from_secs(now));
    closed_terminal(&system, now - 48 * 3600, false);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code =
        devbox_cli::run_on(&system, ["devbox", "awake", "keep", "3000-30000"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    let out = clean(&system);
    assert!(killed(&system).is_empty(), "a kept program stays: {:?}", killed(&system));
    assert!(json(&system).get("leftovers").is_none());
    assert!(
        out.contains("node qa-session (from a Rex terminal closed at 1970-01-10 13:46 UTC) does not stop: you kept it (`devbox awake keep 3000-30000`)\n"),
        "{out}"
    );

    let system = vm();
    kills(&system);
    system.set_now(UNIX_EPOCH + Duration::from_secs(now));
    closed_terminal(&system, now - 48 * 3600, true);
    let out = clean(&system);
    assert!(
        killed(&system).is_empty(),
        "an agent at work stays, and all beside it: {:?}",
        killed(&system)
    );
    assert!(out.contains("node qa-session (from a Rex terminal closed at 1970-01-10 13:46 UTC) does not stop: claude works beside it\n"), "{out}");

    // "0" in the dotfiles: never.
    let system = vm();
    kills(&system);
    system.set_now(UNIX_EPOCH + Duration::from_secs(now));
    closed_terminal(&system, now - 48 * 3600, false);
    system.put(&format!("{HOME}/dotfiles/devbox.toml"), "version = 1\n[idle]\nleftovers = \"0\"\n");
    let _ = clean(&system);
    assert!(killed(&system).is_empty(), "{:?}", killed(&system));
}

/// A program of a closed terminal is that terminal's by its Rex cgroup, also while it still holds
/// the terminal's device: `devbox clean` and `devbox status` in the VM say when it stops, in
/// advance.
#[test]
fn a_leftover_that_still_holds_its_terminal_is_shown_with_when_it_stops() {
    let system = vm();
    kills(&system);
    let now = 1_000_000;
    system.set_now(UNIX_EPOCH + Duration::from_secs(now));
    closed_terminal(&system, now - 3600, false);
    // It still has the closed terminal's pts/7, in a group of its own in the background.
    let terminal = format!("terminal-{CLOSED}");
    in_rex(
        &system,
        &terminal,
        3000,
        &["node", "qa-session"],
        "node",
        1,
        (3000, 3000),
        (pts(7), 2999),
    );
    let out = clean(&system);
    assert!(
        out.contains(
            "node qa-session (from a Rex terminal closed at 12:46 UTC) stops at tomorrow 12:46 UTC"
        ),
        "{out}"
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(&system, ["devbox", "status"], &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("  leftover      node qa-session (from a Rex terminal closed at 12:46 UTC) stops at tomorrow 12:46 UTC"), "{out}");
}

/// A recorded Codex 0.177 process tree: the interface on pts/5, and its app-server daemon
/// with a `pid-update-loop` and a `codex-code-mode-host`, children of the user's service manager
/// with no terminal, in the terminal's cgroup. Its hooks run from the daemon.
fn codex_0_177(system: &FakeSystem) {
    process(system, 867, "systemd", 867, 0, -1);
    rex_shell(system, 5, 1450, 1500);
    in_rex(
        system,
        "terminal-5",
        1500,
        &["/home/dev/.local/bin/codex"],
        "codex",
        1450,
        (1500, 1450),
        (pts(5), 1500),
    );
    in_rex(
        system,
        "terminal-5",
        1400,
        &["codex", "app-server", "--listen", "unix://", "--managed-daemon"],
        "codex",
        867,
        (1400, 1400),
        (0, -1),
    );
    in_rex(
        system,
        "terminal-5",
        1410,
        &["codex", "app-server", "daemon", "pid-update-loop"],
        "codex",
        867,
        (1410, 1410),
        (0, -1),
    );
    in_rex(
        system,
        "terminal-5",
        1420,
        &["codex-code-mode-host"],
        "codex-code-mode",
        1400,
        (1400, 1400),
        (0, -1),
    );
    system.set_now(UNIX_EPOCH + Duration::from_secs(1_000_000));
}

/// Codex's hook, run by its daemon (pid 1400).
fn codex_hook(system: &FakeSystem, what: &str) {
    in_rex(system, "terminal-5", 1470, &["sh", "-c", "devbox"], "sh", 1400, (1400, 1400), (0, -1));
    in_rex(system, "terminal-5", 1480, &["devbox"], "devbox", 1470, (1400, 1400), (0, -1));
    let _ = system.remove_file(Path::new("/proc/self"));
    system.symlink(Path::new("1480"), Path::new("/proc/self")).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(
        system,
        ["devbox", "session", "hook", "codex", what],
        &mut out,
        &mut err,
    );
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    for pid in [1470, 1480] {
        ended(system, pid);
    }
    let _ = system.remove_file(Path::new("/proc/self"));
}

/// Codex 0.177's daemon does not keep the VM awake. The interface, the daemon and its
/// `pid-update-loop` are not three Codex agents, the hook's "waiting" is not the daemon's alone,
/// and the `pid-update-loop`, which has no terminal, is not judged by pts/5's output. One Codex
/// is one entry; its word wins; a process with no terminal is never judged by a terminal's
/// output; and the daemon left after Codex ends keeps nothing awake.
#[test]
fn codexs_daemon_is_part_of_codex_and_never_keeps_the_vm_awake_by_itself() {
    let system = vm();
    codex_0_177(&system);
    for pid in [1400, 1410, 1500] {
        wrote(&system, pid, 0);
    }
    let _ = busy_at(&system, 3600);
    system.put("/proc/uptime", "3610.00 1.00\n");
    codex_hook(&system, "waiting");
    // The daemon's loop writes to its sockets on and on; the interface redraws.
    for (at, bytes) in [(3640, 160_000), (3670, 318_000)] {
        wrote(&system, 1410, bytes);
        wrote(&system, 1400, bytes);
        wrote(&system, 1500, bytes / 10);
        let found = busy_at(&system, at);
        let agents: Vec<&Value> =
            found["programs"].as_array().unwrap().iter().filter(|p| p["agent"] == true).collect();
        assert_eq!(agents.len(), 1, "one Codex: {found}");
        let codex = agents[0];
        assert_eq!(codex["pid"], 1500, "the one on the terminal: {found}");
        assert_eq!(codex["terminal"], "pts/5", "{found}");
        assert_eq!(codex["processes"], 4, "its daemon and helpers are under it: {found}");
        assert_eq!(codex["state"], "waiting", "{found}");
        assert_eq!(codex["why"], "Codex says it waits for you");
        assert_eq!(found["busy"], false, "{found}");
        assert_eq!(found["programs"].as_array().unwrap().len(), 1, "{found}");
    }

    // Codex is quit; its daemon stays on.
    ended(&system, 1500);
    let found = busy_at(&system, 3700);
    assert_eq!(found["busy"], false, "{found}");
    let programs = found["programs"].as_array().unwrap();
    assert!(programs.iter().all(|p| p["agent"] == false && p["keeps_awake"] == false), "{found}");
    assert!(
        programs.iter().any(|p| p["why"]
            == "Codex's daemon, left after it ended: it does not keep the devbox awake"),
        "{found}"
    );
}

/// "Nothing keeps the VM awake: idle for 0s" alone, while the user types, does not say when the
/// VM sleeps. The gateway says when (`busy --sleeps-at`, with its floor after a wake), and `awake`
/// and `status` in the VM say it as the host's `status` does, in local time.
#[test]
fn awake_says_when_the_vm_sleeps_as_the_gateway_said() {
    let system = vm();
    terminal(&system, 0, 1000, None);
    system.set_now(UNIX_EPOCH + Duration::from_secs(1_790_000_000));
    let at = 1_790_000_000 + 5 * 60;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["devbox", "busy", "--json", "--idle-secs", "300", "--sleeps-at", &at.to_string()];
    assert_eq!(devbox_cli::run_on(&system, args, &mut out, &mut err), ExitCode::SUCCESS);
    let (_, said) = awake(&system, &[]);
    assert_eq!(
        said,
        "Nothing keeps the devbox awake: it sleeps at 14:18 UTC (in 5m), unless you type, an agent works or a program runs\n"
    );
    // Without a word from the gateway (sleep is off, or a gateway that does not say): how long
    // it is idle.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        devbox_cli::run_on(&system, ["devbox", "busy", "--json"], &mut out, &mut err),
        ExitCode::SUCCESS
    );
    let (_, said) = awake(&system, &[]);
    assert!(said.starts_with("Nothing keeps the devbox awake: idle for "), "{said}");
}

/// A closed terminal's container is named: `clean`, `status` and `awake`
/// name it with the program it goes with, when the terminal closed and when it stops, and the keep
/// command. `clean` asks nothing about it: it stops after its day, by itself.
#[test]
fn a_closed_terminals_container_is_named_and_stops_only_after_its_day() {
    let system = vm();
    kills(&system);
    let now = 1_000_000;
    system.set_now(UNIX_EPOCH + Duration::from_secs(now));
    closed_terminal(&system, now - 3600, false);
    system.program("docker", |command: &devbox_core::system::Command| {
        let label = format!("label=devbox.session={CLOSED}");
        command.args.contains(&label).then(|| devbox_core::system::Output {
            code: Some(0),
            stdout: b"atlas-db-1\n".to_vec(),
            ..devbox_core::system::Output::default()
        })
    });
    let said = "node qa-session and its container atlas-db-1 (from a Rex terminal closed at 12:46 UTC) stops at tomorrow 12:46 UTC; `devbox awake keep 3000-30000` keeps it";
    let out = clean(&system);
    assert!(out.contains(said), "{out}");
    // What still runs is named once, by the line above.
    assert!(!out.contains("devbox awake names it"), "{out}");
    let (_, out) = awake(&system, &[]);
    assert!(out.contains(&format!("Left by closed terminals:\n  {said}\n")), "{out}");

    // Nothing is offered to stop now, and nothing was stopped before its day is over.
    assert!(killed(&system).is_empty(), "{:?}", killed(&system));
}

/// An agent without hooks that an idle client's reads never keep at work: 1.2 KB a look, and a
/// refresh of 200 KB every fourth, as an idle Codex 0.178 reads.
#[test]
fn an_idle_clients_reads_never_keep_an_agent_without_hooks_at_work() {
    let system = vm();
    agent(&system, &[], &[]);
    let mut read = 1000;
    io(&system, 1100, read, 0);
    let _ = busy_at(&system, 3600);
    let mut found = Value::Null;
    for look in 1..=40 {
        read += if look % 4 == 0 { 200_000 } else { 1_200 };
        io(&system, 1100, read, 0);
        found = busy_at(&system, 3600 + look * 30);
        let why = found["programs"][0]["why"].as_str().unwrap_or_default().to_owned();
        assert!(!why.contains("model's stream"), "look {look}: {found}");
    }
    assert_eq!(found["programs"][0]["state"], "waiting", "{found}");
    assert_eq!(found["busy"], false, "{found}");
}

/// A recorded Codex 0.178 process tree: one `app-server` daemon (pid 3489993) serves every Codex
/// session. Its `pid-update-loop` (3482323) is a child of the user's service manager (867), and
/// both were started at 00:55 from a terminal long closed, before the Codex on pts/4 (3518934,
/// 02:21). The hooks run from the daemon.
fn codex_0_178(system: &FakeSystem) {
    process(system, 867, "systemd", 867, 0, -1);
    in_rex(
        system,
        "terminal-1",
        3_482_323,
        &["codex", "app-server", "daemon", "pid-update-loop"],
        "codex",
        867,
        (3_482_323, 3_482_323),
        (0, -1),
    );
    in_rex(
        system,
        "terminal-1",
        3_489_993,
        &["codex", "app-server", "--listen", "unix://", "--managed-daemon"],
        "codex",
        867,
        (3_489_993, 3_489_993),
        (0, -1),
    );
    codex_on(system, 4, 3_518_900, 3_518_934, "/home/dev/code/moi");
    system.set_now(UNIX_EPOCH + Duration::from_secs(1_000_000));
}

/// A Codex on `pts/<n>`, in `cwd`, under a Rex shell.
fn codex_on(system: &FakeSystem, n: u32, shell: u32, pid: u32, cwd: &str) {
    rex_shell(system, n, shell, pid);
    let terminal = format!("terminal-{n}");
    let codex = "/home/dev/.npm-global/lib/node_modules/@openai/codex/vendor/x86_64-unknown-linux-musl/codex/codex";
    in_rex(
        system,
        &terminal,
        pid,
        &[codex],
        "codex",
        shell,
        (pid, shell),
        (pts(n), i64::from(pid)),
    );
    let link = format!("/proc/{pid}/cwd");
    system.remove_file(Path::new(&link)).unwrap();
    system.symlink(Path::new(cwd), Path::new(&link)).unwrap();
}

/// Codex's hook, run by its daemon (pid 3489993), for the session `session` in `cwd`.
fn daemon_hook(system: &FakeSystem, what: &str, session: &str, cwd: &str) {
    in_rex(
        system,
        "terminal-1",
        3_490_001,
        &["sh", "-c", "devbox"],
        "sh",
        3_489_993,
        (3_489_993, 3_489_993),
        (0, -1),
    );
    in_rex(
        system,
        "terminal-1",
        3_490_002,
        &["devbox"],
        "devbox",
        3_490_001,
        (3_489_993, 3_489_993),
        (0, -1),
    );
    let _ = system.remove_file(Path::new("/proc/self"));
    system.symlink(Path::new("3490002"), Path::new("/proc/self")).unwrap();
    system.set_stdin(
        serde_json::json!({"session_id": session, "cwd": cwd, "hook_event_name": "Stop"})
            .to_string(),
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(
        system,
        ["devbox", "session", "hook", "codex", what],
        &mut out,
        &mut err,
    );
    assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
    for pid in [3_490_001, 3_490_002] {
        ended(system, pid);
    }
    let _ = system.remove_file(Path::new("/proc/self"));
}

/// An idle Codex is not "at work: it receives its model's stream" for ever. Its daemon, which is
/// no terminal's, writes "waiting" under its own pid, which no Codex on a terminal has, and an
/// idle Codex reads 1.2 KB a look, and 200 KB now and then. So the daemon's word is the only
/// Codex session's, reads with hooks are never work, and the VM sleeps.
#[test]
fn an_idle_codex_whose_daemon_says_it_waits_lets_the_vm_sleep() {
    let system = vm();
    codex_0_178(&system);
    let mut read = 1_000;
    for pid in [3_518_934, 3_489_993] {
        io(&system, pid, read, 0);
    }
    let _ = busy_at(&system, 3600);
    system.put("/proc/uptime", "3610.00 1.00\n");
    daemon_hook(&system, "waiting", "019b2a6e-FAKE-7a51-9c3e-5e0d2f4b8a10", "/home/dev/code/moi");
    for look in 1..=12 {
        read += if look % 4 == 0 { 206_000 } else { 1_200 };
        io(&system, 3_518_934, read, 0);
        let found = busy_at(&system, 3610 + look * 30);
        let codex: Vec<&Value> =
            found["programs"].as_array().unwrap().iter().filter(|p| p["agent"] == true).collect();
        assert_eq!(codex.len(), 1, "one Codex: {found}");
        assert_eq!(codex[0]["pid"], 3_518_934, "{found}");
        assert_eq!(codex[0]["state"], "waiting", "look {look}: {found}");
        assert_eq!(codex[0]["why"], "Codex says it waits for you", "{found}");
        assert_eq!(found["busy"], false, "look {look}: {found}");
    }
    // It works again: the daemon says so, and it is at work until it says it waits.
    daemon_hook(&system, "working", "019b2a6e-FAKE-7a51-9c3e-5e0d2f4b8a10", "/home/dev/code/moi");
    let found = busy_at(&system, 4000);
    assert_eq!(found["busy"], true, "{found}");
}

/// With two Codex sessions, one daemon runs the hooks of both; each session's
/// word goes to the Codex that runs where it said, never to the other.
#[test]
fn two_codex_sessions_each_get_their_own_word() {
    let system = vm();
    codex_0_178(&system);
    codex_on(&system, 6, 3_600_100, 3_600_134, "/home/dev/code/feed");
    let _ = busy_at(&system, 3600);
    system.put("/proc/uptime", "3610.00 1.00\n");
    daemon_hook(&system, "working", "019b2a6e-FAKE-0000-0000-00000000000a", "/home/dev/code/moi");
    daemon_hook(&system, "waiting", "019b2a6e-FAKE-0000-0000-00000000000b", "/home/dev/code/feed");
    let said = format!("{HOME}/.local/state/devbox/agents-said");
    assert_eq!(system.read_dir(Path::new(&said)).unwrap().len(), 2, "a file a session");
    let found = busy_at(&system, 3640);
    let state =
        |pid: u32| {
            found["programs"].as_array().unwrap().iter().find(|p| p["pid"] == pid).map_or_else(
                || panic!("no {pid}: {found}"),
                |p| (p["state"].clone(), p["why"].clone()),
            )
        };
    assert_eq!(state(3_518_934).0, "working", "{found}");
    assert_eq!(
        state(3_600_134),
        (serde_json::json!("waiting"), serde_json::json!("Codex says it waits for you")),
        "{found}"
    );
}

/// Runs `devbox` with `args` and `stdin`, and returns its exit code, output and errors.
fn devbox(system: &FakeSystem, args: &[&str], stdin: &str) -> (ExitCode, String, String) {
    system.set_stdin(stdin);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(system, args.iter().copied(), &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// While the gateway saves the VM's memory, which cannot be stopped, an agent's turn waits in
/// its hook, saying so, until the VM is awake again, and then goes on: a turn that runs into the
/// freeze breaks. The wake's first `devbox busy` takes the step away, which is what ends the
/// wait.
#[test]
fn an_agents_hook_waits_while_the_memory_is_saved_and_goes_on_after_the_wake() {
    use std::sync::atomic::{AtomicU32, Ordering};
    const NOW: u64 = 1_790_000_000;
    let system = vm();
    agent(&system, &[], &[]);
    in_rex(&system, "terminal-2", 1170, &["sh", "-c", "devbox"], "sh", 1100, (1100, 1000), (0, -1));
    in_rex(&system, "terminal-2", 1180, &["devbox"], "devbox", 1170, (1100, 1000), (0, -1));
    system.symlink(Path::new("1180"), Path::new("/proc/self")).unwrap();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));

    // No save: the hook says nothing and does not wait.
    let (code, out, err) =
        devbox(&system, &["devbox", "session", "hook", "claude", "working"], "{}");
    assert_eq!((code, out.as_str(), err.as_str()), (ExitCode::SUCCESS, "", ""));
    assert_eq!(system.now(), UNIX_EPOCH + Duration::from_secs(NOW), "it waited");

    // The gateway says the save began, as it tells the terminals; it took 90 s the last time.
    let (code, ..) = devbox(
        &system,
        &["devbox", "nudge", "--tell", "--sleeping", "saving:0:90000"],
        "devbox is saving its memory, then sleeps (about 1m 30s): its terminals stop then; ssh devbox or the editor wakes it\n",
    );
    assert_eq!(code, ExitCode::SUCCESS);
    // The VM freezes and is restored; five seconds of its own time later the wake's first look
    // (`devbox busy`, without a step) has taken the step away.
    let waited = std::sync::Arc::new(AtomicU32::new(0));
    {
        let waited = std::sync::Arc::clone(&waited);
        system.meanwhile(move |system| {
            if waited.fetch_add(1, Ordering::SeqCst) == 4 {
                let mut out = Vec::new();
                let _ = devbox_cli::run_on(
                    system,
                    ["devbox", "busy", "--json"],
                    &mut out,
                    &mut Vec::new(),
                );
            }
        });
    }
    // An agent that says it waits for its user does not wait for the save.
    let (code, _, err) = devbox(&system, &["devbox", "session", "hook", "claude", "waiting"], "{}");
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert_eq!(waited.load(Ordering::SeqCst), 0, "a waiting agent's hook waited");

    let (code, out, err) =
        devbox(&system, &["devbox", "session", "hook", "claude", "working"], "{}");
    assert_eq!(code, ExitCode::SUCCESS, "{err}");
    assert_eq!(out, "", "a hook's output is the agent's context");
    assert_eq!(
        err,
        "devbox is saving its memory, then sleeps (about 1m 30s): this turn waits until it's awake again\n"
    );
    assert_eq!(
        waited.load(Ordering::SeqCst),
        5,
        "it went on as soon as the devbox was awake again"
    );
    assert_eq!(system.now(), UNIX_EPOCH + Duration::from_secs(NOW + 5));

    // And it never holds a turn for ever: a step nobody takes away ends with the hooks' limit.
    let (code, ..) =
        devbox(&system, &["devbox", "nudge", "--tell", "--sleeping", "saving:0:90000"], "x\n");
    assert_eq!(code, ExitCode::SUCCESS);
    let began = system.now();
    let (code, ..) = devbox(&system, &["devbox", "session", "hook", "claude", "working"], "{}");
    assert_eq!(code, ExitCode::SUCCESS);
    let held = system.now().duration_since(began).unwrap().as_secs();
    assert!(
        (devbox_core::agents::SAVE_WAIT_SECS - 60..=devbox_core::agents::SAVE_WAIT_SECS)
            .contains(&held),
        "held {held}s"
    );
}

/// A shell that draws notices, as its hook writes it down: the process and when it started.
fn draws(system: &FakeSystem, pid: u32) {
    system.put(&format!("{HOME}/.local/state/devbox/shells/{pid}"), "100 -\n");
}

/// A notice written into a pseudo-terminal lands wherever the program in front has its cursor:
/// in an agent's input box, in the editor's terminal panel, after a shell's prompt. So nothing
/// is written into a terminal. `devbox nudge --tell` writes the
/// notice down and signals the shells that draw notices and are in front of their terminal, and
/// no other process: not a shell with a program in front of it, not one of the editor's, not
/// what has a shell's old process id. It counts the shells that say they drew it.
#[test]
fn a_notice_goes_to_the_shells_at_their_prompt_and_is_written_into_no_terminal() {
    const NOW: u64 = 1_790_000_000;
    let system = vm();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    let state = format!("{HOME}/.local/state/devbox");
    // pts/0: a shell at its prompt. pts/3: claude in front of its shell. pts/4: a shell at its
    // prompt in the editor. pts/6: a shell at its prompt that draws, and one that does not.
    terminal(&system, 0, 1000, None);
    terminal(&system, 3, 1100, Some((1150, "claude")));
    terminal(&system, 4, 1200, None);
    system.put(
        "/proc/1200/cgroup",
        "0::/system.slice/system-code\\x2dserver.slice/code-server@dev.service\n",
    );
    terminal(&system, 6, 1300, None);
    terminal(&system, 7, 1400, None);
    for pid in [1000, 1100, 1200, 1300] {
        draws(&system, pid);
    }
    // A shell that is gone, and one whose process id is another program's by now.
    draws(&system, 1500);
    process(&system, 1600, "vim", 1600, pts(8), 1600);
    system.put(&format!("{state}/shells/1600"), "55 -\n");
    for pty in ["0", "3", "4", "6", "7", "8"] {
        system.put(&format!("/dev/pts/{pty}"), "");
    }
    // Only the two shells at their prompt outside the editor are signalled, and they say nothing.
    system.program("kill", |command| {
        assert_eq!(command.args, ["-WINCH", "1000", "1300"], "{command:?}");
        Some(Output { code: Some(0), ..Output::default() })
    });
    let warning = "devbox goes to sleep in 60s (idle 5m): press any key to keep it awake";
    // What the gateway sends is text: nothing in it moves a cursor or sets a title.
    let said = format!("{warning}\x1b]0;x\x07\x1b[2J\n");
    let (code, out, err) =
        devbox(&system, &["devbox", "nudge", "--tell", "--warning", "60"], &said);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert_eq!(out, "{\"told\":0,\"v\":1}\n", "no shell said that it drew it");
    let notice = system.text(&format!("{state}/notice")).expect("the notice is written down");
    let (header, rest) = notice.split_once('\n').unwrap();
    let fields: Vec<&str> = header.split('\t').collect();
    let columns = (warning.len() + "]0;x[2J".len()).to_string();
    assert_eq!(fields[1..], ["60", "warning", &(NOW + 90).to_string(), &columns], "{header}");
    assert_eq!(rest, format!("{warning}]0;x[2J\nend\n"));
    // Nothing was written into any terminal.
    for pty in ["0", "3", "4", "6", "7", "8"] {
        assert_eq!(system.text(&format!("/dev/pts/{pty}")).as_deref(), Some(""), "pts/{pty}");
    }
    // What is not a shell of ours any more is forgotten.
    for gone in ["1500", "1600"] {
        assert_eq!(system.text(&format!("{state}/shells/{gone}")), None, "shells/{gone}");
    }

    // A shell that drew the notice before has not drawn the next one: it is not counted for it.
    system.put(&format!("{state}/shells/1000"), format!("100 {}\n", fields[0]));
    let (_, out, _) = devbox(&system, &["devbox", "nudge", "--tell"], "devbox was kept awake: x");
    assert_eq!(out, "{\"told\":0,\"v\":1}\n", "the notice before is not this one");
    let kept = system.text(&format!("{state}/notice")).unwrap();
    assert!(
        kept.contains("\t0\tline\t") && kept.ends_with("\ndevbox was kept awake: x\nend\n"),
        "{kept}"
    );

    // One more within the same tick of the clock is still another notice: a shell draws an id
    // once, and would take it for drawn.
    let mut ids = vec![fields[0].to_owned(), kept.split('\t').next().unwrap().to_owned()];
    for text in ["one more", "and one more"] {
        let (code, _, _) = devbox(&system, &["devbox", "nudge", "--tell"], text);
        assert_eq!(code, ExitCode::SUCCESS);
        let notice = system.text(&format!("{state}/notice")).unwrap();
        ids.push(notice.split('\t').next().unwrap().to_owned());
    }
    let kept = system.text(&format!("{state}/notice")).unwrap();
    let different: std::collections::BTreeSet<&String> = ids.iter().collect();
    assert_eq!(different.len(), 4, "{ids:?}");

    // Nothing to say is nothing written, and nobody is signalled.
    system.program("kill", |command| panic!("signalled for nothing: {command:?}"));
    let (_, out, _) = devbox(&system, &["devbox", "nudge", "--tell"], "\n");
    assert_eq!(out, "{\"told\":0,\"v\":1}\n");
    assert_eq!(system.text(&format!("{state}/notice")), Some(kept));
}

/// The count is the shells that drew the notice: a shell that answers the signal by saying so
/// (as the hook does, in its file) is counted as soon as it has.
#[test]
fn the_shells_that_say_they_drew_a_notice_are_counted() {
    let system = vm();
    let state = format!("{HOME}/.local/state/devbox");
    terminal(&system, 0, 1000, None);
    terminal(&system, 6, 1300, None);
    draws(&system, 1000);
    draws(&system, 1300);
    let signals = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<String>>::new()));
    {
        let signals = std::sync::Arc::clone(&signals);
        system.program("kill", move |command| {
            signals.lock().unwrap().push(command.args.clone());
            Some(Output { code: Some(0), ..Output::default() })
        });
    }
    // pts/0's shell draws at the first signal; pts/6's only when it is signalled again.
    {
        let (state, signals) = (state.clone(), std::sync::Arc::clone(&signals));
        system.meanwhile(move |system| {
            let Some(notice) = system.text(&format!("{state}/notice")) else { return };
            let id = notice.split('\t').next().unwrap().to_owned();
            let sent = signals.lock().unwrap().len();
            if sent >= 1 {
                system.put(&format!("{state}/shells/1000"), format!("100 {id}\n"));
            }
            if sent >= 2 {
                system.put(&format!("{state}/shells/1300"), format!("100 {id}\n"));
            }
        });
    }
    let began = system.now();
    let (code, out, err) =
        devbox(&system, &["devbox", "nudge", "--tell"], "devbox was kept awake: x\n");
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""));
    assert_eq!(out, "{\"told\":2,\"v\":1}\n");
    let signals = signals.lock().unwrap().clone();
    assert_eq!(signals, [vec!["-WINCH", "1000", "1300"], vec!["-WINCH", "1300"]], "{signals:?}");
    assert!(
        system.now().duration_since(began).unwrap() < Duration::from_secs(1),
        "never waited for"
    );
}

/// A warning's seconds are counted down where the line is: while the gateway's wait runs in the
/// VM, the notice is written again when its second has changed, with the same id, and the shells
/// at their prompt are signalled; whatever the gateway says next ends the countdown.
#[test]
fn a_warnings_seconds_are_counted_down_by_the_gateways_wait() {
    const NOW: u64 = 1_790_000_000;
    let system = vm();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    let state = format!("{HOME}/.local/state/devbox");
    terminal(&system, 0, 1000, None);
    draws(&system, 1000);
    system.program("kill", |_| Some(Output { code: Some(0), ..Output::default() }));
    let warning = "devbox goes to sleep in 60s (idle 5m): press any key to keep it awake";
    let (code, ..) = devbox(&system, &["devbox", "nudge", "--tell", "--warning", "60"], warning);
    assert_eq!(code, ExitCode::SUCCESS);
    let first = system.text(&format!("{state}/notice")).unwrap();
    let id = first.split('\t').next().unwrap().to_owned();
    let at = system.now().duration_since(UNIX_EPOCH).unwrap().as_secs();

    let (_, out, _) = devbox(&system, &["devbox", "nudge", "--wait", "3"], "");
    assert_eq!(out, "quiet\n");
    let left = 60 - (system.now().duration_since(UNIX_EPOCH).unwrap().as_secs() - NOW);
    assert!(left < 60 - (at - NOW), "the wait took time: {left}");
    let counted = system.text(&format!("{state}/notice")).unwrap();
    let line = format!("devbox goes to sleep in {left}s (idle 5m): press any key to keep it awake");
    assert_eq!(
        counted,
        format!("{id}\t{left}\twarning\t{}\t{}\n{line}\nend\n", NOW + 90, line.chars().count()),
        "the same notice, with the seconds left"
    );
    assert!(
        system.ran().iter().filter(|c| c.program == "kill" && c.args == ["-WINCH", "1000"]).count()
            >= 3,
        "the shell is signalled at each second: {:?}",
        system.ran()
    );

    // Kept awake: the countdown is over, and a wait after it writes nothing.
    let (code, ..) = devbox(&system, &["devbox", "nudge", "--tell"], "devbox was kept awake: x");
    assert_eq!(code, ExitCode::SUCCESS);
    let kept = system.text(&format!("{state}/notice")).unwrap();
    let (_, out, _) = devbox(&system, &["devbox", "nudge", "--wait", "3"], "");
    assert_eq!(out, "quiet\n");
    assert_eq!(system.text(&format!("{state}/notice")), Some(kept));
}

/// Once the warning's time is over, until the gateway's last look begins, the line says "now",
/// not "in 0s"; a key keeps the devbox awake then as before.
#[test]
fn a_warning_that_is_due_says_now() {
    const NOW: u64 = 1_790_000_000;
    let system = vm();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    let state = format!("{HOME}/.local/state/devbox");
    let warning = "devbox goes to sleep in 60s (idle 5m): press any key to keep it awake";
    let (code, ..) = devbox(&system, &["devbox", "nudge", "--tell", "--warning", "60"], warning);
    assert_eq!(code, ExitCode::SUCCESS);
    for late in [60, 72] {
        system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + late));
        let _ = devbox(&system, &["devbox", "nudge", "--wait", "1"], "");
        let notice = system.text(&format!("{state}/notice")).unwrap();
        assert_eq!(
            notice.lines().nth(1),
            Some("devbox goes to sleep now (idle 5m): press any key to keep it awake"),
            "{notice}"
        );
    }
}

/// The devbox runs until its save ends, and the gateway looks at it every few seconds meanwhile:
/// at each look the line of the save says how long it has left, in place, and past the last
/// save's length that it is a few more seconds. The wake's first look, without a step, leaves
/// the line to the notice that it is awake again.
#[test]
fn the_time_a_save_has_left_is_counted_down_at_the_gateways_looks() {
    const NOW: u64 = 1_790_000_000;
    const ENDS: &str = "its terminals stop then; ssh devbox or the editor wakes it";
    let system = vm();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    let state = format!("{HOME}/.local/state/devbox");
    terminal(&system, 0, 1000, None);
    draws(&system, 1000);
    system.program("kill", |_| Some(Output { code: Some(0), ..Output::default() }));
    // The gateway's words are a second older than what the clock says by now: the time is found
    // by where it stands in the line.
    let said = format!("devbox is saving its memory, then sleeps (about 1m 14s): {ENDS}\n");
    let (code, ..) = devbox(
        &system,
        &["devbox", "nudge", "--tell", "--sleeping", "saving:0:73000:73000"],
        &said,
    );
    assert_eq!(code, ExitCode::SUCCESS);
    let first = system.text(&format!("{state}/notice")).unwrap();
    let id = first.split('\t').next().unwrap().to_owned();
    assert_eq!(first.lines().nth(1), Some(said.trim_end()), "{first}");
    let kills = || system.ran().iter().filter(|c| c.program == "kill").count();

    for (after, left) in [(5, "about 1m 08s"), (30, "about 43s"), (80, "a few more seconds")] {
        let before = kills();
        system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + after));
        let step = format!("saving:{}:73000:73000", after * 1000);
        let _ = devbox(&system, &["devbox", "busy", "--json", "--sleeping", &step], "");
        let notice = system.text(&format!("{state}/notice")).unwrap();
        assert_eq!(notice.split('\t').next(), Some(id.as_str()), "the same notice: {notice}");
        assert_eq!(
            notice.lines().nth(1),
            Some(format!("devbox is saving its memory, then sleeps ({left}): {ENDS}").as_str())
        );
        assert_eq!(kills(), before + 1, "the shell draws it once at {after}s");
    }
    let last = system.text(&format!("{state}/notice"));
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + 90));
    let _ = devbox(&system, &["devbox", "busy", "--json"], "");
    assert_eq!(system.text(&format!("{state}/notice")), last, "no save: nothing is counted");
}

/// Rex's connection has no pty at the gateway, so a key in a Rex tab during the warning would
/// be counted only at the gateway's next byte count, which can be seconds before the sleep.
/// So the VM says it: the warning is kept (`nudge --tell --warning`), a key in any terminal of
/// the user since (the input time of one where a shell waits at its prompt, which printing never
/// moves) answers the gateway's wait at once, and `devbox busy` names the terminal and whose it
/// is. Any other notice ends the warning.
#[test]
fn a_key_in_a_terminal_during_the_warning_pokes_the_gateway_and_is_named() {
    const NOW: u64 = 1_790_000_000;
    let system = vm();
    system.create_dir_all(Path::new(HOME), 0o755).unwrap();
    system.set_owner(Path::new(HOME), 1000, 1000).unwrap();
    // A Rex terminal and another one, each with a shell at its prompt; and a third with a
    // program in front of its shell.
    rex_shell(&system, 2, 1000, 1000);
    terminal(&system, 4, 1300, None);
    terminal(&system, 5, 1400, Some((1450, "less")));
    for (pty, uid) in [("2", 1000), ("4", 1000), ("5", 1000), ("9", 0)] {
        system.put(&format!("/dev/pts/{pty}"), "");
        system.set_owner(Path::new(&format!("/dev/pts/{pty}")), uid, 5).unwrap();
    }
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    // When something was last typed in each terminal, as `stat -c '%X %n'` says it.
    let typed_at = std::sync::Arc::new(std::sync::Mutex::new((NOW - 600, NOW - 9)));
    {
        let typed_at = std::sync::Arc::clone(&typed_at);
        system.program("stat", move |command| {
            let (rex, other) = *typed_at.lock().unwrap();
            assert_eq!(command.args[..2], ["-c", "%X %n"], "{command:?}");
            assert_eq!(
                command.args[2..],
                ["/dev/pts/2", "/dev/pts/4", "/dev/pts/5"],
                "the user's terminals"
            );
            // The third is read from all the time, and later than any: what a terminal answers
            // its program and tells it by itself. No key is taken from an
            // input time where no shell waits at its prompt.
            let program = NOW + 3600;
            let stdout = format!("{rex} /dev/pts/2\n{other} /dev/pts/4\n{program} /dev/pts/5\n")
                .into_bytes();
            Some(devbox_core::system::Output { code: Some(0), stdout, ..Default::default() })
        });
    }
    let state = format!("{HOME}/.local/state/devbox");

    // No warning: nothing is looked at, and `busy` says nothing of typing.
    assert!(busy_at(&system, 3600).get("typed").is_none());
    assert!(system.ran().iter().all(|command| command.program != "stat"));

    let warning = "devbox goes to sleep in 60s (idle 5m): press any key to keep it awake";
    let (code, ..) = devbox(&system, &["devbox", "nudge", "--tell", "--warning", "60"], warning);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(system.text(&format!("{state}/warned")), Some(format!("{NOW}\t{}\n", NOW + 90)));
    // Nobody types: the wait is quiet, and `busy` says nothing.
    let (_, out, _) = devbox(&system, &["devbox", "nudge", "--wait", "2"], "");
    assert_eq!(out, "quiet\n");
    assert!(busy_at(&system, 3602).get("typed").is_none());

    // A key in the Rex terminal, two seconds on: the gateway's wait answers at once.
    let waited = system.now();
    typed_at.lock().unwrap().0 = NOW + 4;
    let (_, out, _) = devbox(&system, &["devbox", "nudge", "--wait", "300"], "");
    assert!(out.starts_with("nudged "), "{out}");
    assert!(system.now().duration_since(waited).unwrap() <= Duration::from_millis(500), "at once");
    let answer = busy_at(&system, 3604);
    assert_eq!(answer["typed"], serde_json::json!({"terminal": "pts/2", "of": "rex"}));
    // As the gateway's tests read it.
    assert_eq!(
        format!("{answer}\n"),
        devbox_tests::read("tests/fixtures/contracts/busy.typed.json")
    );
    // Once per key: the wait that follows does not answer for the same one.
    let (_, out, _) = devbox(&system, &["devbox", "nudge", "--wait", "1"], "");
    assert_eq!(out, "quiet\n");

    // The gateway says it was kept awake: the warning is over, and so is the typing.
    let (code, ..) = devbox(&system, &["devbox", "nudge", "--tell"], "devbox was kept awake: x");
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(system.text(&format!("{state}/warned")), None);
    assert!(busy_at(&system, 3606).get("typed").is_none());

    // A key up to 8 s before the warning counts (the kernel moves the time once in 8 s), in a
    // terminal that is not Rex's; and a warning nobody ended is over after its time.
    let (code, ..) = devbox(&system, &["devbox", "nudge", "--tell", "--warning", "60"], warning);
    assert_eq!(code, ExitCode::SUCCESS);
    *typed_at.lock().unwrap() =
        (NOW - 600, system.now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 7);
    assert_eq!(
        busy_at(&system, 3608)["typed"],
        serde_json::json!({"terminal": "pts/4", "of": "terminal"})
    );
    let (code, ..) = devbox(&system, &["devbox", "nudge", "--tell", "--warning", "60"], warning);
    assert_eq!(code, ExitCode::SUCCESS);
    system.set_now(system.now() + Duration::from_secs(91));
    assert!(busy_at(&system, 3700).get("typed").is_none());
}

/// While one `devbox sleep` saves the memory, a second one, in another window, must not ask
/// "This runs in the VM and keeps it awake. Now: devbox on pts/1 … Sleep anyway / Not now":
/// leaving out only the asking process itself is not enough. devbox's own commands that look, ask or wait are
/// never what runs, whoever asks; its commands that do work (a sync typed at a terminal) are.
#[test]
fn devboxs_own_commands_are_never_what_runs() {
    for (words, counts) in [
        (&["sleep"][..], false),
        (&["sleep", "--yes"], false),
        (&["status", "--why"], false),
        (&["awake"], false),
        (&["busy"], false),
        (&["nudge", "--wait", "300"], false),
        (&["session", "hook", "claude", "working"], false),
        (&["sync"], true),
        (&["maintain", "--force"], true),
    ] {
        let system = vm();
        rex_shell(&system, 1, 1000, 1180);
        let argv: Vec<&str> = std::iter::once("devbox").chain(words.iter().copied()).collect();
        in_rex(&system, "terminal-1", 1180, &argv, "devbox", 1000, (1180, 1000), (pts(1), 1180));
        // Whoever asks is another process: the gateway's `devbox busy`, a second `devbox sleep`.
        process(&system, 1190, "devbox", 1190, 0, -1);
        system.symlink(Path::new("1190"), Path::new("/proc/self")).unwrap();
        let found = json(&system);
        assert_eq!(found["busy"], counts, "devbox {words:?}: {found}");
        assert_eq!(names(&found).is_empty(), !counts, "devbox {words:?}: {found}");
    }
    // Rex's own server is no terminal's program either.
    let system = vm();
    rex_shell(&system, 1, 1000, 1000);
    assert_eq!(json(&system)["busy"], false);
}

/// A `devbox sleep` typed while a sleep is under way asks nothing and hands the gateway no
/// second request (during the save the gateway asks the VM nothing, so "Asked the gateway, which
/// has not answered in 10 s" would be all it could say): it says the sleep under way, since
/// when and from where it was asked, with its step, and follows it until the VM freezes.
#[test]
fn devbox_sleep_during_a_sleep_asks_nothing_and_follows_the_one_under_way() {
    const NOW: u64 = 1_790_000_000;
    let system = vm();
    system.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    let state = format!("{HOME}/.local/state/devbox");
    // Window 1: `devbox sleep --yes` on pts/1, 42 s ago; the gateway took it.
    rex_shell(&system, 1, 1000, 1180);
    in_rex(
        &system,
        "terminal-1",
        1180,
        &["devbox", "sleep", "--yes"],
        "devbox",
        1000,
        (1180, 1000),
        (pts(1), 1180),
    );
    system.symlink(Path::new("1180"), Path::new("/proc/self")).unwrap();
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW - 42));
    let (code, out, _) = devbox(&system, &["devbox", "sleep", "--yes"], "");
    assert_eq!(code, ExitCode::SUCCESS, "{out}");
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    let asked = system.text(&format!("{state}/nudge"));
    let _ = system.remove_file(Path::new(&format!("{state}/sleep-request.json")));
    // The gateway's last look said the save's step: 12 s of about 90, 42 s into the sleep.
    let (code, ..) = devbox(
        &system,
        &["devbox", "busy", "--json", "--sleeping", "saving:12000:90000:42000"],
        "",
    );
    assert_eq!(code, ExitCode::SUCCESS);

    // Window 2, on pts/2: nobody could answer a question here, and none is asked.
    rex_shell(&system, 2, 2000, 2180);
    in_rex(
        &system,
        "terminal-2",
        2180,
        &["devbox", "sleep"],
        "devbox",
        2000,
        (2180, 2000),
        (pts(2), 2180),
    );
    system.remove_file(Path::new("/proc/self")).unwrap();
    system.symlink(Path::new("2180"), Path::new("/proc/self")).unwrap();
    // The VM freezes two seconds on, and wakes an hour later.
    let looks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    system.meanwhile(move |system| {
        if looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 10 {
            system.set_now(system.now() + Duration::from_secs(3600));
        }
    });
    let (code, out, err) = devbox(&system, &["devbox", "sleep"], "");
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    let since = devbox_core::zone::Zone::load(&system).clock(i64::try_from(NOW - 42).unwrap());
    assert_eq!(
        out,
        format!(
            "A sleep is under way since {since} (asked from pts/1): saving its memory, 12s of about 1m 30s.\n\
             Asleep once its memory is saved: its terminals stop then; ssh devbox or the editor wakes it.\n\
             Awake again: it slept for 1h 00m.\n"
        )
    );
    assert!(!out.contains("Sleep anyway"), "{out}");
    assert_eq!(system.text(&format!("{state}/sleep-request.json")), None, "a second request");
    assert_eq!(system.text(&format!("{state}/nudge")), asked, "the gateway was poked again");

    // A sleep that ends without the VM asleep (called off: the next look says no step) is said.
    let (code, ..) =
        devbox(&system, &["devbox", "busy", "--json", "--sleeping", "maintenance:3000:0:3000"], "");
    assert_eq!(code, ExitCode::SUCCESS);
    let looks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    system.meanwhile(move |system| {
        if looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 3 {
            let _ = devbox_cli::run_on(
                system,
                ["devbox", "busy", "--json"],
                &mut Vec::new(),
                &mut Vec::new(),
            );
        }
    });
    let (code, out, _) = devbox(&system, &["devbox", "sleep"], "");
    assert_eq!(code, ExitCode::from(1), "{out}");
    assert!(out.starts_with("A sleep is under way since "), "{out}");
    assert!(out.contains(": its maintenance first, 3s so far.\n"), "{out}");
    assert!(
        out.ends_with("The sleep ended and the devbox is awake: `devbox status --why` says what kept it awake.\n"),
        "{out}"
    );
}

/// A terminal of a DevRex session: `devrexd session` with an agent under it, and what it started.
fn devrex_terminal(system: &FakeSystem, n: u32, agent: u32) {
    let terminal = format!("terminal-{n}");
    let (wrapper, tty) = (agent - 1, (pts(n), i64::from(agent - 1)));
    let own = (wrapper, wrapper);
    in_rex(system, &terminal, wrapper, &["devrexd", "session"], "devrexd", 900, own, tty);
    in_rex(system, &terminal, agent, &["claude", "--model"], "claude", wrapper, own, tty);
}

fn devrexd_says(system: &FakeSystem, pid: u32, state: &str) {
    system.put(
        &format!("{HOME}/.local/state/devbox/devrexd.json"),
        format!(
            r#"{{"pid":{pid},"problems":["docs are not backed up: no network"],"sessions":[{{"agent":"cc","state":"{state}","terminal":"3","title":"Fix it","uptime":3000}}]}}"#
        ),
    );
}

/// devrexd follows DevRex's agents, so its word is what keeps the devbox awake or lets it sleep; its
/// own programs never do, and when it does not run, what the agent does decides.
#[test]
fn an_agent_of_devrex_is_at_work_when_devrexd_says_so() {
    let system = vm();
    process(&system, 700, "devrexd", 700, 0, -1);
    devrex_terminal(&system, 3, 1100);
    devrexd_says(&system, 700, "working");
    let found = json(&system);
    assert_eq!(found["busy"], true);
    assert_eq!(names(&found), ["claude"]);
    let agent = &found["programs"][0];
    assert_eq!((&agent["state"], &agent["pid"]), (&Value::from("working"), &Value::from(1100)));
    assert!(agent["why"].as_str().unwrap().starts_with("DevRex says it is working (since "));
    assert_eq!(found["problems"][0], "docs are not backed up: no network");

    devrexd_says(&system, 700, "waiting");
    let found = json(&system);
    assert_eq!(
        (&found["busy"], &found["programs"][0]["quiet_secs"]),
        (&Value::from(false), &Value::from(600))
    );
    // A server it left running keeps the devbox awake, as anybody's does.
    in_rex(&system, "terminal-3", 1300, &["vite"], "vite", 1100, (1300, 1300), (0, -1));
    let found = json(&system);
    assert_eq!(
        (&found["busy"], &found["programs"][0]["started"][0]),
        (&Value::from(true), &Value::from("vite"))
    );
    ended(&system, 1300);

    // It does not run: its last word says nothing.
    ended(&system, 700);
    let agent = json(&system)["programs"][0].clone();
    assert!(!agent["why"].as_str().unwrap().contains("DevRex"), "{agent}");
}

/// A plain terminal of DevRex's is a shell at its prompt like any other.
#[test]
fn a_plain_terminal_of_devrex_is_idle() {
    let system = vm();
    process(&system, 700, "devrexd", 700, 0, -1);
    let (own, tty) = ((1099, 1099), (pts(4), 1100));
    in_rex(&system, "terminal-4", 1099, &["devrexd", "session"], "devrexd", 900, own, tty);
    in_rex(&system, "terminal-4", 1100, &["-bash"], "bash", 1099, (1100, 1099), tty);
    assert_eq!(json(&system)["busy"], false);
}

/// In a session of DevRex's, devrexd gives a shell its variables and follows the agent: devbox's own
/// hooks say nothing there and write nothing down.
#[test]
fn devboxs_hooks_stay_out_of_devrexs_sessions() {
    let system = vm();
    system.set_env("DEVREX_SESSION", "01a26005-0000-7000-8000-000000000001");
    for words in [&["env"][..], &["hook", "claude", "working"], &["hook", "claude", "end"]] {
        let mut out = Vec::new();
        let args = [&["devbox", "session"], words].concat();
        let code = devbox_cli::run_on(&system, args, &mut out, &mut Vec::new());
        assert_eq!((code, out.as_slice()), (ExitCode::SUCCESS, &b""[..]), "{words:?}");
    }
    let state = format!("{HOME}/.local/state/devbox");
    assert_eq!(system.read_dir(Path::new(&state)).unwrap_or_default(), Vec::<String>::new());
}

/// Without DevRex its commands say so, whatever they were given.
#[test]
fn devrexs_commands_say_that_it_is_not_here() {
    let system = vm();
    for words in [
        &["doc", "new", "--plan", "A plan"][..],
        &["ask", "Which?", "A", "--many"],
        &["show", "a.png"],
    ] {
        let mut err = Vec::new();
        let args = [&["devbox"], words].concat();
        let code = devbox_cli::run_on(&system, args, &mut Vec::new(), &mut err);
        assert_eq!(code, ExitCode::from(2));
        assert_eq!(
            String::from_utf8(err).unwrap(),
            "devbox: DevRex does not run in this devbox yet\n"
        );
    }
}
