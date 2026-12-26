# devbox

Your own development machine on your own server: it sleeps when you are away, wakes when you arrive, and your coding agents keep running and reach your phone.

devbox turns one Linux server with [Incus](https://linuxcontainers.org/incus/) into a devbox: a personal, always-reachable development machine. DevRex, its app, has your agents, terminals and docs in the browser and on your phone; there is VS Code in the browser, `ssh devbox` from any computer, and nothing running while you are not there.

**Who it is for:** one person with a Linux server at home or rented, who wants their editor, their repositories and their coding agents on it, reachable from a laptop and a phone, without keeping a machine running all day. It is for one user and one devbox per server.

<p align="center">
  <img src="docs/images/devrex.png" alt="DevRex on a computer: an agent's session with its chat, its steps and the screens it changed" width="72%">
  <img src="docs/images/devrex-phone.png" alt="DevRex on a phone" width="20%">
</p>

## What you get

- **A devbox that sleeps when idle and wakes when you arrive.** After 5 quiet minutes the devbox is stopped with its memory saved. **Power up** in DevRex, or Enter in `ssh devbox`, wakes it in about ten seconds, and everything is where it was; an app or a client that reconnects by itself waits and does not wake it. An agent at work, a running command or your typing keeps it awake; an agent waiting for your answer, an open tab or an open app with nothing running, does not. `devbox sleep` puts it to sleep now, and `devbox status --why` says why it slept or woke.
- **[DevRex](docs/devrex.md), your devbox as an app**, at `dev.<your-domain>`, in any browser and installed on your phone. Start Claude Code, Codex or OpenCode on a repository, follow it in a chat or in its real terminal, answer when it asks, look at pictures of what it built, write plans together, start work on a schedule. A notification says when an agent needs you.
- **Agents that work alone and finish the job.** Each session has its own copy of the repository, its own `localhost`, its own Docker. `git` and `gh` are signed in, browsers, an Android emulator and an iPhone Simulator are there to try things in, and builds and test suites run on machines of GitHub's, so the devbox stays small and quick. They check their own work and show you pictures.
- **VS Code in the browser** at `code.<your-domain>` ([code-server](https://github.com/coder/code-server)), with the same sign-in: a passkey.
- **`ssh devbox` from any computer** with plain OpenSSH: no client to install.
- **Sessions that leave nothing behind.** What a session made (its copy, temporary files, containers, volumes, images) is removed once it is closed; caches stay under limits; what grows anywhere else is listed and never deleted. In your own checkouts, uncommitted and unpushed work is never touched.
- **`qa` and the skills agents test with**, and instructions that tell them what this machine has, before your own.
- **Every repository current on every wake**, and every hour it is awake. All your GitHub repositories are cloned and kept up to date. Local work is never lost: when an update would conflict, the repository is left exactly as it was and you are told.
- **Agent kits and a declarative setup**: shared agent instructions, skills and hooks from a kit's repository, in layers under your own; tools through mise and rustup, and Claude Code settings, named in your dotfiles; `devbox dotfiles check` says what is wrong with them ([dotfiles](docs/dotfiles.md)).
- **Context for your agents**: how you work and what you are working on, refreshed from your repositories and written into your dotfiles, which every agent reads.
- **Updates on their own**, while the devbox is idle, with a health check and a way back.
- **One command, and no file to edit.** `devbox up` asks for what it needs (your domain, your user, your dotfiles), creates the devbox and installs everything; `devbox down` removes what it made, and keeps the devbox unless you say otherwise.

## How it fits together

```
DevRex  ── dev.<domain> ─── HTTPS ─▶ Traefik ─▶ devbox-gateway ──┬─▶ devrexd: sessions, docs  ┐
editor  ── code.<domain> ── HTTPS ─▶            (on the server)  ├─▶ code-server              │ the devbox
`ssh devbox` ─ devbox.<domain> ─ SSH ─▶          wake · sleep    └─▶ sshd                     ┘ (sleeps when idle)
```

- **devbox-gateway** (Go) is the only way in: it serves DevRex, proxies the editor, answers SSH itself and relays it to the devbox, wakes the devbox when you ask and puts it to sleep when nobody uses it.
- **devbox** (Rust) is the command: `devbox up` and friends on the server; `devbox sync`, `context`, `busy`, `awake`, `wake`, `maintain` and `clean` in the devbox; `devbox sleep` and `devbox status` on either. Its libraries are on crates.io, and [moi](https://github.com/prabhask5/moi) embeds them.

## Requirements

- A Linux server with systemd and Incus 6.0 or newer, with hardware virtualization (KVM). By default the devbox's VM has 3 CPUs, 5 GiB of memory and 60 GiB of disk.
- [Traefik](https://traefik.io) with HTTPS, and DNS records for `dev.<domain>` and `code.<domain>` that lead to it.
- A router that forwards one TCP port (22 by default) to the server, and a DNS-only record `devbox.<domain>` for it, kept current if your IP changes.
- A browser with passkeys (every current one), and for the phone Safari on an iPhone or Chrome on Android.

## Install

On the server:

```bash
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh
```

The script checks the release against its checksums and installs `devbox` and the gateway under `/usr/local`, which is why it runs as root. Then run `devbox up`: it asks for what it needs and sets everything up.

## The first run

1. **`devbox up`** asks for your domain, the user in the devbox, your dotfiles repository and the devbox's size (each can be given as an option instead: `--domain example.com --dotfiles git@github.com:you/dotfiles`), shows its plan, asks once more, then creates the devbox and installs everything. With no GitHub token on the server, or one that is not enough for pull requests, it asks for one. What only you can do (the router's port forward, the DNS record) it prints with every value.
2. **The passkey**: `up` ends with a link and its QR code. Open it on your computer or your phone, and DevRex is yours (`devbox passkey` gives another link at any time).
3. **On your phone**, add `dev.<your-domain>` to the Home Screen and turn notifications on ([DevRex](docs/devrex.md#on-your-phone)). *Settings, Your Mac* lets a computer in for `ssh devbox`.
4. **`devbox status`** and **`devbox doctor`** say how it stands and what is missing.

Every change devbox makes is summed up at the end of the command and kept: `devbox log` shows each again, with what made it and why. `devbox-update.timer` keeps devbox current by itself ([updates](docs/updates.md)). devbox takes no snapshot of the devbox's VM: it is rebuilt from its setup and your repositories, and the sync keeps uncommitted work in a backup ref.

The commands on the server need root. Typed without `sudo`, devbox starts itself again through `sudo` with the same arguments (`DEVBOX_NO_SUDO=1` turns this off). The commands in the devbox run as you and never ask.

On a terminal, devbox shows what it is doing as it does it: a spinner, a progress bar and the time left for long steps, and colour. Piped or redirected it prints plain text; `NO_COLOR=1` turns colour off and `DEVBOX_PLAIN=1` turns both off.

## The commands

| On the server | |
|---|---|
| `devbox up`, `devbox down` | set everything up; remove what devbox made (the devbox is kept unless you say otherwise) |
| `devbox status`, `devbox doctor` | how it stands (`--why`: why it slept or woke); what is wrong, and the command that fixes it |
| `devbox passkey` | the link that makes a passkey, which signs you in to DevRex |
| `devbox ssh` | the computers that may `ssh devbox`, and the bans |
| `devbox update` | install the newest release now, or a named one |
| `devbox sleep` | put the devbox to sleep now, its memory saved |
| `devbox archive` | what devbox kept before it removed or replaced something |
| `devbox log` | every change devbox made, and why |

| In the devbox | |
|---|---|
| `devbox sync` | bring every repository up to date, losing no local work |
| `devbox context` | write what your agents read about your work |
| `devbox awake` | what keeps the devbox awake, and how to end it |
| `devbox dotfiles` | your dotfiles as devbox reads them, and what is wrong with them |
| `devbox sleep`, `devbox status`, `devbox log` | as on the server |
| `devbox maintain`, `devbox clean` | upgrade what does not update itself; remove what closed sessions left |

`devbox --help` lists the commands and `devbox <command> --help` has every option.

## Guides

[docs/](docs/) has the guides: [DevRex](docs/devrex.md), [configuration](docs/configuration.md), [sleeping and waking](docs/sleep-and-wake.md), [SSH](docs/ssh.md), [a Mac for iPhone apps](docs/mac.md), [repository sync](docs/sync.md), [context](docs/context.md), [dotfiles](docs/dotfiles.md), [updates](docs/updates.md), [security](docs/security.md), [embedding the crates](docs/embedding.md). How it works, and what Rex and Incus were measured to do: [ARCHITECTURE.md](ARCHITECTURE.md).

## Development

```bash
go test ./...                       # Go
cargo test --workspace              # Rust
pnpm -C web test                    # TypeScript; `pnpm -C web e2e` for the browser scenarios
standards check                     # what CI would run for your change (docs/development.md)
```

```
cmd/devbox-gateway/   the gateway
internal/             its packages
crates/               the devbox command and its libraries; crates/devbox-core/vm/ is what goes into the devbox
web/devrex/           DevRex, devbox's own app (Preact), embedded in the gateway
tests/                every test, the fakes and the fixtures
docs/                 the guides
```

[CLAUDE.md](CLAUDE.md) holds the rules, [ARCHITECTURE.md](ARCHITECTURE.md) how each part works, [docs/development.md](docs/development.md) the commands. Tests never touch the machine they run on.

## Contributing and security

[CONTRIBUTING.md](CONTRIBUTING.md) says how to send a change. To report a vulnerability, see [SECURITY.md](SECURITY.md): please do not open a public issue for one.

## License

[MIT](LICENSE)
