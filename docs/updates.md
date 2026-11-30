# Updates and releases

devbox has two long-running parts, and each updates in its own way:

| Part | How it updates | Where you see it |
|---|---|---|
| the gateway (host) | Dokploy rebuilds it on a push, or you run `docker compose … up -d --build` | Dokploy, or your terminal ([deploy-gateway.md](deploy-gateway.md)) |
| the hub and the `devbox` in the VM | the VM installs each new build by itself | GitHub's Deployments page of the repository; the agents app's settings |

A restart of either never stops the VM, and never touches an agent session: sessions live in tmux, outside the hub.

## How the hub updates itself

1. A push to `main` that changes what runs in the VM, once CI has passed, builds `devbox-hub` and `devbox` for amd64 and arm64, attaches a build provenance attestation, and creates a GitHub **Deployment** in the environment `agents-hub`, waiting for the VM.
2. In the VM, `devbox-hub update` runs every two minutes and on every wake. When the latest deployment is not what is running, it downloads the build, checks its SHA-256 (and its attestation, when `gh` is installed), installs it next to the running one, and has the new build test itself against this machine's config.
3. It switches to the new build and restarts the hub. If the hub does not answer with the new version within 30 seconds, it **switches back** and marks the deployment failed, with the reason.
4. The outcome is reported to GitHub and shown in the app under Settings. An open app says "Updated — tap to reload".

A VM that sleeps installs nothing; the deployment waits until the next wake. With `deploy.wake_to_deploy = true` in the host config, the gateway wakes the VM once for each new deployment. Builds are kept for 30 days; a VM that slept longer gets the next push, or `sudo devbox up --release <tag>`.

The last three builds are kept in `~/.local/lib/devbox/releases/`.

### On your own fork

Updates come from `deploy.repo` in the host config, `prabhask5/devbox` by default. To run your own changes, fork the repository, set `deploy.repo = "you/devbox"`, and let the fork's Actions run. The VM needs a GitHub token to report the outcome (`devbox up --github-token-from gh`): the `gh` token, or a fine-grained one with `deployments: write` and `actions: read`. Without a token a public repository is still read, and GitHub is told nothing.

To stop automatic updates: `systemctl --user disable --now devbox-update.timer` in the VM.

## Releases

A release is a tested set of builds with a version. Each one has:

| File | What |
|---|---|
| `install.sh` | installs that release's `devbox` on a host, after checking it against `SHA256SUMS` |
| `devbox-linux-<arch>` | the command |
| `devbox-vm-linux-<arch>.tar.gz` | what `devbox up` installs into a new VM |
| `devbox-gateway-linux-<arch>`, `devbox-hub-linux-<arch>` | the services as plain binaries |
| `devbox-ssh-<os>-<arch>.gz`, `devbox-ssh-setup.sh` | the SSH client and its setup script ([ssh.md](ssh.md)) |
| `SHA256SUMS` | of all of it; every file also has a build provenance attestation (`gh attestation verify <file> -R prabhask5/devbox`) |

The gateway image of a release is `ghcr.io/prabhask5/devbox-gateway:<version>`.

```bash
# the latest release
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh
# a given one
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo DEVBOX_VERSION=v1.0.0 sh
```

Each release's command is also on crates.io as `devbox-cli`, for building it yourself (`--version` names a release):

```bash
cargo install devbox-cli --locked
sudo install ~/.cargo/bin/devbox /usr/local/bin/devbox    # where sudo finds it
```

`devbox up` on a host with no VM yet installs the newest release that is not a pre-release; `--release <tag>` names another. Releases named `ssh-v…` hold only the SSH client, for tools that use it on its own.

## Versions

Versions follow semantic versioning, and each release's notes say what changed. What counts as the interface: the gateway's `/__devbox/*` endpoints and health strings, the hub's `/devbox/*`, every `--json` output, the config files, the names of a release's files, and the files the SSH setup script writes on a computer.
