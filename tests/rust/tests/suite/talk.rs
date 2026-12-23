//! How devbox and moi talk (ARCHITECTURE.md § The terminal): every question through one type, every
//! step the user takes outside the server in one shape, every change shown, summed up and kept.
//! `devbox_core::talk` is the `talk` module of both programs, which moi re-exports; these golden
//! tests hold what it prints for both, on a fake terminal.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::sync::Mutex;
use std::time::Duration;

use devbox_core::talk::{self, Change, Place, Question, Steps};

/// A person at a terminal without arrow keys, who types `answer` to every question.
struct Typed {
    answer: String,
    asked: Mutex<Vec<String>>,
}

impl Typed {
    fn new(answer: &str) -> Self {
        Self { answer: answer.to_owned(), asked: Mutex::new(Vec::new()) }
    }
}

impl talk::Terminal for Typed {
    fn ask(&self, prompt: &str, _: Duration) -> io::Result<Option<String>> {
        self.asked.lock().unwrap().push(prompt.to_owned());
        Ok(Some(self.answer.clone()))
    }

    fn at_terminal(&self) -> bool {
        true
    }

    fn ask_secret(&self, prompt: &str, timeout: Duration) -> io::Result<Option<String>> {
        self.ask(prompt, timeout)
    }
}

#[test]
fn a_question_shows_now_yes_no_and_undo_before_its_prompt() {
    let question = Question::yes_no(
        "The catch-all record *.example.com",
        "Change it?",
        "nothing changes. Public names you add later still work through their own records.",
    )
    .now("every name in example.com that has no record of its own (here: cloud and photos) goes to your home address 203.0.113.7, through your router's port 443, to Traefik.")
    .yes("the same names go to Traefik through this server's tunnel instead. Same Traefik, same sites; visitors notice nothing.")
    .undo("the old record is saved in /var/lib/moi/archive/routes/record-0.json; `moi init domain` puts it back.");
    let text = question.render(talk::hint(false), 76);
    let expected = "
The catch-all record *.example.com
  Now:      every name in example.com that has no record of its own (here:
            cloud and photos) goes to your home address 203.0.113.7, through
            your router's port 443, to Traefik.
  If yes:   the same names go to Traefik through this server's tunnel
            instead. Same Traefik, same sites; visitors notice nothing.
  If no:    nothing changes. Public names you add later still work through
            their own records.
  Undo:     the old record is saved in
            /var/lib/moi/archive/routes/record-0.json; `moi init domain`
            puts it back.
Change it? [y/N] ";
    assert_eq!(text, expected);
    for line in text.lines() {
        assert!(line.chars().count() <= 76, "too wide: {line}");
    }
}

#[test]
fn on_a_narrow_terminal_each_label_stands_above_its_text() {
    let question = Question::text("The name of this server", "Its name:", "it stays atlas.")
        .yes("monitors, the screen and the context file use the name typed.");
    let text = question.render("", 40);
    assert!(
        text.starts_with("\nThe name of this server\n  Typed:\n    monitors, the screen"),
        "{text}"
    );
    assert!(text.contains("  If empty:\n    it stays atlas.\n"), "{text}");
    for line in text.lines() {
        assert!(line.chars().count() <= 40, "too wide: {line}");
    }
}

#[test]
fn steps_are_numbered_with_the_check_and_what_to_do_when_it_fails() {
    let steps = Steps::new(
        "At Cloudflare: give the token moi has one more permission",
        "moi asks Cloudflare again what the token may do.",
        "the permission is not there yet: open the token again and look under Permissions.",
    )
    .step(
        "Open https://dash.cloudflare.com/profile/api-tokens (the page is called \"API Tokens\").",
    )
    .careful(
        "Next to the token, click ⋯ and then Edit.",
        "not Roll: Roll makes a new value, and moi's stops working.",
    )
    .instead(Steps::new(
        "Make a new token",
        "moi tries it at once.",
        "moi says what it lacks.",
    ));
    let text = steps.render(76);
    assert!(text.contains("  1. Open https://dash.cloudflare.com/profile/api-tokens"), "{text}");
    assert!(
        text.contains("  2. Next to the token, click ⋯ and then Edit.\n     Careful:  not Roll"),
        "{text}"
    );
    assert!(text.contains("  Then:       moi asks Cloudflare again"), "{text}");
    assert!(text.contains("  If not:     the permission is not there yet"), "{text}");
    assert!(text.contains("\nOr, instead:\n\nMake a new token\n"), "{text}");
}

#[test]
fn a_change_says_what_before_after_and_why_and_the_summary_groups_by_place() {
    let record = Change::new(
        Place::Cloudflare,
        "DNS record *.example.com",
        "you said yes to the catch-all record",
    )
    .before("A 203.0.113.7 (proxied)")
    .after("CNAME the tunnel moi-atlas (proxied)")
    .copy("/var/lib/moi/archive/routes/record-0.json")
    .undo("`moi init domain`");
    assert_eq!(
        record.line(),
        "DNS record *.example.com: A 203.0.113.7 (proxied) → CNAME the tunnel moi-atlas (proxied); because you said yes to the catch-all record; the old one is in /var/lib/moi/archive/routes/record-0.json; undo: `moi init domain`"
    );
    assert!(record.would().starts_with("would change DNS record *.example.com: A 203.0.113.7"));
    let unit = Change::new(Place::Server, "unit moi.service", "moi runs as a service")
        .after("enabled, running");
    let summary = talk::summary(&[record, unit], 76);
    assert!(
        summary.starts_with(
            "What changed in this run (2 changes):\n  This server\n    - unit moi.service: none → enabled, running;"
        ),
        "{summary}"
    );
    assert!(summary.contains("\n  Cloudflare\n    - DNS record *.example.com"), "{summary}");
}

#[test]
#[should_panic(expected = "shares its Then or If not word for word")]
fn the_other_way_ends_in_its_own_words() {
    let first = Steps::new(
        "Give the token one more permission",
        "moi tries it again.",
        "moi says what it lacks.",
    );
    let _ = first.instead(Steps::new(
        "Make a new token",
        "moi tries it again.",
        "moi says what it lacks.",
    ));
}

#[test]
fn a_change_belongs_to_the_outer_run_and_was_made_by_the_inner_command() {
    let record = talk::Record::default();
    let _run = talk::by("moi devbox up");
    {
        let _inner = talk::by("devbox's step: the DNS record");
        record.keep(
            Change::new(Place::Server, "unit devbox-gateway.service", "devbox runs its gateway")
                .after("running"),
        );
    }
    record.add(
        Change::new(Place::Server, "file /etc/devbox/devbox.toml", "you set it up")
            .after("written"),
    );
    // a change made somewhere else, with who made it said already, keeps its words
    let mut said = Change::new(Place::Server, "devbox's release", "the timer updated it");
    said.by = "devbox update".to_owned();
    record.keep(said);
    // another run's change is not this run's
    let mut other = Change::new(Place::Server, "unit other.service", "another job");
    "the daemon's job daily".clone_into(&mut other.run);
    record.keep(other);
    let mine = record.take_by("moi devbox up");
    let by: Vec<(&str, &str)> = mine.iter().map(|c| (c.run.as_str(), c.by.as_str())).collect();
    assert_eq!(
        by,
        [
            ("moi devbox up", "devbox's step: the DNS record"),
            ("moi devbox up", "moi devbox up"),
            ("moi devbox up", "devbox update"),
        ]
    );
    assert_eq!(record.take().len(), 1, "the other run's change stays kept for its own run");
    // only who made it is stored
    let stored = serde_json::to_string(&mine[0]).unwrap();
    assert!(
        stored.contains("\"by\":\"devbox's step: the DNS record\"") && !stored.contains("\"run\""),
        "{stored}"
    );
}

#[test]
fn an_address_in_a_step_stands_on_its_own_line_unbroken() {
    let long = "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22dns%22%7D%5D";
    let steps =
        Steps::new("At Cloudflare: make a token", "moi tries it.", "moi says what it lacks.")
            .open("API Tokens", "https://dash.cloudflare.com/profile/api-tokens")
            .at("Or open this link, which fills the permissions in:", long);
    let text = steps.render(40);
    assert!(
        text.contains("  1. Open the page \"API Tokens\":\n     https://dash.cloudflare.com/profile/api-tokens\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!("\n     {long}\n")),
        "the long address is one line, to copy: {text}"
    );
}

#[test]
fn a_secret_says_it_is_not_shown_and_nothing_else_does() {
    let secret = Question::secret(
        "The Secret Access Key of the bucket's keys",
        "Secret Access Key:",
        "nothing is stored.",
    );
    let id = Question::text(
        "The Access Key ID of the bucket's keys",
        "Access Key ID:",
        "nothing is stored.",
    );
    assert!(secret.render("", 76).ends_with("Secret Access Key: (not shown as you type) "));
    assert!(id.render("", 76).ends_with("Access Key ID: "));
}

#[test]
fn a_step_header_fills_the_width_and_wraps_its_title_on_a_phone() {
    let wide_look = talk::look_as(talk::Look { width: 100, color: false });
    let wide = talk::step_header(3, 9, "Backups off this server (R2)");
    assert_eq!(wide, format!("\n── 3 of 9 · Backups off this server (R2) {}\n", "─".repeat(59)));
    assert_eq!(wide.lines().nth(1).unwrap().chars().count(), 100);
    drop(wide_look);
    let _look = talk::look_as(talk::Look { width: 40, color: false });
    let narrow = talk::step_header(3, 9, "Backups off this server (R2)");
    assert_eq!(narrow, format!("\n── 3 of 9 {}\nBackups off this server (R2)\n", "─".repeat(30)));
    for line in narrow.lines() {
        assert!(line.chars().count() <= 40, "{line}");
    }
    let done = talk::step_done(
        "Backups off this server",
        Some("moi-atlas-backup made; backups go there from tonight."),
    );
    assert_eq!(
        done,
        "✓ Backups off this server:\n  moi-atlas-backup made; backups go\n  there from tonight.\n"
    );
    assert_eq!(talk::step_done("Homepage", None), "· Homepage: nothing changed\n");
}

#[test]
fn colour_is_only_where_there_is_colour_and_goldens_read_it_as_markers() {
    {
        let _look = talk::look_as(talk::Look { width: 60, color: true });
        let header = talk::step_header(1, 2, "Uptime Kuma");
        assert!(header.contains("\x1b[1m"), "{header:?}");
        assert_eq!(
            talk::markers(&talk::step_done("Uptime Kuma", Some("installed"))),
            "[green]✓[/] Uptime Kuma: installed\n"
        );
    }
    let _look = talk::look_as(talk::Look { width: 60, color: false });
    assert!(!talk::step_header(1, 2, "Uptime Kuma").contains('\x1b'));
}

#[test]
fn a_choice_is_typed_as_a_number_or_a_name_where_the_arrows_cannot_be_used() {
    let options = ["Email", "Phone", "Both", "Not now"];
    assert_eq!(talk::chosen("", &options, 3), Some(3));
    assert_eq!(talk::chosen("2", &options, 3), Some(1));
    assert_eq!(talk::chosen("b", &options, 3), Some(2));
    assert_eq!(talk::chosen("PHONE", &options, 3), Some(1));
    assert_eq!(talk::chosen("9", &options, 3), None);
}

/// A choice has no yes and no no: each offer has its own line of what it does, the default is
/// the one Enter takes, and nothing repeats the subject as a prompt.
#[test]
fn a_choice_shows_each_offer_with_what_it_does_and_no_yes_or_no() {
    let _look = talk::look_as(talk::Look { width: 80, color: false });
    let choice = talk::Choice::new(
        "Where alerts go",
        [
            ("Email", "one mail for each alert"),
            ("Phone", "a push through ntfy"),
            ("Both", "the two"),
            ("Not now", "no alerts are sent"),
        ],
        3,
    )
    .now("nowhere")
    .undo("`devbox ntfy` asks again.");
    let host = Typed::new("phone");
    assert_eq!(talk::ask_choice(&host, &choice), Some(1));
    let asked = host.asked.lock().unwrap().join("");
    assert_eq!(
        asked,
        "\nWhere alerts go\n  Now:      nowhere\n  Undo:     `devbox ntfy` asks again.\n  \
         1. Email      one mail for each alert\n  2. Phone      a push through ntfy\n  \
         3. Both       the two\n  4. Not now    no alerts are sent (Enter)\nNumber or name [4] "
    );
    assert!(!asked.contains("If yes") && !asked.contains("If no"), "{asked}");
    for offer in &choice.offers {
        assert!(asked.contains(&format!("{}  ", offer.name)) && asked.contains(&offer.does));
    }
    // Enter alone takes the default, and nobody at the terminal is no answer.
    assert_eq!(talk::ask_choice(&Typed::new(""), &choice), Some(3));
}

/// The Rust source of devbox's crates: (path from the repository, text).
fn source_files() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }
    let root = devbox_tests::repo("");
    let mut found = Vec::new();
    for krate in ["devbox-cli", "devbox-core", "devbox-sync", "devbox-context"] {
        walk(&root.join("crates").join(krate).join("src"), &mut found);
    }
    found
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap();
            (path.strip_prefix(&root).unwrap().display().to_string(), text)
        })
        .collect()
}

/// Where a question may meet the terminal itself: the types, and devbox's own terminal, which
/// asks through `commands::ask_on_terminal` (that function is let through where it is defined).
const ALLOWED: [&str; 2] = ["crates/devbox-core/src/talk.rs", "crates/devbox-cli/src/terminal.rs"];

/// Every place in `files` that asks the user something without a [`Question`]: a `[y/N]` of
/// its own, a call that puts a line to the terminal, or a line read from it.
fn bypasses(files: &[(String, String)]) -> Vec<String> {
    let raw =
        ["[y/N]", "[Y/n]", ".ask(", ".ask_secret(", "ask_on_terminal(", "read_line(&mut answer"];
    let mut faults = Vec::new();
    for (path, text) in files {
        if ALLOWED.contains(&path.as_str()) {
            continue;
        }
        let mut in_tests = false;
        for (n, line) in text.lines().enumerate() {
            in_tests |= line.trim() == "#[cfg(test)]";
            let code = line.split("//").next().unwrap_or_default();
            // where devbox's terminal asks: the function itself, nothing else in its file
            if code.contains("pub fn ask_on_terminal(") || in_tests {
                continue;
            }
            if let Some(call) = raw.iter().find(|call| code.contains(*call)) {
                faults.push(format!(
                    "{path}:{}: asks without a talk::Question ({call}): {}",
                    n + 1,
                    line.trim()
                ));
            }
        }
    }
    faults
}

/// Every question devbox puts to the user is a `talk::Question`, put by `talk`: a `[y/N]`, a
/// prompt or a line read from the terminal anywhere else fails this test.
#[test]
fn every_question_devbox_asks_goes_through_talk() {
    let faults = bypasses(&source_files());
    assert!(faults.is_empty(), "questions that bypass talk::Question:\n{}", faults.join("\n"));
}

#[test]
fn a_question_that_bypasses_talk_is_found() {
    let mut files = source_files();
    files.push((
        "crates/devbox-core/src/sneaky.rs".to_owned(),
        "fn sneaky(front: &Front) {\n    print!(\"Delete everything? [y/N] \");\n}\n".to_owned(),
    ));
    files.push((
        "crates/devbox-cli/src/helper.rs".to_owned(),
        "fn helper(system: &dyn System) {\n    let _ = commands::ask_on_terminal(system, \"Sure? \", false);\n}\n".to_owned(),
    ));
    let faults = bypasses(&files);
    assert!(
        faults.iter().any(|f| f.starts_with("crates/devbox-core/src/sneaky.rs:2:")),
        "{faults:?}"
    );
    assert!(
        faults.iter().any(|f| f.starts_with("crates/devbox-cli/src/helper.rs:2:")),
        "{faults:?}"
    );
}

/// The expression a call starting at `at` makes, up to the `;` or `,` that ends it at its depth.
fn expression(text: &str, at: usize) -> &str {
    let mut depth = 0_i32;
    for (n, c) in text[at..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return &text[at..at + n];
                }
            }
            ';' if depth <= 0 => return &text[at..at + n],
            _ => {}
        }
    }
    &text[at..]
}

/// The change's own before, set where the change is made from a variable (`up`'s plan lines).
const BEFORE_LATER: [&str; 1] = ["crates/devbox-core/src/setup/mod.rs"];

/// Every change devbox makes has a before it read. A `Change` with no
/// `.before` says "none" for what was there, which is right only when nothing was, and is
/// then said in words ("not installed", "not let in"); and no before is a default put in for
/// what was not read ("none", "UTC, as its image came").
#[test]
fn every_change_has_a_before_it_read() {
    let mut faults = Vec::new();
    for (path, text) in source_files() {
        for (at, _) in text.match_indices("Change::new(") {
            let made = expression(&text, at);
            let line = text[..at].lines().count() + 1;
            if !made.contains(".before(") && !BEFORE_LATER.contains(&path.as_str()) {
                faults.push(format!("{path}:{line}: a change with no before"));
            }
        }
        for default in [".before(\"none\")", "as its image came", ".before(\"UTC\")"] {
            if let Some(at) = text.find(default) {
                let line = text[..at].lines().count() + 1;
                faults.push(format!("{path}:{line}: a default before: {default}"));
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Every undo is one whole command of devbox's (`devbox …`, which an embedder types as its
/// own), git's for the user's own branches, or "none: …" and why; never `sudo`, a raw `incus` or
/// `iptables-restore`, a `mv` that a command does, or "with the value".
#[test]
fn every_undo_is_a_whole_command() {
    let mut faults = Vec::new();
    for (path, text) in source_files() {
        for (at, _) in text.match_indices(".undo(") {
            let undo = expression(&text, at);
            let line = text[..at].lines().count() + 1;
            for wrong in ["`sudo ", "`incus ", "iptables-restore", "with the value", "`mv ", "`rm "]
            {
                if undo.contains(wrong) {
                    faults.push(format!("{path}:{line}: {wrong} in {undo}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
