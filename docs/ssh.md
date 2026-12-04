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
devbox ssh keys                      the keys let in
devbox ssh keys add <line or file>   let a key in: a public key line, or a file that holds one (not a fingerprint)
devbox ssh keys remove <name|fp>     take a key away, by its name or its fingerprint
devbox ssh status                    the SSH host, the gateway's host key, whether the VM lets the gateway in
```

On a computer, add to `~/.ssh/config`:

```
Host devbox
  HostName <the server>
  Port 2222
  User <you>
```

and pin the gateway's host key that `devbox ssh status` prints. Then `ssh devbox`, `scp`, `sftp`,
`rsync`, `git` over SSH, `-L`/`-R`/`-D` forwards and VS Code Remote-SSH work as with any server.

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
  connections fail to log in 5 times in 10 minutes is banned for 15 minutes, your keys included;
  logging in from it before that forgives what it got wrong. At most 32 connections are logged in
  at once. Every failure and ban is logged, and `devbox status` shows the counts of the last day.
- Then the gateway opens **its own SSH connection to the VM**, as your user, with a key the VM
  accepts only from the gateway's address, and checks the VM's host key against the one
  `devbox up` recorded. Every channel and request is relayed between the two connections: shells,
  `exec`, sftp, forwards.
- Your computers pin the **gateway's** host key, which is kept with the gateway's state, so a
  rebuilt VM does not change it.
- The gateway sees what goes through a session, because it terminates SSH. That adds no trust: it
  already controls the VM through Incus.
- Authorized keys are in OpenSSH's format, one per line. Lines with options (`command=`, `from=`)
  are refused. If the file can be written by anyone but root, nobody gets in.
