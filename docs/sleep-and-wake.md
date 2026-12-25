# Sleeping, waking and health

The gateway decides when the devbox sleeps and wakes. This page says by what rules, how to tune them, and what to point a monitor at. For what it runs in the devbox it logs in over SSH as your user, with its own key: `devbox busy`, `devbox maintain`, `rex server status` and `devbox wake` ([configuration.md](configuration.md)).

## Waking

Only you, on purpose, wake a sleeping devbox:

- **the editor's Wake it button**, or any key on its page, in a browser that has entered the wake password (it keeps a cookie for a year): opening or reloading the page never wakes it, on any browser, as `ssh devbox` waits for Enter;
- **a key pressed in a terminal**: `ssh devbox` to a sleeping devbox says *devbox is asleep. Press Enter to wake it, or close this.* and wakes it with Enter ([ssh.md](ssh.md)).

A connection that comes back by itself does not wake it. The Rex app reconnecting when it comes to the front, a client that reconnects after a lost network, VS Code's remote: anything without a terminal is held, without a byte said on it, and goes on as soon as the devbox wakes for another reason; `devbox status --why` records each as *<key> tried to reconnect: it stays asleep until you open a terminal or the editor*. Nothing is pushed to your phone for it: open the editor, or press Enter in a terminal on the devbox, and the client goes on by itself once the devbox is up. Background requests of an open tab never wake it; they get 503 with the status as JSON. Health checks never wake it.

A wake runs in phases, shown on the boot screen and, for `ssh devbox`, in the terminal:

| Phase | Done when | If it does not happen |
|---|---|---|
| `start` | Incus has started the instance, restoring its memory when it was saved | a failed restore is tried once more as a fresh boot, so damaged saved memory never locks you out; then the wake fails |
| `rex` | `rex server status` works in the devbox: the Rex app's sessions are back | skipped after a minute; the wake goes on |
| `code` | code-server answers `/healthz` | the wake fails after 3 minutes |
| `sync` | `devbox wake` in the devbox has set its clock to the server's (a restored devbox's clock is behind) and synced your repositories ([sync.md](sync.md)) | after `wake.sync_wait` (90 s) the wake goes on without it; the sync is never stopped half-way, and the boot screen keeps showing it. Skipped when the devbox was already running |

`rex` comes before `code` so that the Rex app, which waits only for Rex, waits for nothing else. The editor's requests go through as soon as `code` is done. **Open now** on the boot screen skips the rest of the wait. The estimate for each phase is the median of the last ten wakes of the same kind (restored, or booted fresh), learned from your machine. On a small desktop server a restore takes about 10 s and a fresh boot about 11 s.

A hundred page loads at once start the devbox once. A wake asked for while the devbox is going to sleep waits and then starts it.

**On your phone.** The Rex app cannot show the boot screen, and its reconnects never wake the devbox: it shows *Reconnecting* until the devbox wakes for another reason (the editor, or Enter in a terminal), and then gets back in by itself. No wake is pushed to your phone: Rex on a Mac reconnects after every sleep, so such a push would say nothing to act on. A `gateway.toml` from an earlier release that still says `ntfy.wake` loads as before, and the next `devbox up` takes it out, saying so.

## Sleeping

While the devbox runs, the gateway puts it to sleep when all of this holds:

```
no activity for sleep.idle                (default 5m)
the devbox has been up for sleep.min_up       (default 10m)
sleep.mode is not "off"
```

Only three things keep it awake: **an agent at work**, **a program running in a terminal**, and **you typing**. An editor tab left open, its keep-alives and its reconnects, the server's own shell, and connections that come back by themselves don't.

**Activity** is any of:

- what you do in the editor: page loads you make, and what you send over its socket above `sleep.activity_bytes_per_min` (4096) a minute. Only messages of more than 32 bytes count toward it: the editor's own keep-alives and acknowledgements (13 bytes each, however many) never do, and neither does a tab opening its socket again. Without the wake password nothing counts;
- an SSH terminal (`ssh devbox`) with your input;
- typing in a terminal of the devbox. At a shell's prompt one key counts. In a terminal with a program in front (an agent, an editor, a pager), and in the editor's own terminals, the second key counts: a single input there may be the terminal answering its program by itself (that its window lost the focus, say), which is never typing;
- a port or a socket of the devbox that you forward over SSH (`ssh -L`) and use, such as a dev server opened in your browser: its traffic above `sleep.activity_bytes_per_min` a minute;
  - The Rex app on a computer reaches the devbox through a forward of its own (to Rex's socket in the devbox), and talks over it by itself all day. That forward never counts by its bytes: of Rex, what counts is what you type in its terminals and what runs in them (below);
- a wake: `/__devbox/wake`, signing in at `/login`, a key pressed to wake it.
- **what runs in the devbox**: every 15 seconds the gateway asks `devbox busy`.
  - In a Rex terminal, everything you or an agent started counts for as long as it runs: in front, in the background, or detached from the terminal.
  - In any other terminal (`ssh devbox`, the editor's), the program in front counts.
  - **An agent at work** keeps the devbox awake; **an agent waiting for your answer** doesn't, and is frozen with the devbox and carries on where it was when it wakes. Which one it is comes first from the agent itself: devbox gives Claude Code, Codex and OpenCode hooks that say when they start working (your prompt, a tool) and when they wait (they finished, or ask for a permission); an agent that says it waits waits at once, whatever its terminal redraws; one you have just started and given nothing yet waits too (*Claude Code has had no turn yet*); and one that says it works is at work until it says it waits, however long it thinks without printing anything (*Claude Code says it is working (since 00:20 EST)*). If it said it works but nothing of it moves for an hour (no output, CPU, tools, nor its model's stream coming in), its "done" is taken as lost: it waits, and your phone hears it once. Without a hook's word, the evidence is what it does: a program it started runs (a build, the tests), what it runs through its pipes uses the CPU, its terminal prints more than 2 KB in two minutes (an idle agent's redraws of its prompt print less), or it uses more than a tenth of a CPU itself, or its model's stream comes in (it reads more than 1 KB between two looks). One that has done none of that for `sleep.idle` waits. `devbox status`, the awake page and `devbox status --why` say which evidence it was: *at work (its terminal printed 4.6 KB in the last 2m)*, *waiting (Claude Code says it waits for you)*. What an agent started counts as the agent: a dev server it left running in the background keeps the devbox awake like the agent at work would, and is "waiting" with it. Your dotfiles' `[idle] agents_waiting = "awake"` keeps the devbox awake for a waiting agent too.
  - A shell waiting for a command, pagers and monitors (`less`, `htop`, …), a program stopped with ctrl-z, and key agents (`ssh-agent`) don't count. Your dotfiles' `[idle]` says what counts ([dotfiles.md](dotfiles.md)).

**What never counts**: requests a browser makes by itself (`/healthz`, a service worker, a shared worker, a web manifest, a fetch without your click), whatever its path; the gateway's own pages and endpoints (`/__devbox/status`, `/__devbox/awake`, `/__devbox/events`, `/__devbox/history`, the boot screen), except a wake and signing in; requests of someone logged in to neither the gateway nor the editor; an SSH connection that never logs in; the server's own shell (`host@`); the Rex app being open, on a phone or a computer, with whatever it asks its server by itself (what you type in its terminals counts in the devbox, as above); and what the server does by itself, such as a metrics hub asking the agent in the devbox every minute.

**Every restart of the countdown says why**: the journal has `idle countdown restarted: <cause>` (at most one line a minute for each cause), `/__devbox/status` has it as `idle.lastActivity` (`at`, `kind`, `detail`), the awake page says "the countdown restarted at 21:33: …", and `devbox status` too: its Awake line names what keeps the devbox awake with the evidence, and when it sleeps after that stops, the time and the minutes from the gateway's one deadline, saying so when the 10 minutes after a wake are what hold it: "it sleeps at 22:34 EST (in 8m): 10 minutes after its wake, unless …" (`/__devbox/status`'s `idle.afterWakeMs` says it; `--json`: `awake.sleepsAt`, `awake.lastActivity`). Every decision about sleep and wake (to sleep, a sleep called off and why, a wake and what started it, a reconnect that was held, a devbox started outside the gateway) goes to the journal and to a history of the last 24 hours. `devbox status --why` prints it, starting with what holds now, then the latest 15 decisions, newest first, in the server's local time (`--all` prints all of the day's); a check that finds the same again is one line that says how many times, and until when. When nothing keeps it awake, `status`, and `devbox awake` and `status` in the devbox, say when it sleeps: *it sleeps at 17:01 EST (in 4m), unless you type, an agent works or a program runs*.

**Every wake says what woke it.** No page load wakes the devbox: the page shows **Wake it**, and says *Press Wake it, or any key*; a wake already under way shows its progress to every load. Its footer says the sleep under way while there is one (*Going to sleep since 21:30 EST (idle 5m)*), and *Went to sleep at …* only once it has slept. A key pressed in a terminal is "an SSH login (<device>)". A devbox started outside the gateway (`incus start`) is logged as such and gets a full idle period. A wake started anywhere shows live on the editor's page and the awake page, even without the password, and the editor opens by itself once it is up; such a page shows no more than `/__devbox/events` does (no device and no address).

**One word for it, everywhere.** `devbox status`, the health, `/__devbox/status` and the awake page say the same: `asleep` (stopped with its memory saved), `stopped` (shut down, or never started), `waking`, or `awake`. The health and `/__devbox/status` keep `vm: "stopped"|"running"` beside `state`.

**`devbox sleep`** puts the devbox to sleep now, on the server or in the devbox (`moi devbox sleep` too). It asks the devbox what runs at that moment, not what the last check found; runs `devbox maintain` first when it is due, saves the memory, and the stop is recorded as yours: `devbox status` then says "asleep since 21:40, put to sleep by you". When an agent is at work, or a program runs in a Rex terminal, it lists them and asks: *Sleep anyway: they are frozen and carry on when it wakes*, or *Not now*, the default. Waiting agents are listed and don't stop it. `--yes` sleeps without asking; `--if-idle` sleeps only when nothing keeps the devbox awake. In the devbox it says first that terminals stop when the memory is saved, and what wakes it: `ssh devbox` or the editor. In the devbox the request reaches the gateway at once, and the command prints its answer: *The gateway began the sleep at 21:40:12 UTC*, then each step, and as the memory begins to be saved its last lines, *Asleep once its memory is saved: its terminals stop then; ssh devbox or the editor wakes it* and `✓ asleep: ssh devbox or the editor wakes it`. When the storage pool has no room for the memory it says so, with the space free and needed, and changes nothing. It waits for the gateway to say the devbox is asleep, or for Incus to say it is stopped with its memory saved, then `✓ asleep at 21:40:12 UTC`. It never waits in silence: the gateway must take the request within 15 seconds and never stop answering for 30 while the sleep goes on, and an answer the command does not read fails at once; each says why, with both versions (*the gateway is devbox 1.4.0, this moi carries devbox 1.0.0: update moi*). Without a terminal nobody can say *Sleep anyway*: what keeps the devbox awake refuses the sleep at once, by name, and `--yes` sleeps whatever runs.

**What sleeping writes.** Each sleep writes the devbox's memory to the storage pool, less what is unused and what compresses away. `devbox status` has a Sleeps line with the day's count and about how much they wrote (`--json`: `sleeps.day`, `sleeps.bytesWritten`); past 100 GiB a day it warns, since an SSD wears with what is written, and a longer `--idle` writes less.

- **Once the sleeps of a day wrote 100 GiB, the devbox sleeps after twice `sleep.idle` until midnight.** The Sleeps line and the history (`devbox status --why`) say so.
- Where the drive says it (SMART, through `smartctl`), `devbox status` has a Drive line: how worn it is, what was written to it, and how long it lasts at that rate. The rate is measured over a week or more, from a note `devbox update` makes each night; before that it is the average of the drive's life.
- `devbox doctor` warns when the drive would wear out within five years, with the sleeps' part of it.

**Nobody there for six hours.** When the devbox has been awake six hours with nobody connected, your phone gets one push a day that names what keeps it awake and opens the awake page.

**A devbox that does not answer stays awake.** It may be too busy to: only `sleep.idle` of checks that were all answered, and all found nothing, puts it to sleep. After 15 minutes without an answer the health says so, and your phone gets a push.

The Rex app's own connection is not activity: an app left open does not keep the devbox awake, the agents it runs do.

**A minute before an idle sleep you are told**, wherever you are: every shell in the devbox that waits at its prompt (in Rex's terminals and every `ssh devbox`) draws one line over its prompt,

```
devbox goes to sleep in 60s (idle 5m): press any key to keep it awake
```

with its seconds counting down in place, and the prompt, with anything you had half typed, stays under it. The editor gets a bar with the same words and its seconds. A terminal where something else is in front (an agent, an editor, a pager, a build) is never written into, and neither are the editor's own terminals, which have the bar. bash draws the line; another shell shows nothing, and the editor's bar and `devbox status` still do. A key at a shell's prompt, typing in any other terminal (the second key counts there: one input alone may be the terminal reporting that its window lost the focus, and what a terminal answers its program by itself is never typing), a click or a key on the editor's page, opening a terminal, or an agent or a program that begins keeps it awake; the line and the bar then turn into `devbox was kept awake: <what did it>` where they are, and a whole idle period begins. `devbox status` and `status --why` show it as a state of its own (`warning: goes to sleep in 42s …`). A sleep you asked for yourself (`devbox sleep`) does not warn.

**Then, before its memory is saved**, the gateway runs `devbox maintain` in the devbox, which upgrades what is due ([updates.md](updates.md)): nobody is using the devbox, so nobody waits. Then it asks `devbox busy` one last time: if something runs by now, or there is no answer, the sleep is called off. All this while, **anything you do calls the sleep off at once**: a key, a click on the page's Wake it, `ssh devbox`, an agent that starts to work. Every shell at its prompt says so where the warning was: `devbox runs its maintenance, then sleeps: a key in this terminal calls it off`. A sleep you asked for yourself (`devbox sleep`) is the one that typing does not call off: a new terminal or the page's button does. The editor is back in that moment; the maintenance is never interrupted, and goes on to its end by itself.

**While its memory is saved, the sleep cannot be stopped** (Incus has no way to), and everything says so instead of going quiet:

- the shells at their prompt, before their terminals close (or stand still, in the Rex app), with the time counting down in place every few seconds: `devbox is saving its memory, then sleeps (about 1m 19s): its terminals stop then; ssh devbox or the editor wakes it`;
- the page: `Saving its memory, then it sleeps (about 1m 19s): this can't be stopped.`, and from your click or key on, at once, `Waking as soon as the save ends (about 40s).`;
- `ssh devbox`: `devbox is saving its memory, then sleeps (about 40s).`, `Press Enter to wake it as soon as the save ends, or close this.`, and after Enter at once `Waking as soon as the save ends (about 40s).`;
- an agent that begins a turn or ends a tool: its hook says `devbox is saving its memory, then sleeps (about 40s): this turn waits until it's awake again`, holds the turn, and lets it go on after the wake. Claude Code, Codex and OpenCode alike. An agent that was in the middle of a turn when a sleep you forced began to save is frozen with the devbox, not stopped: it is named in the shells' line and in `status --why` (`paused  claude on pts/3 was at work: frozen with the devbox, goes on after the wake`), and goes on from where it was when the devbox wakes.

The time is the same one everywhere: how long the save has left, by how long the last one took.

**After the wake**, a shell that was there before the sleep draws `✓ devbox is awake again (asleep 21:31–21:40 EST)` in the place of the save's line, with its prompt under it.

The devbox then wakes the moment the save ends. What each of these does in every state of a sleep is one table, in [ARCHITECTURE.md § Sleep and wake](architecture/sleep-and-wake.md).

Sleeping then stops the devbox with its memory saved to disk (`mode = "stateful"`). If that fails, the devbox is shut down cleanly instead, and the next wake is a fresh boot. Every relayed connection is closed.

**A sleep that would not fit is not tried.** Saving the memory needs that much room in the Incus storage pool the devbox is on. When the pool has less, the devbox stays awake rather than be shut down with everything that runs in it; the health says why (below), `devbox status` shows it, and `devbox doctor` says what uses the pool and how to enlarge it. The gateway looks at the pool every five minutes and again just before the stop, and the devbox sleeps by itself once there is room. It asks Incus and the server only, never the devbox.

**Tuning.** `https://<code host>/__devbox/history` (signed in) shows the last 30 wakes and the bytes per minute of the last hour next to the threshold. `mode = "off"` never sleeps; `mode = "shutdown"` shuts down instead of saving memory. A signed-in browser can put it to sleep at once with `POST /__devbox/sleep`.

### When the devbox gets another size

A size asked for with `devbox up --cpu`, `--memory` or `--disk` is given at the next sleep ([configuration.md](configuration.md#another-size)). That sleep shuts the devbox down instead of saving its memory: every terminal is told, terminals and agents end, and the next wake boots it. The history says `shut down for its new size` and the size. If Incus refuses the size, health says so and the devbox goes on with the one it had.

## What keeps it awake

A dev server you forgot keeps the devbox awake like anything else. `https://<code host>/__devbox/awake` (signed in) shows every program that does, by terminal, with its directory, how long it has run and its memory:

- **Stop** ends the program and everything it started: it is asked to end, and ended after five seconds. For an agent, and for what runs in a terminal with one, the page asks first.
- **Keep** stops the alerts about it. It still keeps the devbox awake.
- **Stop everything except agents** ends the programs in terminals without an agent.

When nothing runs, the page says when the devbox sleeps. In the devbox, `devbox awake` does the same, and so does **What keeps devbox awake…** in Rex ([phone.md](phone.md)); on the server, `devbox status` has a line for it.

When no agent is at work, you are away, and such programs have kept the devbox awake for two hours, your phone gets a push that names them and opens the page; at most one every six hours. An agent that has shown nothing new for `sleep.idle` counts as waiting for you, for this alert only. Your dotfiles' `[alerts]` sets the times.

## Health

`https://<code host>/__devbox/health` answers 200 with `"status": "ok"`, or 503 with `"status": "problem"` and one line per problem. It is computed from what the gateway knows and never touches the devbox. **Asleep is healthy.** A `HEAD` request gets the same status code and headers without the body, for dashboards that ask that way; like the `GET` it neither wakes the devbox nor counts as someone using it.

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
| `VM clock not set after its wake: <error>` | the wake from saved memory could not set the devbox's clock to the server's, in the last 30 minutes: until NTP catches up, what the devbox writes has the time it went to sleep at |
| `VM does not say whether anything runs, so it stays awake: <error>` | `devbox busy` has not answered for 15 minutes |
| `VM is up but code-server is not responding` | for more than a minute, on a devbox up at least 3 minutes |
| `the VM rejected the gateway's SSH key` | in the last 30 minutes, and no login has worked since |
| `the VM's SSH host key changed` | it is not the one `devbox up` recorded |
| `the devbox's new size was not set: <error>` | Incus refused the size asked for with `devbox up`; until another is asked for, or this one is taken back |
| `last maintenance failed: <error>` | the maintenance before the last sleep failed, in the last hour |
| `last maintenance put back <what> after a failed upgrade` | an upgrade did not pass its check and the previous version is back, in the last hour |
| `VM has not slept in 7 days, so its maintenance has not run` | the devbox has been kept awake that long |
| `VM stayed awake long past the idle limit` | idle for more than `sleep.idle` + 10 minutes |
| `no sync has succeeded in <n> h while the devbox was awake[: <error>]` | the devbox has been awake 24 hours since the last sync in which no repository failed; only the time awake counts, from the devbox itself |
| `session cleanup failed: <what>` | removing what a closed terminal made did not work; from the devbox, while it runs ([below](#what-a-session-leaves)) |
| `disk use grew outside cleanup and its limits: <size> in <n> places (devbox status in the devbox lists them)` | what grew that no session's cleanup or limit covers is past `[clean] drift_gib`; from the devbox, while it runs |
| `VM's disk is <n>% full: <n> GiB free of <n> GiB; …` | the devbox's own disk is 85% full or more; `devbox clean` in the devbox shows what takes it. It ends with each limit that could not be held and why: `; builds over its limit (<n> GiB of <n> GiB), not pruned: cargo build runs in <repository>`; from the devbox, while it runs It stays while the devbox sleeps: the disk is as full asleep, and a monitor would otherwise go up at the sleep |
| `cleanup failed: <what>` | the cleanup that asks nothing ([sync.md](sync.md#cleanup-with-nothing-asked)) could not delete, archive or remove something; it goes away with the first run that succeeds, and `devbox clean` in the devbox runs one now |
| `storage pool is nearly full: <pool> has <n> GiB free of <n> GiB` | the pool the devbox is on has less free than the devbox's memory (what the next sleep saves) and a day of heavy building (10 GiB, or a tenth of a pool under 100 GiB); it ends when half a day more is free again. Also while the devbox sleeps |

The last one says more when it applies: `at most <n> GiB` on a btrfs pool whose own count the gateway could not read, `(btrfs has no room left for metadata)`, `(the disk under the pool's file has no more)` for a pool in a file on a full disk, and `, and saving the VM's memory needs <n> GiB, so it stays awake` when a sleep does not fit. A pool that cannot be measured is not a problem here: `devbox status` shows it as unknown.

**How full a pool is** is not what `df` says on btrfs: it can refuse every write while nearly half of it looks free, because it has no room left for metadata. So on btrfs devbox goes by the file system's own count of what is unallocated and what its data and metadata chunks still hold; on ZFS, LVM and plain directories by what Incus reports. A pool that is a file (Incus's default) is also no roomier than the disk the file is on.

When the pool is nearly full and the devbox runs, the gateway also asks it to prune its caches to half their limits (`devbox clean --auto --tight`), at most every 6 hours.

These strings do not change between versions. Point an HTTP monitor (Uptime Kuma) at the URL and have it expect status 200.

## What a session leaves

Each Rex terminal is a session. What it makes is removed once the terminal is closed and nothing started from it still runs.

**A closed terminal's leftovers stop after a day.** A program still running from a Rex terminal that was closed 24 hours ago (a dev server, `qa`), or a container started from it (`docker run -d`, kept with `devbox awake keep <its name>`), is stopped, and then `devbox clean` removes what the terminal made. Never an agent at work, nor anything in its terminal, nor a program kept with `devbox awake keep <id>`. An hour before, your phone hears it: *qa-session (from a Rex terminal closed yesterday at 21:40 UTC) stops at 21:40 UTC. Keep it: `devbox awake keep 3000-30000`*. `devbox clean` and `devbox status` show what stops when, and the stop is in `devbox status --why`. Your dotfiles' `[idle] leftovers` sets the time; `"0"` never stops anything.

- **Removed**: its temporary files (every shell in a terminal has `TMPDIR` and `DEVBOX_SESSION_DIR` in `~/.local/state/devbox/sessions/<terminal>/`), what `qa` started there, and the containers, networks, volumes and images it made through Docker (each terminal's `DOCKER_HOST` labels what is created). A named volume's size is written down before it goes.
- **Kept for a week**: the agents' transcripts and per-session records, so a session can be resumed.
- **Kept under a limit**: Docker's images and build cache, cargo's downloads, `~/.cache`, pnpm's store, npm's cache, the journal and `/var/tmp`, each pruned oldest first; and Claude Code's own old versions, of which the one that runs and the one before it stay and never while a build runs; and the build output of your repositories in `~/code` (`target`, `node_modules`, `.next`, `dist`), the least recently built first, never in a repository a build runs in. A terminal left open in a repository holds nothing: only a build does, and `devbox clean` names it (`not pruned: cargo build runs in <repository>`). The limits are shares of the disk unless your dotfiles' `[clean]` says otherwise ([dotfiles.md](dotfiles.md)).
- **Kept with the worktree**: builds (`target/`, `node_modules/`). A worktree whose branch is merged, or that was left on no branch, and that holds nothing unsaved is listed by `devbox status`; a sync removes it when no program works in it, and `devbox clean --worktrees` does at once.
- **Removed once no terminal is open**: what was installed with no record of which session made it, which devbox calls **drift** and prints as `outside cleanup: …`: `npm -g`, `pip --user` and `cargo install` installs, crontab lines, containers that do not run and volumes no session made. While a terminal is open, or something a closed one started still runs, it stays, since that terminal could be using it. Each is written down first and is a change in `devbox log` whose undo is `devbox undo <number>`: the same version installed again, the line back in the crontab, a container made again from its image, a volume of that name (empty: what a volume held is gone). What you bring back is kept from then on, and `devbox clean --keep <name>` keeps one before it goes; `devbox clean --dry-run` says what would go. What your dotfiles' install script installs is your setup, and never drift.
- **Never removed**: a path that grew (a file in your home, `/tmp`), a user timer, and a container that runs. `devbox status` in the devbox lists them with the rest of the drift, with paths and sizes, and past a threshold it is a health problem. `devbox clean --keep <path>` says a path's growth is yours.
- Uncommitted changes, unpushed commits and stashes are never touched.

`devbox clean --dry-run` says what would go now. `devbox clean` runs it (a timer does every 10 minutes, and after each agent's session and each wake); it asks nothing, and is never needed. To switch the automatic cleanup off: `devbox up --cleanup off`; `--cleanup on` switches it back. The daily update keeps either.

## The gateway's own endpoints

They are never passed on to the devbox.

| Endpoint | Needs | |
|---|---|---|
| `GET`, `HEAD /__devbox/health` | nothing | above |
| `GET /__devbox/status` | nothing | the devbox's state, wake progress, idle time, typical wake time, last stop, how full the storage pool is, the gateway's version. No secrets |
| `GET /__devbox/events` | nothing | the status as a stream of server-sent events, on every change |
| `POST /__devbox/login` | the wake password | sets the wake cookie and starts a wake. Six attempts a minute per address; after 50 wrong passwords in an hour, none for 30 minutes |
| `POST /__devbox/wake`, `/sleep` | the wake cookie | JSON requests only. `/sleep` answers 409 with the reason when the devbox's memory does not fit in the storage pool |
| `POST /__devbox/keep-awake` | the wake cookie | JSON requests only. The answer of a key or a click on the editor's page to the warning of a sleep; nothing at any other time |
| `POST /__devbox/skip` | nothing | stop showing the boot screen for this wake |
| `GET`, `POST /__devbox/awake` | the wake cookie | the page above, and its buttons |
| `GET /__devbox/history` | the wake cookie | wakes and traffic, for tuning |

The wake password is asked for once per browser, for waking the devbox and for opening the editor alike; code-server asks for nothing of its own. *Sign Out* in the editor's menu forgets the browser.
