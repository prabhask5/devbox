# Security

devbox puts a machine with your code, your credentials and your agents on the internet. It is built for one owner: every public surface asks for a credential, and nothing internal can be reached from outside. To report a vulnerability, use "Report a vulnerability" under the repository's Security tab on GitHub, not a public issue. What v2 adds (the Rex app, ntfy, hardening of the SSH port for the internet) is designed in [REDESIGN.md](../REDESIGN.md) and is not in this tree yet.

## What is reachable, and by what

| Surface | Reachable from | Protected by |
|---|---|---|
| Gateway, HTTP (`code.<domain>`) | the internet, through your Traefik; the listener itself only from Traefik's network | Health, status and the event stream are open and hold no secrets. Waking needs the wake password. Everything passed on to the VM needs code-server's own password |
| Gateway, SSH (port 2222 on the host) | wherever the host's firewall lets it; do not forward it from the internet before the hardening of REDESIGN.md §4 is in | SSH public-key authentication against the authorized keys; only an authenticated connection wakes or reaches the VM ([ssh.md](ssh.md)) |
| VM: code-server, sshd | the gateway only; the host firewall allows nothing else in | code-server's password; for sshd, the gateway's key, accepted only from the host's bridge address |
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
- **What the gateway parses from outside is fuzzed**: request headers, cookies, config files.
- **Sync never loses work** ([sync.md](sync.md)), and **the context never contains a secret** ([context.md](context.md)).

## Supply chain

- Dependencies are few, pinned by lockfile, and checked on every pull request for known vulnerabilities (`govulncheck`, `cargo deny`, `pnpm audit`) and for licenses.
- GitHub Actions are pinned by commit.
- Every file of a release has a checksum and a build provenance attestation. `install.sh` checks the checksum.

## What devbox does not protect against

- Whoever holds an authorized key is your VM's user: they can do anything you can.
- The VM's user can do anything in the VM, and so can the agents you run there. devbox does not sandbox agents.
- Root on the host controls everything; so does whoever controls your DNS, your router or your Traefik.
