# Development

How to build devbox, test it and change it. How each part works is in [ARCHITECTURE.md](../ARCHITECTURE.md), the rules in [CLAUDE.md](../CLAUDE.md), and the test layout in [tests/README.md](../tests/README.md).

## Setup

| | Version | |
|---|---|---|
| Node and [pnpm](https://pnpm.io/installation) | 24, 12 | DevRex. `web/package.json` names the exact pnpm, and any pnpm gets it by itself |
| Go | 1.27 | the gateway |
| Rust, through [rustup](https://rustup.rs) | stable | the command; rustup brings the version `rust-toolchain.toml` names |
| git, an OpenSSH client | any | the tests |

```bash
git clone https://github.com/prabhask5/devbox && cd devbox
pnpm -C web install
```

Each part needs only its own tools: DevRex alone needs no Go and no Rust.

## Look at DevRex

```bash
pnpm -C web --filter @devbox/devrex dev
```

Then open <http://localhost:5173/demo>: the whole app on invented work, with no server and no sign-in, and with every change you make to `web/devrex` at once. **Journeys**, behind the dot at the right edge, goes through every page and message.

The app on the real gateway, with a fake Incus and a fake devbox behind it, is what the browser tests start:

```bash
go run ./tests/e2e/harness
```

DevRex is then at <https://127.0.0.1:27102>, with a certificate made for the test. To get in, as after a first `devbox up`:

```bash
curl -X POST 'http://127.0.0.1:27100/reset?devrex=1'   # a devbox that runs sessions
curl -X POST http://127.0.0.1:27100/link               # the path to open there, and choose a passcode
```

## Before a push

The tests of each language run with its own tools (below). `standards` is the command of the shared pipeline ([how to get it](https://github.com/prabhask5/standards#on-your-computer)); you don't need it, since CI runs it on your pull request, but with it you hear of a failure before you push:

```bash
git config core.hooksPath .githooks   # the quick checks before every push
standards check                       # what CI would run for your change
```

**Tests never touch the machine they run on.** Incus, systemd, the firewall, Traefik's files and GitHub are fakes; never point devbox, its tests or its scripts at the real system of the machine you work on.

## Commands

| Command | What it does |
| --- | --- |
| `standards check` | What CI would run for your change: the tests it can affect, format, lint, hygiene, links. `--all` for everything |
| `standards suites`, `standards run <suite> [<test>]` | The suites; one of them, or one test of it, as CI runs it |
| `go test ./...`, `cargo test --workspace`, `pnpm -C web test` | Go, Rust, TypeScript |
| `pnpm -C web e2e` | The browser scenarios; arguments go to Playwright (`--project chromium wake`). Its browsers, once: `pnpm -C web --filter devbox-e2e exec playwright install chromium webkit` |
| `standards run budgets` | The budgets in `budgets.toml` |
| `pnpm -C web run build:app` | After changing `web/devrex`: rebuild the committed app |
| `pnpm -C tests/e2e run icons` | After changing a drawing of the icon (`web/devrex/public/icon-*.svg`): make its pictures again |
| `pnpm -C tests/e2e run pictures` | After changing how DevRex looks: take the pictures of the README again |
| `standards wait`, `standards why` | After a push: wait for CI and say what failed, with the lines that say why |

## How a command looks

`devbox_core::ui` (`crates/devbox-core/src/ui.rs`) draws the spinners, bars and colour (ARCHITECTURE.md § The terminal), for devbox and for moi. A server command's questions, steps and text are in `devbox_core::commands`, which both run; the CLI only maps flags to options. To make a new command look right: a row in `Command::activity`, a `ui::current().task("…").explain("…")` around each long step (`.expect(Duration)` when you know about how long it takes, `.count(done, total)` when you know how many things), `human()` for its report. To see it, run the binary on a terminal; `DEVBOX_PLAIN=1`, `NO_COLOR=1` or a pipe (`| cat`) show the plain output that the tests hold. `cargo test -p devbox-tests --test suite ui::` tests the module.

## CI

CI is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)). It finds the tests of Go, Rust and the web by itself; [`tests/ci.toml`](../tests/ci.toml) names what it cannot see: the container, compatibility, budget, fuzz and agent suites, the hygiene rules of this repository, and the release. No suite runs a real Incus instance (ARCHITECTURE.md § Limits). A test file that no suite would run fails the `sync` check.

The maintainer asks for a release, which CI builds, tests and publishes ([releases](architecture/releases.md)).

## Making a change

Read the file in [docs/architecture/](architecture/) for the part you touch, write the test first against the fakes, and update the docs in the same pull request. [CLAUDE.md](../CLAUDE.md) has the rules of the code, with the reason of each. A pull request merges when `ci / required` is green.
