//! Asking the GitHub API, with `curl` run through [`System`]: no TLS is linked into devbox, and
//! the token never appears on a command line.

use std::time::Duration;

use crate::system::{Command, System};

/// The token to talk to GitHub with: `GITHUB_TOKEN` or `GH_TOKEN`, else the one `devbox up`
/// stored on a host (`/etc/devbox/github-token`), else what `gh auth token` prints. `None` when
/// there is none, which is not an error: GitHub is then not asked.
pub fn token(system: &dyn System) -> Option<String> {
    for name in ["GITHUB_TOKEN", "GH_TOKEN"] {
        if let Some(value) = system.env(name).filter(|value| !value.trim().is_empty()) {
            return Some(value.trim().to_owned());
        }
    }
    let stored = crate::setup::Paths::from_env(system).github_token();
    if let Some(value) = system
        .read(&stored)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .filter(|value| !value.is_empty())
    {
        return Some(value);
    }
    let output = system.run(&Command::new("gh", ["auth", "token"])).ok()?;
    Some(output.text()).filter(|token| output.success() && !token.is_empty())
}

/// The API to ask: `DEVBOX_GITHUB_API`, else GitHub's own.
pub fn api(system: &dyn System) -> String {
    system
        .env("DEVBOX_GITHUB_API")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_owned())
}

/// What an agent needs of a classic token to work through pull requests: the scope, and the wider
/// ones that include it. Without `workflow`, GitHub refuses a push that changes a workflow file;
/// without `read:org`, `gh` refuses the token.
const SCOPES: [(&str, &[&str]); 3] =
    [("repo", &[]), ("workflow", &[]), ("read:org", &["write:org", "admin:org"])];

/// Where a token with [`SCOPES`] is made.
pub(crate) const NEW_TOKEN: &str =
    "https://github.com/settings/tokens/new?scopes=repo,workflow,read:org&description=devbox";

/// Why `token` is not enough for agents to push branches and open pull requests, when GitHub says
/// so: it is not accepted, or a classic token lacks scopes. `None` when it is fine, when it is a
/// fine-grained token (GitHub does not say what one may do), and when GitHub cannot be asked.
pub(crate) fn shortcoming(system: &dyn System, token: &str) -> Option<String> {
    let url = format!("{}/user", api(system).trim_end_matches('/'));
    let curl =
        Command::new("curl", ["--silent", "--max-time", "15", "--head", "--config", "-", &url])
            .stdin(format!("header = \"Authorization: Bearer {token}\"\nuser-agent = \"devbox\"\n"))
            .timeout(Duration::from_secs(20));
    let answer = system.run(&curl).ok().filter(crate::system::Output::success)?.text();
    // A proxy's own answer may come first: the last status line is GitHub's.
    let status = answer.lines().rfind(|line| line.starts_with("HTTP/"))?;
    if status.split_whitespace().nth(1) == Some("401") {
        return Some("GitHub does not accept it: it has expired or was revoked".to_owned());
    }
    let granted = answer.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("x-oauth-scopes").then_some(value)
    })?;
    let granted: Vec<&str> = granted.split(',').map(str::trim).collect();
    let missing: Vec<&str> = SCOPES
        .iter()
        .filter(|(scope, wider)| {
            !granted.contains(scope) && !wider.iter().any(|wide| granted.contains(wide))
        })
        .map(|(scope, _)| *scope)
        .collect();
    (!missing.is_empty()).then(|| format!("it lacks the scope {}", missing.join(", ")))
}

/// One GET of the GitHub API at `path` (with its query). The token travels on curl's standard
/// input, where no other process can see it.
///
/// # Errors
///
/// One line saying why there is no answer: curl could not run, the request failed, or the
/// answer is not JSON.
pub fn get(
    system: &dyn System,
    api: &str,
    token: &str,
    path: &str,
) -> Result<serde_json::Value, String> {
    let config = format!(
        "header = \"Authorization: Bearer {token}\"\nheader = \"Accept: application/vnd.github+json\"\nheader = \"X-GitHub-Api-Version: 2022-11-28\"\nuser-agent = \"devbox\"\n"
    );
    let url = format!("{}{path}", api.trim_end_matches('/'));
    let curl = Command::new(
        "curl",
        ["--silent", "--show-error", "--fail", "--max-time", "30", "--config", "-", &url],
    )
    .stdin(config)
    .timeout(Duration::from_secs(40));
    let output = system.run(&curl).map_err(|error| format!("couldn't run curl: {error}"))?;
    if !output.success() {
        let line = output.error_text().split_whitespace().collect::<Vec<_>>().join(" ");
        return Err(line.chars().take(200).collect());
    }
    serde_json::from_slice(&output.stdout).map_err(|_| "GitHub's answer is not JSON".to_owned())
}
