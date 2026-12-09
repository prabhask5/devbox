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
    let vm = Arc::new(Mutex::new(vm));
    let state = Arc::clone(&vm);
    system.program("dpkg-query", move |c: &Command| {
        let vm = state.lock().unwrap();
        vm.installed.get(c.args[2].as_str()).map_or_else(|| failed("no packages found"), |v| ok(v))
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
    let state = Arc::clone(&vm);
    system.program("npm", move |c: &Command| {
        let mut vm = state.lock().unwrap();
        if c.args[0] == "update" {
            let upgrade = std::mem::take(&mut vm.npm_upgrade);
            vm.npm.extend(upgrade);
            return ok("");
        }
        let deps: serde_json::Map<String, Value> = vm
            .npm
            .iter()
            .map(|(k, v)| ((*k).to_owned(), serde_json::json!({"version": v})))
            .collect();
        ok(&serde_json::json!({"dependencies": deps}).to_string())
    });
    (system, vm)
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
    let npm: Vec<String> =
        system.ran().iter().filter(|c| c.program == "npm").map(|c| c.args.join(" ")).collect();
    assert!(npm.contains(&"update --global --prefix /home/dev/.local".to_owned()), "{npm:?}");
}

#[test]
fn nothing_newer_means_nothing_is_restarted() {
    let (system, state) = machine(installed("1.0.1", "4.104.1"));
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS);
    let names: Vec<&str> =
        report["steps"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["packages", "code-server"]);
    assert_eq!(state.lock().unwrap().root_calls, ["upgrade"]);
    assert!(!system.ran().iter().any(|c| c.program == "rex"));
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
