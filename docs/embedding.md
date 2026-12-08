# Using devbox as a library

Everything the `devbox` command does on a host is a Rust library, published as three crates. Another program can embed them and offer the same commands with its own way of reaching the machine, its own firewall and its own prompts. [moi](https://github.com/prabhask5/moi), a daemon that runs a Linux server, does exactly that as `moi devbox …`.

| Crate | What |
|---|---|
| `devbox-core` | `up`, `down`, `status`, `doctor`, `password`, `ssh keys`, `ssh status`; the same commands as a person runs them (`commands`) and the terminal they are shown on (`ui`); the config files; the Incus client |
| `devbox-sync` | the repo sync ([sync.md](sync.md)) |
| `devbox-context` | the developer context ([context.md](context.md)) |

## The shape of it

**Every command is a function that returns a report.** In `devbox_core::setup`:

```rust
up(sys, &UpOptions, &mut dyn Confirm) -> Result<UpReport>
down(sys, &DownOptions) -> Result<DownReport>          // with dry_run: the plan of a down
status(sys, &StatusOptions) -> Result<StatusReport>
doctor(sys, &StatusOptions) -> DoctorReport            // a check that fails is a result, not an error
password(sys, &PasswordOptions) -> Result<PasswordReport>
```

Reports are plain data (`serde::Serialize`). `render::human(&report)` and `render::json(&report)` make the text the `devbox` command prints, so an embedder's output is byte-identical; `render::plan` and `render::outcome` are the two halves of an `up` for a caller that shows the plan before applying it. Neither the library nor the renderers print, read standard input, parse arguments or exit.

**Nothing in `setup` prompts.** Passwords are fields of `UpOptions` (`None` keeps the stored hash, or fails with "needs a password" when there is none). Agreement to a plan goes through the `Confirm` trait (`confirm(&mut self, &Plan) -> bool`, and `progress(&mut self, step)` as each step starts); `setup::Yes` agrees to every plan, and a plan that changes nothing is not put to it. One thing is asked apart from the plan: `set_aside(&mut self, name, kept) -> bool`, whether an instance that has devbox's name and is not devbox's may be stopped and renamed; the default, which `Yes` keeps, is no, and `up` then stops before changing anything. When `/etc/devbox` already holds config and secrets, `up` needs no input at all and rebuilds the VM from the `[provision]` section. That is how a restored server gets its devbox back.

**The commands as a person runs them** are in `devbox_core::commands`, so an embedder offers exactly what `devbox` offers, questions, live progress and text included:

```rust
up(&Front, UpOptions, &UpFlags, &mut dyn UpExtras, out) -> Result<Done, Failed>
down(&Front, &DownOptions, yes, out)     update(&Front, &UpdateOptions, (yes, json), out)
status / doctor / ntfy / ssh_keys / ssh_connect / ssh_status / password
```

`Front` is the `System`, the command as your owner types it (`"moi devbox"`, in every "run …" the commands print) and a function that asks a question (`ask_on_terminal` is devbox's). `UpExtras` is your part around `up`: `prepare` (options before the plan and after agreement), `plan` (change the shown plan, add your own changes, or a reason not to apply) and `applied` (after devbox's part); `NoExtras` adds nothing. `Done { code, changed }` says whether the host changed. To look like `devbox` on a terminal, install `devbox_core::ui` once at your real entry: `ui::install(Ui::new(Style::detect("<your program>", …), Box::new(stderr)))`; `<YOUR PROGRAM>_PLAIN=1` then turns it off. Without that nothing is drawn, so tests stay plain.

**All access to the machine goes through one trait**, `devbox_core::system::System`:

| | |
|---|---|
| programs | `run(&Command) -> io::Result<Output>` |
| files | `read`, `read_dir`, `exists`, `metadata`, `read_link`, `write(path, data, mode)`, `append`, `create_dir_all`, `remove_file`, `symlink`, `set_mode`, `set_owner` |
| sockets | `connect_unix(path) -> io::Result<Box<dyn Conn>>` |
| the rest | `env`, `now`, `monotonic`, `sleep`, `random_bytes` |

`system::Host` is the real machine. The library crates use nothing else of the operating system (no `std::fs`, `std::process`, `std::net` or `std::env`; a lint enforces it), so an embedder that implements `System` decides everything devbox does to the machine, and a test that implements it needs no machine.

**Incus is spoken over a connection you provide**: a small blocking HTTP/1.1 client on `System::connect_unix`. There is no HTTP crate, no TLS stack and no async runtime in the dependency tree; GitHub is asked through `curl` and git through `git`, both run through `System`.

**The firewall is a trait.** `devbox_core::firewall::Manager` has `check` (changes nothing; it is what the plan shows), `ensure`, `remove` and `describe`. The built-in managers cover ufw, nftables and moi's rules file. A `Change` says whether anything changed and one line for the plan; `remove` is how `down` takes the rule out of force. Pass your own in `UpOptions::firewall_manager` and `DownOptions::firewall_manager`, and devbox runs no firewall command and edits no firewall file.

**Errors** are `thiserror` enums, `Send + Sync + 'static`, and every message a person may see says what to do next. No `anyhow`, no panics on bad input.

## Dependencies

Besides the standard library: `serde`, `serde_json`, `toml`, `thiserror` and `argon2`. `rust-version` is 1.88. Licenses are permissive, and everything comes from crates.io.

## Versions

The crates are versioned on their own, apart from devbox's releases. While they are `0.x`, a minor version may break the API: pin `devbox-core = "0.<minor>"`. Breaking changes are named in the release notes.

## What else a tool on the same server can rely on

Without embedding anything:

- `https://<code host>/__devbox/health` and `/__devbox/status` ([sleep-and-wake.md](sleep-and-wake.md)); the health strings do not change.
- `devbox status --json` and `devbox doctor --json`.
- The config files ([configuration.md](configuration.md)), with their types in `devbox_core::config`.
- For backups: `/etc/devbox/` and `/var/lib/devbox/gateway/` are what identifies a devbox (config, secrets, the SSH host key and the keys let in). The VM's disk can be rebuilt with `devbox up`; what is in it is yours to back up.
