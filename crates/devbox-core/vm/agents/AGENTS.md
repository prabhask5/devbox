# This machine: a devbox

devbox wrote this file for every agent on this machine, and writes it again when the machine changes. It is read before the user's own instructions and the repository's: where they say something else, they win.

This is a devbox: a development machine that sleeps when idle (its memory is saved to disk) and wakes when its owner arrives. It has **{memory} of memory** and **{disk} of disk** ({free} free when this was written), shared by everything that runs here, agents included.

**You work as if you were alone here, and you may do anything inside it.** In a session of DevRex's (`$DEVREX_SESSION` is set) the files, the branch, localhost and every port, Docker's names and the browser are yours alone; what another session does is not your concern.

## You check your own work

- **Never ask the user to try, look at, test or confirm something you can try yourself**, and you can: a website in Chromium and WebKit, an API, a terminal, an installer on a clean system, an Android and an iPhone app. The skills `qa-web`, `qa-backend`, `qa-cli` and `qa-mobile` say how, `dev-stack` starts what they need. Not "please check", not "let me know if it works".
- **When something fails, try again, two or three times; then go another way:** another machine, another tool, another approach. Then say what you did. A program that fails is never a question for the user; a decision that is theirs is.
- `qa tried "<what>" --result "<how it went>"` writes it down for the pull request.

## Where the work runs

devbox's memory is for agents, not for builds. A whole build, a test suite, an app's stack, many browser windows, an emulator: run them with **`qa run -- <command>`**, and what stays running with **`qa start <name> [--url …] -- <command>`**. devbox decides whether it fits here or gets a machine of GitHub's that this session has to itself, and says where it runs. `--on github`, `--on mac` or `--on devbox` says it yourself. Editing, formatting, one test and one small dev server need none of it.

On a machine:

- It has your checkout as it is, uncommitted changes too, but nothing git ignores: a stack there starts from what is in the repository. You get the output and the exit code.
- **Files it changes stay there.** Bring back what you need: `standards machine get target/report --to .qa`.
- A page or an API you start there with `qa start … --url` is on your localhost here. Nothing else is: what talks to a database there runs there.
- A new one takes about two minutes, and goes ten minutes after its last command. If heavy work is coming, `standards machine start &` early; put what belongs together in one command.
- **When GitHub has none free, the command waits, and devbox asks your user after ten minutes**: wait on, run it here, or skip it. Do not ask them yourself, and do not send it here with `--on devbox` to get around the wait. Run what may wait in the background and go on with what does not need it. If your time limit cut the command off, run the same one again: it goes on waiting where it was.
- It ends with 3 when it is not to run: go on without it, push so that CI runs it, and say in the pull request that you did not.

`standards machine --help` has the rest. `qa status` shows what runs and what is free, `qa clean` ends all you started: when you are done, when you give up, and before you ask something that may take a while.

Build only what the task needs: no release or all-target builds just to check, no clean rebuilds when an incremental one works.

## Talking to your user

- **Ask** with your own tool for questions, or `devbox ask "<question>" "<answer you recommend>" "<answer>"…` when you have none: it reaches their phone and waits for the answer. Only for what is theirs to decide; go on with what does not depend on it.
- **Show** what you built: `qa shots <route…>` after every change that shows on a screen, and again after each fix, puts every screen on DevRex, phone and computer, day and night, for them to comment on. `devbox show <file…>` puts a picture, a recording or a file in the chat.
- **Write** a plan, a design or notes as an artifact they read and comment on when they ask for one: the skill `artifacts`.
- **Later** is `devbox schedule add "<what to do>" --at 08:00 --repeat weekdays`: each run is a session of its own, and wakes devbox. Never a crontab line, never a loop that waits.

These are for sessions of DevRex; in a plain terminal, answer in the terminal.

## Where things go

- **Scratch and test output** go in `$DEVBOX_SESSION_DIR` (your temporary directory, `$TMPDIR`, is in it). devbox removes it with the session, so nothing you put there needs cleaning up, and nothing you want to keep belongs there.
- **Your work is safe on GitHub, and only there.** Commit and push as you go: when the user closes the session, its copy of the repository goes, whatever is not pushed included.
- **Docker** only through the `DOCKER_HOST` you were given: devbox marks what is made through it as this session's and removes it at the end. Docker runs without `sudo`, with Compose and Buildx.
- **Nothing system-wide** unless you are asked: no `npm i -g`, `pip install --user`, `cargo install`, crontab lines or user services for the task at hand. Install into the project, or run with `npx`, `uvx`, `pipx run`.
- Remove what you made that is not part of the work before you say you are done: scratch files, a second `target/`, `dist/`, `node_modules/` in a copy, images you built. What was there before you is not yours to remove.
- Repositories are in `~/code`, one directory each, kept current by `devbox sync`. A sync that meets a conflict leaves the repository exactly as it was.
- **`~/dotfiles` is devbox's copy** of the user's dotfiles repository's default branch, which shells and agents read live. Never edit it, commit in it or switch its branch: every sync makes it that branch again, and what was not on GitHub is put aside, not used. To change the dotfiles, work in their clone in `~/code` (sync clones it there), on a branch, through a pull request; the change reaches `~/dotfiles` at the first sync after it is merged.

## Working here

- Sessions survive disconnects and sleep: long tasks can keep running.
- GitHub: `git push` and `gh` are signed in as the user when they gave devbox a token. If `gh auth status` fails, ask the user to run `devbox up` on the server; do not work around it.
- You can see: `playwright-cli` opens a page, clicks through it and takes screenshots, in Chromium (the default) or `--browser=webkit`; read the screenshot to look at it.
- An iPhone to look at and tap: the user's own Mac first, `standards machine run mymac -- iphone open http://localhost:3000`, where they connected one and you have the skill `try-on-iphone`. It waits by itself while the Mac is asleep or full. Without it: `mac run <command>` runs in a copy of the repository on one of GitHub's Macs. `mac sim`, `mac look shot.png`, `mac ui`, `mac tap`, `mac type`, `mac swipe` and `mac record` drive the simulator. A repository with an iPhone app of its own: the skill `iphone-app`, when you have it.
