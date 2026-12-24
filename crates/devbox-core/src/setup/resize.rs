//! Another size for a devbox that is there: `devbox up --cpu 4 --memory 8GiB --disk 100GiB`, or
//! `--disk auto`.
//!
//! Incus gives a VM its CPUs, its memory and a larger disk when it starts, and memory that was
//! saved cannot be restored into another size. So the VM is shut down for it: at once with `--now`,
//! else at its next sleep, by the gateway, which reads what is asked for in `resize.json` and tells
//! in `resized.json` what became of it. The image grows its file system by itself when it boots.
//!
//! What is asked for is held to what the server has before anything is changed. The storage pool
//! grows when it is a file and too small for the disk; a disk is never made smaller.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use super::steps::{device_of, is_root};
use super::{Paths, SetupError, UpOptions, fail, files, read, ssh, word};
use crate::incus::{Incus, Instance};
use crate::pool::{self, GIB, Known, Pool};
use crate::system::System;

type Device = BTreeMap<String, String>;

/// How full of its size the server's disk may be when the devbox's is full, for `--disk auto`: 85%.
const FULL: (u64, u64) = (85, 100);
/// The most of the server's disk that a disk asked for by its size may lead to: 95%.
const FULLEST: (u64, u64) = (95, 100);
/// Memory the server keeps for itself beside the devbox's.
const SERVER_KEEPS: u64 = GIB;

/// The size of a VM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Size {
    pub cpu: u32,
    pub memory: String,
    pub disk: String,
}

impl Size {
    /// The size Incus says an instance has; what it does not say is Incus's default for a VM.
    pub(crate) fn of(instance: &Instance) -> Self {
        let config = |key: &str| instance.expanded_config.get(key).cloned();
        let root = device_of(&instance.expanded_devices, is_root).map(|(_, root)| root);
        Self {
            cpu: config("limits.cpu").map_or(1, |cpus| count(&cpus)),
            memory: config("limits.memory").unwrap_or_else(|| "1GiB".to_owned()),
            disk: root.and_then(|root| root.get("size")).cloned().unwrap_or("10GiB".to_owned()),
        }
    }

    /// `4 CPUs, 8GiB of memory, 100GiB of disk`.
    pub(crate) fn words(&self) -> String {
        let cpus = if self.cpu == 1 { "CPU" } else { "CPUs" };
        format!("{} {cpus}, {} of memory, {} of disk", self.cpu, self.memory, self.disk)
    }

    fn json(&self) -> Value {
        json!({"cpu": self.cpu, "memory": self.memory, "disk": self.disk})
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            cpu: u32::try_from(value["cpu"].as_u64()?).ok()?,
            memory: value["memory"].as_str()?.to_owned(),
            disk: value["disk"].as_str()?.to_owned(),
        })
    }
}

/// `limits.cpu` as a number: `4`, or CPUs named by their place (`0-3`, `0,2`).
fn count(cpus: &str) -> u32 {
    if let Ok(number) = cpus.trim().parse() {
        return number;
    }
    cpus.split(',')
        .map(|part| match part.split_once('-') {
            Some((from, to)) => {
                let (from, to): (u32, u32) =
                    (from.trim().parse().unwrap_or(0), to.trim().parse().unwrap_or(0));
                to.saturating_sub(from) + 1
            }
            None => 1,
        })
        .sum()
}

/// How the VM is when it is given another size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    /// Running, or anything but stopped.
    Awake,
    /// Stopped with its memory saved.
    Asleep,
    /// Stopped with nothing saved.
    Off,
}

fn stands(instance: &Instance) -> Stands {
    match (instance.status.as_str(), instance.stateful) {
        ("Stopped", true) => Stands::Asleep,
        ("Stopped", false) => Stands::Off,
        _ => Stands::Awake,
    }
}

/// When a new size is given to the VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum When {
    /// Now: a VM that runs is shut down for it.
    Now,
    /// At its next sleep, by the gateway.
    NextSleep,
    /// Never: what was asked for the next sleep is taken back.
    TakenBack,
}

/// What `up` does about the size.
#[derive(Clone, Debug)]
pub(crate) struct Resize {
    pub from: Size,
    pub to: Size,
    pub when: When,
    pub stands: Stands,
    /// The root disk's device by its name, as it is to be.
    root: (String, Device),
    /// The pool's name, its size now and the size it needs, when it is a file that has to grow.
    pub pool: Option<(String, u64, u64)>,
}

/// The size asked for the next sleep, when the gateway has not dealt with it yet.
pub(crate) fn pending(system: &dyn System, paths: &Paths) -> Option<Size> {
    let ask: Value = serde_json::from_str(&read(system, &paths.resize())?).ok()?;
    let done: Value = read(system, &paths.resized())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    if done["asked"] == ask["asked"] {
        return None;
    }
    Size::from_json(&ask["to"])
}

/// The size the options ask for an instance that is there, when it is not the one it has.
///
/// # Errors
///
/// When the server has no room for it, or a disk would become smaller.
pub(crate) fn wanted(
    system: &dyn System,
    incus: &Incus,
    options: &UpOptions,
    instance: &Instance,
) -> Result<Option<Resize>, SetupError> {
    if options.cpu.is_none() && options.memory.is_none() && options.disk.is_none() {
        return Ok(None);
    }
    let from = Size::of(instance);
    let waiting = pending(system, &options.paths);
    let mut to = waiting.clone().unwrap_or_else(|| from.clone());
    if let Some(cpu) = options.cpu {
        to.cpu = cpu;
    }
    if let Some(memory) = &options.memory {
        to.memory.clone_from(memory);
    }
    let name = instance.raw["name"].as_str().unwrap_or("devbox");
    let Some((root_name, root)) = device_of(&instance.expanded_devices, is_root) else {
        return fail(format!("the instance {name} has no root disk."));
    };
    let pool = pool::look(system, incus, instance, true);
    let used = used_by(incus, name);
    let memory = memory_gib(&to.memory)?;
    if let Some(disk) = &options.disk {
        to.disk = if disk == "auto" {
            let most = most_disk(system, &pool, used, memory, FULL);
            let now = files::gib(&from.disk).unwrap_or(0);
            match most {
                Some(most) if most > now => format!("{most}GiB"),
                Some(_) => from.disk.clone(),
                None => return fail(NOT_KNOWN),
            }
        } else {
            disk.clone()
        };
    }
    let (Some(was), Some(disk)) = (files::gib(&from.disk), files::gib(&to.disk)) else {
        return fail(format!(
            "--disk {}: give the size in whole GiB, like 100GiB, or auto.",
            to.disk
        ));
    };
    if disk < was {
        return fail(format!(
            "--disk {}: the devbox's disk is {} already, and a disk is never made smaller. Leave --disk out, or give a larger one.",
            to.disk, from.disk
        ));
    }
    let (from_gib, stands) = (files::gib(&from.memory).unwrap_or(0), stands(instance));
    if to == from {
        // What waits for the next sleep is taken back.
        return Ok(waiting.map(|_| Resize {
            to: from.clone(),
            from,
            when: When::TakenBack,
            stands,
            root: (root_name.clone(), root.clone()),
            pool: None,
        }));
    }
    if to.cpu != from.cpu {
        check_cpu(system, to.cpu)?;
    }
    if memory > from_gib {
        check_memory(system, memory, if stands == Stands::Awake { from_gib } else { 0 })?;
    }
    let grown = if disk > was {
        room(system, &pool, used, disk, memory)?
    } else {
        // The disk it has was there before: only the memory it saves must fit.
        let state = (memory + 1) * GIB;
        if memory > from_gib && !pool.space.fits(state) {
            return fail(format!(
                "--memory {memory}GiB: the storage pool {} has {} free, and saving that much memory on sleep needs {}. Make room, then try again.",
                pool.name,
                pool::gib(pool.space.free),
                pool::gib(state)
            ));
        }
        room(system, &pool, used, disk, memory).unwrap_or(None)
    };
    let mut root = root.clone();
    root.insert("size".to_owned(), to.disk.clone());
    let driver = Some(pool.driver.as_str()).filter(|driver| !driver.is_empty());
    if let Some(reserved) = files::reserved_size(&to.memory, Some(&to.disk), driver)
        && root.get("size.state").and_then(|size| files::gib(size)) < files::gib(&reserved)
    {
        root.insert("size.state".to_owned(), reserved);
    }
    let when = if options.now || stands == Stands::Off { When::Now } else { When::NextSleep };
    let pool = grown.map(|(total, needed)| (pool.name.clone(), total, needed));
    Ok(Some(Resize { from, to, when, stands, root: (root_name.clone(), root), pool }))
}

/// `--disk auto` for a VM that is not there yet.
///
/// # Errors
///
/// When nothing is known of the server's disk.
pub(crate) fn auto_disk(
    system: &dyn System,
    incus: &Incus,
    pool: &str,
    memory: &str,
) -> Result<String, SetupError> {
    let pool = pool::look_at(system, incus, pool);
    match most_disk(system, &pool, 0, memory_gib(memory)?, FULL) {
        Some(most) if most >= 10 => Ok(format!("{most}GiB")),
        Some(_) => fail(
            "--disk auto: this server's disk has no room for a devbox's; give the size with --disk, like 40GiB, once there is.",
        ),
        None => fail(NOT_KNOWN),
    }
}

/// The pool under a VM that is not there yet, when it is a file that has to grow for its disk and
/// the server has the room: its name, its size and the size it needs.
pub(crate) fn pool_for_new(
    system: &dyn System,
    incus: &Incus,
    pool: &str,
    disk: &str,
    memory: &str,
) -> Option<(String, u64, u64)> {
    let pool = pool::look_at(system, incus, pool);
    let (disk, memory) = (files::gib(disk)?, files::gib(memory)?);
    let (now, grown) = room(system, &pool, 0, disk, memory).ok()??;
    Some((pool.name, now, grown))
}

const NOT_KNOWN: &str = "--disk auto: how full the server's disk is could not be read, so no size can be worked out: give one, like --disk 100GiB.";

fn memory_gib(memory: &str) -> Result<u64, SetupError> {
    match files::gib(memory).filter(|gib| *gib > 0) {
        Some(gib) => Ok(gib),
        None => fail(format!(
            "--memory {memory} is not a size devbox understands: use whole GiB or MiB, like 5GiB."
        )),
    }
}

/// What the instance uses of its pool, in bytes; 0 when Incus does not say.
fn used_by(incus: &Incus, name: &str) -> u64 {
    let all = incus.disk_usage().unwrap_or_default();
    all.into_iter().find(|(of, _, _)| of == name).and_then(|(_, _, used)| used).unwrap_or(0)
}

/// What the pool must hold when the devbox's disk is full, in bytes: what is in it already but the
/// devbox, the disk with a tenth more (a pool that copies on write keeps rewritten blocks twice for
/// a while), the saved memory, and a day of building.
fn needed(pool: &Pool, used: u64, disk: u64, memory: u64) -> u64 {
    let others = pool.space.used.saturating_sub(used);
    others + disk * GIB / 10 * 11 + (memory + 1) * GIB + pool::BUILD_MOST
}

/// What the server's disk under a pool has: its size, what is free, and what the pool's file has
/// written of it. A pool that is no file is the disk itself.
struct Under {
    total: u64,
    free: u64,
    on_disk: u64,
    file: bool,
}

fn under(system: &dyn System, pool: &Pool) -> Option<Under> {
    if pool.space.known == Known::No || pool.space.total == 0 {
        return None;
    }
    if let Some((total, file)) = pool.source.as_deref().and_then(|at| pool::disk_under(system, at))
    {
        return Some(Under { total, free: file.host_free, on_disk: file.on_disk, file: true });
    }
    let Pool { space, .. } = pool;
    Some(Under { total: space.total, free: space.free, on_disk: space.used, file: false })
}

/// The largest disk, in GiB and by steps of 5, with which the server's disk is `share` full when
/// the devbox's is.
fn most_disk(
    system: &dyn System,
    pool: &Pool,
    used: u64,
    memory: u64,
    share: (u64, u64),
) -> Option<u64> {
    let under = under(system, pool)?;
    let beside = under.total.saturating_sub(under.free).saturating_sub(under.on_disk);
    let ours = (under.total / share.1 * share.0).saturating_sub(beside);
    let left = ours.saturating_sub(needed(pool, used, 0, memory));
    Some(left / 11 * 10 / GIB / 5 * 5)
}

/// Whether the server has room for a disk of `disk` GiB: the pool's size and the size it has to
/// grow to, when it does.
fn room(
    system: &dyn System,
    pool: &Pool,
    used: u64,
    disk: u64,
    memory: u64,
) -> Result<Option<(u64, u64)>, SetupError> {
    let Some(under) = under(system, pool) else { return Ok(None) };
    let needed = needed(pool, used, disk, memory);
    let most = most_disk(system, pool, used, memory, FULLEST).unwrap_or(0);
    let auto = most_disk(system, pool, used, memory, FULL).unwrap_or(0);
    let fits = if auto > 0 {
        format!(
            "At most {most}GiB fits; --disk auto gives {auto}GiB, which leaves the server's disk 85% full when the devbox's is."
        )
    } else {
        "Make room on the server's disk first.".to_owned()
    };
    if disk > most {
        return fail(if under.file || pool.driver == "dir" {
            format!(
                "--disk {disk}GiB with {memory}GiB of memory would fill the server's disk. {fits}"
            )
        } else {
            format!(
                "--disk {disk}GiB with {memory}GiB of memory does not fit into the storage pool {} ({}). {fits}",
                pool.name,
                pool::gib(pool.space.total)
            )
        });
    }
    // By steps of 5 GiB, so that a pool does not grow by a little at every new size.
    let step = 5 * GIB;
    let grown = needed.div_ceil(step) * step;
    Ok((under.file && needed > pool.space.total).then_some((pool.space.total, grown)))
}

fn check_cpu(system: &dyn System, cpu: u32) -> Result<(), SetupError> {
    let online =
        read(system, Path::new("/sys/devices/system/cpu/online")).map(|all| count(all.trim()));
    match online {
        Some(there) if there > 0 && cpu > there => {
            fail(format!("--cpu {cpu}: this server has {there}."))
        }
        _ if cpu == 0 => fail("--cpu 0: a devbox needs one at least."),
        _ => Ok(()),
    }
}

/// Whether the server has `memory` GiB for the devbox, which holds `has` GiB of it now.
fn check_memory(system: &dyn System, memory: u64, has: u64) -> Result<(), SetupError> {
    let Some(text) = read(system, Path::new("/proc/meminfo")) else { return Ok(()) };
    let line = |key: &str| -> Option<u64> {
        let line = text.lines().find_map(|line| line.strip_prefix(key))?;
        line.split_whitespace().next()?.parse::<u64>().ok().map(|kib| kib * 1024)
    };
    let (Some(total), Some(available)) = (line("MemTotal:"), line("MemAvailable:")) else {
        return Ok(());
    };
    let most = (available + has * GIB).min(total).saturating_sub(SERVER_KEEPS) / GIB;
    if memory > most {
        return fail(format!(
            "--memory {memory}GiB: this server has {} in all, and its own programs leave {most}GiB for the devbox. Give at most that.",
            pool::gib(total)
        ));
    }
    Ok(())
}

impl Resize {
    /// The plan's line, after its sign: what becomes what, and when.
    pub(crate) fn line(&self) -> String {
        let (from, to) = (self.from.words(), self.to.words());
        let how = match (self.when, self.stands) {
            (When::Now, Stands::Awake) => {
                "; it is shut down for that and started again: its terminals and agents end"
            }
            (When::Now, Stands::Asleep) => {
                "; it is woken and shut down for that: its terminals and agents end, and its next wake boots it"
            }
            (When::Now, Stands::Off) => "; its next wake boots it with that",
            (When::NextSleep, _) => {
                "; at its next sleep, which shuts it down instead of saving its memory: its terminals and agents end then"
            }
            (When::TakenBack, _) => {
                return format!(
                    "the size asked for at the devbox's next sleep: it stays as it is, {to}"
                );
            }
        };
        format!("the devbox's size: {from} → {to}{how}")
    }

    /// What a sleep writes with the new memory, when that is another.
    pub(crate) fn note(&self) -> Option<String> {
        (self.when != When::TakenBack && self.from.memory != self.to.memory).then(|| {
            format!("each sleep then writes up to {} of memory to the disk", self.to.memory)
        })
    }

    /// The command that gives the devbox back what it had. A disk stays as large as it became.
    pub(crate) fn undo(&self, program: &str) -> String {
        if self.when == When::TakenBack {
            return format!("`{program} up` with --cpu, --memory or --disk asks again");
        }
        let mut flags = String::new();
        if self.from.cpu != self.to.cpu {
            let _ = write!(flags, " --cpu {}", self.from.cpu);
        }
        if self.from.memory != self.to.memory {
            let _ = write!(flags, " --memory {}", word(&self.from.memory));
        }
        let disk = self.from.disk != self.to.disk;
        match (flags.is_empty(), disk) {
            (true, _) => "none: a disk is never made smaller".to_owned(),
            (false, false) => format!("`{program} up{flags}`"),
            (false, true) => format!("`{program} up{flags}`; the disk stays as large as it is"),
        }
    }

    /// Makes the change.
    pub(crate) fn apply(
        &self,
        system: &dyn System,
        paths: &Paths,
        incus: &Incus,
        name: &str,
    ) -> Result<(), SetupError> {
        match self.when {
            When::NextSleep => {
                let asked = system
                    .now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs());
                let (root_name, root) = &self.root;
                let ask = json!({
                    "v": 1, "asked": asked, "said": self.to.words(), "to": self.to.json(),
                    "size": {
                        "cpu": self.to.cpu.to_string(), "memory": self.to.memory,
                        "root_name": root_name, "root": root,
                    },
                });
                ssh::write_for_gateway(system, &paths.resize(), &format!("{ask:#}\n"))
            }
            When::TakenBack => forget(system, paths),
            When::Now => {
                self.now(incus, name)?;
                forget(system, paths)
            }
        }
    }

    fn now(&self, incus: &Incus, name: &str) -> Result<(), SetupError> {
        const STOP: std::time::Duration = std::time::Duration::from_secs(180);
        const START: std::time::Duration = std::time::Duration::from_secs(300);
        if self.stands == Stands::Asleep {
            incus.change_state(name, "start", true, START)?;
        }
        if self.stands != Stands::Off {
            incus.change_state(name, "stop", false, STOP)?;
        }
        let Some(current) = incus.instance(name)? else {
            return fail(format!("there is no instance {name}"));
        };
        let (mut config, mut devices) = (current.config.clone(), current.devices.clone());
        config.insert("limits.cpu".to_owned(), self.to.cpu.to_string());
        config.insert("limits.memory".to_owned(), self.to.memory.clone());
        devices.insert(self.root.0.clone(), self.root.1.clone());
        let changed = incus.configure(name, &config, &devices);
        // It runs again whether Incus took the size or not.
        if self.stands == Stands::Awake {
            incus.change_state(name, "start", false, START)?;
        }
        changed.map_err(SetupError::from)
    }
}

/// Takes back what was asked for the next sleep.
fn forget(system: &dyn System, paths: &Paths) -> Result<(), SetupError> {
    let path = paths.resize();
    if !system.exists(&path) {
        return Ok(());
    }
    system.remove_file(&path).map_err(|err| SetupError(format!("{}: {err}", path.display())))
}

/// The `--disk` that gives a devbox whose disk is nearly full half as much again, or what fits
/// when that is less; `None` when no larger one fits.
pub(crate) fn larger_disk(system: &dyn System, incus: &Incus, instance: &Instance) -> Option<u64> {
    let size = Size::of(instance);
    let (now, memory) = (files::gib(&size.disk)?, files::gib(&size.memory)?);
    let pool = pool::look(system, incus, instance, true);
    let used = used_by(incus, instance.raw["name"].as_str()?);
    let most = most_disk(system, &pool, used, memory, FULL)?;
    let more = (now + now / 2).div_ceil(5) * 5;
    Some(more.min(most)).filter(|disk| *disk > now)
}
