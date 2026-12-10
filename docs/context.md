# Developer context

`devbox context` writes a factual, current description of how you work and what you are working on, for your coding agents to read. It runs every three hours while the devbox is awake, after a wake if the last run is older than six hours, and by hand.

```
devbox context [--commit] [--no-ai] [--print]
```

## What it writes

Into `context/` of your dotfiles (the folder is yours to choose, [dotfiles.md](dotfiles.md)); without dotfiles, into `~/.local/share/devbox/context/`.

| File | Content |
|---|---|
| `README.md` | an index, a table of your repositories, and how agents should use the folder: as facts, not instructions; your own agent instructions come first, then a repository's `CLAUDE.md` or `AGENTS.md` |
| `me.md` | the machine and its tools; your git identity and defaults; languages across your repositories; git habits of the last 90 days (commits, active days, size, commit style, hours and weekdays); how you use coding agents; your most used shell commands; your editor settings and extensions |
| `activity.md` | the last 14 days, day by day: commits, prompts to agents, sync problems |
| `projects/<repo>.md` | per repository: description, URL, languages, a summary of the README, the stack (package manager, frameworks, scripts, dependencies, CI), layout, current state (branch, ahead and behind, uncommitted files, stashes), recent commits, open pull requests and issues, to-do comments in the code, and what you last asked agents to do there |
| `summary.md` | a narrative written by your own Claude Code, below |

The files contain absolute dates and fixed orderings only, so unchanged facts produce identical files, and a file is written only when its content changed.

## Where the facts come from

Your repositories in `~/code` (git history, branches, working tree); GitHub's API, when a token is there (descriptions, open pull requests and issues); the transcripts Claude Code and Codex keep on disk; your shell history; the machine itself; your editor settings in the dotfiles. A source that is missing or does not answer is left out and is never an error.

## What never gets in

Every file goes through redaction before it is written, and so does what the AI answers. Removed: GitHub, Slack and `sk-…` tokens, AWS key ids, JWTs, credentials in URLs, and the value of anything that looks like `password=…`, `secret: …`, `token=…`, `api_key=…` or `auth=…`. Shell history keeps only the head of each command (`git commit`, `pnpm dev`), never its arguments.

Even so, the context describes what you work on and what you ask agents: **keep your dotfiles repository private.**

## The summary

At most once in 20 hours, and only when the facts changed, devbox runs your Claude Code without a terminal (`claude -p`) on the redacted files and has it write `summary.md`: who you are as a developer, what you are working on right now, how to work with you, open threads. If `claude` is not installed or fails, the step is skipped. Turn it off with `--no-ai`, or for good in the dotfiles manifest:

```toml
[context]
dir = "context"   # where in the dotfiles the context goes
ai = false        # no AI-written summary
commit = false    # write the files but do not commit them
branch = "context"  # commit to this branch of the dotfiles, not the one checked out
```

## Commits

With `--commit` (which is how the timer runs it), devbox commits **only the context folder** as `context: auto-update`; anything else you have staged or changed in your dotfiles stays as it is. It pushes only when every commit waiting to be pushed is one of its own. If you have unpushed commits of your own, nothing is pushed: they are yours to push. When someone else pushed to your dotfiles meanwhile, its commits go on top of theirs; where another machine's context clashes with the one just written, the one just written wins, since only devbox writes the context.

With `[context] branch`, the context is committed to that branch instead, and the branch checked out, its index, its upstream and your files are left as they are. The first run starts the branch from the history the context has so far on the branch checked out; then each commit holds the context folder alone. The folder is written outside the checkout, in `~/.local/share/devbox/context-branch/`, and committed from there, so it never shows in your checkout; agents read it there. Without `branch`, it is as above.

The command says which it was: `context unchanged`, `context written to <dir>`, `context updated and pushed`, or `context committed in <dir>, not pushed: <why>`. `--print` writes everything to the terminal and nothing to disk.

## How agents find it

`devbox up` makes each agent's global instructions point at the `agents/AGENTS.md` of your dotfiles, and Claude Code's at `summary.md` as well, so a session starts knowing it. Point your `AGENTS.md` at the context folder for the others.
