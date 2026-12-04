# SSH

The gateway answers SSH itself, on a TCP port of the host (`gateway.ssh_listen`, `:2222` by
default), and relays every authenticated connection to the VM's sshd. Connecting to a sleeping
devbox wakes it. Plain OpenSSH is the client: no ProxyCommand, nothing to install.

What v2 adds — the Rex iPhone app, reaching the port from the internet through a router forward
and a DNS-only record, and the hardening that needs — is designed in [REDESIGN.md](../REDESIGN.md)
§4 and §7 and is not in this tree yet. Until it is, keep the port reachable only from networks you
trust.

## Setting it up

`devbox up` lets in the keys of `--ssh-keys` (by default your `authorized_keys` on the host). Then,
on the server:

```
devbox ssh keys                      the keys let in
devbox ssh keys add <line or file>   let a key in: a public key line, or a file that holds one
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

- **A command without a terminal** (`ssh devbox make`, `scp`, a forward) gets nothing extra on
  standard output. If the VM cannot be started, it ends with status 255 and the reason.

Only an authenticated connection wakes the VM. Putting the devbox to sleep closes its SSH
connections.

## How it works, and what it means for security

The gateway answers SSH itself. It is not a tunnel to the VM's sshd.

- **Nothing reaches or wakes the VM before the gateway has authenticated the connection.**
  Public-key authentication only, modern algorithms only.
- Then the gateway opens **its own SSH connection to the VM**, as your user, with a key the VM
  accepts only from the gateway's address, and checks the VM's host key against the one
  `devbox up` recorded. Every channel and request is relayed between the two connections: shells,
  `exec`, sftp, forwards.
- Your computers pin the **gateway's** host key, which is kept with the gateway's state, so a
  rebuilt VM does not change it.
- The gateway sees what goes through a session, because it terminates SSH. That adds no trust: it
  already controls the VM through Incus.
- Authorized keys are in OpenSSH's format, one per line. Lines with options (`command=`, `from=`)
  are refused. If the file can be written by others, nobody gets in.
