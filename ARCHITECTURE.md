# devbox: architecture

devbox turns one Linux server with Incus into a personal development machine that is always reachable and costs almost nothing while it is not used: a VM that sleeps with its memory saved to disk and wakes when its owner arrives, from a browser, from `ssh` on a Mac, or from the Rex app on an iPhone. Two constraints shaped every decision: **never lose work** (a sleep, a sync or an update must never discard anything), and **one small home server** (no second machine, no hosted service, nothing that runs all the time unless it must).

This document is how every part works and why: the invariants and the reasons that one function does not show. The rules for changing the code are in [CLAUDE.md](CLAUDE.md), setup and every developer command in [docs/development.md](docs/development.md), and what devbox does for its user in [README.md](README.md) and [docs/](docs/).

## Contents

- [Why it is built this way](#why-it-is-built-this-way)
- [The system at a glance](#the-system-at-a-glance)
- [Gateway](#gateway): state, wake, routing, idle sleep, notifications, config, Incus, auth, health
- [The gateway's SSH server](#the-gateways-ssh-server)
- [In the VM](#in-the-vm): installer, root helpers, `busy`, `wake`, `maintain`, `alerts`, Rex actions
- [Sync](#sync) and [Context](#context)
- [Setup](#setup): `up`, `down`, adoption, v1 migration, `doctor`, running as root without `sudo`
- [Automatic updates](#automatic-updates)
- [Library crates and moi](#library-crates-and-moi)
- [The terminal](#the-terminal): colour, spinners, progress bars, time left, and why plain output never changes
- [Releases](#releases)
- [Outside programs, as measured](#outside-programs-as-measured): Rex, Incus, ntfy
- [Testing and CI](#testing-and-ci)
- [Limits](#limits)
- [Glossary](#glossary)

## Why it is built this way

devbox v1 built its own agent system (a hub service, a phone web app, web push, a relay for agent hooks, tmux handling, self-update) and deployed its gateway separately as a Dokploy app, with versioned, code-generated contracts so that each piece could ship on its own. v2 keeps the parts that are devbox's job (the VM, sleep and wake, sync, context, setup) and drops the rest:

- **Rex instead of an agent system of our own.** Rex (superlogical.com/rex) is a terminal with a Linux server and an iOS app: persistent sessions, program status from agents, a command palette. It does on the phone what v1's hub and app did, better. *Chose Rex over keeping the hub because it removes a service, a web app and a protocol to maintain; the cost is depending on a closed-source 1.x app whose behaviour has to be measured rather than read (§ Outside programs).*
- **The gateway is a host systemd service installed by `devbox up`.** Nothing is deployed separately, so the gateway and the CLI always ship together and three hand-written shapes replace the versioned contracts. *Chose a host service over a container because it needs the Incus socket and a public TCP port, and a container added a deploy pipeline and a WebSocket transport for SSH; the cost is that `devbox up` has to write a systemd unit and a firewall rule itself.*
- **Plain SSH from anywhere.** The Rex app speaks SSH with public keys and nothing else: no proxy command, no tunnel client. So the gateway terminates SSH on a raw TCP port (2222, forwarded from 22 by the router) behind a DNS-only record. *Chose an internet-facing SSH server over a tunnel because the phone app cannot use one; the cost is the hardening in § The gateway's SSH server. The server itself keeps a separate rescue path (moi's Cloudflare tunnel to the host), independent of the gateway.*
- **Sleep is an Incus stateful stop, not a pause.** A paused VM keeps its memory; a stopped one frees it for the host's other services, at the price of a ~10 s restore (§ Outside programs). Running programs survive either way.
- **Busy means a program in the foreground of a terminal**, not network traffic. A connected phone with nothing running must let the VM sleep; a running agent must keep it awake even while it waits for an answer.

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
                                     gateway ─▶ ntfy: wake notifications
```

| Program | Runs on | Language | Job |
|---|---|---|---|
| `devbox-gateway` | host, systemd service | Go + embedded boot screen (Preact) | The only way into the VM from outside |
| `devbox` | host and VM | Rust | Host: `up`, `down`, `status`, `doctor`, `ssh keys`, `ntfy`, `update`. VM: `sync`, `context`, `busy`, `wake`, `maintain`, `alerts` |

There are two programs and no deploy pipeline: `devbox up` installs both, on the host and in the VM. The only long-running devbox process in the VM is the alerts watcher. **Why two languages:** the network service is Go (a production reverse proxy and SSH in the standard library and `x/crypto`, small static binaries); everything that sets a machine up is Rust, so that moi can embed it as a library.

**Tech stack:** Go (standard library, `golang.org/x/crypto`, `BurntSushi/toml`); Rust stable, edition 2024 (`clap`, `serde`, `toml`, `thiserror`, `argon2`; no HTTP, TLS or git library, and no async runtime); the boot screen in TypeScript with Preact and Vite; Incus 6.0 over its REST socket; Rex 1.0.x; ntfy; Traefik's file provider. Every dependency and its reason is in CLAUDE.md § 6.

**Between them** only three shapes cross Go and Rust: `gateway.toml`, `devbox busy --json` and `devbox wake --json`. Each side has hand-written types; golden fixtures in `tests/fixtures/` that both test suites parse hold them to the same shape. There is no code generation. `gateway.toml` is held by `tests/fixtures/config/gateway.*` (with `host-secrets.*` and `ntfy.*`, the other files the gateway reads; the Go tests write their goldens), the two outputs by `tests/fixtures/contracts/`, which the Rust tests hold `devbox` to and the gateway's tests feed it through the fake VM's stand-ins (`tests/fakes/vmcmd`). `devbox up` writes `gateway.toml` from the host config, `devbox.toml`, which only Rust reads.

## Gateway

`cmd/devbox-gateway`, `internal/gateway`, `internal/incus`. The gateway talks to the VM in two ways only: the Incus REST API (start, stop, state) and SSH as the owner's user in the VM, with its own key. It must be that user because Rex runs a personal server per user, so the relay has to log in as the user whose sessions it reaches. That SSH both relays owner connections and runs `devbox busy|wake|maintain --json`.

- **State**: `vm ∈ {unknown, stopped, running, error}`, `phase ∈ {idle, waking, stopping}`. One wake or stop at a time. A wake asked for during a stop waits, then starts; a stop asked for during a wake is dropped. A wake lets go in the same step that publishes `idle`, so a sleep asked for by whoever read `idle` is never dropped. The proxy reads an atomically swapped snapshot and takes no lock.
- **A start always says whether it is stateful.** Incus restores saved memory only when asked, and a start that does not ask throws the saved memory away. A restore that fails is retried once as a cold boot: corrupt saved state must never lock the owner out.
- **Wake phases**: [`maintenance`, only for a wake that came during the maintenance before a sleep: it waits for it] → `start` (Incus) → `rex` (`rex server status` in the VM; skipped after a minute) → `code` (code-server `/healthz`) → `sync` (`devbox wake --json --now <host time>`: clock fix, then sync; after `wake.sync_wait` the wake goes on and the sync is never interrupted; skipped for a VM that was running). `rex` comes before `code` because the Rex app and the wake notification's clear wait for nothing else. Each kind of connection is released as soon as its own phase is done: pty sessions and forwards when sshd answers, sessions without a pty (the Rex app's exec channels) when `rex` is done, all at that one moment, browser requests after `code`.
- **ETA** per phase is the median of the last 10 wakes of the same kind (`history.json`), with defaults when there are none (start: 10 s for a restore, 11.5 s for a cold boot, the measured times in § Outside programs). Durations of `attach`, of fallbacks, of skipped phases and of waiting for maintenance are not recorded.
- **HTTP routing**: `/__devbox/*` is the gateway's own. A page load (`GET` with `Accept: text/html`) while code-server is not ready gets the boot screen with status 200, and starts a wake only with a valid wake cookie; any other request gets 503 with the status as JSON and **never wakes the VM**. Otherwise proxy: `httputil.ReverseProxy`, a keep-alive pool, `FlushInterval: -1` so server-sent events stream, WebSockets through hijack, nothing logged on the hot path.
- **Idle sleep**: `sleep ⇐ idle_for ≥ sleep.idle ∧ uptime ≥ sleep.min_up ∧ mode ≠ off`, where `idle_for` is the shorter of the gateway's and the VM's. The gateway's activity is code-server traffic above `activity_bytes_per_min` (requests an open tab makes by itself do not count), any input on an SSH session with a pty, and the bytes of forwarded ports. Logging in, and every byte of a session without a pty (the Rex app), are not activity. The VM's is `devbox busy --json`, asked at most every minute while it runs over the gateway's SSH: its `idle_secs` is turned into a moment on the gateway's clock, never the VM's, which is stale after a restore. A VM that does not answer counts as idle. `/__devbox/status` shows both (`vmIdleMs`, `vmBusy`).
- **No re-wake guard.** The Rex app closes its connection within about 10 s of being backgrounded and never reconnects in the background (§ Outside programs), so a Rex connection always means the owner just opened the app, and it may always wake the VM.
- **Sleep** is a stateful stop with a 120 s timeout, falling back to a clean stop (the next wake is then a cold boot). It closes every relayed connection. An idle sleep first runs `devbox maintain --json` in the VM (phase `maintaining`; it does nothing unless due; § Automatic updates); a wake asked for meanwhile waits for it, never interrupts it, and calls the sleep off. A sleep asked for (`POST /__devbox/sleep`) does not maintain. The last maintenance's failure or rollback, and a VM up for 7 days (maintenance never ran), are health problems. A maintenance that ran is pushed to `monitor.updates_url` (the Kuma push monitor `devbox update` reports to): up, or down with what was put back or why it failed; the URL holds the monitor's token and is kept out of the log.
- **Wake notification** (`ntfy.go`): the Rex app cannot show the boot screen, so the gateway tells the phone. With `/etc/devbox/ntfy.toml` and `ntfy.wake = "rex"`, the first exec without a pty on a connection waiting for a wake (the Rex app) sends one push, "Waking devbox / Ready in ~N s" (the ETA of the phases up to `rex`), sequence id `devbox-wake-<wake id>`; when `rex` is done, ntfy's clear for it and then "devbox is ready / Woke in N s" with its own sequence id `devbox-ready-<wake id>`, sent in that order. *Chose a second message over replacing the first because ntfy for iOS does not replace a message with the same sequence id (§ Outside programs); the cost is a clear request that some clients ignore.* A wake that fails before that pushes "devbox didn't wake" with the reason; one that fails after it does not (the Rex app works). `all` announces every wake, `off` none. Pushes are text only, with no images. Sent by `net/http` in the background with a 15 s timeout; a failure is logged with the topic redacted and delays nothing.
- **Config**: `gateway.toml`, `secrets.toml` and the optional `ntfy.toml` in `/etc/devbox`, the last two refused when others can read them, polled every 2 s. A change applies without dropping connections; an invalid edit never replaces a config that works; no config is *unconfigured mode*, healthy and saying so.
- **Incus client**: REST over the unix socket, every request checked against an allowlist (`GET` instance, `GET`/`PUT` state, `GET` operations) before it is sent, because the socket is root on the host. Error messages never contain the socket path.
- **Auth**: the wake cookie is `<expiry>.<HMAC-SHA256(cookie_secret, expiry)>`. One password verification at a time (each takes 64 MiB, released at once). State-changing endpoints take only JSON. The client address for rate limits is `CF-Connecting-IP`, else the first `X-Forwarded-For`, else the peer.
- **Health** is computed from state and never touches the VM; asleep is healthy. Its strings are an interface (Uptime Kuma matches on them).
- **Runs as** (installed by `up`): `devbox-gateway.service` (`crates/devbox-core/host/`), user `devbox-gateway` with the supplementary group `incus-admin` (the socket is `root:incus-admin 0660`, so no root), no capabilities, `ProtectSystem=strict`, `NoNewPrivileges`, a system-call filter, `ReadWritePaths=/var/lib/devbox/gateway`. The binary is `/usr/local/lib/devbox/current/devbox-gateway`, so that `devbox update` can switch releases.
- **Brings the release at a wake** (`wake.go`): when `vm.devbox` names a release's `devbox` on the host, a wake (not an attach) first checks over SSH that the VM has `~/.local/lib/devbox/releases/<tag>/devbox`; if not, it streams the binary in over that SSH connection (`cat` into a temporary file, `chmod`, `mv`), and points `current` at it, before the sync. This is how a VM asleep during `devbox update` gets the new release without being woken for it. A failure is logged and the wake goes on.
- **Commands in the VM** (`vm.go`): one SSH connection per command, as `user` with the upstream key and the pinned host key, the same dial as the relay. `.local/bin/devbox busy|wake|maintain --json` (a command over SSH starts in the home directory, without `~/.local/bin` on its path) and `rex server status`.

## The gateway's SSH server

`internal/gateway/ssh*.go`. The gateway **terminates** SSH, authenticates the key, and relays over a second SSH connection to the VM. It is never a byte splice: only an authenticated connection may wake or reach the VM.

- **Keys**: in the state directory, the gateway's host key (what clients pin), the upstream key (what the VM accepts, with `from="<bridge address>"`) and `keys-used.json`; the keys it lets in in `/etc/devbox/authorized_keys` (root's, 0640, the gateway's group may read), written by `devbox ssh keys`, which refuses a pasted fingerprint, and only read by the gateway. They fail closed: a key line with options is refused, an `authorized_keys` that others may write or that belongs to another user lets nobody in, a missing one too, a private key readable by others is made 0600 or the server stays off.
- **Pairing the phone** (`pair.go`, `devbox ssh keys pair`): the CLI, as root, makes a 192-bit token and writes `/etc/devbox/pair.json` (its SHA-256, the key's name, an expiry ten minutes on; root's, the gateway's group may read), then shows `https://<code host>/__devbox/pair/<token>` and its QR code and waits. The gateway serves that path on any host, through Traefik and TLS as the editor: a small page where the phone pastes Rex's public key. It accepts one key line that its SSH server would (ed25519, ECDSA, RSA of at least 3072 bits, no options, no fingerprint) and writes it to `pair-received.json` in its state directory (0600), which spends the token; the CLI adds it as `devbox ssh keys add` does and removes both files. *The gateway still never writes `authorized_keys`: only root does, so a flaw in the page can at most hand the CLI a key while it waits.* A wrong, spent or expired token, and no pairing at all, get the same answer. Six tries a minute per address and a lockout after 50 failures in an hour (the login's limiter, a separate instance); every opening, refusal and key is logged with the address, never the token. The page sends `Referrer-Policy: same-origin` (not `no-referrer`, under which a browser posts the form with `Origin: null`, which the cross-site check refuses), `no-store` and a CSP that allows only its own form.
- **`devbox ssh connect`** prints one `sh` block for a computer (`ssh::connect_block`, a pure function): it pins the gateway's host key in `~/.ssh/known_hosts_<name>` for `host` or `[host]:port`, and puts a `Host <name>` block between `# >>> devbox <name>` / `# <<< devbox <name>` at the top of `~/.ssh/config`, ending with `Match all` so that the lines that were at the top keep applying to every host. Run again it changes nothing; the file is copied to `config.before-devbox` before devbox first changes it. The port is 22, what the router forwards; `--port` for another.
- **Relay**: channels and requests are forwarded generically (session channels with pty, exec, shell and subsystem; `direct-tcpip`; `direct-streamlocal@openssh.com`; the global requests that can pass), so `exec`, shells, sftp and forwards work without the gateway knowing them. Several channels per connection.
- **Before the VM is ready**, channels are confirmed at once and their requests queued, then replayed in order, so the client's connect timeout covers only the handshake with the gateway, not the wake (`ssh.wake_timeout`, default 180 s). **The Rex app depends on exactly this**: one connection, two non-pty `exec` channels running `rex __internal dial-stdio` (§ Outside programs). A session without a pty gets no byte the VM did not send, on stdout or stderr, whatever happens: a failed wake ends it with exit status 255 and nothing else. **Every held session without a pty is released at one shared ready moment**, when the wake's `rex` phase ends (`Gateway.rexHold`, closed by the wake). *Chose one shared moment over a delay per channel because the app opens several channels in a row and retries a slow one, so a delay per channel restarted the wait with every retry and never connected.* One opened after that moment does not wait.
- **The wake in a pty** (`sshux.go`) is a pure function of the wake's state, golden-tested byte for byte, using only `\r` and erase-to-end-of-line so it is right at any width. An awake VM adds zero bytes.
- **Hardening** (`sshguard.go`): it faces the internet on `:2222`. Public key only, modern algorithms, a banner that names nothing. Before login: 10 s for the key exchange, then 20 s between attempts (`AuthLogCallback` moves the deadline), 6 attempts; per address 10 connections a minute and 4 logging in at once, 128 logging in in all; 5 failed connections in 10 minutes ban the address for 15 minutes; a login forgives the address. At most 32 logged-in connections. Failures and bans are logged, counted for 24 h in `/__devbox/status` (`ssh`) and shown by `devbox status`. `FuzzSSHBeforeLogin` gives the server arbitrary bytes before login. Logging in is not activity; typing in a pty session and the bytes of a forward are.
- **Checked against the real programs** (`tests/container`): the host's OpenSSH client through the gateway to OpenSSH's sshd in a container, and the real Rex client through `rex __internal dial-stdio` relayed by the gateway, across wakes that unpause the container.

## In the VM

`crates/devbox-core/vm/`, `crates/devbox-cli`.

- **Installed by `devbox up`** (`vm/install.sh`, run as root through Incus): code-server, the agents, the `devbox` binary, `devbox-context.timer`, Rex from its own apt repository and `rex server install` as the owner (the personal server, socket-activated, sessions persist; not the shared or login server), devbox's Rex actions in `~/.config/rex/devbox.lua` loaded from `init.lua`, `devbox-alerts.service` with the ntfy settings (`~/.config/devbox/ntfy.toml`, 0600) when `up` brings them, the dotfiles, and the gateway's key in the owner's `authorized_keys`. The system's `apt-daily` timers are turned off so that only `devbox maintain` upgrades, and which were on is written to `/var/lib/devbox/apt-timers` for `down`.
- **Root in the VM** goes through two programs the owner's user may run with `sudo` and no password, each checking its arguments: `devbox-set-clock <unix seconds>`, and `devbox-root` with five fixed verbs (`upgrade`, `code-server-fetch|install <version> <arch>`, `code-server-restart`, `rex-install <version>`). Nothing else of root is given to the user's processes, whatever an agent runs.
- **`devbox busy --json`**: every process's `/proc/<pid>/stat`; for each pseudo-terminal (major 136–143), the process at the head of its foreground group (`tpgid`). Busy if that is not a shell (`idle.shells`) and not ignored (`idle.ignore`: pagers, monitors); agents count even while they wait for an answer. Also busy: a program of `idle.always_busy` anywhere, a one-minute load above `idle.load` percent of the CPUs. `idle_secs` is counted from the last busy observation by `/proc/uptime`, never the wall clock. About 9 ms on 400 processes (budget 20 ms). Rex terminals are real ptys under `rex server run`, so it needs no client and no Rex API; the Rex app's own channels have no terminal and never count.
- **`devbox wake --json`**: sets the clock to the host's time (`--now`) through `devbox-set-clock` when it is off by more than 2 s, then runs a sync, or, when one runs already (the lock `sync.lock` holds a live process id), waits for it and reports its results from `last-sync.json`. One JSON line per step, then a `result` line.
- **`devbox maintain`**: at most once per `maintain.every` (from `maintain.json`) unless `--force`. `devbox-root upgrade` (apt, which covers Rex), code-server's latest release from GitHub when newer (the installed `.deb` is fetched first, to go back to), `npm update` for npm-installed agents; then whatever changed is restarted and checked (code-server `/healthz`, `rex server status`, 30 s each) and put back to its previous version if it fails. The report is kept in `maintain.json`.
- **`devbox alerts`**: `devbox-alerts.service` follows `rex events --all --json` and pushes through ntfy when a program status becomes `blocked`, when one that was `working` for at least `alerts.min_work` becomes `done` or `error`, and for a terminal's desktop notification; one push per change, at most one per record per `alerts.cooldown`. Each push names the session's label and the terminal's directory. Rex documents the event envelopes but not the fields of a status record: the watcher reads the Program Status Protocol's keys, decoded or in base64 (§ Limits). A follow that ends is opened again after a pause that doubles up to a minute. The VM never sleeps while an agent runs, so the watcher is always running when an alert matters, and it needs nothing on the host.
- **Pushes** (`devbox_core::ntfy`): one `curl` whose whole request (URL with the topic, the token, the body) is a curl config on standard input, so no secret is on a command line; non-ASCII titles are RFC 2047 encoded. `clear` takes back a sequence id's notification.
- **Rex actions** (`vm/rex/devbox.lua`): *New agent in repo…* (pick a repository from `devbox sync --list`, then an agent; a new window in that repository types the agent's name into its shell), *Sync now*, *Devbox status* (`devbox status` in the VM: versions, last sync, last maintenance, what keeps it awake). The owner's own Lua from the dotfiles (`[rex] actions`) loads after it. Pushes carry no click action: Rex documents no deep link.

## Sync

`crates/devbox-sync`, from v1. The guarantee is in `docs/sync.md`: after a sync a repository is updated with everything kept, or byte-identical to before.

- Before touching a dirty tree, the uncommitted state is saved as two trees (the index, and every non-ignored file through a copy of the index). **This, not the stash, is what a repository is restored from**: `git stash` does not record every state. A stash that differs from what was saved is not used, and the repository is skipped.
- A safety ref `refs/devbox-sync/backup-<unix>` points at the stash commit for 30 days.
- On any failure: abort the rebase, `reset --hard` to the old HEAD, `clean -fd`, then `read-tree` the saved trees.
- It runs `git` through `System` with `GIT_TERMINAL_PROMPT=0`, `BatchMode=yes` and `LC_ALL=C`. GitHub is asked with `curl`, the token on standard input, never on a command line.
- The property test (`tests/rust/tests/sync_property.rs`) is the real specification.

## Context

`crates/devbox-context`, from v1 without the hub's inputs. Deterministic (absolute dates, fixed orderings, a file written only when its content differs); redaction runs over every file before it is written and over the AI's answer; `git log` reads `--branches --remotes` only; commits take only the context path, and a push happens only when every unpushed commit is a `context: auto-update`. The summary runs the owner's `claude -p` at most once in 20 h, and only when the facts changed.

## Setup

`crates/devbox-core/src/setup`, `crates/devbox-cli`.

- Every command is a library function that returns a report; the binary only parses, prompts, renders and exits. Agreement comes through `Confirm`. With config and secrets in place, `up` needs no input, which is how moi runs it.
- `up` is plan, confirm, apply: idempotent steps that detect, say, change and verify. The last step asks the gateway's health through the public path: a problem of the gateway's (config, Incus, the VM's SSH keys) fails it, while what the VM went through (a failed wake, sleep or maintenance; a long time awake) is shown and does not, so that `devbox update` never takes a good release back for it. Whatever a step replaces is copied to `/var/lib/devbox/backup/<timestamp>/` with a manifest, which `down` replays byte for byte (tested on an anonymized real host, `tests/fixtures/hosts/adoption`).
- Incus is spoken over REST on its socket through `System::connect_unix`; there is no `incus` command dependency. The firewall goes through `firewall::Manager`; under moi, the `moi` manager edits moi's rules and has moi apply them.
- `up`'s steps: preflight (root, Incus, Traefik's file and Docker network, the firewall manager, free ports, and v1's Dokploy gateway no longer running), the release (only on a host with none: `--release` or the newest final one, installed by `update::install` with `devbox update`'s download and checks, `current` switched and `/usr/local/bin/devbox` linked when absent; `--no-install` makes it a preflight stop), snapshots (only for an instance that is there, below), the gateway's user and keys, secrets, the VM with its stateful settings (`migration.stateful`, `size.state` ≥ memory + 1 GiB, a fixed `ipv4.address`, `boot.autostart=false`; changing them restarts the VM once, after asking), provisioning, dotfiles, ntfy, `devbox.toml` and `gateway.toml`, the gateway's unit and the update timer, the Traefik route, the firewall rule (TCP 2222 from anywhere, the HTTP port from Traefik's subnet only), verify.
- **What `up` cannot do** is printed for the owner: the router's forward (external 22 → host:2222; 443 for networks that block 22) and the DNS-only `devbox.<domain>` record, which a DDNS updater keeps current when the public address comes from DHCP. The host needs a public IPv4 address (no carrier-grade NAT). `doctor` checks both from outside.
- **The VM's address** is the NIC's configured `ipv4.address`, never the first IPv4 address Incus lists: a VM that runs Docker lists `docker0` too.
- **The gateway listens on Traefik's Docker network** (`172.18.0.1:8080` with Dokploy): Traefik runs in Docker and reaches the host there, and the internet does not. The network is `--traefik-network`, else the last run's, else found (`setup/traefik.rs`): the Traefik container (Dokploy's `dokploy-traefik`, else a `traefik` image, else the one mounting the routing directory), then its networks whose driver is `bridge` and whose IPAM config has a gateway, which is the host's address there. Several: the one shared with the most containers Traefik routes to (Docker labels, or the file provider's backends); a tie or none is a problem that says what to pass or do. Under Docker Swarm, Dokploy's `dokploy-network` is an overlay, where the host has no address, so it is never chosen. `docker network inspect` gives the subnet and address; the firewall rule allows the HTTP port from that subnet only.
- **Snapshots of an existing VM.** When `up` will change an instance that was there before it (settings, provisioning, dotfiles, a restart, its snapshot schedule), its first change is `devbox-before-up-<UTC time>`, a stateless Incus snapshot, recorded in `/var/lib/devbox/pre-up-snapshot.json` (instance, name, time in ms). It is not replaced while it waits: the next `up` takes a new one only after the VM has woken since, and then deletes the old one as its last action, after Verify, so only a run that succeeded deletes it. "Woken since" is a record in the gateway's `history.json` later than the snapshot. `--no-snapshot` takes none. `down` names it with its `incus snapshot restore` command and forgets it; the snapshot itself stays the owner's. An adopted VM's `snapshots.schedule` is set to empty after the plan is agreed to (no restart; the old value is in the backup manifest, so `down` restores it), and existing snapshots are never deleted: the plan prints their count, size and the command that deletes them, and `doctor` shows count and size. `--keep-snapshot-schedule` leaves the schedule.
- **The GitHub token.** The VM gets the host's token when one is found (`GITHUB_TOKEN`, `GH_TOKEN`, `/etc/devbox/github-token`, `gh auth token`). Without one, the CLI asks on a terminal (not with `--yes` or `--dry-run`) and passes it as `UpOptions::new_github_token`; the plan stores it (mode 0600) and uses it. Unanswered, the plan and the summary say that repositories are not synced.
- **ntfy** (first `up`; later runs keep what is there): the server (`--ntfy-url`, default `https://ntfy.sh`), the topic (`--ntfy-topic`, else `devbox-` + 22 random base62 characters, because on a public server the topic name is the only secret), an optional token. Stored in `/etc/devbox/ntfy.toml` (0600), copied into the VM for `devbox alerts`. `up` prints the topic URL and a QR code, sends a test and asks whether it arrived. `devbox ntfy show|test|rotate`.
- **v1 migration**: a v1 host is converted in place by `up`. v1's gateway was a Dokploy app (container `devbox-gateway`); preflight refuses while it runs, because deleting a Dokploy app is Dokploy's job. v1's `devbox.toml` keys are dropped, its secrets and wake history kept (and given to the gateway's user). In the VM the installer disables v1's user units, moves them to `~/.local/state/devbox/v1/`, and strips only the hub's hooks from `~/.claude/settings.json` and `~/.codex/hooks.json` (with backups).
- **`doctor` from outside**: asks `api.ipify.org` for the public address, then checks that the SSH host resolves to it and that `ssh-keyscan` on port 22 there returns the gateway's host key. When the host cannot reach its own address (no hairpin NAT), the check is reported as skipped, not failed.
- **Running as root without `sudo`** (`crates/devbox-cli/src/elevate.rs`). The host commands (`up`, `down`, `update`, `status`, `doctor`, `ssh`, `ntfy`, `password`) need root; one typed by another user starts devbox again as `sudo --preserve-env=<names> -- <this binary> <the same arguments>`, and the first process only waits and passes the exit code on. sudo asks for the password at the terminal and fails at once when there is none. In the VM nothing is elevated: its commands are the owner's. Only `DEVBOX_*`, `GITHUB_TOKEN` and `GH_TOKEN` go along, by name, so a token reaches `up` as it would have with `sudo -E`, and nothing else of the user's environment reaches root. Not elevated: root, `DEVBOX_NO_SUDO` set to anything but `0`, and a command line that does not parse (clap reports it). No sudo: `needs root: run it as root (there is no sudo on this machine)`. The devbox that sudo starts carries `DEVBOX_ELEVATED=1` and refuses instead of asking again if it still is not root. *Why the decision reads through `System` and the start does not:* `System::run` captures output, and sudo needs the terminal; so `decide` is tested against the fake (`tests/rust/tests/elevate.rs`) and only `devbox_cli::run`, the real machine's entry, starts sudo, while `run_on`, which every test and embedder uses, never elevates.

## Automatic updates

Everything updates on its own, at a moment when nobody is using it, with a health check and a way back.

| What | How | When |
|---|---|---|
| The owner's repositories, dotfiles | `devbox sync` (never loses work) | every wake |
| Agent context | `devbox-context.timer` | daily, and after a sync that changed something |
| Rex, code-server, the VM's packages, npm-installed agents | `devbox maintain` in the VM | the maintenance window, at most once per `maintain.every` (default 24 h) |
| Claude Code | updates itself | whenever it runs |
| `devbox` (host and VM) and `devbox-gateway` | `devbox-update.timer` on the host runs `devbox update --yes` | daily at 04:xx (jittered), and on demand |

**The maintenance window is just before an idle sleep.** When the gateway decides to sleep, the VM is idle by definition, so nobody waits for maintenance and nothing running is restarted under anyone. A VM kept awake longer than `maintain.every` (a long agent run) is not maintained until it sleeps; after 7 days the health says so.

**`devbox update`** (`setup/update.rs`): downloads `SHA256SUMS` and both programs, checks them (SHA-256 in `devbox_core::sha256`, no dependency; `gh attestation verify` when `gh` is signed in), installs them in `/usr/local/lib/devbox/releases/<tag>/`, switches `current`, and runs the new release's `up --yes --keep-asleep`. `--keep-asleep` provisions a running VM now, and leaves a sleeping one to the gateway (§ Gateway, release at a wake). If `up` or the health after it fails it rolls back: `current` back, gateway restarted, old `up`, new release removed. Two releases are kept. The result goes to `/var/lib/devbox/update.json`, `devbox status` and the Kuma push monitor (`monitor.updates_url`). The VM runs the host's release: `up` records `host_release` and reinstalls the VM's `devbox` whenever it moves.

**Under moi** the host timer is still the only thing that updates devbox; `moi devbox` reads and reports, and `moi devbox up` refuses to run when the installed devbox is newer than the library moi was built with.

## Library crates and moi

`docs/embedding.md` is the contract. The `compat` stage holds it: the crates build with moi's `rust-version`, `tests/compat/moi-consumer` drives them through a copy of moi's `host::Host` signature, `cargo deny` runs moi's policy, `scripts/check-compat-deps.py` refuses an async runtime, an HTTP crate, a TLS stack or a second version of a dependency shared with moi, and `cargo publish --dry-run` runs. `System`'s methods map one to one onto moi's `Host`; do not add one that moi's does not have. A clippy `disallowed-methods` list keeps `std::fs`, `std::process`, `std::net` and `std::env` out of the library crates.

What moi does around devbox: its firewall carries the gateway's TCP 2222 rule, and its block matches devbox's built-in `moi` manager byte for byte, because `devbox doctor` (whose `StatusOptions` takes no manager) checks with that one; its backup treats `/etc/devbox` and `/var/lib/devbox/gateway` as identity and `/var/lib/incus` as fungible. While developing both, moi points at the local crate with an uncommitted `[patch.crates-io] devbox-core = { path = "../devbox/crates/devbox-core" }`. Release order: devbox's crates first, then moi.

## The terminal

`crates/devbox-cli/src/ui.rs` is how the `devbox` command looks on a terminal: colour, a live region with a spinner, a progress bar, the time taken and the time left, the latest thing that happened, and a sentence on why the work takes the time it does. No long command looks hung: a command that runs past 350 ms shows what it is doing, and one that took more than 2 s ends with `✓ done in 1m 04s` (or `✕ failed after …`).

**The invariant: plain output never changes.** The live region is drawn on **stderr**, and only when stderr is a terminal; colour is added to **stdout** only when stdout is a terminal. Piped, redirected, under `CI`, with `NO_COLOR`, `TERM=dumb` or `DEVBOX_PLAIN=1`, every command prints exactly what it printed before, byte for byte: `--json`, the golden tests, the gateway's calls of `devbox wake --json` and Rex's actions see no difference. `run_on` (what tests and embedders call) never installs a terminal, so it is always plain; only `run` (the real entry) calls `Style::detect` and `ui::install`. *Chose stderr for the live region over stdout because a redirected stdout must stay clean while the person at the terminal still sees progress (the same split as `cargo` and `curl`); chose to keep the plain output as the contract over a separate "fancy" mode because the health strings and `--json` are interfaces (CLAUDE.md §4).*

The pieces, from the outside in:

- **The command as one activity**: `Command::activity` is a table of every subcommand's title and explanation; `run_on` wraps each in `ui::current().command(…)`. A command with nothing more specific still never looks hung. `None` for a command that is instant, keeps the terminal for itself (`alerts`, `ssh keys add -`, passwords) or whose stdout is read by a program line by line (`busy`, `sync --list`).
- **Tasks** (`ui::current().task(title)`): one piece of long work. `.explain(…)` says why it takes time, `.expect(duration)` gives a bar that fills over the usual duration with the time left (past it: "taking longer than usual", never a full bar that lies), `.step(3, 13)` puts `[3/13]` before the title, `.count(done, total)` gives a bar and the time left at the rate so far, `.say(…)` is the latest mid-message, `.note(…)` a permanent line above. It ends with `.done(…)`, `.fail(why)`, `.skip(…)` or `.end(ok, why_not)`: one permanent `✓`/`✕`/`·` line with its time. Dropped, it leaves the screen without a line.
- **Output above the region**: `run` wraps stdout and stderr in `ui.out(…)`, which clears the region, writes, and draws it again below; a line left open (a question) keeps the region off until it ends. `ask` runs inside `ui.pause(…)`, which also takes the time spent answering out of the activity's.
- **Colour for reports**: `human()` and `shown()` pass every report through `ui::highlight`, which colours by what lines say (`✓` green, `✗` red, `fix:` yellow, step titles bold, label columns dim, addresses and `` `commands` `` magenta) and only ever adds escapes: without colour it returns its input, and with colour stripping the escapes gives the input back (a property test).

`devbox up` shows each step of its plan as a task with `[n/13]`, what it does and about how long it takes (`step_story`); the times are what a small server takes and only drive the bar. `sync` (and the sync of `wake`) is a bar over the repositories with the one being fetched; `update`, `down`, `maintain`, `context`, `ssh keys pair` (waiting for the phone) and `ntfy test` are tasks.

The live region is redrawn every 80 ms by one ticker thread, which exists only while something is shown. Its lines are cut to the terminal's width (`COLUMNS`, else 80) so they never wrap, which is what keeps clearing exact. The spinner is braille, and ASCII on the Linux console (`TERM=linux`). The module uses `std` only: no terminal crate, in keeping with § Library crates and moi's dependency policy and moi's identical module (`src/ui.rs` there: the same file, kept the same).

## Releases

A `v*` tag runs the `[[release]]` of `tests/ci.toml`: hygiene with the personal-identifier denylist, a full-history secret scan, static binaries for amd64 and arm64 (`devbox`, `devbox-gateway`, and the VM archive holding `devbox`), `install.sh`, checksums, attestations, and for a final tag `devbox-cli` on crates.io. `crates-v*` tags publish the library crates.

**Automatic releases** (`.github/workflows/release-on-merge.yml`): on every push to `main`, `scripts/next-release.sh` decides whether shipped code (`cmd`, `internal`, `crates`, `web/gateway-ui`, `install.sh`, the module and workspace files) changed since the newest `v2.N.0` tag; if so it tags `v2.N+1.0`. A tag pushed with `GITHUB_TOKEN` starts no workflow, so the job then dispatches the same workflow on the tag, which runs the standards pipeline in release mode against the first `[[release]]` of `tests/ci.toml` (`v2.[1-9]*`: hygiene, secret scan, build, package; no crates.io). `v2.0.0` is tagged by hand. The host's `devbox update` timer installs the release the next morning. This workflow stays outside `tests/ci.toml` because the pipeline has no step that creates a tag.

## Outside programs, as measured

The design leans on what other programs do, and much of it is undocumented. What follows was measured on a small home server (6-core desktop CPU, Ubuntu 26.04, Incus 6.0, a btrfs storage pool on a loop file) with an iPhone, on 2026-12-03 and 2026-12-04. When one of these programs changes, measure again and update this section with the date and version.

**Rex** 1.0.1 (API revision 31), iOS app 1.0.0:
- Installed from its apt repository (`dl.superlogical.com/public/pkgs/rex/apt`, channel `stable`), pinned by `/etc/apt/preferences.d/rex`; its install script writes `/etc/apt/sources.list.d/rex.sources` and a keyring, so `apt-get upgrade` updates Rex.
- `rex server install` (as the user) enables the user unit `rex.socket` (socket-activated `rex.service`, `rex server run`) and turns on lingering. The socket is `/run/user/<uid>/rex/server.sock` (and `login-server.sock`); `rex server status` finds it without `XDG_RUNTIME_DIR`, as in a command run over SSH.
- The app adds a host as `ssh://user@host:port` (custom ports work) and authenticates by public key only, with a key of its own. It shows the key's `SHA256:` fingerprint; the key itself is copied with "Copy Public Key", which is why `devbox ssh keys add` refuses a pasted fingerprint with an explanation.
- **Transport:** one SSH connection carrying two non-pty `exec` channels that run `rex __internal dial-stdio`, and no forwarding. `dial-stdio` carries the whole client protocol: the real client, pointed at a socket that bridges to `ssh devbox rex __internal dial-stdio`, ran `server status`, `session ls` and `new` through the gateway across a wake (`tests/container`).
- **Lifecycle:** the app disconnects within about 10 s of being backgrounded; it does not reconnect while backgrounded or locked, after a server-side drop (watched for 5 minutes) or after a force-quit; it reconnects within a second of coming to the foreground. Sessions and scrollback survive. An idle connected app sends about 30 B/s each way.
- **During a held wake** (simulated with a stand-in `rex` that held `dial-stdio` until a shared ready time) the app shows "Reconnecting" over the last terminal and is back in the session within a second of the release, with no taps; 20 s and 60 s waits both worked. Delaying every exec on its own never connected.
- Rex terminals are ptys under `rex server run`, and the pty's `tpgid` names the foreground program; they keep running with no client connected.
- From Rex's documentation (read 2026-12-04): configuration in `~/.config/rex/init.lua` (Lua 5.1, `require` beside it; `rex config reload`, `rex config check`); actions with `rex.action{ name, title, run }`, prompts with `rex.ui.pick` (not at the top level of the config or in event handlers; an action may run 30 s), terminals with `rex.session.new_window{ layout = rex.layout.block{ flavor = "com.superlogical.terminal.shell", options = { cwd, command, initial_input } } }`; events from `rex events --json` as `{"type", "payload"}` lines, a terminal's inside `session_event` > `block_event`; no documented `rex://` deep link.

**Claude Code** 2.1.332 emits OSC 7501 program status (`working`, `done`, `blocked`) by itself, which Rex reports as `program_status_changed`. The Program Status Protocol's states are `idle`, `working`, `done`, `blocked` (kind `permission`, `question`, `auth`) and `error`; `title` and `msg` are base64 on the wire.

**Incus** 6.0: a cold boot of a 5 GiB VM took 11.4 s; a restore of saved memory 9.4–10.0 s, the same after dropping the guest's caches, so the time is a fixed cost of Incus and QEMU, not of memory size. All of it is inside `incus start`; the VM's SSH answered 7 ms after it returned. The state file is not in the instance's `config/`, and Incus deletes it after a restore. If Incus restarts, its socket is replaced. Recorded API answers are in `tests/fixtures/incus/`.

**Docker** 29.1.3 (as recorded from a Dokploy host under Swarm in moi's host fixtures): `docker inspect` lists a container's networks under `NetworkSettings.Networks`, and `docker network inspect` gives each one's `Driver` and `IPAM.Config` (`Subnet`, `Gateway`). Under Swarm, Dokploy's `dokploy-network` is an `overlay` (scope `swarm`) with an IPAM gateway that is not an address of the host, and `dokploy-traefik` is also on whichever bridge network the owner attached it to; `docker_gwbridge` (172.18.0.0/16 there) is Swarm's own bridge and is not among a container's networks. Without Swarm, `dokploy-network` is a bridge (`172.18.0.0/16`, the host at `172.18.0.1`). The shapes are in `tests/fixtures/docker/`.

**ntfy** for iOS: publishing again with the same `X-Sequence-ID` left two notifications rather than replacing the first (§ Gateway, wake notification).

## Testing and CI

All OS access goes through an interface with a real and a fake implementation (Go `internal/sys`, Rust `devbox_core::system::System`), so no test touches the machine it runs on. [tests/README.md](tests/README.md) describes the layout.

| Layer | Where | What it proves |
|---|---|---|
| Go | `tests/go/` | The gateway: state machine, routing, proxy, idle, auth, config, its SSH server against real OpenSSH; the scripts |
| Rust | `tests/rust/tests/` | Setup and `down` (byte-for-byte restore), sync (a property test is the specification), context (golden output), config |
| Compatibility | `tests/compat/` | The library crates through moi's `Host` signature, with moi's Rust version and dependency policy |
| Container | `tests/container/` | The gateway in front of the real sshd and the real Rex client and server, across wakes |
| Web | `tests/web/` | The boot screen's logic and rendering |
| End to end | `tests/e2e/` | The boot screen in Chromium and WebKit against the real gateway, with visual baselines that fix the look |
| Budgets | `budgets.toml`, `tests/perf/` | Latency, memory and size, measured in CI |
| Fuzz | nightly | What the gateway parses from outside: headers, cookies, config, SSH before login |

**CI** is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)): each stage in `tests/ci.toml` runs one stage of `scripts/ci.sh` (`static`, `go`, `rust`, `compat`, `container`, `web`, `e2e`, `build`, `budgets`, nightly `fuzz`), and `ci / required` gates merges into `main`.

## Limits

What no test in the repository stands in for:

- **A real host end to end.** Every part is tested against fakes, the container stage and an anonymized real host's files; a VM on real Incus behind a real router is not part of CI. Code carried over from v1 (sync, context, adoption) has the same coverage and no more.
- **Rex's status records.** Their fields are undocumented; `devbox alerts` reads the Program Status Protocol's keys, which has not been compared with what the app shows. Whether the iOS app lists Lua actions and shows `rex.ui.pick` prompts is not documented either.
- **Restore speed.** Where Incus keeps the state file during a stateful stop, and whether QEMU's restore options can cut the ~10 s, are unknown; the ETA and the wake notification cover the wait.
- **One VM per host and one owner.** Instance names are configurable everywhere so that more can come; nothing else is built for it.

## Glossary

- **Wake / sleep**: starting the VM (restoring saved memory when there is some) / a stateful stop.
- **Attach**: the gateway finding the VM already running; no wake phases run.
- **Maintenance window**: the moment just before an idle sleep, when `devbox maintain` may run.
- **Held channel**: an SSH channel the gateway has confirmed but not yet opened in the VM, because the VM is waking.
- **Ready moment**: the end of the wake's `rex` phase, when every held channel without a pty is released at once.
- **Identity / fungible**: in moi's terms, what is backed up (configuration, keys, state) and what is rebuilt (the VM's disk).
