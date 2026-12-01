# Tests

Every test in the repository lives here, apart from small unit tests of pure functions next to the code (`*_test.go` in the same package, `#[cfg(test)]`). `scripts/check-tests-location.sh` fails on test files anywhere else.

```
tests/
  go/<package>/     Go tests, as external test packages (package <name>_test)
  rust/             the devbox-tests crate: the CLI, setup plans, sync, context, contracts
  web/              Vitest suites for the boot screen, the agents app and the shared code
  e2e/              Playwright scenarios, the full-stack harness, the visual baselines
  compat/           a consumer crate outside the workspace: the library crates as an embedder sees them
  perf/             the measurements behind budgets.toml
  fakes/            fake Incus, GitHub, push service, VM services and agents
  fixtures/         golden files and recorded answers
```

**No test touches the machine it runs on.** No real Incus socket, Docker, `systemctl`, firewall or `/etc`. Everything the code does to a system goes through an interface with a real and a fake implementation (Go `internal/sys`, Rust `devbox_core::system::System`). Real tmux, real git and the real OpenSSH client are used, in temporary directories and on sockets of their own.

## Running

| Command | Needs | Runs |
|---|---|---|
| `go test ./...` | Go, tmux, git, OpenSSH | Go unit tests and `tests/go` (`-race -p 2` in CI) |
| `cargo test --workspace` | Rust, git | Rust unit tests and `tests/rust` |
| `pnpm -C web test` | Node, pnpm | `tests/web` |
| `scripts/e2e.sh` | all three, and Playwright's browsers | `tests/e2e`; arguments go to Playwright: `scripts/e2e.sh --project chromium wake` |
| `scripts/ci.sh` | all of it | every stage CI runs; `scripts/ci.sh static go` for some |

Browsers, once: `pnpm -C web --filter devbox-e2e exec playwright install chromium webkit`.

The stages of `scripts/ci.sh` are the stages of CI (`tests/ci.toml`, run by the shared pipeline): `static` (formatters, linters, unused code and dependencies, vulnerability checks, generated code up to date, repository hygiene, links in the docs), `go`, `rust`, `compat`, `ssh-client` (the SSH setup script under macOS's `/bin/sh`), `web`, `e2e`, `build`, `budgets`, and nightly `fuzz` and `real-vm`. Every test file must be matched by a stage's `covers` in `tests/ci.toml`, or CI fails. A pull request merges when `ci / required` is green, which is all of them.

## The fakes

A fake is only worth something if it answers like the real thing, so each is held to a recording or a standard:

- **Incus** (`fakes/incus`): the part of Incus's REST API devbox uses, on a unix socket, with delays and failures a test can switch on (a start that fails, a restore that fails, a socket that is gone) and a log of what it was asked. `fixtures/incus/` holds what a real Incus 6.0 answered in the nightly run; the fake is tested to answer with the same shapes. Like Incus, it restores saved memory only when a start asks for it.
- **GitHub** (`fakes/github`): repositories, deployments and their statuses, artifacts, releases. Held to answers recorded from GitHub's API (`fixtures/github/`).
- **Push service** (`fakes/push`): a push service and a browser in one. It hands out subscriptions, checks the VAPID token, decrypts the message as a browser would (RFC 8291), and can answer 410.
- **The VM's services** (`fakes/sshd`, `fakes/wsecho` and the test harnesses): stand-ins for code-server and for sshd (a real SSH server with a shell, exec, sftp, forwards and agent forwarding). The hub in the tests is the real hub.
- **Agents** (`fakes/agents/agent.sh`, put on `PATH` as `claude`, `codex` and `opencode`): they print a little of the agent's screen and send its hook payloads through the real relay, driven by what is typed into their terminal (`tool`, `ask`, `stop`, `error`, `quit`, `crash`).

## What an agent really sends

The hub's behaviour depends on what Claude Code, Codex and opencode send and which keys their prompts take, so the fixtures say where each came from ([fixtures/hooks/README.md](fixtures/hooks/README.md)), and that file says how to record them again when an agent changes.

## End to end (`e2e/`)

Playwright starts `go run ./tests/e2e/harness`: a fake Incus, the real gateway behind a TLS front that plays Traefik, a fake code-server, the real hub with real tmux and the fake agents, the real `devbox sync` on three small repositories, and the fake push service, all in one process. The editor is `https://127.0.0.1:47101`, the agents app `:47102`, and a control API on `:47100` resets the stack and injects faults (`POST /reset`, `POST /set?…`, `GET /incus`, `GET /push`); `e2e/stack.ts` wraps it.

Every scenario runs in two projects: **WebKit with an iPhone profile**, which is the device the app is made for, and desktop Chromium.

SSH is tested with the real OpenSSH client in `go/gateway/openssh_test.go`, and the hub updating itself in `go/update`, because neither needs a browser.

### The look of the UI

`e2e/visual/` compares a screenshot of every screen of the boot screen and the agents app (390×844 at 2x, clock stopped, animations off, fixed data from `fixtures/boot/` and `fixtures/app/`) with a baseline, `<screen>-<project>-<platform>.png`. More than 2 % of pixels differing fails.

**The baselines are the design.** A change that alters them changes how devbox looks, and says so in its pull request. Baselines are per platform, and CI compares the Linux ones:

```bash
scripts/e2e.sh --update-baselines     # rewrites them for the platform you are on
```

For Linux baselines from another system, run the CI workflow by hand with `update_baselines` and commit the artifact it uploads.

## Budgets (`perf/`)

Speed is tested like behaviour. `budgets.toml` at the root has a limit for each metric; the programs in `perf/` measure release builds against the fakes and write `metric = value` lines; `scripts/budgets.sh` compares them, prints a table, and fails when a metric is more than 10 % over its budget, or was not measured at all. Metrics ending in `_rps` or `_mbps` are minimums.

The budgets are for Linux, where devbox runs, and are enforced there. On another system `scripts/ci.sh budgets` measures and prints, but does not fail: starting a process alone costs several milliseconds more on macOS.

## Fuzzing

Everything devbox parses from outside itself has a fuzz target: request headers, cookies, WebSocket frames, agent events, sync output, config files (`go/fuzz`, `go/gateway/fuzz_test.go`, `go/wsconn`; for the Rust config parsers, property tests in `rust/tests/config_property.rs`). Their seeds run with every `go test`. `scripts/fuzz.sh` runs each for a minute, which CI does every night.

## The real thing, nightly

`scripts/nightly.sh` is the one place devbox runs against a real system: a throwaway GitHub runner with KVM. It refuses to run anywhere else, because it changes the machine. It installs Incus, puts a Traefik in front, deploys the gateway with Docker Compose, runs `devbox up`, and then checks what the fakes cannot prove: `ssh devbox` with the real OpenSSH client through Traefik and the gateway; a stateful sleep; a wake over HTTP and one over SSH, each finding the same boot id and the same process still running; and `devbox down --destroy` leaving nothing behind. Started by hand with a `release`, it uses that release the way a user would, from `install.sh`.

## Adding a test

- Put it in the folder for its language; it is picked up by its name.
- Name it for the behaviour it holds (`TestAnAgentThatCrashesIsNoticedByItsMissingProcess`), not for the function it calls.
- Output that another program reads (JSON, health strings, the files of a release) is compared with a golden file in `fixtures/`. Go and Rust tests rewrite theirs with `UPDATE_GOLDEN=1`; read the diff before committing it.
- Wait for a state, never for a time. A test that fails now and then is a bug until shown otherwise, and several of the ones this project had were races in devbox itself.
- A skipped test says why (`t.Skip("reason")`, `#[ignore = "reason"]`); `.only` and `.skip` fail the build.
- Fixtures use `example.com`, the user `dev`, and secrets that start with `FAKE`.
