# Tests

Every test in the repository lives here, apart from small unit tests of pure functions next to the code (`*_test.go` in the same package, `#[cfg(test)]`). CI's `sync` check fails on a test file that nothing would run.

```
tests/
  go/<package>/     Go tests, as external test packages (package <name>_test)
  rust/             the devbox-tests crate: the CLI, setup plans, update, sync, context, config; src/hosts.rs is the fake server
  web/              Vitest suites for DevRex
  e2e/              Playwright scenarios, the full-stack harness, the visual baselines
  container/        the gateway in front of the real OpenSSH server and the real Rex, in Docker
  upgrade/          the update of a server, with a real Incus, a real VM and a real Traefik
  agents/           qa and the skills devbox puts in the VM (Python); live/ runs them with real browsers and the Android emulator
  compat/           a consumer crate outside the workspace: the library crates as an embedder sees them
  perf/             the measurements behind budgets.toml
  fakes/            fake Incus and VM services, Rex, Claude Code, a model, a system's passkeys
  fixtures/         golden files and recorded answers
```

**No test touches the machine it runs on.** No real Incus socket, `systemctl`, firewall or `/etc`. Everything the code does to a system goes through an interface with a real and a fake implementation (Go `internal/sys`, Rust `devbox_core::system::System`). Real git and the real OpenSSH client are used, in temporary directories and on sockets of their own.

## Running

| Command | Needs | Runs |
|---|---|---|
| `go test ./...` | Go, git, OpenSSH | Go unit tests and `tests/go` (`-race -p 2` in CI) |
| `cargo test --workspace` | Rust, git | Rust unit tests and `tests/rust` |
| `pnpm -C web test` | Node, pnpm | `tests/web` |
| `pnpm -C web e2e` | all three, and Playwright's browsers | `tests/e2e`; arguments go to Playwright: `pnpm -C web e2e --project chromium wake` |
| `standards check` | what the change needs | what CI would run for the change ([docs/development.md](../docs/development.md)) |

Browsers, once: `pnpm -C web --filter devbox-e2e exec playwright install chromium webkit`.

CI is the shared pipeline ([prabhask5/standards](https://github.com/prabhask5/standards)): it finds these tests by itself, and `tests/ci.toml` names the suites it cannot see (`standards suites` lists them all). A pull request merges when `ci / required` is green.

## The fakes

A fake is only worth something if it answers like the real thing, so each is held to a recording or a standard:

- **Incus** (`fakes/incus`): the part of Incus's REST API devbox uses, on a unix socket, with delays and failures a test can switch on (a start that fails, a restore that fails, a socket that is gone) and a log of what it was asked. `fixtures/incus/` holds what a real Incus 6.0 answered; the fake is tested to answer with the same shapes. Like Incus, it restores saved memory only when a start asks for it. It has storage pools (`SetPool`: driver, source, total and used; `SilencePool` for one that cannot be measured); the host's `/proc`, `/sys` and disks beside it are `sys.FakeDisks`. The Rust fake Incus has the same (`pool_bytes`, `pool_driver`, `pool_source`, `pool_silent`). `fixtures/pool/cases.json` is the measure of a pool case by case, run by `go/pool` and `rust/tests/pool.rs`.
- **The VM's services** (`fakes/sshd`, `fakes/wsecho` and the test harnesses): stand-ins for code-server and for sshd (a real SSH server that runs the commands the gateway sends).

- **What runs in DevRex's sessions**: `fakes/rex` speaks Rex's own protocol with real terminals, `fakes/claude` writes the transcript and runs the hooks that Claude Code does, and `fakes/model` is a model that does what its message says (`run`, `ask`, `write`…), for the three real agents. The tests of `go/devrexd` hold the first two to the real programs: with `DEVREX_REAL=1` the same tests run with Rex, Claude Code, Codex and opencode themselves, which `agents/live/devrexd.sh` does every night with the newest of each. `fakes/box` is a whole devrexd on them, for the browser.
- **The host** (`rust/src/hosts.rs`): a `FakeSystem` that answers as a server with Incus, Dokploy's Traefik and Docker network, an installed release, `systemctl` that remembers what is on, and the server's public address (`api.ipify.org`) for `doctor`. `fixtures/hosts/` holds a host as a release left it (`v1.0.0/`: every file with mode and owner, and the VM's Incus settings), which the update's unattended `up` and `down` are run on.

## Real programs (`container/`)

`standards run container` builds `container/vm/Dockerfile` (Ubuntu with OpenSSH and Rex, pinned by digest and by the `.deb`'s SHA-256) and runs the gateway in the test process in front of it, with the fake Incus pausing the container on a stop and unpausing it on a start. The gateway sleeps and wakes it, and waits for the real Rex; one test puts the built `devbox` into the VM, and a shell in a Rex terminal draws the gateway's line and its prompt again across a wake. It needs Docker and the network; without the build tag `container` (`go test ./...`) it is not there.

## An update, for real (`upgrade/`)

`tests/upgrade/run.sh [<from>] [<to>]` sets a release up with a real Incus, a real VM and a real Traefik, makes what a user makes there (a passcode, settings, a schedule, files, a program that runs) and updates it to this checkout: awake, asleep, and to a release that does not come up, after which the server is back on the one before. Everything must still be there each time, the sign-in included. CI runs it every night and before a release; by hand it needs a machine that is thrown away, with KVM: `standards machine run -- env DEVBOX_THROWAWAY=1 tests/upgrade/run.sh v2.8.1`.

## End to end (`e2e/`)

Playwright starts `go run ./tests/e2e/harness`: a fake Incus, the real gateway behind a TLS front that plays Traefik, and a fake code-server and sshd, all in one process. The editor is `https://127.0.0.1:27101`, and a control API on `:27100` resets the stack and injects faults (`POST /reset`, `POST /set?…`, `GET /incus`); `e2e/stack.ts` wraps it.

DevRex is at `https://127.0.0.1:27102` in the same stack. `journeys.spec.ts` plays every journey of its demo and looks for what none of them shows, `demo.spec.ts` uses the demo's bar (ARCHITECTURE.md § DevRex, *Demo mode*); `pnpm run lengths https://127.0.0.1:27102 <journey>` measures a journey that changed. `devrex.spec.ts` uses the app as a person does, on the real gateway and the real devrexd: `POST /reset?devrex=1` puts one in the devbox, `POST /session` gives the cookie of somebody who signed in, and `POST /link` the link of `devbox passcode`.

Every scenario runs in two projects: WebKit with an iPhone profile, and desktop Chromium.



Two Rust test files go through a real boundary, where two parts that are each tested alone meet, and need the program on the machine: `rust/tests/binary.rs` runs the built `devbox` on a real pty and with a real pipe (`script`, from util-linux); `rust/tests/sync_matrix.rs` and `sessions.rs` run the cleanup on real git repositories.

### The look of the UI

`e2e/visual/` compares a screenshot of every state of the boot screen (390×844 at 2x, clock stopped, animations off, fixed data from `fixtures/boot/`) with a baseline, `<screen>-<project>-<platform>.png`. More than 0.1 % of pixels differing fails: one changed word is more than that, and the same picture taken on another of CI's machines is a hundredth of it.

**The baselines are the design.** A change that alters them changes how devbox looks, and says so in its pull request. Baselines are per platform, and CI compares the Linux ones:

```bash
pnpm -C web e2e --update-snapshots     # rewrites them for the platform you are on
```

For Linux baselines from another system, push the change and take the `-actual.png` files from the artifact of the failed `e2e` job.

## Budgets (`perf/`)

Speed is tested like behaviour. `budgets.toml` at the root has a limit for each metric; the programs in `perf/` measure release builds against the fakes and write `metric = value` lines; `standards run budgets` holds them to it. A metric over its budget fails when the commit the change starts from, measured on the same machine, does better, so a slow runner is never what fails; so does one that was not measured at all. The metrics under `[[budget]]` with a `min` are minimums.

The budgets are for Linux, where devbox runs, and are enforced there: starting a process alone costs several milliseconds more on macOS.

## Fuzzing

Everything the gateway parses from outside itself has a fuzz target: request headers, cookies, config files (`go/fuzz`, `go/gateway/fuzz_test.go`; for the Rust config parsers, property tests in `rust/tests/suite/config_property.rs`). Their seeds run with every `go test`. CI runs each for longer every night (`standards run fuzz`).

## Adding a test

- Put it in the folder for its language; it is picked up by its name.
- Name it for the behaviour it holds (`TestAPageLoadWithoutACookieNeverWakesTheVM`), not for the function it calls.
- Output that another program reads (JSON, health strings, the files of a release) is compared with a golden file in `fixtures/`. Go and Rust tests rewrite theirs with `UPDATE_GOLDEN=1`; read the diff before committing it.
- Wait for a state, never for a time. A test that fails now and then is a bug until shown otherwise: it may be a race in devbox itself.
- A skipped test says why (`t.Skip("reason")`, `#[ignore = "reason"]`); `.only` and `.skip` fail the build.
- Fixtures use `example.com`, the user `dev`, and secrets that start with `FAKE`.
