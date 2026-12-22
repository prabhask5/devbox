# SSH

The gateway answers SSH itself, on a TCP port of the server (`ssh.listen` in `gateway.toml`,
`:2222` by default), and relays every authenticated connection to the devbox's sshd. Enter in a
terminal connected to a sleeping devbox wakes it. Plain OpenSSH is the client: no ProxyCommand, nothing to install. The
Rex iPhone app connects the same way ([phone.md](phone.md)).

The port is built to face the internet (see below), so your router may forward it.

## Setting it up

`devbox up` lets in the keys of `--ssh-keys` (by default your `authorized_keys` on the server). They
are kept in `/etc/devbox/authorized_keys`, which belongs to root and which the gateway only reads.
Then, on the server:

```
devbox pair                                      let a phone or a computer in, to the devbox, the server or both (rex.md)
devbox ssh connect [--name devbox] [--port 22]   one block to paste on a computer whose key is let in already
devbox ssh keys                                  every key, with where it may go and when it was last used
devbox ssh keys add <line, file or ->            let a key into the devbox: a public key line, a file that holds one, or - for standard input
devbox ssh keys remove <name|fp> [--from W]      take a key away, by its name or its fingerprint; asks where from when it may go to both (whatever it is named in each list)
devbox ssh keys --host [add|remove]              the keys that may reach the server's own shell (phone.md)
devbox ssh unban <address>                       lift the gateway's ban of an address
devbox ssh status                                the SSH host, the gateway's host key, whether the devbox lets the gateway in
```

The keys you log in to the server with are let in the first time `devbox up` runs, each under the name it has in your `~/.ssh/authorized_keys` (`ada@laptop`); one without a name is listed as `from ~/.ssh/authorized_keys: …` with the end of the key. A key that was not used for two weeks or more is named under the list, with the command that takes it away. Nothing removes a key but you.

### A computer

`devbox ssh connect` prints a block. Paste it into a terminal on each Mac or Linux computer;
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
  a dead one after about a minute instead of freezing the terminal, and tells programs in the devbox
  when your terminal has full colour.

  `Match all` closes the block, so the lines that were at the top of your file still apply to every
  host;
- logs in once with `ssh devbox` and says `ok`, or why not. A sleeping devbox is not woken and not waited for: ``ok. The devbox is asleep: `ssh devbox` wakes it.``

Pasting it again changes nothing. The port is 22, the one your router forwards to the gateway;
`--port 443` for a router that forwards another. `--name` makes another block, for another alias.
To undo, delete the block and `~/.ssh/known_hosts_devbox`.

A computer whose key is not let in yet: `devbox pair`, then answer `computer`. Its block sends
the computer's key itself and writes `Host devbox` and `Host devbox-host` ([rex.md](rex.md#from-a-mac)).

### The phone

`devbox pair` shows a QR code of a link on your editor's host,
`https://code.<domain>/__devbox/pair/<token>`. Point the phone's Camera app at it (not Rex's own
*Pair via QR Code*, which is for Rex's servers), paste the key Rex gives with
*Copy Public Key*, and send. The key is let in as `phone` (`--name` for another) everywhere you
chose, each entry is tested through the gateway, and the command waits for the phone's first login
([rex.md](rex.md)). The link works once and for ten minutes; it takes only a public key of a kind
the gateway accepts. Every use is in the gateway's log. Without `qrencode` on the server, the link
is printed alone.

### The server's own shell

With `devbox up --host-shell`, the user name `host` (`ssh host@devbox.<domain>`) reaches a shell on the server itself instead of the devbox, for the keys in `devbox ssh keys --host` only. It is meant for the Rex app ([phone.md](phone.md#the-servers-own-shell)), and plain OpenSSH works the same way, without port forwards. It never wakes the devbox.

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

- **A command without a terminal** (`ssh devbox make`, `scp`, the Rex app) does not wake it: a
  client that reconnects by itself looks the same. It waits, and gets nothing but what the devbox
  sends: no line on standard output or standard error, because the Rex app speaks its own protocol
  over such a channel and one stray byte breaks it. Once the devbox wakes (the editor, Enter in a
  terminal), it starts as soon as Rex in the devbox answers, together with every other command that
  was waiting. `devbox status --why` records each one held. If the devbox cannot be started, it ends
  with status 255; the reason is in the gateway's log and on the boot screen.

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
  after another, and the Rex app retries by itself, so a refused key is told why in one line (an
  SSH banner: `This key may not reach dev@devbox.<domain> (not a key of the devbox). On the server:
  devbox pair`) and counts only towards a far limit. An address is banned for 15 minutes, your
  keys included, after 5 connections in 10 minutes that offer no key (a scanner that wants a
  password) or do not try to log in at all (a scan), or after more than 20 that did not log in.
  Never banned: your home's own address, where the SSH host's name points (the gateway looks it up
  every five minutes), and an address a key logged in from in the last day. A login forgives what
  the address got wrong before. Asking whether a key would be let in, without the proof (`devbox
  pair` and `devbox doctor` do), is neither a login nor a failure.
- **A ban is visible and can be lifted.** Every failure and ban is in the gateway's log;
  `devbox status` shows the counts of the last day and each address banned now, with when its ban
  ends and why, and `devbox doctor` warns about it (fails, for your home's address). The ban goes
  to your phone through ntfy, once a day for each address. `devbox ssh unban <address>` lifts it.
- Then the gateway opens **its own SSH connection to the devbox**, as your user, with a key the devbox
  accepts only from the gateway's address, and checks the devbox's host key against the one
  `devbox up` recorded. Every channel and request is relayed between the two connections: shells,
  `exec`, sftp, forwards.
- Your computers pin the **gateway's** host key, which is kept with the gateway's state, so a
  rebuilt devbox does not change it.
- The gateway sees what goes through a session, because it terminates SSH. That adds no trust: it
  already controls the devbox through Incus.
- **`host@`, with the server's own shell on**, goes to the server's own sshd on `127.0.0.1:22` instead of the devbox, as your user on the server, with a key of the gateway's that `up` put in that user's `authorized_keys` (accepted from the server itself only) and the server's sshd host key that `up` recorded. Only the keys of `devbox ssh keys --host` are let in as `host`; session channels pass (shells, `exec`), forwards and agent forwarding do not. Every such session is in the gateway's log twice: when it starts and when it ends, with the key's fingerprint and the address.
- Authorized keys are in OpenSSH's format, one per line. Lines with options (`command=`, `from=`)
  are refused. If the file can be written by anyone but root, nobody gets in.
