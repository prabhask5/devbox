# Rex, from a phone and from a Mac

One command on the server lets a device in, and you enter one thing in Rex: the server entry. This page is the whole flow, for a phone or tablet and for a Mac.

```
sudo devbox pair [--to devbox|server|both] [--device phone|computer] [--name <name>]
```

`moi devbox pair` is the same command. `devbox ssh keys pair` is another name for it.

## What it asks

1. **What should this device reach?** `devbox` is your user in the VM, where your code and agents are. `server` is a shell on the server itself, as your user there ([phone.md](phone.md#the-servers-own-shell)). `both` is the default. If the server's shell is off, `pair` asks whether to turn it on, and then runs `devbox up --host-shell`, which shows what it changes and asks before it does.
2. **Which device?** `phone` (a phone or tablet with Rex) or `computer` (Rex on a Mac, Terminal, VS Code).

Without a terminal, and without `--to` and `--device`, it pairs a phone with the devbox, and with the server too when the server's shell is on.

Then it:

- lets the key in everywhere you chose, in one step;
- tests each entry the way Rex will reach it: through the gateway, as that user, with that key. It prints, for example, `✓ Rex can reach: the devbox (dev@), this server (host@)`;
- waits up to five minutes for the device's first login, and says when it arrived.

## From a phone or tablet

1. On the server: `sudo devbox pair`, then answer `phone`. It shows a QR code.
2. Scan it with the phone's camera. The page that opens works once, for ten minutes.
3. In Rex: **Settings** → **Keys** → the key → **Copy Public Key**.
4. Paste it on the page and tap **Send**.
5. The page then shows each server to add in Rex, with a **Copy** button for each value:

   | | Host | Port | User |
   |---|---|---|---|
   | The devbox | `devbox.<domain>` | 22 | your user in the VM |
   | This server | `devbox.<domain>` | 22 | `host` |

   In Rex, add a server with those values and the key from step 3. The command on the server prints the same values.

Rex has no link that adds a server, so the entry is typed (or pasted, value by value).

## From a Mac

1. On the server: `sudo devbox pair`, then answer `computer`. It prints one block.
2. Paste the block into Terminal on the Mac. It:
   - takes the Mac's key from its SSH agent (`ssh-add -L`; the ed25519 one first). If the agent has none, it uses `~/.ssh/id_ed25519.pub`, and makes that key if there is none;
   - sends the key over the one-time link, so nothing is copied back by hand;
   - pins the gateway's host key in `~/.ssh/known_hosts_devbox`;
   - writes `Host devbox` (your VM user) and `Host devbox-host` (user `host`) at the top of `~/.ssh/config`, between `# >>> devbox pair` and `# <<< devbox pair`, with that key only (`IdentitiesOnly yes`). The file is copied to `~/.ssh/config.before-devbox` before devbox first changes it;
   - logs in once with each (`ssh devbox true`, `ssh devbox-host true`), which is the first login the server waits for;
   - ends with what to type into Rex.
3. In Rex on the Mac, with **SSH agent: System**, add a server for each line the block printed: Host, Port, User. Nothing else: Rex uses the agent's key, which is now let in.

`ssh devbox` and `ssh devbox-host` work in Terminal and in VS Code's Remote-SSH too.

To undo on the Mac, delete the block between the two `# … devbox pair` lines in `~/.ssh/config`, and `~/.ssh/known_hosts_devbox`.

## When a key is refused

The gateway tells the client why, in one line before it closes the connection. OpenSSH shows it, and so does Rex if it shows banners:

```
This key may not reach host@devbox.<domain> (not a key of the host shell). On the server: devbox pair
```

The reason is the one the gateway's log has: `not a key of the VM`, `not a key of the host shell`, `the host shell is off`, or `not the devbox user`.

A key the gateway does not know is never held against your address: clients offer every key of their agent, one after another, and Rex retries by itself. What gets an address banned for 15 minutes is what your devices never do ([ssh.md](ssh.md#how-it-works-and-what-it-means-for-security)). Your home's own address, where `devbox.<domain>` points, is never banned, and neither is an address a key logged in from in the last day.

If an address is banned anyway, `sudo devbox status` and `sudo devbox doctor` show it, with when the ban ends and why, and say if it is your home's address. The ban also comes to your phone through ntfy, once a day for each address. To lift it:

```
sudo devbox ssh unban 203.0.113.7
```

## Seeing who may go where

```
sudo devbox ssh keys                       every key, with where it may go (devbox, server, both) and when it was last used
sudo devbox ssh keys remove <name>         asks which to take it away from, when it may go to both
sudo devbox ssh keys remove <name> --from server
sudo devbox doctor                         a line per key: where it may go, and whether the gateway takes it there (asked as a device asks before it signs: a login needs the device); it fails when the device offered the key and never signed with it since it last logged in
```

## What was checked, and against what

The Rex labels on this page (**Settings** → **Keys** → the key → **Copy Public Key**, **SSH agent: System**) are as the owner reported them from Rex for iOS and macOS on 2026-12-11; they were not checked again on the apps for this page. Whether Rex shows an SSH banner was not checked. Rex opening `ssh://` links was not checked, and its documentation names no link that adds a server, so the page shows the values with copy buttons instead.
