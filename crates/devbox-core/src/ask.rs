//! Questions for a person at a terminal, so that nobody has to edit a file: each says what it
//! is about, where its value is found, what it is now (Enter keeps that) and what is off when
//! it is skipped. An answer is checked at once and asked for again, with the reason, when it
//! does not work; `back` returns to the question before.
//!
//! Nothing here touches a terminal: a question is put through the function the caller gives
//! ([`Put`]), which `devbox` backs with `commands::ask_on_terminal` and an embedder with its own.
//!
//! Spec: ARCHITECTURE.md § Setup (Questions).

use std::fmt::Write as _;

/// Puts a question (`true`: without echo) and returns the line answered; `None` when nobody is
/// there to answer.
pub type Put<'a> = &'a dyn Fn(&str, bool) -> Option<String>;

/// How often a question is put before it is given up as if nobody were there: whatever answers
/// the same wrong thing every time is not a person.
const TRIES: usize = 5;

/// One question.
#[derive(Clone, Copy)]
pub struct Question<'a> {
    /// One word for it in a list of settings: `domain`.
    pub name: &'a str,
    /// What is asked for: `The domain`.
    pub title: &'a str,
    /// What it is, and what it is for.
    pub what: &'a str,
    /// Where its value is found.
    pub found: &'a str,
    /// What it is now, or what is proposed: Enter takes it.
    pub value: Option<&'a str>,
    /// What is off when it is skipped; `None` for a question that needs an answer.
    pub skipped: Option<&'a str>,
    /// Asked without echo, and its value never shown.
    pub secret: bool,
    /// Checks an answer: the value as it is kept, or why it does not work.
    pub check: &'a dyn Fn(&str) -> Result<String, String>,
}

impl std::fmt::Debug for Question<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Question").field("name", &self.name).finish_non_exhaustive()
    }
}

/// How a question ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// An answer that works, as the check returned it.
    Value(String),
    /// Skipped: what the question says is off, is off.
    Skipped,
    /// `back`: the question before is asked again.
    Back,
    /// Nobody is there to answer.
    Nobody,
}

/// A question as it is put: what it is, where its value comes from, what Enter does.
fn text(question: &Question, place: Option<(usize, usize)>) -> String {
    let mut text = match place {
        Some((at, of)) => format!("\n{at} of {of} · {}\n", question.title),
        None => format!("\n{}\n", question.title),
    };
    let _ = writeln!(text, "  {}", question.what);
    let _ = writeln!(text, "  Where it comes from: {}", question.found);
    match (question.value, question.skipped) {
        (Some(_), _) if question.secret => text.push_str("  Now: set. Enter keeps it.\n"),
        (Some(value), _) => {
            let _ = writeln!(text, "  Now: {value}. Enter keeps it.");
        }
        (None, Some(off)) => {
            let _ = writeln!(text, "  Enter skips it: {off}");
        }
        (None, None) => {}
    }
    if place.is_some_and(|(at, _)| at > 1) {
        text.push_str("  `back` returns to the question before.\n");
    }
    text
}

/// Asks one question until its answer works, a few times at most. `place` is where it stands among the questions
/// asked (`(2, 4)` is shown as "2 of 4"); from the second on, `back` is an answer.
#[must_use]
pub fn one(put: Put, question: &Question, place: Option<(usize, usize)>) -> Answer {
    let mut prompt = format!("{}{}: ", text(question, place), question.title);
    for _ in 0..TRIES {
        let Some(line) = put(&prompt, question.secret) else { return Answer::Nobody };
        let line = line.trim();
        let wrong = match (line, question.value, question.skipped) {
            ("back", _, _) if place.is_some_and(|(at, _)| at > 1) => return Answer::Back,
            ("", Some(value), _) => return Answer::Value(value.to_owned()),
            ("", None, Some(_)) => return Answer::Skipped,
            ("", None, None) => "it needs an answer".to_owned(),
            (given, _, _) => match (question.check)(given) {
                Ok(value) => return Answer::Value(value),
                Err(why) => why,
            },
        };
        prompt = format!("  ✗ {wrong}\n{}: ", question.title);
    }
    Answer::Nobody
}

/// Asks the questions one after the other, each with its place. Returns the answers in the
/// questions' order (`None`: skipped); `None` when nobody is there to answer. After `back`,
/// the question before proposes what was answered to it.
#[must_use]
pub fn each(put: Put, questions: &[Question]) -> Option<Vec<Option<String>>> {
    let mut answers: Vec<Option<String>> = vec![None; questions.len()];
    let mut at = 0;
    while let Some(question) = questions.get(at) {
        let mut question = *question;
        let given = answers.get(at).cloned().flatten();
        question.value = given.as_deref().or(question.value);
        match one(put, &question, Some((at + 1, questions.len()))) {
            Answer::Nobody => return None,
            Answer::Back => at = at.saturating_sub(1),
            answer => {
                if let Some(slot) = answers.get_mut(at) {
                    *slot = match answer {
                        Answer::Value(value) => Some(value),
                        _ => None,
                    };
                }
                at += 1;
            }
        }
    }
    Some(answers)
}

/// Shows what is set on one line and asks which to change: a question's name asks that one,
/// Enter goes on. Returns, in the questions' order, the new value of each that was changed.
#[must_use]
pub fn review(put: Put, questions: &[Question]) -> Vec<Option<String>> {
    let mut changed: Vec<Option<String>> = vec![None; questions.len()];
    let mut wrong = String::new();
    for _ in 0..TRIES * questions.len().max(1) {
        let set: Vec<String> = questions
            .iter()
            .zip(&changed)
            .map(|(question, new)| {
                let value = match new.as_deref().or(question.value) {
                    Some(_) if question.secret => "set",
                    Some(value) => value,
                    None => "none",
                };
                format!("{} {value}", question.name)
            })
            .collect();
        let names: Vec<&str> = questions.iter().map(|question| question.name).collect();
        let prompt = format!(
            "{wrong}\nSet: {}\nEnter goes on; a name ({}) changes that one: ",
            set.join(" · "),
            names.join(", ")
        );
        let Some(line) = put(&prompt, false) else { return changed };
        let line = line.trim();
        if line.is_empty() {
            return changed;
        }
        wrong.clear();
        let Some(at) = names.iter().position(|name| *name == line) else {
            wrong = format!("  ✗ {line} is not one of them\n");
            continue;
        };
        let (Some(question), Some(slot)) = (questions.get(at), changed.get_mut(at)) else {
            continue;
        };
        let mut question = *question;
        let given = slot.clone();
        question.value = given.as_deref().or(question.value);
        match one(put, &question, None) {
            Answer::Value(value) if Some(value.as_str()) != question.value => *slot = Some(value),
            Answer::Nobody => return changed,
            _ => {}
        }
    }
    changed
}
