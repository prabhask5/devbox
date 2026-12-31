# Security

devbox puts a machine with your code, your credentials and your agents on the internet. It is built for one owner: every public surface asks for a credential, and nothing internal can be reached from outside. To report a vulnerability, use "Report a vulnerability" under the repository's Security tab on GitHub, not a public issue.

## What is reachable, and by what

| Surface | Reachable from | Protected by |
|---|---|---|
| DevRex (`dev.<domain>`) | the internet, through your Traefik; the listener itself only from Traefik's network | A passcode, or a passkey. Without one it gives the app's own files, the demo, which holds nothing of yours, and the health, which holds no secrets |
| The editor (`code.<domain>`) | the same | The same sign-in. Without it only the static files of code-server's release and what browsers fetch without cookies (manifest, icon, health) are served, by a plain read |
| A machine of GitHub's that a session uses | nothing of devbox's | It does not reach the devbox or the server, and nothing listens for it. `standards machine` ([standards](https://github.com/prabhask5/standards)) sends it the session's copy of the repository without what git ignores, and the commands, through the standards dashboard; only its owner sees them there. No secret belongs in a command |
| The devbox: code-server, sshd | the gateway only; the server firewall allows nothing else in | code-server's own password, which the gateway logs in with and nobody is asked for; for sshd, the gateway's key, accepted only from the server's bridge address |
| The devbox: the metrics agent (port 45876), only with `devbox up --metrics-key` | whatever on the server can reach the devbox's address; devbox opens nothing for it | Beszel's agent is an SSH server that lets in one key, the hub's, whose public half you gave; to anybody else it says its version and nothing more. Its user is in the `docker` group, and so as good as root **in the devbox**, as your own user is; the program, its unit and the key are root's files, which that user cannot change |
| Incus socket | the gateway | It is as good as root on the server, so the gateway's Incus client refuses every call but the few it needs: read the instance, read and change its state, read the storage pool, wait for an operation. The one change it makes to the instance is its size: the CPUs, memory and root disk that root wrote into `/etc/devbox/resize.json`, checked to be that and nothing else before it is sent |

`devbox up` never loosens a firewall rule that is there, and `devbox doctor` warns when the devbox can reach the server's private networks.

## Signing in

- **The passcode** has 6 to 12 digits and is stored as an argon2id hash (64 MiB, 3 passes). After five wrong ones in a row, whoever typed them, none is looked at for 30 seconds, then for twice as long each time, an hour at most; that holds through a restart, and locks out nobody who is signed in. So a stranger gets a few dozen tries a day at a million numbers or more; a longer passcode makes that hopeless. Choosing the first one needs the link that `devbox passcode` prints as root on the server: it works once, for ten minutes, and only its hash is kept. Changing it needs the one there is.
- **A passkey** ([WebAuthn](https://www.w3.org/TR/webauthn-3/)) is optional. It is made on your device and bound to your domain, so a look-alike page gets nothing.
- **A token** of the API begins with `dr_`, does not run out and opens everything DevRex shows, so keep it like a passcode. The server keeps its hash. By itself it can let nobody in and make no other token: that takes your passcode too, sent with each such request, and wrong ones count with everybody's (*What takes the passcode* in [iphone-app.md](iphone-app.md#what-takes-the-passcode)). And *Settings, API tokens, Stop it* ends it and what it has open at once.
- **The lock** of a device keeps strangers out of a phone that lies around. It is the page's own and no defence against somebody who takes the phone apart; what it compares with is 600,000 rounds of PBKDF2 of the passcode, kept on that device.
- **The cookie** is random, `HttpOnly`, `Secure` and for one address only; the server keeps its hash. It lasts 30 days from its last use. The editor's address gets its own through a ticket that works once. *Settings, Devices, Sign out* ends one at once, and a new sign-in is a notification.
- **A request that changes something** must come from the page itself (its `Origin`) or carry a token, so another site cannot send it from your browser.
- code-server keeps a random password of its own, made in the devbox and readable by its user alone. The gateway reads it over its SSH connection, logs in to code-server with it and keeps the session in its memory: code-server's session cookie never reaches a browser, and one that a browser sends is dropped. So a container in the devbox that reaches code-server's port meets a login, and when the gateway cannot log in, code-server's own login is what the user sees, never an open editor.

## Secrets

devbox keeps few: the gateway's key for the devbox, the sign-ins as hashes, and the key of the notifications in `/var/lib/devbox/gateway/`, readable by the gateway alone; a GitHub token you gave in `/etc/devbox/github-token` (mode 0600); and in the devbox, the keys of your connections in a file only you can read, which agents use through devbox and never see.

An app with a token can have its notifications sent to an address at a standards dashboard. Only an address of that shape is called, over HTTPS, never one of this server itself, and one of your own network only under the domain DevRex is under, so a token opens no way into the rest of your network.

Secrets are never in logs, `--json` output, status endpoints, the generated context, or error messages. In the code they are a type that prints as `***` however it is formatted, and tests look for each secret in every output.

## What the tests hold

- **Nothing wakes the devbox without a sign-in.** A fuzzer sends a sleeping devbox arbitrary methods, hosts, paths, cookies and forwarding headers; Incus is never asked to start anything.
- **No secret leaves its file**, as above.
- **The gateway asks Incus only for what is on its list.**
- **What the gateway parses from outside is fuzzed**: request headers, cookies and config files.
- **Sync never loses work** ([sync.md](sync.md)), and **the context never contains a secret** ([context.md](context.md)).

## Supply chain

- Dependencies are few, pinned by lockfile, and checked on every pull request for known vulnerabilities (`govulncheck`, `cargo deny`, `pnpm audit`) and for licenses.
- GitHub Actions are pinned by commit.
- Every file of a release has a checksum and a build provenance attestation. `install.sh` checks the checksum.
- The metrics agent is Beszel's release at a version pinned in `devbox`, with the SHA-256 of its archive for each architecture: a download that is not that file is not unpacked, and the agent never updates itself.

## Agents

What runs in the devbox as you can do what you can: agents read your code, use your GitHub token (`repo`, `workflow`, `read:org`) and, through Docker, are as good as root **in the devbox**. The boundary is the devbox, not the user in it. To give agents less, give devbox a [fine-grained token](https://github.com/settings/personal-access-tokens) for the repositories they may touch (contents, pull requests and workflows: read and write), and protect your default branches with a ruleset.

## What devbox does not protect against

- Whoever is signed in to DevRex is your devbox's user: they can do anything you can.
- The devbox's user can do anything in the devbox, and so can the agents you run there. devbox does not sandbox agents.
- Root on the server controls everything; so does whoever controls your DNS or your Traefik.
