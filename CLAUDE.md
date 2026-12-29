# devbox

Context for anyone, person or AI, who works on this code. What devbox does for its user is in `README.md` and `docs/`; how every part works and why in [ARCHITECTURE.md](ARCHITECTURE.md), including what Rex, Incus and the agents were measured to do (§ Outside programs, as measured); how to test in `tests/README.md`; the commands in `docs/development.md`. This file is the rules and the reasons that are not visible in the code. When the code and a document disagree, fix one of them in the same change.

## 1. What it is

**devbox** turns one Linux server with Incus into a personal, always-reachable development machine: a VM that sleeps when idle (memory saved to disk, Incus stateful stop) and wakes when its owner arrives; DevRex, its own app, for the user's agents, terminals and artifacts, in a browser and installed on a phone; code-server in the browser; `ssh devbox` from any computer with plain OpenSSH; heavy work on machines of GitHub's; every GitHub repository kept current; a generated description of the user's work for agents to read; and one command, `devbox up`, that asks for what it needs and sets all of it up; `devbox down` removes it. `moi devbox` embeds the same Rust library.

The pillars, used to break ties:

1. **Never lose work.** Sync never destroys local changes; sleep never discards running state; updates go back on failure. When in doubt, leave things exactly as they were and tell the user.
2. **Fast.** The gateway adds microseconds to a request; `devbox busy` answers in under 20 ms. Idle cost is near zero. `budgets.toml` is enforced in CI.
3. **Correct by test, not by hope.** Every behaviour has a test against a faithful fake. A feature without its tests is not done.
4. **Add and remove, never migrate.** `up` adds what devbox needs and `down` removes it. Nothing converts what an earlier setup or another program left, and nothing is saved to be put back. Setup is idempotent.
5. **Its own things without questions, anyone else's only after one.** What devbox made it changes and removes; what it did not make (an instance with its name, a routing file in its place) it touches only after a question at a terminal, which `--yes` never answers, and never deletes.
6. **One owner, secure by default.** Every public surface requires a credential; the SSH port faces the internet and is hardened for it; secrets never leave their files.

Not in scope: several users, several VMs per host (instance names are configurable everywhere so this can come), Kubernetes, other hypervisors, Windows or macOS as the server, hosting a model. A native iPhone app comes later, on the same API.

## 2. How the work goes

A release is asked for (§ 7), and hosts install it the next morning. Anybody may ask at any time, so `main` is always releasable. Nothing in development touches a real server, and moi (`../moi`) is only read, for the `devbox-core` API it uses; a change moi needs is its own pull request there, after devbox's crates are published.

The user-facing docs (`README.md`, `docs/`) describe what the tree does now, and the hygiene check refuses milestone names and provisional wording in them. What is not built yet is an issue, not a paragraph.

## 3. Components

| Program | Runs on | Language | What it does |
|---|---|---|---|
| `devbox-gateway` | host, systemd service | Go + DevRex, embedded | The only way into the VM: DevRex with its API and sign-in, the proxy for code-server, its own SSH server and relay, wake, idle sleep, health, schedules, notifications |
| `devbox` | host and VM | Rust | Host: `up`, `down`, `status`, `doctor`, `passcode`, `ssh keys`, `ssh unban`, `update`, `sleep`, `archive`. VM: `sync`, `context`, `busy`, `awake`, `wake`, `maintain`, `clean`, `sleep`, `archive` (and, hidden, `agents`, `session`, `docker-proxy`). The crate is `devbox-cli` |
| `devbox-core`, `devbox-sync`, `devbox-context` | | Rust | The libraries behind the CLI, on crates.io so that moi can embed them (`docs/embedding.md`) |
| `devrexd` | VM, the user's systemd | Go, the gateway's own binary under this name | DevRex's sessions: agents and terminals, their copies of a repository, their networks, the artifacts (ARCHITECTURE.md § DevRex, *devrexd*). The gateway brings it into the VM and passes the app's requests on to it |
| `devrex` | browser | TypeScript, Preact, Vite | DevRex, devbox's own app and its demo, built by `pnpm -C web run build:app` into `internal/site/app.gen`, which is committed and embedded (ARCHITECTURE.md § DevRex) |

These shapes cross Go and Rust: `devbox nudge`'s lines (`nudged <stamp>`, `quiet`), the gateway's answer it keeps (`{"at","text","began"}`) and the notice it has the shells draw (`--tell [--warning <seconds>] [--sleeping <step>:<ms>:<expect>:<whole ms>]`, the text on stdin, answered with `{"told","v"}`, how many shells drew it; `devbox busy --sleeping` takes the same four fields, and `devbox busy --json`'s `typed` says a key pressed in a terminal since a warning), held by `tests/go/gateway/vm_test.go`, `lifecycle_test.go` and `tests/rust/tests/suite/busy.rs`; `gateway.toml`, `devbox busy --json`, `devbox wake --json`, `dev.json` (written by `up`: DevRex's name, the editor's, the passkeys' domain, names at home) and `passcode.json` (written by `devbox passcode` and `up`: the link's hash), `ssh-host.json` (written by `up`: the SSH host's name, which the gateway resolves to the house's address, and an embedder's command, which the gateway names in what it prints), `resize.json` and `resized.json`, `ssh-unban.json` (written by `devbox ssh unban`), `sleep-request.json` (written by `devbox sleep` on the host; in the VM it travels as `devbox busy --json`'s `sleep_request`), and `devrexd.json` (what keeps the VM awake in DevRex's sessions, written by devrexd and read by `devbox busy`). Each side has hand-written types, held together by golden fixtures in `tests/fixtures/` that both test suites parse. One piece of arithmetic is written twice as well: how full the storage pool is (`internal/pool` for the gateway's health and sleep, `devbox_core::pool` for `status`, `doctor` and `up`), held together by `tests/fixtures/pool/cases.json`, which both run; a change to one is a change to both and to the cases. There is no code generation and no versioned contract machinery: the gateway and the CLI ship together. `devbox up` writes `gateway.toml` from the host config `devbox.toml`, which only Rust reads. The gateway's tests run the VM-side commands against stand-ins in `tests/fakes/vmcmd`, which answer with the contract fixtures.

```
cmd/devbox-gateway/   the gateway's main
internal/             gateway, incus, pool, config, sys, httpx, password, secret; DevRex: api (/api/v1), devapi (its shapes), live, store, passkey, devrexd, machine, rex (Rex's protocol), site (the embedded app)
crates/               devbox-cli (the `devbox` binary), devbox-core, devbox-sync, devbox-context
crates/devbox-core/vm/   what is installed into the VM, embedded in the CLI: installer, units, cloud-init; vm/metrics is the metrics agent's, outside the bundle; vm/agents is what every agent gets (qa, the skills, the machine instructions), written by `devbox agents`
web/devrex/           DevRex
install.sh            installs the devbox command on a host from a release
docs/  tests/
```

One Go module, one Cargo workspace, one pnpm workspace under `web/`. Toolchains are pinned (`go.mod`, `rust-toolchain.toml`, `.node-version`, `packageManager`).

## 4. Working on it

```bash
pnpm -C web run build:app    # after changing web/devrex: rebuilds the committed app
UPDATE_GOLDEN=1 cargo test -p devbox-tests --test suite <file>::<test> -- --exact   # rewrites the golden files that test compares with; review the diff
```

How a change goes:

1. Read the file in `docs/architecture/` of what you touch (ARCHITECTURE.md is their index: "ARCHITECTURE.md § Sync" is `docs/architecture/sync.md`). Decide what the behaviour should be before writing code; design to the measured facts in its § Outside programs, as measured.
2. Write the test first, in `tests/`, against the fakes. Then make it pass.
3. Update `README.md`, `docs/` and ARCHITECTURE.md for what changed, and this file for what the next developer must know.

Rules:

- **Never run devbox, its tests or its scripts against the real system of the machine you are on**: no real Incus socket, `systemctl`, firewall, Traefik files or `/etc`. All OS access goes through an interface with a real and a fake implementation (Go `internal/sys`; Rust `devbox_core::system::System`).
- **What reads standard input is one list**, `Command::input` in `devbox-cli`: `run` reads the input for those commands and gives it on as `System::stdin`, the only place a command reads it from. A command that gets its input there and is not in the list gets nothing: the gateway's notice for the terminals would arrive empty, and no terminal would be warned of a sleep. A unit test holds the list to clap's help, and `tests/rust/tests/binary.rs` runs the built binary on a real pty.
- **The two processes the CLI starts outside `System`** are sudo, in `devbox_cli::run` (the real machine's entry), when a host command needs root, and devrexd's program, which answers `devbox artifact`, `ask`, `show`, `schedule`, `machine` and `mcp` (`elevate.rs`). Whether to is decided through `System`; `run_on` does neither.
- **Tests live in `tests/`**; only small unit tests of pure functions sit next to the code.
- **Interfaces do not change casually**: `/__devbox/*`, every `--json` output, the health strings (monitors match on them), the config files, and the names of a release's files. Each is held by golden tests.
- **A pool that cannot be measured is "unknown", never "fine" and never "full".** Health, the sleep and `up` act only on a measure; `status` and `doctor` say unknown with the reason. The health string for a nearly full pool is one string with optional endings: monitors match its beginning.
- **A session's cleanup goes by records, never by names or dates.** Only what a record or a label (`devbox.session=<terminal>`) says a closed terminal made is removed; everything else that grows is drift: a path or a unit is listed and never removed, and a global install, a crontab line, a container that does not run or a volume goes only with no terminal open that could be using it, written down first; a session is never stopped, except a closed terminal's leftovers after `[idle] leftovers` (24 h), and never an agent at work or anything beside it, nor a kept program; uncommitted changes, unpushed commits and stashes are never touched (ARCHITECTURE.md § Sessions). A VM without records is normal and not a problem.
- **The VM's cleanup asks nothing, and every undo is `devbox undo <number>`** (the VM is ephemeral, and cleaning it up is never the user's chore). Branches GitHub deleted, a repository GitHub no longer has, drift and the archive's 14 days go at a sync, the maintenance and `devbox clean` with nobody asked (`devbox-cli`'s `cleanup` and `gone`); what goes is written down first (`undo/<n>.json`), so no change's undo is a raw command or "none" where it can come back. What `up` installs while it applies the dotfiles is the user's setup and never drift (`drift-accept`); a new installer that installs globally says so the same way. One line per run (`cleaned up: …`), a health string when it fails, never a push. `tests/rust/tests/suite/sync_matrix.rs` fails when either module asks a question.
- **`~/dotfiles` is a mirror, never the user's chore.** After every sync and `up` it is exactly the default branch as on GitHub (`devbox_sync::mirror`), and nothing asks the user to commit, push or clean in it; what was not on GitHub is kept first (a backup ref, an archive, one line in `status`), and if it cannot be kept nothing changes. A sync with nothing to do there says what any repository's says. `tests/rust/tests/suite/sync_dotfiles.rs` holds this.
- **The VM's own health problems** (a failed cleanup, drift past its threshold, a day awake without a sync) travel to the gateway in `devbox busy --json`'s `problems`, present only when there are some. Each is a health string like the gateway's own: add, never change.
- **devbox's and the dotfiles' copies must not fight**: devbox writes what every agent gets (`devbox_core::agents`); a dotfiles skill or `qa` of the same name wins, and a file of the user's is never overwritten without being kept. `tests/rust/tests/suite/agents.rs` holds both orders.
- **A key the gateway does not know is not an attack.** Clients offer every key of their agent, and some retry by themselves: what bans an address is offering no key or not trying (5 in 10 minutes), or more than 20 failures. The house's own address (what `ssh-host.json`'s name resolves to) and an address a key logged in from in the last day are never banned (ARCHITECTURE.md § The gateway's SSH server). Otherwise five refusals of one Mac's key ban the house and every device in it. A ban reaches the phone only when the address could be the user's (a let-in key came from it, or it is in the house's range); a stranger's is counted, because a push that is almost always a scanner teaches the user to ignore pushes. `tests/go/gateway/sshguard_test.go` holds this.
- **No notification is blank, and each is for something the user acts on.** Both senders (the gateway, and `devbox_cli::phone` for what the VM has to say) refuse one without a title or a text; a new one gets a line in ARCHITECTURE.md (§ In the devbox, *Which notifications there are*) saying why it is not a status line instead.
- **New settings for the gateway go in a file of their own, never as a key of `gateway.toml`**: the release before must read `gateway.toml` as this one leaves it (`ssh-host.json` and `dev.json` are why).
- **DevRex's sign-in is the only one.** A passcode, or a passkey; choosing the first passcode needs a link made as root on the server. Every request of the API that changes something needs the page's own `Origin` or a token, and nothing but the health, the demo and the app's own files answers without a sign-in (`tests/go/api`). Nothing sends anybody to a password. What the user reads says *passcode*, never PIN.
- **A session has a world of its own**: its copy of the repository, its branch, its localhost, its Docker names, its machine. Nothing devbox gives an agent may need another session to be absent, and closing a session takes all of it away (ARCHITECTURE.md § DevRex, *devrexd*).
- **What an agent is told is true of the VM it runs in** (`vm/agents`): a command, a skill or a limit that changes is changed there in the same change, and no text there sends an agent to the user for something it can do.
- **A kit is someone else's code.** Fetching one runs nothing of it and sets no git config (`core.hooksPath=/dev/null` on the command line, the tree checked before checkout); a kit that fails keeps its last good copy and is a warning, never an error of `up` (ARCHITECTURE.md § Agent kits). `tests/rust/tests/suite/kits.rs` holds this.
- **An agent waiting for its user does not keep the VM awake; an agent at work does** (its terminal draws, a program it started runs, or what it runs through its pipes uses the CPU). What it started counts as itself. With `[idle] agents_waiting = "awake"` a waiting agent keeps it awake too. Every restart of the countdown and every sleep and wake decision says why (`noteActivity`, `decide`); a new cause or kind is added, never renamed. Nothing DevRex reads by itself, nothing a browser fetches by itself, and nothing of someone not signed in counts.
- **Only a person wakes a sleeping devbox.** A press on the page, a key in a terminal that was told to press Enter, or a schedule the user made; never a page load (Chrome marks a load its user began, and such a load would wake the VM by itself; WebKit never does). Anything that comes back by itself (a reconnecting client, a session without a pty) is held without a byte and recorded as a `held` decision, and goes on when the devbox wakes for another reason. `tests/go/gateway/ssh_test.go` holds this.
- **A terminal's input time is not a key.** It moves for everything a program reads, what the terminal answers by itself included, once in 8 s. Only where a shell waits at its prompt is it taken for a key; anywhere else the gateway's wait watches the terminal (`nudge::Watch`) and counts input the program had not just asked for, the second time (ARCHITECTURE.md § Sleep and wake, *What is a key*): otherwise a terminal that answers its program keeps the VM awake as "typing in a terminal", with nobody typing. `tests/rust/tests/notice.rs` holds this with a program whose terminal answers it every second.
- **No login a block makes waits on a sleeping devbox.** A login without a terminal is let in and held without a byte for as long as the devbox sleeps, and ssh's keep-alives are answered, so nothing ends it, and a block that waited for such a login would never end. What a computer pastes logs in through `internal/api/login.sh` (on a terminal, 20 s at most, the gateway's word that the devbox sleeps taken for the key being let in), which `tests/go/gateway/openssh_test.go` runs with the real client; a new block uses it.
- **Nothing writes into a terminal from outside.** Bytes written into a pty land where the program in front has its cursor: in an agent's input box, in the editor's terminal panel, after a shell's prompt, which is then gone. What the gateway says on the terminals is drawn by the shells themselves, at their prompt (`devbox_cli::notice` and its hook, which `devbox session env` prints; ARCHITECTURE.md § Sleep and wake, *How the terminals are told*); a terminal with anything else in front gets no byte, and neither does one of the editor's. A new notice goes the same way, and replaces the one before where it is. That a shell's trap ran never says that readline drew: the redraw waits for the rows readline counts (`LINES`), and the shell keeps its prompt as owed until then. `tests/rust/tests/notice.rs` holds this on a real pseudo-terminal.
- **What a sleep does to a program is said as what it is.** A program at work when the memory is saved is frozen with the VM and goes on after the wake: never "cut", "stopped", "killed" or "lost". A save has one estimate wherever it is said (how long it has left by the last one's length), in one format (`spoken`, `ui::duration`), and it never says when the VM is "back": it is asleep then.
- **A sleep is its table.** ARCHITECTURE.md § Sleep and wake has every state of a sleep against every event, and each cell is one generated test (`tests/go/gateway/lifecycle_test.go`): what an event does in a state is changed in its cell, in the same change. Before the save the user calls a sleep off at once, the maintenance included, which is never interrupted; the save cannot be stopped, so whatever arrives during it is answered at once with the wake that follows; an idle sleep warns a minute before, on every terminal and the page, and the user's own never does. No surface may go quiet during a sleep: a new one gets a column of that section's first table.
- **An agent's own word comes before the evidence.** Its hooks (`devbox session hook`) say working or waiting, an agent whose session-start hook ran and that said nothing since has had no turn and waits (written only where nothing was said of that process before: the hook runs again when a session is compacted, mid-turn), and a working holds until a waiting, however long the model thinks without printing (a time limit on a working would put the VM to sleep under an agent mid-turn); only an hour with no sign of life at all (reads, writes, CPU, tools) takes its `Stop` as lost, with one push. Without hooks, what it wrote, read (its model's stream), its tools and its CPU decide, never the terminal's modification time, which an idle Claude Code's redraws touch for ever. Whatever keeps the VM awake says which evidence it was.
- **No answer is never "idle".** Whatever decides to sleep needs a positive answer that nothing runs; an error, a timeout or an empty reply keeps the VM awake. (Otherwise one missed `devbox busy`, while the VM is out of memory, puts it to sleep under an agent.)
- **Non-pty SSH channels get no bytes the VM did not send.** Programs speak protocols of their own over `exec` channels; one stray byte breaks them. Held channels are released together at one ready moment (ARCHITECTURE.md § The gateway's SSH server).
- **What DevRex has in common with its user's other apps is not decided here.** This app follows [Apps for one person](https://github.com/prabhask5/standards/blob/main/docs/one-person-apps.md): the passcode and its page, the lock, Settings, tokens and the API's shape, messages, being offline, opening, the demo's bar. A change to one of them is made there first.
- **The look and motion of DevRex are designed**, not improvised: a change to them is called out in the pull request, with pictures of before and after.
- **A new screen, message, state or movement of DevRex gets into one of the demo's journeys** in the same change (`web/devrex/src/demo/journeys.tsx`), and its length is measured again: the demo is how a person sees all of DevRex, and `tests/e2e/journeys.spec.ts` fails on a sentence, a scene or a movement that no journey shows (ARCHITECTURE.md § DevRex, *Demo mode*).
- **An empty, loading or broken place of DevRex has DevRex in it**, at something that fits (`mech/scenes.ts`): never a bare line of text. A time that somebody reads by is `later`, never `after`, which is a movement's and next to nothing with reduced motion.
- **A test is never weakened to make it pass** without saying why. A flaky test is a bug until shown otherwise.
- **What an outside program does is checked against that program** and written down in ARCHITECTURE.md § Outside programs, with its version. "The tests pass" is a claim about the fakes.
- Never commit secrets; fixtures use values that start with `FAKE`, `example.com`, the user `dev`.
- Go: standard library first, no cgo (static binaries), `gofmt`, `go vet`, `golangci-lint`, `staticcheck`, `deadcode`, `govulncheck`. Rust: stable, edition 2024, `clippy -D warnings`, `cargo deny`, `thiserror` in libraries, `#![forbid(unsafe_code)]`. TypeScript: strict, `eslint`, `prettier`, `knip`.
- **What is printed names the command as the user types it**, in backquotes, never after `sudo`: `commands::typed` turns `` `devbox …` `` into the embedder's command. Every question is a `talk::Question` put through `talk` (with Now, If yes, If no and Undo), every block of steps on another site a `talk::Steps`, every change a `talk::Change`, summed up at the end of the run and kept (`devbox log`); `talk` is the module moi re-exports, so its public names and signatures change only with moi (ARCHITECTURE.md § The terminal, Talk). `tests/rust/tests/suite/talk.rs` fails on a question asked any other way.
- **Nobody edits a file.** `up` asks for every setting a person needs (`devbox_core::ask`, ARCHITECTURE.md § Setup, Questions); a new setting gets a flag and, when a person must choose it, a question. No message and no guide tells anyone to change a config file: it names the command or flag, and the hygiene check refuses the wording.
- **Every instruction is for someone who has never seen devbox, is on a phone, and does exactly what it says.** What devbox can do itself, it does; it does not print a command for the person to run. What only the person can do (the router, DNS, an app) names the screen and every value: addresses, ports, users, URLs, never `<placeholder>`. A `doctor` fix (`inspect::Fix`) names where it runs (the server or the VM) and the whole command, and carries a `Run` when devbox can run it, `safe` only when it loses nothing and needs no decision: `doctor --fix` runs those without asking.
- **The daily update runs `devbox up --yes --keep-asleep` with nobody there**, and the release before must still read what this one leaves. A change to `up`, `devbox.toml`, `gateway.toml` or `/var/lib/devbox` is checked against `tests/fixtures/hosts/v1.0.0/` (`tests/rust/tests/suite/update.rs`): nothing asked, nothing of the host's removed, no key the release before does not know. moi reads the same files.
- **No command looks hung, and plain output never changes.** Long work goes through `devbox_core::ui` (`crates/devbox-core/src/ui.rs`, ARCHITECTURE.md § The terminal): a new subcommand gets a row in `Command::activity` (a title, and why it takes time); each long step inside it is a `ui::current().task(…)` with `.explain`, and `.expect` or `.count` when the duration or the number of things is known; reports for people go through `human()` so they get colour. The live region goes to stderr and colour to a terminal only, so stdout piped or `--json` stays byte for byte what the golden tests hold. A prompt is asked inside `ui::current().pause(…)` (`commands::ask_on_terminal` does this). moi uses this module for its whole terminal, under the name `moi`: there is no copy to keep in step.
- **A host command's flow lives in `devbox_core::commands`**, not in the CLI: its questions, its live steps and its text, so that `moi devbox …` runs the same code as `devbox …` (ARCHITECTURE.md § Setup). The CLI only turns flags into options and an outcome into an exit code. What only an embedder does goes through `Front` (how the command is typed, how a question is put) or `UpExtras`; a change to either, or to `commands`'s functions, is a change to the crates' API (§ 7).
- The hygiene check (`standards run hygiene`) fails on debug output, to-do markers, stray or large files, skipped tests without a reason, Actions not pinned by commit, wording that sends a person to a file (`[hygiene]` in `tests/ci.toml`), and personal identifiers (the list is the `PERSONAL_DENYLIST` CI secret, so that it is not committed).

## 5. What outside programs do

In [ARCHITECTURE.md § What the code leans on](docs/architecture/outside-programs-as-measured.md#what-the-code-leans-on), each with its version and how it was checked. Read what it says of a program before you change what depends on it, and write down there what you find out; a wrong assumption about one is a bug no test of ours catches.

## 6. Dependencies, and why each

A new dependency needs a reason of this kind, written here.

| | Dependency | Why |
|---|---|---|
| Go | `golang.org/x/crypto` | argon2 for the passcode, the SSH server and client |
| Go | `github.com/BurntSushi/toml` | config files |
| Go | `modernc.org/sqlite` | `gateway.db` and `devrex.db`: many small changes that must outlast a crash, and full-text search over sessions. SQLite in Go, so the binaries stay static, without cgo |
| Go | `github.com/coder/websocket` | the chat and terminal lines, Rex's own protocol: the server and the client side of WebSocket, with contexts. No dependencies of its own |
| Rust | `clap`, `serde`, `serde_json`, `toml`, `thiserror` | CLI, config, JSON output; the same majors as moi |
| Rust | `qrcodegen` | the code on the terminal that a phone's camera reads, for the link to choose a passcode; no dependencies of its own, and no program the server may lack |
| Rust | `rustix` (CLI only, `termios` and `fs`) | the terminal's width (`tcgetwinsize`), and the watch on the terminals while a warning is said (`fs::inotify`), without `unsafe`; the same crate moi uses, and the libraries stay without it |
| Rust | nothing for HTTP or git | Incus over its socket with the standard library; GitHub through `curl`; git through `git`. Keeps TLS and an async runtime out of the binary and out of moi |
| Rust (dev) | `proptest` | property tests on the stable toolchain |
| Web | `preact`, `vite`, `typescript`, `vitest`, `@playwright/test` | DevRex and its tests |
| Web | `@xterm/xterm`, `@xterm/addon-webgl`, `@xterm/addon-search` | the terminals in DevRex |
| Web | `uqr` | the code a phone's camera reads; no dependencies of its own |
| Web | `@fontsource-variable/*` | DevRex's typefaces, served by the gateway like the rest of the app |
| Web (dev) | `eslint`, `typescript-eslint`, `prettier`, `knip`, `happy-dom` | lint, unused code, a page in unit tests |

The proxy in front of the editor is a byte copy and uses no WebSocket library. No git library, no UI framework beyond Preact. The tools of CI are standards', at the versions it pins.

## 7. Releasing and versions

**One number for everything.** A release's tag (`v1.N.P`), what `devbox --version`, the gateway and the VM's binary say, and the crates on crates.io (`devbox-core`, `devbox-sync`, `devbox-context`, `devbox-cli`) all count the same way, and moi counts the same way:

- **Major** (`v2.0.0`): someone has to change something to keep working. A command, flag, config key, `--json` field, health string, `/__devbox/*` endpoint or release file is removed or means something else (§ 4, "Interfaces do not change casually"), or the library crates lose or change something public.
- **Minor** (`v1.4.0`): something new that breaks nothing, with whatever fixes came with it.
- **Patch** (`v1.4.1`): a release asked for as one, when it holds a fix and nothing else.

Nobody writes a version down: standards works it out from the tags and stamps it into what it builds. The version in `Cargo.toml` is the lowest the next release may have, so a **new major is started by raising it** (`2.0.0`) in the pull request that breaks something.

A release is asked for, as moi's is, and standards makes it from `main` (`[release]` in `tests/ci.toml`; ARCHITECTURE.md § Releases):

```bash
standards release minor        # or patch, major, pre; or the Run workflow button of CI on GitHub
```

- **A merge releases nothing.** What was merged since the last release goes out with the next one, once every test passed: the binaries, `install.sh`, and on crates.io each of the four crates whose files changed since it was last published (or that needs one that did). The host's `devbox-update.timer` installs it once nothing runs in the VM.
- **A release that is bad** is withdrawn on the dashboard, which makes the one before it the latest again, and mended by merging its fix (or its revert) and asking for a patch. `main` is always releasable, so nothing is ever built on top of an old tag. A pre-release (*pre* on the dashboard) is one no server installs and which publishes no crate.
- crates.io keeps a version for ever. Publishing needs `CARGO_REGISTRY_TOKEN` in the `crates-io` environment.
- **Order with moi**: devbox's release first, then moi takes the crates it published.
