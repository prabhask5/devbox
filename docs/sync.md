# Repo sync

`devbox sync` brings every repository in `~/code` up to date with its upstream, and clones the ones you own on GitHub that are not there yet. You run it in the VM.

```
devbox sync [--json] [--repo <name>]
```

## The guarantee

**It never loses work.** After a sync, each repository is in one of two states:

- updated, with every local change still there (commits, staged and unstaged changes, untracked files); or
- **exactly as it was before**, byte for byte (HEAD, index, working tree, untracked files, stashes), and reported.

Ignored files are never touched. `~/dotfiles` is the one exception: it is devbox's copy of your dotfiles' default branch, and a sync makes it exactly that, after keeping what was not on GitHub ([dotfiles.md](dotfiles.md#dotfiles-is-a-copy-not-a-place-to-work)). This is tested with a matrix of situations in real git and with randomly generated working trees and upstream changes.

## When it runs

After every wake, and every hour the VM is awake (a timer that does not count the time asleep). The two never run at once: one waits for the other. `devbox status` in the VM shows the last sync, and when it failed, why and when the last one succeeded; 24 hours awake without a sync in which no repository failed is a [health problem](sleep-and-wake.md#health).

## What it does

1. **Finds the repositories**: every directory of `~/code` with a `.git`, and your dotfiles in `~/dotfiles`, which your shell and agents read from there and which a sync keeps exactly the default branch as on GitHub ([dotfiles.md](dotfiles.md#dotfiles-is-a-copy-not-a-place-to-work)). With a GitHub token (`GITHUB_TOKEN`, `GH_TOKEN`, or `gh` signed in, which `devbox up` does in the VM with the host's token; on a terminal it asks for one when the host has none), it lists the repositories you own and clones the missing ones, over SSH, or over HTTPS with the token when SSH does not work. Your dotfiles repository is cloned there as well, even when `[sync]` leaves it out, so that there is a checkout to change it in. Without a token nothing is cloned, which is not an error. Something already in `~/code` under a repository's name is left alone.
   GitHub allows a token 5000 API requests an hour, and agents that watch CI share them. A sync asks first what is left, which GitHub does not count; with fewer than 200 left it does not ask for the list, and says until when (`not looked at: GitHub's API allows 150 more requests until 21:05 UTC`); with none left it says `couldn't check: GitHub's API limit is used up until 21:05 UTC (0 of 5000 left)`. Either way no repository is called gone for it, and the repositories are still fetched and updated, which is git and not the API. A list that did not change since the last sync costs nothing: it is asked for with the `ETag` GitHub gave last time, and GitHub does not count its "not modified". `devbox status` in the VM shows what is left while it is under a tenth.
2. **Fetches** all of them, six at a time, 60 seconds each at most.
3. **Updates** each one:

   | Situation | Result |
   |---|---|
   | nothing new upstream | `current` |
   | behind, no local commits | fast-forwarded: `updated` |
   | behind, with local commits | rebased onto upstream: `updated` |
   | behind, with uncommitted changes | they are set aside, the branch is updated, and they are put back, staged changes still staged: `updated` |
   | your commits or your uncommitted changes conflict with upstream | everything is put back: `conflict`, "left exactly as it was" |
   | a merge, rebase, cherry-pick or revert is in progress; detached HEAD; no upstream | not touched: `skipped` |
   | the repository is not on GitHub any more ("Repository not found", and GitHub's list of your repositories does not name it: deleted, or moved out of your key's reach) | not touched: `skipped`, saying the copy here is the only one; `devbox sync` at a terminal asks what becomes of it, with its size: pushed to a new private repository of yours, moved whole to `~/archive` (`devbox sync --restore <name>` puts it back), deleted once you type its name, or left, the default |
   | "Repository not found", but GitHub's list could not be had (its API limit used up, for one) | not touched: `skipped`, "whether it is still on GitHub is not known", with why |
   | a worktree of a session whose pull request was merged on GitHub (a squash merge included), with nothing in it that is only there | removed with its branch when no program works in it: `updated`, with the `git worktree add` that puts it back; `skipped` while a program works in it |
   | the branch is gone from GitHub and its work is merged, with nothing in the checkout that is only there | switched to the default branch, which is brought up to date: `updated`, with the `git switch` that goes back; the branch stays |
   | the branch is gone from GitHub and its work is not merged | not touched: `skipped`, left on it with its commits; `devbox sync` at a terminal asks what becomes of it, in one list with your other branches GitHub deleted (below) |
   | the fetch failed otherwise | not touched: `error` |

   Other local branches that are strictly behind their upstream are fast-forwarded too, without checking them out.

Before it sets uncommitted changes aside, sync saves them as git objects and keeps a reference to them (`refs/devbox-sync/backup-<time>`) for 30 days. A stash of your own is never touched.

It uses your `git`, so your hooks, credential helpers and config apply. A repository with nothing to pull costs one fetch and one query.

Two things git does not see as content can change: an empty untracked directory may be gone, and an empty new file takes the content of a file upstream added under the same name.

None of this table is for `~/dotfiles`: it becomes the default branch as on GitHub, with what is not on GitHub kept first in a backup ref and an archive and named in one line.

Your local branches that GitHub deleted, in every repository the sync went through, are cleaned up together. A branch is merged when its commits are on the default branch, when its changes all are (a squash or rebase merge: merging it into `origin/<default>` changes nothing), or when GitHub merged its pull request at the commit the branch is at: merged branches are deleted with no question, each with the `git branch` that brings it back in `devbox log`. The others, with work that is nowhere else, are one list (each with its commits only here and when it last changed) and one question: Enter keeps each in a bundle in `~/archive` and deletes it here, `push` pushes each back to GitHub, `delete` (that one typed word) deletes them all for good, `leave` leaves them; numbers leave some out (`-2 -5`), and the list is shown again. When the checkout's own branch goes, the checkout goes to the default branch, or to `origin/<default>` (detached) when the default branch is checked out in another worktree; each step that fails says what git said. In `~/dotfiles`, a branch whose changes are all on the default branch counts as nothing only there.

## The archive

Nothing sync sets aside is deleted without you: a repository GitHub no longer has goes to `~/archive/<name>`, a branch to a bundle there, and what `~/dotfiles` had that GitHub did not to an archive in devbox's state. `devbox archive` lists all of it, with when, how big, and the command that brings each back; `devbox status` shows its size. `devbox archive clean` removes it for good: it lists what goes, the space it frees and every command that stops working, and asks you to type `delete`. `--older-than 30d` only takes what is older (`12h`, `2w` too), and `--dry-run` only shows. Each removal is in `devbox log`.

On the server, `devbox archive` (`moi devbox archive` under moi) does the same for what devbox keeps there: the release before the one in use, kept to go back to. devbox takes no snapshots of the VM; an instance or a snapshot devbox did not make is never listed or removed.

## What you see

```
Syncing 6 repos in /home/you/code, cloning 1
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
