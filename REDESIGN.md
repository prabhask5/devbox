# devbox v2 — redesign

Status: **final plan** (owner, 2026-12-03). This document replaces the v1 design for everything it covers. Where v1 code, docs or CLAUDE.md disagree with it, this document wins, and the v1 text is rewritten or deleted as part of the work.

## 1. Why

v1 built its own agent system (the hub, a PWA, web push, a hook relay, tmux handling, self-update) and deployed its gateway separately through Dokploy, with versioned contracts so each piece could ship on its own. Rex (superlogical.com/rex), a terminal with a Linux server and an iOS app, now provides persistent terminal sessions and agent control from the iPhone. v2 drops everything Rex replaces and everything that existed only because pieces were deployed separately.

v1 was never tested on the real server. Treat carried-over code as unverified until it passes the live QA at the end (M7).

## 2. What the owner gets

- **code-server** at `https://code.<domain>`.
- **Agents from the iPhone, from anywhere**: the Rex iOS app connects over SSH to `devbox.<domain>`. There is no `agents.<domain>` website anymore.
- **SSH from anywhere**: `ssh devbox` from any Mac with plain OpenSSH. No client tool, no ProxyCommand.
- **Smart idle sleep**: the VM sleeps (Incus stateful stop) after `sleep.idle` (default 15 min) when nobody is using it. A connected Rex app with nothing running does **not** keep it awake. A running agent or command in any terminal does.
- **A boot screen** while the VM wakes, for the browser (code-server) and for `ssh devbox` terminals, with ETAs learned from past wakes. The v1 boot screen design is kept.
- **A wake notification on the phone**: when opening the Rex app wakes the VM, one ntfy notification says "Waking devbox — ready in ~10 s" right away. Meanwhile the Rex app shows "Reconnecting" and then drops back into the session by itself.
- **Agent alerts on the phone** (ntfy): when an agent is blocked on a question or permission, or finishes a long task.
- **Devbox actions in the Rex app's command palette**: new agent in a repo, sync now, status.
- **Every repository current on every wake**: all GitHub repos are cloned and kept up to date. Local work is never lost: when an update would conflict, the repository is left exactly as it was and the owner is told (v1 `devbox-sync`, unchanged).
- **Context for agents**: a description of how the owner works and what they are working on, refreshed from the repos and written into the dotfiles, which every agent reads (v1 `devbox-context`).
- **One command**: `devbox up` creates the VM or adopts the existing one, installs everything (in the VM *and* the host gateway service) and saves everything it replaces; `devbox down` puts it all back. Nothing is deployed separately.
- **`moi devbox`** stays the primary way to run all of it. It embeds the same Rust library.

## 3. Architecture

```
Mac / iPhone                         Host (Linux, systemd, Incus, Docker + Traefik)
─────────────                        ──────────────────────────────────────────────────
browser ── code.<D> ── HTTPS ──▶     Traefik ─▶ devbox-gateway   (host systemd service,
                                                installed by `devbox up`)
Mac: `ssh devbox` ───────┐                      HTTP proxy · boot screen · wake ·
Rex iOS app ─────────────┴─ SSH ──▶             idle sleep · SSH server · health
   devbox.<D>:22 (router forwards               │ Incus REST (unix socket)
   22 → host:2222; DNS-only record)             │ SSH into the VM (gateway key)
                                                ▼
                                     ┌──────────────── VM ─────────────────────────┐
                                     │ code-server (user service)                    │
                                     │ Rex personal server (`rex server install`)    │
                                     │ devbox (Rust): sync · context · busy · wake · │
                                     │   maintain · alerts (→ ntfy)                  │
                                     │ devbox-context.timer · devbox-alerts.service  │
                                     └───────────────────────────────────────────────┘
                                     devbox (Rust CLI) on the host: up · down · status ·
                                     doctor · ssh keys · ntfy · update   (moi embeds the library)
                                     gateway ─▶ ntfy: wake notifications
```

There are two programs and no deploy pipeline. The only long-running devbox process in the VM is the small alerts watcher.

| Program | Runs on | Language | Job |
|---|---|---|---|
| `devbox` | host and VM | Rust | Host: `up`, `down`, `status`, `doctor`, `ssh keys`, `ntfy`, `update`. VM: `sync`, `context`, `busy`, `wake`, `maintain`, `alerts` |
| `devbox-gateway` | host, systemd service | Go + embedded boot screen (TypeScript/Preact) | The only way into the VM from outside |

The gateway talks to the VM in two ways only: the Incus REST API (start, stop, state) and SSH as **the owner's user in the VM** (`devbox.user`; Rex runs a personal server per user, so the relay must log in as that user) with the gateway's own key. It uses that SSH both to relay owner connections and to run `devbox busy|wake|maintain --json`. This replaces v1's hub HTTP API.

## 4. Gateway (`devbox-gateway`, Go)

Carried from v1 `internal/gateway` + `internal/incus` + `web/gateway-ui`, minus the agents app routes, the WebSocket SSH transport and Docker/Dokploy concerns.

**Runs as** a host systemd unit `devbox-gateway.service`, user `devbox-gateway` in the `incus-admin` group (or root if Incus socket access requires it; justify in the code). Binary in `/usr/local/lib/devbox/devbox-gateway`. Config `/etc/devbox/gateway.toml`, hot-reloaded as in v1. State `/var/lib/devbox/gateway` (wake history, host keys). Hardened unit (`ProtectSystem=strict`, `NoNewPrivileges`, explicit `ReadWritePaths`).

**HTTP** (`code.<domain>`): listens on an address Traefik can reach but the internet cannot (default: the gateway address of Traefik's Docker network; configurable). Behaviour as v1: page loads while asleep get the boot screen and start a wake (wake cookie / password as v1); other requests get 503 JSON and never wake; proxy with streaming and WebSockets; `/__devbox/health` for Uptime Kuma (asleep = healthy).

**SSH** (`devbox.<domain>`): listens on `0.0.0.0:2222` (configurable). The owner's router forwards an external port to it: 22 by default. 443 is the documented alternative for networks that block 22, if 443 is free on the home IP. `devbox.<domain>` is a **DNS-only** (not Cloudflare-proxied) record, kept current by the existing DDNS updater.
- Public key auth only, against `/etc/devbox/authorized_keys` (managed by `devbox ssh keys add|ls|rm`). No passwords, no keyboard-interactive, no `none` auth.
- **Hardened, because it faces the internet:** per-IP rate limit on handshakes and failed auth, with temporary bans; a handshake deadline (10 s) and an idle deadline before auth; caps on connections in total and per IP; modern algorithms only; nothing about the VM revealed before auth (the banner is generic). A fuzz target on the pre-auth path runs in nightly CI. Every auth failure and ban is logged; `devbox status` shows the counts.
- Only authenticated connections wake the VM.
- Relays **generically** to the VM's sshd: session channels (pty, exec, shell, subsystem), `direct-tcpip`, and `direct-streamlocal@openssh.com`, plus the global requests the relay can pass. Several channels per connection. **The Rex app uses exactly this (M0):** one SSH connection carrying two non-pty `exec` channels, each running `rex __internal dial-stdio`, which bridge stdio to the Rex server's unix socket. It uses no forwarding channels. Exec through the relay is therefore the path that must be perfect; the rest is for `ssh` from the Mac.
- **pty sessions** see the live boot screen in the terminal while the VM wakes, then the shell. **Non-pty channels** (the Rex app) get **no extra output on stdout or stderr**, so Rex's protocol is never corrupted. The gateway confirms the channel open **immediately**, queues the exec request and any input, and starts the real exec in the VM once it is ready (timeout `ssh.wake_timeout`, default 180 s; on timeout, close the channel with exit status 255). This way the app's connect timeout only covers the instant handshake with the gateway on the host, not the wake. M7 checks that the app waits through a full wake.
- The Rex app can't show the boot screen: its terminals speak Rex's own protocol, not SSH ptys. **Measured UX (M0b):** during a wake the app shows **"Reconnecting" over the last terminal**, keeps the held request open for at least 60 s, and is back in the session within the same second the requests are released, with no taps. The boot screen is for the browser and for `ssh devbox`.
- **Release every held channel together at the ready moment, and never delay a channel after it.** A test that delayed *every* exec by 20 s left the app reconnecting forever: it opens several channels in a row and retries a slow one, so each retry started a new wait. A shared ready time (later requests wait only for the remainder) connected first time.
- An awake VM adds nothing visible to any connection.
- Host key is the gateway's own, persistent; the VM's host key is pinned by the gateway.

**Wake phases**: `start` (Incus stateful start, cold-boot fallback as v1) → `code` (code-server `/healthz`) → `rex` (`rex server status` succeeds in the VM) → `sync` (`devbox wake --json`: clock fix, then sync; skipped after `gateway.sync_wait`). ETAs are medians of the last 10 wakes of the same kind, as v1. **Each kind of connection is released as soon as its own phase is done, not when the whole wake is:** queued Rex exec channels start right after `start`, as soon as the Rex socket answers. They never wait for code-server or the sync. pty sessions are released after `start`, browser requests after `code`.

**Measured wake time** (§11): restore with memory saved 9.4–10.0 s, cold boot 11.4 s. All of it is inside `incus start`; SSH answers 7 ms after it returns. The VM uses only ~1 GiB of its 5 GiB, and dropping the guest's caches first made no difference, so the time is a fixed Incus/QEMU cost, not memory size. M3 includes a time-boxed investigation (where the state file goes on this btrfs loop pool, QEMU restore options), and keeps whatever cuts it without risk. It isn't a blocker: the wake notification below covers the wait.

**Wake notification (ntfy).** The owner can't see the boot screen in the Rex app, so the gateway tells the phone directly:
- When a wake starts because of a **non-pty SSH connection** (the Rex app), the gateway immediately sends **one** notification: title "Waking devbox", body "Ready in ~N s" (the ETA from wake history), priority default, tag `hourglass`, with a sequence ID per wake. Text only: no images or attachments (owner's decision).
- **A "ready" notification** (owner's decision, 2026-12-04: so that a wake is not forgotten once the phone is put down). Tested on the owner's iPhone (2026-12-03): a second message with the same sequence ID does **not** replace the first on ntfy for iOS, so the ready message cannot update the waking one. When the Rex phase is done, the gateway first sends ntfy's **clear** for the waking one's sequence ID (`PUT /<topic>/<seq>/clear`; it dismisses it where the client supports that), then a notification of its own: title "devbox is ready", body "Woke in N s", tag `white_check_mark`, sequence ID `devbox-ready-<wake id>`. A wake that fails before then sends "devbox didn't wake" instead.
- If the wake fails: "devbox didn't wake" plus the reason, priority high.
- `ntfy.wake` setting: `rex` (default: wakes from the Rex app only; the browser and `ssh` already show the boot screen), `all`, or `off`. Wakes from a deploy or `devbox update` never notify.
- Sent from the host, so it works while the VM is asleep. A failed send is logged and never delays the wake. At most one "waking" notification per wake.

**Idle sleep**: `sleep ⇐ idle_for ≥ sleep.idle ∧ uptime ≥ sleep.min_up ∧ mode ≠ off`, where activity is any of:
1. code-server HTTP traffic from the owner above `activity_bytes_per_min` (v1 rule; background polling excluded).
2. An SSH **pty** session with input from the owner in the last minute.
3. `devbox busy --json` reports busy (polled every 60 s while awake; an unreachable VM counts as idle, as v1).

Traffic on non-pty SSH channels (the Rex app's connection) is **not** activity. Sleep closes all relayed connections.

**Before every idle sleep** the gateway, in order: runs `devbox maintain` if it is due (§6a), then does the stateful stop (`--stateful`; on failure a clean stop, and the next wake is a cold boot).

**No re-wake guard is needed** (M0). The iOS app closes its SSH connection within about 10 s of being backgrounded. It never reconnects while in the background, while the phone is locked, after a dropped connection, or after a force-quit. It reconnects within a second of being brought to the foreground. So a Rex connection always means the owner just opened the app, and it always wakes the VM.

## 5. In the VM

**`devbox busy --json`** decides whether anything is running, agent-agnostic and independent of Rex's API:
- For every pty in `/dev/pts`, find its foreground process group (`tpgid` from `/proc/<pid>/stat` of the session leader). The terminal is **busy** if the foreground group's leader is not a login shell (`bash`, `zsh`, `fish`, `sh`, configurable).
- Programs in `idle.ignore` don't count (default: `less`, `man`, `more`, `top`, `htop`, `btop`, `watch`; configurable in `devbox.toml`). Agents (`claude`, `codex`, `opencode`, …) **do** count even when waiting for input: a running agent keeps the VM awake (owner's rule).
- Also busy: any process listed in `idle.always_busy` (configurable, empty by default), and the system load above `idle.load` (v1 rule, keep if v1 had it).
- Output: `{"busy": bool, "reasons": [{"tty":…, "pid":…, "comm":…}], "idle_secs": n}` where `idle_secs` is seconds since the last busy observation (relative, never wall-clock; the guest clock is stale after restore).
- Budget: < 20 ms.
- Confirmed in M0: each Rex terminal is a real pty (`pts/N`) whose shell is a child of `rex server run`, and the pty's `tpgid` names the foreground program (`sleep 900`, `claude`). Rex terminals keep running with no client connected (the session and scrollback survived the app disconnecting), so this check doesn't depend on any client.
- Extra signal for `devbox status` only (not for the sleep decision): Claude Code reports its state to Rex by itself through the Program Status Protocol (OSC 7501). `rex events --json` showed `program_status_changed` with `app: "claude-code"` and states `working`/`done`, and the app displayed `blocked` when Claude asked a question. The terminal block method `com.superlogical.terminal.program_status` (via `rex api call block.method`) reads it. `devbox status` can list "claude-code: blocked (question) in session drifting-mesa".

**Agent alerts to the phone (`devbox-alerts`, ntfy).** This brings back v1's push alerts.
- A user systemd service in the VM, `devbox alerts` (a subcommand of the Rust binary), follows `rex events --all --json`. It reconnects with backoff, and it starts after `rex.socket`.
- It sends a push through **ntfy**, with the settings `devbox up` wrote (§6), when:
  - a program status record becomes **`blocked`** (kind `permission`/`question`/`auth`). Title: "<app> needs you" plus `msg`. Priority high.
  - a status becomes **`done`** or **`error`** for a record that was `working` for at least `alerts.min_work` (default 60 s), so quick commands don't buzz. Priority default.
  - a terminal raises **`desktop_notification`** (OSC 9/99/777). It's passed through as is.
- Each push says which session and repo (the session label plus the terminal's `pwd`) and carries an ntfy click action `rex://…` if Rex supports a deep link (check in M2; otherwise none).
- Dedup: one push per record per state change; at most one push per record per `alerts.cooldown` (default 2 min).
- Because the VM never sleeps while an agent runs, the watcher is always running when an alert matters. It needs no host component.
- `devbox alerts test` sends a test push.
- Failures are logged and never block anything.

**Rex palette actions (`devbox` actions in the Rex app).** Rex custom actions (Lua) shipped in the VM's Rex config, installed by `devbox up`, with the owner's own actions loaded from the dotfiles on top. They show up in the Rex app's command palette on the phone:
- **New agent in repo…** — `rex.ui.pick` lists the synced repos (from `devbox sync --list --json`), then the agent (`claude`, `codex`, `opencode`). It opens a new session labelled `<repo>` with a terminal in that repo running the agent.
- **Sync now** — runs `devbox sync` in a new terminal and shows the result.
- **Devbox status** — `devbox status` in a terminal: versions, last sync, last maintenance, agents and their states.
- Check in M2 exactly where Rex reads its config file and how actions are registered (docs: Configuration File, Custom Actions), and that prompts work in the iOS app.

**`devbox wake --json`**: fix the clock if it drifted, then run or join a repo sync; print a run result the gateway shows on the boot screen. Exit when done.

**Installed by `devbox up`** (v1 `crates/devbox-core/vm/`, trimmed):
- code-server as before.
- Rex from its package repository (`curl -fsSL https://pkgs.superlogical.com/rex/install.sh | sh`, pinned channel `stable`), then `rex server install` as the owner's user, so the personal server starts at boot and sessions persist. Not the shared or login server.
- The `devbox` binary, `devbox-context.service` + `.timer`.
- The gateway's public key in the owner user's `authorized_keys`, restricted with `from="10.77.0.1"` (the host bridge address, read from Incus).
- `devbox-alerts.service` (user unit, after `rex.socket`) and the ntfy settings in `~/.config/devbox/ntfy.toml` (mode 600).
- The Rex palette actions in Rex's config directory.
- `unattended-upgrades` timers disabled, since `devbox maintain` does all upgrades (§6a); restored by `down`.
- The dotfiles via `devbox.toml` (v1 contract; remove hub/hook/agent-app keys).
- **Removed**: `devbox-hub.service`, `devbox-tmux.service`, `devbox-update.*`, agent hook settings written by v1.

## 6. Setup: `devbox up` / `devbox down`

`devbox up --domain <d> --dotfiles <repo> [--adopt <vm>]`: plan → confirm → apply, idempotent, with backups (v1 `devbox-core::setup`). Steps:
1. Preflight: systemd, Incus, Traefik detected (Dokploy's or standalone), ports free.
2. VM: create, or adopt the existing one (v1 logic). Make sure that:
   - `migration.stateful=true`
   - the root disk has `size.state` ≥ memory + 1 GiB (v1 `steps.rs` already computes this; this VM now has 6 GiB for 5 GiB of memory, set by hand on 2026-12-03)
   - the NIC has a fixed `ipv4.address`
   - `boot.autostart=false`

   Changing these needs one restart of the VM: `up` asks before doing it. Then provision as §5.
3. Gateway: install the binary and unit, write `/etc/devbox/gateway.toml`, generate keys, start, health-check.
4. Traefik: route `code.<d>` to the gateway (file provider, adopting an existing route as v1).
5. Firewall: allow inbound TCP 2222 through the host firewall (through moi's firewall manager when embedded); the HTTP listener stays unreachable from outside.
6. Uptime Kuma: adopt the Devbox monitor as v1, pointing at the new health URL.
7. Print what devbox cannot do itself: the router port-forward (22 → host:2222) and the DNS-only `devbox.<d>` record. `devbox doctor` then verifies both from outside (connects to `devbox.<d>:22`, checks the host key).
8. **ntfy** (on the first `up`; later runs keep what's there):
   - Server: `--ntfy-url`, default `https://ntfy.sh`, or the owner's own.
   - Topic: `--ntfy-topic`, or, if not given, a generated unguessable one (`devbox-` + 22 random base62 characters). On a public server the topic name is the only secret.
   - Token: `--ntfy-token`, optional, for a protected server.
   - Stored in `/etc/devbox/secrets.toml` (mode 600, read by the gateway) and copied into the VM for `devbox alerts`. It's identity, so moi backs it up.
   - `up` then prints how to subscribe: the full topic URL, and a QR code in the terminal for the ntfy app's "Subscribe to topic". It sends a test notification, and when interactive asks "Did your phone get it? [Y/n]". A "no" prints troubleshooting and continues.
   - `devbox ntfy show|test|rotate` shows the subscription again, sends a test, or makes a new topic.
9. Pair the first keys: `devbox ssh keys add <pubkey>` (the Mac's `~/.ssh/id_ed25519.pub`, the Rex app's key via "Copy Public Key"). Interactive `up` asks for them.

**Migration from v1**: `devbox up` detects v1 and converts it in place. It adopts the VM, disables and backs up the hub/tmux/update units and v1 hook settings, and moves v1 gateway config and wake history into the new paths. The v1 Dokploy gateway app is the one thing it can't remove: `up` stops if the old gateway is still serving the routes and prints the exact step (delete the Dokploy app), then continues on re-run.

`devbox down` restores everything byte-identically (v1 guarantee), including removing the gateway unit, route and firewall line.

## 6a. Automatic updates

Everything updates on its own, at a moment when nobody is using it, with a health check and a way back.

| What | How | When |
|---|---|---|
| The owner's repositories, dotfiles | `devbox sync` (never loses work) | Every wake |
| Agent context | `devbox-context.timer` | Daily, and after a sync that changed something |
| Rex, code-server, VM OS packages, npm-installed agents | `devbox maintain` in the VM | The **maintenance window** (below), at most once per `maintain.every` (default 24 h) |
| Claude Code | Updates itself | Whenever it runs |
| `devbox` CLI (host + VM) and `devbox-gateway` | `devbox-update.timer` on the host runs `devbox update --yes` | Daily at 04:xx (jittered), and on demand |

**Maintenance window = just before an idle sleep.** When the gateway decides to sleep, the VM is idle by definition, so the gateway first runs `devbox maintain --json` in the VM (if due), then does the stateful stop. Nobody waits for it. If the owner arrives during maintenance, the boot screen shows a `maintenance` phase and the gateway waits for it to finish (it is never killed half-way). `devbox maintain`:
1. `apt-get update && apt-get -y upgrade` (this covers Rex from its own repository and OS security updates), with `needrestart` set to restart nothing automatically.
2. code-server: if GitHub's latest release is newer than the installed one, keep the current `.deb` in `/var/cache/devbox/` and install the new one.
3. Agents installed with npm (`codex`, `opencode`): `npm update -g` in the user prefix.
4. Restart what changed: code-server, and the Rex server (`rex server stop` + start; sessions are restored, and nothing is running because the VM is idle).
5. Health check: code-server `/healthz`, `rex server status`. If code-server fails, reinstall the kept `.deb`. If Rex fails, `apt-get install rex=<previous version>`.
6. Report: versions before/after and the result, kept in `~/.local/state/devbox/maintain.json`.

If the VM is kept awake for longer than `maintain.every` (a long agent run), maintenance waits. It never interrupts running work. If the VM hasn't slept in `maintain.max_wait` (default 7 days), `devbox status` and the Kuma monitor say so.

**devbox itself.** `devbox update --yes` (host timer):
1. Fetch the latest GitHub release, verify `SHA256SUMS` and the build attestation.
2. Install side by side (`/usr/local/lib/devbox/releases/<tag>`), keeping the previous release.
3. Re-run `up` non-interactively. This replaces the gateway (a restart never stops or wakes the VM), and pushes the new VM `devbox` binary over Incus (no network needed in the VM). If the VM is asleep, the VM binary is swapped at the next wake, before `wake` runs.
4. Health-check the gateway. On failure, switch back to the previous release and restart it.

**Releases are automatic.** CI cuts a release (`v2.<n>.0`, next number) on every merge to `main` that changes shipped code, so a merged PR is live on the server by the next morning, or immediately with `devbox update`.

**Visibility.** Every update run (maintain or update) pushes its result to an Uptime Kuma push monitor **Devbox updates** (adopted or created by `up`), so a failure arrives by email like every other alert. `devbox status` shows the installed versions of devbox, gateway, Rex and code-server, and the last result of each update job.

**moi.** The host timer is the only thing that updates devbox. `moi devbox` reads and reports. `moi devbox up` refuses to run if the installed devbox is newer than the library compiled into moi, and says to update moi.

## 7. Mac and iPhone setup (docs)

- Mac: add to `~/.ssh/config`: `Host devbox` / `HostName devbox.<d>` / `User <owner>`; then `ssh devbox`. Pin the gateway host key printed by `devbox up`.
- iPhone, Rex: add the remote host `ssh://<user>@devbox.<d>` (add `:443` if that port is used); copy Rex's public key (not the `SHA256:` fingerprint) into `devbox ssh keys add`.
- iPhone, ntfy: install the ntfy app and subscribe to the topic `devbox up` printed (scan the QR code). Allow notifications. `devbox ntfy test` checks it end to end.

## 8. Repository after v2

```
cmd/devbox-gateway/        Go main
internal/                  gateway, incus, sshrelay (from v1 ssh.go/sshhost.go/sshkeys.go/sshux.go), config, sys, httpx, password, secret
crates/devbox-cli          the `devbox` binary
crates/devbox-core         setup, config, incus, firewall, system traits (moi embeds this)
crates/devbox-sync         unchanged
crates/devbox-context      unchanged except removed hub/agent-app inputs
crates/devbox-core/vm/     VM installer, units, cloud-init (trimmed per §5)
web/gateway-ui             boot screen only
docs/  tests/  scripts/
```

**Deleted**: `cmd/devbox-hub`, `cmd/devbox-ssh`, `internal/{hub,hooks,tmux,webpush,wsconn,relay,update,proto}`, `web/hub-app`, most of `web/shared`, `deploy/`, `contracts/` + codegen (`scripts/gen.sh`, `bundle-contracts.py`), `scripts/{deploy-hub,build-ssh-client,release-ssh-client}.sh`, the hub/app/ssh-client tests, fixtures and docs, and the hub/app screenshots.

**Contracts**: only three shapes cross Go↔Rust: `gateway.toml`, `devbox busy --json`, `devbox wake --json`. Hand-written types on each side, plus shared golden fixtures in `tests/fixtures/contracts/` that both test suites parse. No code generation.

**Keep**: the pillars (never lose work, fast, correct by test, adopt never sever, secure by default), `budgets.toml` (trim to what still exists), the single `required` CI check, the sync property tests, Incus fakes, the boot screen's visual tests.

## 9. moi

- `moi devbox …` keeps embedding `devbox-core` via the `System`/`Confirm`/`firewall::Manager` traits. Update moi to the new library API (no Dokploy step; new `ssh keys` and `update` commands).
- moi's firewall rules gain the gateway's TCP 2222 inbound rule.
- Identity paths for moi's backup: `/etc/devbox`, `/var/lib/devbox/gateway`. `/var/lib/incus` stays fungible.
- moi's `ssh.<domain>` Cloudflare Tunnel path to the **host** stays as the rescue route, independent of the gateway.
- Remove anything in moi that refers to the Dokploy gateway app, the hub or `agents.<domain>`.
- While developing both, point moi at the local crate with an uncommitted `[patch.crates-io] devbox-core = { path = "../devbox/crates/devbox-core" }`. Release order: devbox crates first, then moi.

## 10. Milestones

Each milestone is a PR to `main` that passes the `required` check. Nothing touches the real server without the owner's go-ahead.

- **M0 — Rex spike. DONE 2026-12-03** with the owner. Findings are in §11; copy them into `docs/notes/rex.md` in M1.
- **M1 — Clean tree. DONE 2026-12-04** (PR #59). Delete everything in §8's list. Make CI green on what remains. Rewrite `CLAUDE.md`, `ARCHITECTURE.md` and `README.md` for v2 (short).
- **M2 — VM side. DONE 2026-12-04.** `devbox busy`, `devbox wake`, `devbox maintain`, `devbox alerts` (ntfy) with its user unit, the Rex palette actions, the trimmed VM installer with Rex, units, golden fixtures. Tests with fake `/proc` trees and a fake apt/code-server.
- **M3 — Gateway as a host service. DONE 2026-12-04.** Config, systemd unit, Incus, HTTP proxy for code-server, boot screen with the `rex` and `maintenance` phases, idle sleep using `busy` over SSH, the pre-sleep maintenance window, the **wake notification** (with a fake ntfy server in tests), and the time-boxed restore-speed investigation. The restore-speed investigation needs the server, so it moved to M7.
- **M4 — Gateway SSH on raw TCP. DONE 2026-12-04.** Key auth and `ssh keys`, hardening (rate limits, deadlines, caps, pre-auth fuzz target), generic relay incl. forwarding channels, pty boot screen, immediate-confirm + queued exec for non-pty. A test that drives the real `rex __internal dial-stdio` through the relay across a simulated wake. End-to-end test against a containerised sshd as the "VM".
- **M5 — Setup and updates. DONE 2026-12-04.** `up` / `down` / `--adopt` / v1 migration / VM stateful settings / ntfy setup (`devbox ntfy`) / Traefik / firewall / Kuma (incl. Devbox updates monitor) / `doctor` external checks / `update` with rollback / `devbox-update.timer` / automatic releases on merge.
- **M6 — moi. DONE 2026-12-04** (devbox crates 0.3.0 on crates.io, `crates-v0.3.0`; moi PR #74). §9 changes in the moi repo; `compat` CI job in devbox kept green. moi's firewall block matches devbox's built-in `moi` manager byte for byte, because `devbox doctor` (whose `StatusOptions` takes no manager) checks with that one.
- **M7 — Live QA and release.** On the real server, with the owner: `devbox up` from v1, browser wake, `ssh devbox` wake, Rex app wake with the "Waking devbox" notification, then "devbox is ready", an agent alert while blocked, the palette actions on the phone, idle sleep with and without a running agent, Rex reconnect behaviour, a maintenance window that upgrades and a forced-failure rollback, `devbox update` to a new release and back, sync with a dirty repo, `devbox down` then `up` again, `moi devbox status`. Fix what breaks, then tag releases (devbox crates → moi).

## 11. M0 findings (2026-12-03, on the owner's server with the owner's iPhone)

**Rex**
- Rex 1.0.1 (API revision 31) from the apt repository `dl.superlogical.com/public/pkgs/rex/apt` (`stable`), pinned by `/etc/apt/preferences.d/rex`. The install script writes `/etc/apt/sources.list.d/rex.sources` and its keyring, so `apt-get upgrade` updates Rex.
- `rex server install` (as the user) enables the **user** unit `rex.socket` (socket-activated `rex.service`, `rex server run`) and turns on lingering. Socket: `/run/user/1000/rex/server.sock`; it also listens on `login-server.sock`. The shared and login system services stay off.
- iOS app 1.0.0 adds a host as `ssh://user@host:port`, with custom ports supported. Auth is by public key only. The app shows a fingerprint (`SHA256:…`); the public key itself must be copied with "Copy Public Key". It makes its own key, and its error message is clear when the key isn't authorized. `devbox ssh keys add` must reject a pasted fingerprint with a helpful message.
- Transport: **one SSH connection, two non-pty `exec` channels running `rex __internal dial-stdio`**, no forwarding (`sshd-session: <user>@notty` → 2× `rex __internal dial-stdio`). Every client appears to the server as `uid 1000` over the unix socket.
- Idle connected app: about 30 B/s each way (3.5 KB sent and 7.3 KB received over 120 s).
- Lifecycle: the app disconnects within about 10 s of being backgrounded. There's no reconnect while backgrounded, locked, after a server-side drop (5 min watched) or after a force-quit, and it reconnects within 1 s of foregrounding. Sessions and scrollback survive.
- Rex terminals are ptys under `rex server run`, and `tpgid` shows the foreground program. Claude Code (2.1.332) emits OSC 7501 by itself (`working`/`done`; `blocked` seen in the app).
- Works from the internet: a cellular connection to the public IP through a router forward worked first time.
- **Wake UX (M0b, simulated with a stand-in `rex` in `/usr/local/bin` that held `dial-stdio` until a shared ready time):** the app shows "Reconnecting" over the last terminal and connects within a second of release. 20 s and 60 s waits worked with no taps. One held request (sometimes a second one ~3 s later) waits, then two more channels open instantly. Delaying every exec independently never connected (see §4).

**Network**
- A public IPv4 on the router's WAN (DHCP, so it can change; **DDNS is required**). The router's WAN and `api.ipify.org` match, so there's **no CGNAT**. The ISP **does not block inbound TCP 22**. The router's LAN DNS points at the host (AdGuard).
- The host has a fixed LAN address, and its Incus bridge address is `10.77.0.1`.

**VM**
- Incus VM `devbox` (6 snapshots), Ubuntu 26.04.1, kernel 7.0. The owner's user (uid 1000, groups `sudo`, `docker`).
- The VM's address `10.77.0.10/24` is fixed by Incus (`eth0` device, `ipv4.address: 10.77.0.10`, network `incusbr0`); it shows as `enp5s0` in the guest. The VM **also runs Docker** (`docker0` 172.17.0.1), so never take the "first IPv4" from `incus list`. Read the NIC's configured address.
- Memory `limits.memory=5GiB`, of which ~0.5 GiB used + ~0.45 GiB cache when idle. Root disk 60 GiB on pool `default` (**btrfs**, a 100 GiB loop file at `/var/lib/incus/disks/default.img` on the host's root disk).
- **Stateful stop was not enabled** (v1 `up` was never run). On 2026-12-03 the owner set `migration.stateful=true` and root `size.state=6GiB` by hand; `up` adopts these.
- Wake times: cold boot 11.4 s; restore with memory saved 9.4 s, 9.96 s after dropping guest caches, and 9.9 s again, all inside `incus start` (SSH answered 7 ms after it returned). The state file isn't in `config/`, and Incus removes it after a restore. Find where it is in M7 (it needs the server).
- sshd: password auth off, pubkey on, TCP and streamlocal forwarding allowed, `MaxSessions 10`.
- code-server is already installed as a `.deb` (`/usr/lib/code-server`, running). `unattended-upgrades` is installed in the VM, so `devbox maintain` must not fight it: disable its timer, or let `maintain` be the only thing that upgrades.

**Host**
- The owner's login user isn't in `incus-admin` (`incus` needs `sudo`). `devbox up` runs with sudo, and the gateway unit needs Incus socket access (§4).
- No v1 gateway container was running.
- The owner already uses ntfy. On ntfy for iOS, publishing again with the same `X-Sequence-ID` left **two** notifications (no replace in place). The owner doesn't want image attachments.
