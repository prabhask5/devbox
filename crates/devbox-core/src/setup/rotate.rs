//! Changing the password that wakes the VM: `devbox password wake`. The secret cookies are
//! signed with changes with it, so every device that was signed in has to sign in again.

use super::{Paths, SecretString, SetupError, fail, read, secret};
use crate::password;
use crate::system::System;

/// `text` with the value of each `key = …` line replaced.
fn replaced(text: &str, values: &[(&str, String)]) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let key = line.split('=').next().unwrap_or_default().trim();
        let line = match values.iter().find(|(wanted, _)| *wanted == key) {
            Some((_, value)) => format!("{key} = {value}"),
            None => line.to_owned(),
        };
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn hashed(system: &dyn System, new: &str) -> Result<String, SetupError> {
    match password::hash(system, new) {
        Ok(hash) => Ok(format!("'{hash}'")),
        Err(error) => fail(format!("the password could not be hashed: {error}")),
    }
}

/// Which password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PasswordKind {
    /// The password that wakes the VM.
    Wake,
}

/// What `devbox password` was asked for.
#[derive(Clone, Debug)]
pub struct PasswordOptions {
    /// Where devbox keeps its files on this host.
    pub paths: Paths,
    /// Which password to change.
    pub kind: PasswordKind,
    /// The new password.
    pub new: SecretString,
}

/// That a password was changed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PasswordReport {
    /// The version of this report's shape.
    pub v: u32,
    /// Which password was changed.
    pub changed: PasswordKind,
}

/// `devbox password`: sets a password. Every device that was signed in with the old one has
/// to sign in again.
///
/// # Errors
///
/// When the host is not set up or the password is empty.
pub fn password(
    system: &dyn System,
    options: &PasswordOptions,
) -> Result<PasswordReport, SetupError> {
    let new = options.new.expose();
    if new.is_empty() {
        return fail("the new password must not be empty.");
    }
    match options.kind {
        PasswordKind::Wake => wake(system, &options.paths, new)?,
    }
    Ok(PasswordReport { v: 1, changed: options.kind })
}

/// Sets the password that wakes the VM. The gateway reads the file again by itself.
fn wake(system: &dyn System, paths: &Paths, new: &str) -> Result<(), SetupError> {
    let path = paths.secrets();
    let Some(text) = read(system, &path) else {
        return fail(format!("{} is missing: run `devbox up` first.", path.display()));
    };
    let values = [
        ("wake_password_hash", hashed(system, new)?),
        ("cookie_secret", format!("\"{}\"", secret(system)?)),
    ];
    system
        .write(&path, replaced(&text, &values).as_bytes(), 0o600)
        .map_err(|err| SetupError(format!("{}: {err}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::replaced;

    #[test]
    fn only_the_named_values_change() {
        let before = "# secrets\nversion = 1\nwake_password_hash = 'old'\ncookie_secret = \"old\"\nkept = 1\n";
        let after = replaced(
            before,
            &[
                ("wake_password_hash", "'new'".to_owned()),
                ("cookie_secret", "\"fresh\"".to_owned()),
            ],
        );
        assert_eq!(
            after,
            "# secrets\nversion = 1\nwake_password_hash = 'new'\ncookie_secret = \"fresh\"\nkept = 1\n"
        );
    }
}
