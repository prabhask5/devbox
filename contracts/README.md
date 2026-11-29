# Contracts

devbox is four programs in three places (the gateway on the host, the hub and the CLI in the VM, the apps on a phone) written in three languages. Every message that crosses a process boundary, and every config file, is defined once here as JSON Schema (draft 2020-12), and the types are generated from it:

| Target | Generator | Output (committed) |
|---|---|---|
| Go | `go-jsonschema` | `internal/proto/proto.gen.go`, `versions.gen.go`, `schema.gen.json` |
| Rust | `cargo typify` | `crates/devbox-core/src/proto/types.rs`, `versions.rs`, `schema.json` |
| TypeScript | `json-schema-to-typescript` | `web/shared/src/proto/types.ts`, `versions.ts` |

`scripts/gen.sh` regenerates everything; CI fails when the committed output differs (`scripts/check-generated.sh`). Generated code is never edited by hand.

## Changing a contract

1. Edit `<name>.schema.json` and its examples in `examples/` (`<name>.json`, more as `<name>.<variant>.json`).
2. Run `scripts/gen.sh`.
3. Adding an optional field is not a version bump. Removing a field or changing what it means is: raise `x-version`, and say so in the release notes.

Tests in all three languages parse every example, write it back and compare the two as JSON values, and check it against its schema (`tests/go/proto`, `tests/rust/tests/contracts.rs`, `tests/web/contracts.test.ts`).

## How the schemas are written

One file per contract: its root is the contract's type (named by `title`), `x-version` is its version, and `$defs` holds the types it introduces. A file may reference another file's root (`"$ref": "session.schema.json"`) or one of its definitions (`"$ref": "hub-status.schema.json#/$defs/SyncState"`); type names are unique across all files. `scripts/gen.sh` first bundles the files into one document (`scripts/bundle-contracts.py`), which is what the generators read and what Go and Rust embed for validation.

So that all three generators produce the same shapes, the schemas keep to a common subset:

- **A field that may be missing is optional, never `null`.** No `oneOf`/`anyOf`; a message with variants is one object with a `type` enum and optional fields (`sync-progress`).
- Timestamps are integers (Unix time in ms); durations in messages are integer ms or seconds, named accordingly.
- Messages never set `additionalProperties: false`: readers ignore fields they do not know.
- Strings are validated with `format`: `hostname`, `ipv4`, and devbox's own (`devbox-duration`, `devbox-listen`, `devbox-listen-optional`, `devbox-name`, `devbox-abspath`, `devbox-relpath`, `devbox-url`, `devbox-repo`, `devbox-phc`, `devbox-nonempty`). Ports are `{"type": "integer", "format": "uint16", "minimum": 1}`. `tests/fixtures/schema/formats.json` lists valid and invalid values for each format; both validators are tested against it, and loading a schema with an unknown format fails.
- Secret fields carry `x-rust-type` and `goJSONSchema` annotations so they are generated as the `Secret` type, which prints and serializes as `***`.
- A config key with a `default` is optional in the file but always present in the generated type: the types describe the file after defaults are applied.
- A contract that is another contract under a second name (`gateway-event` is `gateway-status`) is a bare `$ref` and gets no type of its own.

## Versions

Every HTTP JSON body has a top-level `"v": <int>`, every config file `version = 1`. A reader accepts its own version and rejects others with an error that names both and says what to update:

```
gateway-health v2 is not supported: devbox reads gateway-health v1; update devbox
```

`proto.Decode` (Go) and `proto::decode` (Rust) do the check before decoding. The versions are generated as constants (`GatewayHealthVersion`, `GATEWAY_HEALTH_VERSION`).

## The contracts

| Schema | From → to | What |
|---|---|---|
| `gateway-status` | gateway → boot screen, agents app (`/__devbox/status`) | VM state, phase, wake progress, idle, typical ETA, last stop |
| `gateway-health` | gateway → a monitor (`/__devbox/health`) | `{v, status: ok\|problem, problems[], vm, phase, checkedAt}` |
| `gateway-event` | gateway → boot screen (SSE `/__devbox/events`) | the status, pushed on change |
| `hub-status` | hub → gateway (`GET /devbox/status`) | `idle {busy, reasons[], idleSeconds}`, `sync`, `uptime`, `version`, `deploy` |
| `hub-wake`, `hub-wake-response` | gateway → hub (`POST /devbox/wake`) and back | `{v, now, kind: restore\|cold\|attach}` → `{v, runId}` |
| `agent-event` | hook relay → hub (unix socket) | `{v, agent, event, devboxSession?, tmuxPane?, cwd, ts, payload}` |
| `hub-state` | hub → app (SSE `/api/stream`) | sessions, devbox status, adapters, common keys, push devices |
| `session` | hub → app and CLI | one session |
| `screen-frame` | hub → app (SSE) | `{v, text?, cols?, rows?, reason?}`; no `text` means there is no screen, and `reason` says why |
| `sync-progress` | `devbox sync --json` → hub | NDJSON lines `{v, type, …}`: `start`, `begin`, `repo`, `done` |
| `gateway-ssh-keys-used` | gateway state → `devbox ssh keys` | last use per key fingerprint |
| `push-payload` | hub → service worker | `{v, title, body, url, tag, badge}` |
| `host-config`, `host-secrets` | `/etc/devbox/devbox.toml`, `secrets.toml` | see [docs/configuration.md](../docs/configuration.md) |
| `hub-config`, `hub-secrets` | `~/.config/devbox/hub.toml`, `hub.secrets.toml` in the VM | |
| `dotfiles-manifest` | `devbox.toml` at the root of a dotfiles repository | see [docs/dotfiles.md](../docs/dotfiles.md) |

## Config files

A TOML file is parsed, turned into a JSON value and checked against its schema. The validator is devbox's own (`internal/schema`, `devbox_core::schema`): it covers the subset above and words every message for the person editing the file. Go and Rust must produce **the same text**, and are tested against the same fixtures in `tests/fixtures/config/` (`<kind>.<case>.toml` with `<case>.out`, and `<case>.json` for the parsed value with defaults applied).

1. A syntax error is reported as `<file>: line <n>: <message>`. Date and time values are rejected; no contract uses them.
2. A `version` other than the one this build reads is the only error reported.
3. Every schema problem is reported, with its location, sorted by key. Then defaults are applied, computed defaults filled in (`hosts.code`, `hosts.agents`, `hosts.ssh`) and rules across keys checked (the three hosts must differ).
4. **Unknown keys are warnings, not errors**: the gateway, the hub and the CLI update independently, so a file written by a newer one must still load.
