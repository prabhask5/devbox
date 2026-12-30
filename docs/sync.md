# Repository sync

`devbox sync` brings every repository in `~/code` up to date with its upstream, and clones the ones you own on GitHub that are not there yet. You run it in the devbox.

```
devbox sync [--json] [--repo <name>]
```

## The guarantee

**It never loses work.** After a sync, each repository is in one of two states:

- updated, with every local change still there (commits, staged and unstaged changes, untracked files); or
- **exactly as it was before**, byte for byte (HEAD, index, working tree, untracked files, stashes), and reported.

Ignored files are never touched. `~/dotfiles` is the one exception: it is devbox's copy of your dotfiles' default branch, and a sync makes it exactly that, after keeping what was not on GitHub ([dotfiles.md](dotfiles.md#dotfiles-is-a-copy-not-a-place-to-work)). This is tested with a matrix of situations in real git and with randomly generated working trees and upstream changes.

## When it runs

After every wake, and every hour the devbox is awake (a timer that does not count the time asleep). The two never run at once: one waits for the other. `devbox status` in the devbox shows the last sync, and when it failed, why and when the last one succeeded; 24 hours awake without a sync in which no repository failed is a [health problem](sleep-and-wake.md#health).

## What it does

1. **Finds the repositories**: every directory of `~/code` with a `.git`, and your dotfiles in `~/dotfiles`, which your shell and agents read from there and which a sync keeps exactly the default branch as on GitHub ([dotfiles.md](dotfiles.md#dotfiles-is-a-copy-not-a-place-to-work)). With a GitHub token (`GITHUB_TOKEN`, `GH_TOKEN`, or `gh` signed in, which `devbox up` does in the devbox with the server's token; on a terminal it asks for one when the server has none), it lists the repositories you own and clones the missing ones, over SSH, or over HTTPS with the token when SSH does not work. Your dotfiles repository is cloned there as well, even when `[sync]` leaves it out, so that there is a checkout to change it in. Without a token nothing is cloned, which is not an error. Something already in `~/code` under a repository's name is left alone.
   GitHub allows a token 5000 API requests an hour, and agents that watch CI share them. A sync asks first what is left, which GitHub does not count; with fewer than 200 left it does not ask for the list, and says until when (`not looked at: GitHub's API allows 150 more requests until 21:05 UTC`); with none left it says `couldn't check: GitHub's API limit is used up until 21:05 UTC (0 of 5000 left)`. Either way no repository is called gone for it, and the repositories are still fetched and updated, which is git and not the API. A list that did not change since the last sync costs nothing: it is asked for with the `ETag` GitHub gave last time, and GitHub does not count its "not modified". `devbox status` in the devbox shows what is left while it is under a tenth.
2. **Fetches** them, eight at a time, 60 seconds each at most. One that is too big for that (branches full of pictures or builds) has only the branches fetched that you have here, and its default one; all of it is tried again after a day.
3. **Updates** each one as soon as it is fetched, so none waits for a slow one:

   | Situation | Result |
   |---|---|
   | nothing new upstream | `current` |
   | behind, no local commits | fast-forwarded: `updated` |
   | behind, with local commits | rebased onto upstream: `updated` |
   | behind, with uncommitted changes | they are set aside, the branch is updated, and they are put back, staged changes still staged: `updated` |
   | your commits or your uncommitted changes conflict with upstream | everything is put back: `conflict`, "left exactly as it was" |
   | a merge, rebase, cherry-pick or revert is in progress; detached HEAD (but a worktree left so, below); no upstream | not touched: `skipped` |
   | the repository is not on GitHub any more ("Repository not found", and GitHub's list of your repositories does not name it: deleted, or moved out of your key's reach) | not touched: `skipped`, saying the copy here is the only one; `devbox sync` at a terminal asks what becomes of it, with its size: pushed to a new private repository of yours, moved whole to `~/archive` (`devbox sync --restore <name>` puts it back), deleted once you type its name, or left, the default |
   | "Repository not found", but GitHub's list could not be had (its API limit used up, for one) | not touched: `skipped`, "whether it is still on GitHub is not known", with why |
   | a worktree of a session whose pull request was merged on GitHub (a squash merge included), with nothing in it that is only there | removed with its branch when no program works in it: `updated`, with the `git worktree add` that puts it back; `skipped` while a program works in it |
   | a worktree that has been on no branch (detached HEAD) for a day, at a commit the default branch has, with nothing in it that is only there | removed when no program works in it: `updated`, with the `git worktree add --detach` that puts it back |
   | the branch is gone from GitHub and its work is merged, with nothing in the checkout that is only there | switched to the default branch, which is brought up to date: `updated`, with the `git switch` that goes back; the cleanup below then deletes the branch |
   | the branch is gone from GitHub and its work is not merged | the sync itself leaves it: `skipped`, with its commits; the cleanup below keeps them in a bundle, then deletes the branch |
   | the fetch failed otherwise | not touched: `error` |

   Other local branches that are strictly behind their upstream are fast-forwarded too, without checking them out.

Before it sets uncommitted changes aside, sync saves them as git objects and keeps a reference to them (`refs/devbox-sync/backup-<time>`) for 30 days. A stash of your own is never touched.

It uses your `git`, so your hooks, credential helpers and config apply. A repository with nothing to pull costs one fetch and one query.

Two things git does not see as content can change: an empty untracked directory may be gone, and an empty new file takes the content of a file upstream added under the same name.

None of this table is for `~/dotfiles`: it becomes the default branch as on GitHub, with what is not on GitHub kept first in a backup ref and an archive and named in one line.

## Cleanup, with nothing asked

A sync of everything cleans up after GitHub, and so does the daily maintenance. Nobody is asked anything, with or without a terminal, and everything that goes is a change in `devbox log` whose undo is one command: `devbox undo <number>`.

- **Your local branches that GitHub deleted**, in every repository and in `~/dotfiles`, are deleted here. A branch is merged when its commits are on the default branch, when its changes all are (a squash or rebase merge: merging it into `origin/<default>` changes nothing), or when GitHub merged its pull request at the commit the branch is at. One with commits that are nowhere else goes into a bundle in `~/archive` first (`<repository>-<branch>-<time>.bundle`), by itself. When the checkout is on the branch, it goes to the default branch first, or to `origin/<default>` (detached) when the default branch is checked out in another worktree; its uncommitted changes are kept in a stash with a ref of devbox's on it, as a sync's backup is. `devbox undo <number>` brings the branch back at the commit it had, from the bundle or from its commit, and puts the checkout back on it with its changes. A checked-out branch with work of its own waits while a program works in that checkout.
- **A repository GitHub no longer has** moves, whole, to `~/archive/<name>`. `devbox undo <number>` (or `devbox sync --restore <name>`) puts it back, and sync leaves it where it is from then on.
- **Worktrees** whose pull request is merged, or that were left on no branch, are removed when no program works in them (above).
- **What was installed outside a session** (`npm -g`, `pip --user`, `cargo install`, crontab lines, containers that do not run and volumes no session made) goes at the next cleanup with no terminal open ([sleep-and-wake.md](sleep-and-wake.md#what-a-session-leaves)).

Each run that took something away says so in one line, in the sync's output, `devbox log` and `devbox status`: ``cleaned up: 4 branches GitHub had deleted; `devbox log clean` lists them``. `devbox undo` alone lists what can be brought back. What you brought back is yours: the cleanup leaves it from then on. A cleanup that fails is a health problem (`cleanup failed: …`), which your monitor sees. `devbox up --cleanup off` on the server switches all of it off.

## The archive

Nothing is deleted before it is kept: a repository GitHub no longer has goes to `~/archive/<name>`, a branch's commits to a bundle there, and what `~/dotfiles` had that GitHub did not to an archive in devbox's state. `devbox archive` lists all of it, with when, how big, and the command that brings each back; `devbox status` shows its size. The archive cleans itself: the maintenance removes what it has held for 14 days, each removal a change in `devbox log`. `devbox archive clean` removes it now: it lists what goes, the space it frees and every command that stops working, and asks you to type `delete`. `--older-than 30d` only takes what is older (`12h`, `2w` too), and `--dry-run` only shows.

On the server, `devbox archive` (`moi devbox archive` under moi) does the same for what devbox keeps there: the release before the one in use, kept to go back to. devbox takes no snapshots of the devbox's VM; an instance or a snapshot devbox did not make is never listed or removed.

## What you see

```
Syncing 6 repositories in /home/you/code, cloning 1
  ↓ website                        new on GitHub
  ✓ devbox                         up to date on main
  ↓ notes                          pulled 3 commits, kept your uncommitted changes
  ⚠ engine                         your 2 unpushed commits conflict with 3 upstream commits; left exactly as it was
  · scratch                        detached HEAD
```

Every result is appended to `~/.local/state/devbox/sync.log`.

`--json` prints one JSON object per line as it goes (`{"v": 1, …}`, the same shape in every version). `--repo <name>` syncs that one repository and clones nothing. The exit code is 0 even when single repositories had conflicts or errors, and 2 when the sync could not run at all.

## Choosing what is cloned

In the `devbox.toml` of your dotfiles ([dotfiles.md](dotfiles.md)):

```toml
[sync]
owner = "you"              # whose repositories; default: the signed-in GitHub user
include_orgs = ["my-org"]  # organizations to clone from as well
exclude = ["old-*"]        # names not to clone (* and ?, case-insensitive)
archived = false           # archived repositories are left out unless true
```
