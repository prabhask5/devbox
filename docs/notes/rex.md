# Rex and the server: what was measured

Measured on 2026-12-03 on the owner's server with the owner's iPhone, before v2 was built ([REDESIGN.md](../../REDESIGN.md) §11). The v2 design is built on these facts. When Rex, the iOS app, the router or the VM changes, check again and update this page with the date and the version.

**Rex**
- Rex 1.0.1 (API revision 31) from the apt repository `dl.superlogical.com/public/pkgs/rex/apt` (`stable`), pinned by `/etc/apt/preferences.d/rex`. The install script writes `/etc/apt/sources.list.d/rex.sources` and its keyring, so `apt-get upgrade` updates Rex.
- `rex server install` (as the user) enables the **user** unit `rex.socket` (socket-activated `rex.service`, `rex server run`) and turns on lingering. Socket: `/run/user/1000/rex/server.sock`; it also listens on `login-server.sock`. The shared and login system services stay off.
- iOS app 1.0.0 adds a host as `ssh://user@host:port`, with custom ports supported. Auth is by public key only. The app shows a fingerprint (`SHA256:…`); the public key itself must be copied with "Copy Public Key". It makes its own key, and its error message is clear when the key isn't authorized. `devbox ssh keys add` must reject a pasted fingerprint with a helpful message.
- Transport: **one SSH connection, two non-pty `exec` channels running `rex __internal dial-stdio`**, no forwarding (`sshd-session: <user>@notty` → 2× `rex __internal dial-stdio`). Every client appears to the server as `uid 1000` over the unix socket.
- Idle connected app: about 30 B/s each way (3.5 KB sent and 7.3 KB received over 120 s).
- Lifecycle: the app disconnects within about 10 s of being backgrounded. There's no reconnect while backgrounded, locked, after a server-side drop (5 min watched) or after a force-quit, and it reconnects within 1 s of foregrounding. Sessions and scrollback survive.
- Rex terminals are ptys under `rex server run`, and `tpgid` shows the foreground program. Claude Code (2.1.332) emits OSC 7501 by itself (`working`/`done`; `blocked` seen in the app).
- Works from the internet: a cellular connection to the public IP through a router forward worked first time.
- **Wake UX (M0b, simulated with a stand-in `rex` in `/usr/local/bin` that held `dial-stdio` until a shared ready time):** the app shows "Reconnecting" over the last terminal and connects within a second of release. 20 s and 60 s waits worked with no taps. One held request (sometimes a second one ~3 s later) waits, then two more channels open instantly. Delaying every exec independently never connected (see REDESIGN.md §4).

**Network**
- A public IPv4 on the router's WAN (DHCP, so it can change; **DDNS is required**). The router's WAN and `api.ipify.org` match, so there's **no CGNAT**. The ISP **does not block inbound TCP 22**. The router's LAN DNS points at the host (AdGuard).
- The host has a fixed LAN address, and its Incus bridge address is `10.77.0.1`.

**VM**
- Incus VM `devbox` (6 snapshots), Ubuntu 26.04.1, kernel 7.0. The owner's user (uid 1000, groups `sudo`, `docker`).
- The VM's address `10.77.0.10/24` is fixed by Incus (`eth0` device, `ipv4.address: 10.77.0.10`, network `incusbr0`); it shows as `enp5s0` in the guest. The VM **also runs Docker** (`docker0` 172.17.0.1), so never take the "first IPv4" from `incus list`. Read the NIC's configured address.
- Memory `limits.memory=5GiB`, of which ~0.5 GiB used + ~0.45 GiB cache when idle. Root disk 60 GiB on pool `default` (**btrfs**, a 100 GiB loop file at `/var/lib/incus/disks/default.img` on the host's root disk).
- **Stateful stop was not enabled** (v1 `up` was never run). On 2026-12-03 the owner set `migration.stateful=true` and root `size.state=6GiB` by hand; `up` adopts these.
- Wake times: cold boot 11.4 s; restore with memory saved 9.4 s, 9.96 s after dropping guest caches, and 9.9 s again, all inside `incus start` (SSH answered 7 ms after it returned). The state file isn't in `config/`, and Incus removes it after a restore; where it is was not found.
- sshd: password auth off, pubkey on, TCP and streamlocal forwarding allowed, `MaxSessions 10`.
- code-server is already installed as a `.deb` (`/usr/lib/code-server`, running). `unattended-upgrades` is installed in the VM, so `devbox maintain` must not fight it: disable its timer, or let `maintain` be the only thing that upgrades.

**Host**
- The owner's login user isn't in `incus-admin` (`incus` needs `sudo`). `devbox up` runs with sudo, and the gateway unit needs Incus socket access (REDESIGN.md §4).
- No v1 gateway container was running.
- The owner already uses ntfy. On ntfy for iOS, publishing again with the same `X-Sequence-ID` left **two** notifications (no replace in place). The owner doesn't want image attachments.

## From Rex's documentation (read 2026-12-04, Rex 1.0.1)

What devbox's VM side is built on, from superlogical.com/rex/docs. Not yet checked against the app: the live QA does that.

- **Configuration**: `~/.config/rex/init.lua` (`$XDG_CONFIG_HOME/rex/init.lua` when set; `REX_CONFIG` overrides it, in the server's environment). Lua 5.1; `require("name")` loads `name.lua` beside it. Rex does not watch the file: `rex config reload`; `rex config check` validates.
- **Actions**: `rex.action{ name = "…", title = "…", run = function(ctx, args) … end }`, names of lowercase letters, digits and underscores; they appear in the command palette and run with `rex do <name>`. `rex.ui.pick{ title, items }` returns the chosen item, or nil (cancelled, no client, unsupported, …); prompts do not work at the top level of the config or in event handlers. `rex.exec(argv, opts)` returns `{ ok, code, stdout, stderr, … }`; an action may run 30 s. A terminal: `rex.session.new_window{ layout = rex.layout.block{ flavor = "com.superlogical.terminal.shell", options = { cwd, command, initial_input, … } } }`. The docs do not say whether the iOS app lists Lua actions or shows prompts (prompts need control API revision 17).
- **Events**: `rex events --json` prints one `{"type", "payload"}` per line; `--all` adds everything. A session's events come as `session_event` (`session_id`, `event`), a terminal's inside that as `block_event` (`block_id`, `creator_name`, `name`, `payload`). `session_created` carries `session.label`, `session_label_changed` `label`, `terminal.pwd_changed` a `pwd` URL (`file://host/path`), `terminal.desktop_notification` `title` and `body`, `terminal.program_status_changed` `id`, `record`, `reason`. **The fields of `record` are not documented**; devbox reads the Program Status Protocol's keys.
- **Program Status Protocol** (OSC 7501): `state` ∈ `idle`, `working`, `done`, `blocked`, `error` (`clear` removes a record); `kind` for `blocked` ∈ `permission`, `question`, `auth`; also `id`, `progress`, `app`, `title` and `msg` (base64 on the wire). `working` and `blocked` records go when the process exits or a new prompt starts; `done` and `error` stay.
- **No deep link**: nothing documents a `rex://` URL that opens a session, so pushes carry no click action.
- **Server**: `rex server status` (`--json`), `rex server stop` (`--if-idle` exits 1 when busy), `rex server start` (succeeds when one runs); `rex version` prints the versions.

## Checked against the program (2026-12-04, Rex 1.0.1 from its apt repository, in `tests/container`)

- `rex server run` as the user, with no systemd and no `XDG_RUNTIME_DIR`, listens on `/run/user/<uid>/rex/server.sock` (and `login-server.sock`), and `rex server status` finds it without `XDG_RUNTIME_DIR` set, as in a command run over SSH.
- `rex __internal dial-stdio` carries the whole client protocol: the real client, given `-S unix://<socket>` (a socket that bridges to `ssh devbox rex __internal dial-stdio`) and `--autostart=false`, runs `server status`, `session ls` and `new` against the VM's server through the gateway, across a wake.
- `rex session ls` lists a session by the last six hex digits of its ID; `rex new` prints `session:<uuid>`.
