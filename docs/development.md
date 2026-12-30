# Development

How to build devbox, test it and change it. How each part works is in [ARCHITECTURE.md](../ARCHITECTURE.md), the rules in [CLAUDE.md](../CLAUDE.md), and the test layout in [tests/README.md](../tests/README.md).

## Setup

Go, Rust (through rustup) and Node with pnpm, at the versions pinned in `go.mod`, `rust-toolchain.toml`, `.node-version` and `web/package.json`; git and an OpenSSH client for the tests. In a devbox, your dotfiles' `[vm] mise` and `rust` set this up ([dotfiles.md](dotfiles.md)).

```bash
pnpm -C web install
git config core.hooksPath .githooks   # the quick checks before every push
standards check                       # what CI would run for your change
```

**Tests never touch the machine they run on.** Incus, systemd, the firewall, Traefik's files and GitHub are fakes; never point devbox, its tests or its scripts at the real system of the machine you work on.

## Commands

`standards` is the command of the shared pipeline ([how to get it](https://github.com/prabhask5/standards#on-your-computer); a devbox has it). It runs a suite exactly as CI does.

| Command | What it does |
| --- | --- |
| `standards check` | What CI would run for your change: the tests it can affect, format, lint, hygiene, links. `--all` for everything |
| `standards suites`, `standards run <suite> [<test>]` | The suites; one of them, or one test of it |
| `go test ./...`, `cargo test --workspace`, `pnpm -C web test` | Go, Rust, TypeScript |
| `pnpm -C web e2e` | The browser scenarios; arguments go to Playwright (`--project chromium wake`) |
| `standards run budgets` | The budgets in `budgets.toml` |
| `pnpm -C web run build:app` | After changing `web/devrex`: rebuild the committed app |
| `pnpm -C tests/e2e run icons` | After changing a drawing of the icon (`web/devrex/public/icon-*.svg`): make its pictures again |
| `standards wait`, `standards why` | After a push: wait for CI and say what failed, with the lines that say why |

## How a command looks

`devbox_core::ui` (`crates/devbox-core/src/ui.rs`) draws the spinners, bars and colour (ARCHITECTURE.md § The terminal), for devbox and for moi. A server command's questions, steps and text are in `devbox_core::commands`, which both run; the CLI only maps flags to options. To make a new command look right: a row in `Command::activity`, a `ui::current().task("…").explain("…")` around each long step (`.expect(Duration)` when you know about how long it takes, `.count(done, total)` when you know how many things), `human()` for its report. To see it, run the binary on a terminal; `DEVBOX_PLAIN=1`, `NO_COLOR=1` or a pipe (`| cat`) show the plain output that the tests hold. `cargo test -p devbox-tests --test suite ui::` tests the module.

## CI

CI is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)). It finds the tests of Go, Rust and the web by itself; [`tests/ci.toml`](../tests/ci.toml) names what it cannot see: the container, compatibility, budget, fuzz and agent suites, the hygiene rules of this repository, and the release. No suite runs a real Incus instance (ARCHITECTURE.md § Limits). A test file that no suite would run fails the `sync` check.

A release is asked for: `standards release minor` (CLAUDE.md § 7).

## Making a change

Follow CLAUDE.md § 4: read the section of ARCHITECTURE.md for the part you touch, write the test first against the fakes, update the docs. A pull request merges when `ci / required` is green.
