# Using devbox with your dotfiles

devbox is public and the same for everyone. Your dotfiles can add to it and switch parts of it off, and where both have something, yours wins. **Everything personal** — your shell config, git identity, editor settings, extra tools, instructions for your coding agents, and the developer context devbox generates about you — lives in **your own private dotfiles repository**. Connecting the two is what makes rebuilding your exact machine a single command:

```bash
devbox up --domain example.com --dotfiles git@github.com:you/dotfiles
```

## What devbox does with your dotfiles

1. Clones the repository to `~/dotfiles` in the devbox (with the devbox user's GitHub credentials). A checkout that is there is made the default branch as on GitHub, as every sync does (step 5).
2. Reads `devbox.toml` at its root (optional) and applies it: installs extra packages, links your shell and git config, your code-server settings and extensions, your agent instructions and skills, and your Rex actions. The devbox's own commands (`devbox busy`, `alerts`, `maintain`) read their settings from it too.
3. Runs your `install` script (if you have one). Every command in `~/.local/bin` is then linked into `/usr/local/bin`, so that it is found from every shell, `ssh devbox '<command>'` included; a name the system has already, or that you put there yourself, is left alone.

   Steps 1 to 3 happen on the first `devbox up`, whenever a later one installs more into the devbox than a new devbox, and whenever you name the repository with `--dotfiles`. Everything of step 2 but the packages is applied by every sync as well (step 5). Packages and your `install` script need the server: when a sync finds a package that is not installed or an `install` script that changed since `up` last ran it, `devbox status` and `devbox doctor` say so with the command, your URL included (`devbox up --dotfiles git@github.com:you/dotfiles.git`), and `devbox doctor --fix` runs it. The daily update never runs them, so a broken script cannot take an update back. Files that were in the place of your instructions or settings are kept in `~/.local/state/devbox/before-dotfiles/`.
4. Writes your generated **developer context** into the folder you choose (default `context/`) every few hours and commits + pushes only that folder, to the branch checked out or to a branch of its own (`[context] branch`, below).

5. Keeps `~/dotfiles` exactly your repository's default branch on GitHub: every `devbox sync` (so every wake, and every hour the devbox is awake) and every `devbox up` makes it so, and the context job brings in what you pushed. Linked and imported files (shell, editor, agent instructions) are live at once; new links of `[links]` are made, new code-server extensions installed, the kits fetched again, the tools of `[vm] mise` and `rust` and `[agents.claude.settings]` applied, and new skills and hooks put in place. Each time, `devbox dotfiles check` runs on the checkout; `devbox status` and `devbox doctor` show what it found, and doctor says when Claude Code does not read your instructions.

## `~/dotfiles` is a copy, not a place to work

You change your dotfiles on GitHub, through pull requests: in a clone under `~/code` (sync clones your dotfiles repository there too), on a branch, like any other repository. `~/dotfiles` is devbox's copy of the default branch, and nothing else: after every sync and every `up` it is that branch, checked out, at the commit GitHub has, with no other branch, no local commit and no file git does not have, ignored ones included. The machine instructions tell every agent so.

If something else is there (an agent switched branches, committed, or left files), devbox keeps it before it changes anything:

- commits that are not on GitHub, and uncommitted changes, under `refs/devbox-sync/backup-<time>` in `~/dotfiles` (another branch's under `refs/devbox-sync/backup-<time>-<branch>`);
- changed, untracked and ignored files in `~/.local/state/devbox/dotfiles-kept/<time>.tar.gz`.

It says so in one line, with the command that shows each, in `devbox sync`, in `devbox status` and in `~/.local/state/devbox/sync.log`, for example:

```
  ↓ ~/dotfiles                     switched from fix to main as on GitHub; kept 2 local commits in refs/devbox-sync/backup-1765335600 (`git -C ~/dotfiles log -p refs/devbox-sync/backup-1765335600`)
```

What was kept stays 30 days. Caches (`__pycache__`, `.pyc` files, `node_modules/.cache` and the like) are not kept and not mentioned: they go. When GitHub cannot be reached, `~/dotfiles` is left as it is until the next sync. `devbox doctor` checks that `~/dotfiles` is the default branch, and when it is not, `devbox doctor --fix` runs the sync that makes it so.

devbox never touches anything else in the repo.

## What devbox gives every agent itself

Without any dotfiles, every devbox has:

- **Machine instructions** (`~/.config/devbox/AGENTS.md`): how much memory and disk the devbox has, where temporary files and Docker things go so that they are removed, what is removed when. Every agent reads them **before** your `[agents] instructions`, so yours win where the two differ: Claude Code through `~/.claude/CLAUDE.md` (devbox's import, then yours, then your context summary), Codex through `~/.codex/AGENTS.md` (devbox writes it: its text, then yours, then the context summary), opencode through `~/.config/opencode/AGENTS.md` (devbox's) and `opencode.json`'s `instructions` (yours, then the context summary).
- **`qa`** on the PATH, which starts and stops what an agent tests against, and the skills **`dev-stack`, `qa-web`, `qa-backend`, `qa-cli` and `qa-mobile`**, linked where Claude Code, Codex and opencode look for skills.
- **Session hooks** in Claude Code's and Codex's settings, which tell devbox when a session starts and ends, so that what it made is removed once its terminal is closed ([sleep and wake](sleep-and-wake.md#what-a-session-leaves)).
- `~/.config/environment.d/10-devbox-path.conf`, so that your services find `~/.local/bin`, mise and cargo.
- `.qa/`, `.playwright-cli/` and `.claude/worktrees/` ignored in every repository (in its `.git/info/exclude`; your `core.excludesFile` is yours).

Your dotfiles should not do these themselves: link `qa` or devbox's skills, write a PATH file for `environment.d`, register hooks with their own script, or ignore those three paths. A skill of yours with the same name as one of devbox's takes its place, and `[agents] skip` leaves out any of devbox's:

```toml
[agents]
skip = ["qa-mobile"]              # devbox's skills, or "qa", that you do not want

[[agents.hooks]]                  # a hook of yours, merged into each agent's settings
event = "PreToolUse"              # the agent's event name
matcher = "Bash"                  # optional: which tools
run = "agents/hooks/check.py"     # a program in the dotfiles, executable
timeout = 10                      # seconds; 60 if not given
```

devbox keeps the entries you put in an agent's settings yourself, adds each hook once (one already registered by an older script of yours is not added again), and takes out only what it added when you remove it from `devbox.toml`. Codex asks you to trust a new hook in its `/hooks` before it runs it.

## The recommended shape

Five files are enough for most people, and everything else comes from devbox and from kits:

```
devbox.toml                 what follows, and [kits]
bashrc                      your aliases and prompt
gitconfig                   your name, email and git habits
agents/AGENTS.md            what every agent should know about you
code-server/settings.json   your editor
```

```toml
version = 1

[shell]
bashrc = "bashrc"
gitconfig = "gitconfig"

[code_server]
settings = "code-server/settings.json"

[agents]
instructions = "agents/AGENTS.md"

[vm]
mise = ["node@lts", "pnpm@latest", "go@latest", "uv@latest"]
rust = { targets = ["wasm32-unknown-unknown"] }

[agents.claude.settings]
remoteControlAtStartup = true

[context]
branch = "context"

[kits]
standards = "github:you/standards"
```

No install script: `[vm] mise` and `rust` install what one usually did, and do it once. No skills or hooks of your own to copy between repositories: a kit holds them. The context on a branch of its own keeps `main` for what you wrote.

## Agent kits

A kit is a public git repository with agent instructions, skills and hooks that several people, or several of your machines, share. `[kits]` names them:

```toml
[kits]
standards = "github:someone/standards"      # follows its default branch
other = "github:someone/kit@v1"             # pinned to the tag v1
```

The name (lowercase letters, digits and dashes) is yours; the source is `github:<owner>/<repository>`, with `@<tag>` to pin it. At its root a kit has `agent-kit.toml`:

```toml
version = 1
instructions = "agents/RULES.md"            # a file every agent reads
skills = "agents/skills"                    # a folder of skills, one folder each with a SKILL.md
commands = "agents/bin"                     # a folder of programs

[[hooks]]
agent = "claude"                            # version 1 has hooks for Claude Code
event = "PreToolUse"
matcher = "Bash"
command = "python3 {kit}/agents/hooks/check.py"   # {kit} is where the kit is
timeout = 10
```

Every path stays inside the kit; a version other than 1 is refused, and a key devbox does not know is left out with a warning.

- **Fetching.** Each kit is kept whole in `~/.local/share/devbox/kits/<name>`, and fetched again at every sync of the dotfiles. A pinned kit stays at its tag. Fetching runs nothing of the kit and sets no git config. A kit that cannot be fetched, or whose new version is not one devbox loads, keeps its last good copy: `devbox doctor` warns, and nothing fails.
- **Instructions** are read in layers, later ones winning where they differ: devbox's machine instructions, each kit's in the order of `[kits]`, then your `[agents] instructions`, with the [developer context](context.md)'s summary after them, then a repository's own `CLAUDE.md` or `AGENTS.md`. Claude Code imports them in that order, Codex's one file holds them in that order, opencode's `instructions` lists them in that order.
- **Skills** go by the same layers: a kit's skill takes the place of devbox's of the same name, a later kit's the place of an earlier one's, and yours the place of all. `[agents] skip` leaves out any of devbox's or a kit's by name.
- **Commands** are on your `PATH`: each program of the folder is linked into `~/.local/bin` under its own name. A program of yours that is there stays, and `[agents] skip` leaves one out. They go with the kit.
- **Hooks** are merged into Claude Code's settings like `[[agents.hooks]]`, marked as the kit's. They go when the kit drops them or leaves `[kits]`; your own entries stay. A hook you register yourself for the same event and the same program is not added a second time.
- `devbox status` and `devbox doctor` list the kits, the commit or tag each is at, and what each added. Removing a kit from `[kits]` removes its folder and all it added.

## Tools and settings, declared

```toml
[vm]
mise = ["node@lts", "pnpm@latest"]          # mise for you, and `mise use -g` for each
rust = { targets = ["wasm32-unknown-unknown"] }   # rustup with these targets; `rust = {}` for Rust alone

[agents.claude.settings]                    # keys merged into ~/.claude/settings.json
remoteControlAtStartup = true
```

mise's shims are linked into `~/.local/bin`, so that shells, services and `ssh devbox '<command>'` find them. Each key does its work once: a tool already in place is not installed again, and an install script that still does the same is not undone. A key of `[agents.claude.settings]` that Claude Code or you set to something else in `settings.json` is kept; one devbox set is taken out again when you remove it from `devbox.toml`.

## Checking your dotfiles

```bash
devbox dotfiles check [<dir>] [--deep] [--offline] [--json]
```

It checks that every path in `devbox.toml` is there, that each file parses (TOML, JSON as code-server reads it, bash, git config, the extensions list, each skill's front matter), that every key is one devbox knows, that nothing looks like a credential, and that each kit can be fetched and is version 1 (not with `--offline`). With `--deep` it also runs your `install` script twice in a throwaway home and says what the second run changed. Each problem is one line; it exits 1 when there is one, so it can be your dotfiles' pre-push hook:

```bash
#!/bin/sh
exec devbox dotfiles check --offline
```

Without `<dir>`, it checks the current directory when it has a `devbox.toml`, and `~/dotfiles` otherwise.

## The context on its own branch

```toml
[context]
branch = "context"
```

`devbox context --commit` then commits the context folder to that branch, and leaves the branch checked out, its index and your files as they are. The context is written outside your checkout, in `~/.local/share/devbox/context-branch/`, and committed from there, so nothing of it appears in `git status`; what an earlier version wrote into the checkout and never committed is taken out once, and said. The first run starts the branch from the history the context has so far. Without `branch`, the context is committed to the branch checked out.

## `core.hooksPath`

A git setting for every repository, such as `core.hooksPath = .githooks`, stays in your `gitconfig`: devbox includes it from `~/.gitconfig` and changes nothing in your git configuration, and a kit cannot set it (fetching one sets no git config at all).

## Minimal setup

A dotfiles repository with nothing in it works: devbox uses its defaults, and your context goes into its `context/` folder. (Without a dotfiles repository at all, the context stays in the devbox.) To get the benefits, add a `devbox.toml`:

```toml
version = 1

[shell]
bashrc = "bashrc"                 # sourced from ~/.bashrc
gitconfig = "gitconfig"           # included from ~/.gitconfig

[code_server]
settings = "code-server/settings.json"
keybindings = "code-server/keybindings.json"
extensions = "code-server/extensions.txt"   # one Open VSX extension id per line

[agents]
instructions = "agents/AGENTS.md" # what every coding agent should know about you and your machine
skills = "agents/skills"          # each folder is linked into ~/.claude/skills and ~/.agents/skills

[context]
dir = "context"                   # devbox writes and commits your developer context here
ai = true                         # also write an AI-written summary (uses your Claude Code login)
branch = "context"                # commit it to this branch, not the one checked out

[vm]
packages = ["ripgrep", "fd-find"] # apt packages beyond devbox's base set
mise = ["node@lts"]               # tools through mise, for you
rust = { targets = [] }           # rustup, with these targets
install = "install.sh"            # what is left to set up; must be safe to re-run

[sync]
exclude = ["old-*"]               # repositories devbox should not clone/sync

[idle]                            # what keeps the devbox awake (devbox busy)
shells = ["bash", "zsh", "fish", "sh", "dash"]  # in front of a terminal: waiting for you
ignore = ["less", "man", "more", "top", "htop", "btop", "watch"]  # in front: not work either
always_busy = []                  # programs that keep the devbox awake wherever they run
load = 80                         # 1-minute load in percent of the CPUs above which it is busy; 0: never
agents_waiting = "sleep"          # an agent waiting for your answer: "sleep" lets the devbox sleep, "awake" keeps it awake
leftovers = "24h"                 # a closed Rex terminal's programs stop this long after it closed; "0": never

[alerts]                          # pushes to your phone (phone.md)
min_work = "60s"                  # a task this long is worth a push when it ends
cooldown = "2m"                   # at most one push about the same program this often
awake = "2h"                      # leftovers that keep the devbox awake this long are worth a push; 0s: never
awake_again = "6h"                # and at most one such push this often

[maintain]                        # the devbox's upgrades (updates.md)
every = "24h"
max_wait = "168h"

[clean]                           # what sessions leave behind (sleep-and-wake.md)
docker_gib = 20                   # limits; each defaults to a share of the devbox's disk
cargo_gib = 5
cache_gib = 5                     # ~/.cache
pnpm_gib = 5
npm_gib = 2
builds_gib = 15                   # build output in ~/code: target, node_modules, .next, dist
journal_mib = 512
var_tmp_days = 7                  # files in /var/tmp older than this go
drift_gib = 2                     # growth outside cleanup past this is a health problem
keep = ["~/notes"]                # paths whose growth is yours, not drift

[rex]
actions = "rex/actions.lua"       # your own Lua for Rex, loaded after devbox's actions

[kits]                            # agent kits, later ones winning
standards = "github:someone/standards"
```

Every key is optional. Paths are relative to the repository root.

## Converting an existing dotfiles repository

If your repository already has a bootstrap script that installs everything:

- Delete the parts devbox does itself: installing code-server, gh, coding agents, cloning your repositories, systemd units for anything devbox-related, and everything in "What devbox gives every agent itself" above.
- Move language toolchains into `[vm] mise` and `rust`, settings of Claude Code into `[agents.claude.settings]`, shared agent rules, skills and hooks into a kit, and what remains (personal CLIs) into `install.sh`, keeping it idempotent.
- Point `devbox.toml` at your existing config files.
- Add an `agents/AGENTS.md`, and run `devbox dotfiles check --deep`.

## Rules of thumb

- **Keep it private.** It will contain your developer context (what you work on, recent prompts to agents — secrets are redacted, but treat it as personal).
- **No secrets in hand-written files.** devbox redacts what it generates; files you write are your responsibility.
- **Change them through a pull request.** Linked files are symlinks into `~/dotfiles`, which the next sync makes the default branch again: work in the clone under `~/code`, push, and merge. (Claude Code's `settings.json` is merged, not linked, because Claude rewrites it.)
