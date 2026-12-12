# devbox

Context for anyone, person or AI, who works on this code. What devbox does for its user is in `README.md` and `docs/`; how every part works and why in [ARCHITECTURE.md](ARCHITECTURE.md), including what Rex, Incus and ntfy were measured to do (§ Outside programs, as measured); how to test in `tests/README.md`; the commands in `docs/development.md`. This file is the rules and the reasons that are not visible in the code. When the code and a document disagree, fix one of them in the same change.

## 1. What it is

**devbox** turns one Linux server with Incus into a personal, always-reachable development machine: a VM that sleeps when idle (memory saved to disk, Incus stateful stop) and wakes when its owner arrives; code-server in the browser; `ssh devbox` from any Mac with plain OpenSSH; the owner's agents in the Rex iPhone app over SSH, with ntfy alerts; every GitHub repository kept current; a generated description of the owner's work for agents to read; and one command, `devbox up`, that asks for what it needs and sets all of it up; `devbox down` removes it. `moi devbox` embeds the same Rust library.

The pillars, used to break ties:

1. **Never lose work.** Sync never destroys local changes; sleep never discards running state; updates go back on failure. When in doubt, leave things exactly as they were and tell the owner.
2. **Fast.** The gateway adds microseconds to a request; `devbox busy` answers in under 20 ms. Idle cost is near zero. `budgets.toml` is enforced in CI.
3. **Correct by test, not by hope.** Every behaviour has a test against a faithful fake. A feature without its tests is not done.
4. **Add and remove, never migrate.** `up` adds what devbox needs and `down` removes it. Nothing converts what an earlier setup or another program left, and nothing is saved to be put back. Setup is idempotent.
5. **Its own things without questions, anyone else's only after one.** What devbox made it changes and removes; what it did not make (an instance with its name, a routing file in its place) it touches only after a question at a terminal, which `--yes` never answers, and never deletes.
6. **One owner, secure by default.** Every public surface requires a credential; the SSH port faces the internet and is hardened for it; secrets never leave their files.

Not in scope: several users, several VMs per host (instance names are configurable everywhere so this can come), Kubernetes, other hypervisors, Windows or macOS as the server, devbox's own phone app (Rex is the app), hosting a model.

## 2. How the work goes

Every merge that changes shipped code becomes a release that hosts install the next morning (§ 7), so `main` is always releasable. Nothing in development touches a real server, and moi (`../moi`) is only read, for the `devbox-core` API it uses; a change moi needs is its own pull request there, after devbox's crates are published.

The user-facing docs (`README.md`, `docs/`) describe what the tree does now, and `scripts/check-hygiene.sh` refuses milestone names and provisional wording in them. What is not built yet is an issue, not a paragraph.

## 3. Components

| Program | Runs on | Language | What it does |
|---|---|---|---|
| `devbox-gateway` | host, systemd service | Go + embedded boot screen | The only way into the VM: HTTP proxy for code-server, its own SSH server and relay, wake, boot screen with ETA, idle sleep, health, wake notifications |
| `devbox` | host and VM | Rust | Host: `up`, `down`, `status`, `doctor`, `pair`, `ssh keys`, `ssh unban`, `ntfy`, `update`. VM: `sync`, `context`, `busy`, `awake`, `wake`, `maintain`, `alerts`, `clean` (and, hidden, `agents`, `session`, `docker-proxy`). The crate is `devbox-cli` |
| `devbox-core`, `devbox-sync`, `devbox-context` | | Rust | The libraries behind the CLI, on crates.io so that moi can embed them (`docs/embedding.md`) |
| `gateway-ui` | browser | TypeScript, Preact, Vite | The boot screen, built by `scripts/build-boot.sh` into `internal/gateway/boot.gen.html`, which is committed and embedded |

Eight shapes cross Go and Rust: `gateway.toml`, `devbox busy --json`, `devbox wake --json`, pairing's `pair.json` (written by `devbox pair`) and `pair-received.json` (written by the gateway), `ssh-host.json` (written by `up`: the SSH host's name, which the gateway resolves to the house's address), `ssh-unban.json` (written by `devbox ssh unban`), `sleep-request.json` (written by `devbox sleep` on the host; in the VM it travels as `devbox busy --json`'s `sleep_request`) and `devbox-gateway probe-key`'s answer (read by `pair` and `doctor`). Each side has hand-written types, held together by golden fixtures in `tests/fixtures/` that both test suites parse. One piece of arithmetic is written twice as well: how full the storage pool is (`internal/pool` for the gateway's health and sleep, `devbox_core::pool` for `status`, `doctor` and `up`), held together by `tests/fixtures/pool/cases.json`, which both run; a change to one is a change to both and to the cases. There is no code generation and no versioned contract machinery: the gateway and the CLI ship together. `devbox up` writes `gateway.toml` from the host config `devbox.toml`, which only Rust reads. The gateway's tests run the VM-side commands against stand-ins in `tests/fakes/vmcmd`, which answer with the contract fixtures.

```
cmd/devbox-gateway/   the gateway's main
internal/             gateway, incus, pool, config, sys, httpx, password, secret (the SSH relay moves to sshrelay)
crates/               devbox-cli (the `devbox` binary), devbox-core, devbox-sync, devbox-context
crates/devbox-core/vm/   what is installed into the VM, embedded in the CLI: installer, units, cloud-init; vm/metrics is the metrics agent's, outside the bundle; vm/agents is what every agent gets (qa, the skills, the machine instructions), written by `devbox agents`
web/gateway-ui/       the boot screen
install.sh            installs the devbox command on a host from a release
docs/  tests/  scripts/
```

One Go module, one Cargo workspace, one pnpm workspace under `web/`. Toolchains are pinned (`go.mod`, `rust-toolchain.toml`, `.node-version`, `packageManager`).

## 4. Working on it

```bash
scripts/build-boot.sh      # after changing web/gateway-ui: rebuilds the committed boot screen
UPDATE_GOLDEN=1 cargo test -p devbox-tests --test <file> <test> -- --exact   # rewrites the golden files that test compares with; review the diff
```

How a change goes:

1. Read the section of ARCHITECTURE.md for what you touch. Decide what the behaviour should be before writing code; design to the measured facts in its § Outside programs, as measured.
2. Write the test first, in `tests/`, against the fakes. Then make it pass.
3. Update `README.md`, `docs/` and ARCHITECTURE.md for what changed, and this file for what the next developer must know.

Rules:

- **Never run devbox, its tests or its scripts against the real system of the machine you are on**: no real Incus socket, `systemctl`, firewall, Traefik files or `/etc`. All OS access goes through an interface with a real and a fake implementation (Go `internal/sys`; Rust `devbox_core::system::System`).
- **The one process the CLI starts outside `System`** is sudo, in `devbox_cli::run` (the real machine's entry), when a host command needs root (`elevate.rs`). Whether to is decided through `System` and tested; `run_on` never elevates.
- **Tests live in `tests/`**; only small unit tests of pure functions sit next to the code.
- **Interfaces do not change casually**: `/__devbox/*`, every `--json` output, the health strings (monitors match on them), the config files, and the names of a release's files. Each is held by golden tests.
- **A pool that cannot be measured is "unknown", never "fine" and never "full".** Health, the sleep and `up` act only on a measure; `status` and `doctor` say unknown with the reason. The health string for a nearly full pool is one string with optional endings: monitors match its beginning.
- **A session's cleanup goes by records, never by names or dates.** Only what a record or a label (`devbox.session=<terminal>`) says a closed terminal made is removed; everything else that grows is drift, listed and never removed; a session is never stopped, except a closed terminal's leftovers after `[idle] leftovers` (24 h), and never an agent at work or anything beside it, nor a kept program; uncommitted changes, unpushed commits and stashes are never touched (ARCHITECTURE.md § Sessions). A VM from before it has no records, which is normal and not a problem.
- **`~/dotfiles` is a mirror, never the owner's chore.** After every sync and `up` it is exactly the default branch as on GitHub (`devbox_sync::mirror`), and nothing asks the owner to commit, push or clean in it; what was not on GitHub is kept first (a backup ref, an archive, one line in `status`), and if it cannot be kept nothing changes. A sync with nothing to do there says what any repository's says. `tests/rust/tests/sync_dotfiles.rs` holds this.
- **The VM's own health problems** (a failed cleanup, drift past its threshold, a day awake without a sync) travel to the gateway in `devbox busy --json`'s `problems`, present only when there are some. Each is a health string like the gateway's own: add, never change.
- **devbox's and the dotfiles' copies must not fight**: devbox writes what every agent gets (`devbox_core::agents`); a dotfiles skill or `qa` of the same name wins, and an owner's file is never overwritten without being kept. `tests/rust/tests/agents.rs` holds both orders.
- **A key the gateway does not know is not an attack.** Clients offer every key of their agent and Rex retries by itself: what bans an address is offering no key or not trying (5 in 10 minutes), or more than 20 failures. The house's own address (what `ssh-host.json`'s name resolves to) and an address a key logged in from in the last day are never banned (ARCHITECTURE.md § The gateway's SSH server). On 2026-12-11 five refusals of one Mac's key banned the house and every device in it. `tests/go/gateway/sshguard_test.go` holds this.
- **New settings for the gateway go in a file of their own, never as a key of `gateway.toml`**: the release before must read `gateway.toml` as this one leaves it (`ssh-host.json` is why).
- **The host shell is the host, never the VM.** A connection as `host` with the host shell on is served before the wake and activity code: it never wakes the VM, never counts for sleep, and only `host_authorized_keys` decides it (ARCHITECTURE.md § The host shell). devbox's block in the owner's `authorized_keys` comes off byte for byte; `tests/go/gateway/hostshell_test.go` and `tests/rust/tests/host_shell.rs` hold this. `gateway.toml` has two `ssh_host_key`s now, `[vm]`'s and `[host_shell]`'s: rewrite one by its table.
- **A kit is someone else's code.** Fetching one runs nothing of it and sets no git config (`core.hooksPath=/dev/null` on the command line, the tree checked before checkout); a kit that fails keeps its last good copy and is a warning, never an error of `up` (ARCHITECTURE.md § Agent kits). `tests/rust/tests/kits.rs` holds this.
- **An agent waiting for its owner does not keep the VM awake; an agent at work does** (its terminal draws, a program it started runs, or what it runs through its pipes uses the CPU). What it started counts as itself. `[idle] agents_waiting = "awake"` keeps the old rule. Every restart of the countdown and every sleep and wake decision says why (`noteActivity`, `decide`); a new cause or kind is added, never renamed. Nothing the gateway serves for itself, nothing a browser fetches by itself, nothing of someone logged in to neither the gateway nor code-server (decided from code-server's answer, never from a cookie's name), and nothing of `host@` counts.
- **No answer is never "idle".** Whatever decides to sleep needs a positive answer that nothing runs; an error, a timeout or an empty reply keeps the VM awake. (On 2026-12-08 one missed `devbox busy`, while the VM was out of memory, put it to sleep under an agent.)
- **Non-pty SSH channels get no bytes the VM did not send.** The Rex app speaks its own protocol over `exec` channels; one stray byte breaks it. Held channels are released together at one ready moment (ARCHITECTURE.md § The gateway's SSH server).
- **The look of the boot screen is fixed** by the baselines in `tests/e2e/visual/`. A change to them is a design change and is called out in the pull request.
- **A test is never weakened to make it pass** without saying why. A flaky test is a bug until shown otherwise.
- **What an outside program does is checked against that program** and written down in section 5 and ARCHITECTURE.md § Outside programs, with its version. "The tests pass" is a claim about the fakes.
- Never commit secrets; fixtures use values that start with `FAKE`, `example.com`, the user `dev`.
- Go: standard library first, no cgo (static binaries), `gofmt`, `go vet`, `golangci-lint`, `staticcheck`, `deadcode`, `govulncheck`. Rust: stable, edition 2024, `clippy -D warnings`, `cargo deny`, `thiserror` in libraries, `#![forbid(unsafe_code)]`. TypeScript: strict, `eslint`, `prettier`, `knip`.
- **Nobody edits a file.** `up` asks for every setting a person needs (`devbox_core::ask`, ARCHITECTURE.md § Setup, Questions); a new setting gets a flag and, when a person must choose it, a question. No message and no guide tells anyone to change a config file: it names the command or flag, and `scripts/check-hygiene.sh` refuses the wording.
- **Every instruction is for someone who has never seen devbox, is on a phone, and does exactly what it says.** What devbox can do itself, it does; it does not print a command for the person to run. What only the person can do (the router, DNS, an app) names the screen and every value: addresses, ports, users, URLs, never `<placeholder>`. A `doctor` fix (`inspect::Fix`) names where it runs (the server or the VM) and the whole command, and carries a `Run` when devbox can run it, `safe` only when it loses nothing and needs no decision: `doctor --fix` runs those without asking.
- **The daily update runs `devbox up --yes --keep-asleep` with nobody there**, and the release before must still read what this one leaves. A change to `up`, `devbox.toml`, `gateway.toml` or `/var/lib/devbox` is checked against `tests/fixtures/hosts/v2.12.0/` (`tests/rust/tests/update.rs`): nothing asked, nothing of the host's removed, no key the older release does not know. moi reads the same files.
- **No command looks hung, and plain output never changes.** Long work goes through `devbox_core::ui` (`crates/devbox-core/src/ui.rs`, ARCHITECTURE.md § The terminal): a new subcommand gets a row in `Command::activity` (a title, and why it takes time); each long step inside it is a `ui::current().task(…)` with `.explain`, and `.expect` or `.count` when the duration or the number of things is known; reports for people go through `human()` so they get colour. The live region goes to stderr and colour to a terminal only, so stdout piped or `--json` stays byte for byte what the golden tests hold. A prompt is asked inside `ui::current().pause(…)` (`commands::ask_on_terminal` does this). moi uses this module for its whole terminal, under the name `moi`: there is no copy to keep in step.
- **A host command's flow lives in `devbox_core::commands`**, not in the CLI: its questions, its live steps and its text, so that `moi devbox …` runs the same code as `devbox …` (ARCHITECTURE.md § Setup). The CLI only turns flags into options and an outcome into an exit code. What only an embedder does goes through `Front` (how the command is typed, how a question is put) or `UpExtras`; a change to either, or to `commands`'s functions, is a change to the crates' API (§ 7).
- `scripts/check-hygiene.sh` (in `static`) fails on debug output, to-do markers, stray or large files, skipped tests without a reason, Actions not pinned by commit, an unexpected top-level path, wording that sends a person to a file, and personal identifiers (the list is the `HYGIENE_DENYLIST` CI secret, so that it is not committed).

## 5. What outside programs do

Recorded with the evidence and the version it was checked against. Re-check when the program changes; a wrong assumption here is a bug no test of ours catches.

**Rex** (1.0.1, iOS app 1.0.0, measured 2026-12-03; the client and server checked in `tests/container` 2026-12-04): everything is in ARCHITECTURE.md § Outside programs, as measured. The parts the design leans on: the app uses one SSH connection with two non-pty `exec` channels running `rex __internal dial-stdio`, no forwarding; it closes the connection within about 10 s of being backgrounded and reconnects within 1 s of being foregrounded, never in the background; during a held wake it shows "Reconnecting" and waits at least 60 s; Rex terminals are real ptys under `rex server run`, whose `tpgid` names the foreground program. From its docs (not yet checked against the app): config in `~/.config/rex/init.lua` (Lua 5.1, `rex config reload`), actions with `rex.action{…}`, events wrapped as `session_event` > `block_event`; the fields of a program status `record` are undocumented, and there is no `rex://` deep link. `rex server install` leaves the user's `~/.config/systemd/user/sockets.target.wants/rex.socket` link and lingering, and `rex server uninstall` undoes the first (seen on the owner's VM, 2026-12-10); the host shell's script leans on both. Checked on the owner's VM (2026-12-07): an action's `keywords` is one string of words, and a table makes `rex config reload` refuse the whole file, so none of its actions load. Seen there too (2026-12-08): each terminal's processes are in a cgroup of their own, `rex.service/terminal-<id>`, detached ones included, and the server in `rex.service/server`; `devbox busy` leans on it. And (2026-12-10): a terminal whose command exited, or whose session was ended with `rex kill`, leaves a detached process running in that cgroup; Rex never removes an empty terminal cgroup; `rex block ls --json` lists the open terminals as `block:<uuid>`, the uuid of the cgroup. A session is over only when Rex does not list its terminal and its cgroup is empty. Reported by the owner (2026-12-11, not checked by devbox): Rex for macOS can use the system SSH agent and then has no key to copy; Rex for iOS copies its key from Settings → Keys → the key → Copy Public Key; Rex retries a failing login by itself, ten times. Whether it shows SSH banners or opens `ssh://` links is not known, so `pair`'s page shows values with copy buttons.

**Beszel** agent (0.21.2, 2026-12-09, in a container with systemd; not in a VM): one static binary from GitHub's releases of `henrygd/beszel`; an SSH server on port 45876 that lets in the hub's key from `KEY`; it greets a connection with `SSH-2.0-beszel_<version>` before any key, which is the check devbox uses (not `beszel-agent health`, and `beszel-agent update` is never run). It runs under `devbox-metrics.service`'s protections and without Docker. The rest is in ARCHITECTURE.md § Outside programs. **To raise the pin**: change `VERSION` and both `CHECKSUMS` in `crates/devbox-core/src/metrics.rs` (the SHA-256 of each `beszel-agent_linux_<arch>.tar.gz`, computed from the downloaded file and compared with the release's checksums file), run the new agent once as the Beszel paragraph there describes, and update both paragraphs' version and date. Nothing else: the pin is in no file the provisioning fingerprint covers, so no VM is woken for it, and `devbox maintain` brings the new version.

**mise and rustup** (from their documentation, not yet run in a VM): `https://mise.run` installs `~/.local/bin/mise` and its shims are in `~/.local/share/mise/shims`; `https://sh.rustup.rs` with `-y --no-modify-path --profile minimal` installs `~/.cargo/bin/rustup`. `[vm] mise` and `rust` lean on these paths (`devbox_core::tools`).

**ntfy** (iOS, 2026-12-03): publishing again with the same `X-Sequence-ID` leaves two notifications instead of replacing the first. So the "devbox is ready" message has a sequence ID of its own, and the waking one is cleared just before it.

**Claude Code** (2.1.332): emits OSC 7501 program status (`working`, `done`, `blocked`) by itself, which Rex reports as `program_status_changed`. Its hooks (2.1.341, from its documentation): all `SessionEnd` hooks together get 1.5 s, so devbox's end hook only writes the record and starts the cleanup without waiting; `SessionStart` is given `CLAUDE_ENV_FILE`. Codex (0.174.0) runs a hook only after the owner trusted it in `/hooks`, and reads one instructions file at user level, which is why devbox writes `~/.codex/AGENTS.md` whole. What each keeps per session is in ARCHITECTURE.md § Outside programs.

**GitHub**: "latest release" is whatever was published last as latest, so `devbox up` finds its release in the list. A squash merge uses the pull request's body as the commit message, so a CI-skip marker quoted in a body skips CI on `main`. A tag pushed with the workflow's `GITHUB_TOKEN` starts no workflow, but a `workflow_dispatch` sent with it does (GitHub's docs, "Triggering a workflow from a workflow"): `release-on-merge.yml` tags, then dispatches itself on the tag.

**Docker** 29.9.3 and 29.1.3: `docker network inspect <net>` with a format of `.IPAM.Config`'s `Subnet` and `Gateway` prints the subnet and gateway; on a `bridge` network the gateway is the host's address, where Traefik's container reaches the gateway. Without Swarm, Dokploy's `dokploy-network` is such a bridge (`172.18.0.0/16 172.18.0.1`, 29.9.3). Under Docker Swarm (29.1.3, recorded) it is an `overlay`, whose IPAM gateway is not the host's, and `dokploy-traefik` is on a bridge network of the owner's as well; so `up` finds the network from Traefik's container and takes a bridge (ARCHITECTURE.md § Setup, § Outside programs).

**Cloudflare Access** (2026-12-07, on the owner's host): a host behind Access answers an unauthenticated request with `302` to `https://<team>.cloudflareaccess.com/cdn-cgi/access/login/<host>?…`, the gateway's health included; an Access application for a path with a Bypass policy lets that path through. Verify and `doctor` name it.

**GitHub, deleted repositories** (2026-12-07): fetching one over SSH fails with `ERROR: Repository not found.` (over HTTPS, `repository '…' not found`), as for one the key cannot see; sync skips it and keeps the local copy.

**ufw** (from its manual, not yet checked on the server): `ufw show added` lists rules in the words that added them, and `ufw delete <the same words>` removes one, which is how `up` and `down` find and take back devbox's rules.

**Incus** 6.0: recorded answers in `tests/fixtures/incus/`. The state file of a stateful stop is not in the instance's `config/`, and Incus removes it after a restore. On btrfs a VM's disk turns read-only when `size` plus `size.state` is reached, which happens before the disk is full (6.0.5, on the owner's host, 2026-12-08), so `size.state` is at least twice the disk there. A pool's `resources` is `statfs` free blocks for btrfs and `dir`, the dataset's `used` and `available` for ZFS, the thin pool's data for LVM (Incus's source, stable-6.0, 2026-12-09), and on btrfs that is not what can be written: with metadata exhausted every write failed while it showed 45% free (measured on a real btrfs, kernel 7.0, 2026-12-09), so devbox counts btrfs from `/sys/fs/btrfs/<uuid>/allocation` and calls Incus's number "at most" without it. If Incus restarts, its socket is replaced. A VM started from its saved memory by `incus start` keeps the clock it went to sleep with until the guest's NTP corrects it (6.0.5, 2026-12-07: apt refused lists as not valid yet), so `up` sets it before installing. Writing a file into a directory that is not there answers 404: Incus makes no parent directories (6.0.5, seen on a real `devbox up`, 2026-12-07). Snapshots (from Incus's REST API definition, not yet checked on the server): `POST /1.0/instances/<name>/snapshots` with `name` and `stateful: false` takes one as an operation, `GET …/snapshots?recursion=1` lists them with `created_at` and `size` in bytes (−1 when the pool cannot say), `DELETE …/snapshots/<snapshot>` deletes one; `snapshots.schedule` is changed without a restart. Renaming and marking (from the same definition and Incus's documentation, not yet checked on the server): `POST /1.0/instances/<name>` with `{"name": "<new>"}` renames an instance, which must be stopped, and its snapshots go with it; `user.*` config keys are free for the user's own notes and are changed without a restart, which is where `up` keeps `user.devbox`; an `ipv4.address` on a bridged NIC must be unique among the instances of the network, so the instance set aside gives it up before devbox's is created.

## 6. Dependencies, and why each

A new dependency needs a reason of this kind, written here.

| | Dependency | Why |
|---|---|---|
| Go | `golang.org/x/crypto` | argon2, the SSH server and client |
| Go | `github.com/BurntSushi/toml` | config files |
| Rust | `clap`, `serde`, `serde_json`, `toml`, `thiserror` | CLI, config, JSON output; the same majors as moi |
| Rust | `argon2` | password hashing |
| Rust | `rustix` (CLI only, `termios`) | the terminal's width (`tcgetwinsize`) without `unsafe`; the same crate moi uses for it, and the libraries stay without it |
| Rust | nothing for HTTP or git | Incus over its socket with the standard library; GitHub through `curl`; git through `git`. Keeps TLS and an async runtime out of the binary and out of moi |
| Rust (dev) | `proptest` | property tests on the stable toolchain |
| Web | `preact`, `vite`, `typescript`, `vitest`, `@playwright/test` | the boot screen and its tests |
| Web (dev) | `eslint`, `typescript-eslint`, `prettier`, `knip`, `@testing-library/preact`, `happy-dom` | lint, unused code, rendering in unit tests |

No WebSocket library (the proxy is a byte copy), no git library, no UI framework beyond Preact. Tools run at versions pinned in `scripts/ci.sh`.

## 7. Releasing

- **`v*` tag** runs the `v*` `[[release]]` of `tests/ci.toml`: hygiene and a full-history secret scan (`release-check`), both builds, `scripts/package-release.sh` (`package`), then the pipeline's attestations and GitHub release. The tag must equal the workspace version in `Cargo.toml` (a suffix is allowed and makes a pre-release). A final tag needs the `HYGIENE_DENYLIST` secret, and then publishes `devbox-cli` to crates.io (`crate`), which keeps a version for ever; if the library crates changed since the last `crates-v*` tag, bump and tag them first.
- **`crates-v*` tag** runs `compat`, then `publish-crates` (needs `CARGO_REGISTRY_TOKEN` in the `crates-io` environment): the three library crates in dependency order, no GitHub release.
- **Automatic releases**: every merge to `main` that changes shipped code is tagged `v2.N.0` by `.github/workflows/release-on-merge.yml` (`scripts/next-release.sh` decides) and released by the first `[[release]]` of `tests/ci.toml` (`v2.[1-9]*`: no crates.io, so the workspace version need not match), which the host's `devbox-update.timer` installs once nothing runs in the VM. `v2.0.0` is tagged by hand, as a final release, with the workspace at `2.0.0`. Release order with moi: devbox crates first, then moi.
