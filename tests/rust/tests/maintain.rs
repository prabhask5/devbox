//! `devbox maintain` on a fake VM: apt, code-server's releases, Rex and npm are stand-ins that
//! keep their versions in one place, so a test can make an upgrade break and see it put back.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use devbox_core::fake::FakeSystem;
use devbox_core::metrics;
use devbox_core::system::{Command, Output, System};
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
    /// The metrics agent's versions: the one in use, and the ones that are installed.
    metrics: Option<String>,
    metrics_installed: Vec<String>,
    /// GitHub does not give the agent's archive.
    no_metrics_download: bool,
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
            "code-server-fetch" | "code-server-restart" => ok(""),
            "code-server-install" => {
                vm.installed.insert("code-server", c.args[3].clone());
                ok("")
            }
            "rex-install" => {
                vm.installed.insert("rex", c.args[3].clone());
                ok("")
            }
            "metrics-install" if vm.no_metrics_download => {
                failed("curl: (22) The requested URL returned error: 503")
            }
            "metrics-install" => {
                assert_eq!(c.args[4..], ["amd64", metrics::checksum("amd64").unwrap()]);
                vm.metrics_installed.push(c.args[3].clone());
                vm.metrics = Some(c.args[3].clone());
                ok("")
            }
            "metrics-use" => {
                assert!(vm.metrics_installed.contains(&c.args[3]), "{} is not installed", c.args[3]);
                vm.metrics = Some(c.args[3].clone());
                ok("")
            }
            "metrics-restart" => ok(""),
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
    let state = Arc::clone(&vm);
    system.program("rex", move |c: &Command| {
        let vm = state.lock().unwrap();
        let running = vm.installed.get("rex").cloned().unwrap_or_default();
        match c.args[1].as_str() {
            "status" if vm.broken.contains(&running) => failed("error: the server does not answer"),
            _ => ok(""),
        }
    });
    // The agent's greeting on its port, as `bash` reads it.
    let state = Arc::clone(&vm);
    system.program("bash", move |c: &Command| {
        assert_eq!(c.args.last().map(String::as_str), Some("45876"));
        let vm = state.lock().unwrap();
        match &vm.metrics {
            Some(version) if !vm.broken.contains(version) => {
                ok(&format!("SSH-2.0-beszel_{version}\r"))
            }
            _ => failed(""),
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

/// A VM with the metrics agent's unit (`devbox up --metrics-key` put it there) and `version` in
/// use, if any.
fn with_metrics(version: Option<&str>, vm: Vm) -> (FakeSystem, Arc<Mutex<Vm>>) {
    let (system, state) = machine(Vm {
        metrics: version.map(str::to_owned),
        metrics_installed: version.iter().map(|v| (*v).to_owned()).collect(),
        ..vm
    });
    system.put(metrics::UNIT_PATH, metrics::UNIT);
    if let Some(version) = version {
        let current = format!("{}/current", metrics::LIB);
        system.symlink(Path::new(version), Path::new(&current)).unwrap();
    }
    (system, state)
}

fn metrics_calls(state: &Arc<Mutex<Vm>>) -> Vec<String> {
    let calls = state.lock().unwrap().root_calls.clone();
    calls.into_iter().filter(|call| call.starts_with("metrics-")).collect()
}

#[test]
fn the_metrics_agent_is_brought_to_the_pinned_version() {
    let pinned = metrics::VERSION;
    let sha = metrics::checksum("amd64").unwrap();
    // An older one: installed with the pinned checksum, restarted, asked.
    let (system, state) = with_metrics(Some("0.20.0"), installed("1.0.1", "4.104.1"));
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::SUCCESS, "{report}");
    assert_eq!(
        report["versions"]["beszel-agent"],
        serde_json::json!({"before": "0.20.0", "after": pinned})
    );
    assert_eq!(
        metrics_calls(&state),
        [format!("metrics-install {pinned} amd64 {sha}"), "metrics-restart".to_owned()]
    );
    let steps = report["steps"].as_array().unwrap();
    let detail = |name: &str| steps.iter().find(|s| s["name"] == name).unwrap()["detail"].clone();
    assert_eq!(detail("metrics agent"), format!("0.20.0 → {pinned}"));
    assert_eq!(detail("metrics agent check"), "answers");

    // The pinned one, or a newer one somebody put there: left alone, not restarted.
    for there in [pinned, "99.0.0"] {
        let (system, state) = with_metrics(Some(there), installed("1.0.1", "4.104.1"));
        let (code, report) = maintain(&system, &[]);
        assert_eq!(code, ExitCode::SUCCESS, "{report}");
        assert_eq!(
            report["versions"]["beszel-agent"],
            serde_json::json!({"before": there, "after": there})
        );
        assert_eq!(metrics_calls(&state), Vec::<String>::new());
    }

    // None yet, because `up` could not download it: `maintain` tries again, and says so when it
    // cannot either.
    let (system, state) = with_metrics(None, installed("1.0.1", "4.104.1"));
    state.lock().unwrap().no_metrics_download = true;
    let (code, report) = maintain(&system, &[]);
    assert_eq!((code, report["ok"].clone()), (ExitCode::from(1), false.into()));
    assert_eq!(
        report["versions"]["beszel-agent"],
        serde_json::json!({"before": null, "after": null})
    );
    state.lock().unwrap().no_metrics_download = false;
    let (code, report) = maintain(&system, &["--force"]);
    assert_eq!(code, ExitCode::SUCCESS, "{report}");
    assert_eq!(
        report["versions"]["beszel-agent"],
        serde_json::json!({"before": null, "after": pinned})
    );

    // A VM without the agent's unit: nothing of it in the report, and nothing asked of root.
    let (system, state) = machine(installed("1.0.1", "4.104.1"));
    let (_, report) = maintain(&system, &[]);
    assert!(report["versions"].get("beszel-agent").is_none(), "{report}");
    assert!(!report.to_string().contains("metrics"), "{report}");
    assert_eq!(metrics_calls(&state), Vec::<String>::new());
}

#[test]
fn a_metrics_agent_that_does_not_answer_after_the_update_is_put_back() {
    let pinned = metrics::VERSION;
    let (system, state) = with_metrics(
        Some("0.20.0"),
        Vm { broken: vec![pinned.to_owned()], ..installed("1.0.1", "4.104.1") },
    );
    let (code, report) = maintain(&system, &[]);
    assert_eq!(code, ExitCode::from(1));
    assert_eq!(report["rolled_back"], serde_json::json!(["metrics agent"]));
    assert_eq!(
        report["versions"]["beszel-agent"],
        serde_json::json!({"before": "0.20.0", "after": "0.20.0"})
    );
    let calls = metrics_calls(&state);
    assert_eq!(calls[1..], ["metrics-restart", "metrics-use 0.20.0", "metrics-restart"], "{calls:?}");
    assert_eq!(state.lock().unwrap().metrics.as_deref(), Some("0.20.0"));
    let check = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "metrics agent check")
        .unwrap();
    assert_eq!(check["detail"], "the new version did not answer; back to 0.20.0");
}
