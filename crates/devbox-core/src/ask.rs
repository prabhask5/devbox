//! Questions put to the owner in the terminal (ARCHITECTURE.md § Questions): the one set of
//! helpers `devbox up` asks with, and moi's `init` with it. A question says what it is about, why
//! it is wanted and where the value is found, what it is now, and what is off when it is skipped;
//! an answer is tried at once, and one that does not work is asked again with the reason.

use std::fmt::Write as _;

/// Puts a question to the owner (`true`: without echo) and returns the line they typed; `None`
/// when nobody is there to answer.
pub type Ask<'a> = &'a dyn Fn(&str, bool) -> Option<String>;

/// How often a question is put again after an answer that did not work, before giving up.
const TRIES: usize = 5;

/// One question.
#[derive(Debug, Clone, Copy, Default)]
pub struct Question<'q> {
    /// What is asked for, in a word or two: `Domain`.
    pub title: &'q str,
    /// What it is, why it is wanted, and where the value is found: whole sentences.
    pub about: &'q str,
    /// What it is now, or the default: Enter keeps it.
    pub current: Option<&'q str>,
    /// What is off when it is skipped, as a sentence without its full stop. `None`: it is needed.
    pub skipped: Option<&'q str>,
    /// The answer is not shown as it is typed.
    pub secret: bool,
    /// `(3, 8)`: step 3 of 8.
    pub step: Option<(usize, usize)>,
    /// `back` is an answer: there is a question before this one.
    pub back: bool,
}

/// What the owner answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// A value that was tried and works, as the trial returned it.
    Given(String),
    /// Enter, where there is a current value: it stays.
    Kept,
    /// Enter, where there is none and the question can be skipped.
    Skipped,
    /// `back`: the question before this one is asked again.
    Back,
    /// Nobody is there to answer, or no answer worked.
    Nobody,
}

impl Question<'_> {
    /// The question as it is shown, after `problem` with the last answer.
    #[must_use]
    pub fn text(&self, problem: Option<&str>) -> String {
        let mut text = String::new();
        if let Some(problem) = problem {
            let _ = writeln!(text, "  That did not work: {problem}");
        } else {
            match self.step {
                Some((step, of)) => {
                    let _ = writeln!(text, "\nStep {step} of {of}: {}", self.title);
                }
                None => {
                    let _ = writeln!(text, "\n{}", self.title);
                }
            }
            for line in self.about.lines() {
                let _ = writeln!(text, "  {line}");
            }
            match (self.current, self.skipped) {
                (Some(current), _) if self.secret => {
                    let _ = writeln!(text, "  {current} Enter keeps it.");
                }
                (Some(current), _) => {
                    let _ = writeln!(text, "  Now: {current}. Enter keeps it.");
                }
                (None, Some(skipped)) => {
                    let _ = writeln!(text, "  Enter skips this: {skipped}.");
                }
                (None, None) => {}
            }
            if self.back {
                let _ = writeln!(text, "  \"back\" returns to the question before.");
            }
        }
        text.push_str(if self.secret { "  (not shown as you type) > " } else { "  > " });
        text
    }

    /// Asks until an answer works. `trial` tries one and returns the value to use, or why it
    /// does not work in plain words.
    pub fn ask(
        &self,
        ask: Ask<'_>,
        trial: &mut dyn FnMut(&str) -> Result<String, String>,
    ) -> Answer {
        let mut problem: Option<String> = None;
        for _ in 0..TRIES {
            let Some(line) = ask(&self.text(problem.as_deref()), self.secret) else {
                return Answer::Nobody;
            };
            let line = line.trim();
            if line.is_empty() {
                match (self.current, self.skipped) {
                    (Some(_), _) => return Answer::Kept,
                    (None, Some(_)) => return Answer::Skipped,
                    (None, None) => problem = Some("this one is needed to go on".to_owned()),
                }
            } else if self.back && line == "back" {
                return Answer::Back;
            } else {
                match trial(line) {
                    Ok(value) => return Answer::Given(value),
                    Err(why) => problem = Some(why),
                }
            }
        }
        Answer::Nobody
    }
}

/// One of `names`, or `None` for Enter (or when nobody answers, or no answer is a name).
/// `text` is the whole question, with the names in it.
#[must_use]
pub fn choose(ask: Ask<'_>, text: &str, names: &[&str]) -> Option<usize> {
    let mut text = text.to_owned();
    for _ in 0..TRIES {
        let line = ask(&text, false)?;
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        if let Some(found) = names.iter().position(|name| name.eq_ignore_ascii_case(line)) {
            return Some(found);
        }
        text = format!(
            "  \"{line}\" is not one of: {}. Which one, or Enter to go on? ",
            names.join(", ")
        );
    }
    None
}

/// `y` or `yes`; anything else, and nobody there, is no.
#[must_use]
pub fn agreed(ask: Ask<'_>, question: &str) -> bool {
    matches!(ask(question, false).unwrap_or_default().trim(), "y" | "Y" | "yes")
}
