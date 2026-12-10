# SSH

The gateway answers SSH itself, on a TCP port of the host (`ssh.listen` in `gateway.toml`,
`:2222` by default), and relays every authenticated connection to the VM's sshd. Connecting to a
sleeping devbox wakes it. Plain OpenSSH is the client: no ProxyCommand, nothing to install. The
Rex iPhone app connects the same way ([phone.md](phone.md)).

The port is built to face the internet (see below), so your router may forward it.

## Setting it up

`devbox up` lets in the keys of `--ssh-keys` (by default your `authorized_keys` on the host). They
are kept in `/etc/devbox/authorized_keys`, which belongs to root and which the gateway only reads.
Then, on the server:

```
devbox ssh connect [--name devbox] [--port 22]   one block to paste on a computer
devbox ssh keys pair [--name phone]              let the phone in: a QR code of a one-time link
devbox ssh keys                                  the keys let in
devbox ssh keys add <line, file or ->            let a key in: a public key line, a file that holds one, or - for standard input
devbox ssh keys remove <name|fp>                 take a key away, by its name or its fingerprint
devbox ssh keys --host [add|remove]              the keys that may reach the server's own shell (phone.md)
devbox ssh status                                the SSH host, the gateway's host key, whether the VM lets the gateway in
```

### A computer

`sudo devbox ssh connect` prints a block. Paste it into a terminal on each Mac or Linux computer;
it needs only `sh` and OpenSSH. It:

- writes the gateway's host key to `~/.ssh/known_hosts_devbox`, so the first connection already
  checks it;
- puts this at the top of `~/.ssh/config`, between `# >>> devbox devbox` and `# <<< devbox devbox`,
  replacing the block an earlier paste wrote (the file is copied to `~/.ssh/config.before-devbox`
  before devbox first changes it):

  ```
  Host devbox
    HostName devbox.<domain>
    Port 22
    User <you>
    UserKnownHostsFile ~/.ssh/known_hosts_devbox
    StrictHostKeyChecking yes
    ConnectTimeout 15
    ServerAliveInterval 15
    ServerAliveCountMax 3
    SendEnv COLORTERM
  Match all
  ```

  It gives up after 15 seconds when the server cannot be reached, keeps a quiet session open, ends
  a dead one after about a minute instead of freezing the terminal, and tells programs in the VM
  when your terminal has full colour.

  `Match all` closes the block, so the lines that were at the top of your file still apply to every
  host;
- runs `ssh devbox true` and says `ok`, or why not.

Pasting it again changes nothing. The port is 22, the one your router forwards to the gateway;
`--port 443` for a router that forwards another. `--name` makes another block, for another alias.
To undo, delete the block and `~/.ssh/known_hosts_devbox`.

A computer whose key is not let in yet: on the server, `sudo devbox ssh keys add -`, paste the line
of that computer's `~/.ssh/id_ed25519.pub`, then Enter and Ctrl-D.

### The phone

`sudo devbox ssh keys pair` shows a QR code of a link on your editor's host,
`https://code.<domain>/__devbox/pair/<token>`. Scan it with the phone, paste the key Rex gives with
*Copy Public Key*, and send. The key is let in as `phone` (`--name` for another) and the command
ends. The link works once and for ten minutes; it takes only a public key of a kind the gateway
accepts. Every use is in the gateway's log. Without `qrencode` on the server, the link is printed
alone.

### The server's own shell

With `devbox up --host-shell`, the user name `host` (`ssh host@devbox.<domain>`) reaches a shell on the server itself instead of the VM, for the keys in `devbox ssh keys --host` only. It is meant for the Rex app ([phone.md](phone.md#the-servers-own-shell)), and plain OpenSSH works the same way, without port forwards. It never wakes the VM.

## Waking

Connecting to a devbox that is awake adds nothing. Connecting to one that sleeps wakes it:

- **A terminal** (`ssh devbox`) shows the wake live, then your shell:

  ```
  devbox is asleep — waking it up (about 10s)

    ✓ VM           restored in 9.6s
    ✓ SSH          answers after 0.1s

    Ready in 9.8s (restored).
  ```

- **A command without a terminal** (`ssh devbox make`, `scp`, the Rex app) waits and gets nothing
  but what the VM sends: no line on standard output or standard error, because the Rex app speaks
  its own protocol over such a channel and one stray byte breaks it. It starts once Rex in the VM
  answers, together with every other command that was waiting, and waits at most
  `ssh.wake_timeout` (180 s). If the VM cannot be started, it ends with status 255; the reason is
  in the gateway's log and on the boot screen.

Only an authenticated connection wakes the VM. Putting the devbox to sleep closes its SSH
connections.

## How it works, and what it means for security

The gateway answers SSH itself. It is not a tunnel to the VM's sshd.

- **Nothing reaches or wakes the VM before the gateway has authenticated the connection.**
  Public-key authentication only, modern algorithms only (curve25519 and ML-KEM key exchange,
  ChaCha20-Poly1305 and AES-GCM; no SHA-1 signatures, no DSA, RSA of at least 3072 bits). The
  banner names neither the VM nor any version.
- **Before logging in, a connection costs little.** It has 10 seconds to finish the key exchange
  and 20 seconds between attempts to log in, and 6 attempts. An address may open 10 connections a
  minute, with 4 of them logging in at once, and 128 may be logging in in all. An address whose
  connections offer a key (or a password) and are refused 5 times in 10 minutes is banned for 15
  minutes, your keys included; logging in from it before that forgives what it got wrong. A
  connection that only looks at the host key and hangs up (`ssh-keyscan`, `devbox doctor`, the Rex
  app checking a new host) is not held against it. At most 32 connections are logged in
  at once. Every failure and ban is logged, and `devbox status` shows the counts of the last day.
- Then the gateway opens **its own SSH connection to the VM**, as your user, with a key the VM
  accepts only from the gateway's address, and checks the VM's host key against the one
  `devbox up` recorded. Every channel and request is relayed between the two connections: shells,
  `exec`, sftp, forwards.
- Your computers pin the **gateway's** host key, which is kept with the gateway's state, so a
  rebuilt VM does not change it.
- The gateway sees what goes through a session, because it terminates SSH. That adds no trust: it
  already controls the VM through Incus.
- **`host@`, with the host shell on**, goes to the host's own sshd on `127.0.0.1:22` instead of the VM, as your host user, with a key of the gateway's that `up` put in that user's `authorized_keys` (accepted from the host itself only) and the host's sshd host key that `up` recorded. Only the keys of `devbox ssh keys --host` are let in as `host`; session channels pass (shells, `exec`), forwards and agent forwarding do not. Every such session is in the gateway's log twice: when it starts and when it ends, with the key's fingerprint and the address.
- Authorized keys are in OpenSSH's format, one per line. Lines with options (`command=`, `from=`)
  are refused. If the file can be written by anyone but root, nobody gets in.
