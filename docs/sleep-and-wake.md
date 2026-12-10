# Sleeping, waking and health

The gateway decides when the VM sleeps and wakes. This page says by what rules, how to tune them, and what to point a monitor at. For what it runs in the VM it logs in over SSH as your user, with its own key: `devbox busy`, `devbox maintain`, `rex server status` and `devbox wake` ([configuration.md](configuration.md)).

## Waking

Only something that carries one of your credentials wakes a sleeping devbox:

- **a page load** of the editor from a browser that has entered the wake password (it keeps a cookie for a year);
- **an SSH connection** with an authorized key ([ssh.md](ssh.md)).

Background requests of an open tab never wake it; they get 503 with the status as JSON. Health checks never wake it.

A wake runs in phases, shown on the boot screen and, for `ssh devbox`, in the terminal:

| Phase | Done when | If it does not happen |
|---|---|---|
| `maintenance` | only for a wake that came while the VM's maintenance ran before a sleep: the maintenance is done | it is never interrupted; the sleep is called off |
| `start` | Incus has started the instance, restoring its memory when it was saved | a failed restore is tried once more as a fresh boot, so damaged saved memory never locks you out; then the wake fails |
| `rex` | `rex server status` works in the VM: the Rex app's sessions are back | skipped after a minute; the wake goes on |
| `code` | code-server answers `/healthz` | the wake fails after 3 minutes |
| `sync` | `devbox wake` in the VM has set its clock to the host's (a restored VM's clock is behind) and synced your repositories ([sync.md](sync.md)) | after `wake.sync_wait` (90 s) the wake goes on without it; the sync is never stopped half-way, and the boot screen keeps showing it. Skipped when the VM was already running |

`rex` comes before `code` so that the Rex app, which waits only for Rex, waits for nothing else. The editor's requests go through as soon as `code` is done. **Open now** on the boot screen skips the rest of the wait. The estimate for each phase is the median of the last ten wakes of the same kind (restored, or booted fresh), learned from your machine. On a small desktop server a restore takes about 10 s and a fresh boot about 11 s.

A hundred page loads at once start the VM once. A wake asked for while the VM is going to sleep waits and then starts it.

**On your phone.** The Rex app cannot show the boot screen, so a wake it starts is announced through ntfy, if `/etc/devbox/ntfy.toml` is there ([phone.md](phone.md)): one notification, *Waking devbox — Ready in ~N s*, which the gateway takes back (ntfy's clear) as soon as Rex answers, followed by *devbox is ready — Woke in N s*; meanwhile the app shows *Reconnecting* and gets back in by itself. A wake that fails before then says *devbox didn't wake* and why. `ntfy.wake` in `gateway.toml` says which wakes are announced: `rex` (those the Rex app starts, the default), `all`, or `off`. A push that fails is logged and delays nothing.

## Sleeping

While the VM runs, the gateway puts it to sleep when all of this holds:

```
no activity for sleep.idle                (default 15m)
the VM has been up for sleep.min_up       (default 5m)
sleep.mode is not "off"
```

**Activity** is any of:

- code-server traffic from you: proxied requests, and bytes you send above `sleep.activity_bytes_per_min` (4096) a minute, which the keep-alives of an idle tab stay below. Requests a browser makes by itself (`/healthz`, a service worker, a web manifest) don't count;
- an SSH terminal (`ssh devbox`) with your input;
- **what runs in the VM**: every minute the gateway asks `devbox busy`.
  - In a Rex terminal, everything you or an agent started counts for as long as it runs: in front, in the background, or detached from the terminal.
  - In any other terminal (`ssh devbox`, the editor's), the program in front counts.
  - An agent counts even while it waits for your answer. A shell waiting for a command, pagers and monitors (`less`, `htop`, …), a program stopped with ctrl-z, and key agents (`ssh-agent`) don't. Your dotfiles' `[idle]` says what counts ([dotfiles.md](dotfiles.md)).

**A VM that does not answer stays awake.** It may be too busy to: only `sleep.idle` of checks that were all answered, and all found nothing, puts it to sleep. After 15 minutes without an answer the health says so, and your phone gets a push.

The Rex app's own connection is not activity: an app left open does not keep the VM awake, the agents it runs do.

**Before an idle sleep** the gateway runs `devbox maintain` in the VM, which upgrades what is due ([updates.md](updates.md)): nobody is using the VM, so nobody waits. If you arrive meanwhile, the boot screen shows the `maintenance` phase, the wake waits for it to finish, and the sleep is called off. Then it asks `devbox busy` one last time: if something runs by now, or there is no answer, the sleep is called off too.

Sleeping then stops the VM with its memory saved to disk (`mode = "stateful"`). If that fails, the VM is shut down cleanly instead, and the next wake is a fresh boot. Every relayed connection is closed.

**A sleep that would not fit is not tried.** Saving the memory needs that much room in the Incus storage pool the VM is on. When the pool has less, the VM stays awake rather than be shut down with everything that runs in it; the health says why (below), `devbox status` shows it, and `devbox doctor` says what uses the pool and how to enlarge it. The gateway looks at the pool every five minutes and again just before the stop, and the VM sleeps by itself once there is room. It asks Incus and the host only, never the VM.

**Tuning.** `https://<code host>/__devbox/history` (signed in) shows the last 30 wakes and the bytes per minute of the last hour next to the threshold. `mode = "off"` never sleeps; `mode = "shutdown"` shuts down instead of saving memory. A signed-in browser can put it to sleep at once with `POST /__devbox/sleep`.

## What keeps it awake

A dev server you forgot keeps the VM awake like anything else. `https://<code host>/__devbox/awake` (signed in) shows every program that does, by terminal, with its directory, how long it has run and its memory:

- **Stop** ends the program and everything it started: it is asked to end, and ended after five seconds. For an agent, and for what runs in a terminal with one, the page asks first.
- **Keep** stops the alerts about it. It still keeps the VM awake.
- **Stop everything except agents** ends the programs in terminals without an agent.

When nothing runs, the page says when the VM sleeps. In the VM, `devbox awake` does the same, and so does **What keeps devbox awake…** in Rex ([phone.md](phone.md)); on the host, `devbox status` has a line for it.

When no agent is at work, you are away, and such programs have kept the VM awake for two hours, your phone gets a push that names them and opens the page; at most one every six hours. An agent that has shown nothing new for `sleep.idle` counts as waiting for you, for this alert only. Your dotfiles' `[alerts]` sets the times.

## Health

`https://<code host>/__devbox/health` answers 200 with `"status": "ok"`, or 503 with `"status": "problem"` and one line per problem. It is computed from what the gateway knows and never touches the VM. **Asleep is healthy.** A `HEAD` request gets the same status code and headers without the body, for dashboards that ask that way; like the `GET` it neither wakes the VM nor counts as someone using it.

```json
{"v": 1, "status": "problem", "problems": ["Incus API unreachable: …"], "vm": "stopped", "phase": "idle", "checkedAt": 1767225600000}
```

| Problem | When |
|---|---|
| `not configured` | `devbox up` has not run |
| `config invalid: <first problem> (and N more)` | the files in `/etc/devbox` cannot be used |
| `Incus API unreachable: <error>` | Incus has not answered for a minute |
| `VM is in state "<status>"` | the instance is neither running nor stopped |
| `last wake failed: <error>` | a wake failed in the last 30 minutes and none has worked since |
| `last sleep failed: <error>` | a stop failed in the last hour and none has worked since |
| `VM does not say whether anything runs, so it stays awake: <error>` | `devbox busy` has not answered for 15 minutes |
| `VM is up but code-server is not responding` | for more than a minute, on a VM up at least 3 minutes |
| `the VM rejected the gateway's SSH key` | in the last 30 minutes, and no login has worked since |
| `the VM's SSH host key changed` | it is not the one `devbox up` recorded |
| `last maintenance failed: <error>` | the maintenance before the last sleep failed, in the last hour |
| `last maintenance put back <what> after a failed upgrade` | an upgrade did not pass its check and the previous version is back, in the last hour |
| `VM has not slept in 7 days, so its maintenance has not run` | the VM has been kept awake that long |
| `VM stayed awake long past the idle limit` | idle for more than `sleep.idle` + 10 minutes |
| `no sync has succeeded in <n> h while the VM was awake[: <error>]` | the VM has been awake 24 hours since the last sync in which no repository failed; only the time awake counts, from the VM itself |
| `session cleanup failed: <what>` | removing what a closed terminal made did not work; from the VM, while it runs ([below](#what-a-session-leaves)) |
| `disk use grew outside cleanup and its limits: <size> in <n> places (devbox status in the VM lists them)` | what grew that no session's cleanup or limit covers is past `[clean] drift_gib`; from the VM, while it runs |
| `storage pool is nearly full: <pool> has <n> GiB free of <n> GiB` | the pool the VM is on has less free than the VM's memory (what the next sleep saves) and a day of heavy building (10 GiB, or a tenth of a pool under 100 GiB); it ends when half a day more is free again. Also while the VM sleeps |

The last one says more when it applies: `at most <n> GiB` on a btrfs pool whose own count the gateway could not read, `(btrfs has no room left for metadata)`, `(the disk under the pool's file has no more)` for a pool in a file on a full disk, and `, and saving the VM's memory needs <n> GiB, so it stays awake` when a sleep does not fit. A pool that cannot be measured is not a problem here: `devbox status` shows it as unknown.

**How full a pool is** is not what `df` says on btrfs: it can refuse every write while nearly half of it looks free, because it has no room left for metadata. So on btrfs devbox goes by the file system's own count of what is unallocated and what its data and metadata chunks still hold; on ZFS, LVM and plain directories by what Incus reports. A pool that is a file (Incus's default) is also no roomier than the disk the file is on.

When the pool is nearly full and the VM runs, the gateway also asks it to prune its caches to half their limits (`devbox clean --auto --tight`), at most every 6 hours.

These strings do not change between versions. Point an HTTP monitor (Uptime Kuma) at the URL and have it expect status 200.

## What a session leaves

Each Rex terminal is a session. What it makes is removed once the terminal is closed and nothing started from it still runs; devbox never stops or closes a session itself, so a server left running keeps its terminal's things until it ends.

- **Removed**: its temporary files (every shell in a terminal has `TMPDIR` and `DEVBOX_SESSION_DIR` in `~/.local/state/devbox/sessions/<terminal>/`), what `qa` started there, and the containers, networks, volumes and images it made through Docker (each terminal's `DOCKER_HOST` labels what is created). A named volume's size is written down before it goes.
- **Kept for a week**: the agents' transcripts and per-session records, so a session can be resumed.
- **Kept under a limit**: Docker's images and build cache, cargo's downloads, `~/.cache`, pnpm's store, npm's cache, the journal and `/var/tmp`, each pruned oldest first and never while a build runs. The limits are shares of the disk unless your dotfiles' `[clean]` says otherwise ([dotfiles.md](dotfiles.md)).
- **Kept with the worktree**: builds (`target/`, `node_modules/`). A worktree whose branch is merged and that holds nothing unsaved is listed by `devbox status`; `devbox clean --worktrees` removes those after asking.
- **Never removed**: anything without a record of which session made it. What grows outside cleanup and the limits (a file in your home, `/tmp`, a crontab line, a user timer, `npm -g`, `pip --user`, Docker used without the terminal's socket) is **drift**: `devbox status` in the VM lists it with paths and sizes, and past a threshold it is a health problem. `devbox clean --keep <path>` says a path's growth is yours.
- Uncommitted changes, unpushed commits and stashes are never touched.

`devbox clean --dry-run` says what would go now. `devbox clean` runs it (a timer does every 10 minutes, and after each agent's session and each wake). To switch the automatic cleanup off: `sudo devbox up --cleanup off`; `--cleanup on` switches it back. The daily update keeps either.

## The gateway's own endpoints

They are never passed on to the VM.

| Endpoint | Needs | |
|---|---|---|
| `GET`, `HEAD /__devbox/health` | nothing | above |
| `GET /__devbox/status` | nothing | VM state, wake progress, idle time, typical wake time, last stop, how full the storage pool is, the gateway's version. No secrets |
| `GET /__devbox/events` | nothing | the status as a stream of server-sent events, on every change |
| `POST /__devbox/login` | the wake password | sets the wake cookie and starts a wake. Six attempts a minute per address; after 50 wrong passwords in an hour, none for 30 minutes |
| `POST /__devbox/wake`, `/sleep` | the wake cookie | JSON requests only. `/sleep` answers 409 with the reason when the VM's memory does not fit in the storage pool |
| `POST /__devbox/skip` | nothing | stop showing the boot screen for this wake |
| `GET`, `POST /__devbox/awake` | the wake cookie | the page above, and its buttons |
| `GET /__devbox/history` | the wake cookie | wakes and traffic, for tuning |

The wake cookie only lets a browser wake the VM; code-server still asks for its own password.
