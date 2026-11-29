# Sleeping, waking and health

The gateway decides when the VM sleeps and wakes. This page says by what rules, how to tune them, and what to point a monitor at.

## Waking

Three things wake a sleeping devbox, and nothing else does:

- **a page load** of the editor or the agents app, from a browser that has entered the wake password (it keeps a cookie for a year);
- **an SSH connection** with a paired key ([ssh.md](ssh.md));
- **an update of the hub**, if you set `deploy.wake_to_deploy = true` ([updates.md](updates.md)).

Background requests of an open tab or the installed app never wake it, signed in or not; they get an answer that says the devbox is asleep. Health checks never wake it.

A wake has four phases, shown on the boot screen and, for SSH, in the terminal:

| Phase | Done when | If it does not happen |
|---|---|---|
| VM | Incus has started the instance, restoring its memory when it was saved | a failed restore is tried once more as a fresh boot, so damaged saved memory never locks you out; then the wake fails |
| Editor | code-server answers | the wake fails after 3 minutes |
| Hub | the agents hub answers | skipped after a minute; the wake goes on |
| Repos | the repo sync started by this wake is done ([sync.md](sync.md)) | skipped after `gateway.sync_wait` (90 s); the sync goes on in the VM |

The editor is usable as soon as its phase is done; **Open now** on the boot screen skips the wait for the repos. The estimate shown for each phase is the median of the last ten wakes of the same kind (restored, or booted fresh), so it is learned from your machine.

A hundred page loads at once start the VM once. A wake asked for while the VM is going to sleep waits and then starts it.

## Sleeping

While the VM runs, the gateway looks every 15 seconds and puts it to sleep when all of this holds:

```
nothing through the gateway for sleep.idle        (default 15m)
the hub has reported "not busy" for sleep.idle
the VM has been up for sleep.min_up               (default 5m)
sleep.mode is not "off"
```

**What counts as activity at the gateway**

- every proxied request: a page load, an API call, a WebSocket opening. Not the requests an open tab or the installed app makes by itself (the event streams, the service worker, health);
- an SSH connection;
- bytes you send: request bodies, WebSocket frames, SSH. A minute counts once it reaches `sleep.activity_bytes_per_min` (4096), which the keep-alives of an idle editor tab stay below.

**What makes the hub busy**

- an agent that is working (not one that waits for you: its memory is saved and it resumes at the same prompt);
- a shell session that printed something in the last few seconds;
- a repo sync;
- a load average above 0.7 per CPU, which covers a build or a dev server under load.

If the hub cannot be reached, only the gateway's own idle time decides.

Sleeping stops the VM with its memory saved to disk (`mode = "stateful"`). If that fails, the VM is shut down cleanly instead and the boot screen says so on the next wake. Every open connection is closed, so an open agents app shows "asleep" at once.

**Tuning.** `https://<code host>/__devbox/history` (signed in) shows the last 30 wakes and the bytes per minute of the last hour next to the threshold. If the devbox stays awake under an idle tab, raise `activity_bytes_per_min`; if it sleeps while you read, raise `idle`. `mode = "off"` never sleeps; `mode = "shutdown"` shuts down instead of saving memory.

A signed-in browser can put it to sleep at once with `POST /__devbox/sleep`.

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
| `VM is up but the agents hub is not responding` | the same, for the hub |
| `the VM rejected the gateway's SSH key` | in the last 30 minutes, and no login has worked since |
| `the VM's SSH host key changed` | it is not the one `devbox up` recorded |
| `VM stayed awake long past the idle limit` | idle for more than `sleep.idle` + 10 minutes |

These strings do not change between versions. Point an HTTP monitor (Uptime Kuma, for one) at the URL and have it expect status 200.

## The gateway's own endpoints

They are served on all three host names and are never passed on to the VM.

| Endpoint | Needs | |
|---|---|---|
| `GET /__devbox/health` | nothing | above |
| `GET /__devbox/status` | nothing | VM state, wake progress, idle time, typical wake time, last stop, the gateway's version. No secrets |
| `GET /__devbox/events` | nothing | the status as a stream of server-sent events, on every change |
| `POST /__devbox/login` | the wake password | sets the wake cookie and starts a wake. Six attempts a minute per address; after 50 wrong passwords in an hour, none for 30 minutes |
| `POST /__devbox/wake`, `/sleep` | the wake cookie | JSON requests only |
| `POST /__devbox/skip` | nothing | stop showing the boot screen for this wake |
| `GET /__devbox/history` | the wake cookie | wakes and traffic, for tuning |

The wake cookie only lets a browser wake the VM. The editor and the agents app still ask for their own passwords.
