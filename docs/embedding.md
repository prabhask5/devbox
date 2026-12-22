# Using devbox as a library

Everything the `devbox` command does on a host is a Rust library, published as three crates. Another program can embed them and offer the same commands with its own way of reaching the machine, its own firewall and its own prompts. [moi](https://github.com/prabhask5/moi), a daemon that runs a Linux server, does exactly that as `moi devbox …`.

| Crate | What |
|---|---|
| `devbox-core` | `up`, `down`, `status`, `doctor`, `password`, `ssh keys`, `ssh status`; the same commands as a person runs them (`commands`), how they talk to the person at the terminal (`talk`: questions, steps on another site, changes), the settings `up` asks for (`ask`), the changes kept (`kept`) and the terminal they are shown on (`ui`); the config files; the Incus client |
| `devbox-sync` | the repo sync ([sync.md](sync.md)) |
| `devbox-context` | the developer context ([context.md](context.md)) |

## The shape of it

**Every command is a function that returns a report.** In `devbox_core::setup`:

```rust
up(sys, &UpOptions, &mut dyn Confirm) -> Result<UpReport>
down(sys, &DownOptions) -> Result<DownReport>          // with dry_run: what would be removed, and what stays
status(sys, &StatusOptions) -> Result<StatusReport>
doctor(sys, &StatusOptions) -> DoctorReport            // a check that fails is a result, not an error
password(sys, &PasswordOptions) -> Result<PasswordReport>
```

Reports are plain data (`serde::Serialize`). `render::human(&report)` and `render::json(&report)` make the text the `devbox` command prints, so an embedder's output is byte-identical; `render::plan` and `render::outcome` are the two halves of an `up` for a caller that shows the plan before applying it. Neither the library nor the renderers print, read standard input, parse arguments or exit.

**Nothing in `setup` prompts.** Passwords are fields of `UpOptions` (`None` keeps the stored hash, or fails with "needs a password" when there is none). Agreement to a plan goes through the `Confirm` trait (`confirm(&mut self, &Plan) -> bool`, and `progress(&mut self, step)` as each step starts); `setup::Yes` agrees to everything, and a plan that changes nothing is not put to it. When `/etc/devbox` already holds config and secrets, `up` needs no input at all and rebuilds the VM from the `[provision]` section. That is how a restored server gets its devbox back. `down` removes what `up` made and keeps the VM; `DownOptions::delete_vm` deletes it too, and `DownReport::vm` names it, so that your command can ask its owner first. An instance with devbox's name that devbox did not make stops `up`; `UpOptions::set_aside` is the owner's agreement to have it renamed `<name>-old`, which only an answer at a terminal should set.

**The commands as a person runs them** are in `devbox_core::commands`, so an embedder offers exactly what `devbox` offers, questions, live progress and text included:

```rust
up(&Front, UpOptions, &UpFlags, &mut dyn UpExtras, out) -> Result<Done, Failed>
down(&Front, &DownOptions, yes, out)     update(&Front, &UpdateOptions, (yes, json), out)
status / doctor / ntfy / ssh_keys / ssh_connect / ssh_status / password
```

`Front` is the `System`, the command as your owner types it (`"moi devbox"`, in every "run …" the commands print) and the `talk::Terminal` that answers its questions and keeps its changes (devbox's asks on the controlling terminal; moi's host is one; `talk::Answers` answers from a function, for tests). `commands::up` asks for the settings no option gave (domain, user, dotfiles, the size of a new VM) and whether to set a foreign instance aside, and `commands::down` asks about the VM by name, all through that terminal; with `yes` or a dry run nothing is asked. Every change a command makes is told to the terminal as a `talk::Change` (`Record::add`), and shown, summed up (`talk::summary`) and kept by you: devbox keeps its own in `/var/lib/devbox/changes.jsonl` (`kept`), which `devbox log` shows. An update of devbox is kept there as a change of `kept::RELEASE` from one release to the next, and `kept::updates(&kept::read(sys, &kept::file(&paths)))` lists them, for a daily job that takes its snapshot after one. `UpExtras` is your part around `up`: `prepare` (options before the plan and after agreement), `plan` (change the shown plan, add your own changes, or a reason not to apply) and `applied` (after devbox's part); `NoExtras` adds nothing. `Done { code, changed }` says whether the host changed. To look like `devbox` on a terminal, install `devbox_core::ui` once at your real entry: `ui::install(Ui::new(Style::detect("<your program>", …), Box::new(stderr)))`; `<YOUR PROGRAM>_PLAIN=1` then turns it off. Without that nothing is drawn, so tests stay plain.

**Questions of your own** can be put the same way. `devbox_core::talk` is moi's `talk` module, moved here so that both programs talk alike: `Question` (yes or no, a line, or a secret, with Now, If yes, If no and Undo, and the `Steps` to take first), `ask_yes_no`, `ask_choice` (the arrow keys where the terminal can, a number or a name where it cannot), `ask_line`; `Steps` (numbered, with an address on a line of its own, how it is checked and what to do when it fails); `Change`, `Place`, `Record`, `summary`, `by`. The width rules for a phone and the plain output without a terminal are moi's. `devbox_core::ask` has the settings helpers `up` uses on top of it: a `Question` (what it is, where its value is found, what it is now, what is off when skipped, a check), `ask::one` (asked until the answer works; Enter keeps the value or skips), `ask::each` (one after the other with "2 of 4", and `back`) and `ask::review` (what is set; a name changes that one). Each takes the `talk::Terminal` to ask.

**All access to the machine goes through one trait**, `devbox_core::system::System`:

| | |
|---|---|
| programs | `run(&Command) -> io::Result<Output>` |
| files | `read`, `read_dir`, `exists`, `metadata`, `read_link`, `write(path, data, mode)`, `append`, `create_dir_all`, `remove_file`, `symlink`, `set_mode`, `set_owner` |
| sockets | `connect_unix(path) -> io::Result<Box<dyn Conn>>` |
| the rest | `env`, `now`, `monotonic`, `sleep`, `random_bytes` |

`system::Host` is the real machine. The library crates use nothing else of the operating system (no `std::fs`, `std::process`, `std::net` or `std::env`; a lint enforces it), so an embedder that implements `System` decides everything devbox does to the machine, and a test that implements it needs no machine.

**Incus is spoken over a connection you provide**: a small blocking HTTP/1.1 client on `System::connect_unix`. There is no HTTP crate, no TLS stack and no async runtime in the dependency tree; GitHub is asked through `curl` and git through `git`, both run through `System`.

**The firewall is a trait.** `devbox_core::firewall::Manager` has `check` (changes nothing; it is what the plan shows), `ensure`, `remove` and `describe`. The built-in managers are ufw, nftables, `moi` (moi's rules file, applied by moi) and `none`. Pass your own in `UpOptions::firewall_manager` and `DownOptions::firewall_manager`, and devbox runs no firewall command and edits no firewall file.

**Errors** are `thiserror` enums, `Send + Sync + 'static`, and every message a person may see says what to do next. No `anyhow`, no panics on bad input.

## Dependencies

Besides the standard library: `serde`, `serde_json`, `toml`, `thiserror` and `argon2`. `rust-version` is 1.88. Licenses are permissive, and everything comes from crates.io.

## Versions

The crates are versioned on their own, apart from devbox's releases. While they are `0.x`, a minor version may break the API: pin `devbox-core = "0.<minor>"`. Breaking changes are named in the release notes.

**0.9.20** (QA pass 8). Nothing breaks a call; an embedder that holds the texts below in goldens rewrites them. Added: `sessions::disk_problem_with(system, home, total, free)`, which is `sessions::disk_problem` with an ending when the last cleanup left a limit over and says why (`VM's disk is 96% full: 2.3 GiB free of 58.0 GiB; …; builds over its limit (9.0 GiB of 8.0 GiB), not pruned: cargo build runs in feed`); `disk_problem` itself is as it was, and the string's beginning is the interface it always was. What says something new: a repository's build output is held only by a build that runs in it (`cargo`, `rustc`, a linker, `go build`, a node build, by what the process is), so `sessions::clean`'s report says `not pruned: cargo build runs in <repository>` where it said that a program runs there, and a shell, an editor or an agent standing in a repository holds nothing (8G). The login test of the two blocks a computer pastes (`commands::pair`'s for a computer, `commands::ssh_connect`'s) is one shell function, `devbox_login`, in place of `ssh -o BatchMode=yes <alias> true`: it logs in on a terminal, never waits longer than 20 s, and takes the gateway's word that the devbox sleeps for the key being let in. The blocks' text changed with it, `--json`'s `script` included, and they end with ``Done. The devbox is asleep: `ssh devbox` wakes it.`` and ``ok. The devbox is asleep: `ssh devbox` wakes it.`` when it sleeps (8K): an embedder that holds either block or keeps a list of what its commands say adds these. In the gateway and `devbox-cli`, which an embedder's host gets with the release: an agent that has had no turn yet waits (`Claude Code has had no turn yet`, 8H); typing during a warning is a key at a shell's prompt, or the second input a program had not just asked its terminal for (8I); and a shell's prompt comes back under a notice whatever sets its terminal's size meanwhile (8J). `devbox-cli` now uses `rustix`'s `fs` feature beside `termios`; the libraries are without it, as before.

**0.9.19** (QA pass 7). Nothing of the API changed, and nothing an embedder calls says anything new: the three crates are as 0.9.18 but for the number, published so that they stay in step with the release. What changed is in the gateway and in `devbox-cli`, which an embedder's host gets with the release: the gateway's notices are drawn by the shells of the VM at their prompt and written into no terminal (`devbox nudge --tell` answers with how many shells drew it, as before); the save is said as `devbox is saving its memory, then sleeps (about 1m 19s)` everywhere, the page included; the history's kind `cut` is `frozen` (`frozen  claude on pts/5 was at work: frozen with the VM, goes on after the wake`), which `commands::status_why` prints as the gateway wrote it, so an embedder that holds `status --why`'s output in goldens with a `cut` line rewrites that line; `/__devbox/history` and `decisions.json` never have the kind `cut` again, an older file's included.

**0.9.18** (QA pass 6). Nothing breaks a call: an embedder that builds `setup::sleep::Found` or `setup::ssh::SshKey` itself names their new field, and one that holds the texts below in goldens rewrites them. Added: `commands::live(front, text)`, a line for the live region with the command as it is typed (6T); `setup::sleep::Found::working`, the agents at work by name, which `commands::sleep` with `--yes` says it freezes mid-turn (6O); `agents::Righted`, `agents::Merged::righted` and `agents::Applied::righted`, devbox's own hooks that were put right, each a change (6O); `setup::ssh::KeyNames` and `SshKey::names` (in `--json` as `names`, only when a key is named differently in each list), `setup::ssh::remove_each`, which tells each list's removal as it happens, and `setup::pair::let_in_each` (6A); `setup::inspect::vm_runs_another`, `status --json`'s `vm.devbox` and `doctor`'s check `vm-devbox`, the release the VM says it runs when that is not the one it is named (6M); `archive::{expire, KEPT_FOR}` and `sessions::cleanup_failed_path`, with the health string `cleanup failed: <what>` among `sessions::problems` (6N). Changed: `commands::ssh` removes a key from every list chosen and keeps one change for each, each with its own undo, where it stopped after the first list (6A); `commands::sleep` says why the gateway keeps the VM awake when the host's own address is not the loopback one, and never prints an empty reason (6T, 6R); `up` empties the bundle's directory in the VM before every install, puts a `devbox` there only with its release's name and checksum (a release's directory on the host keeps its `SHA256SUMS`), reads the version from a VM that is awake instead of from its record, and changes the cleanup setting alone without installing the VM again (6M, 6L); `vm/install.sh` changed, so every host installs its VM once more at the first `up`; the computer's pair block writes `IgnoreUnknown UseKeychain` as the first line of `~/.ssh/config`, asks `ssh -G` whether the file is still read and puts it back when not, and takes only the gateway's own `"ok":true` for the key having arrived (6I, 6J); `setup::ssh::Unsigned`'s sentence, and `ssh status` and `doctor` read the keys never signed with from the gateway's `ssh/keys-unsigned.json` (6K); `devbox_sync::GONE` ends with what becomes of the copy now (the cleanup moves it to `~/archive`), and begins as before; `archive::in_vm`'s `needed_by` names `devbox undo`; `sessions::Drift::human`'s last line. `devbox-cli` (not a library) no longer has `archive_gone`, `gone_branches` and `clean::offer_stop`: the VM's cleanup asks nothing (6N).

**0.9.17** (QA pass 5, Parts 7–8). Breaking: `setup::sleep::ask` takes `by`, the command that asks ("moi (devbox-core 0.9.17)"), and `setup::sleep::Answer` has `Unknown`, an answer this version does not read; `commands::sleep` fails within `setup::sleep::TAKEN_WITHIN_SECS` when the gateway does not take the request, and refuses at once without a terminal when a yes would be needed (5AU). Added: `CORE_VERSION`; `setup::sleep::{gateway_version, TAKEN_WITHIN_SECS, SILENT_WITHIN_SECS, STATES}`; `zone::sleeps_at_after` (5AS); `setup::ssh::{Unsigned, unsigned_in}` and `SshStatusReport::{unsigned, zone}` (5AO); `setup::pair::{computer_undo_block, MAC_AGENT}` (5AP); `setup::sleep::{going, kept_awake}`, the sleep that is near or under way and what last kept the VM awake, as `status` and `--why` say them, `status --json`'s `gateway.lifecycle`, and `agents::SAVE_WAIT_SECS` (5AQ). Changed: `status`'s line for a sleep under way goes on after its step ("; this can't be stopped", "; anything you do calls it off"), and its `awake.goingToSleep` is false during the warning; the working hooks devbox installs for agents have a limit of `SAVE_WAIT_SECS`, since they hold a turn while the VM's memory is saved (5AQ); `doctor`'s line for a key says only what was asked, and fails when the device offered the key and never signed with it (5AN); the computer's pairing block uses the agent's key by its own file, and on a Mac keeps it in the Keychain and the agent (5AP).

**0.9.16** (QA pass 5). Added: `talk::running_by`, the command or job running on the thread, which `kept::keep` gives a change kept without one; `setup::Step::why_of`, a change's own reason, which every change of `up` carries when it is not its step's (5AE). Changed: `up` and `update` take no snapshot of the VM, and the next `up` deletes the ones an earlier devbox took (5K); `archive::on_host` lists no snapshot, only the releases before the one in use; `kept::render` lists newest first, and a change kept with no `by` names the command that ran (5AI); the VM's time zone is read from a running VM when devbox has no record of it, and a sleeping VM is not checked nor woken for it (5AD); a VM `up` starts from its saved memory has its clock set to the host's first (5AG); the gateway's health may say `VM clock not set after its wake: …` (add, never change). Removed: nothing of the API.

**0.9.15** (QA pass 4). Added: `archive` (`Entry`, `Clean`, `age`, `in_vm`, `on_host`, `total`, `size_words`, `status_line`, `list`, `json`, `clean`) and `commands::{archive, Archive}` with the host command `archive` in `HOST_COMMANDS` (flags `--json`; `archive clean` takes `--older-than` and `--dry-run`), what devbox keeps and how it is emptied once `delete` is typed; `talk::Terminal::changed`, with a default that does what `talk::changed` did, for a terminal that writes each change down as it happens; `System::stdin`, empty by default, with `Host::with_stdin` and `FakeSystem::set_stdin`; `Zone::name` and `Zone::localize` (RFC 3339 stamps in a text, made local); `time::now_secs`; `setup::sleep::{step, step_says}`, the one wording of a sleep under way; `setup::ssh::connect_undo_block` and `SshConnectReport::undo`; `SshKey::key` and `SshKeyChange::was`, kept for undos and left out of `--json`; `Action::VmZone`, the VM given the host's time zone; `setup::{Taken, metrics_blocked, metrics_free, metrics_question, metrics_freed}`, what has the metrics agent's port and the question `up` asks about it (the metrics script's new verb `free`). Changed: `kept::render(kept, word, zone, now)` and `dotfiles::kept_summary(kept, zone, now)` show local times; `Ban::sentence(&zone)` and `RateLimit::sentence(&zone)`; `SshKeysReport` and `UnbanReport` carry the zone (not in `--json`); `setup::sleep::Answer::Sleeping` carries the step under way; every undo `up` keeps is one whole command (with the embedder's program) or "none" and why. Removed: `config::GatewayNtfy` and `NotifyWakes`, with `GatewayConfig::ntfy`: the gateway pushes no wake, and an old `gateway.toml` that has `[ntfy]` still loads.

**0.9.14** (QA pass 3). Added: `zone`, the machine's time zone read from its zoneinfo (`Zone::load`, `clock`, `stamp`, `near`, `sleeps_at`), the one reader every time shown to a person goes through, with the zone's name; `HostCommand::flags`, each host command's flags as its help lists them, for an embedder's parity test, so a struct literal of it needs one; `agents::{Agent, Updates, AGENTS, programs}`, the one list of agents; `kept::notes(tag)`, where a release's notes are; `sessions::{BUILD_OUTPUT, build_outputs, disk, disk_line, disk_problem, percent_used, DISK_PROBLEM, DISK_PUSH}` and `Cap::items`, what a limit removed by name; `DotfilesClean::builds_gib`. Changed: `commands::status_why(&Front, json, all, out)` takes `all` (`--all`: every decision of the day; without it the latest 15, newest first, in local time); `StatusReport` has the host's zone as a second field, which `--json` leaves out; every change `up` keeps has a before, an after, a why and an undo of its own (no "as it was", "changed", "done" or "step N of the plan"); `kept::render` says an update as "devbox updated from vX to vY" with its notes. `devbox busy --json` has `disk` and takes the hidden `--sleeps-at`; the gateway's `/__devbox/status` has `vmDisk`.

**0.9.13** (moi's `talk` becomes a re-export of this one; pushes worth reading). Added: `talk::Change` has `run`, the run it belongs to (the outermost `talk::by` on the thread; not stored), so a struct literal of it needs one (`Change::new` fills it empty); `by` is now the innermost label, the command or step inside the run that made it; `Record::keep` keeps a change without showing it (one devbox's record showed already). `setup::ssh::Ban` has `yours` (the address could be the owner's: a key that is let in came from it, or it is in the house's range; a gateway from before says nothing, read as `true`), so a struct literal of it needs one; the gateway's `/__devbox/status` has `ssh.yoursBans`, the bans of the last 24 hours that could be the owner's. `ntfy::NtfyError::Blank`: `ntfy::publish` refuses a push without a title or a text and names its caller. Changed: `Record::take_by` takes the changes of a run, and fills `by` only where nobody said it; `Steps::instead` refuses, in a debug build, another way whose check or failure is word for word the first one's. A ban is pushed to the phone only when it could be the owner's, and its push names the embedder's command; `status` says how many of the day's bans were and lists only those; `doctor` warns only for those.

**0.9.12** (QA pass 2: agents that wait let the VM sleep, only a person wakes it, the owner's command in everything printed). Changed: `files::ssh_host(config, command)` takes the embedder's command (`None` for devbox); `pair::let_in` takes `(name, rename)` and returns `LetIn`; `ui::Style` has `stdout_piped`, so a struct literal of it needs one (`Style::PLAIN` has it false); `UpOptions` has `command` (`..Default::default()` keeps it `None`, and `up` fills it from `Front::program`). `Front::ask` is now `Front::terminal: &dyn talk::Terminal`, and `ask::one`, `ask::each`, `ask::review` and `commands::sleep_anyway` take one in place of a function (wrap a function in `talk::Answers::new(&f)`); `setup::Confirm` has `changed(&mut self, talk::Change)`, which does nothing unless implemented; `talk::Place` has `Devbox`. Removed: `sleep::written` and `sleep::free` (the sleep's writes are counted by the gateway, `sleep::slept_in_a_day`); `ask::Put` and `ask::YesNo` (a question is a `talk::Question`).

| Added | |
|---|---|
| `talk`: `Question`, `Kind`, `Steps`, `Step`, `Change`, `Place`, `Record`, `NOWHERE`, `Kept`, `Look`, `look`, `look_as`, `width`, `wrap`, `labelled`, `bold`, `tick`, `cross`, `bang`, `markers`, `step_header`, `step_done`, `hint`, `ask_yes_no`, `confirm_within`, `ask_choice`, `chosen`, `ask_line`, `ask_line_within`, `summary`, `changed`, `by`, `WAIT` | moi's `talk`, with the same names, signatures and output, so that moi re-exports it |
| `talk::Terminal` (`ask`, `at_terminal`, `can_choose`, `choose`, `ask_secret`, `changes`), `talk::Answers`, `talk::log_with(command)` | what moi's `Host` gave `talk`, as a trait moi's `Host` has as a supertrait; answers from a function; the command the summary names (`moi log` unless set) |
| `kept::{FILE, RELEASE, file, keep, read, updates, update, render, Update}` | the changes kept in `changes.jsonl`, and the updates among them |
| `router::steps(lan, port, public)`, `router::is_router_line(line)`, `render::up_steps(&UpReport)` | the router as numbered steps, in place of the plan's lines that say it (devbox shows that; an embedder gets `render::human`, whose lines it reads) |
| `ui::Ui::measured()` | the style with the terminal's width asked now |
| `commands::HostCommand`, `HOST_COMMANDS`, `host_command(name)` | the host commands with their help and live title, for an embedder to list the same |
| `commands::doctor_fix_with`, `ssh_keys_with`, `ssh_host_keys_with` (each with `&mut dyn UpExtras`) | a fix or a key change that runs `up` runs the embedder's |
| `commands::Failed::retyped(program)`, `render::retyped(text, program)` | `` `devbox …` `` as the owner types it; every public command of `commands` now writes this way |
| `files::embedder(sys, &Paths)` | the embedder that set the host up (`ssh-host.json`'s command), `None` for devbox |
| `ssh::let_key_in(sys, &SshOptions, list, key, name, rename)` | letting a key in that keeps the name of one let in already |
| `sessions::branch_done`, `sessions::in_use` | a branch whose work is merged and holds nothing unsaved; a directory a process works in |
| `devbox_sync::GONE` | what a sync says of a repository GitHub no longer has |
| `config::SLEEP_IDLE`, `config::SLEEP_MIN_UP` | the sleep's defaults, 5m and 10m |
| `inspect::SLEEP_WRITES_WARN` | 100 GiB written by sleeps in a day, past which `status` warns |
| `sleep::asleep_at`, `sleep::slept_in_a_day`, `time::hh_mm_ss` | when the VM went to sleep; the sleeps of the last day; a time of day |
| `agents::OPENCODE_PLUGIN`, `agents::opencode_plugin(home)` | the OpenCode plugin that tells devbox when OpenCode works or waits |

**0.9.11** (`devbox pair`, and a ban that never locks the house out). `commands::Keys::Remove` changed from `Remove(which)` to `Remove { which, from }` (`from: None` asks when the key is in both lists, and takes it from both without a terminal); a struct literal of `SshKey` needs `reaches`. Nothing else was removed or changed.

| Added | |
|---|---|
| `commands::pair(&Front, &PairAsk, &mut dyn UpExtras, json, out)`, `PairAsk { to, device, name }`, `PairReport`, `PairedEntry` | `devbox pair`: the two questions (what to reach, which device), the host shell turned on through `commands::up` (with the embedder's extras) when it is off and asked for, the QR code or the computer's block, the key into every list chosen, each entry tested through the gateway, and the wait for the first login. `ssh keys pair` runs it |
| `commands::ssh_unban(&Front, address, json, out)`, `commands::ssh_bans(&Front) -> Option<Vec<Ban>>` | `devbox ssh unban`; the addresses banned now, `None` when the gateway cannot be asked |
| `devbox_core::setup::pair` | the module: `Reach` (`Devbox`, `Server`, `Both`; `parse`, `word`, `lists`, `of`), `Device` (`Phone`, `Computer`), `Place` and `place(sys, &Paths)`, `Entry` and `entries(&Place, Reach)`, `named`, `open` (the link with its entries), `let_in`, `Probe` (`Accepted`, `Refused`, `Unknown { why }`) and `probe(sys, &Paths, user, key)`, `first_login`, `FIRST_LOGIN_WITHIN`, `computer_block(url, &[Entry], host_key)`, `tested` |
| `ssh::KeyList` (`Vm`, `Host`; `ALL`, `path`, `reaches`), `SshKey::reaches` | the two lists of keys; where a key may go (`devbox`, `server`) |
| `ssh::keys` lists every key | both lists, each key once, the VM's first; `--json` has `reaches` for each |
| `ssh::lists_with`, `ssh::remove_from_lists`, `ssh::public_key`, `ssh::reaches`, `ssh::last_used` | the lists that have a key; removal from the lists chosen; a key's line by its fingerprint; where it may go; when it last logged in |
| `ssh::pair_with(sys, &SshOptions, name, device, entries)`, `ssh::pair_key` | `pair` with the device and the entries the page shows; the wait for the key, without letting it in |
| `ssh::gateway_host_key(sys, &Paths)` | the gateway's SSH host key, `type base64` |
| `ssh::Ban` (`address`, `until`, `after`, `house`; `sentence()`), `ssh::bans(sys, &Paths)`, `ssh::unban(sys, &SshOptions, address) -> UnbanReport` | the gateway's bans; lifting one through `ssh-unban.json` |
| `Paths::ssh_host_file()`, `Paths::ssh_unban()`; `files::ssh_host(config)` | `/etc/devbox/ssh-host.json` (written by `up`, removed by `down`) and `/etc/devbox/ssh-unban.json` |
| `FakeSystem::meanwhile(f)` | what another process does while a command on the fake machine sleeps |
| `github::RateLimit` (`limit`, `remaining`, `reset`; `sentence()`, `low()`), `github::rate_limit(sys, api, token)`, `github::get_if_changed(sys, api, token, path, etag) -> (Fresh, Option<RateLimit>)`, `github::Fresh` (`Changed(value, etag)`, `Same`); `time::hh_mm` | GitHub's allowance, from `/rate_limit` and from an answer's headers; a conditional GET, whose 304 GitHub does not count |
| `devbox_sync::Tally` (`done`, `total`; `see(&Event) -> bool`), `devbox_sync::rate_limit(sys, state_dir)`, `KEEP_REQUESTS`, `RATE_FILE` | how far a sync is, counting only repositories (`~/dotfiles` included); the allowance the last sync saw; below how many requests left a sync does not list |
| `commands::sleep(&Front, SleepAsked { yes, if_idle }, out)`, `commands::EXIT_NOT_ASLEEP`, `commands::sleep_anyway(put, listed)` | `devbox sleep` on the host: `maintain` when due, the question about what is at work (*Not now* the default), the gateway asked through `sleep-request.json`, the GiB written while it saves, the time it slept. `moi devbox sleep` runs it |
| `commands::status_why(&Front, json, all, out)` | `devbox status --why`: the gateway's sleep and wake decisions of the last 24 hours |
| `devbox_core::setup::sleep` | the module: `Found` and `look(sys, &Paths)` (the VM's state, what is at work and what waits), `ask(sys, &Paths, if_idle, by)` (`by` names the command that asks: "moi (devbox-core 0.9.17)"), `Answer` (`Unknown` is an answer this version does not read) and `answer(sys, &Paths, at)`, `gateway_version`, `written`, `free`, `why`, `render_why`, `now_secs`, `REQUEST_FILE`, `ANSWER_WAIT_SECS`, `TAKEN_WITHIN_SECS`, `SILENT_WITHIN_SECS`, `STATES` |
| `devbox_core::router` | the router's words for `up`, `doctor` and an embedder's plan: `forward(lan, port)` (the line that begins with `FORWARD_BEGINS`), `reserve(lan)`, `shared_address(public)` (CGNAT), `reached(&status)` (when a connection from the internet last reached the gateway, Unix ms) |
| `sessions::Record::closed_at`; `config::Idle::{agents_waiting, leftovers}`, `Idle::leftovers_for()` | when `devbox clean` first found a terminal closed with something running; the dotfiles' `[idle] agents_waiting` and `leftovers` |
| `sessions::npm_leftovers(sys, modules)`, `CleanReport::npm_leftovers` | npm's staging directories left by an install that stopped partway, which the cleanup removes (`clean --json` has `npm_leftovers` only when it removed some) |

Sync when GitHub refuses: a sync asks `/rate_limit` before the list and the list with `If-None-Match` (kept in `github-answers.json`); with fewer than 200 requests left it does not list, and with the list not had no repository is called gone. `status --json` in the VM has `github` (`limit`, `remaining`, `reset`) while less than a tenth is left. `devbox-sync` depends on `serde_json`, which `devbox-core` already did. Agents that went missing: `up`'s plan puts back the agents that do not run in a running VM (`+ agents: put back …`), `doctor`'s `agent-<name>` checks that each runs, and `doctor_fix` names `moi devbox …` under moi and says a check a fix did not fix. A struct literal of `CleanReport` needs `npm_leftovers`. `status --json` has `gateway.ssh.bannedAddresses` from a gateway of this release; `status` adds a line per banned address. `doctor` adds the check `ssh-bans` and one `ssh-key-<fingerprint>` per key while the gateway's SSH server is on. `up` writes `ssh-host.json` (one more line in its plan on a host that has none). `/__devbox/status`'s `ssh` has `bannedAddresses`.

Agents waiting for you, and `devbox sleep`: `status --json` passes the gateway's `state` (`asleep`, `stopped`, `waking`, `awake`), and `status` says "asleep since HH:MM UTC, put to sleep by you" and, while the VM is up, why it is awake or when it sleeps, with the last restart of the countdown and the agents waiting. `/__devbox/status` adds `state`, `sleepAsked`, `idle.agents`, `idle.lastActivity`, `idle.sleepsAt`, `idle.leftovers` and `ssh.reachedFromOutside`; the health adds `state`. The gateway reads `/etc/devbox/sleep-request.json` (written by `setup::sleep::ask`) and keeps its decisions in `/var/lib/devbox/gateway/decisions.json`. A struct literal of `config::Idle` needs `agents_waiting` and `leftovers`, one of `sessions::Record` `closed_at`. `up`'s step 11 has two more lines (reserving the address, CGNAT) and its last line changed; the forwarding line is unchanged.

**0.9.10** (nothing the owner has to work out alone). Nothing was removed or changed; a struct literal of `SshStatusReport` needs the new fields.

| Added | |
|---|---|
| `commands::doctor_fix(&Front, out)` | `devbox doctor --fix`: the checks, then what devbox can fix (at once what is safe, after a question the rest, `up` through `commands::up`), then the checks again. `commands::doctor` ends with how many it would fix |
| `setup::run_fix(sys, &StatusOptions, &check)` | runs one check's fix, on the server or in the VM |
| `render::rex_entries(config, ssh_host, user)` | what to type into the Rex app for the VM, and for the server while the host shell is on, as the end of `up` and `ssh status` show it |
| `SshStatusReport::user`, `host_shell`, `rex` | the VM's user, whether the host shell is on, and the Rex entries for people (not in `--json`) |
| `agents::merge_agent_hooks(sys, path, wanted, &Merge) -> Merged` | `merge_hooks` with kits' hooks taking the place of an older install script's entry, and entries whose file is gone counted as absent (`Merged::replaced`, `broken`). `merge_hooks` is unchanged |
| `agents::remove_broken_hooks(sys, home)`, `agents::BROKEN_HOOKS` | takes out the owner's hook entries whose file is gone; where the VM lists them |
| `dotfiles::WAITING`, `INSTALL_RECORD`, `CONTEXT_BRANCH_HOME`, `context_home` | what of the dotfiles waits for `up`; the `install` script's hash as `up` last ran it; where the context on its own branch is written |
| `sessions::worktree_done(sys, dir)` | why a worktree is ready to go, as `devbox clean --worktrees` decides |
| `devbox_sync::pull_dotfiles(sys, &Options)` | updates `~/dotfiles` as sync does, moving it off a branch that is gone when nothing is lost |

`doctor --json`: a check whose fix devbox can run has `run` (`where`: `server`, `vm` or `vm-root`; `command`; `safe`), and two warnings are new, `dotfiles-waiting` and `agent-hooks`. `status --json` has `dotfilesWaiting` and `brokenHooks`, only when there are some. `ssh status --json` has `user` and `hostShell`. With `[context] branch`, the context is written in `~/.local/share/devbox/context-branch/` and no longer in the dotfiles' checkout.

**0.9.9** (what every agent gets, sessions that leave nothing behind, agent kits and the declarative dotfiles). Nothing was removed or changed; a struct literal of `UpOptions`, `HostConfig`, `GatewayConfig`, `DownReport`, `config::Provision`, `DotfilesAgents`, `DotfilesVm`, `DotfilesContext` or `DotfilesManifest` without `..Default::default()` needs the new fields.

| Added | |
|---|---|
| `devbox_core::agents` | the module: the machine instructions, `qa`, the skills, the hooks, the services' PATH and what every repository ignores, for every agent in the VM. `apply(sys, &Setup) -> Applied` (`changed`, `notes`), `Setup { home, dotfiles, agents, context_dir }`, `render(sys)`, `own_hooks(home, agent)`, `exclude_block()`, `exclude_in(sys, git_dir, &mut Applied)`; `SKILLS`, `QA`, `INSTRUCTIONS`, `SKILLS_HOME`, `QA_HOME`, `INSTRUCTIONS_HOME`, `IGNORED` |
| `devbox_core::sessions` | the module: a record per Rex terminal and the cleanup once it is over. `start`, `env_lines`, `variables`, `hook`, `HookInput`, `Terminals` with `State` (`Open`, `Lingering`, `Over`, `Unknown`), `Record`, `AgentRecord`, `read_record`, `write_record`, `records`; `clean(sys, &CleanOptions) -> CleanReport` (`sessions`, `records`, `caps`, `drift`, `freed`, `problems`; `human()`, `worth_saying()`), `last_report`, `problems`, `switched_off`, `agent_files`, `Removed`, `SessionOutcome`, `Cap`; `ready_worktrees`, `remove_worktrees`, `Worktree`; `Drift`, `DriftItem`; `STATE`, `LABEL`, `RECORDS_KEPT_SECS` |
| `UpOptions::cleanup` | `Option<bool>`: `devbox up --cleanup on\|off`; `None` keeps what the host has |
| `config::Provision::cleanup` | `Option<bool>`: `[provision] cleanup`, written only as `false` |
| `config::DotfilesAgents::skip`, `hooks`; `config::DotfilesHook` | `[agents] skip` and `[[agents.hooks]]` (`event`, `matcher`, `run`, `timeout`) |
| `config::DotfilesClean`, `DotfilesManifest::clean` | `[clean]`: the limits, `var_tmp_days`, `drift_gib`, `keep` |
| `devbox_core::kits` | the module: agent kits. `Source` (`parse`, `url`), `github(sys)`, `parse(text) -> Format` (`version`, `instructions`, `skills`, `hooks: Vec<KitHook>`, `warnings`), `update(sys, home, &[DotfilesKit], fetch) -> Vec<Kit>` (`name`, `source`, `dir`, `commit`, `format`, `problem`, `added`; `version()`, `command(&KitHook)`, `skills(sys)`), `installed`, `probe(sys, scratch, source)`, `Added` (`summary()`), `skill_name`, `read_state`, `report`, `write_state`, `line`; `HOME`, `STATE`, `MANIFEST`, `FORMAT_VERSION`, `GITHUB` |
| `devbox_core::tools` | the module: `[vm] mise`, `[vm] rust` and `[agents.claude.settings]`. `apply(sys, home, &DotfilesVm, &DotfilesClaude, &mut agents::Applied)`; `STATE`, `MISE_INSTALLER`, `RUSTUP_INSTALLER`, `MISE_SHIMS` |
| `dotfiles::apply(sys, &Apply) -> Applied`, `Apply { home, dotfiles, manifest, fetch }`, `Applied { agents, kits, problems }` | everything the dotfiles say, in order: the kits, the tools, the agents, the context's branch, then a quick check. `devbox sync` and `devbox agents` run it in place of `agents::apply` |
| `dotfiles::check(sys, &Check) -> Checked`, `Check { dir, deep, kits, scratch }`, `Checked { problems, checked }`, `CHECK_STATE` | `devbox dotfiles check` |
| `agents::Setup::kits`, `agents::Applied::kits` | the kits' layer of instructions, skills and hooks, and what each added |
| `config::DotfilesKit`, `DotfilesManifest::kits` | `[kits]`, in the order of the file |
| `config::DotfilesVm::mise`, `rust`; `config::DotfilesRust` | `[vm] mise` and `[vm] rust = { targets }` |
| `config::DotfilesAgents::claude`; `config::DotfilesClaude` | `[agents.claude.settings]` |
| `config::DotfilesContext::branch` | `[context] branch` |
| `UpOptions::host_shell`, `host_shell_keys`, `host_user`, `remove_host_rex` | `devbox up --host-shell` / `--no-host-shell` (`None` keeps what the host has), `--host-shell-key`, `--host-user`; whether turning it off stops Rex's server on the host too |
| `devbox_core::setup::host_shell` | the module: the server's own shell through the gateway. `with_block(text, key)`, `without_block(text)` (devbox's block in the owner's `authorized_keys`), `stop_rex(sys, user)`, `SSH_USER` |
| `Paths::host_authorized_keys()`, `Paths::host_shell_key()` | `/etc/devbox/host_authorized_keys`; the gateway's key for the host's sshd |
| `ssh::host_keys`, `ssh::add_host_key`, `ssh::remove_host_key`; `commands::ssh_host_keys` | `devbox ssh keys --host`: the keys that may reach the host, apart from the VM's |
| `config::HostShell`, `HostConfig::host_shell`, `GatewayConfig::host_shell` | `[host_shell]` (`user`, `address`, `ssh_host_key`) of `devbox.toml` and `gateway.toml`; `None`, and not written, while it is off |
| `DownReport::host_rex` | the host user whose Rex server `down` left running, for the question after the list |

`devbox_core::dotfiles::link_skills` stays, and devbox no longer calls it: `agents::apply` links the dotfiles' skills with devbox's. `status` and `doctor` on the host print what they did, and add only when there is something to say: `status --json`'s `kits`, and doctor's checks `kit` (one per kit, whose `result` may be the new `warn`, which fails nothing) and `dotfiles-check`. In the VM, `devbox status` adds lines and `--json` keys (`cleanup`, `worktrees`, `sync.error`, `sync.ok_at`, `kits`, `dotfiles.problems`) only when there is something to say, and `devbox busy --json` adds `problems` only when there are some, so a VM with nothing to clean prints the same bytes. With the host shell off, which is the default, `status --json`, `doctor --json`, `down --json` and `/__devbox/status` are as they were; on, they add `hostShell`, the checks `host-shell-*`, `hostRex` and `hostShell` (`open`).

**0.9.0** (the storage pool under the VM). Nothing was removed or changed; a struct literal of `FakeInstance` or `FakeIncus` needs the new fields.

| Added | |
|---|---|
| `devbox_core::pool` | the module: how full the storage pool under the VM is. `look(sys, &Incus, &Instance, saves_memory) -> Pool` (`name`, `driver`, `source`, `space`, `sleep`, `error`; `low()`, `summary()`, `report()`), `measure(&Input) -> Space` (`total`, `used`, `free`, `known`: `Yes`, `AtMost`, `No`; `cap`; `build()`, `low(need, was_low)`, `fits(need)`), `bytes(size)`, `gib(bytes)` |
| `Incus::pool(name) -> Option<incus::Pool>`, `Incus::disk_usage()` | a pool's driver, `source` and space; the instances with their pool and the bytes their root disks use |
| `FakeIncus::pool_source`, `pool_silent`; `FakeInstance::disk_used` | the fake's pool in a file, a pool that cannot be measured, an instance's disk use |

`status --json` always has `pool` (`name`, `driver`, `known`, `totalBytes`, `usedBytes`, `freeBytes`, `cap`, `low`, `sleepBytes`, `sleepFits`, `error`; `null` without an instance), and `status` one more line, `Storage`. `doctor` has the check `pool-space` only for a pool that is nearly full or could not be measured: a host with room prints what it did. `up` fails in its plan, with nothing changed, when it would snapshot a VM and the pool has no room.

**0.8.0** (the metrics agent in the VM). Nothing was removed or changed; a struct literal of `UpOptions` or `HostConfig` without `..Default::default()` needs the new field.

| Added | |
|---|---|
| `devbox_core::metrics` | the module: Beszel's agent in the VM, as `devbox-metrics.service` |
| `metrics::Setting` | `Keep` (the default: as it is), `On(String)` (the hub's public key), `Off` (remove it) |
| `UpOptions::metrics` | a `Setting`; `devbox up`'s `--metrics-key` and `--no-metrics` |
| `metrics::PORT` | `45876`, the agent's TCP port on the VM's address |
| `metrics::VERSION`, `metrics::CHECKSUMS`, `metrics::checksum(arch)` | the pinned version of Beszel's agent, and the SHA-256 of its archive for `amd64` and `arm64` |
| `metrics::SERVICE`, `metrics::UNIT_PATH`, `metrics::LIB`, `metrics::UNIT` | the unit's name, its file in the VM, the directory of the agent's versions there, and the unit's text |
| `metrics::configured(sys, &Paths) -> Option<String>` | the hub's key this host is set up with, or `None`: whether metrics are on |
| `metrics::public_key(text) -> Result<String, String>` | the check `up` makes: one ed25519 public key, returned without its comment, or what is wrong |
| `metrics::banner_version(line)`, `metrics::newer(a, b)` | the version in the agent's greeting `SSH-2.0-beszel_<version>`; whether one version is newer than another |
| `config::Metrics`, `HostConfig::metrics` | `[metrics] key` of `devbox.toml`; `None`, and not written, without a key |

`status --json` has `metrics` (`port`, `pinned`, `version`, `state`, `problem`) and `doctor --json` the check `metrics` on a host with a key, and neither without one. A release of devbox from before 0.8.0 leaves `[metrics]` out when it writes `devbox.toml`: `metrics::configured` is then `None`, `up` with `Setting::On` on a host whose installed release is that old says so in `UpReport::notices` and names `devbox update`, and the next `up` from 0.8.0 on writes the key again.

**0.7.0** (devbox sets up its own things and asks for what it needs):

| Removed | Instead |
|---|---|
| `UpOptions::adopt` | an instance is devbox's when `devbox.toml` names it or it carries `user.devbox`; one that is not stops `up`, or is set aside with `UpOptions::set_aside` |
| `UpOptions::no_snapshot`, `keep_snapshot_schedule` | Incus's snapshot schedule is not touched (since 0.9.16 devbox takes no snapshot at all) |
| `DownOptions::destroy` | `DownOptions::delete_vm` |
| `firewall::Restore`, `Change::restore` | `Change { changed, summary }`: `down` removes the rule and restores nothing |
| `firewall::HostFirewall`, and `"host-firewall"` in `firewall::named` | `ufw`, `nftables`, `moi`, `none`, or your own `Manager` |
| `setup::files::OLD_RULE_COMMENT` | rules are devbox's by `RULE_COMMENT` only |

| Added | |
|---|---|
| `devbox_core::ask` | `Put`, `Question`, `Answer`, `one`, `each`, `review` |
| `UpOptions::set_aside`, `ssh_port`, `http_port` | |
| `DownOptions::delete_vm`; `DownReport::kept`, `DownReport::vm` | |
| `Incus::rename` | |

`commands::up` and `commands::down` ask more than they did (above); their signatures are unchanged.

## What else a tool on the same server can rely on

Without embedding anything:

- `https://<code host>/__devbox/health` and `/__devbox/status` ([sleep-and-wake.md](sleep-and-wake.md)); the health strings do not change.
- `devbox status --json` and `devbox doctor --json`.
- With a metrics agent (`devbox up --metrics-key`): Beszel's agent on TCP 45876 of the VM's address (`vm.address` in `devbox.toml`), which lets in the hub whose public key is `metrics.key` there. It does not answer while the VM sleeps.
- The config files ([configuration.md](configuration.md)), with their types in `devbox_core::config`.
- For backups: `/etc/devbox/` and `/var/lib/devbox/gateway/` are what identifies a devbox (config, secrets, the SSH host key and the keys let in). The VM's disk can be rebuilt with `devbox up`; what is in it is yours to back up.
