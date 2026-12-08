//! What the VM does with the owner's dotfiles after they changed, without `devbox up`.

use std::path::Path;

use crate::system::{System, is_dir};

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
