# devbox: architecture

devbox turns one Linux server with Incus into a personal, always-reachable development machine built for AI-assisted work: a VM that sleeps when idle (its memory saved to disk) and wakes when its owner arrives; VS Code in the browser; an installable app to watch, answer and start coding agents that run in tmux; `ssh devbox` from anywhere; every GitHub repository kept current; and one command, `devbox up`, that sets up, rebuilds or adopts all of it.

Five pillars shaped every decision, in this order when they conflict: **never lose work** (sync never destroys local changes, sleep never discards running state, updates roll back on failure); **fast** (the gateway adds microseconds, hooks return in milliseconds, idle cost is near zero, all enforced in CI by `budgets.toml`); **correct by test** (every message between components is a typed, versioned contract, every behaviour has a test against a faithful fake); **adopt, never sever** (existing VMs, Traefik routes and firewall rules are adopted in place, and `devbox down` restores what was there); **one owner, secure by default**.

This document explains how every part works, with the invariants and the reasons you can't see by reading one function. The rules for changing the code are in [CLAUDE.md](CLAUDE.md); the commands in [docs/development.md](docs/development.md); what devbox does for its user in [README.md](README.md) and [docs/](docs/).

## Contents

- [The system at a glance](#the-system-at-a-glance)
- [A request, end to end](#a-request-end-to-end)
- [Contracts](#contracts)
- [How each part works](#how-each-part-works): gateway, its SSH server, hub, sync, context, setup, updates, library crates
- [Infrastructure and delivery](#infrastructure-and-delivery)
- [Testing and CI](#testing-and-ci)
- [What would come next](#what-would-come-next)

## The system at a glance

```
 the owner's computers                       the server (Linux, systemd, Incus, Docker)
 ┌─────────────────────┐   HTTPS / WSS    ┌───────────────────────────────────────────────────────────┐
 │ browser: VS Code,   │ ───────────────▶ │ Traefik (or Cloudflare Tunnel) ─▶ devbox-gateway (Docker)  │
 │ the agents app (PWA)│                  │   proxy, boot screen with ETA, wake, idle sleep,          │
 │ ssh → devbox-ssh ───┼── SSH over WSS ─▶│   its own SSH server, health          │ Incus REST        │
 │   (ProxyCommand)    │                  │                                       │ (unix socket)     │
 └─────────────────────┘                  │                                       ▼                   │
                                          │   ┌────────────────────── Incus VM ───────────────────┐  │
                                          │   │ code-server :8080   devbox-hub :8090 (systemd user)│  │
                                          │   │ tmux server (devbox-tmux.service): agent sessions  │  │
                                          │   │ hooks ─▶ devbox-hub event (unix socket) ─▶ hub      │  │
                                          │   │ devbox sync / devbox context (Rust), every repo     │  │
                                          │   └──────────────────────────────────────────────────┘  │
                                          │   devbox (Rust CLI on the host): up, down, status, doctor │
                                          └───────────────────────────────────────────────────────────┘
```

| Component | Runs on | Language | What it does |
|---|---|---|---|
| `devbox-gateway` | host, Docker container | Go + embedded boot screen | The only way into the VM: proxy for the editor and the agents app, its own SSH server, wake, boot screen with ETA, idle sleep, health |
| `devbox-ssh` | the owner's computers | Go | SSH-over-WebSocket `ProxyCommand`, and `setup.sh`, which pairs a computer |
| `devbox-hub` | VM, systemd user service | Go + embedded PWA | Agent sessions in tmux, hook events, web push, the agents app, idle and sync status for the gateway |
| `devbox` | host and VM | Rust | Host: `up`, `down`, `status`, `doctor`, `connect`, `password`, `ssh`. VM: `sync`, `context` |
| `devbox-core`, `devbox-sync`, `devbox-context` | | Rust | The libraries behind the CLI, published on crates.io so moi can embed them |
| `gateway-ui`, `hub-app` | browser | TypeScript, Preact, Vite | Built to static files that are committed and embedded in the Go binaries |

**Why two languages.** The long-running network services are Go: fast start, small static binaries, a standard library with a production reverse proxy and HTTP/2, low memory. Everything that sets a machine up is Rust, so that moi (a Rust daemon that runs a whole server) can embed it as a library without an async runtime or a TLS stack.

**Tech stack:** Go (standard library first, no cgo; `golang.org/x/crypto` for argon2, HKDF and SSH; `modernc.org/sqlite`), Rust stable, edition 2024 (`clap`, `serde`, `toml`, `thiserror`, `argon2`; nothing for HTTP or git), TypeScript with Preact and Vite, JSON Schema contracts generated into all three languages, Incus 6.0 over its REST API, Docker for the gateway, Playwright for the browser tests. Every dependency and why it is there is listed in CLAUDE.md §6.

## A request, end to end

1. The owner opens `https://code.<domain>` with the VM asleep. Traefik routes to the gateway.
2. The gateway reads its state snapshot (an atomic swap, no lock): `vm = stopped`. A page load with a valid wake cookie gets the **boot screen** (status 200) and starts a wake; any other request gets 503 with the status as JSON and never wakes the VM.
3. The wake runs four timed phases: `start` (an Incus stateful start, restoring saved memory), `code` (code-server answers `/healthz`), `hub` (the hub answers `/devbox/status`) and `sync` (the hub's wake hook sets the VM's clock if it drifted, then runs or reuses a repository sync). The boot screen shows each phase with an ETA, the median of the last ten wakes of the same kind.
4. As soon as the editor's own phase is done, its requests are **proxied** (`httputil.ReverseProxy`, a keep-alive pool, unbuffered so server-sent events stream), even while the boot screen still shows the sync.
5. Later the hub reports idle (no agent working, no shell printing, load low) and the gateway saw no activity. After `sleep.idle` the gateway does a **stateful stop**: Incus saves the VM's memory to disk and every proxied connection is closed, so an open app learns at once.

`ssh devbox` follows the same path: `devbox-ssh` carries SSH in WebSocket frames to the gateway, which terminates SSH, authenticates the key, wakes the VM if needed (drawing the wake in the terminal) and relays to the VM over a second SSH connection.

## Contracts

Every message between components (the gateway's `/__devbox/*` and the hub's `/devbox/*` endpoints, hook events, the app's API, every `--json` output, every config file) is a JSON Schema in `contracts/`, generated into Go, Rust and TypeScript types by `scripts/gen.sh` and committed. Each is versioned; golden tests hold their exact shapes, so changing one is a breaking change that bumps its version. This is what lets the gateway, the hub, the CLI and moi be built and deployed separately.

## How each part works

### Gateway (`internal/gateway`, `internal/incus`)

- **State**: `vm ∈ {unknown, stopped, running, error}`, `phase ∈ {idle, waking, stopping}`. One wake or stop at a time. A wake asked for during a stop waits, then starts; a stop asked for during a wake is dropped. A wake lets go in the same step that publishes `idle`, so a sleep asked for by whoever read `idle` is never dropped. The proxy reads an atomically swapped snapshot and takes no lock.
- **Wake** has four timed phases: `start` (Incus), `code` (`GET /healthz` on code-server, fails the wake after 180 s), `hub` (`GET /devbox/status`, skipped after 60 s), `sync` (`POST /devbox/wake` returns a `runId`; poll until that run is done; skipped after `gateway.sync_wait`). Kinds: `restore`, `cold`, `attach` (already running).
- **A start always says whether it is stateful.** Incus restores saved memory only when asked, and a start that does not ask throws the saved memory away. A restore that fails is retried once as a cold boot: corrupt saved state must never lock the owner out.
- **ETA** per phase is the median of the last 10 wakes of the same kind (`history.json`); defaults when there is none. Durations of `attach`, of fallbacks and of skipped phases are not recorded.
- **Routing**: `/__devbox/*` and everything on the SSH host are answered by the gateway. Otherwise: a page load (`GET` with `Accept: text/html`) while the target is not ready gets the boot screen with status 200, and requests a wake only with a valid wake cookie; any other request while not ready gets 503 with the status as JSON and **never wakes the VM**; else proxy. "Ready" during a wake means the target's own phase is done, so the editor's assets flow while the boot screen still shows the sync.
- **Proxy**: `httputil.ReverseProxy`, a keep-alive pool to the VM, `FlushInterval: -1` (server-sent events must not be buffered), pooled 32 KiB buffers, WebSockets through the standard library's hijack. No logging on the hot path.
- **Idle**: `sleep ⇐ min(gatewayIdle, hubIdle) ≥ sleep.idle ∧ uptime ≥ sleep.min_up ∧ mode ≠ off`. `hubIdle` is relative seconds from the hub, never a wall-clock time from the VM: the guest clock is stale right after a restore. An unreachable hub counts as infinitely idle. Requests an open tab makes by itself are not activity (`/healthz`, `/devbox/*`, the stream endpoints, `/sw.js`, `/manifest*`). Client-to-server bytes are counted per minute against `activity_bytes_per_min`.
- **Sleep** is a stateful stop with a 120 s timeout, falling back to a clean stop. It closes every proxied connection, including the app's event streams, so an open app learns at once.
- **Config** is polled every 2 s (size, mtime, mode; polling behaves the same on every bind mount). A change is applied without dropping connections. An invalid edit never replaces a config that works. No config at all is *unconfigured mode*: the container must start and stay healthy before `devbox up` has run, so that it can be deployed first.
- **Incus client**: REST over the unix socket. It checks every request against an allowlist before sending (`GET` instance, `GET`/`PUT` state, `GET` operations) and refuses anything else, because the socket is root on the host. Error messages never contain the socket path.
- **Shutdown** (a redeploy): stop accepting, give requests 10 s, close WebSockets with status 1001 so clients reconnect. A redeploy never stops or wakes the VM.
- **Auth**: the wake cookie is `<expiry>.<HMAC-SHA256(cookie_secret, expiry)>`. One password verification at a time, because each takes 64 MiB; that memory is released at once (`debug.FreeOSMemory`), or the process would hold it for minutes. State-changing endpoints take only JSON, which another site cannot send without a preflight. `next` after login is a same-origin path; `//host` and `/\host` become `/`. The client address for rate limits is `CF-Connecting-IP`, else the first `X-Forwarded-For`, else the peer.
- **Health** is computed from state and never touches the VM. Its strings are an interface.

### The gateway's SSH server (`internal/gateway/ssh*.go`, `internal/wsconn`, `cmd/devbox-ssh`)

- The gateway **terminates** SSH (`golang.org/x/crypto/ssh`) on the WebSocket of `hosts.ssh` and on the TCP listener, authenticates the client against `ssh/authorized_keys` in its state directory, and relays over a second SSH connection to the VM. It is never a byte splice: only an authenticated connection may wake or reach the VM.
- **Keys** in the state directory: `host_ed25519_key` (what clients pin), `upstream_ed25519_key` (what the VM accepts, with `from="<bridge address>"`), `authorized_keys`, `keys-used.json`. They fail closed: a key line with options is refused; an `authorized_keys` writable by others lets nobody in; a private key readable by others is made 0600 or the server stays off. The file is reloaded on change, sessions of a removed key are closed, and a key that is not in force is looked up once more before it is refused, so a computer paired a moment ago logs in at once.
- **Limits**: public key only, SHA-2 signatures, 6 attempts, 30 s to authenticate, 10 connections a minute per address that do not log in, 128 logging in at once. The user name must be the VM's user.
- **Relay**: channels and requests are forwarded generically in both directions, so forwards, agent forwarding, sftp and VS Code Remote-SSH work without the gateway knowing them. `x11-req` is refused; `keepalive@openssh.com` is answered locally; the VM's `hostkeys-00@openssh.com` is not passed on, since the client pins the gateway's key.
- **Before the VM is ready**, channels are accepted and their requests answered with success and queued: a client that waits for each answer before the next request would otherwise never ask for its shell. When the upstream exists they are replayed in order; a rejection then closes the channel with the VM's reason on stderr and status 255.
- **The wake in the terminal** (`sshux.go`) is a pure function of the wake's state, golden-tested byte for byte. It uses only `\r` and erase-to-end-of-line, never moves the cursor up, and so is right at any width. Non-interactive sessions get two lines on stderr and nothing on stdout. An awake VM adds zero bytes.
- **Wire format**: one byte stream in binary WebSocket messages at path `/`, pings every 20 s. It is what Cloudflare Tunnel's SSH ingress speaks. `internal/wsconn` is the framing for both sides (1 MiB per frame read, 32 KiB written), and is fuzzed.
- **Pairing** (`POST /__devbox/ssh/pair`) takes the app password, checked against the host's copy of its hash (`app_password_hash` in the host secrets), with the login's rate limits. It never wakes the VM.
- **`setup.sh`** is POSIX `sh`, `shellcheck`-clean, and runs on other people's computers under whatever `/bin/sh` they have; CI runs it under dash, bash and macOS's sh. The files it writes are an interface that moi uses too. The gateway serves it with its `DEFAULT_…` lines filled in (`setup.gen.sh`, generated by `scripts/gen.sh`).

### Hub (`internal/hub`, `internal/tmux`, `internal/relay`, `internal/hooks`)

- **Units**: `devbox-tmux.service` owns the tmux server, so sessions never live in the hub's cgroup; `devbox-hub.service` has `KillMode=process`. Restarting the hub never kills an agent. The updater is its own unit so that it can restart the hub.
- **tmux** runs on a socket of its own (`-L devbox`). The hub keeps one control-mode client attached to the session `main` (never listed) and reconciles on its notifications and on a 5 s tick. tmux reports output only for the session a control client is attached to, so activity of the others is read from `#{window_activity}`.
- **A session** is a tmux session tagged `@devbox_id`, plus a row in SQLite (`hub.db`, WAL). Sessions are matched by the tag first, so one renamed in tmux keeps its record. An unknown tmux session is adopted. The pane runs `bash -ic '<agent>; …; exec bash -i'`: the owner's interactive environment, and a shell that stays when the agent exits.
- **States**: `starting, working, needs_input, idle, exited, error, gone, ended`. Events move them: `SessionStart → idle`, `UserPromptSubmit`/`PreToolUse`/`PostToolUse → working`, `PermissionRequest → needs_input`, `Stop → idle`, `Error → error`, `SessionEnd → exited | ended`.
- **Reconciliation covers what hooks miss**: the agent has exited when the pane's wrapper bash has had no child process for 8 s (`pane_current_command` is unreliable: script-based agents show their interpreter); a hooked agent `working` with no output and no event for 45 s is `idle` (a missed Stop, a crash); a shell is `working` while it printed in the last 6 s; `starting` lasts at most 20 s.
- **An event finds its session** by, in order: `DEVBOX_SESSION`, the session owning `TMUX_PANE`, the agent's own session id, else a new `external` session (notifications only).
- **Input**: text is sent with `send-keys -l`, and Enter 150 ms later, because agent interfaces treat an immediate Enter as part of a paste. A key starting with `-` is refused.
- **Idle report**: busy when a hooked agent or a shell is working, a sync runs, or the load is above 0.7 per CPU. **`needs_input` is not busy**: an agent that waits for the owner lets the VM sleep. `idleSeconds` uses the monotonic clock.
- **Wake hook** (`POST /devbox/wake`): if the gateway's clock and the VM's differ by more than 5 s, set the VM's (through a root-owned program the installer writes; the sudoers rule names it and nothing else). Then reuse a sync that finished under a minute ago or is running, or start one. A cold boot syncs by itself.
- **Listeners**: TCP for the app (`/api/*`, session cookie) and the gateway (`/devbox/*`, bearer token); a unix socket (0600, peer uid checked) for the relay, `devbox-hub agent` and `devbox context` (`/internal/*`).
- **The state stream** sends a lone change at once and coalesces changes that follow within 100 ms. Delaying the first one made the app feel late.
- **The hook relay** (`devbox-hub event <agent> <Event>`) is the first thing `main` does and lives in a package that imports almost nothing. It must stay under 5 ms (p50): no config parsing, no logging, one request on the unix socket with a 2 s timeout. It prints nothing, since some agents read a hook's stdout as a decision, and always exits 0. **No package of the hub may do work at program start**: what the server needs (the app's files and their hashes) is made on first use, or the relay pays for it on every hook.
- **Screen streaming**: tmux is the terminal emulator. A frame is `capture-pane -p -e -S -300`. Frames are produced on tmux's `%output` for a viewed session, at most 20 a second, and an unchanged capture sends nothing. A viewer with a size resizes the window when no terminal is attached, and the window goes back when the last viewer leaves.
- **Web push** (`internal/webpush`) implements RFC 8291 and RFC 8292 on the standard library, and is checked against the RFC's example. Sending never blocks the hub. A 404 or 410 removes the subscription.
- **Notifications**: `needs_input` after 5 s if still waiting on the same prompt (60 s with a terminal attached); `Stop` after a turn of at least `finishedNotifyAfterSec`; `Error` at once; never for a session whose screen is being viewed; at most one per session and kind in 15 s.
- **Adapters** (`internal/hub/adapters`) hold everything specific to an agent: how to start and resume it, and which keys answer its prompt. `KindChat` exists for an assistant that talks over an API instead of a terminal; the app has its tab and nothing implements it yet.

### Sync (`crates/devbox-sync`)

The guarantee is in `docs/sync.md`: after a sync a repository is updated with everything kept, or byte-identical to before. What makes it true:

- Before touching a dirty tree, the uncommitted state is saved as two trees (the index, and every non-ignored file through a copy of the index). **This, not the stash, is what a repository is restored from.** `git stash` does not record every state: a file added to the index and then deleted comes back. So a stash that differs from what was saved is not used, and the repository is skipped.
- A safety ref `refs/devbox-sync/backup-<unix>` points at the stash commit for 30 days.
- On any failure: abort the rebase, `reset --hard` to the old HEAD, `clean -fd` (it removes only what a failed apply created, since every untracked file was saved and ignored files are not cleaned), then `read-tree` the saved trees.
- It runs the `git` binary through `System` (the owner's hooks and credential helpers apply), with `GIT_TERMINAL_PROMPT=0`, `BatchMode=yes` and `LC_ALL=C`. GitHub is asked with `curl`, the token on standard input (`--config -`), never on a command line. A clone over HTTPS carries the token in that one git's environment.
- One `git for-each-ref` per repository answers what the common case needs.
- The property test (`tests/rust/tests/sync_property.rs`) is the real specification; more cases with `PROPTEST_CASES`.

### Context (`crates/devbox-context`)

- **Deterministic**: absolute dates only, fixed orderings, a file written only when its content differs; `README.md` only when another file changed. Unchanged facts give byte-identical output, which the golden test holds.
- **Redaction** runs over every file as a whole before it is written, and over the AI's answer. What the AI is given is the redacted files. Shell history keeps command heads only.
- `git log` reads `--branches --remotes` only, so stashes and `refs/devbox-sync` never count as history.
- **Commits** take only the context path. A push happens only when every unpushed commit is a `context: auto-update`; the owner's own unpushed commits are never pushed for them.
- The summary runs the owner's `claude -p` at most once in 20 h, and only when the facts changed.

### Setup (`crates/devbox-core/src/setup`, `crates/devbox-cli`)

- Every command is a library function that returns a report; `render::human` and `render::json` format it; the binary only parses, prompts, renders and exits. Passwords arrive in `UpOptions`, agreement through `Confirm`. With config and secrets in place, `up` needs no input, which is how moi runs it during a restore.
- `up` is plan, confirm, apply: idempotent steps that detect, say, change and verify. Whatever a step replaces is copied to `/var/lib/devbox/backup/<timestamp>/` with a manifest, which `down` replays. `down` after `up` must restore every byte, tested on an anonymized real host (`tests/fixtures/hosts/adoption`).
- Incus is spoken over REST on its socket through `System::connect_unix`, with exec and file push through the API. There is no `incus` command dependency.
- The firewall goes through `firewall::Manager`; with `/etc/moi/moi.toml` present the `moi` manager edits moi's rules file and has moi apply it, and never touches the chains itself.
- The VM bundle (`crates/devbox-core/vm/`) is embedded in the CLI and run in the VM as root, with `as_user` for what belongs to the user. Files root downloads into its own temporary directory are not readable by the user: unpack by piping them in (`as_user tar -xzf - <file`).
- `--binaries`, `--release`, or neither: without either the VM keeps the build it has, and a new VM gets the newest release that is neither a draft nor a pre-release, found in the list of releases, because GitHub's "latest" may be an `ssh-v…` release.

### Updates (`internal/update`, `scripts/deploy-hub.sh`, `.github/workflows/deploy-hub.yml`)

- After CI passes on `main`, `deploy-hub.sh changed <last deployed> <this>` decides whether what runs in the VM changed. It compares with the last deployment, not the previous commit, so a push of several commits or a skipped deployment loses nothing. **Its path list must name every package the hub and the CLI are built from.**
- The build is a workflow artifact `vm-<sha>` (30 days) with an attestation, never a Release. A GitHub Deployment in `agents-hub` carries `{run_id, artifact, version}`.
- The updater: a version that is not a plain commit name is refused (it becomes a directory name); checksums always, `gh attestation verify` when `gh` is there; `devbox-hub selftest` of the new build against this machine's config; switch `current` in one rename; restart; the hub must answer with the new version within 30 s or `current` goes back. A failed deployment is still the latest, and is tried again.
- With `wake_to_deploy`, the gateway wakes the VM once per deployment, so a build that cannot be installed does not keep the VM awake.

### Library crates and moi

`docs/embedding.md` is the contract. The `compat` stage holds it: the crates build with moi's `rust-version` (1.88; the CLI and the tests may use the pinned newer toolchain), `tests/compat/moi-consumer` drives them through a copy of moi's `host::Host` signature and compares with devbox's own goldens, `cargo deny` runs moi's policy next to moi's dependencies, `scripts/check-compat-deps.py` refuses an async runtime, an HTTP crate, a TLS stack or a second version of a dependency shared with moi, and `cargo publish --dry-run` runs. `System`'s methods map one to one onto moi's `Host`; do not add one that moi's does not have. A clippy `disallowed-methods` list keeps `std::fs`, `std::process`, `std::net` and `std::env` out of the library crates.


## Infrastructure and delivery

- **The gateway** is a Docker image (`deploy/gateway/`), published to GHCR with each release and deployed with Docker Compose (on the owner's server, through Dokploy). It starts healthy with no configuration (*unconfigured mode*), so it can be deployed before `devbox up` runs, and a redeploy never stops or wakes the VM.
- **The VM bundle** (`crates/devbox-core/vm/`: installer, systemd units, cloud-init, defaults) is embedded in the CLI and run in the VM as root by `devbox up`.
- **Releases.** Releases run in the shared pipeline, from the `[[release]]` channels of `tests/ci.toml`. A `v*` tag runs: hygiene with the personal-identifier denylist and a full-history secret scan, static binaries for amd64 and arm64, the VM archive, `install.sh`, the SSH client, checksums, build provenance attestations, the gateway image, and (for a final tag) `devbox-cli` on crates.io. `ssh-v*` tags release the SSH client on its own, never as the latest release; `crates-v*` tags publish the library crates. CLAUDE.md §7 has the procedure.
- **Hub deployments** are not releases: after CI passes on `main`, `deploy-hub.yml` builds the hub and the CLI if anything they are built from changed since the last deployment, keeps the build as an attested workflow artifact, and creates a GitHub Deployment in `agents-hub`; the updater in the VM installs it and rolls back if the new hub doesn't answer within 30 seconds.
- **`install.sh`** installs the `devbox` command on a host from a release; it is served at a stable address by the owner's `get` worker.

## Testing and CI

Everything is tested against faithful fakes: all OS access (Incus, Docker, systemd, firewalls, Traefik files, `/etc`) goes through an interface with a real and a fake implementation (Go `internal/sys`, Rust `devbox_core::system::System`), so no test touches the machine it runs on. [tests/README.md](tests/README.md) describes the layout.

| Layer | Where | What it proves |
|---|---|---|
| Go | `tests/go/` | The gateway (state machine, routing, proxy, idle, auth, its SSH server against real OpenSSH), the hub (sessions in real tmux, events, push, screen streaming), the updater, the relay's latency, the scripts |
| Rust | `tests/rust/tests/` | Setup and `down` (byte-for-byte restore on an anonymized real host), sync (a property test is the specification), context (golden output), config, contracts |
| Compatibility | `tests/compat/` | The library crates through moi's `Host` signature, with moi's Rust version, dependency policy and goldens |
| Web | `tests/web/` | The two apps' logic and rendering, the contracts, the opencode plugin with opencode's event shapes |
| End to end | `tests/e2e/` | The boot screen and the app in Chromium and WebKit, with visual baselines that fix the look |
| Budgets | `budgets.toml`, `tests/perf/` | Latency, memory and size budgets, measured in CI |
| Fuzz | nightly | Everything devbox parses from outside itself |
| Real VM | nightly | A real Incus VM on a runner with KVM: `devbox up`, a stateful sleep, a wake over HTTP, `devbox down` |

**CI** is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)). Each stage in `tests/ci.toml` runs one stage of `scripts/ci.sh`, so CI is what a developer runs: `static`, `go`, `rust`, `compat`, `ssh-client` (on macOS), `web`, `e2e`, `build` (amd64 and arm64 on their own runners, binaries checked static), `budgets`, and nightly `fuzz` and `real-vm`. Every test file must be covered by a stage; a stage that passes on its retry is reported as flaky; `ci / required` gates merges into `main`, which takes squash-merged pull requests only.

## What would come next

Nothing here is built; it is where the design leaves room.

- **Several VMs on a server**: instance names are configurable everywhere; missing is a gateway that fronts several, with a host name per VM.
- **A local assistant in the app**: the tab and the `chat` session kind exist; the hub would talk to a model the owner hosts over an API.
- **Errors from Codex**, when it gets a hook for them.
- **Gateway deploys on GitHub**: a workflow that follows Dokploy's API could report them.
- **Another hypervisor** needs the same five things of it: start, stateful stop, state, exec, files.
