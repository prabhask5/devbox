# Using devbox as a library

Everything the `devbox` command does on a server is a Rust library, published as three crates. Another program can embed them and offer the same commands with its own way of reaching the machine, its own firewall and its own prompts. [moi](https://github.com/prabhask5/moi), a daemon that runs a Linux server, does exactly that as `moi devbox …`.

| Crate | What |
|---|---|
| `devbox-core` | `up`, `down`, `status`, `doctor`, `passcode`, `ssh keys`, `ssh status`; the same commands as a person runs them (`commands`), how they talk to the person at the terminal (`talk`: questions, steps on another site, changes), the settings `up` asks for (`ask`), the changes kept (`kept`) and the terminal they are shown on (`ui`); the config files; the Incus client |
| `devbox-sync` | the repository sync ([sync.md](sync.md)) |
| `devbox-context` | the developer context ([context.md](context.md)) |

## The shape of it

**Every command is a function that returns a report.** In `devbox_core::setup`:

```rust
up(sys, &UpOptions, &mut dyn Confirm) -> Result<UpReport>
down(sys, &DownOptions) -> Result<DownReport>          // with dry_run: what would be removed, and what stays
status(sys, &StatusOptions) -> Result<StatusReport>
doctor(sys, &StatusOptions) -> DoctorReport            // a check that fails is a result, not an error
passcode::link(sys, &Paths) -> Result<PasscodeLink>   // the one-time link to choose the passcode
```

Reports are plain data (`serde::Serialize`). `render::human(&report)` and `render::json(&report)` make the text the `devbox` command prints, so an embedder's output is byte-identical; `render::plan` and `render::outcome` are the two halves of an `up` for a caller that shows the plan before applying it. Neither the library nor the renderers print, read standard input, parse arguments or exit.

**Nothing in `setup` prompts.** Agreement to a plan goes through the `Confirm` trait (`confirm(&mut self, &Plan) -> bool`, and `progress(&mut self, step)` as each step starts); `setup::Yes` agrees to everything, and a plan that changes nothing is not put to it. When `/etc/devbox` already holds the config, `up` needs no input at all and rebuilds the devbox from the `[provision]` section. That is how a restored server gets its devbox back. `down` removes what `up` made and keeps the devbox; `DownOptions::delete_vm` deletes it too, and `DownReport::vm` names it, so that your command can ask the person first. An instance with devbox's name that devbox did not make stops `up`; `UpOptions::set_aside` is the person's agreement to have it renamed `<name>-old`, which only an answer at a terminal should set.

**The commands as a person runs them** are in `devbox_core::commands`, so an embedder offers exactly what `devbox` offers, questions, live progress and text included:

```rust
up(&Front, UpOptions, &UpFlags, &mut dyn UpExtras, out) -> Result<Done, Failed>
down(&Front, &DownOptions, yes, out)     update(&Front, &UpdateOptions, (yes, json), out)
update_with(&Front, &UpdateOptions, (yes, json), &mut dyn UpdateExtras, out)
passcode(&Front, json, out)              status / doctor / ssh_keys / ssh_unban / ssh_status
```

`Front` is the `System`, the command as it is typed (`"moi devbox"`, in every "run …" the commands print) and the `talk::Terminal` that answers its questions and keeps its changes (devbox's asks on the controlling terminal; moi's host is one; `talk::Answers` answers from a function, for tests). `commands::up` asks for the settings no option gave (domain, user, dotfiles, the size of a new devbox) and whether to set a foreign instance aside, and `commands::down` asks about the devbox by name, all through that terminal; with `yes` or a dry run nothing is asked. Every change a command makes is told to the terminal as a `talk::Change` (`Record::add`), and shown, summed up (`talk::summary`) and kept by you: devbox keeps its own in `/var/lib/devbox/changes.jsonl` (`kept`), which `devbox log` shows. An update of devbox is kept there as a change of `kept::RELEASE` from one release to the next, and `kept::updates(&kept::read(sys, &kept::file(&paths)))` lists them, for a daily job that takes its snapshot after one. `UpExtras` is your part around `up`: `prepare` (options before the plan and after agreement), `plan` (change the shown plan, add your own changes, or a reason not to apply) and `applied` (after devbox's part); `NoExtras` adds nothing. Where you route DevRex's address and the editor's yourself, set `UpOptions::routes_follow` and make the routes in `applied`: it comes before the passcode is chosen, whose link opens at DevRex's address. `UpdateExtras` is your part before an update: `before_said` puts it into the question, `before` does it once the update is agreed to and before anything is installed, `after` follows the new release. `setup::update::behind` says that the server runs a devbox of an earlier major than your program carries: let `update` install the release before you run `up`. `Done { code, changed }` says whether the server changed. To look like `devbox` on a terminal, install `devbox_core::ui` once at your real entry: `ui::install(Ui::new(Style::detect("<your program>", …), Box::new(stderr)))`; `<YOUR PROGRAM>_PLAIN=1` then turns it off. Without that nothing is drawn, so tests stay plain.

**Questions of your own** can be put the same way. `devbox_core::talk` is the module moi re-exports as its own `talk`, so that both programs talk alike: `Question` (yes or no, a line, or a secret, with Now, If yes, If no and Undo, and the `Steps` to take first), `ask_yes_no`, `ask_choice` (the arrow keys where the terminal can, a number or a name where it cannot), `ask_line`; `Steps` (numbered, with an address on a line of its own, how it is checked and what to do when it fails); `Change`, `Place`, `Record`, `summary`, `by`. The width rules for a phone and the plain output without a terminal are moi's. `devbox_core::ask` has the settings helpers `up` uses on top of it: a `Question` (what it is, where its value is found, what it is now, what is off when skipped, a check), `ask::one` (asked until the answer works; Enter keeps the value or skips), `ask::each` (one after the other with "2 of 4", and `back`) and `ask::review` (what is set; a name changes that one). Each takes the `talk::Terminal` to ask.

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

**An address of your own at home.** `UpOptions::home` takes the names under which your program also serves DevRex and the editor on the home network (`HomeAddress`); `up` writes them beside the public ones, and the gateway answers there with the same sign-in, by passcode, because a passkey belongs to the public domain. It has to be HTTPS there too: browsers keep the sign-in over nothing else. Where your home names have no certificate, redirect them to the public ones instead, as moi does, and leave `home` out.

## Dependencies

Besides the standard library: `serde`, `serde_json`, `toml`, `thiserror`, `qrcodegen` and `clap`. `rust-version` is 1.88. Licenses are permissive, and everything comes from crates.io.

## Versions

The crates count as devbox's releases do, and follow semantic versioning: depend on `devbox-core = "2.0.0"`. A change that breaks the API is a new major version, and is named in the release notes. `devbox_core::CORE_VERSION` is the version your program carries. Build the option and config structs with `..Default::default()`, so that a new field breaks nothing of yours.

## The modules of `devbox-core`

| Module | What |
|---|---|
| `setup`, `commands`, `render` | the commands as functions, as a person runs them, and their text (above). `commands::HOST_COMMANDS` has each command that runs on the server with its help, live title and flags, for an embedder to list the same; `commands::DEVBOX_COMMANDS` names the ones that run in the devbox. `commands::log` takes the changes the embedder keeps itself and shows them among devbox's |
| `setup::passcode`, `setup::ssh`, `setup::sleep` | DevRex's address and the link of `devbox passcode`; the keys let in, the gateway's bans and `ssh status`; `devbox sleep` and what `status --why` says |
| `help` | an embedder's command line parsed as devbox's is: `--help` everywhere, before a command or after it, and no `help` command |
| `talk`, `ask`, `kept`, `ui` | questions, steps and changes; the settings `up` asks for; the changes kept in `changes.jsonl`; the terminal (above) |
| `system`, `fake` | `System` and `Host`; `FakeSystem` and `FakeIncus`, for tests without a machine |
| `config` | the types of the config files ([configuration.md](configuration.md)) and of the dotfiles' `devbox.toml` |
| `incus`, `pool` | the Incus client; how full the storage pool under the devbox is |
| `firewall`, `router` | the firewall managers; the router's steps for `up`, `doctor` and an embedder's plan |
| `agents`, `kits`, `tools`, `dotfiles` | what every agent in the devbox gets; agent kits; `[vm] mise`, `rust` and `[agents.claude.settings]`; everything the dotfiles say, applied in order, and `devbox dotfiles check` |
| `sessions` | a record per terminal, and the cleanup once it is over |
| `archive` | what devbox keeps before it removes something, and how it is emptied |
| `metrics` | Beszel's agent in the devbox, as `devbox-metrics.service` |
| `github` | GitHub's API through `curl`, with its allowance |
| `zone`, `time` | the machine's time zone, which every time shown to a person goes through |

Each item is described in the crate's own documentation.

## What else a tool on the same server can rely on

Without embedding anything:

- `https://dev.<domain>/api/v1/health`, and `/__devbox/health` and `/__devbox/status` at any of the gateway's names ([sleep-and-wake.md](sleep-and-wake.md)); the health strings do not change.
- `devbox status --json` and `devbox doctor --json`.
- With a metrics agent (`devbox up --metrics-key`): Beszel's agent on TCP 45876 of the devbox's address (`vm.address` in `devbox.toml`), which lets in the hub whose public key is `metrics.key` there. It does not answer while the devbox sleeps.
- The config files ([configuration.md](configuration.md)), with their types in `devbox_core::config`.
- For backups: `/etc/devbox/` and `/var/lib/devbox/gateway/` are what identifies a devbox (config, the SSH host key, the computers let in, DevRex's sign-ins and settings). The devbox's disk can be rebuilt with `devbox up`; what is in it is yours to back up.
