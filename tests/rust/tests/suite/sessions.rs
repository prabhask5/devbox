//! Sessions leave nothing behind (`devbox_core::sessions`): a Rex terminal's session is recorded
//! when its shell starts, and what it made is removed once its terminal is gone and nothing of it
//! runs; what it did not make is never removed, and work is never lost. Each test takes a
//! picture of the home and the temporary directories before a session and after its cleanup,
//! and every difference must be removed, under a limit, in the drift list, or devbox's own record.
//!
//! The machine is the sandbox's: real files and real git in a temporary directory, with `docker`,
//! `rex`, `crontab`, `npm`, `pnpm`, `journalctl`, `systemctl` and `sudo` as stand-ins that write
//! down how they were called and answer what the test says.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use devbox_core::config::{DotfilesClean, dotfiles_manifest};
use devbox_core::sessions::{self, CleanOptions, CleanReport, HookInput, State, Terminals};
use devbox_tests::sandbox::Sandbox;

const ONE: &str = "01a26005-0000-7000-8000-000000000001";
const TWO: &str = "01a26005-0000-7000-8000-000000000002";
const MIB: usize = 1 << 20;

struct Vm {
    sandbox: Sandbox,
    open: Vec<String>,
}

impl Vm {
    fn new() -> Self {
        let mut sandbox = Sandbox::new();
        sandbox.only_tools(&["git", "du", "df", "rm", "cat", "mkdir", "sh", "grep", "printf"]);
        // Nothing of the machine running the test: its runtime directory, a session of its own.
        let run = sandbox.root().join("run");
        sandbox.set_env("XDG_RUNTIME_DIR", &run.display().to_string());
        for unset in ["DEVBOX_SESSION", "CLAUDE_ENV_FILE", "DEVBOX_PROC"] {
            sandbox.set_env(unset, "");
        }
        let vm = Self { sandbox, open: Vec::new() };
        for dir in ["rootfs/tmp", "rootfs/var/tmp", "rootfs/proc/self", "answers"] {
            std::fs::create_dir_all(vm.root(dir)).unwrap();
        }
        // Each stand-in writes its call down and prints the answer the test gave for exactly
        // these arguments, if any; Rex answers with the terminals the test has open.
        let answers = vm.root("answers");
        let calls = vm.root("calls");
        for name in ["docker", "crontab", "npm", "pnpm", "journalctl", "systemctl", "sudo", "rex"] {
            vm.sandbox.program(
                name,
                &format!(
                    "printf '%s\\n' \"{name} $*\" >> '{calls}'\nf='{answers}/{name}'\n[ -f \"$f\" ] || exit 0\nwhile IFS='|' read -r args out; do\n  [ \"$args\" = \"$*\" ] && {{ cat \"{answers}/$out\"; exit 0; }}\ndone < \"$f\"\nexit 0",
                    calls = calls.display(),
                    answers = answers.display(),
                ),
            );
        }
        vm.rex();
        vm
    }

    fn root(&self, relative: &str) -> PathBuf {
        self.sandbox.root().join(relative)
    }

    fn home(&self, relative: &str) -> PathBuf {
        self.sandbox.home().join(relative)
    }

    /// Makes a stand-in print `output` when called with exactly `args`.
    fn answer(&self, program: &str, args: &str, output: &str) {
        use std::io::Write;
        let n = std::fs::read_dir(self.root("answers")).unwrap().count();
        let file = format!("out-{n}");
        std::fs::write(self.root("answers").join(&file), output).unwrap();
        let mut list = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root("answers").join(program))
            .unwrap();
        writeln!(list, "{args}|{file}").unwrap();
    }

    fn rex(&self) {
        let blocks: Vec<String> =
            self.open.iter().map(|id| format!("{{\"block_id\":\"block:{id}\"}}")).collect();
        let text = format!("{{\"blocks\":[{}]}}\n", blocks.join(","));
        std::fs::write(self.root("answers/rex-blocks"), text).unwrap();
        std::fs::write(self.root("answers/rex"), "block ls --json|rex-blocks\n").unwrap();
    }

    fn cgroup(id: &str) -> String {
        format!("/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/terminal-{id}")
    }

    fn populated(&self, id: &str, running: bool) {
        let events =
            self.root("rootfs/sys/fs/cgroup").join(&Self::cgroup(id)[1..]).join("cgroup.events");
        std::fs::create_dir_all(events.parent().unwrap()).unwrap();
        std::fs::write(events, format!("populated {}\nfrozen 0\n", u8::from(running))).unwrap();
    }

    /// A terminal opens and its shell reads `~/.bashrc` (`devbox session env`): its variables.
    fn open_terminal(&mut self, id: &str, cwd: &Path) -> BTreeMap<String, String> {
        std::fs::write(self.root("rootfs/proc/self/cgroup"), format!("0::{}\n", Self::cgroup(id)))
            .unwrap();
        self.populated(id, true);
        self.open.push(id.to_owned());
        self.rex();
        let lines = sessions::env_lines(
            &self.sandbox.system,
            &self.sandbox.home(),
            &cwd.display().to_string(),
        );
        lines
            .lines()
            .filter_map(|l| l.strip_prefix("export ")?.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.trim_matches('\'').to_owned()))
            .collect()
    }

    /// An agent's session hook, in the terminal opened last.
    fn hook(&self, agent: &str, session: &str, cwd: &Path, ended: bool) {
        let input = HookInput { session_id: session.to_owned(), cwd: cwd.display().to_string() };
        assert!(sessions::hook(&self.sandbox.system, &self.sandbox.home(), agent, ended, &input));
    }

    /// The terminal is closed: Rex no longer lists it, and its cgroup is empty unless something
    /// started from it still runs.
    fn close(&mut self, id: &str, still_running: bool) {
        self.open.retain(|o| o != id);
        self.rex();
        self.populated(id, still_running);
    }

    fn options(&self, dry_run: bool, settings: DotfilesClean) -> CleanOptions {
        CleanOptions {
            home: self.sandbox.home(),
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
            uid: 1000,
            tmp: self.root("rootfs/tmp"),
            var_tmp: self.root("rootfs/var/tmp"),
            dry_run,
            auto: true,
            tight: false,
            settings,
        }
    }

    fn clean(&self) -> CleanReport {
        sessions::clean(&self.sandbox.system, &self.options(false, settings()))
    }

    fn later(&mut self, by: Duration) {
        self.sandbox.system.now += by;
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.root("calls")).unwrap_or_default()
    }

    /// Every file under the home and the temporary directories, with its size; devbox's own
    /// records left out.
    fn picture(&self) -> BTreeMap<String, u64> {
        let mut found = BTreeMap::new();
        for top in [self.sandbox.home(), self.root("rootfs/tmp"), self.root("rootfs/var/tmp")] {
            walk(&top, &mut found);
        }
        let own = self.home(".local/state/devbox").display().to_string();
        found.retain(|path, _| !path.starts_with(&own));
        found
    }
}

/// A file of `bytes` bytes, and the directories it needs.
fn put(path: &Path, bytes: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, vec![b'x'; bytes]).unwrap();
}

fn walk(dir: &Path, found: &mut BTreeMap<String, u64>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            walk(&path, found);
        } else {
            found.insert(path.display().to_string(), meta.len());
        }
    }
}

/// What was added between two pictures.
fn added(before: &BTreeMap<String, u64>, after: &BTreeMap<String, u64>) -> Vec<String> {
    after.keys().filter(|k| !before.contains_key(*k)).cloned().collect()
}

fn settings() -> DotfilesClean {
    dotfiles_manifest("devbox.toml", "version = 1\n").unwrap().value.clean
}

fn session<'a>(report: &'a CleanReport, id: &str) -> &'a sessions::SessionOutcome {
    report
        .sessions
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("{id}: {:?}", report.sessions))
}

/// A checkout with work that is nowhere else: a change, an untracked file, a stash and a commit
/// that was never pushed.
fn checkout_with_unsaved_work(vm: &Vm) -> PathBuf {
    let sb = &vm.sandbox;
    let repo = sb.repository("app");
    sb.write(&repo, "stashed.txt", "a stash\n");
    sb.git(&repo, &["add", "stashed.txt"]);
    sb.git(&repo, &["stash"]);
    sb.write(&repo, "unpushed.txt", "a commit\n");
    sb.git(&repo, &["add", "unpushed.txt"]);
    sb.git(&repo, &["commit", "-qm", "not pushed"]);
    sb.write(&repo, "changed.txt", "uncommitted\n");
    repo
}

fn unsaved(vm: &Vm, repo: &Path) -> (String, String, String) {
    let sb = &vm.sandbox;
    (
        sb.git(repo, &["status", "--porcelain"]),
        sb.git(repo, &["stash", "list"]),
        sb.git(repo, &["log", "--oneline", "@{upstream}..HEAD"]),
    )
}

#[test]
fn a_session_that_ends_leaves_nothing_and_its_work_stays() {
    let mut vm = Vm::new();
    let repo = checkout_with_unsaved_work(&vm);
    let work = unsaved(&vm, &repo);
    vm.clean();
    let before = vm.picture();

    let vars = vm.open_terminal(ONE, &repo);
    let dir = vm.home(&format!(".local/state/devbox/sessions/{ONE}"));
    assert_eq!(vars["DEVBOX_SESSION"], ONE);
    assert_eq!(vars["DEVBOX_SESSION_DIR"], dir.display().to_string());
    for name in ["TMPDIR", "TMP", "TEMP"] {
        assert_eq!(vars[name], dir.join("tmp").display().to_string(), "{name}");
    }
    assert!(
        !vars.contains_key("XDG_RUNTIME_DIR"),
        "systemctl --user and the user's sockets need it"
    );
    vm.hook("claude", "FAKE-session-a", &repo, false);
    // What the session makes: temporary files, Claude Code's own under TMPDIR and /tmp, qa's
    // state for a stack it started, and Docker things through its socket.
    put(&dir.join("tmp/claude-1000/x/tasks/out.txt"), 4096);
    put(&dir.join("pycache/mod.pyc"), 100);
    put(&vm.root("rootfs/tmp/claude-1000/-home-dev-code-app/FAKE-session-a/tasks/a.output"), 100);
    let qa = vm.home(".local/state/qa/app");
    std::fs::create_dir_all(&qa).unwrap();
    std::fs::write(qa.join("about.json"), format!("{{\"terminal\":\"{ONE}\"}}")).unwrap();
    let label = format!("--filter label=devbox.session={ONE}");
    vm.answer("docker", &format!("ps -aq {label}"), "c0ffee\n");
    vm.answer("docker", &format!("network ls -q {label}"), "n1\n");
    vm.answer("docker", &format!("volume ls -q {label}"), "app_data\n");
    vm.answer(
        "docker",
        "system df -v --format json",
        "{\"Volumes\":[{\"Name\":\"app_data\",\"Size\":\"120MB\"}]}\n",
    );
    vm.answer("docker", &format!("image ls -q {label}"), "sha256:FAKE\n");
    // The transcript, which the agent keeps for a week so that it can be resumed.
    put(&vm.home(".claude/projects/-home-dev-code-app/FAKE-session-a.jsonl"), 100);

    // While the terminal is open, nothing of it goes.
    let report = vm.clean();
    assert_eq!(session(&report, ONE).state, "open");
    assert!(dir.join("pycache/mod.pyc").exists());

    vm.hook("claude", "FAKE-session-a", &repo, true);
    vm.close(ONE, false);
    let report = vm.clean();
    let outcome = session(&report, ONE);
    assert_eq!(outcome.state, "cleaned", "{outcome:?}");
    let removed: Vec<(&str, &str)> =
        outcome.removed.iter().map(|r| (r.what.as_str(), r.name.as_str())).collect();
    for want in [
        ("container", "c0ffee"),
        ("network", "n1"),
        ("volume", "app_data"),
        ("image", "sha256:FAKE"),
    ] {
        assert!(removed.contains(&want), "{want:?}: {removed:?}");
    }
    let volume = outcome.removed.iter().find(|r| r.what == "volume").unwrap();
    assert_eq!(
        volume.bytes,
        Some(120_000_000),
        "a named volume's size is written down before it goes"
    );
    let calls = vm.calls();
    for call in [
        "docker rm -f -v c0ffee",
        "docker network rm n1",
        "docker volume rm app_data",
        "docker image rm sha256:FAKE",
    ] {
        assert!(calls.contains(call), "{call}\n{calls}");
    }
    assert!(report.problems.is_empty(), "{:?}", report.problems);

    // Only the transcript is left of it, for a week, and the work is as it was.
    let after = vm.picture();
    let transcript =
        vm.home(".claude/projects/-home-dev-code-app/FAKE-session-a.jsonl").display().to_string();
    assert_eq!(added(&before, &after), std::slice::from_ref(&transcript));
    assert_eq!(unsaved(&vm, &repo), work);
    let record = sessions::read_record(&vm.sandbox.system, &vm.sandbox.home(), ONE).unwrap();
    assert!(record.cleaned_at.is_some() && record.agents[0].ended_at.is_some());

    // A week on, the agent's record of it goes too, and then the session's own record.
    vm.later(Duration::from_secs(sessions::RECORDS_KEPT_SECS + 60));
    let report = vm.clean();
    assert_eq!(
        report.records.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        [transcript.as_str()]
    );
    assert_eq!(added(&before, &vm.picture()), [] as [String; 0]);
    assert!(sessions::read_record(&vm.sandbox.system, &vm.sandbox.home(), ONE).is_none());
    assert_eq!(unsaved(&vm, &repo), work);
}

#[test]
fn a_session_killed_without_its_end_hook_is_cleaned_once_its_terminal_is_gone() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    let before = vm.picture();
    let vars = vm.open_terminal(ONE, &repo);
    vm.hook("claude", "FAKE-session-k", &repo, false);
    put(&PathBuf::from(&vars["TMPDIR"]).join("build.log"), 10 * MIB);
    // SIGKILL: no end hook ran. The terminal is closed and nothing of it runs.
    vm.close(ONE, false);
    let report = vm.clean();
    assert_eq!(session(&report, ONE).state, "cleaned");
    assert!(report.freed >= 10 * MIB as u64, "{}", report.freed);
    assert_eq!(added(&before, &vm.picture()), [] as [String; 0]);
}

#[test]
fn an_interrupted_session_with_a_server_still_running_is_left_until_the_server_ends() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    let before = vm.picture();
    let vars = vm.open_terminal(ONE, &repo);
    put(&PathBuf::from(&vars["TMPDIR"]).join("server.log"), 4096);
    // Ctrl-C, the terminal closed, and a server started with setsid runs on in its cgroup.
    vm.close(ONE, true);
    let report = vm.clean();
    let outcome = session(&report, ONE);
    assert_eq!(outcome.state, "lingering", "a session is never stopped");
    assert!(outcome.removed.is_empty() && outcome.holds > 0, "{outcome:?}");
    assert!(
        report.worth_saying() && report.human().contains("with something it started still running"),
        "{}",
        report.human()
    );
    assert!(!vm.calls().contains("docker rm"), "{}", vm.calls());
    // The server ends: the next run cleans.
    vm.populated(ONE, false);
    assert_eq!(session(&vm.clean(), ONE).state, "cleaned");
    assert_eq!(added(&before, &vm.picture()), [] as [String; 0]);
}

/// A container started with `docker run -d` in a Rex terminal runs in Docker's cgroup, not the
/// terminal's, so the terminal's cgroup is empty once the terminal is closed, and a cleanup that
/// took the terminal for over would remove the container a day before its time. A container of a
/// closed terminal that runs keeps the terminal lingering: it stops with the leftovers
/// (`devbox awake`, `[idle] leftovers`), and only then is it removed.
#[test]
fn a_closed_terminals_container_is_still_there_an_hour_later() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    vm.open_terminal(ONE, &repo);
    let running = format!("ps --filter label=devbox.session={ONE} --format {{{{.Names}}}}");
    vm.answer("docker", &running, "qa-leftover\n");
    vm.answer("docker", &format!("ps -aq --filter label=devbox.session={ONE}"), "c0ffee\n");
    // The terminal closes while its shell still finishes (17:01): lingering, as `clean` said.
    vm.close(ONE, true);
    assert_eq!(session(&vm.clean(), ONE).state, "lingering");
    // Then nothing of it is left in its cgroup, and the timer runs for an hour.
    vm.populated(ONE, false);
    for _ in 0..6 {
        vm.later(Duration::from_secs(600));
        let report = vm.clean();
        assert_eq!(session(&report, ONE).state, "lingering", "{:?}", session(&report, ONE));
    }
    assert!(!vm.calls().contains("docker rm"), "{}", vm.calls());
    // Once it is stopped (with its leftovers, after a day), the terminal is over and its
    // container is removed with the rest, and `clean.log` says so by name.
    let docker = vm.root("answers/docker");
    let answers = std::fs::read_to_string(&docker).unwrap();
    let mut stopped = String::new();
    for line in answers.lines().filter(|l| !l.starts_with(&running)) {
        stopped.push_str(line);
        stopped.push('\n');
    }
    std::fs::write(&docker, stopped).unwrap();
    assert_eq!(session(&vm.clean(), ONE).state, "cleaned");
    assert!(vm.calls().contains("docker rm -f -v c0ffee"), "{}", vm.calls());
    let log = std::fs::read_to_string(vm.home(".local/state/devbox/clean.log")).unwrap();
    let latest: serde_json::Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(latest["cleaned"][0]["terminal"], ONE, "{log}");
    assert_eq!(latest["cleaned"][0]["removed"][0], "container c0ffee", "{log}");
}

#[test]
fn a_terminal_open_across_a_sleep_is_never_taken_for_one_that_is_over() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    let vars = vm.open_terminal(ONE, &repo);
    let kept = PathBuf::from(&vars["TMPDIR"]).join("kept");
    put(&kept, 10);
    // Just after a wake, Rex's server is not answering yet and the shell has not run since: an
    // empty cgroup and no list from Rex is not "over".
    std::fs::write(vm.root("answers/rex"), "").unwrap();
    vm.populated(ONE, false);
    let mut terminals = Terminals::new(&vm.sandbox.system, Path::new("/sys/fs/cgroup"));
    let record = sessions::read_record(&vm.sandbox.system, &vm.sandbox.home(), ONE).unwrap();
    assert_eq!(terminals.state(&record), State::Unknown);
    let report = vm.clean();
    assert_eq!(session(&report, ONE).state, "unknown");
    assert!(kept.exists());
    // Rex answers again and lists it: open.
    vm.rex();
    assert_eq!(session(&vm.clean(), ONE).state, "open");
    assert!(kept.exists());
}

#[test]
fn two_sessions_in_one_checkout_are_cleaned_each_on_its_own() {
    let mut vm = Vm::new();
    let repo = checkout_with_unsaved_work(&vm);
    // Both build in the checkout: builds belong to the worktree, not to a session.
    put(&repo.join("target/debug/app"), 100);
    let work = unsaved(&vm, &repo);
    let one = vm.open_terminal(ONE, &repo);
    vm.hook("claude", "FAKE-one", &repo, false);
    let two = vm.open_terminal(TWO, &repo);
    vm.hook("codex", "FAKE-two", &repo, false);
    put(&PathBuf::from(&one["TMPDIR"]).join("a"), 10);
    put(&PathBuf::from(&two["TMPDIR"]).join("b"), 10);
    vm.close(ONE, false);
    let report = vm.clean();
    assert_eq!(session(&report, ONE).state, "cleaned");
    assert_eq!(session(&report, TWO).state, "open");
    assert!(!PathBuf::from(&one["TMPDIR"]).exists());
    assert!(PathBuf::from(&two["TMPDIR"]).join("b").exists());
    assert!(repo.join("target/debug/app").exists());
    assert!(!vm.calls().contains(&format!("label=devbox.session={TWO}")), "{}", vm.calls());
    assert_eq!(unsaved(&vm, &repo), work);
}

/// The disk of a machine that does other things as well grows at any moment, which makes the next
/// look measure again: what it finds is named at every look after it too, until it goes.
#[test]
fn what_grew_is_named_until_it_goes_however_often_it_is_measured() {
    let mut vm = Vm::new();
    assert_eq!(vm.clean().drift.items, []);
    put(&vm.home("scratch/big.bin"), 70 * MIB);
    let named = |vm: &mut Vm| {
        // A day later each time, when everything is measured again.
        vm.later(Duration::from_hours(25));
        let items = vm.clean().drift.items;
        items.iter().any(|i| i.kind == "path" && i.name.ends_with("/scratch"))
    };
    assert!(named(&mut vm) && named(&mut vm) && named(&mut vm));
    std::fs::remove_dir_all(vm.home("scratch")).unwrap();
    assert!(!named(&mut vm));
}

#[test]
fn a_misbehaving_session_ends_removed_under_a_limit_or_in_drift() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    std::fs::create_dir_all(vm.home(".cache/ms-playwright")).unwrap();
    put(&vm.home(".cache/ms-playwright/chromium"), 100);
    vm.answer("npm", "root -g", &format!("{}\n", vm.home(".local/lib/node_modules").display()));
    let first = vm.clean();
    assert!(first.drift.items.is_empty() && first.drift.sizes_measured);
    let before = vm.picture();

    let vars = vm.open_terminal(ONE, &repo);
    vm.hook("claude", "FAKE-bad", &repo, false);
    // It writes outside its directory, and a large file in the home.
    put(&vm.root("rootfs/var/tmp/stray.bin"), MIB);
    put(&vm.home("scratch/notes.txt"), 70 * MIB);
    put(&vm.home(".cache/thing/blob"), 2 * MIB);
    // The test's home is in memory on small machines: a file over the drift's notice (64 MiB)
    // stands in for one of 2 GB, which is the same path through the code.
    put(&vm.home("big.bin"), 80 * MIB);
    // docker run, docker build and a named volume, all through its socket and so labelled.
    let label = format!("--filter label=devbox.session={ONE}");
    vm.answer("docker", &format!("ps -aq {label}"), "c1\nc2\n");
    vm.answer("docker", &format!("volume ls -q {label}"), "cache_vol\n");
    vm.answer("docker", &format!("image ls -q {label}"), "sha256:BUILT\n");
    // A crontab line and a user timer; npm -g and pip --user.
    vm.answer("crontab", "-l", "*/5 * * * * curl example.com\n");
    put(&vm.home(".config/systemd/user/poll.timer"), 50);
    // A global install large enough to show (0.1 GiB rounded) is drift; one that rounds to
    // 0.0 GiB is not worth the user's look, and is the one thing left unaccounted for below.
    put(&vm.home(".local/lib/node_modules/left-pad/index.js"), 60 * MIB);
    put(&vm.home(".local/lib/python3.12/site-packages/requests/__init__.py"), 1000);
    put(&PathBuf::from(&vars["TMPDIR"]).join("x"), 10);
    // It leaves a server running after its terminal, which then ends.
    vm.close(ONE, true);
    assert_eq!(session(&vm.clean(), ONE).state, "lingering");
    vm.populated(ONE, false);

    // The cache's limit is the smallest there is, so that the test's few bytes are over it.
    let mut limits = settings();
    limits.cache_gib = Some(0);
    let report = sessions::clean(&vm.sandbox.system, &vm.options(false, limits));
    assert_eq!(session(&report, ONE).state, "cleaned");
    let calls = vm.calls();
    for call in [
        "docker rm -f -v c1",
        "docker rm -f -v c2",
        "docker volume rm cache_vol",
        "docker image rm sha256:BUILT",
    ] {
        assert!(calls.contains(call), "{call}\n{calls}");
    }
    assert!(
        calls.contains("sudo -n /usr/local/sbin/devbox-root limits "),
        "/var/tmp ages out by tmpfiles: {calls}"
    );
    let cache = report.caps.iter().find(|c| c.name == "cache").unwrap();
    assert!(cache.pruned >= 2 * MIB as u64, "{cache:?}");
    let named: Vec<(String, String)> =
        report.drift.items.iter().map(|i| (i.kind.clone(), i.name.clone())).collect();
    let home = |p: &str| vm.home(p).display().to_string();
    for want in [
        ("crontab".to_owned(), "*/5 * * * * curl example.com".to_owned()),
        ("user unit".to_owned(), "poll.timer".to_owned()),
        ("npm -g".to_owned(), home(".local/lib/node_modules/left-pad")),
        ("path".to_owned(), home("scratch")),
        ("path".to_owned(), home("big.bin")),
    ] {
        assert!(named.contains(&want), "{want:?} in {named:?}");
    }
    assert_eq!(
        named.iter().filter(|(_, n)| n.contains("node_modules")).count(),
        1,
        "named once: {named:?}"
    );
    assert!(!named.iter().any(|(_, n)| n.contains("python3.12")), "0.0 GiB: {named:?}");

    // Every byte: removed, under a limit, or in the drift list.
    let var_tmp = vm.root("rootfs/var/tmp").display().to_string();
    let left: Vec<String> = added(&before, &vm.picture())
        .into_iter()
        .filter(|path| !path.starts_with(&var_tmp))
        .filter(|path| !path.contains("/site-packages/requests/"))
        .filter(|path| {
            !report.drift.items.iter().any(|i| {
                i.kind != "crontab"
                    && (path == &i.name
                        || Path::new(path).starts_with(&i.name)
                        || path.ends_with(&format!("/{}", i.name)))
            })
        })
        .collect();
    assert_eq!(left, [] as [String; 0]);
    assert!(vm.home(".cache/ms-playwright/chromium").exists(), "the browsers are kept");

    // Past its threshold, drift is a health problem; a path the user keeps is no longer drift.
    let mut low = settings();
    low.drift_gib = 0;
    sessions::clean(&vm.sandbox.system, &vm.options(false, low));
    let problems = sessions::problems(&vm.sandbox.system, &vm.sandbox.home());
    assert!(
        problems.iter().any(|p| p.starts_with("disk use grew outside cleanup and its limits: ")),
        "{problems:?}"
    );
    std::fs::create_dir_all(vm.home(".config/devbox")).unwrap();
    std::fs::write(vm.home(".config/devbox/keep"), format!("{}\n", home("big.bin"))).unwrap();
    let report = vm.clean();
    assert!(
        !report.drift.items.iter().any(|i| i.name == home("big.bin")),
        "{:?}",
        report.drift.items
    );
    assert!(
        vm.home("big.bin").exists() && vm.home("scratch/notes.txt").exists(),
        "drift is never removed"
    );
}

/// What devbox itself installs for an agent is devbox's own and never drift: Claude Code's
/// install keeps its versions in `~/.local/share/claude/versions`, and of those the one that runs
/// and the one before it stay, as a limit like the caches'.
#[test]
fn an_agents_own_install_is_never_drift_and_keeps_the_version_that_runs_and_the_one_before() {
    let mut vm = Vm::new();
    let first = vm.clean();
    assert!(first.drift.items.is_empty() && first.drift.sizes_measured);
    for version in ["2.1.352", "2.1.353", "2.1.354"] {
        put(&vm.home(&format!(".local/share/claude/versions/{version}")), MIB);
    }
    put(&vm.home(".local/share/claude/versions/2.1.355"), 70 * MIB);
    put(&vm.home(".local/share/opencode/bin/opencode"), 70 * MIB);
    // Something beside them that nothing owns is drift, so the look is a real one.
    put(&vm.home(".local/share/stray/blob"), 70 * MIB);
    std::fs::create_dir_all(vm.home(".local/bin")).unwrap();
    std::os::unix::fs::symlink(
        vm.home(".local/share/claude/versions/2.1.355"),
        vm.home(".local/bin/claude"),
    )
    .unwrap();

    // Sizes are measured again once a day.
    vm.later(Duration::from_hours(25));
    let report = vm.clean();
    assert!(report.drift.sizes_measured);
    let drift: Vec<&str> = report.drift.items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(drift, [vm.home(".local/share/stray").display().to_string()], "{drift:?}");
    let kept: Vec<bool> = ["2.1.352", "2.1.353", "2.1.354", "2.1.355"]
        .iter()
        .map(|version| vm.home(&format!(".local/share/claude/versions/{version}")).exists())
        .collect();
    assert_eq!(kept, [false, false, true, true]);
    let cap = report.caps.iter().find(|cap| cap.name == "claude").expect("a limit named claude");
    assert_eq!(cap.pruned, 2 * MIB as u64, "{cap:?}");
}

/// The VM is ephemeral, and cleaning it up is never the user's chore: drift is not listed for
/// ever. What was installed outside a session (a global npm, pip and cargo install, a
/// crontab line, a container that does not run, a volume) stays while a terminal is open that
/// could be using it, and goes at the next `devbox clean` with none open: each written down
/// first, a change whose undo is `devbox undo <number>`, which brings it back and keeps it. A
/// path that grew and a user unit stay.
#[test]
#[allow(clippy::too_many_lines)] // one VM, from the install to its undo
fn drift_installed_outside_a_session_goes_with_no_terminal_open_and_stays_while_one_is() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    let calls = vm.root("calls");
    let modules = vm.home(".local/lib/node_modules");
    let site = vm.home(".local/lib/python3.12/site-packages");
    let tab = vm.root("crontab.txt");
    // npm, pip, cargo and crontab that do what they are asked, and write it down.
    vm.sandbox.program(
        "npm",
        &format!(
            "printf '%s\\n' \"npm $*\" >> '{calls}'\ncase \"$1\" in root) echo '{modules}' ;; uninstall) for a; do last=$a; done; rm -rf \"{modules}/$last\" ;; esac",
            calls = calls.display(),
            modules = modules.display()
        ),
    );
    vm.sandbox.program(
        "python3.12",
        &format!(
            "printf '%s\\n' \"python3.12 $*\" >> '{calls}'\ncase \"$*\" in *uninstall*) rm -rf '{site}/requests' '{site}/requests-2.32.0.dist-info' ;; esac",
            calls = calls.display(),
            site = site.display()
        ),
    );
    vm.sandbox.program("cargo", &format!("printf '%s\\n' \"cargo $*\" >> '{}'", calls.display()));
    vm.sandbox.program(
        "crontab",
        &format!(
            "printf '%s\\n' \"crontab $*\" >> '{calls}'\ncase \"$1\" in -l) [ -f '{tab}' ] && cat '{tab}' ;; -) cat > '{tab}' ;; esac\nexit 0",
            calls = calls.display(),
            tab = tab.display()
        ),
    );
    let clean = |vm: &Vm| {
        let (code, out, err) = vm.sandbox.devbox(&["clean"]);
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{out}{err}");
        out
    };
    clean(&vm);

    // Installed with no terminal of devbox's: nothing says whose it is. The two installs are
    // 64 MiB as `du` says it, without the test writing that much beside the other tests, whose
    // measures look at the same disk.
    vm.sandbox.program(
        "du",
        "for a; do last=$a; done\ncase \"$last\" in */left-pad|*/requests) printf '67108864\\t%s\\n' \"$last\" ;; *) exec /usr/bin/du \"$@\" ;; esac",
    );
    put(&modules.join("left-pad/index.js"), 100);
    std::fs::write(
        modules.join("left-pad/package.json"),
        r#"{"name":"left-pad","version":"1.3.0"}"#,
    )
    .unwrap();
    put(&site.join("requests/__init__.py"), 100);
    put(&site.join("requests-2.32.0.dist-info/RECORD"), 0);
    std::fs::write(site.join("requests-2.32.0.dist-info/RECORD"), "requests/__init__.py,,\n")
        .unwrap();
    put(&vm.home(".cargo/.crates2.json"), 0);
    std::fs::write(
        vm.home(".cargo/.crates2.json"),
        r#"{"installs":{"ripgrep 14.1.0 (registry+https://github.com/rust-lang/crates.io-index)":{}}}"#,
    )
    .unwrap();
    std::fs::write(&tab, "MAILTO=dev@example.com\n*/5 * * * * curl example.com\n").unwrap();
    vm.answer(
        "docker",
        "ps -a --format {{.Names}}\t{{.Label \"devbox.session\"}}",
        "stray\t\nserving\t\n",
    );
    vm.answer("docker", "volume ls --format {{.Name}}\t{{.Label \"devbox.session\"}}", "data\t\n");
    vm.answer(
        "docker",
        "inspect --format {{.State.Running}}\t{{.Config.Image}} stray",
        "false\tpostgres:17\n",
    );
    vm.answer(
        "docker",
        "inspect --format {{.State.Running}}\t{{.Config.Image}} serving",
        "true\tnginx:1\n",
    );
    put(&vm.home(".config/systemd/user/poll.timer"), 50);

    // A terminal is open: it could be using any of it, so all of it stays, and is listed.
    vm.open_terminal(ONE, &repo);
    let out = clean(&vm);
    assert!(
        out.contains(&format!("outside cleanup: npm -g {}", modules.join("left-pad").display())),
        "{out}"
    );
    assert!(!out.contains("cleaned up"), "{out}");
    let ran = vm.calls();
    for never in ["uninstall", "crontab -\n", "docker rm", "docker volume rm"] {
        assert!(!ran.contains(never), "{never} ran with a terminal open:\n{ran}");
    }

    // The terminal closes: the next run takes it away, and says so in one line.
    vm.close(ONE, false);
    let out = clean(&vm);
    assert!(
        out.contains("cleaned up: 3 global installs, 2 crontab lines, 1 container no session made, 1 volume no session made; `devbox log clean` lists them\n"),
        "{out}"
    );
    let ran = vm.calls();
    for call in [
        format!(
            "npm uninstall --global --silent --prefix {} left-pad\n",
            vm.home(".local").display()
        ),
        "python3.12 -m pip uninstall --yes requests --break-system-packages\n".to_owned(),
        "cargo uninstall ripgrep\n".to_owned(),
        "docker rm stray\n".to_owned(),
        "docker volume rm data\n".to_owned(),
    ] {
        assert!(ran.contains(&call), "{call}{ran}");
    }
    assert!(!ran.contains("docker rm serving"), "a container that runs is never stopped: {ran}");
    assert_eq!(std::fs::read_to_string(&tab).unwrap(), "");
    assert!(!modules.join("left-pad").exists() && !site.join("requests").exists());
    // What stays is still listed: the unit, and the container that runs.
    assert!(out.contains("outside cleanup: user unit poll.timer"), "{out}");
    assert!(out.contains("outside cleanup: docker container serving"), "{out}");
    assert!(
        !out.contains("left-pad") && !out.contains("outside cleanup: docker volume data"),
        "{out}"
    );

    // Each is a change whose undo is one devbox command, which brings it back and keeps it.
    let file = vm.sandbox.options().state_dir.join(devbox_core::kept::FILE);
    let changes: Vec<devbox_core::talk::Change> =
        devbox_core::kept::read(&vm.sandbox.system, &file)
            .into_iter()
            .map(|kept| kept.change)
            .filter(|change| change.what.starts_with("outside cleanup: "))
            .collect();
    assert_eq!(changes.len(), 7, "{changes:#?}");
    let undo = |what: &str| {
        let change = changes.iter().find(|change| change.what.contains(what)).unwrap();
        let undo = change.undo.clone().unwrap();
        let number = undo.trim_matches('`').strip_prefix("devbox undo ").unwrap().to_owned();
        let (code, out, err) = vm.sandbox.devbox(&["undo", &number]);
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{what}: {out}{err}");
        out
    };
    let out = undo("left-pad");
    assert!(
        out.contains("left-pad@1.3.0 is installed again, and the cleanup leaves it from now on"),
        "{out}"
    );
    assert!(
        vm.calls().contains(&format!(
            "npm install --global --silent --no-fund --no-audit --prefix {} left-pad@1.3.0\n",
            vm.home(".local").display()
        )),
        "{}",
        vm.calls()
    );
    undo("curl example.com");
    assert_eq!(std::fs::read_to_string(&tab).unwrap(), "*/5 * * * * curl example.com\n");
    let kept = std::fs::read_to_string(vm.home(".config/devbox/keep")).unwrap();
    assert_eq!(
        kept,
        format!("{}\n*/5 * * * * curl example.com\n", modules.join("left-pad").display())
    );
    let out = undo("docker volume data");
    assert!(
        out.contains("a volume data is there again, empty: what the old one held is gone"),
        "{out}"
    );
    assert!(vm.calls().contains("docker volume create data\n"));
}

/// What must not go: `devbox up` runs the dotfiles' own install script with no terminal
/// open, and what that installs globally is the user's setup. While the script runs
/// (`drift-accept` says `running`) and once after (`done`), what is new in the lists is the
/// baseline's and not drift; what was drift before stays drift, and goes.
#[test]
fn what_the_dotfiles_install_script_installs_is_never_taken_for_drift() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    let calls = vm.root("calls");
    let modules = vm.home(".local/lib/node_modules");
    vm.sandbox.program(
        "npm",
        &format!(
            "printf '%s\\n' \"npm $*\" >> '{calls}'\ncase \"$1\" in root) echo '{modules}' ;; uninstall) for a; do last=$a; done; rm -rf \"{modules}/$last\" ;; esac",
            calls = calls.display(),
            modules = modules.display()
        ),
    );
    vm.sandbox.program(
        "du",
        "for a; do last=$a; done\ncase \"$last\" in */node_modules/*) printf '67108864\\t%s\\n' \"$last\" ;; *) exec /usr/bin/du \"$@\" ;; esac",
    );
    let install = |name: &str| {
        put(&modules.join(name).join("index.js"), 100);
        std::fs::write(
            modules.join(name).join("package.json"),
            format!(r#"{{"name":"{name}","version":"1.0.0"}}"#),
        )
        .unwrap();
    };
    let accept = vm.home(".local/state/devbox/drift-accept");
    let clean = |vm: &Vm| vm.sandbox.devbox(&["clean"]).1;
    clean(&vm);

    // Someone's own install, found as drift while a terminal is open, which keeps it for now.
    install("stray");
    vm.open_terminal(ONE, &repo);
    let out = clean(&vm);
    assert!(out.contains("outside cleanup: npm -g ") && out.contains("/stray"), "{out}");
    assert!(modules.join("stray").exists());
    vm.close(ONE, false);
    // `up` applies the dotfiles: their install script installs a tool while it runs.
    std::fs::write(&accept, "running\n").unwrap();
    install("prettier");
    let out = clean(&vm);
    assert!(modules.join("prettier").exists(), "{out}");
    assert!(accept.exists(), "the script still runs");
    // What was drift before the install began goes, as drift does with no terminal open.
    assert!(!modules.join("stray").exists(), "{out}");
    // And one more before it ends.
    install("eslint");
    std::fs::write(&accept, "done\n").unwrap();
    let out = clean(&vm);
    assert!(modules.join("prettier").exists() && modules.join("eslint").exists(), "{out}");
    assert!(!accept.exists(), "said once, it is taken");
    assert!(!out.contains("prettier") && !out.contains("eslint"), "{out}");
    // And the next run still leaves the setup alone.
    let out = clean(&vm);
    assert!(modules.join("prettier").exists() && modules.join("eslint").exists(), "{out}");
}

/// The cleanup's timer has no `~/.cargo/bin` on its `PATH`. A thing whose own tool is not
/// to be found stays listed as drift and is said, which is no failed cleanup and no health
/// problem; with rustup's cargo where a VM has it, it goes.
#[test]
fn drift_whose_tool_is_not_there_stays_listed_and_is_no_failed_cleanup() {
    let vm = Vm::new();
    let clean = |vm: &Vm| vm.sandbox.devbox(&["clean"]);
    let _ = clean(&vm);
    put(&vm.home(".cargo/.crates2.json"), 0);
    std::fs::write(
        vm.home(".cargo/.crates2.json"),
        r#"{"installs":{"ripgrep 14.1.0 (registry+https://github.com/rust-lang/crates.io-index)":{}}}"#,
    )
    .unwrap();

    let (code, out, err) = clean(&vm);
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{out}{err}");
    assert!(out.contains("outside cleanup: cargo install ripgrep 14.1.0 "), "{out}");
    assert!(out.contains(" stays: cargo could not be run: "), "{out}");
    assert!(!out.contains("cleaned up") && !out.contains('✗'), "{out}");
    assert!(!vm.home(".local/state/devbox/cleanup-failed.json").exists());
    assert_eq!(sessions::problems(&vm.sandbox.system, &vm.sandbox.home()), [] as [String; 0]);

    // rustup's cargo, where the timer's PATH does not look.
    let cargo = vm.home(".cargo/bin/cargo");
    put(&cargo, 0);
    std::fs::write(
        &cargo,
        format!("#!/bin/sh\necho \"cargo $*\" >> '{}'\n", vm.root("calls").display()),
    )
    .unwrap();
    std::fs::set_permissions(&cargo, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (_, out, _) = clean(&vm);
    assert!(out.contains("cleaned up: 1 global install; "), "{out}");
    assert!(vm.calls().contains("cargo uninstall ripgrep\n"), "{}", vm.calls());
}

#[test]
fn what_a_node_install_ships_with_itself_is_not_drift() {
    let vm = Vm::new();
    let node = vm.home(".local/share/mise/installs/node/24.11.0");
    let root = node.join("lib/node_modules");
    vm.answer("npm", "root -g", &format!("{}\n", root.display()));
    assert_eq!(vm.clean().drift.items, [] as [sessions::DriftItem; 0]);
    // mise installs a newer Node after the baseline: its npm and corepack came with it. A global
    // install into it is drift, and so is a directory called npm where no Node is installed.
    put(&node.join("bin/node"), 10);
    put(&root.join("npm/index.js"), 60 * MIB);
    put(&root.join("corepack/index.js"), 1000);
    put(&root.join("typescript/index.js"), 60 * MIB);
    put(&vm.home(".local/lib/node_modules/npm/index.js"), 60 * MIB);
    let report = vm.clean();
    let named: Vec<&str> = report.drift.items.iter().map(|i| i.name.as_str()).collect();
    let typescript = root.join("typescript").display().to_string();
    let other = vm.home(".local/lib/node_modules/npm").display().to_string();
    assert_eq!(named, [other.as_str(), typescript.as_str()]);
    let human = report.drift.human();
    assert!(human.contains("(+0.1 GiB)") && !human.contains("0.0 GiB"), "{human}");
}

/// What npm leaves of a global install that stopped partway (an agent's upgrade) is removed by
/// cleanup, and is not drift; the packages next to it stay.
#[test]
fn npms_leftovers_are_removed_and_not_drift() {
    let vm = Vm::new();
    let modules = vm.home(".local/lib/node_modules");
    vm.answer("npm", "root -g", &format!("{}\n", modules.display()));
    put(&modules.join("@openai/codex/package.json"), 1000);
    put(&modules.join("opencode-ai/package.json"), 1000);
    put(&modules.join("@openai/.codex-TQiprg2w/package.json"), 1000);
    put(&modules.join(".opencode-ai-AbCd1234/package.json"), 1000);
    let report = vm.clean();
    let removed: Vec<&str> = report.npm_leftovers.iter().map(|r| r.name.as_str()).collect();
    let (scoped, top) = (
        modules.join("@openai/.codex-TQiprg2w").display().to_string(),
        modules.join(".opencode-ai-AbCd1234").display().to_string(),
    );
    assert_eq!(removed, [top.as_str(), scoped.as_str()]);
    assert!(
        !modules.join("@openai/.codex-TQiprg2w").exists()
            && !modules.join(".opencode-ai-AbCd1234").exists()
    );
    assert!(
        modules.join("@openai/codex/package.json").exists()
            && modules.join("opencode-ai/package.json").exists()
    );
    assert!(
        report.drift.items.iter().all(|item| !item.name.contains("/.")),
        "{:?}",
        report.drift.items
    );
    assert!(
        report.human().contains(&format!("removed npm leftover {scoped}")),
        "{}",
        report.human()
    );
}

#[test]
fn a_dry_run_removes_nothing_and_says_what_would_go() {
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    let vars = vm.open_terminal(ONE, &repo);
    put(&PathBuf::from(&vars["TMPDIR"]).join("x"), 4096);
    vm.answer("docker", &format!("ps -aq --filter label=devbox.session={ONE}"), "c1\n");
    vm.close(ONE, false);
    let before = vm.picture();
    let records = std::fs::read_dir(vm.home(".local/state/devbox/sessions")).unwrap().count();
    let report = sessions::clean(&vm.sandbox.system, &vm.options(true, settings()));
    let outcome = session(&report, ONE);
    assert_eq!(outcome.state, "over");
    assert!(
        outcome.removed.iter().any(|r| r.what == "container")
            && outcome.removed.iter().any(|r| r.what == "directory")
    );
    assert_eq!(vm.picture(), before);
    assert!(!vm.calls().contains("docker rm"), "{}", vm.calls());
    assert!(!vm.calls().contains("devbox-root limits"), "{}", vm.calls());
    assert_eq!(
        std::fs::read_dir(vm.home(".local/state/devbox/sessions")).unwrap().count(),
        records
    );
    assert!(!vm.home(".local/state/devbox/clean.json").exists());
}

#[test]
fn a_vm_from_before_sessions_or_with_cleanup_switched_off_has_nothing_to_say() {
    // No records, no log, no hooks: nothing is wrong, and status says nothing of it.
    let vm = Vm::new();
    let report = vm.clean();
    assert!(report.sessions.is_empty() && report.problems.is_empty());
    assert!(!report.worth_saying(), "{}", report.human());
    assert_eq!(sessions::problems(&vm.sandbox.system, &vm.sandbox.home()), [] as [String; 0]);
    // Outside a Rex terminal, a shell gets no variables and nothing is recorded.
    std::fs::write(
        vm.root("rootfs/proc/self/cgroup"),
        "0::/user.slice/user-1000.slice/session-3.scope\n",
    )
    .unwrap();
    assert_eq!(sessions::env_lines(&vm.sandbox.system, &vm.sandbox.home(), "/"), "");

    // Switched off: the timer does nothing at all; asked by hand, it still runs.
    let mut vm = Vm::new();
    let repo = vm.sandbox.repository("app");
    let vars = vm.open_terminal(ONE, &repo);
    vm.close(ONE, false);
    std::fs::create_dir_all(vm.home(".config/devbox")).unwrap();
    std::fs::write(vm.home(".config/devbox/cleanup"), "off\n").unwrap();
    let report = vm.clean();
    assert!(report.off && report.sessions.is_empty());
    assert!(PathBuf::from(&vars["TMPDIR"]).exists());
    let mut by_hand = vm.options(false, settings());
    by_hand.auto = false;
    assert_eq!(session(&sessions::clean(&vm.sandbox.system, &by_hand), ONE).state, "cleaned");
}

#[test]
fn only_worktrees_whose_work_is_elsewhere_are_offered_and_none_goes_without_asking() {
    let vm = Vm::new();
    let sb = &vm.sandbox;
    let repo = sb.repository("app");
    let tree = |name: &str| sb.home().join("code").join(format!("app-{name}"));
    for name in ["merged", "unpushed", "changed", "stashed"] {
        sb.git(&repo, &["worktree", "add", "-q", "-b", name, &tree(name).display().to_string()]);
    }
    sb.git(&repo, &["remote", "set-head", "origin", "--auto"]);
    sb.write(&tree("unpushed"), "u.txt", "u\n");
    sb.git(&tree("unpushed"), &["add", "u.txt"]);
    sb.git(&tree("unpushed"), &["commit", "-qm", "u"]);
    sb.write(&tree("changed"), "c.txt", "c\n");
    sb.write(&tree("stashed"), "README.md", "stashed\n");
    sb.git(&tree("stashed"), &["stash"]);
    // On no branch: one since two days ago, one just made.
    for (name, hours) in [("left", 48), ("looked", 0)] {
        let dir = tree(name);
        sb.git(&repo, &["worktree", "add", "-q", "--detach", &dir.display().to_string()]);
        let own = sb.git(&dir, &["rev-parse", "--absolute-git-dir"]);
        let head = std::fs::File::options().write(true).open(format!("{own}/HEAD")).unwrap();
        head.set_modified(sb.system.now - Duration::from_hours(hours)).unwrap();
    }
    // A copy a session of DevRex's works in is devrexd's, however finished it looks.
    let devrex = sb.home().join("work/01a26005/app");
    sb.git(&repo, &["worktree", "add", "-q", "-b", "fix-it", &devrex.display().to_string()]);
    let ready = sessions::ready_worktrees(&sb.system, &sb.home().join("code"));
    let mut names: Vec<&str> = ready.iter().map(|w| w.branch.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["", "merged"], "{ready:?}");
    let (gone, kept) = sessions::remove_worktrees(&sb.system, &ready);
    assert_eq!((gone.len(), kept.len()), (2, 0), "{gone:?} {kept:?}");
    assert!(!tree("merged").exists() && !tree("left").exists() && tree("looked").exists());
    for name in ["unpushed", "changed", "stashed"] {
        assert!(tree(name).exists(), "{name}");
    }
    assert!(devrex.exists());
    assert!(sb.git(&repo, &["stash", "list"]).contains("stashed"));
}

/// Build output in `~/code` is held under a limit (Rust's `target` folders alone can fill the
/// VM's disk, with nothing saying so): what was built least recently goes first, never
/// that of a repository a build runs in, and never a folder git tracks.
#[test]
fn build_output_is_held_under_its_limit_and_what_runs_keeps_its_own() {
    let mut vm = Vm::new();
    let old = vm.sandbox.repository("old");
    let busy = vm.sandbox.repository("busy");
    let shipped = vm.sandbox.repository("shipped");
    put(&old.join("target/debug/big"), 3 * MIB);
    put(&busy.join("node_modules/pkg/index.js"), 2 * MIB);
    // A `dist` that git tracks is source, not output.
    put(&shipped.join("dist/app.js"), MIB);
    vm.sandbox.git(&shipped, &["add", "dist"]);
    vm.sandbox.git(&shipped, &["commit", "--quiet", "-m", "dist"]);
    // The older build is older by its files' times.
    let past = std::time::SystemTime::now() - Duration::from_hours(72);
    std::fs::File::options()
        .write(true)
        .open(old.join("target/debug/big"))
        .unwrap()
        .set_modified(past)
        .unwrap();
    // An install runs in `busy`.
    let proc = vm.root("proc");
    std::fs::create_dir_all(proc.join("4242")).unwrap();
    std::os::unix::fs::symlink(&busy, proc.join("4242/cwd")).unwrap();
    std::fs::write(proc.join("4242/comm"), "pnpm\n").unwrap();
    std::fs::write(proc.join("4242/cmdline"), "pnpm\0install\0").unwrap();
    vm.sandbox.set_env("DEVBOX_PROC", &proc.display().to_string());

    let found = sessions::build_outputs(&vm.sandbox.system, &vm.home("code"));
    let names: Vec<String> = found.iter().map(|(p, _, _)| p.display().to_string()).collect();
    assert_eq!(
        names,
        [busy.join("node_modules").display().to_string(), old.join("target").display().to_string()],
        "a tracked dist is not output"
    );

    let mut limits = settings();
    limits.builds_gib = Some(0);
    let report = sessions::clean(&vm.sandbox.system, &vm.options(false, limits));
    let builds = report.caps.iter().find(|c| c.name == "builds").unwrap();
    assert!(!old.join("target").exists(), "the least recent build went: {builds:?}");
    assert!(busy.join("node_modules/pkg/index.js").exists(), "an install runs in it");
    assert!(shipped.join("dist/app.js").exists());
    assert_eq!(builds.skipped.as_deref(), Some("pnpm install runs in busy"));
    assert_eq!(builds.items.len(), 1);
    assert!(builds.pruned >= 3 * MIB as u64, "{builds:?}");
    let text = report.human();
    assert!(
        text.contains(&format!("  removed {}", old.join("target").display()))
            && text.contains("the next build makes it again"),
        "{text}"
    );
}

/// What the kernel says of a real process, put where the cleanup looks for processes: its name,
/// its arguments, where it stands and what it runs.
fn seen_in(proc: &Path, child: &std::process::Child, comm: &str) {
    let real = PathBuf::from(format!("/proc/{}", child.id()));
    let name = || std::fs::read_to_string(real.join("comm")).unwrap_or_default();
    let began = std::time::Instant::now();
    // The kernel gives a program that starts its name first and its arguments a moment later.
    let arguments = || std::fs::read(real.join("cmdline")).unwrap_or_default();
    while name().trim() != comm || arguments().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(10), "{comm} never ran: {:?}", name());
        std::thread::sleep(Duration::from_millis(10));
    }
    let dir = proc.join(child.id().to_string());
    std::fs::create_dir_all(&dir).unwrap();
    for file in ["comm", "cmdline"] {
        std::fs::write(dir.join(file), std::fs::read(real.join(file)).unwrap()).unwrap();
    }
    for link in ["cwd", "exe"] {
        std::os::unix::fs::symlink(std::fs::read_link(real.join(link)).unwrap(), dir.join(link))
            .unwrap();
    }
}

/// A repository's build output is in use while a build runs in it, and not while something only
/// stands there: a terminal left open in a repository (a bash at its prompt) would keep its
/// `target` from ever being pruned, until the disk is nearly full. What is not
/// pruned is named, and the health's line for a nearly full disk ends with it.
#[test]
fn a_shell_standing_in_a_repository_does_not_hold_its_build_output_and_a_build_does() {
    const GIB: u64 = 1 << 30;
    use std::process::{Command, Stdio};
    let mut vm = Vm::new();
    let standing = vm.sandbox.repository("standing");
    let building = vm.sandbox.repository("building");
    put(&standing.join("target/debug/big"), 3 * MIB);
    put(&building.join("target/debug/big"), 2 * MIB);
    let proc = vm.root("proc");
    vm.sandbox.set_env("DEVBOX_PROC", &proc.display().to_string());
    // A real bash at its prompt in one repository, with nothing to run.
    let mut shell = Command::new("bash")
        .args(["--norc", "--noprofile", "-i"])
        .current_dir(&standing)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    seen_in(&proc, &shell, "bash");
    // And `cargo build` in the other: a stand-in of that name, which waits.
    let cargo = vm.root("tools/cargo");
    std::fs::create_dir_all(cargo.parent().unwrap()).unwrap();
    std::fs::write(&cargo, "#!/bin/sh\nread -r _\n").unwrap();
    std::fs::set_permissions(&cargo, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut build = devbox_tests::started(
        Command::new(&cargo)
            .arg("build")
            .current_dir(&building)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    );
    seen_in(&proc, &build, "cargo");

    let mut limits = settings();
    limits.builds_gib = Some(0);
    let report = sessions::clean(&vm.sandbox.system, &vm.options(false, limits));
    let _ = (shell.kill(), build.kill());
    let _ = (shell.wait(), build.wait());

    let builds = report.caps.iter().find(|c| c.name == "builds").unwrap();
    assert!(
        !standing.join("target").exists(),
        "a shell at its prompt held it: {builds:?} {:?}",
        report.problems
    );
    assert!(building.join("target/debug/big").exists(), "pruned under a build: {builds:?}");
    assert_eq!(builds.skipped.as_deref(), Some("cargo build runs in building"));
    // The health says why the limit is not held, once the disk is nearly full.
    let problem =
        sessions::disk_problem_with(&vm.sandbox.system, &vm.sandbox.home(), 58 * GIB, 6 * GIB)
            .unwrap();
    assert!(
        problem.starts_with(
            "VM's disk is 90% full: 6.0 GiB free of 58.0 GiB; `devbox clean` in the devbox shows what takes it; builds over its limit ("
        ) && problem.ends_with(" of 0.0 GiB), not pruned: cargo build runs in building"),
        "{problem}"
    );
    assert_eq!(
        sessions::disk_problem_with(&vm.sandbox.system, &vm.sandbox.home(), 58 * GIB, 30 * GIB),
        None
    );
}

/// The VM's own disk is a health problem from 85%, said in one line the same way in the VM's
/// `status` and the host's.
#[test]
fn a_nearly_full_vm_disk_is_a_problem_with_what_to_do() {
    const GIB: u64 = 1 << 30;
    assert_eq!(sessions::percent_used(100 * GIB, 15 * GIB), 85);
    // 99.2% is never rounded down to a disk that looks fine.
    assert_eq!(sessions::percent_used(1000, 8), 100);
    assert_eq!(sessions::disk_problem(100 * GIB, 16 * GIB), None);
    assert_eq!(
        sessions::disk_problem(58 * GIB, GIB / 2).as_deref(),
        Some(
            "VM's disk is 100% full: 0.5 GiB free of 58.0 GiB; `devbox clean` in the devbox shows what takes it"
        )
    );
    assert_eq!(
        sessions::disk_line(58 * GIB, 32 * GIB),
        "26.0 GiB used of 58.0 GiB (45%), 32.0 GiB free"
    );
    assert!(
        sessions::disk_line(58 * GIB, 4 * GIB).ends_with(
            " ✗ nearly full: `devbox clean` in the devbox frees build output and caches"
        )
    );
}
