//! How a repository is worked on: how to check it, how to start it, and which of the devbox's
//! skills looks at it. It opens a repository's file in the context, and an agent's session that
//! starts there is told the same ([`toolbox`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use devbox_core::system::System;
use serde_json::Value;

/// Scripts of `package.json` that start something, in the order they are needed.
const STARTS: [&str; 5] = ["stack:up", "db:up", "dev", "start", "preview"];
const COMPOSE: [&str; 6] = [
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
    "dev/compose.yml",
    "deploy/compose.yml",
];
const WEB: [&str; 9] =
    ["svelte", "@sveltejs/kit", "next", "react", "preact", "vue", "nuxt", "astro", "solid-js"];
const MOBILE: [&str; 2] = ["expo", "react-native"];
const SERVER: [&str; 3] = ["express", "fastify", "hono"];

fn text(system: &dyn System, path: &Path) -> String {
    let bytes = system.read(path).unwrap_or_default();
    String::from_utf8_lossy(&bytes[..bytes.len().min(1 << 20)]).into_owned()
}

/// The repository's `package.json` files: its own, and those of its apps and packages.
fn packages(system: &dyn System, dir: &Path) -> Vec<Value> {
    let mut folders: Vec<PathBuf> = vec![dir.to_owned()];
    for parent in ["apps", "packages", "web"] {
        let parent = dir.join(parent);
        folders.push(parent.clone());
        let inside = system.read_dir(&parent).unwrap_or_default();
        folders.extend(inside.iter().map(|name| parent.join(name)));
    }
    folders
        .iter()
        .filter_map(|folder| serde_json::from_str(&text(system, &folder.join("package.json"))).ok())
        .collect()
}

/// The package manager a lockfile names.
pub(crate) fn manager(system: &dyn System, dir: &Path) -> &'static str {
    let has = |file: &str| system.exists(&dir.join(file));
    if has("pnpm-lock.yaml") {
        "pnpm"
    } else if has("bun.lockb") || has("bun.lock") {
        "bun"
    } else if has("yarn.lock") {
        "yarn"
    } else {
        "npm"
    }
}

/// Whether the repository's CI is the shared pipeline, whose command is `standards`.
fn on_standards(system: &dyn System, dir: &Path) -> bool {
    text(system, &dir.join(".github/workflows/ci.yml"))
        .contains("/standards/.github/workflows/standards.yml@")
}

fn check(system: &dyn System, dir: &Path, package: &Value) -> Option<String> {
    let has = |file: &str| system.exists(&dir.join(file));
    if on_standards(system, dir) {
        return Some("`standards check` before a push, `standards wait` after it".to_owned());
    }
    if package["scripts"]["test"].is_string() {
        return Some(format!("`{} test`", manager(system, dir)));
    }
    if text(system, &dir.join("Makefile")).lines().any(|line| line.starts_with("test:")) {
        return Some("`make test`".to_owned());
    }
    [("Cargo.toml", "cargo test"), ("go.mod", "go test ./..."), ("pyproject.toml", "pytest")]
        .into_iter()
        .find(|(manifest, _)| has(manifest))
        .map(|(_, command)| format!("`{command}`"))
}

fn start(system: &dyn System, dir: &Path, package: &Value) -> Option<String> {
    let manager = manager(system, dir);
    let mut starts: Vec<String> = STARTS
        .into_iter()
        .filter(|name| package["scripts"][*name].is_string())
        .map(|name| match (manager, name) {
            ("npm", "start") => "`npm start`".to_owned(),
            ("npm" | "bun", _) => format!("`{manager} run {name}`"),
            _ => format!("`{manager} {name}`"),
        })
        .collect();
    let compose = COMPOSE.into_iter().find(|file| system.exists(&dir.join(file)));
    if starts.is_empty()
        && let Some(file) = compose
    {
        let which = if file.contains('/') { format!("-f {file} ") } else { String::new() };
        starts.push(format!("`docker compose {which}up`"));
    }
    (!starts.is_empty()).then(|| starts.join(", then "))
}

/// The skills that fit, by what the repository makes: `devbox agents` installs them.
fn look(system: &dyn System, dir: &Path, packages: &[Value]) -> Option<String> {
    let has = |file: &str| system.exists(&dir.join(file));
    let mut uses: BTreeSet<String> = BTreeSet::new();
    for package in packages {
        for kind in ["dependencies", "devDependencies"] {
            uses.extend(package[kind].as_object().into_iter().flat_map(|all| all.keys().cloned()));
        }
    }
    let any = |names: &[&str]| names.iter().any(|name| uses.contains(*name));
    let crates = system.read_dir(&dir.join("crates")).unwrap_or_default();
    let program = has("src/main.rs")
        || has("cmd")
        || crates.iter().any(|name| has(&format!("crates/{name}/src/main.rs")))
        || packages.iter().any(|package| !package["bin"].is_null());
    let mut skills = Vec::new();
    if COMPOSE.iter().any(|file| has(file)) || uses.contains("@supabase/supabase-js") {
        skills.push("dev-stack");
    }
    if any(&WEB) {
        skills.push("qa-web");
    }
    if any(&MOBILE) {
        skills.push("qa-mobile");
    }
    if any(&SERVER) || (has("go.mod") && has("Dockerfile")) {
        skills.push("qa-backend");
    }
    if program {
        skills.push("qa-cli");
    }
    let named: Vec<String> = skills.iter().map(|skill| format!("`{skill}`")).collect();
    (!named.is_empty()).then(|| named.join(", "))
}

/// What there is to say about working on the repository in `dir`: a label and what to run.
pub(crate) fn work(system: &dyn System, dir: &Path) -> Vec<(&'static str, String)> {
    let packages = packages(system, dir);
    let own = serde_json::from_str(&text(system, &dir.join("package.json"))).unwrap_or(Value::Null);
    [
        ("Check it", check(system, dir, &own)),
        ("Start it", start(system, dir, &own)),
        ("Look at it with the skill", look(system, dir, &packages)),
    ]
    .into_iter()
    .filter_map(|(label, what)| Some((label, what?)))
    .collect()
}

/// What an agent's session that starts in `cwd` is told: how this repository is worked on, and
/// where the context has more about it. Nothing outside a repository, or when nothing is known.
#[must_use]
pub fn toolbox(system: &dyn System, options: &crate::Options, cwd: &Path) -> Option<String> {
    let root = cwd.ancestors().find(|dir| system.exists(&dir.join(".git")))?;
    let mut lines: Vec<String> =
        work(system, root).into_iter().map(|(label, what)| format!("- {label}: {what}")).collect();
    if lines.is_empty() {
        return None;
    }
    let name = root.file_name()?.to_string_lossy().into_owned();
    if let Ok((manifest, _)) = crate::manifest(system, options) {
        let file =
            crate::context_dir(system, options, &manifest).join(format!("projects/{name}.md"));
        if system.exists(&file) {
            lines.push(format!(
                "- More about it, with its CI and pull requests: `{}`",
                file.display()
            ));
        }
    }
    Some(format!("Working on {name}:\n{}\n", lines.join("\n")))
}
