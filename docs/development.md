# Development

How to build devbox, test it and change it. How each part works is in [ARCHITECTURE.md](../ARCHITECTURE.md), the rules in [CLAUDE.md](../CLAUDE.md), and the test layout in [tests/README.md](../tests/README.md).

## Setup

Go, Rust (through rustup) and Node with pnpm, at the versions pinned in `go.mod`, `rust-toolchain.toml`, `.node-version` and `web/package.json`; git and an OpenSSH client for the tests. In a devbox, your dotfiles' `[vm] mise` and `rust` set this up ([dotfiles.md](dotfiles.md)).

```bash
pnpm -C web install
git config core.hooksPath .githooks   # hygiene, test locations and links before every push
scripts/ci.sh static go               # two stages of CI
```

**Tests never touch the machine they run on.** Incus, systemd, the firewall, Traefik's files and GitHub are fakes; never point devbox, its tests or its scripts at the real system of the machine you work on.

## Commands

| Command                       | What it does                                                                                       |
| ----------------------------- | -------------------------------------------------------------------------------------------------- |
| `scripts/ci.sh`               | Everything CI runs                                                                                 |
| `scripts/ci.sh <stage>…`      | Some stages: `static go rust compat web e2e build budgets`                                         |
| `go test ./...`               | Go                                                                                                 |
| `cargo test --workspace`      | Rust                                                                                               |
| `pnpm -C web test`            | TypeScript                                                                                         |
| `scripts/e2e.sh`              | The browser scenarios (`--update-baselines` rewrites the visual baselines: a design change)        |
| `scripts/budgets.sh`          | The budgets in `budgets.toml`                                                                      |
| `scripts/build-boot.sh`       | After changing `web/gateway-ui`: rebuild the committed boot screen (`--check` compares)             |
| `scripts/fuzz.sh <seconds>`   | Fuzz everything devbox parses from outside itself                                                  |
| `scripts/check-hygiene.sh`    | Repository hygiene (with `HYGIENE_DENYLIST`, also personal identifiers)                            |
| `scripts/check-tests-location.sh`, `python3 scripts/check-links.py` | Tests live in `tests/`; the docs' links resolve                               |
| `scripts/package-release.sh`, `scripts/publish-crates.sh --dry-run` | What a release and a crate publish would contain                              |

## How a command looks

`devbox_core::ui` (`crates/devbox-core/src/ui.rs`) draws the spinners, bars and colour (ARCHITECTURE.md § The terminal), for devbox and for moi. A server command's questions, steps and text are in `devbox_core::commands`, which both run; the CLI only maps flags to options. To make a new command look right: a row in `Command::activity`, a `ui::current().task("…").explain("…")` around each long step (`.expect(Duration)` when you know about how long it takes, `.count(done, total)` when you know how many things), `human()` for its report. To see it, run the binary on a terminal; `DEVBOX_PLAIN=1`, `NO_COLOR=1` or a pipe (`| cat`) show the plain output that the tests hold. `cargo test -p devbox-tests --test suite ui::` tests the module.

## CI

CI is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)). Each stage in [`tests/ci.toml`](../tests/ci.toml) runs one stage of `scripts/ci.sh`, so what CI runs is what you run. `build` runs on an amd64 and an arm64 runner. Nightly, and on pull requests that change its script: `fuzz`. To rewrite the visual baselines, use *Run workflow* with mode `ci` and args `update-baselines` (they are uploaded as the `visual-baselines` artifact). No stage runs a real Incus instance (ARCHITECTURE.md § Limits).

Every test file must be matched by a stage's `covers`, or CI fails. A stage that passes on its retry is reported as flaky, in the run summary and the notification. The pre-push hook runs the `[quick]` list; `git push --no-verify` skips it once.

Releases are the `[[release]]` channels of `tests/ci.toml` (`v*`, `crates-v*`), run by the shared pipeline on a tag. CLAUDE.md §7 has the procedure.

## Making a change

Follow CLAUDE.md §4: read the section of ARCHITECTURE.md for the part you touch, write the test first against the fakes, update the docs. The pull request runs every stage; `scripts/ci.sh <stage>` is what each of them runs.
