//! The machine's time zone, read from its zoneinfo file (`TZif`, RFC 8536), so that a time printed
//! for a person is in their local time and names its zone: `17:01 EST`. No time-zone database is
//! compiled in. moi reads its schedules ("03:30" is local time) with the same reader.

use std::path::Path;

use crate::system::System;

/// When daylight saving starts or ends in a year: `Mm.w.d`, `Jn` or `n`, at a local time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    /// Month, week (5 = last), weekday (0 = Sunday).
    MonthWeekDay(i64, i64, i64),
    /// Day of the year 1..=365, February 29 never counted.
    Julian(i64),
    /// Day of the year 0..=365, February 29 counted.
    DayOfYear(i64),
}

/// Daylight saving time: its offset and name, when it starts and when it ends (each with its
/// local time of day).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Daylight {
    offset: i64,
    name: String,
    start: (Change, i64),
    end: (Change, i64),
}

/// The rule for times after the last recorded transition (the TZ string at the end of the file).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    standard: i64,
    name: String,
    daylight: Option<Daylight>,
}

impl Default for Zone {
    fn default() -> Self {
        Self::utc()
    }
}

/// Offsets from UTC over time, with the zone's name for each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// (first second it applies, seconds east of UTC, its name), ascending.
    transitions: Vec<(i64, i64, String)>,
    /// Before the first transition.
    initial: (i64, String),
    rule: Option<Rule>,
}

fn be(bytes: &[u8]) -> i64 {
    bytes.iter().fold(0_i64, |acc, b| (acc << 8) | i64::from(*b))
}

/// `[+-]hh[:mm[:ss]]` at the start of `text`; returns seconds and the rest.
fn hms(text: &str) -> Option<(i64, &str)> {
    let (sign, rest) = match text.as_bytes().first()? {
        b'-' => (-1, &text[1..]),
        b'+' => (1, &text[1..]),
        _ => (1, text),
    };
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != ':').unwrap_or(rest.len());
    let mut parts = rest[..end].split(':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next().map_or(Some(0), |m| m.parse().ok())?;
    let seconds: i64 = parts.next().map_or(Some(0), |s| s.parse().ok())?;
    Some((sign * (hours * 3600 + minutes * 60 + seconds), &rest[end..]))
}

/// A zone abbreviation (`EST`, `<+03>`); returns it and the rest.
fn abbreviation(text: &str) -> Option<(String, &str)> {
    if let Some(quoted) = text.strip_prefix('<') {
        return quoted.split_once('>').map(|(name, rest)| (name.to_owned(), rest));
    }
    let end = text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len());
    (end >= 3).then(|| (text[..end].to_owned(), &text[end..]))
}

fn change(text: &str) -> Option<(Change, i64)> {
    let (date, time) = text.split_once('/').unwrap_or((text, "2"));
    let time = hms(time)?.0;
    let when = if let Some(mwd) = date.strip_prefix('M') {
        let mut parts = mwd.split('.').map(str::parse::<i64>);
        Change::MonthWeekDay(parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?)
    } else if let Some(julian) = date.strip_prefix('J') {
        Change::Julian(julian.parse().ok()?)
    } else {
        Change::DayOfYear(date.parse().ok()?)
    };
    Some((when, time))
}

/// Days since the epoch of a date.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let at = crate::time::unix(
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
        0,
        0,
        0,
    );
    at.div_euclid(86_400)
}

impl Rule {
    /// A POSIX `TZ` string: `EST5EDT,M3.2.0,M11.1.0`. The offset in it counts west of UTC.
    fn parse(text: &str) -> Option<Self> {
        let (name, rest) = abbreviation(text)?;
        let (west, rest) = hms(rest)?;
        let standard = -west;
        if rest.is_empty() {
            return Some(Self { standard, name, daylight: None });
        }
        let (daylight_name, rest) = abbreviation(rest)?;
        let (daylight, rest) = match rest.as_bytes().first() {
            Some(b',') | None => (standard + 3600, rest),
            Some(_) => {
                let (west, rest) = hms(rest)?;
                (-west, rest)
            }
        };
        let mut rules = rest.strip_prefix(',')?.split(',');
        Some(Self {
            standard,
            name,
            daylight: Some(Daylight {
                offset: daylight,
                name: daylight_name,
                start: change(rules.next()?)?,
                end: change(rules.next()?)?,
            }),
        })
    }

    /// Days since the epoch of a change in a year.
    fn day(when: Change, year: i64) -> i64 {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        match when {
            Change::Julian(n) => days(year, 1, 1) + n - 1 + i64::from(leap && n > 59),
            Change::DayOfYear(n) => days(year, 1, 1) + n,
            Change::MonthWeekDay(month, week, weekday) => {
                let first = days(year, month, 1);
                // 1970-01-01 was a Thursday (4).
                let first_weekday = (first + 4).rem_euclid(7);
                let mut day = first + (weekday - first_weekday).rem_euclid(7) + (week - 1) * 7;
                let next_month =
                    if month == 12 { days(year + 1, 1, 1) } else { days(year, month + 1, 1) };
                while day >= next_month {
                    day -= 7;
                }
                day
            }
        }
    }

    fn at(&self, utc: i64) -> (i64, &str) {
        let Some(Daylight {
            offset: daylight,
            name,
            start: (start, start_time),
            end: (end, end_time),
        }) = &self.daylight
        else {
            return (self.standard, &self.name);
        };
        let year = crate::time::civil(utc).year;
        // The start is given in standard time, the end in daylight time.
        let starts = Self::day(*start, year) * 86_400 + start_time - self.standard;
        let ends = Self::day(*end, year) * 86_400 + end_time - daylight;
        let in_daylight = if starts < ends {
            (starts..ends).contains(&utc)
        } else {
            !(ends..starts).contains(&utc)
        };
        if in_daylight { (*daylight, name) } else { (self.standard, &self.name) }
    }
}

/// When an idle VM sleeps, as every place says it (`devbox awake`, `status` in the VM and on the
/// host, `status --why`): "it sleeps at 17:01 EST (in 5 min), unless you type, an agent works or
/// a program runs". `at` is Unix seconds; `minutes` how long until then, rounded up.
#[must_use]
pub fn sleeps_at(zone: &Zone, at: i64, minutes: u64) -> String {
    sleeps_at_after(zone, at, minutes, None)
}

/// [`sleeps_at`], saying when what holds the sleep is the floor after a wake (`sleep.min_up`,
/// its minutes), not the idle limit: "it sleeps at 22:34 EST (in 8 min): 10 minutes after its
/// wake, unless …".
#[must_use]
pub(crate) fn sleeps_at_after(
    zone: &Zone,
    at: i64,
    minutes: u64,
    after_wake: Option<u64>,
) -> String {
    let when = match minutes {
        0 => "in under a minute".to_owned(),
        1 => "in 1 min".to_owned(),
        n => format!("in {n} min"),
    };
    let floor = after_wake.map_or(String::new(), |m| {
        format!(": {m} minute{} after its wake", if m == 1 { "" } else { "s" })
    });
    format!(
        "it sleeps at {} ({when}){floor}, unless you type, an agent works or a program runs",
        zone.clock(at)
    )
}

impl Zone {
    /// Coordinated Universal Time.
    #[must_use]
    pub(crate) fn utc() -> Self {
        Self { transitions: Vec::new(), initial: (0, "UTC".to_owned()), rule: None }
    }

    /// Parses a `TZif` file. `None` if it is not one.
    #[must_use]
    pub fn parse(file: &[u8]) -> Option<Self> {
        // The header: magic, version, 15 unused bytes, six counts.
        let header = |at: usize| -> Option<(u8, [usize; 6])> {
            let h = file.get(at..at + 44)?;
            if &h[..4] != b"TZif" {
                return None;
            }
            let mut counts = [0usize; 6];
            for (i, count) in counts.iter_mut().enumerate() {
                *count = usize::try_from(be(&h[20 + i * 4..24 + i * 4])).ok()?;
            }
            Some((h[4], counts))
        };
        let size = |[isut, isstd, leap, time, types, chars]: [usize; 6], width: usize| {
            time * width + time + types * 6 + chars + leap * (width + 4) + isstd + isut
        };
        let (version, first) = header(0)?;
        // Version 2 and later repeat the data with 64-bit times, followed by the rule for the
        // future.
        let (at, counts, width) = if version >= b'2' {
            let second = 44 + size(first, 4);
            (second + 44, header(second)?.1, 8)
        } else {
            (44, first, 4)
        };
        let [_, _, _, times, types, chars] = counts;
        let signed = |bytes: &[u8]| {
            if width == 8 {
                be(bytes)
            } else {
                i64::from(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            }
        };
        let data = file.get(at..at + size(counts, width))?;
        let names = data.get(times * width + times + types * 6..)?.get(..chars)?;
        let kinds: Vec<(i64, String)> = (0..types)
            .map(|i| {
                let t = &data[times * width + times + i * 6..];
                let offset = i64::from(i32::from_be_bytes([t[0], t[1], t[2], t[3]]));
                let from = usize::from(t[5]).min(names.len());
                let end =
                    names[from..].iter().position(|b| *b == 0).map_or(names.len(), |e| from + e);
                (offset, String::from_utf8_lossy(&names[from..end]).into_owned())
            })
            .collect();
        let mut transitions = Vec::with_capacity(times);
        for i in 0..times {
            let when = signed(&data[i * width..(i + 1) * width]);
            let (offset, name) = kinds.get(usize::from(data[times * width + i]))?.clone();
            transitions.push((when, offset, name));
        }
        let rule = (version >= b'2')
            .then(|| file.get(at + size(counts, width)..))
            .flatten()
            .and_then(|footer| std::str::from_utf8(footer).ok())
            .and_then(|footer| Rule::parse(footer.trim()));
        let initial = kinds.first().cloned().unwrap_or((0, "UTC".to_owned()));
        Some(Self { transitions, initial, rule })
    }

    /// The zone of this machine: `/usr/share/zoneinfo/<name>` for the name in `/etc/timezone`,
    /// else `/etc/localtime` itself, else UTC.
    #[must_use]
    pub fn load(system: &dyn System) -> Self {
        Self::load_with(&|path: &Path| system.read(path).ok())
    }

    /// The name of this machine's zone, as `timedatectl set-timezone` takes it
    /// (`America/New_York`): `/etc/timezone`, else where `/etc/localtime` links into
    /// `/usr/share/zoneinfo`; `None` when neither says.
    #[must_use]
    pub fn name(system: &dyn System) -> Option<String> {
        let named = system
            .read(Path::new("/etc/timezone"))
            .ok()
            .map(|text| String::from_utf8_lossy(&text).trim().to_owned())
            .filter(|name| !name.is_empty() && !name.contains(".."));
        named.or_else(|| {
            let target = system.read_link(Path::new("/etc/localtime")).ok()?;
            let target = target.to_string_lossy().into_owned();
            let (_, name) = target.split_once("zoneinfo/")?;
            Some(name.to_owned()).filter(|name| !name.is_empty() && !name.contains(".."))
        })
    }

    /// [`Zone::load`] for a program that reads files its own way (moi's `Host`).
    pub fn load_with(read: &dyn Fn(&Path) -> Option<Vec<u8>>) -> Self {
        let named = read(Path::new("/etc/timezone"))
            .map(|text| String::from_utf8_lossy(&text).trim().to_owned())
            .filter(|name| !name.is_empty() && !name.contains(".."))
            .and_then(|name| read(&Path::new("/usr/share/zoneinfo").join(name)));
        named
            .or_else(|| read(Path::new("/etc/localtime")))
            .and_then(|file| Self::parse(&file))
            .unwrap_or_else(Self::utc)
    }

    /// Seconds east of UTC at this moment, and the zone's name then (`EST`, `+03`).
    #[must_use]
    pub fn at(&self, utc: i64) -> (i64, &str) {
        match self.transitions.last() {
            None => {
                self.rule.as_ref().map_or((self.initial.0, &self.initial.1), |rule| rule.at(utc))
            }
            Some((last, offset, name)) if utc >= *last => {
                self.rule.as_ref().map_or((*offset, name.as_str()), |rule| rule.at(utc))
            }
            Some(_) => {
                let index = self.transitions.partition_point(|(when, _, _)| *when <= utc);
                if index == 0 {
                    (self.initial.0, &self.initial.1)
                } else {
                    let (_, offset, name) = &self.transitions[index - 1];
                    (*offset, name)
                }
            }
        }
    }

    /// Seconds east of UTC at this moment.
    #[must_use]
    pub(crate) fn offset_at(&self, utc: i64) -> i64 {
        self.at(utc).0
    }

    /// Local wall-clock seconds for a moment.
    #[must_use]
    pub fn to_local(&self, utc: i64) -> i64 {
        utc + self.offset_at(utc)
    }

    /// The moment a local wall-clock time happens. A time that happens twice (clocks set back) is
    /// its first occurrence; one that never happens (clocks set forward) is taken as if they had
    /// not been set yet (02:30 on that night is an hour after 01:30), which is where systemd puts
    /// it too.
    #[must_use]
    pub fn to_utc(&self, local: i64) -> i64 {
        let (before, after) = (self.offset_at(local - 86_400), self.offset_at(local + 86_400));
        let mut valid: Vec<i64> = [before, after]
            .iter()
            .map(|offset| local - offset)
            .filter(|utc| self.to_local(*utc) == local)
            .collect();
        valid.sort_unstable();
        valid.first().copied().unwrap_or(local - before)
    }

    /// `17:01 EST`: the local time of a moment, with the zone's name.
    #[must_use]
    pub fn clock(&self, utc: i64) -> String {
        let (offset, name) = self.at(utc);
        format!("{} {name}", crate::time::hh_mm(utc + offset))
    }

    /// `2026-12-14 17:01 EST`: the local date and time of a moment, with the zone's name.
    #[must_use]
    pub fn stamp(&self, utc: i64) -> String {
        let (offset, name) = self.at(utc);
        let c = crate::time::civil(utc + offset);
        format!("{:04}-{:02}-{:02} {:02}:{:02} {name}", c.year, c.month, c.day, c.hour, c.minute)
    }

    /// `text` with every UTC time in it written as RFC 3339 (`2026-12-13T02:55:26Z`, as records
    /// keep times for machines) put as a person reads it, near `now` ([`Zone::near`]).
    #[must_use]
    pub fn localize(&self, text: &str, now: i64) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
            let (before, from) = rest.split_at(at);
            out.push_str(before);
            let stamp = from.get(..20).filter(|s| {
                let b = s.as_bytes();
                b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[19] == b'Z'
            });
            if let Some(secs) = stamp.and_then(crate::time::parse_rfc3339) {
                out.push_str(&self.near(secs, now));
                rest = &from[20..];
            } else {
                // A digit is one byte.
                out.push_str(&from[..1]);
                rest = &from[1..];
            }
        }
        out.push_str(rest);
        out
    }

    /// `17:01 EST` for a moment today, `yesterday 17:01 EST`, `tomorrow 17:01 EST`, else the
    /// date: how a person reads a time near `now`.
    #[must_use]
    pub fn near(&self, utc: i64, now: i64) -> String {
        let day = |at: i64| self.to_local(at).div_euclid(86_400);
        match day(utc) - day(now) {
            0 => self.clock(utc),
            -1 => format!("yesterday {}", self.clock(utc)),
            1 => format!("tomorrow {}", self.clock(utc)),
            _ => self.stamp(utc),
        }
    }
}
