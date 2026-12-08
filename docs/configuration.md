# Commands and configuration

`devbox up` writes every file described here; you rarely edit one by hand. This page says what the commands do and what the files mean.

The gateway runs on the host as `devbox-gateway.service` (its unit is `crates/devbox-core/host/devbox-gateway.service`: its own user in the `incus-admin` group, hardened). `devbox up` installs the unit, makes the user, writes the config and starts it. The binary is `/usr/local/lib/devbox/current/devbox-gateway`, from the release `install.sh` or `devbox update` installed ([updates.md](updates.md)).

## The command

```
devbox up --domain example.com [--dotfiles git@github.com:you/dotfiles] [options]
devbox status            one screen: VM, gateway, routing, last wake and sleep, health, versions
devbox doctor            every check, with the fix for each one that fails
devbox ssh keys [add|remove] | status     the SSH keys let in, and the SSH host (ssh.md)
devbox ntfy [show|test|rotate]            where pushes to your phone go: how to subscribe, a test push, a new topic (phone.md)
devbox password wake                      change the wake password
devbox update [--release <tag>] [--dry-run] [--yes]   install the newest release, and go back if it fails (updates.md)
devbox down [--destroy] [--dry-run]       put back what `up` replaced; the VM is kept unless --destroy
```

In the VM:

```
devbox sync [--repo <name>] [--list]      every repository current, never losing work (sync.md)
devbox context                            the developer context for agents (context.md)
devbox status                             versions, the last sync and maintenance, what keeps it awake
devbox busy                               whether anything runs that should keep the VM awake
devbox awake                              what keeps it awake; `stop <id>`, `stop --leftovers` and `keep <id>`
devbox wake [--now <unix seconds>]        after a wake: set the clock, then sync
devbox maintain [--force]                 upgrade packages, Rex, code-server and agents, if due (updates.md)
devbox alerts [test]                      push agent alerts to your phone (phone.md)
```

`status`, `doctor`, `ssh keys`, `ssh status`, `ntfy`, `update`, `sync`, `busy`, `wake` and `maintain` take `--json`. That output is stable: other tools read it, the gateway among them.

`devbox busy --json` is one line: `{"busy": true, "idle_secs": 0, "reasons": [{"comm": "claude", "kind": "terminal", "pid": 4242, "tty": "pts/3"}], "v": 1}`. A reason's `kind` is `terminal`, `background`, `process` or `load`. `idle_secs` counts from the last time it was busy, by the VM's uptime. `programs` has what can be stopped, each with its `id`, `name`, `dir`, `terminal`, `age_secs`, `rss_kb` and whether it is an `agent`, and `alerts` the times of your dotfiles' `[alerts]`. When it cannot tell what runs it prints nothing and exits with 2.

`devbox wake --json` prints a `clock` line (`drift_ms`, `fixed`, and `error` when it could not be set), then the lines of `devbox sync --json` (or a `joined` line and the results of the sync that was already running), then a `result` line with `ok` and `took_ms`. `tests/fixtures/contracts/` has examples of both.

### `devbox up`

`up` shows a plan, asks, and applies it step by step. Each step looks at what is there, says what it will change, changes it and checks it. Whatever it replaces is copied to `/var/lib/devbox/backup/<timestamp>/` first. Running it again with the same options changes nothing.

| Step | What happens |
|---|---|
| Preflight | root; Incus 6.0 or newer reachable; Traefik's dynamic directory (Dokploy's is found) and its Docker network (found from Traefik's container); the firewall manager; the gateway's ports free; a release installed; devbox v1's gateway no longer running (see below) |
| Gateway user and keys | makes the system user `devbox-gateway` (in `incus-admin`) and its SSH keys |
| Secrets | asks for the wake password (or reads `--wake-password-file`), stores its argon2id hash, and generates the cookie secret. Secrets that exist are kept |
| VM | creates the Incus instance, or adopts yours with `--adopt` ([adopting-an-existing-vm.md](adopting-an-existing-vm.md)); turns on stateful stop, reserves disk for the memory, turns autostart off, gives it a fixed address on the bridge |
| Provisioning | installs into the VM: base packages, code-server, the agents you selected, the same `devbox` as the host's release, the context timer, Rex, the alerts service; authorizes the gateway's SSH key. What devbox v1 ran in the VM (its hub, tmux and update units, its agent hooks) is turned off and kept in `~/.local/state/devbox/v1/` |
| Dotfiles | with `--dotfiles`: clones the repository and applies it ([dotfiles.md](dotfiles.md)) |
| ntfy | writes `/etc/devbox/ntfy.toml` (a new unguessable topic on ntfy.sh unless `--ntfy-url`/`--ntfy-topic` say otherwise) and copies it into the VM |
| Host config | writes `/etc/devbox/devbox.toml`, and from it `/etc/devbox/gateway.toml`, which the gateway picks up without a restart |
| Gateway service | installs `devbox-gateway.service` and `devbox-update.timer`, turns them on, and restarts the gateway when the release changed |
| Routing | writes a Traefik dynamic file that routes the editor's host name to the gateway, with the TLS settings of an existing router for the same host. `--routing none` prints what to route instead |
| Firewall | lets the internet reach the gateway's SSH port (2222) and Traefik's network reach its HTTP port, and nothing else, through your firewall manager (`--firewall host-firewall\|ufw\|nftables\|moi\|none`; found out when not given). `none` changes nothing and says what to allow |
| Verify | asks `https://<code host>/__devbox/health` through the public path. A problem of the gateway's (its config, Incus, the VM's SSH keys) fails it; what the VM went through (a failed wake, sleep or maintenance, a long time awake) is shown and does not. When it fails, the steps before it are in place, `moi devbox` still makes its DNS record and monitor, and a host behind Cloudflare Access is named as such |

Options:

| Option | Default | |
|---|---|---|
| `--domain` | required the first time | |
| `--code-host`, `--ssh-host` | `code.`, `devbox.` + domain | |
| `--instance` | `devbox` | the Incus instance |
| `--adopt` | | use an existing instance; never recreate it |
| `--cpu`, `--memory`, `--disk` | `3`, `5GiB`, `60GiB` | |
| `--image` | `images:ubuntu/26.04/cloud` | |
| `--user` | the user who ran `sudo` | the VM's user |
| `--dotfiles <git url>` | | |
| `--idle` | `15m` | |
| `--no-agents claude,codex,opencode` | | agents not to install |
| `--routing`, `--traefik-file` | `traefik-file`, found | |
| `--firewall` | found | |
| `--ssh-keys <file>` | your `authorized_keys` | keys for the VM, and the first keys let through the gateway's SSH server |
| `--github-token-from gh\|env` | | fail unless the host has a GitHub token. Without it, a token that is found (`GITHUB_TOKEN`, `GH_TOKEN`, `/etc/devbox/github-token`, `gh auth token`) signs `gh` in inside the VM, for repo sync and updates, and none is said in the plan and the summary. On a terminal without `--yes`, `up` asks for one when none is found, when GitHub no longer accepts the one there is, and when a classic token lacks a scope agents need for pull requests (`repo`, `workflow`, `read:org`), and keeps it in `/etc/devbox/github-token` (mode 0600) |
| `--kuma-monitor <name>` | | prints how to point that Uptime Kuma monitor at the health URL |
| `--kuma-updates-url <url>` | | an Uptime Kuma push monitor every `devbox update` reports to |
| `--traefik-network <name>` | the one from the last run, else found | the Docker network Traefik is on; the gateway listens on this host's address there. Found from Traefik's container (Dokploy's `dokploy-traefik`, else one running a `traefik` image, else one that mounts the routing file's directory): its `bridge` network, or among several, the one shared with the most containers Traefik routes to. An overlay network, such as Dokploy's `dokploy-network` under Docker Swarm, gives the host no address and is never chosen |
| `--ntfy-url`, `--ntfy-topic`, `--ntfy-token-file` | `https://ntfy.sh`, a new topic | where pushes to your phone go ([phone.md](phone.md)) |
| `--release <tag>`, `--binaries <dir>` | | which build goes into the VM. Without either, the VM gets the release the host runs ([updates.md](updates.md)). On a host with no release, `--release` is also the one installed there (else the newest final release) |
| `--no-install` | | on a host with no release, stop instead of installing one as install.sh does |
| `--no-snapshot` | | do not snapshot an existing VM before changing it |
| `--keep-snapshot-schedule` | | leave an existing VM's `snapshots.schedule` as it is |
| `--dry-run`, `--yes` | | show the plan only; do not ask |

What decides how the VM is built (user, CPU, memory, disk, image, agents, dotfiles) is saved in the `[provision]` section of the host config. An option you do not give keeps what is saved, so `sudo devbox up` with no options rebuilds the same VM.

### Coming from devbox v1

`devbox up` converts a v1 host in place: the config, secrets, wake history and VM are kept and used. v1's gateway ran as a Dokploy app (the Docker container `devbox-gateway`); while it runs, preflight stops and says to delete that app in Dokploy first, since the new gateway takes over its route and port. v1's keys in `devbox.toml` that v2 no longer has (`hosts.agents`, `vm.hub_port`, `[deploy]`) are dropped.

### `devbox down`

Restores every file `up` replaced and removes the ones it created, takes back the firewall rule, puts the instance's Incus configuration back and removes the gateway's key from the VM. The VM stays, as a plain Incus VM, unless you pass `--destroy`. The gateway's SSH keys (in its state directory) and the keys it lets in (`/etc/devbox/authorized_keys`) stay, so a later `up` brings SSH back unchanged. `--dry-run` lists all of it and changes nothing.

### `devbox doctor`

Checks, each with what to do when it fails: Incus reachable; config and secrets valid and private; the instance exists, can be stopped with its memory saved and has room for it; the firewall rule is in force; the route for the editor exists and its name resolves; the VM accepts the gateway's key and its host key is the recorded one; health is ok through the public host; from the internet's side, the SSH host's DNS record is this host's public address and port 22 there answers with the gateway's host key (skipped, and said so, when this host cannot reach its own public address); and in the VM: code-server and the context timer run, each agent is installed, the last sync and context run, and your dotfiles are clean and pushed.

## Files on the host

| Path | What |
|---|---|
| `/etc/devbox/devbox.toml` | the host config, below: what `devbox up` set up and how |
| `/etc/devbox/gateway.toml` | what the gateway reads, written by `up` from `devbox.toml`, below |
| `/etc/devbox/secrets.toml` | the wake password's hash and the cookie secret. Mode 0600. The gateway refuses a secrets file others can read |
| `/etc/devbox/authorized_keys` | the keys the gateway's SSH server lets in, written by `devbox ssh keys` ([ssh.md](ssh.md)). Root's, mode 0640, readable by the gateway's group |
| `/etc/devbox/ntfy.toml` | where pushes to your phone go ([phone.md](phone.md)), optional. Mode 0600: on a public ntfy server the topic is the secret |
| `/var/lib/devbox/gateway/` | the gateway's state: wake history, the last stop, traffic of the last hour, and `ssh/` (its own SSH keys and when each of yours was last used) |
| `/var/lib/devbox/backup/<timestamp>/` | what `up` replaced, for `down` |
| `/var/lib/devbox/provisioned.json` | what `up` installed into the VM, so an unchanged run installs nothing |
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
ssh_host_key = "ssh-ed25519 AAAA…"  # the VM's SSH host key, recorded by `devbox up`; the gateway pins it
devbox = "/usr/local/lib/devbox/releases/v2.1.0/devbox"   # the release the VM runs, which the gateway brings in at a wake

[sleep]
idle = "15m"                        # quiet time before the VM is put to sleep
min_up = "5m"                       # never sleep sooner than this after a wake
mode = "stateful"                   # stateful (memory saved) | shutdown | off
activity_bytes_per_min = 4096       # traffic below this in a minute is not activity

[gateway]
listen = "172.18.0.1:8080"          # on Traefik's network; set by `devbox up`
ssh_listen = ":2222"                # the SSH server's TCP port; "" turns it off
sync_wait = "90s"                   # how long a wake waits for the repo sync

[routing]
provider = "traefik-file"           # traefik-file | none
file = "/etc/dokploy/traefik/dynamic/devbox.yml"
entrypoint = "websecure"
service_url = "http://172.18.0.1:8080"   # the gateway, on Traefik's Docker network
network = "dokploy-network"         # that network

[firewall]
manager = "host-firewall"           # what `devbox up` put the rule in force with

[monitor]
updates_url = "https://kuma.example.com/api/push/FAKE"   # optional: where `devbox update` reports

[provision]                         # how `devbox up` built the VM, so it can build it again
user = "dev"
cpu = 3
memory = "5GiB"
disk = "60GiB"
image = "images:ubuntu/26.04/cloud"
agents = ["claude", "codex", "opencode"]
dotfiles = "git@github.com:you/dotfiles"   # optional
```

### `/etc/devbox/gateway.toml`

```toml
version = 1
instance = "devbox"                 # Incus instance name
user = "dev"                        # your user in the VM, whom the gateway's SSH logs in as

[vm]
address = "10.77.0.10"
code_port = 8080
ssh_port = 22
ssh_host_key = "ssh-ed25519 AAAA…"  # pinned: the gateway accepts no other
devbox = "/usr/local/lib/devbox/releases/v2.1.0/devbox"   # optional: brought into a VM that slept through an update, at its next wake

[http]
listen = "172.18.0.1:8080"          # where Traefik reaches it; not reachable from outside (default 127.0.0.1:8080)
host = "code.example.com"           # the editor's host name, shown in an SSH terminal during a wake

[ssh]
listen = ":2222"                    # faces the internet; "" turns SSH off
wake_timeout = "180s"               # how long an SSH connection waits for a wake

[sleep]                             # as in devbox.toml
idle = "15m"
min_up = "5m"
mode = "stateful"
activity_bytes_per_min = 4096

[wake]
sync_wait = "90s"                   # how long a wake waits for the repo sync; the sync goes on after

[ntfy]
wake = "rex"                        # which wakes are announced on your phone: rex | all | off

[monitor]                           # optional, from devbox.toml's [monitor]
updates_url = "https://kuma.example.com/api/push/FAKE"   # where the VM's maintenance is reported
```

The gateway checks `gateway.toml`, `secrets.toml` and `ntfy.toml` for changes every two seconds and applies a change without dropping connections: the VM's address and ports, sleep settings, the instance name, the push settings and all secrets take effect at once. Only the listen addresses need a restart. **An edit that is not valid never replaces a config that works**: the previous settings stay in force and the health says `config invalid: …`.

Every problem in a file is reported, with where it is:

```
gateway.toml: sleep.mode: expected one of: stateful, shutdown, off
gateway.toml: vm.address: required
gateway.toml: vm.code_port: expected an integer between 1 and 65535
```

A key devbox does not know is a warning, not an error, so a file written by a newer devbox still loads.

## Files in the VM

| Path | What |
|---|---|
| `~/.local/lib/devbox/releases/<version>/`, `current` | `devbox`; earlier versions are kept for going back |
| `~/.local/state/devbox/` | `sync.log`, `last-sync.json`, `sync.lock` while a sync runs, `maintain.json`, `busy-since-boot`, `agents-quiet.json`, `awake-kept.json` |
| `~/.config/systemd/user/devbox-context.*` | the context service and its timer |
| `~/.config/systemd/user/devbox-alerts.service` | the alerts service ([phone.md](phone.md)) |
| `~/.config/devbox/ntfy.toml` | where pushes go; mode 0600 |
| `~/.config/rex/devbox.lua`, `init.lua` | devbox's Rex actions, and the file that loads them and yours |
| `/usr/local/sbin/devbox-set-clock`, `/usr/local/sbin/devbox-root` | what the user may run as root (`/etc/sudoers.d/devbox`): setting the clock, and the upgrades of `devbox maintain` |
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
| `GITHUB_TOKEN`, `GH_TOKEN` | `devbox sync`, `devbox context`, `devbox up` | else `/etc/devbox/github-token` (on the host), else what `gh auth token` prints |
| `DEVBOX_VERSION`, `DEVBOX_INSTALL_DIR`, `DEVBOX_LIB_DIR` | `install.sh` | a release other than the latest (a tag such as `v2.0.0`); where the `devbox` link goes instead of `/usr/local/bin`; where releases go instead of `/usr/local/lib/devbox` |
| `DEVBOX_UPDATE_WAIT` | `devbox update` | when set, wait until nothing runs in the VM (`devbox-update.service` sets it) |
| `DEVBOX_RELEASES_URL` | `devbox update` | where releases are downloaded from instead of GitHub |
