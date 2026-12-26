//! What moi does with devbox, on a moi host in memory: `up` (a plan first, then for real),
//! `status`, `doctor` and the plan of a `down`. What comes out is compared with the same golden
//! files as devbox's own tests, so `moi devbox` prints what `devbox` prints, byte for byte. And
//! the shared host commands (`devbox_core::commands`) and terminal (`devbox_core::ui`), which
//! `moi devbox` runs instead of copies of its own.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use devbox_core::commands::{self, Front, Shown, UpExtras, UpFlags};
use devbox_core::fake::FakeSystem;
use devbox_core::render;
use devbox_core::setup::{self, DownOptions, Outcome, StatusOptions, UpOptions, Yes};
use devbox_core::system::{Output, System};
use devbox_core::ui::{self, Style};
use moi_consumer::host::Host;
use moi_consumer::{FixtureHost, OnMoi};

const HEALTH_OK: &str = r#"{"v":1,"status":"ok","problems":[],"vm":"running","phase":"idle","checkedAt":1790000000000}"#;
const GATEWAY_STATUS: &str = r#"{"v":1,"version":"3f9c2d1","phase":"idle","vm":"running","idle":{"gatewayIdleMs":240000,"idleMs":0,"limitMs":900000,"vmBusy":["claude on pts/3","node vite"],"vmIdleMs":0},"lastStop":{"at":1789990000000,"reason":"idle","mode":"stateful","ms":4200},"ssh":{"banned":1,"bans":2,"failures":14,"yoursBans":0}}"#;
const VM_FINE: &str = "code_server=active\ndevrexd=active\ncontext_timer=active\ngateway_key=ssh-ed25519 AAAAFAKEGATEWAYUPSTREAMKEY\nhost_key=ssh-ed25519 AAAAFAKEVMHOSTKEY\nagent_claude=yes\nversion_claude=2.1.332 (Claude Code)\nagent_codex=yes\nversion_codex=codex-cli 0.174.0\nagent_opencode=yes\nversion_opencode=1.4.2\nlogin_claude=yes\ngithub=yes\ngit_author=yes\ndocker=yes\nbrowser=yes\nsync=2026-09-21T14:00:00Z\ncontext=2026-09-21T12:00:00Z\ndotfiles_mirror=main main 0 0 0\nagent_rules=yes\ndevbox=devbox 1.1.0\n";

fn printed(text: &str) -> Option<Output> {
    Some(Output { code: Some(0), stdout: text.as_bytes().to_vec(), ..Output::default() })
}

fn failed(code: i32) -> Option<Output> {
    Some(Output { code: Some(code), ..Output::default() })
}

/// The server of devbox's own tests (`tests/rust/src/hosts.rs`): Incus, Dokploy's Traefik, a
/// release of devbox installed, and `dev` running the command with sudo.
#[allow(clippy::too_many_lines)] // one machine, every program it has
fn server() -> FixtureHost {
    let machine = FakeSystem::new();
    machine.set_env("SUDO_USER", "dev");
    let made = Arc::new(Mutex::new(false));
    for (program, there) in [("useradd", true), ("userdel", false)] {
        let made = Arc::clone(&made);
        machine.program(program, move |_| {
            *made.lock().unwrap() = there;
            printed("")
        });
    }
    machine.program("id", move |command| match command.args.as_slice() {
        [flag, user] if user == "devbox-gateway" && *made.lock().unwrap() => {
            printed(if flag == "-u" { "998\n" } else { "997\n" })
        }
        [_, user] if user == "devbox-gateway" => failed(1),
        _ => printed("0\n"),
    });
    let on = Arc::new(Mutex::new(BTreeSet::<String>::new()));
    machine.program("systemctl", move |command| {
        let args = &command.args;
        let units: Vec<&String> = args.iter().skip(1).filter(|arg| !arg.starts_with('-')).collect();
        let mut on = on.lock().unwrap();
        match args.first().map(String::as_str) {
            Some("enable") => on.extend(units.into_iter().cloned()),
            Some("disable") => units.into_iter().for_each(|unit| {
                on.remove(unit);
            }),
            Some(ask @ ("is-enabled" | "is-active")) => {
                let yes = if ask == "is-active" { "active" } else { "enabled" };
                let lines: Vec<&str> =
                    units.iter().map(|unit| if on.contains(*unit) { yes } else { "no" }).collect();
                let all = units.iter().all(|unit| on.contains(*unit));
                return Some(Output {
                    code: Some(if all { 0 } else { 3 }),
                    stdout: (lines.join("\n") + "\n").into_bytes(),
                    ..Output::default()
                });
            }
            _ => {}
        }
        printed("")
    });
    // Docker with Dokploy's Traefik on its bridge network, as `devbox up` asks it.
    machine.program("docker", |command| {
        let args: Vec<&str> = command.args.iter().map(String::as_str).collect();
        match args.as_slice() {
            ["ps", "-q", "--no-trunc"] => printed("FAKEtraefik\n"),
            ["inspect", "FAKEtraefik"] => printed(
                r#"[{"Id":"FAKEtraefik","Name":"/dokploy-traefik","Config":{"Image":"traefik:v3.6.1","Labels":{}},"Mounts":[{"Source":"/etc/dokploy/traefik/traefik.yml","Destination":"/etc/traefik/traefik.yml"},{"Source":"/etc/dokploy/traefik/dynamic","Destination":"/etc/dokploy/traefik/dynamic"}],"NetworkSettings":{"Networks":{"dokploy-network":{"IPAddress":"172.18.0.3"}}}}]"#,
            ),
            ["network", "inspect", "dokploy-network", "--format", _] => {
                printed("172.18.0.0/16 172.18.0.1\n")
            }
            ["network", "inspect", "dokploy-network"] => printed(
                r#"[{"Name":"dokploy-network","Driver":"bridge","IPAM":{"Config":[{"Subnet":"172.18.0.0/16","Gateway":"172.18.0.1"}]}}]"#,
            ),
            _ => None,
        }
    });
    machine.put("/usr/local/lib/devbox/current/devbox", "FAKE devbox binary");
    machine.put("/usr/local/lib/devbox/current/devbox-gateway", "FAKE gateway binary");
    // The release's checksums beside it, as install.sh and `devbox update` keep them: `up` sends
    // the VM only a devbox that matches them.
    machine.put(
        "/usr/local/lib/devbox/current/SHA256SUMS",
        format!(
            "{}  devbox-linux-amd64\n",
            devbox_core::sha256::hex(b"FAKE devbox binary")
        ),
    );
    machine.prints("uname", "x86_64\n");
    machine
        .symlink(Path::new("releases/v1.1.0"), Path::new("/usr/local/lib/devbox/current"))
        .unwrap();
    machine.prints("ssh-keygen", "");
    machine.program("getent", |command| {
        let name = command.args.last().map(String::as_str).unwrap_or_default();
        printed(&format!("203.0.113.7 {name}\n"))
    });
    machine.program("sh", |command| {
        let script = command.args.get(1).map(String::as_str).unwrap_or_default();
        if script.starts_with("getent passwd dev") { printed("/home/dev\n") } else { None }
    });
    machine.program("curl", |command| {
        let url = command.args.last().map(String::as_str).unwrap_or_default();
        if url == "-" {
            // DevRex's API, asked who may come in: there is a passkey.
            printed(r#"{"gate":{"is":"out"}}"#)
        } else if url == "https://api.ipify.org" {
            printed("203.0.113.7")
        } else if url.ends_with("/__devbox/health") || url.ends_with("/api/v1/health") {
            printed(HEALTH_OK)
        } else if url.ends_with("/__devbox/status") {
            printed(GATEWAY_STATUS)
        } else if url.ends_with("/releases?per_page=100") {
            // The newest first, as GitHub lists them: the SSH client's, a pre-release, a release.
            printed(r#"[{"tag_name": "ssh-v0.3.0"}, {"tag_name": "v1.3.0-rc.1", "prerelease": true}, {"tag_name": "v1.2.3"}, {"tag_name": "v1.2.2"}]"#)
        } else {
            None
        }
    });
    // From the internet, port 22 of the public address is the gateway (the router forwards it).
    // Its route to the internet leaves from its address on the home network.
    machine.prints("ip", "1.1.1.1 via 192.168.1.1 dev eth0 src 192.168.1.20 uid 0\n    cache\n");
    machine.prints("ssh-keyscan", "203.0.113.7 ssh-ed25519 AAAAFAKEGATEWAYHOSTKEY\n");
    machine.put(
        "/home/dev/.ssh/authorized_keys",
        "ssh-ed25519 FAKEkeyFAKEkeyFAKEkey dev@laptop\n# a comment\n",
    );
    machine.put(
        "/etc/dokploy/traefik/traefik.yml",
        "providers:\n  file:\n    directory: /etc/dokploy/traefik/dynamic\n",
    );
    machine.put("/etc/dokploy/traefik/dynamic/dokploy.yml", "http: {}\n");
    machine.incus(|incus| {
        incus.inside = Some(Box::new(|command: &[String]| {
            let script = command.get(2).map(String::as_str).unwrap_or_default();
            if script.starts_with("id -u 'dev'") {
                (0, "1000\n1000\n/home/dev\n".to_owned(), String::new())
            } else if script.contains("ssh_host_ed25519_key.pub")
                && !script.contains("code_server=")
            {
                (0, "ssh-ed25519 AAAAFAKEVMHOSTKEY root@devbox\n".to_owned(), String::new())
            } else if script.contains("echo \"code_server=") {
                (0, VM_FINE.to_owned(), String::new())
            } else {
                (0, "done\n".to_owned(), String::new())
            }
        }));
    });
    FixtureHost { machine }
}

fn golden(name: &str) -> String {
    let path = format!("{}/../../fixtures/setup/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path}: {err}"))
}

#[test]
fn moi_drives_up_status_doctor_and_down_through_its_own_host() {
    let moi = server();
    let host: &dyn Host = &moi;
    let system = OnMoi(host);
    let options = UpOptions {
        domain: Some("example.com".to_owned()),
        ..UpOptions::default()
    };

    // The plan, with nothing changed.
    let before = moi.machine.files();
    let dry = UpOptions { dry_run: true, ..options.clone() };
    let planned = setup::up(&system, &dry, &mut Yes).unwrap();
    assert_eq!(planned.outcome, Outcome::Planned);
    // devbox draws the router as numbered steps; moi gets the plan's lines, which it reads by
    // `router::FORWARD_BEGINS` to put its own UPnP step in their place.
    assert_eq!(render::up_steps(&planned), golden("plan-fresh.txt"));
    let lines = render::human(&planned);
    assert!(
        lines.contains(&format!("left to you: {}", devbox_core::router::FORWARD_BEGINS)),
        "{lines}"
    );
    assert_eq!(moi.machine.files(), before);

    // For real, through moi's host: files with their modes and owners, the VM in Incus.
    let applied = setup::up(&system, &options, &mut Yes).unwrap();
    assert_eq!(applied.outcome, Outcome::Applied);
    let files = moi.machine.files();
    assert_eq!(files["/etc/devbox/devbox.toml"].1, golden("devbox.toml"));
    assert!(moi.machine.incus(|incus| incus.instances.contains_key("devbox")));

    // What a restore does: the same call with no options changes nothing.
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!((again.outcome, again.changes), (Outcome::Unchanged, 0));
    assert_eq!((&planned.code_host, &planned.ssh_host), (&again.code_host, &again.ssh_host));

    let status = setup::status(&system, &StatusOptions::default()).unwrap();
    assert_eq!(render::json(&status), golden("status.json"));
    assert_eq!(render::human(&status), golden("status.txt"));

    let doctor = setup::doctor(&system, &StatusOptions::default());
    assert!(doctor.ok(), "{}", render::human(&doctor));
    assert_eq!(render::json(&doctor), golden("doctor-healthy.json"));
    assert_eq!(render::human(&doctor), golden("doctor-healthy.txt"));

    // The plan of a down: what would be removed and what stays, with nothing removed. The VM
    // is named, for the question moi's own command asks about it.
    let before = moi.machine.files();
    let down =
        setup::down(&system, &DownOptions { dry_run: true, ..DownOptions::default() }).unwrap();
    // devbox's own command keeps its log of changes, which down keeps too; moi keeps its
    // changes in its own database, so here there is none.
    let without_devboxs_log = golden("down-dry-run.txt").replace(
        "  /var/lib/devbox/changes.jsonl: every change devbox made here, which `devbox log` shows\n",
        "",
    );
    assert_eq!(render::human(&down), without_devboxs_log);
    assert_eq!((down.vm.as_deref(), down.kept.len()), (Some("devbox"), 3));
    assert_eq!(moi.machine.files(), before);
}

/// moi's hub watches the VM through the metrics agent devbox installs: moi gives the hub's
/// public key, and reads where the agent listens, which version is pinned and whether it is on.
#[test]
fn moi_turns_the_metrics_agent_on_for_its_hub_and_off_again() {
    use devbox_core::metrics::{self, Setting};
    const HUB: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";
    let moi = server();
    let system = OnMoi(&moi);
    let paths = setup::Paths::default();
    let options = UpOptions {
        domain: Some("example.com".to_owned()),
        ..UpOptions::default()
    };
    assert_eq!(options.metrics, Setting::Keep, "as it is, unless moi says otherwise");
    setup::up(&system, &options, &mut Yes).unwrap();
    assert_eq!(metrics::configured(&system, &paths), None);

    let on = UpOptions { metrics: Setting::On(format!("{HUB} moi-hub")), ..UpOptions::default() };
    assert_eq!(setup::up(&system, &on, &mut Yes).unwrap().outcome, Outcome::Applied);
    assert_eq!(metrics::configured(&system, &paths).as_deref(), Some(HUB));
    assert_eq!(metrics::public_key(&format!("{HUB} moi-hub")).as_deref(), Ok(HUB));
    // What moi's hub and firewall need: the port in the VM, and the version it will meet.
    assert_eq!((metrics::PORT, metrics::SERVICE), (45876, "devbox-metrics.service"));
    assert!(metrics::checksum("amd64").is_some() && metrics::checksum("arm64").is_some());
    assert!(!metrics::newer(metrics::VERSION, metrics::VERSION));
    let version = format!("SSH-2.0-beszel_{}", metrics::VERSION);
    assert_eq!(metrics::banner_version(&version), Some(metrics::VERSION));
    let status = setup::status(&system, &StatusOptions::default()).unwrap();
    assert!(render::json(&status).contains("\"metrics\""), "{}", render::json(&status));

    // The restore's call keeps it; moi's own takes it away.
    let again = setup::up(&system, &UpOptions::default(), &mut Yes).unwrap();
    assert_eq!(again.outcome, Outcome::Unchanged);
    let off = UpOptions { metrics: Setting::Off, ..UpOptions::default() };
    assert_eq!(setup::up(&system, &off, &mut Yes).unwrap().outcome, Outcome::Applied);
    assert_eq!(metrics::configured(&system, &paths), None);
}

#[test]
fn the_other_library_crates_take_the_same_host() {
    let moi = server();
    moi.machine.set_env("HOME", "/home/dev");
    let system = OnMoi(&moi);
    assert_eq!(
        devbox_sync::Options::from_env(&system).code_dir,
        std::path::Path::new("/home/dev/code")
    );
    let _ = devbox_context::Options::from_env(&system);
}

/// moi's own part around `up`: a line in the plan, its DNS record after devbox's part.
struct MoiExtras;

impl UpExtras for MoiExtras {
    fn plan(&mut self, _: &setup::UpReport, text: String) -> Result<Shown, String> {
        Ok(Shown {
            text: format!("{text}    DNS: devbox.example.com → 203.0.113.7\n"),
            changes: 1,
            stop: None,
        })
    }

    fn applied(
        &mut self,
        _: &setup::UpReport,
        out: &mut dyn std::io::Write,
    ) -> Result<bool, String> {
        let _ = writeln!(out, "DNS: created devbox.example.com");
        Ok(true)
    }
}

#[test]
fn moi_runs_devboxs_own_commands_and_terminal_with_its_questions_and_its_part() {
    let moi = server();
    let host: &dyn Host = &moi;
    let system = OnMoi(host);
    // moi's questions go through its host, which answers nothing here: `--yes` needs none.
    let ask = |question: &str, _secret: bool| {
        host.ask(question, std::time::Duration::from_secs(600)).ok().flatten()
    };
    let front = Front {
        system: &system,
        program: "moi devbox",
        terminal: &devbox_core::talk::Answers::new(&ask),
    };
    let options = UpOptions {
        domain: Some("example.com".to_owned()),
        ..UpOptions::default()
    };
    // moi has names in the house for DevRex and the editor.
    let options = UpOptions {
        home: Some(vec![setup::passkey::HomeAddress {
            host: "dev.home".to_owned(),
            code: "code.home".to_owned(),
        }]),
        ..options
    };
    let flags = UpFlags { yes: true, ..UpFlags::default() };
    let mut out = Vec::new();
    let done = commands::up(&front, options, &flags, &mut MoiExtras, &mut out).unwrap();
    let place = setup::passkey::devrex(&system, &setup::Paths::default()).unwrap();
    assert_eq!((place.host.as_str(), place.home[0].host.as_str()), ("dev.example.com", "dev.home"));
    let said = String::from_utf8(out).unwrap();
    assert!(said.contains("    DNS: devbox.example.com → 203.0.113.7\n"), "{said}");
    assert!(said.contains("DNS: created devbox.example.com\n"), "{said}");
    assert!(done.changed);

    let mut out = Vec::new();
    commands::status(&front, false, &mut out).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), golden("status.txt"));

    // moi's terminal is devbox's, under its own name: `MOI_PLAIN` turns it off.
    let env = |name: &str| (name == "MOI_PLAIN").then(|| "1".to_owned());
    assert_eq!(Style::detect("moi", &env, true, true, None), Style::PLAIN);
    assert!(ui::VARIABLES.contains(&"NO_COLOR"));
}

/// The questions moi's `init` asks are devbox's (`devbox_core::ask`), put as `talk::Question`s
/// to moi's own terminal: a wrong answer is asked for again with why, Enter keeps what is
/// proposed.
#[test]
fn moi_asks_its_questions_with_devboxs_helpers() {
    use devbox_core::ask::{self, Answer, Question};
    use devbox_core::talk::Answers;
    let typed = std::cell::RefCell::new(vec!["", "8080", "no"]);
    let seen = std::cell::RefCell::new(Vec::new());
    let put = |question: &str, _secret: bool| {
        seen.borrow_mut().push(question.to_owned());
        typed.borrow_mut().pop().map(str::to_owned)
    };
    let check = |given: &str| {
        given
            .parse::<u16>()
            .map(|port| port.to_string())
            .map_err(|_| format!("{given} is not a port"))
    };
    let port = Question {
        name: "port",
        title: "The port",
        what: "Where the dashboard listens.",
        found: "any port nothing else has.",
        value: Some("3000"),
        skipped: None,
        secret: false,
        check: &check,
    };
    let terminal = Answers::new(&put);
    assert_eq!(ask::one(&terminal, &port, None), Answer::Value("8080".to_owned()));
    assert_eq!(
        *seen.borrow(),
        [
            "\nThe port\n  Now:      3000\n  Typed:    Where the dashboard listens. Where it comes from: any port\n            nothing else has.\n  If empty: it stays 3000.\nThe port: ",
            "\nThe port\n  Now:      That one does not work: no is not a port.\n  Typed:    Where the dashboard listens. Where it comes from: any port\n            nothing else has.\n  If empty: it stays 3000.\nThe port: "
        ]
    );
    assert_eq!(ask::each(&terminal, &[port]), Some(vec![Some("3000".to_owned())]));
    // Nobody there: no answer, and nothing made up.
    assert_eq!(ask::one(&terminal, &port, None), Answer::Nobody);
    assert_eq!(ask::review(&terminal, &[port]), [None]);
}

/// moi's `talk` is devbox's, re-exported (`pub use devbox_core::talk;`): its host is a
/// `talk::Terminal`, and the names, the builders and the output it uses are as they were in moi.
#[test]
fn moi_talks_through_devboxs_talk_by_a_re_export() {
    mod talk {
        pub use devbox_core::talk::*;
    }
    use talk::{Change, Place, Question, Record, Steps, Terminal};

    /// moi's host, as far as talking goes.
    #[derive(Default)]
    struct Host {
        typed: std::sync::Mutex<Vec<String>>,
        record: Record,
    }
    impl Terminal for Host {
        fn ask(&self, prompt: &str, _: std::time::Duration) -> std::io::Result<Option<String>> {
            self.typed.lock().unwrap().push(prompt.to_owned());
            Ok(Some("y".to_owned()))
        }
        fn at_terminal(&self) -> bool {
            true
        }
        fn ask_secret(
            &self,
            prompt: &str,
            timeout: std::time::Duration,
        ) -> std::io::Result<Option<String>> {
            self.ask(prompt, timeout)
        }
        fn changes(&self) -> &Record {
            &self.record
        }
    }

    let host = Host::default();
    let question =
        Question::yes_no("The catch-all record *.example.com", "Change it?", "nothing changes.")
            .now("it goes to your home address.")
            .undo("`moi init domain` puts it back.")
            .after_steps(
                Steps::new("At Cloudflare: nothing", "moi looks.", "moi says.").step("Nothing."),
            );
    assert_eq!(talk::ask_yes_no(&host, &question, false), Some(true));
    assert!(host.typed.lock().unwrap()[0].ends_with("Change it? [y/N] "));
    let _by = talk::by("moi init");
    talk::changed(
        &host,
        Change::new(Place::Cloudflare, "DNS record *.example.com", "you said yes")
            .after("the tunnel"),
    );
    let changes = host.changes().take();
    assert_eq!(changes[0].by, "moi init");
    let summary = talk::summary(&changes, talk::width());
    assert!(
        summary
            .ends_with("Every change is kept: `moi log` shows them again, with what made each.\n"),
        "{summary}"
    );
}
