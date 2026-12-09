# Security

devbox puts a machine with your code, your credentials and your agents on the internet. It is built for one owner: every public surface asks for a credential, and nothing internal can be reached from outside. To report a vulnerability, use "Report a vulnerability" under the repository's Security tab on GitHub, not a public issue.

## What is reachable, and by what

| Surface | Reachable from | Protected by |
|---|---|---|
| Gateway, HTTP (`code.<domain>`) | the internet, through your Traefik; the listener itself only from Traefik's network | Health, status and the event stream are open and hold no secrets. Waking needs the wake password. Everything passed on to the VM needs code-server's own password |
| Gateway, SSH (port 2222 on the host) | the internet, through your router's forward | SSH public-key authentication against `/etc/devbox/authorized_keys`, with deadlines, rate limits and bans before it; only an authenticated connection wakes or reaches the VM ([ssh.md](ssh.md)) |
| VM: code-server, sshd | the gateway only; the host firewall allows nothing else in | code-server's password; for sshd, the gateway's key, accepted only from the host's bridge address |
| VM: the metrics agent (port 45876), only with `devbox up --metrics-key` | whatever on the host can reach the VM's address; devbox opens nothing for it | Beszel's agent is an SSH server that lets in one key, the hub's, whose public half you gave; to anybody else it says its version and nothing more. Its user is in the `docker` group, and so as good as root **in the VM**, as your own user is; the program, its unit and the key are root's files, which that user cannot change |
| Incus socket | the gateway | It is as good as root on the host, so the gateway's Incus client refuses every call but the few it needs: read the instance, read and change its state, wait for an operation |

`devbox up` never loosens a firewall rule that is there, and `devbox doctor` warns when the VM can reach the host's private networks.

## Passwords and cookies

- The **wake** password is stored as an argon2id hash (64 MiB, 3 passes); `devbox password` changes it.
- Signing in is limited to 6 attempts a minute per address, and after 50 wrong passwords in an hour nobody can sign in for 30 minutes.
- The wake cookie is signed with HMAC-SHA256, `HttpOnly`, `Secure` and `SameSite=Lax`, lasts a year, and can only wake the VM.
- Requests that change something must be JSON (or the sign-in form from the same site), which another site cannot send from your browser. After signing in, you are only ever sent to a path on the same host.

## Secrets

They live in `/etc/devbox/secrets.toml` on the host (mode 0600) and nowhere else. The gateway refuses a secrets file that others can read, and says so in its health.

Secrets are never in logs, `--json` output, status endpoints, the generated context, or error messages. In the code they are a type that prints as `***` however it is formatted, and tests look for each secret in every output.

## What the tests hold

- **Nothing wakes the VM without the wake password or an authorized key.** A fuzzer sends a sleeping devbox arbitrary methods, hosts, paths, cookies and forwarding headers; Incus is never asked to start anything.
- **No secret leaves its file**, as above.
- **The gateway asks Incus only for what is on its list.**
- **What the gateway parses from outside is fuzzed**: request headers, cookies, config files, and whatever a stranger sends the SSH server before logging in.
- **Sync never loses work** ([sync.md](sync.md)), and **the context never contains a secret** ([context.md](context.md)).

## Supply chain

- Dependencies are few, pinned by lockfile, and checked on every pull request for known vulnerabilities (`govulncheck`, `cargo deny`, `pnpm audit`) and for licenses.
- GitHub Actions are pinned by commit.
- Every file of a release has a checksum and a build provenance attestation. `install.sh` checks the checksum.
- The metrics agent is Beszel's release at a version pinned in `devbox`, with the SHA-256 of its archive for each architecture: a download that is not that file is not unpacked, and the agent never updates itself.

## Agents

What runs in the VM as you can do what you can: agents read your code, use your GitHub token (`repo`, `workflow`, `read:org`) and, through Docker, are as good as root **in the VM**. The boundary is the VM, not the user in it. To give agents less, give devbox a [fine-grained token](https://github.com/settings/personal-access-tokens) for the repositories they may touch (contents, pull requests and workflows: read and write), and protect your default branches with a ruleset.

A Mac you connect ([mac.md](mac.md)) is open to agents as the user who connected it.

## What devbox does not protect against

- Whoever holds an authorized key is your VM's user: they can do anything you can.
- The VM's user can do anything in the VM, and so can the agents you run there. devbox does not sandbox agents.
- Root on the host controls everything; so does whoever controls your DNS, your router or your Traefik.
