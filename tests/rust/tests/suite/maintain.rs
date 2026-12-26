//! `devbox maintain` on a fake VM: apt, code-server's releases, Rex and npm are stand-ins that
//! keep their versions in one place, so a test can make an upgrade break and see it put back.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::fake::FakeSystem;
use devbox_core::system::{Command, Output};
use serde_json::Value;

const HOME: &str = "/home/dev";
const STATE: &str = "/home/dev/.local/state/devbox";
const NOW: u64 = 1_790_000_000;

/// The packages of the pretend VM and how the next upgrade goes.
#[derive(Default)]
struct Vm {
    installed: BTreeMap<&'static str, String>,
    /// What `apt-get upgrade` brings for Rex.
    rex_upgrade: Option<String>,
    /// code-server's latest release.
    latest_code_server: String,
    /// Versions that do not work after a restart.
    broken: Vec<String>,
    npm: BTreeMap<&'static str, String>,
    npm_upgrade: BTreeMap<&'static str, String>,
    root_calls: Vec<String>,
    /// The metrics agent: the version `current` points to, when its unit is there.
    metrics: Option<String>,
    /// The download of the metrics agent fails.
    metrics_offline: bool,
}

#[allow(clippy::unnecessary_wraps)] // what a program handler returns
fn ok(stdout: &str) -> Option<Output> {
    Some(Output { code: Some(0), stdout: stdout.as_bytes().to_vec(), ..Output::default() })
}

#[allow(clippy::unnecessary_wraps)] // what a program handler returns
fn failed(stderr: &str) -> Option<Output> {
    Some(Output { code: Some(1), stderr: stderr.as_bytes().to_vec(), ..Output::default() })
}

fn machine(vm: Vm) -> (FakeSystem, Arc<Mutex<Vm>>) {
    let system = FakeSystem::new();
    system.set_env("HOME", HOME);
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW));
    system.put(
        &format!("{HOME}/.config/code-server/config.yaml"),
        "bind-addr: 0.0.0.0:8080\nauth: password\n",
    );
    maintained_before(&system, &vm);
    quiet(&system);
    let vm = Arc::new(Mutex::new(vm));
    let state = Arc::clone(&vm);
    system.program("dpkg-query", move |c: &Command| {
        let vm = state.lock().unwrap();
        let Some(package) = c.args.get(2) else {
            // every package: `-W -f=${Package} ${Version}\n`
            let lines: Vec<String> =
                vm.installed.iter().map(|(name, v)| format!("{name} {v}")).collect();
            return ok(&(lines.join("\n") + "\n"));
        };
        vm.installed.get(package.as_str()).map_or_else(|| failed("no packages found"), |v| ok(v))
    });
    system.prints("dpkg", "amd64\n");
    let state = Arc::clone(&vm);
    system.program("sudo", move |c: &Command| {
        let mut vm = state.lock().unwrap();
        assert_eq!(
            &c.args[..2],
            ["-n", "/usr/local/sbin/devbox-root"],
            "root only through devbox-root"
        );
        if c.args[2] == "limits" {
            return ok(""); // the caches' step, `devbox clean`'s own business
        }
        vm.root_calls.push(c.args[2..].join(" "));
        match c.args[2].as_str() {
            "upgrade" => {
                if let Some(next) = vm.rex_upgrade.take() {
                    vm.installed.insert("rex", next);
                }
                ok("")
            }
            "code-server-fetch" | "code-server-restart" | "metrics-restart" => ok(""),
            "code-server-install" => {
                vm.installed.insert("code-server", c.args[3].clone());
                ok("")
            }
            "rex-install" => {
                vm.installed.insert("rex", c.args[3].clone());
                ok("")
            }
            "metrics-install" if vm.metrics_offline => {
                failed("devbox-root: curl: (6) Could not resolve host: github.com")
            }
            "metrics-install" | "metrics-use" => {
                vm.metrics = Some(c.args[3].clone());
                ok("")
            }
            other => panic!("devbox-root {other}"),
        }
    });
    let state = Arc::clone(&vm);
    system.program("curl", move |c: &Command| {
        if c.args.iter().any(|a| a == "--config") {
            return None; // a push to the phone, which a test stands in for
        }
        let vm = state.lock().unwrap();
        let url = c.args.last().unwrap();
        if url.contains("api.github.com/repos/coder/code-server") {
            return ok(&format!("{{\"tag_name\": \"v{}\"}}", vm.latest_code_server));
        }
        assert_eq!(url, "http://127.0.0.1:8080/healthz");
        let running = vm.installed.get("code-server").cloned().unwrap_or_default();
        if vm.broken.contains(&running) {
            failed("curl: (7) Failed to connect")
        } else {
            ok("{\"status\":\"alive\"}")
        }
    });
    metrics_agent(&system, &vm);
    let state = Arc::clone(&vm);
    system.program("rex", move |c: &Command| {
        let vm = state.lock().unwrap();
        let running = vm.installed.get("rex").cloned().unwrap_or_default();
        match c.args[1].as_str() {
            "status" if vm.broken.contains(&running) => failed("error: the server does not answer"),
            _ => ok(""),
        }
    });
    npm_agents(&system, &vm);
    let state = Arc::clone(&vm);
    system.program("npm", move |_: &Command| {
        let vm = state.lock().unwrap();
        let deps: serde_json::Map<String, Value> = vm
            .npm
            .iter()
            .map(|(k, v)| ((*k).to_owned(), serde_json::json!({"version": v})))
            .collect();
        ok(&serde_json::json!({"dependencies": deps}).to_string())
    });
    (system, vm)
}

/// What runs in the pretend VM: systemd and Rex's server, no terminal open, nothing at work.
fn quiet(system: &FakeSystem) {
    system.put("/proc/uptime", "3600.25 7000.00\n");
    system.put("/proc/loadavg", "0.10 0.08 0.05 1/180 4321\n");
    system.put("/proc/cpuinfo", "processor\t: 0\nprocessor\t: 1\n");
    process(system, 1, "systemd", "0::/init.scope\n");
    let rex = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service\n";
    process(system, 900, "rex", rex);
}

/// A process of the pretend VM, in the cgroup `cgroup`.
fn process(system: &FakeSystem, pid: u32, comm: &str, cgroup: &str) {
    system.put(
        &format!("/proc/{pid}/stat"),
        format!(
            "{pid} ({comm}) S 1 {pid} {pid} 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 100 1000 100\n"
        ),
    );
    system.put(&format!("/proc/{pid}/cgroup"), cgroup);
}

/// A VM maintained before: what it runs is what was installed.
fn maintained_before(system: &FakeSystem, vm: &Vm) {
    let started: BTreeMap<&str, &String> = vm.installed.iter().map(|(k, v)| (*k, v)).collect();
    let record = format!("{STATE}/{}", devbox_cli::maintain::STARTED);
    system.put(&record, serde_json::to_string(&started).unwrap());
}

/// The staged upgrade of one agent (`upgrade-agent.sh`, which a test of its own runs for real):
/// what it would print.
fn npm_agents(system: &FakeSystem, vm: &Arc<Mutex<Vm>>) {
    let state = Arc::clone(vm);
    system.program("bash", move |c: &Command| {
        if c.args.get(2).map(String::as_str) != Some("upgrade-agent.sh") {
            return None;
        }
        let mut vm = state.lock().unwrap();
        let package = vm.npm.keys().copied().find(|name| *name == c.args[4])?;
        let installed = vm.npm[package].clone();
        match vm.npm_upgrade.remove(package) {
            Some(new) if vm.broken.contains(&new) => {
                ok(&format!("kept {installed} {new} npm: ERR! code EINTEGRITY\n"))
            }
            Some(new) => {
                vm.npm.insert(package, new.clone());
                ok(&format!("upgraded {installed} {new}\n"))
            }
            None => ok(&format!("latest {installed}\n")),
        }
    });
}

/// The metrics agent of the pretend VM: where `current` points, and what it answers.
fn metrics_agent(system: &FakeSystem, vm: &Arc<Mutex<Vm>>) {
    let state = Arc::clone(vm);
    system.program("readlink", move |c: &Command| {
        assert_eq!(c.args, ["/usr/local/lib/devbox-metrics/current"]);
        let vm = state.lock().unwrap();
        vm.metrics.as_ref().filter(|v| !v.is_empty()).map_or_else(|| failed(""), |v| ok(v))
    });
    let state = Arc::clone(vm);
    system.program("bash", move |c: &Command| {
        if c.args.get(2).map(String::as_str) == Some("upgrade-agent.sh") {
            return None;
        }
        assert_eq!(c.args.last().map(String::as_str), Some("45876"), "the agent's banner");
        let vm = state.lock().unwrap();
        let running = vm.metrics.clone().unwrap_or_default();
        if vm.broken.contains(&running) {
            failed("")
        } else {
            ok(&format!("SSH-2.0-beszel_{running}\r"))
        }
    });
}

fn installed(rex: &str, code_server: &str) -> Vm {
    Vm {
        installed: BTreeMap::from([
            ("rex", rex.to_owned()),
            ("code-server", code_server.to_owned()),
        ]),
        latest_code_server: code_server.to_owned(),
        ..Vm::default()
    }
}

fn maintain(system: &FakeSystem, args: &[&str]) -> (ExitCode, Value) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let all: Vec<&str> = ["devbox", "maintain", "--json"].iter().chain(args).copied().collect();
    let code = devbox_cli::run_on(system, all, &mut out, &mut err);
    (
        code,
        serde_json::from_slice(&out)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out))),
    )
}

#[test]
fn upgrades_rex_and_code_server_and_keeps_the_old_code_server_to_go_back_to() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.rex_upgrade = Some("1.0.2".to_owned());
    vm.latest_code_server = "4.105.0".to_owned();
    let (system, state) = machine(vm);
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    assert_eq!(report["ok"], true);
    assert_eq!(report["versions"]["rex"], serde_json::json!({"after": "1.0.2", "before": "1.0.1"}));
    assert_eq!(
        report["versions"]["code-server"],
        serde_json::json!({"after": "4.105.0", "before": "4.104.1"})
    );
    assert_eq!(report["rolled_back"], serde_json::json!([]));
    assert_eq!(
        state.lock().unwrap().root_calls,
        [
            "upgrade",
            "code-server-fetch 4.104.1 amd64",
            "code-server-fetch 4.105.0 amd64",
            "code-server-install 4.105.0 amd64",
            "code-server-restart",
        ]
    );
    // Rex restarted through its own command; the result kept for `devbox status` and the next run.
    let rex: Vec<String> =
        system.ran().iter().filter(|c| c.program == "rex").map(|c| c.args.join(" ")).collect();
    assert!(rex.starts_with(&["server stop".to_owned(), "server start".to_owned()]), "{rex:?}");
    let kept: Value =
        serde_json::from_str(&system.text(&format!("{STATE}/maintain.json")).unwrap()).unwrap();
    assert_eq!(kept, report);
    assert_eq!(kept["finished_at"], NOW);
}

#[test]
fn it_runs_at_most_once_per_period_unless_forced() {
    let (system, state) = machine(installed("1.0.1", "4.104.1"));
    assert_eq!(maintain(&system, &[]).1["ran"], true);
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(report, serde_json::json!({"due": false, "last": NOW, "ran": false, "v": 1}));
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade"], "nothing ran the second time");
    assert_eq!(maintain(&system, &["--force"]).1["ran"], true);
    // A day later it is due again; the dotfiles can make the period longer.
    system.set_now(UNIX_EPOCH + Duration::from_secs(NOW + 86_400));
    system
        .put(&format!("{HOME}/dotfiles/devbox.toml"), "version = 1\n[maintain]\nevery = \"48h\"\n");
    assert_eq!(maintain(&system, &[]).1["ran"], false);
}

#[test]
fn a_code_server_that_does_not_answer_after_the_upgrade_is_put_back() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.latest_code_server = "4.105.0".to_owned();
    vm.broken = vec!["4.105.0".to_owned()];
    let (system, state) = machine(vm);
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::from(1));
    assert_eq!(report["ok"], false);
    assert_eq!(report["rolled_back"], serde_json::json!(["code-server"]));
    assert_eq!(report["versions"]["code-server"]["after"], "4.104.1");
    let calls = state.lock().unwrap().root_calls.clone();
    assert!(
        calls.ends_with(&[
            "code-server-install 4.104.1 amd64".to_owned(),
            "code-server-restart".to_owned()
        ]),
        "{calls:?}"
    );
    let check = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "code-server check")
        .unwrap();
    assert_eq!(check["detail"], "the new version did not answer; back to 4.104.1");
}

#[test]
fn a_rex_server_that_does_not_answer_after_the_upgrade_is_put_back() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.rex_upgrade = Some("1.1.0".to_owned());
    vm.broken = vec!["1.1.0".to_owned()];
    let (system, state) = machine(vm);
    let (_, report) = maintain(&system, &[]);
    assert_eq!(report["rolled_back"], serde_json::json!(["rex"]));
    assert_eq!(report["versions"]["rex"], serde_json::json!({"after": "1.0.1", "before": "1.0.1"}));
    assert!(state.lock().unwrap().root_calls.contains(&"rex-install 1.0.1".to_owned()));
}

#[test]
fn agents_installed_with_npm_are_updated() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.npm = BTreeMap::from([
        ("@openai/codex", "0.50.0".to_owned()),
        ("opencode-ai", "1.2.0".to_owned()),
    ]);
    vm.npm_upgrade = BTreeMap::from([("@openai/codex", "0.51.0".to_owned())]);
    let (system, _) = machine(vm);
    let (_, report) = maintain(&system, &[]);
    assert_eq!(
        report["versions"]["@openai/codex"],
        serde_json::json!({"after": "0.51.0", "before": "0.50.0"})
    );
    assert_eq!(
        report["versions"]["opencode-ai"],
        serde_json::json!({"after": "1.2.0", "before": "1.2.0"})
    );
    // Each through its staging prefix, with only the install scripts it needs allowed.
    let upgrades: Vec<Vec<String>> = system
        .ran()
        .iter()
        .filter(|c| c.program == "bash" && c.args.get(2).is_some_and(|a| a == "upgrade-agent.sh"))
        .map(|c| c.args[3..].to_vec())
        .collect();
    assert_eq!(
        upgrades,
        [
            [
                "/home/dev/.local",
                "@openai/codex",
                "codex",
                "",
                "/home/dev/.local/lib/devbox/npm-staging/codex"
            ],
            [
                "/home/dev/.local",
                "opencode-ai",
                "opencode",
                "opencode-ai",
                "/home/dev/.local/lib/devbox/npm-staging/opencode"
            ],
        ]
    );
    // npm itself only lists: the agents go through the staged script. (The caches step asks npm
    // where its global packages are, as `devbox clean` does, for npm's leftovers.)
    let npm: Vec<String> = system
        .ran()
        .iter()
        .filter(|c| c.program == "npm" && c.args[0] != "ls")
        .map(|c| c.args.join(" "))
        .collect();
    assert_eq!(npm, ["root -g"]);
}

/// An agent that cannot be upgraded stays as it was, is a step that failed, and is said on the
/// phone once a day.
#[test]
fn an_agent_that_cannot_be_upgraded_stays_and_is_said_once_a_day() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.npm = BTreeMap::from([("@openai/codex", "0.50.0".to_owned())]);
    vm.npm_upgrade = BTreeMap::from([("@openai/codex", "0.51.0".to_owned())]);
    vm.broken = vec!["0.51.0".to_owned()];
    let (system, state) = machine(vm);
    let notices = |system: &FakeSystem| -> serde_json::Value {
        serde_json::from_str(
            &system.text(&format!("{HOME}/.local/state/devbox/notices.json")).unwrap(),
        )
        .unwrap()
    };
    let (_, report) = maintain(&system, &[]);
    let step = report["steps"].as_array().unwrap().iter().find(|s| s["name"] == "codex").unwrap();
    assert_eq!(step["ok"], false);
    assert_eq!(
        step["detail"],
        "codex 0.51.0 couldn't be upgraded (npm: ERR! code EINTEGRITY); 0.50.0 stays"
    );
    let said = notices(&system);
    assert_eq!(said.as_array().map(Vec::len), Some(1), "said on the phone: {said}");
    assert_eq!(said[0]["title"], "codex was not upgraded");

    // The next run within the day says it again in its result, but not on the phone.
    state.lock().unwrap().npm_upgrade = BTreeMap::from([("@openai/codex", "0.51.0".to_owned())]);
    let (_, report) = maintain(&system, &["--force"]);
    assert!(
        report["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "codex" && s["ok"] == false)
    );
    assert_eq!(notices(&system), said, "once a day");
}

/// `upgrade-agent.sh` itself, against an npm that stops partway:
/// the old version stays and runs, and npm's staging directories are gone; then one that works
/// takes its place.
#[test]
fn a_failed_npm_upgrade_keeps_the_old_version_and_removes_the_staging_directory() {
    use std::os::unix::fs::PermissionsExt;
    let dir = devbox_tests::sandbox::TempDir::new();
    let root = dir.path();
    let prefix = root.join("prefix");
    let modules = prefix.join("lib/node_modules");
    let write = |path: &std::path::Path, text: &str, mode: u32| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    // codex 0.50.0, as npm installs it, and a leftover of an earlier install that stopped.
    write(
        &modules.join("@openai/codex/package.json"),
        "{\n  \"name\": \"@openai/codex\",\n  \"version\": \"0.50.0\"\n}\n",
        0o644,
    );
    write(&modules.join("@openai/codex/bin/codex.js"), "#!/bin/sh\necho codex-cli 0.50.0\n", 0o755);
    std::fs::create_dir_all(prefix.join("bin")).unwrap();
    std::os::unix::fs::symlink(
        "../lib/node_modules/@openai/codex/bin/codex.js",
        prefix.join("bin/codex"),
    )
    .unwrap();
    write(&modules.join("@openai/.codex-TQiprg2w/package.json"), "{}\n", 0o644);
    // npm: 0.51.0 is the latest; installing it stops partway, as an interrupted install does,
    // unless NPM_WORKS is set.
    let stubs = root.join("stubs");
    write(
        &stubs.join("npm"),
        r#"#!/bin/sh
[ "$1" = view ] && { echo 0.51.0; exit 0; }
while [ $# -gt 0 ]; do [ "$1" = --prefix ] && p=$2; shift; done
m=$p/lib/node_modules/@openai
mkdir -p "$m/.codex-AbCd1234"
[ -n "$NPM_WORKS" ] || { echo "npm error code ECONNRESET" >&2; exit 1; }
rm -rf "$m/.codex-AbCd1234"; mkdir -p "$m/codex/bin" "$p/bin"
printf '{
  "version": "0.51.0"
}
' > "$m/codex/package.json"
printf '#!/bin/sh
echo codex-cli 0.51.0
' > "$m/codex/bin/codex.js"; chmod 755 "$m/codex/bin/codex.js"
ln -sfn ../lib/node_modules/@openai/codex/bin/codex.js "$p/bin/codex"
"#,
        0o755,
    );
    let staging = prefix.join("lib/devbox/npm-staging/codex");
    let upgrade = |works: bool| {
        let output = std::process::Command::new("bash")
            .args(["-c", devbox_cli::maintain::UPGRADE_AGENT, "upgrade-agent.sh"])
            .arg(&prefix)
            .args(["@openai/codex", "codex", ""])
            .arg(&staging)
            .env("PATH", format!("{}:{}", stubs.display(), std::env::var("PATH").unwrap()))
            .env("HOME", root.join("home"))
            .env("NPM_WORKS", if works { "1" } else { "" })
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let runs = || {
        let output = std::process::Command::new(prefix.join("bin/codex")).output().unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };

    assert_eq!(upgrade(false), "kept 0.50.0 0.51.0 npm: npm error code ECONNRESET");
    assert_eq!(runs(), "codex-cli 0.50.0");
    assert!(!modules.join("@openai/.codex-TQiprg2w").exists(), "npm's leftover is gone");
    assert!(!staging.exists(), "the staging prefix is gone");

    // devrexd says whether DevRex can use the new one, and one it cannot is not taken.
    let devrexd = root.join("home/.local/lib/devbox/devrexd/devrexd");
    write(&devrexd, "#!/bin/sh\necho \"devrexd: no answer to $1 $2\" >&2\nexit 1\n", 0o755);
    assert_eq!(
        upgrade(true),
        "kept 0.50.0 0.51.0 DevRex cannot use the new one yet: devrexd: no answer to check codex"
    );
    assert_eq!(runs(), "codex-cli 0.50.0");
    write(&devrexd, "#!/bin/sh\n[ \"$1 $2\" = \"check codex\" ] && \"$3\"\n", 0o755);

    assert_eq!(upgrade(true), "upgraded 0.50.0 0.51.0");
    assert_eq!(runs(), "codex-cli 0.51.0");
    assert!(!staging.exists() && !staging.with_extension("old").exists());
    assert_eq!(upgrade(true), "latest 0.51.0");
}

#[test]
fn nothing_newer_means_nothing_is_restarted() {
    let (system, state) = machine(installed("1.0.1", "4.104.1"));
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS);
    let names: Vec<&str> =
        report["steps"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["packages", "code-server", "caches"]);
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade"]);
    assert!(!system.ran().iter().any(|c| c.program == "rex"));
}

/// Build output nobody uses any more goes with the maintenance, where a kit brought the command
/// that knows it; one that fails is said and is no trouble for the rest.
#[test]
fn build_output_is_tidied_where_a_kit_brings_the_command() {
    let (system, _) = machine(installed("1.0.1", "4.104.1"));
    system.put("/home/dev/.local/bin/standards", "#!/bin/sh\n");
    system.program("/home/dev/.local/bin/standards", |c: &Command| {
        assert_eq!(c.args, ["tidy", "/home/dev/code"]);
        ok("freed  1.2 GB  /home/dev/code/a/target (nobody built it for 20 days)\nfreed  300 MB  /home/dev/code/b/target (an older version's)\n")
    });
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    let steps = report["steps"].as_array().unwrap();
    let said = steps.iter().find(|s| s["name"] == "build output").expect("the step");
    assert_eq!(said["detail"], "removed in 2 places", "{said}");
}

/// A run cut off after the new code-server is installed and before it is started again leaves
/// the old one running, and a run that compared installed versions would see no change and
/// restart nothing. What runs is the version last started onto, so the next run starts it.
#[test]
fn a_version_installed_but_never_started_is_started_by_the_next_run() {
    let (system, state) = machine(installed("1.0.1", "4.105.0"));
    let record = format!("{STATE}/{}", devbox_cli::maintain::STARTED);
    system.put(&record, r#"{"code-server":"4.104.1","rex":"1.0.1"}"#);
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade", "code-server-restart"]);
    assert!(
        !system.ran().iter().any(|c| c.program == "rex" && c.args[1] == "stop"),
        "rex ran its own"
    );
    let started: Value = serde_json::from_str(&system.text(&record).unwrap()).unwrap();
    assert_eq!(started, serde_json::json!({"code-server": "4.105.0", "rex": "1.0.1"}));
    // the next run has nothing to start
    assert_eq!(maintain(&system, &["--force"]).0, ExitCode::SUCCESS);
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade", "code-server-restart", "upgrade"]);
    // A VM without the record: what answers runs what is installed, as far as anything tells.
    // It is recorded, and nothing is restarted: restarting both would end every terminal, for
    // nothing.
    let (system, state) = machine(installed("1.0.1", "4.105.0"));
    devbox_core::system::System::remove_file(&system, std::path::Path::new(&record)).unwrap();
    assert_eq!(maintain(&system, &[]).0, ExitCode::SUCCESS);
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade"]);
    assert!(!system.ran().iter().any(|c| c.program == "rex" && c.args[1] == "stop"));
    let started: Value = serde_json::from_str(&system.text(&record).unwrap()).unwrap();
    assert_eq!(started, serde_json::json!({"code-server": "4.105.0", "rex": "1.0.1"}));
}

/// The same for the metrics agent: its greeting names the version that runs.
#[test]
fn a_metrics_agent_that_still_runs_the_version_before_is_started_again() {
    let pinned = devbox_core::metrics::VERSION;
    let (system, state) = with_agent(pinned);
    let running = Arc::new(Mutex::new("0.20.0".to_owned()));
    let greets = Arc::clone(&running);
    system.program("bash", move |c: &Command| {
        assert_eq!(c.args.last().map(String::as_str), Some("45876"), "the agent's banner");
        ok(&format!("SSH-2.0-beszel_{}\r", greets.lock().unwrap()))
    });
    let restarted = Arc::clone(&running);
    let calls = Arc::clone(&state);
    system.program("sudo", move |c: &Command| {
        if c.args[2] == "limits" {
            return ok("");
        }
        calls.lock().unwrap().root_calls.push(c.args[2..].join(" "));
        if c.args[2] == "metrics-restart" {
            *restarted.lock().unwrap() = pinned.to_owned();
        }
        ok("")
    });
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade", "metrics-restart"]);
    assert_eq!(*running.lock().unwrap(), pinned);
}

const UNIT: &str = "/etc/systemd/system/devbox-metrics.service";

/// A VM with the metrics agent's unit, and this version of the agent ("" for none yet).
fn with_agent(version: &str) -> (FakeSystem, Arc<Mutex<Vm>>) {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.metrics = Some(version.to_owned());
    let (system, state) = machine(vm);
    system.put(UNIT, devbox_core::metrics::UNIT);
    (system, state)
}

#[test]
fn the_metrics_agent_is_brought_to_the_pinned_version() {
    let pinned = devbox_core::metrics::VERSION;
    let sha = devbox_core::metrics::checksum("amd64").unwrap();
    for before in ["0.20.0", ""] {
        let (system, state) = with_agent(before);
        let (code, report) = maintain(&system, &[]);
        assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
        let was = if before.is_empty() { Value::Null } else { before.into() };
        assert_eq!(
            report["versions"]["beszel-agent"],
            serde_json::json!({"after": pinned, "before": was})
        );
        // The version and its checksum are this program's; devbox-root makes the address.
        assert_eq!(
            state.lock().unwrap().root_calls,
            [
                "upgrade".to_owned(),
                format!("metrics-install {pinned} amd64 {sha}"),
                "metrics-restart".to_owned()
            ]
        );
        let steps = report["steps"].as_array().unwrap();
        assert!(
            steps.iter().any(|s| s["name"] == "metrics agent check" && s["detail"] == "answers"),
            "{report:#}"
        );
    }

    // At the pin, or past it: nothing is fetched and nothing restarted.
    for at in [pinned, "99.0.0"] {
        let (system, state) = with_agent(at);
        let (_, report) = maintain(&system, &[]);
        assert_eq!(
            report["versions"]["beszel-agent"],
            serde_json::json!({"after": at, "before": at})
        );
        assert_eq!(state.lock().unwrap().root_calls, ["upgrade"]);
    }

    // A VM without the agent's unit hears nothing of it.
    let (system, state) = machine(installed("1.0.1", "4.104.1"));
    let (_, report) = maintain(&system, &[]);
    assert!(!report.to_string().contains("etrics") && !report.to_string().contains("beszel"));
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade"]);
    assert!(!system.ran().iter().any(|c| c.program == "readlink" || c.program == "bash"));
}

#[test]
fn a_metrics_agent_that_does_not_answer_after_the_update_is_put_back() {
    let pinned = devbox_core::metrics::VERSION;
    let (system, state) = with_agent("0.20.0");
    state.lock().unwrap().broken = vec![pinned.to_owned()];
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::from(1));
    assert_eq!(report["rolled_back"], serde_json::json!(["metrics agent"]));
    assert_eq!(
        report["versions"]["beszel-agent"],
        serde_json::json!({"after": "0.20.0", "before": "0.20.0"})
    );
    let calls = state.lock().unwrap().root_calls.clone();
    assert!(
        calls.ends_with(&["metrics-use 0.20.0".to_owned(), "metrics-restart".to_owned()]),
        "{calls:?}"
    );
    let steps = report["steps"].as_array().unwrap();
    let check = steps.iter().find(|s| s["name"] == "metrics agent check").unwrap();
    assert_eq!(check["detail"], "the new version did not answer; back to 0.20.0");
}

#[test]
fn a_metrics_agent_that_cannot_be_downloaded_is_said_and_tried_again_next_time() {
    let (system, state) = with_agent("");
    state.lock().unwrap().metrics_offline = true;
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::from(1));
    let steps = report["steps"].as_array().unwrap();
    let step = steps.iter().find(|s| s["name"] == "metrics agent").unwrap();
    assert!(step["detail"].as_str().unwrap().contains("Could not resolve host"), "{step}");
    assert_eq!(report["rolled_back"], serde_json::json!([]));
    state.lock().unwrap().metrics_offline = false;
    let (code, report) = maintain(&system, &["--force"]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    assert_eq!(report["versions"]["beszel-agent"]["after"], devbox_core::metrics::VERSION);
}

/// "packages upgraded" alone says nothing of which. maintain names each package from → to, says
/// the agents that update themselves with their version, Claude Code among them, checks the
/// caches, and keeps each upgrade as a change.
#[test]
fn what_maintain_upgrades_is_named_from_and_to_and_kept_and_claude_is_said() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.rex_upgrade = Some("1.0.2".to_owned());
    let (system, _) = machine(vm);
    system.prints("claude", "2.1.346 (Claude Code)\n");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        devbox_cli::run_on(&system, ["devbox", "maintain"], &mut out, &mut err),
        ExitCode::SUCCESS
    );
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("packages          upgraded 1: rex 1.0.1 → 1.0.2\n"), "{out}");
    assert!(out.contains("claude            2.1.346; Claude Code updates itself\n"), "{out}");
    assert!(out.contains("caches            "), "{out}");
    let kept = system.text(&format!("{STATE}/changes.jsonl")).unwrap();
    let change: Value = serde_json::from_str(kept.lines().next().unwrap()).unwrap();
    assert_eq!(
        (change["what"].as_str(), change["before"].as_str(), change["after"].as_str()),
        (Some("package rex"), Some("1.0.1"), Some("1.0.2")),
        "{kept}"
    );
    assert!(change["undo"].as_str().is_some_and(|undo| !undo.is_empty()));

    // Not due says when it last ran and when it runs next, in local time, and the command.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let _ = devbox_cli::run_on(&system, ["devbox", "maintain"], &mut out, &mut err);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "not due: last run at 14:13 UTC, next at tomorrow 14:13 UTC; `devbox maintain --force` runs it now\n"
    );
}

/// An upgrade of Rex while a Rex terminal is open and an agent works restarts
/// nothing: the restart would end them, the maintenance's own terminal among them. It says
/// when it restarts, and a later run with no terminal open does it.
#[test]
fn an_upgrade_restarts_nothing_while_a_terminal_is_open() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.rex_upgrade = Some("1.0.2".to_owned());
    let (system, state) = machine(vm);
    let terminal =
        "0::/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/terminal-7\n";
    process(&system, 3001, "bash", terminal);
    process(&system, 3002, "claude", terminal);
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    assert!(
        !system.ran().iter().any(|c| c.program == "rex" && c.args[1] == "stop"),
        "Rex was restarted"
    );
    let held =
        report["steps"].as_array().unwrap().iter().find(|s| s["name"] == "rex restart").unwrap();
    assert_eq!(
        held["detail"],
        "1.0.2 is installed and starts at a later maintenance with no terminal open; now 1 Rex terminal is open, which it would end"
    );
    let record = format!("{STATE}/{}", devbox_cli::maintain::STARTED);
    let started: Value = serde_json::from_str(&system.text(&record).unwrap()).unwrap();
    assert_eq!(started["rex"], "1.0.1", "what runs is still the one before");
    // The upgrade is kept, though nothing was restarted.
    let kept = devbox_core::kept::read(
        &system,
        &std::path::Path::new(STATE).join(devbox_core::kept::FILE),
    );
    assert!(kept.iter().any(|kept| kept.change.what == "package rex"), "{kept:?}");

    // The terminal closed: the next run restarts it.
    for pid in [3001, 3002] {
        devbox_core::system::System::remove_file(
            &system,
            std::path::Path::new(&format!("/proc/{pid}/stat")),
        )
        .unwrap();
    }
    let (code, report) = maintain(&system, &["--force"]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    assert!(system.ran().iter().any(|c| c.program == "rex" && c.args.join(" ") == "server start"));
    let started: Value = serde_json::from_str(&system.text(&record).unwrap()).unwrap();
    assert_eq!(started["rex"], "1.0.2");
    let _ = state;
}

/// A restart of code-server ends the editor's own terminals, not Rex's. With
/// Rex terminals open and an agent at work in one, code-server restarts; with a terminal of the
/// editor open, it waits, and says which terminal and what runs in it.
#[test]
fn a_code_server_restart_names_the_editors_terminals_not_rexs() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.latest_code_server = "4.105.0".to_owned();
    let (system, state) = machine(vm);
    let rex = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/terminal-7\n";
    process(&system, 3001, "bash", rex);
    process(&system, 3002, "claude", rex);
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    let calls = state.lock().unwrap().root_calls.clone();
    assert!(
        calls.iter().any(|c| c == "code-server-restart"),
        "Rex's terminals do not hold it: {calls:?}"
    );

    // A terminal of the editor, on pts/4 (136 << 8 | 4), with `htop` in front of its shell.
    let (system, state) = machine({
        let mut vm = installed("1.0.1", "4.104.1");
        vm.latest_code_server = "4.105.0".to_owned();
        vm
    });
    let editor = "0::/system.slice/system-code\\x2dserver.slice/code-server@dev.service\n";
    for (pid, comm, pgrp) in [(4001, "bash", 4001), (4002, "htop", 4002)] {
        system.put(
            &format!("/proc/{pid}/stat"),
            format!("{pid} ({comm}) S 1 {pgrp} 4001 34820 4002 4194560 100 0 0 0 1 2 0 0 20 0 1 0 100 1000 100\n"),
        );
        system.put(&format!("/proc/{pid}/cgroup"), editor);
    }
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    let calls = state.lock().unwrap().root_calls.clone();
    assert!(!calls.iter().any(|c| c == "code-server-restart"), "{calls:?}");
    let held = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "code-server restart")
        .unwrap();
    assert_eq!(
        held["detail"],
        "4.105.0 is installed and starts at a later maintenance with no terminal open; now 1 terminal of the editor is open, which it would end (htop)"
    );
}

/// A run that its own restart ends keeps what it did before it: the
/// upgrade reaches `devbox log`, and the record of what runs is written as it changes. Here
/// `rex server stop` ends the run, as it ended the terminal the run was in.
#[test]
fn a_run_ended_by_its_restart_keeps_what_it_did() {
    let mut vm = installed("1.0.1", "4.104.1");
    vm.rex_upgrade = Some("1.0.2".to_owned());
    vm.latest_code_server = "4.105.0".to_owned();
    let (system, _state) = machine(vm);
    system.program("rex", |c: &Command| {
        assert_ne!(c.args.join(" "), "server stop", "the run is ended here");
        None
    });
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| maintain(&system, &[])));
    assert!(ended.is_err(), "the restart ends the run");
    let kept = devbox_core::kept::read(
        &system,
        &std::path::Path::new(STATE).join(devbox_core::kept::FILE),
    );
    let what: Vec<&str> = kept.iter().map(|kept| kept.change.what.as_str()).collect();
    assert!(what.contains(&"package rex"), "the upgrade is kept: {what:?}");
    let record = format!("{STATE}/{}", devbox_cli::maintain::STARTED);
    let started: Value = serde_json::from_str(&system.text(&record).unwrap()).unwrap();
    assert_eq!(
        started,
        serde_json::json!({"code-server": "4.105.0", "rex": "1.0.1"}),
        "code-server, restarted first, is recorded; Rex, ended on, is not"
    );
}

/// A `~/.claude/settings.json` with devbox's hooks at other timeouts than are wanted (10 and 5,
/// none at 1800) cannot hold a turn through a sleep. devbox's own entries are matched
/// whole, never by their command alone, and without a dotfiles checkout too: the maintenance
/// puts devbox's own hooks right, whole (event, matcher, command, timeout), as a change that is
/// kept; a second run changes nothing; the user's own hook stays as it is.
#[test]
#[allow(clippy::too_many_lines)] // one settings file, from the entries as they were to the change
fn devboxs_own_hooks_with_other_timeouts_are_put_right_by_the_maintenance() {
    let (system, _) = machine(installed("1.0.1", "4.104.1"));
    let hook = |what: &str| format!("'{HOME}/.local/bin/devbox' session hook claude {what}");
    let entry = |what: &str, timeout: u64| serde_json::json!({"hooks": [{"type": "command", "command": hook(what), "timeout": timeout}]});
    // Every hook of devbox's is there, the two that hold a turn at 10 s.
    let settings = serde_json::json!({
        "model": "opus",
        "hooks": {
            "SessionStart": [entry("start", 10)],
            "SessionEnd": [entry("end", 5)],
            "UserPromptSubmit": [entry("working", 10), {"hooks": [{"type": "command", "command": "true", "timeout": 3}]}],
            "PostToolUse": [entry("working", 10)],
            "Stop": [entry("waiting", 5)],
            "Notification": [{"matcher": "permission_prompt", "hooks": [{"type": "command", "command": hook("waiting"), "timeout": 5}]}],
        },
    });
    let path = format!("{HOME}/.claude/settings.json");
    system.put(&path, &(serde_json::to_string_pretty(&settings).unwrap() + "\n"));
    system.put(
        &format!("{STATE}/agent-hooks.json"),
        serde_json::json!({"claude": [hook("start"), hook("end"), hook("working"), hook("waiting")]}).to_string(),
    );

    let (code, report) = maintain(&system, &["--force"]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    let now: Value = serde_json::from_str(&system.text(&path).unwrap()).unwrap();
    let wait = devbox_core::agents::SAVE_WAIT_SECS;
    assert_eq!(wait, 1800);
    for event in ["UserPromptSubmit", "PostToolUse"] {
        let ours: Vec<&Value> = now["hooks"][event]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|group| group["hooks"].as_array().unwrap())
            .filter(|h| h["command"] == hook("working").as_str())
            .collect();
        assert_eq!(ours.len(), 1, "{event}: {now:#}");
        assert_eq!(ours[0]["timeout"], wait, "{event}: {now:#}");
    }
    // The matcher is devbox's too, and is put right with it.
    let notification = &now["hooks"]["Notification"][0];
    assert_eq!(
        notification["matcher"], "permission_prompt|idle_prompt|elicitation_dialog",
        "{now:#}"
    );
    // What is not devbox's stays: the user's hook, and the rest of the file.
    assert_eq!(now["model"], "opus");
    assert!(
        now["hooks"]["UserPromptSubmit"]
            .as_array()
            .unwrap()
            .iter()
            .any(
                |group| group["hooks"][0]["command"] == "true" && group["hooks"][0]["timeout"] == 3
            ),
        "{now:#}"
    );
    assert_eq!(now["hooks"]["SessionStart"], settings["hooks"]["SessionStart"]);
    // Each one put right is a change, kept, with what it was and an undo.
    let kept = system.text(&format!("{STATE}/changes.jsonl")).unwrap_or_default();
    let changes: Vec<Value> = kept
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .filter(|c: &Value| c["what"].as_str().is_some_and(|what| what.contains("hook")))
        .collect();
    let said: Vec<(String, String, String)> = changes
        .iter()
        .map(|c| {
            (
                c["what"].as_str().unwrap().to_owned(),
                c["before"].as_str().unwrap().to_owned(),
                c["after"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (
                "devbox's UserPromptSubmit hook in ~/.claude/settings.json".to_owned(),
                "timeout 10 s".to_owned(),
                "timeout 1800 s".to_owned()
            ),
            (
                "devbox's PostToolUse hook in ~/.claude/settings.json".to_owned(),
                "timeout 10 s".to_owned(),
                "timeout 1800 s".to_owned()
            ),
            (
                "devbox's Notification hook in ~/.claude/settings.json".to_owned(),
                "matcher permission_prompt".to_owned(),
                "matcher permission_prompt|idle_prompt|elicitation_dialog".to_owned()
            ),
        ],
        "{kept}"
    );
    assert!(
        changes.iter().all(|c| c["undo"].as_str().is_some_and(|undo| undo.starts_with("none: "))),
        "{kept}"
    );

    // A second run changes nothing.
    let (written, lines) = (system.text(&path).unwrap(), kept.lines().count());
    let (code, _) = maintain(&system, &["--force"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(system.text(&path).unwrap(), written);
    let after = system.text(&format!("{STATE}/changes.jsonl")).unwrap_or_default();
    assert_eq!(after.lines().filter(|line| line.contains("hook in")).count(), 3, "{after}");
    let _ = lines;
}

/// The archive does not grow until someone types `delete` at `devbox archive clean`: the
/// maintenance lets go of what it held for 14 days, with nobody asked: each a change that
/// is kept, one line for the run in its report, and what is newer stays.
#[test]
fn the_maintenance_removes_what_the_archive_held_for_14_days_and_keeps_what_is_newer() {
    let (system, _) = machine(installed("1.0.1", "4.104.1"));
    let old = format!("{HOME}/archive/app-feature-{}.bundle", NOW - 15 * 86_400);
    let new = format!("{HOME}/archive/app-other-{}.bundle", NOW - 13 * 86_400);
    system.put(&old, "FAKE bundle\n");
    system.put(&new, "FAKE bundle\n");
    system.prints("rm", "");

    let (code, report) = maintain(&system, &["--force"]);
    assert_eq!(code, ExitCode::SUCCESS, "{report:#}");
    let removed: Vec<Vec<String>> = system
        .ran()
        .into_iter()
        .filter(|command| {
            command.program == "rm" && command.args.iter().any(|a| a.contains("/archive/"))
        })
        .map(|command| command.args)
        .collect();
    assert_eq!(removed, [["-rf".to_owned(), "--".to_owned(), old.clone()]]);
    let step = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["name"] == "cleanup")
        .unwrap_or_else(|| panic!("{report:#}"));
    assert_eq!(
        step["detail"],
        "cleaned up: 1 thing the archive held for 14 days; `devbox log clean` lists them",
        "{report:#}"
    );
    let kept = system.text(&format!("{STATE}/changes.jsonl")).unwrap_or_default();
    assert!(kept.contains(&format!("the archive: {old}")), "{kept}");
    assert!(
        kept.contains("devbox's cleanup: the archive keeps what it holds for 2 weeks"),
        "{kept}"
    );
    assert!(!kept.contains("app-other"), "{kept}");
    // The run's one line is in `devbox log clean` and in `devbox status`.
    let said = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let all: Vec<&str> = std::iter::once("devbox").chain(args.iter().copied()).collect();
        let _ = devbox_cli::run_on(&system, all, &mut out, &mut err);
        String::from_utf8(out).unwrap() + &String::from_utf8_lossy(&err)
    };
    let log = said(&["log", "clean"]);
    assert!(log.contains("devbox's cleanup: "), "{log}");
    assert!(log.contains("cleaned up: 1 thing the archive held for 14 days"), "{log}");
    system.put("/usr/local/sbin/devbox-root", "#!/bin/sh\n");
    let status = said(&["status"]);
    assert!(
        status.contains(
            ": cleaned up: 1 thing the archive held for 14 days; `devbox log clean` lists them\n"
        ),
        "{status}"
    );
}
