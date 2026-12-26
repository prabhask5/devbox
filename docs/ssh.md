# SSH

The gateway answers SSH itself, on a TCP port of the server (`:2222`; `--ssh-port` for another), and relays every authenticated connection to the devbox's sshd. Plain OpenSSH is the client: nothing to install, in Terminal, in VS Code's Remote-SSH, for `scp` and for `git`.

The port is built to face the internet (see below), so your router may forward it.

## Letting a computer in

In DevRex, *Settings, Your Mac, Connect a computer* has one line to copy ([devrex.md](devrex.md)). Paste it into a terminal of the computer; it works once, for ten minutes, on macOS and Linux. It:

- makes a key for this alone, `~/.ssh/devbox_ed25519`, and sends its public half;
- writes the gateway's host key to `~/.ssh/known_hosts_devbox`, so that the first connection already checks it;
- puts `Host devbox` at the top of `~/.ssh/config`, between `# >>> devbox` and `# <<< devbox`, and leaves the rest as it is (the file from before is `~/.ssh/config.before-devbox`). If ssh cannot read the file with it, the file is put back;
- on a Mac, asks whether your agents may use it for iPhone apps ([mac.md](mac.md));
- logs in once and says that it worked. A sleeping devbox is not woken for it.

The page then lists the computer, with when it was last there and **Remove**, which closes its open connections too.

On the server, the keys of `/etc/devbox/authorized_keys` are let in as well. `devbox up` puts there the keys you log in to the server with (or those of `--ssh-keys`), the first time it runs:

```
devbox ssh keys                          every key, who let it in and when it was last used
devbox ssh keys add <line, file or ->    let a key in: a public key line, a file that holds one, or - for standard input
devbox ssh keys remove <name|fp>         take a key away, by its name or its fingerprint
devbox ssh unban <address>               lift the gateway's ban of an address
devbox ssh status                        the SSH host, the gateway's host key, whether the devbox lets the gateway in
```

A key that was not used for two weeks or more is named under the list, with the command that takes it away. Nothing removes a key but you.

## Waking

Connecting to a devbox that is awake adds nothing. Connecting to one that sleeps wakes it only
when you mean it:

- **A terminal** (`ssh devbox`) is told so, and Enter wakes it; the wake is shown live, then your
  shell:

  ```
  devbox is asleep. Press Enter to wake it, or close this.
  devbox is asleep — waking it up (about 10s)

    ✓ Devbox       restored in 9.6s
      Repositories        sync continues in the background

    Ready in 10s (memory restored 10s).
  ```

  A step that took under half a second (the SSH server answering at once) has no line of its own.

  The wake always ends with its `Ready in` line and a blank line before the first byte of your
  shell: the session is the devbox's only then, even when its SSH answers before the wake's start is
  over (it sets the devbox's clock over that SSH).

- **A command without a terminal** (`ssh devbox make`, `scp`, an editor's remote) does not wake it: a
  client that reconnects by itself looks the same. It waits, and gets nothing but what the devbox
  sends, because programs speak protocols of their own over such a channel and one stray byte breaks
  them. Once the devbox wakes, it starts together with every other command that was waiting.
  `devbox status --why` records each one held. If the devbox cannot be started, it ends with status
  255; the reason is in the gateway's log and in DevRex.

Only an authenticated connection can wake the devbox. Putting the devbox to sleep closes its SSH
connections.

## How it works, and what it means for security

The gateway answers SSH itself. It is not a tunnel to the devbox's sshd.

- **Nothing reaches or wakes the devbox before the gateway has authenticated the connection.**
  Public-key authentication only, modern algorithms only (curve25519 and ML-KEM key exchange,
  ChaCha20-Poly1305 and AES-GCM; no SHA-1 signatures, no DSA, RSA of at least 3072 bits). The
  banner names neither the devbox nor any version.
- **Before logging in, a connection costs little.** It has 10 seconds to finish the key exchange
  and 20 seconds between attempts to log in, and 6 attempts. An address may open 10 connections a
  minute, with 4 of them logging in at once, and 128 may be logging in in all. At most 32
  connections are logged in at once.
- **A key the gateway does not know is not an attack.** Clients offer every key of their agent, one
  after another, so a refused key is told why in one line (an SSH banner: `This key may not reach
  dev@devbox.<domain> (not a key of the devbox). Let it in at https://dev.<domain>/settings`) and
  counts only towards a far limit. An address is banned for 15 minutes, your keys included, after 5
  connections in 10 minutes that offer no key (a scanner that wants a password) or do not try to log
  in at all (a scan), or after more than 20 that did not log in. Never banned: your home's own
  address, where the SSH host's name points (the gateway looks it up every five minutes), and an
  address a key logged in from in the last day. A login forgives what the address got wrong before.
- **A ban is visible and can be lifted.** Every failure and ban is in the gateway's log;
  `devbox status` shows the counts of the last day and each address banned now, with when its ban
  ends and why, and `devbox doctor` warns about it (fails, for your home's address). One that could
  be yours is a notification, once a day for each address. `devbox ssh unban <address>` lifts it.
- Then the gateway opens **its own SSH connection to the devbox**, as your user, with a key the devbox
  accepts only from the gateway's address, and checks the devbox's host key against the one
  `devbox up` recorded. Every channel and request is relayed between the two connections: shells,
  `exec`, sftp, forwards.
- Your computers pin the **gateway's** host key, which is kept with the gateway's state, so a
  rebuilt devbox does not change it.
- The gateway sees what goes through a session, because it terminates SSH. That adds no trust: it
  already controls the devbox through Incus.
- Authorized keys are in OpenSSH's format, one per line. Lines with options (`command=`, `from=`)
  are refused. If the file can be written by anyone but root, nobody gets in.
