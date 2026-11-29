# Coding agents

The agents app at `agents.<your-domain>` shows the agent sessions on your devbox, lets you answer and start them, and notifies you when one needs you. Sessions run in tmux on the VM, so they keep going when you close the app, and they are still there after the devbox has slept.

## Installing the app

On an iPhone: open `https://agents.<your-domain>` in Safari, Share → Add to Home Screen, open it from there, sign in with the app password, and turn notifications on in Settings. iOS delivers notifications only to an app on the Home Screen. On Android and desktop browsers, install it from the browser's menu, or just use the page.

## Sessions

A session is an agent in a tmux session. The list groups them:

- **Needs you**: the agent asks for permission or has a question, or it failed.
- **Working**
- **Idle**: the agent finished its turn and waits for a prompt.
- **Finished**: the agent exited (the terminal stays, as a shell, and Restart resumes the agent's last conversation), or the tmux session is gone.

Opening one shows its live terminal, exactly as tmux has it, with keys for what a phone keyboard lacks (Enter, Esc, arrows, Tab, Ctrl-C) and a box to type into. When the agent asks for permission, the buttons above the terminal answer with one tap.

**New session** starts an agent in one of your repositories (or your home directory), optionally with a first prompt.

A tmux session you start yourself shows up too. So does an agent you run outside tmux, for example in the editor's terminal: the app lists it and notifies you, but cannot show its screen or type into it.

## Which agents

| Agent | Started as | Restart | Buttons when it asks |
|---|---|---|---|
| Claude Code | `claude` | `claude --continue` | Yes · Always · No |
| Codex | `codex` | `codex resume --last` | Yes · Always · No |
| opencode | `opencode` | `opencode --continue` | Allow · Reject |
| Shell | `bash -i` | | |

The three agents report what they are doing through their own hooks, which `devbox up` installs:

- **Claude Code**: hooks merged into `~/.claude/settings.json`. Your own hooks and settings in that file are kept.
- **Codex**: `~/.codex/hooks.json`. **Codex ignores hooks until you trust them: run `/hooks` in Codex once.** `devbox up` and `devbox connect` remind you. Codex has no hook for a failed turn, so a Codex session never shows an error.
- **opencode**: a plugin, `~/.config/opencode/plugins/devbox.js`.

Each hook runs `devbox-hub event <agent> <event>`, which hands the event to the hub in a few milliseconds, prints nothing and never fails, so an agent is never slowed or disturbed by it, even when the hub is down. `devbox-hub agent hooks install` writes the hooks again; `devbox doctor` checks them.

Anything else that runs in a terminal works as a **shell** session: you can watch it and type into it, and it counts as working while it prints.

## Notifications

| When | Notification | Rule |
|---|---|---|
| an agent needs permission or asks something | 🔐 the session and what it asks | after 5 seconds, if it is still waiting (60 seconds if you have a terminal attached to the session) |
| a turn finishes | ✅ the session and the agent's last reply | only for turns longer than 30 seconds; the threshold is in Settings |
| an agent fails | ❌ the session and the error | at once |
| repositories could not be synced | ⚠️ how many, and why | when the sync ends |

You are never notified about a session whose terminal you have open in the app, and at most once per session and kind in 15 seconds. Tapping a notification opens the session. The app's badge counts the sessions that need you or have something unread.

## Sleep

An agent that is working keeps the devbox awake. One that **waits for you does not**: the devbox goes to sleep with the agent's memory saved, the notification has already reached you, and opening the app wakes it at the same prompt.

## From a terminal

In the VM, `devbox-hub agent` is the same thing without the app:

```
devbox-hub agent                                   list sessions
devbox-hub agent new <agent> [repo|dir] [prompt…]  start one
devbox-hub agent attach <name|id>                  attach your terminal to it
devbox-hub agent kill <name|id>
devbox-hub agent status                            is the devbox busy, and why
devbox-hub agent sync                              sync the repositories now
```

The sessions live on a tmux server of their own, so they never collide with your personal tmux: `tmux -L devbox ls`.

## Instructions for your agents

`devbox up` points every agent's global instructions file (`~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, `~/.config/opencode/AGENTS.md`) at one file: the `agents/AGENTS.md` of your dotfiles, or a short default that describes the machine. The context devbox generates about your work is next to it ([context.md](context.md), [dotfiles.md](dotfiles.md)).
