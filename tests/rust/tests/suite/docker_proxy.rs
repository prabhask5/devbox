//! The Docker socket of each terminal (`devbox docker-proxy`): what a session creates through it
//! carries the session's label, so its cleanup finds it; everything else passes through
//! unchanged, byte for byte. Against a stand-in for Docker on a Unix socket of the test's own.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devbox_cli::docker_proxy::{self, Labelled, Paths};
use devbox_tests::sandbox::TempDir;
use serde_json::{Value, json};

const ID: &str = "01a26005-0000-7000-8000-00000000000a";

/// What the stand-in for Docker received: each request's first line and body.
type Seen = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

fn read_head(reader: &mut BufReader<UnixStream>) -> Option<(String, Vec<(String, String)>)> {
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 {
        return None;
    }
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (k, v) = line.split_once(':')?;
        headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
    }
    Some((first.trim_end().to_owned(), headers))
}

fn read_body(reader: &mut BufReader<UnixStream>, headers: &[(String, String)]) -> Vec<u8> {
    let get = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    let mut body = Vec::new();
    if get("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size).unwrap();
            let size = usize::from_str_radix(size.trim(), 16).unwrap();
            let mut chunk = vec![0; size + 2];
            reader.read_exact(&mut chunk).unwrap();
            if size == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    } else if let Some(length) = get("content-length").and_then(|v| v.parse().ok()) {
        body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
    }
    body
}

/// A stand-in for Docker: answers every request with a small JSON body, on the same connection.
fn docker(path: &Path) -> Seen {
    let seen: Seen = Arc::default();
    let listener = UnixListener::bind(path).unwrap();
    let kept = Arc::clone(&seen);
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let seen = Arc::clone(&kept);
            std::thread::spawn(move || {
                let mut writer = conn.try_clone().unwrap();
                let mut reader = BufReader::new(conn);
                while let Some((first, headers)) = read_head(&mut reader) {
                    let body = read_body(&mut reader, &headers);
                    seen.lock().unwrap().push((first, body));
                    let answer = b"{\"Id\":\"FAKE\"}";
                    let head = format!(
                        "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                        answer.len()
                    );
                    writer.write_all(head.as_bytes()).unwrap();
                    writer.write_all(answer).unwrap();
                }
            });
        }
    });
    seen
}

fn request(socket: &Path, head: &str, body: &[u8]) -> String {
    let mut conn = UnixStream::connect(socket).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    conn.write_all(head.as_bytes()).unwrap();
    conn.write_all(body).unwrap();
    let mut reader = BufReader::new(conn);
    let (first, headers) = read_head(&mut reader).unwrap();
    let answer = read_body(&mut reader, &headers);
    format!("{first}\n{}", String::from_utf8_lossy(&answer))
}

fn start(dir: &Path) -> (PathBuf, Seen) {
    let upstream = dir.join("docker.sock");
    let seen = docker(&upstream);
    let paths = Paths::from_env(
        &dir.join("run").display().to_string(),
        Some(upstream.display().to_string()),
    );
    std::fs::create_dir_all(dir.join("run/devbox")).unwrap();
    let control = paths.control.clone();
    std::thread::spawn(move || docker_proxy::serve(&paths));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut conn = loop {
        if let Ok(conn) = UnixStream::connect(&control) {
            break conn;
        }
        assert!(Instant::now() < deadline, "the control socket never came");
        std::thread::sleep(Duration::from_millis(10));
    };
    writeln!(conn, "listen {ID}").unwrap();
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).unwrap();
    let socket = PathBuf::from(line.trim().strip_prefix("ok ").unwrap_or_else(|| panic!("{line}")));
    assert_eq!(socket, dir.join(format!("run/devbox/docker/{ID}.sock")));
    (socket, seen)
}

#[test]
fn what_a_session_creates_is_labelled_and_what_it_had_stays() {
    for (method, target, want) in [
        ("POST", "/v1.47/containers/create?name=web", Some(Labelled::Body)),
        ("POST", "/networks/create", Some(Labelled::Body)),
        ("POST", "/v1.51/volumes/create", Some(Labelled::Body)),
        ("POST", "/v1.47/build?t=app", Some(Labelled::Query)),
        ("GET", "/containers/create", None),
        ("POST", "/containers/abc/start", None),
        ("POST", "/v1.47/images/create?fromImage=alpine", None),
    ] {
        assert_eq!(docker_proxy::labelled(method, target), want, "{method} {target}");
    }
    let body =
        docker_proxy::label_body(br#"{"Image":"alpine","Labels":{"mine":"yes"}}"#, ID).unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value, json!({"Image": "alpine", "Labels": {"mine": "yes", "devbox.session": ID}}));
    let empty: Value = serde_json::from_slice(&docker_proxy::label_body(b"", ID).unwrap()).unwrap();
    assert_eq!(empty, json!({"Labels": {"devbox.session": ID}}));
    assert!(docker_proxy::label_body(b"not json", ID).is_none());
    let target = docker_proxy::label_query("/build?t=app&labels=%7B%22a%22%3A%22b%22%7D", ID);
    let (path, query) = target.split_once('?').unwrap();
    assert_eq!(path, "/build");
    assert!(query.starts_with("t=app&labels="), "{target}");
}

#[test]
fn the_terminal_s_socket_labels_creates_and_passes_the_rest_through() {
    let dir = TempDir::new();
    let (socket, seen) = start(dir.path());

    let body = br#"{"Image":"alpine","Labels":{"mine":"yes"}}"#;
    let head = format!(
        "POST /v1.47/containers/create HTTP/1.1\r\nHost: docker\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    assert_eq!(request(&socket, &head, body), "HTTP/1.1 201 Created\n{\"Id\":\"FAKE\"}");
    // A build: its context goes as it came (chunked here), and the label is in its parameters.
    let context = b"FAKE tar bytes \x00\x01\x02";
    let mut chunked = format!("{:x}\r\n", context.len()).into_bytes();
    chunked.extend_from_slice(context);
    chunked.extend_from_slice(b"\r\n0\r\n\r\n");
    let head =
        "POST /v1.47/build?t=app HTTP/1.1\r\nHost: docker\r\nTransfer-Encoding: chunked\r\n\r\n";
    request(&socket, head, &chunked);
    // Anything else, unchanged.
    request(&socket, "GET /v1.47/containers/json?all=1 HTTP/1.1\r\nHost: docker\r\n\r\n", b"");

    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert_eq!(seen[0].0, "POST /v1.47/containers/create HTTP/1.1");
    let created: Value = serde_json::from_slice(&seen[0].1).unwrap();
    assert_eq!(created["Labels"], json!({"mine": "yes", "devbox.session": ID}));
    assert!(seen[1].0.starts_with("POST /v1.47/build?t=app&labels="), "{}", seen[1].0);
    assert!(seen[1].0.contains("devbox.session"), "{}", seen[1].0);
    assert_eq!(seen[1].1, context);
    assert_eq!(seen[2], ("GET /v1.47/containers/json?all=1 HTTP/1.1".to_owned(), Vec::new()));

    // The cleanup removes the socket with the session: it is no longer listened on.
    std::fs::remove_file(&socket).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert!(UnixStream::connect(&socket).is_err());
}
