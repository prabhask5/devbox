# Updates and releases

What updates by itself:

| What | How | When |
|---|---|---|
| Your repositories and dotfiles | `devbox sync`, which never loses work ([sync.md](sync.md)) | when you run it in the devbox |
| Agent context | `devbox-context.timer` ([context.md](context.md)) | daily |
| Claude Code | updates itself | whenever it runs |
| devbox and its gateway, on the server and in the devbox | `devbox update`, from `devbox-update.timer` | daily, from between 04:00 and 05:00, as soon as nothing runs in the devbox |
| The devbox's packages, code-server, agents, the metrics agent | `devbox maintain` | before an idle sleep, at most daily |

## devbox itself

`devbox update` installs the newest release of devbox on the server:

1. It downloads the release's `SHA256SUMS`, `devbox` and `devbox-gateway` for this machine, and refuses them unless each matches its checksum; when `gh` is signed in, their build provenance is checked too (`gh attestation verify`); `devbox doctor` says whether it is.
2. It puts them in `/usr/local/lib/devbox/releases/<tag>/` beside the release in use, and points `/usr/local/lib/devbox/current` at the new one (`/usr/local/bin/devbox` runs `current/devbox`).
3. It runs the new release's `devbox up --yes`, which restarts the gateway on the new binary and puts the same `devbox` in the devbox. A devbox that is asleep is not woken for a new `devbox`: the gateway brings it into the devbox at its next wake, before the sync. Only a release that changes what is installed in the devbox beside it (its settings, services or packages) wakes it, installs that, and lets it go back to sleep when nothing uses it. At every wake the gateway compares the devbox's `devbox` with the server's by checksum and replaces one that is not the release's; `devbox status` and `devbox doctor` say when the devbox runs another devbox than the server, and `devbox up` puts it right.
4. If that fails, or the gateway is not healthy afterwards, it goes back: `current` points at the release before, the gateway restarts on it, that release's `up` runs, and the new release is removed. The result says `rolled-back`, with why.

**devbox takes no snapshot of the devbox's VM**, before an update or any `devbox up`: the devbox is rebuilt from its setup and your repositories, and the sync keeps uncommitted work in a backup ref. A snapshot of the devbox is somebody else's: it is never deleted, and `devbox doctor` names it. When the storage pool is nearly full, `devbox doctor` shows which snapshots and instances use it and how to enlarge it.

Only the release in use and the one before it are kept. `--release v1.3.0` installs that release instead of the newest (also to go back to it by hand), `--dry-run` shows what would change, `--json` prints the result. Without `--yes` it asks first.

`devbox-update.timer`, which `devbox up` installs and turns on, runs `devbox update --yes` once a day. Setting a release up changes things in a running devbox, so this run waits until the devbox sleeps, or until nothing has run in it for five minutes and you are away: an agent at work is never updated under. It looks every minute for up to 20 hours, then leaves it to the next day; `devbox status` says that it waits. A devbox that does not say what runs is waited for too. `devbox update` by hand does not wait. The last result, with when and from which release to which, is kept in `/var/lib/devbox/update.json` and shown by `devbox status`; every update, with what the new release's `devbox up` changed after it, is kept among devbox's changes, which `devbox log release` shows as "devbox updated from vX to vY" with the release's notes (and moi reads, to take its snapshot after an update and say "devbox updated from vX to vY"). With `--kuma-updates-url <push url>` given to `devbox up` (an Uptime Kuma push monitor), every update reports up or down there, so a failed update reaches you like any other alert. The gateway reports each maintenance that ran there too (below), so the monitor goes down for whichever of the two failed last.

A merge to `main` changes nothing on a server: only a release does, and the timer has it the next morning.

### From a PIN and a passkey

DevRex has a passcode of 6 to 12 digits. A PIN of before is that passcode, and goes on working. Who has only a passkey is asked once, in DevRex, to choose a passcode, and may say *Not now*. Devices stay signed in, and `devbox passkey` still works: it does what `devbox passcode` does.

### From devbox 1

devbox needs one thing devbox 1 did not have: `dev.<domain>`, with a DNS record like the editor's. Until that name leads to the server, the nightly update leaves a server of devbox 1 as it is, and `devbox status` says what it waits for. Then it installs itself like any update. What to do once: `devbox passcode` on the server, and open its link; `devbox update` at a terminal gives that link itself. On a server that moi runs, `moi devbox update` does all of it: moi gives `dev.<domain>` its address first.

Gone with devbox 1: the Rex iPhone app's connection and `devbox pair`, ntfy, the wake password, the server's own shell through the gateway, and Claude's Remote Control set by devbox. DevRex does what they did. The files they used stay for one release, so that going back works, and are removed by the next update. The devbox's VM and everything in it stay as they are.

## The devbox's maintenance

`devbox maintain` in the devbox upgrades everything that does not update itself:

1. the system's packages (`apt-get upgrade`, with the new packages an update needs, such as a kernel; nothing is removed), which covers Rex from its own repository. A new kernel is used from the next restart of the devbox: waking from sleep goes on with the one that was running;
2. code-server, when its latest release on GitHub is newer: the installed package is kept in `/var/cache/devbox/` first;
3. the agents installed with npm (`codex`, `opencode`; the list is devbox's one list of agents, which `up` and `busy` use too), each without ever leaving it missing: the new version is installed apart, must run (`codex --version`) and answer what DevRex asks of it, and only then takes the old one's place. One that cannot be upgraded keeps the version it had, and says so in the result and on your phone, once a day at most: "codex 0.51.0 couldn't be upgraded (npm: …); 0.50.0 stays";
4. the metrics agent, in a devbox that has one (`devbox up --metrics-key`): to the version of Beszel's agent that this release of devbox names, when the devbox has an older one or the download failed during `up`. The file is checked against the SHA-256 that devbox holds for it, and the version before is kept.

Claude Code updates itself: `maintain` says its version, and that it does. Then it holds the caches and build output under their limits, as `devbox clean` does, and says what it freed or that each is within its limit. Where an agent kit of yours brings the `standards` command, `standards tidy` then removes build output in `~/code` that an older version left or that nobody has built for two weeks. It also runs the cleanup that asks nothing ([sync.md](sync.md#cleanup-with-nothing-asked)): the branches GitHub deleted, what was installed outside a session, and what the archive has held for 14 days. Each package it upgrades is named, from → to, and every upgrade and trim is kept with devbox's other changes, which `devbox log` in the devbox shows. When it is not due it says when it last ran and when it runs next, in the devbox's local time, and that `devbox maintain --force` runs it now.

Then it restarts what changed and checks it: code-server must answer `/healthz`, `rex server status` must work and the metrics agent must answer as its new version, within 30 seconds. What fails goes back to the version it had. The result, with the versions before and after, is kept in `~/.local/state/devbox/maintain.json` and shown by `devbox status`; `--json` prints it. With an updates monitor (`--kuma-updates-url`), the gateway pushes each maintenance that ran to it: up when all went well, down with what was put back or why it failed.

The gateway runs it just before every idle sleep, when nobody is using the devbox ([sleep-and-wake.md](sleep-and-wake.md)); it runs at most once per `maintain.every` (24 h, from your dotfiles' `[maintain]`), and `--force` runs it anyway. A devbox kept awake for days by long agent runs is not maintained until it sleeps: after 7 days the gateway's health says so. The system's own upgrade timers are turned off, so that nothing upgrades under running work. What needs root goes through `/usr/local/sbin/devbox-root`, which does these few things and nothing else.

## Releases

Each release has:

| File | What |
|---|---|
| `install.sh` | installs that release's `devbox` on a server, after checking it against `SHA256SUMS` |
| `devbox-linux-<arch>` | the command |
| `devbox-gateway-linux-<arch>` | the gateway, with DevRex in it; the devbox gets the same file as devrexd |
| `devbox-vm-linux-<arch>.tar.gz` | the `devbox` that goes into the devbox |
| `SHA256SUMS` | of all of it; every file also has a build provenance attestation (`gh attestation verify <file> -R prabhask5/devbox --signer-workflow prabhask5/standards/.github/workflows/standards.yml`, or `prabhask5/my-standards/…` once devbox is built by that copy of it; `devbox update` takes either) |

The workflow that signs is [standards](https://github.com/prabhask5/standards)', the pipeline devbox's releases are built by, which is why the command names it.

`install.sh` puts a release where `devbox update` keeps them: `/usr/local/lib/devbox/releases/<tag>/` with both programs, `current` pointing at it, and `/usr/local/bin/devbox` running `current/devbox`. A release installed before is kept, to go back to. `devbox up` on a server with no release installs one the same way, with the same code and checks as `devbox update`, so `moi devbox up` needs no install.sh.

The latest release:

```bash
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh
```

A given one:

```bash
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo DEVBOX_VERSION=v1.0.0 sh
```

Each release's command is also on crates.io as `devbox-cli`:

```bash
cargo install devbox-cli --locked
```

Then put it where `sudo` finds it:

```bash
sudo install ~/.cargo/bin/devbox /usr/local/bin/devbox
```

What counts as the interface between versions: the gateway's `/__devbox/*` endpoints and health strings, every `--json` output, the config files, and the names of a release's files.
