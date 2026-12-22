//! The text of every report: what `devbox` prints, and what an embedder prints for the same
//! report. Nothing here prints; the caller does.

use std::fmt::Write as _;

use serde::Serialize;

use crate::setup::ssh::{PairLink, SshConnectReport, SshKeyChange, SshKeysReport, SshStatusReport};
use crate::setup::{
    DoctorReport, DownReport, Outcome, PasswordKind, PasswordReport, Plan, StatusReport, UpReport,
};

/// What a command returns: data that can be shown to people or to programs.
pub trait Report: Serialize {
    /// The report as the text people read.
    fn human(&self) -> String;
}

/// A report as the text people read.
#[must_use]
pub fn human(report: &impl Report) -> String {
    report.human()
}

/// A report as JSON, as `--json` prints it: indented, with a newline at its end.
#[must_use]
pub fn json(report: &impl Report) -> String {
    serde_json::to_string_pretty(report).unwrap_or_default() + "\n"
}

fn noticed(notices: &[String]) -> String {
    notices.iter().fold(String::new(), |mut out, notice| {
        let _ = writeln!(out, "{notice}\n");
        out
    })
}

/// A plan as text: every step with what it found and what it will change.
#[must_use]
pub fn plan(plan: &Plan) -> String {
    let mut out = String::new();
    for step in &plan.steps {
        let _ = writeln!(out, "{:>2}. {}", step.number, step.title);
        for line in &step.lines {
            let _ = writeln!(out, "    {line}");
        }
    }
    out.push_str(&counted(plan));
    out
}

/// How many changes a plan makes, after its steps.
fn counted(plan: &Plan) -> String {
    match plan.changes() {
        0 => "\nEverything is already up to date.\n".to_owned(),
        1 => "\n1 change.\n".to_owned(),
        n => format!("\n{n} changes.\n"),
    }
}

/// What is said of an `up` after its plan: that it was done and how to reach the devbox, or
/// that nothing was changed. Commands are in backquotes and without `sudo` (devbox raises itself),
/// so that an embedder writes them as its owner types them ([`retyped`]).
#[must_use]
pub fn outcome(report: &UpReport) -> String {
    let mut reach = format!(
        "Your devbox\n\n  Editor   https://{}\n  SSH      {}\n",
        report.code_host, report.ssh_host
    );
    if !report.plan.repo_sync {
        reach.push_str("  Repositories    not cloned or synced: there is no GitHub token. `devbox up` on a terminal asks for one\n");
    }
    reach.push_str(
        "\n  A phone or a computer   `devbox pair`   a QR code for the phone's camera, or one block to paste: its key goes in by itself\n",
    );
    reach.push_str(&rex_entries(
        &report.plan.desired.config,
        &report.ssh_host,
        &report.plan.desired.user,
    ));
    match report.outcome {
        Outcome::Planned => String::new(),
        Outcome::Unchanged => format!("\n{reach}"),
        Outcome::Declined => "Nothing was changed.\n".to_owned(),
        Outcome::Applied if report.unverified.is_some() => {
            format!("\nSet up, but the public path does not answer yet (below).\n\n{reach}")
        }
        Outcome::Applied => format!("\nDone.\n\n{reach}"),
    }
}

/// `text` with each command in backquotes as the user types it: `` `devbox pair` `` becomes
/// `` `moi devbox pair` `` when `program` is `moi devbox`.
#[must_use]
pub fn retyped(text: &str, program: &str) -> String {
    const MARK: &str = "`devbox ";
    if program == "devbox" {
        return text.to_owned();
    }
    // Only a command of the server's is typed through the embedder: one of the VM's (`devbox
    // clean`, `devbox sync`) is devbox's there, and so is one both have when the text has just
    // said "in the VM".
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        let (before, from) = rest.split_at(at);
        let after = &from[MARK.len()..];
        let word: String =
            after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        let said = before.trim_end().trim_end_matches([':', ',']).to_lowercase();
        let on_server = crate::commands::HOST_COMMANDS.iter().any(|command| command.name == word)
            && !said.ends_with("in the devbox");
        out.push_str(before);
        out.push('`');
        out.push_str(if on_server { program } else { "devbox" });
        out.push(' ');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// What the Rex app's "Add Host" takes in its one field, "Server Address": with `ssh://`, without
/// which Rex speaks its own protocol to the port.
#[must_use]
pub(crate) fn rex_address(user: &str, host: &str, port: u16) -> String {
    format!("ssh://{user}@{host}:{port}")
}

/// What to paste into the Rex app to add the devbox, and the server itself while the host shell
/// is on: one line each ([`rex_address`]). Nothing while the
/// gateway's SSH server is off. The port is 22, which the router forwards to the gateway.
#[must_use]
pub(crate) fn rex_entries(config: &serde_json::Value, ssh_host: &str, user: &str) -> String {
    if !config["gateway"]["ssh_listen"].is_string() {
        return String::new();
    }
    let mut out = String::from(
        "\n  In the Rex app, add a host for each line: paste it as the Server Address. A host Rex has already needs nothing.\n",
    );
    let _ = writeln!(out, "    The devbox          {}", rex_address(user, ssh_host, 22));
    if config["host_shell"].is_object() {
        let _ = writeln!(
            out,
            "    The server itself   {}",
            rex_address(crate::setup::host_shell::SSH_USER, ssh_host, 22)
        );
    }
    out
}

/// `up`'s report as devbox shows it to its owner: what the user does elsewhere (the router) as
/// numbered steps ([`crate::talk::Steps`]) in place of the plan's lines that say it. An embedder
/// gets [`human`], whose lines it reads (moi puts its own step in place of the router's line).
#[must_use]
pub fn up_steps(report: &UpReport) -> String {
    let mut out = String::new();
    for step in &report.plan.steps {
        let _ = writeln!(out, "{:>2}. {}", step.number, step.title);
        let mut block = step.owner.as_ref();
        for line in &step.lines {
            let theirs = step.owner.is_some() && crate::router::is_router_line(line);
            if !theirs {
                let _ = writeln!(out, "    {line}");
            } else if let Some(steps) = block.take() {
                // the steps stand where the first of their lines stood
                let text = steps.render(crate::talk::width().saturating_sub(4));
                for line in text.trim_matches('\n').lines() {
                    let _ = writeln!(out, "{}", format!("    {line}").trim_end());
                }
            }
        }
    }
    format!("{}{out}{}{}", noticed(&report.notices), counted(&report.plan), outcome(report))
}

impl Report for UpReport {
    fn human(&self) -> String {
        format!("{}{}{}", noticed(&self.notices), plan(&self.plan), outcome(self))
    }
}

impl Report for DownReport {
    fn human(&self) -> String {
        let mut out = noticed(&self.notices);
        if self.done.is_empty() {
            out.push_str("nothing to remove: devbox is not set up on this server\n");
            return out;
        }
        let (did, keeps) = if self.dry_run {
            ("`devbox down` would:\n", "and would keep:\n")
        } else {
            ("Taken down:\n", "Kept:\n")
        };
        out.push_str(did);
        for line in &self.done {
            let _ = writeln!(out, "  {line}");
        }
        if !self.kept.is_empty() {
            out.push_str(keeps);
        }
        for line in &self.kept {
            let _ = writeln!(out, "  {line}");
        }
        out
    }
}

impl Report for StatusReport {
    fn human(&self) -> String {
        crate::setup::render_status(&self.0, &self.1)
    }
}

impl Report for DoctorReport {
    fn human(&self) -> String {
        crate::setup::render_doctor(&self.0)
    }
}

impl Report for PasswordReport {
    fn human(&self) -> String {
        let which = match self.changed {
            PasswordKind::Wake => "The password that wakes the devbox",
        };
        format!("{which} is changed. Every device that was signed in has to sign in again.\n")
    }
}

impl Report for SshKeysReport {
    fn human(&self) -> String {
        crate::setup::ssh::render_keys(self)
    }
}

impl Report for SshKeyChange {
    fn human(&self) -> String {
        crate::setup::ssh::render_change(self)
    }
}

impl Report for SshStatusReport {
    fn human(&self) -> String {
        crate::setup::ssh::render_status(self)
    }
}

impl Report for SshConnectReport {
    fn human(&self) -> String {
        crate::setup::ssh::render_connect(self)
    }
}

impl Report for crate::setup::ssh::UnbanReport {
    fn human(&self) -> String {
        crate::setup::ssh::render_unban(self, "devbox")
    }
}

impl Report for PairLink {
    fn human(&self) -> String {
        crate::setup::ssh::render_pair(self)
    }
}

impl Report for crate::setup::phone::NtfyReport {
    fn human(&self) -> String {
        crate::setup::phone::render(self)
    }
}

impl Report for crate::setup::update::UpdateReport {
    fn human(&self) -> String {
        crate::setup::update::render(self)
    }
}

#[cfg(test)]
mod tests {
    use super::retyped;

    /// Only what is typed on the server is typed through the embedder: a command of the VM is
    /// `devbox …` there, whoever set the server up.
    #[test]
    fn a_command_of_the_vm_is_not_retyped() {
        assert_eq!(
            retyped(
                "On the server, `devbox pair` lets it in; `devbox up --yes` too.",
                "moi devbox"
            ),
            "On the server, `moi devbox pair` lets it in; `moi devbox up --yes` too."
        );
        assert_eq!(
            retyped(
                "In the devbox, `devbox clean` frees build output; `devbox sync` too.",
                "moi devbox"
            ),
            "In the devbox, `devbox clean` frees build output; `devbox sync` too."
        );
        // A command both have is the VM's when the text says so just before it.
        assert_eq!(
            retyped(
                "in the devbox: `devbox status` says more; here, `devbox status`",
                "moi devbox"
            ),
            "in the devbox: `devbox status` says more; here, `moi devbox status`"
        );
        assert_eq!(retyped("`devbox pair`", "devbox"), "`devbox pair`");
    }
}
