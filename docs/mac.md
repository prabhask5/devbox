# A Mac for your agents

The devbox runs Linux, and Apple's iOS Simulator runs only on a Mac. Connect a Mac, and agents on the devbox build there, run the app in a simulator and look at it. Any Mac with Xcode that has `ssh devbox` ([ssh.md](ssh.md)) will do, yours or somebody else's.

## Connecting it

In a terminal on the Mac:

```bash
bash <(ssh devbox mac bridge)
```

That connects it until Ctrl-C. To connect it from now on, whenever both are awake:

```bash
bash <(ssh devbox mac bridge) install
```

To disconnect it and remove everything it made:

```bash
bash <(ssh devbox mac bridge) uninstall
```

The first time it says what it gives away and asks. Remote Login can stay off, and the Mac can be on any network: it calls the devbox, not the other way round. A devbox that sleeps is left asleep; the Mac connects again when it is awake (it asks the health page at `code.<domain>`; `DEVBOX_HEALTH=<url>` if yours is elsewhere).

## What agents do with it

| In the devbox | |
|---|---|
| `mac status` | which Mac is connected, its Xcode, what is on it |
| `mac run <command…>` | copies the repository there as it is, uncommitted work included, and runs the command in the copy. What git ignores stays in the devbox, so secrets in ignored files do not go over; what was built stays there, so the next build is quick |
| `mac sim [type]` | makes and boots one simulator, named `devbox`. Yours are not touched |
| `mac look <file.png>` | a screenshot of it, for the agent to look at |
| `mac get <path> [to]` | brings a file back |
| `mac clean` | deletes the simulator and the copy with all it built |

## What it means for the Mac

Agents get a shell as the user who ran it, and can do what that user can: building an app runs its code, so it cannot be narrowed to Xcode. **To keep your files out of reach, run the bridge in a macOS account made for it.** What is closed:

- The SSH server it starts is your user's, listens on `127.0.0.1` only, and lets in one key, the devbox's. Passwords are off, and so is port forwarding.
- The devbox pins the Mac's host key.
- Stopping the bridge ends the connection, the server and what came through it. Everything it keeps is in `~/.devbox-mac`.
