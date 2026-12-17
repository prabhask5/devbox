//! The metrics agent in the VM (ARCHITECTURE.md § In the VM, The metrics agent): `devbox up
//! --metrics-key` installs it, `--no-metrics` and `down` remove it, neither leaves it as it is,
//! and a host without a hub's key hears nothing of it. The VM is a stand-in that answers as
//! `vm/metrics/metrics.sh` does; the script itself runs in `vm_bundle.rs`.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use devbox_core::fake::FakeSystem;
use devbox_core::metrics;
use devbox_core::setup::Paths;
use devbox_tests::hosts::{Agent, HUB_KEY, OTHER_HUB_KEY, agent, dokploy, printed};
use serde_json::{Value, json};

const FRESH: [&str; 6] =
    ["up", "--domain", "example.com", "--wake-password-file", "/run/secrets/wake", "--yes"];
const TOML: &str = "/etc/devbox/devbox.toml";
const RECORD: &str = "/var/lib/devbox/provisioned.json";
const HAND_MADE: &str = "beszel-agent.service beszel-agent 812";

fn devbox(system: &FakeSystem, args: &[&str]) -> (ExitCode, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = devbox_cli::run_on(
        system,
        std::iter::once("devbox").chain(args.iter().copied()),
        &mut out,
        &mut err,
    );
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// `devbox <args>`, which must work; what it printed.
fn ok(system: &FakeSystem, args: &[&str]) -> String {
    let (code, out, err) = devbox(system, args);
    assert_eq!((code, err.as_str()), (ExitCode::SUCCESS, ""), "{out}");
    out
}

/// A fresh host set up with a hub's key, whose VM's agent goes as `how` says.
fn host(how: Agent) -> (FakeSystem, Arc<Mutex<Agent>>, String) {
    let system = dokploy();
    let vm = agent(&system, how);
    let mut args = FRESH.to_vec();
    let key = format!("{HUB_KEY} hub@example.com");
    args.extend(["--metrics-key", &key]);
    let out = ok(&system, &args);
    (system, vm, out)
}

fn record(system: &FakeSystem) -> Value {
    serde_json::from_str(&system.text(RECORD).unwrap()).unwrap()
}

fn calls(vm: &Arc<Mutex<Agent>>) -> Vec<String> {
    vm.lock().unwrap().calls.clone()
}

fn sleep(system: &FakeSystem) {
    system.incus(|incus| {
        let vm = incus.instances.get_mut("devbox").unwrap();
        "Stopped".clone_into(&mut vm.status);
        vm.stateful = true;
    });
}

fn state(system: &FakeSystem) -> String {
    system.incus(|incus| incus.instances["devbox"].status.clone())
}

#[test]
fn a_hubs_key_installs_the_agent_and_no_key_leaves_it_as_it_is() {
    let (system, vm, out) = host(Agent::default());
    assert!(out.contains(&format!("    + metrics: Beszel's agent {} in devbox as devbox-metrics.service, on port 45876, for the hub's key ssh-ed25519 …BwcHBwcH\n", metrics::VERSION)), "{out}");
    // The key is kept without its comment, in devbox.toml only: the gateway has no use for it.
    let toml = system.text(TOML).unwrap();
    assert!(toml.contains(&format!("\n[metrics]\nkey = \"{HUB_KEY}\"\n")), "{toml}");
    assert!(!system.text("/etc/devbox/gateway.toml").unwrap().contains("metrics"));
    assert_eq!(metrics::configured(&system, &Paths::default()).as_deref(), Some(HUB_KEY));
    assert_eq!(vm.lock().unwrap().key.as_deref(), Some(HUB_KEY));
    assert_eq!(
        (
            record(&system)["metrics"]["state"].clone(),
            record(&system)["metrics"]["version"].clone()
        ),
        (json!("installed"), json!(metrics::VERSION))
    );

    // As it is: the unattended run, a run by hand, and the same key again change nothing.
    for args in [
        vec!["up", "--yes", "--keep-asleep"],
        vec!["up", "--yes"],
        vec!["up", "--yes", "--metrics-key", HUB_KEY],
    ] {
        let files = system.files();
        let out = ok(&system, &args);
        assert!(out.contains("    up to date: the metrics agent in devbox, on port 45876, for the hub's key ssh-ed25519 …BwcHBwcH\n"), "{out}");
        assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
        assert_eq!(system.files(), files);
    }
    assert_eq!(calls(&vm), ["on"]);

    // Another key reaches the VM.
    let out = ok(&system, &["up", "--yes", "--metrics-key", OTHER_HUB_KEY]);
    assert!(out.contains("for the hub's key ssh-ed25519 …CAgICAgI\n"), "{out}");
    assert_eq!(vm.lock().unwrap().key.as_deref(), Some(OTHER_HUB_KEY));
    assert!(system.text(TOML).unwrap().contains(OTHER_HUB_KEY));

    // Off: out of the VM, out of the config, and forgotten.
    let out = ok(&system, &["up", "--yes", "--no-metrics"]);
    assert!(out.contains("    - metrics: remove the agent from devbox, with its service, its user and its state\n"), "{out}");
    assert_eq!(calls(&vm), ["on", "on", "off"]);
    assert_eq!(vm.lock().unwrap().key, None);
    assert_eq!(metrics::configured(&system, &Paths::default()), None);
    // The log of changes keeps that it was there and was taken away: that is its job.
    for (path, (_, text)) in system.files() {
        if path == "/var/lib/devbox/changes.jsonl" {
            continue;
        }
        assert!(!text.contains("metrics"), "{path} still knows of the metrics agent");
    }
    for args in [vec!["up", "--yes"], vec!["up", "--yes", "--no-metrics"]] {
        let out = ok(&system, &args);
        assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
        assert!(!out.contains("metrics"), "{out}");
    }
    assert_eq!(calls(&vm), ["on", "on", "off"]);
}

#[test]
fn without_a_hubs_key_nothing_is_installed_said_or_asked_in_the_vm() {
    let system = dokploy();
    let vm = agent(&system, Agent::default());
    let out = ok(&system, &FRESH);
    assert!(!out.contains("metrics") && !out.contains("Beszel"), "{out}");
    for (path, (_, text)) in system.files() {
        assert!(!text.contains("metrics"), "{path}");
    }
    for command in
        [&["status"][..], &["status", "--json"], &["doctor", "--json"], &["down", "--yes"]]
    {
        let (_, out, _) = devbox(&system, command);
        assert!(!out.contains("etrics"), "{command:?}: {out}");
    }
    assert_eq!(calls(&vm), Vec::<String>::new());
}

#[test]
fn a_key_that_is_not_one_ed25519_public_key_is_refused_with_the_reason() {
    let system = dokploy();
    let vm = agent(&system, Agent::default());
    for (key, said) in [
        (
            "ssh-rsa AAAAB3NzaC1yc2EFAKE hub",
            "--metrics-key: a ssh-rsa key was given: Beszel's hub has an ed25519 key",
        ),
        ("SHA256:FAKEfingerprint", "--metrics-key: that is a key's fingerprint"),
        (
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAcH\" X=\"1",
            "--metrics-key: the key after ssh-ed25519 is not an ed25519 public key",
        ),
    ] {
        let mut args = FRESH.to_vec();
        args.extend(["--metrics-key", key]);
        let (code, _, err) = devbox(&system, &args);
        assert_eq!(code, ExitCode::from(2));
        assert!(err.contains(said), "{key}: {err}");
    }
    let (code, _, err) = devbox(&system, &["up", "--metrics-key", HUB_KEY, "--no-metrics"]);
    assert_eq!(code, ExitCode::from(2));
    assert!(err.contains("cannot be used with"), "{err}");
    assert!(system.text(TOML).is_none() && calls(&vm).is_empty());

    // And a file somebody changed by hand is not read past the key.
    let config = format!(
        "version = 1\ndomain = \"example.com\"\n[vm]\naddress = \"10.77.0.10\"\n[metrics]\nkey = \"{HUB_KEY} hub\"\n"
    );
    let error = devbox_core::config::host("devbox.toml", &config).unwrap_err().to_string();
    assert_eq!(
        error,
        "devbox.toml: metrics.key: expected one ed25519 public key, as `ssh-ed25519 AAAA…` without a comment; set it with `devbox up --metrics-key`"
    );
}

#[test]
fn a_rebuilt_vm_gets_the_agent_back() {
    let (system, vm, _) = host(Agent::default());
    // The VM is gone, and with it everything in it; the server's files are as they were.
    system.incus(|incus| incus.instances.clear());
    *vm.lock().unwrap() = Agent::default();
    let out = ok(&system, &["up", "--yes"]);
    assert!(out.contains("    + create devbox:"), "{out}");
    assert!(out.contains("    + metrics: Beszel's agent"), "{out}");
    assert_eq!(calls(&vm), ["on"]);
    assert_eq!(vm.lock().unwrap().key.as_deref(), Some(HUB_KEY));
}

#[test]
fn something_else_on_the_port_is_named_and_left_alone_and_up_goes_on() {
    let (system, vm, out) = host(Agent { taken: Some(HAND_MADE), ..Agent::default() });
    let said = "    metrics: no agent was installed: port 45876 in the VM is taken by beszel-agent.service (beszel-agent, pid 812), which devbox did not install: `devbox doctor --fix` asks whether to stop and disable it.\n";
    assert!(out.contains(said), "{out}");
    // `--yes` answers no question about another program's: what would be asked is said, with
    // the command that asks it, and nothing of it is changed.
    assert!(out.contains("metrics: not installed. With nobody to answer, nothing of it was changed; `devbox doctor --fix` at a terminal asks this:\n"), "{out}");
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("Port 45876 in the VM, which devbox's metrics agent needs Now: beszel-agent.service (beszel-agent, pid 812) has it; devbox did not install it. If yes: devbox stops and disables beszel-agent.service in the VM (its files stay), then installs its metrics agent on the port. If no: the metrics stay off; `devbox doctor` says so, and `devbox doctor --fix` asks again. Undo: none: devbox puts back nothing of another program's, it only adds and removes its own; beszel-agent.service stays installed, disabled"), "{out}");
    assert!(out.contains("Stop beszel-agent.service and install devbox's agent? [y/N]"), "{out}");
    assert!(!out.contains("sudo"), "{out}");
    assert_eq!(vm.lock().unwrap().freed, None);
    // The rest of `up` went on, and the key is kept for when the port is free.
    assert!(out.contains("\nDone.\n"), "{out}");
    assert_eq!(metrics::configured(&system, &Paths::default()).as_deref(), Some(HUB_KEY));
    assert_eq!((calls(&vm), vm.lock().unwrap().key.clone()), (vec!["on".to_owned()], None));
    assert_eq!(record(&system)["metrics"]["state"], "blocked");
    let status = ok(&system, &["status"]);
    assert!(status.contains("  Metrics     ✗ not installed in the VM\n              ✗ port 45876 in the VM is taken by beszel-agent.service (beszel-agent, pid 812)"), "{status}");

    // The unattended run does not wake a sleeping VM every morning to look again.
    let asked = calls(&vm).len();
    sleep(&system);
    let out = ok(&system, &["up", "--yes", "--keep-asleep"]);
    assert!(out.contains("    metrics: the agent is not installed yet (no agent was installed: port 45876 in the VM is taken by beszel-agent.service"), "{out}");
    assert!(out.contains("devbox sleeps and is not woken for another try\n"), "{out}");
    assert!(out.contains("\nEverything is already up to date.\n"), "{out}");
    assert_eq!((state(&system).as_str(), calls(&vm).len()), ("Stopped", asked));
    let status = ok(&system, &["status"]);
    assert!(status.contains("  Metrics     ✗ not installed; the VM sleeps\n              ✗ no agent was installed: port 45876"), "{status}");
    assert_eq!(calls(&vm).len(), asked, "status asked a sleeping VM");

    // Once the other agent is gone, a run with somebody there installs devbox's.
    vm.lock().unwrap().taken = None;
    let out = ok(&system, &["up", "--yes"]);
    assert!(out.contains("    + metrics: Beszel's agent"), "{out}");
    assert_eq!(vm.lock().unwrap().key.as_deref(), Some(HUB_KEY));
    assert_eq!(record(&system)["metrics"]["state"], "installed");
}

#[test]
fn a_download_that_fails_does_not_fail_up() {
    let (system, vm, out) = host(Agent { no_download: true, ..Agent::default() });
    assert!(out.contains(&format!("    metrics: Beszel's agent {} could not be downloaded (curl: (6) Could not resolve host: github.com); everything else of it is in place, and `devbox maintain` in the VM tries again\n", metrics::VERSION)), "{out}");
    assert!(out.contains("\nDone.\n"), "{out}");
    assert_eq!(vm.lock().unwrap().key.as_deref(), Some(HUB_KEY), "the unit is there for maintain");
    assert_eq!(
        (
            record(&system)["metrics"]["state"].clone(),
            record(&system)["metrics"]["version"].clone()
        ),
        (json!("pending"), Value::Null)
    );
    let (code, out, _) = devbox(&system, &["doctor", "--json"]);
    assert_eq!(code, ExitCode::from(1));
    let report: Value = serde_json::from_str(&out).unwrap();
    let check = report["checks"].as_array().unwrap().iter().find(|c| c["id"] == "metrics").unwrap();
    assert_eq!(
        (check["result"].as_str(), check["detail"].as_str(), check["fix"].as_str()),
        (
            Some("fail"),
            Some("the agent has not been downloaded yet"),
            Some(
                "in the VM: `devbox maintain --force` downloads it again and says why when it cannot"
            )
        )
    );
}

#[test]
fn an_agent_that_does_not_answer_is_said_and_is_not_what_stops_up() {
    let (system, _, out) = host(Agent { silent: true, ..Agent::default() });
    assert!(out.contains("    metrics: the agent is installed and does not answer on port 45876 in the VM. There: `journalctl -u devbox-metrics`\n"), "{out}");
    assert!(out.contains("\nDone.\n"), "{out}");
    let status = ok(&system, &["status"]);
    assert!(status.contains(&format!("  Metrics     ✗ Beszel's agent {}\n              ✗ it runs and does not answer on port 45876\n", metrics::VERSION)), "{status}");
}

#[test]
fn status_and_doctor_tell_how_the_agent_is() {
    let (system, vm, _) = host(Agent::default());
    let version = metrics::VERSION;
    let status = ok(&system, &["status"]);
    assert!(
        status
            .ends_with(&format!("  Metrics     Beszel's agent {version}, running on port 45876\n")),
        "{status}"
    );
    let report: Value = serde_json::from_str(&ok(&system, &["status", "--json"])).unwrap();
    assert_eq!(
        report["metrics"],
        json!({"pinned": version, "port": 45876, "problem": null, "state": "running", "version": version})
    );
    let doctor: Value = serde_json::from_str(&ok(&system, &["doctor", "--json"])).unwrap();
    let check = |report: &Value| {
        report["checks"].as_array().unwrap().iter().find(|c| c["id"] == "metrics").cloned()
    };
    assert_eq!(
        check(&doctor),
        Some(json!({
            "detail": "devbox-metrics.service, on port 45876",
            "id": "metrics",
            "result": "ok",
            "title": format!("The metrics agent runs and answers as version {version}"),
        }))
    );

    // An older agent than this release pins: `maintain` has not been there yet.
    vm.lock().unwrap().version = Some("0.20.0".to_owned());
    let (code, out, _) = devbox(&system, &["doctor", "--json"]);
    assert_eq!(code, ExitCode::from(1));
    let found = check(&serde_json::from_str(&out).unwrap()).unwrap();
    assert_eq!(found["detail"], "it answers as version 0.20.0");
    // Stopped.
    vm.lock().unwrap().active = false;
    let status = ok(&system, &["status"]);
    assert!(status.contains("  Metrics     ✗ Beszel's agent 0.20.0, not running\n"), "{status}");
    let (_, out, _) = devbox(&system, &["doctor", "--json"]);
    let found = check(&serde_json::from_str(&out).unwrap()).unwrap();
    assert_eq!(found["detail"], "devbox-metrics.service is inactive");

    // Asleep: what `up` last saw, and the VM is not asked; doctor skips what is inside it.
    let asked = calls(&vm).len();
    sleep(&system);
    let report: Value = serde_json::from_str(&ok(&system, &["status", "--json"])).unwrap();
    assert_eq!(
        report["metrics"],
        json!({"pinned": version, "port": 45876, "problem": null, "state": "asleep", "version": version})
    );
    let status = ok(&system, &["status"]);
    assert!(
        status.contains(&format!(
            "  Metrics     Beszel's agent {version} when `devbox up` last looked; the VM sleeps\n"
        )),
        "{status}"
    );
    let (_, out, _) = devbox(&system, &["doctor", "--json"]);
    assert_eq!(check(&serde_json::from_str(&out).unwrap()), None);
    assert_eq!((calls(&vm).len(), state(&system).as_str()), (asked, "Stopped"));
}

#[test]
fn down_removes_the_agent_from_a_vm_that_runs_and_leaves_a_sleeping_one_asleep() {
    let (system, vm, _) = host(Agent::default());
    let (_, listed, _) = devbox(&system, &["down", "--dry-run"]);
    assert!(listed.contains("  remove the metrics agent from devbox\n"), "{listed}");
    assert_eq!(calls(&vm), ["on"]);
    let out = ok(&system, &["down", "--yes"]);
    assert!(
        out.contains(
            "  removed the metrics agent from devbox: its service, its user and its state\n"
        ),
        "{out}"
    );
    assert_eq!(
        (calls(&vm), vm.lock().unwrap().key.clone()),
        (vec!["on".to_owned(), "off".to_owned()], None)
    );

    let (system, vm, _) = host(Agent::default());
    sleep(&system);
    let out = ok(&system, &["down", "--yes"]);
    assert!(out.contains("  devbox is not running: the metrics agent stays in it, where it answers nobody without the hub's private key\n"), "{out}");
    assert_eq!((calls(&vm), state(&system).as_str()), (vec!["on".to_owned()], "Stopped"));
    assert_eq!(vm.lock().unwrap().key.as_deref(), Some(HUB_KEY));
}

/// An embedder (moi) may be ahead of the release installed on the host, whose own `up` knows no
/// `[metrics]`: it reads the key with a warning and writes the file without it.
#[test]
fn a_release_from_before_the_agent_is_named_and_a_key_it_dropped_comes_back() {
    let system = dokploy();
    let vm = agent(&system, Agent::default());
    system.program("/usr/local/lib/devbox/current/devbox", |command| {
        assert_eq!(command.args, ["up", "--help"]);
        printed("Usage: devbox up [OPTIONS]\n\n      --domain <DOMAIN>\n      --dry-run\n")
    });
    let mut args = FRESH.to_vec();
    args.extend(["--metrics-key", HUB_KEY]);
    let out = ok(&system, &args);
    assert!(out.starts_with("the devbox release v2.0.0 on this host does not know the metrics agent yet: it would leave the key out of devbox.toml when it next sets this host up, and it does not keep the agent current. Run `devbox update` first.\n\n 1. Preflight\n"), "{out}");
    assert_eq!(calls(&vm), ["on"], "said, and done all the same");

    // What that release's `up` leaves: devbox.toml without the section it does not know.
    let toml = system.text(TOML).unwrap();
    let without = toml.replace(&format!("\n[metrics]\nkey = \"{HUB_KEY}\"\n"), "");
    assert_ne!(without, toml);
    system.put(TOML, &without);
    assert_eq!(metrics::configured(&system, &Paths::default()), None, "moi can tell");
    // The next `up` that knows the agent finds the key in what `up` remembers, with nobody there.
    system.program("/usr/local/lib/devbox/current/devbox", |_| {
        printed("      --metrics-key <PUBLIC KEY>\n")
    });
    let out = ok(&system, &["up", "--yes", "--keep-asleep"]);
    assert!(out.contains("~ replace /etc/devbox/devbox.toml"), "{out}");
    assert!(!out.contains("does not know the metrics agent"), "{out}");
    assert_eq!(system.text(TOML).unwrap(), toml);
    assert_eq!(calls(&vm), ["on"], "the agent was there all along");
    // With the newer release installed, a key given says nothing of the release.
    let out = ok(&system, &["up", "--yes", "--metrics-key", HUB_KEY]);
    assert!(out.starts_with(" 1. Preflight\n"), "{out}");
}

/// The terminal, as `devbox` asks on it: each question answered by the first answer whose key it
/// contains; one nobody answers ends like an empty line.
fn terminal(system: &FakeSystem, answers: &'static [(&'static str, &'static str)]) {
    system.program("sh", move |command| {
        let script = command.args.get(1)?;
        if !script.contains("/dev/tty") {
            return None;
        }
        let question = command.args.last()?;
        let answer =
            answers.iter().find(|(key, _)| question.contains(key)).map_or("", |(_, answer)| answer);
        printed(answer)
    });
}

/// Another unit on the agent's port, with a timer that updates it: `doctor` names it and the
/// command that asks, `doctor --fix` at a terminal asks, and a yes stops and disables both, as
/// changes whose undo is none and why, then installs devbox's agent. A no changes nothing.
#[test]
fn another_unit_on_the_port_is_stopped_once_the_owner_says_yes() {
    const WITH_TIMER: &str = "beszel-agent.service beszel-agent 812 beszel-agent-update.timer";
    let (system, vm, out) = host(Agent { taken: Some(WITH_TIMER), ..Agent::default() });
    assert!(out.contains("port 45876 in the VM is taken by beszel-agent.service (beszel-agent, pid 812), which devbox did not install, and beszel-agent-update.timer updates it: `devbox doctor --fix` asks whether to stop and disable them.\n"), "{out}");

    // doctor says what has the port and the command that asks; never a command to type in the VM.
    let (_, doctor, _) = devbox(&system, &["doctor"]);
    assert!(doctor.contains("beszel-agent-update.timer updates it"), "{doctor}");
    assert!(doctor.contains("`devbox up` asks at a terminal whether devbox stops what has the port, then installs the agent"), "{doctor}");
    let metrics = doctor
        .lines()
        .skip_while(|line| !line.contains("The metrics agent"))
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!metrics.contains("sudo") && !metrics.contains("systemctl"), "{metrics}");

    // No: nothing of it changes, and it is said where it is asked again.
    terminal(&system, &[("Apply?", "y"), ("Stop beszel-agent.service", "n")]);
    let (_, out, _) = devbox(&system, &["doctor", "--fix"]);
    assert!(out.contains("metrics: not installed; the port stays as it is. `devbox doctor` says so, and `devbox doctor --fix` asks again.\n"), "{out}");
    assert_eq!(vm.lock().unwrap().freed, None);
    assert_eq!(record(&system)["metrics"]["state"], "blocked");

    // Yes: both stopped and disabled, then devbox's agent installed.
    terminal(&system, &[("Apply?", "y"), ("Stop beszel-agent.service", "y")]);
    let (_, out, _) = devbox(&system, &["doctor", "--fix"]);
    assert_eq!(
        vm.lock().unwrap().freed.as_deref(),
        Some("beszel-agent.service 812 beszel-agent-update.timer")
    );
    assert!(
        out.contains(&format!(
            "  ✓ metrics: Beszel's agent {} runs in the VM on port 45876\n",
            metrics::VERSION
        )),
        "{out}"
    );
    assert_eq!(record(&system)["metrics"]["state"], "installed");
    assert_eq!(vm.lock().unwrap().key.as_deref(), Some(HUB_KEY));
    let kept =
        devbox_core::kept::read(&system, std::path::Path::new("/var/lib/devbox/changes.jsonl"));
    let undo = "none: devbox puts back nothing of another program's, it only adds and removes its own; beszel-agent.service and beszel-agent-update.timer stay installed, disabled";
    let unit = kept
        .iter()
        .map(|kept| &kept.change)
        .find(|change| change.what == "beszel-agent.service in the VM (beszel-agent, pid 812)")
        .unwrap();
    assert_eq!(unit.transition(), "enabled, running on port 45876 → stopped and disabled");
    assert_eq!(unit.undo.as_deref(), Some(undo));
    let timer = kept
        .iter()
        .map(|kept| &kept.change)
        .find(|change| {
            change.what == "beszel-agent-update.timer in the VM, which updated beszel-agent.service"
        })
        .unwrap();
    assert_eq!(timer.transition(), "enabled → stopped and disabled");
    assert_eq!(timer.undo.as_deref(), Some(undo));
    let installed = kept
        .iter()
        .map(|kept| &kept.change)
        .find(|change| change.what.starts_with("metrics: Beszel's agent"))
        .unwrap();
    assert_eq!(installed.transition(), "not installed: the port was taken → installed, running");
    assert_eq!(installed.undo.as_deref(), Some("`devbox up --no-metrics`"));

    // Nothing is asked again.
    let out = ok(&system, &["up", "--yes"]);
    assert!(!out.contains("45876 in the VM is taken"), "{out}");
}
