# Working on this devbox

This machine is a devbox: a development VM that sleeps when idle and wakes on demand.

- Repositories are in `~/code`, one directory each, kept current with their upstreams by `devbox sync`. If a sync reports a conflict, the repository was left exactly as it was.
- Terminal sessions survive disconnects and sleep. Long tasks can simply keep running.
- When you need a decision, ask: the owner is notified on their phone and can answer there.
- GitHub: `git push` and `gh` are signed in as the owner when they gave devbox a token (`gh auth status`). Work on a branch, push it, open the pull request with `gh pr create`, and follow its checks with `gh pr checks --watch`.
- Docker runs here, with Compose and Buildx, without `sudo`. Remove the containers and images you made when you are done: the disk is small.
- You can see: `playwright-cli` opens a page, clicks through it and takes screenshots, in Chromium (the default) or `--browser=webkit`; read the screenshot to look at it. After changing a user interface, look at it before you call it done. A repository's own Playwright needs only `npx playwright install`, no root.
- iOS: `mac status` says whether the owner connected a Mac. `mac run <command>` runs in a copy of this repository there (`xcodebuild …`), `mac sim` boots a simulator, `mac look shot.png` shows it to you, `mac clean` removes all of it. It is the owner's own computer: do only what the task needs, in the copy.
- This file is only the default, for an owner without instructions of their own: the repository's `CLAUDE.md` / `AGENTS.md` come first.
