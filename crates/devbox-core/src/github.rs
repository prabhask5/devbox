//! Asking the GitHub API, with `curl` run through [`System`]: no TLS is linked into devbox, and
//! the token never appears on a command line.

use std::fmt::Write as _;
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

/// How much of GitHub's API allowance is left for the hour (the `core` limit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RateLimit {
    /// Requests allowed in the hour.
    pub limit: u64,
    /// Requests left.
    pub remaining: u64,
    /// When the allowance is whole again, Unix seconds.
    pub reset: i64,
}

impl RateLimit {
    /// "GitHub's API limit is used up until 16:05 EST (0 of 5000 left)", or how much is left, in
    /// the machine's zone.
    #[must_use]
    pub fn sentence(&self, zone: &crate::zone::Zone) -> String {
        let at = zone.clock(self.reset);
        if self.remaining == 0 {
            format!("GitHub's API limit is used up until {at} (0 of {} left)", self.limit)
        } else {
            format!(
                "GitHub's API allows {} more requests until {at} ({} of {} left)",
                self.remaining, self.remaining, self.limit
            )
        }
    }

    /// Whether less than a tenth of the allowance is left.
    #[must_use]
    pub fn low(&self) -> bool {
        self.remaining.saturating_mul(10) < self.limit
    }
}

/// What is left of the token's allowance, from `/rate_limit`, which GitHub does not count against
/// it. `None` when GitHub cannot be asked.
pub fn rate_limit(system: &dyn System, api: &str, token: &str) -> Option<RateLimit> {
    let answer = get(system, api, token, "/rate_limit").ok()?;
    let core = &answer["resources"]["core"];
    Some(RateLimit {
        limit: core["limit"].as_u64()?,
        remaining: core["remaining"].as_u64()?,
        reset: core["reset"].as_i64()?,
    })
}

/// The answer to a conditional GET.
#[derive(Clone, Debug, PartialEq)]
pub enum Fresh {
    /// GitHub's answer, with the `ETag` to ask with next time.
    Changed(serde_json::Value, Option<String>),
    /// Nothing changed since the `ETag` given (304), which GitHub does not count.
    Same,
}

/// One GET of `path` with `If-None-Match: etag` when there is one: what came, and what the
/// answer's headers say of the allowance.
///
/// # Errors
///
/// One line saying why there is no answer, as [`get`]; for a refusal, GitHub's status and
/// message.
pub fn get_if_changed(
    system: &dyn System,
    api: &str,
    token: &str,
    path: &str,
    etag: Option<&str>,
) -> Result<(Fresh, Option<RateLimit>), String> {
    let mut config = format!(
        "header = \"Authorization: Bearer {token}\"\nheader = \"Accept: application/vnd.github+json\"\nheader = \"X-GitHub-Api-Version: 2022-11-28\"\nuser-agent = \"devbox\"\n"
    );
    // An ETag is quoted (`"abc"` or `W/"abc"`): its quotes are escaped for curl's config.
    if let Some(etag) = etag.filter(|etag| !etag.contains(['\\', '\n', '\r'])) {
        let _ = writeln!(config, "header = \"If-None-Match: {}\"", etag.replace('"', "\\\""));
    }
    let url = format!("{}{path}", api.trim_end_matches('/'));
    let curl = Command::new(
        "curl",
        ["--silent", "--show-error", "--include", "--max-time", "30", "--config", "-", &url],
    )
    .stdin(config)
    .timeout(Duration::from_secs(40));
    let output = system.run(&curl).map_err(|error| format!("couldn't run curl: {error}"))?;
    if !output.success() {
        let line = output.error_text().split_whitespace().collect::<Vec<_>>().join(" ");
        return Err(line.chars().take(200).collect());
    }
    let (status, headers, body) = split_answer(&output.stdout);
    let header = |name: &str| {
        headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
    };
    let number = |name: &str| header(name).and_then(|v| v.parse::<i64>().ok());
    let rate = match (
        number("x-ratelimit-limit"),
        number("x-ratelimit-remaining"),
        number("x-ratelimit-reset"),
    ) {
        (Some(limit), Some(remaining), Some(reset)) => Some(RateLimit {
            limit: u64::try_from(limit).unwrap_or(0),
            remaining: u64::try_from(remaining).unwrap_or(0),
            reset,
        }),
        _ => None,
    };
    match status {
        304 => Ok((Fresh::Same, rate)),
        200..=299 => {
            let value = serde_json::from_slice(body)
                .map_err(|_| "GitHub's answer is not JSON".to_owned())?;
            Ok((Fresh::Changed(value, header("etag")), rate))
        }
        other => {
            let message = serde_json::from_slice::<serde_json::Value>(body)
                .ok()
                .and_then(|v| v["message"].as_str().map(str::to_owned))
                .unwrap_or_default();
            Err(format!("GitHub answered {other} {message}").trim_end().chars().take(200).collect())
        }
    }
}

/// An answer of `curl --include`: the last status line's code (a proxy's answer may come
/// first), its headers, and the body.
fn split_answer(raw: &[u8]) -> (u16, Vec<(String, String)>, &[u8]) {
    let mut rest = raw;
    let mut status = 0;
    let mut headers = Vec::new();
    while rest.starts_with(b"HTTP/") {
        let end = rest
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| (i, 4))
            .or_else(|| rest.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2)));
        let (head, after) = match end {
            Some((at, len)) => (&rest[..at], &rest[at + len..]),
            None => (rest, &rest[rest.len()..]),
        };
        let text = String::from_utf8_lossy(head);
        let mut lines = text.lines();
        status = lines
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .unwrap_or(0);
        headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
            .collect();
        rest = after;
    }
    (status, headers, rest)
}
