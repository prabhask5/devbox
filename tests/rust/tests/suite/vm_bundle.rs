//! The scripts `devbox up` runs inside the VM, run for real: `install.sh` and `dotfiles.sh`
//! from the bundle, in a temporary home, with the programs that would change a machine (apt,
//! systemctl, sudo, …) replaced by stand-ins that write down how they were called.

use std::path::{Path, PathBuf};
use std::process::Command;

use devbox_tests::sandbox::TempDir;

const BUNDLE: &str = "crates/devbox-core/vm";

/// A pretend VM: a home for the user `dev`, a copy of the bundle, and stand-ins on `PATH`.
struct Vm {
    dir: TempDir,
}

impl Vm {
    fn new() -> Self {
        let dir = TempDir::new();
        let vm = Self { dir };
        for path in ["home", "bundle", "stubs", "tmp", "root/etc/sudoers.d", "root/usr/local/sbin"]
        {
            std::fs::create_dir_all(vm.path(path)).unwrap();
        }
        copy_dir(&devbox_tests::repo(BUNDLE), &vm.path("bundle"));
        // sudo -u dev -H env VAR=… PATH=… program…: run the program, as the "user", with the
        // stand-ins still in front. What root keeps in its temporary directories is root's
        // alone: the user cannot open a file there, and a command that names one fails as it
        // does in a real VM.
        vm.stub("sudo", "for arg in \"$@\"; do case \"$arg\" in \"$TMPDIR\"/*) echo \"$arg: Permission denied\" >&2; exit 1 ;; esac; done\nshift 3\n[ \"$1\" = env ] && shift\nwhile case \"$1\" in *=*) true ;; *) false ;; esac; do\n  case \"$1\" in PATH=*) export PATH=\"$STUBS:${1#PATH=}:$REAL_PATH\" ;; *) export \"$1\" ;; esac\n  shift\ndone\nexport HOME=\"$FAKE_HOME\"\nexec \"$@\"");
        vm.stub("getent", "echo \"dev:x:1000:1000::$FAKE_HOME:/bin/bash\"");
        vm.stub("id", "echo 1000");
        vm.stub("dpkg", "echo amd64");
        // Nothing in a test reaches the network: a download is a failure unless a test says so.
        vm.stub("curl", "echo \"curl $*\" >> \"$CALLS\"\nexit 22");
        for logged in [
            "apt-get",
            "systemctl",
            "loginctl",
            "npm",
            "npx",
            "usermod",
            "groupadd",
            "gh",
            "code-server",
            "rex",
        ] {
            vm.stub(logged, &format!("echo \"{logged} $*\" >> \"$CALLS\"\n[ \"{logged} $1\" != 'gh auth' ] || cat > /dev/null"));
        }
        // npm install --prefix <dir> …: a playwright-cli that writes down what it is asked, and
        // an agent's program that answers --version.
        vm.stub("npm", "echo \"npm $*\" >> \"$CALLS\"\nbin=\nwhile [ $# -gt 0 ]; do case \"$1\" in --prefix) dir=$2 ;; @openai/codex*) bin=codex ;; opencode-ai*) bin=opencode ;; esac; shift; done\nif [ -n \"$bin\" ]; then mkdir -p \"$dir/bin\"; printf '#!/bin/sh\\necho \"%s 1.0.0\"\\n' \"$bin\" > \"$dir/bin/$bin\"; chmod 755 \"$dir/bin/$bin\"; exit 0; fi\ncase \"$dir\" in */devbox/browser) ;; *) exit 0 ;; esac\nmkdir -p \"$dir/node_modules/.bin\"\nprintf '#!/bin/sh\\necho \"playwright-cli $* on ${PLAYWRIGHT_MCP_BROWSER:-unset}\" >> \"$CALLS\"\\n' > \"$dir/node_modules/.bin/playwright-cli\"\nchmod 755 \"$dir/node_modules/.bin/playwright-cli\"");
        // An extension that is not on Open VSX cannot be installed, which must not stop anything.
        vm.stub(
            "code-server",
            "echo \"code-server $*\" >> \"$CALLS\"\n[ \"$2\" != not.on-open-vsx ]",
        );
        vm.stub("claude", "true");
        // codex and opencode are what npm installed in the home, never this machine's own.
        for agent in ["codex", "opencode"] {
            vm.stub(agent, &format!("[ -x \"$FAKE_HOME/.local/bin/{agent}\" ] || exit 127\nexec \"$FAKE_HOME/.local/bin/{agent}\" \"$@\""));
        }
        // Swap: none yet, and a disk with 50 GiB free.
        vm.stub("swapon", "[ \"$1\" = --show ] || echo \"swapon $*\" >> \"$CALLS\"");
        vm.stub("df", "printf 'Avail\\n52428800\\n'");
        vm.stub("fallocate", "echo \"fallocate $*\" >> \"$CALLS\"\n: > \"$3\"");
        vm.stub("mkswap", "echo \"mkswap $*\" >> \"$CALLS\"");
        vm.stub("sysctl", "echo \"sysctl $*\" >> \"$CALLS\"");
        vm
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn home(&self, relative: &str) -> PathBuf {
        self.path("home").join(relative)
    }

    fn stub(&self, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.path("stubs").join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    /// Runs a script of the bundle as root would; returns whether it succeeded and what it printed.
    fn run(&self, script: &str) -> (bool, String) {
        self.run_with(script, &[])
    }

    fn run_with(&self, script: &str, args: &[&str]) -> (bool, String) {
        let real_path = std::env::var("PATH").unwrap();
        let output = Command::new("bash")
            .arg(self.path("bundle").join(script))
            .args(args)
            .env("PATH", format!("{}:{real_path}", self.path("stubs").display()))
            .env("REAL_PATH", &real_path)
            .env("STUBS", self.path("stubs"))
            .env("FAKE_HOME", self.path("home"))
            .env("CALLS", self.path("calls"))
            .env("DEVBOX_ROOT", self.path("root"))
            .env("TMPDIR", self.path("tmp"))
            .env("GIT_CONFIG_GLOBAL", self.home(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        (output.status.success(), text)
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.path("calls")).unwrap_or_default()
    }

    fn read(&self, relative: &str) -> String {
        let path = self.home(relative);
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// A file's SHA-256, as `sha256sum` prints it.
fn sum(path: &Path) -> String {
    let out = Command::new("sh")
        .arg("-c")
        .arg("sha256sum \"$1\" 2>/dev/null || shasum -a 256 \"$1\"")
        .arg("sh")
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap().to_owned()
}

fn provisioned() -> Vm {
    let vm = Vm::new();
    vm.write("bundle/env", "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS='claude codex'\nRELEASE='local-abc'\nREPO='example/devbox'\n");
    // What `devbox agents` writes is held by tests/rust/tests/suite/agents.rs: here, that it is run.
    vm.write("bundle/bin/devbox", "#!/bin/sh\necho \"devbox $*\" >> \"$CALLS\"\n");
    // Beside it, what `devbox up` writes for the installer: the release it is, and its checksum.
    vm.write(
        "bundle/bin/devbox.release",
        &format!("local-abc {}\n", sum(&vm.path("bundle/bin/devbox"))),
    );
    vm.write("bundle/github-token", "FAKE-github-token\n");
    vm.write("bundle/ntfy.toml", "version = 1\ntopic = \"devbox-FAKEtopicFAKEtopic12\"\n");
    vm
}

#[test]
fn rex_takes_every_keywords_of_devbox_s_actions() {
    let vm = provisioned();
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    // Rex takes an action's `keywords` as one string of words, and refuses the whole file for a
    // table (Rex 1.0.1: `field "keywords" must be a string, got table`)
    let lua = vm.read(".config/rex/devbox.lua");
    for line in lua.lines().filter(|line| line.trim_start().starts_with("keywords")) {
        let value =
            line.split_once('=').map_or("", |(_, value)| value.trim().trim_end_matches(','));
        assert!(
            value.starts_with('"') && value.ends_with('"'),
            "keywords must be a string: {line}"
        );
    }
}

#[test]
fn the_upgrade_brings_packages_that_need_a_new_one_and_removes_none() {
    let vm = provisioned();
    let (ok, out) = vm.run_with("root/devbox-root", &["upgrade"]);
    assert!(ok, "{out}");
    let calls = vm.calls();
    let upgrade = calls.lines().last().unwrap();
    assert!(calls.starts_with("apt-get update"), "{calls}");
    // A kernel update is a new package, which a plain `upgrade` holds back for ever.
    assert!(upgrade.ends_with(" --with-new-pkgs upgrade"), "{calls}");
    assert!(!calls.contains("dist-upgrade") && !calls.contains("autoremove"), "{calls}");
}

#[test]
#[allow(clippy::too_many_lines)] // everything the installer leaves, read top to bottom
fn the_installer_puts_everything_in_its_place_and_can_be_run_again() {
    let vm = provisioned();
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    assert!(out.ends_with("== services\n== rex\ndone\n"), "{out}");

    // The binary of this release, and the name people type.
    assert_eq!(mode(&vm.home(".local/lib/devbox/releases/local-abc/devbox")), 0o755);
    assert_eq!(
        std::fs::read_link(vm.home(".local/lib/devbox/current")).unwrap(),
        Path::new("releases/local-abc")
    );
    assert!(vm.home(".local/bin/devbox").exists());
    assert!(!vm.home(".local/bin/devbox-hub").exists() && !vm.home(".local/bin/agent").exists());
    assert!(!vm.path("bundle/github-token").exists(), "secrets are not left in the bundle");

    // code-server: bound for the gateway, with a password of its own behind it.
    let config = vm.read(".config/code-server/config.yaml");
    assert!(
        config.starts_with("bind-addr: 0.0.0.0:8080\nauth: password\npassword: ")
            && config.ends_with("\ncert: false\n"),
        "{config}"
    );
    assert_eq!(mode(&vm.home(".config/code-server/config.yaml")), 0o600);
    assert!(
        vm.read(".local/share/code-server/User/settings.json").contains("telemetry.telemetryLevel")
    );
    // devbox's defaults are the machine's settings too, under the user's own: no ports notice.
    let machine = vm.read(".local/share/code-server/Machine/settings.json");
    assert!(machine.contains("\"remote.autoForwardPortsSource\": \"hybrid\""), "{machine}");

    // Units, instructions, the one thing root lets devbox do.
    let mut units: Vec<String> = std::fs::read_dir(vm.home(".config/systemd/user"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    units.sort();
    let want = "devbox-alerts.service devbox-clean.service devbox-clean.timer devbox-context.service devbox-context.timer devbox-docker-proxy.service devbox-sync.service devbox-sync.timer";
    assert_eq!(units.join(" "), want);
    // The ntfy settings, the user's alone, and not left in the bundle.
    assert_eq!(mode(&vm.home(".config/devbox/ntfy.toml")), 0o600);
    assert!(!vm.path("bundle/ntfy.toml").exists());
    assert_eq!(mode(&vm.home(".local/bin/mac")), 0o755);
    assert!(vm.home(".local/lib/devbox/mac-bridge").exists());
    // Rex: devbox's actions, loaded from the init file once.
    assert!(vm.read(".config/rex/devbox.lua").contains("rex.action"));
    assert_eq!(vm.read(".config/rex/init.lua"), "require(\"devbox\")\n");
    // Each Rex terminal is a session: its line in ~/.bashrc, once.
    assert_eq!(vm.read(".bashrc").matches("# devbox: session").count(), 1);
    let sudoers = std::fs::read_to_string(vm.path("root/etc/sudoers.d/devbox")).unwrap();
    // A session of DevRex's enters its network through it: sudo gives way to the program.
    let (defaults, may) = sudoers.split_once("\ndev ").unwrap();
    assert!(
        defaults.ends_with(
            "\nDefaults!/usr/local/sbin/devbox-root !use_pty, !pam_session, !pam_setcred"
        ),
        "{sudoers}"
    );
    assert_eq!(
        may,
        "ALL=(root) NOPASSWD: /usr/local/sbin/devbox-set-clock, /usr/local/sbin/devbox-root\n"
    );
    // The other one does a few fixed things, with arguments it checks.
    let root = vm.path("root/usr/local/sbin/devbox-root");
    assert_eq!(mode(&root), 0o755);
    for args in [
        &["reboot"][..],
        &["rex-install", "1.0; reboot"],
        &["rex-install", "--purge"],
        &["code-server-fetch", "4.1.0", "../x"],
        &["session-net", "16384"],
        &["session-net", "1; reboot"],
        &["session-net-remove", "07"],
        &["session-enter", "3"],
        &[],
    ] {
        let refused = std::process::Command::new("sh").arg(&root).args(args).output().unwrap();
        assert_eq!(refused.status.code(), Some(2), "{args:?}");
    }
    // The system's own upgrade timers are off, and which were on is written down.
    assert_eq!(
        std::fs::read_to_string(vm.path("root/var/lib/devbox/apt-timers")).unwrap(),
        "apt-daily.timer\napt-daily-upgrade.timer\n"
    );
    // The one program the user may run as root takes a number and nothing else.
    let set_clock = vm.path("root/usr/local/sbin/devbox-set-clock");
    assert_eq!(mode(&set_clock), 0o755);
    let refused =
        std::process::Command::new("sh").arg(&set_clock).arg("1; reboot").output().unwrap();
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(mode(&vm.path("root/etc/sudoers.d/devbox")), 0o440);

    let calls = vm.calls();
    for call in [
        "apt-get install -y -qq git git-lfs gh ca-certificates curl",
        "apt-get install -y -qq docker.io docker-compose-v2 docker-buildx",
        "usermod -aG docker dev",
        "usermod -aG kvm dev",
        "npx --yes playwright@latest install-deps chromium webkit firefox",
        "systemctl enable --now code-server@dev",
        "npm install --global --silent --no-fund --no-audit --prefix",
        "gh auth login --with-token",
        "gh auth setup-git",
        "loginctl enable-linger dev",
        "systemctl --user enable --now devbox-context.timer",
        "systemctl --user enable --now devbox-clean.timer devbox-sync.timer devbox-docker-proxy.service",
        "devbox agents",
        "systemctl --user enable devbox-alerts.service",
        "systemctl disable --now apt-daily.timer apt-daily-upgrade.timer",
        "rex server install",
    ] {
        assert!(calls.contains(call), "{call}\n{calls}");
    }
    assert!(!calls.contains("devbox-hub"), "{calls}");
    assert!(
        calls.contains("@openai/codex") && !calls.contains("opencode-ai"),
        "only the agents that were asked for"
    );

    // Cleanup is on unless the user switched it off.
    assert!(!vm.home(".config/devbox/cleanup").exists());
    // A second provisioning: code-server keeps its password, and the session line is not added
    // again. Cleanup switched off is written down for the timer.
    vm.write("bundle/env", "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS='claude codex'\nRELEASE='local-abc'\nREPO='example/devbox'\nCLEANUP=off\n");
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    assert_eq!(vm.read(".config/devbox/cleanup"), "off\n");
    assert_eq!(vm.read(".bashrc").matches("# devbox: session").count(), 1);
    assert_eq!(vm.read(".config/rex/init.lua"), "require(\"devbox\")\n", "loaded once");
    assert_eq!(vm.read(".config/code-server/config.yaml"), config);
}

/// Swap is made once, and a VM that has some, has no room or cannot have any is left as it is.
#[test]
fn the_vm_gets_swap_once_where_it_can() {
    let made = |vm: &Vm| vm.calls().matches("swapon ").count();
    let fstab = |vm: &Vm| std::fs::read_to_string(vm.path("root/etc/fstab")).unwrap_or_default();
    let vm = provisioned();
    for _ in 0..2 {
        let (ok, out) = vm.run("install.sh");
        assert!(ok, "{out}");
        assert_eq!(made(&vm), 1, "{}", vm.calls());
        assert_eq!(fstab(&vm), "/swapfile none swap sw 0 0\n");
        assert_eq!(mode(&vm.path("root/swapfile")), 0o600);
    }

    for (what, stub, body) in [
        ("swap that is there", "swapon", "[ \"$1\" != --show ] || echo /dev/zram0"),
        ("a small disk", "df", "printf 'Avail\\n1048576\\n'"),
        ("a file system without swap files", "swapon", "[ \"$1\" = --show ]"),
    ] {
        let vm = provisioned();
        vm.stub(stub, body);
        let (ok, out) = vm.run("install.sh");
        assert!(ok, "{what}: {out}");
        assert!(!vm.path("root/swapfile").exists() && fstab(&vm).is_empty(), "{what}");
    }
}

/// What an agent needs to take a task to a pull request, on a VM with nothing of the user's: gh
/// from GitHub's repository, an author for commits, and git@github.com: addresses that work
/// without an SSH key. What the user has already is theirs and stays.
#[test]
fn agents_can_commit_and_push_and_what_the_user_set_up_stays() {
    let github = "echo \"gh $*\" >> \"$CALLS\"\ncase \"$*\" in\n  'auth login'*) cat >/dev/null ;;\n  'api user --jq '*noreply*) echo 7+dev@users.noreply.github.com ;;\n  'api user --jq '*) echo 'Dev Example' ;;\nesac";
    let git = |vm: &Vm, args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir("/")
            .env("GIT_CONFIG_GLOBAL", vm.home(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };

    let vm = provisioned();
    vm.stub("gh", github);
    vm.stub(
        "curl",
        "case \"$2\" in https://cli.github.com/*) echo FAKE-keyring > \"$4\" ;; *) exit 22 ;; esac",
    );
    for _ in 0..2 {
        vm.write("bundle/github-token", "FAKE-github-token\n");
        let (ok, out) = vm.run("install.sh");
        assert!(ok, "{out}");
        assert_eq!(git(&vm, &["config", "user.email"]), "7+dev@users.noreply.github.com\n");
        assert_eq!(git(&vm, &["config", "user.name"]), "Dev Example\n");
        assert_eq!(
            git(&vm, &["config", "--global", "--get-all", "url.https://github.com/.insteadOf"]),
            "git@github.com:\nssh://git@github.com/\n",
            "once each, however often it runs"
        );
        assert_eq!(
            std::fs::read_to_string(vm.path("root/etc/apt/sources.list.d/github-cli.list"))
                .unwrap(),
            "deb [arch=amd64 signed-by=/etc/apt/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main\n"
        );
    }

    // Eyes: the tool with its browsers and its skill, and a command that opens Chromium.
    let calls = vm.calls();
    for call in [
        "playwright-cli install-browser chromium on",
        "playwright-cli install-browser webkit on",
        "playwright-cli install --skills=claude --global on",
    ] {
        assert!(calls.contains(call), "{call}\n{calls}");
    }
    let command = vm.home(".local/bin/playwright-cli");
    assert_eq!(mode(&command), 0o755);
    let ran = Command::new(&command)
        .args(["open", "http://localhost:3000"])
        .env("HOME", vm.path("home"))
        .env("CALLS", vm.path("calls"))
        .env_remove("PLAYWRIGHT_MCP_BROWSER")
        .status();
    assert!(ran.unwrap().success());
    assert!(vm.calls().ends_with("playwright-cli open http://localhost:3000 on chromium\n"));

    // What is installed here is found from a shell that is not a login shell, too.
    for name in ["mac", "playwright-cli"] {
        assert_eq!(
            std::fs::read_link(vm.path("root/usr/local/bin").join(name)).unwrap(),
            vm.home(".local/bin").join(name)
        );
    }

    let theirs = provisioned();
    theirs.stub("gh", github);
    theirs.write("home/.gitconfig", "[user]\n\temail = me@example.com\n\tname = Me\n");
    theirs.write("home/.ssh/id_ed25519", "FAKE key\n");
    theirs
        .write("root/etc/apt/sources.list.d/gh.sources", "URIs: https://cli.github.com/packages\n");
    theirs.write("root/usr/bin/docker", "#!/bin/sh\n");
    let docker = theirs.path("root/usr/bin/docker");
    assert!(Command::new("chmod").arg("755").arg(&docker).status().unwrap().success());
    // Browsers that cannot be installed are worth a line, not a failure.
    theirs.stub("npx", "exit 1");
    let (ok, out) = theirs.run("install.sh");
    assert!(ok && out.contains("the browsers could not be installed"), "{out}");
    assert_eq!(theirs.read(".gitconfig"), "[user]\n\temail = me@example.com\n\tname = Me\n");
    assert!(!theirs.path("root/etc/apt/sources.list.d/github-cli.list").exists());
    assert!(!theirs.home(".local/bin/playwright-cli").exists(), "doctor looks for it");
    assert!(!theirs.calls().contains("docker.io"), "{}", theirs.calls());
}

#[test]
fn the_distribution_s_docker_from_before_buildx_gets_buildx_and_another_docker_is_left_alone() {
    // A VM provisioned before Buildx was installed: the distribution's Docker with Compose and
    // without Buildx. Only the missing plugin is added.
    let vm = provisioned();
    vm.write("root/usr/bin/docker", "#!/bin/sh\n[ \"$1\" != buildx ]\n");
    assert!(
        Command::new("chmod")
            .arg("755")
            .arg(vm.path("root/usr/bin/docker"))
            .status()
            .unwrap()
            .success()
    );
    vm.write("root/var/lib/dpkg/info/docker.io.list", "/usr/bin/docker\n");
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    let calls = vm.calls();
    assert!(calls.contains("apt-get install -y -qq docker-buildx\n"), "{calls}");
    assert!(!calls.contains("docker.io") && !calls.contains("docker-compose-v2"), "{calls}");

    // The same Docker from anywhere else (Docker's own packages, a snap): its plugins are its
    // owner's, and nothing is installed beside it.
    let theirs = provisioned();
    theirs.write("root/usr/bin/docker", "#!/bin/sh\nexit 1\n");
    assert!(
        Command::new("chmod")
            .arg("755")
            .arg(theirs.path("root/usr/bin/docker"))
            .status()
            .unwrap()
            .success()
    );
    let (ok, out) = theirs.run("install.sh");
    assert!(ok, "{out}");
    assert!(!theirs.calls().contains("apt-get install -y -qq docker"), "{}", theirs.calls());
}

#[test]
fn claude_sessions_connect_to_remote_control_and_shells_start_in_code() {
    let vm = provisioned();
    for _ in 0..2 {
        let (ok, out) = vm.run("install.sh");
        assert!(ok, "{out}");
        let settings: serde_json::Value =
            serde_json::from_str(&vm.read(".claude/settings.json")).unwrap();
        assert_eq!(settings["remoteControlAtStartup"], true);
        // once, however many times it runs
        assert_eq!(vm.read(".bashrc").matches("# devbox: start in ~/code").count(), 1);
    }
    // the user's choice is kept, and the rest of their settings with it
    vm.write(
        "home/.claude/settings.json",
        "{\"model\": \"opus\", \"remoteControlAtStartup\": false}\n",
    );
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    let settings: serde_json::Value =
        serde_json::from_str(&vm.read(".claude/settings.json")).unwrap();
    assert_eq!(
        (settings["remoteControlAtStartup"].as_bool(), settings["model"].as_str()),
        (Some(false), Some("opus"))
    );
    // a file that is not JSON is left as it is
    vm.write("home/.claude/settings.json", "not json\n");
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    assert_eq!(vm.read(".claude/settings.json"), "not json\n");
}

#[test]
fn the_users_commands_are_found_from_a_shell_that_is_not_a_login_shell() {
    let vm = provisioned();
    // an agent installed in the user's bin, and a codex of someone else's in /usr/local/bin
    vm.write("home/.local/bin/claude", "#!/bin/sh\n");
    vm.write("home/.local/bin/codex", "#!/bin/sh\n");
    for program in ["home/.local/bin/claude", "home/.local/bin/codex"] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(vm.path(program), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    vm.write("root/usr/local/bin/codex", "#!/bin/sh\necho theirs\n");
    for _ in 0..2 {
        let (ok, out) = vm.run("install.sh");
        assert!(ok, "{out}");
        for name in ["devbox", "claude"] {
            assert_eq!(
                std::fs::read_link(vm.path(&format!("root/usr/local/bin/{name}"))).unwrap(),
                vm.home(&format!(".local/bin/{name}")),
                "{name}"
            );
        }
        assert_eq!(
            std::fs::read_to_string(vm.path("root/usr/local/bin/codex")).unwrap(),
            "#!/bin/sh\necho theirs\n",
            "what is not devbox's link is left alone"
        );
        assert!(!vm.path("root/usr/local/bin/opencode").exists(), "only what is installed");
    }
}

#[test]
fn an_unknown_user_or_agent_stops_the_installer_before_it_changes_anything() {
    let vm = provisioned();
    vm.write(
        "bundle/env",
        "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS='gemini'\nRELEASE='x'\nREPO='example/devbox'\n",
    );
    let (ok, out) = vm.run("install.sh");
    assert!(!ok && out.contains("unknown agent: gemini"), "{out}");
    vm.stub("getent", "true");
    let (ok, out) = vm.run("install.sh");
    assert!(!ok && out.contains("there is no user dev in this devbox"), "{out}");
}

#[test]
fn the_example_dotfiles_are_applied_as_their_manifest_says() {
    let vm = provisioned();
    assert!(vm.run("install.sh").0);
    // What `devbox up` does first: the checkout, and the manifest read into dotfiles.env.
    copy_dir(&devbox_tests::repo("tests/fixtures/dotfiles"), &vm.home("dotfiles"));
    let manifest = devbox_core::config::dotfiles_manifest(
        "devbox.toml",
        &devbox_tests::read("tests/fixtures/dotfiles/devbox.toml"),
    )
    .unwrap();
    assert_eq!(manifest.warnings, [] as [&str; 0]);
    vm.write("bundle/dotfiles.env", "PACKAGES='fd-find htop'\nINSTALL='install.sh'\nBASHRC='bashrc'\nGITCONFIG='gitconfig'\nSETTINGS='code-server/settings.json'\nKEYBINDINGS='code-server/keybindings.json'\nEXTENSIONS='code-server/extensions.txt'\nINSTRUCTIONS='agents/AGENTS.md'\nSKILLS='agents/skills'\nCONTEXT_DIR='context'\nREX_ACTIONS='rex/actions.lua'\n");
    std::fs::write(vm.home(".bashrc"), "# the distribution's own\n").unwrap();
    // Commands of the user's: one that is new, one the system has, one somebody put there.
    for name in ["mine", "systems", "theirs"] {
        vm.write(&format!("home/.local/bin/{name}"), "#!/bin/sh\n");
        assert!(
            Command::new("chmod")
                .arg("755")
                .arg(vm.home(&format!(".local/bin/{name}")))
                .status()
                .unwrap()
                .success()
        );
    }
    vm.write("root/usr/bin/systems", "the system's\n");
    vm.write("root/usr/local/bin/theirs", "somebody's\n");
    vm.write("home/.local/bin/devbox", "#!/bin/sh\necho \"devbox $*\" >> \"$CALLS\"\n");
    assert!(
        Command::new("chmod")
            .arg("755")
            .arg(vm.home(".local/bin/devbox"))
            .status()
            .unwrap()
            .success()
    );

    for run in 1..=2 {
        let (ok, out) = vm.run("dotfiles.sh");
        assert!(ok, "{out}");
        assert!(
            out.contains("not.on-open-vsx is not on Open VSX; skipped") && out.ends_with("done\n"),
            "{out}"
        );
        // What it installed is the user's setup: it says so for the cleanup, which would
        // otherwise take a global install nobody's terminal made for drift.
        assert_eq!(
            std::fs::read_to_string(vm.home(".local/state/devbox/drift-accept")).unwrap(),
            "done\n"
        );
        // Links, so an edit in either place is the same file.
        let dotfiles = vm.home("dotfiles");
        assert_eq!(
            std::fs::read_link(vm.home(".local/share/code-server/User/settings.json")).unwrap(),
            dotfiles.join("code-server/settings.json")
        );
        assert_eq!(
            std::fs::read_link(vm.home(".local/share/code-server/User/keybindings.json")).unwrap(),
            dotfiles.join("code-server/keybindings.json")
        );
        // Instructions, skills and hooks: devbox agents, held by tests/rust/tests/suite/agents.rs.
        assert_eq!(
            vm.calls().matches("devbox agents").count(),
            run + 1,
            "install.sh, then each run: {}",
            vm.calls()
        );
        // Sourced and included once, however often it is applied.
        assert_eq!(
            vm.read(".bashrc"),
            "# the distribution's own\n[ -f ~/dotfiles/bashrc ] && . ~/dotfiles/bashrc\n"
        );
        assert_eq!(vm.read(".gitconfig").matches("dotfiles/gitconfig").count(), 1);
        // The user's Rex actions, loaded after devbox's.
        assert_eq!(
            std::fs::read_link(vm.home(".config/rex/dotfiles.lua")).unwrap(),
            dotfiles.join("rex/actions.lua")
        );
        assert_eq!(vm.read(".config/rex/init.lua"), "require(\"devbox\")\nrequire(\"dotfiles\")\n");
        // The user's commands are found from every shell, and nothing else is hidden by them.
        let pinned = vm.path("root/usr/local/bin");
        assert_eq!(std::fs::read_link(pinned.join("mine")).unwrap(), vm.home(".local/bin/mine"));
        assert!(!pinned.join("systems").exists());
        assert_eq!(std::fs::read_to_string(pinned.join("theirs")).unwrap(), "somebody's\n");
        // The install hook runs on every provisioning, as the user.
        assert_eq!(vm.read(".local/share/example/runs").lines().count(), run);
    }
    let calls = vm.calls();
    assert!(calls.contains("apt-get install -y -qq fd-find htop"), "{calls}");
    assert!(calls.contains("code-server --install-extension rust-lang.rust-analyzer"), "{calls}");
    assert!(!calls.contains("--install-extension #"), "{calls}");
}

/// The bundle may still hold the `bin/devbox` a provision under another release pushed, while
/// this provision pushes none (the VM has its release already): an installer that copied
/// whatever was there would install that devbox under this release's name. The installer
/// takes `bin/devbox` only with the marker this provision wrote beside it (the release and the
/// file's checksum), and checks both.
#[test]
fn a_devbox_an_earlier_install_left_in_the_bundle_is_never_installed() {
    let env =
        "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS=''\nRELEASE='v1.2.0'\nREPO='example/devbox'\n";
    let real = "#!/bin/sh\necho 'devbox 1.2.0'\n";
    let stale = "#!/bin/sh\necho 'devbox 1.1.0'\n";
    let installed = ".local/lib/devbox/releases/v1.2.0/devbox";

    // The VM has v1.2.0 (the gateway's wake brought it); the bundle has what an earlier
    // provision left, and no marker.
    let vm = Vm::new();
    vm.write("bundle/env", env);
    vm.write("bundle/bin/devbox", stale);
    vm.write(&format!("home/{installed}"), real);
    Command::new("chmod").arg("755").arg(vm.home(installed)).status().unwrap();
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    assert_eq!(vm.read(installed), real, "the earlier install's devbox was installed as v1.2.0");
    assert!(!vm.calls().contains("/releases/download/"), "{}", vm.calls());

    // A file there under the release's name that is not that release is downloaded again,
    // checked, and replaced.
    let vm = Vm::new();
    vm.write("bundle/env", env);
    vm.write(&format!("home/{installed}"), stale);
    Command::new("chmod").arg("755").arg(vm.home(installed)).status().unwrap();
    vm.write("release/devbox", real);
    let packed = |args: &[&str]| {
        let status =
            Command::new(args[0]).args(&args[1..]).current_dir(vm.path("release")).status();
        assert!(status.unwrap().success(), "{args:?}");
    };
    packed(&["chmod", "755", "devbox"]);
    packed(&["tar", "-czf", "devbox-vm-linux-amd64.tar.gz", "devbox"]);
    packed(&[
        "sh",
        "-c",
        "(sha256sum devbox-vm-linux-amd64.tar.gz 2>/dev/null || shasum -a 256 devbox-vm-linux-amd64.tar.gz) > devbox-vm-linux-amd64.tar.gz.sha256",
    ]);
    vm.stub("curl", &format!("echo \"curl $2\" >> \"$CALLS\"\ncase \"$2\" in https://github.com/example/devbox/releases/download/v1.2.0/*) cp \"{}/${{2##*/}}\" \"$4\" ;; *) exit 22 ;; esac", vm.path("release").display()));
    vm.stub("sha256sum", "if [ -x /usr/bin/sha256sum ]; then exec /usr/bin/sha256sum \"$@\"; else exec shasum -a 256 \"$@\"; fi");
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    assert_eq!(vm.read(installed), real, "{out}");

    // What this provision brought is installed: the marker names the release and the checksum.
    let vm = Vm::new();
    vm.write("bundle/env", env);
    vm.write("bundle/bin/devbox", real);
    vm.write(
        "bundle/bin/devbox.release",
        &format!("v1.2.0 {}\n", sum(&vm.path("bundle/bin/devbox"))),
    );
    vm.stub("sha256sum", "if [ -x /usr/bin/sha256sum ]; then exec /usr/bin/sha256sum \"$@\"; else exec shasum -a 256 \"$@\"; fi");
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    assert_eq!(vm.read(installed), real);

    // A marker for another release, or for another file, stops the install and installs nothing.
    for marker in [
        format!("v1.1.0 {}\n", sum(&vm.path("bundle/bin/devbox"))),
        format!("v1.2.0 {}\n", "0".repeat(64)),
    ] {
        let vm = Vm::new();
        vm.write("bundle/env", env);
        vm.write("bundle/bin/devbox", real);
        vm.write("bundle/bin/devbox.release", &marker);
        vm.stub("sha256sum", "if [ -x /usr/bin/sha256sum ]; then exec /usr/bin/sha256sum \"$@\"; else exec shasum -a 256 \"$@\"; fi");
        let (ok, out) = vm.run("install.sh");
        assert!(!ok && out.contains("nothing of it was installed"), "{marker}{out}");
        assert!(!vm.home(installed).exists(), "{marker}");
    }
}

/// Without binaries from the host, the installer downloads the release's archive for the VM,
/// checks it against its checksum and unpacks it as the user.
#[test]
fn the_release_is_downloaded_checked_and_unpacked_when_the_host_brought_no_binaries() {
    let vm = provisioned();
    std::fs::remove_dir_all(vm.path("bundle/bin")).unwrap();
    vm.write(
        "bundle/env",
        "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS=''\nRELEASE='v1.2.3'\nREPO='example/devbox'\n",
    );
    // The release, as it is packaged: a devbox that says which it is,
    // which is how a second install knows it has it.
    vm.write("release/devbox", "#!/bin/sh\necho 'devbox 1.2.3'\n");
    let packed = |args: &[&str]| {
        let status =
            Command::new(args[0]).args(&args[1..]).current_dir(vm.path("release")).status();
        assert!(status.unwrap().success(), "{args:?}");
    };
    packed(&["chmod", "755", "devbox"]);
    packed(&["tar", "-czf", "devbox-vm-linux-amd64.tar.gz", "devbox"]);
    packed(&[
        "sh",
        "-c",
        "(sha256sum devbox-vm-linux-amd64.tar.gz 2>/dev/null || shasum -a 256 devbox-vm-linux-amd64.tar.gz) > devbox-vm-linux-amd64.tar.gz.sha256",
    ]);
    // curl -fsSL <url> -o <file>: the files of that release, and nothing else.
    let release = vm.path("release");
    vm.stub("curl", &format!("echo \"curl $2\" >> \"$CALLS\"\ncase \"$2\" in https://github.com/example/devbox/releases/download/v1.2.3/*) cp \"{}/${{2##*/}}\" \"$4\" ;; *) exit 22 ;; esac", release.display()));
    vm.stub("sha256sum", "if [ -x /usr/bin/sha256sum ]; then exec /usr/bin/sha256sum \"$@\"; else exec shasum -a 256 \"$@\"; fi");

    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    let installed = vm.home(".local/lib/devbox/releases/v1.2.3");
    assert_eq!(mode(&installed.join("devbox")), 0o755);
    assert_eq!(
        std::fs::read_link(vm.home(".local/lib/devbox/current")).unwrap(),
        Path::new("releases/v1.2.3")
    );
    let calls = vm.calls();
    assert!(calls.contains("curl https://github.com/example/devbox/releases/download/v1.2.3/devbox-vm-linux-amd64.tar.gz\n"), "{calls}");
    assert!(calls.contains("curl https://github.com/example/devbox/releases/download/v1.2.3/devbox-vm-linux-amd64.tar.gz.sha256\n"), "{calls}");

    // A second run (with the secrets `devbox up` hands over each time) finds the release there
    // and downloads nothing.
    let downloads = calls.matches("/releases/download/").count();
    vm.write("bundle/github-token", "FAKE-github-token\n");
    let (ok, out) = vm.run("install.sh");
    assert!(ok, "{out}");
    assert_eq!((downloads, vm.calls().matches("/releases/download/").count()), (2, 2));

    // An archive that is not the one its checksum names is not unpacked.
    let other = provisioned();
    std::fs::remove_dir_all(other.path("bundle/bin")).unwrap();
    other.write(
        "bundle/env",
        "DEVBOX_USER='dev'\nCODE_PORT=8080\nAGENTS=''\nRELEASE='v1.2.3'\nREPO='example/devbox'\n",
    );
    std::fs::write(
        release.join("devbox-vm-linux-amd64.tar.gz.sha256"),
        format!("{}  devbox-vm-linux-amd64.tar.gz\n", "0".repeat(64)),
    )
    .unwrap();
    other.stub("curl", &format!("cp \"{}/${{2##*/}}\" \"$4\"", release.display()));
    other.stub("sha256sum", "if [ -x /usr/bin/sha256sum ]; then exec /usr/bin/sha256sum \"$@\"; else exec shasum -a 256 \"$@\"; fi");
    let (ok, out) = other.run("install.sh");
    assert!(!ok && !other.home(".local/lib/devbox/releases/v1.2.3/devbox").exists(), "{out}");
}

const HUB_KEY: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";

/// A VM for the metrics agent: `devbox-root` in its place, Beszel's release as a file that
/// `curl` copies, and stand-ins for what asks the system. Returns the archive's SHA-256.
fn metrics_vm() -> (Vm, String) {
    let vm = Vm::new();
    // As install.sh leaves it: root's, and a program.
    let root = vm.path("root/usr/local/sbin/devbox-root");
    std::fs::copy(vm.path("bundle/root/devbox-root"), &root).unwrap();
    assert!(Command::new("chmod").arg("755").arg(&root).status().unwrap().success());
    vm.write("release/beszel-agent", "#!/bin/sh\necho agent\n");
    vm.write("release/beszel-agent-launcher.sh", "#!/bin/sh\necho not wanted\n");
    let tar = Command::new("tar")
        .args([
            "-czf",
            "beszel-agent_linux_amd64.tar.gz",
            "beszel-agent",
            "beszel-agent-launcher.sh",
        ])
        .current_dir(vm.path("release"))
        .status();
    assert!(tar.unwrap().success());
    let sum = Command::new("sha256sum")
        .arg(vm.path("release/beszel-agent_linux_amd64.tar.gz"))
        .output()
        .unwrap();
    let sum = String::from_utf8(sum.stdout).unwrap()[..64].to_owned();
    // curl … -o <file> <url>: that release's file, and nothing else.
    vm.stub("curl", &format!("for last; do :; done\necho \"curl $last\" >> \"$CALLS\"\nwhile [ \"$1\" != -o ]; do shift; done\ncase \"$last\" in https://github.com/henrygd/beszel/releases/download/v0.21.2/beszel-agent_linux_amd64.tar.gz) cp \"{}/beszel-agent_linux_amd64.tar.gz\" \"$2\" ;; *) echo 'curl: (22) The requested URL returned error: 404' >&2; exit 22 ;; esac", vm.path("release").display()));
    // The user is there once it was added; nothing listens; the agent answers when it runs.
    vm.stub(
        "id",
        "[ \"$2\" != devbox-metrics ] || [ -e \"$DEVBOX_ROOT/user\" ] || exit 1\necho 1000",
    );
    vm.stub("useradd", "echo \"useradd $*\" >> \"$CALLS\"\n: > \"$DEVBOX_ROOT/user\"");
    vm.stub("userdel", "echo \"userdel $*\" >> \"$CALLS\"\nrm -f \"$DEVBOX_ROOT/user\"");
    vm.stub("ss", "cat \"$DEVBOX_ROOT/listening\" 2>/dev/null");
    vm.stub("timeout", "[ ! -e \"$DEVBOX_ROOT/silent\" ] && [ -x \"$DEVBOX_ROOT/usr/local/lib/devbox-metrics/current/beszel-agent\" ] && printf 'SSH-2.0-beszel_%s\\r\\n' \"$(basename \"$(readlink \"$DEVBOX_ROOT/usr/local/lib/devbox-metrics/current\")\")\"");
    vm.stub("sleep", "true");
    vm.stub(
        "systemctl",
        // listing the timers reads, and is not a call that changes something
        "[ \"$1\" != list-timers ] || { cat \"$DEVBOX_ROOT/timers\" 2>/dev/null; exit 0; }\necho \"systemctl $*\" >> \"$CALLS\"\n[ \"$1\" != is-active ] || echo active",
    );
    (vm, sum)
}

fn metrics_on<'a>(sum: &'a str, version: &'a str) -> [&'a str; 7] {
    ["on", "ssh-ed25519", HUB_KEY, version, sum, sum, "[Unit]\nDescription=the unit"]
}

#[test]
fn the_metrics_agent_is_installed_from_the_pinned_file_and_removed_again() {
    let (vm, sum) = metrics_vm();
    let lib = vm.path("root/usr/local/lib/devbox-metrics");
    let (ok, out) = vm.run_with("metrics/metrics.sh", &metrics_on(&sum, "0.21.2"));
    assert!(ok, "{out}");
    assert_eq!(out, "version=0.21.2\nbanner=SSH-2.0-beszel_0.21.2\n");
    assert_eq!(std::fs::read_link(lib.join("current")).unwrap(), Path::new("0.21.2"));
    assert_eq!(mode(&lib.join("0.21.2/beszel-agent")), 0o755);
    assert!(!lib.join("0.21.2/beszel-agent-launcher.sh").exists(), "only the agent is unpacked");
    let env = std::fs::read_to_string(vm.path("root/etc/devbox/metrics.env")).unwrap();
    assert_eq!(env, format!("KEY=\"ssh-ed25519 {HUB_KEY}\"\n"));
    let unit = vm.path("root/etc/systemd/system/devbox-metrics.service");
    assert_eq!(std::fs::read_to_string(&unit).unwrap(), "[Unit]\nDescription=the unit\n");
    assert_eq!((mode(&unit), mode(&vm.path("root/etc/devbox/metrics.env"))), (0o644, 0o644));
    let calls = vm.calls();
    for call in [
        "useradd --system --user-group --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin devbox-metrics\n",
        "usermod -aG docker,systemd-journal devbox-metrics\n",
        "systemctl daemon-reload\nsystemctl enable devbox-metrics.service\n",
        "curl https://github.com/henrygd/beszel/releases/download/v0.21.2/beszel-agent_linux_amd64.tar.gz\nsystemctl restart devbox-metrics.service\n",
    ] {
        assert!(calls.contains(call), "{call}: {calls}");
    }
    let (ok, out) = vm.run_with("metrics/metrics.sh", &["state"]);
    assert!(ok, "{out}");
    assert_eq!(
        out,
        "unit=yes\nactive=active\nversion=0.21.2\nbanner=SSH-2.0-beszel_0.21.2\ntaken=\n"
    );

    // Again, with another key: the key changes, and nothing is downloaded or added twice.
    let other = HUB_KEY.replace("BwcH", "CAgI");
    let mut again = metrics_on(&sum, "0.21.2");
    again[2] = &other;
    let (ok, out) = vm.run_with("metrics/metrics.sh", &again);
    assert!(ok, "{out}");
    let env = std::fs::read_to_string(vm.path("root/etc/devbox/metrics.env")).unwrap();
    assert_eq!(env, format!("KEY=\"ssh-ed25519 {other}\"\n"));
    let calls = vm.calls();
    assert_eq!((calls.matches("curl ").count(), calls.matches("useradd ").count()), (1, 1));

    // What is not a key, a version or a checksum gets nowhere.
    for (bad, said) in [
        (["on", "ssh-rsa", HUB_KEY, "0.21.2", &sum, &sum, "u"], "not an ed25519 key"),
        (["on", "ssh-ed25519", "AAAA\"\nX=1", "0.21.2", &sum, &sum, "u"], "not a key"),
    ] {
        let (ok, out) = vm.run_with("metrics/metrics.sh", &bad);
        assert!(!ok && out.contains(said), "{out}");
    }
    for bad in [
        ["metrics-install", "../../etc", "amd64", &sum],
        ["metrics-install", "latest", "amd64", &sum],
        ["metrics-install", "0.21.2", "amd64/../x", &sum],
        ["metrics-install", "0.21.2", "amd64", "abc"],
    ] {
        let (ok, out) = vm.run_with("root/devbox-root", &bad);
        assert!(!ok && out.contains("devbox-root: not a"), "{bad:?}: {out}");
    }
    assert_eq!(std::fs::read_to_string(vm.path("root/etc/devbox/metrics.env")).unwrap(), env);

    // Off: the service, the files, the state and the user.
    std::fs::create_dir_all(vm.path("root/var/lib/devbox-metrics")).unwrap();
    let (ok, out) = vm.run_with("metrics/metrics.sh", &["off"]);
    assert!(ok && out == "removed=yes\n", "{out}");
    for gone in [
        "usr/local/lib/devbox-metrics",
        "var/lib/devbox-metrics",
        "etc/devbox/metrics.env",
        "etc/systemd/system/devbox-metrics.service",
        "user",
    ] {
        assert!(!vm.path("root").join(gone).exists(), "{gone} is still there");
    }
    let calls = vm.calls();
    assert!(calls.contains("systemctl disable --now devbox-metrics.service\n"), "{calls}");
    assert!(calls.ends_with("userdel devbox-metrics\n"), "{calls}");
    let (_, out) = vm.run_with("metrics/metrics.sh", &["state"]);
    assert_eq!(out, "unit=no\ntaken=\n");
    // And off where there is nothing is no failure.
    assert!(vm.run_with("metrics/metrics.sh", &["off"]).0);
}

#[test]
fn a_file_that_is_not_the_pinned_one_is_not_unpacked() {
    let (vm, sum) = metrics_vm();
    let lib = vm.path("root/usr/local/lib/devbox-metrics");
    let wrong = "0".repeat(64);
    let (ok, out) =
        vm.run_with("root/devbox-root", &["metrics-install", "0.21.2", "amd64", &wrong]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("is not the file that was pinned") && out.contains("nothing was installed"),
        "{out}"
    );
    assert!(!lib.join("0.21.2").exists() && !lib.join("current").exists());
    assert_eq!(std::fs::read_dir(vm.path("tmp")).unwrap().count(), 0, "the download is gone");

    // `on` with it: everything but the agent is in place, which is said with exit code 4.
    let args = metrics_on(&wrong, "0.21.2");
    let output = |args: &[&str]| vm.run_with("metrics/metrics.sh", args);
    let (ok, out) = output(&args);
    assert!(!ok && out.starts_with("version=\n"), "{out}");
    assert!(vm.path("root/etc/systemd/system/devbox-metrics.service").exists());
    assert!(!vm.calls().contains("systemctl restart"), "nothing to start");
    // No download at all (a version GitHub does not have) goes the same way.
    let (ok, out) = output(&metrics_on(&sum, "0.21.3"));
    assert!(!ok && out.contains("version=\n") && out.contains("curl: (22)"), "{out}");
    // Once the right file is there, the same call finishes the installation.
    let (ok, out) = output(&metrics_on(&sum, "0.21.2"));
    assert!(ok, "{out}");
}

#[test]
fn versions_of_the_agent_are_kept_one_back_and_gone_back_to() {
    let (vm, sum) = metrics_vm();
    let lib = vm.path("root/usr/local/lib/devbox-metrics");
    for old in ["0.19.0", "0.20.0"] {
        vm.write(&format!("root/usr/local/lib/devbox-metrics/{old}/beszel-agent"), "#!/bin/sh\n");
        let made =
            Command::new("chmod").arg("755").arg(lib.join(old).join("beszel-agent")).status();
        assert!(made.unwrap().success());
    }
    assert!(vm.run_with("root/devbox-root", &["metrics-use", "0.20.0"]).0);
    let (ok, out) = vm.run_with("root/devbox-root", &["metrics-install", "0.21.2", "amd64", &sum]);
    assert!(ok, "{out}");
    assert_eq!(std::fs::read_link(lib.join("current")).unwrap(), Path::new("0.21.2"));
    assert!(lib.join("0.20.0/beszel-agent").exists() && !lib.join("0.19.0").exists());
    let (ok, out) = vm.run_with("root/devbox-root", &["metrics-use", "0.20.0"]);
    assert!(ok, "{out}");
    assert_eq!(std::fs::read_link(lib.join("current")).unwrap(), Path::new("0.20.0"));
    let (ok, out) = vm.run_with("root/devbox-root", &["metrics-use", "0.19.0"]);
    assert!(!ok && out.contains("beszel-agent 0.19.0 is not installed"), "{out}");
    assert!(vm.run_with("root/devbox-root", &["metrics-restart"]).0);
    assert!(vm.calls().ends_with("systemctl restart devbox-metrics.service\n"));
}

#[test]
fn an_agent_somebody_else_installed_on_the_port_is_named_and_nothing_is_changed() {
    let (vm, sum) = metrics_vm();
    vm.write("root/listening", "LISTEN 0      4096               *:45876            *:*    users:((\"beszel-agent\",pid=812,fd=7))\n");
    vm.write("root/proc/812/cgroup", "0::/system.slice/beszel-agent.service\n");
    let (ok, out) = vm.run_with("metrics/metrics.sh", &metrics_on(&sum, "0.21.2"));
    assert!(!ok, "{out}");
    assert_eq!(out, "taken=beszel-agent.service beszel-agent 812 -\n");
    assert_eq!(vm.calls(), "", "nothing was run");
    assert!(!vm.path("root/etc/devbox").exists() && !vm.path("root/etc/systemd").exists());
    // The timer that updates it is named with it; another timer is not.
    vm.write("root/timers", "Wed 2026-12-16 15:56:15 UTC 3h 15min Wed 2026-12-16 01:47:06 UTC 2h 51min ago motd-news.timer motd-news.service\n- - Mon 2026-12-15 03:00:00 UTC 1d ago beszel-agent-update.timer beszel-agent-update.service\n");
    let (_, out) = vm.run_with("metrics/metrics.sh", &["state"]);
    assert_eq!(
        out,
        "unit=no\ntaken=beszel-agent.service beszel-agent 812 beszel-agent-update.timer\n"
    );
    assert_eq!(vm.calls(), "", "nothing was run");

    // After a yes from the user: the unit and its timer stopped and disabled, their files kept.
    let (ok, out) = vm.run_with(
        "metrics/metrics.sh",
        &["free", "beszel-agent.service", "812", "beszel-agent-update.timer"],
    );
    assert!(ok && out == "freed=yes\n", "{out}");
    assert_eq!(
        vm.calls(),
        "systemctl disable --now beszel-agent.service\nsystemctl disable --now beszel-agent-update.timer\n"
    );

    // A program no unit started; and devbox's own agent, which is nobody else.
    vm.write("root/proc/812/cgroup", "0::/user.slice/user-1000.slice/session-3.scope\n");
    let (_, out) = vm.run_with("metrics/metrics.sh", &["state"]);
    assert_eq!(out, "unit=no\ntaken=- beszel-agent 812 -\n");
    // One whose stopping the user agreed to is ended by its pid.
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id().to_string();
    let (ok, out) = vm.run_with("metrics/metrics.sh", &["free", "-", &pid, "-"]);
    assert!(ok && out == "freed=yes\n", "{out}");
    assert!(!child.wait().unwrap().success(), "it was ended");
    vm.write("root/proc/812/cgroup", "0::/system.slice/devbox-metrics.service\n");
    let (ok, out) = vm.run_with("metrics/metrics.sh", &metrics_on(&sum, "0.21.2"));
    assert!(ok, "{out}");

    // An agent that starts and says nothing: exit code 5.
    vm.write("root/silent", "");
    let (ok, out) = vm.run_with("metrics/metrics.sh", &metrics_on(&sum, "0.21.2"));
    assert!(!ok && out == "version=0.21.2\nbanner=\n", "{out}");
}

/// An agent that does not run is put back, with only the install scripts it needs allowed;
/// one that runs is left alone; and npm's leftovers from an install that stopped partway go.
#[test]
fn agents_that_do_not_run_are_put_back_with_only_their_own_scripts_allowed() {
    let vm = Vm::new();
    vm.write("home/.local/lib/node_modules/@openai/.codex-TQiprg2w/package.json", "{}\n");
    vm.write("home/.local/lib/node_modules/.opencode-ai-AbCd1234/package.json", "{}\n");
    vm.write("home/.local/lib/node_modules/opencode-ai/package.json", "{}\n");
    let (ok, said) = vm.run_with("agents.sh", &["dev", "claude", "codex", "opencode"]);
    assert!(ok, "{said}");
    let calls = vm.calls();
    let installs: Vec<&str> =
        calls.lines().filter(|line| line.starts_with("npm install")).collect();
    assert_eq!(
        installs,
        [
            "npm install --global --silent --no-fund --no-audit --prefix ".to_owned()
                + &vm.home(".local").display().to_string()
                + " @openai/codex",
            "npm install --global --silent --no-fund --no-audit --prefix ".to_owned()
                + &vm.home(".local").display().to_string()
                + " --allow-scripts=opencode-ai opencode-ai",
        ],
        "{calls}"
    );
    assert!(!vm.home(".local/lib/node_modules/@openai/.codex-TQiprg2w").exists());
    assert!(!vm.home(".local/lib/node_modules/.opencode-ai-AbCd1234").exists());
    assert!(vm.home(".local/lib/node_modules/opencode-ai/package.json").exists());

    // Run again, everything runs: nothing is installed.
    std::fs::remove_file(vm.path("calls")).unwrap();
    let (ok, said) = vm.run_with("agents.sh", &["dev", "claude", "codex", "opencode"]);
    assert!(ok, "{said}");
    assert!(!vm.calls().contains("npm install"), "{}", vm.calls());
}
