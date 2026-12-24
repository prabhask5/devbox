# Security

devbox puts a machine with your code, your credentials and your agents on the internet. It is built for one owner: every public surface asks for a credential, and nothing internal can be reached from outside. To report a vulnerability, use "Report a vulnerability" under the repository's Security tab on GitHub, not a public issue.

## What is reachable, and by what

| Surface | Reachable from | Protected by |
|---|---|---|
| Gateway, HTTP (`code.<domain>`) | the internet, through your Traefik; the listener itself only from Traefik's network | Health, status and the event stream are open and hold no secrets. Waking the devbox, and everything passed on to it, needs the wake password. Without it only the static files of code-server's release and what browsers fetch without cookies (manifest, icon, health) are served, by a plain read |
| Gateway, SSH (port 2222 on the server) | the internet, through your router's forward | SSH public-key authentication against `/etc/devbox/authorized_keys`, with deadlines, rate limits and bans before it; only an authenticated connection wakes or reaches the devbox ([ssh.md](ssh.md)) |
| The server's own sshd, through the gateway, only with `devbox up --host-shell` | the gateway's SSH server, for the user name `host` | SSH public-key authentication against `/etc/devbox/host_authorized_keys`, a list apart from the devbox's, with the same limits before it; then the gateway's own key, which your account on the server accepts from the server itself only, without forwarding ([below](#the-servers-own-shell)) |
| The devbox: code-server, sshd | the gateway only; the server firewall allows nothing else in | code-server's own password, which the gateway logs in with and nobody is asked for; for sshd, the gateway's key, accepted only from the server's bridge address |
| The devbox: the metrics agent (port 45876), only with `devbox up --metrics-key` | whatever on the server can reach the devbox's address; devbox opens nothing for it | Beszel's agent is an SSH server that lets in one key, the hub's, whose public half you gave; to anybody else it says its version and nothing more. Its user is in the `docker` group, and so as good as root **in the devbox**, as your own user is; the program, its unit and the key are root's files, which that user cannot change |
| Incus socket | the gateway | It is as good as root on the server, so the gateway's Incus client refuses every call but the few it needs: read the instance, read and change its state, read the storage pool, wait for an operation. The one change it makes to the instance is its size: the CPUs, memory and root disk that root wrote into `/etc/devbox/resize.json`, checked to be that and nothing else before it is sent |

`devbox up` never loosens a firewall rule that is there, and `devbox doctor` warns when the devbox can reach the server's private networks.

## Passwords and cookies

- The **wake** password is stored as an argon2id hash (64 MiB, 3 passes); `devbox password` changes it.
- Signing in is limited to 6 attempts a minute per address, and after 50 wrong passwords in an hour nobody can sign in for 30 minutes.
- The wake cookie is signed with HMAC-SHA256, `HttpOnly`, `Secure` and `SameSite=Lax`, lasts a year, and is the editor's one lock: whoever has it can wake the devbox and use the editor, terminals included. `devbox password wake` ends every such cookie.
- code-server keeps a random password of its own, made in the devbox and readable by its user alone. The gateway reads it over its SSH connection, logs in to code-server with it and keeps the session in its memory: code-server's session cookie never reaches a browser, and one that a browser sends is dropped. So a container in the devbox that reaches code-server's port meets a login, and when the gateway cannot log in, code-server's own login is what the user sees, never an open editor.
- Requests that change something must be JSON (or the sign-in form from the same site), which another site cannot send from your browser. After signing in, you are only ever sent to a path on the same host.

## Secrets

They live in `/etc/devbox/secrets.toml` on the server (mode 0600) and nowhere else. The gateway refuses a secrets file that others can read, and says so in its health.

Secrets are never in logs, `--json` output, status endpoints, the generated context, or error messages. In the code they are a type that prints as `***` however it is formatted, and tests look for each secret in every output.

## What the tests hold

- **Nothing wakes the devbox without the wake password or an authorized key.** A fuzzer sends a sleeping devbox arbitrary methods, hosts, paths, cookies and forwarding headers; Incus is never asked to start anything.
- **No secret leaves its file**, as above.
- **The gateway asks Incus only for what is on its list.**
- **What the gateway parses from outside is fuzzed**: request headers, cookies, config files, and whatever a stranger sends the SSH server before logging in.
- **Sync never loses work** ([sync.md](sync.md)), and **the context never contains a secret** ([context.md](context.md)).

## Supply chain

- Dependencies are few, pinned by lockfile, and checked on every pull request for known vulnerabilities (`govulncheck`, `cargo deny`, `pnpm audit`) and for licenses.
- GitHub Actions are pinned by commit.
- Every file of a release has a checksum and a build provenance attestation. `install.sh` checks the checksum.
- The metrics agent is Beszel's release at a version pinned in `devbox`, with the SHA-256 of its archive for each architecture: a download that is not that file is not unpacked, and the agent never updates itself.

## The server's own shell

`devbox up --host-shell` (off by default) gives whoever holds a key of `devbox ssh keys --host` a second way into the server, as your user there, past whatever you put in front of the server's own SSH (Cloudflare Access, say). What stays as it was:

- The gateway's SSH server already faces the internet; no new code runs before a key is accepted.
- The server is reached by key only, never by password, and `sudo` on it still asks your password.
- A key that is let into the devbox cannot reach the server, and the other way round.
- The way in you had before stays, for when everything else fails.
- Each server session is logged when it starts and ends, with the key's fingerprint and the address; removing a key closes its sessions.

The gateway's own user can then log in to your account on the server (from the server only). `devbox up --no-host-shell` takes that back and leaves your `authorized_keys` as it was.

## Agents

What runs in the devbox as you can do what you can: agents read your code, use your GitHub token (`repo`, `workflow`, `read:org`) and, through Docker, are as good as root **in the devbox**. The boundary is the devbox, not the user in it. To give agents less, give devbox a [fine-grained token](https://github.com/settings/personal-access-tokens) for the repositories they may touch (contents, pull requests and workflows: read and write), and protect your default branches with a ruleset.

A Mac you connect ([mac.md](mac.md)) is open to agents as the user who connected it.

## What devbox does not protect against

- Whoever holds an authorized key is your devbox's user: they can do anything you can. With the server's own shell, whoever holds a key of the server's list is your user on the server.
- The devbox's user can do anything in the devbox, and so can the agents you run there. devbox does not sandbox agents.
- Root on the server controls everything; so does whoever controls your DNS, your router or your Traefik.
