//! The shape of each config file, written out by hand: which keys there are, what each must be,
//! and its default. [`check`] reports every problem at once, in words meant for the person
//! editing the file; [`defaults`] fills in what a valid file leaves out; [`unknown`] lists the
//! keys a file has that this version does not know.

use std::fmt;
use std::net::Ipv4Addr;

use serde_json::{Map, Value};

/// One thing wrong with a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    /// Where (`vm.code_port`, `sync.exclude[2]`); empty for the value itself.
    pub path: String,
    /// What is wrong, for the person editing the file.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

/// What a string must look like, and what is said when it does not.
pub(crate) struct Format {
    valid: fn(&str) -> bool,
    message: &'static str,
}

/// What a value must be.
pub(crate) enum Kind {
    /// A table with these keys.
    Table(&'static [Field]),
    /// A list of values of one kind.
    List(&'static Kind),
    /// A string; with a format, one that has it.
    Str(Option<&'static Format>),
    /// One of these strings.
    Enum(&'static [&'static str]),
    /// An integer in a range.
    Int { min: Option<i64>, max: Option<i64> },
    /// `true` or `false`.
    Bool,
    /// A table whose keys have `key`'s format and whose values are all of one kind; every key is
    /// known.
    Map { key: &'static Format, value: &'static Kind },
    /// A table of anything: its contents are someone else's to check, and every key is known.
    AnyTable,
}

/// What a key that is not there becomes.
pub(crate) enum Default {
    /// Nothing: it stays out.
    None,
    /// An empty table, whose own defaults are then filled in.
    Table,
    Str(&'static str),
    Int(i64),
    Bool(bool),
    List(&'static [&'static str]),
}

/// One key of a table.
pub(crate) struct Field {
    pub key: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub default: Default,
}

impl Field {
    /// A key that may be left out, and then is not there.
    pub const fn optional(key: &'static str, kind: Kind) -> Self {
        Self { key, kind, required: false, default: Default::None }
    }

    /// A key that must be there.
    pub const fn required(key: &'static str, kind: Kind) -> Self {
        Self { key, kind, required: true, default: Default::None }
    }

    /// A key that may be left out, and then has a default.
    pub const fn or(key: &'static str, kind: Kind, default: Default) -> Self {
        Self { key, kind, required: false, default }
    }
}

pub(crate) const HOSTNAME: Format =
    Format { valid: hostname, message: "expected a lowercase hostname like code.example.com" };
pub(crate) const IPV4: Format =
    Format { valid: ipv4, message: "expected an IPv4 address like 10.0.0.2" };
pub(crate) const DURATION: Format =
    Format { valid: duration, message: "expected a duration like 15m or 90s" };
/// A duration, or `0` for never.
pub(crate) const DURATION_OR_ZERO: Format =
    Format { valid: duration_or_zero, message: "expected a duration like 24h, or 0 for never" };
pub(crate) const LISTEN: Format =
    Format { valid: listen, message: "expected a listen address like :8080" };
pub(crate) const LISTEN_OPTIONAL: Format = Format {
    valid: |s| s.is_empty() || listen(s),
    message: "expected a listen address like :2222, or \"\" to turn it off",
};
pub(crate) const NAME: Format =
    Format { valid: name, message: "expected a name of lowercase letters, digits and dashes" };
pub(crate) const ABSPATH: Format =
    Format { valid: |s| s.starts_with('/'), message: "expected an absolute path" };
pub(crate) const RELPATH: Format =
    Format { valid: relpath, message: "expected a path inside the repository, like dir/file" };
pub(crate) const URL: Format =
    Format { valid: url, message: "expected an http:// or https:// URL" };
pub(crate) const PHC: Format = Format {
    valid: |s| s.starts_with("$argon2id$"),
    message: "expected an argon2id hash; set it with `devbox password`",
};
pub(crate) const TOPIC: Format = Format {
    valid: |s| {
        (1..=64).contains(&s.len())
            && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    },
    message: "expected an ntfy topic of letters, digits, dashes and underscores",
};
pub(crate) const NONEMPTY: Format =
    Format { valid: |s| !s.is_empty(), message: "must not be empty" };
pub(crate) const KIT_SOURCE: Format = Format {
    valid: |s| crate::kits::Source::parse(s).is_ok(),
    message: "expected github: with the owner and the repository, like github:dev/agent-kit, and @ with a tag to pin it, like github:dev/agent-kit@v1",
};
pub(crate) const TOOL: Format =
    Format { valid: word, message: "expected one word, like node@lts or wasm32-unknown-unknown" };
pub(crate) const BRANCH: Format = Format {
    valid: |s| {
        word(s)
            && !s.contains("..")
            && !s.ends_with('/')
            && !s.to_ascii_lowercase().ends_with(".lock")
    },
    message: "expected a branch name, like context",
};

/// Every format by the name the shared fixture `tests/fixtures/schema/formats.json` gives it.
pub(crate) const FORMATS: [(&str, &Format); 13] = [
    ("hostname", &HOSTNAME),
    ("ipv4", &IPV4),
    ("devbox-duration", &DURATION),
    ("devbox-duration-or-zero", &DURATION_OR_ZERO),
    ("devbox-listen", &LISTEN),
    ("devbox-listen-optional", &LISTEN_OPTIONAL),
    ("devbox-name", &NAME),
    ("devbox-abspath", &ABSPATH),
    ("devbox-relpath", &RELPATH),
    ("devbox-url", &URL),
    ("devbox-phc", &PHC),
    ("devbox-nonempty", &NONEMPTY),
    ("devbox-topic", &TOPIC),
];

impl Format {
    /// Whether `value` has this format.
    pub fn accepts(&self, value: &str) -> bool {
        (self.valid)(value)
    }
}

/// A port: 1 to 65535.
pub(crate) const PORT: Kind = Kind::Int { min: Some(1), max: Some(65535) };

/// Checks `value` against `kind` and returns every problem, sorted by path.
pub(crate) fn check(kind: &Kind, value: &Value) -> Vec<Problem> {
    let mut problems = Vec::new();
    check_at(kind, value, "", &mut problems);
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    problems
}

fn check_at(kind: &Kind, value: &Value, path: &str, problems: &mut Vec<Problem>) {
    let mut fail = |message: String| problems.push(Problem { path: path.to_owned(), message });
    match kind {
        Kind::Table(fields) => {
            let Some(object) = value.as_object() else {
                return fail("expected a table".to_owned());
            };
            for field in fields.iter().filter(|field| field.required) {
                if !object.contains_key(field.key) {
                    problems.push(Problem {
                        path: join(path, field.key),
                        message: "required".to_owned(),
                    });
                }
            }
            for (key, child) in object {
                if let Some(field) = fields.iter().find(|field| field.key == key) {
                    check_at(&field.kind, child, &join(path, key), problems);
                }
            }
        }
        Kind::List(items) => {
            let Some(list) = value.as_array() else {
                return fail("expected a list".to_owned());
            };
            for (i, child) in list.iter().enumerate() {
                check_at(items, child, &format!("{path}[{i}]"), problems);
            }
        }
        Kind::Str(format) => match value.as_str() {
            None => fail("expected a string".to_owned()),
            Some(text) => {
                if let Some(format) = format
                    && !(format.valid)(text)
                {
                    fail(format.message.to_owned());
                }
            }
        },
        Kind::Enum(names) => match value.as_str() {
            None => fail("expected a string".to_owned()),
            Some(text) if !names.contains(&text) => {
                fail(format!("expected one of: {}", names.join(", ")));
            }
            Some(_) => {}
        },
        Kind::Int { min, max } => {
            let Some(number) = value.as_i64() else {
                return fail("expected an integer".to_owned());
            };
            match (min, max) {
                (Some(low), Some(high)) if number < *low || number > *high => {
                    fail(format!("expected an integer between {low} and {high}"));
                }
                (Some(low), None) if number < *low => {
                    fail(format!("expected an integer of at least {low}"));
                }
                (None, Some(high)) if number > *high => {
                    fail(format!("expected an integer of at most {high}"));
                }
                _ => {}
            }
        }
        Kind::Bool if !value.is_boolean() => fail("expected true or false".to_owned()),
        Kind::AnyTable if !value.is_object() => fail("expected a table".to_owned()),
        Kind::Bool | Kind::AnyTable => {}
        Kind::Map { key, value: kind } => {
            let Some(object) = value.as_object() else {
                return fail("expected a table".to_owned());
            };
            for (name, child) in object {
                let at = join(path, name);
                if !(key.valid)(name) {
                    problems.push(Problem { path: at.clone(), message: key.message.to_owned() });
                }
                check_at(kind, child, &at, problems);
            }
        }
    }
}

/// The paths of keys that `kind` does not define, sorted. Readers ignore them, so that a file
/// written for a newer version still loads.
pub(crate) fn unknown(kind: &Kind, value: &Value) -> Vec<String> {
    let mut paths = Vec::new();
    unknown_at(Some(kind), value, "", &mut paths);
    paths.sort();
    paths
}

fn unknown_at(kind: Option<&Kind>, value: &Value, path: &str, paths: &mut Vec<String>) {
    match (kind, value) {
        (Some(Kind::Table(fields)), Value::Object(object)) => {
            for (key, child) in object {
                match fields.iter().find(|field| field.key == key) {
                    Some(field) => unknown_at(Some(&field.kind), child, &join(path, key), paths),
                    None => paths.push(join(path, key)),
                }
            }
        }
        (Some(Kind::List(items)), Value::Array(list)) => {
            for (i, child) in list.iter().enumerate() {
                unknown_at(Some(items), child, &format!("{path}[{i}]"), paths);
            }
        }
        _ => {}
    }
}

/// Fills in, recursively, every key `value` lacks that has a default.
pub(crate) fn defaults(kind: &Kind, value: &mut Map<String, Value>) {
    let Kind::Table(fields) = kind else { return };
    for field in *fields {
        if !value.contains_key(field.key) {
            let default = match field.default {
                Default::None => continue,
                Default::Table => Value::Object(Map::new()),
                Default::Str(text) => Value::from(text),
                Default::Int(number) => Value::from(number),
                Default::Bool(flag) => Value::Bool(flag),
                Default::List(items) => Value::from(items.to_vec()),
            };
            value.insert(field.key.to_owned(), default);
        }
        if let Some(Value::Object(child)) = value.get_mut(field.key) {
            defaults(&field.kind, child);
        }
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() { key.to_owned() } else { format!("{path}.{key}") }
}

fn lower_or_digit(c: u8) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

fn name(s: &str) -> bool {
    let bytes = s.as_bytes();
    match (bytes.first(), bytes.last()) {
        (Some(&first), Some(&last)) => {
            bytes.len() <= 63
                && lower_or_digit(first)
                && lower_or_digit(last)
                && bytes.iter().all(|&c| lower_or_digit(c) || c == b'-')
        }
        _ => false,
    }
}

fn hostname(s: &str) -> bool {
    !s.is_empty() && s.len() <= 253 && s.split('.').all(name)
}

fn ipv4(s: &str) -> bool {
    s.parse::<Ipv4Addr>().is_ok()
}

fn duration_or_zero(s: &str) -> bool {
    s == "0" || duration(s)
}

fn duration(s: &str) -> bool {
    let mut rest = s;
    if rest.is_empty() {
        return false;
    }
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return false;
        }
        rest = &rest[digits..];
        rest = if let Some(after) = rest.strip_prefix("ms") {
            after
        } else if let Some(after) = rest.strip_prefix(['s', 'm', 'h']) {
            after
        } else {
            return false;
        };
    }
    true
}

fn listen(s: &str) -> bool {
    let Some((host, port)) = s.rsplit_once(':') else { return false };
    let port_ok = !port.is_empty()
        && port.len() <= 5
        && port.bytes().all(|c| c.is_ascii_digit())
        && port.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n));
    port_ok && (host.is_empty() || hostname(host) || ipv4(host))
}

/// A word a command line can take as it is: letters, digits and `@._:/+-`, not starting with `-`.
fn word(s: &str) -> bool {
    s.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"@._:/+-".contains(&c))
}

fn relpath(s: &str) -> bool {
    !s.is_empty() && s.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn url(s: &str) -> bool {
    s.strip_prefix("http://")
        .or_else(|| s.strip_prefix("https://"))
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|c| c > b' ' && c < 0x7f))
}
