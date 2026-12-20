//! What the VM does with the owner's dotfiles after they changed, without `devbox up`.

use std::fmt::Write as _;
use std::path::Path;

use crate::agents::Applied as Done;
use crate::system::{Command, FileKind, System, is_dir};

/// Where agents look for skills, in the owner's home.
const SKILL_DIRS: [&str; 2] = [".claude/skills", ".codex/skills"];

/// Links every folder of `skills` (the manifest's `[agents] skills`, inside `dotfiles`) to where
/// agents look for skills, and takes away the links to skills that are gone. What is there under
/// a skill's name and is not a link into `skills` is the owner's and stays. Best effort: a skill
/// that cannot be linked is tried again the next time.
pub fn link_skills(system: &dyn System, home: &Path, dotfiles: &Path, skills: &str) {
    let from = dotfiles.join(skills);
    let Ok(names) = system.read_dir(&from) else { return };
    let names: Vec<String> =
        names.into_iter().filter(|name| is_dir(system, &from.join(name))).collect();
    for dir in SKILL_DIRS.map(|dir| home.join(dir)) {
        for name in system.read_dir(&dir).unwrap_or_default() {
            let link = dir.join(&name);
            let ours = system.read_link(&link).is_ok_and(|target| target == from.join(&name));
            if ours && !names.contains(&name) {
                let _ = system.remove_file(&link);
            }
        }
        if names.is_empty() || system.create_dir_all(&dir, 0o755).is_err() {
            continue;
        }
        for name in &names {
            let link = dir.join(name);
            if system.read_link(&link).is_err() && !system.exists(&link) {
                let _ = system.symlink(&from.join(name), &link);
            }
        }
    }
}

/// Where the result of the last check of the dotfiles is, one problem a line (`devbox doctor`).
pub const CHECK_STATE: &str = ".local/state/devbox/dotfiles-check";

/// What of the dotfiles waits for `devbox up` on the server, one line each (`devbox doctor` and
/// `devbox status` read it): packages to install, an install script that changed. Absent when
/// nothing waits.
pub const WAITING: &str = ".local/state/devbox/dotfiles-waiting";

/// What a sync kept from `~/dotfiles` before it made it the default branch again, in the last 30
/// days: one line each, `<unix time>\t<what, where, and the command that shows it>`. `devbox
/// status` shows the lines ([`kept_lines`]). Absent when nothing was kept.
pub const KEPT: &str = ".local/state/devbox/dotfiles-kept.txt";

/// The lines of [`KEPT`] for people, oldest first.
#[must_use]
pub fn kept_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_once('\t').map(|(_, said)| said.trim().to_owned()))
        .filter(|line| !line.is_empty())
        .collect()
}

/// What syncs kept from `~/dotfiles`, in one line for `status` on the host and in the VM: the
/// latest, and how many more there are (each is one more of the same), its time local; `None`
/// when none.
#[must_use]
pub fn kept_summary<S: AsRef<str>>(
    kept: &[S],
    zone: &crate::zone::Zone,
    now: i64,
) -> Option<String> {
    let latest = zone.localize(kept.last()?.as_ref(), now);
    let latest = latest.as_str();
    Some(match kept.len() {
        1 => latest.to_owned(),
        n => format!("{n} kept in the last 30 days; the latest: {latest}"),
    })
}

/// The SHA-256 of the install script as `devbox up` last ran it (`dotfiles.sh` writes it).
pub const INSTALL_RECORD: &str = ".local/state/devbox/dotfiles-install";

const CONTEXT_BEGIN: &str = "# >>> devbox: the context, committed to its own branch";
const CONTEXT_END: &str = "# <<< devbox context";

/// Where the context is written while it is committed to a branch of its own (`[context]
/// branch`), in the owner's home: a folder of devbox's that holds `<dir>/`, outside the dotfiles'
/// checkout, so that the branch checked out there never shows it.
pub const CONTEXT_BRANCH_HOME: &str = ".local/share/devbox/context-branch";

/// The folder the context is written to, from the owner's home: `dotfiles/<dir>`, or, with a
/// branch of its own, `<dir>` in [`CONTEXT_BRANCH_HOME`].
#[must_use]
pub fn context_home(context: &crate::config::DotfilesContext) -> String {
    let dir = context.dir.as_deref().unwrap_or("context");
    if context.branch.is_some() {
        format!("{CONTEXT_BRANCH_HOME}/{dir}")
    } else {
        format!("dotfiles/{dir}")
    }
}

/// Everything [`apply`] needs to know.
pub struct Apply<'a> {
    /// The owner's home.
    pub home: &'a Path,
    /// The dotfiles checkout (`~/dotfiles`), whether or not there is one.
    pub dotfiles: &'a Path,
    /// Their manifest; the defaults without one.
    pub manifest: &'a crate::config::DotfilesManifest,
    /// Fetch the kits first (a sync, `devbox up`); without it the copies there are used.
    pub fetch: bool,
}

/// What [`apply`] did: what changed and what the owner may want to know, and the kits as they
/// are now.
pub struct Applied {
    /// Lines for people, as [`crate::agents::Applied`].
    pub agents: crate::agents::Applied,
    /// The kits, with what each added.
    pub kits: Vec<crate::kits::Kit>,
    /// What the check of the dotfiles found.
    pub problems: Vec<String>,
}

/// Applies the dotfiles' manifest as far as it can change while the VM runs: the kits (fetched
/// when `fetch`), the tools of `[vm] mise` and `[vm] rust`, Claude Code's settings, what every
/// agent gets ([`crate::agents::apply`]), and the check of the dotfiles, whose problems are
/// written for `devbox doctor`. Idempotent and best effort.
pub fn apply(system: &dyn System, apply: &Apply<'_>) -> Applied {
    use crate::{agents, kits, tools};
    let manifest = apply.manifest;
    let mut kits = kits::update(system, apply.home, &manifest.kits, apply.fetch);
    let mut done = agents::Applied::default();
    for kit in &kits {
        if let Some(format) = &kit.format {
            done.notes.extend(format.warnings.iter().map(|w| format!("the kit {}: {w}", kit.name)));
        }
        if let Some(problem) = &kit.problem {
            done.notes.push(format!("the kit {}: {problem}", kit.name));
        }
    }
    tools::apply(system, apply.home, &manifest.vm, &manifest.agents.claude, &mut done);
    links(system, apply.home, apply.dotfiles, manifest, &mut done);
    let context = context_home(&manifest.context);
    let setup = agents::Setup {
        home: apply.home,
        dotfiles: apply.dotfiles,
        agents: &manifest.agents,
        context_dir: &context,
        kits: &kits,
    };
    let applied = agents::apply(system, &setup);
    done.changed.extend(applied.changed);
    done.notes.extend(applied.notes);
    done.righted.extend(applied.righted);
    for (kit, added) in kits.iter_mut().zip(applied.kits) {
        kit.added = added;
    }
    done.kits = kits.iter().map(|k| k.added.clone()).collect();
    kits::write_state(system, apply.home, &kits);
    let git = apply.dotfiles.join(".git");
    if system.exists(&git) {
        // The context is no longer written into the checkout: a block an earlier release put
        // into `.git/info/exclude` for it goes, and git hides nothing of the owner's.
        let _ = exclude_context(system, &git);
    }
    let problems = if system.exists(&apply.dotfiles.join("devbox.toml")) {
        check(system, &Check { dir: apply.dotfiles, deep: false, kits: false, scratch: None })
            .problems
    } else {
        Vec::new()
    };
    let waits = waiting(system, apply.home, apply.dotfiles, manifest);
    let path = apply.home.join(WAITING);
    if waits.is_empty() {
        let _ = system.remove_file(&path);
    } else {
        let _ = system.create_dir_all(&apply.home.join(".local/state/devbox"), 0o755);
        let _ = system.write(&path, (waits.join("\n") + "\n").as_bytes(), 0o644);
    }
    let path = apply.home.join(CHECK_STATE);
    if problems.is_empty() {
        let _ = system.remove_file(&path);
    } else {
        let _ = system.create_dir_all(&apply.home.join(".local/state/devbox"), 0o755);
        let _ = system.write(&path, (problems.join("\n") + "\n").as_bytes(), 0o644);
    }
    Applied { agents: done, kits, problems }
}

/// Links a file of the dotfiles to where a program reads it, as `dotfiles.sh` does, so that an
/// edit in either place is the same file. A file of the owner's that was there is kept first
/// (`~/.local/state/devbox/before-dotfiles`); a folder there is left alone, and said.
fn link_file(system: &dyn System, home: &Path, from: &Path, to: &Path, done: &mut Done) {
    if !system.exists(from) || system.read_link(to).is_ok_and(|target| target == from) {
        return;
    }
    if is_dir(system, to) && system.read_link(to).is_err() {
        done.notes.push(format!(
            "{} is a folder: {} is not linked there",
            to.display(),
            from.display()
        ));
        return;
    }
    if system.read_link(to).is_err() {
        crate::agents::keep(system, home, to, done);
    }
    if let Some(parent) = to.parent() {
        let _ = system.create_dir_all(parent, 0o755);
    }
    let _ = system.remove_file(to);
    match system.symlink(from, to) {
        Ok(()) => done.changed.push(format!("linked {} to {}", to.display(), from.display())),
        Err(error) => done.notes.push(format!("{} could not be linked: {error}", to.display())),
    }
}

/// A line in a file, added at its end when it is not there yet. Whether it was added.
fn line_in(system: &dyn System, path: &Path, line: &str, done: &mut Done) -> bool {
    let now =
        system.read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    if now.lines().any(|l| l == line) {
        return false;
    }
    let mut text = now;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
    text.push('\n');
    if let Some(parent) = path.parent() {
        let _ = system.create_dir_all(parent, 0o755);
    }
    match system.write(path, text.as_bytes(), 0o644) {
        Ok(()) => {
            done.changed.push(format!("{} reads the dotfiles: {line}", path.display()));
            true
        }
        Err(error) => {
            done.notes.push(format!("{} could not be written: {error}", path.display()));
            false
        }
    }
}

/// What the manifest links into place, as `devbox up` does it (`dotfiles.sh`), so that a change
/// merged in the dotfiles takes effect at the next sync: the shell's file, the gitconfig, the
/// editor's settings, keybindings and extensions, and Rex's actions. Idempotent and best effort.
fn links(
    system: &dyn System,
    home: &Path,
    dotfiles: &Path,
    manifest: &crate::config::DotfilesManifest,
    done: &mut Done,
) {
    let named = |rel: &Option<String>| {
        rel.as_ref().map(|rel| dotfiles.join(rel)).filter(|path| system.exists(path))
    };
    if let Some(rel) =
        manifest.shell.bashrc.as_ref().filter(|_| named(&manifest.shell.bashrc).is_some())
    {
        let bashrc = home.join(".bashrc");
        let text = system
            .read(&bashrc)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        if !text.contains(&format!("dotfiles/{rel}")) {
            line_in(
                system,
                &bashrc,
                &format!("[ -f ~/dotfiles/{rel} ] && . ~/dotfiles/{rel}"),
                done,
            );
        }
    }
    if let Some(gitconfig) = named(&manifest.shell.gitconfig) {
        let path = gitconfig.to_string_lossy().into_owned();
        let included = system
            .run(&Command::new("git", ["config", "--global", "--get-all", "include.path"]))
            .is_ok_and(|out| out.text().lines().any(|line| line == path));
        let added = !included
            && system
                .run(&Command::new("git", ["config", "--global", "--add", "include.path", &path]))
                .is_ok_and(|out| out.success());
        if added {
            done.changed.push(format!("~/.gitconfig includes {path}"));
        }
    }
    let user = home.join(".local/share/code-server/User");
    if let Some(settings) = named(&manifest.code_server.settings) {
        link_file(system, home, &settings, &user.join("settings.json"), done);
    }
    if let Some(keybindings) = named(&manifest.code_server.keybindings) {
        link_file(system, home, &keybindings, &user.join("keybindings.json"), done);
    }
    if let Some(list) = named(&manifest.code_server.extensions) {
        extensions(system, &list, done);
    }
    if let Some(actions) = named(&manifest.rex.actions) {
        let rex = home.join(".config/rex");
        let before = done.changed.len();
        link_file(system, home, &actions, &rex.join("dotfiles.lua"), done);
        line_in(system, &rex.join("init.lua"), "require(\"dotfiles\")", done);
        if done.changed.len() > before {
            let _ = system.run(
                &Command::new("rex", ["config", "reload"])
                    .timeout(std::time::Duration::from_secs(20)),
            );
        }
    }
}

/// The editor's extensions the dotfiles list that are not installed yet, installed.
fn extensions(system: &dyn System, list: &Path, done: &mut Done) {
    let seconds = std::time::Duration::from_secs;
    let Some(installed) = system
        .run(&Command::new("code-server", ["--list-extensions"]).timeout(seconds(60)))
        .ok()
        .filter(crate::system::Output::success)
        .map(|out| out.text().lines().map(str::to_ascii_lowercase).collect::<Vec<_>>())
    else {
        return;
    };
    let wanted =
        system.read(list).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    for extension in wanted.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if installed.contains(&extension.to_ascii_lowercase()) {
            continue;
        }
        let ran = system.run(
            &Command::new("code-server", ["--install-extension", extension]).timeout(seconds(300)),
        );
        if ran.is_ok_and(|out| out.success()) {
            done.changed.push(format!("installed the editor's extension {extension}"));
        } else {
            done.notes
                .push(format!("the editor's extension {extension} is not on Open VSX: skipped"));
        }
    }
}

/// What of the dotfiles only `devbox up` on the server can apply, and that it has not: packages
/// that are not installed (apt needs root, which the VM's user is not given for this), and an
/// install script that changed since `up` last ran it (it may install anything). Nothing is said
/// of a script `up` never recorded: whether it changed is not known.
fn waiting(
    system: &dyn System,
    home: &Path,
    dotfiles: &Path,
    manifest: &crate::config::DotfilesManifest,
) -> Vec<String> {
    let mut waits = Vec::new();
    if !manifest.vm.packages.is_empty() {
        let mut args = vec!["-W".to_owned(), "-f=${Package} ${db:Status-Status}\n".to_owned()];
        args.extend(manifest.vm.packages.iter().cloned());
        if let Ok(out) = system.run(&Command::new("dpkg-query", args)) {
            let installed: Vec<String> = out
                .text()
                .lines()
                .filter_map(|line| line.split_once(' '))
                .filter(|(_, status)| *status == "installed")
                .map(|(name, _)| name.split(':').next().unwrap_or(name).to_owned())
                .collect();
            let missing: Vec<&str> = manifest
                .vm
                .packages
                .iter()
                .filter(|p| !installed.contains(p))
                .map(String::as_str)
                .collect();
            if !missing.is_empty() {
                waits.push(format!("packages to install: {}", missing.join(", ")));
            }
        }
    }
    if let Some(install) = &manifest.vm.install
        && let Ok(script) = system.read(&dotfiles.join(install))
        && let Ok(recorded) = system.read(&home.join(INSTALL_RECORD))
        && String::from_utf8_lossy(&recorded).trim() != crate::sha256::hex(&script)
    {
        waits.push(format!("{install} changed since devbox up last ran it"));
    }
    waits
}

/// Takes out of `.git/info/exclude` the block that kept the context folder out of what git showed,
/// which a release before put there while the context was written into the checkout.
fn exclude_context(system: &dyn System, git: &Path) -> std::io::Result<()> {
    let path = git.join("info/exclude");
    let now =
        system.read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut kept = String::new();
    let mut inside = false;
    for line in now.lines() {
        if line == CONTEXT_BEGIN {
            inside = true;
        } else if inside && line == CONTEXT_END {
            inside = false;
        } else if !inside {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    if kept == now {
        return Ok(());
    }
    system.create_dir_all(&git.join("info"), 0o755)?;
    system.write(&path, kept.as_bytes(), 0o644)
}

/// What [`check`] looks at.
pub struct Check<'a> {
    /// The dotfiles.
    pub dir: &'a Path,
    /// Also run the `install` script twice in a throwaway home, to see that the second run
    /// changes nothing.
    pub deep: bool,
    /// Fetch each kit to see that it can be and is version 1.
    pub kits: bool,
    /// Where throwaway homes and kits go; `TMPDIR` (or `/tmp`) when `None`.
    pub scratch: Option<&'a Path>,
}

/// What [`check`] found.
#[derive(Debug, Default, serde::Serialize)]
pub struct Checked {
    /// What is wrong, one line each, with the file or key it is about.
    pub problems: Vec<String>,
    /// What was looked at, one line each.
    pub checked: Vec<String>,
}

/// Patterns of credentials that have no place in dotfiles: (what, how it starts, the characters
/// that follow and how many at least).
const CREDENTIALS: [(&str, &str, &str, usize); 7] = [
    ("a private key", "-----BEGIN ", "", 0),
    ("a GitHub token", "ghp_", "alnum", 30),
    ("a GitHub token", "github_pat_", "alnum_", 30),
    ("a GitHub token", "gho_", "alnum", 30),
    ("an API key", "sk-", "alnum-", 20),
    ("an AWS key", "AKIA", "upper", 16),
    ("a Slack token", "xoxb-", "alnum-", 20),
];

/// Checks dotfiles the way devbox reads them: the manifest parses and has only keys devbox
/// knows, every path it names is there, the files parse (TOML, JSON, bash, git config), nothing
/// looks like a credential, the kits can be fetched (with `kits`) and the `install` script can
/// run twice (with `deep`).
#[must_use]
pub fn check(system: &dyn System, check: &Check<'_>) -> Checked {
    let mut found = Checked::default();
    let dir = check.dir;
    let files = files(system, dir);
    let text = |rel: &str| {
        system.read(&dir.join(rel)).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    credentials(&files, &text, &mut found);
    let Some(manifest_text) = text("devbox.toml") else {
        found.checked.push("devbox.toml: none, so devbox uses its defaults".to_owned());
        return found;
    };
    let manifest = match crate::config::dotfiles_manifest("devbox.toml", &manifest_text) {
        Ok(parsed) => {
            found.problems.extend(parsed.warnings);
            parsed.value
        }
        Err(error) => {
            found.problems.extend(error.to_string().lines().map(str::to_owned));
            return found;
        }
    };
    found.checked.push("devbox.toml parses, version 1".to_owned());
    paths(system, dir, &manifest, &mut found);
    parses(system, dir, &manifest, &files, &mut found);
    if check.kits {
        kits(system, check, &manifest, &mut found);
    }
    if check.deep
        && let Some(install) = &manifest.vm.install
        && system.exists(&dir.join(install))
    {
        twice(system, check, install, &mut found);
    }
    found
}

/// The files of the dotfiles: what git tracks, or every file outside `.git` without git.
fn files(system: &dyn System, dir: &Path) -> Vec<String> {
    let listed = system
        .run(&Command::new("git", ["ls-files", "-z"]).in_dir(dir))
        .ok()
        .filter(crate::system::Output::success);
    if let Some(out) = listed {
        return String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .filter(|f| !f.is_empty())
            .map(str::to_owned)
            .collect();
    }
    let mut all = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        for name in system.read_dir(&dir.join(&rel)).unwrap_or_default() {
            let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if name == ".git" || system.read_link(&dir.join(&child)).is_ok() {
                continue;
            }
            if is_dir(system, &dir.join(&child)) {
                stack.push(child);
            } else {
                all.push(child);
            }
        }
    }
    all.sort();
    all
}

fn credentials(files: &[String], text: &dyn Fn(&str) -> Option<String>, found: &mut Checked) {
    let mut any = false;
    for file in files {
        let Some(content) = text(file) else { continue };
        for (number, line) in content.lines().enumerate() {
            for (what, start, follows, least) in CREDENTIALS {
                if looks_like(line, start, follows, least) {
                    found.problems.push(format!("{file}:{}: looks like {what}", number + 1));
                    any = true;
                }
            }
        }
    }
    if !any {
        found.checked.push(format!("{} files: nothing looks like a credential", files.len()));
    }
}

fn looks_like(line: &str, start: &str, follows: &str, least: usize) -> bool {
    if start == "-----BEGIN " {
        return line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----");
    }
    let accept = |c: char| match follows {
        "alnum" => c.is_ascii_alphanumeric(),
        "alnum_" => c.is_ascii_alphanumeric() || c == '_',
        "alnum-" => c.is_ascii_alphanumeric() || c == '-',
        "upper" => c.is_ascii_uppercase() || c.is_ascii_digit(),
        _ => false,
    };
    line.match_indices(start).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        before.is_none_or(|c| !c.is_ascii_alphanumeric())
            && line[at + start.len()..].chars().take_while(|c| accept(*c)).count() >= least
    })
}

/// Every path the manifest names is there, and is what it must be.
fn paths(
    system: &dyn System,
    dir: &Path,
    manifest: &crate::config::DotfilesManifest,
    found: &mut Checked,
) {
    let mut named: Vec<(String, String, &str)> = Vec::new();
    let mut add = |key: &str, value: Option<&String>, kind: &'static str| {
        if let Some(value) = value {
            named.push((key.to_owned(), value.clone(), kind));
        }
    };
    add("vm.install", manifest.vm.install.as_ref(), "file");
    add("shell.bashrc", manifest.shell.bashrc.as_ref(), "file");
    add("shell.gitconfig", manifest.shell.gitconfig.as_ref(), "file");
    add("code_server.settings", manifest.code_server.settings.as_ref(), "file");
    add("code_server.keybindings", manifest.code_server.keybindings.as_ref(), "file");
    add("code_server.extensions", manifest.code_server.extensions.as_ref(), "file");
    add("agents.instructions", manifest.agents.instructions.as_ref(), "file");
    add("agents.skills", manifest.agents.skills.as_ref(), "folder");
    add("rex.actions", manifest.rex.actions.as_ref(), "file");
    for (i, hook) in manifest.agents.hooks.iter().enumerate() {
        named.push((format!("agents.hooks[{i}].run"), hook.run.clone(), "program"));
    }
    let mut missing = false;
    for (key, rel, kind) in &named {
        let path = dir.join(rel);
        let meta = system.metadata(&path);
        let ok = match (*kind, &meta) {
            ("folder", Ok(m)) => m.kind == FileKind::Dir,
            ("file", Ok(m)) => m.kind == FileKind::File,
            ("program", Ok(m)) => m.kind == FileKind::File && m.mode & 0o100 != 0,
            _ => false,
        };
        if !ok {
            missing = true;
            let what = match (*kind, meta.is_ok()) {
                (_, false) => "is not there".to_owned(),
                ("program", true) => {
                    "is not an executable file: devbox runs it by its path".to_owned()
                }
                (kind, true) => format!("is not a {kind}"),
            };
            found.problems.push(format!("devbox.toml: {key} = \"{rel}\" {what}"));
        }
    }
    if !missing {
        found.checked.push(format!("the {} paths devbox.toml names are there", named.len()));
    }
}

/// The files parse: TOML, JSON (with comments, as code-server reads it), bash, git config, the
/// extensions list and the skills' front matter.
#[allow(clippy::too_many_lines)] // one check after the other, each a few lines
fn parses(
    system: &dyn System,
    dir: &Path,
    manifest: &crate::config::DotfilesManifest,
    files: &[String],
    found: &mut Checked,
) {
    let before = found.problems.len();
    let text = |rel: &str| {
        system.read(&dir.join(rel)).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    let mut shell: Vec<String> = files.iter().filter(|f| has_extension(f, "sh")).cloned().collect();
    shell.extend(manifest.shell.bashrc.iter().cloned());
    if let Some(install) = &manifest.vm.install
        && text(install).is_some_and(|t| {
            !t.starts_with("#!") || t.lines().next().is_some_and(|l| l.contains("sh"))
        })
    {
        shell.push(install.clone());
    }
    shell.retain(|file| system.exists(&dir.join(file)));
    shell.sort();
    shell.dedup();
    for file in &shell {
        let ran = system.run(&Command::new("bash", ["-n", file.as_str()]).in_dir(dir));
        match ran {
            Ok(out) if out.success() => {}
            Ok(out) => found
                .problems
                .push(format!("{file}: bash cannot read it: {}", first_line(&out.error_text()))),
            Err(_) => {}
        }
    }
    let mut json: Vec<String> =
        files.iter().filter(|f| has_extension(f, "json")).cloned().collect();
    json.extend(manifest.code_server.settings.iter().cloned());
    json.extend(manifest.code_server.keybindings.iter().cloned());
    json.sort();
    json.dedup();
    for file in &json {
        if let Some(content) = text(file)
            && let Err(why) = serde_json::from_str::<serde_json::Value>(&without_comments(&content))
        {
            found.problems.push(format!("{file}: not JSON: {why}"));
        }
    }
    for file in files.iter().filter(|f| has_extension(f, "toml")) {
        if let Some(content) = text(file)
            && let Err(why) = content.parse::<toml::Table>()
        {
            found.problems.push(format!("{file}: not TOML: {}", first_line(why.message())));
        }
    }
    if let Some(gitconfig) = &manifest.shell.gitconfig
        && system.exists(&dir.join(gitconfig))
    {
        let ran = system
            .run(&Command::new("git", ["config", "-f", gitconfig.as_str(), "--list"]).in_dir(dir));
        if let Ok(out) = ran
            && !out.success()
        {
            found.problems.push(format!(
                "{gitconfig}: git cannot read it: {}",
                first_line(&out.error_text())
            ));
        }
    }
    if let Some(extensions) = &manifest.code_server.extensions
        && let Some(content) = text(extensions)
    {
        for (n, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let ok = line.split_once('.').is_some_and(|(publisher, name)| {
                let part = |s: &str| {
                    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                };
                part(publisher) && part(name)
            });
            if !ok {
                found.problems.push(format!(
                    "{extensions}:{}: \"{line}\" is not an extension id like publisher.name",
                    n + 1
                ));
            }
        }
    }
    if let Some(skills) = &manifest.agents.skills {
        let mut names = system.read_dir(&dir.join(skills)).unwrap_or_default();
        names.sort();
        for name in names.into_iter().filter(|n| is_dir(system, &dir.join(skills).join(n))) {
            let file = format!("{skills}/{name}/SKILL.md");
            match text(&file) {
                None => found
                    .problems
                    .push(format!("{file} is not there: a skill is a folder with a SKILL.md")),
                Some(content) => match crate::kits::skill_name(&content) {
                    Some(front) if front == name => {}
                    front => found.problems.push(format!(
                        "{file}: its front matter names {}, and must name {name}, its folder",
                        front.map_or_else(|| "nothing".to_owned(), |n| format!("\"{n}\""))
                    )),
                },
            }
        }
    }
    if found.problems.len() == before {
        found.checked.push(format!(
            "{} shell, {} JSON and the TOML files parse; so do the git config, the extensions and the skills",
            shell.len(),
            json.len()
        ));
    }
}

fn has_extension(file: &str, extension: &str) -> bool {
    Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

fn first_line(text: &str) -> String {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_owned()
}

/// JSON as code-server reads its settings: `//` and `/* */` comments and trailing commas taken
/// out, strings left as they are.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                out.push(c);
            }
            ('/', Some('/')) => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for next in chars.by_ref() {
                    if last == '*' && next == '/' {
                        break;
                    }
                    last = next;
                }
            }
            (',', _) => {
                let rest: String = chars.clone().collect();
                let next = rest.trim_start().chars().next();
                if !matches!(next, Some(']' | '}')) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn scratch(system: &dyn System, check: &Check<'_>, what: &str) -> std::path::PathBuf {
    let base = check.scratch.map_or_else(
        || {
            std::path::PathBuf::from(
                system.env("TMPDIR").filter(|t| !t.is_empty()).unwrap_or_else(|| "/tmp".to_owned()),
            )
        },
        Path::to_path_buf,
    );
    let tag =
        system.random_bytes(6).unwrap_or_default().iter().fold(String::new(), |mut tag, b| {
            let _ = write!(tag, "{b:02x}");
            tag
        });
    base.join(format!("devbox-check-{what}-{tag}"))
}

/// Each kit can be fetched and is one devbox loads.
fn kits(
    system: &dyn System,
    check: &Check<'_>,
    manifest: &crate::config::DotfilesManifest,
    found: &mut Checked,
) {
    for kit in &manifest.kits {
        let dir = scratch(system, check, "kit");
        match crate::kits::probe(system, &dir, &kit.source) {
            Ok(version) => found
                .checked
                .push(format!("the kit {} ({}) is version 1, at {version}", kit.name, kit.source)),
            Err(why) => found.problems.push(format!("kits.{}: {why}", kit.name)),
        }
    }
}

/// The install script run twice in a throwaway home: both runs succeed and the second changes
/// nothing there.
fn twice(system: &dyn System, check: &Check<'_>, install: &str, found: &mut Checked) {
    let home = scratch(system, check, "home");
    if system.create_dir_all(&home, 0o755).is_err() {
        found
            .problems
            .push(format!("{install}: no throwaway home could be made at {}", home.display()));
        return;
    }
    let at = |sub: &str| home.join(sub).to_string_lossy().into_owned();
    let run = || {
        let command =
            Command::new("bash", [check.dir.join(install).to_string_lossy().into_owned()])
                .in_dir(check.dir)
                .env("HOME", &at(""))
                .env("XDG_CONFIG_HOME", &at(".config"))
                .env("XDG_DATA_HOME", &at(".local/share"))
                .env("XDG_STATE_HOME", &at(".local/state"))
                .env("XDG_CACHE_HOME", &at(".cache"))
                .env("CARGO_HOME", &at(".cargo"))
                .env("RUSTUP_HOME", &at(".rustup"))
                .timeout(std::time::Duration::from_secs(1800));
        system.run(&command)
    };
    let mut snapshots = Vec::new();
    for round in ["first", "second"] {
        match run() {
            Ok(out) if out.success() => snapshots.push(snapshot(system, &home)),
            Ok(out) => {
                found.problems.push(format!(
                    "{install}: its {round} run in a throwaway home failed: {}",
                    first_line(&out.error_text())
                ));
                break;
            }
            Err(error) => {
                found.problems.push(format!("{install}: could not be run: {error}"));
                break;
            }
        }
    }
    if let [first, second] = snapshots.as_slice() {
        let changed: Vec<&String> = second
            .iter()
            .filter(|line| !first.contains(line))
            .chain(first.iter().filter(|line| !second.contains(line)))
            .map(|line| &line.0)
            .collect();
        if changed.is_empty() {
            found.checked.push(format!(
                "{install}: run twice in a throwaway home, the second run changed nothing"
            ));
        } else {
            let mut names: Vec<String> = changed.into_iter().cloned().collect();
            names.sort();
            names.dedup();
            let shown: Vec<String> = names.iter().take(5).cloned().collect();
            found.problems.push(format!(
                "{install}: a second run changed what the first left: {}{}",
                shown.join(", "),
                if names.len() > 5 {
                    format!(" and {} more", names.len() - 5)
                } else {
                    String::new()
                }
            ));
        }
    }
    let _ = system.run(&Command::new("rm", ["-rf", "--", &home.to_string_lossy()]));
}

/// Every path under `dir` with what it is: its size for a file, its target for a link.
fn snapshot(system: &dyn System, dir: &Path) -> Vec<(String, String)> {
    let mut all = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        for name in system.read_dir(&dir.join(&rel)).unwrap_or_default() {
            let child = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let path = dir.join(&child);
            if let Ok(target) = system.read_link(&path) {
                all.push((child, format!("-> {}", target.display())));
            } else if is_dir(system, &path) {
                all.push((child.clone(), "dir".to_owned()));
                stack.push(child);
            } else {
                let size = system.metadata(&path).map(|m| m.size).unwrap_or_default();
                all.push((child, format!("{size} bytes")));
            }
        }
    }
    all.sort();
    all
}
