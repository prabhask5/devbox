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

/// The `devbox` program as it is built from this tree, built once for the tests that must go
/// through the real program and not through `run_on`: its standard input, a real terminal
/// (6Q of QA pass 6: `run` gave no command but one its standard input, and every test called
/// the function below it).
///
/// # Panics
///
/// When cargo cannot build it.
#[must_use]
pub fn binary() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
            let built = std::process::Command::new(cargo)
                .args(["build", "--locked", "--quiet", "-p", "devbox-cli", "--bin", "devbox"])
                .current_dir(repo("."))
                .status()
                .expect("cargo runs");
            assert!(built.success(), "cargo build -p devbox-cli --bin devbox failed");
            // The build above is the `dev` profile's, whichever profile the tests are.
            let dir = std::env::var_os("CARGO_TARGET_DIR")
                .map_or_else(|| repo("target"), PathBuf::from)
                .join("debug");
            let program = dir.join("devbox");
            assert!(program.exists(), "{} was not built", program.display());
            program
        })
        .clone()
}

/// Starts `command`, a script a test has just written. Another test's thread that forks at that
/// moment holds the script open for writing for an instant, and starting it then is refused as
/// "Text file busy": it is started again.
///
/// # Panics
///
/// When it cannot be started.
pub fn started(command: &mut std::process::Command) -> std::process::Child {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Ok(child) => return child,
            Err(err) if tries < 50 && err.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(err) => panic!("{command:?}: {err}"),
        }
    }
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
