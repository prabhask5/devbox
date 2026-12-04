# devbox: architecture

How every part of devbox v2 works, with the invariants and the reasons you can't see by reading one function. The plan and its milestones are in [REDESIGN.md](REDESIGN.md), the rules for changing the code in [CLAUDE.md](CLAUDE.md), what was measured on the real server in [docs/notes/rex.md](docs/notes/rex.md).

**Where v2 stands.** Each part below is marked **built** (in the tree, carried over from v1 or new, and covered by tests against fakes), **v1** (carried over and still working the v1 way until its milestone), or **planned** (its milestone has not landed). Nothing has run on the real server yet: until the live QA (M7), everything is unverified.

## The system at a glance

```
Mac / iPhone                         Host (Linux, systemd, Incus, Traefik)
─────────────                        ──────────────────────────────────────────────────
browser ── code.<D> ── HTTPS ──▶     Traefik ─▶ devbox-gateway   (host systemd service)
Mac: `ssh devbox` ───────┐                      HTTP proxy · boot screen · wake ·
Rex iOS app ─────────────┴─ SSH ──▶             idle sleep · SSH server · health
   devbox.<D>:22 (router forwards               │ Incus REST (unix socket)
   22 → host:2222; DNS-only record)             │ SSH into the VM (gateway key)
                                                ▼
                                     ┌──────────────── VM ─────────────────────────┐
                                     │ code-server (user service)                    │
                                     │ Rex personal server (`rex server install`)    │
                                     │ devbox: sync · context · busy · wake ·        │
                                     │   maintain · alerts (→ ntfy)                  │
                                     └───────────────────────────────────────────────┘
                                     devbox on the host: up · down · status · doctor ·
                                     ssh keys · ntfy · update   (moi embeds the library)
```

| Program | Runs on | Language | Job |
|---|---|---|---|
| `devbox-gateway` | host, systemd service | Go + embedded boot screen (Preact) | The only way into the VM from outside |
| `devbox` | host and VM | Rust | Host: `up`, `down`, `status`, `doctor`, `ssh keys`, `ntfy`, `update`. VM: `sync`, `context`, `busy`, `wake`, `maintain`, `alerts` |

There are two programs and no deploy pipeline: `devbox up` installs both, on the host and in the VM. The only long-running devbox process in the VM is the alerts watcher. **Why two languages:** the network service is Go (a production reverse proxy and SSH in the standard library and `x/crypto`, small static binaries); everything that sets a machine up is Rust, so that moi can embed it as a library.

**Between them** only three shapes cross Go and Rust: `gateway.toml`, `devbox busy --json` and `devbox wake --json`. Each side has hand-written types; golden fixtures in `tests/fixtures/` that both test suites parse hold them to the same shape. There is no code generation. `gateway.toml` is held by `tests/fixtures/config/gateway.*` (with `host-secrets.*` and `ntfy.*`, the other files the gateway reads; the Go tests write their goldens), the two outputs by `tests/fixtures/contracts/`, which the Rust tests hold `devbox` to and the gateway's tests feed it through the fake VM's stand-ins (`tests/fakes/vmcmd`). `devbox up` writes `gateway.toml` from the host config, `devbox.toml`, which only Rust reads.

## Gateway (`cmd/devbox-gateway`, `internal/gateway`, `internal/incus`)

The gateway talks to the VM in two ways only: the Incus REST API (start, stop, state) and SSH as the owner's user in the VM, with its own key. That SSH both relays owner connections and runs `devbox busy|wake|maintain --json`.

- **State** (built): `vm ∈ {unknown, stopped, running, error}`, `phase ∈ {idle, waking, stopping}`. One wake or stop at a time. A wake asked for during a stop waits, then starts; a stop asked for during a wake is dropped. A wake lets go in the same step that publishes `idle`, so a sleep asked for by whoever read `idle` is never dropped. The proxy reads an atomically swapped snapshot and takes no lock.
- **A start always says whether it is stateful** (built). Incus restores saved memory only when asked, and a start that does not ask throws the saved memory away. A restore that fails is retried once as a cold boot: corrupt saved state must never lock the owner out.
- **Wake phases** (built): [`maintenance`, only for a wake that came during the maintenance before a sleep: it waits for it] → `start` (Incus) → `rex` (`rex server status` in the VM; skipped after a minute) → `code` (code-server `/healthz`) → `sync` (`devbox wake --json --now <host time>`: clock fix, then sync; after `wake.sync_wait` the wake goes on and the sync is never interrupted; skipped for a VM that was running). `rex` comes before `code` because the Rex app and the wake notification's clear wait for nothing else. Each kind of connection is released as soon as its own phase is done: pty sessions and forwards when sshd answers, sessions without a pty (the Rex app's exec channels) when `rex` is done, all at that one moment, browser requests after `code`.
- **ETA** (built) per phase is the median of the last 10 wakes of the same kind (`history.json`), with defaults when there are none (start: 10 s for a restore, 11.5 s for a cold boot, as measured in §11). Durations of `attach`, of fallbacks, of skipped phases and of waiting for maintenance are not recorded. The restore-speed investigation of REDESIGN.md §4 needs the server, so it is part of the live QA.
- **HTTP routing** (built): `/__devbox/*` is the gateway's own. A page load (`GET` with `Accept: text/html`) while code-server is not ready gets the boot screen with status 200, and starts a wake only with a valid wake cookie; any other request gets 503 with the status as JSON and **never wakes the VM**. Otherwise proxy: `httputil.ReverseProxy`, a keep-alive pool, `FlushInterval: -1` so server-sent events stream, WebSockets through hijack, nothing logged on the hot path.
- **Idle sleep** (built): `sleep ⇐ idle_for ≥ sleep.idle ∧ uptime ≥ sleep.min_up ∧ mode ≠ off`, where `idle_for` is the shorter of the gateway's and the VM's. The gateway's activity is code-server traffic above `activity_bytes_per_min` (requests an open tab makes by itself do not count), any input on an SSH session with a pty, and the bytes of forwarded ports. Logging in, and every byte of a session without a pty (the Rex app), are not activity. The VM's is `devbox busy --json`, asked at most every minute while it runs over the gateway's SSH: its `idle_secs` is turned into a moment on the gateway's clock, never the VM's, which is stale after a restore. A VM that does not answer counts as idle. `/__devbox/status` shows both (`vmIdleMs`, `vmBusy`).
- **Sleep** (built) is a stateful stop with a 120 s timeout, falling back to a clean stop (the next wake is then a cold boot). It closes every relayed connection. An idle sleep first runs `devbox maintain --json` in the VM (phase `maintaining`; it does nothing unless due); a wake asked for meanwhile waits for it, never interrupts it, and calls the sleep off. A sleep asked for (`POST /__devbox/sleep`) does not maintain. The last maintenance's failure or rollback, and a VM up for 7 days (maintenance never ran), are health problems.
- **Wake notification** (built, `ntfy.go`): with `/etc/devbox/ntfy.toml` and `ntfy.wake = "rex"`, the first exec without a pty on a connection waiting for a wake (the Rex app) sends one push, "Waking devbox / Ready in ~N s" (the ETA of the phases up to `rex`), sequence id `devbox-wake-<wake id>`; when `rex` is done, ntfy's clear for it and then "devbox is ready / Woke in N s" with its own sequence id `devbox-ready-<wake id>` (a second message with the same id does not replace the first on iOS), sent in that order. A wake that fails before that pushes "devbox didn't wake" with the reason; one that fails after it does not (the Rex app works). `all` announces every wake, `off` none. Sent by `net/http` in the background with a 15 s timeout; a failure is logged with the topic redacted and delays nothing.
- **Config** (built): `gateway.toml`, `secrets.toml` and the optional `ntfy.toml` in `/etc/devbox`, the last two refused when others can read them, polled every 2 s. A change applies without dropping connections; an invalid edit never replaces a config that works; no config is *unconfigured mode*, healthy and saying so.
- **Incus client** (built): REST over the unix socket, every request checked against an allowlist (`GET` instance, `GET`/`PUT` state, `GET` operations) before it is sent, because the socket is root on the host. Error messages never contain the socket path.
- **Auth** (built): the wake cookie is `<expiry>.<HMAC-SHA256(cookie_secret, expiry)>`. One password verification at a time (each takes 64 MiB, released at once). State-changing endpoints take only JSON. The client address for rate limits is `CF-Connecting-IP`, else the first `X-Forwarded-For`, else the peer.
- **Health** (built) is computed from state and never touches the VM; asleep is healthy. Its strings are an interface (Uptime Kuma matches on them).
- **Runs as** (built; installed by `up`): `devbox-gateway.service` (`crates/devbox-core/host/`), user `devbox-gateway` with the supplementary group `incus-admin` (the socket is `root:incus-admin 0660`, so no root), no capabilities, `ProtectSystem=strict`, `NoNewPrivileges`, a system-call filter, `ReadWritePaths=/var/lib/devbox/gateway`. The binary is `/usr/local/lib/devbox/current/devbox-gateway`, so that `devbox update` can switch releases.
- **Brings the release at a wake** (built, `wake.go`): when `vm.devbox` names a release's `devbox` on the host, a wake (not an attach) first checks over SSH that the VM has `~/.local/lib/devbox/releases/<tag>/devbox`; if not, it streams the binary in over that SSH connection (`cat` into a temporary file, `chmod`, `mv`), and points `current` at it, before the sync. This is how a VM asleep during `devbox update` gets the new release without being woken for it. A failure is logged and the wake goes on.
- **Commands in the VM** (built, `vm.go`): one SSH connection per command, as `user` with the upstream key and the pinned host key, the same dial as the relay. `.local/bin/devbox busy|wake|maintain --json` (a command over SSH starts in the home directory, without `~/.local/bin` on its path) and `rex server status`.

## The gateway's SSH server (`internal/gateway/ssh*.go`)

Built (from v1, on raw TCP; the WebSocket transport and `devbox-ssh` are gone): the gateway **terminates** SSH, authenticates the key, and relays over a second SSH connection to the VM. It is never a byte splice: only an authenticated connection may wake or reach the VM.

- **Keys**: in the state directory, the gateway's host key (what clients pin), the upstream key (what the VM accepts, with `from="<bridge address>"`) and `keys-used.json`; the keys it lets in in `/etc/devbox/authorized_keys` (root's, 0640, the gateway's group may read), written by `devbox ssh keys`, which refuses a pasted fingerprint, and only read by the gateway. They fail closed: a key line with options is refused, an `authorized_keys` that others may write or that belongs to another user lets nobody in, a missing one too, a private key readable by others is made 0600 or the server stays off.
- **Relay**: channels and requests are forwarded generically, so `exec`, shells, sftp and forwards work without the gateway knowing them. Several channels per connection.
- **Before the VM is ready**, channels are confirmed at once and their requests queued, then replayed in order. **The Rex app depends on exactly this** (§11): one connection, two non-pty `exec` channels running `rex __internal dial-stdio`. A session without a pty gets no byte the VM did not send, on stdout or stderr, whatever happens: a failed wake ends it with exit status 255 and nothing else. **Every held session without a pty is released at one shared ready moment**, when the wake's `rex` phase ends (`Gateway.rexHold`, closed by the wake): delaying each channel on its own left the app reconnecting forever. One opened after that moment does not wait.
- **The wake in a pty** (`sshux.go`) is a pure function of the wake's state, golden-tested byte for byte, using only `\r` and erase-to-end-of-line so it is right at any width. An awake VM adds zero bytes.
- **Hardening** (built, `sshguard.go`): it faces the internet on `:2222`. Public key only, modern algorithms, a banner that names nothing. Before login: 10 s for the key exchange, then 20 s between attempts (`AuthLogCallback` moves the deadline), 6 attempts; per address 10 connections a minute and 4 logging in at once, 128 logging in in all; 5 failed connections in 10 minutes ban the address for 15 minutes; a login forgives the address. At most 32 logged-in connections. Failures and bans are logged, counted for 24 h in `/__devbox/status` (`ssh`) and shown by `devbox status`. `FuzzSSHBeforeLogin` gives the server arbitrary bytes before login. Logging in is not activity; typing in a pty session and the bytes of a forward are.
- **Checked against the real programs** (`tests/container`): the host's OpenSSH client through the gateway to OpenSSH's sshd in a container, and the real Rex client through `rex __internal dial-stdio` relayed by the gateway, across wakes that unpause the container.

## In the VM (`crates/devbox-core/vm/`, `crates/devbox-cli`)

- **Installed by `devbox up`** (built; `vm/install.sh`, run as root through Incus): code-server, the agents, the `devbox` binary, `devbox-context.timer`, Rex from its own apt repository and `rex server install` as the owner (the personal server, socket-activated, sessions persist), devbox's Rex actions in `~/.config/rex/devbox.lua` loaded from `init.lua`, `devbox-alerts.service` with the ntfy settings (`~/.config/devbox/ntfy.toml`, 0600) when `up` brings them, the dotfiles, and the gateway's key in the owner's `authorized_keys`. The system's `apt-daily` timers are turned off so that only `devbox maintain` upgrades, and which were on is written to `/var/lib/devbox/apt-timers` for `down`.
- **Root in the VM** goes through two programs the owner's user may run with `sudo` and no password, each checking its arguments: `devbox-set-clock <unix seconds>`, and `devbox-root` with five fixed verbs (`upgrade`, `code-server-fetch|install <version> <arch>`, `code-server-restart`, `rex-install <version>`). Nothing else of root is given to the user's processes, whatever an agent runs.
- **`devbox busy --json`** (built): every process's `/proc/<pid>/stat`; for each pseudo-terminal (major 136–143), the process at the head of its foreground group (`tpgid`). Busy if that is not a shell (`idle.shells`) and not ignored (`idle.ignore`: pagers, monitors); agents count even while they wait for an answer. Also busy: a program of `idle.always_busy` anywhere, a one-minute load above `idle.load` percent of the CPUs. `idle_secs` is counted from the last busy observation by `/proc/uptime`, never the wall clock. About 9 ms on 400 processes (budget 20 ms). Rex terminals are real ptys under `rex server run`, so it needs no client and no Rex API; the Rex app's own channels have no terminal and never count.
- **`devbox wake --json`** (built): sets the clock to the host's time (`--now`) through `devbox-set-clock` when it is off by more than 2 s, then runs a sync, or, when one runs already (the lock `sync.lock` holds a live process id), waits for it and reports its results from `last-sync.json`. One JSON line per step, then a `result` line.
- **`devbox maintain`** (built): at most once per `maintain.every` (from `maintain.json`) unless `--force`. `devbox-root upgrade` (apt, which covers Rex), code-server's latest release from GitHub when newer (the installed `.deb` is fetched first, to go back to), `npm update` for npm-installed agents; then whatever changed is restarted and checked (code-server `/healthz`, `rex server status`, 30 s each) and put back to its previous version if it fails. The report is kept in `maintain.json`.
- **`devbox alerts`** (built): `devbox-alerts.service` follows `rex events --all --json` and pushes through ntfy when a program status becomes `blocked`, when one that was `working` for at least `alerts.min_work` becomes `done` or `error`, and for a terminal's desktop notification; one push per change, at most one per record per `alerts.cooldown`. Each push names the session's label and the terminal's directory. Rex documents the event envelopes but not the fields of a status record: the watcher reads the Program Status Protocol's keys, decoded or in base64, and the live QA checks them against the app. A follow that ends is opened again after a pause that doubles up to a minute.
- **Pushes** (built, `devbox_core::ntfy`): one `curl` whose whole request (URL with the topic, the token, the body) is a curl config on standard input, so no secret is on a command line; non-ASCII titles are RFC 2047 encoded. `clear` takes back a sequence id's notification.
- **Rex actions** (built, `vm/rex/devbox.lua`): *New agent in repo…* (pick a repository from `devbox sync --list`, then an agent; a new window in that repository types the agent's name into its shell), *Sync now*, *Devbox status* (`devbox status` in the VM: versions, last sync, last maintenance, what keeps it awake). The owner's own Lua from the dotfiles (`[rex] actions`) loads after it.

## Sync (`crates/devbox-sync`)

Built, unchanged from v1. The guarantee is in `docs/sync.md`: after a sync a repository is updated with everything kept, or byte-identical to before.

- Before touching a dirty tree, the uncommitted state is saved as two trees (the index, and every non-ignored file through a copy of the index). **This, not the stash, is what a repository is restored from**: `git stash` does not record every state. A stash that differs from what was saved is not used, and the repository is skipped.
- A safety ref `refs/devbox-sync/backup-<unix>` points at the stash commit for 30 days.
- On any failure: abort the rebase, `reset --hard` to the old HEAD, `clean -fd`, then `read-tree` the saved trees.
- It runs `git` through `System` with `GIT_TERMINAL_PROMPT=0`, `BatchMode=yes` and `LC_ALL=C`. GitHub is asked with `curl`, the token on standard input, never on a command line.
- The property test (`tests/rust/tests/sync_property.rs`) is the real specification.

## Context (`crates/devbox-context`)

Built, from v1 without the hub's inputs. Deterministic (absolute dates, fixed orderings, a file written only when its content differs); redaction runs over every file before it is written and over the AI's answer; `git log` reads `--branches --remotes` only; commits take only the context path, and a push happens only when every unpushed commit is a `context: auto-update`. The summary runs the owner's `claude -p` at most once in 20 h, and only when the facts changed.

## Setup (`crates/devbox-core/src/setup`, `crates/devbox-cli`)

- Every command is a library function that returns a report; the binary only parses, prompts, renders and exits. Agreement comes through `Confirm`. With config and secrets in place, `up` needs no input, which is how moi runs it.
- `up` is plan, confirm, apply: idempotent steps that detect, say, change and verify. Whatever a step replaces is copied to `/var/lib/devbox/backup/<timestamp>/` with a manifest, which `down` replays byte for byte (tested on an anonymized real host, `tests/fixtures/hosts/adoption`).
- Incus is spoken over REST on its socket through `System::connect_unix`; there is no `incus` command dependency. The firewall goes through `firewall::Manager`; under moi, the `moi` manager edits moi's rules and has moi apply them.
- `up`'s steps (built): preflight (root, Incus, Traefik's file and Docker network, the firewall manager, free ports, an installed release, and v1's Dokploy gateway no longer running), the gateway's user and keys, secrets, the VM with its stateful settings (`migration.stateful`, `size.state` ≥ memory + 1 GiB, a fixed `ipv4.address`, `boot.autostart=false`), provisioning, dotfiles, ntfy, `devbox.toml` and `gateway.toml`, the gateway's unit and the update timer, the Traefik route, the firewall rule (TCP 2222 from anywhere, the HTTP port from Traefik's subnet only), verify.
- **The gateway listens on Traefik's Docker network** (`172.18.0.1:8080` with Dokploy): Traefik runs in Docker and reaches the host there, and the internet does not. `docker network inspect` gives the subnet and address; the firewall rule allows the HTTP port from that subnet only.
- **v1 migration** (built): a v1 host is converted in place by `up`. v1's gateway was a Dokploy app (container `devbox-gateway`); preflight refuses while it runs, because deleting a Dokploy app is Dokploy's job. v1's `devbox.toml` keys are dropped, its secrets and wake history kept (and given to the gateway's user). In the VM the installer disables v1's user units, moves them to `~/.local/state/devbox/v1/`, and strips only the hub's hooks from `~/.claude/settings.json` and `~/.codex/hooks.json` (with backups).
- **`devbox update`** (built, `setup/update.rs`): downloads `SHA256SUMS` and both programs, checks them (SHA-256 in `devbox_core::sha256`, no dependency; `gh attestation verify` when `gh` is signed in), installs them in `/usr/local/lib/devbox/releases/<tag>/`, switches `current`, and runs the new release's `up --yes --keep-asleep`. `--keep-asleep` provisions a running VM now, and leaves a sleeping one to the gateway (above). If `up` or the health after it fails it rolls back: `current` back, gateway restarted, old `up`, new release removed. Two releases are kept. The result goes to `/var/lib/devbox/update.json`, `devbox status` and the Kuma push monitor (`monitor.updates_url`). The VM runs the host's release: `up` records `host_release` and reinstalls the VM's `devbox` whenever it moves.
- **`doctor` from outside** (built): asks `api.ipify.org` for the public address, then checks that the SSH host resolves to it and that `ssh-keyscan` on port 22 there returns the gateway's host key. When the host cannot reach its own address (no hairpin NAT), the check is reported as skipped, not failed.

## Library crates and moi

`docs/embedding.md` is the contract. The `compat` stage holds it: the crates build with moi's `rust-version`, `tests/compat/moi-consumer` drives them through a copy of moi's `host::Host` signature, `cargo deny` runs moi's policy, `scripts/check-compat-deps.py` refuses an async runtime, an HTTP crate, a TLS stack or a second version of a dependency shared with moi, and `cargo publish --dry-run` runs. `System`'s methods map one to one onto moi's `Host`; do not add one that moi's does not have. A clippy `disallowed-methods` list keeps `std::fs`, `std::process`, `std::net` and `std::env` out of the library crates.

## Releases

A `v*` tag runs the `[[release]]` of `tests/ci.toml`: hygiene with the personal-identifier denylist, a full-history secret scan, static binaries for amd64 and arm64 (`devbox`, `devbox-gateway`, and the VM archive holding `devbox`), `install.sh`, checksums, attestations, and for a final tag `devbox-cli` on crates.io. `crates-v*` tags publish the library crates.

**Automatic releases** (`.github/workflows/release-on-merge.yml`): on every push to `main`, `scripts/next-release.sh` decides whether shipped code (`cmd`, `internal`, `crates`, `web/gateway-ui`, `install.sh`, the module and workspace files) changed since the newest `v2.N.0` tag; if so it tags `v2.N+1.0`. A tag pushed with `GITHUB_TOKEN` starts no workflow, so the job then dispatches the same workflow on the tag, which runs the standards pipeline in release mode against the first `[[release]]` of `tests/ci.toml` (`v2.[1-9]*`: hygiene, secret scan, build, package; no crates.io). `v2.0.0` is tagged by hand. The host's `devbox update` timer installs the release the next morning.

## Testing and CI

All OS access goes through an interface with a real and a fake implementation (Go `internal/sys`, Rust `devbox_core::system::System`), so no test touches the machine it runs on. [tests/README.md](tests/README.md) describes the layout.

| Layer | Where | What it proves |
|---|---|---|
| Go | `tests/go/` | The gateway: state machine, routing, proxy, idle, auth, config, its SSH server against real OpenSSH; the scripts |
| Rust | `tests/rust/tests/` | Setup and `down` (byte-for-byte restore), sync (a property test is the specification), context (golden output), config |
| Compatibility | `tests/compat/` | The library crates through moi's `Host` signature, with moi's Rust version and dependency policy |
| Web | `tests/web/` | The boot screen's logic and rendering |
| End to end | `tests/e2e/` | The boot screen in Chromium and WebKit against the real gateway, with visual baselines that fix the look |
| Budgets | `budgets.toml`, `tests/perf/` | Latency, memory and size, measured in CI |
| Fuzz | nightly | What the gateway parses from outside: headers, cookies, config |

**CI** is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)): each stage in `tests/ci.toml` runs one stage of `scripts/ci.sh` (`static`, `go`, `rust`, `compat`, `web`, `e2e`, `build`, `budgets`, nightly `fuzz`), and `ci / required` gates merges into `main`. v1's nightly real-VM run (`scripts/nightly.sh`, a Docker gateway and `devbox-ssh`) was removed; the real VM is exercised by the live QA.
