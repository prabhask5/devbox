# Using devbox with your dotfiles

devbox is public and the same for everyone. Your dotfiles can add to it and switch parts of it off, and where both have something, yours wins. **Everything personal** — your shell config, git identity, editor settings, extra tools, instructions for your coding agents, and the developer context devbox generates about you — lives in **your own private dotfiles repository**. Connecting the two is what makes rebuilding your exact machine a single command:

```bash
sudo devbox up --domain example.com --dotfiles git@github.com:you/dotfiles
```

## What devbox does with your dotfiles

1. Clones the repo to `~/dotfiles` in the VM (with the VM user's GitHub credentials). A checkout that is there is fast-forwarded when that loses nothing, and otherwise left as it is.
2. Reads `devbox.toml` at its root (optional) and applies it: installs extra packages, links your shell and git config, your code-server settings and extensions, your agent instructions and skills, and your Rex actions. The VM's own commands (`devbox busy`, `alerts`, `maintain`) read their settings from it too.
3. Runs your `install` script (if you have one). Every command in `~/.local/bin` is then linked into `/usr/local/bin`, so that it is found from every shell, `ssh devbox '<command>'` included; a name the system has already, or that you put there yourself, is left alone.

   Steps 1 to 3 happen on the first `devbox up`, whenever a later one installs more into the VM than a new devbox, and whenever you name the repository: after changing a package, an extension or `install.sh`, run `sudo devbox up --dotfiles <url>`. The daily update never runs them, so a broken script cannot take an update back. Files that were in the place of your instructions or settings are kept in `~/.local/state/devbox/before-dotfiles/`.
4. Writes your generated **developer context** into the folder you choose (default `context/`) every few hours and commits + pushes only that folder.

5. Keeps `~/dotfiles` current: every `devbox sync` (so every wake, and every hour the VM is awake) and every run of the context job brings in what you pushed, the way [sync](sync.md) does, with your uncommitted changes kept. Linked and imported files (shell, editor, agent instructions) are live at once, and new skills and hooks are put in place. `devbox doctor` says when the checkout is behind or Claude Code does not read your instructions.

devbox never touches anything else in the repo.

## What devbox gives every agent itself

Without any dotfiles, every devbox has:

- **Machine instructions** (`~/.config/devbox/AGENTS.md`): how much memory and disk the VM has, where temporary files and Docker things go so that they are removed, what is removed when. Every agent reads them **before** your `[agents] instructions`, so yours win where the two differ: Claude Code through `~/.claude/CLAUDE.md` (devbox's import, then yours, then your context summary), Codex through `~/.codex/AGENTS.md` (devbox writes it: its text, then yours), opencode through `~/.config/opencode/AGENTS.md` (devbox's) and `opencode.json`'s `instructions` (yours).
- **`qa`** on the PATH, which starts and stops what an agent tests against, and the skills **`dev-stack`, `qa-web`, `qa-backend`, `qa-cli` and `qa-mobile`**, linked where Claude Code, Codex and opencode look for skills.
- **Session hooks** in Claude Code's and Codex's settings, which tell devbox when a session starts and ends, so that what it made is removed once its terminal is closed ([sleep and wake](sleep-and-wake.md#what-a-session-leaves)).
- `~/.config/environment.d/10-devbox-path.conf`, so that your services find `~/.local/bin`, mise and cargo.
- `.qa/`, `.playwright-cli/` and `.claude/worktrees/` ignored in every repository (in its `.git/info/exclude`; your `core.excludesFile` is yours).

Your dotfiles should no longer do these: link `qa` or devbox's skills, write a PATH file for `environment.d`, register hooks with their own script, or ignore those three paths. A skill of yours with the same name as one of devbox's takes its place, and `[agents] skip` leaves out any of devbox's:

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

## Minimal setup

A dotfiles repo with nothing in it works: devbox uses its defaults, and your context goes into its `context/` folder. (Without a dotfiles repo at all, the context stays in the VM.) To get the benefits, add a `devbox.toml`:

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

[vm]
packages = ["ripgrep", "fd-find"] # apt packages beyond devbox's base set
install = "install.sh"            # your own setup (language toolchains, etc.); must be safe to re-run

[sync]
exclude = ["old-*"]               # repos devbox should not clone/sync

[idle]                            # what keeps the VM awake (devbox busy)
shells = ["bash", "zsh", "fish", "sh", "dash"]  # in front of a terminal: waiting for you
ignore = ["less", "man", "more", "top", "htop", "btop", "watch"]  # in front: not work either
always_busy = []                  # programs that keep the VM awake wherever they run
load = 80                         # 1-minute load in percent of the CPUs above which it is busy; 0: never

[alerts]                          # pushes to your phone (phone.md)
min_work = "60s"                  # a task this long is worth a push when it ends
cooldown = "2m"                   # at most one push about the same program this often
awake = "2h"                      # leftovers that keep the VM awake this long are worth a push; 0s: never
awake_again = "6h"                # and at most one such push this often

[maintain]                        # the VM's upgrades (updates.md)
every = "24h"
max_wait = "168h"

[clean]                           # what sessions leave behind (sleep-and-wake.md)
docker_gib = 20                   # limits; each defaults to a share of the VM's disk
cargo_gib = 5
cache_gib = 5                     # ~/.cache
pnpm_gib = 5
npm_gib = 2
journal_mib = 512
var_tmp_days = 7                  # files in /var/tmp older than this go
drift_gib = 2                     # growth outside cleanup past this is a health problem
keep = ["~/notes"]                # paths whose growth is yours, not drift

[rex]
actions = "rex/actions.lua"       # your own Lua for Rex, loaded after devbox's actions
```

Every key is optional. Paths are relative to the repo root.

## Converting an existing dotfiles repo

If your repo already has a bootstrap script that installs everything:

- Delete the parts devbox now does itself: installing code-server, gh, coding agents, cloning your repos, systemd units for anything devbox-related, and everything in "What devbox gives every agent itself" above.
- Move what remains (language toolchains, personal CLIs) into `install.sh`, keeping it idempotent.
- Point `devbox.toml` at your existing config files.
- Add `context/` (empty) and an `agents/AGENTS.md`.

## Rules of thumb

- **Keep it private.** It will contain your developer context (what you work on, recent prompts to agents — secrets are redacted, but treat it as personal).
- **No secrets in hand-written files.** devbox redacts what it generates; files you write are your responsibility.
- **Edit in either place.** Linked files are symlinks, so editing `~/.bashrc`'s sourced file in the VM edits the repo checkout; commit and push as usual. (Claude Code's `settings.json` is merged, not linked, because Claude rewrites it.)
