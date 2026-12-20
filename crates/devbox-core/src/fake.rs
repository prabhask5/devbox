//! A machine that exists only in memory, for tests and dry runs: files with modes, programs
//! that answer what they are told to, a clock, and an Incus that keeps instances in a map and
//! speaks the part of the REST API devbox uses. Everything asked of it is remembered.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::system::{Command, Conn, FileKind, Metadata, Output, System};

/// What a program of the fake machine does when run: its output, or `None` to let the next
/// handler of the same program answer.
pub type Program = Box<dyn Fn(&Command) -> Option<Output> + Send>;
/// What runs inside a fake instance: the command to its exit code, output and errors.
pub type InsideProgram = Box<dyn Fn(&[String]) -> (i64, String, String) + Send>;

/// A file pushed into a fake instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushedFile {
    /// Its content.
    pub data: Vec<u8>,
    /// Its permission bits.
    pub mode: u32,
    /// The user and group ids that own it.
    pub owner: (u32, u32),
}

/// An instance of the fake Incus.
#[derive(Clone, Debug)]
pub struct FakeInstance {
    /// `Running` or `Stopped`.
    pub status: String,
    /// Whether a saved state waits to be restored.
    pub stateful: bool,
    /// Its own configuration.
    pub config: BTreeMap<String, String>,
    /// Its own devices.
    pub devices: BTreeMap<String, BTreeMap<String, String>>,
    /// The profiles it uses.
    pub profiles: Vec<String>,
    /// Files pushed into it, by path.
    pub files: BTreeMap<String, PushedFile>,
    /// Every command run in it, with the user id it ran as.
    pub executed: Vec<(Vec<String>, Option<u32>)>,
    /// The body it was created from; `Null` for one that was there before.
    pub created_from: Value,
    /// Whether a start threw its saved memory away, by not asking for it to be restored.
    pub lost_memory: bool,
    /// Its snapshots: name, and when it was taken (RFC 3339) and its size in bytes.
    pub snapshots: BTreeMap<String, (String, u64)>,
    /// The bytes its root disk uses in the pool; `None` when Incus does not say.
    pub disk_used: Option<u64>,
}

impl FakeInstance {
    /// A stopped virtual machine with nothing configured.
    #[must_use]
    pub fn stopped() -> Self {
        Self {
            status: "Stopped".to_owned(),
            stateful: false,
            config: BTreeMap::new(),
            devices: BTreeMap::new(),
            profiles: vec!["default".to_owned()],
            files: BTreeMap::new(),
            executed: Vec::new(),
            created_from: Value::Null,
            lost_memory: false,
            snapshots: BTreeMap::new(),
            disk_used: None,
        }
    }

    /// Says how many bytes its root disk uses in the pool.
    #[must_use]
    pub fn disk_used(mut self, bytes: u64) -> Self {
        self.disk_used = Some(bytes);
        self
    }

    /// Sets a configuration key.
    #[must_use]
    pub fn config(mut self, key: &str, value: &str) -> Self {
        self.config.insert(key.to_owned(), value.to_owned());
        self
    }

    /// Adds a device.
    #[must_use]
    pub fn device(mut self, name: &str, settings: &[(&str, &str)]) -> Self {
        let device =
            settings.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
        self.devices.insert(name.to_owned(), device);
        self
    }

    /// Adds a snapshot taken at `at` (RFC 3339) that holds `size` bytes.
    #[must_use]
    pub fn snapshot(mut self, name: &str, at: &str, size: u64) -> Self {
        self.snapshots.insert(name.to_owned(), (at.to_owned(), size));
        self
    }

    /// Makes it run.
    #[must_use]
    pub fn running(mut self) -> Self {
        "Running".clone_into(&mut self.status);
        self
    }
}

/// The fake Incus: what it holds and how it misbehaves on request.
pub struct FakeIncus {
    /// Where it listens.
    pub socket: PathBuf,
    /// `None`: nothing listens at the socket.
    pub version: Option<String>,
    /// The instances by name.
    pub instances: BTreeMap<String, FakeInstance>,
    /// The profiles' devices, which every instance using the profile inherits.
    pub profile_devices: BTreeMap<String, BTreeMap<String, String>>,
    /// Managed networks: name to configuration.
    pub networks: BTreeMap<String, BTreeMap<String, String>>,
    /// The storage pool's size and what is free of it, in bytes.
    pub pool_bytes: (u64, u64),
    /// The storage pool's driver.
    pub pool_driver: String,
    /// The storage pool's `source`: the path of its file, for a pool in a file.
    pub pool_source: Option<String>,
    /// The pool's resources cannot be asked for, as for a driver that cannot say.
    pub pool_silent: bool,
    /// What programs run inside instances answer; without one, every program succeeds silently.
    pub inside: Option<InsideProgram>,
    /// Actions (`start`, `stop`, `create`, `exec`, `configure`, `rename`) that fail, with the
    /// error.
    pub failures: BTreeMap<String, String>,
    /// Every request: method and path.
    pub requests: Vec<String>,
    /// A recorded response (status and body) that answers every request, whatever it asks.
    pub recorded: Option<(u16, String)>,
    operations: BTreeMap<String, Value>,
    outputs: BTreeMap<String, String>,
    /// The directories made in the instances: instance and path.
    directories: BTreeSet<(String, String)>,
}

/// The directories a command makes: `mkdir -p <path>…`, or the same in `sh -c` for one path
/// under `$HOME`, which are the ways devbox makes them.
fn made_directories(command: &[String], home: &str) -> Vec<String> {
    let words: Vec<&str> = command.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["mkdir", "-p", paths @ ..] => paths.iter().map(|path| (*path).to_owned()).collect(),
        ["sh", "-c", script] => script
            .strip_prefix("mkdir -p \"$HOME/")
            .and_then(|rest| rest.strip_suffix('"'))
            .map(|path| format!("{home}/{path}"))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

impl FakeIncus {
    fn new() -> Self {
        let mut networks = BTreeMap::new();
        networks.insert(
            "incusbr0".to_owned(),
            BTreeMap::from([("ipv4.address".to_owned(), "10.77.0.1/24".to_owned())]),
        );
        let root = [("path", "/"), ("pool", "default"), ("type", "disk")];
        let nic = [("name", "eth0"), ("network", "incusbr0"), ("type", "nic")];
        let device = |settings: &[(&str, &str)]| -> BTreeMap<String, String> {
            settings.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
        };
        Self {
            socket: PathBuf::from(crate::incus::SOCKET),
            version: Some("6.0.5".to_owned()),
            instances: BTreeMap::new(),
            profile_devices: BTreeMap::from([
                ("root".to_owned(), device(&root)),
                ("eth0".to_owned(), device(&nic)),
            ]),
            networks,
            pool_bytes: (100 << 30, 60 << 30),
            pool_driver: "zfs".to_owned(),
            pool_source: None,
            pool_silent: false,
            inside: None,
            failures: BTreeMap::new(),
            requests: Vec::new(),
            recorded: None,
            operations: BTreeMap::new(),
            outputs: BTreeMap::new(),
            directories: BTreeSet::new(),
        }
    }

    /// Whether the directory `path` is in the instance: it was made, or something is in it.
    fn has_directory(&self, name: &str, instance: &FakeInstance, path: &str) -> bool {
        let made = self.directories.iter().filter(|(of, _)| of == name).map(|(_, made)| made);
        made.chain(instance.files.keys()).any(|there| Path::new(there).starts_with(path))
    }

    fn describe(&self, name: &str, instance: &FakeInstance) -> Value {
        let mut expanded = self.profile_devices.clone();
        for (device, settings) in &instance.devices {
            expanded.entry(device.clone()).or_default().extend(settings.clone());
        }
        json!({
            "name": name, "status": instance.status, "type": "virtual-machine",
            "stateful": instance.stateful, "architecture": "x86_64", "description": "",
            "ephemeral": false, "profiles": instance.profiles,
            "config": instance.config, "devices": instance.devices,
            "expanded_config": instance.config, "expanded_devices": expanded,
        })
    }

    /// An operation that is over already: its failure if `action` is set to fail.
    fn operation(&mut self, action: &str, description: &str, result: &Value) -> (u16, Value) {
        let id = format!("op-{}", self.operations.len() + 1);
        let failure = self.failures.get(action).cloned();
        let status = if failure.is_some() { "Failure" } else { "Success" };
        let operation = json!({
            "id": id, "class": "task", "description": description, "status": status,
            "err": failure.unwrap_or_default(), "metadata": result,
        });
        self.operations.insert(id.clone(), operation.clone());
        (
            202,
            json!({"type": "async", "status": "Operation created", "operation": format!("/1.0/operations/{id}"), "metadata": operation}),
        )
    }

    #[allow(clippy::too_many_lines)] // one route per arm, as flat as the API
    fn answer(&mut self, request: &Request, now: SystemTime) -> (u16, Vec<u8>) {
        let ok = |metadata: Value| {
            (
                200,
                json!({"type": "sync", "status": "Success", "status_code": 200, "metadata": metadata}),
            )
        };
        let error = |status: u16, message: &str| {
            (status, json!({"type": "error", "error": message, "error_code": status}))
        };
        let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let file_path = || {
            let encoded = query.strip_prefix("path=").unwrap_or_default();
            let mut decoded = Vec::new();
            let mut bytes = encoded.bytes();
            while let Some(byte) = bytes.next() {
                if byte == b'%' {
                    let hex = [bytes.next().unwrap_or(b'0'), bytes.next().unwrap_or(b'0')];
                    let value = std::str::from_utf8(&hex)
                        .ok()
                        .and_then(|hex| u8::from_str_radix(hex, 16).ok());
                    decoded.push(value.unwrap_or(b'?'));
                } else {
                    decoded.push(byte);
                }
            }
            String::from_utf8_lossy(&decoded).into_owned()
        };
        let header = |name: &str| {
            request
                .headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        };

        let (status, answer) = match (request.method.as_str(), parts.as_slice()) {
            ("GET", ["1.0"]) => ok(json!({"environment": {"server_version": self.version}})),
            ("GET", ["1.0", "networks", name]) => match self.networks.get(*name) {
                Some(config) => ok(json!({"name": name, "managed": true, "config": config})),
                None => error(404, "Network not found"),
            },
            ("GET", ["1.0", "profiles", "default"]) => {
                ok(json!({"name": "default", "devices": self.profile_devices}))
            }
            ("GET", ["1.0", "storage-pools", name]) => {
                let mut config = json!({});
                if let Some(source) = &self.pool_source {
                    config["source"] = json!(source);
                }
                ok(json!({"name": name, "driver": self.pool_driver, "status": "Created", "config": config}))
            }
            ("GET", ["1.0", "storage-pools", _, "resources"]) if self.pool_silent => {
                error(500, "Failed to get the storage pool's resources: not supported")
            }
            ("GET", ["1.0", "storage-pools", _, "resources"]) => ok(json!({
                "space": {"total": self.pool_bytes.0, "used": self.pool_bytes.0 - self.pool_bytes.1},
                "inodes": {"total": 0, "used": 0},
            })),
            ("GET", ["1.0", "instances"]) => ok(Value::Array(
                self.instances
                    .iter()
                    .map(|(name, instance)| {
                        let mut described = self.describe(name, instance);
                        described["state"] = json!({
                            "status": instance.status,
                            "disk": {"root": {"usage": instance.disk_used.unwrap_or(0), "total": 0}},
                        });
                        described
                    })
                    .collect(),
            )),
            ("GET", ["1.0", "operations", id, "wait"]) => match self.operations.get(*id) {
                Some(operation) => ok(operation.clone()),
                None => error(404, "Operation not found"),
            },
            ("POST", ["1.0", "instances"]) => {
                let name = body["name"].as_str().unwrap_or_default().to_owned();
                if self.instances.contains_key(&name) {
                    error(409, "Instance already exists")
                } else {
                    if !self.failures.contains_key("create") {
                        let mut instance = FakeInstance::stopped();
                        instance.config = body["config"]
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(key, value)| {
                                (key.clone(), value.as_str().unwrap_or_default().to_owned())
                            })
                            .collect();
                        instance.devices = body["devices"]
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(device, settings)| {
                                let settings = settings
                                    .as_object()
                                    .into_iter()
                                    .flatten()
                                    .map(|(key, value)| {
                                        (key.clone(), value.as_str().unwrap_or_default().to_owned())
                                    })
                                    .collect();
                                (device.clone(), settings)
                            })
                            .collect();
                        instance.created_from = body.clone();
                        self.instances.insert(name, instance);
                    }
                    self.operation("create", "Creating instance", &Value::Null)
                }
            }
            (method, ["1.0", "instances", name, rest @ ..]) => {
                let name = (*name).to_owned();
                let Some(mut instance) = self.instances.get(&name).cloned() else {
                    return (404, error(404, "Instance not found").1.to_string().into_bytes());
                };
                let answer = match (method, rest) {
                    ("GET", []) => ok(self.describe(&name, &instance)),
                    ("GET", ["state"]) => {
                        let address = self.describe(&name, &instance)["expanded_devices"]["eth0"]["ipv4.address"].clone();
                        let addresses = if instance.status == "Running" && address.is_string() {
                            json!([{"family": "inet", "address": address, "netmask": "24", "scope": "global"}])
                        } else {
                            json!([])
                        };
                        ok(
                            json!({"status": instance.status, "network": {"eth0": {"addresses": addresses}, "lo": {"addresses": [{"family": "inet", "address": "127.0.0.1"}]}}}),
                        )
                    }
                    ("PUT", []) => {
                        if !self.failures.contains_key("configure") {
                            let map = |value: &Value| -> BTreeMap<String, String> {
                                value
                                    .as_object()
                                    .into_iter()
                                    .flatten()
                                    .map(|(key, value)| {
                                        (key.clone(), value.as_str().unwrap_or_default().to_owned())
                                    })
                                    .collect()
                            };
                            instance.config = map(&body["config"]);
                            instance.devices = body["devices"]
                                .as_object()
                                .into_iter()
                                .flatten()
                                .map(|(device, settings)| (device.clone(), map(settings)))
                                .collect();
                        }
                        self.operation("configure", "Updating instance", &Value::Null)
                    }
                    ("PUT", ["state"]) => {
                        let action = body["action"].as_str().unwrap_or_default().to_owned();
                        if !self.failures.contains_key(&action) {
                            match action.as_str() {
                                "start" | "restart" => {
                                    // As Incus does: memory that was saved is restored only
                                    // when the start asks for it, and is lost otherwise.
                                    if instance.stateful && body["stateful"] != true {
                                        instance.lost_memory = true;
                                    }
                                    "Running".clone_into(&mut instance.status);
                                    instance.stateful = false;
                                }
                                _ => {
                                    "Stopped".clone_into(&mut instance.status);
                                    instance.stateful = body["stateful"].as_bool().unwrap_or(false);
                                }
                            }
                        }
                        self.operation(&action, "Changing instance state", &Value::Null)
                    }
                    ("DELETE", []) => {
                        self.instances.remove(&name);
                        return (
                            202,
                            self.operation("delete", "Deleting instance", &Value::Null)
                                .1
                                .to_string()
                                .into_bytes(),
                        );
                    }
                    // As Incus does: a running instance is not renamed, nor onto a name taken.
                    ("POST", []) => {
                        let to = body["name"].as_str().unwrap_or_default().to_owned();
                        let refused = if instance.status == "Running" {
                            Some(error(400, "Renaming of running instance not allowed"))
                        } else if self.instances.contains_key(&to) {
                            Some(error(409, "Instance already exists"))
                        } else {
                            None
                        };
                        let answer = refused.unwrap_or_else(|| {
                            if !self.failures.contains_key("rename") {
                                self.instances.remove(&name);
                                self.instances.insert(to, instance);
                            }
                            self.operation("rename", "Renaming instance", &Value::Null)
                        });
                        return (answer.0, answer.1.to_string().into_bytes());
                    }
                    ("POST", ["exec"]) => {
                        let command: Vec<String> = body["command"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|word| word.as_str().map(str::to_owned))
                            .collect();
                        let user = body["user"].as_u64().and_then(|uid| u32::try_from(uid).ok());
                        instance.executed.push((command.clone(), user));
                        let (code, stdout, stderr) = match (&self.inside, instance.status.as_str())
                        {
                            (_, status) if status != "Running" => {
                                (-1, String::new(), "Instance is not running".to_owned())
                            }
                            (Some(program), _) => program(&command),
                            (None, _) => (0, String::new(), String::new()),
                        };
                        if code == 0 {
                            let home = body["environment"]["HOME"].as_str().unwrap_or("/root");
                            for made in made_directories(&command, home) {
                                self.directories.insert((name.clone(), made));
                            }
                            // `rm -rf <path>`: the directory and everything in it is gone.
                            if let [rm, flags, gone] = command.as_slice()
                                && rm == "rm"
                                && flags == "-rf"
                            {
                                let under = |path: &str| Path::new(path).starts_with(gone);
                                self.directories.retain(|(of, made)| *of != name || !under(made));
                                instance.files.retain(|path, _| !under(path));
                            }
                        }
                        let run = self.outputs.len();
                        let log = |stream: &str| {
                            format!("/1.0/instances/{name}/logs/exec-output/exec_{run}.{stream}")
                        };
                        self.outputs.insert(log("stdout"), stdout);
                        self.outputs.insert(log("stderr"), stderr);
                        self.operation("exec", "Executing command", &json!({"return": code, "output": {"1": log("stdout"), "2": log("stderr")}}))
                    }
                    ("GET", ["snapshots"]) => ok(Value::Array(
                        instance
                            .snapshots
                            .iter()
                            .map(|(snapshot, (at, size))| {
                                json!({"name": snapshot, "created_at": at, "size": size, "stateful": false})
                            })
                            .collect(),
                    )),
                    ("POST", ["snapshots"]) => {
                        let snapshot = body["name"].as_str().unwrap_or_default().to_owned();
                        let fails = self.failures.contains_key("snapshot");
                        match instance.snapshots.entry(snapshot) {
                            std::collections::btree_map::Entry::Occupied(_) => {
                                error(409, "Snapshot already exists")
                            }
                            std::collections::btree_map::Entry::Vacant(entry) => {
                                if !fails {
                                    let at = now
                                        .duration_since(SystemTime::UNIX_EPOCH)
                                        .map_or(0, |since| {
                                            i64::try_from(since.as_secs()).unwrap_or(0)
                                        });
                                    entry.insert((crate::time::rfc3339(at), 1 << 20));
                                }
                                self.operation("snapshot", "Snapshotting instance", &Value::Null)
                            }
                        }
                    }
                    ("DELETE", ["snapshots", snapshot]) => {
                        if instance.snapshots.remove(*snapshot).is_some() {
                            self.operation("delete-snapshot", "Deleting snapshot", &Value::Null)
                        } else {
                            error(404, "Snapshot not found")
                        }
                    }
                    ("GET", ["logs", "exec-output", _]) => {
                        let output = self.outputs.get(path).cloned().unwrap_or_default();
                        return (200, output.into_bytes());
                    }
                    ("POST", ["files"]) => {
                        let mode = header("X-Incus-mode")
                            .and_then(|mode| u32::from_str_radix(mode, 8).ok())
                            .unwrap_or(0o644);
                        let id =
                            |name: &str| header(name).and_then(|id| id.parse().ok()).unwrap_or(0);
                        let pushed = PushedFile {
                            data: request.body.clone(),
                            mode,
                            owner: (id("X-Incus-uid"), id("X-Incus-gid")),
                        };
                        let target = file_path();
                        let parent = target.rsplit_once('/').map_or("", |(parent, _)| parent);
                        // As Incus does: it makes no directories for a file.
                        if self.has_directory(&name, &instance, parent) {
                            instance.files.insert(target, pushed);
                            ok(Value::Null)
                        } else {
                            error(404, "Not Found")
                        }
                    }
                    ("GET", ["files"]) => match instance.files.get(&file_path()) {
                        Some(file) => return (200, file.data.clone()),
                        None => error(404, "Not found"),
                    },
                    _ => error(404, "not found"),
                };
                self.instances.insert(name, instance);
                answer
            }
            _ => error(404, "not found"),
        };
        (status, answer.to_string().into_bytes())
    }
}

/// `path` with the links among its directories followed, as the kernel follows them: a link's
/// target is taken from the directory the link is in.
fn through_links(links: &BTreeMap<PathBuf, PathBuf>, path: &Path) -> PathBuf {
    let mut path = path.to_owned();
    for _ in 0..8 {
        let Some((link, target)) = links.iter().find(|(link, _)| path.starts_with(link)) else {
            break;
        };
        let rest = path.strip_prefix(link).map(Path::to_owned).unwrap_or_default();
        let base = link.parent().unwrap_or(Path::new("/")).join(target);
        path = if rest.as_os_str().is_empty() { base } else { base.join(rest) };
    }
    path
}

/// An HTTP request as the fake Incus reads it off a connection.
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    /// The request in `bytes`, once all of it has arrived.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let split = bytes.windows(4).position(|window| window == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&bytes[..split]).ok()?;
        let mut lines = head.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
        let headers: Vec<(String, String)> = lines
            .filter_map(|line| line.split_once(": "))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        let length = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.parse::<usize>().ok())
            .unwrap_or(0);
        let body = bytes.get(split + 4..split + 4 + length)?.to_vec();
        Some(Self { method, path, headers, body })
    }
}

/// A connection to the fake Incus: what is written is the request, what is read its answer.
struct FakeConn {
    state: Arc<Mutex<State>>,
    written: Vec<u8>,
    answer: Option<std::io::Cursor<Vec<u8>>>,
}

impl std::fmt::Debug for FakeConn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FakeConn")
    }
}

impl io::Write for FakeConn {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl io::Read for FakeConn {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.answer.is_none() {
            let request = Request::parse(&self.written)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an HTTP request"))?;
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.incus.requests.push(format!("{} {}", request.method, request.path));
            let (status, body) = if let Some((status, body)) = &state.incus.recorded {
                (*status, body.clone().into_bytes())
            } else {
                let now = state.now;
                state.incus.answer(&request, now)
            };
            let mut answer =
                format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n", body.len())
                    .into_bytes();
            answer.extend(body);
            self.answer = Some(std::io::Cursor::new(answer));
        }
        self.answer.as_mut().map_or(Ok(0), |answer| answer.read(buffer))
    }
}

impl Conn for FakeConn {
    fn set_timeout(&mut self, _: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

struct File {
    data: Vec<u8>,
    mode: u32,
    owner: (u32, u32),
}

struct State {
    files: BTreeMap<PathBuf, File>,
    dirs: BTreeSet<PathBuf>,
    /// Directories given to someone other than root.
    dir_owners: BTreeMap<PathBuf, (u32, u32)>,
    links: BTreeMap<PathBuf, PathBuf>,
    env: BTreeMap<String, String>,
    now: SystemTime,
    programs: Vec<(String, Program)>,
    ran: Vec<Command>,
    incus: FakeIncus,
    counter: u8,
    /// What else happens on the machine while a command waits ([`FakeSystem::meanwhile`]).
    meanwhile: Vec<Meanwhile>,
    /// What the next command is given on its standard input ([`FakeSystem::set_stdin`]).
    stdin: Vec<u8>,
}

/// Something that happens on the fake machine while a command sleeps.
type Meanwhile = Arc<dyn Fn(&FakeSystem) + Send + Sync>;

impl State {
    /// What `ssh-keygen -t <kind> -C <comment> -f <file>` leaves behind: both halves of a key
    /// named after the file, so that a step after it finds them, as on a real machine.
    fn make_key(&mut self, args: &[String]) {
        let after = |flag: &str| args.iter().skip_while(|arg| *arg != flag).nth(1);
        let (Some(kind), Some(file)) = (after("-t"), after("-f")) else { return };
        let name = file.rsplit('/').next().unwrap_or_default();
        let name = name.split('_').next().unwrap_or_default().to_uppercase();
        let comment = after("-C").map(String::as_str).unwrap_or_default();
        let public = format!("ssh-{kind} AAAAFAKEGATEWAY{name}KEY {comment}\n");
        for (path, data, mode) in [
            (file.clone(), "FAKE private key\n".to_owned(), 0o600),
            (format!("{file}.pub"), public, 0o644),
        ] {
            let made = File { data: data.into_bytes(), mode, owner: (0, 0) };
            self.files.insert(PathBuf::from(path), made);
        }
    }
}

/// The machine in memory. It starts empty: no files, no programs, 2026-09-21 on the clock, and
/// an Incus with no instances.
pub struct FakeSystem {
    state: Arc<Mutex<State>>,
}

impl Default for FakeSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeSystem {
    /// An empty machine.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                files: BTreeMap::new(),
                dirs: BTreeSet::new(),
                dir_owners: BTreeMap::new(),
                links: BTreeMap::new(),
                env: BTreeMap::new(),
                now: SystemTime::UNIX_EPOCH + Duration::from_secs(1_790_000_000),
                programs: Vec::new(),
                ran: Vec::new(),
                incus: FakeIncus::new(),
                counter: 0,
                meanwhile: Vec::new(),
                stdin: Vec::new(),
            })),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts a file on the machine, with mode 0644.
    pub fn put(&self, path: &str, data: impl AsRef<[u8]>) {
        self.state().files.insert(
            PathBuf::from(path),
            File { data: data.as_ref().to_vec(), mode: 0o644, owner: (0, 0) },
        );
    }

    /// Sets the permission bits of a file that is there.
    pub fn set_mode_of(&self, path: &str, mode: u32) {
        if let Some(file) = self.state().files.get_mut(Path::new(path)) {
            file.mode = mode;
        }
    }

    /// Gives a file that is there to a user and a group.
    pub fn set_owner_of(&self, path: &str, owner: (u32, u32)) {
        if let Some(file) = self.state().files.get_mut(Path::new(path)) {
            file.owner = owner;
        }
    }

    /// Gives the next command that reads its standard input `input`, once.
    pub fn set_stdin(&self, input: impl Into<Vec<u8>>) {
        self.state().stdin = input.into();
    }

    /// Sets a variable of the environment.
    pub fn set_env(&self, name: &str, value: &str) {
        self.state().env.insert(name.to_owned(), value.to_owned());
    }

    /// Sets the clock.
    pub fn set_now(&self, now: SystemTime) {
        self.state().now = now;
    }

    /// Installs a program. Handlers of the same program are asked newest first, until one
    /// answers; a program without an answer cannot be run, as if it were not installed.
    pub fn program(
        &self,
        name: &str,
        handler: impl Fn(&Command) -> Option<Output> + Send + 'static,
    ) {
        self.state().programs.insert(0, (name.to_owned(), Box::new(handler)));
    }

    /// What another process does while a command on this machine sleeps (the gateway writing a
    /// file the command waits for): `happen` is called after each sleep, with the machine.
    pub fn meanwhile(&self, happen: impl Fn(&Self) + Send + Sync + 'static) {
        self.state().meanwhile.push(Arc::new(happen));
    }

    /// Installs a program that always succeeds, printing `stdout`.
    pub fn prints(&self, name: &str, stdout: &str) {
        let stdout = stdout.as_bytes().to_vec();
        self.program(name, move |_| {
            Some(Output { code: Some(0), stdout: stdout.clone(), ..Output::default() })
        });
    }

    /// Every program run so far, in order.
    #[must_use]
    pub fn ran(&self) -> Vec<Command> {
        self.state().ran.clone()
    }

    /// Every file on the machine by path, as text, with its mode.
    #[must_use]
    pub fn files(&self) -> BTreeMap<String, (u32, String)> {
        let state = self.state();
        state
            .files
            .iter()
            .map(|(path, file)| {
                (
                    path.to_string_lossy().into_owned(),
                    (file.mode, String::from_utf8_lossy(&file.data).into_owned()),
                )
            })
            .collect()
    }

    /// The user and group ids that own a file; `None` when it is not there.
    #[must_use]
    pub fn owner(&self, path: &str) -> Option<(u32, u32)> {
        self.state().files.get(Path::new(path)).map(|file| file.owner)
    }

    /// The text of a file; `None` when it is not there.
    #[must_use]
    pub fn text(&self, path: &str) -> Option<String> {
        self.state()
            .files
            .get(Path::new(path))
            .map(|file| String::from_utf8_lossy(&file.data).into_owned())
    }

    /// Looks at or changes the fake Incus.
    pub fn incus<T>(&self, with: impl FnOnce(&mut FakeIncus) -> T) -> T {
        with(&mut self.state().incus)
    }
}

fn missing(what: &dyn std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{what}: not on the fake machine"))
}

impl System for FakeSystem {
    fn run(&self, command: &Command) -> io::Result<Output> {
        let mut state = self.state();
        state.ran.push(command.clone());
        let output = state
            .programs
            .iter()
            .filter(|(name, _)| *name == command.program)
            .find_map(|(_, handler)| handler(command))
            .ok_or_else(|| missing(&command.program))?;
        if command.program == "ssh-keygen" && output.success() {
            state.make_key(&command.args);
        }
        Ok(output)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let state = self.state();
        state
            .files
            .get(path)
            .or_else(|| state.files.get(&through_links(&state.links, path)))
            .map(|file| file.data.clone())
            .ok_or_else(|| missing(&path.display()))
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        let state = self.state();
        let mut names = BTreeSet::new();
        // Links are entries of their directory too, as on a real file system.
        for candidate in state.files.keys().chain(&state.dirs).chain(state.links.keys()) {
            if let Ok(rest) = candidate.strip_prefix(path)
                && let Some(first) = rest.components().next()
            {
                names.insert(first.as_os_str().to_string_lossy().into_owned());
            }
        }
        if names.is_empty() && !state.dirs.contains(path) {
            return Err(missing(&path.display()));
        }
        Ok(names.into_iter().collect())
    }

    fn exists(&self, path: &Path) -> bool {
        let state = self.state();
        let there = |path: &Path| {
            state.files.contains_key(path)
                || state.dirs.contains(path)
                || state.files.keys().chain(&state.dirs).any(|other| other.starts_with(path))
        };
        there(path) || there(&through_links(&state.links, path))
    }

    fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        let state = self.state();
        let now = state.now;
        if let Some(file) = state.files.get(path) {
            let size = file.data.len() as u64;
            let (uid, gid) = file.owner;
            return Ok(Metadata {
                kind: FileKind::File,
                size,
                mode: file.mode,
                uid,
                gid,
                mtime: now,
            });
        }
        let is_dir = state.dirs.contains(path)
            || state.files.keys().chain(&state.dirs).any(|other| other.starts_with(path));
        if is_dir {
            let (uid, gid) = state.dir_owners.get(path).copied().unwrap_or((0, 0));
            Ok(Metadata { kind: FileKind::Dir, size: 0, mode: 0o755, uid, gid, mtime: now })
        } else {
            Err(missing(&path.display()))
        }
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        self.state().links.get(path).cloned().ok_or_else(|| missing(&path.display()))
    }

    fn write(&self, path: &Path, data: &[u8], mode: u32) -> io::Result<()> {
        let mut state = self.state();
        let owner = state.files.get(path).map_or((0, 0), |file| file.owner);
        state.files.insert(path.to_owned(), File { data: data.to_vec(), mode, owner });
        Ok(())
    }

    fn append(&self, path: &Path, data: &[u8], mode: u32) -> io::Result<()> {
        let mut state = self.state();
        let file = state.files.entry(path.to_owned()).or_insert(File {
            data: Vec::new(),
            mode,
            owner: (0, 0),
        });
        file.data.extend_from_slice(data);
        Ok(())
    }

    fn create_dir_all(&self, path: &Path, _mode: u32) -> io::Result<()> {
        self.state().dirs.insert(path.to_owned());
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let mut state = self.state();
        state.files.remove(path);
        state.links.remove(path);
        Ok(())
    }

    fn symlink(&self, target: &Path, path: &Path) -> io::Result<()> {
        self.state().links.insert(path.to_owned(), target.to_owned());
        Ok(())
    }

    fn set_mode(&self, path: &Path, mode: u32) -> io::Result<()> {
        match self.state().files.get_mut(path) {
            Some(file) => {
                file.mode = mode;
                Ok(())
            }
            None => Err(missing(&path.display())),
        }
    }

    fn set_owner(&self, path: &Path, uid: u32, gid: u32) -> io::Result<()> {
        let mut state = self.state();
        if let Some(file) = state.files.get_mut(path) {
            file.owner = (uid, gid);
            return Ok(());
        }
        let is_dir = state.dirs.contains(path)
            || state.files.keys().chain(&state.dirs).any(|other| other.starts_with(path));
        if !is_dir {
            return Err(missing(&path.display()));
        }
        state.dir_owners.insert(path.to_owned(), (uid, gid));
        Ok(())
    }

    fn connect_unix(&self, path: &Path) -> io::Result<Box<dyn Conn>> {
        let state = self.state();
        if path != state.incus.socket || state.incus.version.is_none() {
            return Err(io::Error::new(io::ErrorKind::ConnectionRefused, "connection refused"));
        }
        Ok(Box::new(FakeConn { state: Arc::clone(&self.state), written: Vec::new(), answer: None }))
    }

    fn env(&self, name: &str) -> Option<String> {
        self.state().env.get(name).cloned()
    }

    fn now(&self) -> SystemTime {
        self.state().now
    }

    /// The fake machine's monotonic clock is its clock.
    fn monotonic(&self) -> Duration {
        self.state().now.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default()
    }

    /// Nobody waits on the fake machine: its clock moves on instead, and what happens
    /// meanwhile ([`FakeSystem::meanwhile`]) happens.
    fn sleep(&self, duration: Duration) {
        let meanwhile = {
            let mut state = self.state();
            state.now += duration;
            state.meanwhile.clone()
        };
        for happen in meanwhile {
            happen(self);
        }
    }

    /// Bytes that count up from 1: the same "secrets" on every run.
    fn stdin(&self) -> Vec<u8> {
        std::mem::take(&mut self.state().stdin)
    }

    fn random_bytes(&self, count: usize) -> io::Result<Vec<u8>> {
        let mut state = self.state();
        Ok((0..count)
            .map(|_| {
                state.counter = state.counter.wrapping_add(1);
                state.counter
            })
            .collect())
    }
}
