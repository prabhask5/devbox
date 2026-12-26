# devbox: architecture

devbox turns one Linux server with Incus into a personal development machine that is always reachable and costs almost nothing while it is not used: a devbox that sleeps with its memory saved to disk and wakes when its user arrives, from DevRex in a browser or on a phone, or from `ssh` on a computer. Two constraints shaped every decision: **never lose work** (a sleep, a sync or an update must never discard anything), and **one small home server** (no second machine, no hosted service, nothing that runs all the time unless it must).

This document is how every part works and why: the invariants and the reasons that one function does not show. The rules for changing the code are in [CLAUDE.md](CLAUDE.md), setup and every developer command in [docs/development.md](docs/development.md), and what devbox does for its user in [README.md](README.md) and [docs/](docs).

## Contents

Each area has a file of its own in [`docs/architecture/`](docs/architecture/): read the one of what you change, not all of them. Code comments cite an area by its title (`ARCHITECTURE.md §` and the name), whichever file it is in, and the files cite each other as § and the name.

- [Why it is built this way](#why-it-is-built-this-way)
- [The system at a glance](#the-system-at-a-glance)
- [Gateway](docs/architecture/gateway.md): state, wake, routing, idle sleep, notifications, config, Incus, auth, health
- [Sleep and wake](docs/architecture/sleep-and-wake.md): the lifecycle as one table of states × events, and what every surface shows
- [DevRex](docs/architecture/devrex.md): devbox's own app in the browser and on the phone, its API, devrexd and its sessions, and its demo mode
- [The gateway's SSH server](docs/architecture/the-gateways-ssh-server.md): the relay, who wakes the devbox, bans
- [In the devbox](docs/architecture/in-the-devbox.md): installer, root helpers, `busy`, `wake`, `maintain`, what it tells the user
- [Agents](docs/architecture/agents.md): the machine instructions, `qa` and the skills, hooks, what every repository ignores; [kits](docs/architecture/agents.md#agent-kits), [declared tools](docs/architecture/agents.md#declared-tools-and-settings) and [the dotfiles check](docs/architecture/agents.md#the-dotfiles-check)
- [Sessions](docs/architecture/sessions.md): what a terminal made goes once it is over; limits, drift, worktrees
- [Sync](docs/architecture/sync.md) and [Context](docs/architecture/context.md)
- [Setup](docs/architecture/setup.md): `up` and its questions, what is devbox's, `down`, `doctor`, running as root without `sudo`
- [Automatic updates](docs/architecture/automatic-updates.md)
- [Library crates and moi](docs/architecture/library-crates-and-moi.md)
- [The terminal](docs/architecture/the-terminal.md): colour, spinners, progress bars, time left, and why plain output never changes
- [Releases](docs/architecture/releases.md)
- [Outside programs, as measured](docs/architecture/outside-programs-as-measured.md): Rex, Incus, the agents; [what the code leans on](docs/architecture/outside-programs-as-measured.md#what-the-code-leans-on)
- [Testing and CI](#testing-and-ci)
- [Limits](#limits)
- [Glossary](#glossary)

## Why it is built this way

devbox does the parts that are its job (the devbox, sleep and wake, sync, context, setup, and the app all of it is used through) and leaves the rest to others:

- **An app of devbox's own, on programs of others.** DevRex shows the sessions, but does not run terminals or agents by itself: Rex (superlogical.com/rex) keeps the terminals, and Claude Code, Codex and OpenCode are the real programs in them, each followed through what it writes anyway. *Chose its own app over Rex's because the phone had no way to wake the devbox, to answer an agent or to see a pull request; chose Rex's server under it because terminals that outlive a dropped line, a closed app and a sleep are its whole job. The cost is depending on a closed-source 1.x program whose behaviour has to be measured rather than read (§ Outside programs).*
- **Heavy work runs elsewhere** (§ DevRex, devrexd). The devbox's memory is for agents; builds and suites go to machines of GitHub's. *Chose GitHub's over a second machine at home because they are free for what one person does, new each time, and nothing has to be looked after.*
- **The gateway is a systemd service on the server, installed by `devbox up`.** Nothing is deployed separately, so the gateway, the app in it, devrexd and the CLI always ship together, and a few hand-written shapes replace versioned contracts. *Chose a server service over a container because it needs the Incus socket and a public TCP port, and a container added a deploy pipeline and a WebSocket transport for SSH; the cost is that `devbox up` has to write a systemd unit and a firewall rule itself.*
- **Plain SSH from anywhere.** `ssh devbox` works with the client every computer has: no proxy command, no tunnel client. So the gateway terminates SSH on a raw TCP port (2222, forwarded from 22 by the router) behind a DNS-only record. *Chose an internet-facing SSH server over a tunnel because a tunnel wants a client of its own on every computer; the cost is the hardening in § The gateway's SSH server. The server itself keeps a separate rescue path (moi's Cloudflare tunnel to the server), independent of the gateway.*
- **Sleep is an Incus stateful stop, not a pause.** Paused, the devbox's VM would keep its memory; stopped, it frees it for the server's other services, at the price of a ~10 s restore (§ Outside programs). Running programs survive either way.
- **Busy means a program in the foreground of a terminal**, not network traffic. A connected phone with nothing running must let the devbox sleep; a running agent must keep it awake even while its model thinks and prints nothing.

## The system at a glance

```
Computer / phone                     Server (Linux, systemd, Incus, Traefik)
────────────────                     ──────────────────────────────────────────────────
DevRex ── dev.<D> ─── HTTPS ─▶       Traefik ─▶ devbox-gateway   (a systemd service)
editor ── code.<D> ── HTTPS ─▶                  DevRex and its API · editor proxy ·
`ssh devbox` ──────── SSH ───▶                  wake · idle sleep · SSH server ·
   devbox.<D>:22 (router forwards               health · notifications
   22 → server:2222; DNS-only record)           │ Incus REST (unix socket)
                                                │ SSH into the devbox (gateway key)
GitHub's machines ── dev.<D>/api ─▶             ▼
the standards dashboard ◀── gateway  ┌────────────── devbox ───────────────────────┐
                                     │ devrexd: sessions, chats, docs, machines      │
                                     │ Rex server: the terminals, agents in them     │
                                     │ code-server                                   │
                                     │ devbox: sync · context · busy · wake ·        │
                                     │   maintain · clean                            │
                                     └───────────────────────────────────────────────┘
                                     devbox on the server: up · down · status · doctor ·
                                     passkey · ssh keys · update  (moi embeds the library)
```

| Program | Runs on | Language | Job |
|---|---|---|---|
| `devbox-gateway` | server, systemd service | Go + DevRex, embedded (Preact) | The only way into the devbox from outside: DevRex and its API, the editor, SSH |
| `devrexd` | devbox, the user's service | the same binary | DevRex's sessions, chats, docs; heavy work on machines |
| `devbox-machine` | a runner of GitHub's | Go | Does a session's heavy work, and calls DevRex for it |
| `devbox` | server and devbox | Rust | Server: `up`, `down`, `status`, `doctor`, `passkey`, `ssh`, `update`, `sleep`, `archive`. Devbox: `sync`, `context`, `busy`, `awake`, `wake`, `maintain`, `clean`, `sleep`, `archive` |

There is no deploy pipeline: `devbox up` installs the gateway and the command, and the gateway brings devrexd into the devbox. devrexd is the only long-running devbox process there. **Why two languages:** the network service is Go (a production reverse proxy and SSH in the standard library and `x/crypto`, small static binaries); everything that sets a machine up is Rust, so that moi can embed it as a library.

**Tech stack:** Go (standard library, `golang.org/x/crypto`, `BurntSushi/toml`, SQLite in Go, `coder/websocket`); Rust stable, edition 2024 (`clap`, `serde`, `toml`, `thiserror`, `qrcodegen`; no HTTP, TLS or git library, and no async runtime); DevRex in TypeScript with Preact, Vite and xterm.js; Incus 6.0 over its REST socket; Rex 1.0.x; Web Push; Traefik's file provider. Every dependency and its reason is in CLAUDE.md § 6.

**Between them** few shapes cross Go and Rust: `gateway.toml` and the small files beside it, `devbox busy --json` and `devbox wake --json` (CLAUDE.md § 3 lists them). Each side has hand-written types; golden fixtures in `tests/fixtures/` that both test suites parse hold them to the same shape. There is no code generation. `gateway.toml` is held by `tests/fixtures/config/gateway.*` (the Go tests write their goldens), the two outputs by `tests/fixtures/contracts/`, which the Rust tests hold `devbox` to and the gateway's tests feed it through the fake devbox's stand-ins (`tests/fakes/vmcmd`). `devbox up` writes `gateway.toml` from the server's config, `devbox.toml`, which only Rust reads.

## Testing and CI

All OS access goes through an interface with a real and a fake implementation (Go `internal/sys`, Rust `devbox_core::system::System`), so no test touches the machine it runs on. [tests/README.md](tests/README.md) describes the layout.

| Layer | Where | What it proves |
|---|---|---|
| Go | `tests/go/` | The gateway: state machine, routing, proxy, idle, auth, config, its SSH server against real OpenSSH; the scripts |
| Rust | `tests/rust/tests/suite/`, one test binary (`main.rs` names each file as a module: one link of the crates instead of one for each file); `binary.rs` and `notice.rs` run the built program on a real terminal and measure time, so they stay binaries of their own, which cargo runs one after another | Setup and `down` (byte-for-byte restore), sync (a property test is the specification), context (golden output), config |
| Compatibility | `tests/compat/` | The library crates through moi's `Host` signature, with moi's Rust version and dependency policy |
| Container | `tests/container/` | The gateway in front of the real sshd and the real Rex client and server, across wakes |
| Agents | `tests/agents/` | `qa` and the skills; `live/` with the real browsers and the Android emulator |
| Web | `tests/web/` | DevRex's logic and rendering |
| End to end | `tests/e2e/` | DevRex in Chromium and WebKit: every moment of its demo, and the app on the real gateway and the real devrexd |
| Budgets | `budgets.toml`, `tests/perf/` | Latency, memory and size, measured in CI |
| Fuzz | nightly | What the gateway parses from outside: headers, cookies, config, SSH before login |

**CI** is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)): it finds the Go, Rust and web tests, the linters and the hygiene checks by itself, `tests/ci.toml` names the suites it cannot find, and `ci / required` gates merges into `main`. `standards check` runs what a change needs here ([docs/development.md](docs/development.md)).

## Limits

What no test in the repository stands in for:

- **A real server end to end.** Every part is tested against fakes, the container suite and recorded servers (`tests/fixtures/hosts/`); a devbox on real Incus behind a real router is not part of CI. Setting an instance aside (the rename, giving up its address) and the `user.devbox` mark are written from Incus's API definition and have run only against the fake.
- **The storage pool on a real host.** The measure was checked against a real btrfs (§ Outside programs) but not against a pool that Incus made: what `resources` answers is from Incus's source, the fake's pool answers follow its API definition, and the 256 MiB of metadata room is chosen, not measured. Not tried on a server: that the gateway, in its unit's sandbox and as its own user, sees the pool's mount in `/proc/self/mountinfo` and may ask the directory above the pool's file for its free space (if not, a btrfs pool is `at-most` and the disk under the file is not counted); the per-instance disk use `doctor` lists (`GET /1.0/instances?recursion=2`, `state.disk.root.usage`); `incus storage set <pool> size=…` to grow a pool's file, which `doctor` names from Incus's documentation; LVM thin pools that run out of metadata, which `resources` does not show.
- **DevRex in a real devbox.** devrexd, the agents and Rex ran together as real programs in a container's place of a VM, and the app against them; not seen: a passkey of a real phone, a notification on a real phone's lock screen, a session's network in the VM's kernel after days of use, a runner of GitHub's that calls a real server.
- **The metrics agent in a real devbox.** Its scripts ran with the real agent in a container with systemd, and everything around them against the fakes. Not seen: that the agent answers after a wake from saved memory without a restart, that a hub's connection every minute leaves the devbox asleep on time, the arm64 binary, and a first `up` on a devbox beside a hand-installed agent.
- **Restore speed.** Where Incus keeps the state file during a stateful stop, and whether QEMU's restore options can cut the ~10 s, are unknown; the ETA covers the wait.
- **One devbox per server and one user.** Instance names are configurable everywhere so that more can come; nothing else is built for it.

## Glossary

- **Wake / sleep**: starting the devbox (restoring saved memory when there is some) / a stateful stop.
- **Attach**: the gateway finding the devbox already running; no wake phases run.
- **Maintenance window**: the moment just before an idle sleep, when `devbox maintain` may run.
- **Held channel**: an SSH channel the gateway has confirmed but not yet opened in the devbox, because the devbox is waking.
- **Ready moment**: the end of the wake's `rex` phase, when every held channel without a pty is released at once.
- **Identity / fungible**: in moi's terms, what is backed up (configuration, keys, state) and what is rebuilt (the devbox's disk).
