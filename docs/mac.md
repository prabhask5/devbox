# A Mac for your agents

The devbox runs Linux, and Apple's iOS Simulator runs only on a Mac. Connect a Mac, and agents on the devbox build there, run the app in a simulator, tap through it and look at it. While none is connected, a session of DevRex's uses a Mac of GitHub's that it has to itself, for as long as the month's free minutes last (a private repository's count ten times). When GitHub has none free, you are asked after ten minutes whether to go on waiting ([devrex.md](devrex.md#where-heavy-work-runs)).

## Connecting it

In DevRex, *Settings, Your Mac, Connect a computer* has a line to paste into a terminal on the Mac. It asks whether your agents may use the Mac; with a yes it is connected from now on, whenever both are awake. *Agents may use it* on the same page closes the way and opens it again.

By hand, on a Mac that has `ssh devbox` already ([ssh.md](ssh.md)):

```bash
bash <(ssh devbox mac bridge)            # until Ctrl-C
bash <(ssh devbox mac bridge) install    # from now on
```

To disconnect it and remove everything it made:

```bash
bash <(ssh devbox mac bridge) uninstall
```

The first time it says what it gives away and asks. It then installs [AXe](https://github.com/cameroncooke/AXe) with Homebrew, if the Mac has that: it taps and reads the Simulator's screen, which Apple's own tools cannot. Remote Login can stay off, and the Mac can be on any network: it calls the devbox, not the other way round. A devbox that sleeps is left asleep; the Mac connects again when it is awake (it asks the health page at `dev.<domain>`; `DEVBOX_HEALTH=<url>` if yours is elsewhere).

## What agents do with it

| In the devbox | |
|---|---|
| `mac status` | which Mac is connected, its Xcode, what is on it |
| `mac run <command…>` | copies the repository there as it is, uncommitted work included, and runs the command in the copy. What git ignores stays in the devbox, so secrets in ignored files do not go over; what was built stays there, so the next build is quick |
| `mac sim [type]` | makes and boots one simulator, named `devbox`. Yours are not touched |
| `mac look <file.png>`, `mac record <file.mp4> [seconds]` | a screenshot of it, or a recording, for the agent to look at |
| `mac ui` | every element on its screen, with its label and where it is |
| `mac tap`, `mac swipe`, `mac type` | uses the app as a person would |
| `mac get <path> [to]` | brings a file back |
| `mac clean` | deletes the simulator and the copy with all it built |

## What it means for the Mac

Agents get a shell as the user who ran it, and can do what that user can: building an app runs its code, so it cannot be narrowed to Xcode. **To keep your files out of reach, run the bridge in a macOS account made for it.** What is closed:

- The SSH server it starts is your user's, listens on `127.0.0.1` only, and lets in one key, the devbox's. Passwords are off, and so is port forwarding.
- The devbox pins the Mac's host key.
- Stopping the bridge ends the connection, the server and what came through it. Everything it keeps is in `~/.devbox-mac`.
