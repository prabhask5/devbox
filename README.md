# devbox

Your own development machine on your own server: it sleeps when you are away, wakes when you arrive, and your coding agents keep running and reach your phone.

devbox turns one Linux server with [Incus](https://linuxcontainers.org/incus/) into a personal, always-reachable dev VM. VS Code in the browser, `ssh devbox` from any Mac, your agents in the [Rex](https://superlogical.com/rex) iPhone app, and nothing running while you are not there.

> **Status: v2 is built and awaits its first run on a real server.** Everything is tested against faithful fakes; none of it has run on a real server yet. The guides in [docs/](docs/) describe what the tree does today.

<p align="center">
  <img src="docs/images/boot-waking.png" alt="The boot screen while the devbox wakes: phases, progress and an ETA" width="32%">
</p>

## What you get

- **A VM that sleeps when idle and wakes when you arrive.** After 5 quiet minutes the VM is stopped with its memory saved. Opening the editor, or Enter in `ssh devbox`, wakes it in about ten seconds, and everything is where it was; an app or a client that reconnects by itself waits and does not wake it. An agent at work, a running command or your typing keeps it awake; an agent waiting for your answer, an open tab or an open app with nothing running, does not. `devbox sleep` puts it to sleep now, and `devbox status --why` says why it slept or woke.
- **VS Code in the browser** at `code.<your-domain>` ([code-server](https://github.com/coder/code-server)), with a boot screen and an ETA while the VM wakes.
- **Your agents on your phone.** The Rex iPhone app connects over SSH to `devbox.<your-domain>`; its terminals persist on the VM. A notification ([ntfy](https://ntfy.sh)) says when an agent needs you and when a long task finishes. The app's command palette gets devbox actions: a new agent in a repository, a repository in the Claude app, sync now, status.
- **Agents that finish the job.** Claude Code, Codex and opencode are installed, `git` and `gh` are signed in to GitHub, and Docker, browsers they can see pages in and the usual build tools are there, so an agent can take a task from your phone to an open pull request. `devbox doctor` says what is missing. The Claude app and claude.ai/code reach the VM too, through Claude Code's Remote Control.
- **`ssh devbox` from any Mac** with plain OpenSSH: no client to install.
- **The server's own shell in the Rex app, if you want it.** `devbox up --host-shell` lets keys you name, and no others, open a terminal on the host itself as `host@devbox.<your-domain>`, without waking the VM ([phone](docs/phone.md#the-servers-own-shell)).
- **Sessions that leave nothing behind.** What a Rex terminal made (temporary files, containers, volumes, images) is removed once it is closed and nothing of it runs; caches stay under limits; what grows anywhere else is listed and never deleted. Your uncommitted and unpushed work is never touched.
- **`qa` and the skills agents test with**, and instructions that tell them what this machine has, before your own.
- **Every repository current on every wake**, and every hour it is awake. All your GitHub repositories are cloned and kept up to date. Local work is never lost: when an update would conflict, the repository is left exactly as it was and you are told.
- **Agent kits and a declarative setup**: shared agent instructions, skills and hooks from a kit's repository, in layers under your own; tools through mise and rustup, and Claude Code settings, named in your dotfiles; `devbox dotfiles check` says what is wrong with them ([dotfiles](docs/dotfiles.md)).
- **Context for your agents**: how you work and what you are working on, refreshed from your repositories and written into your dotfiles, which every agent reads.
- **Updates on their own**, while the VM is idle, with a health check and a way back.
- **One command, and no file to edit.** `devbox up` asks for what it needs (your domain, your user, your dotfiles), creates the VM and installs everything; `devbox down` removes what it made, and keeps the VM unless you say otherwise.

## How it fits together

```
browser ── code.<domain> ── HTTPS ─▶ Traefik ─▶ devbox-gateway ──┬─▶ code-server  ┐
Mac `ssh devbox` ─┐                             (host service)   │                │ Incus VM
Rex iPhone app ───┴─ devbox.<domain> ── SSH ─▶  wake · boot      └─▶ sshd ─▶ Rex  ┘ (sleeps when idle)
                                                screen · sleep
```

- **devbox-gateway** (Go) is the only way in: it proxies the editor, answers SSH itself and relays it to the VM, wakes the VM when you arrive and puts it to sleep when nobody uses it.
- **devbox** (Rust) is the command: `devbox up` and friends on the host; `devbox sync`, `context`, `busy`, `awake`, `wake`, `maintain` and `alerts` in the VM; `devbox sleep` and `devbox status` on either. Its libraries are on crates.io, and [moi](https://github.com/prabhask5/moi) embeds them.

## Requirements

- A Linux server with systemd and Incus 6.0 or newer, with hardware virtualization (KVM). The default VM has 3 CPUs, 5 GiB of memory and 60 GiB of disk.
- [Traefik](https://traefik.io) with HTTPS in front of `code.<domain>`.
- A router that forwards one TCP port (22 by default) to the server, and a DNS-only record `devbox.<domain>` for it, kept current if your IP changes.
- An iPhone with Rex and ntfy, for the phone side.

## Install

On the server, as root:

```bash
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh
sudo devbox up
```

`install.sh` checks the release against its checksums and installs `devbox` and the gateway; `devbox up` does the same itself when it finds no release (`moi devbox up` needs no install.sh). `devbox up` asks for your domain, the user in the VM, your dotfiles repository and the VM's size (each can be given as an option instead: `--domain example.com --dotfiles git@github.com:you/dotfiles`), shows its plan, asks, and sets everything up. With no GitHub token on the host, or one that is not enough for pull requests, it asks for one; it takes no snapshot of the VM, which is rebuilt from its setup and your repositories (uncommitted work is kept by the sync, in a backup ref); on a host that ran devbox v1 it converts it in place. Then `sudo devbox pair` lets each phone or computer in (to the devbox, to the server's own shell, or both): a QR scan for Rex on a phone, one pasted block on a Mac ([Rex](docs/rex.md)), `sudo devbox ntfy` says how to subscribe your phone, and `devbox status` and `devbox doctor` say how it stands. Every change devbox makes is summed up at the end of the command and kept: `devbox log` shows each again, with what made it and why. `devbox-update.timer` keeps devbox current by itself ([updates](docs/updates.md)).

The host commands need root. Typed without `sudo`, devbox starts itself again through `sudo` with the same arguments, so `devbox status` works like `sudo devbox status` (`DEVBOX_NO_SUDO=1` turns this off). The commands in the VM run as you and never ask.

On a terminal, devbox shows what it is doing as it does it: a spinner, a progress bar and the time left for long steps, and colour. Piped or redirected it prints plain text; `NO_COLOR=1` turns colour off and `DEVBOX_PLAIN=1` turns both off.

## Guides

[docs/](docs/) has the guides: [configuration](docs/configuration.md), [sleeping and waking](docs/sleep-and-wake.md), [SSH](docs/ssh.md), [your agents on your phone](docs/phone.md), [Rex from a phone and a Mac](docs/rex.md), [a Mac for iOS](docs/mac.md), [repo sync](docs/sync.md), [context](docs/context.md), [dotfiles](docs/dotfiles.md), [updates](docs/updates.md), [security](docs/security.md), [embedding the crates](docs/embedding.md). How it works, and what Rex and Incus were measured to do: [ARCHITECTURE.md](ARCHITECTURE.md).

## Development

```bash
scripts/ci.sh              # everything CI runs; `scripts/ci.sh static go` for single stages
go test ./...              # Go
cargo test --workspace     # Rust
pnpm -C web test           # TypeScript; scripts/e2e.sh for the browser scenarios
```

```
cmd/devbox-gateway/   the gateway
internal/             its packages
crates/               the devbox command and its libraries; crates/devbox-core/vm/ is what goes into the VM
web/gateway-ui/       the boot screen (Preact), embedded in the gateway
tests/                every test, the fakes and the fixtures
docs/                 the guides
```

[CLAUDE.md](CLAUDE.md) holds the rules, [ARCHITECTURE.md](ARCHITECTURE.md) how each part works, [docs/development.md](docs/development.md) the commands. Tests never touch the machine they run on.

## License

[MIT](LICENSE)
