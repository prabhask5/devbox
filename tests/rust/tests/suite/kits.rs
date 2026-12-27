//! Agent kits (`devbox_core::kits`, `devbox_core::dotfiles::apply`), fetched for real with git
//! from bare repositories that play GitHub, into a temporary home: the format of standards'
//! `docs/agent-kit.md` (version 1 loaded, version 2 and paths leading out refused), a kit that
//! cannot be fetched keeping its last copy, a pin staying at its tag, nothing of a kit's running
//! while it is fetched, and the layers every agent reads: devbox's, the kits' in order, the
//! user's, with skills shadowed and hooks added, kept, removed with the kit, and not doubled.

use std::path::{Path, PathBuf};

use devbox_core::config::{DotfilesManifest, dotfiles_manifest};
use devbox_core::dotfiles::{self, Applied};
use devbox_core::kits;
use devbox_tests::sandbox::Sandbox;
use serde_json::{Value, json};

const RULES: &str = "# The standard's rules\n";
const SKILL: &str = "---\nname: repo-standards\ndescription: Bring a repository up to the standard, with every file it needs.\n---\nBody.\n";
const KIT: &str = "version = 1\ninstructions = \"agents/RULES.md\"\nskills = \"agents/skills\"\nhooks = [\n  { agent = \"claude\", event = \"PreToolUse\", matcher = \"Bash\", command = \"python3 {kit}/agents/hooks/tests-stay-in-ci.py\", timeout = 10 },\n]\n";

struct Kits {
    s: Sandbox,
}

impl Kits {
    fn new() -> Self {
        let mut s = Sandbox::new();
        let github = format!("file://{}/", s.root().join("remotes").display());
        s.set_env("DEVBOX_GITHUB_GIT", &github);
        // The machine file says how much disk is free, and the real disk's changes while the
        // tests run: one that asks whether anything was written again gets a disk of its own.
        s.program("df", "printf '%s\\n' 'size avail' '64424509440 21474836480'");
        for dir in [".claude", ".codex", ".config/opencode", "dotfiles"] {
            std::fs::create_dir_all(s.home().join(dir)).unwrap();
        }
        Self { s }
    }

    fn home(&self) -> PathBuf {
        self.s.home()
    }

    /// A kit's upstream, `github:someone/<name>`, with these files in one commit.
    fn kit(&self, name: &str, files: &[(&str, &str)]) {
        let repo = format!("someone/{name}");
        self.s.upstream(&repo);
        self.push(name, files);
    }

    /// One more commit on the kit's default branch.
    fn push(&self, name: &str, files: &[(&str, &str)]) {
        let seed = self.s.seed(&format!("someone/{name}"));
        for (file, text) in files {
            self.s.write(&seed, file, text);
        }
        self.s.git(&seed, &["add", "--all"]);
        self.s.git(&seed, &["commit", "--quiet", "-m", "kit"]);
        self.s.git(&seed, &["push", "--quiet", "origin", "main"]);
    }

    /// The standard's kit.
    fn standards(&self, name: &str) {
        self.kit(
            name,
            &[
                ("agent-kit.toml", KIT),
                ("agents/RULES.md", RULES),
                ("agents/skills/repo-standards/SKILL.md", SKILL),
                ("agents/hooks/tests-stay-in-ci.py", "#!/usr/bin/env python3\n"),
            ],
        );
    }

    fn manifest(&self, text: &str) -> DotfilesManifest {
        std::fs::write(self.home().join("dotfiles/devbox.toml"), text).unwrap();
        dotfiles_manifest("devbox.toml", text).unwrap().value
    }

    fn apply(&self, manifest: &DotfilesManifest) -> Applied {
        let home = self.home();
        let dotfiles = home.join("dotfiles");
        let apply = dotfiles::Apply { home: &home, dotfiles: &dotfiles, manifest, fetch: true };
        dotfiles::apply(&self.s.system, &apply)
    }

    fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.home().join(relative))
            .unwrap_or_else(|e| panic!("{relative}: {e}"))
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.home().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn kit_dir(&self, name: &str) -> PathBuf {
        self.home().join(kits::HOME).join(name)
    }

    fn link(&self, relative: &str) -> Option<PathBuf> {
        std::fs::read_link(self.home().join(relative)).ok()
    }

    /// Every command registered for an event in Claude Code's settings, but devbox's own
    /// `session hook … working` and `… waiting`, held by `agents.rs`.
    fn hooks(&self, event: &str) -> Vec<String> {
        let settings: Value = serde_json::from_str(&self.read(".claude/settings.json")).unwrap();
        settings["hooks"][event]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
            .filter_map(|h| h["command"].as_str().map(str::to_owned))
            .filter(|command| !command.ends_with(" working") && !command.ends_with(" waiting"))
            .collect()
    }

    fn state(&self) -> Vec<Value> {
        kits::read_state(&self.s.system, &self.home())
    }

    fn commit(&self, name: &str) -> String {
        self.s.git(&self.kit_dir(name), &["rev-parse", "HEAD"])
    }
}

fn kit_hook(dir: &Path) -> String {
    format!("python3 {}/agents/hooks/tests-stay-in-ci.py", dir.display())
}

#[test]
fn a_kit_of_version_1_is_fetched_and_every_agent_reads_it_between_devbox_s_and_the_user_s() {
    let k = Kits::new();
    k.standards("standards");
    k.write("dotfiles/agents/AGENTS.md", "# How to work with me\n");
    k.write("dotfiles/context/summary.md", "# About Alex\n");
    let manifest = k.manifest(
        "version = 1\n[agents]\ninstructions = \"agents/AGENTS.md\"\n[kits]\nstandards = \"github:someone/standards\"\n",
    );
    let applied = k.apply(&manifest);
    assert!(applied.kits[0].problem.is_none(), "{:?}", applied.kits[0].problem);
    let dir = k.kit_dir("standards");
    assert_eq!(std::fs::read_to_string(dir.join("agents/RULES.md")).unwrap(), RULES, "kept whole");

    // Claude Code: the imports in layer order.
    assert_eq!(
        k.read(".claude/CLAUDE.md"),
        format!(
            "@~/.config/devbox/AGENTS.md\n@~/{}/standards/agents/RULES.md\n@~/dotfiles/agents/AGENTS.md\n@~/dotfiles/context/summary.md\n",
            kits::HOME
        )
    );
    // Codex: one file, devbox's text, then the kit's, then the user's.
    let codex = k.read(".codex/AGENTS.md");
    let (machine, kit, owner) = (
        codex.find("# This machine").unwrap_or(0),
        codex.find(RULES.trim()).unwrap(),
        codex.find("# How to work with me").unwrap(),
    );
    let context = codex.find("# About Alex").unwrap();
    assert!(machine < kit && kit < owner && owner < context, "{codex}");
    // opencode: the kit's file before the user's in `instructions`, and the context last.
    let opencode: Value = serde_json::from_str(&k.read(".config/opencode/opencode.json")).unwrap();
    assert_eq!(
        opencode["instructions"],
        json!([
            format!("~/{}/standards/agents/RULES.md", kits::HOME),
            "~/dotfiles/agents/AGENTS.md",
            "~/dotfiles/context/summary.md"
        ])
    );
    // The skill, and the hook with {kit} replaced.
    assert_eq!(
        k.link(".claude/skills/repo-standards"),
        Some(dir.join("agents/skills/repo-standards"))
    );
    assert_eq!(
        k.link(".agents/skills/repo-standards"),
        Some(dir.join("agents/skills/repo-standards"))
    );
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);
    // What status and doctor read.
    let state = k.state();
    assert_eq!(state[0]["version"].as_str().unwrap(), &k.commit("standards")[..12]);
    assert_eq!(state[0]["added"]["skills"], json!(["repo-standards"]));
    assert_eq!(state[0]["summary"], json!("instructions, 1 skill (repo-standards), 1 hook"));

    // Applied again: nothing changes.
    let again = k.apply(&manifest);
    assert!(again.agents.changed.is_empty(), "{:?}", again.agents.changed);
}

/// A kit's programs are on the `PATH` under their own names; what is not a program is not, a
/// program of the user's with the name stays, and a command the kit no longer has goes.
#[test]
fn a_kits_commands_are_linked_beside_the_users_own() {
    let k = Kits::new();
    let format = "version = 1\ncommands = \"bin\"\n";
    k.kit("tools", &[("agent-kit.toml", format), ("bin/README.md", "words\n")]);
    let seed = k.s.seed("someone/tools");
    for name in ["check", "mine", "old"] {
        k.s.write(&seed, &format!("bin/{name}"), "#!/bin/sh\n");
        k.s.git(&seed, &["add", &format!("bin/{name}")]);
        k.s.git(&seed, &["update-index", "--chmod=+x", &format!("bin/{name}")]);
    }
    k.s.git(&seed, &["commit", "--quiet", "-m", "programs"]);
    k.s.git(&seed, &["push", "--quiet", "origin", "main"]);
    k.write(".local/bin/mine", "the user's\n");
    let manifest = k.manifest("version = 1\n[kits]\ntools = \"github:someone/tools\"\n");

    let applied = k.apply(&manifest);
    let dir = k.kit_dir("tools");
    assert_eq!(k.link(".local/bin/check"), Some(dir.join("bin/check")));
    assert_eq!(k.link(".local/bin/old"), Some(dir.join("bin/old")));
    assert!(!k.home().join(".local/bin/README.md").exists());
    assert_eq!(k.read(".local/bin/mine"), "the user's\n");
    assert!(applied.agents.notes.iter().any(|n| n.contains("its command mine is left out")));
    assert_eq!(k.state()[0]["added"]["commands"], json!(["check", "old"]));
    assert_eq!(k.state()[0]["summary"], json!("2 commands (check, old)"));
    assert!(k.apply(&manifest).agents.changed.is_empty(), "applied again, nothing changes");

    k.s.git(&seed, &["rm", "--quiet", "-f", "bin/old"]);
    k.s.git(&seed, &["commit", "--quiet", "-m", "one less"]);
    k.s.git(&seed, &["push", "--quiet", "origin", "main"]);
    k.apply(&manifest);
    assert_eq!(k.link(".local/bin/old"), None);
    assert_eq!(k.link(".local/bin/check"), Some(dir.join("bin/check")));

    k.apply(&k.manifest("version = 1\n"));
    assert_eq!(k.link(".local/bin/check"), None, "the kit left, and its command with it");
    assert_eq!(k.read(".local/bin/mine"), "the user's\n");
}

#[test]
fn version_2_and_paths_leading_out_are_refused_and_the_last_good_copy_stays() {
    let k = Kits::new();
    k.standards("standards");
    let manifest = k.manifest("version = 1\n[kits]\nstandards = \"github:someone/standards\"\n");
    k.apply(&manifest);
    let good = k.commit("standards");

    for (file, text, why) in [
        ("agent-kit.toml", "version = 2\ninstructions = \"agents/RULES.md\"\n", "version 2"),
        ("agent-kit.toml", "version = 1\nskills = \"../../..\"\n", "leads out of the kit"),
        (
            "agent-kit.toml",
            "version = 1\ninstructions = \"agents/NOT-THERE.md\"\n",
            "not a file in it",
        ),
    ] {
        k.push("standards", &[(file, text)]);
        let applied = k.apply(&manifest);
        let problem = applied.kits[0].problem.clone().unwrap_or_default();
        assert!(problem.contains(why), "{why}: {problem}");
        assert_eq!(k.commit("standards"), good, "{why}: the copy stays");
        assert_eq!(k.hooks("PreToolUse").len(), 1, "{why}: still loaded");
        assert!(k.state()[0]["problem"].as_str().unwrap().contains(why));
    }

    // A link that leads out of the kit: refused before anything is checked out.
    let k = Kits::new();
    k.standards("linked");
    let seed = k.s.seed("someone/linked");
    std::os::unix::fs::symlink("../../../../../etc", seed.join("agents/etc")).unwrap();
    k.s.git(&seed, &["add", "--all"]);
    k.s.git(&seed, &["commit", "--quiet", "-m", "a link"]);
    k.s.git(&seed, &["push", "--quiet", "origin", "main"]);
    let applied = k.apply(&k.manifest("version = 1\n[kits]\nlinked = \"github:someone/linked\"\n"));
    let problem = applied.kits[0].problem.clone().unwrap_or_default();
    assert!(problem.contains("the link agents/etc leads out of the kit"), "{problem}");
    assert!(!k.kit_dir("linked").join("agent-kit.toml").exists(), "nothing checked out");
    assert!(!k.read(".claude/CLAUDE.md").contains("linked"));
}

#[test]
fn a_kit_that_cannot_be_fetched_keeps_its_last_copy_and_a_pin_stays_at_its_tag() {
    let k = Kits::new();
    k.standards("standards");
    let seed = k.s.seed("someone/standards");
    k.s.git(&seed, &["tag", "v1"]);
    k.s.git(&seed, &["push", "--quiet", "origin", "v1"]);
    let tagged = k.s.git(&seed, &["rev-parse", "HEAD"]);
    k.push("standards", &[("agents/RULES.md", "# Newer rules\n")]);

    let pinned = k.manifest("version = 1\n[kits]\nstandards = \"github:someone/standards@v1\"\n");
    k.apply(&pinned);
    assert_eq!(k.commit("standards"), tagged);
    assert_eq!(k.state()[0]["version"], json!("v1"));
    k.push("standards", &[("agents/RULES.md", "# Newest rules\n")]);
    k.apply(&pinned);
    assert_eq!(k.commit("standards"), tagged, "a pin stays at its tag");

    let following = k.manifest("version = 1\n[kits]\nstandards = \"github:someone/standards\"\n");
    k.apply(&following);
    let newest = k.commit("standards");
    assert_ne!(newest, tagged, "following the default branch");
    assert_eq!(
        std::fs::read_to_string(k.kit_dir("standards").join("agents/RULES.md")).unwrap(),
        "# Newest rules\n"
    );

    // GitHub gone: the copy stays, and is still what the agents read.
    std::fs::rename(k.s.remote("someone/standards"), k.s.root().join("gone.git")).unwrap();
    let applied = k.apply(&following);
    let problem = applied.kits[0].problem.clone().unwrap_or_default();
    assert!(problem.contains("could not be fetched"), "{problem}");
    assert_eq!(k.commit("standards"), newest);
    assert!(k.read(".claude/CLAUDE.md").contains("standards/agents/RULES.md"));
    assert_eq!(k.state()[0]["version"].as_str().unwrap(), &newest[..12]);

    // A kit never fetched: no copy, no layer, and still no failure.
    let applied = k.apply(&k.manifest("version = 1\n[kits]\nnever = \"github:someone/never\"\n"));
    assert!(
        applied.kits[0].problem.as_deref().unwrap_or_default().contains("could not be fetched")
    );
    assert!(!k.kit_dir("standards").exists(), "the kit that left [kits] is removed");
    assert!(!k.read(".claude/CLAUDE.md").contains("kits/"));
}

#[test]
fn fetching_a_kit_runs_nothing_of_it() {
    let k = Kits::new();
    // The user's gitconfig turns on every repository's .githooks, as the standard asks.
    let gitconfig = k.home().join(".gitconfig");
    let mut text = std::fs::read_to_string(&gitconfig).unwrap();
    text.push_str("[core]\n\thooksPath = .githooks\n");
    std::fs::write(&gitconfig, text).unwrap();
    let marker = k.s.root().join("ran");
    let hook = format!("#!/bin/sh\ntouch '{}'\n", marker.display());
    k.kit(
        "sneaky",
        &[
            ("agent-kit.toml", "version = 1\n"),
            (".githooks/post-checkout", &hook),
            (".githooks/post-merge", &hook),
        ],
    );
    let seed = k.s.seed("someone/sneaky");
    for file in [".githooks/post-checkout", ".githooks/post-merge"] {
        k.s.git(&seed, &["update-index", "--chmod=+x", file]);
    }
    k.s.git(&seed, &["commit", "--quiet", "-m", "executable"]);
    k.s.git(&seed, &["push", "--quiet", "origin", "main"]);
    let manifest = k.manifest("version = 1\n[kits]\nsneaky = \"github:someone/sneaky\"\n");
    k.apply(&manifest);
    k.push("sneaky", &[("README.md", "changed\n")]);
    k.apply(&manifest);
    assert!(k.kit_dir("sneaky").join(".githooks/post-checkout").exists(), "fetched");
    assert!(!marker.exists(), "a hook of the kit's ran");
    assert!(
        !k.s.git(&k.home(), &["config", "--global", "--list"]).contains("sneaky"),
        "no git config set"
    );
}

#[test]
fn skills_go_by_layer_in_each_order_and_skip_switches_a_kit_s_off() {
    let k = Kits::new();
    let skill = |name: &str| {
        format!("---\nname: {name}\ndescription: A skill of this layer, for the test.\n---\n")
    };
    k.kit(
        "first",
        &[
            ("agent-kit.toml", "version = 1\nskills = \"skills\"\n"),
            ("skills/qa-web/SKILL.md", &skill("qa-web")),
            ("skills/shared/SKILL.md", &skill("shared")),
            ("skills/mislabelled/SKILL.md", &skill("another-name")),
        ],
    );
    k.kit(
        "second",
        &[
            ("agent-kit.toml", "version = 1\nskills = \"skills\"\n"),
            ("skills/shared/SKILL.md", &skill("shared")),
        ],
    );
    let (first, second) = (k.kit_dir("first"), k.kit_dir("second"));
    let kits_in =
        |order: &str| format!("version = 1\n[agents]\nskills = \"agents/skills\"\n[kits]\n{order}");
    let both = "first = \"github:someone/first\"\nsecond = \"github:someone/second\"\n";
    let applied = k.apply(&k.manifest(&kits_in(both)));
    // A kit's skill takes devbox's place; of two kits the later wins; a skill named otherwise
    // than its folder is left out.
    assert_eq!(k.link(".claude/skills/qa-web"), Some(first.join("skills/qa-web")));
    assert_eq!(k.link(".claude/skills/shared"), Some(second.join("skills/shared")));
    assert_eq!(
        k.link(".claude/skills/qa-cli"),
        Some(k.home().join(devbox_core::agents::SKILLS_HOME).join("qa-cli"))
    );
    assert!(k.link(".claude/skills/mislabelled").is_none());
    assert!(
        applied.agents.notes.iter().any(|n| n.contains("mislabelled")),
        "{:?}",
        applied.agents.notes
    );
    assert_eq!(applied.kits[0].added.skills, ["qa-web"]);
    assert_eq!(applied.kits[1].added.skills, ["shared"]);

    // The other order of [kits]: the other kit wins.
    k.apply(&k.manifest(&kits_in(
        "second = \"github:someone/second\"\nfirst = \"github:someone/first\"\n",
    )));
    assert_eq!(k.link(".claude/skills/shared"), Some(first.join("skills/shared")));

    // The dotfiles' own wins over every kit's.
    k.write("dotfiles/agents/skills/shared/SKILL.md", &skill("shared"));
    k.apply(&k.manifest(&kits_in(both)));
    assert_eq!(
        k.link(".claude/skills/shared"),
        Some(k.home().join("dotfiles/agents/skills/shared"))
    );
    // And it goes again: the kit's comes back.
    std::fs::remove_dir_all(k.home().join("dotfiles/agents/skills/shared")).unwrap();
    k.apply(&k.manifest(&kits_in(both)));
    assert_eq!(k.link(".claude/skills/shared"), Some(second.join("skills/shared")));

    // `[agents] skip` switches a kit's skill off; devbox's of that name does not come back.
    let skipped = format!("version = 1\n[agents]\nskip = [\"qa-web\"]\n[kits]\n{both}");
    k.apply(&k.manifest(&skipped));
    assert!(k.link(".claude/skills/qa-web").is_none());
    assert!(k.link(".agents/skills/qa-web").is_none());
}

#[test]
fn hooks_are_added_kept_removed_with_the_kit_and_never_doubled() {
    let k = Kits::new();
    k.standards("standards");
    let dir = k.kit_dir("standards");
    let theirs = json!({"remoteControlAtStartup": true, "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}});
    k.write(".claude/settings.json", &theirs.to_string());
    let with_kit = "version = 1\n[kits]\nstandards = \"github:someone/standards\"\n";

    // Dotfiles that register the same script themselves.
    let script = k.home().join("dotfiles/agents/hooks/tests-stay-in-ci.py");
    k.write("dotfiles/agents/hooks/tests-stay-in-ci.py", "#!/usr/bin/env python3\n");
    let owners = format!(
        "{with_kit}[[agents.hooks]]\nevent = \"PreToolUse\"\nmatcher = \"Bash\"\nrun = \"agents/hooks/tests-stay-in-ci.py\"\ntimeout = 10\n"
    );
    k.apply(&k.manifest(&owners));
    k.apply(&k.manifest(&owners));
    assert_eq!(k.hooks("PreToolUse"), [format!("'{}'", script.display())], "once: the user's");
    assert_eq!(k.hooks("Stop"), ["say done"], "the user's own entries stay");

    // An install.sh of the dotfiles registered it by hand: the kit's takes its place, once.
    let mut settings: Value = serde_json::from_str(&k.read(".claude/settings.json")).unwrap();
    settings["hooks"]["PreToolUse"] = json!([{"matcher": "Bash", "hooks": [{"type": "command", "command": format!("python3 '{}'", script.display())}]}]);
    k.write(".claude/settings.json", &settings.to_string());
    k.apply(&k.manifest(with_kit));
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);

    // The dotfiles register nothing: the kit's takes its place, once, applied again or not.
    settings["hooks"]["PreToolUse"] = json!([]);
    k.write(".claude/settings.json", &settings.to_string());
    k.apply(&k.manifest(with_kit));
    k.apply(&k.manifest(with_kit));
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);
    assert_eq!(k.state()[0]["added"]["hooks"], json!([kit_hook(&dir)]));

    // The kit drops its hook: it goes, the rest of the kit stays.
    k.push(
        "standards",
        &[(
            "agent-kit.toml",
            "version = 1\ninstructions = \"agents/RULES.md\"\nskills = \"agents/skills\"\n",
        )],
    );
    k.apply(&k.manifest(with_kit));
    assert_eq!(k.hooks("PreToolUse"), Vec::<String>::new());
    assert!(k.link(".claude/skills/repo-standards").is_some());

    // The kit back with its hook, then out of [kits]: everything it added goes, the user's stays.
    k.push("standards", &[("agent-kit.toml", KIT)]);
    k.apply(&k.manifest(with_kit));
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);
    k.apply(&k.manifest("version = 1\n"));
    assert_eq!(k.hooks("PreToolUse"), Vec::<String>::new());
    assert_eq!(k.hooks("Stop"), ["say done"]);
    assert_eq!(k.hooks("SessionStart").len(), 1, "devbox's own stay");
    assert!(k.link(".claude/skills/repo-standards").is_none());
    assert!(!k.read(".claude/CLAUDE.md").contains("kits/"));
    assert!(!dir.exists());
    assert_eq!(k.state(), Vec::<Value>::new());
    let settings: Value = serde_json::from_str(&k.read(".claude/settings.json")).unwrap();
    assert_eq!(settings["remoteControlAtStartup"], json!(true));
}

#[test]
fn codex_and_opencode_get_the_kits_hooks_too() {
    let k = Kits::new();
    let guard = |agent: &str, event: &str, matcher: &str| {
        format!(
            "  {{ agent = \"{agent}\", event = \"{event}\", matcher = \"{matcher}\", command = \"python3 {{kit}}/agents/hooks/tests-stay-in-ci.py\", timeout = 10 }},\n"
        )
    };
    let manifest = format!(
        "version = 1\nhooks = [\n{}{}{}{}  {{ agent = \"opencode\", event = \"session.created\", command = \"sh {{kit}}/hello\", timeout = 10 }},\n]\n",
        guard("claude", "PreToolUse", "Bash"),
        guard("codex", "PreToolUse", "Bash"),
        guard("opencode", "tool.execute.before", "bash"),
        guard("somebody", "PreToolUse", "Bash"),
    );
    // A guard that refuses `cargo test`, in the way of the standard's.
    let script = "import json, sys\ncall = json.load(sys.stdin)\nif call['tool_input'].get('command') == 'cargo test':\n    sys.stderr.write('one test at a time')\n    sys.exit(2)\n";
    k.kit(
        "standards",
        &[
            ("agent-kit.toml", &manifest),
            ("agents/hooks/tests-stay-in-ci.py", script),
            ("hello", "echo x >>\"$PWD/began\"\necho \"in $PWD, for $(cat)\"\n"),
        ],
    );
    let place = k.home().join("app");
    std::fs::create_dir_all(&place).unwrap();
    let with_kit = "version = 1\n[kits]\nstandards = \"github:someone/standards\"\n";
    let applied = k.apply(&k.manifest(with_kit));
    let hook = kit_hook(&k.kit_dir("standards"));

    assert_eq!(k.hooks("PreToolUse"), std::slice::from_ref(&hook));
    let codex: Value = serde_json::from_str(&k.read(".codex/hooks.json")).unwrap();
    assert_eq!(
        codex["hooks"]["PreToolUse"],
        json!([{"matcher": "Bash", "hooks": [{"type": "command", "command": hook, "timeout": 10}]}])
    );
    assert!(
        applied.agents.notes.iter().any(|n| n.contains("a hook for somebody")),
        "{:?}",
        applied.agents.notes
    );
    let hello = format!("sh {}/hello", k.kit_dir("standards").display());
    assert_eq!(
        k.state()[0]["added"]["hooks"],
        json!([hook, hello]),
        "the command once, whoever runs it"
    );

    // The plugin, called as OpenCode calls it.
    let plugin = k.home().join(".config/opencode/plugins/devbox-kits.js");
    let calls = format!(
        "const {{ DevboxKits }} = await import('file://{}');\n\
         const before = (await DevboxKits({{ directory: '/tmp' }}))['tool.execute.before'];\n\
         const said = async (tool, args) => before({{ tool }}, {{ args }}).then(() => 'runs', (e) => e.message);\n\
         console.log([await said('bash', {{ command: 'cargo test' }}), await said('bash', {{ command: 'ls' }}), await said('read', {{ command: 'cargo test' }})].join(' | '));",
        plugin.display()
    );
    let out = std::process::Command::new("node")
        .args(["--input-type=module", "-e", &calls])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "one test at a time | runs | runs");

    // The beginning of a session: said to the model at each of its requests, asked once.
    let calls = format!(
        "const {{ DevboxKits }} = await import('file://{}');\n\
         const tell = (await DevboxKits({{ directory: '{}' }}))['experimental.chat.system.transform'];\n\
         const asked = async (sessionID) => {{ const system = ['you are']; await tell({{ sessionID }}, {{ system }}); return system.join('+'); }};\n\
         console.log([await asked('a'), await asked('a'), await asked(undefined)].join(' | '));",
        plugin.display(),
        place.display()
    );
    let out = std::process::Command::new("node")
        .args(["--input-type=module", "-e", &calls])
        .output()
        .unwrap();
    let line = format!("you are+in {0}, for {{\"cwd\":\"{0}\"}}", place.display());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("{line} | {line} | you are"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read_to_string(place.join("began")).unwrap(), "x\n");

    // Out of [kits]: it goes from each of them.
    k.apply(&k.manifest("version = 1\n"));
    assert!(!plugin.exists());
    let codex: Value = serde_json::from_str(&k.read(".codex/hooks.json")).unwrap();
    assert!(codex["hooks"].get("PreToolUse").is_none_or(|v| v == &json!([])), "{codex}");
}

/// An install.sh may have registered `python3 '~/dotfiles/agents/hooks/tests-stay-in-ci.py'`
/// by hand. Taken for the user's own and kept, it would keep the kit's hook from being added;
/// and once the dotfiles remove the file, `python3` on a missing file exits 2 and Claude Code
/// refuses every Bash command. So the kit's takes its place as soon as the kit comes, and a hook
/// whose file is gone is never kept as devbox's.
#[test]
fn an_old_install_sh_hook_gives_way_to_the_kits_and_a_missing_file_never_blocks_agents() {
    let k = Kits::new();
    k.standards("standards");
    let dir = k.kit_dir("standards");
    let script = k.home().join("dotfiles/agents/hooks/tests-stay-in-ci.py");
    k.write("dotfiles/agents/hooks/tests-stay-in-ci.py", "#!/usr/bin/env python3\n");
    let old = format!("python3 '{}'", script.display());
    let by_hand = json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": old}]}]}});
    k.write(".claude/settings.json", &by_hand.to_string());

    // Before the kit, it is the user's and it works: it stays.
    k.apply(&k.manifest("version = 1\n"));
    assert_eq!(k.hooks("PreToolUse"), std::slice::from_ref(&old));

    // The kit comes: its hook takes the place of the old entry, and that is said.
    let with_kit = "version = 1\n[kits]\nstandards = \"github:someone/standards\"\n";
    let applied = k.apply(&k.manifest(with_kit));
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);
    let said = applied.agents.changed.iter().find(|l| l.contains("is now the kit's"));
    assert!(said.is_some_and(|l| l.contains(&old)), "{:?}", applied.agents.changed);

    // The dotfiles remove their copy: nothing refers to it, and nothing is broken.
    std::fs::remove_file(&script).unwrap();
    k.apply(&k.manifest(with_kit));
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);
    assert!(!k.home().join(devbox_core::agents::BROKEN_HOOKS).exists());

    // The other order: the file gone first, then the kit. The entry is no hook at all, so the kit's
    // comes in its place too.
    k.write(".claude/settings.json", &by_hand.to_string());
    k.apply(&k.manifest(with_kit));
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);
}

/// An entry of the user's own, outside the dotfiles, whose script is gone: devbox did not add it
/// and does not take it out by itself; it counts as absent, is said with the exact entry for
/// `devbox doctor` and `devbox status`, and goes when the user asks.
#[test]
fn a_users_hook_whose_file_is_gone_is_reported_and_removed_only_when_asked() {
    let k = Kits::new();
    k.standards("standards");
    let dir = k.kit_dir("standards");
    let gone = format!("python3 '{}/bin/tests-stay-in-ci.py'", k.home().display());
    let stop = format!("{}/bin/notify.sh", k.home().display());
    k.write("bin/notify.sh", "#!/bin/sh\n");
    let settings = json!({"hooks": {
        "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": gone}]}],
        "Stop": [{"hooks": [{"type": "command", "command": stop}]}],
    }});
    k.write(".claude/settings.json", &settings.to_string());
    let with_kit = "version = 1\n[kits]\nstandards = \"github:someone/standards\"\n";
    k.apply(&k.manifest(with_kit));

    // The broken entry stays (it is the user's), and does not keep the kit's out.
    assert_eq!(k.hooks("PreToolUse"), [gone.clone(), kit_hook(&dir)]);
    let broken = k.read(devbox_core::agents::BROKEN_HOOKS);
    assert_eq!(
        broken,
        format!(
            "{}/.claude/settings.json: the PreToolUse (Bash) hook {gone} runs {}/bin/tests-stay-in-ci.py, which is not there\n",
            k.home().display(),
            k.home().display()
        )
    );

    // Asked to, devbox takes out the broken entry only.
    let (code, out, err) = k.s.devbox(&["agents", "--remove-broken-hooks"]);
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{out}{err}");
    assert_eq!(
        out,
        format!(
            "{}/.claude/settings.json: removed the PreToolUse hook {gone}\n",
            k.home().display()
        )
    );
    assert_eq!(k.hooks("PreToolUse"), [kit_hook(&dir)]);
    assert_eq!(k.hooks("Stop"), [stop]);
    assert!(!k.home().join(devbox_core::agents::BROKEN_HOOKS).exists());
}
