//! moi's `host::Host`: a copy of the trait and its types from `src/host.rs` of
//! github.com/prabhask5/moi, refreshed when moi changes it. Everything below the imports is
//! moi's text, unchanged, so that what compiles against this compiles against moi.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What a path is (after or without following symlinks, see [`Host::metadata`] / [`Host::symlink_metadata`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    File,
    Dir,
    Symlink,
    Other,
}

/// The parts of `stat` moi uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub kind: FileKind,
    pub size: u64,
    /// Permission bits only (`0o7777` mask).
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime: SystemTime,
    pub inode: u64,
    /// Device the file is on: differs between filesystems (used to stay on one).
    pub dev: u64,
}

/// Space and inode usage of a filesystem, in the filesystem's own block units (`statvfs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FsUsage {
    pub blocks: u64,
    /// Free blocks, including those reserved for root.
    pub blocks_free: u64,
    /// Free blocks an unprivileged process may use.
    pub blocks_available: u64,
    pub inodes: u64,
    pub inodes_free: u64,
}

/// An external command to run. Built with the chained setters; never goes through a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub stdin: Option<Vec<u8>>,
    pub timeout: Option<Duration>,
}

impl Cmd {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            stdin: None,
            timeout: None,
        }
    }

    #[must_use]
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    #[must_use]
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Extra environment variable for the child (values are never part of [`Cmd::line`]).
    #[must_use]
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    #[must_use]
    pub fn stdin(mut self, data: Vec<u8>) -> Self {
        self.stdin = Some(data);
        self
    }

    /// Kill the command if it runs longer than this.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Program and arguments joined by single spaces: the key fixtures use for canned outputs, and what
    /// error messages show.
    pub fn line(&self) -> String {
        let mut line = self.program.clone();
        for a in &self.args {
            line.push(' ');
            line.push_str(a);
        }
        line
    }
}

/// Result of a finished (or killed) command.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CmdOutput {
    /// Exit code; `128 + signal` when killed by a signal.
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// True when the command was killed because it exceeded [`Cmd::timeout`].
    pub timed_out: bool,
}

impl CmdOutput {
    pub fn success(&self) -> bool {
        self.status == 0 && !self.timed_out
    }

    pub fn stdout_str(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.stdout)
    }

    pub fn stderr_str(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.stderr)
    }
}

/// A connected stream socket (the Docker engine's unix socket).
pub trait Conn: io::Read + io::Write + Send + fmt::Debug {
    /// Fail reads and writes that block longer than this; `None` waits forever.
    fn set_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()>;

    /// Say that nothing more will be written (the other side sees end of input); reading goes on.
    fn close_write(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Fixture connections stand in for the TLS layer as well: `Some(outcome)` is how the handshake went,
    /// and the connection then carries plain HTTP. A real socket returns `None` and gets a real handshake.
    fn fake_tls(&mut self) -> Option<io::Result<()>> {
        None
    }
}

/// A watch on directories: tells which path in one of them changed (inotify).
pub trait Watch: Send + fmt::Debug {
    /// Also watch this directory (one that appeared inside a watched one).
    fn add(&mut self, dir: &Path) -> io::Result<()>;

    /// Wait for the next change and return the path it happened to. A file being created, written,
    /// renamed in or out, deleted or re-attributed counts; reading does not.
    fn next(&mut self) -> io::Result<PathBuf>;
}

/// A listening unix socket (the daemon's `/run/moi.sock`).
pub trait Listener: Send + fmt::Debug {
    /// Wait for the next connection.
    fn accept(&self) -> io::Result<Box<dyn Conn>>;
}

/// The operating system as moi sees it.
pub trait Host: fmt::Debug + Send + Sync {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        String::from_utf8(self.read(path)?).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not valid UTF-8", path.display()),
            )
        })
    }

    /// Open a file for reading it piece by piece (archives and databases do not fit in memory).
    fn open(&self, path: &Path) -> io::Result<Box<dyn io::Read + Send>>;

    /// Create (or empty) a file and write it piece by piece. Not atomic: for files in a directory that
    /// is itself new, or that nothing reads until they are complete.
    fn create(&self, path: &Path, mode: u32) -> io::Result<Box<dyn io::Write + Send>>;

    /// Add to the end of a file, creating it with `mode` if it is not there (log files).
    fn append(&self, path: &Path, data: &[u8], mode: u32) -> io::Result<()>;

    /// Take an exclusive lock that lasts until the returned guard is dropped (or the process ends).
    /// `None` when someone else holds it.
    fn lock(&self, path: &Path) -> io::Result<Option<Box<dyn std::any::Any + Send>>>;

    /// `stat`: follows symlinks.
    fn metadata(&self, path: &Path) -> io::Result<Metadata>;

    /// `lstat`: describes a symlink itself.
    fn symlink_metadata(&self, path: &Path) -> io::Result<Metadata>;

    /// Target of a symlink, exactly as stored (may be absolute inside the host, or relative).
    fn read_link(&self, path: &Path) -> io::Result<PathBuf>;

    /// Entry names of a directory, sorted.
    fn read_dir(&self, path: &Path) -> io::Result<Vec<String>>;

    /// True if the path exists (a dangling symlink exists).
    fn exists(&self, path: &Path) -> bool {
        self.symlink_metadata(path).is_ok()
    }

    /// Write a file atomically (temp file in the same directory, then rename) with these permission bits.
    fn write(&self, path: &Path, data: &[u8], mode: u32) -> io::Result<()>;

    /// Create a directory and its missing parents; directories it creates get `mode`.
    fn create_dir_all(&self, path: &Path, mode: u32) -> io::Result<()>;

    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// Remove an empty directory.
    fn remove_dir(&self, path: &Path) -> io::Result<()>;

    /// Create a symlink at `path` pointing to `target` (stored as given), replacing a file or symlink
    /// already there.
    fn symlink(&self, target: &Path, path: &Path) -> io::Result<()>;

    /// `chmod`.
    fn set_mode(&self, path: &Path, mode: u32) -> io::Result<()>;

    /// `chown`.
    fn set_owner(&self, path: &Path, uid: u32, gid: u32) -> io::Result<()>;

    /// Where a host path really is on this machine's filesystem, for libraries that need a path to open
    /// (SQLite, gitoxide). The file itself may not exist yet; its directory must.
    fn real_path(&self, path: &Path) -> io::Result<PathBuf>;

    /// Run an external command and wait for it. A non-zero exit is not an error; failing to start is.
    fn run(&self, cmd: &Cmd) -> io::Result<CmdOutput>;

    /// Run a command attached to the user's terminal (an editor) and return its exit code.
    fn run_interactive(&self, cmd: &Cmd) -> io::Result<i32>;

    /// Connect to a unix stream socket (Docker's `/var/run/docker.sock`).
    fn connect_unix(&self, path: &Path) -> io::Result<Box<dyn Conn>>;

    /// Ask whoever is at the terminal a question and wait for a line, at most `timeout`. `None` when
    /// nobody answers in time or there is no terminal to ask on.
    fn ask(&self, prompt: &str, timeout: Duration) -> io::Result<Option<String>>;

    /// Watch directories (not their subdirectories) for changes. Directories that do not exist are
    /// skipped. `Unsupported` where the kernel has no inotify.
    fn watch(&self, dirs: &[PathBuf]) -> io::Result<Box<dyn Watch>>;

    /// Listen on a unix stream socket at `path` with these permission bits, replacing a socket file a
    /// previous run left there.
    fn listen_unix(&self, path: &Path, mode: u32) -> io::Result<Box<dyn Listener>>;

    /// Tell the service manager something (`READY=1`, `WATCHDOG=1`, `STATUS=…`: sd_notify). Returns
    /// `false` when nobody is listening (not started by systemd).
    fn notify(&self, state: &str) -> io::Result<bool>;

    /// Usage of the filesystem `path` is on (`statvfs`). May block on a hung mount: callers that probe
    /// removable or network storage run it with a timeout.
    fn statvfs(&self, path: &Path) -> io::Result<FsUsage>;

    /// Connect to a TCP port (outbound HTTP: Uptime Kuma, the share bucket, probes). `timeout` bounds
    /// the connection attempt.
    fn connect_tcp(&self, host: &str, port: u16, timeout: Duration) -> io::Result<Box<dyn Conn>>;

    /// Addresses of a host name from the system resolver, waiting at most `timeout`. An address literal
    /// is returned as it is.
    fn resolve(&self, name: &str, timeout: Duration) -> io::Result<Vec<std::net::IpAddr>>;

    /// Wait.
    fn sleep(&self, duration: Duration);

    /// A clock that only moves forward, for measuring how long something took.
    fn monotonic(&self) -> Duration;

    /// Bytes from the system's random source (object keys of shared links).
    fn random_bytes(&self, count: usize) -> io::Result<Vec<u8>>;

    fn now(&self) -> SystemTime;

    fn env(&self, name: &str) -> Option<String>;

    /// Send one entry to the systemd journal (native protocol fields, see `log`).
    fn journal(&self, fields: &[(String, String)]) -> io::Result<()>;
}
