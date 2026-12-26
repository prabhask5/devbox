//! What devbox gives every agent (`devbox_core::agents`), run for real in a temporary home: the
//! machine instructions before the user's, `qa` and the skills, the hooks, the services' PATH and
//! what every repository ignores. With no dotfiles at all, with the user's dotfiles, and in both
//! orders against dotfiles that set the same things up themselves.

use std::path::{Path, PathBuf};

use devbox_core::agents::{self, Setup};
use devbox_core::config::{DotfilesManifest, dotfiles_manifest};
use devbox_core::system::Host;
use devbox_tests::sandbox::TempDir;
use serde_json::{Value, json};

struct Home {
    dir: TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Self { dir: TempDir::new() };
        for dir in [".claude", ".codex", ".config/opencode", "code"] {
            std::fs::create_dir_all(home.path(dir)).unwrap();
        }
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.path(relative)).unwrap_or_else(|e| panic!("{relative}: {e}"))
    }

    fn link(&self, relative: &str) -> PathBuf {
        std::fs::read_link(self.path(relative)).unwrap_or_else(|e| panic!("{relative}: {e}"))
    }

    fn manifest(&self, text: &str) -> DotfilesManifest {
        self.write("dotfiles/devbox.toml", text);
        dotfiles_manifest("devbox.toml", text).unwrap().value
    }

    fn apply(&self, manifest: &DotfilesManifest) -> agents::Applied {
        let system = Host::new();
        let home = self.dir.path();
        let dotfiles = home.join("dotfiles");
        let setup = Setup {
            home,
            dotfiles: &dotfiles,
            agents: &manifest.agents,
            context_dir: "dotfiles/context",
            kits: &[],
        };
        agents::apply(&system, &setup)
    }

    fn settings(&self) -> Value {
        serde_json::from_str(&self.read(".claude/settings.json")).unwrap()
    }

    /// Every command registered for an event in Claude Code's settings.
    fn hooks(&self, event: &str) -> Vec<String> {
        self.settings()["hooks"][event]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
            .filter_map(|h| h["command"].as_str().map(str::to_owned))
            .collect()
    }
}

fn no_dotfiles() -> DotfilesManifest {
    dotfiles_manifest("devbox.toml", "version = 1\n").unwrap().value
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
}

#[test]
fn without_dotfiles_every_agent_gets_the_machine_instructions_qa_the_skills_and_the_hooks() {
    let home = Home::new();
    git(&home.path("code"), &["init", "-q", "app"]);
    let applied = home.apply(&no_dotfiles());

    // The machine instructions, with this machine's memory and disk.
    let text = home.read(".config/devbox/AGENTS.md");
    assert!(!text.contains('{'), "every number is filled in: {text}");
    assert!(text.contains(" GiB of memory**") && text.contains("$DEVBOX_SESSION_DIR"), "{text}");
    assert_eq!(home.read(".claude/CLAUDE.md"), "@~/.config/devbox/AGENTS.md\n");
    let codex = home.read(".codex/AGENTS.md");
    assert!(
        codex.starts_with("<!-- devbox:") && codex.contains("# This machine: a devbox"),
        "{codex}"
    );
    assert_eq!(home.link(".config/opencode/AGENTS.md"), home.path(".config/devbox/AGENTS.md"));

    // qa, and the skills where Claude Code and Codex look.
    assert_eq!(home.link(".local/bin/qa"), home.path(".local/share/devbox/bin/qa"));
    assert!(home.read(".local/share/devbox/bin/qa").starts_with("#!/usr/bin/env python3"));
    for dir in [".claude/skills", ".agents/skills"] {
        for skill in ["dev-stack", "qa-web", "qa-backend", "qa-cli", "qa-mobile"] {
            assert_eq!(
                home.link(&format!("{dir}/{skill}")),
                home.path(&format!(".local/share/devbox/skills/{skill}"))
            );
        }
    }
    assert!(home.path(".local/share/devbox/skills/qa-web/scripts/sweep.mjs").exists());

    // devbox's session hooks in each agent's settings.
    let devbox = home.path(".local/bin/devbox");
    assert_eq!(
        home.hooks("SessionStart"),
        [format!("'{}' session hook claude start", devbox.display())]
    );
    assert_eq!(
        home.hooks("SessionEnd"),
        [format!("'{}' session hook claude end", devbox.display())]
    );
    let codex_hooks: Value = serde_json::from_str(&home.read(".codex/hooks.json")).unwrap();
    assert!(codex_hooks["hooks"]["SessionStart"].to_string().contains("session hook codex start"));

    // And the hooks that say when each works and when it waits for its user, which decides
    // whether it keeps the VM awake.
    let said = |what: &str| format!("'{}' session hook claude {what}", devbox.display());
    for (event, what) in [
        ("UserPromptSubmit", "working"),
        ("PostToolUse", "working"),
        ("Stop", "waiting"),
        ("Notification", "waiting"),
    ] {
        assert_eq!(home.hooks(event), [said(what)], "{event}");
    }
    let waits = &home.settings()["hooks"]["Notification"][0]["matcher"];
    assert_eq!(waits, "permission_prompt|idle_prompt|elicitation_dialog");
    for (event, what) in
        [("UserPromptSubmit", "working"), ("Stop", "waiting"), ("PermissionRequest", "waiting")]
    {
        let text = codex_hooks["hooks"][event].to_string();
        assert!(text.contains(&format!("session hook codex {what}")), "{event}: {text}");
    }
    // OpenCode has no hooks: a plugin of devbox's runs the same command on its events.
    let plugin = home.read(".config/opencode/plugins/devbox.js");
    assert!(plugin.starts_with("// devbox: tells devbox when OpenCode works"), "{plugin}");
    for part in [
        "session.idle",
        "\"waiting\"",
        "\"working\"",
        "session hook opencode lines",
        "output.system.push(lines)",
    ] {
        assert!(plugin.contains(part), "{part}: {plugin}");
    }
    assert!(plugin.contains(&format!("{:?}", devbox.display().to_string())), "{plugin}");
    // devrexd has Codex trust them, so there is nothing for the user to do.
    assert_eq!(applied.notes, [] as [String; 0]);

    // The services' PATH, and what every repository ignores.
    assert!(
        home.read(".config/environment.d/10-devbox-path.conf")
            .contains("${HOME}/.local/share/mise/shims")
    );
    assert_eq!(
        home.read("code/app/.git/info/exclude")
            .lines()
            .filter(|l| l.starts_with('.'))
            .collect::<Vec<_>>(),
        [".qa/", ".playwright-cli/", ".claude/worktrees/"]
    );

    // A second run changes nothing.
    let again = home.apply(&no_dotfiles());
    assert_eq!(again.changed, [] as [String; 0]);
}

#[test]
fn a_skill_of_the_dotfiles_takes_the_place_of_devbox_s_and_skip_switches_one_off() {
    let home = Home::new();
    home.write("dotfiles/agents/skills/qa-web/SKILL.md", "the user's\n");
    home.write("dotfiles/agents/skills/mine/SKILL.md", "the user's own\n");
    let manifest = home
        .manifest("version = 1\n[agents]\nskills = \"agents/skills\"\nskip = [\"qa-mobile\"]\n");
    home.apply(&manifest);
    let theirs = home.path("dotfiles/agents/skills");
    assert_eq!(home.link(".claude/skills/qa-web"), theirs.join("qa-web"));
    assert_eq!(home.link(".agents/skills/mine"), theirs.join("mine"));
    assert_eq!(home.link(".claude/skills/qa-cli"), home.path(".local/share/devbox/skills/qa-cli"));
    assert!(!home.path(".claude/skills/qa-mobile").exists(), "switched off");

    // The dotfiles take their copy out: devbox's comes back in its place.
    std::fs::remove_dir_all(theirs.join("qa-web")).unwrap();
    let manifest = home.manifest("version = 1\n[agents]\nskills = \"agents/skills\"\n");
    home.apply(&manifest);
    assert_eq!(home.link(".claude/skills/qa-web"), home.path(".local/share/devbox/skills/qa-web"));
    assert_eq!(
        home.link(".claude/skills/qa-mobile"),
        home.path(".local/share/devbox/skills/qa-mobile")
    );

    // A folder of the user's under a skill's name is never touched.
    std::fs::remove_file(home.path(".agents/skills/qa-cli")).unwrap();
    home.write(".agents/skills/qa-cli/SKILL.md", "made by hand\n");
    home.apply(&manifest);
    assert_eq!(home.read(".agents/skills/qa-cli/SKILL.md"), "made by hand\n");
}

#[test]
fn qa_of_the_user_s_own_stays_and_one_left_dangling_by_the_dotfiles_is_replaced() {
    // Dotfiles whose install.sh linked a qa of their own: it stays theirs.
    let home = Home::new();
    home.write("dotfiles/agents/skills/dev-stack/scripts/qa", "#!/bin/sh\necho theirs\n");
    std::fs::create_dir_all(home.path(".local/bin")).unwrap();
    std::os::unix::fs::symlink(
        home.path("dotfiles/agents/skills/dev-stack/scripts/qa"),
        home.path(".local/bin/qa"),
    )
    .unwrap();
    let applied = home.apply(&no_dotfiles());
    assert_eq!(
        home.link(".local/bin/qa"),
        home.path("dotfiles/agents/skills/dev-stack/scripts/qa")
    );
    assert!(applied.notes.iter().any(|n| n.contains("qa is not devbox's")), "{:?}", applied.notes);

    // The file is gone from the dotfiles: devbox's qa takes the dangling link's place.
    std::fs::remove_dir_all(home.path("dotfiles/agents/skills/dev-stack")).unwrap();
    home.apply(&no_dotfiles());
    assert_eq!(home.link(".local/bin/qa"), home.path(".local/share/devbox/bin/qa"));

    // A qa the user wrote themselves is never replaced; `skip` takes devbox's link away.
    let other = Home::new();
    other.write(".local/bin/qa", "#!/bin/sh\necho mine\n");
    other.apply(&no_dotfiles());
    assert_eq!(other.read(".local/bin/qa"), "#!/bin/sh\necho mine\n");
    let skipped = home.manifest("version = 1\n[agents]\nskip = [\"qa\"]\n");
    home.apply(&skipped);
    assert!(std::fs::symlink_metadata(home.path(".local/bin/qa")).is_err());
}

#[test]
fn the_user_s_hook_is_registered_once_in_either_order_and_their_own_entries_stay() {
    let home = Home::new();
    let script = home.path("dotfiles/agents/hooks/tests-stay-in-ci.py");
    home.write("dotfiles/agents/hooks/tests-stay-in-ci.py", "#!/usr/bin/env python3\n");
    // One order: the dotfiles' own install.sh registered it, with their own entry beside it.
    let old_entry = format!("python3 '{}'", script.display());
    let settings = json!({
        "remoteControlAtStartup": true,
        "hooks": {"PreToolUse": [
            {"matcher": "Bash", "hooks": [{"type": "command", "command": old_entry, "timeout": 10}]},
            {"matcher": "Edit", "hooks": [{"type": "command", "command": "my-own-check", "timeout": 5}]}
        ]}
    });
    home.write(".claude/settings.json", &settings.to_string());
    let with_hook = "version = 1\n[[agents.hooks]]\nevent = \"PreToolUse\"\nmatcher = \"Bash\"\nrun = \"agents/hooks/tests-stay-in-ci.py\"\ntimeout = 10\n";
    let manifest = home.manifest(with_hook);
    home.apply(&manifest);
    home.apply(&manifest);
    assert_eq!(
        home.hooks("PreToolUse"),
        [old_entry.clone(), "my-own-check".to_owned()],
        "registered already: not twice"
    );
    assert_eq!(home.settings()["remoteControlAtStartup"], json!(true));

    // The user's own entry goes (their install.sh does not add it): devbox's takes its place.
    let mut settings = home.settings();
    settings["hooks"]["PreToolUse"].as_array_mut().unwrap().remove(0);
    home.write(".claude/settings.json", &settings.to_string());
    home.apply(&manifest);
    let devbox_entry = format!("'{}'", script.display());
    assert_eq!(home.hooks("PreToolUse"), ["my-own-check".to_owned(), devbox_entry.clone()]);

    // The other order: devbox's entry first, then an old install.sh run again. Its jq takes out
    // every entry naming the script and adds its own: one entry either way, and devbox does not
    // put its own back beside it.
    let mut settings = home.settings();
    let groups = settings["hooks"]["PreToolUse"].as_array_mut().unwrap();
    groups.retain(|g| !g.to_string().contains("tests-stay-in-ci.py"));
    groups.push(json!({"matcher": "Bash", "hooks": [{"type": "command", "command": old_entry, "timeout": 10}]}));
    home.write(".claude/settings.json", &settings.to_string());
    home.apply(&manifest);
    assert_eq!(home.hooks("PreToolUse"), ["my-own-check".to_owned(), old_entry.clone()]);

    // The key taken out of the manifest: devbox's own entry goes, nobody else's.
    let mut settings = home.settings();
    let groups = settings["hooks"]["PreToolUse"].as_array_mut().unwrap();
    groups.retain(|g| !g.to_string().contains("tests-stay-in-ci.py"));
    home.write(".claude/settings.json", &settings.to_string());
    home.apply(&manifest);
    assert_eq!(home.hooks("PreToolUse"), ["my-own-check".to_owned(), devbox_entry]);
    home.apply(&home.manifest("version = 1\n"));
    assert_eq!(home.hooks("PreToolUse"), ["my-own-check".to_owned()]);
    assert_eq!(home.hooks("SessionStart").len(), 1, "devbox's own stay");
}

#[test]
fn the_machine_instructions_are_read_before_the_user_s_by_every_agent() {
    let home = Home::new();
    home.write("dotfiles/agents/AGENTS.md", "# How to work with me\n");
    // Dotfiles that linked their file for Codex and opencode, and a CLAUDE.md that names it.
    std::os::unix::fs::symlink(
        home.path("dotfiles/agents/AGENTS.md"),
        home.path(".codex/AGENTS.md"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        home.path("dotfiles/agents/AGENTS.md"),
        home.path(".config/opencode/AGENTS.md"),
    )
    .unwrap();
    home.write(
        ".claude/CLAUDE.md",
        "@~/dotfiles/agents/AGENTS.md\n@~/dotfiles/context/summary.md\n",
    );
    let manifest = home.manifest("version = 1\n[agents]\ninstructions = \"agents/AGENTS.md\"\n");
    home.apply(&manifest);
    assert_eq!(
        home.read(".claude/CLAUDE.md"),
        "@~/.config/devbox/AGENTS.md\n@~/dotfiles/agents/AGENTS.md\n"
    );
    let codex = home.read(".codex/AGENTS.md");
    let (machine, owner) =
        (codex.find("# This machine").unwrap(), codex.find("# How to work with me").unwrap());
    assert!(machine < owner, "devbox's first, the user's last: {codex}");
    assert_eq!(home.link(".config/opencode/AGENTS.md"), home.path(".config/devbox/AGENTS.md"));
    let opencode: Value =
        serde_json::from_str(&home.read(".config/opencode/opencode.json")).unwrap();
    assert_eq!(opencode["instructions"], json!(["~/dotfiles/agents/AGENTS.md"]));

    // The user changes their file: Codex's copy follows at the next run (every sync of the dotfiles).
    home.write("dotfiles/agents/AGENTS.md", "# How to work with me, again\n");
    home.apply(&manifest);
    assert!(home.read(".codex/AGENTS.md").contains("again"));

    // A CLAUDE.md the user wrote by hand, with no instructions in the dotfiles: it stays.
    let other = Home::new();
    other.write(".claude/CLAUDE.md", "my own\n");
    let applied = other.apply(&no_dotfiles());
    assert_eq!(other.read(".claude/CLAUDE.md"), "my own\n");
    assert!(
        applied.notes.iter().any(|n| n.contains("@~/.config/devbox/AGENTS.md")),
        "{:?}",
        applied.notes
    );
    // With instructions in the dotfiles it is kept aside, as the dotfiles always did.
    other.write("dotfiles/agents/AGENTS.md", "# mine\n");
    let manifest = other.manifest("version = 1\n[agents]\ninstructions = \"agents/AGENTS.md\"\n");
    other.apply(&manifest);
    assert_eq!(other.read(".local/state/devbox/before-dotfiles/.claude/CLAUDE.md"), "my own\n");
    assert!(other.read(".claude/CLAUDE.md").starts_with("@~/.config/devbox/AGENTS.md\n"));
}

/// The developer context reaches every agent, wherever it is written (in the dotfiles, or in
/// devbox's folder while it has a branch of its own), with instructions in the dotfiles and
/// without: after the machine's and the user's, and only once there is one.
#[test]
fn every_agent_reads_the_context_after_the_user_s_instructions_once_there_is_one() {
    let named = "version = 1\n[agents]\ninstructions = \"agents/AGENTS.md\"\n";
    for (branch, at) in [
        ("", "dotfiles/notes"),
        ("branch = \"context\"\n", ".local/share/devbox/context-branch/notes"),
    ] {
        for instructions in [true, false] {
            let home = Home::new();
            let mut manifest = format!("version = 1\n[context]\ndir = \"notes\"\n{branch}");
            if instructions {
                home.write("dotfiles/agents/AGENTS.md", "# How to work with me\n");
                manifest = format!("{named}[context]\ndir = \"notes\"\n{branch}");
            }
            let manifest = home.manifest(&manifest);
            let write = || {
                devbox_core::dotfiles::instructions(
                    &Host::new(),
                    home.dir.path(),
                    &home.path("dotfiles"),
                    &manifest,
                );
            };
            let summary = format!("{at}/summary.md");

            // No context yet: nothing names one.
            write();
            assert!(!home.read(".claude/CLAUDE.md").contains("summary.md"), "{at}");
            assert!(!home.read(".codex/AGENTS.md").contains("summary.md"), "{at}");
            assert!(
                !std::fs::read_to_string(home.path(".config/opencode/opencode.json"))
                    .unwrap_or_default()
                    .contains("summary.md"),
                "{at}"
            );

            home.write(&summary, "# About Alex\n\nBuilds atlas.\n");
            write();
            let own = if instructions { "@~/dotfiles/agents/AGENTS.md\n" } else { "" };
            assert_eq!(
                home.read(".claude/CLAUDE.md"),
                format!("@~/.config/devbox/AGENTS.md\n{own}@~/{summary}\n")
            );
            let codex = home.read(".codex/AGENTS.md");
            let at_of = |text: &str| codex.find(text).unwrap_or_else(|| panic!("{text}: {codex}"));
            assert!(at_of("# This machine") < at_of(&format!("`~/{summary}`")));
            assert!(at_of(&format!("`~/{summary}`")) < at_of("Builds atlas."));
            if instructions {
                assert!(at_of("# How to work with me") < at_of(&format!("`~/{summary}`")));
            }
            let opencode: Value =
                serde_json::from_str(&home.read(".config/opencode/opencode.json")).unwrap();
            let mut listed = vec![format!("~/{summary}")];
            if instructions {
                listed.insert(0, "~/dotfiles/agents/AGENTS.md".to_owned());
            }
            assert_eq!(opencode["instructions"], json!(listed));

            // It changes, and Codex, whose one file holds its text, has the new one.
            home.write(&summary, "# About Alex\n\nBuilds borealis.\n");
            write();
            let codex = home.read(".codex/AGENTS.md");
            assert!(codex.contains("Builds borealis.") && !codex.contains("atlas"), "{codex}");

            // Longer than what Codex reads: named to be read, never cut.
            home.write(&summary, &"All about Alex. ".repeat(3000));
            write();
            let codex = home.read(".codex/AGENTS.md");
            assert!(codex.contains(&format!("read `~/{summary}` before you start")), "{codex}");
            assert!(codex.len() < 32 * 1024 && !codex.contains("All about Alex."));

            // And gone again: nothing names it.
            std::fs::remove_file(home.path(&summary)).unwrap();
            write();
            assert!(!home.read(".claude/CLAUDE.md").contains("summary.md"));
            assert!(!home.read(".codex/AGENTS.md").contains("summary.md"));
            assert!(!home.read(".config/opencode/opencode.json").contains("summary.md"));
        }
    }
}
