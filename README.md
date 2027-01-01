# devbox, with DevRex

**Your own development machine on your own server, and DevRex, the app you use it through.** Coding agents, terminals and VS Code run on it, and you reach them from any browser and from your phone. It sleeps when you are away, gives your server its memory back, and wakes with everything where it was.

<p align="center">
  <img src="docs/images/devrex.png" alt="DevRex on a computer: three agents ask something, and what runs now" width="74%">
  <img src="docs/images/devrex-phone.png" alt="DevRex on a phone: the chat with an agent at work" width="22%">
</p>

**[Try DevRex](https://dev.prabhas.io/demo)**: invented work, and nothing to install.

devbox turns one Linux server with [Incus](https://linuxcontainers.org/incus/) into a virtual machine with your repositories, your editor and your agents. It is for one person with a server, at home or rented, who wants to start an agent from the sofa and answer it from the bus, without a machine that runs all day. One user, one devbox for each server.

- [What you get](#what-you-get)
- [What you need](#what-you-need)
- [Install](#install)
- [The first run](#the-first-run)
- [The commands](#the-commands)
- [How it fits together](#how-it-fits-together)
- [Guides](#guides)

## What you get

**Agents, from anywhere**

- **Claude Code, Codex and OpenCode**, each with your own subscription or key. Start one on a repository, follow it in a chat or in its real terminal, and change its model and effort.
- **They don't meet.** Each session has its own copy of the repository on its own branch, its own `localhost` and its own Docker names, and leaves nothing behind once it is closed.
- **You hear when one needs you**: on your phone, with a card to answer. Nothing is sent about what is on the screen in front of you.
- **You see what it built**: every screen it changed, on a phone and a computer, by day and by night, beside how it was. Click a spot, write, and send your comments as one message.
- **Plans you write together.** Ask for a plan, a design or notes, and it opens beside the chat as an artifact: you both write in it, you comment on a passage, and *Build it* starts the work. Every version is kept, and backed up to a private repository of yours.
- **On a schedule**: once, daily, on weekdays or weekly. The devbox wakes for it and sleeps again after.
- **With your tools.** Add an [MCP](https://modelcontextprotocol.io) server once, in Settings, and all three agents can use it, without ever seeing its key.
- **Heavy work goes elsewhere.** A whole build, a test suite, an Android emulator or an iPhone's Simulator runs on [a machine of GitHub's or on your own Mac](docs/devrex.md#where-heavy-work-runs), with [standards](https://github.com/prabhask5/standards), so the devbox stays quick.

**A machine that is there when you are**

- **It sleeps.** After 5 quiet minutes it stops, with its memory saved. **Power up** brings it back in 10 to 45 seconds, with every program where it was: how long depends on how much memory was in use and on your disk. An agent at work, a running command or your typing keeps it awake; an open tab does not.
- **VS Code in the browser** at `code.<your-domain>` ([code-server](https://github.com/coder/code-server)), and plain terminals in DevRex, with one sign-in.
- **Your repositories, always current.** All your GitHub repositories are cloned and kept up to date. Local work is never lost: when an update would conflict, the repository is left exactly as it was, and you are told.
- **Your own setup, declared.** Name a [dotfiles](docs/dotfiles.md) repository, and your tools, shell, editor and agent instructions are there again on every new devbox. [Agent kits](docs/dotfiles.md#agent-kits) add shared rules and skills in a line. devbox can also write your agents a [description of what you work on](docs/context.md).
- **One command, no file to edit.** `devbox up` asks for what it needs and sets everything up; `devbox down` takes it away again. It [updates itself](docs/updates.md) while nobody uses it, and goes back if an update fails.

**[DevRex](docs/devrex.md), an app of its own**

- At `dev.<your-domain>` in any browser, and on your phone's Home Screen. It shows how things stood also while the devbox sleeps, or with no signal.
- Behind a passcode or a passkey of yours, with a lock for each device.
- On an iPhone also as an app of its own, with widgets, the Dynamic Island and Face ID. It needs the address of your DevRex and an API token (*Settings → API tokens*), and is built from [`ios/`](ios) and installed by [standards](https://github.com/prabhask5/standards/blob/main/docs/iphone.md), without the App Store.
- With [an API](docs/iphone-app.md) for everything it does, for an app or a script of yours.

## What you need

| | |
|---|---|
| **A Linux server** | with systemd, hardware virtualization (KVM) and [Incus 6.0 or newer](https://linuxcontainers.org/incus/docs/main/installing/), amd64 or arm64. The devbox takes 3 CPUs, 5 GiB of memory and 60 GiB of disk of it, unless you say otherwise |
| **A domain** | with DNS records for `dev.<domain>` and `code.<domain>` that lead to the server |
| **A reverse proxy with HTTPS** | [Traefik](https://traefik.io) is set up for you, in Docker or not. With another one, `devbox up --routing none` says what to route where |
| **A GitHub account** | your repositories come from it, and your agents push to it, with a token that `devbox up` asks for |
| **An account for each agent** | Claude Code, Codex and OpenCode are used with your own subscription or key. None is needed for the rest |

In the devbox it installs, among others, code-server, Docker, the agents, and [Rex](https://www.superlogical.com/), which keeps the terminals. Claude Code and Rex cost nothing to install, but are not open source. What is reachable from the internet, and how it is protected: [security](docs/security.md).

## Install

On the server:

```bash
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh
```

[The script](install.sh) downloads the latest [release](https://github.com/prabhask5/devbox/releases), checks it against its checksums and installs `devbox` and its gateway under `/usr/local`, which is why it runs as root. The same script comes with every release on GitHub:

```bash
curl -fsSL https://github.com/prabhask5/devbox/releases/latest/download/install.sh | sudo sh
```

Then run `devbox up`.

## The first run

1. **`devbox up`** asks for your domain, the user in the devbox, your dotfiles repository and the devbox's size (each can be given as an option instead: `--domain example.com --dotfiles git@github.com:you/dotfiles`), shows its plan, asks once more, then creates the devbox and installs everything. With no GitHub token on the server, or one that is not enough for pull requests, it asks for one. What only you can do (a DNS record) it prints with every value.
2. **The passcode**: `up` ends with a link and its QR code. Open it on your computer or your phone and choose a passcode, and DevRex is yours (`devbox passcode` gives another link at any time).
3. **On your phone**, add `dev.<your-domain>` to the Home Screen and turn notifications on ([DevRex](docs/devrex.md#on-your-phone)).
4. **`devbox status`** and **`devbox doctor`** say how it stands and what is missing.

Every change devbox makes is summed up at the end of the command and kept: `devbox log` shows each again, with what made it and why. `devbox-update.timer` keeps devbox current by itself ([updates](docs/updates.md)). devbox takes no snapshot of the devbox's VM: it is rebuilt from its setup and your repositories, and the sync keeps uncommitted work in a backup ref.

The commands on the server need root. Typed without `sudo`, devbox starts itself again through `sudo` with the same arguments (`DEVBOX_NO_SUDO=1` turns this off). The commands in the devbox run as you and never ask.

On a terminal, devbox shows what it is doing as it does it: a spinner, a progress bar and the time left for long steps, and colour. Piped or redirected it prints plain text; `NO_COLOR=1` turns colour off and `DEVBOX_PLAIN=1` turns both off.

## The commands

| On the server | |
|---|---|
| `devbox up`, `devbox down` | set everything up; remove what devbox made (the devbox is kept unless you say otherwise) |
| `devbox status`, `devbox doctor` | how it stands (`--why`: why it slept or woke); what is wrong, and the command that fixes it |
| `devbox passcode` | the link to choose the passcode that opens DevRex |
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

## How it fits together

```
DevRex  ── dev.<domain> ─── HTTPS ─▶ your proxy ─▶ devbox-gateway ──┬─▶ sessions, files  ┐
editor  ── code.<domain> ── HTTPS ─▶               (on the server)  └─▶ code-server      ┘ the devbox
                                                    wake · sleep                           (sleeps when idle)
```

- **devbox-gateway** (Go) is the only way in. It serves DevRex, passes the editor on, wakes the devbox when you ask and puts it to sleep when nobody uses it.
- **devbox** (Rust) is the command, on the server and in the devbox. Its libraries are on crates.io, for programs that want to [embed them](docs/embedding.md), as the server manager [moi](https://github.com/prabhask5/moi) does.

[ARCHITECTURE.md](ARCHITECTURE.md) explains every part and why it is built that way.

## Guides

| | |
|---|---|
| [DevRex](docs/devrex.md) | signing in, your phone, sessions, artifacts, notifications |
| [Commands and configuration](docs/configuration.md) | every command, option and file |
| [Sleeping and waking](docs/sleep-and-wake.md) | what keeps it awake, and what to point a monitor at |
| [Repository sync](docs/sync.md), [context](docs/context.md), [dotfiles](docs/dotfiles.md) | your repositories, what agents know of your work, your own setup |
| [Updates](docs/updates.md), [security](docs/security.md) | how it stays current; what is exposed, and how it is protected |
| [The API](docs/iphone-app.md), [the crates](docs/embedding.md) | for an app or a script; for a program that embeds devbox |

## Development

[docs/development.md](docs/development.md) gets you from a clone to DevRex on your own computer in two commands, with no server, and has every command for building and testing. Tests never touch the machine they run on.

```
cmd/devbox-gateway/   the gateway
internal/             its packages
crates/               the devbox command and its libraries; crates/devbox-core/vm/ is what goes into the devbox
web/devrex/           DevRex (Preact), embedded in the gateway
tests/                every test, the fakes and the fixtures
docs/                 the guides
```

## Contributing and security

Bugs and ideas are welcome as [issues](https://github.com/prabhask5/devbox/issues), and [CONTRIBUTING.md](CONTRIBUTING.md) says how to send a change. To report a vulnerability, see [SECURITY.md](SECURITY.md): please do not open a public issue for one.

## License

[MIT](LICENSE)
