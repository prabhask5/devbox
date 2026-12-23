//! A GitHub API for tests: the calls `devbox sync` and `devbox context` make, answered from a
//! list of repositories and their open issues, with everything asked of it remembered.

// Test helpers: one that cannot do its job panics, which fails the test that called it.
#![allow(clippy::missing_panics_doc)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// The token the fake accepts.
pub const TOKEN: &str = "FAKE-github-token";

/// One request the fake received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Path and query.
    pub target: String,
    /// The `Authorization` header.
    pub authorization: String,
    /// The `If-None-Match` header; empty without one.
    pub if_none_match: String,
}

/// The allowance of the fake's token: GitHub's 5000 an hour, every answer counted but a 304 and
/// `/rate_limit`; at 0, every other request is refused with 403 as GitHub refuses it.
pub const LIMIT: u64 = 5000;
/// When the fake's allowance is whole again: 2026-09-21T21:05:00Z.
pub const RESET: i64 = 1_790_024_700;

/// A repository as GitHub's API describes it; the URLs may be anything git can clone from.
#[must_use]
pub fn repo(owner: &str, name: &str, ssh_url: &str, https_url: &str) -> Value {
    json!({
        "name": name, "full_name": format!("{owner}/{name}"), "owner": {"login": owner},
        "archived": false, "ssh_url": ssh_url, "clone_url": https_url,
    })
}

/// The fake API, listening on a port of its own until dropped.
pub struct FakeGitHub {
    /// What to give `devbox sync` as `DEVBOX_GITHUB_API`.
    pub url: String,
    requests: Arc<Mutex<Vec<Request>>>,
    remaining: Arc<Mutex<u64>>,
    stop: Arc<AtomicBool>,
    address: std::net::SocketAddr,
}

fn answer(login: &str, repos: &[Value], issues: &Value, request: &Request) -> (u16, Value) {
    if request.authorization != format!("Bearer {TOKEN}") {
        return (401, json!({"message": "Bad credentials"}));
    }
    let (path, query) = request.target.split_once('?').unwrap_or((&request.target, ""));
    let param = |name: &str| {
        query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=')).unwrap_or("")
    };
    match path {
        "/user" => (200, json!({"login": login})),
        "/user/repos" => {
            let members = param("affiliation").contains("organization_member");
            let per_page: usize = param("per_page").parse().unwrap_or(30);
            let page: usize = param("page").parse().unwrap_or(1);
            let visible: Vec<&Value> =
                repos.iter().filter(|repo| members || repo["owner"]["login"] == login).collect();
            let listed: Vec<&Value> =
                visible.into_iter().skip(per_page * (page.max(1) - 1)).take(per_page).collect();
            (200, json!(listed))
        }
        _ => match path.strip_prefix("/repos/") {
            // GET /repos/<owner>/<name>/issues: open issues and pull requests in one list.
            Some(rest) if rest.ends_with("/issues") => {
                let of = rest.trim_end_matches("/issues");
                (200, issues.get(of).cloned().unwrap_or_else(|| json!([])))
            }
            // Open pull requests, and the workflow runs of an event (`<repository>/push`).
            Some(rest) if rest.ends_with("/pulls") => {
                (200, issues.get(rest).cloned().unwrap_or_else(|| json!([])))
            }
            Some(rest) if rest.ends_with("/actions/runs") => {
                let of = format!("{}/{}", rest.trim_end_matches("/actions/runs"), param("event"));
                let runs = issues.get(&of).cloned().unwrap_or_else(|| json!([]));
                (200, json!({"workflow_runs": runs}))
            }
            _ => (404, json!({"message": "Not Found"})),
        },
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn serve(
    mut stream: TcpStream,
    (login, repos, issues): (&str, &[Value], &Value),
    requests: &Mutex<Vec<Request>>,
    remaining: &Mutex<u64>,
) {
    let Ok(read_half) = stream.try_clone() else { return };
    let mut lines = BufReader::new(read_half).lines();
    let Some(Ok(first)) = lines.next() else { return };
    let target = first.split(' ').nth(1).unwrap_or_default().to_owned();
    let (mut authorization, mut if_none_match) = (String::new(), String::new());
    for line in lines.map_while(Result::ok) {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(": ") {
            if name.eq_ignore_ascii_case("authorization") {
                value.clone_into(&mut authorization);
            } else if name.eq_ignore_ascii_case("if-none-match") {
                value.clone_into(&mut if_none_match);
            }
        }
    }
    let request = Request { target, authorization, if_none_match };
    let mut left = remaining.lock().map_or(0, |left| *left);
    let (status, body, etag) = if request.target.contains(".git/info/refs") {
        // git over HTTPS asking for a repository the fake does not have: GitHub's "not found",
        // which git reports as "repository '…' not found". Not an API request.
        (404, json!({"message": "Not Found"}), String::new())
    } else if request.target == "/rate_limit" {
        let core = json!({"limit": LIMIT, "remaining": left, "reset": RESET, "used": LIMIT - left});
        (200, json!({"resources": {"core": core}, "rate": core}), String::new())
    } else if left == 0 {
        (403, json!({"message": "API rate limit exceeded for user ID 1."}), String::new())
    } else {
        let (status, body) = answer(login, repos, issues, &request);
        let etag = format!("\"{:016x}\"", fnv(body.to_string().as_bytes()));
        if status == 200 && request.if_none_match == etag {
            (304, Value::Null, etag)
        } else {
            left -= 1;
            (status, body, etag)
        }
    };
    if let Ok(mut stored) = remaining.lock() {
        *stored = left;
    }
    if let Ok(mut seen) = requests.lock() {
        seen.push(request);
    }
    let body = if status == 304 { String::new() } else { body.to_string() };
    let etag = if etag.is_empty() { String::new() } else { format!("ETag: {etag}\r\n") };
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{etag}X-RateLimit-Limit: {LIMIT}\r\nX-RateLimit-Remaining: {left}\r\nX-RateLimit-Reset: {RESET}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

impl FakeGitHub {
    /// Starts a GitHub on which `login` is signed in and `repos` exist.
    #[must_use]
    pub fn start(login: &str, repos: Vec<Value>) -> Self {
        Self::with_issues(login, repos, json!({}))
    }

    /// Starts a GitHub on which `login` is signed in, `repos` exist and `issues` maps a
    /// repository's full name to its open issues and pull requests, `<full name>/pulls` to its
    /// open pull requests, and `<full name>/<event>` to that event's workflow runs.
    #[must_use]
    pub fn with_issues(login: &str, repos: Vec<Value>, issues: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|err| panic!("{err}"));
        let address = listener.local_addr().unwrap_or_else(|err| panic!("{err}"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let remaining = Arc::new(Mutex::new(LIMIT));
        let stop = Arc::new(AtomicBool::new(false));
        let (login, seen, stopping) = (login.to_owned(), Arc::clone(&requests), Arc::clone(&stop));
        let left = Arc::clone(&remaining);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stopping.load(Ordering::Relaxed) {
                    break;
                }
                serve(stream, (&login, &repos, &issues), &seen, &left);
            }
        });
        Self { url: format!("http://{address}"), requests, remaining, stop, address }
    }

    /// Sets how many requests the token has left this hour.
    pub fn set_remaining(&self, left: u64) {
        if let Ok(mut remaining) = self.remaining.lock() {
            *remaining = left;
        }
    }

    /// How many requests the token has left this hour.
    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.remaining.lock().map_or(0, |left| *left)
    }

    /// Everything asked so far, in order.
    #[must_use]
    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().map_or_default(|seen| seen.clone())
    }

    /// The paths (with queries) asked so far, in order.
    #[must_use]
    pub fn targets(&self) -> Vec<String> {
        self.requests().into_iter().map(|request| request.target).collect()
    }
}

impl Drop for FakeGitHub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the accept loop so it sees the flag.
        let _ = TcpStream::connect(self.address);
    }
}
