# Commands and configuration

`devbox up` writes every file described here, and asks for what it needs to know: nobody has to edit one. This page says what the commands do and what the files mean.

The gateway runs on the server as `devbox-gateway.service` (its unit is `crates/devbox-core/host/devbox-gateway.service`: its own user in the `incus-admin` group, hardened). `devbox up` installs the unit, makes the user, writes the config and starts it. The binary is `/usr/local/lib/devbox/current/devbox-gateway`, from the release `install.sh` or `devbox update` installed ([updates.md](updates.md)).

## The command

```
devbox up [--domain example.com] [--dotfiles git@github.com:you/dotfiles] [options]   set it up; asks for what no option gives
devbox status            one screen: the devbox, the gateway, routing, last wake and sleep, health, versions
devbox doctor            every check, with the fix for each one that fails
devbox doctor --fix      then fixes what devbox can, asking before anything that is not safe
devbox ssh keys [add|remove] | status     the SSH keys let in, and the SSH host (ssh.md)
devbox ntfy [show|test|rotate]            where pushes to your phone go: how to subscribe, a test push, a new topic (phone.md)
devbox password wake                      change the wake password
devbox update [--release <tag>] [--dry-run] [--yes]   install the newest release, and go back if it fails (updates.md)
devbox down [--dry-run] [--yes]           remove what `up` made; the devbox is kept unless you type its name when asked
```

In the devbox:

```
devbox sync [--repo <name>] [--list]      every repository current, never losing work (sync.md)
devbox context                            the developer context for agents (context.md)
devbox status                             versions, the last sync and maintenance, what keeps it awake
devbox busy                               whether anything runs that should keep the devbox awake
devbox awake                              what keeps it awake; `stop <id>`, `stop --leftovers` and `keep <id>`
devbox wake [--now <unix seconds>]        after a wake: set the clock, then sync
devbox maintain [--force]                 upgrade packages, Rex, code-server and agents, if due (updates.md)
devbox clean [--dry-run] [--worktrees] [--keep <path>]   remove what closed terminals made, keep caches under their limits (sleep-and-wake.md)
devbox undo [<number>]                 bring back what the cleanup took away; alone, list it (sync.md)
devbox alerts [test]                      push agent alerts to your phone (phone.md)
devbox dotfiles check [<dir>] [--deep] [--offline] [--json]   what is wrong with your dotfiles, one line each; exits 1 if anything (dotfiles.md)
```

`status`, `doctor`, `ssh keys`, `ssh status`, `ntfy`, `update`, `sync`, `busy`, `wake` and `maintain` take `--json`. That output is stable: other tools read it, the gateway among them.

`devbox busy --json` is one line: `{"busy": true, "idle_secs": 0, "reasons": [{"comm": "claude", "kind": "terminal", "pid": 4242, "tty": "pts/3"}], "v": 1}`. A reason's `kind` is `terminal`, `background`, `process` or `load`. `idle_secs` counts from the last time it was busy, by the devbox's uptime. `programs` has what can be stopped, each with its `id`, `name`, `dir`, `terminal`, `age_secs`, `rss_kb` and whether it is an `agent`, and `alerts` the times of your dotfiles' `[alerts]`. When it cannot tell what runs it prints nothing and exits with 2.

`devbox wake --json` prints a `clock` line (`drift_ms`, `fixed`, and `error` when it could not be set), then the lines of `devbox sync --json` (or a `joined` line and the results of the sync that was already running), then a `result` line with `ok` and `took_ms`. `tests/fixtures/contracts/` has examples of both.

### `devbox up`

`up` asks for its settings, shows a plan, asks whether to apply it, and applies it step by step. Each step looks at what is there, says what it will change, changes it and checks it. Running it again with the same options changes nothing.

**What it asks.** At a terminal, `up` asks for each setting no option gives, before it shows the plan:

| | |
|---|---|
| The domain | the editor will be at `code.<domain>` and SSH at `devbox.<domain>` |
| The user in the devbox | proposed: the user who ran `sudo` |
| Your dotfiles repository | Enter skips it, and the devbox gets no shell, editor or agent setup of yours until `devbox up --dotfiles <git url>` |
| The size of the devbox's VM | vCPUs, memory and disk, as `3 5GiB 60GiB`; only when `up` will create the devbox |

The first time, they come one after the other ("2 of 4"). Each says what it is, where its value is found and what it is now; Enter takes that. An answer that does not work is asked for again, with the reason, and `back` returns to the question before. On a server that is set up, one line shows what is set: type a name (`domain`, `user`, `dotfiles`) to change that one, or Enter to go on. `--yes`, `--dry-run` and a run without a terminal ask nothing: they need `--domain` the first time and otherwise use what is set.

**What is already there.** `up` changes and removes what devbox made, and nothing else without asking. If an Incus instance with the name devbox wants (`devbox`, or `--instance`) is on the server and devbox did not make it, `up` asks whether to set it aside: it is shut down and renamed `<name>-old`, gives up its fixed address if that is the one devbox wants, and devbox creates the devbox's VM. Nothing in it is deleted, and `incus start <name>-old` starts it again. Answering no, `--yes` and a run without a terminal stop with nothing changed; `--instance <other name>` creates devbox's VM beside it. A Traefik file where devbox would write its own, which devbox did not write, also stops `up`: move it away, or pass `--traefik-file`.

| Step | What happens |
|---|---|
| Preflight | root; Incus 6.0 or newer reachable; Traefik's dynamic directory (Dokploy's is found) and its Docker network (found from Traefik's container); the firewall manager; the gateway's ports free (`--ssh-port`, `--http-port` move them); a release installed; no instance or routing file in devbox's place that devbox did not make |
| Gateway user and keys | makes the system user `devbox-gateway` (in `incus-admin`) and its SSH keys |
| Secrets | asks for the wake password (or reads `--wake-password-file`), stores its argon2id hash, and generates the cookie secret. Secrets that exist are kept |
| The devbox's VM | creates the Incus instance with stateful stop on, disk reserved for the memory (on a btrfs pool a limit of twice the disk, so that its writes do not fail), autostart off and a fixed address on the bridge; a devbox of devbox's that is there keeps its disk and gets only those settings |
| Provisioning | installs into the devbox: base packages, code-server, the agents you selected, the same `devbox` as the server's release, the context timer, Rex, the alerts service; authorizes the gateway's SSH key. |
| Dotfiles | with `--dotfiles`: clones the repository and applies it ([dotfiles.md](dotfiles.md)) |
| ntfy | writes `/etc/devbox/ntfy.toml` (a new unguessable topic on ntfy.sh unless `--ntfy-url`/`--ntfy-topic` say otherwise) and copies it into the devbox |
| Server config | writes `/etc/devbox/devbox.toml`, and from it `/etc/devbox/gateway.toml`, which the gateway picks up without a restart |
| Gateway service | installs `devbox-gateway.service` and `devbox-update.timer`, turns them on, and restarts the gateway when the release changed |
| Routing | writes a Traefik dynamic file that routes the editor's host name to the gateway, with the TLS settings of an existing router for the same host. `--routing none` prints what to route instead |
| Firewall | lets the internet reach the gateway's SSH port (2222) and Traefik's network reach its HTTP port, and nothing else, through your firewall manager (`--firewall ufw\|nftables\|moi\|none`; found out when not given). `none` changes nothing and says what to allow |
| Verify | asks `https://<code host>/__devbox/health` through the public path. A problem of the gateway's (its config, Incus, the devbox's SSH keys) fails it; what the devbox went through (a failed wake, sleep or maintenance, a long time awake) is shown and does not. When it fails, the steps before it are in place, `moi devbox` still makes its DNS record and monitor, and a server behind Cloudflare Access is named as such |

Options:

| Option | Default | |
|---|---|---|
| `--domain` | asked for the first time | |
| `--code-host`, `--ssh-host` | `code.`, `devbox.` + domain | |
| `--instance` | `devbox` | the Incus instance |
| `--cpu`, `--memory`, `--disk` | `3`, `5GiB`, `60GiB` | the size of the devbox, a new one's or another for the one that is there ([below](#another-size)) |
| `--now` | at the next sleep | restart the devbox now for another size |
| `--image` | `images:ubuntu/26.04/cloud` | |
| `--user` | the user who ran `sudo` | the devbox's user |
| `--dotfiles <git url>` | | |
| `--idle` | `5m` | |
| `--no-agents claude,codex,opencode` | | agents not to install |
| `--routing`, `--traefik-file` | `traefik-file`; the file from the last run, else found | how the hosts reach the gateway, and the file devbox writes its routes into. Found from the running container of Traefik's image: `devbox.yml` in the directory its file provider watches (its `--providers.file.directory`, else the `directory` in its static configuration) |
| `--ssh-port`, `--http-port` | `2222`, `8080` | the gateway's ports on the server, when something else has one |
| `--firewall` | found | |
| `--ssh-keys <file>` | your `authorized_keys` | keys for the devbox, and the first keys let through the gateway's SSH server |
| `--github-token-from gh\|env` | | fail unless the server has a GitHub token. Without it, a token that is found (`GITHUB_TOKEN`, `GH_TOKEN`, `/etc/devbox/github-token`, `gh auth token`) signs `gh` in inside the devbox, for repository sync and updates, and none is said in the plan and the summary. On a terminal without `--yes`, `up` asks for one when none is found, when GitHub no longer accepts the one there is, and when a classic token lacks a scope agents need for pull requests (`repo`, `workflow`, `read:org`), and keeps it in `/etc/devbox/github-token` (mode 0600) |
| `--kuma-monitor <name>` | | prints how to point that Uptime Kuma monitor at the health URL |
| `--metrics-key <public key>` | | installs the metrics agent in the devbox for a Beszel hub: the hub's public key, one `ssh-ed25519 …` line (below) |
| `--no-metrics` | | removes the metrics agent from the devbox |
| `--host-shell`, `--no-host-shell` | off; kept until changed | the server's own shell in the Rex app, as `host@devbox.<domain>` ([phone.md](phone.md#the-servers-own-shell)) |
| `--host-shell-key <public key>` | | a key that may reach the server's own shell (more than once for several); asked for at a terminal when none is there |
| `--host-user <name>` | the user who ran `sudo` | your user on the server, whom the server's own shell logs in as; never root |
| `--cleanup on\|off` | `on` | whether closed terminals' things are removed and caches pruned by a timer in the devbox; kept until changed ([sleep-and-wake.md](sleep-and-wake.md#what-a-session-leaves)) |
| `--kuma-updates-url <url>` | | an Uptime Kuma push monitor every `devbox update` reports to |
| `--traefik-network <name>` | the one from the last run, else found | the Docker network Traefik is on; the gateway listens on this server's address there. Found from Traefik's container (one running a `traefik` image, else one that mounts the routing file's directory): its `bridge` network, or among several, the one shared with the most containers Traefik routes to. An overlay network, such as Dokploy's `dokploy-network` under Docker Swarm, gives the server no address and is never chosen |
| `--ntfy-url`, `--ntfy-topic`, `--ntfy-token-file` | `https://ntfy.sh`, a new topic | where pushes to your phone go ([phone.md](phone.md)) |
| `--release <tag>`, `--binaries <dir>` | | which build goes into the devbox. Without either, the devbox gets the release the server runs ([updates.md](updates.md)). On a server with no release, `--release` is also the one installed there (else the newest final release) |
| `--no-install` | | on a server with no release, stop instead of installing one as install.sh does |
| `--dry-run`, `--yes` | | show the plan only; ask nothing and apply |

What decides how the devbox is built (user, CPU, memory, disk, image, agents, dotfiles) is saved in the `[provision]` section of the server's config. An option you do not give keeps what is saved, so `devbox up` with no options rebuilds the same devbox.

**The metrics agent.** A [Beszel](https://beszel.dev) hub that you run elsewhere can show the devbox's CPU, memory, disk, containers and services. `devbox up --metrics-key '<the hub's public key>'` installs Beszel's agent in the devbox as `devbox-metrics.service`, listening on port 45876 of the devbox's address for that hub and nobody else; the hub, and the way from it to that port, are yours to set up. Without the option devbox installs nothing and says nothing about it. Once given, the key is kept, so later runs and a rebuilt devbox have the agent again; the same option with another key changes it, and `--no-metrics` takes the agent out of the devbox with its service, its user and its state.

- The key must be one ed25519 public key; anything else is refused with the reason, and a comment after the key is dropped.
- The agent runs as its own user `devbox-metrics`, which has no login and is in the groups `docker` and `systemd-journal`, to see containers and services. A member of `docker` can become root in the devbox ([security.md](security.md)).
- The agent's version is the one this release of devbox names, checked by its SHA-256. `devbox maintain` brings a devbox to it ([updates.md](updates.md)); the agent never updates itself.
- If something else already listens on port 45876 in the devbox (an agent installed by hand, say), `up` names it, and the timer that updates it if one does, installs nothing and goes on with everything else. At a terminal it then asks whether to stop and disable it and its timer (their files stay) and install devbox's agent; with `--yes` or nobody to answer, it says what it would ask, and `devbox doctor --fix` asks it.
- If the agent cannot be downloaded, `up` says so and goes on; `devbox maintain` in the devbox tries again.
- The hub's questions do not keep the devbox awake. While the devbox sleeps the agent does not answer, and answers again after the wake.

#### Another size

`devbox up --cpu 4 --memory 8GiB --disk 100GiB` gives the devbox that is there another size; name only what should change.

- **When.** Incus gives a VM its size when it starts, and memory that was saved cannot be restored into another size. So the devbox is shut down for it: at its next sleep, or at once with `--now`. At a terminal `up` asks which. Terminals and agents end with a shutdown; until then nothing changes, `devbox status` says what waits, and `devbox up` with the size it has takes it back.
- **`--disk auto`** works out the disk with which the server's own disk is 85% full when the devbox's is.
- **Checked first:** the server's CPUs, the memory its own programs leave, and the room on its disk; what does not fit is refused with what does. When the storage pool is a file and too small, `up` makes it larger, as a line of the plan.
- **A disk is never made smaller.** More memory means that each sleep writes more to the server's disk.
- `devbox doctor` names a size when the devbox's disk is over 85% full.

### `devbox down`

Removes what `up` made on the server, and puts nothing back. It shows the list first:

| Removed | Kept |
|---|---|
| the gateway's service and the daily update's timer | the devbox, unless you ask (below) |
| the Traefik file `up` wrote | `/var/lib/devbox/gateway/`: the gateway's SSH keys, which your computers pin, and the wake history |
| the firewall rule, through the manager that put it in force | `/etc/devbox/authorized_keys`: the keys let in over SSH |
| the gateway's key in the devbox, and the metrics agent if it has one | `/etc/devbox/secrets.toml`: the wake password's hash |
| `/etc/devbox/devbox.toml` and `gateway.toml` | `/etc/devbox/ntfy.toml`, and a GitHub token you gave |
| the user `devbox-gateway` | the installed release |
| with the server's own shell, the gateway's key in your `~/.ssh/authorized_keys` and its key file | `/etc/devbox/host_authorized_keys`; Rex's server on the server, unless you say otherwise when asked |

What is kept is what a later `devbox up` needs to bring SSH and the editor back as they were: the same host key, the same computers let in, the same password.

Then it asks about the devbox's VM, with everything on it: "Type devbox to delete it:", or Enter to keep it. Only the name deletes it. `--yes` and a run without a terminal keep the devbox; `--dry-run` shows the list and asks nothing. A devbox that is kept is an ordinary Incus instance, and a later `devbox up` uses it again. A devbox that sleeps is not woken by `down`: a metrics agent stays in it, and the list says so. There it answers nobody without the hub's private key.

### `devbox doctor`

Checks, each with what to do when it fails: Incus reachable; config and secrets valid and private; the instance exists, can be stopped with its memory saved and has room for it; the firewall rule is in force; the route for the editor exists and its name resolves; the devbox accepts the gateway's key and its host key is the recorded one; health is ok through the public host; from the internet's side, the SSH host's DNS record is this server's public address and port 22 there answers with the gateway's host key (skipped, and said so, when this server cannot reach its own public address); and in the devbox: code-server and the context timer run, each agent is installed, the last sync and context run, and your dotfiles are clean and pushed, and the last check of them found nothing; each agent kit is fetched (a kit that is not is a warning, which fails nothing); with a metrics agent, that it runs and answers as the version this release names; with the server's own shell, that the server's sshd answers on 127.0.0.1:22 with the host key `up` recorded, that your user on the server has the gateway's key, that Rex's server is installed for them and that a key may use it. Two warnings come from the devbox: what of your dotfiles waits for `devbox up` on the server (packages, a changed `install` script), with the command and your dotfiles' URL written out; and agent hook entries that run a file that is not there.

Each fix says where to type it, on the server or in the devbox, and the whole command, with your domain, addresses and user filled in. A plain `doctor` ends with how many of them devbox can run itself. `devbox doctor --fix` runs those: at once what loses nothing and needs no decision (turning on the context timer, a sync, restarting code-server, making the secrets private again, the context, the metrics agent's download), after a question each what could stop something or is yours (restarting Docker, installing into the devbox again, removing your broken hook entries, a btrfs balance), and `devbox up` through its own plan, which shows what it would change and asks. Then it checks again and shows the result. What only you can do (a DNS record, the router, an app) stays a line saying where and what.

## Files on the server

| Path | What |
|---|---|
| `/etc/devbox/devbox.toml` | the server's config, below: what `devbox up` set up and how |
| `/etc/devbox/gateway.toml` | what the gateway reads, written by `up` from `devbox.toml`, below |
| `/etc/devbox/secrets.toml` | the wake password's hash and the cookie secret. Mode 0600. The gateway refuses a secrets file others can read |
| `/etc/devbox/authorized_keys` | the keys the gateway's SSH server lets in, written by `devbox ssh keys` ([ssh.md](ssh.md)). Root's, mode 0640, readable by the gateway's group |
| `/etc/devbox/host_authorized_keys` | with the server's own shell: the keys that may reach the server as `host@`, written by `devbox ssh keys --host`. Root's, mode 0640, as the devbox's list |
| `/etc/devbox/ntfy.toml` | where pushes to your phone go ([phone.md](phone.md)), optional. Mode 0600: on a public ntfy server the topic is the secret |
| `/etc/devbox/resize.json` | another size for the devbox, which the gateway gives it at its next sleep ([above](#another-size)). Root's, mode 0640 |
| `/var/lib/devbox/gateway/` | the gateway's state: wake history, the last stop, traffic of the last hour, and `ssh/` (its own SSH keys and when each of yours was last used) |
| `/var/lib/devbox/provisioned.json` | what `up` installed into the devbox, so an unchanged run installs nothing |
| `/var/lib/devbox/update.json` | the last `devbox update`: when, from and to which release, and how it went |
| `/usr/local/lib/devbox/releases/<tag>/`, `current` | `devbox` and `devbox-gateway` of the release in use and the one before; `/usr/local/bin/devbox` runs `current/devbox` |
| `/etc/systemd/system/devbox-gateway.service`, `devbox-update.{service,timer}` | the gateway, and the daily update |

### `/etc/devbox/devbox.toml`

```toml
version = 1
instance = "devbox"                 # Incus instance name
domain = "example.com"

[hosts]                             # defaults: code.<domain>, devbox.<domain>
code = "code.example.com"
ssh = "devbox.example.com"

[vm]
address = "10.77.0.10"              # its fixed address on the Incus bridge
code_port = 8080
ssh_port = 22
ssh_host_key = "ssh-ed25519 AAAA…"  # the devbox's SSH host key, recorded by `devbox up`; the gateway pins it
devbox = "/usr/local/lib/devbox/releases/v1.1.0/devbox"   # the release the devbox runs, which the gateway brings in at a wake

[sleep]
idle = "5m"                         # quiet time before the devbox is put to sleep
min_up = "10m"                      # never sleep sooner than this after a wake
mode = "stateful"                   # stateful (memory saved) | shutdown | off
activity_bytes_per_min = 4096       # traffic below this in a minute is not activity

[gateway]
listen = "172.18.0.1:8080"          # on Traefik's network; set by `devbox up`
ssh_listen = ":2222"                # the SSH server's TCP port; "" turns it off
sync_wait = "90s"                   # how long a wake waits for the repository sync

[routing]
provider = "traefik-file"           # traefik-file | none
file = "/etc/traefik/dynamic/devbox.yml"   # beside the files Traefik watches
entrypoint = "websecure"
service_url = "http://172.18.0.1:8080"   # the gateway, on Traefik's Docker network
network = "proxy"                   # that network

[firewall]
manager = "ufw"                     # what `devbox up` put the rule in force with: ufw | nftables | moi | none

[monitor]
updates_url = "https://kuma.example.com/api/push/FAKE"   # optional: where `devbox update` reports

[provision]                         # how `devbox up` built the devbox, so it can build it again
user = "dev"
cpu = 3
memory = "5GiB"
disk = "60GiB"
image = "images:ubuntu/26.04/cloud"
agents = ["claude", "codex", "opencode"]
dotfiles = "git@github.com:you/dotfiles"   # optional
cleanup = false                     # only after `devbox up --cleanup off`

[metrics]                           # only after `devbox up --metrics-key`
key = "ssh-ed25519 AAAA…"           # the Beszel hub's public key, which the agent in the devbox lets in

[host_shell]                        # only after `devbox up --host-shell`
user = "you"                        # your user on the server, whom the server's own shell logs in as
address = "127.0.0.1:22"            # the server's own sshd
ssh_host_key = "ssh-ed25519 AAAA…"  # its host key, recorded by `up`: the gateway accepts no other
```

### `/etc/devbox/gateway.toml`

```toml
version = 1
instance = "devbox"                 # Incus instance name
user = "dev"                        # your user in the devbox, whom the gateway's SSH logs in as

[vm]
address = "10.77.0.10"
code_port = 8080
ssh_port = 22
ssh_host_key = "ssh-ed25519 AAAA…"  # pinned: the gateway accepts no other
devbox = "/usr/local/lib/devbox/releases/v1.1.0/devbox"   # optional: brought into a devbox that slept through an update, at its next wake

[http]
listen = "172.18.0.1:8080"          # where Traefik reaches it; not reachable from outside (default 127.0.0.1:8080)
host = "code.example.com"           # the editor's host name, shown in an SSH terminal during a wake

[ssh]
listen = ":2222"                    # faces the internet; "" turns SSH off
wake_timeout = "180s"               # how long an SSH connection waits for a wake

[sleep]                             # as in devbox.toml
idle = "5m"
min_up = "10m"
mode = "stateful"
activity_bytes_per_min = 4096

[wake]
sync_wait = "90s"                   # how long a wake waits for the repository sync; the sync goes on after

[host_shell]                        # only with the server's own shell, as in devbox.toml

[monitor]                           # optional, from devbox.toml's [monitor]
updates_url = "https://kuma.example.com/api/push/FAKE"   # where the devbox's maintenance is reported
```

The gateway checks `gateway.toml`, `secrets.toml` and `ntfy.toml` for changes every two seconds and applies a change without dropping connections: the devbox's address and ports, sleep settings, the instance name, the push settings and all secrets take effect at once. Only the listen addresses need a restart. **An edit that is not valid never replaces a config that works**: the previous settings stay in force and the health says `config invalid: …`.

Every problem in a file is reported, with where it is:

```
gateway.toml: sleep.mode: expected one of: stateful, shutdown, off
gateway.toml: vm.address: required
gateway.toml: vm.code_port: expected an integer between 1 and 65535
```

A key devbox does not know is a warning, not an error, so a file written by a newer devbox still loads.

## Files in the devbox

| Path | What |
|---|---|
| `~/.local/lib/devbox/releases/<version>/`, `current` | `devbox`; earlier versions are kept for going back |
| `~/.local/state/devbox/` | `sync.log`, `last-sync.json`, `sync.lock` while a sync runs, `maintain.json`, `busy-since-boot`, `agents-quiet.json`, `awake-kept.json`, `kits.json` and `tools.json` (what the kits and `[vm] mise`/`rust` added), `dotfiles-check` (the problems the last check found) |
| `~/.config/systemd/user/devbox-context.*` | the context service and its timer |
| `~/.config/systemd/user/devbox-alerts.service` | the alerts service ([phone.md](phone.md)) |
| `~/.config/systemd/user/devbox-sync.*`, `devbox-clean.*`, `devbox-docker-proxy.service` | the hourly sync, the cleanup of sessions, and each terminal's Docker socket |
| `~/.local/state/devbox/sessions/` | a record and a directory per terminal ([sleep-and-wake.md](sleep-and-wake.md#what-a-session-leaves)); `clean.json`, `clean.log`, `drift.json` beside it |
| `~/.config/devbox/AGENTS.md`, `~/.local/share/devbox/` | the machine instructions every agent reads, `qa` and devbox's skills, and the agent kits in `kits/<name>` ([dotfiles.md](dotfiles.md)) |
| `~/.config/devbox/cleanup`, `keep` | cleanup switched off by `up --cleanup off`; what `devbox clean --keep` marked as yours, and what `devbox undo` brought back |
| `~/.local/state/devbox/undo/`, `cleanup-failed.json` | what the cleanup wrote down before it took something away, one numbered file each, for `devbox undo`; the cleanups that failed last, for the health problem |
| `~/.config/devbox/ntfy.toml` | where pushes go; mode 0600 |
| `~/.config/rex/devbox.lua`, `init.lua` | devbox's Rex actions, and the file that loads them and yours |
| `/usr/local/sbin/devbox-set-clock`, `/usr/local/sbin/devbox-root` | what the user may run as root (`/etc/sudoers.d/devbox`): setting the clock, and the upgrades of `devbox maintain`, the metrics agent's among them |
| `/etc/systemd/system/devbox-metrics.service`, `/etc/devbox/metrics.env`, `/usr/local/lib/devbox-metrics/`, `/var/lib/devbox-metrics/` | the metrics agent, with `devbox up --metrics-key`: its unit, the hub's key, the agent's versions (`current` is the one in use, the one before is kept) and its state |
| `/var/cache/devbox/` | code-server packages, the installed one kept to go back to |
| `/var/lib/devbox/apt-timers` | which of the system's upgrade timers were on before devbox turned them off |
| `~/code/<repo>` | your repositories |
| `~/dotfiles` | your dotfiles, if you gave any |

## Environment

| Variable | Read by | |
|---|---|---|
| `DEVBOX_CODE_DIR` | `devbox sync`, `devbox context` | instead of `~/code` |
| `DEVBOX_STATE_DIR` | the same | instead of `~/.local/state/devbox` |
| `DEVBOX_DOTFILES` | `devbox context`, `busy`, `awake`, `maintain`, `alerts` | instead of `~/dotfiles` |
| `DEVBOX_NTFY` | `devbox alerts` | instead of `~/.config/devbox/ntfy.toml` |
| `DEVBOX_PROC` | `devbox busy`, `awake` | instead of `/proc` |
| `GITHUB_TOKEN`, `GH_TOKEN` | `devbox sync`, `devbox context`, `devbox up` | else `/etc/devbox/github-token` (on the server), else what `gh auth token` prints |
| `DEVBOX_VERSION`, `DEVBOX_INSTALL_DIR`, `DEVBOX_LIB_DIR` | `install.sh` | a release other than the latest (a tag such as `v1.0.0`); where the `devbox` link goes instead of `/usr/local/bin`; where releases go instead of `/usr/local/lib/devbox` |
| `DEVBOX_UPDATE_WAIT` | `devbox update` | when set, wait until nothing runs in the devbox (`devbox-update.service` sets it) |
| `DEVBOX_RELEASES_URL` | `devbox update` | where releases are downloaded from instead of GitHub |
| `DEVBOX_GITHUB_GIT` | `devbox sync`, `devbox agents`, `devbox dotfiles check` | where `github:` kits are fetched from instead of `https://github.com/` |
