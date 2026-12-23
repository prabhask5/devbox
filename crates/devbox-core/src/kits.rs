//! Agent kits: repositories that give coding agents the instructions, skills and hooks that go
//! with something shared, such as a repository standard. The format is the one of standards'
//! `docs/agent-kit.md`, version 1: an `agent-kit.toml` at the kit's root with `version`,
//! `instructions`, `skills`, `commands` and `hooks` (ARCHITECTURE.md § Agents, Kits).
//!
//! A kit named in the dotfiles' `[kits]` is fetched with git into its own directory under
//! [`HOME`], kept whole, and brought up to date with every sync; one pinned to a tag stays at it.
//! Fetching runs nothing of the kit's: no hook of git runs (`core.hooksPath` is turned off for
//! every command, which the user's own `core.hooksPath = .githooks` would otherwise point into
//! the kit), and what was fetched is checked before it is checked out: its `agent-kit.toml` is
//! version 1 and every path, symbolic links included, stays inside the kit. A kit that cannot be
//! fetched, or whose new version is refused, keeps its last good copy and says why. A kit that
//! leaves `[kits]` has its directory removed, and with it everything it added.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::DotfilesKit;
use crate::system::{Command, System, is_dir};

/// Where kits are kept, in the user's home: one directory each, by its name in `[kits]`.
pub const HOME: &str = ".local/share/devbox/kits";
/// What the last apply knew of every kit: version, problem, what it added.
pub const STATE: &str = ".local/state/devbox/kits.json";
/// The file at a kit's root that makes it one.
pub const MANIFEST: &str = "agent-kit.toml";
/// The version of the kit format devbox reads.
pub(crate) const FORMAT_VERSION: i64 = 1;
/// Where `github:` sources are fetched from, unless `DEVBOX_GITHUB_GIT` says otherwise.
pub(crate) const GITHUB: &str = "https://github.com/";

/// Where a kit comes from: `github:<owner>/<repository>`, following its default branch, or
/// `github:<owner>/<repository>@<tag>`, pinned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The repository's owner.
    pub owner: String,
    /// The repository's name.
    pub repository: String,
    /// The tag it is pinned to.
    pub tag: Option<String>,
}

impl Source {
    /// Reads a source as `[kits]` writes it.
    ///
    /// # Errors
    ///
    /// A source of another form, said for the person who wrote it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = || {
            format!(
                "{text}: expected github: with the owner and the repository, like github:dev/agent-kit, and @ with a tag to pin it, like github:dev/agent-kit@v1"
            )
        };
        let rest = text.strip_prefix("github:").ok_or_else(bad)?;
        let (path, tag) = match rest.split_once('@') {
            Some((path, tag)) => (path, Some(tag)),
            None => (rest, None),
        };
        let (owner, repository) = path.split_once('/').ok_or_else(bad)?;
        let name = |s: &str, extra: &[u8]| {
            s.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric())
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || extra.contains(&c))
        };
        let tag_ok = tag.is_none_or(|t| {
            name(t, b"._/")
                && !t.contains("..")
                && !t.ends_with('/')
                && !t.to_ascii_lowercase().ends_with(".lock")
        });
        let repository = repository.strip_suffix(".git").unwrap_or(repository);
        if !name(owner, b"") || !name(repository, b"._") || !tag_ok {
            return Err(bad());
        }
        Ok(Self {
            owner: owner.to_owned(),
            repository: repository.to_owned(),
            tag: tag.map(str::to_owned),
        })
    }

    /// The address git fetches it from; `base` is where GitHub is ([`GITHUB`]).
    #[must_use]
    pub fn url(&self, base: &str) -> String {
        let base = base.trim_end_matches('/');
        format!("{base}/{}/{}.git", self.owner, self.repository)
    }
}

/// Where `github:` sources are fetched from on this machine.
#[must_use]
pub fn github(system: &dyn System) -> String {
    system.env("DEVBOX_GITHUB_GIT").filter(|g| !g.is_empty()).unwrap_or_else(|| GITHUB.to_owned())
}

/// An `agent-kit.toml`, version 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Format {
    /// A Markdown file added to every agent's instructions.
    pub instructions: Option<String>,
    /// A folder whose folders holding a `SKILL.md` are skills.
    pub skills: Option<String>,
    /// A folder of programs, each put on the `PATH` under its own name.
    pub commands: Option<String>,
    /// Hooks, for the agents they name.
    pub hooks: Vec<KitHook>,
    /// Keys this version does not know, which are ignored.
    pub warnings: Vec<String>,
}

/// One hook of a kit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitHook {
    /// The agent it is for: `claude`, `codex` or `opencode`.
    pub agent: String,
    /// The agent's event (`PreToolUse`).
    pub event: String,
    /// The agent's matcher for it; `None` for every call.
    pub matcher: Option<String>,
    /// The command, with `{kit}` not yet replaced.
    pub command: String,
    /// Seconds the agent gives it; `None` for the agent's default.
    pub timeout: Option<u64>,
}

/// Reads an `agent-kit.toml`.
///
/// # Errors
///
/// A file that is not TOML, has no version or one other than 1, lacks a required key, or names
/// a path that leads out of the kit.
pub fn parse(text: &str) -> Result<Format, String> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| {
        format!("{MANIFEST} is not valid TOML: {}", e.message().trim())
    })?;
    match table.get("version") {
        None => return Err(format!("{MANIFEST} has no version")),
        Some(toml::Value::Integer(FORMAT_VERSION)) => {}
        Some(toml::Value::Integer(other)) => {
            return Err(format!(
                "{MANIFEST} is version {other}, and this devbox reads version {FORMAT_VERSION}: update devbox, or pin the kit to a tag of version {FORMAT_VERSION}"
            ));
        }
        Some(_) => return Err(format!("{MANIFEST}: version is not an integer")),
    }
    let mut format = Format::default();
    let path = |key: &str, value: Option<&toml::Value>| -> Result<Option<String>, String> {
        match value {
            None => Ok(None),
            Some(toml::Value::String(path)) if inside(path) => Ok(Some(path.clone())),
            Some(toml::Value::String(path)) => {
                Err(format!("{MANIFEST}: {key} = \"{path}\" leads out of the kit"))
            }
            Some(_) => Err(format!("{MANIFEST}: {key} is not a string")),
        }
    };
    format.instructions = path("instructions", table.get("instructions"))?;
    format.skills = path("skills", table.get("skills"))?;
    format.commands = path("commands", table.get("commands"))?;
    for key in table.keys() {
        if !["version", "instructions", "skills", "commands", "hooks"].contains(&key.as_str()) {
            format.warnings.push(format!("{MANIFEST}: {key}: unknown key, ignored"));
        }
    }
    let hooks = match table.get("hooks") {
        None => Vec::new(),
        Some(toml::Value::Array(hooks)) => hooks.clone(),
        Some(_) => return Err(format!("{MANIFEST}: hooks is not a list")),
    };
    for (i, hook) in hooks.iter().enumerate() {
        let at = format!("{MANIFEST}: hooks[{i}]");
        let toml::Value::Table(hook) = hook else { return Err(format!("{at} is not a table")) };
        let text = |key: &str, required: bool| -> Result<Option<String>, String> {
            match hook.get(key) {
                None if required => Err(format!("{at}: {key} is required")),
                None => Ok(None),
                Some(toml::Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
                Some(_) => Err(format!("{at}: {key} is not a string")),
            }
        };
        let timeout = match hook.get("timeout") {
            None => None,
            Some(toml::Value::Integer(n)) if (1..=3600).contains(n) => u64::try_from(*n).ok(),
            Some(_) => return Err(format!("{at}: timeout is not a number of seconds")),
        };
        for key in hook.keys() {
            if !["agent", "event", "matcher", "command", "timeout"].contains(&key.as_str()) {
                format.warnings.push(format!("{at}: {key}: unknown key, ignored"));
            }
        }
        format.hooks.push(KitHook {
            agent: text("agent", true)?.unwrap_or_default(),
            event: text("event", true)?.unwrap_or_default(),
            matcher: text("matcher", false)?,
            command: text("command", true)?.unwrap_or_default(),
            timeout,
        });
    }
    Ok(format)
}

/// Whether a path of a kit's stays inside it: relative, and no `..` out of it.
fn inside(path: &str) -> bool {
    resolves_inside(&[], path)
}

/// Whether `target`, read from the folder `from` (its parts, from the kit's root), stays inside
/// the kit.
fn resolves_inside(from: &[&str], target: &str) -> bool {
    if target.is_empty() || target.starts_with('/') {
        return false;
    }
    let mut at: Vec<&str> = from.to_vec();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if at.pop().is_none() {
                    return false;
                }
            }
            part => at.push(part),
        }
    }
    true
}

/// What one kit added for the agents, written into [`STATE`] for `status` and `doctor`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Added {
    /// Its instructions are read by the agents.
    pub instructions: bool,
    /// The skills of the kit's that are linked (a later layer's of the same name wins).
    pub skills: Vec<String>,
    /// The commands of the kit's that are linked into `~/.local/bin`.
    pub commands: Vec<String>,
    /// The hook commands of the kit's that are registered.
    pub hooks: Vec<String>,
}

impl Added {
    /// What it added, in a few words.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.instructions {
            parts.push("instructions".to_owned());
        }
        let count =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        if !self.skills.is_empty() {
            parts.push(format!(
                "{} ({})",
                count(self.skills.len(), "skill", "skills"),
                self.skills.join(", ")
            ));
        }
        if !self.commands.is_empty() {
            parts.push(format!(
                "{} ({})",
                count(self.commands.len(), "command", "commands"),
                self.commands.join(", ")
            ));
        }
        if !self.hooks.is_empty() {
            parts.push(count(self.hooks.len(), "hook", "hooks"));
        }
        if parts.is_empty() { "nothing".to_owned() } else { parts.join(", ") }
    }
}

/// A kit as it is on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kit {
    /// Its name in `[kits]`.
    pub name: String,
    /// Its source, as `[kits]` writes it.
    pub source: String,
    /// Its directory, which `{kit}` stands for.
    pub dir: PathBuf,
    /// The commit its copy is at; `None` without a copy.
    pub commit: Option<String>,
    /// Its format, read from its copy; `None` without a usable copy.
    pub format: Option<Format>,
    /// Why the last fetch failed or was refused (the copy, if any, is the last good one).
    pub problem: Option<String>,
    /// What it added for the agents, once they were set up.
    pub added: Added,
}

impl Kit {
    /// Its version: the tag it is pinned to, or the commit it is at, shortened.
    #[must_use]
    pub fn version(&self) -> Option<String> {
        let tag = Source::parse(&self.source).ok().and_then(|s| s.tag);
        match (&self.commit, tag) {
            (Some(_), Some(tag)) => Some(tag),
            (Some(commit), None) => Some(commit.chars().take(12).collect()),
            (None, _) => None,
        }
    }

    /// The command of one of its hooks, with `{kit}` replaced by its directory, quoted for the
    /// shell when it needs to be.
    #[must_use]
    pub fn command(&self, hook: &KitHook) -> String {
        hook.command.replace("{kit}", &quote(&self.dir.to_string_lossy()))
    }

    /// Its skills: each folder of its `skills` that holds a `SKILL.md` whose `name` is the
    /// folder's, with where it is; and what was left out and why.
    #[must_use]
    pub fn skills(&self, system: &dyn System) -> (Vec<(String, PathBuf)>, Vec<String>) {
        let Some(dir) = self.format.as_ref().and_then(|f| f.skills.as_ref()) else {
            return (Vec::new(), Vec::new());
        };
        let dir = self.dir.join(dir);
        let mut skills = Vec::new();
        let mut left_out = Vec::new();
        let mut names = system.read_dir(&dir).unwrap_or_default();
        names.sort();
        for name in names {
            let path = dir.join(&name);
            let Ok(text) = system.read(&path.join("SKILL.md")) else { continue };
            if !is_dir(system, &path) {
                continue;
            }
            match skill_name(&String::from_utf8_lossy(&text)) {
                Some(front) if front == name => skills.push((name, path)),
                front => left_out.push(format!(
                    "the kit {}: the skill {name} is left out: its SKILL.md is named {}",
                    self.name,
                    front.map_or_else(|| "nothing".to_owned(), |n| format!("\"{n}\""))
                )),
            }
        }
        (skills, left_out)
    }

    /// Its commands: each program of its `commands` folder, by its name, with where it is.
    #[must_use]
    pub fn commands(&self, system: &dyn System) -> Vec<(String, PathBuf)> {
        let Some(dir) = self.format.as_ref().and_then(|f| f.commands.as_ref()) else {
            return Vec::new();
        };
        let dir = self.dir.join(dir);
        let mut names = system.read_dir(&dir).unwrap_or_default();
        names.sort();
        names
            .into_iter()
            .map(|name| (dir.join(&name), name))
            .filter(|(path, name)| {
                !name.starts_with('.')
                    && !is_dir(system, path)
                    && system.metadata(path).is_ok_and(|m| m.mode & 0o111 != 0)
            })
            .map(|(path, name)| (name, path))
            .collect()
    }
}

/// The `name` of a `SKILL.md`'s front matter.
#[must_use]
pub(crate) fn skill_name(text: &str) -> Option<String> {
    let rest = text.strip_prefix("---\n")?;
    let front = &rest[..rest.find("\n---")?];
    front.lines().find_map(|line| {
        let value = line.strip_prefix("name:")?.trim();
        Some(value.trim_matches(['"', '\'']).to_owned())
    })
}

/// `text` as one shell word: as it is when it needs no quotes, in single quotes otherwise.
fn quote(text: &str) -> String {
    if !text.is_empty()
        && text.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-+:@".contains(&c))
    {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// Runs git in `dir` without any hook, prompt or fsmonitor; its output, or the first line of why
/// it failed.
fn git(system: &dyn System, dir: &Path, args: &[&str], limit: u64) -> Result<String, String> {
    let mut all = vec!["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"];
    all.extend_from_slice(args);
    let command = Command::new("git", all)
        .in_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=15")
        .env("LC_ALL", "C")
        .timeout(Duration::from_secs(limit));
    let output = system.run(&command).map_err(|e| format!("git could not be started: {e}"))?;
    if output.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_owned())
    } else {
        let why = output.error_text();
        Err(why
            .lines()
            .map(|l| l.trim_start_matches("fatal: ").trim())
            .find(|l| !l.is_empty())
            .unwrap_or("git failed")
            .to_owned())
    }
}

/// The kits of `[kits]` as their copies are, fetching each first when `fetch` is set. Kits no
/// longer named have their directories removed. Never fails: what went wrong is each kit's
/// `problem`.
pub fn update(system: &dyn System, home: &Path, kits: &[DotfilesKit], fetch: bool) -> Vec<Kit> {
    let root = home.join(HOME);
    let state = read_state(system, home);
    for name in system.read_dir(&root).unwrap_or_default() {
        if !kits.iter().any(|k| k.name == name) {
            let gone = root.join(&name);
            let _ = system.run(&Command::new("rm", ["-rf", "--", &gone.to_string_lossy()]));
        }
    }
    let base = github(system);
    kits.iter()
        .map(|kit| {
            let dir = root.join(&kit.name);
            let mut problem = None;
            match Source::parse(&kit.source) {
                Err(why) => problem = Some(why),
                Ok(source) if fetch => {
                    let pinned_here = source.tag.is_some()
                        && state.iter().any(|s| {
                            s["name"] == json!(kit.name)
                                && s["source"] == json!(kit.source)
                                && s["commit"].is_string()
                                && s["commit"].as_str() == head(system, &dir).as_deref()
                        });
                    if !pinned_here {
                        problem = fetch_one(system, &dir, &source.url(&base), &source).err();
                    }
                }
                Ok(_) => {}
            }
            let mut found = installed(system, &kit.name, &kit.source, &dir);
            if problem.is_some() {
                found.problem = problem;
            }
            found
        })
        .collect()
}

/// The commit a kit's copy is at.
fn head(system: &dyn System, dir: &Path) -> Option<String> {
    if !system.exists(&dir.join(".git")) {
        return None;
    }
    git(system, dir, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"], 20).ok()
}

/// A kit as its copy is, without fetching.
#[must_use]
pub fn installed(system: &dyn System, name: &str, source: &str, dir: &Path) -> Kit {
    let mut kit = Kit {
        name: name.to_owned(),
        source: source.to_owned(),
        dir: dir.to_owned(),
        commit: head(system, dir),
        format: None,
        problem: None,
        added: Added::default(),
    };
    if kit.commit.is_none() {
        kit.problem = Some("it has not been fetched yet".to_owned());
        return kit;
    }
    match system.read(&dir.join(MANIFEST)) {
        Ok(text) => match parse(&String::from_utf8_lossy(&text)) {
            Ok(format) => kit.format = Some(format),
            Err(why) => kit.problem = Some(why),
        },
        Err(_) => kit.problem = Some(format!("it has no {MANIFEST}")),
    }
    kit
}

/// Fetches one kit into `dir` and checks it out, once what was fetched is a kit devbox can use.
fn fetch_one(system: &dyn System, dir: &Path, url: &str, source: &Source) -> Result<(), String> {
    if !system.exists(&dir.join(".git")) {
        system
            .create_dir_all(dir, 0o755)
            .map_err(|e| format!("{} could not be made: {e}", dir.display()))?;
        git(system, dir, &["init", "--quiet"], 20)?;
    }
    let wanted =
        source.tag.as_ref().map_or_else(|| "HEAD".to_owned(), |t| format!("refs/tags/{t}"));
    git(system, dir, &["fetch", "--quiet", "--depth", "1", "--no-tags", url, &wanted], 120)
        .map_err(|why| format!("it could not be fetched from {url}: {why}"))?;
    let commit = git(system, dir, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"], 20)?;
    check_tree(system, dir, &commit)?;
    git(system, dir, &["checkout", "--quiet", "--force", "--detach", &commit], 60)?;
    git(system, dir, &["clean", "-dffxq"], 60)?;
    Ok(())
}

/// Whether the tree of `commit` is a kit devbox loads: an `agent-kit.toml` of version 1 whose
/// paths are there, and no symbolic link that leads out of it.
fn check_tree(system: &dyn System, dir: &Path, commit: &str) -> Result<(), String> {
    let refused = |why: String| {
        format!("the new version ({}) is refused: {why}", &commit[..12.min(commit.len())])
    };
    let text = git(system, dir, &["show", &format!("{commit}:{MANIFEST}")], 20)
        .map_err(|_| refused(format!("it has no {MANIFEST}")))?;
    let format = parse(&text).map_err(refused)?;
    let kind =
        |path: &str| git(system, dir, &["cat-file", "-t", &format!("{commit}:{path}")], 20).ok();
    if let Some(path) = &format.instructions
        && kind(path).as_deref() != Some("blob")
    {
        return Err(refused(format!("its instructions, {path}, are not a file in it")));
    }
    if let Some(path) = &format.skills
        && kind(path).as_deref() != Some("tree")
    {
        return Err(refused(format!("its skills, {path}, are not a folder in it")));
    }
    if let Some(path) = &format.commands
        && kind(path).as_deref() != Some("tree")
    {
        return Err(refused(format!("its commands, {path}, are not a folder in it")));
    }
    let tree = git(system, dir, &["ls-tree", "-r", "--full-tree", commit], 60).map_err(refused)?;
    for line in tree.lines() {
        let Some((meta, path)) = line.split_once('\t') else { continue };
        let mut words = meta.split_whitespace();
        let (Some(mode), Some(_), Some(object)) = (words.next(), words.next(), words.next()) else {
            continue;
        };
        if mode == "160000" {
            return Err(refused(format!("{path} is a submodule, which a kit cannot have")));
        }
        if mode != "120000" {
            continue;
        }
        let target = git(system, dir, &["cat-file", "blob", object], 20).map_err(refused)?;
        let from: Vec<&str> = path.split('/').collect();
        if !resolves_inside(&from[..from.len() - 1], &target) {
            return Err(refused(format!("the link {path} leads out of the kit, to {target}")));
        }
    }
    Ok(())
}

/// Whether a kit can be fetched and is one devbox loads, without installing it: it is fetched
/// into `scratch` (made, and removed after), and its version is returned.
///
/// # Errors
///
/// Why it cannot be used, for the person who named it.
pub fn probe(system: &dyn System, scratch: &Path, source: &str) -> Result<String, String> {
    let parsed = Source::parse(source)?;
    let result = fetch_one(system, scratch, &parsed.url(&github(system)), &parsed).and_then(|()| {
        let kit = installed(system, "probe", source, scratch);
        match kit.problem {
            Some(why) => Err(why),
            None => Ok(kit.version().unwrap_or_default()),
        }
    });
    let _ = system.run(&Command::new("rm", ["-rf", "--", &scratch.to_string_lossy()]));
    result
}

/// What the last apply wrote of the kits.
#[must_use]
pub fn read_state(system: &dyn System, home: &Path) -> Vec<Value> {
    system
        .read(&home.join(STATE))
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .and_then(|v| v["kits"].as_array().cloned())
        .unwrap_or_default()
}

/// One kit as `status --json` and the state file have it.
#[must_use]
pub fn report(kit: &Kit) -> Value {
    json!({
        "name": kit.name,
        "source": kit.source,
        "version": kit.version(),
        "commit": kit.commit,
        "problem": kit.problem,
        "added": {
            "instructions": kit.added.instructions,
            "skills": kit.added.skills,
            "commands": kit.added.commands,
            "hooks": kit.added.hooks,
        },
        "summary": kit.added.summary(),
    })
}

/// Writes what is known of the kits for `status` and `doctor`; without kits, the file goes.
pub(crate) fn write_state(system: &dyn System, home: &Path, kits: &[Kit]) {
    let path = home.join(STATE);
    if kits.is_empty() {
        let _ = system.remove_file(&path);
        return;
    }
    let value = json!({"kits": kits.iter().map(report).collect::<Vec<_>>()});
    if let Some(parent) = path.parent() {
        let _ = system.create_dir_all(parent, 0o755);
    }
    let _ = system.write(&path, (value.to_string() + "\n").as_bytes(), 0o644);
}

/// One line for a kit, as `status` and `doctor` print it.
#[must_use]
pub fn line(kit: &Value) -> String {
    let text = |key: &str| kit[key].as_str().unwrap_or_default().to_owned();
    let version = kit["version"].as_str().map_or_else(|| "not fetched".to_owned(), str::to_owned);
    let mut line = format!("{} {version} ({}): {}", text("name"), text("source"), text("summary"));
    if let Some(problem) = kit["problem"].as_str() {
        line.push_str("; ");
        line.push_str(problem);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::{Source, inside, parse, quote, resolves_inside, skill_name};

    #[test]
    fn sources() {
        let s = Source::parse("github:someone/kit@v1").unwrap();
        assert_eq!(
            (s.owner.as_str(), s.repository.as_str(), s.tag.as_deref()),
            ("someone", "kit", Some("v1"))
        );
        assert_eq!(s.url("https://github.com/"), "https://github.com/someone/kit.git");
        assert!(Source::parse("github:someone/kit").unwrap().tag.is_none());
        for bad in [
            "someone/kit",
            "github:kit",
            "github:-x/kit",
            "github:a/b@-v",
            "github:a/b@x..y",
            "gitlab:a/b",
        ] {
            assert!(Source::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn paths_stay_inside() {
        assert!(inside("agents/RULES.md") && inside("./a"));
        assert!(!inside("../x") && !inside("/etc/passwd") && !inside("a/../../x") && !inside(""));
        assert!(resolves_inside(&["agents", "skills", "x"], "../../../README.md"));
        assert!(!resolves_inside(&["agents"], "../../outside"));
    }

    #[test]
    fn the_format() {
        let ok = parse("version = 1\ninstructions = \"a.md\"\nextra = 1\nhooks = [{ agent = \"claude\", event = \"PreToolUse\", command = \"x {kit}\", more = 2 }]\n").unwrap();
        assert_eq!(ok.instructions.as_deref(), Some("a.md"));
        assert_eq!(ok.hooks[0].timeout, None);
        assert_eq!(ok.warnings.len(), 2);
        assert!(parse("version = 2\n").unwrap_err().contains("version 2"));
        assert!(parse("skills = \"s\"\n").unwrap_err().contains("no version"));
        assert!(parse("version = 1\nskills = \"../s\"\n").unwrap_err().contains("leads out"));
        assert!(
            parse("version = 1\nhooks = [{ agent = \"claude\", event = \"E\" }]\n")
                .unwrap_err()
                .contains("command")
        );
    }

    #[test]
    fn names_and_quotes() {
        assert_eq!(
            skill_name("---\nname: repo-standards\ndescription: x\n---\nbody"),
            Some("repo-standards".to_owned())
        );
        assert_eq!(skill_name("no front matter"), None);
        assert_eq!(
            quote("/home/dev/.local/share/devbox/kits/standards"),
            "/home/dev/.local/share/devbox/kits/standards"
        );
        assert_eq!(quote("/home/a b"), "'/home/a b'");
    }
}
