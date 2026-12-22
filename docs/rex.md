# Rex, from a phone and from a Mac

One command on the server lets a device in, and you enter one thing in Rex: the server entry. This page is the whole flow, for a phone or tablet and for a Mac.

```
devbox pair [--to devbox|server|both] [--device phone|computer] [--name <name>]
```

`moi devbox pair` is the same command. `devbox ssh keys pair` is another name for it.

## What it asks

1. **What should this device reach?** `devbox` is your user in the devbox, where your code and agents are. `server` is a shell on the server itself, as your user there ([phone.md](phone.md#the-servers-own-shell)). `both` is the default. If the server's own shell is off, `pair` asks whether to turn it on, and then runs `devbox up --host-shell`, which shows what it changes and asks before it does.
2. **Which device?** `phone` (a phone or tablet with Rex) or `computer` (Rex on a Mac, Terminal, VS Code).

Without a terminal, and without `--to` and `--device`, it pairs a phone with the devbox, and with the server too when the server's own shell is on.

Then it:

- lets the key in everywhere you chose, in one step;
- tests each entry the way Rex will reach it: through the gateway, as that user, with that key. It prints, for example, `✓ Rex can reach: the devbox (dev@), this server (host@)`;
- waits up to five minutes for the device's first login, and says when it arrived.

## From a phone or tablet

1. On the server: `devbox pair`, then answer `phone`. It shows a QR code.
2. Open the phone's **Camera** app and point it at the code (or open the link under the code in the phone's browser). The page that opens works once, for ten minutes. Not Rex's *Pair via QR Code*: see below.
3. In Rex: **Settings** → **Keys** → the key → **Copy Public Key**.
4. Paste it on the page and tap **Send**.
5. The page then shows one line for each server to add in Rex, with a **Copy** button:

   | | Server Address |
   |---|---|
   | The devbox | `ssh://<your user in the devbox>@devbox.<domain>:22` |
   | This server | `ssh://host@devbox.<domain>:22` |

   In Rex, **Add Host**, paste the line as the **Server Address**, and use the key from step 3. The `ssh://` belongs to it: without it Rex speaks its own protocol to the port and fails. A host Rex has already needs nothing added. The command on the server prints the same lines.

Rex has a QR pairing of its own, *Pair via QR Code*, which talks to a Rex server at the address in the code. devbox's code is not for it: it is a web link, and Rex's scanner answers that what is there "isn't Rex".

## From a Mac

1. On the server: `devbox pair`, then answer `computer`. It prints one block.
2. Paste the block into Terminal on the Mac. It:
   - takes the Mac's key from its SSH agent (`ssh-add -L`; the ed25519 one first), and uses its own file (`~/.ssh/id_ed25519` or another `~/.ssh/id_*` with the same public half) so that it still works when the agent has forgotten the key. If the agent has none, it uses `~/.ssh/id_ed25519`, and makes that key if there is none. A key that lives only in the agent (1Password, Secretive, a hardware key) has no file: the block says the Mac logs in only while that agent holds it;
   - on a Mac, for a key with its file: adds `UseKeychain yes` and `AddKeysToAgent yes` to devbox's entries and, as the file's first line, `IgnoreUnknown UseKeychain` between `# >>> devbox keychain` and `# <<< devbox keychain` (an ssh that is not Apple's, such as Homebrew's, does not know `UseKeychain`, and would refuse the whole file for every server without it), puts the key in the Keychain once with Apple's `/usr/bin/ssh-add --apple-use-keychain` (Homebrew's ssh-add has no such option), and installs a login item (`~/Library/LaunchAgents/io.devbox.ssh-add.plist`) that runs `/usr/bin/ssh-add --apple-load-keychain` at every login, so Rex (SSH agent: System) finds the key after a restart;
   - sends the key over the one-time link, so nothing is copied back by hand. Only the devbox's own answer counts as sent: when a sign-in in front of your editor's host answers in its place (Cloudflare Access), the block says so and stops. Leave the path `__devbox/pair` open there: in Cloudflare Zero Trust, Access, Applications, add a self-hosted application for `code.<domain>` with the path `__devbox/pair` and a policy with the action Bypass for Everyone. The link is the secret: it works once, for ten minutes, and takes only a public key;
   - pins the gateway's host key in `~/.ssh/known_hosts_devbox`;
   - writes `Host devbox` (your user in the devbox) and `Host devbox-host` (user `host`) at the top of `~/.ssh/config`, between `# >>> devbox pair` and `# <<< devbox pair`, with that key only (`IdentitiesOnly yes`). The file is copied to `~/.ssh/config.before-devbox` before devbox first changes it. Then it asks the Mac's own ssh whether it still reads the file (`ssh -G` for each entry and for a server none of them is for): if not, the file is put back as it was, the block says what ssh said, and stops;
   - logs in once with each (`devbox`, `devbox-host`), which is the first login the server waits for. It never waits for a sleeping devbox, and does not wake it: the gateway's word that it sleeps says that the key is let in, and the block then ends with ``Done. The devbox is asleep: `ssh devbox` wakes it.``;
   - ends with the lines to paste into Rex. When a login fails because the agent has no key for it, it says so.

   `devbox pair` prints a second block that undoes it on that computer, a line for each change: devbox's entries and its `IgnoreUnknown UseKeychain` line in `~/.ssh/config`, `~/.ssh/known_hosts_devbox`, the public-only copy of an agent's key, the login item and the key's place in the Keychain.
3. In Rex on the Mac, with **SSH agent: System**, add a host for each line the block printed, pasted as its **Server Address**. Nothing else: Rex uses the agent's key, which is now let in.

`ssh devbox` and `ssh devbox-host` work in Terminal and in VS Code's Remote-SSH too.

To undo on the Mac, paste the second block `devbox pair` printed.

## When a key is refused

The gateway tells the client why, in one line before it closes the connection. OpenSSH shows it, and so does Rex if it shows banners:

```
This key may not reach host@devbox.<domain> (not a key of the server's own shell). On the server: devbox pair
```

The reason is the one the gateway's log has: `not a key of the devbox`, `not a key of the server's own shell`, `the server's own shell is off`, or `not the devbox user`.

A key the gateway does not know is never held against your address: clients offer every key of their agent, one after another, and Rex retries by itself. What gets an address banned for 15 minutes is what your devices never do ([ssh.md](ssh.md#how-it-works-and-what-it-means-for-security)). Your home's own address, where `devbox.<domain>` points, is never banned, and neither is an address a key logged in from in the last day.

If an address is banned anyway, `devbox status` and `devbox doctor` show it, with when the ban ends and why, and say if it is your home's address. The ban also comes to your phone through ntfy, once a day for each address. To lift it:

```
devbox ssh unban 203.0.113.7
```

## Seeing who may go where

```
devbox ssh keys                       every key, with where it may go (devbox, server, both) and when it was last used
devbox ssh keys remove <name>         asks which to take it away from, when it may go to both
devbox ssh keys remove <name> --from server
devbox doctor                         a line per key: where it may go, and whether the gateway takes it there (asked as a device asks before it signs: a login needs the device); it fails when the device offered the key and never signed with it since it last logged in
```

## What was checked, and against what

The Rex labels on this page (**Settings** → **Keys** → the key → **Copy Public Key**, **SSH agent: System**) are those of Rex for iOS and macOS; they were not checked on the apps for this page. Whether Rex shows an SSH banner was not checked. Rex's **Add Host** takes `ssh://user@host:port` in its one field, **Server Address**. Rex opening `ssh://` links was not checked, so the page shows each line with a copy button instead of a link.
