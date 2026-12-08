# Using devbox with your dotfiles

devbox is public and the same for everyone. **Everything personal** — your shell config, git identity, editor settings, extra tools, instructions for your coding agents, and the developer context devbox generates about you — lives in **your own private dotfiles repository**. Connecting the two is what makes rebuilding your exact machine a single command:

```bash
sudo devbox up --domain example.com --dotfiles git@github.com:you/dotfiles
```

## What devbox does with your dotfiles

1. Clones the repo to `~/dotfiles` in the VM (with the VM user's GitHub credentials). A checkout that is there is fast-forwarded when that loses nothing, and otherwise left as it is.
2. Reads `devbox.toml` at its root (optional) and applies it: installs extra packages, links your shell and git config, your code-server settings and extensions, your agent instructions and skills, and your Rex actions. The VM's own commands (`devbox busy`, `alerts`, `maintain`) read their settings from it too.
3. Runs your `install` script (if you have one). Every command in `~/.local/bin` is then linked into `/usr/local/bin`, so that it is found from every shell, `ssh devbox '<command>'` included; a name the system has already, or that you put there yourself, is left alone.

   Steps 1 to 3 happen on the first `devbox up`, whenever a later one installs more into the VM than a new devbox, and whenever you name the repository: after changing a package, an extension or `install.sh`, run `sudo devbox up --dotfiles <url>`. The daily update never runs them, so a broken script cannot take an update back. Files that were in the place of your instructions or settings are kept in `~/.local/state/devbox/before-dotfiles/`.
4. Writes your generated **developer context** into the folder you choose (default `context/`) every few hours and commits + pushes only that folder.

5. Keeps `~/dotfiles` current: every `devbox sync` (so every wake) and every run of the context job brings in what you pushed, the way [sync](sync.md) does, with your uncommitted changes kept. Linked and imported files (shell, editor, agent instructions) are live at once, and new skills are linked. `devbox doctor` says when the checkout is behind or Claude Code does not read your instructions.

devbox never touches anything else in the repo.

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
skills = "agents/skills"          # each folder is linked into ~/.claude/skills and ~/.codex/skills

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

[rex]
actions = "rex/actions.lua"       # your own Lua for Rex, loaded after devbox's actions
```

Every key is optional. Paths are relative to the repo root.

## Converting an existing dotfiles repo

If your repo already has a bootstrap script that installs everything:

- Delete the parts devbox now does itself: installing code-server, gh, coding agents, cloning your repos, systemd units for anything devbox-related.
- Move what remains (language toolchains, personal CLIs) into `install.sh`, keeping it idempotent.
- Point `devbox.toml` at your existing config files.
- Add `context/` (empty) and an `agents/AGENTS.md`.

## Rules of thumb

- **Keep it private.** It will contain your developer context (what you work on, recent prompts to agents — secrets are redacted, but treat it as personal).
- **No secrets in hand-written files.** devbox redacts what it generates; files you write are your responsibility.
- **Edit in either place.** Linked files are symlinks, so editing `~/.bashrc`'s sourced file in the VM edits the repo checkout; commit and push as usual. (Claude Code's `settings.json` is merged, not linked, because Claude rewrites it.)
