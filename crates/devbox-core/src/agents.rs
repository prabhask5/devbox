//! What devbox gives every coding agent in the VM, with or without the user's dotfiles: the
//! machine instructions (written from the VM's real memory and disk, and read before the user's
//! own), the `qa` command and the skills that use it, the session hooks, the `PATH` the user's
//! services start with, and the paths every repository ignores (ARCHITECTURE.md § In the devbox,
//! Agents).
//!
//! The user's dotfiles add to it and win: a skill of theirs with a name of devbox's takes its
//! place, `[agents] skip` switches parts of devbox's off, and `[agents] hooks` registers their own
//! hooks next to devbox's. What is there and is not devbox's (a `qa` of their own, a hook they
//! registered themselves, a `CLAUDE.md` they wrote) is left as it is.

/// How an agent is kept current in the VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Updates {
    /// From npm, through a staging prefix (`devbox maintain`): its package, and the install
    /// scripts npm must be allowed to run for it (npm holds back every other).
    Npm {
        /// npm's name for it.
        package: &'static str,
        /// `--allow-scripts`, when it needs any.
        allow_scripts: Option<&'static str>,
    },
    /// By itself, in the background: devbox only says its version.
    Itself,
}

/// An agent devbox installs in the VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agent {
    /// Its program, and the name devbox and the user use for it.
    pub program: &'static str,
    /// What people call it.
    pub name: &'static str,
    /// How it is kept current.
    pub updates: Updates,
}

/// Every agent devbox installs, the one list `up` (`--no-agent`), `doctor`, `busy` and `maintain`
/// use, so that none of them leaves an agent out.
pub const AGENTS: [Agent; 3] = [
    Agent { program: "claude", name: "Claude Code", updates: Updates::Itself },
    Agent {
        program: "codex",
        name: "Codex",
        updates: Updates::Npm { package: "@openai/codex", allow_scripts: None },
    },
    Agent {
        program: "opencode",
        name: "OpenCode",
        updates: Updates::Npm { package: "opencode-ai", allow_scripts: Some("opencode-ai") },
    },
];

/// The agents' programs, in [`AGENTS`]'s order.
#[must_use]
pub fn programs() -> [&'static str; 3] {
    AGENTS.map(|agent| agent.program)
}

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::config::{DotfilesAgents, DotfilesHook};
use crate::kits::{self, Kit};
use crate::system::{Command, FileKind, System, is_dir};

/// The skills devbox ships: each a folder of files, written to [`SKILLS_HOME`] and linked to
/// where agents look for skills.
pub(crate) const SKILLS: &[(&str, &[(&str, &str)])] = &[
    ("dev-stack", &[("SKILL.md", include_str!("../vm/agents/skills/dev-stack/SKILL.md"))]),
    ("artifacts", &[("SKILL.md", include_str!("../vm/agents/skills/artifacts/SKILL.md"))]),
    ("qa-backend", &[("SKILL.md", include_str!("../vm/agents/skills/qa-backend/SKILL.md"))]),
    ("qa-cli", &[("SKILL.md", include_str!("../vm/agents/skills/qa-cli/SKILL.md"))]),
    (
        "qa-mobile",
        &[
            ("SKILL.md", include_str!("../vm/agents/skills/qa-mobile/SKILL.md")),
            (
                "scripts/android.sh",
                include_str!("../vm/agents/skills/qa-mobile/scripts/android.sh"),
            ),
        ],
    ),
    (
        "qa-web",
        &[
            ("SKILL.md", include_str!("../vm/agents/skills/qa-web/SKILL.md")),
            ("scripts/sweep.mjs", include_str!("../vm/agents/skills/qa-web/scripts/sweep.mjs")),
        ],
    ),
];

/// `qa`: starts what an agent runs for a test and makes sure it ends (`vm/agents/qa`).
pub(crate) const QA: &str = include_str!("../vm/agents/qa");

/// The machine instructions, with `{memory}`, `{disk}` and `{free}` to fill in.
pub(crate) const INSTRUCTIONS: &str = include_str!("../vm/agents/AGENTS.md");

/// Where devbox's skills are written, in the user's home.
pub const SKILLS_HOME: &str = ".local/share/devbox/skills";
/// Where devbox's `qa` is written, in the user's home; `~/.local/bin/qa` links to it.
pub(crate) const QA_HOME: &str = ".local/share/devbox/bin/qa";
/// The machine instructions, in the user's home.
pub(crate) const INSTRUCTIONS_HOME: &str = ".config/devbox/AGENTS.md";
/// The paths devbox's tools and agents leave in a repository, ignored in every one.
pub const IGNORED: [&str; 3] = [".qa/", ".playwright-cli/", ".claude/worktrees/"];

/// Where agents look for skills: Claude Code (and opencode) in the first, Codex (and opencode) in
/// the second.
const SKILL_DIRS: [&str; 2] = [".claude/skills", ".agents/skills"];

const EXCLUDE_BEGIN: &str = "# >>> devbox: what devbox's tools and agents leave";
const EXCLUDE_END: &str = "# <<< devbox";
/// How much of `~/.codex/AGENTS.md` Codex reads.
const CODEX_LIMIT: usize = 32 * 1024;
/// The first line of the Codex instructions devbox writes.
const CODEX_MARK: &str = "<!-- devbox: machine instructions, then the user's. Written by devbox; edit the user's file in the dotfiles. -->";
/// How a file of devbox's is told apart: by how its first line begins, whatever the rest says.
const CODEX_MARK_START: &str = "<!-- devbox: machine instructions";

/// What one hook runs, as an agent's settings hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    /// The agent's event: `SessionStart`, `PreToolUse`, …
    pub event: String,
    /// The agent's matcher, empty for every case.
    pub matcher: String,
    /// The shell command.
    pub command: String,
    /// Seconds the agent gives it.
    pub timeout: u64,
}

/// The longest an agent's hook holds a turn while the VM's memory is saved, in seconds.
pub const SAVE_WAIT_SECS: u64 = 1800;

/// devbox's own hooks, for the agents with hooks: they hand each session to devbox, which keeps
/// a record of it and cleans up after its terminal (ARCHITECTURE.md § Sessions), and they say
/// when the agent works and when it waits for its owner, which is what keeps the VM awake or not
/// (ARCHITECTURE.md § In the devbox).
#[must_use]
pub(crate) fn own_hooks(home: &Path, agent: &str) -> Vec<Hook> {
    let devbox = home.join(".local/bin/devbox");
    let run = |what: &str| format!("'{}' session hook {agent} {what}", devbox.display());
    let hook = |event: &str, matcher: &str, what: &str, timeout: u64| Hook {
        event: event.into(),
        matcher: matcher.into(),
        command: run(what),
        timeout,
    };
    let mut hooks = vec![
        hook("SessionStart", "", "start", 10),
        // Claude Code gives every SessionEnd hook together 1.5 s unless one asks for more; the
        // hook only writes down that the agent ended and leaves the work to the sweeper.
        hook("SessionEnd", "", "end", 5),
        // What it does: a prompt or a tool's end starts work, the end of a turn waits. While
        // the VM's memory is being saved, these hold the turn until it is awake again, and
        // only then: so they get the longest a save takes.
        hook("UserPromptSubmit", "", "working", SAVE_WAIT_SECS),
        hook("PostToolUse", "", "working", SAVE_WAIT_SECS),
        hook("Stop", "", "waiting", 5),
    ];
    match agent {
        // It waits for its owner to allow a tool, or to answer.
        "claude" => {
            hooks.push(hook(
                "Notification",
                "permission_prompt|idle_prompt|elicitation_dialog",
                "waiting",
                5,
            ));
        }
        "codex" => hooks.push(hook("PermissionRequest", "", "waiting", 5)),
        _ => {}
    }
    hooks
}

/// The first line of the plugin devbox gives `OpenCode`: how its file is told apart.
const OPENCODE_PLUGIN_MARK: &str =
    "// devbox: tells devbox when OpenCode works and when it waits for you. Written by devbox.";

/// Where `OpenCode` loads the plugins of every project from, under the home.
pub(crate) const OPENCODE_PLUGIN: &str = ".config/opencode/plugins/devbox.js";

/// The plugin for `OpenCode`, which has no hooks: on its events it runs devbox as the hooks of the
/// others do.
#[must_use]
pub(crate) fn opencode_plugin(home: &Path) -> String {
    let devbox = home.join(".local/bin/devbox");
    format!(
        "{OPENCODE_PLUGIN_MARK}\n\
         const devbox = {devbox:?};\n\
         const say = async ($, what) => {{\n\
         \x20 try {{ await $`${{devbox}} session hook opencode ${{what}}`.quiet().nothrow(); }} catch {{}}\n\
         }};\n\
         export const DevboxAwake = async ({{ $, directory }}) => ({{\n\
         \x20 \"experimental.chat.system.transform\": async (_, output) => {{\n\
         \x20   try {{\n\
         \x20     const lines = await $`echo ${{JSON.stringify({{ cwd: directory }})}} | ${{devbox}} session hook opencode lines`.quiet().nothrow().text();\n\
         \x20     if (lines.trim()) output.system.push(lines);\n\
         \x20   }} catch {{}}\n\
         \x20 }},\n\
         \x20 \"chat.message\": async () => say($, \"working\"),\n\
         \x20 event: async ({{ event }}) => {{\n\
         \x20   if (event.type === \"session.idle\") return say($, \"waiting\");\n\
         \x20   if (event.type === \"permission.updated\") return say($, \"waiting\");\n\
         \x20   if (event.type === \"session.status\") {{\n\
         \x20     const status = event.properties?.status?.type;\n\
         \x20     if (status === \"busy\") return say($, \"working\");\n\
         \x20     if (status === \"idle\") return say($, \"waiting\");\n\
         \x20   }}\n\
         \x20 }},\n\
         }});\n",
        devbox = devbox.display().to_string()
    )
}

/// Writes the plugin of [`opencode_plugin`] where `OpenCode` is set up; a file of the user's of
/// the same name is kept first.
fn opencode_hooks(system: &dyn System, home: &Path, skip: bool, done: &mut Applied) {
    let path = home.join(OPENCODE_PLUGIN);
    let ours = |data: &[u8]| data.starts_with(OPENCODE_PLUGIN_MARK.as_bytes());
    let there = system.read(&path).ok();
    if skip {
        if there.as_deref().is_some_and(ours) && system.remove_file(&path).is_ok() {
            done.changed.push(format!("removed {}", path.display()));
        }
        return;
    }
    // An agent that is not here gets nothing.
    if !is_dir(system, &home.join(".config/opencode")) {
        return;
    }
    if there.as_deref().is_some_and(|data| !ours(data)) {
        keep(system, home, &path, done);
    }
    write_if_changed(system, &path, opencode_plugin(home).as_bytes(), 0o644, done);
}

/// What [`apply`] did, one line each, for people.
#[derive(Debug, Default)]
pub struct Applied {
    /// What changed.
    pub changed: Vec<String>,
    /// What was left as it is and why, when the user may want to know.
    pub notes: Vec<String>,
    /// What each kit of [`Setup::kits`] added, in their order.
    pub kits: Vec<kits::Added>,
    /// The hooks that were put right, each a change for the VM's log of changes
    /// ([`crate::kept`]), which whoever applies keeps.
    pub righted: Vec<crate::talk::Change>,
}

/// Everything [`apply`] needs to know.
pub struct Setup<'a> {
    /// The user's home.
    pub home: &'a Path,
    /// The dotfiles checkout (`~/dotfiles`), whether or not there is one.
    pub dotfiles: &'a Path,
    /// The manifest's `[agents]`; the defaults without dotfiles.
    pub agents: &'a DotfilesAgents,
    /// Where the context is, from the home: `dotfiles/<dir>`, or devbox's folder while it has a
    /// branch of its own ([`crate::dotfiles::context_home`]).
    pub context_dir: &'a str,
    /// The agent kits, in the order of `[kits]`: each layer after devbox's and before the
    /// user's.
    pub kits: &'a [Kit],
}

/// A kit's instructions that are there: (kit, the path from the home, the file).
fn kit_instructions(system: &dyn System, setup: &Setup<'_>) -> Vec<(usize, String, PathBuf)> {
    setup
        .kits
        .iter()
        .enumerate()
        .filter_map(|(i, kit)| {
            let rel = kit.format.as_ref()?.instructions.as_ref()?;
            let file = kit.dir.join(rel);
            let from_home = file.strip_prefix(setup.home).ok()?.to_string_lossy().into_owned();
            system.exists(&file).then_some((i, from_home, file))
        })
        .collect()
}

/// The developer context's summary, once there is one: its path from the home, and its text. Every
/// agent reads it after the user's instructions, and none is pointed at a file that is not there.
fn context_summary(system: &dyn System, setup: &Setup<'_>) -> Option<(String, String)> {
    let from_home = format!("{}/summary.md", setup.context_dir);
    let text =
        String::from_utf8_lossy(&system.read(&setup.home.join(&from_home)).ok()?).into_owned();
    (!text.trim().is_empty()).then_some((from_home, text))
}

/// Brings everything devbox gives agents up to date. Idempotent and best effort: what cannot be
/// done is said in [`Applied::notes`] and tried again the next time.
pub fn apply(system: &dyn System, setup: &Setup<'_>) -> Applied {
    let mut done =
        Applied { kits: vec![kits::Added::default(); setup.kits.len()], ..Applied::default() };
    for (i, _, _) in kit_instructions(system, setup) {
        done.kits[i].instructions = true;
    }
    let skip = |name: &str| setup.agents.skip.iter().any(|s| s == name);
    instructions(system, setup, &mut done);
    skills(system, setup, &mut done);
    qa(system, setup.home, skip("qa"), &mut done);
    kit_commands(system, setup, &mut done);
    hooks(system, setup, &mut done);
    opencode_hooks(
        system,
        setup.home,
        setup.agents.skip.iter().any(|s| s == "sessions"),
        &mut done,
    );
    path_for_services(system, setup.home, &mut done);
    ignore_everywhere(system, setup.home, &mut done);
    done
}

/// What each agent reads at the start of every session, in one order for all of them: devbox's
/// machine instructions, each kit's, the user's, and the developer context. A part of [`apply`],
/// also done alone once the context was written ([`crate::dotfiles::instructions`]).
pub(crate) fn instructions(system: &dyn System, setup: &Setup<'_>, done: &mut Applied) {
    let off = setup.agents.skip.iter().any(|s| s == "instructions");
    let devbox_text = render(system);
    let devbox_file = setup.home.join(INSTRUCTIONS_HOME);
    if !off {
        write_if_changed(system, &devbox_file, devbox_text.as_bytes(), 0o644, done);
    }
    let owner = setup
        .agents
        .instructions
        .as_ref()
        .map(|rel| setup.dotfiles.join(rel))
        .filter(|path| system.exists(path));
    claude_instructions(system, setup, owner.as_deref(), off, done);
    codex_instructions(system, setup, owner.as_deref(), &devbox_text, off, done);
    opencode_instructions(system, setup, owner.as_deref(), off, done);
}

/// The machine instructions, with this VM's memory and disk.
#[must_use]
pub fn render(system: &dyn System) -> String {
    let memory = system
        .read(Path::new("/proc/meminfo"))
        .ok()
        .and_then(|text| {
            let text = String::from_utf8_lossy(&text).into_owned();
            let line = text.lines().find(|l| l.starts_with("MemTotal:"))?.to_owned();
            line.split_whitespace().nth(1)?.parse::<u64>().ok()
        })
        .map(|kib| kib * 1024);
    let (disk, free) =
        disk_of(system, Path::new("/")).map_or((None, None), |(t, f)| (Some(t), Some(f)));
    let gib =
        |bytes: Option<u64>| bytes.map_or_else(|| "an unknown amount".to_owned(), crate::pool::gib);
    INSTRUCTIONS
        .replace("{memory}", &gib(memory))
        .replace("{disk}", &gib(disk))
        .replace("{free}", &gib(free))
}

/// The size and free bytes of the file system at `path`, from `df`.
#[must_use]
pub fn disk_of(system: &dyn System, path: &Path) -> Option<(u64, u64)> {
    let path = path.to_string_lossy().into_owned();
    let out = system
        .run(&Command::new("df", ["-B1", "--output=size,avail", path.as_str()]))
        .ok()
        .filter(crate::system::Output::success)?;
    let text = out.text();
    let mut numbers = text.lines().nth(1)?.split_whitespace().map(|n| n.parse::<u64>().ok());
    Some((numbers.next()??, numbers.next()??))
}

fn write_if_changed(
    system: &dyn System,
    path: &Path,
    data: &[u8],
    mode: u32,
    done: &mut Applied,
) -> bool {
    if system.read(path).is_ok_and(|now| now == data) {
        return false;
    }
    if let Some(parent) = path.parent() {
        let _ = system.create_dir_all(parent, 0o755);
    }
    match system.write(path, data, mode) {
        Ok(()) => {
            done.changed.push(format!("wrote {}", path.display()));
            true
        }
        Err(error) => {
            done.notes.push(format!("{} could not be written: {error}", path.display()));
            false
        }
    }
}

/// Keeps a file of the user's that devbox takes the place of, as `dotfiles.sh` does: the first
/// one kept is the original and is never written over.
pub(crate) fn keep(system: &dyn System, home: &Path, path: &Path, done: &mut Applied) {
    let Ok(relative) = path.strip_prefix(home) else { return };
    let kept = home.join(".local/state/devbox/before-dotfiles").join(relative);
    if system.exists(&kept) {
        return;
    }
    if let Ok(data) = system.read(path) {
        if let Some(parent) = kept.parent() {
            let _ = system.create_dir_all(parent, 0o755);
        }
        if system.write(&kept, &data, 0o644).is_ok() {
            done.notes.push(format!("{} was there: kept as {}", path.display(), kept.display()));
        }
    }
}

/// `~/.claude/CLAUDE.md`: imports devbox's machine instructions first, then the user's and their
/// context. Claude Code reads the imports in order, and the later text is what it reads last.
fn claude_instructions(
    system: &dyn System,
    setup: &Setup<'_>,
    owner: Option<&Path>,
    off: bool,
    done: &mut Applied,
) {
    let path = setup.home.join(".claude/CLAUDE.md");
    let mut lines = Vec::new();
    if !off {
        lines.push(format!("@~/{INSTRUCTIONS_HOME}"));
    }
    for (_, from_home, _) in kit_instructions(system, setup) {
        lines.push(format!("@~/{from_home}"));
    }
    if let (Some(rel), Some(_)) = (&setup.agents.instructions, owner) {
        lines.push(format!("@~/dotfiles/{rel}"));
    }
    if let Some((from_home, _)) = context_summary(system, setup) {
        lines.push(format!("@~/{from_home}"));
    }
    if lines.is_empty() {
        return;
    }
    let text = lines.join("\n") + "\n";
    let now = system.read(&path).map(|b| String::from_utf8_lossy(&b).into_owned());
    let devbox_made = |text: &str| {
        text.lines().all(|l| {
            l.trim().is_empty()
                || l.starts_with("@~/dotfiles/")
                || l.starts_with(&format!("@~/{}/", kits::HOME))
                || l.starts_with(&format!("@~/{}/", crate::dotfiles::CONTEXT_BRANCH_HOME))
                || l == format!("@~/{INSTRUCTIONS_HOME}")
        })
    };
    let link = system.read_link(&path).is_ok();
    match now {
        Ok(now) if !link && !devbox_made(&now) => {
            if owner.is_none() {
                done.notes.push(format!(
                    "{} is yours, so Claude Code does not read devbox's machine instructions; add the line @~/{INSTRUCTIONS_HOME} at its top",
                    path.display()
                ));
                return;
            }
            keep(system, setup.home, &path, done);
        }
        _ => {}
    }
    if link {
        let _ = system.remove_file(&path);
    }
    write_if_changed(system, &path, text.as_bytes(), 0o644, done);
}

/// `~/.codex/AGENTS.md`: Codex reads one file at this level, so devbox writes one with its part
/// first and the user's after it, and writes it again whenever the dotfiles change.
fn codex_instructions(
    system: &dyn System,
    setup: &Setup<'_>,
    owner: Option<&Path>,
    devbox_text: &str,
    off: bool,
    done: &mut Applied,
) {
    let path = setup.home.join(".codex/AGENTS.md");
    let target = system.read_link(&path).ok();
    let ours_link = target
        .as_ref()
        .is_some_and(|t| t.starts_with(setup.dotfiles) || t == &setup.home.join(INSTRUCTIONS_HOME));
    let now = system.read(&path).map(|b| String::from_utf8_lossy(&b).into_owned());
    let ours_file = now.as_ref().is_ok_and(|t| t.starts_with(CODEX_MARK_START));
    let mut text = String::new();
    if !off {
        text.push_str(devbox_text);
    }
    for (i, _, file) in kit_instructions(system, setup) {
        let kit = &setup.kits[i];
        let theirs = system
            .read(&file)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        let _ = write!(
            text,
            "# The agent kit {} ({}): these win over the ones above where they differ\n\n",
            kit.name, kit.source
        );
        text.push_str(&theirs);
    }
    if text.len() > CODEX_LIMIT {
        done.notes.push(format!(
            "{}: devbox's and the kits' instructions are {} KiB, more than the {} KiB Codex reads",
            path.display(),
            text.len() / 1024,
            CODEX_LIMIT / 1024
        ));
    }
    if let Some(owner) = owner {
        let theirs = system
            .read(owner)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        if !text.is_empty() {
            text.push_str("\n\n# The user's instructions (these win where they differ)\n\n");
        }
        text.push_str(&theirs);
    }
    if let Some((from_home, summary)) = context_summary(system, setup) {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        let _ = write!(
            text,
            "# The developer context: who the user is and what they work on (`~/{from_home}`)\n\n"
        );
        // Codex cuts its file at the limit: what would not fit is named, not cut.
        if text.len() + summary.len() + CODEX_MARK.len() < CODEX_LIMIT {
            text.push_str(&summary);
        } else {
            let _ = writeln!(text, "It does not fit here: read `~/{from_home}` before you start.");
        }
    }
    if text.is_empty() {
        return;
    }
    let text = format!("{CODEX_MARK}\n{text}");
    if target.is_none() && now.is_ok() && !ours_file {
        if owner.is_none() {
            done.notes.push(format!(
                "{} is yours, so Codex does not read devbox's machine instructions",
                path.display()
            ));
            return;
        }
        keep(system, setup.home, &path, done);
    }
    if target.is_some() {
        if !ours_link && owner.is_none() {
            return;
        }
        let _ = system.remove_file(&path);
    }
    write_if_changed(system, &path, text.as_bytes(), 0o644, done);
}

/// opencode reads `~/.config/opencode/AGENTS.md` first and the files of `instructions` in its
/// config after it: devbox's there, the user's in the list.
fn opencode_instructions(
    system: &dyn System,
    setup: &Setup<'_>,
    owner: Option<&Path>,
    off: bool,
    done: &mut Applied,
) {
    let dir = setup.home.join(".config/opencode");
    let path = dir.join("AGENTS.md");
    let devbox = setup.home.join(INSTRUCTIONS_HOME);
    let target = system.read_link(&path).ok();
    let replaceable = match &target {
        Some(t) => t.starts_with(setup.dotfiles) || t == &devbox,
        None => !system.exists(&path),
    };
    if !off && replaceable && target.as_ref() != Some(&devbox) {
        let _ = system.create_dir_all(&dir, 0o755);
        if target.is_some() {
            let _ = system.remove_file(&path);
        }
        if system.symlink(&devbox, &path).is_ok() {
            done.changed.push(format!("linked {}", path.display()));
        }
    }
    let config = dir.join("opencode.json");
    let mut wanted: Vec<String> = kit_instructions(system, setup)
        .into_iter()
        .map(|(_, from_home, _)| format!("~/{from_home}"))
        .collect();
    if owner.is_some() {
        wanted.push(format!(
            "~/dotfiles/{}",
            setup.agents.instructions.as_deref().unwrap_or_default()
        ));
    }
    if let Some((from_home, _)) = context_summary(system, setup) {
        wanted.push(format!("~/{from_home}"));
    }
    let record = setup.home.join(".local/state/devbox/opencode-instructions");
    let before: Vec<String> = system
        .read(&record)
        .map(|b| String::from_utf8_lossy(&b).lines().map(str::to_owned).collect())
        .unwrap_or_default();
    let before: Vec<String> = before.into_iter().filter(|l| !l.trim().is_empty()).collect();
    if wanted.is_empty() && before.is_empty() {
        return;
    }
    let mut settings: Value = match system.read(&config) {
        Ok(data) => {
            let Ok(value @ Value::Object(_)) = serde_json::from_slice(&data) else {
                done.notes.push(format!(
                    "{} is not a JSON object: the user's instructions are not added to it",
                    config.display()
                ));
                return;
            };
            value
        }
        Err(_) => json!({"$schema": "https://opencode.ai/config.json"}),
    };
    // The user's own entries stay where they are; devbox's come after them, in layer order.
    let list = settings["instructions"].as_array().cloned().unwrap_or_default();
    let ours = |v: &Value| v.as_str().is_some_and(|v| before.iter().chain(&wanted).any(|w| w == v));
    let mut list: Vec<Value> = list.into_iter().filter(|v| !ours(v)).collect();
    list.extend(wanted.iter().map(|w| json!(w)));
    settings["instructions"] = Value::Array(list);
    let text = serde_json::to_string_pretty(&settings).unwrap_or_default() + "\n";
    let _ = system.create_dir_all(&dir, 0o755);
    write_if_changed(system, &config, text.as_bytes(), 0o644, done);
    if wanted.is_empty() {
        let _ = system.remove_file(&record);
    } else {
        let _ = system.write(&record, (wanted.join("\n") + "\n").as_bytes(), 0o644);
    }
}

/// Writes devbox's skills and links every skill where agents look: the dotfiles' first, then
/// devbox's under the names the dotfiles do not have and `[agents] skip` does not name.
fn skills(system: &dyn System, setup: &Setup<'_>, done: &mut Applied) {
    let own = setup.home.join(SKILLS_HOME);
    for (name, files) in SKILLS {
        for (file, text) in *files {
            let mode = if Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case("sh"))
            {
                0o755
            } else {
                0o644
            };
            let path = own.join(name).join(file);
            if system.read(&path).is_ok_and(|now| now == text.as_bytes()) {
                continue;
            }
            if let Some(parent) = path.parent() {
                let _ = system.create_dir_all(parent, 0o755);
            }
            let _ = system.write(&path, text.as_bytes(), mode);
        }
    }
    let theirs_dir = setup.agents.skills.as_ref().map(|rel| setup.dotfiles.join(rel));
    let theirs: Vec<String> = theirs_dir.as_ref().map_or_else(Vec::new, |dir| {
        system
            .read_dir(dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| is_dir(system, &dir.join(n)))
            .collect()
    });
    // Layer by layer, a later one taking the place of an earlier one's skill of the same name:
    // devbox's, each kit's in the order of `[kits]`, the dotfiles'. `[agents] skip` leaves out
    // devbox's and the kits'.
    let skipped = |name: &str| setup.agents.skip.iter().any(|s| s == name);
    // (name, where it is, the kit it comes from)
    let mut wanted: Vec<(String, PathBuf, Option<usize>)> = SKILLS
        .iter()
        .filter(|(name, _)| !skipped(name))
        .map(|(name, _)| ((*name).to_owned(), own.join(name), None))
        .collect();
    let mut layer = |name: String, path: PathBuf, kit: Option<usize>| {
        wanted.retain(|(n, _, _)| *n != name);
        wanted.push((name, path, kit));
    };
    for (i, kit) in setup.kits.iter().enumerate() {
        let (found, left_out) = kit.skills(system);
        done.notes.extend(left_out);
        for (name, path) in found.into_iter().filter(|(name, _)| !skipped(name)) {
            layer(name, path, Some(i));
        }
    }
    for name in &theirs {
        if let Some(dir) = &theirs_dir {
            layer(name.clone(), dir.join(name), None);
        }
    }
    for (name, _, kit) in &wanted {
        if let Some(i) = kit {
            done.kits[*i].skills.push(name.clone());
        }
    }
    let kits_home = setup.home.join(kits::HOME);
    let ours = |target: &Path| {
        target.parent() == Some(own.as_path())
            || target.starts_with(&kits_home)
            || theirs_dir.as_ref().is_some_and(|d| target.parent() == Some(d.as_path()))
    };
    for dir in SKILL_DIRS.map(|d| setup.home.join(d)) {
        for name in system.read_dir(&dir).unwrap_or_default() {
            let link = dir.join(&name);
            let Ok(target) = system.read_link(&link) else { continue };
            let want = wanted.iter().find(|(n, _, _)| *n == name).map(|(_, t, _)| t);
            if ours(&target) && want != Some(&target) {
                let _ = system.remove_file(&link);
            }
        }
        if wanted.is_empty() || system.create_dir_all(&dir, 0o755).is_err() {
            continue;
        }
        for (name, target, _) in &wanted {
            let link = dir.join(name);
            if system.read_link(&link).is_err()
                && !system.exists(&link)
                && system.symlink(target, &link).is_ok()
            {
                done.changed.push(format!("linked the skill {name} into {}", dir.display()));
            }
        }
    }
}

/// `qa` in `~/.local/bin`, unless the user has one of their own there. A link that is left
/// dangling into the dotfiles (theirs, from before devbox shipped `qa`) is devbox's to replace.
fn qa(system: &dyn System, home: &Path, off: bool, done: &mut Applied) {
    let own = home.join(QA_HOME);
    let link = home.join(".local/bin/qa");
    let target = system.read_link(&link).ok();
    let devbox_link = target.as_ref() == Some(&own);
    if off {
        if devbox_link {
            let _ = system.remove_file(&link);
        }
        return;
    }
    if let Some(parent) = own.parent() {
        let _ = system.create_dir_all(parent, 0o755);
    }
    if !system.read(&own).is_ok_and(|now| now == QA.as_bytes()) {
        let _ = system.write(&own, QA.as_bytes(), 0o755);
    }
    let dangling_into_dotfiles = target
        .as_ref()
        .is_some_and(|t| t.starts_with(home.join("dotfiles")) && system.metadata(&link).is_err());
    if devbox_link {
        return;
    }
    if target.is_none() && system.exists(&link) || target.is_some() && !dangling_into_dotfiles {
        done.notes.push(format!(
            "{} is not devbox's: it stays, and is the qa agents use",
            link.display()
        ));
        return;
    }
    if target.is_some() {
        let _ = system.remove_file(&link);
    }
    let _ = system.create_dir_all(&home.join(".local/bin"), 0o755);
    if system.symlink(&own, &link).is_ok() {
        done.changed.push(format!("linked {}", link.display()));
    }
}

/// The kits' commands in `~/.local/bin`, a later kit's before an earlier one's of the same name.
/// A program that is there and no kit's stays, and is said; a link into a kit that no longer has
/// the command goes.
fn kit_commands(system: &dyn System, setup: &Setup<'_>, done: &mut Applied) {
    let bin = setup.home.join(".local/bin");
    let kits_home = setup.home.join(kits::HOME);
    let mut wanted: Vec<(String, PathBuf, usize)> = Vec::new();
    for (i, kit) in setup.kits.iter().enumerate() {
        for (name, path) in kit.commands(system) {
            if setup.agents.skip.contains(&name) {
                continue;
            }
            wanted.retain(|(n, _, _)| *n != name);
            wanted.push((name, path, i));
        }
    }
    for name in system.read_dir(&bin).unwrap_or_default() {
        let link = bin.join(&name);
        let Ok(target) = system.read_link(&link) else { continue };
        if target.starts_with(&kits_home)
            && !wanted.iter().any(|(n, path, _)| *n == name && *path == target)
        {
            let _ = system.remove_file(&link);
        }
    }
    for (name, path, i) in wanted {
        let link = bin.join(&name);
        if system.read_link(&link).is_ok_and(|target| target == path) {
            done.kits[i].commands.push(name);
            continue;
        }
        if system.read_link(&link).is_ok() || system.exists(&link) {
            done.notes.push(format!(
                "the kit {}: its command {name} is left out: {} is there and not a kit's",
                setup.kits[i].name,
                link.display()
            ));
            continue;
        }
        let _ = system.create_dir_all(&bin, 0o755);
        if system.symlink(&path, &link).is_ok() {
            done.changed.push(format!("linked {}", link.display()));
            done.kits[i].commands.push(name);
        }
    }
}

/// Where the hook entries of the user's whose program or script is gone are written, one a
/// line, for `devbox doctor` and `devbox status`: devbox does not remove what it did not add.
pub const BROKEN_HOOKS: &str = ".local/state/devbox/broken-hooks";

/// One hook a kit brings, for one agent.
struct FromKit {
    /// Which of [`Setup::kits`] it comes from.
    kit: usize,
    agent: String,
    hook: Hook,
}

/// The kits' hooks: those whose file is there, and that no later kit and none of the dotfiles'
/// (`theirs`) registers for the same agent too.
fn kit_hooks(
    system: &dyn System,
    setup: &Setup<'_>,
    theirs: &[Hook],
    done: &mut Applied,
) -> Vec<FromKit> {
    // One that the user's dotfiles register too, or a later kit, is left to them: it runs once.
    // (The dotfiles' go to Claude Code and Codex.)
    let same = |a: &Hook, b: &Hook| {
        a.event == b.event
            && !base_name(&a.command).is_empty()
            && base_name(&a.command) == base_name(&b.command)
    };
    let mut from_kits: Vec<FromKit> = Vec::new();
    for (i, kit) in setup.kits.iter().enumerate() {
        for hook in kit.format.iter().flat_map(|f| &f.hooks) {
            let agent = hook.agent.clone();
            // OpenCode's two events that are hooks here: its plugin is devbox's to write.
            let runs = match agent.as_str() {
                "claude" | "codex" => true,
                "opencode" => [OPENCODE_BEFORE, OPENCODE_BEGINS].contains(&hook.event.as_str()),
                _ => false,
            };
            if !runs {
                done.notes.push(format!(
                    "the kit {}: a hook for {agent} ({}) is left out: devbox sets up kits' hooks for claude and codex, and {OPENCODE_BEFORE} and {OPENCODE_BEGINS} for opencode",
                    kit.name, hook.event
                ));
                continue;
            }
            let hook = Hook {
                event: hook.event.clone(),
                matcher: hook.matcher.clone().unwrap_or_default(),
                command: kit.command(hook),
                timeout: hook.timeout.unwrap_or(60),
            };
            if let Some(file) = missing_file(system, setup.home, &hook.command) {
                done.notes.push(format!(
                    "the kit {}: its hook {} runs {}, which is not there: it is not registered",
                    kit.name,
                    hook.command,
                    file.display()
                ));
                continue;
            }
            from_kits.retain(|e| e.agent != agent || !same(&e.hook, &hook));
            if agent == "opencode" || !theirs.iter().any(|t| same(t, &hook)) {
                from_kits.push(FromKit { kit: i, agent, hook });
            }
        }
    }
    from_kits
}

/// Writes down that a kit's hook is there, once whatever the number of agents it is for.
fn note_hook(done: &mut Applied, one: &FromKit) {
    let hooks = &mut done.kits[one.kit].hooks;
    if !hooks.contains(&one.hook.command) {
        hooks.push(one.hook.command.clone());
    }
}

/// `OpenCode`'s event before a tool runs, which a kit's hook may name.
const OPENCODE_BEFORE: &str = "tool.execute.before";

/// `OpenCode`'s event at the beginning of a session, which a kit's hook may name.
const OPENCODE_BEGINS: &str = "session.created";

/// The first line of the plugin that runs the kits' hooks: how its file is told apart.
const OPENCODE_KITS_MARK: &str = "// devbox: runs the hooks of your agent kits before a tool";

/// Where that plugin is, under the home.
const OPENCODE_KITS: &str = ".config/opencode/plugins/devbox-kits.js";

/// The kits' hooks for `OpenCode`, which has plugins and no hooks: one plugin gives each command
/// what the other agents give it, and refuses the tool when it ends with 2. What a command says at
/// the beginning of a session is part of what the model is told in it, the same each time: the
/// provider's cache of the conversation would be lost otherwise.
fn opencode_kit_hooks(system: &dyn System, home: &Path, from_kits: &[FromKit], done: &mut Applied) {
    let path = home.join(OPENCODE_KITS);
    let ours = |data: &[u8]| data.starts_with(OPENCODE_KITS_MARK.as_bytes());
    let there = system.read(&path).ok();
    let wanted: Vec<&FromKit> = from_kits.iter().filter(|h| h.agent == "opencode").collect();
    if wanted.is_empty() || !is_dir(system, &home.join(".config/opencode")) {
        if there.as_deref().is_some_and(ours) && system.remove_file(&path).is_ok() {
            done.changed.push(format!("removed {}", path.display()));
        }
        return;
    }
    if there.as_deref().is_some_and(|data| !ours(data)) {
        keep(system, home, &path, done);
    }
    let hooks: Vec<Value> = wanted
        .iter()
        .map(|h| json!({"event": h.hook.event, "matcher": h.hook.matcher, "command": h.hook.command, "timeout": h.hook.timeout}))
        .collect();
    let text = format!(
        r#"{OPENCODE_KITS_MARK}, and at the beginning of a session. Written by devbox.
import {{ execFile, spawnSync }} from "node:child_process";

const HOOKS = {hooks};
const told = new Map();

const begin = (directory) =>
  Promise.all(
    HOOKS.filter((h) => h.event === "session.created").map(
      ({{ command, timeout }}) =>
        new Promise((done) => {{
          const run = execFile("bash", ["-c", command], {{ cwd: directory, timeout: timeout * 1000 }}, (wrong, out) => done(wrong ? "" : out.trim()));
          run.stdin.end(JSON.stringify({{ cwd: directory }}));
        }}),
    ),
  ).then((all) => all.filter(Boolean).join("\n\n"));

export const DevboxKits = async ({{ directory }}) => ({{
  "experimental.chat.system.transform": async (input, output) => {{
    const session = input.sessionID;
    if (!session) return; // it asks a model for more than a session's answers: its title
    if (!told.has(session)) told.set(session, begin(directory));
    const lines = await told.get(session);
    if (lines) output.system.push(lines);
  }},
  "tool.execute.before": async (input, output) => {{
    for (const {{ event, matcher, command, timeout }} of HOOKS) {{
      if (event !== "tool.execute.before" || (matcher && matcher !== input.tool)) continue;
      const call = {{ tool_name: input.tool, tool_input: output.args, cwd: output.args?.workdir ?? directory }};
      const said = spawnSync("bash", ["-c", command], {{ input: JSON.stringify(call), encoding: "utf8", timeout: timeout * 1000 }});
      if (said.status === 2) throw new Error(said.stderr || `refused by ${{command}}`);
    }}
  }},
}});
"#,
        hooks = serde_json::to_string_pretty(&hooks).unwrap_or_else(|_| "[]".into())
    );
    write_if_changed(system, &path, text.as_bytes(), 0o644, done);
    for one in wanted {
        note_hook(done, one);
    }
}

/// The hooks devbox registers: its own for each agent with hooks, and the user's
/// `[agents] hooks`, merged into each agent's settings next to what is there.
#[allow(clippy::too_many_lines)] // one agent after the other, each a few lines
fn hooks(system: &dyn System, setup: &Setup<'_>, done: &mut Applied) {
    let theirs: Vec<Hook> = setup
        .agents
        .hooks
        .iter()
        .map(|h: &DotfilesHook| Hook {
            event: h.event.clone(),
            matcher: h.matcher.clone().unwrap_or_default(),
            command: format!("'{}'", setup.dotfiles.join(&h.run).display()),
            timeout: u64::try_from(h.timeout).unwrap_or(60),
        })
        .collect();
    // A hook of the dotfiles whose program is not there is not registered: an agent would fail on
    // it at every turn. (`devbox dotfiles check` names it as a problem.)
    let (theirs, missing): (Vec<Hook>, Vec<Hook>) = theirs
        .into_iter()
        .partition(|hook| missing_file(system, setup.home, &hook.command).is_none());
    for hook in missing {
        done.notes.push(format!(
            "the dotfiles' hook {} is not there: it is not registered",
            hook.command
        ));
    }
    let from_kits = kit_hooks(system, setup, &theirs, done);
    opencode_kit_hooks(system, setup.home, &from_kits, done);
    let record_path = setup.home.join(".local/state/devbox/agent-hooks.json");
    let mut record: Value = system
        .read(&record_path)
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .unwrap_or_else(|| json!({}));
    let skip_own = setup.agents.skip.iter().any(|s| s == "sessions");
    let mut broken = Vec::new();
    for (agent, file) in [("claude", ".claude/settings.json"), ("codex", ".codex/hooks.json")] {
        let dir = setup.home.join(file);
        let Some(parent) = dir.parent() else { continue };
        // An agent that is not here gets nothing: no folder of its own is made for it.
        if !is_dir(system, parent) {
            continue;
        }
        let mut wanted = if skip_own { Vec::new() } else { own_hooks(setup.home, agent) };
        let of_kits: Vec<&FromKit> = from_kits.iter().filter(|h| h.agent == agent).collect();
        wanted.extend(of_kits.iter().map(|h| h.hook.clone()));
        let kit_commands: Vec<String> = of_kits.iter().map(|h| h.hook.command.clone()).collect();
        wanted.extend(theirs.iter().cloned());
        let before: Vec<String> = record[agent]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let merge = Merge {
            home: setup.home,
            dotfiles: setup.dotfiles,
            before: &before,
            kits: &kit_commands,
        };
        match merge_agent_hooks(system, &dir, &wanted, &merge) {
            Ok(merged) => {
                if merged.changed {
                    done.changed.push(format!("registered devbox's hooks in {}", dir.display()));
                }
                done.changed.extend(merged.replaced);
                let own: Vec<String> =
                    own_hooks(setup.home, agent).into_iter().map(|h| h.command).collect();
                let shown = match dir.strip_prefix(setup.home) {
                    Ok(rest) => format!("~/{}", rest.display()),
                    Err(_) => dir.display().to_string(),
                };
                for righted in merged.righted {
                    let (what, why) = if own.contains(&righted.command) {
                        (
                            format!("devbox's {} hook in {shown}", righted.event),
                            "the entry was not as devbox writes it: its hooks hold a turn while the devbox's memory is saved, and say when an agent works or waits",
                        )
                    } else {
                        (
                            format!("the {} hook {} in {shown}", righted.event, righted.command),
                            "the entry was not as the dotfiles or the kit that brings the hook say it now",
                        )
                    };
                    done.changed
                        .push(format!("put right {what}: {} → {}", righted.before, righted.after));
                    done.righted.push(
                        crate::talk::Change::new(crate::talk::Place::Devbox, what, why)
                            .before(righted.before)
                            .after(righted.after)
                            .undo("none: devbox writes these entries as its release needs them, and puts them right again at every sync and maintenance"),
                    );
                }
                for one in of_kits {
                    if merged.added.contains(&one.hook.command) {
                        note_hook(done, one);
                    }
                }
                broken.extend(merged.broken);
                record[agent] = json!(merged.added);
            }
            Err(why) => done.notes.push(why),
        }
    }
    let _ = system.create_dir_all(&setup.home.join(".local/state/devbox"), 0o755);
    let _ = system.write(&record_path, (record.to_string() + "\n").as_bytes(), 0o644);
    let broken_path = setup.home.join(BROKEN_HOOKS);
    if broken.is_empty() {
        let _ = system.remove_file(&broken_path);
    } else {
        done.notes.extend(broken.iter().cloned());
        let _ = system.write(&broken_path, (broken.join("\n") + "\n").as_bytes(), 0o644);
    }
}

/// What [`merge_agent_hooks`] needs besides the hooks: whose entries are whose, and where files are.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Merge<'a> {
    /// The user's home: `~` and `$HOME` in a command.
    pub home: &'a Path,
    /// The dotfiles checkout: an entry of the user's that runs a script from there with the
    /// name of a kit's hook is that hook, registered by the dotfiles' install script.
    pub dotfiles: &'a Path,
    /// The commands devbox added before.
    pub before: &'a [String],
    /// The commands of the wanted hooks that are kits'.
    pub kits: &'a [String],
}

/// What [`merge_agent_hooks`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    /// Whether the file changed.
    pub changed: bool,
    /// The commands devbox has in it now.
    pub added: Vec<String>,
    /// Entries of the user's that a kit's hook took the place of, one line each, for people.
    pub replaced: Vec<String>,
    /// Entries of the user's whose program or script is gone, with the file they are in: left
    /// as they are, and said.
    pub broken: Vec<String>,
    /// Entries devbox wrote before that were not as they are wanted now, and were put right.
    pub righted: Vec<Righted>,
}

/// A hook devbox wrote that was put right: an entry for its command that had another matcher or
/// timeout than is wanted now, or stood under an event it is not wanted for (the
/// hooks that hold a turn through a sleep need their whole timeout).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Righted {
    /// The agent's event.
    pub event: String,
    /// The hook's command.
    pub command: String,
    /// What was there: "timeout 10 s".
    pub before: String,
    /// What is there now: "timeout 1800 s", or "gone".
    pub after: String,
}

/// The matcher and timeout of every entry for `command` under `event`, as they are in the file.
fn entries_of(hooks: &Value, event: &str, command: &str) -> Vec<(String, Option<u64>)> {
    let mut found = Vec::new();
    for group in hooks[event].as_array().into_iter().flatten() {
        let matcher = group["matcher"].as_str().unwrap_or_default();
        for h in group["hooks"].as_array().into_iter().flatten() {
            if h["command"] == json!(command) {
                found.push((matcher.to_owned(), h["timeout"].as_u64()));
            }
        }
    }
    found
}

/// What differs between an entry there and the one wanted, each side in words.
fn differing(
    there: &[(String, Option<u64>)],
    wanted: &[(String, Option<u64>)],
) -> (String, String) {
    let matchers = |side: &[(String, Option<u64>)]| {
        side.iter().map(|(matcher, _)| matcher.clone()).collect::<Vec<_>>()
    };
    let timeouts =
        |side: &[(String, Option<u64>)]| side.iter().map(|(_, t)| *t).collect::<Vec<_>>();
    let words = |side: &[(String, Option<u64>)]| {
        let mut said = Vec::new();
        if there.len() != wanted.len() {
            said.push(match side.len() {
                1 => "1 entry".to_owned(),
                n => format!("{n} entries"),
            });
        }
        if matchers(there) != matchers(wanted) {
            said.extend(side.iter().map(|(matcher, _)| {
                if matcher.is_empty() {
                    "no matcher".to_owned()
                } else {
                    format!("matcher {matcher}")
                }
            }));
        }
        if timeouts(there) != timeouts(wanted) {
            said.extend(side.iter().map(|(_, timeout)| {
                timeout.map_or_else(|| "no timeout".to_owned(), |t| format!("timeout {t} s"))
            }));
        }
        said.join(", ")
    };
    (words(there), words(wanted))
}

/// The user's hook entries (`event`, `matcher`, `command`) whose program or script is gone,
/// said for people.
fn broken_of(
    path: &Path,
    owners: &[(String, String, String)],
    gone: &dyn Fn(&str) -> Option<PathBuf>,
) -> Vec<String> {
    let mut broken = Vec::new();
    for (event, matcher, command) in owners {
        if let Some(file) = gone(command) {
            let on =
                if matcher.is_empty() { event.clone() } else { format!("{event} ({matcher})") };
            broken.push(format!(
                "{}: the {on} hook {command} runs {}, which is not there",
                path.display(),
                file.display()
            ));
        }
    }
    broken
}

/// An agent's settings file as JSON: `{}` when it is not there or empty.
fn settings_of(path: &Path, data: Option<&[u8]>) -> Result<Value, String> {
    match data {
        Some(data) if !data.iter().all(u8::is_ascii_whitespace) => {
            match serde_json::from_slice(data) {
                Ok(value @ Value::Object(_)) => Ok(value),
                _ => Err(format!(
                    "{} is not a JSON object: devbox's hooks are not in it",
                    path.display()
                )),
            }
        }
        _ => Ok(json!({})),
    }
}

/// Adds `hook` to the `hooks` object of an agent's settings, in a group of its own.
fn add_hook(hooks: &mut Value, hook: &Hook) {
    let entry = json!({"type": "command", "command": hook.command, "timeout": hook.timeout});
    let mut group = json!({"hooks": [entry]});
    if !hook.matcher.is_empty() {
        group["matcher"] = json!(hook.matcher);
    }
    let list = hooks
        .as_object_mut()
        .map(|events| events.entry(hook.event.clone()).or_insert_with(|| json!([])));
    if let Some(Value::Array(list)) = list {
        list.push(group);
    }
}

/// Merges `wanted` into the hooks of the settings at `path` (Claude Code's and Codex's have the
/// same shape: event, then `matcher` and `hooks`). An entry devbox added before
/// (`merge.before`) that is no longer wanted goes (the caller does not want a hook whose program
/// or script is gone). The user's entries stay, with two exceptions that count as
/// absent: one whose program or script is gone (it is reported in [`Merged::broken`], since an
/// agent fails on it at every turn), and one that runs, from the dotfiles, a script with the name
/// of a kit's hook for the same event: the dotfiles' install script's registration of what the
/// kit brings, which the kit's takes the place of ([`Merged::replaced`]). Any other entry of the
/// user's that runs the same program wins, and the wanted hook is not added.
///
/// # Errors
///
/// A file that is there and is not a JSON object, which is left as it is.
#[allow(clippy::too_many_lines)] // one file, from what is there to what is written
pub(crate) fn merge_agent_hooks(
    system: &dyn System,
    path: &Path,
    wanted: &[Hook],
    merge: &Merge<'_>,
) -> Result<Merged, String> {
    let before = merge.before;
    let original = system.read(path).ok();
    let mut settings = settings_of(path, original.as_deref())?;
    let wanted_commands: Vec<&str> = wanted.iter().map(|h| h.command.as_str()).collect();
    let mut hooks = settings.get("hooks").cloned().unwrap_or_else(|| json!({}));
    if !hooks.is_object() {
        return Err(format!(
            "{}: `hooks` is not an object: devbox's hooks are not in it",
            path.display()
        ));
    }
    drop_unwanted(&mut hooks, before, &wanted_commands);
    let mut merged = Merged::default();
    // The user's entries (neither devbox's before nor wanted now), with what each runs.
    let theirs = |hooks: &Value| -> Vec<(String, String, String)> {
        let mut found = Vec::new();
        for (event, groups) in hooks.as_object().into_iter().flatten() {
            for group in groups.as_array().into_iter().flatten() {
                let matcher = group["matcher"].as_str().unwrap_or_default().to_owned();
                for h in group["hooks"].as_array().into_iter().flatten() {
                    let command = h["command"].as_str().unwrap_or_default();
                    if !before.iter().any(|b| b == command) && !wanted_commands.contains(&command) {
                        found.push((event.clone(), matcher.clone(), command.to_owned()));
                    }
                }
            }
        }
        found
    };
    // The dotfiles' install script's entry for a script a kit brings: the kit's takes its place.
    let from_dotfiles = |command: &str| {
        program_of_script(command, merge.home).is_some_and(|file| file.starts_with(merge.dotfiles))
    };
    for hook in wanted.iter().filter(|h| merge.kits.contains(&h.command)) {
        let name = base_name(&hook.command);
        for (event, _, command) in theirs(&hooks) {
            if event == hook.event
                && !name.is_empty()
                && base_name(&command) == name
                && from_dotfiles(&command)
            {
                remove_command(&mut hooks, &event, &command);
                merged.replaced.push(format!(
                    "{}: the {event} hook {command} (from an older install script of the dotfiles) is now the kit's {}",
                    path.display(),
                    hook.command
                ));
            }
        }
    }
    let owners = theirs(&hooks);
    let gone = |command: &str| missing_file(system, merge.home, command);
    merged.broken = broken_of(path, &owners, &gone);
    // The user's entries that work: one that runs the same program is the same hook.
    let working: Vec<&(String, String, String)> =
        owners.iter().filter(|(_, _, command)| gone(command).is_none()).collect();
    // A command devbox wrote before, under an event it is not wanted for any more, goes from
    // there: the entry is devbox's whole, its event too.
    let events: Vec<String> =
        hooks.as_object().into_iter().flatten().map(|(e, _)| e.clone()).collect();
    for command in before.iter().filter(|b| wanted_commands.contains(&b.as_str())) {
        for event in &events {
            let wanted_here = wanted.iter().any(|w| w.event == *event && w.command == *command);
            let there = entries_of(&hooks, event, command);
            if !wanted_here && !there.is_empty() {
                remove_command(&mut hooks, event, command);
                merged.righted.push(Righted {
                    event: event.clone(),
                    command: command.clone(),
                    before: "there".to_owned(),
                    after: "gone".to_owned(),
                });
            }
        }
    }
    let mut seen: Vec<(String, String)> = Vec::new();
    for hook in wanted {
        let program = program_of(&hook.command);
        let name = base_name(&hook.command);
        // A program of the same name that someone else registered for the same event is the
        // same hook in another place (the user's copy of a kit's script): it is not run twice.
        let same_name = working.iter().any(|(event, _, command)| {
            *event == hook.event && !name.is_empty() && base_name(command) == name
        });
        let same_program =
            working.iter().any(|(_, _, command)| !program.is_empty() && command.contains(&program));
        let ours_there = hooks[&hook.event].as_array().is_some_and(|groups| {
            groups.iter().any(|g| {
                g["hooks"]
                    .as_array()
                    .is_some_and(|i| i.iter().any(|h| h["command"] == json!(hook.command)))
            })
        });
        if ours_there {
            // devbox's entry is compared whole, and put right when it is not as wanted now.
            let key = (hook.event.clone(), hook.command.clone());
            if !seen.contains(&key) {
                let wants: Vec<&Hook> = wanted
                    .iter()
                    .filter(|w| w.event == hook.event && w.command == hook.command)
                    .collect();
                let wanted_so: Vec<(String, Option<u64>)> =
                    wants.iter().map(|w| (w.matcher.clone(), Some(w.timeout))).collect();
                let there = entries_of(&hooks, &hook.event, &hook.command);
                if there != wanted_so {
                    let (before, after) = differing(&there, &wanted_so);
                    remove_command(&mut hooks, &hook.event, &hook.command);
                    for want in wants {
                        add_hook(&mut hooks, want);
                    }
                    merged.righted.push(Righted {
                        event: hook.event.clone(),
                        command: hook.command.clone(),
                        before,
                        after,
                    });
                }
                seen.push(key);
            }
            merged.added.push(hook.command.clone());
            continue;
        }
        if same_name || same_program {
            continue;
        }
        add_hook(&mut hooks, hook);
        merged.added.push(hook.command.clone());
    }
    if hooks.as_object().is_some_and(serde_json::Map::is_empty) {
        if let Some(map) = settings.as_object_mut() {
            map.remove("hooks");
        }
    } else {
        settings["hooks"] = hooks;
    }
    let text = serde_json::to_string_pretty(&settings).unwrap_or_default() + "\n";
    let unchanged = match &original {
        Some(data) => serde_json::from_slice::<Value>(data).ok() == Some(settings.clone()),
        None => settings == json!({}),
    };
    if unchanged {
        return Ok(merged);
    }
    if let Some(parent) = path.parent() {
        let _ = system.create_dir_all(parent, 0o755);
    }
    system.write(path, text.as_bytes(), 0o600).map_err(|e| format!("{}: {e}", path.display()))?;
    merged.changed = true;
    Ok(merged)
}

/// Takes one command out of an event's hooks, and the groups and events it leaves empty.
fn remove_command(hooks: &mut Value, event: &str, command: &str) {
    if let Some(list) = hooks.get_mut(event).and_then(Value::as_array_mut) {
        for group in list.iter_mut() {
            if let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                inner.retain(|h| h["command"] != json!(command));
            }
        }
        list.retain(|g| g["hooks"].as_array().is_none_or(|a| !a.is_empty()));
    }
    if let Some(events) = hooks.as_object_mut() {
        events.retain(|_, groups| groups.as_array().is_none_or(|a| !a.is_empty()));
    }
}

/// The interpreters a hook command may start with, whose first path is the script they run.
const INTERPRETERS: [&str; 10] =
    ["python", "python3", "bash", "sh", "zsh", "node", "ruby", "perl", "deno", "bun"];

/// A word of a command as the shell would see it, quotes taken off, with `~` and `$HOME` as the
/// home; `None` when it is not a path from the root.
fn as_path(word: &str, home: &Path) -> Option<PathBuf> {
    let word = word.trim_matches(['\'', '"']);
    let rest = word
        .strip_prefix("~/")
        .or_else(|| word.strip_prefix("$HOME/"))
        .or_else(|| word.strip_prefix("${HOME}/"));
    match rest {
        Some(rest) => Some(home.join(rest)),
        None if word.starts_with('/') => Some(PathBuf::from(word)),
        None => None,
    }
}

/// The script a hook command runs, when it says: its program given by path, or the first path
/// after an interpreter (`python3 '/home/dev/dotfiles/hook.py'`).
fn program_of_script(command: &str, home: &Path) -> Option<PathBuf> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let mut rest = words.as_slice();
    // `env` and `/usr/bin/env` start what follows.
    while let [first, more @ ..] = rest
        && first.trim_matches(['\'', '"']).rsplit('/').next() == Some("env")
    {
        rest = more;
    }
    let (first, more) = rest.split_first()?;
    let name = first.trim_matches(['\'', '"']).rsplit('/').next().unwrap_or_default();
    if INTERPRETERS.contains(&name) {
        return more.iter().filter(|w| !w.starts_with('-')).find_map(|w| as_path(w, home));
    }
    as_path(first, home)
}

/// The file a hook command runs that is not there: its program given by path, or the script an
/// interpreter runs. `None` when everything it names is there, or it names nothing by path (a
/// program found on the `PATH`, which cannot be told).
fn missing_file(system: &dyn System, home: &Path, command: &str) -> Option<PathBuf> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let first =
        words.iter().find(|w| w.trim_matches(['\'', '"']).rsplit('/').next() != Some("env"))?;
    let program = as_path(first, home);
    let script = program_of_script(command, home);
    [program, script].into_iter().flatten().find(|file| !system.exists(file))
}

/// Takes out of the agents' settings the user's hook entries whose program or script is gone
/// ([`Merged::broken`]): what `devbox agents --remove-broken-hooks` does when the user asks
/// (`devbox doctor --fix` asks). Returns the lines of what went.
pub fn remove_broken_hooks(system: &dyn System, home: &Path) -> Vec<String> {
    let mut removed = Vec::new();
    // devbox's own entries are looked after by `devbox agents`, not here.
    let record: Value = system
        .read(&home.join(".local/state/devbox/agent-hooks.json"))
        .ok()
        .and_then(|d| serde_json::from_slice(&d).ok())
        .unwrap_or_else(|| json!({}));
    for (agent, file) in [("claude", ".claude/settings.json"), ("codex", ".codex/hooks.json")] {
        let ours = |command: &str| {
            record[agent].as_array().is_some_and(|added| added.iter().any(|c| c == command))
        };
        let path = home.join(file);
        let Some(mut settings) = system
            .read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .filter(Value::is_object)
        else {
            continue;
        };
        let Some(hooks) = settings.get_mut("hooks").filter(|h| h.is_object()) else { continue };
        let mut gone = Vec::new();
        for (event, groups) in hooks.as_object().into_iter().flatten() {
            for group in groups.as_array().into_iter().flatten() {
                for h in group["hooks"].as_array().into_iter().flatten() {
                    let command = h["command"].as_str().unwrap_or_default();
                    if !ours(command) && missing_file(system, home, command).is_some() {
                        gone.push((event.clone(), command.to_owned()));
                    }
                }
            }
        }
        if gone.is_empty() {
            continue;
        }
        for (event, command) in &gone {
            remove_command(hooks, event, command);
            removed.push(format!("{}: removed the {event} hook {command}", path.display()));
        }
        if hooks.as_object().is_some_and(serde_json::Map::is_empty)
            && let Some(map) = settings.as_object_mut()
        {
            map.remove("hooks");
        }
        let text = serde_json::to_string_pretty(&settings).unwrap_or_default() + "\n";
        if system.write(&path, text.as_bytes(), 0o600).is_err() {
            removed.retain(|line| !line.starts_with(&path.display().to_string()));
        }
    }
    if !removed.is_empty() {
        let _ = system.remove_file(&home.join(BROKEN_HOOKS));
    }
    removed
}

/// The file name of the program a hook command runs.
fn base_name(command: &str) -> String {
    let program = program_of(command);
    program.rsplit('/').next().unwrap_or_default().to_owned()
}

/// The program a hook command runs: its first path-like word, without quotes.
fn program_of(command: &str) -> String {
    command
        .split_whitespace()
        .map(|w| w.trim_matches(['\'', '"']))
        .find(|w| w.contains('/'))
        .unwrap_or_default()
        .to_owned()
}

/// The `PATH` that Rex and devbox's own services start with: `bashrc` is for interactive shells,
/// and an agent started by a service must find the same tools.
fn path_for_services(system: &dyn System, home: &Path, done: &mut Applied) {
    let text = "# Written by devbox: the user's tools for programs that systemd starts (Rex, devbox's timers).\n\
                PATH=${HOME}/.local/bin:${HOME}/.cargo/bin:${HOME}/.local/share/mise/shims:${PATH:-/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin}\n";
    write_if_changed(
        system,
        &home.join(".config/environment.d/10-devbox-path.conf"),
        text.as_bytes(),
        0o644,
        done,
    );
}

/// The block devbox keeps in a repository's `.git/info/exclude`.
#[must_use]
pub(crate) fn exclude_block() -> String {
    let mut text = format!("{EXCLUDE_BEGIN}\n");
    for path in IGNORED {
        text.push_str(path);
        text.push('\n');
    }
    text.push_str(EXCLUDE_END);
    text.push('\n');
    text
}

/// `.git/info/exclude` of every repository in `~/code`: git reads it besides `.gitignore` and the
/// user's `core.excludesFile`, which stays theirs. Worktrees share their repository's.
fn ignore_everywhere(system: &dyn System, home: &Path, done: &mut Applied) {
    let code = home.join("code");
    for name in system.read_dir(&code).unwrap_or_default() {
        let git = code.join(&name).join(".git");
        if system.metadata(&git).is_ok_and(|m| m.kind == FileKind::Dir) {
            let _ = exclude_in(system, &git, done);
        }
    }
}

/// Puts devbox's block into the exclude file of the git directory `git_dir`; what else is in it
/// stays.
///
/// # Errors
///
/// When the file cannot be written.
pub(crate) fn exclude_in(
    system: &dyn System,
    git_dir: &Path,
    done: &mut Applied,
) -> std::io::Result<()> {
    let path = git_dir.join("info/exclude");
    let now =
        system.read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let block = exclude_block();
    let mut kept = String::new();
    let mut inside = false;
    for line in now.lines() {
        if line == EXCLUDE_BEGIN {
            inside = true;
        } else if inside && line == EXCLUDE_END {
            inside = false;
        } else if !inside {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    if !kept.is_empty() && !kept.ends_with("\n\n") {
        kept.push('\n');
    }
    let text = kept.trim_start_matches('\n').to_owned() + &block;
    if text == now {
        return Ok(());
    }
    system.create_dir_all(&git_dir.join("info"), 0o755)?;
    system.write(&path, text.as_bytes(), 0o644)?;
    done.changed.push(format!("{} ignores what devbox's tools leave", path.display()));
    Ok(())
}

/// Takes out of `hooks` the commands devbox added before (`before`) that are no longer wanted.
fn drop_unwanted(hooks: &mut Value, before: &[String], wanted_commands: &[&str]) {
    if let Some(events) = hooks.as_object_mut() {
        for groups in events.values_mut() {
            let Some(list) = groups.as_array_mut() else { continue };
            for group in list.iter_mut() {
                if let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                    inner.retain(|h| {
                        let command = h["command"].as_str().unwrap_or_default();
                        !before.iter().any(|b| b == command) || wanted_commands.contains(&command)
                    });
                }
            }
            list.retain(|g| g["hooks"].as_array().is_none_or(|a| !a.is_empty()));
        }
        events.retain(|_, groups| groups.as_array().is_none_or(|a| !a.is_empty()));
    }
}
