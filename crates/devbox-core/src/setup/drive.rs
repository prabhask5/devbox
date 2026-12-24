//! The drive the devbox's sleeps are written to: how worn it is, what was written to it, and how
//! long it lasts at the rate it is written now. Each sleep writes the devbox's memory, and an SSD
//! wears with what is written.
//!
//! The drive says how worn it is itself (SMART, through `smartctl`). The rate is what was written
//! since a note of a week ago or older, which `devbox update` makes each night, and until there is
//! one the average of the drive's life. Where nothing can be read (no `smartctl`, a spinning disk, a
//! pool that names no disk), nothing is said.

use std::fmt::Write as _;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Paths, read, run};
use crate::pool::Pool;
use crate::system::{Command, System};

/// From how few years left `doctor` says so.
pub(crate) const SOON: f64 = 5.0;

const DAY: f64 = 86_400.0;
/// How old the note is that the rate is measured from, at least.
const A_WEEK: i64 = 7 * 86_400;
/// How far apart two notes are, at least.
const A_NIGHT: i64 = 20 * 3600;
/// How many notes are kept: two months of nights.
const KEPT: usize = 60;

/// A drive, as it says of itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drive {
    /// `nvme0n1`.
    pub name: String,
    /// How much of its life is used, in percent, as it counts; it can go past 100.
    pub worn: u64,
    /// The bytes written to it in its life, when it counts them.
    pub written: Option<u64>,
    /// The hours it was on.
    hours: Option<u64>,
}

/// The most worn drive under `pool`.
pub(crate) fn under(system: &dyn System, pool: &Pool) -> Option<Drive> {
    let place = match pool.source.as_deref() {
        Some(source) if source.starts_with('/') => source.to_owned(),
        // A directory pool without a source is Incus's own place; a zpool or a volume group names
        // no path.
        None if pool.driver == "dir" => format!("/var/lib/incus/storage-pools/{}", pool.name),
        _ => return None,
    };
    let device = if place.starts_with("/dev/") {
        place
    } else {
        let source =
            run(system, "findmnt", &["--noheadings", "--output", "SOURCE", "--target", &place])?;
        // A btrfs subvolume is named after its device: /dev/nvme0n1p2[/@].
        source.trim().split('[').next().unwrap_or_default().to_owned()
    };
    if !device.starts_with("/dev/") {
        return None;
    }
    let below = run(
        system,
        "lsblk",
        &["--noheadings", "--raw", "--inverse", "--output", "NAME,TYPE", &device],
    )?;
    let mut names: Vec<&str> = below
        .lines()
        .filter_map(|line| line.trim().split_once(' '))
        .filter(|(_, kind)| kind.trim() == "disk")
        .map(|(name, _)| name)
        .collect();
    names.sort_unstable();
    names.dedup();
    names.into_iter().filter_map(|name| ask(system, name)).max_by_key(|drive| drive.worn)
}

/// What a drive says of itself. A disk that sleeps is not woken for it.
fn ask(system: &dyn System, name: &str) -> Option<Drive> {
    let command = Command::new(
        "smartctl",
        ["--json", "--info", "--attributes", "--nocheck=standby", &format!("/dev/{name}")],
    )
    .timeout(Duration::from_secs(20));
    // Its exit status is a set of bits that are not all failures: what it printed counts.
    let output = system.run(&command).ok()?;
    let said: Value = serde_json::from_str(&output.text()).ok()?;
    let log = &said["nvme_smart_health_information_log"];
    let worn = said["endurance_used"]["current_percent"]
        .as_u64()
        .or_else(|| log["percentage_used"].as_u64())?;
    Some(Drive {
        name: name.to_owned(),
        worn,
        // NVMe counts thousands of 512-byte blocks.
        written: log["data_units_written"].as_u64().map(|units| units.saturating_mul(512_000)),
        hours: said["power_on_time"]["hours"].as_u64(),
    })
}

/// How a drive goes: what is written to it in a day, and how many years it lasts at that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pace {
    pub bytes_a_day: f64,
    pub years: f64,
}

/// The drive's pace, when it has worn measurably. The drive counts whole percents, so that the
/// years are a guess that gets better as it wears.
pub(crate) fn pace(system: &dyn System, paths: &Paths, drive: &Drive, now: i64) -> Option<Pace> {
    let written = drive.written.filter(|bytes| *bytes > 0)?;
    #[allow(clippy::cast_precision_loss)] // a guess, not an account
    let (life, worn) = (written as f64, drive.worn as f64);
    if drive.worn == 0 {
        return None;
    }
    let since = notes(system, paths).into_iter().find(|note| {
        note["name"] == drive.name.as_str()
            && note["at"].as_i64().is_some_and(|at| now - at >= A_WEEK)
            && note["written"].as_u64().is_some_and(|before| before < written)
    });
    #[allow(clippy::cast_precision_loss)]
    let bytes_a_day = if let Some(note) = since {
        let (at, before) = (note["at"].as_i64()?, note["written"].as_u64()?);
        (written - before) as f64 / ((now - at) as f64 / DAY)
    } else {
        life / (drive.hours.filter(|hours| *hours >= 24)? as f64 / 24.0)
    };
    // Half a percent more than it counts is what it is worn by, on average.
    let whole = life / ((worn + 0.5) / 100.0);
    let years = (whole - life).max(0.0) / bytes_a_day / 365.0;
    Some(Pace { bytes_a_day, years })
}

/// `nvme0n1: 6% worn, 31.2 TB written; at this rate it lasts about 21 years more`.
pub(crate) fn line(drive: &Drive, pace: Option<Pace>) -> String {
    let mut out = format!("{}: {}% worn", drive.name, drive.worn);
    if let Some(written) = drive.written {
        let _ = write!(out, ", {} written", tera(written));
    }
    if let Some(pace) = pace {
        let _ = write!(out, "; at this rate it lasts {} more", years(pace.years));
    }
    out
}

pub(crate) fn years(years: f64) -> String {
    match years {
        over if over > 50.0 => "more than 50 years".to_owned(),
        under if under < 1.0 => "less than a year".to_owned(),
        about if about < 1.5 => "about a year".to_owned(),
        about => format!("about {about:.0} years"),
    }
}

/// Bytes as drives are sold: `31.2 TB`.
fn tera(bytes: u64) -> String {
    let tenths = bytes / 100_000_000_000;
    if tenths == 0 {
        return format!("{} GB", bytes / 1_000_000_000);
    }
    format!("{}.{} TB", tenths / 10, tenths % 10)
}

fn notes(system: &dyn System, paths: &Paths) -> Vec<Value> {
    read(system, &paths.drive())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|kept| kept["notes"].as_array().cloned())
        .unwrap_or_default()
}

/// Notes how much was written to the drive, for the rate: once a night, by `devbox update`.
pub(crate) fn note(system: &dyn System, paths: &Paths, drive: &Drive, now: i64) {
    let Some(written) = drive.written else { return };
    let mut kept = notes(system, paths);
    // An update that waited, or one by hand, is not another night.
    if kept.last().and_then(|note| note["at"].as_i64()).is_some_and(|at| now - at < A_NIGHT) {
        return;
    }
    kept.push(json!({"at": now, "name": drive.name, "written": written, "worn": drive.worn}));
    let more = kept.len().saturating_sub(KEPT);
    kept.drain(..more);
    let text = format!("{:#}\n", json!({"v": 1, "notes": kept}));
    // A note that could not be kept is made the next night.
    let _ = system.write(&paths.drive(), text.as_bytes(), 0o644);
}
