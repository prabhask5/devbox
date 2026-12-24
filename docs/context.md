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
| `me.md` | the machine and its tools; your git identity and defaults; languages across your repositories; git habits of the last 90 days (commits, active days, size, commit style); how you use coding agents; your editor settings and extensions |
| `activity.md` | the last 14 days, day by day: commits, prompts to agents, sync problems |
| `projects/<repo>.md` | per repository, what an agent needs first at the top: how to check it, start it and look at it, what CI says of its default branch and of each open pull request, open issues, and what you decided or corrected there. Then the description, stack, layout, current state (branch, ahead and behind, uncommitted files, stashes, other checkouts of it), recent commits, and what is marked to do in the code |
| `summary.md` | a narrative written by your own Claude Code, below |

The files contain absolute dates and fixed orderings only, so unchanged facts produce identical files, and a file is written only when its content changed.

A repository checked out twice is one project. Your commits are yours under any name you make them: the one git has here, and the one GitHub gives a squash merge. devbox's own commits, greetings to an agent, and to-do words in tests and documents are left out.

## Where the facts come from

Your repositories in `~/code` (git history, branches, working tree); GitHub's API, when a token is there (descriptions, open pull requests and issues, CI); the transcripts Claude Code and Codex keep on disk; the machine itself; your editor settings in the dotfiles. A source that is missing or does not answer is left out and is never an error.

## What never gets in

Every file goes through redaction before it is written, and so does what the AI answers. Removed: GitHub, Slack and `sk-…` tokens, AWS key ids, JWTs, credentials in URLs, and the value of anything that looks like `password=…`, `secret: …`, `token=…`, `api_key=…` or `auth=…`. Your shell history is not read.

Even so, the context describes what you work on and what you ask agents: **keep your dotfiles repository private.**

## The summary

At most once in 20 hours, and only when the facts changed, devbox runs your Claude Code without a terminal (`claude -p`) on the redacted files and has it write `summary.md`: who you are as a developer, your projects in a line each, and what you decided or had to correct more than once. It is read at the start of every session, so it holds nothing that changes from day to day; that is in each project's file. If `claude` is not installed or fails, the step is skipped. Turn it off with `--no-ai`, or for good in the dotfiles manifest:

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

Every agent reads `summary.md` at the start of a session, after the machine instructions and your `[agents] instructions`: Claude Code imports it, Codex's one file holds its text (or, when that would be more than Codex reads, says to read it), and opencode's `instructions` list it. devbox writes that at each `devbox up`, at each sync and whenever the context was written, wherever it is (also with `[context] branch`), and `devbox doctor` says when an agent does not read it. A session of Claude Code or Codex that starts in a repository is also told how that repository is checked, started and looked at, and where its file is.
