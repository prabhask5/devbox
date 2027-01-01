# DevRex

DevRex is the app you use your devbox through: agent sessions with a chat and a live terminal, plain terminals, artifacts you write together with agents, and what the devbox is doing. It is a website at `dev.<domain>`, and the same website installed on your phone. `devbox up` sets it up; there is nothing else to install.

`https://dev.<domain>/demo` is DevRex with invented work, for anyone to look at. A dot at the right edge is all there is of the demo beside the app: it opens a sign with its **Journeys** and **Exit**. It plays **journeys**: stories that go through every page, message and movement, each a few minutes long. A bar says what happens and has the keys of a music player; touch the page and it stands still. *Collapse* folds the bar into the dot, and *Stop* leaves you where the journey was, to press everything yourself. The demo lasts until you press **Exit** or close the tab, and *Settings, Demo mode* opens it too.

## Getting in

1. On the server, `devbox passcode` shows a link, and its QR code. The end of the first `devbox up` does the same.
2. Open it on your computer or your phone and choose a **passcode** of 6 to 12 digits. The link works once, for ten minutes.

From then on the passcode signs you in, at `dev.<domain>` and at `code.<domain>` alike. The last digit sends it. A device stays signed in for 30 days after you last used it.

- **Another device**: open `dev.<domain>` on it and type the passcode. *Settings, Devices, Add a device* shows a code that does it without.
- **A passkey** (Face ID, Touch ID, a security key) is offered once and never needed. *Settings, Passcode* has them all.
- **Wrong passcodes**: after five in a row none is looked at for 30 seconds, then for twice as long each time, an hour at most. Devices that are signed in, and passkeys, go on.
- **Forgotten**: `devbox passcode` on the server again, and choose another.
- **The lock**: *Settings, Lock* makes one device ask for the passcode when you come back to it, at once or after 1 minute, 5 minutes or an hour. It opens with no signal too.

### On your phone

Open `dev.<domain>` in Safari, then *Share*, **Add to Home Screen**. It opens like an app, keeps what it last showed for when there is no signal, and can notify you: *Settings, Notifications* asks for the permission. On Android, Chrome's *Install app* does the same.

### From an app or a script

*Settings, API tokens* makes a token, which opens everything DevRex shows to whatever sends it. It is shown once, does not run out, and *Stop it* cuts it off at once. What there is to ask for is at `dev.<domain>/api/v1/openapi.json`; [iphone-app.md](iphone-app.md) says how an app uses it.

## While it sleeps

Opening DevRex never wakes the devbox. It shows how things stood, and since when; settings go on working. **Power up** wakes it, with the phases of the wake and how long each takes. A minute before it falls asleep every page says so and counts down; any key, click or tap keeps it awake for five minutes more ([sleep-and-wake.md](sleep-and-wake.md)).

## Sessions

**New** starts one: Claude Code, Codex or OpenCode, or a terminal. Say what you want, pick the repository, a new branch or one that is there, the model and its effort, and press start.

- **Each agent works alone.** It gets its own copy of the repository on its own branch, its own `localhost` with every port free, its own Docker names, its own scratch space. Two sessions in one repository never meet.
- **Chat and Terminal** are two views of the same session: the agent's own program runs in the terminal, and what you type in one shows in the other. Steps open to their output or their changes, and a subagent to all it said. Attach pictures, name files and artifacts with `@`, and use the agent's own commands with `/`.
- **When it needs you** it is at the top of your dashboard with a card to answer, and on your phone as a notification.
- **What it built, in pictures**: *Screens* has every screen it changed, on a phone and a computer, by day and by night, beside how it was before. Click a spot, write, and press Send: the comments go to the agent as one message.
- **Changes** has what it changed in the repository, line by line.
- **Closing** a session removes its copy, its branch on the devbox, its servers, its containers and its files. The sheet counts what is not on GitHub yet, which is then gone. *History* keeps the transcript for seven days, and *Resume* goes on from it; a summary stays for good.

A **terminal** is a plain shell in `~/code`, without a copy of its own.

**On a schedule**: *When* in New session starts one at a set time, once, daily, on weekdays or weekly. It wakes the devbox, and the devbox sleeps again after it. *Scheduled* in Sessions lists them, with *Run now*. Agents make one with `devbox schedule`.

## Artifacts

Plans, designs, notes. Ask an agent for a plan ("make a plan for…", or **Plan** in the message box) and it writes an artifact, which opens beside the chat. You both write in it at once. Mark a passage or click a picture to comment; **Send** gives all your comments to an agent, which changes the artifact and answers each. *Build it* starts the work.

An artifact is a Markdown file in `~/artifacts` on the devbox, with every version of it. They are backed up by themselves to a private repository of yours on GitHub, named in *Settings, Repositories*.

## Notifications

| Kind | When |
|---|---|
| **Needs you** | an agent asks something, finished or stopped while you were away |
| **Sleep and wake** | the devbox goes to sleep in a minute, or was put to sleep; or something other than the device in your hand woke it, with what it was and how long it took |
| **System** | the devbox is nearly full, or was kept awake for hours by a program; an agent hit a usage limit; an update failed; a device signed in |

*Settings, Notifications, On this device* turns all of them on or off for the device in your hand, and *Send a test* sends one there at once. Each kind comes at once, batched every 30 minutes, or not at all, at every hour. Nothing is sent about what is in front of you on a screen.

**An iPhone app of DevRex** gets the same ones while it is closed, by the same settings, with nothing to set up on the server: they go through the standards dashboard the app was installed from. They are sealed for your phone, as a browser's are, so neither it nor Apple can read them. Only what stands on the Lock Screen while an agent works, the session's name and what it does, is readable on the way: iOS draws that without asking the app.

**A tap on "devbox is going to sleep" keeps it awake**, as the notification says, until its memory begins to be saved. Later the tap only shows how it stands, and never wakes it. The device you press *Put to sleep* or *Wake* on is told nothing of its own press; your others are. Of several sleeps and wakes only the last one stays on the Lock Screen.

## Settings

| | |
|---|---|
| **Passcode**, **Lock** | change the passcode, passkeys, when this device asks for it |
| **Devices** | who is signed in, with *Sign out*; adding one |
| **API tokens** | for an app or a script |
| **Agents** | signs each agent in, without a terminal; the model and the effort its new sessions start with, from the models it has |
| **Connections** | MCP servers for all three agents, added by their address and signed in to on their own page. Agents use them and never see their keys |
| **Repositories** | each with its last sync, *Sync now*, and where artifacts are backed up |
| **Terminal keys** | the eight keys above the phone's keyboard |
| **devbox** | its size, when it sleeps, its version |
| **Demo mode** | opens the demo in this tab; in the demo, its sign |

## Where heavy work runs

The devbox's memory is for agents. A whole build, a test suite, an app with its databases or an emulator goes to a machine of GitHub's that the session has to itself, Linux or a Mac. The step in the chat says **GitHub** or **Mac**, and the session's **Machine** box shows the machine while it is there: ten minutes after its last command, at the latest.

It is the command `standards machine` of [standards](https://github.com/prabhask5/standards/blob/main/docs/machines.md), so it is there in a repository of that standard, on a devbox whose dotfiles have its [kit](dotfiles.md). Without either, the work runs on the devbox, one heavy thing at a time. Files that git ignores stay on the devbox, so secrets in them do not travel. Nothing is ever paid for: public repositories cost nothing, and private ones stop at the month's free minutes.

**When GitHub has no machine free**, nothing heavy runs on the devbox without your word:

- The step says **waits for GitHub**, and after 10 minutes you are asked, in the chat and with a notification: *Keep waiting*, *Run it on devbox*, or *Skip it, let CI run it*. It goes on trying meanwhile, and a machine that comes takes the question away.
- Don't answer, and it goes on trying. The devbox stays awake for it.
- *Keep waiting* asks no more about that command. Its step then has a button, **Run on devbox**.
- *Run it on devbox* counts for the rest of that session: its next heavy work tries GitHub for 3 minutes, then runs on the devbox.
- For a Mac there is no devbox to choose: keep waiting, or skip it.
- When a private repository's free minutes are used up, waiting can't help: you are asked at once, and once for each session.

## What an agent has to work with

| | |
|---|---|
| Agents | `claude`, `codex`, `opencode` (fewer with `--no-agents`). Each signs in once, in *Settings, Agents* |
| GitHub | `gh`, from GitHub's own package repository, and `git` over HTTPS, signed in with the server's token. The token needs the scopes `repo`, `workflow` and `read:org`; on a terminal `devbox up` asks for a new one when it lacks them or has expired. Without an SSH key in the devbox, `git@github.com:` addresses go over HTTPS too |
| Commits | the author from your dotfiles' git config, else your GitHub name and `noreply` address |
| Docker | with Compose and Buildx, without `sudo`. One that is there is kept; Ubuntu's own Docker gets whichever of Compose and Buildx it lacks |
| Eyes | [`playwright-cli`](https://playwright.dev/docs/getting-started-cli) with Chromium and WebKit, and `qa shots`: they open a page, click through it and look at pictures of it. A repository's own `npx playwright install` needs no root |
| Phones | an Android emulator on a machine of GitHub's, and the iOS Simulator on one of GitHub's Macs: build, tap, type, record ([below](#iphone-apps)) |
| Words for you | `devbox ask`, `devbox show`, `devbox artifact`, `devbox schedule` |
| Tools | compilers, Node, Python, search, database clients: [`packages.txt`](../crates/devbox-core/vm/packages.txt). Other toolchains come from your dotfiles ([dotfiles.md](dotfiles.md)) |

They are told to check their own work and never to ask you to: a test first, then using what they built, then looking at it. `devbox doctor` checks the sign-ins, the author, Docker and the browser, with the fix for each.

## iPhone apps

Apple's iOS Simulator runs only on a Mac. **Your own** can be one for your agents: connect it once in your standards dashboard, under *Settings → Your Mac* ([what may be done there, and what never](https://github.com/prabhask5/standards/blob/main/docs/mac.md)). A session then has an iPhone on it in seconds, for web apps and for apps of the shared kit, with `standards machine run mymac -- iphone …`. DevRex has no part in it: nothing on your Mac reaches the devbox, and it works the same for sessions elsewhere.

Without it, and for whatever is not on that Mac's list, a session gets one of GitHub's to itself, for as long as the month's free minutes last (a private repository's count ten times). In the session, `mac` builds there and uses the app as a person would:

| | |
|---|---|
| `mac run <command…>` | copies the repository there as it is, uncommitted work included, and runs the command in the copy. What git ignores stays in the devbox, so secrets in ignored files do not go over |
| `mac sim [type]` | makes and boots one simulator, named `devbox` |
| `mac look <file.png>`, `mac record <file.mp4> [seconds]` | a screenshot of it, or a recording, for the agent to look at |
| `mac ui` | every element on its screen, with its label and where it is |
| `mac tap`, `mac swipe`, `mac type` | uses the app |
| `mac get <path> [to]` | brings a file back |

It taps and reads the screen with [AXe](https://github.com/cameroncooke/AXe), which Apple's own tools cannot do.

## Behind Cloudflare Access

A sign-in in front of `dev.<domain>` is fine, and is one more lock. Leave two paths open, each as an application of its own with a policy whose action is **Bypass** for **Everyone**:

- `dev.<domain>/api`, which has a sign-in of its own and which the health check, apps and scripts call;
- `dev.<domain>/demo`, if anyone should see the demo.

`code.<domain>` needs nothing open.
