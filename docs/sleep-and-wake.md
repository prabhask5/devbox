# Sleeping, waking and health

The gateway decides when the VM sleeps and wakes. This page says by what rules, how to tune them, and what to point a monitor at. What v2 adds to the gateway (the Rex app, asking `devbox busy`, wake notifications, maintenance before sleep) is designed in [REDESIGN.md](../REDESIGN.md) §4 and is not in this tree yet; the VM's side of it is (`devbox busy`, `devbox wake`, `devbox maintain`, [configuration.md](configuration.md)).

## Waking

Only something that carries one of your credentials wakes a sleeping devbox:

- **a page load** of the editor from a browser that has entered the wake password (it keeps a cookie for a year);
- **an SSH connection** with an authorized key ([ssh.md](ssh.md)).

Background requests of an open tab never wake it; they get 503 with the status as JSON. Health checks never wake it.

A wake runs in phases, shown on the boot screen and, for `ssh devbox`, in the terminal:

| Phase | Done when | If it does not happen |
|---|---|---|
| `start` | Incus has started the instance, restoring its memory when it was saved | a failed restore is tried once more as a fresh boot, so damaged saved memory never locks you out; then the wake fails |
| `code` | code-server answers `/healthz` | the wake fails after 3 minutes |
| `sync` | the repo sync of the wake is done ([sync.md](sync.md)) | always skipped in this tree: the gateway does not yet run the sync in the VM |

The editor's requests go through as soon as `code` is done. **Open now** on the boot screen skips the rest of the wait. The estimate for each phase is the median of the last ten wakes of the same kind (restored, or booted fresh), learned from your machine. On the owner's server a restore takes about 10 s and a fresh boot about 11 s.

A hundred page loads at once start the VM once. A wake asked for while the VM is going to sleep waits and then starts it.

## Sleeping

While the VM runs, the gateway puts it to sleep when all of this holds:

```
no activity for sleep.idle                (default 15m)
the VM has been up for sleep.min_up       (default 5m)
sleep.mode is not "off"
```

**Activity** is code-server traffic from you: proxied requests, and bytes you send above `sleep.activity_bytes_per_min` (4096) a minute, which the keep-alives of an idle tab stay below. Requests a browser makes by itself (`/healthz`, a service worker, a web manifest) don't count. Nothing in the VM is asked yet, so a long job you started and left alone does not keep the VM awake.

Sleeping stops the VM with its memory saved to disk (`mode = "stateful"`). If that fails, the VM is shut down cleanly instead, and the next wake is a fresh boot. Every relayed connection is closed.

**Tuning.** `https://<code host>/__devbox/history` (signed in) shows the last 30 wakes and the bytes per minute of the last hour next to the threshold. `mode = "off"` never sleeps; `mode = "shutdown"` shuts down instead of saving memory. A signed-in browser can put it to sleep at once with `POST /__devbox/sleep`.

## Health

`https://<code host>/__devbox/health` answers 200 with `"status": "ok"`, or 503 with `"status": "problem"` and one line per problem. It is computed from what the gateway knows and never touches the VM. **Asleep is healthy.**

```json
{"v": 1, "status": "problem", "problems": ["Incus API unreachable: …"], "vm": "stopped", "phase": "idle", "checkedAt": 1767225600000}
```

| Problem | When |
|---|---|
| `not configured` | `devbox up` has not run |
| `config invalid: <first problem> (and N more)` | the files in `/etc/devbox` cannot be used |
| `Incus API unreachable: <error>` | Incus has not answered for a minute |
| `VM is in state "<status>"` | the instance is neither running nor stopped |
| `last wake failed: <error>` | a wake failed in the last 30 minutes and none has worked since |
| `last sleep failed: <error>` | a stop failed in the last hour and none has worked since |
| `VM is up but code-server is not responding` | for more than a minute, on a VM up at least 3 minutes |
| `the VM rejected the gateway's SSH key` | in the last 30 minutes, and no login has worked since |
| `the VM's SSH host key changed` | it is not the one `devbox up` recorded |
| `VM stayed awake long past the idle limit` | idle for more than `sleep.idle` + 10 minutes |

These strings do not change between versions. Point an HTTP monitor (Uptime Kuma) at the URL and have it expect status 200.

## The gateway's own endpoints

They are never passed on to the VM.

| Endpoint | Needs | |
|---|---|---|
| `GET /__devbox/health` | nothing | above |
| `GET /__devbox/status` | nothing | VM state, wake progress, idle time, typical wake time, last stop, the gateway's version. No secrets |
| `GET /__devbox/events` | nothing | the status as a stream of server-sent events, on every change |
| `POST /__devbox/login` | the wake password | sets the wake cookie and starts a wake. Six attempts a minute per address; after 50 wrong passwords in an hour, none for 30 minutes |
| `POST /__devbox/wake`, `/sleep` | the wake cookie | JSON requests only |
| `POST /__devbox/skip` | nothing | stop showing the boot screen for this wake |
| `GET /__devbox/history` | the wake cookie | wakes and traffic, for tuning |

The wake cookie only lets a browser wake the VM; code-server still asks for its own password.
