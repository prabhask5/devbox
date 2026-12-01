# devbox

Context for anyone, person or AI, who works on this code. What devbox does for its user is in `README.md` and `docs/`; how to test is in `tests/README.md`; this file is the rules and the reasons that are not visible in the code; [ARCHITECTURE.md](ARCHITECTURE.md) explains how every part works; `docs/development.md` has the commands. When the code and a document disagree, fix one of them in the same change.

## 1. What it is

**devbox** turns one Linux server with Incus into a personal, always-reachable development machine built for AI-assisted work: a VM that sleeps when idle (memory saved to disk, Incus stateful stop) and wakes when its owner arrives; VS Code in the browser; an installable app to watch, answer and start coding agents that run in tmux; `ssh devbox` from anywhere; every GitHub repository kept current; a generated description of the owner's work for agents to read; and one command, `devbox up`, that sets up, rebuilds or adopts all of it.

It must work on any Linux server with systemd, Incus and Docker, configured only through devbox's own files. Whatever is personal lives in the owner's private dotfiles repository (`docs/dotfiles.md`).

The pillars, used to break ties:

1. **Never lose work.** Sync never destroys local changes; sleep never discards running state; updates go back on failure. When in doubt, leave things exactly as they were and tell the owner.
2. **Fast.** The gateway adds microseconds to a request. Hooks return in a few milliseconds so agents never wait. Idle cost is near zero. `budgets.toml` is enforced in CI.
3. **Correct by test, not by hope.** Every message between components is a typed, versioned contract, and every behaviour has a test against a faithful fake. A feature without its tests is not done.
4. **Adopt, never sever.** Existing VMs, Traefik routes and firewall rules are adopted in place. Setup is idempotent and reversible; `devbox down` restores what was there.
5. **One owner, secure by default.** Every public surface requires a credential; internal surfaces are not reachable from outside; secrets never leave their files.

Not in scope: several users, several VMs per host (instance names are configurable everywhere so this can come), Kubernetes, other hypervisors, Windows or macOS as the server, a native phone app, hosting a model.

## 2. Components

| Component | Runs on | Language | What it does |
|---|---|---|---|
| `devbox-gateway` | host, Docker container | Go + embedded boot screen | The only way into the VM: proxy for the editor and the agents app, its own SSH server, wake, boot screen with ETA, idle sleep, health |
| `devbox-ssh` | the owner's computers | Go | SSH-over-WebSocket `ProxyCommand`, and `setup.sh`, which pairs a computer |
| `devbox-hub` | VM, systemd user service | Go + embedded PWA | Agent sessions in tmux, hook events, web push, the agents app, idle and sync status for the gateway. Subcommands: `serve`, `event` (the hook relay), `agent`, `update`, `selftest`, `healthcheck` |
| `devbox` | host and VM | Rust | Host: `up`, `down`, `status`, `doctor`, `connect`, `password`, `ssh`. VM: `sync`, `context`. The crate is `devbox-cli`, on crates.io with each release |
| `devbox-core`, `devbox-sync`, `devbox-context` | | Rust | The libraries behind the CLI, published on crates.io so another program can embed them (`docs/embedding.md`) |
| `gateway-ui`, `hub-app` | browser | TypeScript, Preact, Vite | Built to static files that are committed and embedded in the Go binaries (`web/README.md`) |

The long-running network services are Go: fast start, small static binaries, good HTTP and proxy support, low memory. Everything that sets a machine up is Rust, so that moi (`github.com/prabhask5/moi`, a Rust daemon that runs a server) can embed it as a library. Messages between them are JSON Schema in `contracts/`, generated into all three languages (`contracts/README.md`).

```
contracts/     JSON Schemas of every message and config file; generated types are committed
cmd/           Go mains: devbox-gateway, devbox-hub, devbox-ssh (+ setup.sh)
internal/      Go packages: gateway, hub (+ adapters), update, incus, relay, hooks, tmux, webpush, wsconn,
               proto (generated), config, schema, secret, password, sys, httpx, cli
crates/        devbox-cli (the `devbox` binary), devbox-core, devbox-sync, devbox-context
crates/devbox-core/vm/   what is installed into the VM, embedded in the CLI: installer, units, cloud-init, defaults
web/           pnpm workspace: gateway-ui, hub-app, shared
deploy/gateway/  Dockerfile and compose.yml
install.sh     installs the devbox command on a host from a release; the owner serves it at get.prabhas.io/devbox/install.sh
docs/          guides for users
tests/         every test, the fakes, the fixtures, the measurements
scripts/       ci.sh and its checks; what the workflows call
```

One Go module, one Cargo workspace, one pnpm workspace under `web/`. Toolchains are pinned (`go.mod`, `rust-toolchain.toml`, `.node-version`, `packageManager`). Where things are on a running system: `docs/configuration.md`.

## 3. Working on it

```bash
scripts/ci.sh              # everything CI runs; `scripts/ci.sh static go` for some stages
go test ./...              # Go
cargo test --workspace     # Rust
pnpm -C web test           # TypeScript; scripts/e2e.sh for the browser scenarios
scripts/gen.sh             # after changing contracts/ or web/: regenerates what is committed
```

How a change goes:

1. Read the guide in `docs/` for the behaviour you touch, and the section of ARCHITECTURE.md for its part. Decide what the behaviour should be before writing code.
2. Write the test first, in `tests/`, against the fakes. Then make it pass.
3. `scripts/ci.sh` green.
4. Update `README.md` and `docs/` for what a user can see, and this file for what the next developer must know. One focused pull request, squash-merged when the `ci / required` check is green.

Rules:

- **Never run devbox, its tests or its scripts against the real system of the machine you are on**: no real Incus socket, Docker, `systemctl`, firewall, Traefik files or `/etc`. All OS access goes through an interface with a real and a fake implementation (Go `internal/sys`; Rust `devbox_core::system::System`). The nightly workflow is where the real thing runs, on a throwaway runner.
- **Tests live in `tests/`**; only small unit tests of pure functions sit next to the code.
- **Contracts are generated.** Edit `contracts/*.schema.json`, run `scripts/gen.sh`.
- **Interfaces do not change casually**: `/__devbox/*`, the hub's `/devbox/*`, every `--json` output, the health strings, the config files, the names of a release's files, and the files `setup.sh` writes on a computer. Each is held by golden tests. Changing one is a breaking change: bump its contract version where it has one.
- **The look of the UI is fixed** by the baselines in `tests/e2e/visual/`. A change to them is a design change and is called out in the pull request.
- **A test is never weakened to make it pass** without saying why. A flaky test is a bug until shown otherwise; several were races in devbox.
- **What an outside program does is checked against that program** and written down in section 5 with its version. "The tests pass" is a claim about the fakes.
- Never commit secrets; fixtures use values that start with `FAKE`, `example.com`, the user `dev`.
- Go: standard library first, no cgo (static binaries; SQLite is `modernc.org/sqlite`), `gofmt`, `go vet`, `golangci-lint`, `staticcheck`, `deadcode`, `govulncheck`. Rust: stable, edition 2024, `clippy -D warnings`, `cargo deny`, `thiserror` in libraries, `#![forbid(unsafe_code)]`. TypeScript: strict, `eslint`, `prettier`, `knip`.
- `scripts/check-hygiene.sh` (in `static`) fails on debug output, to-do markers, stray or large files, skipped tests without a reason, Actions not pinned by commit, an unexpected top-level path, and personal identifiers (the list is the `HYGIENE_DENYLIST` CI secret, so that it is not committed).

## 4. How each part works

[ARCHITECTURE.md](ARCHITECTURE.md) explains every part in depth: the gateway and its SSH server, the hub, sync, context, setup, updates and the library crates, with the invariants and the reasons that are not visible in the code. Read the section for the part you change before changing it, and update it in the same pull request when how something works changes.

## 5. What outside programs do

Recorded with the evidence and the version it was checked against. Re-check when the program changes; a wrong assumption here is a bug no test of ours catches.

**Claude Code** (recorded from 2.1.332; `tests/fixtures/hooks/`): hooks are merged into `~/.claude/settings.json`, never symlinked, because Claude rewrites the file. A permission prompt lists numbered options and takes their digits: `1` is yes, `2` is the yes that also stops it asking, Esc declines. A prompt with no second yes has "No" as option 2, so "Always" declines there, which is the safe way to be wrong. Claude has no hook called Error: a turn that ends in an API error is `StopFailure`, which is installed as `devbox-hub event claude Error`. It fires both `PermissionRequest` and, about 6 s later, `Notification(permission_prompt)` for one prompt; the second changes nothing.

**Codex** (source at `rust-v0.172.0`: `tui/src/keymap.rs`, `codex-rs/hooks/schema/generated`; not run here): `y` approves, `a` approves for the session, Esc declines. Hooks are `~/.codex/hooks.json` in Claude's format. Codex **skips a hook until the owner has trusted it with `/hooks`**, and says nothing; `devbox up` and `devbox connect` say so. It gives `SessionEnd` at most 3 s. It has no hook for errors.

**opencode** (source at `v1.19.6`; not run here): the permission dialog opens on "Allow once", which Enter confirms; Esc rejects. devbox installs a plugin of the kind that exports a function (`internal/hooks/opencode-plugin.js`). opencode sends both `session.status idle` and `session.idle` for one moment; only the first is reported. `permission.replied` is reported as `PreToolUse`, or the session would stay `needs_input`. `tests/web/opencode-plugin.test.ts` runs the plugin with opencode's event shapes.

**Dokploy** (documentation and source at `v0.31.4`; not run here): a Compose deployment deletes and clones its checkout, writes the application's environment to `.env` next to the compose file, and runs `docker compose up -d --build --remove-orphans`. It adds `dokploy-network` only to a service that has a domain in its UI, so the compose file declares the network itself. With any File Mount it runs compose from the wrong directory and the build context breaks. Its documentation warns against absolute host paths; the source removes only its own checkout, so `/etc/devbox`, the state directory and the Incus socket are safe. It calls no GitHub Deployments or status API, so a gateway deploy shows only in Dokploy. Compose applications have no rollback. Auto Deploy skips a push whose head commit message has a CI-skip marker.

**GitHub**: "latest release" is whatever was published last as latest, so `ssh-v…` releases are published as not-latest and `devbox up` finds its release in the list. A squash merge uses the pull request's body as the commit message, so a CI-skip marker quoted in a body skips CI on `main`. Artifacts expire after 30 days. Recorded API answers are in `tests/fixtures/github/`.

**Incus** 6.0: recorded answers in `tests/fixtures/incus/`, refreshed by the nightly run. If Incus restarts, its socket is replaced and a container that mounted the old one must be restarted.

**iOS Safari**: push works only from the Home Screen app, permission only from a tap, every push must show a notification, and notifications have no buttons.

## 6. Dependencies, and why each

A new dependency needs a reason of this kind, written here.

| | Dependency | Why |
|---|---|---|
| Go | `golang.org/x/crypto` | argon2, HKDF for web push, the SSH server and client |
| Go | `modernc.org/sqlite` | the hub's database without cgo |
| Go | `golang.org/x/sys` | peer credentials of the hub's socket |
| Go | `github.com/BurntSushi/toml` | config files |
| Rust | `clap`, `serde`, `serde_json`, `toml`, `thiserror` | CLI, config, contracts; the same majors as moi |
| Rust | `argon2` | password hashing |
| Rust | nothing for HTTP or git | Incus over its socket with the standard library; GitHub through `curl`; git through `git`. Keeps TLS and an async runtime out of the binary and out of moi |
| Rust (dev) | `proptest` | property tests on the stable toolchain, where `cargo fuzz` would need nightly |
| Web | `preact`, `vite`, `typescript`, `vitest`, `@playwright/test` | the apps and their tests |
| Web (dev) | `eslint`, `typescript-eslint`, `prettier`, `knip`, `@testing-library/preact`, `happy-dom`, `json-schema-to-typescript`, `ajv` | lint, unused code, rendering in unit tests, contracts |

No WebSocket library (the proxy is a byte copy; `internal/wsconn` frames SSH), no third-party crypto for web push, no git library, no UI framework beyond Preact. Tools run at versions pinned in `scripts/ci.sh` and `scripts/gen.sh`.

## 7. Releasing

- **`v*` tag** runs the `v*` `[[release]]` of `tests/ci.toml` in the shared pipeline: hygiene and a full-history secret scan (`release-check`) (`gitleaks`, allowlist in `.github/gitleaks.toml`), both builds, `scripts/package-release.sh` (`package`), the image checks (`image`), then the pipeline's attestations, GitHub release and gateway image on GHCR. The tag must equal the workspace version in `Cargo.toml` (a suffix is allowed). A tag with a suffix (`v1.1.0-rc.1`) is a pre-release and nobody's latest. A final tag needs the `HYGIENE_DENYLIST` secret. A final tag then publishes the command to crates.io as `devbox-cli` (`crate`) at the workspace version, which crates.io keeps for ever; that build uses the library crates as they are on crates.io, so if they changed since the last `crates-v*` tag, bump and tag them first. Before tagging: set the workspace version in `Cargo.toml`.
- **Prove a release before calling it final**: tag a release candidate, then run CI by hand (*Run workflow*) with mode `nightly` and the tag as args. It installs that release on a real Incus VM the way a user would.
- **`ssh-v*` tag** runs the `ssh-v*` `[[release]]` (`ssh-release`): the client and its setup script alone, published as not-latest.
- **`crates-v*` tag** runs the `crates-v*` `[[release]]`: `compat`, then `publish-crates` (needs `CARGO_REGISTRY_TOKEN` in the `crates-io` environment) publishes the three library crates, in dependency order, at the tag's version, and no GitHub release. The token must be allowed to publish `devbox-cli` too (`crate` uses it).
- The hub's own builds are deployments, not releases (ARCHITECTURE.md, Updates).

## 8. What would come next

Nothing here is built; it is where the design leaves room.

- **Several VMs on a server**: instance names are configurable everywhere; missing is a gateway that fronts several, with a host name per VM.
- **A local assistant in the app**: the tab and the `chat` session kind exist; the hub would talk to a model the owner hosts over an API.
- **Errors from Codex**, when it gets a hook for them.
- **Gateway deploys on GitHub**: a workflow that follows Dokploy's API could report them.
- **Another hypervisor** needs the same five things of it: start, stateful stop, state, exec, files.
