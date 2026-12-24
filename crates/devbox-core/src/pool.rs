//! How full the storage pool under the VM is: for `devbox status`, `devbox doctor` and
//! `devbox up`. The gateway works out the same in Go
//! (`internal/pool`) for the health and the sleep; both run the cases in `tests/fixtures/pool`.
//!
//! Incus answers for a pool with numbers that mean different things: for `btrfs` and `dir`
//! the file system's free blocks, for `zfs` the dataset's used and available bytes, for `lvm`
//! the thin pool's data. They are taken as they are, but for btrfs: its free blocks include the
//! room inside metadata chunks and say nothing of whether a new chunk can still be made, so a
//! btrfs that refuses every write can look half empty (ARCHITECTURE.md § Outside programs).
//! There btrfs's own count decides, read from `/sys/fs/btrfs`; without it Incus's number is
//! only the most there can be.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::incus::{Incus, Instance};
use crate::system::{Command, System};

/// One GiB in bytes.
pub const GIB: u64 = 1 << 30;
/// The most that is kept free for a day of work ([`Space::build`]).
pub(crate) const BUILD_MOST: u64 = 10 * GIB;
/// The metadata btrfs must still have room for, beyond its global reserve, before the pool
/// counts as full: one of its small metadata chunks. With less, and nothing unallocated to make
/// a new chunk from, writes fail whatever is free for data.
pub(crate) const METADATA_FLOOR: u64 = 256 << 20;

/// How far [`Space::free`] can be trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Known {
    /// `free` is what can still be written.
    Yes,
    /// No more than `free` can be written, and maybe less: btrfs, without its own count.
    AtMost,
    /// Nothing is known: Incus gave no size.
    No,
}

/// What holds [`Space::free`] below the pool's own count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cap {
    /// btrfs has no room left for metadata: nothing can be written.
    Metadata,
    /// The pool is a file, and the disk under it has less room.
    File,
}

/// btrfs's own count, from `/sys/fs/btrfs/<uuid>/allocation`: per kind of chunk, the bytes it
/// can hold, the bytes in use, and the bytes of the device it takes (twice the first for DUP).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Btrfs {
    /// What the data chunks can hold.
    pub data_total: u64,
    /// What is in them.
    pub data_used: u64,
    /// What they take of the device.
    pub data_disk: u64,
    /// What the metadata chunks can hold.
    pub meta_total: u64,
    /// What is in them.
    pub meta_used: u64,
    /// What they take of the device.
    pub meta_disk: u64,
    /// What the system chunks take of the device.
    pub system_disk: u64,
    /// `global_rsv_size`: metadata set aside for btrfs itself.
    pub reserve: u64,
}

/// The disk under a pool that is a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct File {
    /// What is free in the file system that holds the file.
    pub host_free: u64,
    /// The file's size; 0 when the file cannot be looked at.
    #[serde(default)]
    pub size: u64,
    /// How much of it is written out already.
    #[serde(default)]
    pub on_disk: u64,
}

/// Everything the measure is made from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Input {
    /// Incus's driver: `btrfs`, `zfs`, `lvm`, `dir`, …
    pub driver: String,
    /// The pool's size, from Incus; 0 when it does not say.
    pub total: u64,
    /// What is in use, as Incus counts it.
    pub used: u64,
    /// btrfs's own count, when it could be read.
    #[serde(default)]
    pub btrfs: Option<Btrfs>,
    /// The disk under the pool's file, for a pool in a file.
    #[serde(default)]
    pub file: Option<File>,
}

/// How full a pool is, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    /// Its size.
    pub total: u64,
    /// What is in use, as Incus counts it.
    pub used: u64,
    /// What can still be written, as far as `known` says.
    pub free: u64,
    /// How far `free` can be trusted.
    pub known: Known,
    /// What holds `free` below the pool's own count.
    pub cap: Option<Cap>,
}

/// How many bytes of the device one byte in a chunk takes: 1 for single, 2 for DUP and RAID1.
fn copies(disk: u64, total: u64, otherwise: u64) -> u64 {
    (disk + total / 2).checked_div(total).map_or(otherwise, |copies| copies.max(1))
}

/// Makes one measure of what Incus and the file system say.
#[must_use]
pub fn measure(input: &Input) -> Space {
    if input.total == 0 {
        return Space { total: 0, used: 0, free: 0, known: Known::No, cap: None };
    }
    let mut space = Space {
        total: input.total,
        used: input.used,
        free: input.total.saturating_sub(input.used),
        known: Known::Yes,
        cap: None,
    };
    match (&input.btrfs, input.driver == "btrfs") {
        (_, false) => {}
        (None, true) => space.known = Known::AtMost,
        (Some(b), true) => {
            let unallocated = input.total.saturating_sub(b.data_disk + b.meta_disk + b.system_disk);
            let mut data = b.data_total.saturating_sub(b.data_used)
                + unallocated / copies(b.data_disk, b.data_total, 1);
            let metadata = b.meta_total.saturating_sub(b.meta_used + b.reserve)
                + unallocated / copies(b.meta_disk, b.meta_total, 2);
            if metadata < METADATA_FLOOR {
                data = 0;
                space.cap = Some(Cap::Metadata);
            }
            space.free = space.free.min(data);
        }
    }
    if let Some(file) = &input.file {
        // What the file may still take from the disk under it: all that is free in the pool when
        // the file cannot be looked at, else the part of it that was never written.
        let grows = if file.size > 0 {
            file.size.saturating_sub(file.on_disk)
        } else {
            input.total.saturating_sub(input.used)
        };
        if file.host_free < grows && file.host_free < space.free {
            space.free = file.host_free;
            space.cap = Some(Cap::File);
        }
    }
    space
}

impl Space {
    /// What a day of heavy building may write: 10 GiB, or a tenth of a pool smaller than
    /// 100 GiB. A clean build tree of a large Rust or C++ project with a container image or two
    /// is a few GiB, and on a pool that copies on write, any snapshot of the VM keeps the old
    /// copy of everything rewritten, which doubles it.
    #[must_use]
    pub fn build(&self) -> u64 {
        BUILD_MOST.min(self.total / 10)
    }

    /// Whether the pool is nearly full: less is free than the next sleep needs (`need`, the
    /// VM's whole memory) and a day of building. Once it was low it stays low until half a day
    /// more is free again, so that a pool at the limit does not raise and end the alarm by
    /// turns. A pool nothing is known of is not low.
    #[must_use]
    pub fn low(&self, need: u64, was_low: bool) -> bool {
        let limit = need + self.build() + if was_low { self.build() / 2 } else { 0 };
        self.known != Known::No && self.free < limit
    }

    /// Whether `need` bytes can still be written. A pool nothing is known of is not said to be
    /// too full.
    #[must_use]
    pub fn fits(&self, need: u64) -> bool {
        self.known == Known::No || self.free >= need
    }
}

/// A size as Incus writes one (`8GiB`, `4096MiB`, `2GB`, `1073741824`) in bytes; `None` for what
/// is not a size, such as a percentage of the host's memory.
#[must_use]
pub fn bytes(size: &str) -> Option<u64> {
    let size = size.trim();
    let digits = size.find(|c: char| !c.is_ascii_digit()).unwrap_or(size.len());
    let number: u64 = size[..digits].parse().ok()?;
    let unit: u64 = match size[digits..].trim() {
        "" | "B" => 1,
        "kB" => 1_000,
        "MB" => 1_000_000,
        "GB" => 1_000_000_000,
        "TB" => 1_000_000_000_000,
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        "TiB" => 1 << 40,
        _ => return None,
    };
    number.checked_mul(unit)
}

/// Bytes as people read them: `3.2 GiB`.
#[must_use]
pub fn gib(bytes: u64) -> String {
    let tenths = (u128::from(bytes) * 10 + u128::from(GIB) / 2) / u128::from(GIB);
    format!("{}.{} GiB", tenths / 10, tenths % 10)
}

/// The pool under an instance, as it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pool {
    /// Its name in Incus.
    pub name: String,
    /// Its driver; empty when Incus could not be asked.
    pub driver: String,
    /// Its `source`: for a pool in a file, the file's path.
    pub source: Option<String>,
    /// How full it is.
    pub space: Space,
    /// What the instance's next sleep writes: its memory, or 0 when that is saved already or
    /// is not saved at all.
    pub sleep: u64,
    /// Why Incus could not be asked.
    pub error: Option<String>,
}

impl Pool {
    /// Whether it is nearly full ([`Space::low`], by the limit that starts the alarm).
    #[must_use]
    pub fn low(&self) -> bool {
        self.space.low(self.sleep, false)
    }

    /// `61.2 GiB used of 100.0 GiB, 38.8 GiB free (pool default, btrfs)`, or what is not known.
    #[must_use]
    pub fn summary(&self) -> String {
        let place = if self.driver.is_empty() {
            format!("pool {}", self.name)
        } else {
            format!("pool {}, {}", self.name, self.driver)
        };
        let free = gib(self.space.free);
        let why = match self.space.cap {
            Some(Cap::Metadata) => ": btrfs has no room left for metadata",
            Some(Cap::File) => ": the disk under the pool's file has no more",
            None => "",
        };
        match self.space.known {
            Known::No => match &self.error {
                Some(error) => format!("unknown ({place}): {error}"),
                None => format!("unknown ({place}): Incus does not say how full it is"),
            },
            Known::AtMost => format!(
                "{} used of {}, at most {free} free ({place}); how much of that btrfs can still write is unknown: its own count could not be read",
                gib(self.space.used),
                gib(self.space.total)
            ),
            Known::Yes => format!(
                "{} used of {}, {free} free{why} ({place})",
                gib(self.space.used),
                gib(self.space.total)
            ),
        }
    }

    /// What `status --json` holds of it.
    #[must_use]
    pub fn report(&self) -> Value {
        json!({
            "name": self.name,
            "driver": Some(&self.driver).filter(|driver| !driver.is_empty()),
            "known": self.space.known,
            "totalBytes": self.space.total,
            "usedBytes": self.space.used,
            "freeBytes": self.space.free,
            "cap": self.space.cap,
            "low": self.low(),
            "sleepBytes": self.sleep,
            "sleepFits": self.space.fits(self.sleep),
            "error": self.error,
        })
    }
}

/// The root disk's pool of an instance, as Incus names it.
#[must_use]
pub fn name_of(instance: &Instance) -> &str {
    instance
        .expanded_devices
        .values()
        .find(|device| device.get("path").is_some_and(|path| path == "/"))
        .and_then(|root| root.get("pool"))
        .map_or("default", String::as_str)
}

/// Looks at the pool under `instance`: asks Incus, and reads what the host says of a btrfs and
/// of the disk under a pool's file. `saves_memory` is whether a sleep saves the VM's memory
/// (`sleep.mode = "stateful"`). Nothing is changed, and the VM is not asked.
#[must_use]
pub fn look(system: &dyn System, incus: &Incus, instance: &Instance, saves_memory: bool) -> Pool {
    let saved = instance.status == "Stopped" && instance.stateful;
    let memory = instance.expanded_config.get("limits.memory").and_then(|size| bytes(size));
    let sleep = if saves_memory && !saved { memory.unwrap_or(0) } else { 0 };
    Pool { sleep, ..look_at(system, incus, name_of(instance)) }
}

/// [`look`] at the pool named `name`, with no instance whose sleep would write to it.
#[must_use]
pub(crate) fn look_at(system: &dyn System, incus: &Incus, name: &str) -> Pool {
    let name = name.to_owned();
    let mut input = Input::default();
    let mut source = None;
    let mut error = None;
    match incus.pool(&name) {
        Ok(Some(found)) => {
            input.driver = found.driver;
            (input.total, input.used) = found.space.unwrap_or((0, 0));
            if input.driver == "btrfs" {
                input.btrfs = btrfs_count(system, &name);
            }
            input.file = found.source.as_deref().and_then(|source| file_under(system, source));
            source = found.source;
        }
        Ok(None) => error = Some(format!("Incus has no storage pool {name}")),
        Err(problem) => error = Some(problem.to_string()),
    }
    Pool { driver: input.driver.clone(), space: measure(&input), name, source, sleep: 0, error }
}

fn text(system: &dyn System, path: &Path) -> Option<String> {
    system.read(path).ok().map(|data| String::from_utf8_lossy(&data).trim().to_owned())
}

/// btrfs's own count of the pool's file system: the one mounted at Incus's place for the pool,
/// else the one with the pool's name as its label (Incus labels what it makes).
fn btrfs_count(system: &dyn System, name: &str) -> Option<Btrfs> {
    let root = Path::new("/sys/fs/btrfs");
    let mounts = text(system, Path::new("/proc/self/mountinfo")).unwrap_or_default();
    let place = format!("/storage-pools/{name}");
    // "36 25 0:31 / /var/lib/incus/storage-pools/default rw - btrfs /dev/loop0 rw,…"
    let device = mounts.lines().rev().find_map(|line| {
        let (before, after) = line.split_once(" - ")?;
        let mut source = after.split_whitespace();
        let at = before.split_whitespace().nth(4)?;
        (source.next()? == "btrfs" && at.ends_with(&place))
            .then(|| source.next().map(|device| device.rsplit('/').next().unwrap_or(device)))?
    });
    let ids = system.read_dir(root).ok()?;
    let uuid = ids.iter().find(|id| match device {
        Some(device) => system
            .read_dir(&root.join(id).join("devices"))
            .is_ok_and(|devices| devices.iter().any(|found| found == device)),
        None => text(system, &root.join(id).join("label")).as_deref() == Some(name),
    })?;
    let read = |file: &str| -> Option<u64> {
        text(system, &root.join(uuid).join("allocation").join(file))?.parse().ok()
    };
    Some(Btrfs {
        data_total: read("data/total_bytes")?,
        data_used: read("data/bytes_used")?,
        data_disk: read("data/disk_total")?,
        meta_total: read("metadata/total_bytes")?,
        meta_used: read("metadata/bytes_used")?,
        meta_disk: read("metadata/disk_total")?,
        system_disk: read("system/disk_total")?,
        reserve: read("global_rsv_size")?,
    })
}

fn stat(system: &dyn System, args: &[&str]) -> Option<Vec<u64>> {
    let command = Command::new("stat", args.iter().copied()).timeout(Duration::from_secs(10));
    let output = system.run(&command).ok().filter(crate::system::Output::success)?;
    output.text().split_whitespace().map(|number| number.parse().ok()).collect()
}

/// The size of the disk under a pool that is a file, with what [`File`] says of it.
pub(crate) fn disk_under(system: &dyn System, source: &str) -> Option<(u64, File)> {
    let file = file_under(system, source)?;
    let dir = Path::new(source).parent()?.to_string_lossy().into_owned();
    let sizes = stat(system, &["--file-system", "--format", "%S %b", &dir])?;
    Some((sizes.first()?.checked_mul(*sizes.get(1)?)?, file))
}

/// The disk under a pool that is a file (Incus's default: a sparse file under its own
/// directory, named by the pool's `source`): how much is free there, the file's size and how
/// much of it is written out, from `stat`. `None` for a pool that is not a file.
fn file_under(system: &dyn System, source: &str) -> Option<File> {
    if !source.starts_with('/') || source.starts_with("/dev/") {
        return None;
    }
    let sizes = stat(system, &["--format", "%s %b %B", source]);
    let is_file = system
        .metadata(Path::new(source))
        .is_ok_and(|found| found.kind == crate::system::FileKind::File);
    let named_img = Path::new(source).extension().is_some_and(|extension| extension == "img");
    if !(is_file || named_img) {
        return None; // a directory, or something else that is not a pool's file
    }
    let dir = Path::new(source).parent()?.to_string_lossy().into_owned();
    let free = stat(system, &["--file-system", "--format", "%S %f", &dir])?;
    let host_free = free.first()?.checked_mul(*free.get(1)?)?;
    let (size, on_disk) = match sizes.as_deref() {
        Some([size, blocks, block]) if is_file => (*size, blocks.saturating_mul(*block)),
        _ => (0, 0),
    };
    Some(File { host_free, size, on_disk })
}
