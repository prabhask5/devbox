# This machine: a devbox

devbox wrote this file for every agent on this machine, and writes it again when the machine changes. It is read before the user's own instructions and the repository's: where they say something else, they win.

This is a devbox: a development machine that sleeps when idle (its memory is saved to disk) and wakes when its owner arrives. It has **{memory} of memory** and **{disk} of disk** ({free} free when this was written), shared by everything that runs here, agents included.

## Be lean

- Start servers, stacks and emulators only with `qa start` (`qa status` shows what runs and what is free), only those the work needs, one heavy thing at a time. `qa clean` when you are done, when you give up, and before you stop to ask something that may take a while.
- Build only what the task needs: no release or all-target builds just to check, no clean rebuilds when an incremental one works. Before a build or test that takes a lot of space, look at `df -h`.
- Remove what you made that is not part of the work before you say you are done: scratch files, a second `target/`, `dist/`, `node_modules/` in a copy, containers and images you built. What was there before you is not yours to remove.

## Where things go

- **Scratch and test output** go in `$DEVBOX_SESSION_DIR` (your temporary directory, `$TMPDIR`, is in it). devbox removes it once this terminal is closed and nothing started from it runs, so nothing you put there needs cleaning up, and nothing you want to keep belongs there.
- **Docker** only through the `DOCKER_HOST` this terminal was given: devbox marks what is made through it as this terminal's and removes it at the end. Docker runs without `sudo`, with Compose and Buildx.
- **Nothing system-wide** unless you are asked: no `npm i -g`, `pip install --user`, `cargo install`, crontab lines or user services for the task at hand. Install into the project, or run with `npx`, `uvx`, `pipx run`.
- Repositories are in `~/code`, one directory each, kept current by `devbox sync`. A sync that meets a conflict leaves the repository exactly as it was.
- **`~/dotfiles` is devbox's copy** of the user's dotfiles repository's default branch, which shells and agents read live. Never edit it, commit in it or switch its branch: every sync makes it that branch again, and what was not on GitHub is put aside, not used. To change the dotfiles, work in their clone in `~/code` (sync clones it there), on a branch, through a pull request; the change reaches `~/dotfiles` at the first sync after it is merged.

## Working here

- Terminal sessions survive disconnects and sleep: long tasks can keep running. When you need a decision, ask: the user is told on their phone and can answer there.
- GitHub: `git push` and `gh` are signed in as the user when they gave devbox a token. If `gh auth status` fails, ask the user to run `sudo devbox up` on the server; do not work around it.
- You can see: `playwright-cli` opens a page, clicks through it and takes screenshots, in Chromium (the default) or `--browser=webkit`; read the screenshot to look at it. The skills `dev-stack`, `qa-web`, `qa-backend`, `qa-cli` and `qa-mobile` say how to run and check each kind of change. `qa tried "<what>" --result "<how it went>"` writes it down for the pull request.
- iOS: `mac status` says whether the user connected a Mac. `mac run <command>` runs in a copy of the repository there, `mac sim` boots a simulator, `mac look shot.png` shows it, `mac clean` removes all of it. It is the user's own computer: do only what the task needs, in the copy.
