//! Helpers shared by the tests of the devbox Rust crates: access to the repository's fixtures,
//! a sandbox to run `devbox sync` and `devbox context` in, and servers in memory for `devbox up`.

pub mod github;
pub mod hosts;
pub mod sandbox;

use std::path::{Path, PathBuf};

/// A path inside the repository.
#[must_use]
pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// The text of a file inside the repository.
///
/// # Panics
///
/// When the file cannot be read.
#[must_use]
pub fn read(path: &str) -> String {
    let path = repo(path);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// The names of the files in a directory of the repository that end in `suffix`, without it,
/// sorted.
///
/// # Panics
///
/// When the directory cannot be read.
#[must_use]
pub fn list(dir: &str, suffix: &str) -> Vec<String> {
    let entries = std::fs::read_dir(repo(dir)).unwrap_or_else(|err| panic!("{dir}: {err}"));
    let mut names: Vec<String> = entries
        .filter_map(|entry| {
            entry.ok()?.file_name().to_str()?.strip_suffix(suffix).map(str::to_owned)
        })
        .collect();
    names.sort();
    names
}

/// Every file under a directory of the repository, its subdirectories' too, sorted.
///
/// # Panics
///
/// When a directory cannot be read.
#[must_use]
pub fn files_under(dir: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut todo = vec![repo(dir)];
    while let Some(dir) = todo.pop() {
        let entries =
            std::fs::read_dir(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display()));
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                todo.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}
