# Commands and configuration

`devbox up` writes every file described here; you rarely edit one by hand. This page says what the commands do and what the files mean.

## The command

```
devbox up --domain example.com [--dotfiles git@github.com:you/dotfiles] [options]
devbox status            one screen: VM, gateway, routing, hub, last wake and sleep, health, versions
devbox doctor            every check, with the fix for each one that fails
devbox connect           the URLs, the SSH setup command for your computers, how to install the phone app
devbox ssh keys [add|remove] | status     paired SSH keys and the SSH host (ssh.md)
devbox password wake|app                  change a password
devbox down [--destroy] [--dry-run]       put back what `up` replaced; the VM is kept unless --destroy
devbox sync | context                     run in the VM (sync.md, context.md)
```

`status`, `doctor`, `ssh keys` and `ssh status` take `--json`. That output is stable: other tools read it.

### `devbox up`

`up` shows a plan, asks, and applies it step by step. Each step looks at what is there, says what it will change, changes it and checks it. Whatever it replaces is copied to `/var/lib/devbox/backup/<timestamp>/` first. Running it again with the same options changes nothing.

| Step | What happens |
|---|---|
| Preflight | root; Incus 6.0 or newer reachable; Docker; the gateway container running ([deploy-gateway.md](deploy-gateway.md)); Traefik's dynamic directory (Dokploy's is found); the firewall manager; free disk for the saved memory |
| Secrets | asks for the wake password and the app password (or reads `--wake-password-file`, `--app-password-file`), stores their argon2id hashes, generates the cookie secret and the token between gateway and hub. Secrets that exist are kept |
| VM | creates the Incus instance, or adopts yours with `--adopt` ([adopting-an-existing-vm.md](adopting-an-existing-vm.md)); turns on stateful stop, reserves disk for the memory, turns autostart off, gives it a fixed address on the bridge |
| Provisioning | installs into the VM: base packages, code-server, the agents you selected, `devbox-hub` and `devbox`, the systemd user units, the agents' hooks, the hub's config; authorizes the gateway's SSH key |
| Dotfiles | with `--dotfiles`: clones the repository and applies it ([dotfiles.md](dotfiles.md)) |
| Host config | writes `/etc/devbox/devbox.toml`; the gateway picks it up without a restart |
| Routing | writes a Traefik dynamic file that routes the three host names to the gateway, with the TLS settings of an existing router for the same host. `--routing none` prints what to route instead |
| Firewall | allows the gateway to reach the VM on the editor, hub and SSH ports and nothing else, through your firewall manager (`--firewall host-firewall\|ufw\|nftables\|moi\|none`; found out when not given). `none` changes nothing and says what to allow |
| Verify | asks `https://<code host>/__devbox/health` through the public path |

Options:

| Option | Default | |
|---|---|---|
| `--domain` | required the first time | |
| `--code-host`, `--agents-host`, `--ssh-host` | `code.`, `agents.`, `devbox.` + domain | |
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
| `--ssh-keys <file>` | your `authorized_keys` | keys for the VM, and the first keys allowed through the gateway's SSH server |
| `--github-token-from gh\|env` | | signs `gh` in inside the VM, for repo sync and updates |
| `--kuma-monitor <name>` | | prints how to point that Uptime Kuma monitor at the health URL |
| `--release <tag>`, `--binaries <dir>` | | which build goes into the VM. Without either, the VM keeps the build it has (the hub updates itself, [updates.md](updates.md)), and a new VM gets the latest release |
| `--dry-run`, `--yes` | | show the plan only; do not ask |

What decides how the VM is built (user, CPU, memory, disk, image, agents, dotfiles) is saved in the `[provision]` section of the host config. An option you do not give keeps what is saved, so `sudo devbox up` with no options rebuilds the same VM.

### `devbox down`

Restores every file `up` replaced and removes the ones it created, takes back the firewall rule, puts the instance's Incus configuration back and removes the gateway's key from the VM. The VM stays, as a plain Incus VM, unless you pass `--destroy`. The gateway's SSH keys and your paired computers stay in its state directory, so a later `up` brings SSH back unchanged. `--dry-run` lists all of it and changes nothing.

### `devbox doctor`

Checks, each with what to do when it fails: Incus reachable; config and secrets valid and private; the instance exists, can be stopped with its memory saved and has room for it; the firewall rule is in force; the gateway container runs; the routes for all three hosts exist and their names resolve; the SSH host answers with an SSH banner through the public path; the VM accepts the gateway's key and its host key is the recorded one; health is ok through the public host; and in the VM: code-server, the hub, tmux and the timers run, each agent is installed with its hooks, the last sync and context run, and your dotfiles are clean and pushed.

## Files on the host

| Path | What |
|---|---|
| `/etc/devbox/devbox.toml` | the host config, below |
| `/etc/devbox/secrets.toml` | password hashes, cookie secret, the token between gateway and hub. Mode 0600, owned by the gateway's uid (65532). The gateway refuses a secrets file others can read |
| `/var/lib/devbox/gateway/` | the gateway's state: wake history, the last stop, traffic of the last hour, and `ssh/` (its SSH keys and your paired computers) |
| `/var/lib/devbox/backup/<timestamp>/` | what `up` replaced, for `down` |
| `/var/lib/devbox/provisioned.json` | what `up` installed into the VM, so an unchanged run installs nothing |

### `/etc/devbox/devbox.toml`

```toml
version = 1
instance = "devbox"                 # Incus instance name
domain = "example.com"

[hosts]                             # defaults: code.<domain>, agents.<domain>, devbox.<domain>
code = "code.example.com"
agents = "agents.example.com"
ssh = "devbox.example.com"

[vm]
address = "10.77.0.10"              # its fixed address on the Incus bridge
code_port = 8080
hub_port = 8090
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

[deploy]
repo = "you/devbox"                 # where the hub's updates come from (updates.md)
hub_environment = "agents-hub"
wake_to_deploy = false              # wake a sleeping VM to install an update
```

The gateway checks both files for changes every two seconds and applies a change without dropping connections: host names, the VM's address and ports, sleep settings, the instance name and all secrets take effect at once. Only the listen addresses need a restart. **An edit that is not valid never replaces a config that works**: the previous settings stay in force and the health says `config invalid: …`.

Every problem in a file is reported, with where it is:

```
devbox.toml: sleep.mode: expected one of: stateful, shutdown, off
devbox.toml: vm.address: required
devbox.toml: vm.code_port: expected an integer between 1 and 65535
```

A key devbox does not know is a warning, not an error, so a file written by a newer devbox still loads.

## Files in the VM

| Path | What |
|---|---|
| `~/.local/lib/devbox/releases/<version>/`, `current` | `devbox-hub` and `devbox`; earlier versions are kept for going back |
| `~/.config/devbox/hub.toml` | the hub's config: `listen`, `[hosts] code/agents`, `[tmux] socket`, `[deploy] repo/environment` |
| `~/.config/devbox/hub.secrets.toml` | mode 0600: the app password's hash, cookie secret, the gateway's token, the web push keys, a GitHub token |
| `~/.local/state/devbox/` | the hub's database, the sync log, the last update |
| `~/.config/systemd/user/devbox-*` | `devbox-tmux`, `devbox-hub`, `devbox-update` and `devbox-context` with their timers |
| `~/code/<repo>` | your repositories |
| `~/dotfiles` | your dotfiles, if you gave any |

## Environment

| Variable | Read by | |
|---|---|---|
| `DEVBOX_CODE_DIR` | `devbox sync`, `devbox context` | instead of `~/code` |
| `DEVBOX_STATE_DIR` | the same | instead of `~/.local/state/devbox` |
| `DEVBOX_DOTFILES` | `devbox context` | instead of `~/dotfiles` |
| `GITHUB_TOKEN`, `GH_TOKEN` | `devbox sync`, `devbox context` | else what `gh auth token` prints |
| `DEVBOX_HUB_SOCKET` | the hub, its hook relay, `devbox-hub agent` | instead of `$XDG_RUNTIME_DIR/devbox-hub.sock` |
| `DEVBOX_VERSION`, `DEVBOX_INSTALL_DIR` | `install.sh` | a release other than the latest (a tag such as `v1.0.0`); a directory other than `/usr/local/bin` |
| `DEVBOX_INCUS_GID` | the gateway's compose file | the group of the Incus socket |
