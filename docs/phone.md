# Your agents on your phone

The [Rex](https://superlogical.com/rex) iPhone app runs your terminals and agents on the devbox; devbox adds its own actions to the app's command palette, and pushes to your phone through [ntfy](https://ntfy.sh) when an agent needs you.

## The Claude app

Every `claude` you start on the devbox, in a Rex terminal, over `ssh devbox` or in the editor, is also in the Claude app (tap **Code**) and on [claude.ai/code](https://claude.ai/code), through Claude Code's Remote Control: `devbox up` sets `remoteControlAtStartup` in `~/.claude/settings.json` unless you chose already. It needs `claude auth login` with a claude.ai account once, and asks once whether to turn Remote Control on. A session runs on the devbox, so the devbox stays awake while it runs. To keep a session off, set `"remoteControlAtStartup": false` in that file.

## Letting the app in

In Rex, add a host with the line the end of `devbox up` and `devbox ssh status` show. Rex's **Add Host** has one field, **Server Address**, and the line is what it takes, `ssh://` included (without it Rex speaks its own protocol to the port and fails):

```
  In the Rex app, add a host for each line: paste it as the Server Address. A host Rex has already needs nothing.
    The devbox              ssh://dev@devbox.example.com:22
```

On the server, `devbox pair` asks what the phone should reach and shows a QR code. Point the phone's **Camera** app at it (or open the link under it in the phone's browser), paste the key Rex gives with *Copy Public Key*, and send. The link works once, for ten minutes; the page then shows each server's line to add, with a copy button ([rex.md](rex.md)).

Rex has a QR pairing of its own, *Pair via QR Code*, which talks to a Rex server at the address in the code. devbox's code is not for it: it is a web link, and Rex's scanner answers that what is there "isn't Rex".

## The server's own shell

The same app can open a terminal on the server itself, not the devbox, for looking after the server from your phone. It is off until you turn it on:

```
devbox up --host-shell --host-shell-key 'ssh-ed25519 AAAA… rex@phone'
```

At a terminal, without `--host-shell-key`, `up` asks for the key, and says what to add in Rex to get it. Only the keys you give here may reach the server: a key that is let into the devbox is not, and none of these reaches the devbox. `up` installs Rex's server for your user on the server, from Rex's package repository as the devbox gets it. The terminal is your user on the server, the one who ran `devbox up` (`--host-user <name>` for another, never root); `sudo` there still asks your password.

In the Rex app, add a second host:

1. **Add Host**, with the line the end of `devbox up` shows while the server's own shell is on (and `devbox ssh status` at any time), pasted as the **Server Address**:

   ```
       The server itself   ssh://host@devbox.example.com:22
   ```
2. Rex shows the key it uses for it: *Copy Public Key*, and paste it when `devbox up --host-shell` asks, or put it in single quotes after `devbox ssh keys --host add`. The app's key for your devbox can be the same one; it still has to be added here.
3. Connect. Your sessions there live in Rex's server on the server and outlast the app, as on the devbox.

Opening it never wakes the devbox, and what you do there does not keep the devbox awake. Port forwards are refused. `devbox ssh keys --host` lists the keys that may use it, `… --host remove <name>` takes one away and closes its open sessions. `devbox status` shows whether it is on and for which keys, and `devbox doctor` checks the server's sshd, the gateway's key and Rex's server.

To turn it off, `devbox up --no-host-shell`: the gateway's key leaves your `~/.ssh/authorized_keys`, which is then exactly as it was before. It asks whether to stop Rex's server too; Enter keeps it. `devbox down` turns it off the same way. What it means for security is in [security.md](security.md).

## In the Rex app

`devbox up` installs Rex in the devbox from its own package repository and starts your personal Rex server (`rex server install`), so your sessions live on the devbox and outlast the app. It also puts devbox's actions in `~/.config/rex/devbox.lua`, loaded from `~/.config/rex/init.lua`. In the app's command palette:

| Action | What it does |
|---|---|
| **New agent in repository…** | Pick one of your repositories, then `claude`, `codex` or `opencode`: a new window opens in that repository and starts the agent. When the agent ends, the shell is still there. |
| **Sync now** | `devbox sync` in a new window ([sync.md](sync.md)). |
| **What keeps devbox awake…** | Pick one of the programs that keep the devbox awake, then stop it or keep it without alerts ([sleep-and-wake.md](sleep-and-wake.md)). |
| **Devbox status** | `devbox status` in a new window: the versions of Rex and code-server, the last sync, the last maintenance, and what keeps the devbox awake. |

Your own Rex Lua (actions, key bindings) goes in your dotfiles, named in `devbox.toml` (`[rex] actions = "rex/actions.lua"`); it is linked to `~/.config/rex/dotfiles.lua` and loaded after devbox's ([dotfiles.md](dotfiles.md)).

## What an agent has to work with

`devbox up` sets the devbox up so that an agent you start from your phone can finish with a pull request:

| | |
|---|---|
| Agents | `claude`, `codex`, `opencode` (fewer with `--no-agents`). Each signs in once, in the devbox: `claude auth login` shows a link to open on any device |
| GitHub | `gh`, from GitHub's own package repository, and `git` over HTTPS, signed in with the server's token. The token needs the scopes `repo`, `workflow` and `read:org`; on a terminal `devbox up` asks for a new one when it lacks them or has expired. Without an SSH key in the devbox, `git@github.com:` addresses go over HTTPS too |
| Commits | the author from your dotfiles' git config, else your GitHub name and `noreply` address |
| Docker | with Compose and Buildx, without `sudo`. One that is there is kept; Ubuntu's own Docker gets whichever of Compose and Buildx it lacks |
| Eyes | [`playwright-cli`](https://playwright.dev/docs/getting-started-cli) with Chromium and WebKit, and its skill for the agents: they open a page, click through it and look at screenshots of it. A repository's own `npx playwright install` needs no root |
| iOS | on a Mac you connect: build, simulator, screenshots ([mac.md](mac.md)) |
| Tools | compilers, Node, Python, search, database clients: [`packages.txt`](../crates/devbox-core/vm/packages.txt). Other toolchains come from your dotfiles ([dotfiles.md](dotfiles.md)) |

`devbox doctor` checks the sign-ins, the author, Docker and the browser, with the fix for each.

## While the devbox wakes

Opening the Rex app while the devbox sleeps does not wake it: the app reconnects by itself whenever it comes to the front, and that would wake the devbox each time. It shows *Reconnecting* until the devbox wakes (open the editor, or press Enter in a terminal on it), and gets back in by itself when the devbox is up. No wake is pushed to your phone; a wake that fails is said on the editor's page and in the terminal ([sleep-and-wake.md](sleep-and-wake.md)).

## Alerts

`devbox-alerts.service`, a user service in the devbox, follows what Rex reports (`rex events --all --json`) and pushes to your phone:

| When | Title | Priority |
|---|---|---|
| A program asks a question or for permission (Claude Code reports this by itself) | "Claude Code needs you" and what it asks | high |
| A program that worked for at least `alerts.min_work` (60 s) finishes or fails | "Claude Code finished" / "… failed" | default |
| A program in a terminal asks for a notification (OSC 9, 99, 777) | its own title and text | default |

Each push says which session (its label) and which directory. The same program is pushed about at most once per `alerts.cooldown` (2 minutes); both are set in your dotfiles' `[alerts]`. A push that fails is written to the service's log (`journalctl --user -u devbox-alerts`) and stops nothing. The service runs whenever the devbox does, and the devbox does not sleep while an agent runs ([sleep-and-wake.md](sleep-and-wake.md)), so an alert is never missed for sleeping.

The gateway sends two more from the server, about the devbox itself ([sleep-and-wake.md](sleep-and-wake.md)). A tap opens the page with the programs and their **Stop** buttons:

| When | Title | Priority |
|---|---|---|
| Programs without an agent at work have kept the devbox awake for `alerts.awake` (2 h), again after `alerts.awake_again` (6 h) | "devbox is still awake: 2 programs are running", and which | default |
| The devbox has not said for 15 minutes whether anything runs | "devbox can't tell if anything is running" | high |

And one about SSH: when the gateway bans an address that could be yours (a key that is let in came from it, or it is on your home network or your tailnet), "SSH: banned …", with the command that lets it in again. Scanners on the internet are banned several times a day; those are not pushed: `devbox status` counts them ("12 addresses banned in 24 h, none of them ever yours").

Every push has a title and a text: a push that would have neither is not sent, and the log says what tried.

The service reads `~/.config/devbox/ntfy.toml` (mode 0600), which `devbox up` copies into the devbox when it brings one:

```toml
version = 1
url = "https://ntfy.sh"                        # or your own server
topic = "devbox-…"                             # on a public server, the topic is the only secret: make it unguessable
token = "tk_…"                                 # optional, for a server that wants one
```

`devbox up` makes it the first time, on ntfy.sh with a new unguessable topic unless `--ntfy-url`, `--ntfy-topic` or `--ntfy-token-file` say otherwise, and keeps it as `/etc/devbox/ntfy.toml` on the server. On the server, `devbox ntfy` shows how to subscribe in the ntfy app, `devbox ntfy test` sends a test push, and `devbox ntfy rotate` makes a new topic (when the old one got out) and puts it in the devbox. Without the file the service does not start. In the devbox, `devbox alerts test` sends a test push.
