# Tests

Every test in the repository lives here, apart from small unit tests of pure functions next to the code (`*_test.go` in the same package, `#[cfg(test)]`). `scripts/check-tests-location.sh` fails on test files anywhere else.

```
tests/
  go/<package>/     Go tests, as external test packages (package <name>_test)
  rust/             the devbox-tests crate: the CLI, setup plans, update, sync, context, config; src/hosts.rs is the fake server
  web/              Vitest suites for the boot screen
  e2e/              Playwright scenarios, the full-stack harness, the visual baselines
  container/        the gateway in front of the real OpenSSH server and the real Rex, in Docker
  agents/           qa and the skills devbox puts in the VM (Python); live/ runs them with real browsers and the Android emulator
  compat/           a consumer crate outside the workspace: the library crates as an embedder sees them
  perf/             the measurements behind budgets.toml
  fakes/            fake Incus and VM services
  fixtures/         golden files and recorded answers
```

**No test touches the machine it runs on.** No real Incus socket, `systemctl`, firewall or `/etc`. Everything the code does to a system goes through an interface with a real and a fake implementation (Go `internal/sys`, Rust `devbox_core::system::System`). Real git and the real OpenSSH client are used, in temporary directories and on sockets of their own.

## Running

| Command | Needs | Runs |
|---|---|---|
| `go test ./...` | Go, git, OpenSSH | Go unit tests and `tests/go` (`-race -p 2` in CI) |
| `cargo test --workspace` | Rust, git | Rust unit tests and `tests/rust` |
| `pnpm -C web test` | Node, pnpm | `tests/web` |
| `scripts/e2e.sh` | all three, and Playwright's browsers | `tests/e2e`; arguments go to Playwright: `scripts/e2e.sh --project chromium wake` |
| `scripts/ci.sh` | all of it | every stage CI runs; `scripts/ci.sh static go` for some |

Browsers, once: `pnpm -C web --filter devbox-e2e exec playwright install chromium webkit`.

The stages of `scripts/ci.sh` are the stages of CI (`tests/ci.toml`, run by the shared pipeline): `static` (formatters, linters, unused code and dependencies, vulnerability checks, the committed boot screen up to date, repository hygiene, links in the docs), `go`, `rust`, `compat`, `web`, `e2e`, `agents`, `container`, `build`, `budgets`, nightly `fuzz`, and `agents-live` on a release or a change to what it runs. Every test file must be matched by a stage's `covers` in `tests/ci.toml`, or CI fails. A pull request merges when `ci / required` is green, which is all of them.

## The fakes

A fake is only worth something if it answers like the real thing, so each is held to a recording or a standard:

- **Incus** (`fakes/incus`): the part of Incus's REST API devbox uses, on a unix socket, with delays and failures a test can switch on (a start that fails, a restore that fails, a socket that is gone) and a log of what it was asked. `fixtures/incus/` holds what a real Incus 6.0 answered in the nightly run; the fake is tested to answer with the same shapes. Like Incus, it restores saved memory only when a start asks for it. It has storage pools (`SetPool`: driver, source, total and used; `SilencePool` for one that cannot be measured); the host's `/proc`, `/sys` and disks beside it are `sys.FakeDisks`. The Rust fake Incus has the same (`pool_bytes`, `pool_driver`, `pool_source`, `pool_silent`). `fixtures/pool/cases.json` is the measure of a pool case by case, run by `go/pool` and `rust/tests/pool.rs`.
- **The VM's services** (`fakes/sshd`, `fakes/wsecho` and the test harnesses): stand-ins for code-server and for sshd (a real SSH server with a shell, exec, sftp, forwards and agent forwarding).

- **The host** (`rust/src/hosts.rs`): a `FakeSystem` that answers as a server with Incus, Dokploy's Traefik and Docker network, an installed release, `systemctl` that remembers what is on, and the outside view (`api.ipify.org`, `ssh-keyscan`) for `doctor`. `fixtures/hosts/` holds a host as an earlier release left it (`v2.12.0/`: every file with mode and owner, and the VM's Incus settings), which the update's unattended `up` and `down` are run on.

## Real programs (`container/`)

`scripts/ci.sh container` builds `container/vm/Dockerfile` (Ubuntu with OpenSSH and Rex, pinned by digest and by the `.deb`'s SHA-256) and runs the gateway in the test process in front of it, with the fake Incus pausing the container on a stop and unpausing it on a start. The host's OpenSSH client and, in a second container, the real Rex client (through `rex __internal dial-stdio` over `ssh devbox`) go through the gateway across wakes; one test puts the built `devbox` into the VM, and a shell in a Rex terminal draws the gateway's line and its prompt again across a wake. It needs Docker and the network; without `DEVBOX_CONTAINER_TESTS` set (`go test ./...`) it skips.

## End to end (`e2e/`)

Playwright starts `go run ./tests/e2e/harness`: a fake Incus, the real gateway behind a TLS front that plays Traefik, and a fake code-server and sshd, all in one process. The editor is `https://127.0.0.1:47101`, and a control API on `:47100` resets the stack and injects faults (`POST /reset`, `POST /set?…`, `GET /incus`); `e2e/stack.ts` wraps it.

Every scenario runs in two projects: WebKit with an iPhone profile, and desktop Chromium.

SSH is tested with the real OpenSSH client in `go/gateway/openssh_test.go`, because it needs no browser.

Three Rust test files go through a real boundary, where a bug lived between two parts that were each tested alone, and need the program on the machine: `rust/tests/binary.rs` runs the built `devbox` on a real pty and with a real pipe (`script`, from util-linux); `rust/tests/pair.rs` has OpenSSH's own `ssh -G` read the `~/.ssh/config` the pair block wrote, and the real `curl` post the key to a listener of the test's; `rust/tests/sync_matrix.rs` and `sessions.rs` run the cleanup on real git repositories.

### The look of the UI

`e2e/visual/` compares a screenshot of every state of the boot screen (390×844 at 2x, clock stopped, animations off, fixed data from `fixtures/boot/`) with a baseline, `<screen>-<project>-<platform>.png`. More than 2 % of pixels differing fails.

**The baselines are the design.** A change that alters them changes how devbox looks, and says so in its pull request. Baselines are per platform, and CI compares the Linux ones:

```bash
scripts/e2e.sh --update-baselines     # rewrites them for the platform you are on
```

For Linux baselines from another system, run the CI workflow by hand with `update_baselines` and commit the artifact it uploads.

## Budgets (`perf/`)

Speed is tested like behaviour. `budgets.toml` at the root has a limit for each metric; the programs in `perf/` measure release builds against the fakes and write `metric = value` lines; `scripts/budgets.sh` compares them, prints a table, and fails when a metric is more than 10 % over its budget, or was not measured at all. Metrics ending in `_rps` or `_mbps` are minimums.

The budgets are for Linux, where devbox runs, and are enforced there. On another system `scripts/ci.sh budgets` measures and prints, but does not fail: starting a process alone costs several milliseconds more on macOS.

## Fuzzing

Everything the gateway parses from outside itself has a fuzz target: request headers, cookies, config files (`go/fuzz`, `go/gateway/fuzz_test.go`; for the Rust config parsers, property tests in `rust/tests/config_property.rs`). Their seeds run with every `go test`. `scripts/fuzz.sh` runs each for a minute, which CI does every night.

## Adding a test

- Put it in the folder for its language; it is picked up by its name.
- Name it for the behaviour it holds (`TestAPageLoadWithoutACookieNeverWakesTheVM`), not for the function it calls.
- Output that another program reads (JSON, health strings, the files of a release) is compared with a golden file in `fixtures/`. Go and Rust tests rewrite theirs with `UPDATE_GOLDEN=1`; read the diff before committing it.
- Wait for a state, never for a time. A test that fails now and then is a bug until shown otherwise, and several of the ones this project had were races in devbox itself.
- A skipped test says why (`t.Skip("reason")`, `#[ignore = "reason"]`); `.only` and `.skip` fail the build.
- Fixtures use `example.com`, the user `dev`, and secrets that start with `FAKE`.
