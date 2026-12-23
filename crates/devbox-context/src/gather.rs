//! Gathering the facts: the repositories and what git knows about them, GitHub, agent
//! transcripts, the machine and the editor. Everything is read; nothing
//! here changes anything.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use devbox_core::system::{Command, System};
use devbox_core::time;
use serde_json::Value;

use crate::Options;
use crate::text::clip;
use crate::{COMMIT_MESSAGE, work};

/// Seconds in a day.
pub(crate) const DAY: i64 = 86400;
/// How far back commits and prompts are looked at.
const HISTORY_DAYS: i64 = 120;
/// Repositories looked at at the same time.
const WORKERS: usize = 6;

/// A commit of the user's.
pub(crate) struct Commit {
    pub repo: String,
    /// The name it was made under.
    pub author: String,
    pub at: i64,
    pub subject: String,
    pub insertions: u64,
    pub deletions: u64,
}

/// Something the user asked an agent.
pub(crate) struct Prompt {
    pub at: i64,
    pub agent: String,
    pub repo: Option<String>,
    pub text: String,
}

/// An open pull request or issue.
pub(crate) struct Ticket {
    pub number: u64,
    pub title: String,
    pub labels: Vec<String>,
    pub draft: bool,
    pub updated: String,
    pub pull_request: bool,
    /// What CI says of its last commit; empty when unknown.
    pub ci: String,
}

/// What GitHub says about a repository.
#[derive(Default)]
pub(crate) struct Remote {
    pub description: String,
    pub url: String,
    pub private: bool,
    pub homepage: String,
    pub topics: Vec<String>,
    pub tickets: Vec<Ticket>,
    pub default_branch: String,
    /// What CI says of the default branch; empty when unknown.
    pub ci: String,
}

/// A local branch.
pub(crate) struct Branch {
    pub name: String,
    pub date: String,
    pub track: String,
}

/// A repository of the code directory.
#[derive(Default)]
pub(crate) struct Repo {
    /// The directory it is checked out in, below the code directory.
    pub name: String,
    /// Its other checkouts there: one repository is one project.
    pub others: Vec<Repo>,
    /// How it is worked on: a label and what to run.
    pub work: Vec<(&'static str, String)>,
    pub branch: Option<String>,
    pub upstream: String,
    pub ahead: u64,
    pub behind: u64,
    pub dirty: Vec<String>,
    pub stashes: Vec<String>,
    pub branches: Vec<Branch>,
    /// Date, author and subject of the latest commits of the checked-out branch.
    pub recent: Vec<(String, String, String)>,
    pub last_commit: i64,
    pub files: Vec<String>,
    pub todos: Vec<String>,
    pub origin: String,
    pub stack: Vec<String>,
    pub readme: String,
    pub remote: Remote,
}

/// The machine.
#[derive(Default)]
pub(crate) struct Machine {
    pub os: String,
    pub cpus: usize,
    pub memory_gib: u64,
    pub tools: Vec<(String, String)>,
}

/// Everything the context files are written from.
pub(crate) struct Facts {
    /// Now, in seconds since the Unix epoch.
    pub now: i64,
    /// Seconds the user's clock is east of UTC, and what to call that.
    pub offset: i64,
    pub zone: String,
    pub name: String,
    pub email: String,
    pub git_config: BTreeMap<String, String>,
    pub repos: Vec<Repo>,
    pub commits: Vec<Commit>,
    pub prompts: Vec<Prompt>,
    pub machine: Machine,
    pub settings: Value,
    pub extensions: Vec<String>,
}

fn text(system: &dyn System, path: &Path, limit: usize) -> String {
    let bytes = system.read(path).unwrap_or_default();
    String::from_utf8_lossy(&bytes[..bytes.len().min(limit)]).into_owned()
}

fn git(system: &dyn System, dir: &Path, args: &[&str]) -> String {
    let command = Command::new("git", args.iter().copied())
        .in_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .timeout(Duration::from_secs(20));
    match system.run(&command) {
        Ok(output) if output.success() => {
            String::from_utf8_lossy(&output.stdout).trim_end().to_owned()
        }
        _ => String::new(),
    }
}

/// Runs `work` on every item, a few at a time, and returns the results in the items' order.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let results: Mutex<Vec<Option<R>>> = Mutex::new(items.iter().map(|_| None).collect());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(items.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else { break };
                    let result = work(item);
                    if let Ok(mut results) = results.lock() {
                        results[index] = Some(result);
                    }
                }
            });
        }
    });
    let results = results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    results.into_iter().flatten().collect()
}

// ---------------------------------------------------------------- repositories

const FRAMEWORKS: [&str; 24] = [
    "svelte",
    "@sveltejs/kit",
    "next",
    "react",
    "preact",
    "vue",
    "nuxt",
    "astro",
    "solid-js",
    "express",
    "fastify",
    "hono",
    "vite",
    "tailwindcss",
    "prisma",
    "drizzle-orm",
    "@supabase/supabase-js",
    "vitest",
    "jest",
    "playwright",
    "@playwright/test",
    "typescript",
    "electron",
    "three",
];

fn keys(value: &Value) -> Vec<String> {
    value.as_object().map_or_else(Vec::new, |map| map.keys().cloned().collect())
}

/// Whether a file name ends in `.extension`, whatever its case.
fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name).extension().is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// What `package.json` says: the package manager, known frameworks, scripts and dependencies.
fn node(system: &dyn System, dir: &Path, facts: &mut Vec<String>) {
    let Ok(package) =
        serde_json::from_str::<Value>(&text(system, &dir.join("package.json"), 1 << 20))
    else {
        return;
    };
    let dependencies = keys(&package["dependencies"]);
    let all: BTreeSet<String> =
        dependencies.iter().cloned().chain(keys(&package["devDependencies"])).collect();
    let frameworks: Vec<&str> =
        FRAMEWORKS.iter().copied().filter(|name| all.contains(*name)).collect();
    let manager = work::manager(system, dir);
    let mut line = format!("**Node/JS** ({manager})");
    if !frameworks.is_empty() {
        line = format!("{line}: {}", frameworks.join(", "));
    }
    facts.push(line);
    if let Some(scripts) = package["scripts"].as_object().filter(|scripts| !scripts.is_empty()) {
        let listed: Vec<String> = scripts
            .iter()
            .take(14)
            .map(|(name, script)| {
                format!("`{name}` ({})", clip(script.as_str().unwrap_or_default(), 60))
            })
            .collect();
        facts.push(format!("Scripts: {}", listed.join(", ")));
    }
    if !dependencies.is_empty() {
        let more = dependencies.len().saturating_sub(30);
        let shown: Vec<&str> = dependencies.iter().take(30).map(String::as_str).collect();
        let rest = if more > 0 { format!(" +{more}") } else { String::new() };
        facts.push(format!("Dependencies: {}{rest}", shown.join(", ")));
    }
}

/// What `Cargo.toml` says: whether it is a workspace, and the dependencies.
fn rust(system: &dyn System, dir: &Path, facts: &mut Vec<String>) {
    let cargo = text(system, &dir.join("Cargo.toml"), 100_000);
    let Ok(manifest) = cargo.parse::<toml::Table>() else { return };
    if cargo.is_empty() {
        return;
    }
    let table =
        |path: &[&str]| path.iter().try_fold(&manifest, |table, key| table.get(*key)?.as_table());
    let mut dependencies: BTreeSet<String> = BTreeSet::new();
    for path in [&["dependencies"][..], &["workspace", "dependencies"], &["dev-dependencies"]] {
        dependencies.extend(table(path).into_iter().flat_map(|table| table.keys().cloned()));
    }
    let mut line = "**Rust**".to_owned();
    if manifest.contains_key("workspace") {
        line.push_str(" (workspace)");
    }
    if !dependencies.is_empty() {
        let shown: Vec<&str> = dependencies.iter().take(30).map(String::as_str).collect();
        line = format!("{line}: {}", shown.join(", "));
    }
    facts.push(line);
}

/// What a repository is built with, read from the files that say so.
fn stack(system: &dyn System, dir: &Path) -> Vec<String> {
    let has = |file: &str| system.exists(&dir.join(file));
    let mut facts = Vec::new();
    node(system, dir, &mut facts);
    rust(system, dir, &mut facts);
    if has("pyproject.toml") || has("requirements.txt") {
        let project = if has("pyproject.toml") { " (pyproject)" } else { "" };
        let tool = if has("uv.lock") {
            ", uv"
        } else if has("poetry.lock") {
            ", poetry"
        } else {
            ""
        };
        facts.push(format!("**Python**{project}{tool}"));
    }
    if has("go.mod") {
        let module = text(system, &dir.join("go.mod"), 2000);
        facts.push(format!("**Go**: {}", clip(module.lines().next().unwrap_or_default(), 80)));
    }
    if has("Makefile") {
        let makefile = text(system, &dir.join("Makefile"), 100_000);
        let targets: Vec<&str> = makefile
            .lines()
            .filter_map(|line| {
                let (target, rest) = line.split_once(':')?;
                let named = !target.is_empty()
                    && !target.starts_with('.')
                    && target.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
                (named && !rest.starts_with('=')).then_some(target)
            })
            .take(15)
            .collect();
        facts.push(format!("Makefile targets: {}", targets.join(", ")));
    }
    if has("CMakeLists.txt") {
        facts.push("**C/C++** (CMake)".to_owned());
    }
    let mut containers = Vec::new();
    if has("Dockerfile") {
        containers.push("Dockerfile");
    }
    if has("docker-compose.yml") || has("compose.yml") || has("docker-compose.yaml") {
        containers.push("compose");
    }
    if !containers.is_empty() {
        facts.push(format!("Containers: {}", containers.join(", ")));
    }
    let workflows: Vec<String> = system
        .read_dir(&dir.join(".github/workflows"))
        .unwrap_or_default()
        .into_iter()
        .filter(|name| has_extension(name, "yml") || has_extension(name, "yaml"))
        .collect();
    if !workflows.is_empty() {
        facts.push(format!("CI: GitHub Actions ({})", workflows.join(", ")));
    }
    let instructions: Vec<&str> =
        ["CLAUDE.md", "AGENTS.md", ".claude/settings.json", ".cursorrules"]
            .into_iter()
            .filter(|file| has(file))
            .collect();
    if !instructions.is_empty() {
        facts.push(format!("Agent instructions in the repository: {}", instructions.join(", ")));
    }
    facts
}

/// The first paragraph of the README that is prose: not a heading, badge, image, list or code.
fn readme(system: &dyn System, dir: &Path) -> String {
    let Some(file) = ["README.md", "readme.md", "README"]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|path| system.exists(path))
    else {
        return String::new();
    };
    let content = text(system, &file, 30_000).replace("\r\n", "\n");
    let prose = content.split("\n\n").map(str::trim).find(|paragraph| {
        !paragraph.is_empty()
            && !["#", "![", "[![", "<", "```", "-", "*", "|"]
                .iter()
                .any(|start| paragraph.starts_with(start))
    });
    clip(prose.unwrap_or_default(), 600)
}

/// `ahead 2, behind 3` as numbers.
fn track(text: &str) -> (u64, u64) {
    let number = |label: &str| {
        text.split(", ")
            .find_map(|part| part.strip_prefix(label))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(0)
    };
    (number("ahead "), number("behind "))
}

/// The user's commits of the last months in one repository, from its branches and remotes only:
/// stashes and devbox's own safety refs are not history.
fn commits(
    system: &dyn System,
    dir: &Path,
    name: &str,
    authors: &[String],
    since: i64,
) -> Vec<(String, Commit)> {
    let since = format!("--since={}", time::rfc3339(since));
    let authors: Vec<String> = authors.iter().map(|who| format!("--author={who}")).collect();
    let mut args = vec![
        "log",
        "--branches",
        "--remotes",
        "--no-merges",
        "--fixed-strings",
        &since,
        "--pretty=format:@@%H|%at|%an|%s",
        "--shortstat",
    ];
    args.extend(authors.iter().map(String::as_str));
    let log = git(system, dir, &args);
    let mut found: Vec<(String, Commit)> = Vec::new();
    for line in log.lines() {
        if let Some(header) = line.strip_prefix("@@") {
            let mut fields = header.splitn(4, '|');
            let (hash, at, author, subject) =
                (fields.next(), fields.next(), fields.next(), fields.next());
            found.push((
                hash.unwrap_or_default().to_owned(),
                Commit {
                    repo: name.to_owned(),
                    author: author.unwrap_or_default().to_owned(),
                    at: at.and_then(|at| at.parse().ok()).unwrap_or(0),
                    subject: subject.unwrap_or_default().to_owned(),
                    insertions: 0,
                    deletions: 0,
                },
            ));
        } else if line.contains("changed")
            && let Some((_, commit)) = found.last_mut()
        {
            let count = |word: &str| {
                line.split(", ")
                    .find(|part| part.contains(word))
                    .and_then(|part| part.trim().split(' ').next()?.parse().ok())
                    .unwrap_or(0)
            };
            commit.insertions = count("insertion");
            commit.deletions = count("deletion");
        }
    }
    // devbox's own commits of the context are not something the user did.
    found.retain(|(_, commit)| commit.subject != COMMIT_MESSAGE);
    found
}

fn repo(system: &dyn System, dir: &Path, name: &str) -> Repo {
    let lines = |output: String| output.lines().map(str::to_owned).collect::<Vec<_>>();
    let mut repo = Repo { name: name.to_owned(), ..Repo::default() };
    repo.files = lines(git(system, dir, &["ls-files"]));
    let format = "--format=%(HEAD)%00%(refname:short)%00%(committerdate:short)%00%(upstream:short)%00%(upstream:track,nobracket)";
    for line in git(system, dir, &["for-each-ref", format, "refs/heads"]).lines() {
        let fields: Vec<&str> = line.split('\0').collect();
        let [head, branch, date, upstream, tracking] = fields[..] else { continue };
        if head == "*" {
            repo.branch = Some(branch.to_owned());
            upstream.clone_into(&mut repo.upstream);
            (repo.ahead, repo.behind) = track(tracking);
        }
        repo.branches.push(Branch {
            name: branch.to_owned(),
            date: date.to_owned(),
            track: tracking.to_owned(),
        });
    }
    repo.branches.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.name.cmp(&b.name)));
    repo.dirty = git(system, dir, &["status", "--porcelain"])
        .lines()
        .map(|line| line.get(3..).unwrap_or_default().to_owned())
        .collect();
    repo.stashes = lines(git(system, dir, &["stash", "list", "--format=%gs"]));
    let own = format!("--grep=^{COMMIT_MESSAGE}$");
    let latest =
        ["log", "-15", "--invert-grep", &own, "--pretty=format:%ad|%an|%ct|%s", "--date=short"];
    for line in git(system, dir, &latest).lines() {
        let mut fields = line.splitn(4, '|');
        let (date, author, at, subject) =
            (fields.next(), fields.next(), fields.next(), fields.next());
        if repo.recent.is_empty() {
            repo.last_commit = at.and_then(|at| at.parse().ok()).unwrap_or(0);
        }
        repo.recent.push((
            date.unwrap_or_default().to_owned(),
            author.unwrap_or_default().to_owned(),
            subject.unwrap_or_default().to_owned(),
        ));
    }
    // What is left to do is written in a comment, in the code itself: tests, fixtures, documents
    // and the rules that forbid such words are full of the word and of nothing to do.
    repo.todos = lines(git(
        system,
        dir,
        &[
            "grep",
            "-n",
            "-I",
            "-E",
            r"(//|#|/\*|<!--|--|^[[:space:]]*\*)[[:space:]]*(TODO|FIXME|HACK|XXX)([:( ]|$)",
            "--",
            ".",
            ":!*.lock",
            ":!*lock.json",
            ":!*.min.*",
            ":!*.md",
            ":(exclude,glob)**/test*/**",
            ":(exclude,glob)**/__tests__/**",
            ":(exclude,glob)**/*fixture*/**",
            ":(exclude,glob)**/*hygiene*",
            ":(exclude,glob)**/ci.toml",
        ],
    ));
    repo.origin = git(system, dir, &["config", "--get", "remote.origin.url"]);
    repo.work = work::work(system, dir);
    repo.stack = stack(system, dir);
    repo.readme = readme(system, dir);
    repo
}

// ---------------------------------------------------------------- GitHub

/// `owner/name` of an address at GitHub, in small letters; `None` for any other.
fn full_name(origin: &str) -> Option<String> {
    let (_, path) = origin.split_once("github.com")?;
    let path = path.trim_start_matches([':', '/']).trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).to_lowercase();
    (path.split('/').count() == 2).then_some(path)
}

/// What a list of workflow runs, newest first, says of one commit in a word: each workflow's
/// newest run counts.
fn ci_of(runs: &[&Value]) -> String {
    let mut seen = BTreeSet::new();
    let newest: Vec<&&Value> =
        runs.iter().filter(|run| seen.insert(run["name"].as_str().unwrap_or_default())).collect();
    let ended = |run: &Value, how: &[&str]| {
        run["conclusion"].as_str().is_some_and(|conclusion| how.contains(&conclusion))
    };
    if newest.is_empty() {
        ""
    } else if newest.iter().any(|run| ended(run, &["failure", "timed_out", "startup_failure"])) {
        "failed"
    } else if newest.iter().any(|run| run["status"] != "completed") {
        "running"
    } else if newest.iter().any(|run| ended(run, &["success"])) {
        "passed"
    } else {
        ""
    }
    .to_owned()
}

/// The open pull requests and issues of one repository, and what CI says of its default branch
/// and of each pull request.
fn standing(
    ask: &dyn Fn(&str) -> Value,
    full_name: &str,
    branch: &str,
    open: bool,
) -> (Vec<Ticket>, String) {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let runs = |query: &str| {
        list(&ask(&format!("/repos/{full_name}/actions/runs?{query}"))["workflow_runs"])
    };
    let on_main = runs(&format!("branch={branch}&event=push&per_page=10"));
    let newest = on_main.first().map(|run| run["head_sha"].clone()).unwrap_or_default();
    let main = ci_of(&on_main.iter().filter(|run| run["head_sha"] == newest).collect::<Vec<_>>());
    let items = if open {
        list(&ask(&format!("/repos/{full_name}/issues?state=open&per_page=20")))
    } else {
        Vec::new()
    };
    let is_pull = |item: &Value| item.get("pull_request").is_some_and(|value| !value.is_null());
    let mut heads: BTreeMap<u64, Value> = BTreeMap::new();
    let mut pull_runs = Vec::new();
    if items.iter().any(is_pull) {
        for pull in list(&ask(&format!("/repos/{full_name}/pulls?state=open&per_page=30"))) {
            heads.insert(pull["number"].as_u64().unwrap_or(0), pull["head"]["sha"].clone());
        }
        pull_runs = runs("event=pull_request&per_page=50");
    }
    let tickets = items
        .iter()
        .map(|item| {
            let number = item["number"].as_u64().unwrap_or(0);
            let of_head: Vec<&Value> = heads
                .get(&number)
                .map(|head| pull_runs.iter().filter(|run| run["head_sha"] == *head).collect())
                .unwrap_or_default();
            Ticket {
                number,
                title: item["title"].as_str().unwrap_or_default().to_owned(),
                labels: item["labels"].as_array().map_or_else(Vec::new, |labels| {
                    labels
                        .iter()
                        .filter_map(|label| label["name"].as_str().map(str::to_owned))
                        .collect()
                }),
                draft: item["draft"].as_bool().unwrap_or(false),
                updated: item["updated_at"].as_str().unwrap_or_default().chars().take(10).collect(),
                pull_request: is_pull(item),
                ci: ci_of(&of_head),
            }
        })
        .collect();
    (tickets, main)
}

/// What GitHub knows about the user's repositories, by the name of their directory, and the
/// user's name there. Empty without a token or when GitHub does not answer: the context is then
/// written from what is on the machine.
fn github(system: &dyn System, local: &[(String, String)]) -> (BTreeMap<String, Remote>, String) {
    use devbox_core::github::{api, get, token};
    let (mut remotes, mut login) = (BTreeMap::new(), String::new());
    let Some(token) = token(system) else { return (remotes, login) };
    let api = api(system);
    // The directory a repository is in: the one whose origin it is, else the one of its name.
    let directory = |name: &str, full: &str| {
        let full = full.to_lowercase();
        let of = |(_, origin): &&(String, String)| full_name(origin).as_deref() == Some(&full);
        local.iter().find(of).map(|(directory, _)| directory.clone()).or_else(|| {
            let named = |(directory, origin): &&(String, String)| {
                directory == name && full_name(origin).is_none()
            };
            local.iter().find(named).map(|(directory, _)| directory.clone())
        })
    };
    let mut known: Vec<(String, String, String, bool)> = Vec::new();
    for page in 1..=10 {
        let path = format!("/user/repos?affiliation=owner&per_page=100&page={page}");
        let Ok(listing) = get(system, &api, &token, &path) else { break };
        let Some(repos) = listing.as_array() else { break };
        for repo in repos {
            let field = |key: &str| repo[key].as_str().unwrap_or_default().to_owned();
            if login.is_empty() {
                repo["owner"]["login"].as_str().unwrap_or_default().clone_into(&mut login);
            }
            let Some(directory) = directory(&field("name"), &field("full_name")) else { continue };
            let branch = repo["default_branch"].as_str().unwrap_or("main").to_owned();
            let open = repo["open_issues_count"].as_u64().unwrap_or(0) > 0;
            known.push((directory.clone(), field("full_name"), branch.clone(), open));
            let topics = repo["topics"].as_array().map_or_else(Vec::new, |topics| {
                topics.iter().filter_map(|topic| topic.as_str().map(str::to_owned)).collect()
            });
            remotes.insert(
                directory,
                Remote {
                    description: field("description"),
                    url: field("html_url"),
                    private: repo["private"].as_bool().unwrap_or(false),
                    homepage: field("homepage"),
                    topics,
                    default_branch: branch,
                    ..Remote::default()
                },
            );
        }
        if repos.len() < 100 {
            break;
        }
    }
    let ask = |path: &str| get(system, &api, &token, path).unwrap_or(Value::Null);
    let found = in_parallel(&known, |(_, full_name, branch, open)| {
        standing(&ask, full_name, branch, *open)
    });
    for ((directory, ..), (tickets, ci)) in known.iter().zip(found) {
        if let Some(remote) = remotes.get_mut(directory) {
            (remote.tickets, remote.ci) = (tickets, ci);
        }
    }
    (remotes, login)
}

// ---------------------------------------------------------------- agents

/// Text that is not something the user asked: markup the agent's own interface wrote into the
/// transcript, and markers of interruptions.
fn noise(text: &str) -> bool {
    let text = text.trim_start();
    text.is_empty()
        || text.starts_with('<')
        || text.starts_with("Caveat:")
        || text.starts_with("[Request interrupted")
}

/// Words that asked for no work: a greeting, an answer, a trial of the terminal.
fn idle_words(text: &str) -> bool {
    const FILLER: [&str; 14] = [
        "hi", "hello", "hey", "thanks", "thank", "ok", "okay", "yes", "yep", "no", "nope", "ping",
        "test", "continue",
    ];
    let words: Vec<String> = text
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .collect();
    let trial = words.iter().any(|word| word == "sleep")
        && words.iter().any(|word| word.parse::<u32>().is_ok());
    words.len() < 3
        || (words.len() < 5 && FILLER.contains(&words[0].as_str()))
        || (words.len() < 7 && trial)
}

/// The repository a working directory belongs to: the first directory under the code directory.
fn repo_of(code_dir: &Path, cwd: &str) -> Option<String> {
    let inside = Path::new(cwd).strip_prefix(code_dir).ok()?;
    Some(inside.components().next()?.as_os_str().to_string_lossy().into_owned())
}

/// Every file under `dir`, at most five directories deep, whose name satisfies `wanted`.
fn walk(
    system: &dyn System,
    dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
    depth: usize,
    found: &mut Vec<PathBuf>,
) {
    for name in system.read_dir(dir).unwrap_or_default() {
        let path = dir.join(&name);
        if devbox_core::system::is_dir(system, &path) {
            if depth < 5 {
                walk(system, &path, wanted, depth + 1, found);
            }
        } else if wanted(&name) {
            found.push(path);
        }
    }
}

/// What the user typed, as the agents' own transcripts on disk have it: when, to which agent,
/// in which repository, and the text.
fn transcripts(
    system: &dyn System,
    options: &Options,
) -> Vec<(i64, &'static str, Option<String>, String)> {
    let mut said_to = Vec::new();
    let mut files = Vec::new();
    walk(
        system,
        &options.home.join(".claude/projects"),
        &|name| has_extension(name, "jsonl"),
        0,
        &mut files,
    );
    for file in &files {
        for line in text(system, file, 20 << 20).lines() {
            let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
            let meta = |key: &str| entry[key].as_bool().unwrap_or(false);
            if entry["type"] != "user" || meta("isMeta") || meta("isSidechain") {
                continue;
            }
            let content = &entry["message"]["content"];
            let said = match content.as_array() {
                Some(parts) => parts
                    .iter()
                    .filter(|part| part["type"] == "text")
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                None => content.as_str().unwrap_or_default().to_owned(),
            };
            let at = entry["timestamp"].as_str().and_then(time::parse_rfc3339).unwrap_or(0);
            let repo = entry["cwd"].as_str().and_then(|cwd| repo_of(&options.code_dir, cwd));
            said_to.push((at, "claude", repo, said));
        }
    }
    let mut rollouts = Vec::new();
    let rollout = |name: &str| name.starts_with("rollout-") && has_extension(name, "jsonl");
    walk(system, &options.home.join(".codex/sessions"), &rollout, 0, &mut rollouts);
    for file in &rollouts {
        let mut cwd: Option<String> = None;
        for line in text(system, file, 20 << 20).lines() {
            let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
            let payload = if entry["payload"].is_object() { &entry["payload"] } else { &entry };
            if let Some(dir) = payload["cwd"].as_str() {
                cwd = Some(dir.to_owned());
            }
            if payload["type"] == "message" && payload["role"] == "user" {
                let said = payload["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let at = entry["timestamp"].as_str().and_then(time::parse_rfc3339).unwrap_or(0);
                let repo = cwd.as_deref().and_then(|cwd| repo_of(&options.code_dir, cwd));
                said_to.push((at, "codex", repo, said));
            }
        }
    }
    said_to
}

/// What the user asked agents, from the transcripts the agents keep on disk, each prompt once.
fn prompts(system: &dyn System, options: &Options, now: i64) -> Vec<Prompt> {
    let since = now - HISTORY_DAYS * DAY;
    let mut found = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for (at, agent, repo, said) in transcripts(system, options) {
        if noise(&said)
            || idle_words(&said)
            || at < since
            || !seen.insert(format!("{agent}:{}", clip(&said, 80)))
        {
            continue;
        }
        found.push(Prompt { at, agent: agent.to_owned(), repo, text: said });
    }
    found.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.text.cmp(&b.text)));
    found
}

// ---------------------------------------------------------------- machine, editor

const TOOLS: [&str; 10] =
    ["git", "node", "pnpm", "rustc", "go", "gh", "docker", "claude", "codex", "opencode"];

fn machine(system: &dyn System) -> Machine {
    let release = text(system, Path::new("/etc/os-release"), 10_000);
    let os = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map_or_else(String::new, |name| name.trim_matches('"').to_owned());
    let cpus = text(system, Path::new("/proc/cpuinfo"), 1 << 20)
        .lines()
        .filter(|line| line.starts_with("processor"))
        .count();
    let memory_kb: u64 = text(system, Path::new("/proc/meminfo"), 10_000)
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    let versions = in_parallel(&TOOLS, |tool| {
        let command = Command::new(tool, ["--version"]).timeout(Duration::from_secs(8));
        let output = system.run(&command).ok().filter(devbox_core::system::Output::success)?;
        let line = output.text().lines().next().unwrap_or_default().to_owned();
        (!line.is_empty()).then(|| ((*tool).to_owned(), clip(&line, 60)))
    });
    Machine {
        os,
        cpus,
        memory_gib: (memory_kb + (1 << 19)) >> 20,
        tools: versions.into_iter().flatten().collect(),
    }
}

/// The user's clock: seconds east of UTC, and its name (`UTC`, `UTC+02:00`).
fn clock(system: &dyn System) -> (i64, String) {
    let zone = system
        .run(&Command::new("date", ["+%z"]).timeout(Duration::from_secs(5)))
        .map_or_else(|_| String::new(), |output| output.text());
    let digits =
        |range: std::ops::Range<usize>| zone.get(range).and_then(|n| n.parse::<i64>().ok());
    let (Some(hours), Some(minutes)) = (digits(1..3), digits(3..5)) else {
        return (0, "UTC".to_owned());
    };
    let offset = hours * 3600 + minutes * 60;
    if offset == 0 {
        return (0, "UTC".to_owned());
    }
    let sign = if zone.starts_with('-') { '-' } else { '+' };
    (if sign == '-' { -offset } else { offset }, format!("UTC{sign}{hours:02}:{minutes:02}"))
}

/// The user, by every address a commit of theirs can have: a squash merge made on GitHub has the
/// name and the address GitHub gives it, which is not always the one git is set to here.
fn authors(name: &str, email: &str, login: &str) -> Vec<String> {
    let mut authors: Vec<String> = Vec::new();
    if !email.is_empty() {
        authors.push(format!("<{email}>"));
    }
    if !name.is_empty() {
        authors.push(format!("{name} <"));
    }
    if !login.is_empty() {
        authors.push(format!("<{login}@users.noreply.github.com>"));
        authors.push(format!("+{login}@users.noreply.github.com>"));
    }
    authors
}

/// The checkouts that are another one's repository, with the directory that stands for both: the
/// one named like the repository, else the first.
fn projects(origins: &[(String, String)]) -> BTreeMap<String, String> {
    let mut by_repository: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (directory, origin) in origins.iter().filter(|(_, origin)| !origin.is_empty()) {
        let repository = full_name(origin).unwrap_or_else(|| origin.clone());
        by_repository.entry(repository).or_default().push(directory);
    }
    let mut of = BTreeMap::new();
    for (repository, directories) in by_repository {
        let name = repository.trim_end_matches(".git").rsplit('/').next().unwrap_or_default();
        let named = |directory: &&&str| directory.eq_ignore_ascii_case(name);
        let Some(main) = directories.iter().find(named).or(directories.first()).copied() else {
            continue;
        };
        for directory in directories.iter().filter(|directory| **directory != main) {
            of.insert((*directory).to_owned(), main.to_owned());
        }
    }
    of
}

/// Gathers everything the context files are written from.
pub(crate) fn facts(
    system: &dyn System,
    options: &Options,
    manifest: &devbox_core::config::DotfilesManifest,
) -> Facts {
    let now = system
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0));
    let (offset, zone) = clock(system);

    let git_config: BTreeMap<String, String> =
        // `--includes`: the user's settings are in the dotfiles' gitconfig, which ~/.gitconfig
        // includes, and git leaves includes out when it is told which file to read.
        git(system, &options.home, &["config", "--global", "--includes", "--list"])
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.to_lowercase(), value.to_owned()))
            .collect();
    let setting = |key: &str| git_config.get(key).cloned().unwrap_or_default();
    let (name, email) = (setting("user.name"), setting("user.email"));

    let names: Vec<String> = system
        .read_dir(&options.code_dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .filter(|name| system.exists(&options.code_dir.join(name).join(".git")))
        .collect();
    let since = now - HISTORY_DAYS * DAY;
    let origins: Vec<(String, String)> = in_parallel(&names, |name| {
        let dir = options.code_dir.join(name);
        (name.clone(), git(system, &dir, &["config", "--get", "remote.origin.url"]))
    });
    let (mut remotes, login) = github(system, &origins);
    let authors = authors(&name, &email, &login);
    let gathered = in_parallel(&names, |name| {
        let dir = options.code_dir.join(name);
        let mine = if authors.is_empty() {
            Vec::new()
        } else {
            commits(system, &dir, name, &authors, since)
        };
        (repo(system, &dir, name), mine)
    });
    let projects = projects(&origins);
    let (mut repos, mut commits, mut seen) = (Vec::new(), Vec::new(), BTreeSet::new());
    let mut others: BTreeMap<String, Vec<Repo>> = BTreeMap::new();
    for (mut repo, mine) in gathered {
        // A commit that is in two checkouts (a fork, a copy) is one commit.
        commits.extend(mine.into_iter().filter(|(hash, _)| seen.insert(hash.clone())).map(
            |(_, mut commit)| {
                if let Some(project) = projects.get(&commit.repo) {
                    project.clone_into(&mut commit.repo);
                }
                commit
            },
        ));
        if let Some(project) = projects.get(&repo.name) {
            others.entry(project.clone()).or_default().push(repo);
        } else {
            repo.remote = remotes.remove(&repo.name).unwrap_or_default();
            repos.push(repo);
        }
    }
    for repo in &mut repos {
        repo.others = others.remove(&repo.name).unwrap_or_default();
    }
    commits.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.subject.cmp(&b.subject)));

    let mut prompts = prompts(system, options, now);
    for prompt in &mut prompts {
        if let Some(project) = prompt.repo.as_ref().and_then(|repo| projects.get(repo)) {
            prompt.repo = Some(project.clone());
        }
    }
    let dotfile =
        |relative: Option<&str>, usual: &str| options.dotfiles.join(relative.unwrap_or(usual));
    let settings = text(
        system,
        &dotfile(manifest.code_server.settings.as_deref(), "code-server/settings.json"),
        1 << 20,
    );
    let extensions = text(
        system,
        &dotfile(manifest.code_server.extensions.as_deref(), "code-server/extensions.txt"),
        1 << 20,
    );
    Facts {
        now,
        offset,
        zone,
        name,
        email,
        git_config,
        repos,
        commits,
        prompts,
        machine: machine(system),
        settings: serde_json::from_str(&settings).unwrap_or(Value::Null),
        extensions: extensions
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{ci_of, full_name, idle_words, noise, projects, repo_of, track};
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn noise_is_not_a_prompt() {
        assert!(
            noise("")
                && noise("  <command-name>/clear</command-name>")
                && noise("Caveat: the messages below")
        );
        assert!(noise("[Request interrupted by user]"));
        assert!(!noise("fix the flaky test"));
    }

    #[test]
    fn a_greeting_or_a_trial_asked_for_no_work() {
        for text in [
            "hi",
            "Hello there!",
            "ok thanks",
            "yes, go on",
            "run sleep 60",
            "please run sleep 60 now",
        ] {
            assert!(idle_words(text), "{text}");
        }
        for text in [
            "Add dark mode",
            "fix the flaky test",
            "No, keep the old layout for now",
            "why does it sleep so early",
        ] {
            assert!(!idle_words(text), "{text}");
        }
    }

    #[test]
    fn addresses_at_github_name_a_repository() {
        for origin in [
            "https://github.com/Dev/Site.git",
            "git@github.com:dev/site.git",
            "ssh://git@github.com/dev/site",
            "https://github.com/dev/site/",
        ] {
            assert_eq!(full_name(origin).as_deref(), Some("dev/site"), "{origin}");
        }
        assert_eq!(full_name("/srv/git/site.git"), None);
        assert_eq!(full_name("https://github.com/dev"), None);
    }

    #[test]
    fn two_checkouts_of_a_repository_are_one_project() {
        let at = |directory: &str, origin: &str| (directory.to_owned(), origin.to_owned());
        let found = projects(&[
            at("engine", "git@github.com:dev/engine.git"),
            at("engine-apps", "https://github.com/dev/engine"),
            at("fork", "https://github.com/dev/other"),
            at("notes", ""),
            at("scratch", ""),
        ]);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), [at("engine-apps", "engine")]);
    }

    #[test]
    fn a_commit_passed_when_the_newest_run_of_each_workflow_did() {
        let run = |name: &str, status: &str, conclusion: Option<&str>| json!({"name": name, "status": status, "conclusion": conclusion});
        let failed = run("CI", "completed", Some("failure"));
        let passed = run("CI", "completed", Some("success"));
        let running = run("Other", "in_progress", None);
        assert_eq!(ci_of(&[]), "");
        assert_eq!(ci_of(&[&passed, &failed]), "passed");
        assert_eq!(ci_of(&[&failed, &passed]), "failed");
        assert_eq!(ci_of(&[&running, &passed]), "running");
        assert_eq!(ci_of(&[&running, &failed]), "failed");
    }

    #[test]
    fn working_directories_belong_to_repositories() {
        let code = Path::new("/home/dev/code");
        assert_eq!(repo_of(code, "/home/dev/code/site/src").as_deref(), Some("site"));
        assert_eq!(repo_of(code, "/home/dev/code/site").as_deref(), Some("site"));
        assert_eq!(repo_of(code, "/home/dev/code"), None);
        assert_eq!(repo_of(code, "/home/dev"), None);
        assert_eq!(repo_of(code, "/tmp/x"), None);
    }

    #[test]
    fn tracking_is_read_as_numbers() {
        assert_eq!(track("ahead 2, behind 3"), (2, 3));
        assert_eq!(track("behind 1"), (0, 1));
        assert_eq!(track(""), (0, 0));
        assert_eq!(track("gone"), (0, 0));
    }
}
