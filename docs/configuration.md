# Commands and configuration

`devbox up` writes every file described here; you rarely edit one by hand. This page says what the commands do and what the files mean.

The gateway runs on the host as `devbox-gateway.service` (its unit is `crates/devbox-core/host/devbox-gateway.service`: its own user in the `incus-admin` group, hardened). `devbox up` writes its config; installing the binary and the unit with `up` is designed in [REDESIGN.md](../REDESIGN.md) §6.

## The command

```
devbox up --domain example.com [--dotfiles git@github.com:you/dotfiles] [options]
devbox status            one screen: VM, gateway, routing, last wake and sleep, health, versions
devbox doctor            every check, with the fix for each one that fails
devbox ssh keys [add|remove] | status     the SSH keys let in, and the SSH host (ssh.md)
devbox password wake                      change the wake password
devbox down [--destroy] [--dry-run]       put back what `up` replaced; the VM is kept unless --destroy
```

In the VM:

```
devbox sync [--repo <name>] [--list]      every repository current, never losing work (sync.md)
devbox context                            the developer context for agents (context.md)
devbox status                             versions, the last sync and maintenance, what keeps it awake
devbox busy                               whether anything runs that should keep the VM awake
devbox wake [--now <unix seconds>]        after a wake: set the clock, then sync
devbox maintain [--force]                 upgrade packages, Rex, code-server and agents, if due (updates.md)
devbox alerts [test]                      push agent alerts to your phone (phone.md)
```

`status`, `doctor`, `ssh keys`, `ssh status`, `sync`, `busy`, `wake` and `maintain` take `--json`. That output is stable: other tools read it, the gateway among them.

`devbox busy --json` is one line: `{"busy": true, "idle_secs": 0, "reasons": [{"comm": "claude", "kind": "terminal", "pid": 4242, "tty": "pts/3"}], "v": 1}`. A reason's `kind` is `terminal`, `process` or `load`. `idle_secs` counts from the last time it was busy, by the VM's uptime.

`devbox wake --json` prints a `clock` line (`drift_ms`, `fixed`, and `error` when it could not be set), then the lines of `devbox sync --json` (or a `joined` line and the results of the sync that was already running), then a `result` line with `ok` and `took_ms`. `tests/fixtures/contracts/` has examples of both.

### `devbox up`

`up` shows a plan, asks, and applies it step by step. Each step looks at what is there, says what it will change, changes it and checks it. Whatever it replaces is copied to `/var/lib/devbox/backup/<timestamp>/` first. Running it again with the same options changes nothing.

| Step | What happens |
|---|---|
| Preflight | root; Incus 6.0 or newer reachable; Traefik's dynamic directory (Dokploy's is found); the firewall manager; free disk for the saved memory |
| Secrets | asks for the wake password (or reads `--wake-password-file`), stores its argon2id hash, and generates the cookie secret. Secrets that exist are kept |
| VM | creates the Incus instance, or adopts yours with `--adopt` ([adopting-an-existing-vm.md](adopting-an-existing-vm.md)); turns on stateful stop, reserves disk for the memory, turns autostart off, gives it a fixed address on the bridge |
| Provisioning | installs into the VM: base packages, code-server, the agents you selected, `devbox`, the context timer; authorizes the gateway's SSH key |
| Dotfiles | with `--dotfiles`: clones the repository and applies it ([dotfiles.md](dotfiles.md)) |
| Host config | writes `/etc/devbox/devbox.toml`, and from it `/etc/devbox/gateway.toml`, which the gateway picks up without a restart |
| Routing | writes a Traefik dynamic file that routes the editor's host name to the gateway, with the TLS settings of an existing router for the same host. `--routing none` prints what to route instead |
| Firewall | allows the gateway to reach the VM on the editor and SSH ports and nothing else, through your firewall manager (`--firewall host-firewall\|ufw\|nftables\|moi\|none`; found out when not given). `none` changes nothing and says what to allow |
| Verify | asks `https://<code host>/__devbox/health` through the public path |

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
| `--github-token-from gh\|env` | | signs `gh` in inside the VM, for repo sync and updates |
| `--kuma-monitor <name>` | | prints how to point that Uptime Kuma monitor at the health URL |
| `--release <tag>`, `--binaries <dir>` | | which build goes into the VM. Without either, the VM keeps the build it has, and a new VM gets the latest release ([updates.md](updates.md)) |
| `--dry-run`, `--yes` | | show the plan only; do not ask |

What decides how the VM is built (user, CPU, memory, disk, image, agents, dotfiles) is saved in the `[provision]` section of the host config. An option you do not give keeps what is saved, so `sudo devbox up` with no options rebuilds the same VM.

### `devbox down`

Restores every file `up` replaced and removes the ones it created, takes back the firewall rule, puts the instance's Incus configuration back and removes the gateway's key from the VM. The VM stays, as a plain Incus VM, unless you pass `--destroy`. The gateway's SSH keys (in its state directory) and the keys it lets in (`/etc/devbox/authorized_keys`) stay, so a later `up` brings SSH back unchanged. `--dry-run` lists all of it and changes nothing.

### `devbox doctor`

Checks, each with what to do when it fails: Incus reachable; config and secrets valid and private; the instance exists, can be stopped with its memory saved and has room for it; the firewall rule is in force; the route for the editor exists and its name resolves; the VM accepts the gateway's key and its host key is the recorded one; health is ok through the public host; and in the VM: code-server and the context timer run, each agent is installed, the last sync and context run, and your dotfiles are clean and pushed.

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

[sleep]
idle = "15m"                        # quiet time before the VM is put to sleep
min_up = "5m"                       # never sleep sooner than this after a wake
mode = "stateful"                   # stateful (memory saved) | shutdown | off
activity_bytes_per_min = 4096       # traffic below this in a minute is not activity

[gateway]
listen = ":8080"
ssh_listen = ":2222"                # the SSH server's TCP port; "" turns it off
sync_wait = "90s"                   # how long a wake waits for the repo sync

[routing]
provider = "traefik-file"           # traefik-file | none
file = "/etc/dokploy/traefik/dynamic/devbox.yml"
entrypoint = "websecure"
service_url = "http://devbox-gateway:8080"

[firewall]
manager = "host-firewall"           # what `devbox up` put the rule in force with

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
| `~/.local/state/devbox/` | `sync.log`, `last-sync.json`, `sync.lock` while a sync runs, `maintain.json`, `busy-since-boot` |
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
| `DEVBOX_DOTFILES` | `devbox context`, `busy`, `maintain`, `alerts` | instead of `~/dotfiles` |
| `DEVBOX_NTFY` | `devbox alerts` | instead of `~/.config/devbox/ntfy.toml` |
| `DEVBOX_PROC` | `devbox busy` | instead of `/proc` |
| `GITHUB_TOKEN`, `GH_TOKEN` | `devbox sync`, `devbox context` | else what `gh auth token` prints |
| `DEVBOX_VERSION`, `DEVBOX_INSTALL_DIR` | `install.sh` | a release other than the latest (a tag such as `v1.0.0`); a directory other than `/usr/local/bin` |
