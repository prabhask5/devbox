//! Repository sync behind `devbox sync`: clones and updates every repository without ever
//! destroying local work.
//!
//! After a sync each repository is either updated with every local change kept (commits, staged
//! and unstaged changes, untracked files) or exactly as it was, and reported. [`sync`] is the
//! whole of it; what it does to the machine goes through a [`System`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::UNIX_EPOCH;

use devbox_core::config;
use devbox_core::config::DotfilesSync;
use devbox_core::system::System;
use devbox_core::time::rfc3339;

mod git;
mod github;
mod mirror;
mod repo;

pub use mirror::{DotfilesLock, KEPT};
pub use repo::GONE;
mod text;

/// Repositories fetched at the same time.
const FETCHES: usize = 8;

/// Said of a repository that is too big to fetch whole.
const OWN_ONLY: &str =
    "; too big to fetch in a minute, so only the branches you have here are kept current";

/// Where a sync works.
#[derive(Clone, Debug)]
pub struct Options {
    /// The user's home directory: `dotfiles/devbox.toml` and `.ssh/known_hosts` are read there.
    pub home: PathBuf,
    /// The directory whose subdirectories are the repositories.
    pub code_dir: PathBuf,
    /// Where `sync.log` is kept.
    pub state_dir: PathBuf,
    /// Sync only the repository with this directory name, and clone nothing.
    pub only: Option<String>,
    /// The GitHub API to list repositories from.
    pub github_api: String,
}

impl Options {
    /// The usual places under `home`, overridden by what the environment says:
    /// `DEVBOX_CODE_DIR`, `DEVBOX_STATE_DIR` (else `XDG_STATE_HOME/devbox`) and
    /// `DEVBOX_GITHUB_API`.
    #[must_use]
    pub fn from_env(system: &dyn System) -> Self {
        let set = |name: &str| system.env(name).filter(|value| !value.is_empty());
        let home = PathBuf::from(set("HOME").unwrap_or_else(|| "/".to_owned()));
        let state = set("XDG_STATE_HOME").map_or_else(|| home.join(".local/state"), PathBuf::from);
        Self {
            code_dir: set("DEVBOX_CODE_DIR").map_or_else(|| home.join("code"), PathBuf::from),
            state_dir: set("DEVBOX_STATE_DIR").map_or_else(|| state.join("devbox"), PathBuf::from),
            only: None,
            github_api: devbox_core::github::api(system),
            home,
        }
    }
}

/// The outcome of syncing one repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SyncStatus {
    /// Nothing to do.
    Current,
    /// Upstream commits were brought in.
    Updated,
    /// It was new on GitHub and is cloned now.
    Cloned,
    /// Bringing in upstream would have conflicted: it is exactly as it was.
    Conflict,
    /// It is in a state sync leaves alone (detached, no upstream, mid-rebase).
    Skipped,
    /// Something failed; it is exactly as it was.
    Error,
}

impl SyncStatus {
    /// The name `devbox sync --json` reports it by.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Updated => "updated",
            Self::Cloned => "cloned",
            Self::Conflict => "conflict",
            Self::Skipped => "skipped",
            Self::Error => "error",
        }
    }

    /// The status `devbox sync --json` reports by this name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Current, Self::Updated, Self::Cloned, Self::Conflict, Self::Skipped, Self::Error]
            .into_iter()
            .find(|status| status.as_str() == name)
    }
}

impl std::fmt::Display for SyncStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What became of one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoResult {
    /// Its directory name.
    pub name: String,
    /// The outcome.
    pub status: SyncStatus,
    /// One line for the user.
    pub detail: String,
}

impl RepoResult {
    /// How many commits came with it, which its line says ("pulled 3 commits").
    #[must_use]
    pub fn commits(&self) -> usize {
        let count = |after: &str| after.split(' ').next().and_then(|n| n.parse().ok());
        self.detail.split("pulled ").nth(1).and_then(count).unwrap_or(0)
    }
}

/// A step of a sync, reported as it happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The sync starts.
    Start {
        /// Repositories on this machine.
        local: usize,
        /// Repositories that will be cloned.
        new: usize,
    },
    /// Work on a repository begins. Several are under way at once.
    Begin(String),
    /// A repository is done.
    Repo(RepoResult),
    /// The sync is over.
    Done,
}

/// How far a sync is, from its events: repositories done of the total. Only the repositories
/// count: what GitHub said of its list is a result too, and counting it would make "20 of 19".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Repositories done.
    pub done: usize,
    /// Repositories this sync works on, `~/dotfiles` included.
    pub total: usize,
    begun: Vec<String>,
}

impl Tally {
    /// Takes in one event; true when the count changed.
    pub fn see(&mut self, event: &Event) -> bool {
        match event {
            Event::Start { local, new } => {
                *self = Self { done: 0, total: local + new, begun: Vec::new() };
                true
            }
            Event::Begin(name) => {
                self.begun.push(name.clone());
                false
            }
            Event::Repo(result) if self.begun.contains(&result.name) => {
                self.begun.retain(|name| *name != result.name);
                self.done += 1;
                true
            }
            Event::Repo(_) | Event::Done => false,
        }
    }
}

/// Why a sync could not run at all.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A directory or the log could not be created or read.
    #[error("{path}: {source}")]
    Io {
        /// What was being accessed.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// `only` names a repository that is not in the code directory.
    #[error("no repository named {name} in {code_dir}")]
    NoSuchRepo {
        /// The name asked for.
        name: String,
        /// Where it was looked for.
        code_dir: PathBuf,
    },
}

/// What a sync found on GitHub: repositories to clone and the token to clone them with, or why
/// it could not look.
struct Missing {
    remotes: Vec<github::Remote>,
    token: String,
    problem: Option<RepoResult>,
    /// Every repository the listing named, before those already here are left out.
    listed: Vec<String>,
    /// Why GitHub's list could not be had: then no repository is called gone.
    unchecked: Option<String>,
}

/// How a result begins when a checkout's branch is gone from GitHub with work that is not in the
/// default branch; the branch's name follows, then [`GONE_BRANCH_ENDS`].
pub(crate) const GONE_BRANCH_BEGINS: &str = "the branch ";
/// How such a result ends, after the branch's name.
pub(crate) const GONE_BRANCH_ENDS: &str =
    " is gone from GitHub and its work is not in the default branch: left on it, with its commits";

/// Below this many requests left, a sync does not ask GitHub for the list: what is left is for
/// the user's and agents' own work.
pub(crate) const KEEP_REQUESTS: u64 = 200;

/// Where the allowance GitHub last said was left is kept, for `devbox status`.
pub(crate) const RATE_FILE: &str = "github-rate.json";

/// The allowance GitHub last said was left, as a sync kept it; `None` before the first.
#[must_use]
pub fn rate_limit(
    system: &dyn System,
    state_dir: &std::path::Path,
) -> Option<devbox_core::github::RateLimit> {
    let bytes = system.read(&state_dir.join(RATE_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn keep_rate(
    system: &dyn System,
    state_dir: &std::path::Path,
    rate: Option<devbox_core::github::RateLimit>,
) {
    if let Some(rate) = rate {
        let text = serde_json::to_string(&rate).unwrap_or_default() + "\n";
        let _ = system.write(&state_dir.join(RATE_FILE), text.as_bytes(), 0o644);
    }
}

/// The `[sync]` rules of the dotfiles manifest; the defaults without one.
fn rules(system: &dyn System, options: &Options) -> Result<DotfilesSync, String> {
    let path = options.home.join("dotfiles/devbox.toml");
    let text = match system.read(&path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => "version = 1\n".to_owned(),
    };
    match config::dotfiles_manifest("devbox.toml", &text) {
        Ok(manifest) => Ok(manifest.value.sync),
        Err(error) => Err(text::one_line(&error.to_string(), 200)),
    }
}

/// The dotfiles' manifest as it is now; the defaults when there is none or it cannot be read.
fn manifest(system: &dyn System, dotfiles: &std::path::Path) -> Option<config::DotfilesManifest> {
    let text = system
        .read(&dotfiles.join("devbox.toml"))
        .map_or_else(|_| "version = 1\n".to_owned(), |b| String::from_utf8_lossy(&b).into_owned());
    config::dotfiles_manifest("devbox.toml", &text)
        .or_else(|_| config::dotfiles_manifest("devbox.toml", "version = 1\n"))
        .map(|parsed| parsed.value)
        .ok()
}

/// Makes `~/dotfiles` the default branch of its repository on GitHub alone, as a sync does
/// (`devbox dotfiles pull`, which `devbox up` runs in the VM before it applies them): fetched,
/// and what is not on GitHub kept in a backup ref and an archive before the checkout becomes the
/// default branch and nothing else. Nothing else of a sync happens. `None` without a checkout.
#[must_use]
pub fn pull_dotfiles(system: &dyn System, options: &Options) -> Option<RepoResult> {
    let dotfiles = options.home.join("dotfiles");
    if !system.exists(&dotfiles.join(".git")) {
        return None;
    }
    let since = system.now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let now = i64::try_from(since).unwrap_or(0);
    let fetched = repo::fetch(system, &dotfiles, now);
    let _lock = DotfilesLock::take(system, &options.state_dir);
    Some(mirror::dotfiles(
        system,
        &dotfiles,
        "~/dotfiles",
        fetched.error.as_deref(),
        (now, &options.state_dir),
    ))
}

/// Looks on GitHub for repositories that are not in the code directory. Without a token there
/// is nothing to look with, which is not a problem; a manifest that cannot be read or a GitHub
/// that does not answer is one, and nothing is cloned then.
fn missing(system: &dyn System, options: &Options, have: &[String]) -> Missing {
    let mut found = Missing {
        remotes: Vec::new(),
        token: String::new(),
        problem: None,
        listed: Vec::new(),
        unchecked: None,
    };
    let Some(token) = devbox_core::github::token(system) else { return found };
    let api = options.github_api.as_str();
    let problem = |name: &str, detail: String| {
        Some(RepoResult { name: name.to_owned(), status: SyncStatus::Error, detail })
    };
    let rules = match rules(system, options) {
        Ok(rules) => rules,
        Err(why) => {
            found.problem = problem("dotfiles", format!("{why}; nothing was cloned"));
            return found;
        }
    };
    // What is left of the allowance, which asking does not use: agents polling CI share it.
    let left = devbox_core::github::rate_limit(system, api, &token);
    keep_rate(system, &options.state_dir, left);
    if let Some(left) = left.filter(|left| left.remaining < KEEP_REQUESTS) {
        let (detail, why) = if left.remaining == 0 {
            let why = format!(
                "couldn't check: {}",
                left.sentence(&devbox_core::zone::Zone::load(system))
            );
            (why.clone(), why)
        } else {
            let why = left.sentence(&devbox_core::zone::Zone::load(system));
            (format!("not looked at: {why}; new repositories are looked for again after that"), why)
        };
        found.problem =
            Some(RepoResult { name: "github".to_owned(), status: SyncStatus::Skipped, detail });
        found.unchecked = Some(why);
        found.token = token;
        return found;
    }
    match github::list(system, (api, &token), &rules, &options.state_dir) {
        Ok(listed) => {
            keep_rate(system, &options.state_dir, listed.rate);
            found.listed = listed.remotes.iter().map(|remote| remote.name.clone()).collect();
            found.remotes = listed
                .remotes
                .into_iter()
                .filter(|remote| {
                    // Anything already there with that name stays as it is, a repository or not.
                    !have.iter().any(|name| name.eq_ignore_ascii_case(&remote.name))
                })
                .collect();
        }
        Err(why) => {
            // A refusal is said with its reason: an allowance used up is not a missing key.
            let left = devbox_core::github::rate_limit(system, api, &token);
            keep_rate(system, &options.state_dir, left);
            let why = match left {
                Some(left) if left.remaining == 0 => format!(
                    "couldn't check: {}",
                    left.sentence(&devbox_core::zone::Zone::load(system))
                ),
                _ => format!("couldn't list your repositories: {why}"),
            };
            found.problem = problem("github", why.clone());
            found.unchecked = Some(why);
        }
    }
    // Agents change the dotfiles in a clone of their own under the code directory, through a
    // pull request, never in `~/dotfiles`: the dotfiles' repository is cloned there even when the
    // rules leave it out or someone else owns it.
    if found.problem.is_none()
        && let Some(remote) = github::of_checkout(system, &options.home.join("dotfiles"))
        && !have
            .iter()
            .chain(found.remotes.iter().map(|r| &r.name))
            .any(|name| name.eq_ignore_ascii_case(&remote.name))
    {
        found.remotes.push(remote);
    }
    found.token = token;
    found
}

/// What a worker does by itself, one of several at once: what needs the network, and changes nothing the
/// user works on.
enum Work<'a> {
    /// Clones the repository into its directory.
    Clone(&'a github::Remote, PathBuf),
    /// Fetches the repository of this target.
    Fetch(usize),
}

/// What a worker says of a piece of work, which it names by its place.
enum Word {
    Begun(usize),
    Cloned(usize, Result<(), String>),
    Fetched(usize, repo::Fetched),
}

/// A repository whose fetch said "not found", when that is not to be believed: "Not found" is
/// GitHub's answer for a repository it will not show this key too, so it is gone only when
/// GitHub's own list could be had and does not name it.
fn doubted(found: &Missing, name: &str, fetch_error: Option<&str>) -> Option<RepoResult> {
    let error = fetch_error.filter(|error| repo::gone(error))?;
    let listed = name.trim_start_matches("~/");
    let on_github = found.listed.iter().any(|known| known.eq_ignore_ascii_case(listed));
    let (status, detail) = match (&found.unchecked, on_github) {
        (Some(why), _) => (
            SyncStatus::Skipped,
            format!(
                "not fetched, and whether it is still on GitHub is not known ({why}): left as it is"
            ),
        ),
        (None, true) => (
            SyncStatus::Error,
            format!("GitHub lists it, but fetching it said it is not there: {error}"),
        ),
        (None, false) => return None,
    };
    Some(RepoResult { name: name.to_owned(), status, detail })
}

/// Syncs the code directory: clones what is missing, fetches everything, and updates every
/// repository, and the dotfiles in `~/dotfiles`, or leaves it exactly as it was. `report` is told each step as it happens; the
/// results are also appended to `sync.log` in the state directory.
///
/// # Errors
///
/// When the directories or the log cannot be used, or `only` names no repository. A repository
/// that could not be synced is not an error: it is in the results.
pub fn sync(
    system: &dyn System,
    options: &Options,
    report: &mut dyn FnMut(&Event),
) -> Result<Vec<RepoResult>, Error> {
    sync_steps(system, options, &mut |step| {
        if let Step::Event(event) = step {
            report(event);
        }
    })
}

/// What [`sync_steps`] tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Step {
    /// The repositories of this sync, in their order; told once, before it starts.
    Names(Vec<String>),
    /// What [`sync`] reports.
    Event(Event),
}

/// [`sync`], which also says beforehand which repositories it works on.
///
/// # Errors
///
/// As [`sync`].
#[allow(clippy::too_many_lines)] // one sync, in the order it happens
pub fn sync_steps(
    system: &dyn System,
    options: &Options,
    say: &mut dyn FnMut(&Step),
) -> Result<Vec<RepoResult>, Error> {
    let io = |path: &PathBuf| {
        let path = path.clone();
        move |source| Error::Io { path, source }
    };
    system.create_dir_all(&options.code_dir, 0o755).map_err(io(&options.code_dir))?;
    system.create_dir_all(&options.state_dir, 0o755).map_err(io(&options.state_dir))?;
    let log_path = options.state_dir.join("sync.log");
    let now = || {
        let since = system.now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        i64::try_from(since).unwrap_or(0)
    };
    let log = |line: &str| {
        let line = format!("{} {line}\n", rfc3339(now()));
        system.append(&log_path, line.as_bytes(), 0o644).map_err(io(&log_path))
    };

    let have = system.read_dir(&options.code_dir).map_err(io(&options.code_dir))?;
    let mut repos: Vec<String> = have
        .iter()
        .filter(|name| !name.starts_with('.'))
        .filter(|name| devbox_core::system::is_dir(system, &options.code_dir.join(name)))
        .filter(|name| system.exists(&options.code_dir.join(name).join(".git")))
        .cloned()
        .collect();
    let found = if let Some(only) = &options.only {
        if !repos.contains(only) {
            return Err(Error::NoSuchRepo {
                name: only.clone(),
                code_dir: options.code_dir.clone(),
            });
        }
        repos.retain(|name| name == only);
        Missing {
            remotes: Vec::new(),
            token: String::new(),
            problem: None,
            listed: Vec::new(),
            unchecked: None,
        }
    } else {
        missing(system, options, &have)
    };

    // The repositories, and the dotfiles agents and shells read live from `~/dotfiles`.
    let mut targets: Vec<(String, PathBuf)> =
        repos.into_iter().map(|name| (name.clone(), options.code_dir.join(name))).collect();
    let dotfiles = options.home.join("dotfiles");
    let with_dotfiles = options.only.is_none() && system.exists(&dotfiles.join(".git"));
    if with_dotfiles {
        targets.push(("~/dotfiles".to_owned(), dotfiles.clone()));
    }

    let names: Vec<String> = (found.remotes.iter().map(|remote| remote.name.clone()))
        .chain(targets.iter().map(|(name, _)| name.clone()))
        .collect();
    say(&Step::Names(names.clone()));
    let mut report = |event: &Event| say(&Step::Event(event.clone()));
    let mut results = Vec::new();
    report(&Event::Start { local: targets.len(), new: found.remotes.len() });
    log(&format!("--- sync start ({} local, {} new)", targets.len(), found.remotes.len()))?;
    let mut finish = |result: RepoResult, report: &mut dyn FnMut(&Event)| {
        let logged = log(&format!("{} {} {}", result.name, result.status, result.detail));
        report(&Event::Repo(result.clone()));
        results.push(result);
        logged
    };
    if let Some(problem) = found.problem.clone() {
        finish(problem, &mut report)?;
    }

    // Each repository goes its own way, so that none waits for a slow one: the network's part of
    // several at once, and what changes a checkout here, one by one, as each is fetched. A worktree
    // shares its repository with the main checkout: it is fetched once, for both, since two
    // fetches of one repository at the same time make one of them fail.
    let shared = repo::shared_repositories(system, &targets);
    let missing_here = found.remotes.iter().map(|r| Work::Clone(r, options.code_dir.join(&r.name)));
    let there = (0..targets.len()).filter(|i| shared[*i] == *i).map(Work::Fetch);
    let work: Vec<Work> = missing_here.chain(there).collect();
    let next = AtomicUsize::new(0);
    let (tell, words) = mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..FETCHES.min(system.at_once()).min(work.len()) {
            let (tell, work, next, targets, found) = (tell.clone(), &work, &next, &targets, &found);
            scope.spawn(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(one) = work.get(index) else { break };
                    // Nobody hears any more: the sync was given up.
                    if tell.send(Word::Begun(index)).is_err() {
                        break;
                    }
                    let outcome = match one {
                        Work::Clone(remote, dir) => Word::Cloned(
                            index,
                            github::clone(system, &options.home, remote, &found.token, dir),
                        ),
                        Work::Fetch(target) => {
                            Word::Fetched(index, repo::fetch(system, &targets[*target].1, now()))
                        }
                    };
                    if tell.send(outcome).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tell);
        for word in words {
            match word {
                Word::Begun(index) => match &work[index] {
                    Work::Clone(remote, _) => report(&Event::Begin(remote.name.clone())),
                    Work::Fetch(first) => {
                        for at in (0..targets.len()).filter(|at| shared[*at] == *first) {
                            report(&Event::Begin(targets[at].0.clone()));
                        }
                    }
                },
                Word::Cloned(index, cloned) => {
                    let Work::Clone(remote, _) = &work[index] else { continue };
                    let (status, detail) = match cloned {
                        Ok(()) => (SyncStatus::Cloned, "new on GitHub".to_owned()),
                        Err(why) => (SyncStatus::Error, format!("clone failed: {why}")),
                    };
                    let name = remote.name.clone();
                    finish(RepoResult { name, status, detail }, &mut report)?;
                }
                Word::Fetched(index, fetched) => {
                    let Work::Fetch(first) = &work[index] else { continue };
                    for at in (0..targets.len()).filter(|at| shared[*at] == *first) {
                        let (name, dir) = &targets[at];
                        let error = fetched.error.as_deref();
                        let mut done = if let Some(doubt) = doubted(&found, name, error) {
                            doubt
                        } else if *dir == dotfiles {
                            let at = (now(), options.state_dir.as_path());
                            let _lock = DotfilesLock::take(system, &options.state_dir);
                            mirror::dotfiles(system, dir, name, error, at)
                        } else {
                            repo::update(system, dir, name, error, now())
                        };
                        if fetched.own {
                            done.detail.push_str(OWN_ONLY);
                        }
                        finish(done, &mut report)?;
                    }
                }
            }
        }
        Ok::<(), Error>(())
    })?;
    // They came as they were done; what is kept and returned has them in their order.
    let place = |result: &RepoResult| names.iter().position(|name| *name == result.name);
    results.sort_by_key(|result| place(result).map_or(0, |at| at + 1));
    // At every sync of everything, with a dotfiles checkout or without one: a VM without
    // one has devbox's own hooks put right too, wherever an entry is not as it is wanted.
    if options.only.is_none()
        && let Some(manifest) = manifest(system, &dotfiles)
    {
        // What the agents read and run comes from the dotfiles as they are now: the kits, fetched
        // again, the tools and settings the manifest asks for, and the user's instructions,
        // skills and hooks with devbox's own (devbox_core::dotfiles::apply).
        let apply = devbox_core::dotfiles::Apply {
            home: &options.home,
            dotfiles: &dotfiles,
            manifest: &manifest,
            fetch: true,
        };
        let applied = devbox_core::dotfiles::apply(system, &apply);
        // A hook put right is a change, kept for `devbox log`.
        if !applied.agents.righted.is_empty() {
            let _ = system.create_dir_all(&options.state_dir, 0o755);
            let _ = devbox_core::kept::keep(
                system,
                &options.state_dir.join(devbox_core::kept::FILE),
                &applied.agents.righted,
            );
        }
    }
    report(&Event::Done);
    log("--- sync done")?;
    Ok(results)
}
