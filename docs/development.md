# Development

How to build devbox, test it and change it. How each part works is in [ARCHITECTURE.md](../ARCHITECTURE.md), the rules in [CLAUDE.md](../CLAUDE.md), and the test layout in [tests/README.md](../tests/README.md).

## Setup

Go, Rust (through rustup) and Node with pnpm, at the versions pinned in `go.mod`, `rust-toolchain.toml`, `.node-version` and `web/package.json`; tmux, git and an OpenSSH client for the tests; Docker for the gateway image and the budgets. devbox's own dotfiles set this up (Node and pnpm through mise, Rust through rustup).

```bash
pnpm -C web install
git config core.hooksPath .githooks   # hygiene, test locations and links before every push
scripts/ci.sh static go               # two stages of CI
```

**Tests never touch the machine they run on.** Incus, Docker, systemd, the firewall, Traefik's files, GitHub and the push service are fakes; never point devbox, its tests or its scripts at the real system of the machine you work on. The real thing runs nightly on a throwaway runner.

## Commands

| Command                       | What it does                                                                                       |
| ----------------------------- | -------------------------------------------------------------------------------------------------- |
| `scripts/ci.sh`               | Everything CI runs                                                                                 |
| `scripts/ci.sh <stage>…`      | Some stages: `static go rust compat ssh-client web e2e build budgets`                              |
| `go test ./...`               | Go                                                                                                 |
| `cargo test --workspace`      | Rust                                                                                               |
| `pnpm -C web test`            | TypeScript                                                                                         |
| `scripts/e2e.sh`              | The browser scenarios (`--update-baselines` rewrites the visual baselines: a design change)        |
| `scripts/budgets.sh`          | The budgets in `budgets.toml`                                                                      |
| `scripts/gen.sh`              | After changing `contracts/` or `web/`: regenerate what is committed                                |
| `scripts/fuzz.sh <seconds>`   | Fuzz everything devbox parses from outside itself                                                  |
| `scripts/nightly.sh`          | The real-VM run (only on a throwaway machine with KVM: it installs Incus and Docker)               |
| `scripts/check-hygiene.sh`    | Repository hygiene (with `HYGIENE_DENYLIST`, also personal identifiers)                            |
| `scripts/check-tests-location.sh`, `python3 scripts/check-links.py` | Tests live in `tests/`; the docs' links resolve                               |
| `scripts/package-release.sh`, `scripts/publish-crates.sh --dry-run` | What a release and a crate publish would contain                              |

## CI

CI is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)). Each stage in [`tests/ci.toml`](../tests/ci.toml) runs one stage of `scripts/ci.sh`, so what CI runs is what you run. `build` runs on an amd64 and an arm64 runner, `ssh-client` on macOS. Nightly, and on pull requests that change their script: `fuzz` and `real-vm`. To try a release on a real VM, use *Run workflow* with mode `nightly` and the tag as args; to rewrite the visual baselines, mode `ci` with args `update-baselines` (they are uploaded as the `visual-baselines` artifact).

Every test file must be matched by a stage's `covers`, or CI fails. A stage that passes on its retry is reported as flaky, in the run summary and the notification. The pre-push hook runs the `[quick]` list; `git push --no-verify` skips it once.

Releases are the `[[release]]` channels of `tests/ci.toml` (`v*`, `ssh-v*`, `crates-v*`), run by the shared pipeline on a tag; hub deployments are `deploy-hub.yml`. CLAUDE.md §7 has the procedure.

## Making a change

Follow CLAUDE.md §3: read the guide in `docs/` and the section of ARCHITECTURE.md for the part you touch, write the test first against the fakes, `scripts/ci.sh` green, update the docs. One focused pull request, squash-merged when `ci / required` is green.
