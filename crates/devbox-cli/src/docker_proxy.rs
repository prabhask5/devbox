//! `devbox docker-proxy`: the Docker socket of each terminal (ARCHITECTURE.md § Sessions).
//!
//! One service of the user's (`devbox-docker-proxy.service`) listens on a control socket; a
//! terminal's shell asks it for a socket of its own (`listen <terminal id>`), and its
//! `DOCKER_HOST` points there. Every request is passed to Docker's socket unchanged except the
//! ones that create something: `containers/create`, `networks/create` and `volumes/create` get
//! the label `devbox.session=<terminal id>` in their body, and `build` in its `labels` parameter,
//! so that whatever made them (Compose, `docker run`, a test library, `qa`) the cleanup finds them
//! by that label. Streams, attached terminals and upgraded connections are copied byte for byte.

use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

const LABEL: &str = devbox_core::sessions::LABEL;
/// The most a request head, or a body that is changed, may be.
const MAX_HEAD: usize = 64 << 10;
const MAX_BODY: usize = 16 << 20;

/// Where the proxy works.
pub struct Paths {
    /// The control socket.
    pub control: PathBuf,
    /// The directory of the terminals' sockets.
    pub sockets: PathBuf,
    /// Docker's own socket.
    pub upstream: PathBuf,
}

impl Paths {
    /// From `XDG_RUNTIME_DIR`, and `DEVBOX_DOCKER_UPSTREAM` (for the tests) or `/var/run/docker.sock`.
    #[must_use]
    pub fn from_env(runtime: &str, upstream: Option<String>) -> Self {
        let base = Path::new(runtime).join("devbox");
        Self {
            control: base.join("docker-proxy.sock"),
            sockets: base.join("docker"),
            upstream: PathBuf::from(upstream.unwrap_or_else(|| "/var/run/docker.sock".to_owned())),
        }
    }
}

/// Serves until the control socket cannot be listened on.
///
/// # Errors
///
/// When the control socket cannot be made.
pub fn serve(paths: &Paths) -> io::Result<()> {
    std::fs::create_dir_all(&paths.sockets)?;
    std::fs::set_permissions(
        paths.control.parent().unwrap_or(Path::new("/")),
        std::fs::Permissions::from_mode(0o700),
    )?;
    let _ = std::fs::remove_file(&paths.control);
    let control = UnixListener::bind(&paths.control)?;
    std::fs::set_permissions(&paths.control, std::fs::Permissions::from_mode(0o600))?;
    let open: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    // The sockets of terminals that were open when the service last ran: their shells still point
    // at them.
    for name in std::fs::read_dir(&paths.sockets)?.flatten() {
        let name = name.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_suffix(".sock") {
            let _ = listen(paths, id, &open);
        }
    }
    for conn in control.incoming() {
        let Ok(conn) = conn else { continue };
        let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
        let mut reader = BufReader::new(&conn);
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let answer = match line.trim().strip_prefix("listen ") {
            Some(id) if devbox_core::sessions::valid_id(id) => match listen(paths, id, &open) {
                Ok(path) => format!("ok {}\n", path.display()),
                Err(error) => format!("error {error}\n"),
            },
            _ => "error expected: listen <terminal id>\n".to_owned(),
        };
        let _ = (&conn).write_all(answer.as_bytes());
    }
    Ok(())
}

/// The socket of terminal `id`, listened on from now. It goes away once its file is removed (the
/// cleanup removes it with the session).
fn listen(paths: &Paths, id: &str, open: &Arc<Mutex<HashSet<String>>>) -> io::Result<PathBuf> {
    let path = paths.sockets.join(format!("{id}.sock"));
    let mut taken = open.lock().map_err(|_| io::Error::other("lock"))?;
    if taken.contains(id) && path.exists() {
        return Ok(path);
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    taken.insert(id.to_owned());
    let (id, upstream, open, watched) =
        (id.to_owned(), paths.upstream.clone(), Arc::clone(open), path.clone());
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok((client, _)) => {
                    let (id, upstream) = (id.clone(), upstream.clone());
                    let _ = client.set_nonblocking(false);
                    std::thread::spawn(move || {
                        let _ = proxy(client, &upstream, &id);
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if !watched.exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                Err(_) => break,
            }
        }
        if let Ok(mut taken) = open.lock() {
            taken.remove(&id);
        }
    });
    Ok(path)
}

/// A request or response head: its first line and its headers, as they came.
struct Head {
    first: String,
    headers: Vec<(String, String)>,
}

impl Head {
    fn read(from: &mut BufReader<UnixStream>) -> io::Result<Option<Self>> {
        let mut first = String::new();
        if from.read_line(&mut first)? == 0 {
            return Ok(None);
        }
        let mut headers = Vec::new();
        let mut size = first.len();
        loop {
            let mut line = String::new();
            let n = from.read_line(&mut line)?;
            size += n;
            if n == 0 || size > MAX_HEAD {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "head too long or cut short",
                ));
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim().to_owned(), value.trim().to_owned()));
            }
        }
        Ok(Some(Self { first: first.trim_end_matches(['\r', '\n']).to_owned(), headers }))
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    fn set(&mut self, name: &str, value: Option<String>) {
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        if let Some(value) = value {
            self.headers.push((name.to_owned(), value));
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = format!("{}\r\n", self.first);
        for (name, value) in &self.headers {
            out.push_str(name);
            out.push_str(": ");
            out.push_str(value);
            out.push_str("\r\n");
        }
        out.push_str("\r\n");
        out.into_bytes()
    }

    fn chunked(&self) -> bool {
        self.get("Transfer-Encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    }

    fn length(&self) -> Option<u64> {
        self.get("Content-Length").and_then(|v| v.parse().ok())
    }
}

/// What a create request labels: the body's `Labels`, or a build's `labels` parameter.
#[derive(Debug, PartialEq, Eq)]
pub enum Labelled {
    /// `containers/create`, `networks/create`, `volumes/create`.
    Body,
    /// `build`.
    Query,
}

/// Whether a request creates something devbox labels.
#[must_use]
pub fn labelled(method: &str, target: &str) -> Option<Labelled> {
    if method != "POST" {
        return None;
    }
    let path = target.split('?').next().unwrap_or_default();
    // An API version in front: /v1.47/containers/create.
    let path = match path.strip_prefix("/v") {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => {
            rest.find('/').map_or("", |i| &rest[i..])
        }
        _ => path,
    };
    match path {
        "/containers/create" | "/networks/create" | "/volumes/create" => Some(Labelled::Body),
        "/build" => Some(Labelled::Query),
        _ => None,
    }
}

/// A create request's JSON body with the session's label added (what the body has stays).
#[must_use]
pub fn label_body(body: &[u8], id: &str) -> Option<Vec<u8>> {
    let mut value: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        serde_json::from_slice(body).ok()?
    };
    let object = value.as_object_mut()?;
    let labels = object.entry("Labels").or_insert_with(|| json!({}));
    if labels.is_null() {
        *labels = json!({});
    }
    labels.as_object_mut()?.insert(LABEL.to_owned(), json!(id));
    serde_json::to_vec(&value).ok()
}

/// A build's target with the session's label added to its `labels` parameter.
#[must_use]
pub fn label_query(target: &str, id: &str) -> String {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut labels = json!({});
    let mut rest = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        match pair.split_once('=') {
            Some(("labels", value)) => {
                if let Some(parsed) = percent_decode(value)
                    .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                    .filter(Value::is_object)
                {
                    labels = parsed;
                }
            }
            _ => rest.push(pair.to_owned()),
        }
    }
    if let Some(map) = labels.as_object_mut() {
        map.insert(LABEL.to_owned(), json!(id));
    }
    rest.push(format!("labels={}", percent_encode(&labels.to_string())));
    format!("{path}?{}", rest.join("&"))
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Copies a body framed by `head` from `from` to `to`: a length, chunks, or nothing.
fn copy_body(head: &Head, from: &mut BufReader<UnixStream>, to: &mut UnixStream) -> io::Result<()> {
    if head.chunked() {
        loop {
            let mut size_line = String::new();
            from.read_line(&mut size_line)?;
            to.write_all(size_line.as_bytes())?;
            let size = u64::from_str_radix(size_line.trim().split(';').next().unwrap_or("0"), 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk"))?;
            if size == 0 {
                // Trailers, up to the empty line.
                loop {
                    let mut line = String::new();
                    if from.read_line(&mut line)? == 0 {
                        return Ok(());
                    }
                    to.write_all(line.as_bytes())?;
                    if line.trim().is_empty() {
                        return Ok(());
                    }
                }
            }
            io::copy(&mut from.by_ref().take(size + 2), to)?;
            to.flush()?;
        }
    } else if let Some(length) = head.length() {
        io::copy(&mut from.by_ref().take(length), to)?;
    }
    Ok(())
}

/// Reads a whole body (to change it); `None` when it is larger than a create request can be.
fn read_body(head: &Head, from: &mut BufReader<UnixStream>) -> io::Result<Option<Vec<u8>>> {
    let mut body = Vec::new();
    if head.chunked() {
        loop {
            let mut size_line = String::new();
            from.read_line(&mut size_line)?;
            let size = usize::from_str_radix(size_line.trim().split(';').next().unwrap_or("0"), 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk"))?;
            if size == 0 {
                let mut line = String::new();
                while from.read_line(&mut line)? > 0 && !line.trim().is_empty() {
                    line.clear();
                }
                break;
            }
            if body.len() + size > MAX_BODY {
                return Ok(None);
            }
            let mut chunk = vec![0; size + 2];
            from.read_exact(&mut chunk)?;
            body.extend_from_slice(&chunk[..size]);
        }
    } else if let Some(length) = head.length() {
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        if length > MAX_BODY {
            return Ok(None);
        }
        body.resize(length, 0);
        from.read_exact(&mut body)?;
    }
    Ok(Some(body))
}

/// One client connection: request after request, each passed on and its answer passed back.
fn proxy(client: UnixStream, upstream: &Path, id: &str) -> io::Result<()> {
    let server = UnixStream::connect(upstream)?;
    let mut client_in = BufReader::new(client.try_clone()?);
    let mut client_out = client;
    let mut server_in = BufReader::new(server.try_clone()?);
    let mut server_out = server;
    while let Some(mut request) = Head::read(&mut client_in)? {
        let mut parts = request.first.splitn(3, ' ');
        let (method, target, version) = (
            parts.next().unwrap_or_default().to_owned(),
            parts.next().unwrap_or_default().to_owned(),
            parts.next().unwrap_or_default().to_owned(),
        );
        match labelled(&method, &target) {
            Some(Labelled::Query) => {
                request.first = format!("{method} {} {version}", label_query(&target, id));
                server_out.write_all(&request.bytes())?;
                copy_body(&request, &mut client_in, &mut server_out)?;
            }
            Some(Labelled::Body) => {
                let Some(body) = read_body(&request, &mut client_in)? else {
                    let refusal = b"HTTP/1.1 413 Request Entity Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    client_out.write_all(refusal)?;
                    return Ok(());
                };
                let body = label_body(&body, id).unwrap_or(body);
                request.set("Transfer-Encoding", None);
                request.set("Content-Length", Some(body.len().to_string()));
                server_out.write_all(&request.bytes())?;
                server_out.write_all(&body)?;
            }
            None => {
                server_out.write_all(&request.bytes())?;
                copy_body(&request, &mut client_in, &mut server_out)?;
            }
        }
        server_out.flush()?;
        let Some(response) = Head::read(&mut server_in)? else { return Ok(()) };
        client_out.write_all(&response.bytes())?;
        let status: u16 =
            response.first.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let no_body = method == "HEAD"
            || status == 204
            || status == 304
            || (100..200).contains(&status) && status != 101;
        if no_body {
            continue;
        }
        if status == 101 || (!response.chunked() && response.length().is_none()) {
            // An upgraded or hijacked connection (attach, exec): both ways, byte for byte, until
            // either side closes. What was read ahead is passed on first.
            let ahead = server_in.buffer().to_vec();
            client_out.write_all(&ahead)?;
            let client_ahead = client_in.buffer().to_vec();
            server_out.write_all(&client_ahead)?;
            let mut up = server_in.into_inner();
            let mut down_from = client_in.into_inner();
            let mut to_server = server_out;
            let mut to_client = client_out;
            let pump = std::thread::spawn(move || {
                let _ = io::copy(&mut down_from, &mut to_server);
                let _ = to_server.shutdown(std::net::Shutdown::Write);
            });
            let _ = io::copy(&mut up, &mut to_client);
            let _ = to_client.shutdown(std::net::Shutdown::Write);
            let _ = pump.join();
            return Ok(());
        }
        copy_body(&response, &mut server_in, &mut client_out)?;
        client_out.flush()?;
    }
    Ok(())
}
