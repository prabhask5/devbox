# Automatic updates

Everything updates on its own, at a moment when nobody is using it, with a health check and a way back.

| What | How | When |
|---|---|---|
| The user's repositories, dotfiles | `devbox sync` (never loses work) | every wake |
| Agent context | `devbox-context.timer` | daily, and after a sync that changed something |
| Rex, code-server, the devbox's packages, npm-installed agents, the metrics agent (to the version the devbox's `devbox` pins) | `devbox maintain` in the devbox | the maintenance window, at most once per `maintain.every` (default 24 h) |
| Claude Code | updates itself | whenever it runs |
| `devbox` (server and devbox) and `devbox-gateway` | `devbox-update.timer` on the server runs `devbox update --yes` | daily from 04:xx (jittered), once nothing runs in the devbox, and on demand |

**The maintenance window is just before an idle sleep.** When the gateway decides to sleep, the devbox is idle by definition, so nobody waits for maintenance and nothing running is restarted under anyone. A devbox kept awake longer than `maintain.every` (a long agent run) is not maintained until it sleeps; after 7 days the health says so.

**`devbox update`** (`setup/update.rs`): downloads `SHA256SUMS` and both programs, checks them (SHA-256 in `devbox_core::sha256`, no dependency; `gh attestation verify` when `gh` is signed in, with standards' workflow as the signer, in the user's own copy of it or in standards itself: a host has to accept the next signer before a release has it), installs them in `/usr/local/lib/devbox/releases/<tag>/`, switches `current`, and runs the new release's `up --yes --keep-asleep`. `--keep-asleep` provisions a running devbox now, and leaves a sleeping one to the gateway (§ Gateway, release at a wake). If `up` or the health after it fails it rolls back: `current` back, gateway restarted, old `up`, new release removed. Two releases are kept. The timer's run waits (`DEVBOX_UPDATE_WAIT`, set in its unit) until Incus says the devbox is stopped, or the gateway's status says that nothing runs and neither the devbox nor the user was active for five minutes; it asks before the download and again before the switch, every minute for 20 hours, and no answer means wait. *Chose to wait in the one daily run over trying hourly because the first quiet minute may be short; a variable over an option because a unit can outlive the release it came with, and one that does not know the option would never update again.* The result goes to `/var/lib/devbox/update.json`, `devbox status` and the Kuma push monitor (`monitor.updates_url`). The devbox runs the server's release: `up` records `host_release` and reinstalls the devbox's `devbox` whenever it moves.

**Under moi** the server timer is still the only thing that updates devbox; `moi devbox` reads and reports, and `moi devbox up` refuses to run when the installed devbox is newer than the library moi was built with.
