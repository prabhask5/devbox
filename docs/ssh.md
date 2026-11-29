# SSH from anywhere

`ssh devbox` works from any computer, through the same public path as the editor and the agents app, and it wakes a sleeping devbox with the progress shown in your terminal. No VPN, no open port, no tunnel client.

```
ssh devbox ─► devbox-ssh (ProxyCommand) ══ wss://devbox.example.com ══► Traefik ─► gateway's SSH server ─► VM's sshd
on the server itself ─► 127.0.0.1:2222 ───────────────────────────────────────────► the same SSH server
```

- **On the server** there is nothing to do beyond `devbox up`.
- **On each computer** (macOS or Linux), one command, once:

  ```bash
  curl -fsSL https://devbox.example.com/setup | sh
  ```

  It asks for your agents app password, and ends by connecting. After that: `ssh devbox`, `scp`, `sftp`, `rsync`, `git` over SSH, `-L`/`-R`/`-D` forwards, agent forwarding and VS Code Remote-SSH, as with any server.

## What the setup command does to your computer

Each step changes nothing when it is already done, so running it again is safe.

1. **Client.** Downloads `devbox-ssh` (about 5 MB) for your system from your own devbox into `~/.local/bin`, and checks its SHA-256. It has no config and keeps no state.
2. **Key.** Uses `~/.ssh/id_ed25519`, or creates it with `ssh-keygen` (which asks you for a passphrase).
3. **Pairing.** Sends the public key and the computer's name to your devbox, with the app password. The password is asked for on the terminal; set `DEVBOX_APP_PASSWORD` for a computer without one.
4. **SSH config.** Makes sure `~/.ssh/config` starts with `Include ~/.ssh/config.d/*` (backing the file up first), and writes two files:

   ```
   # ~/.ssh/config.d/devbox
   Host devbox
     HostName devbox.example.com
     User dev
     ProxyCommand /Users/me/.local/bin/devbox-ssh proxy https://devbox.example.com
     HostKeyAlias devbox.example.com
     UserKnownHostsFile ~/.ssh/known_hosts.d/devbox
     StrictHostKeyChecking yes
     IdentityFile ~/.ssh/id_ed25519
     IdentitiesOnly yes
     ServerAliveInterval 30
     ServerAliveCountMax 4
     IgnoreUnknown UseKeychain
     UseKeychain yes
     AddKeysToAgent yes
   ```

   `~/.ssh/known_hosts.d/devbox` holds the gateway's host key, which came over HTTPS with the script, so you are never asked to trust an unknown key. A `Host devbox` block you already had is commented out, not deleted. Nothing else in your SSH config is touched.
5. **Test.** Runs `ssh devbox true`.

```bash
curl -fsSL https://devbox.example.com/setup | sh -s -- status   # the aliases it manages, and whether they connect
curl -fsSL https://devbox.example.com/setup | sh -s -- remove   # undo: its files go, your old block comes back
```

`remove` leaves the client and your key, and tells you how to revoke the key on the server.

## Waking

Connecting to a devbox that is awake shows nothing extra. Connecting to one that sleeps wakes it, and a terminal shows the wake:

```
devbox is asleep — waking it up (about 7s)

  ✓ VM           restored in 5.8s
  ✓ SSH          answers after 0.6s
    Repos        sync continues in the background

  Ready in 6.4s (restored).
```

A command without a terminal (`ssh devbox make`, `scp`, a forward) gets two lines on standard error, `devbox: waking the VM (about 7s)…` and `devbox: ready in 6.4s`, and nothing on standard output, so scripts and pipes are not disturbed. If the VM cannot be started, the command ends with status 255 and the reason.

Putting the devbox to sleep closes its SSH connections. What you type counts as activity, so a session in use keeps it awake; a shell that just sits there does not, and its processes are still there after the next wake.

## Keys

Only paired keys get in, and only as the VM's user. On the server:

```
devbox ssh keys                                   name, type, fingerprint, when paired, last used
devbox ssh keys add <file|key line> [--name N]    add a key without the setup command
devbox ssh keys remove <name|fingerprint>         revoke; its open connections close within 2 seconds
devbox ssh status                                 the SSH host, its route, the gateway's host key, the setup command
```

The keys you gave `devbox up` the first time (`--ssh-keys`, or your own `authorized_keys`) are paired from the start.

## How it works, and what it means for security

The gateway answers SSH itself. It is not a tunnel to the VM's sshd.

- **Nothing reaches or wakes the VM before the gateway has authenticated the connection.** Public-key authentication only; modern algorithms only (Ed25519 host key; key exchange with ML-KEM or Curve25519; ChaCha20-Poly1305 or AES-GCM); six attempts and 30 seconds to log in; connections that do not log in are limited per address. Every login and every refusal is in the gateway's log.
- Then the gateway opens **its own SSH connection to the VM**, with a key the VM accepts only from the gateway's address, and checks the VM's host key against the one `devbox up` recorded. Everything SSH does is relayed between the two connections.
- Your computer pins the **gateway's** host key. It lives in the gateway's state directory (`/var/lib/devbox/gateway/ssh/`) with the paired keys, so a rebuilt VM or a redeployed gateway does not change it. Keep that directory when you move the server.
- The gateway sees what goes through a session, because it terminates SSH. That adds no trust: it already controls the VM through Incus.
- **Pairing** asks for the agents app password, which already lets its holder start agents that run commands in the VM, so it grants nothing new. It has the same rate limits as signing in, and never wakes the VM.
- Paired keys are in `ssh/authorized_keys` there, in OpenSSH's format, one line per computer. Lines with options (`command=`, `from=`) are refused. If the file can be written by others, nobody gets in until it is `chmod 600`.

The SSH host (`devbox.<your-domain>`) serves only this: the SSH stream, a page that says what it is, the setup script, the client downloads with their checksums, and pairing.

## The transport

SSH travels as one byte stream inside a WebSocket: the client opens `wss://<host>/`, and every binary message carries the next bytes of the stream. The client pings every 20 seconds, so a proxy with an idle timeout (Cloudflare's is 100 seconds) does not cut a quiet session.

This is the same convention Cloudflare Tunnel uses for SSH. So:

- `devbox-ssh proxy https://<host>` also reaches any Cloudflare Tunnel SSH host name, without `cloudflared` on your computer.
- If your host name is behind Cloudflare Access, pass the service token: `devbox-ssh proxy https://<host> --header 'CF-Access-Client-Id: …' --header 'CF-Access-Client-Secret: …'`.
- If you keep a tunnel of your own, point it at the gateway's TCP port (`127.0.0.1:2222` on the server), which is the same SSH server.

`devbox-ssh` uses your system's certificate store and honours `HTTPS_PROXY` and `NO_PROXY`. Its errors are one line on standard error that says what to do, and it exits with 255, as `ssh` expects of a proxy command.

## The setup script on its own

The script the gateway serves at `/setup` is `devbox-ssh-setup.sh` with your devbox's values filled in. Every release attaches it with no values, for setting up an alias for any host that speaks the transport above:

```
sh devbox-ssh-setup.sh add --alias NAME --url https://HOST --user USER --host-key 'ssh-ed25519 AAAA…'
                           [--pair] [--client-base URL] [--header 'Name: value']... [--authorize-hint TEXT] [--yes]
sh devbox-ssh-setup.sh remove --alias NAME
sh devbox-ssh-setup.sh status [--alias NAME]
```

It needs only what a Mac or a Linux desktop has: `curl`, `ssh`, `ssh-keygen`, `gzip`, and `shasum` or `sha256sum`. The files it writes, listed above, are an interface other tools rely on and do not change between versions.
