# Security

devbox puts a machine with your code, your credentials and your agents on the internet. It is built for one owner: every public surface asks for a credential, and nothing internal can be reached from outside. To report a vulnerability, use "Report a vulnerability" under the repository's Security tab on GitHub, not a public issue.

## What is reachable, and by what

| Surface | Reachable from | Protected by |
|---|---|---|
| Gateway, HTTP | the internet, through your Traefik | Health, status and the event stream are open and hold no secrets. Waking needs the wake password. Everything passed on to the VM needs the editor's or the app's own sign-in |
| Gateway, SSH host | the internet, through your Traefik | SSH public-key authentication against the paired keys; only an authenticated connection wakes or reaches the VM ([ssh.md](ssh.md)). Pairing a key needs the app password |
| Gateway, SSH on TCP | the server's loopback (`127.0.0.1:2222`) | the same SSH server |
| VM: code-server, the hub, sshd | the gateway only; the host firewall allows nothing else in | code-server's password; the app password; for sshd, the gateway's key, accepted only from the gateway's address |
| Hub, the gateway's API | the gateway only | a 32-byte token shared by the two |
| Hub, internal socket | the VM's user only | file mode, and the connecting process's user id is checked |
| Incus socket, mounted into the gateway | the gateway's container | It is as good as root on the host, so the gateway's Incus client refuses every call but the few it needs: read the instance, read and change its state, wait for an operation |

`devbox up` never loosens a firewall rule that is there, and `devbox doctor` warns when the VM can reach the host's private networks.

## Passwords and sessions

- Two passwords: one to **wake** the devbox, one for the **agents app** (which also pairs SSH keys). Both are stored as argon2id hashes (64 MiB, 3 passes). Change them with `devbox password wake|app`; changing the app password signs every device out.
- Signing in is limited to 6 attempts a minute per address, and after 50 wrong passwords in an hour nobody can sign in for 30 minutes.
- Session cookies are signed with HMAC-SHA256, `HttpOnly`, `Secure` and `SameSite=Lax`. The wake cookie lasts a year and can only wake the VM; the app's lasts 180 days, and "Sign out" in the app ends every device's session.
- Requests that change something must be JSON (or the sign-in form from the same site), which another site cannot send from your browser. After signing in, you are only ever sent to a path on the same host.

## Secrets

They live in two files and nowhere else: `/etc/devbox/secrets.toml` on the host and `~/.config/devbox/hub.secrets.toml` in the VM, both mode 0600. The gateway refuses a secrets file that others can read, and says so in its health.

Secrets are never in logs, `--json` output, status endpoints, the generated context, or error messages. In the code they are a type that prints as `***` however it is formatted. Tests drive every surface of the gateway, the hub and the command line (every endpoint, signed in and not, the logs, the state files, the arguments of every program that is run) and look for each secret in all of it.

## What the tests hold

- **Nothing wakes the VM without the wake password or a paired key.** A fuzzer sends a sleeping devbox arbitrary methods, hosts, paths, cookies and forwarding headers; Incus is never asked to start anything.
- **No secret leaves its file**, as above.
- **The gateway asks Incus only for what is on its list.**
- **Everything devbox parses from outside is fuzzed**: request headers, cookies, WebSocket frames, agent events, sync output, config files. A minute per target every night.
- **Sync never loses work** ([sync.md](sync.md)), and **the context never contains a secret** ([context.md](context.md)).

## Supply chain

- Dependencies are few, pinned by lockfile, and checked on every pull request for known vulnerabilities (`govulncheck`, `cargo deny`, `pnpm audit`) and for licenses.
- GitHub Actions are pinned by commit.
- Every file of a release has a checksum and a build provenance attestation. `install.sh` checks the checksum; the updater in the VM checks both.
- The gateway image is built from scratch: one static binary and CA certificates, running as an unprivileged user.

## What devbox does not protect against

- Someone who has your app password can start agents, and so run commands in the VM, and can pair an SSH key. Treat it like an SSH key.
- The VM's user can do anything in the VM, and so can the agents you run there. devbox does not sandbox agents.
- Root on the host controls everything; so does whoever controls your DNS or your Traefik.
