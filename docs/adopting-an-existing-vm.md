# Adopting a VM you already have

You already run a development VM on Incus — built by hand, reachable at `code.example.com` through
Traefik — and want devbox around it without rebuilding it. `devbox up --adopt` keeps the VM's disk
and everything on it and changes only what sleeping and waking need. Every file it replaces is
saved first, and `devbox down` puts the host back exactly as it was.

The examples use the instance name `devbox`, the user `dev` and the domain `example.com`.

## What changes, and what does not

| | Before | After |
|---|---|---|
| The VM's disk, users, repositories, running services | yours | untouched |
| Incus settings of the instance | as you set them | `migration.stateful=true`, `size.state` on the root disk (memory + 1 GiB), `boot.autostart=false`; a `snapshots.schedule` is stopped (the snapshots there are kept; `--keep-snapshot-schedule` leaves it) |
| Inside the VM | what you installed | plus code-server settings devbox manages, the agents you choose, `devbox` and its context timer, one line in `~/.ssh/authorized_keys` for the gateway |
| Traefik | a route `code.example.com` → the VM | a route `code.example.com` → the gateway; TLS settings and entry point copied from your route |
| Firewall | your rules | the gateway may reach the VM on the editor and SSH ports |
| Other containers, routes and rules | | untouched |

The VM is shut down once for the Incus settings and started again. Anything running in it at that
moment stops, as with any reboot.

## 1. Before you start

- **The gateway.** `devbox up` installs `devbox-gateway` as a host service
  (`devbox-gateway.service`): HTTP on Traefik's Docker network, SSH on port 2222. Until `up` has
  configured it, a gateway is healthy and says "devbox is not set up yet"; it does not touch the
  VM or your route.
- **Disk.** Sleeping saves the VM's memory to the storage pool: have its memory plus 1 GiB free.
- **A snapshot** is taken for you before anything in the VM changes: `devbox-before-up-<time>`, named in the plan. `incus snapshot restore devbox <that name>` puts the VM back, and `devbox down` says so. It is deleted when a later `devbox up` or `devbox update` succeeds after the VM has woken once; `--no-snapshot` takes none.
- **Scheduled snapshots.** devbox treats the VM's disk as something it can rebuild, and daily snapshots of a VM that saves its memory are slow and fill the pool. The plan stops the schedule and prints the `incus snapshot delete` command for the snapshots already there, which it never deletes; `devbox doctor` shows how many there are and their size.
- **Your dotfiles,** if you keep any: give them a `devbox.toml` first ([dotfiles.md](dotfiles.md),
  "Converting an existing dotfiles repo").

## 2. See the plan

Install the CLI on the server, then ask for the plan without changing anything:

```bash
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh
sudo devbox up --adopt --instance devbox --domain example.com --user dev \
  --dotfiles git@github.com:you/dotfiles --kuma-monitor Devbox --dry-run
```

`--user` is the user in the VM that owns your work; `--dotfiles` and `--kuma-monitor` are optional.
The plan lists every change by step. Check three things in it:

- the VM step says the instance **is kept**, and lists only the three Incus settings;
- the routing step says it **replaces** your Traefik file and that what is there is saved;
- the firewall step names your firewall manager. If it guessed wrong, pass
  `--firewall host-firewall|ufw|nftables|moi|none`.

## 3. Apply

Run the same command without `--dry-run`. It asks for the **wake password** (asked by the boot
screen when the VM sleeps) and ends by asking `https://code.example.com/__devbox/health` through
the public path. Then `sudo devbox doctor` runs every check, with what to do about each problem.

## 4. The monitor

If Uptime Kuma (or anything else) watches the VM, point it at
`https://code.example.com/__devbox/health`: HTTP, accepted status 200–299, every 60 seconds. A
sleeping devbox is healthy there, so the monitor no longer has to be paused when the VM is off.
A check that connects to the VM directly would report every sleep as an outage.

## 5. SSH

The key you log in to the server with is let in by the first `devbox up`.
`sudo devbox ssh keys` lists the keys the gateway lets in, `add` lets one more in and `remove`
takes one away; `sudo devbox ssh status` shows the gateway's host key. [ssh.md](ssh.md) says how
to point `ssh devbox` at the gateway.

## 6. Try a sleep and a wake

Close the editor and wait for the idle time (15 minutes unless you passed `--idle`), or stop the
VM yourself: `incus stop devbox --stateful`. Then open `https://code.example.com`: the boot screen
shows the wake, and terminals and editors are where they were.

## Going back

```bash
sudo devbox down --dry-run     # what it will restore
sudo devbox down
```

`down` restores every file `up` replaced (your Traefik route, the firewall rules) byte for byte,
puts the instance's Incus settings back and takes the gateway's key out of the VM. The VM itself,
its disk and what devbox installed inside it stay; nothing in your home directory is removed. Then
stop the gateway and point the monitor back.

## If something is wrong

- `sudo devbox doctor` names the failing check and the fix.
- `curl https://code.example.com/__devbox/health` lists the gateway's problems.
- `ssh devbox` says `Permission denied (publickey)`: the key is not let in —
  `sudo devbox ssh keys add <its public key>` on the server.
