# Updates and releases

What updates by itself today:

| What | How | When |
|---|---|---|
| Your repositories and dotfiles | `devbox sync`, which never loses work ([sync.md](sync.md)) | when you run it in the VM |
| Agent context | `devbox-context.timer` ([context.md](context.md)) | daily |
| Claude Code | updates itself | whenever it runs |

devbox itself, the gateway, code-server and the VM's packages are updated by installing a new release and running `sudo devbox up` again. Automatic updates while the VM is idle, with a health check and a way back, are designed in [REDESIGN.md](../REDESIGN.md) §6a and are not in this tree yet.

## Releases

Each release has:

| File | What |
|---|---|
| `install.sh` | installs that release's `devbox` on a host, after checking it against `SHA256SUMS` |
| `devbox-linux-<arch>` | the command |
| `devbox-gateway-linux-<arch>` | the gateway |
| `devbox-vm-linux-<arch>.tar.gz` | the `devbox` that goes into the VM |
| `SHA256SUMS` | of all of it; every file also has a build provenance attestation (`gh attestation verify <file> -R prabhask5/devbox`) |

```bash
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh                          # the latest release
curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo DEVBOX_VERSION=v2.0.0 sh    # a given one
```

Each release's command is also on crates.io as `devbox-cli`:

```bash
cargo install devbox-cli --locked
sudo install ~/.cargo/bin/devbox /usr/local/bin/devbox    # where sudo finds it
```

What counts as the interface between versions: the gateway's `/__devbox/*` endpoints and health strings, every `--json` output, the config files, and the names of a release's files.
