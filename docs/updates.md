# Updates and releases

What updates by itself today:

| What | How | When |
|---|---|---|
| Your repositories and dotfiles | `devbox sync`, which never loses work ([sync.md](sync.md)) | when you run it in the VM |
| Agent context | `devbox-context.timer` ([context.md](context.md)) | daily |
| Claude Code | updates itself | whenever it runs |

devbox itself and the gateway are updated by installing a new release and running `sudo devbox up` again. Updating devbox on its own is designed in [REDESIGN.md](../REDESIGN.md) §6a.

## The VM's maintenance

`devbox maintain` in the VM upgrades everything that does not update itself:

1. the system's packages (`apt-get upgrade`), which covers Rex from its own repository;
2. code-server, when its latest release on GitHub is newer: the installed package is kept in `/var/cache/devbox/` first;
3. agents installed with npm (`codex`, `opencode`).

Then it restarts what changed and checks it: code-server must answer `/healthz` and `rex server status` must work within 30 seconds. What fails goes back to the version it had. The result, with the versions before and after, is kept in `~/.local/state/devbox/maintain.json` and shown by `devbox status`; `--json` prints it.

The gateway runs it just before every idle sleep, when nobody is using the VM ([sleep-and-wake.md](sleep-and-wake.md)); it runs at most once per `maintain.every` (24 h, from your dotfiles' `[maintain]`), and `--force` runs it anyway. A VM kept awake for days by long agent runs is not maintained until it sleeps: after 7 days the gateway's health says so. The system's own upgrade timers are turned off, so that nothing upgrades under running work. What needs root goes through `/usr/local/sbin/devbox-root`, which does these few things and nothing else.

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
